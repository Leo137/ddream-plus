// DDream Plus - a sample-accurate StepMania chart editor.
// Copyright (C) 2026 DDream Plus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Apply and remove requantize effects without moving any other note's time.
//!
//! A recorded effect stores the exact markers it created and deleted. Removing
//! it undoes that edit and shifts back every timing row the apply moved.

use std::collections::{BTreeMap, BTreeSet};

use crate::model::{Chart, SplitTiming, StopSegment};
use crate::recolor::{
    apply_geometric_notes, apply_row_ops, geometric_undo_is_lossless, map_row_forward,
    markers_in_span, plan_geometric_undo, recolor_rows, recolor_selected_notes, repin_span,
    restore_span_markers, sample_delta_at_edge, samples_after_inferred_undo, shift_effect_rows,
    shift_timing_row, span_markers_match, split_effect_into_timepoints, undo_recorded_notes,
    unshift_split_timing, write_split_recolor, AppliedRegion, RequantizeEffect,
};
use crate::sync::{Marker, SyncTrack};

#[derive(Debug)]
pub struct RevertRefused {
    pub message: &'static str,
}

pub enum RequantizeTiming<'a> {
    Song(&'a mut Vec<StopSegment>),
    Split(&'a mut SplitTiming),
}

impl RequantizeTiming<'_> {
    fn is_split(&self) -> bool {
        matches!(self, Self::Split(_))
    }
}

pub fn next_operation_id(effects: &[Vec<RequantizeEffect>]) -> u64 {
    effects
        .iter()
        .flatten()
        .map(|effect| effect.operation)
        .max()
        .unwrap_or(0)
        .saturating_add(1)
        .max(1)
}

pub fn region_marker_delta(track: &SyncTrack, region: &AppliedRegion) -> Option<i64> {
    if !region.has_marker_diff {
        return None;
    }
    let delta = if let Some(marker) = track
        .markers
        .iter()
        .find(|marker| marker.position_48 == region.anchor_before)
    {
        marker.sample - region.anchor_sample
    } else if let Some((position, sample)) = region.added_markers.first() {
        let current = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == *position)?;
        current.sample - sample
    } else {
        0
    };
    for &(position, sample) in &region.added_markers {
        let found = track.markers.iter().any(|marker| {
            marker.position_48 == position && marker.sample == sample.saturating_add(delta)
        });
        if !found {
            return None;
        }
    }
    Some(delta)
}

fn markers_strictly_ordered(markers: &[Marker]) -> bool {
    markers.windows(2).all(|pair| {
        pair[0].position_48 < pair[1].position_48 && pair[0].sample < pair[1].sample
    })
}

/// Undo one region's marker edit. `track` is unchanged when this returns `Err`.
pub fn revert_region_markers(track: &mut SyncTrack, region: &AppliedRegion) -> Result<(), ()> {
    let delta = region_marker_delta(track, region).ok_or(())?;
    let mut markers: Vec<Marker> = track
        .markers
        .iter()
        .copied()
        .filter(|marker| {
            !region.added_markers.iter().any(|(position, sample)| {
                *position == marker.position_48 && sample.saturating_add(delta) == marker.sample
            })
        })
        .collect();
    if region.inserted > 0 {
        let lo = region.shift_from;
        let hi = region.shift_from + region.inserted;
        if markers
            .iter()
            .any(|marker| marker.position_48 >= lo && marker.position_48 < hi)
        {
            return Err(());
        }
    }
    for &(position, sample) in &region.removed_markers {
        markers.push(Marker {
            sample: sample.saturating_add(delta),
            position_48: position,
            selected: false,
            locked: false,
            bpm_change: false,
        });
    }
    if region.inserted > 0 {
        let from = region.shift_from + region.inserted;
        for marker in &mut markers {
            if marker.position_48 >= from {
                marker.position_48 -= region.inserted;
            }
        }
    }
    markers.sort_by_key(|marker| (marker.position_48, marker.sample));
    if !markers_strictly_ordered(&markers) {
        return Err(());
    }
    track.replace_markers(markers);
    Ok(())
}

fn invert_region_row(mut row: i64, region: &AppliedRegion) -> Result<i64, ()> {
    if let Some((from, _)) = region.moves.iter().find(|(_, to)| *to == row) {
        row = *from;
    }
    if region.inserted > 0 {
        let lo = region.shift_from;
        let hi = lo + region.inserted;
        if row >= lo && row < hi {
            return Err(());
        }
        if row >= hi {
            row -= region.inserted;
        }
    }
    Ok(row)
}

/// Like [`invert_regions_row`], but follows single-note moves of this lane too.
fn invert_regions_cell(mut row: i64, lane: usize, regions: &[AppliedRegion]) -> Result<i64, ()> {
    for region in regions.iter().rev() {
        if let Some(&(from, _, _)) = region
            .note_moves
            .iter()
            .find(|(_, moved_lane, to)| *to == row && *moved_lane == lane)
        {
            row = from;
            continue;
        }
        row = invert_region_row(row, region)?;
    }
    Ok(row)
}

pub fn invert_regions_row(row: i64, regions: &[AppliedRegion]) -> Result<i64, ()> {
    let mut row = row;
    for region in regions.iter().rev() {
        row = invert_region_row(row, region)?;
    }
    Ok(row)
}

fn map_timing_row(row: &mut i64, regions: &[AppliedRegion]) -> Result<(), ()> {
    *row = invert_regions_row(*row, regions)?;
    Ok(())
}

fn unshift_timing(timing: &mut RequantizeTiming<'_>, regions: &[AppliedRegion]) -> Result<(), ()> {
    let rows_ok = |rows: &[i64]| rows.iter().all(|row| invert_regions_row(*row, regions).is_ok());
    match timing {
        RequantizeTiming::Song(stops) => {
            if !rows_ok(&stops.iter().map(|stop| stop.row).collect::<Vec<_>>()) {
                return Err(());
            }
            for stop in stops.iter_mut() {
                map_timing_row(&mut stop.row, regions)?;
            }
        }
        RequantizeTiming::Split(timing) => {
            let mut rows = Vec::new();
            rows.extend(timing.stops.iter().map(|stop| stop.row));
            rows.extend(timing.delays.iter().map(|delay| delay.row));
            rows.extend(timing.warps.iter().map(|warp| warp.row));
            rows.extend(timing.fakes.iter().map(|fake| fake.row));
            rows.extend(timing.scrolls.iter().map(|scroll| scroll.row));
            rows.extend(timing.speeds.iter().map(|speed| speed.row));
            rows.extend(timing.labels.iter().map(|label| label.row));
            if !rows_ok(&rows) {
                return Err(());
            }
            for stop in &mut timing.stops {
                map_timing_row(&mut stop.row, regions)?;
            }
            for delay in &mut timing.delays {
                map_timing_row(&mut delay.row, regions)?;
            }
            for warp in &mut timing.warps {
                map_timing_row(&mut warp.row, regions)?;
            }
            for fake in &mut timing.fakes {
                map_timing_row(&mut fake.row, regions)?;
            }
            for scroll in &mut timing.scrolls {
                map_timing_row(&mut scroll.row, regions)?;
            }
            for speed in &mut timing.speeds {
                map_timing_row(&mut speed.row, regions)?;
            }
            for label in &mut timing.labels {
                map_timing_row(&mut label.row, regions)?;
            }
        }
    }
    Ok(())
}

fn push_track_timing(track: &mut SyncTrack, timing: &RequantizeTiming<'_>) {
    match timing {
        RequantizeTiming::Song(stops) => track.replace_stops((*stops).clone()),
        RequantizeTiming::Split(timing) => {
            track.replace_stops(timing.stops.clone());
            track.set_delays(timing.delays.clone());
        }
    }
}

fn write_back_bpms(track: &mut SyncTrack, timing: &mut RequantizeTiming<'_>) {
    push_track_timing(track, timing);
    if let RequantizeTiming::Split(timing) = timing {
        let segments = track.timing_segments();
        if !segments.is_empty() {
            timing.bpms = segments;
            let rate = track.sample_rate.max(1) as f64;
            timing.offset_seconds = -(track.sample_at_position(0.0) as f64 / rate);
        }
    }
}

fn effect_has_diff(effect: &RequantizeEffect) -> bool {
    effect.regions.iter().any(|region| region.has_marker_diff)
}

fn current_cell(effect: &RequantizeEffect, row: i64, lane: usize) -> i64 {
    forward_cell(&effect.regions, row, lane)
}

fn forward_cell(regions: &[AppliedRegion], mut row: i64, lane: usize) -> i64 {
    for region in regions {
        if let Some(&(_, _, to)) = region
            .note_moves
            .iter()
            .find(|(from, moved_lane, _)| *from == row && *moved_lane == lane)
        {
            row = to;
            continue;
        }
        if let Some(&(_, to)) = region.moves.iter().find(|(from, _)| *from == row) {
            row = to;
            continue;
        }
        if region.inserted > 0 && row >= region.shift_from {
            row += region.inserted;
        }
    }
    row
}

/// Puts each recorded tag on the earliest of its enabled notes as drawn now:
/// through its own regions, then every later operation. Effects with every
/// column off keep a tag on their first covered note.
pub fn refresh_mark_rows(effects: &mut [RequantizeEffect]) {
    let mut carriers: Vec<(u64, Vec<AppliedRegion>)> = Vec::new();
    let mut marks = vec![None; effects.len()];
    for index in (0..effects.len()).rev() {
        let effect = &effects[index];
        if effect.recorded {
            let mut cells: Vec<(i64, usize)> = active_cells(effect).collect();
            if cells.is_empty() {
                cells = effect.cells.clone();
            }
            marks[index] = cells
                .iter()
                .map(|&(row, lane)| {
                    carriers
                        .iter()
                        .rev()
                        .filter(|(operation, _)| *operation != effect.operation || *operation == 0)
                        .fold(current_cell(effect, row, lane), |row, (_, regions)| forward_cell(regions, row, lane))
                })
                .min();
        }
        let operation = effect.operation;
        if operation == 0 || carriers.last().map(|(last, _)| *last) != Some(operation) {
            let group: Vec<RequantizeEffect> = effects
                .iter()
                .filter(|other| operation != 0 && other.operation == operation)
                .cloned()
                .collect();
            let regions = if group.is_empty() {
                effect.regions.clone()
            } else {
                region_carrier(&group).regions.clone()
            };
            carriers.push((operation, regions));
        }
    }
    for (effect, mark) in effects.iter_mut().zip(marks) {
        if let Some(mark) = mark {
            effect.mark_row = mark;
        }
    }
}

fn try_exact_revert(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    effect: &RequantizeEffect,
) -> Result<(), ()> {
    if !effect_has_diff(effect) {
        return Err(());
    }
    let mut trial = track.clone();
    for region in effect.regions.iter().rev() {
        revert_region_markers(&mut trial, region)?;
    }
    unshift_timing(timing, &effect.regions)?;
    undo_recorded_notes(charts, chart_index, effect);
    track.replace_markers(trial.markers);
    push_track_timing(track, timing);
    Ok(())
}

/// Rows that already had a marker before this effect. Pins on any other row
/// are note-preserving leftovers and can be dropped when the clock still
/// lands on the same sample without them.
fn protected_marker_rows(track: &SyncTrack, effect: &RequantizeEffect) -> BTreeSet<i64> {
    let mut rows = BTreeSet::new();
    let has_diff = effect_has_diff(effect);
    if has_diff {
        for region in &effect.regions {
            for &(position, _) in &region.removed_markers {
                if let Ok(pre) = invert_regions_row(position, &effect.regions) {
                    rows.insert(pre);
                }
            }
        }
    }
    for marker in &track.markers {
        if has_diff
            && effect.regions.iter().any(|region| {
                region
                    .added_markers
                    .iter()
                    .any(|(position, _)| *position == marker.position_48)
            })
        {
            continue;
        }
        if let Ok(pre) = invert_regions_row(marker.position_48, &effect.regions) {
            rows.insert(pre);
        }
    }
    rows
}

fn pin_neighbors(
    outside: &[(i64, i64)],
    kept: &BTreeMap<i64, i64>,
    row: i64,
) -> Option<((i64, i64), (i64, i64))> {
    let mut left = None;
    let mut right = None;
    for &(position, sample) in outside {
        if position < row && left.map(|(at, _)| position > at).unwrap_or(true) {
            left = Some((position, sample));
        }
        if position > row && right.map(|(at, _)| position < at).unwrap_or(true) {
            right = Some((position, sample));
        }
    }
    for (&position, &sample) in kept {
        if position == row {
            continue;
        }
        if position < row && left.map(|(at, _)| position > at).unwrap_or(true) {
            left = Some((position, sample));
        }
        if position > row && right.map(|(at, _)| position < at).unwrap_or(true) {
            right = Some((position, sample));
        }
    }
    Some((left?, right?))
}

fn sample_on_marker_line(left: (i64, i64), row: i64, sample: i64, right: (i64, i64)) -> bool {
    if right.0 <= left.0 {
        return false;
    }
    let ratio = (row - left.0) as f64 / (right.0 - left.0) as f64;
    let expected = left.1 + (ratio * (right.1 - left.1) as f64).round() as i64;
    (expected - sample).abs() <= 1
}

/// Drop pins the surrounding markers already imply, sub-beats first.
/// `protected` rows stay. The full pin set is returned when the pruned clock
/// would move any pinned row by more than one sample.
fn prune_redundant_pins(
    cleared: &SyncTrack,
    start: i64,
    end: i64,
    pins: &BTreeMap<i64, i64>,
    protected: &BTreeSet<i64>,
) -> BTreeMap<i64, i64> {
    if end <= start || pins.is_empty() {
        return pins.clone();
    }
    let outside: Vec<(i64, i64)> = cleared
        .markers
        .iter()
        .filter(|marker| marker.position_48 < start || marker.position_48 > end)
        .map(|marker| (marker.position_48, marker.sample))
        .collect();
    let mut kept = pins.clone();
    loop {
        let mut candidates: Vec<i64> = kept
            .keys()
            .copied()
            .filter(|row| !protected.contains(row))
            .collect();
        candidates.sort_by_key(|row| {
            let sub = if row.rem_euclid(crate::model::ROWS_PER_BEAT) != 0 {
                0
            } else {
                1
            };
            (sub, *row)
        });
        let mut dropped = false;
        for row in candidates {
            let sample = kept[&row];
            let Some((left, right)) = pin_neighbors(&outside, &kept, row) else {
                continue;
            };
            if !sample_on_marker_line(left, row, sample, right) {
                continue;
            }
            kept.remove(&row);
            dropped = true;
            break;
        }
        if !dropped {
            break;
        }
    }
    if kept.len() == pins.len() {
        return kept;
    }
    let mut full = cleared.clone();
    if !repin_span(&mut full, start, end, pins) {
        return pins.clone();
    }
    let mut trial = cleared.clone();
    if !repin_span(&mut trial, start, end, &kept) {
        return pins.clone();
    }
    let probes: Vec<i64> = pins
        .keys()
        .copied()
        .chain(outside.iter().map(|(row, _)| *row))
        .collect();
    let preserved = probes.iter().all(|row| {
        (trial.sample_at_position(*row as f64) - full.sample_at_position(*row as f64)).abs() <= 1
    });
    if preserved { kept } else { pins.clone() }
}

fn keep_times_revert(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    effect: &RequantizeEffect,
) -> Result<(), RevertRefused> {
    if effect.regions.is_empty() {
        return Ok(());
    }
    let refuse = RevertRefused {
        message: "Sync inside this requantize was edited, so it can't be removed without moving notes. Undo that sync edit first.",
    };
    let mut samples = BTreeMap::new();
    for (index, chart) in charts.iter().enumerate() {
        if effect.split && index != chart_index {
            continue;
        }
        for row in chart.notes.keys() {
            samples.insert(*row, track.sample_at_position(*row as f64));
        }
    }
    for region in &effect.regions {
        samples
            .entry(region.anchor_before)
            .or_insert_with(|| track.sample_at_position(region.anchor_before as f64));
        let edge = region.anchor_after + region.inserted.max(0);
        samples
            .entry(edge)
            .or_insert_with(|| track.sample_at_position(edge as f64));
    }
    let mut pins = BTreeMap::new();
    for (&row, &sample) in &samples {
        if let Ok(pre) = invert_regions_row(row, &effect.regions) {
            pins.insert(pre, sample);
        }
    }
    let protected = protected_marker_rows(track, effect);
    let mut trial = track.clone();
    for region in effect.regions.iter().rev() {
        let end = region.anchor_after + region.inserted.max(0);
        if end > region.anchor_before {
            trial.remove_markers_between(region.anchor_before, end);
        }
        if region.inserted > 0 {
            trial.shift_positions_from(end, -region.inserted);
        }
        let span_end = region.anchor_after;
        if span_end > region.anchor_before {
            let subset: BTreeMap<i64, i64> = pins
                .iter()
                .filter(|(row, _)| **row >= region.anchor_before && **row <= span_end)
                .map(|(row, sample)| (*row, *sample))
                .collect();
            let subset = prune_redundant_pins(
                &trial,
                region.anchor_before,
                span_end,
                &subset,
                &protected,
            );
            if !repin_span(&mut trial, region.anchor_before, span_end, &subset) {
                return Err(refuse);
            }
        }
    }
    if !markers_strictly_ordered(&trial.markers) {
        return Err(refuse);
    }
    if unshift_timing(timing, &effect.regions).is_err() {
        return Err(refuse);
    }
    undo_recorded_notes(charts, chart_index, effect);
    track.replace_markers(trial.markers);
    push_track_timing(track, timing);
    Ok(())
}

fn revert_recorded(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    effect: &RequantizeEffect,
) -> Result<(), RevertRefused> {
    if effect.regions.is_empty() {
        return Ok(());
    }
    if try_exact_revert(charts, chart_index, track, timing, effect).is_ok() {
        return Ok(());
    }
    if try_span_revert(charts, chart_index, track, timing, effect).is_ok() {
        return Ok(());
    }
    keep_times_revert(charts, chart_index, track, timing, effect)
}

/// Restore `span_before` when the live markers still match `span_after`.
/// A sync edit inside the span fails the match and falls through, so this
/// does not wipe timing the user changed after the effect.
fn try_span_revert(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    effect: &RequantizeEffect,
) -> Result<(), ()> {
    if effect.span_before.is_empty() || effect.span_after.is_empty() || effect.span.1 < effect.span.0 {
        return Err(());
    }
    let current: Vec<(i64, i64)> = track
        .markers
        .iter()
        .map(|marker| (marker.position_48, marker.sample))
        .collect();
    let inside = markers_in_span(&current, effect.span);
    let delta = sample_delta_at_edge(&inside, &effect.span_after, effect.span.0);
    if !span_markers_match(&inside, &effect.span_after, delta) {
        return Err(());
    }
    let mut trial = track.clone();
    restore_span_markers(&mut trial, effect);
    if !markers_strictly_ordered(&trial.markers) {
        return Err(());
    }
    let restored: Vec<(i64, i64)> = trial
        .markers
        .iter()
        .map(|marker| (marker.position_48, marker.sample))
        .collect();
    let inserted: i64 = effect.regions.iter().map(|region| region.inserted.max(0)).sum();
    let pre_end = effect.span.1 - inserted;
    let now = markers_in_span(&restored, (effect.span.0, pre_end));
    let restored_delta = sample_delta_at_edge(&now, &effect.span_before, effect.span.0);
    if !span_markers_match(&now, &effect.span_before, restored_delta) {
        return Err(());
    }
    unshift_timing(timing, &effect.regions)?;
    undo_recorded_notes(charts, chart_index, effect);
    track.replace_markers(trial.markers);
    push_track_timing(track, timing);
    Ok(())
}

fn revert_guessed(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    requantize: &mut [Vec<RequantizeEffect>],
    effect: &RequantizeEffect,
) -> Result<(), RevertRefused> {
    let refuse = RevertRefused {
        message: "This requantize was detected from BPM changes and can't be removed without moving other notes.",
    };
    let Some(undo) = plan_geometric_undo(track, effect) else {
        return Ok(());
    };
    if !geometric_undo_is_lossless(charts, chart_index, effect.split, &undo, &effect.cells) {
        return Err(refuse);
    }
    let mut before_samples = BTreeMap::new();
    for (index, chart) in charts.iter().enumerate() {
        if effect.split && index != chart_index {
            continue;
        }
        for row in chart.notes.keys() {
            before_samples.insert(*row, track.sample_at_position(*row as f64));
        }
    }
    before_samples
        .entry(undo.anchor_before)
        .or_insert_with(|| track.sample_at_position(undo.anchor_before as f64));
    before_samples
        .entry(undo.anchor_after)
        .or_insert_with(|| track.sample_at_position(undo.anchor_after as f64));
    let pins = samples_after_inferred_undo(&before_samples, &undo);
    let span_end = undo.anchor_after - undo.inserted.max(0);
    let mut trial = track.clone();
    trial.remove_markers_between(undo.anchor_before, undo.anchor_after);
    if undo.inserted > 0 {
        trial.shift_positions_from(undo.anchor_after, -undo.inserted);
    }
    let pins = prune_redundant_pins(
        &trial,
        undo.anchor_before,
        span_end,
        &pins,
        &BTreeSet::new(),
    );
    if !repin_span(&mut trial, undo.anchor_before, span_end, &pins) {
        return Err(refuse);
    }
    apply_geometric_notes(charts, chart_index, &undo, effect.split, effect.whole_row);
    match timing {
        RequantizeTiming::Split(split) => {
            unshift_split_timing(
                split,
                undo.anchor_before,
                undo.anchor_after,
                undo.inserted,
                effect.baseline_bpm,
            );
        }
        RequantizeTiming::Song(stops) => {
            for stop in stops.iter_mut() {
                shift_timing_row(&mut stop.row, undo.anchor_after, -undo.inserted);
            }
        }
    }
    track.replace_markers(trial.markers);
    push_track_timing(track, timing);
    if !effect.split {
        let anchor_before = undo.anchor_before;
        let anchor_after = undo.anchor_after;
        for (other_index, effects) in requantize.iter_mut().enumerate() {
            if other_index == chart_index {
                continue;
            }
            effects.retain(|other| {
                other.recorded
                    || other.anchor_before != anchor_before
                    || other.anchor_after != anchor_after
            });
        }
    }
    Ok(())
}

fn revert_effect(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    requantize: &mut [Vec<RequantizeEffect>],
    effect: &RequantizeEffect,
) -> Result<(), RevertRefused> {
    if effect.recorded {
        revert_recorded(charts, chart_index, track, timing, effect)
    } else {
        revert_guessed(charts, chart_index, track, timing, requantize, effect)
    }
}

/// Staying effects end up ahead of everything reapplied, so their rows are
/// stored without it: going back undoes the old target's beats, going forward
/// only moves the tag to where its notes are drawn now.
fn shift_staying(effects: &mut [RequantizeEffect], regions: &[AppliedRegion], forward: bool) {
    if forward {
        for effect in effects.iter_mut() {
            crate::recolor::nudge_effect(effect, regions);
        }
        return;
    }
    for region in regions.iter().rev() {
        if region.inserted == 0 {
            continue;
        }
        let (from, delta) = (region.shift_from + region.inserted, -region.inserted);
        for effect in effects.iter_mut() {
            if effect.recorded {
                let _ = shift_effect_rows(effect, from, delta);
            } else {
                for cell in &mut effect.cells {
                    shift_timing_row(&mut cell.0, from, delta);
                }
                shift_timing_row(&mut effect.anchor_before, from, delta);
                shift_timing_row(&mut effect.anchor_after, from, delta);
                shift_timing_row(&mut effect.mark_row, from, delta);
            }
        }
    }
}

struct ApplyRequest {
    /// Cells in an enabled column; only these move.
    cells: Vec<(i64, usize)>,
    /// Every cell the effect covers, switched-off columns included.
    all_cells: Vec<(i64, usize)>,
    snap: u16,
    /// Requantize whole rows (as the user asked) rather than single notes.
    whole_row: bool,
    lanes: Vec<usize>,
}

impl ApplyRequest {
    fn new(all_cells: Vec<(i64, usize)>, lanes: Vec<usize>, snap: u16, whole_row: bool) -> Self {
        let mut all_cells = all_cells;
        all_cells.sort_unstable();
        all_cells.dedup();
        let mut lanes = lanes;
        lanes.sort_unstable();
        lanes.dedup();
        let cells = all_cells
            .iter()
            .copied()
            .filter(|(_, lane)| lanes.contains(lane))
            .collect();
        Self {
            cells,
            all_cells,
            snap,
            whole_row,
            lanes,
        }
    }

    fn relocated(&self, mut map: impl FnMut(i64, usize) -> i64) -> Self {
        let mut move_cells = |cells: &[(i64, usize)]| {
            let mut moved: Vec<(i64, usize)> = cells.iter().map(|&(row, lane)| (map(row, lane), lane)).collect();
            moved.sort_unstable();
            moved.dedup();
            moved
        };
        Self {
            cells: move_cells(&self.cells),
            all_cells: move_cells(&self.all_cells),
            snap: self.snap,
            whole_row: self.whole_row,
            lanes: self.lanes.clone(),
        }
    }

    /// Whole rows only move together while every covered column is enabled.
    fn moves_whole_rows(&self) -> bool {
        self.whole_row && self.all_cells.iter().all(|(_, lane)| self.lanes.contains(lane))
    }
}

fn active_cells(effect: &RequantizeEffect) -> impl Iterator<Item = (i64, usize)> + '_ {
    effect
        .cells
        .iter()
        .copied()
        .filter(|(_, lane)| effect.lanes.is_empty() || effect.lanes.contains(lane))
}

fn apply_request(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    request: &ApplyRequest,
    bpm_cap: f64,
    operation: u64,
) -> Vec<RequantizeEffect> {
    if request.all_cells.is_empty() {
        return Vec::new();
    }
    let split = timing.is_split();
    let outcome = if request.cells.is_empty() {
        crate::recolor::RecolorOutcome::default()
    } else if request.moves_whole_rows() {
        let rows: BTreeSet<i64> = request.cells.iter().map(|(row, _)| *row).collect();
        recolor_rows(
            charts,
            track,
            chart_index,
            &rows,
            request.snap,
            bpm_cap,
            split,
        )
    } else {
        let selected: BTreeSet<(i64, usize)> = request.cells.iter().copied().collect();
        recolor_selected_notes(
            charts,
            track,
            chart_index,
            &selected,
            request.snap,
            bpm_cap,
            split,
        )
    };
    if outcome.regions.is_empty() {
        return vec![RequantizeEffect {
            snap: request.snap,
            lanes: request.lanes.clone(),
            cells: request.all_cells.clone(),
            whole_row: request.whole_row,
            regions: Vec::new(),
            mark_row: request.all_cells.iter().map(|(row, _)| *row).min().unwrap_or(0),
            split,
            recorded: true,
            anchor_before: 0,
            anchor_after: 0,
            baseline_bpm: 0.0,
            prior_markers: Vec::new(),
            prior_bpms: Vec::new(),
            prior_stops: Vec::new(),
            prior_split: None,
            span: (0, 0),
            span_before: Vec::new(),
            span_after: Vec::new(),
            operation,
        }];
    }
    match timing {
        RequantizeTiming::Song(stops) => {
            for stop in stops.iter_mut() {
                stop.row = apply_row_ops(stop.row, &outcome.ops);
            }
            track.replace_stops((*stops).clone());
        }
        RequantizeTiming::Split(split_timing) => {
            write_split_recolor(split_timing, track, &outcome.ops);
        }
    }
    let mark_row = outcome
        .regions
        .iter()
        .flat_map(|region| {
            region
                .moves
                .iter()
                .map(|(_, to)| *to)
                .chain(region.note_moves.iter().map(|(_, _, to)| *to))
        })
        .min()
        .unwrap_or(0);
    let effect = RequantizeEffect {
        snap: request.snap,
        lanes: request.lanes.clone(),
        cells: request.all_cells.clone(),
        whole_row: request.whole_row,
        regions: outcome.regions,
        mark_row,
        split,
        recorded: true,
        anchor_before: 0,
        anchor_after: 0,
        baseline_bpm: 0.0,
        prior_markers: Vec::new(),
        prior_bpms: Vec::new(),
        prior_stops: Vec::new(),
        prior_split: None,
        span: (0, 0),
        span_before: Vec::new(),
        span_after: Vec::new(),
        operation,
    };
    split_effect_into_timepoints(&effect, track)
}

fn spans_of(effect: &RequantizeEffect) -> Vec<(i64, i64)> {
    if !effect.regions.is_empty() {
        return effect
            .regions
            .iter()
            .map(|region| {
                (
                    region.anchor_before.min(region.shift_from),
                    region.anchor_after + region.inserted.max(0),
                )
            })
            .collect();
    }
    if effect.anchor_after > effect.anchor_before {
        vec![(effect.anchor_before, effect.anchor_after)]
    } else if effect.span.1 > effect.span.0 {
        vec![effect.span]
    } else {
        vec![(effect.mark_row, effect.mark_row.saturating_add(1))]
    }
}

/// Spans and beat-insert rows of one group, in an earlier group's frame.
struct GroupReach {
    spans: Vec<(i64, i64)>,
    inserts: Vec<i64>,
}

impl GroupReach {
    /// `frames` are the carriers applied between the reference frame and this
    /// group, oldest first; their inserted beats are taken back out.
    fn of(group: &[RequantizeEffect], frames: &[Vec<AppliedRegion>]) -> Self {
        let undo_inserts = |mut row: i64, regions: &[AppliedRegion]| {
            for region in regions.iter().rev() {
                if region.inserted <= 0 {
                    continue;
                }
                let lo = region.shift_from;
                let hi = lo + region.inserted;
                if row >= hi {
                    row -= region.inserted;
                } else if row >= lo {
                    row = lo;
                }
            }
            row
        };
        let back = |row: i64, own: &[AppliedRegion]| {
            let row = undo_inserts(row, own);
            frames
                .iter()
                .rev()
                .fold(row, |row, regions| undo_inserts(row, regions))
        };
        let mut spans = Vec::new();
        let mut inserts = Vec::new();
        for effect in group {
            // Cells are stored before this effect; each region is recorded
            // after the regions ahead of it in the same effect.
            spans.extend(effect.cells.iter().map(|&(row, _)| {
                let row = back(row, &[]);
                (row, row)
            }));
            if effect.regions.is_empty() {
                spans.extend(spans_of(effect).into_iter().map(|(start, end)| (back(start, &[]), back(end, &[]))));
            }
            for (index, region) in effect.regions.iter().enumerate() {
                let own = &effect.regions[..index];
                let start = region.anchor_before.min(region.shift_from);
                let end = region.anchor_after + region.inserted.max(0);
                spans.push((back(start, own), back(end, own)));
                if region.inserted > 0 {
                    inserts.push(back(region.shift_from, own));
                }
            }
        }
        Self { spans, inserts }
    }

    /// `later` touches `self`: their spans meet, or `later` inserted beats
    /// before `self` ends and so moved its markers.
    fn touched_by(&self, later: &GroupReach) -> bool {
        let meets = self.spans.iter().any(|left| {
            later
                .spans
                .iter()
                .any(|right| left.0 <= right.1 && right.0 <= left.1)
        });
        let end = self.spans.iter().map(|span| span.1).max().unwrap_or(0);
        meets || later.inserts.iter().any(|row| *row <= end)
    }
}

fn region_carrier(pieces: &[RequantizeEffect]) -> RequantizeEffect {
    pieces
        .iter()
        .find(|effect| effect_has_diff(effect))
        .cloned()
        .unwrap_or_else(|| pieces[0].clone())
}

/// Remove or edit the effect at `index`, restoring every other note's time.
/// Returns where the edited effect now sits in the chart's list, if it was kept.
pub fn requantize_rewrite(
    charts: &mut [Chart],
    chart_index: usize,
    track: &mut SyncTrack,
    timing: &mut RequantizeTiming<'_>,
    requantize: &mut [Vec<RequantizeEffect>],
    index: usize,
    keep: bool,
    new_snap: Option<u16>,
    new_lanes: Option<Vec<usize>>,
    bpm_cap: f64,
) -> Result<Option<usize>, RevertRefused> {
    let Some(effects) = requantize.get(chart_index) else {
        return Err(RevertRefused {
            message: "This requantize was detected from BPM changes and can't be removed without moving other notes.",
        });
    };
    if index >= effects.len() {
        return Err(RevertRefused {
            message: "This requantize was detected from BPM changes and can't be removed without moving other notes.",
        });
    }
    let saved_notes: Vec<_> = charts.iter().map(|chart| chart.notes.clone()).collect();
    let saved_markers = track.markers.clone();
    let saved_effects: Vec<Vec<RequantizeEffect>> = requantize.iter().cloned().collect();
    let saved_song_stops = match &timing {
        RequantizeTiming::Song(stops) => Some((*stops).clone()),
        RequantizeTiming::Split(_) => None,
    };
    let saved_split = match &timing {
        RequantizeTiming::Split(split) => Some((*split).clone()),
        RequantizeTiming::Song(_) => None,
    };
    let rollback = |charts: &mut [Chart],
                    track: &mut SyncTrack,
                    timing: &mut RequantizeTiming<'_>,
                    requantize: &mut [Vec<RequantizeEffect>]| {
        for (chart, notes) in charts.iter_mut().zip(&saved_notes) {
            chart.notes.clone_from(notes);
        }
        match timing {
            RequantizeTiming::Song(stops) => {
                if let Some(saved) = &saved_song_stops {
                    **stops = saved.clone();
                }
            }
            RequantizeTiming::Split(split) => {
                if let Some(saved) = &saved_split {
                    **split = saved.clone();
                }
            }
        }
        track.replace_markers(saved_markers.clone());
        push_track_timing(track, timing);
        for (effects, saved) in requantize.iter_mut().zip(&saved_effects) {
            effects.clone_from(saved);
        }
    };
    let target_operation = effects[index].operation;
    let target_indices: Vec<usize> = if target_operation == 0 {
        vec![index]
    } else {
        effects
            .iter()
            .enumerate()
            .filter(|(_, effect)| effect.operation == target_operation)
            .map(|(index, _)| index)
            .collect()
    };
    let first = *target_indices.iter().min().unwrap_or(&index);
    let edited = effects[index].clone();
    let all = requantize[chart_index].clone();
    let mut before = Vec::new();
    let mut target = Vec::new();
    let mut later = Vec::new();
    for (piece_index, effect) in all.into_iter().enumerate() {
        if target_indices.contains(&piece_index) {
            target.push(effect);
        } else if piece_index < first {
            before.push(effect);
        } else {
            later.push(effect);
        }
    }
    let old_regions = region_carrier(&target).regions.clone();
    let mut later_groups: Vec<Vec<RequantizeEffect>> = Vec::new();
    for effect in later {
        let same = effect.operation != 0
            && later_groups
                .last()
                .is_some_and(|group: &Vec<RequantizeEffect>| group[0].operation == effect.operation);
        if same {
            later_groups.last_mut().unwrap().push(effect);
        } else {
            later_groups.push(vec![effect]);
        }
    }
    let later_carriers: Vec<Vec<AppliedRegion>> = later_groups
        .iter()
        .map(|group| region_carrier(group).regions)
        .collect();
    // A later group that leans on the markers of a replayed group has to be
    // replayed too, or it would end up ahead of the effect it depends on.
    // Everything is compared in the frame before the target.
    let target_reach = GroupReach::of(&target, &[]);
    let reaches: Vec<GroupReach> = later_groups
        .iter()
        .enumerate()
        .map(|(group_index, group)| {
            let mut frames = vec![old_regions.clone()];
            frames.extend(later_carriers[..group_index].iter().cloned());
            GroupReach::of(group, &frames)
        })
        .collect();
    let mut replays: Vec<bool> = Vec::with_capacity(later_groups.len());
    for (group_index, group) in later_groups.iter().enumerate() {
        let reach = &reaches[group_index];
        let touches = target_reach.touched_by(reach)
            || (0..group_index).any(|earlier| replays[earlier] && reaches[earlier].touched_by(reach));
        replays.push(touches && group.iter().all(|effect| effect.recorded));
    }
    // Where a cell sits now: through its own effect, then every group applied
    // after it. Cells that get requantized again are not held to their time.
    let now_at = |effect: &RequantizeEffect, row: i64, lane: usize, after: usize| {
        let row = current_cell(effect, row, lane);
        later_carriers[after..]
            .iter()
            .fold(row, |row, regions| forward_cell(regions, row, lane))
    };
    let mut target_cells: BTreeSet<(i64, usize)> = target
        .iter()
        .flat_map(|effect| active_cells(effect).map(|(row, lane)| (now_at(effect, row, lane, 0), lane)))
        .collect();
    if keep {
        let lanes = new_lanes.as_ref().unwrap_or(&edited.lanes);
        target_cells.extend(
            edited
                .cells
                .iter()
                .filter(|(_, lane)| lanes.contains(lane))
                .map(|&(row, lane)| (now_at(&edited, row, lane, 0), lane)),
        );
    }
    for (group_index, group) in later_groups.iter().enumerate() {
        if !replays[group_index] {
            continue;
        }
        for effect in group {
            target_cells.extend(
                active_cells(effect).map(|(row, lane)| (now_at(effect, row, lane, group_index + 1), lane)),
            );
        }
    }
    let mut watched = Vec::new();
    for (chart_i, chart) in charts.iter().enumerate() {
        if timing.is_split() && chart_i != chart_index {
            continue;
        }
        if !timing.is_split() && chart.split_timing.is_some() {
            continue;
        }
        for (row, notes) in &chart.notes {
            for (lane, note) in notes.iter().enumerate() {
                if note.kind == crate::model::NoteKind::Empty {
                    continue;
                }
                if chart_i == chart_index && target_cells.contains(&(*row, lane)) {
                    continue;
                }
                watched.push((
                    chart_i,
                    *row,
                    lane,
                    track.sample_at_position(*row as f64),
                ));
            }
        }
    }

    let mut replay_later = Vec::new();
    // Newest first, so each revert sees the clock it was applied on.
    for (group_index, group) in later_groups.iter().enumerate().rev() {
        if replays[group_index] {
            let carrier = region_carrier(group);
            if let Err(err) = revert_effect(charts, chart_index, track, timing, requantize, &carrier) {
                rollback(charts, track, timing, requantize);
                return Err(err);
            }
            replay_later.push((group_index, group.clone()));
        }
    }
    replay_later.reverse();
    let carrier = region_carrier(&target);
    if let Err(err) = revert_effect(charts, chart_index, track, timing, requantize, &carrier) {
        rollback(charts, track, timing, requantize);
        return Err(err);
    }
    // Staying groups keep their order but move ahead of everything replayed,
    // so drop the beats the old target and any earlier replayed group added.
    let mut staying: Vec<RequantizeEffect> = Vec::new();
    let mut staying_carriers: Vec<Vec<AppliedRegion>> = Vec::new();
    for (group_index, group) in later_groups.iter().enumerate() {
        if replays[group_index] {
            continue;
        }
        let mut group = group.clone();
        for earlier in (0..group_index).rev().filter(|earlier| replays[*earlier]) {
            shift_staying(&mut group, &later_carriers[earlier], false);
        }
        shift_staying(&mut group, &old_regions, false);
        staying_carriers.push(region_carrier(&group).regions);
        staying.extend(group);
    }
    let earlier = before;
    // Rows move between frames: a cell recorded after the first `upto` later
    // groups goes back to the frame before the target, then forward through
    // the staying groups and whatever has been reapplied since.
    let to_base = |row: i64, lane: Option<usize>, upto: usize| {
        let invert = |row: i64, regions: &[AppliedRegion]| match lane {
            Some(lane) => invert_regions_cell(row, lane, regions).unwrap_or(row),
            None => invert_regions_row(row, regions).unwrap_or(row),
        };
        let row = later_carriers[..upto]
            .iter()
            .rev()
            .fold(row, |row, regions| invert(row, regions));
        invert(row, &old_regions)
    };
    let from_base = |row: i64, lane: Option<usize>, applied: &[&[AppliedRegion]]| {
        let forward = |row: i64, regions: &[AppliedRegion]| match lane {
            Some(lane) => forward_cell(regions, row, lane),
            None => map_row_forward(row, regions),
        };
        let row = staying_carriers
            .iter()
            .fold(row, |row, regions| forward(row, regions));
        applied.iter().fold(row, |row, regions| forward(row, regions))
    };

    let edited_pos = target_indices
        .iter()
        .position(|piece_index| *piece_index == index)
        .unwrap_or(0);
    let mut requests = Vec::new();
    let mut sibling_cells: Vec<(i64, usize)> = Vec::new();
    let mut sibling_all: Vec<(i64, usize)> = Vec::new();
    let mut sibling_lanes = Vec::new();
    let sibling_snap = target
        .iter()
        .enumerate()
        .find(|(pos, _)| *pos != edited_pos)
        .map(|(_, piece)| piece.snap)
        .unwrap_or(edited.snap);
    let sibling_whole = target
        .iter()
        .enumerate()
        .find(|(pos, _)| *pos != edited_pos)
        .map(|(_, piece)| piece.whole_row)
        .unwrap_or(edited.whole_row);
    for (pos, piece) in target.iter().enumerate() {
        if pos == edited_pos {
            continue;
        }
        sibling_cells.extend(active_cells(piece));
        sibling_all.extend(piece.cells.iter().copied());
        sibling_lanes.extend(piece.lanes.iter().copied());
    }
    // Only columns this effect has notes in can be switched on.
    let lanes: Vec<usize> = match &new_lanes {
        Some(lanes) => {
            let mut lanes: Vec<usize> = lanes
                .iter()
                .copied()
                .filter(|lane| edited.cells.iter().any(|(_, cell_lane)| cell_lane == lane))
                .collect();
            lanes.sort_unstable();
            lanes.dedup();
            lanes
        }
        None => edited.lanes.clone(),
    };
    let snap = new_snap.unwrap_or(edited.snap);
    let edited_active = edited.cells.iter().copied().filter(|(_, lane)| lanes.contains(lane));
    // A column change stays on its own tag; merging would let the siblings'
    // columns switch this tag's columns back on.
    let lanes_kept = {
        let mut current = edited.lanes.clone();
        current.sort_unstable();
        current == lanes
    };
    if keep && snap == sibling_snap && lanes_kept {
        let mut all_cells = sibling_all;
        all_cells.extend(edited.cells.iter().copied());
        let mut chosen = lanes.clone();
        chosen.extend(sibling_lanes.iter().copied());
        let mut request = ApplyRequest::new(all_cells, chosen, snap, edited.whole_row && sibling_whole);
        let mut cells = sibling_cells;
        cells.extend(edited_active);
        cells.sort_unstable();
        cells.dedup();
        request.cells = cells;
        requests.push(request);
    } else {
        if !sibling_all.is_empty() {
            let mut request = ApplyRequest::new(sibling_all, sibling_lanes, sibling_snap, sibling_whole);
            sibling_cells.sort_unstable();
            sibling_cells.dedup();
            request.cells = sibling_cells;
            requests.push(request);
        }
        if keep {
            let mut request = ApplyRequest::new(edited.cells.clone(), lanes.clone(), snap, edited.whole_row);
            request.cells = edited_active.collect();
            requests.push(request);
        }
    }
    let edited_request = keep.then(|| requests.len().saturating_sub(1));
    let mut edited_operation = None;
    let mut edited_cells: Vec<(i64, usize)> = Vec::new();
    let mut replayed = Vec::new();
    let mut target_regions: Vec<AppliedRegion> = Vec::new();
    let mut later_regions: Vec<AppliedRegion> = Vec::new();
    let mut next_id = next_operation_id(requantize);
    for (request_index, request) in requests.iter().enumerate() {
        if edited_request == Some(request_index) {
            edited_operation = Some(next_id);
        }
        let request = request.relocated(|row, lane| from_base(row, Some(lane), &[&target_regions]));
        if edited_request == Some(request_index) {
            edited_cells = edited
                .cells
                .iter()
                .map(|&(row, lane)| (from_base(row, Some(lane), &[&target_regions]), lane))
                .collect();
        }
        let mut pieces = apply_request(
            charts,
            chart_index,
            track,
            timing,
            &request,
            bpm_cap,
            next_id,
        );
        for piece in &mut pieces {
            piece.operation = next_id;
        }
        if let Some(piece) = pieces.iter().find(|piece| effect_has_diff(piece)) {
            target_regions.extend(piece.regions.clone());
        }
        next_id = next_id.saturating_add(1);
        shift_staying(
            &mut staying,
            &pieces
                .first()
                .map(|piece| piece.regions.clone())
                .unwrap_or_default(),
            true,
        );
        replayed.extend(pieces);
    }
    for (group_index, group) in &replay_later {
        let group_index = *group_index;
        let id = next_operation_id(requantize).max(replayed.iter().map(|effect| effect.operation).max().unwrap_or(0).saturating_add(1));
        let mut by_snap: Vec<ApplyRequest> = Vec::new();
        for piece in group {
            if piece.cells.is_empty() {
                continue;
            }
            if let Some(existing) = by_snap.iter_mut().find(|request| request.snap == piece.snap && request.whole_row == piece.whole_row) {
                existing.cells.extend(active_cells(piece));
                existing.all_cells.extend(piece.cells.iter().copied());
                existing.lanes.extend(piece.lanes.iter().copied());
            } else {
                let mut request = ApplyRequest::new(piece.cells.clone(), piece.lanes.clone(), piece.snap, piece.whole_row);
                request.cells = active_cells(piece).collect();
                by_snap.push(request);
            }
        }
        for request in &mut by_snap {
            request.cells.sort_unstable();
            request.cells.dedup();
            request.all_cells.sort_unstable();
            request.all_cells.dedup();
            request.lanes.sort_unstable();
            request.lanes.dedup();
            let request = request.relocated(|row, lane| {
                let base = to_base(row, Some(lane), group_index);
                from_base(base, Some(lane), &[&target_regions, &later_regions])
            });
            let mut pieces = apply_request(charts, chart_index, track, timing, &request, bpm_cap, id);
            for piece in &mut pieces {
                piece.operation = id;
            }
            if let Some(piece) = pieces.iter().find(|piece| effect_has_diff(piece)) {
                later_regions.extend(piece.regions.clone());
            }
            shift_staying(&mut staying, &pieces.first().map(|piece| piece.regions.clone()).unwrap_or_default(), true);
            replayed.extend(pieces);
        }
    }

    for (chart_i, row, lane, sample) in &watched {
        // Single-note moves only ever touch the edited chart.
        let lane = (*chart_i == chart_index).then_some(*lane);
        let base = to_base(*row, lane, later_carriers.len());
        let expected = from_base(base, lane, &[&target_regions, &later_regions]);
        let now = track.sample_at_position(expected as f64);
        if (now - sample).abs() > 1 {
            rollback(charts, track, timing, requantize);
            return Err(RevertRefused {
                message: "Couldn't remove this requantize without changing other notes' timing; nothing was changed.",
            });
        }
    }
    if !markers_strictly_ordered(&track.markers) {
        rollback(charts, track, timing, requantize);
        return Err(RevertRefused {
            message: "Couldn't remove this requantize without changing other notes' timing; nothing was changed.",
        });
    }
    write_back_bpms(track, timing);
    let mut rebuilt = earlier;
    rebuilt.extend(staying);
    rebuilt.extend(replayed);
    let edited_index = edited_operation.and_then(|operation| {
        let pieces = || {
            rebuilt
                .iter()
                .enumerate()
                .filter(move |(_, effect)| effect.operation == operation)
        };
        pieces()
            .find(|(_, effect)| effect.cells.iter().any(|cell| edited_cells.contains(cell)))
            .or_else(|| pieces().next())
            .map(|(index, _)| index)
    });
    refresh_mark_rows(&mut rebuilt);
    requantize[chart_index] = rebuilt;
    Ok(edited_index)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use super::*;
    use crate::assets::quantization_for_row;
    use crate::model::{
        BpmSegment, Chart, DelaySegment, FakeRegion, LabelSegment, Note, NoteKind, ScrollSegment,
        SpeedSegment, SplitTiming, StopSegment, WarpSegment, ROWS_PER_BEAT,
    };
    use crate::recolor::{
        apply_requantize_records, effect_mark_row, encode_requantize, extend_span_to_markers,
        map_row_inverse, markers_in_span, nudge_effect, recolor_rows, shift_effect_rows,
        span_from_regions, split_effect_into_timepoints, sync_track_from_split, write_split_recolor,
        DEFAULT_BPM_CAP,
    };

    const RATE: u32 = 48_000;

    fn tap(row: i64) -> (i64, Vec<Note>) {
        let mut notes = vec![Note::default(); 4];
        notes[0] = Note {
            kind: NoteKind::Tap,
            player: 0,
        };
        (row, notes)
    }

    fn chart_with(rows: &[i64]) -> Chart {
        Chart {
            step_type: "dance-single".to_owned(),
            notes: rows.iter().copied().map(tap).collect(),
            measure_rows: vec![4],
            ..Chart::default()
        }
    }

    fn stop(row: i64, seconds: f64) -> StopSegment {
        StopSegment {
            row,
            seconds,
            collapsed_rows: 0,
        }
    }

    struct Clock {
        charts: Vec<Chart>,
        track: SyncTrack,
        stops: Vec<StopSegment>,
        requantize: Vec<Vec<RequantizeEffect>>,
    }

    fn ageha_shaped() -> Clock {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut rows = Vec::new();
        for beat_index in 10..50 {
            let base = beat(beat_index);
            rows.push(base + 12);
            rows.push(base + 24);
            rows.push(base + 36);
        }
        let mut charts = vec![chart_with(&rows)];
        let mut other = chart_with(&[beat(20)]);
        other.split_timing = Some(SplitTiming {
            bpms: vec![
                BpmSegment { row: 0, bpm: 90.0 },
                BpmSegment { row: beat(55), bpm: 180.0 },
            ],
            stops: vec![stop(beat(30), 1.0)],
            delays: vec![DelaySegment { row: beat(32), seconds: 0.25 }],
            warps: vec![WarpSegment { row: beat(34), length_rows: 48 }],
            fakes: vec![FakeRegion { row: beat(36), length_rows: 48 }],
            scrolls: vec![ScrollSegment { row: beat(38), ratio: 0.5 }],
            speeds: vec![SpeedSegment { row: beat(40), ..SpeedSegment::default() }],
            labels: vec![LabelSegment { row: beat(42), text: "later".to_owned() }],
            offset_seconds: 0.0,
        });
        charts.push(other);
        let stops = vec![
            stop(beat(4), 3.0),
            stop(beat(60), 0.167),
            stop(beat(61), 0.167),
            stop(beat(70), 2.0),
        ];
        let song = crate::model::Song {
            bpms: vec![
                BpmSegment { row: 0, bpm: 90.0 },
                BpmSegment { row: beat(55), bpm: 180.0 },
            ],
            stops: stops.clone(),
            ..crate::model::Song::default()
        };
        let track = SyncTrack::from_song(&song, RATE, RATE as i64 * 120);
        Clock {
            charts,
            track,
            stops,
            requantize: vec![Vec::new(), Vec::new()],
        }
    }

    fn marker_pairs(track: &SyncTrack) -> Vec<(i64, i64)> {
        track.markers.iter().map(|marker| (marker.position_48, marker.sample)).collect()
    }

    fn note_samples(track: &SyncTrack, chart: &Chart) -> BTreeMap<i64, i64> {
        chart.notes.keys().map(|row| (*row, track.sample_at_position(*row as f64))).collect()
    }

    fn assert_clock(clock: &Clock, charts: &[Chart], track: &SyncTrack, stops: &[StopSegment]) {
        assert!(markers_strictly_ordered(&track.markers));
        assert_eq!(marker_pairs(track), marker_pairs(&clock.track));
        assert_eq!(stops, clock.stops.as_slice());
        assert_eq!(track.timing_segments(), clock.track.timing_segments());
        for (chart, original) in charts.iter().zip(&clock.charts) {
            assert_eq!(chart.notes, original.notes);
            assert_eq!(note_samples(track, chart), note_samples(&clock.track, original));
        }
    }

    fn cells_of(chart: &Chart, rows: &BTreeSet<i64>) -> Vec<(i64, usize)> {
        let mut cells = Vec::new();
        for row in rows {
            let Some(notes) = chart.notes.get(row) else { continue };
            for (lane, note) in notes.iter().enumerate() {
                if note.kind != NoteKind::Empty {
                    cells.push((*row, lane));
                }
            }
        }
        cells
    }

    fn push_effect(clock: &mut Clock, chart_index: usize, snap: u16, cells: Vec<(i64, usize)>, outcome: &crate::recolor::RecolorOutcome) {
        let Some(mark_row) = effect_mark_row(&outcome.regions) else { return };
        let mut lanes: Vec<usize> = cells.iter().map(|(_, lane)| *lane).collect();
        lanes.sort_unstable();
        lanes.dedup();
        let operation = next_operation_id(&clock.requantize);
        let effect = RequantizeEffect {
            snap,
            lanes,
            cells,
            whole_row: true,
            regions: outcome.regions.clone(),
            mark_row,
            split: false,
            recorded: true,
            anchor_before: 0,
            anchor_after: 0,
            baseline_bpm: 0.0,
            prior_markers: Vec::new(),
            prior_bpms: Vec::new(),
            prior_stops: Vec::new(),
            prior_split: None,
            span: (0, 0),
            span_before: Vec::new(),
            span_after: Vec::new(),
            operation,
        };
        for earlier in &mut clock.requantize[chart_index] {
            nudge_effect(earlier, &outcome.regions);
        }
        clock.requantize[chart_index].extend(split_effect_into_timepoints(&effect, &clock.track));
        refresh_mark_rows(&mut clock.requantize[chart_index]);
    }

    fn apply_rows(clock: &mut Clock, rows: &BTreeSet<i64>, snap: u16) -> Option<(bool, bool)> {
        let cells = cells_of(&clock.charts[0], rows);
        let outcome = recolor_rows(&mut clock.charts, &mut clock.track, 0, rows, snap, DEFAULT_BPM_CAP, false);
        if outcome.regions.is_empty() {
            return None;
        }
        let inserted = outcome.regions.iter().any(|region| region.inserted > 0);
        let moved_earlier = outcome
            .regions
            .iter()
            .any(|region| region.moves.iter().any(|(from, to)| to < from));
        for stop in &mut clock.stops {
            stop.row = apply_row_ops(stop.row, &outcome.ops);
        }
        clock.track.replace_stops(clock.stops.clone());
        push_effect(clock, 0, snap, cells, &outcome);
        Some((inserted, moved_earlier))
    }

    fn delete_at(clock: &mut Clock, index: usize) -> Result<(), RevertRefused> {
        requantize_rewrite(
            &mut clock.charts,
            0,
            &mut clock.track,
            &mut RequantizeTiming::Song(&mut clock.stops),
            &mut clock.requantize,
            index,
            false,
            None,
            None,
            DEFAULT_BPM_CAP,
        )
        .map(|_| ())
    }

    #[test]
    fn single_note_round_trip_keeps_every_other_time() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut inserted = 0;
        let mut moved_earlier = 0;
        let mut cases = 0;
        {
            let row = beat(15) + 36;
            let mut start = ageha_shaped();
            start.charts[0].notes.remove(&(beat(15) + 12));
            start.charts[0].notes.remove(&(beat(15) + 24));
            let mut clock = ageha_shaped();
            clock.charts[0].notes.remove(&(beat(15) + 12));
            clock.charts[0].notes.remove(&(beat(15) + 24));
            let (did_insert, did_move_earlier) = apply_rows(&mut clock, &BTreeSet::from([row]), 8).expect("sparse 16th should requantize");
            if did_insert {
                inserted += 1;
            }
            assert!(did_move_earlier, "a 16th with an open beat should move earlier");
            moved_earlier += 1;
            delete_at(&mut clock, 0).unwrap();
            assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
        }
        for beat_index in 10..50 {
            for offset in [12, 24, 36] {
                let row = beat(beat_index) + offset;
                for snap in [4, 8] {
                    let start = ageha_shaped();
                    let split_notes = start.charts[1].notes.clone();
                    let mut clock = ageha_shaped();
                    let before_row = clock.charts[0].notes.contains_key(&row);
                    assert!(before_row);
                    let Some((did_insert, did_move_earlier)) = apply_rows(&mut clock, &BTreeSet::from([row]), snap) else {
                        continue;
                    };
                    cases += 1;
                    assert_eq!(clock.charts[1].notes, split_notes);
                    if did_insert {
                        inserted += 1;
                    }
                    if did_move_earlier {
                        moved_earlier += 1;
                    }
                    assert!(markers_strictly_ordered(&clock.track.markers), "snap {snap} row {row}");
                    let piece_count = clock.requantize[0].len();
                    for _ in 0..piece_count {
                        delete_at(&mut clock, 0).unwrap_or_else(|err| panic!("{} at row {row} snap {snap}", err.message));
                        assert!(markers_strictly_ordered(&clock.track.markers));
                    }
                    assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
                    assert!(clock.requantize[0].is_empty());
                }
            }
        }
        assert!(cases > 40, "expected the sweep to requantize, got {cases}");
        assert!(inserted > 0, "expected a requantize that inserts a beat");
        assert!(moved_earlier > 0, "expected a note to land on an earlier row");
    }

    const SNAPS: [u16; 10] = [4, 8, 12, 16, 24, 32, 48, 64, 96, 192];

    fn apply_cells(clock: &mut Clock, cells: &[(i64, usize)], snap: u16) -> bool {
        let selected: BTreeSet<(i64, usize)> = cells.iter().copied().collect();
        let outcome = crate::recolor::recolor_selected_notes(&mut clock.charts, &mut clock.track, 0, &selected, snap, DEFAULT_BPM_CAP, false);
        if outcome.regions.is_empty() {
            return false;
        }
        for stop in &mut clock.stops {
            stop.row = apply_row_ops(stop.row, &outcome.ops);
        }
        clock.track.replace_stops(clock.stops.clone());
        let before = clock.requantize[0].len();
        push_effect(clock, 0, snap, cells.to_vec(), &outcome);
        for effect in &mut clock.requantize[0][before..] {
            effect.whole_row = false;
        }
        true
    }

    fn rewrite_at(clock: &mut Clock, index: usize, snap: Option<u16>, lanes: Option<Vec<usize>>) -> Result<Option<usize>, RevertRefused> {
        requantize_rewrite(
            &mut clock.charts,
            0,
            &mut clock.track,
            &mut RequantizeTiming::Song(&mut clock.stops),
            &mut clock.requantize,
            index,
            true,
            snap,
            lanes,
            DEFAULT_BPM_CAP,
        )
    }

    fn chord_clock(row: i64) -> Clock {
        let mut clock = ageha_shaped();
        for note in clock.charts[0].notes.get_mut(&row).unwrap().iter_mut() {
            *note = Note { kind: NoteKind::Tap, player: 0 };
        }
        clock
    }

    /// Times of every note that is not in `skip`, by lane.
    fn lane_samples(clock: &Clock, skip: &BTreeSet<(i64, usize)>) -> BTreeSet<(i64, usize)> {
        let mut out = BTreeSet::new();
        for (row, notes) in &clock.charts[0].notes {
            for (lane, note) in notes.iter().enumerate() {
                if note.kind != NoteKind::Empty && !skip.contains(&(*row, lane)) {
                    out.insert((clock.track.sample_at_position(*row as f64), lane));
                }
            }
        }
        out
    }

    fn head_count(clock: &Clock) -> usize {
        clock.charts[0]
            .notes
            .values()
            .flat_map(|notes| notes.iter())
            .filter(|note| note.kind != NoteKind::Empty)
            .count()
    }

    /// Where each effect's enabled cells are drawn now: through its own
    /// regions, then through every operation stored after it.
    fn effect_cells_now(clock: &Clock) -> BTreeSet<(i64, usize)> {
        cells_now(clock, None)
    }

    /// Like [`effect_cells_now`], plus switched-off cells of the effect at `all_of`.
    fn cells_now(clock: &Clock, all_of: Option<usize>) -> BTreeSet<(i64, usize)> {
        let effects = &clock.requantize[0];
        let mut out = BTreeSet::new();
        for (index, effect) in effects.iter().enumerate() {
            let mut seen = BTreeSet::from([effect.operation]);
            let later: Vec<&RequantizeEffect> = effects[index + 1..]
                .iter()
                .filter(|later| seen.insert(later.operation) || later.operation == 0)
                .collect();
            let cells: Vec<(i64, usize)> = if all_of == Some(index) {
                effect.cells.clone()
            } else {
                active_cells(effect).collect()
            };
            for (row, lane) in cells {
                let mut row = current_cell(effect, row, lane);
                for later in &later {
                    let carrier = region_carrier(&effects.iter().filter(|other| other.operation == later.operation).cloned().collect::<Vec<_>>());
                    row = forward_cell(&carrier.regions, row, lane);
                }
                out.insert((row, lane));
            }
        }
        out
    }

    /// Every tag is drawn at the time of one of its own notes.
    fn assert_marks_on_own_notes(clock: &Clock, context: &str) {
        let effects = &clock.requantize[0];
        for (index, effect) in effects.iter().enumerate() {
            let mut seen = BTreeSet::from([effect.operation]);
            let carriers: Vec<RequantizeEffect> = effects[index + 1..]
                .iter()
                .filter(|later| seen.insert(later.operation) || later.operation == 0)
                .map(|later| region_carrier(&effects.iter().filter(|other| other.operation == later.operation).cloned().collect::<Vec<_>>()).clone())
                .collect();
            let cells: Vec<(i64, usize)> = if active_cells(effect).next().is_some() {
                active_cells(effect).collect()
            } else {
                effect.cells.clone()
            };
            let samples: Vec<i64> = cells
                .iter()
                .map(|&(row, lane)| {
                    let row = carriers.iter().fold(current_cell(effect, row, lane), |row, carrier| forward_cell(&carrier.regions, row, lane));
                    clock.track.sample_at_position(row as f64)
                })
                .collect();
            let mark = clock.track.sample_at_position(effect.mark_row as f64);
            assert!(
                samples.iter().any(|sample| (sample - mark).abs() <= 1),
                "{context}: tag {index} (row {}, lanes {:?}, cells {:?}) is not on any of its notes",
                effect.mark_row,
                effect.lanes,
                effect.cells
            );
        }
    }

    fn assert_others_kept(before: &BTreeSet<(i64, usize)>, clock: &Clock, context: &str) {
        let now = lane_samples(clock, &effect_cells_now(clock));
        for (sample, lane) in before {
            assert!(
                now.iter().any(|(kept, kept_lane)| kept_lane == lane && (kept - sample).abs() <= 1),
                "{context}: a note outside the requantize moved (lane {lane} at {sample})"
            );
        }
    }

    #[test]
    fn switching_the_snap_of_a_requantize_keeps_other_notes_and_reverts() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut edits = 0;
        for row in [beat(15) + 12, beat(20) + 24, beat(33) + 36] {
            for whole_row in [true, false] {
                for first in SNAPS {
                    let start = chord_clock(row);
                    let mut clock = chord_clock(row);
                    let cells: Vec<(i64, usize)> = (0..4).map(|lane| (row, lane)).collect();
                    let applied = if whole_row {
                        apply_rows(&mut clock, &BTreeSet::from([row]), first).is_some()
                    } else {
                        apply_cells(&mut clock, &cells, first)
                    };
                    if !applied {
                        continue;
                    }
                    let outside: BTreeSet<(i64, usize)> = cells.iter().copied().collect();
                    let others = lane_samples(&start, &outside);
                    for next in SNAPS {
                        let context = format!("row {row} whole {whole_row} {first} -> {next}");
                        if clock.requantize[0].is_empty() {
                            break;
                        }
                        let index = clock.requantize[0].len() - 1;
                        rewrite_at(&mut clock, index, Some(next), None).unwrap_or_else(|err| panic!("{context}: {}", err.message));
                        edits += 1;
                        assert!(markers_strictly_ordered(&clock.track.markers), "{context}");
                        assert_others_kept(&others, &clock, &context);
                        for effect in &clock.requantize[0] {
                            assert_eq!(effect.snap, next, "{context}: the tag should show the new snap");
                        }
                    }
                    while !clock.requantize[0].is_empty() {
                        delete_at(&mut clock, 0).unwrap_or_else(|err| panic!("row {row} delete: {}", err.message));
                    }
                    assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
                }
            }
        }
        assert!(edits > 100, "expected the sweep to edit, got {edits}");
    }

    #[test]
    fn editing_each_tag_of_a_multi_note_requantize_follows_the_tag() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let selections: Vec<BTreeSet<i64>> = vec![
            BTreeSet::from([beat(20) + 12, beat(20) + 24, beat(20) + 36]),
            BTreeSet::from([beat(20) + 12, beat(20) + 36, beat(21) + 24, beat(22) + 12]),
            (20..24).flat_map(|n| [beat(n) + 12, beat(n) + 24, beat(n) + 36]).collect(),
        ];
        let mut edits = 0;
        for rows in &selections {
            for whole_row in [true, false] {
                for first in [4, 8, 16] {
                    let start = ageha_shaped();
                    let mut clock = ageha_shaped();
                    let cells = cells_of(&clock.charts[0], rows);
                    let applied = if whole_row {
                        apply_rows(&mut clock, rows, first).is_some()
                    } else {
                        apply_cells(&mut clock, &cells, first)
                    };
                    if !applied {
                        continue;
                    }
                    assert_eq!(head_count(&clock), head_count(&start), "rows {rows:?} whole {whole_row} {first}: the apply lost a note");
                    let others = lane_samples(&start, &cells.iter().copied().collect());
                    for next in [12, 4, 24, 8, 192, 16] {
                        let count = clock.requantize[0].len();
                        for slot in 0..count {
                            let context = format!("rows {rows:?} whole {whole_row} {first} -> {next} slot {slot}");
                            let Some(target) = clock.requantize[0].get(slot) else { break };
                            if target.snap == next {
                                continue;
                            }
                            let result = rewrite_at(&mut clock, slot, Some(next), None);
                            let index = result
                                .unwrap_or_else(|err| panic!("{context}: {}", err.message))
                                .expect("an edited requantize stays in the list");
                            edits += 1;
                            assert_eq!(clock.requantize[0][index].snap, next, "{context}: the window should follow the edited tag");
                            assert_eq!(head_count(&clock), head_count(&start), "{context}: a note was lost");
                            assert!(markers_strictly_ordered(&clock.track.markers), "{context}");
                            assert_others_kept(&others, &clock, &context);
                            assert_marks_on_own_notes(&clock, &context);
                        }
                    }
                    while !clock.requantize[0].is_empty() {
                        let last = clock.requantize[0].len() - 1;
                        delete_at(&mut clock, last).unwrap_or_else(|err| panic!("rows {rows:?} whole {whole_row} delete: {}", err.message));
                        assert_eq!(head_count(&clock), head_count(&start), "rows {rows:?} whole {whole_row} {first}: a delete lost a note");
                    }
                    assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
                }
            }
        }
        assert!(edits > 50, "expected the sweep to edit, got {edits}");
    }

    #[test]
    fn random_requantize_sessions_keep_every_other_time_and_fully_revert() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut seed: u64 = 0x5eed_1234_abcd_0001;
        let mut next = move |bound: usize| {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            ((seed >> 33) as usize) % bound.max(1)
        };
        let mut steps = 0;
        for session in 0..48 {
            let mut start = ageha_shaped();
            for beat_index in [14, 22, 30, 38] {
                let row = beat(beat_index) + 24;
                for note in start.charts[0].notes.get_mut(&row).unwrap().iter_mut() {
                    *note = Note { kind: NoteKind::Tap, player: 0 };
                }
            }
            let mut clock = Clock {
                charts: start.charts.clone(),
                track: start.track.clone(),
                stops: start.stops.clone(),
                requantize: start.requantize.clone(),
            };
            for _ in 0..12 {
                let context = format!("session {session} step {steps}");
                let effects = clock.requantize[0].len();
                let action = if effects == 0 { 0 } else { next(4) };
                match action {
                    0 => {
                        let first = 12 + next(30) as i64;
                        let span = 1 + next(3) as i64;
                        let rows: BTreeSet<i64> = clock.charts[0]
                            .notes
                            .keys()
                            .copied()
                            .filter(|row| *row >= beat(first) && *row < beat(first + span))
                            .filter(|row| !effect_cells_now(&clock).iter().any(|(cell, _)| cell == row))
                            .collect();
                        if rows.is_empty() {
                            continue;
                        }
                        let snap = SNAPS[next(4)];
                        let cells = cells_of(&clock.charts[0], &rows);
                        if next(2) == 0 {
                            apply_rows(&mut clock, &rows, snap);
                        } else {
                            apply_cells(&mut clock, &cells, snap);
                        }
                    }
                    1 => {
                        let slot = next(effects);
                        let snap = SNAPS[next(SNAPS.len())];
                        let before = lane_samples(&clock, &effect_cells_now(&clock));
                        let index = rewrite_at(&mut clock, slot, Some(snap), None)
                            .unwrap_or_else(|err| panic!("{context} snap {snap} slot {slot}: {}", err.message))
                            .expect("an edited requantize stays listed");
                        assert_eq!(clock.requantize[0][index].snap, snap, "{context}");
                        assert_others_kept(&before, &clock, &context);
                    }
                    2 => {
                        let slot = next(effects);
                        let lanes: Vec<usize> = (0..4).filter(|_| next(3) > 0).collect();
                        let before = lane_samples(&clock, &cells_now(&clock, Some(slot)));
                        let covered: BTreeSet<usize> = clock.requantize[0][slot].cells.iter().map(|(_, lane)| *lane).collect();
                        let index = rewrite_at(&mut clock, slot, None, Some(lanes.clone()))
                            .unwrap_or_else(|err| panic!("{context} lanes {lanes:?} slot {slot}: {}", err.message))
                            .expect("an edited requantize stays listed");
                        let shown: BTreeSet<usize> = clock.requantize[0][index].lanes.iter().copied().collect();
                        let wanted: BTreeSet<usize> = lanes.iter().copied().filter(|lane| covered.contains(lane)).collect();
                        assert_eq!(shown, wanted, "{context}: the window should show the columns that were kept");
                        assert_others_kept(&before, &clock, &context);
                    }
                    _ => {
                        let slot = next(effects);
                        let before = lane_samples(&clock, &effect_cells_now(&clock));
                        delete_at(&mut clock, slot).unwrap_or_else(|err| panic!("{context} delete slot {slot}: {}", err.message));
                        assert_others_kept(&before, &clock, &context);
                    }
                }
                steps += 1;
                assert_marks_on_own_notes(&clock, &context);
                assert!(markers_strictly_ordered(&clock.track.markers), "{context}");
                assert_eq!(head_count(&clock), head_count(&start), "{context}: a note was lost");
            }
            while !clock.requantize[0].is_empty() {
                let slot = next(clock.requantize[0].len());
                delete_at(&mut clock, slot).unwrap_or_else(|err| panic!("session {session} final delete: {}", err.message));
            }
            assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
        }
        assert!(steps > 150, "expected the sessions to run, got {steps}");
    }

    #[test]
    fn a_chord_note_beside_another_difficultys_requantize_applies_edits_and_reverts() {
        let row = 20 * ROWS_PER_BEAT + 24;
        for (other_snap, snap, next) in [(32, 64, 48), (32, 48, 192), (64, 96, 192), (48, 64, 96), (32, 32, 64)] {
            let mut start = chord_clock(row);
            let mut shared = chart_with(&[0, row, 60 * ROWS_PER_BEAT]);
            for note in shared.notes.get_mut(&row).unwrap().iter_mut() {
                *note = Note { kind: NoteKind::Tap, player: 0 };
            }
            start.charts.push(shared);
            let outcome = crate::recolor::recolor_selected_notes(&mut start.charts, &mut start.track, 2, &BTreeSet::from([(row, 2)]), other_snap, DEFAULT_BPM_CAP, false);
            assert_eq!(outcome.recolored, 1, "{other_snap}: the other difficulty");
            start.requantize.resize(3, Vec::new());
            let mut clock = Clock {
                charts: start.charts.clone(),
                track: start.track.clone(),
                stops: start.stops.clone(),
                requantize: start.requantize.clone(),
            };
            let context = format!("{other_snap} beside {snap} then {next}");
            let cells = [(row, 1)];
            let others = lane_samples(&start, &cells.iter().copied().collect());
            assert!(apply_cells(&mut clock, &cells, snap), "{context}: apply");
            assert_others_kept(&others, &clock, &context);
            let index = rewrite_at(&mut clock, 0, Some(next), None)
                .unwrap_or_else(|err| panic!("{context}: edit: {}", err.message))
                .expect("the edited tag stays listed");
            assert_eq!(clock.requantize[0][index].snap, next, "{context}");
            assert_others_kept(&others, &clock, &context);
            assert_marks_on_own_notes(&clock, &context);
            delete_at(&mut clock, index).unwrap_or_else(|err| panic!("{context}: delete: {}", err.message));
            assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
        }
    }

    #[test]
    fn toggling_columns_of_one_timepoint_leaves_the_other_tags_in_place() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let (first, second) = (beat(20) + 12, beat(24) + 36);
        let mut start = ageha_shaped();
        for row in [first, second] {
            for note in start.charts[0].notes.get_mut(&row).unwrap().iter_mut() {
                *note = Note { kind: NoteKind::Tap, player: 0 };
            }
        }
        for snap in [4, 8] {
            let mut clock = Clock {
                charts: start.charts.clone(),
                track: start.track.clone(),
                stops: start.stops.clone(),
                requantize: start.requantize.clone(),
            };
            let cells = [(first, 0), (first, 2), (second, 1), (second, 3)];
            assert!(apply_cells(&mut clock, &cells, snap), "snap {snap}: apply");
            assert_eq!(clock.requantize[0].len(), 2, "snap {snap}: one tag per timepoint");
            let mark_sample = |clock: &Clock, index: usize| clock.track.sample_at_position(clock.requantize[0][index].mark_row as f64);
            let first_mark = mark_sample(&clock, 0);
            let second_mark = mark_sample(&clock, 1);
            let mut index = 0;
            for lanes in [vec![0], vec![2], vec![0, 2], vec![0]] {
                let context = format!("snap {snap} lanes {lanes:?}");
                index = rewrite_at(&mut clock, index, None, Some(lanes.clone()))
                    .unwrap_or_else(|err| panic!("{context}: {}", err.message))
                    .expect("the edited tag stays listed");
                assert_eq!(clock.requantize[0][index].lanes, lanes, "{context}");
                assert_marks_on_own_notes(&clock, &context);
                let other = (0..clock.requantize[0].len())
                    .find(|other| clock.requantize[0][*other].cells.iter().any(|(row, _)| *row == second))
                    .expect("the second timepoint keeps its tag");
                assert_ne!(other, index, "{context}");
                assert_eq!(mark_sample(&clock, other), second_mark, "{context}: the other tag moved");
                if lanes.contains(&0) {
                    assert_eq!(mark_sample(&clock, index), first_mark, "{context}: the edited tag moved");
                }
            }
        }
    }

    #[test]
    fn toggling_columns_back_on_restores_the_requantize() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let row = beat(20) + 12;
        for whole_row in [true, false] {
            let start = chord_clock(row);
            let mut clock = chord_clock(row);
            let cells: Vec<(i64, usize)> = (0..4).map(|lane| (row, lane)).collect();
            if whole_row {
                assert!(apply_rows(&mut clock, &BTreeSet::from([row]), 4).is_some());
            } else {
                assert!(apply_cells(&mut clock, &cells, 4));
            }
            let applied = clock.charts[0].notes.clone();
            let others = lane_samples(&start, &cells.iter().copied().collect());
            for lanes in [vec![1, 2, 3], vec![1, 3], vec![0, 1, 3], vec![0, 1, 2, 3]] {
                let index = clock.requantize[0].len() - 1;
                rewrite_at(&mut clock, index, None, Some(lanes.clone())).unwrap_or_else(|err| panic!("whole {whole_row} lanes {lanes:?}: {}", err.message));
                assert_others_kept(&others, &clock, &format!("lanes {lanes:?}"));
                assert_marks_on_own_notes(&clock, &format!("whole {whole_row} lanes {lanes:?}"));
                let covered: BTreeSet<usize> = clock.requantize[0].iter().flat_map(|effect| effect.lanes.iter().copied()).collect();
                assert_eq!(covered, lanes.iter().copied().collect(), "whole {whole_row}");
            }
            assert_eq!(clock.charts[0].notes, applied, "whole {whole_row}: every column back on should match the first apply");
            assert_eq!(clock.requantize[0].len(), 1);
            assert_eq!(clock.requantize[0][0].whole_row, whole_row);
            while !clock.requantize[0].is_empty() {
                delete_at(&mut clock, 0).unwrap();
            }
            assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
        }
    }

    #[test]
    fn removing_chord_lanes_one_after_another_keeps_working() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let row = beat(20) + 12;
        let mut clock = ageha_shaped();
        let chord = clock.charts[0].notes.get_mut(&row).unwrap();
        for note in chord.iter_mut() {
            *note = Note { kind: NoteKind::Tap, player: 0 };
        }
        assert!(apply_rows(&mut clock, &BTreeSet::from([row]), 4).is_some());
        for lanes in [vec![1, 2, 3], vec![1, 3], vec![3]] {
            let index = clock.requantize[0]
                .iter()
                .position(|effect| effect.cells.iter().any(|(_, lane)| lanes.contains(lane)))
                .expect("an effect still covers the kept lanes");
            requantize_rewrite(
                &mut clock.charts,
                0,
                &mut clock.track,
                &mut RequantizeTiming::Song(&mut clock.stops),
                &mut clock.requantize,
                index,
                true,
                None,
                Some(lanes.clone()),
                DEFAULT_BPM_CAP,
            )
            .unwrap_or_else(|err| panic!("lanes {lanes:?}: {}", err.message));
            let covered: BTreeSet<usize> = clock.requantize[0]
                .iter()
                .flat_map(|effect| effect.lanes.iter().copied())
                .collect();
            assert_eq!(covered, lanes.iter().copied().collect());
        }
    }

    #[test]
    fn deleting_one_piece_of_a_multi_note_requantize_keeps_the_rest() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let rows = BTreeSet::from([beat(20) + 12, beat(20) + 24, beat(20) + 36, beat(21) + 12]);
        for delete_last in [false, true] {
            let start = ageha_shaped();
            let mut clock = ageha_shaped();
            assert!(apply_rows(&mut clock, &rows, 4).is_some());
            assert!(clock.requantize[0].len() > 1, "notes should split into timepoints");
            let after = note_samples(&clock.track, &clock.charts[0]);
            while !clock.requantize[0].is_empty() {
                let index = if delete_last { clock.requantize[0].len() - 1 } else { 0 };
                let kept_samples: Vec<i64> = clock.requantize[0]
                    .iter()
                    .enumerate()
                    .filter(|(piece, _)| *piece != index)
                    .flat_map(|(_, effect)| effect.cells.iter().map(|(row, _)| current_cell(effect, *row, 0)))
                    .map(|row| clock.track.sample_at_position(row as f64))
                    .collect();
                delete_at(&mut clock, index).unwrap();
                assert!(markers_strictly_ordered(&clock.track.markers));
                let now = note_samples(&clock.track, &clock.charts[0]);
                for sample in kept_samples {
                    assert!(now.values().any(|kept| (*kept - sample).abs() <= 1), "a remaining requantized note changed time");
                }
                let _ = after;
            }
            assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
        }
    }

    #[test]
    fn overlapping_requantizes_revert_in_either_order() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        for first in [0, 1] {
            let start = ageha_shaped();
            let mut clock = ageha_shaped();
            assert!(apply_rows(&mut clock, &BTreeSet::from([beat(20) + 12]), 4).is_some());
            let other = clock.charts[0]
                .notes
                .keys()
                .copied()
                .find(|row| *row >= beat(24) && quantization_for_row(*row) != 4)
                .expect("a later note should still be off the quarter grid");
            assert!(apply_rows(&mut clock, &BTreeSet::from([other]), 4).is_some());
            delete_at(&mut clock, first).unwrap();
            assert!(markers_strictly_ordered(&clock.track.markers));
            while !clock.requantize[0].is_empty() {
                delete_at(&mut clock, 0).unwrap();
            }
            assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
        }
    }

    #[test]
    fn a_later_insert_before_the_target_is_reverted_first() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let start = ageha_shaped();
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(40) + 12]), 4).is_some());
        let target = clock.requantize[0].len();
        let early = clock.charts[0]
            .notes
            .keys()
            .copied()
            .find(|row| *row < beat(24) && quantization_for_row(*row) == 16)
            .expect("an earlier 16th");
        let applied = apply_rows(&mut clock, &BTreeSet::from([early]), 4);
        assert!(applied.is_some(), "the earlier note should requantize");
        let inserted_later = clock.requantize[0].iter().skip(target).any(|effect| effect.regions.iter().any(|region| region.inserted > 0));
        assert!(inserted_later, "the later operation has to insert a beat ahead of the first one");
        delete_at(&mut clock, 0).unwrap();
        assert!(markers_strictly_ordered(&clock.track.markers));
        while !clock.requantize[0].is_empty() {
            delete_at(&mut clock, 0).unwrap();
        }
        assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
    }

    #[test]
    fn a_sync_edit_outside_the_span_survives_delete() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let start = ageha_shaped();
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(12) + 12]), 4).is_some());
        let furthest = clock.requantize[0]
            .iter()
            .flat_map(|effect| effect.regions.iter())
            .map(|region| region.anchor_after + region.inserted.max(0))
            .max()
            .unwrap_or(0);
        let dragged = clock
            .track
            .markers
            .iter()
            .position(|marker| marker.position_48 >= furthest + 20 * 4 * ROWS_PER_BEAT)
            .expect("a marker well past the requantize");
        let neighbors = (
            clock.track.markers[dragged - 1].sample,
            clock.track.markers[dragged + 1].sample,
        );
        let current = clock.track.markers[dragged].sample;
        let dragged_sample = current + (neighbors.1 - current) / 2;
        assert_ne!(dragged_sample, current);
        clock.track.markers[dragged].sample = dragged_sample;
        delete_at(&mut clock, 0).unwrap();
        let result = marker_pairs(&clock.track);
        let expected = marker_pairs(&start.track);
        let diffs: Vec<_> = result.iter().zip(&expected).filter(|(left, right)| left != right).collect();
        assert_eq!(diffs.len(), 1, "only the dragged marker should differ");
        assert_eq!(diffs[0].0.1, dragged_sample);
        assert_eq!(diffs[0].0.0, diffs[0].1.0);
        assert_eq!(clock.stops, start.stops);
        assert_eq!(clock.charts[0].notes, start.charts[0].notes);
    }

    #[test]
    fn a_uniform_sample_shift_survives_delete() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let start = ageha_shaped();
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(12) + 12]), 4).is_some());
        for marker in &mut clock.track.markers {
            marker.sample += 480;
        }
        delete_at(&mut clock, 0).unwrap();
        let shifted: Vec<(i64, i64)> = marker_pairs(&start.track).into_iter().map(|(row, sample)| (row, sample + 480)).collect();
        assert_eq!(marker_pairs(&clock.track), shifted);
        assert_eq!(clock.charts[0].notes, start.charts[0].notes);
        assert_eq!(clock.stops, start.stops);
    }

    #[test]
    fn dragging_a_marker_inside_the_span_refuses_or_restores() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let start = ageha_shaped();
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(12) + 12]), 4).is_some());
        let added = clock.requantize[0][0].regions.iter().flat_map(|region| region.added_markers.clone()).next().unwrap();
        let marker = clock.track.markers.iter_mut().find(|marker| marker.position_48 == added.0 && marker.sample == added.1).unwrap();
        marker.sample += 250;
        let notes = clock.charts[0].notes.clone();
        let markers = marker_pairs(&clock.track);
        let stops = clock.stops.clone();
        let effects = clock.requantize.clone();
        let result = delete_at(&mut clock, 0);
        if result.is_err() {
            assert_eq!(clock.charts[0].notes, notes);
            assert_eq!(marker_pairs(&clock.track), markers);
            assert_eq!(clock.stops, stops);
            assert_eq!(clock.requantize, effects);
        } else {
            assert_eq!(clock.charts[0].notes, start.charts[0].notes);
            assert!(markers_strictly_ordered(&clock.track.markers));
        }
    }

    #[test]
    fn inserting_a_beat_before_the_effect_still_reverts_exactly() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(30) + 12]), 4).is_some());
        let from = beat(8);
        clock.track.shift_positions_from(from, ROWS_PER_BEAT);
        clock.charts[0].shift_all_rows_from(from, ROWS_PER_BEAT);
        for stop in &mut clock.stops {
            if stop.row >= from {
                stop.row += ROWS_PER_BEAT;
            }
        }
        clock.track.replace_stops(clock.stops.clone());
        for effect in &mut clock.requantize[0] {
            assert!(shift_effect_rows(effect, from, ROWS_PER_BEAT));
        }
        let mut expected = ageha_shaped();
        expected.track.shift_positions_from(from, ROWS_PER_BEAT);
        expected.charts[0].shift_all_rows_from(from, ROWS_PER_BEAT);
        for stop in &mut expected.stops {
            if stop.row >= from {
                stop.row += ROWS_PER_BEAT;
            }
        }
        expected.track.replace_stops(expected.stops.clone());
        delete_at(&mut clock, 0).unwrap();
        assert_clock(&expected, &clock.charts, &clock.track, &clock.stops);
    }

    #[test]
    fn deleting_a_beat_that_holds_a_cell_retires_the_effect() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(30) + 12]), 4).is_some());
        let mut effect = clock.requantize[0][0].clone();
        let row = effect.cells[0].0;
        assert!(!shift_effect_rows(&mut effect, row + 1, -ROWS_PER_BEAT));
        assert!(effect.cells.iter().all(|(cell, _)| *cell != row));
    }

    #[test]
    fn split_clock_round_trip_restores_every_timing_row() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut timing = SplitTiming {
            bpms: vec![BpmSegment { row: 0, bpm: 90.0 }],
            stops: vec![stop(beat(40), 2.0), stop(beat(4), 1.5)],
            delays: vec![DelaySegment { row: beat(41), seconds: 0.2 }],
            warps: vec![WarpSegment { row: beat(42), length_rows: 24 }],
            fakes: vec![FakeRegion { row: beat(43), length_rows: 48 }],
            scrolls: vec![ScrollSegment { row: beat(44), ratio: 2.0 }],
            speeds: vec![SpeedSegment { row: beat(45), ratio: 1.5, ease: 0.0, unit_seconds: false }],
            labels: vec![LabelSegment { row: beat(46), text: "own".to_owned() }],
            offset_seconds: 0.0,
        };
        let mut rows = Vec::new();
        for beat_index in 10..20 {
            rows.push(beat(beat_index) + 12);
            rows.push(beat(beat_index) + 36);
        }
        let mut charts = vec![chart_with(&rows)];
        let mut track = sync_track_from_split(&timing, RATE, RATE as i64 * 90);
        let original_notes = charts[0].notes.clone();
        let original_timing = timing.clone();
        let original_markers = marker_pairs(&track);
        for row in rows.iter().step_by(3) {
            for snap in [4, 16] {
                charts[0].notes.clone_from(&original_notes);
                timing = original_timing.clone();
                track = sync_track_from_split(&timing, RATE, RATE as i64 * 90);
                let cells = cells_of(&charts[0], &BTreeSet::from([*row]));
                let outcome = recolor_rows(&mut charts, &mut track, 0, &BTreeSet::from([*row]), snap, DEFAULT_BPM_CAP, true);
                if outcome.regions.is_empty() {
                    continue;
                }
                write_split_recolor(&mut timing, &mut track, &outcome.ops);
                let mut requantize = vec![Vec::new()];
                let operation = 1;
                let effect = RequantizeEffect {
                    snap,
                    lanes: vec![0],
                    cells,
                    whole_row: true,
                    regions: outcome.regions.clone(),
                    mark_row: effect_mark_row(&outcome.regions).unwrap(),
                    split: true,
                    recorded: true,
                    anchor_before: 0,
                    anchor_after: 0,
                    baseline_bpm: 0.0,
                    prior_markers: Vec::new(),
                    prior_bpms: Vec::new(),
                    prior_stops: Vec::new(),
                    prior_split: None,
                    span: (0, 0),
                    span_before: Vec::new(),
                    span_after: Vec::new(),
                    operation,
                };
                requantize[0] = split_effect_into_timepoints(&effect, &track);
                while !requantize[0].is_empty() {
                    requantize_rewrite(
                        &mut charts,
                        0,
                        &mut track,
                        &mut RequantizeTiming::Split(&mut timing),
                        &mut requantize,
                        0,
                        false,
                        None,
                        None,
                        DEFAULT_BPM_CAP,
                    )
                    .unwrap();
                    assert!(markers_strictly_ordered(&track.markers));
                }
                assert_eq!(charts[0].notes, original_notes);
                assert_eq!(timing, original_timing);
                assert_eq!(marker_pairs(&track), original_markers);
            }
        }
    }

    #[test]
    fn song_requantize_does_not_move_a_split_timing_chart() {
        let start = ageha_shaped();
        let mut clock = ageha_shaped();
        let row = 15 * ROWS_PER_BEAT + 12;
        assert!(apply_rows(&mut clock, &BTreeSet::from([row]), 4).is_some());
        assert_eq!(clock.charts[1].notes, start.charts[1].notes);
        assert_eq!(clock.charts[1].split_timing, start.charts[1].split_timing);
        delete_at(&mut clock, 0).unwrap();
        assert_eq!(clock.charts[1].notes, start.charts[1].notes);
        assert_clock(&start, &clock.charts, &clock.track, &clock.stops);
    }

    #[test]
    fn a_legacy_effect_without_a_marker_diff_refuses_or_restores() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let start = ageha_shaped();
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(12) + 12]), 4).is_some());
        for effect in &mut clock.requantize[0] {
            effect.operation = 0;
            for region in &mut effect.regions {
                region.has_marker_diff = false;
                region.added_markers.clear();
                region.removed_markers.clear();
            }
        }
        let payload = encode_requantize(&clock.charts, &clock.requantize);
        clock.requantize = apply_requantize_records(&clock.charts, &payload);
        assert!(!clock.requantize[0][0].regions[0].has_marker_diff);
        let notes = clock.charts[0].notes.clone();
        let markers = marker_pairs(&clock.track);
        let stops = clock.stops.clone();
        let effects = clock.requantize.clone();
        match delete_at(&mut clock, 0) {
            Ok(()) => {
                assert_eq!(clock.charts[0].notes, start.charts[0].notes);
                assert!(markers_strictly_ordered(&clock.track.markers));
            }
            Err(_) => {
                assert_eq!(clock.charts[0].notes, notes);
                assert_eq!(marker_pairs(&clock.track), markers);
                assert_eq!(clock.stops, stops);
                assert_eq!(clock.requantize, effects);
            }
        }
    }

    #[test]
    fn a_failed_rewrite_leaves_the_chart_untouched() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut clock = ageha_shaped();
        assert!(apply_rows(&mut clock, &BTreeSet::from([beat(12) + 12]), 4).is_some());
        for effect in &mut clock.requantize[0] {
            for region in &mut effect.regions {
                region.added_markers = vec![(1, 1)];
                region.shift_from = 0;
                region.inserted = 10_000;
            }
        }
        let notes = clock.charts[0].notes.clone();
        let markers = marker_pairs(&clock.track);
        let stops = clock.stops.clone();
        let effects = clock.requantize.clone();
        let err = delete_at(&mut clock, 0).expect_err("a diff that is not on the track has to be refused");
        assert!(!err.message.is_empty());
        assert_eq!(clock.charts[0].notes, notes);
        assert_eq!(marker_pairs(&clock.track), markers);
        assert_eq!(clock.stops, stops);
        assert_eq!(clock.requantize, effects);
    }

    fn linear_clock(rows: &[i64]) -> Clock {
        let song = crate::model::Song {
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            ..crate::model::Song::default()
        };
        let track = SyncTrack::from_song(&song, RATE, RATE as i64 * 30);
        Clock {
            charts: vec![chart_with(rows)],
            track,
            stops: Vec::new(),
            requantize: vec![Vec::new()],
        }
    }

    fn subbeat_rows(track: &SyncTrack) -> BTreeSet<i64> {
        track
            .markers
            .iter()
            .filter(|marker| marker.is_subbeat())
            .map(|marker| marker.position_48)
            .collect()
    }

    fn spoil_added_marker_samples(effects: &mut [RequantizeEffect]) {
        for effect in effects {
            for region in &mut effect.regions {
                for marker in &mut region.added_markers {
                    marker.1 = marker.1.saturating_add(3);
                }
            }
        }
    }

    /// Quarter note with a 16th just below it. Recoloring the quarter pins that
    /// 16th; deleting the effect must not leave the pin behind.
    #[test]
    fn deleting_a_requantize_does_not_leave_a_note_preserving_subbeat() {
        let quarter = 2 * ROWS_PER_BEAT;
        let preserved = quarter + ROWS_PER_BEAT / 4;
        let mut start = linear_clock(&[0, quarter, preserved, 4 * ROWS_PER_BEAT]);
        for note in start.charts[0].notes.get_mut(&quarter).unwrap().iter_mut() {
            *note = Note { kind: NoteKind::Tap, player: 0 };
        }
        let before_subbeats = subbeat_rows(&start.track);
        let before_notes = start.charts[0].notes.clone();
        let before_samples = note_samples(&start.track, &start.charts[0]);

        let mut clock = Clock {
            charts: start.charts.clone(),
            track: start.track.clone(),
            stops: start.stops.clone(),
            requantize: start.requantize.clone(),
        };
        assert!(apply_rows(&mut clock, &BTreeSet::from([quarter]), 48).is_some());
        assert!(
            subbeat_rows(&clock.track).difference(&before_subbeats).next().is_some(),
            "the requantize should pin a sub-beat while it is applied"
        );
        spoil_added_marker_samples(&mut clock.requantize[0]);
        let pieces = clock.requantize[0].len();
        for _ in 0..pieces {
            delete_at(&mut clock, 0).expect("spoiled diff still removes the effect");
        }
        assert!(clock.requantize[0].is_empty());
        assert_eq!(clock.charts[0].notes, before_notes);
        let leftover: Vec<i64> = subbeat_rows(&clock.track).difference(&before_subbeats).copied().collect();
        assert!(leftover.is_empty(), "note-preserving sub-beats remained: {leftover:?}");
        for (row, sample) in &before_samples {
            let now = clock.track.sample_at_position(*row as f64);
            assert!((now - sample).abs() <= 1, "row {row} moved by {} samples", now - sample);
        }
    }

    #[test]
    fn a_recorded_span_restores_markers_when_the_diff_does_not_match() {
        let quarter = 2 * ROWS_PER_BEAT;
        let preserved = quarter + ROWS_PER_BEAT / 4;
        let mut clock = linear_clock(&[0, quarter, preserved, 4 * ROWS_PER_BEAT]);
        let before_markers = marker_pairs(&clock.track);
        let before_notes = clock.charts[0].notes.clone();
        assert!(apply_rows(&mut clock, &BTreeSet::from([quarter]), 48).is_some());
        let after_markers = marker_pairs(&clock.track);
        let effect = &mut clock.requantize[0][0];
        let raw = span_from_regions(&effect.regions).expect("region");
        let span = extend_span_to_markers(raw, after_markers.iter().map(|(position, _)| *position));
        let mut before_start = map_row_inverse(span.0, &effect.regions);
        let mut before_end = map_row_inverse(span.1, &effect.regions);
        if before_end < before_start {
            std::mem::swap(&mut before_start, &mut before_end);
        }
        effect.span = span;
        effect.span_before = markers_in_span(&before_markers, (before_start, before_end));
        effect.span_after = markers_in_span(&after_markers, span);
        for region in &mut effect.regions {
            region.has_marker_diff = false;
            region.added_markers.clear();
            region.removed_markers.clear();
        }
        delete_at(&mut clock, 0).expect("span snapshot removes the effect");
        assert_eq!(clock.charts[0].notes, before_notes);
        assert_eq!(marker_pairs(&clock.track), before_markers);
    }

    #[test]
    fn split_requantize_delete_does_not_leave_a_note_preserving_subbeat() {
        let beat = |n: i64| n * ROWS_PER_BEAT;
        let mut timing = SplitTiming {
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            ..SplitTiming::default()
        };
        let quarter = beat(4);
        let preserved = quarter + ROWS_PER_BEAT / 4;
        let rows = [beat(2), quarter, preserved, beat(6)];
        let mut charts = vec![chart_with(&rows)];
        let mut track = sync_track_from_split(&timing, RATE, RATE as i64 * 30);
        let before_subbeats = subbeat_rows(&track);
        let before_notes = charts[0].notes.clone();
        let before_samples = note_samples(&track, &charts[0]);
        let cells = cells_of(&charts[0], &BTreeSet::from([quarter]));
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([quarter]),
            48,
            DEFAULT_BPM_CAP,
            true,
        );
        assert!(!outcome.regions.is_empty(), "split chart should requantize");
        assert!(subbeat_rows(&track).difference(&before_subbeats).next().is_some());
        write_split_recolor(&mut timing, &mut track, &outcome.ops);
        let mut effect = RequantizeEffect {
            snap: 48,
            lanes: vec![0],
            cells,
            whole_row: true,
            regions: outcome.regions,
            mark_row: quarter,
            split: true,
            recorded: true,
            anchor_before: 0,
            anchor_after: 0,
            baseline_bpm: 0.0,
            prior_markers: Vec::new(),
            prior_bpms: Vec::new(),
            prior_stops: Vec::new(),
            prior_split: None,
            span: (0, 0),
            span_before: Vec::new(),
            span_after: Vec::new(),
            operation: 1,
        };
        effect.mark_row = effect_mark_row(&effect.regions).unwrap_or(quarter);
        let mut requantize = vec![split_effect_into_timepoints(&effect, &track)];
        spoil_added_marker_samples(&mut requantize[0]);
        let pieces = requantize[0].len();
        for _ in 0..pieces {
            requantize_rewrite(
                &mut charts,
                0,
                &mut track,
                &mut RequantizeTiming::Split(&mut timing),
                &mut requantize,
                0,
                false,
                None,
                None,
                DEFAULT_BPM_CAP,
            )
            .expect("split requantize still removes");
        }
        assert!(requantize[0].is_empty());
        assert_eq!(charts[0].notes, before_notes);
        let leftover: Vec<i64> = subbeat_rows(&track).difference(&before_subbeats).copied().collect();
        assert!(leftover.is_empty(), "split delete left sub-beats: {leftover:?}");
        for (row, sample) in &before_samples {
            let now = track.sample_at_position(*row as f64);
            assert!((now - sample).abs() <= 1, "split row {row} moved");
        }
    }
}

