// DDream Plus - a sample-accurate StepMania chart editor.
// Copyright (C) 2026 DDream Plus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Local note "recolorizer".
//!
//! Moves selected rows onto rows whose snap (colour) matches a target while
//! keeping every note's audio time: beats are inserted and BPM changes are
//! pinned just before and after the moved notes, so untouched notes keep both
//! their rows and their timing. The row walk follows the Stepmania
//! Recolorizer (velocity / mzrg): each note takes the first row after the
//! previous one with the wanted colour, and the BPM between consecutive notes
//! is whatever preserves their time, up to a configurable cap.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use crate::assets::quantization_for_row;
use crate::model::{
    BpmSegment, Chart, DelaySegment, Note, NoteKind, SplitTiming, StopSegment, WarpSegment,
    ROWS_PER_BEAT,
};
use crate::sync::{Marker, SyncTrack};

pub const DEFAULT_BPM_CAP: f64 = 50_000.0;
/// Notes this close in audio time belong to the same requantize neighborhood.
/// The recolorizer's minimum BPM gap places different snaps about this close.
pub const VICINITY_SECONDS: f64 = 0.001;
pub const MIN_BPM_CAP: f64 = 100.0;
pub const MAX_BPM_CAP: f64 = 1_000_000.0;

/// A row remapping produced by a recolour, to be replayed on anything else
/// that stores chart rows (selections, stops, `#BPMS` rows).
#[derive(Clone, Debug, PartialEq)]
pub enum RowOp {
    /// Rows at or after `from` move by `delta`.
    Shift { from: i64, delta: i64 },
    /// Rows move simultaneously: each `(from, to)` pair.
    Move(Vec<(i64, i64)>),
}

pub fn apply_row_ops(row: i64, ops: &[RowOp]) -> i64 {
    ops.iter().fold(row, |row, op| match op {
        RowOp::Shift { from, delta } => {
            if row >= *from {
                row + delta
            } else {
                row
            }
        }
        RowOp::Move(moves) => moves
            .iter()
            .find(|(from, _)| *from == row)
            .map_or(row, |(_, to)| *to),
    })
}

/// Remap a note selection after [`recolor_selected_notes`].
pub fn remap_note_selection(
    notes: &BTreeSet<(i64, usize)>,
    ops: &[RowOp],
    note_moves: &[(i64, usize, i64)],
) -> BTreeSet<(i64, usize)> {
    let move_map: BTreeMap<(i64, usize), i64> = note_moves
        .iter()
        .map(|&(row, lane, new_row)| ((row, lane), new_row))
        .collect();
    notes
        .iter()
        .map(|&(row, lane)| {
            let row = apply_row_ops(row, ops);
            let row = move_map.get(&(row, lane)).copied().unwrap_or(row);
            (row, lane)
        })
        .collect()
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RecolorOutcome {
    pub ops: Vec<RowOp>,
    /// Per-lane moves on the active chart only (`old_row`, lane, `new_row`).
    /// Whole-row recolour leaves this empty and uses [`RowOp::Move`] instead.
    pub note_moves: Vec<(i64, usize, i64)>,
    /// Rows moved onto the target snap.
    pub recolored: usize,
    /// Selected rows that already had the target snap and were left alone.
    pub already_matching: usize,
    /// Moved rows whose time had to slip later because the BPM cap was hit.
    pub timing_adjusted: usize,
    /// Rows with no note or marker before/after them to pin the timing to.
    pub skipped_no_anchor: usize,
    /// Rows that could not fit before the next anchor within the BPM cap.
    pub skipped_bpm_cap: usize,
    /// One entry per region that was actually recolored, in apply order.
    pub regions: Vec<AppliedRegion>,
}

impl RecolorOutcome {
    pub fn changed(&self) -> bool {
        !self.ops.is_empty() || !self.note_moves.is_empty()
    }

    pub fn message(&self, snap_name: &str) -> String {
        let mut parts = Vec::new();
        match self.recolored {
            0 => {}
            1 => parts.push(format!("Recolorized 1 note to {snap_name}.")),
            count => parts.push(format!("Recolorized {count} notes to {snap_name}.")),
        }
        if self.already_matching > 0 {
            parts.push(format!("{} already {snap_name}.", self.already_matching));
        }
        if self.timing_adjusted > 0 {
            parts.push(format!(
                "{} timing nudged by the BPM cap.",
                self.timing_adjusted
            ));
        }
        if self.skipped_no_anchor > 0 {
            parts.push(format!(
                "{} skipped: no beat or note to anchor to.",
                self.skipped_no_anchor
            ));
        }
        if self.skipped_bpm_cap > 0 {
            parts.push(format!(
                "{} skipped: BPM cap too low to keep timing.",
                self.skipped_bpm_cap
            ));
        }
        if parts.is_empty() {
            "There are no notes selected.".to_owned()
        } else {
            parts.join(" ")
        }
    }
}

fn has_target_snap(row: i64, snap: u16) -> bool {
    quantization_for_row(row) == snap
}

/// Rows holding any note (hold tails included). `chart_local` limits this to
/// one chart so a split-timing recolour does not treat other difficulties as
/// anchors or move them.
fn note_rows(charts: &[Chart], chart_index: usize, chart_local: bool) -> BTreeSet<i64> {
    if chart_local {
        return charts
            .get(chart_index)
            .map(chart_rows_with_notes)
            .unwrap_or_default();
    }
    charts
        .iter()
        .filter(|chart| chart.split_timing.is_none())
        .flat_map(chart_rows_with_notes)
        .collect()
}

fn chart_rows_with_notes(chart: &Chart) -> BTreeSet<i64> {
    let mut rows = BTreeSet::new();
    if chart.layer_stack.uses_multiple_layers() {
        for layer in &chart.layer_stack.layers {
            for (row, notes) in &layer.notes {
                if notes.iter().any(|note| note.kind != NoteKind::Empty) {
                    rows.insert(*row);
                }
            }
        }
    } else {
        for (row, notes) in &chart.notes {
            if notes.iter().any(|note| note.kind != NoteKind::Empty) {
                rows.insert(*row);
            }
        }
    }
    rows
}

fn for_each_chart_note_cell(
    charts: &[Chart],
    mut visit: impl FnMut(usize, i64, usize, NoteKind),
) {
    for (index, chart) in charts.iter().enumerate() {
        let layered = chart.layer_stack.uses_multiple_layers();
        if layered {
            for layer in &chart.layer_stack.layers {
                for (&row, notes) in &layer.notes {
                    for (lane, note) in notes.iter().enumerate() {
                        if note.kind != NoteKind::Empty {
                            visit(index, row, lane, note.kind);
                        }
                    }
                }
            }
        } else {
            for (&row, notes) in &chart.notes {
                for (lane, note) in notes.iter().enumerate() {
                    if note.kind != NoteKind::Empty {
                        visit(index, row, lane, note.kind);
                    }
                }
            }
        }
    }
}

fn row_has_head(chart: &Chart, row: i64) -> bool {
    chart.notes.get(&row).is_some_and(|notes| {
        notes
            .iter()
            .any(|note| !matches!(note.kind, NoteKind::Empty | NoteKind::HoldEnd))
    })
}

fn lane_has_head(chart: &Chart, row: i64, lane: usize) -> bool {
    chart.notes.get(&row).is_some_and(|notes| {
        notes.get(lane).is_some_and(|note| {
            !matches!(note.kind, NoteKind::Empty | NoteKind::HoldEnd)
        })
    })
}

/// Move several `(from_row, lane, to_row)` notes at once. Every note is lifted
/// before any is placed, so a chain of moves along one lane never overwrites a
/// note that has not moved yet.
fn move_note_lanes(chart: &mut Chart, moves: &[(i64, usize, i64)]) {
    let mut lifted = Vec::with_capacity(moves.len());
    for &(from_row, lane, to_row) in moves {
        if from_row == to_row {
            continue;
        }
        let Some(note) = chart
            .notes
            .get(&from_row)
            .and_then(|notes| notes.get(lane))
            .copied()
            .filter(|note| note.kind != NoteKind::Empty)
        else {
            continue;
        };
        let lanes = chart
            .lane_count()
            .max(chart.notes.get(&from_row).map_or(lane + 1, |notes| notes.len()))
            .max(lane + 1);
        if let Some(notes) = chart.notes.get_mut(&from_row) {
            notes[lane] = Note::default();
            if notes.iter().all(|note| note.kind == NoteKind::Empty) {
                chart.notes.remove(&from_row);
            }
        }
        lifted.push((to_row, lane, lanes, note));
    }
    for (to_row, lane, lanes, note) in lifted {
        let target = chart
            .notes
            .entry(to_row)
            .or_insert_with(|| vec![Note::default(); lanes]);
        if target.len() < lanes {
            target.resize(lanes, Note::default());
        }
        target[lane] = note;
    }
}

/// Rows with any note or marker that must keep its row and timing while the
/// active chart's selected lanes are recoloured.
fn hard_rows_for_selection(
    charts: &[Chart],
    chart_index: usize,
    track: &SyncTrack,
    selected: &BTreeSet<(i64, usize)>,
    chart_local: bool,
) -> BTreeSet<i64> {
    let mut hard = track
        .markers
        .iter()
        .map(|marker| marker.position_48)
        .collect::<BTreeSet<_>>();
    for_each_chart_note_cell(charts, |index, row, lane, _| {
        if chart_local && index != chart_index {
            return;
        }
        if index != chart_index || !selected.contains(&(row, lane)) {
            hard.insert(row);
        }
    });
    hard
}

/// Fewest samples `rows` may span without exceeding `bpm_cap`.
fn min_samples_for_rows(sample_rate: u32, rows: i64, bpm_cap: f64) -> i64 {
    let seconds = rows as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm_cap.max(1.0);
    (seconds * sample_rate.max(1) as f64).ceil().max(1.0) as i64
}

/// Row with `target_snap` strictly between two of the `fixed` `(row, sample)`
/// pins, and its sample, closest in time to `sample`. Each neighbour gap stays
/// within `bpm_cap` up to sample rounding.
fn fit_between_fixed_rows(
    fixed: &[(i64, i64)],
    row: i64,
    sample: i64,
    target_snap: u16,
    sample_rate: u32,
    bpm_cap: f64,
) -> Option<(i64, i64)> {
    let exact_gap = |rows: i64| rows as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm_cap.max(1.0) * sample_rate.max(1) as f64;
    let mut best: Option<(i64, i64, (i64, i64))> = None;
    for pair in fixed.windows(2) {
        let ((low_row, low_sample), (high_row, high_sample)) = (pair[0], pair[1]);
        for candidate in low_row + 1..high_row {
            if !has_target_snap(candidate, target_snap) {
                continue;
            }
            let below = exact_gap(candidate - low_row);
            let above = exact_gap(high_row - candidate);
            if ((high_sample - low_sample) as f64) < below + above {
                continue;
            }
            let earliest = low_sample + below.ceil() as i64;
            let latest = high_sample - above.ceil() as i64;
            let placed = if earliest <= latest {
                sample.clamp(earliest, latest)
            } else {
                low_sample + below.round() as i64
            };
            if placed <= low_sample || placed >= high_sample {
                continue;
            }
            let cost = ((placed - sample).abs(), (candidate - row).abs());
            if best.is_none_or(|(_, _, best_cost)| cost < best_cost) {
                best = Some((candidate, placed, cost));
            }
        }
    }
    best.map(|(candidate, placed, _)| (candidate, placed))
}

struct Placement {
    old_row: i64,
    new_row: i64,
    sample: i64,
}

/// Recolours the selected `rows` of `charts[chart_index]` to `target_snap`.
///
/// Charts and the sync track are updated in place; the returned ops describe
/// the row remapping for anything else that references rows. Notes in other
/// charts sharing a moved row move with it (same time, same row), and notes
/// at other rows keep both row and time.
///
/// `chart_local` keeps the edit on `charts[chart_index]`: other difficulties
/// are neither anchors nor moved. Callers that pass a track built from that
/// chart's split timing can store the resulting BPMs there and leave the song
/// clock alone.
pub fn recolor_rows(
    charts: &mut [Chart],
    track: &mut SyncTrack,
    chart_index: usize,
    rows: &BTreeSet<i64>,
    target_snap: u16,
    bpm_cap: f64,
    chart_local: bool,
) -> RecolorOutcome {
    let mut outcome = RecolorOutcome::default();
    let Some(chart) = charts.get(chart_index) else {
        return outcome;
    };
    let mut pending: Vec<i64> = rows
        .iter()
        .copied()
        .filter(|row| row_has_head(chart, *row))
        .collect();
    let bpm_cap = bpm_cap.clamp(MIN_BPM_CAP, MAX_BPM_CAP);
    let sample_rate = track.sample_rate;

    let mut index = 0;
    while index < pending.len() {
        let pending_set: BTreeSet<i64> = pending[index..].iter().copied().collect();
        let all_rows = note_rows(charts, chart_index, chart_local);
        // Rows whose timing must not change: unselected notes, and markers
        // not sitting on a selected row.
        let hard: BTreeSet<i64> = all_rows
            .iter()
            .copied()
            .chain(track.markers.iter().map(|marker| marker.position_48))
            .filter(|row| !pending_set.contains(row))
            .collect();

        // A region is a run of selected rows with nothing protected between
        // consecutive ones; it is re-laid out as a whole.
        let mut end = index + 1;
        while end < pending.len()
            && hard
                .range(pending[end - 1] + 1..pending[end])
                .next()
                .is_none()
        {
            end += 1;
        }
        let run = &pending[index..end];
        let mut lo = 0;
        let mut hi = run.len();
        while lo < hi && has_target_snap(run[lo], target_snap) {
            lo += 1;
        }
        while hi > lo && has_target_snap(run[hi - 1], target_snap) {
            hi -= 1;
        }
        outcome.already_matching += run.len() - (hi - lo);
        if lo == hi {
            index = end;
            continue;
        }
        let region: Vec<i64> = run[lo..hi].to_vec();
        let region_set: BTreeSet<i64> = region.iter().copied().collect();
        let first = region[0];
        let last = *region.last().unwrap();

        // Nearest protected rows around the region: the BPM changes go there.
        let boundary = |candidate: &i64| !region_set.contains(candidate);
        let before = all_rows
            .range(..first)
            .rev()
            .copied()
            .chain(
                track
                    .markers
                    .iter()
                    .rev()
                    .map(|marker| marker.position_48)
                    .filter(|row| *row < first),
            )
            .filter(boundary)
            .max();
        let after = all_rows
            .range(last + 1..)
            .copied()
            .chain(
                track
                    .markers
                    .iter()
                    .map(|marker| marker.position_48)
                    .filter(|row| *row > last),
            )
            .filter(boundary)
            .min();
        // Without a protected row on one side, the edge note has nothing to
        // keep its time against: leave it in place (it becomes the anchor for
        // the rest of the run) and try again.
        let (Some(anchor_before), Some(anchor_after)) = (before, after) else {
            let dropped = if before.is_none() {
                index + lo
            } else {
                index + hi - 1
            };
            pending.remove(dropped);
            outcome.skipped_no_anchor += 1;
            continue;
        };
        let sample_before = track.sample_at_position(anchor_before as f64);
        let sample_after = track.sample_at_position(anchor_after as f64);

        // Greedy walk: first row after the previous one with the wanted
        // colour; the time only slips if the cap would otherwise be exceeded.
        let mut placements = Vec::with_capacity(region.len());
        let mut previous_row = anchor_before;
        let mut previous_sample = sample_before;
        let mut adjusted = 0;
        for &old_row in &region {
            let original_sample = track.sample_at_position(old_row as f64);
            let mut new_row = previous_row + 1;
            while !has_target_snap(new_row, target_snap) {
                new_row += 1;
            }
            let min_gap = min_samples_for_rows(sample_rate, new_row - previous_row, bpm_cap);
            let sample = original_sample.max(previous_sample + min_gap);
            if sample > original_sample {
                adjusted += 1;
            }
            placements.push(Placement {
                old_row,
                new_row,
                sample,
            });
            previous_row = new_row;
            previous_sample = sample;
        }
        // Insert whole beats so the rows after the region keep their colours.
        let mut inserted = 0;
        while anchor_after + inserted <= previous_row {
            inserted += ROWS_PER_BEAT;
        }
        let tail_gap =
            min_samples_for_rows(sample_rate, anchor_after + inserted - previous_row, bpm_cap);
        if sample_after - previous_sample < tail_gap {
            outcome.skipped_bpm_cap += region.len();
            index = end;
            continue;
        }

        // Rebuild the timing inside the region on the track first; roll back
        // if the pins cannot be placed (degenerate sample spacing).
        let saved_markers = track.markers.clone();
        track.remove_markers_between(anchor_before, anchor_after);
        if inserted > 0 {
            track.shift_positions_from(anchor_after, inserted);
        }
        let mut pinned = track.pin_position_at_sample(sample_before, anchor_before);
        for placement in &placements {
            pinned &= track.pin_position_at_sample(placement.sample, placement.new_row);
        }
        pinned &= track.pin_position_at_sample(sample_after, anchor_after + inserted);
        if !pinned {
            track.replace_markers(saved_markers);
            outcome.skipped_no_anchor += region.len();
            index = end;
            continue;
        }

        if inserted > 0 {
            if chart_local {
                if let Some(chart) = charts.get_mut(chart_index) {
                    chart.shift_all_rows_from(anchor_after, inserted);
                }
            } else {
                for chart in charts.iter_mut() {
                    if chart.split_timing.is_some() {
                        continue;
                    }
                    chart.shift_all_rows_from(anchor_after, inserted);
                }
            }
            for row in &mut pending[end..] {
                if *row >= anchor_after {
                    *row += inserted;
                }
            }
            outcome.ops.push(RowOp::Shift {
                from: anchor_after,
                delta: inserted,
            });
        }
        let move_notes = |chart: &mut Chart| {
            let taken: Vec<(i64, Vec<crate::model::Note>)> = placements
                .iter()
                .filter_map(|placement| {
                    chart
                        .notes
                        .remove(&placement.old_row)
                        .map(|notes| (placement.new_row, notes))
                })
                .collect();
            for (row, notes) in taken {
                chart.notes.insert(row, notes);
            }
        };
        if chart_local {
            if let Some(chart) = charts.get_mut(chart_index) {
                move_notes(chart);
            }
        } else {
            for chart in charts.iter_mut() {
                if chart.split_timing.is_some() {
                    continue;
                }
                move_notes(chart);
            }
        }
        let moves: Vec<(i64, i64)> = placements
            .iter()
            .map(|placement| (placement.old_row, placement.new_row))
            .collect();
        outcome.ops.push(RowOp::Move(moves.clone()));
        outcome.regions.push(applied_region_from_markers(
            track,
            &saved_markers,
            anchor_before,
            anchor_after,
            inserted,
            moves,
            Vec::new(),
        ));
        outcome.recolored += region.len();
        outcome.timing_adjusted += adjusted;
        index = end;
    }
    outcome
}

struct NotePlacement {
    old_row: i64,
    lane: usize,
    new_row: i64,
    sample: i64,
}

/// Recolours only the selected `(row, lane)` cells on `charts[chart_index]`.
///
/// Other lanes on the same row, other charts, and markers keep their rows and
/// timing. Beat insertion and BPM pins match [`recolor_rows`], but row remaps
/// for undo metadata are recorded in [`RecolorOutcome::note_moves`] instead of
/// [`RowOp::Move`].
///
/// `chart_local` ignores every other difficulty, the same way as [`recolor_rows`].
pub fn recolor_selected_notes(
    charts: &mut [Chart],
    track: &mut SyncTrack,
    chart_index: usize,
    selected: &BTreeSet<(i64, usize)>,
    target_snap: u16,
    bpm_cap: f64,
    chart_local: bool,
) -> RecolorOutcome {
    let mut outcome = RecolorOutcome::default();
    let Some(chart) = charts.get(chart_index) else {
        return outcome;
    };
    let mut pending: Vec<(i64, usize)> = selected
        .iter()
        .copied()
        .filter(|(row, lane)| lane_has_head(chart, *row, *lane))
        .collect();
    pending.sort_unstable();
    let bpm_cap = bpm_cap.clamp(MIN_BPM_CAP, MAX_BPM_CAP);
    let sample_rate = track.sample_rate;

    let mut index = 0;
    while index < pending.len() {
        let run_selected: BTreeSet<(i64, usize)> = pending[index..].iter().copied().collect();
        let hard = hard_rows_for_selection(charts, chart_index, track, &run_selected, chart_local);
        let all_rows = note_rows(charts, chart_index, chart_local);

        let mut end = index + 1;
        while end < pending.len() {
            let prev_row = pending[end - 1].0;
            let next_row = pending[end].0;
            if next_row > prev_row
                && hard.range(prev_row + 1..next_row).next().is_some()
            {
                break;
            }
            end += 1;
        }
        let run = &pending[index..end];
        let mut lo = 0;
        let mut hi = run.len();
        while lo < hi && has_target_snap(run[lo].0, target_snap) {
            lo += 1;
        }
        while hi > lo && has_target_snap(run[hi - 1].0, target_snap) {
            hi -= 1;
        }
        outcome.already_matching += run.len() - (hi - lo);
        if lo == hi {
            index = end;
            continue;
        }
        let region: Vec<(i64, usize)> = run[lo..hi].to_vec();
        let region_rows: BTreeSet<i64> = region.iter().map(|(row, _)| *row).collect();
        let first = region[0].0;
        let last = region.last().unwrap().0;

        let boundary = |candidate: &i64| !region_rows.contains(candidate);
        let before = all_rows
            .range(..first)
            .rev()
            .copied()
            .chain(
                track
                    .markers
                    .iter()
                    .rev()
                    .map(|marker| marker.position_48)
                    .filter(|row| *row < first),
            )
            .filter(boundary)
            .max();
        let after = all_rows
            .range(last + 1..)
            .copied()
            .chain(
                track
                    .markers
                    .iter()
                    .map(|marker| marker.position_48)
                    .filter(|row| *row > last),
            )
            .filter(boundary)
            .min();
        let (Some(anchor_before), Some(anchor_after)) = (before, after) else {
            let dropped = if before.is_none() {
                index + lo
            } else {
                index + hi - 1
            };
            pending.remove(dropped);
            outcome.skipped_no_anchor += 1;
            continue;
        };
        let sample_before = track.sample_at_position(anchor_before as f64);
        let sample_after = track.sample_at_position(anchor_after as f64);

        let moving: BTreeSet<(i64, usize)> = region.iter().copied().collect();
        let preserve_timing: BTreeSet<i64> = {
            let moving = &moving;
            let mut rows = BTreeSet::new();
            for_each_chart_note_cell(charts, |index, row, lane, _| {
                if chart_local && index != chart_index {
                    return;
                }
                if !chart_local && charts.get(index).is_some_and(|chart| chart.split_timing.is_some()) {
                    return;
                }
                if row <= anchor_before || row >= anchor_after {
                    return;
                }
                if index != chart_index || !moving.contains(&(row, lane)) {
                    rows.insert(row);
                }
            });
            rows
        };
        let preserved_row_samples: BTreeMap<i64, i64> = preserve_timing
            .iter()
            .map(|&row| (row, track.sample_at_position(row as f64)))
            .collect();

        let mut placements = Vec::with_capacity(region.len());
        let mut previous_row = anchor_before;
        let mut previous_sample = sample_before;
        let mut adjusted = 0;
        for &(old_row, lane) in &region {
            if let Some(chord) = placements
                .last()
                .filter(|placed: &&NotePlacement| placed.old_row == old_row)
            {
                placements.push(NotePlacement {
                    old_row,
                    lane,
                    new_row: chord.new_row,
                    sample: chord.sample,
                });
                continue;
            }
            if previous_row < old_row {
                for &hard_row in hard.range(previous_row + 1..=old_row) {
                    previous_row = hard_row;
                    previous_sample = previous_sample
                        .max(track.sample_at_position(hard_row as f64));
                }
            }
            let original_sample = track.sample_at_position(old_row as f64);
            let mut new_row = previous_row + 1;
            while !has_target_snap(new_row, target_snap) {
                new_row += 1;
            }
            let min_gap = min_samples_for_rows(sample_rate, new_row - previous_row, bpm_cap);
            let sample = original_sample.max(previous_sample + min_gap);
            if sample > original_sample {
                adjusted += 1;
            }
            placements.push(NotePlacement {
                old_row,
                lane,
                new_row,
                sample,
            });
            previous_row = new_row;
            previous_sample = sample;
        }
        let mut inserted = 0;
        while anchor_after + inserted <= previous_row {
            inserted += ROWS_PER_BEAT;
        }
        let tail_gap =
            min_samples_for_rows(sample_rate, anchor_after + inserted - previous_row, bpm_cap);
        if sample_after - previous_sample < tail_gap {
            let mut fixed: Vec<(i64, i64)> = vec![(anchor_before, sample_before)];
            fixed.extend(preserved_row_samples.iter().map(|(row, sample)| (*row, *sample)));
            fixed.push((anchor_after, sample_after));
            let refit = (region_rows.len() == 1)
                .then(|| {
                    fit_between_fixed_rows(
                        &fixed,
                        first,
                        track.sample_at_position(first as f64),
                        target_snap,
                        sample_rate,
                        bpm_cap,
                    )
                })
                .flatten();
            let Some((new_row, sample)) = refit else {
                outcome.skipped_bpm_cap += region.len();
                index = end;
                continue;
            };
            for placement in &mut placements {
                placement.new_row = new_row;
                placement.sample = sample;
            }
            adjusted = if sample == track.sample_at_position(first as f64) { 0 } else { placements.len() };
            inserted = 0;
        }

        let saved_markers = track.markers.clone();
        track.remove_markers_between(anchor_before, anchor_after);
        if inserted > 0 {
            track.shift_positions_from(anchor_after, inserted);
        }
        let mut pinned = track.pin_position_at_sample(sample_before, anchor_before);
        for (row, sample) in &preserved_row_samples {
            pinned &= track.pin_position_at_sample(*sample, *row);
        }
        for placement in &placements {
            pinned &= track.pin_position_at_sample(placement.sample, placement.new_row);
        }
        pinned &= track.pin_position_at_sample(sample_after, anchor_after + inserted);
        if !pinned {
            track.replace_markers(saved_markers);
            outcome.skipped_no_anchor += region.len();
            index = end;
            continue;
        }

        if inserted > 0 {
            if chart_local {
                if let Some(chart) = charts.get_mut(chart_index) {
                    chart.shift_all_rows_from(anchor_after, inserted);
                }
            } else {
                for chart in charts.iter_mut() {
                    if chart.split_timing.is_some() {
                        continue;
                    }
                    chart.shift_all_rows_from(anchor_after, inserted);
                }
            }
            for entry in &mut pending[end..] {
                if entry.0 >= anchor_after {
                    entry.0 += inserted;
                }
            }
            outcome.ops.push(RowOp::Shift {
                from: anchor_after,
                delta: inserted,
            });
        }
        let note_moves: Vec<(i64, usize, i64)> = placements
            .iter()
            .map(|placement| (placement.old_row, placement.lane, placement.new_row))
            .collect();
        if let Some(chart) = charts.get_mut(chart_index) {
            move_note_lanes(chart, &note_moves);
        }
        outcome.note_moves.extend(note_moves.iter().copied());
        outcome.regions.push(applied_region_from_markers(
            track,
            &saved_markers,
            anchor_before,
            anchor_after,
            inserted,
            Vec::new(),
            note_moves,
        ));
        outcome.recolored += region.len();
        outcome.timing_adjusted += adjusted;
        index = end;
    }
    outcome
}

/// Build a sync track from one chart's split timing so requantize can pin
/// BPMs without touching the song clock.
pub fn sync_track_from_split(
    timing: &crate::model::SplitTiming,
    sample_rate: u32,
    duration_samples: i64,
) -> SyncTrack {
    let song = crate::model::Song {
        offset_seconds: timing.offset_seconds,
        bpms: timing.bpms.clone(),
        stops: timing.stops.clone(),
        delays: timing.delays.clone(),
        warps: timing.warps.clone(),
        ..crate::model::Song::default()
    };
    SyncTrack::from_song(&song, sample_rate, duration_samples)
}

/// Store a requantize on the chart that owns `timing`. BPM segments come from
/// the track that was just pinned; other split rows follow `ops`.
pub fn write_split_recolor(
    timing: &mut crate::model::SplitTiming,
    track: &mut SyncTrack,
    ops: &[RowOp],
) {
    // Marker samples were pinned already. Shift stop and delay rows onto those
    // markers before reading BPM, without moving the samples again.
    let mut stops = timing.stops.clone();
    for stop in &mut stops {
        stop.row = apply_row_ops(stop.row, ops);
    }
    track.replace_stops(stops.clone());
    let mut delays = timing.delays.clone();
    for delay in &mut delays {
        delay.row = apply_row_ops(delay.row, ops);
    }
    track.set_delays(delays.clone());
    let segments = track.timing_segments();
    if segments.is_empty() {
        for segment in &mut timing.bpms {
            segment.row = apply_row_ops(segment.row, ops);
        }
    } else {
        timing.bpms = segments;
        let rate = track.sample_rate.max(1) as f64;
        timing.offset_seconds = -(track.sample_at_position(0.0) as f64 / rate);
    }
    timing.stops = stops;
    timing.delays = delays;
    for warp in &mut timing.warps {
        warp.row = apply_row_ops(warp.row, ops);
    }
    for fake in &mut timing.fakes {
        fake.row = apply_row_ops(fake.row, ops);
    }
    for scroll in &mut timing.scrolls {
        scroll.row = apply_row_ops(scroll.row, ops);
    }
    for speed in &mut timing.speeds {
        speed.row = apply_row_ops(speed.row, ops);
    }
    for label in &mut timing.labels {
        label.row = apply_row_ops(label.row, ops);
    }
}

/// One contiguous run recolored together. `shift_from` and the move rows are
/// in the coordinate space after earlier regions and before this region's shift.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AppliedRegion {
    pub shift_from: i64,
    pub inserted: i64,
    pub moves: Vec<(i64, i64)>,
    pub note_moves: Vec<(i64, usize, i64)>,
    /// Beat this region was pinned to, before the region's own shift.
    #[serde(default)]
    pub anchor_before: i64,
    /// First protected row after the region, before the region's own shift.
    #[serde(default)]
    pub anchor_after: i64,
    /// Sample of the marker at `anchor_before` after the region was pinned.
    #[serde(default)]
    pub anchor_sample: i64,
    /// Markers the region deleted, in coordinates after its shift. `(position_48, sample)`.
    #[serde(default)]
    pub removed_markers: Vec<(i64, i64)>,
    /// Markers the region created, in coordinates after its shift.
    #[serde(default)]
    pub added_markers: Vec<(i64, i64)>,
    /// Set when `removed_markers` / `added_markers` were recorded. Older files leave this false.
    #[serde(default)]
    pub has_marker_diff: bool,
}

impl Default for AppliedRegion {
    fn default() -> Self {
        Self {
            shift_from: 0,
            inserted: 0,
            moves: Vec::new(),
            note_moves: Vec::new(),
            anchor_before: 0,
            anchor_after: 0,
            anchor_sample: 0,
            removed_markers: Vec::new(),
            added_markers: Vec::new(),
            has_marker_diff: false,
        }
    }
}

/// Diff of one recolor region against the markers it started from.
pub fn applied_region_from_markers(
    track: &SyncTrack,
    saved_markers: &[Marker],
    anchor_before: i64,
    anchor_after: i64,
    inserted: i64,
    moves: Vec<(i64, i64)>,
    note_moves: Vec<(i64, usize, i64)>,
) -> AppliedRegion {
    let forward = |position: i64| {
        if inserted > 0 && position >= anchor_after {
            position + inserted
        } else {
            position
        }
    };
    let before: BTreeSet<(i64, i64)> = saved_markers
        .iter()
        .map(|marker| (forward(marker.position_48), marker.sample))
        .collect();
    let after: BTreeSet<(i64, i64)> = track
        .markers
        .iter()
        .map(|marker| (marker.position_48, marker.sample))
        .collect();
    let mut removed: Vec<(i64, i64)> = before.difference(&after).copied().collect();
    let mut added: Vec<(i64, i64)> = after.difference(&before).copied().collect();
    removed.sort_unstable();
    added.sort_unstable();
    let anchor_sample = track
        .markers
        .iter()
        .find(|marker| marker.position_48 == anchor_before)
        .map(|marker| marker.sample)
        .unwrap_or(0);
    AppliedRegion {
        shift_from: anchor_after,
        inserted,
        moves,
        note_moves,
        anchor_before,
        anchor_after,
        anchor_sample,
        removed_markers: removed,
        added_markers: added,
        has_marker_diff: true,
    }
}

/// A requantize that can be edited or removed. Recorded effects keep the
/// pre-image needed to restore notes and timing exactly. Effects inferred from
/// an older file (`recorded == false`) keep the anchor rows of the BPM warp.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RequantizeEffect {
    pub snap: u16,
    pub lanes: Vec<usize>,
    /// Cells this effect may move. Recorded effects store the pre-image rows.
    /// Inferred effects store the rows the notes occupy now.
    pub cells: Vec<(i64, usize)>,
    pub whole_row: bool,
    pub regions: Vec<AppliedRegion>,
    pub mark_row: i64,
    pub split: bool,
    pub recorded: bool,
    pub anchor_before: i64,
    pub anchor_after: i64,
    /// Tempo the region returns to. Inferred undos measure original rows with this.
    #[serde(default)]
    pub baseline_bpm: f64,
    #[serde(default)]
    pub prior_markers: Vec<(i64, i64)>,
    #[serde(default)]
    pub prior_bpms: Vec<BpmSegment>,
    #[serde(default)]
    pub prior_stops: Vec<StopSegment>,
    #[serde(default)]
    pub prior_split: Option<SplitTiming>,
    /// Rows this effect changed, widened to the marker on each side.
    /// `(start, end)` in the coordinate space after the effect was applied.
    #[serde(default)]
    pub span: (i64, i64),
    /// Markers inside the span before the effect, `(position_48, sample)`.
    #[serde(default)]
    pub span_before: Vec<(i64, i64)>,
    /// Markers inside the span after the effect, `(position_48, sample)`.
    /// Empty on older files and on guessed effects; those never restore a snapshot.
    #[serde(default)]
    pub span_after: Vec<(i64, i64)>,
    /// Pieces created by one apply share this id. Zero means a legacy effect that stands alone.
    #[serde(default)]
    pub operation: u64,
}

pub const TAG: &str = "DDREAMREQUANT";

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RequantizeFile {
    charts: Vec<RequantizeChartRecord>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct RequantizeChartRecord {
    step_type: String,
    difficulty: String,
    effects: Vec<RequantizeEffect>,
}

pub fn encode_requantize(charts: &[Chart], effects: &[Vec<RequantizeEffect>]) -> String {
    let records: Vec<RequantizeChartRecord> = charts
        .iter()
        .enumerate()
        .filter_map(|(index, chart)| {
            let effects = effects.get(index)?;
            if effects.is_empty() {
                return None;
            }
            Some(RequantizeChartRecord {
                step_type: chart.step_type.clone(),
                difficulty: chart.difficulty.as_sm().to_owned(),
                effects: effects.clone(),
            })
        })
        .collect();
    if records.is_empty() {
        return String::new();
    }
    serde_json::to_string(&RequantizeFile { charts: records }).unwrap_or_default()
}

fn decode_requantize(payload: &str) -> Option<Vec<RequantizeChartRecord>> {
    let trimmed = payload.trim();
    if trimmed.is_empty() {
        return None;
    }
    serde_json::from_str::<RequantizeFile>(trimmed)
        .ok()
        .map(|file| file.charts)
}

pub fn apply_requantize_records(charts: &[Chart], payload: &str) -> Vec<Vec<RequantizeEffect>> {
    let mut lists = vec![Vec::new(); charts.len()];
    let Some(records) = decode_requantize(payload) else {
        return lists;
    };
    let mut used = vec![false; records.len()];
    for (index, chart) in charts.iter().enumerate() {
        let difficulty = chart.difficulty.as_sm();
        let Some(record_index) = records.iter().enumerate().position(|(slot, record)| {
            !used[slot]
                && crate::model::canonical_step_type(&record.step_type)
                    .eq_ignore_ascii_case(&crate::model::canonical_step_type(&chart.step_type))
                && record.difficulty.eq_ignore_ascii_case(difficulty)
        }) else {
            continue;
        };
        used[record_index] = true;
        lists[index] = records[record_index].effects.clone();
    }
    lists
}

pub fn head_cells_on_rows(chart: &Chart, rows: &BTreeSet<i64>) -> Vec<(i64, usize)> {
    let mut cells = Vec::new();
    for &row in rows {
        if let Some(notes) = chart.notes.get(&row) {
            for (lane, note) in notes.iter().enumerate() {
                if is_head(note.kind) {
                    cells.push((row, lane));
                }
            }
        }
    }
    cells
}

fn is_head(kind: NoteKind) -> bool {
    !matches!(kind, NoteKind::Empty | NoteKind::HoldEnd)
}

pub fn effect_mark_row(regions: &[AppliedRegion]) -> Option<i64> {
    regions
        .iter()
        .flat_map(|region| {
            region
                .moves
                .iter()
                .map(|(_, to)| *to)
                .chain(region.note_moves.iter().map(|(_, _, to)| *to))
        })
        .min()
}

/// Group items that share a timepoint. `window_seconds` is inclusive: notes
/// the recolorizer places within that gap stay on one marker.
pub fn cluster_timepoints<T: Copy>(items: &[(T, f64)], window_seconds: f64) -> Vec<Vec<T>> {
    let mut order: Vec<(usize, f64)> = items
        .iter()
        .enumerate()
        .map(|(index, (_, time))| (index, *time))
        .collect();
    order.sort_by(|left, right| left.1.partial_cmp(&right.1).unwrap_or(std::cmp::Ordering::Equal));
    let mut groups: Vec<Vec<T>> = Vec::new();
    let mut origin = f64::NAN;
    for (index, time) in order {
        if groups.is_empty() || time - origin > window_seconds {
            origin = time;
            groups.push(vec![items[index].0]);
        } else {
            groups.last_mut().unwrap().push(items[index].0);
        }
    }
    groups
}

fn row_after_shifts(effect: &RequantizeEffect, mut row: i64) -> i64 {
    for region in &effect.regions {
        if region.inserted > 0 && row >= region.shift_from {
            row += region.inserted;
        }
    }
    row
}

fn destination_row(effect: &RequantizeEffect, mut row: i64, lane: usize) -> i64 {
    for region in &effect.regions {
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

/// One marker per timepoint. A single timepoint is returned unchanged, prior
/// and all. Several timepoints become separate effects whose note undo does
/// not restore the timing snapshot of the whole recolor, so the others stay.
pub fn split_effect_into_timepoints(
    effect: &RequantizeEffect,
    track: &SyncTrack,
) -> Vec<RequantizeEffect> {
    if effect.cells.len() <= 1 {
        return vec![effect.clone()];
    }
    let rate = track.sample_rate.max(1) as f64;
    let mut row_time: BTreeMap<i64, f64> = BTreeMap::new();
    for &(row, lane) in &effect.cells {
        let current = destination_row(effect, row, lane);
        let restored = row_after_shifts(effect, row);
        if current != restored {
            row_time.insert(row, track.sample_at_position(current as f64) as f64 / rate);
        }
    }
    let active = |lane: usize| effect.lanes.is_empty() || effect.lanes.contains(&lane);
    let time_of = |row: i64, lane: usize| {
        row_time.get(&row).copied().unwrap_or_else(|| {
            let current = destination_row(effect, row, lane);
            track.sample_at_position(current as f64) as f64 / rate
        })
    };
    let timed: Vec<((i64, usize), f64)> = effect
        .cells
        .iter()
        .filter(|(_, lane)| active(*lane))
        .map(|&(row, lane)| ((row, lane), time_of(row, lane)))
        .collect();
    let mut groups = cluster_timepoints(&timed, VICINITY_SECONDS);
    if groups.len() <= 1 {
        return vec![effect.clone()];
    }
    // Switched-off columns ride along with the nearest timepoint so turning
    // them back on can requantize them again.
    for &(row, lane) in effect.cells.iter().filter(|(_, lane)| !active(*lane)) {
        let time = time_of(row, lane);
        let nearest = groups
            .iter()
            .enumerate()
            .min_by(|(_, left), (_, right)| {
                let distance = |group: &Vec<(i64, usize)>| {
                    group
                        .iter()
                        .map(|&(row, lane)| (time_of(row, lane) - time).abs())
                        .fold(f64::INFINITY, f64::min)
                };
                distance(left).total_cmp(&distance(right))
            })
            .map(|(index, _)| index)
            .unwrap_or(0);
        groups[nearest].push((row, lane));
    }
    let idle = effect
        .regions
        .iter()
        .all(|region| region.moves.is_empty() && region.note_moves.is_empty());
    let mut pieces = Vec::with_capacity(groups.len());
    for mut cells in groups {
        cells.sort_unstable();
        cells.dedup();
        let source_rows: BTreeSet<i64> = cells.iter().map(|(row, _)| *row).collect();
        let source_cells: BTreeSet<(i64, usize)> = cells.iter().copied().collect();
        let mut regions = Vec::new();
        for region in &effect.regions {
            let mut moves = Vec::new();
            for &(from, _) in &region.moves {
                if !source_rows.contains(&from) {
                    continue;
                }
                let restored = row_after_shifts(effect, from);
                let current = destination_row(effect, from, cells[0].1);
                if current != restored {
                    moves.push((restored, current));
                }
            }
            moves.sort_unstable();
            moves.dedup();
            let note_moves: Vec<(i64, usize, i64)> = region
                .note_moves
                .iter()
                .filter(|(from, lane, _)| source_cells.contains(&(*from, *lane)))
                .map(|(from, lane, _)| {
                    let restored = row_after_shifts(effect, *from);
                    let current = destination_row(effect, *from, *lane);
                    (restored, *lane, current)
                })
                .filter(|(from, _, to)| from != to)
                .collect();
            if moves.is_empty() && note_moves.is_empty() {
                continue;
            }
            regions.push(AppliedRegion {
                shift_from: 0,
                inserted: 0,
                moves,
                note_moves,
                ..AppliedRegion::default()
            });
        }
        let mark_row = regions
            .iter()
            .flat_map(|region| {
                region
                    .moves
                    .iter()
                    .map(|(_, to)| *to)
                    .chain(region.note_moves.iter().map(|(_, _, to)| *to))
            })
            .min()
            .unwrap_or_else(|| cells.iter().map(|(row, _)| *row).min().unwrap_or(0));
        let lanes = if effect.lanes.is_empty() {
            Vec::new()
        } else {
            let mut lanes: Vec<usize> = cells
                .iter()
                .map(|(_, lane)| *lane)
                .filter(|lane| effect.lanes.contains(lane))
                .collect();
            lanes.sort_unstable();
            lanes.dedup();
            lanes
        };
        pieces.push(RequantizeEffect {
            snap: effect.snap,
            lanes,
            cells,
            whole_row: effect.whole_row,
            regions: effect.regions.clone(),
            mark_row,
            split: effect.split,
            recorded: true,
            anchor_before: effect.anchor_before,
            anchor_after: effect.anchor_after,
            baseline_bpm: effect.baseline_bpm,
            prior_markers: if idle {
                effect.prior_markers.clone()
            } else {
                Vec::new()
            },
            prior_bpms: if idle {
                effect.prior_bpms.clone()
            } else {
                Vec::new()
            },
            prior_stops: if idle {
                effect.prior_stops.clone()
            } else {
                Vec::new()
            },
            prior_split: if idle { effect.prior_split.clone() } else { None },
            // The marker snapshot belongs to the whole apply. Every piece keeps
            // it so deleting the operation can put those rows back; note undo
            // for one timepoint still does not use `prior_*`.
            span: effect.span,
            span_before: effect.span_before.clone(),
            span_after: effect.span_after.clone(),
            operation: effect.operation,
        });
    }
    pieces.sort_by_key(|effect| effect.mark_row);
    pieces
}

/// Note moves for one timepoint, as `(placed row, lane, restored row)`.
pub fn timepoint_undo(effect: &RequantizeEffect) -> Option<GeometricUndo> {
    let mut moves = Vec::new();
    for region in &effect.regions {
        for &(from, to) in &region.moves {
            if from != to {
                moves.push((to, 0usize, from));
            }
        }
        for &(from, lane, to) in &region.note_moves {
            if from != to {
                moves.push((to, lane, from));
            }
        }
    }
    if moves.is_empty() {
        return None;
    }
    let mut rows: Vec<i64> = moves.iter().flat_map(|(placed, _, restored)| [*placed, *restored]).collect();
    rows.sort_unstable();
    Some(GeometricUndo {
        anchor_before: rows[0],
        anchor_after: *rows.last().unwrap(),
        inserted: 0,
        moves,
    })
}

pub fn map_row_forward(row: i64, regions: &[AppliedRegion]) -> i64 {
    let mut row = row;
    for region in regions {
        if let Some((_, to)) = region.moves.iter().find(|(from, _)| *from == row) {
            row = *to;
            continue;
        }
        if region.inserted > 0 && row >= region.shift_from {
            row += region.inserted;
        }
    }
    row
}

pub fn map_row_inverse(row: i64, regions: &[AppliedRegion]) -> i64 {
    let mut row = row;
    for region in regions.iter().rev() {
        if let Some((from, _)) = region.moves.iter().find(|(_, to)| *to == row) {
            row = *from;
            continue;
        }
        if region.inserted > 0 && row >= region.shift_from + region.inserted {
            row -= region.inserted;
        }
    }
    row
}

pub fn nudge_effect(effect: &mut RequantizeEffect, regions: &[AppliedRegion]) {
    effect.mark_row = map_row_forward(effect.mark_row, regions);
    if !effect.recorded {
        effect.anchor_before = map_row_forward(effect.anchor_before, regions);
        effect.anchor_after = map_row_forward(effect.anchor_after, regions);
        for cell in &mut effect.cells {
            cell.0 = map_row_forward(cell.0, regions);
        }
    }
}

pub fn rewind_effect(effect: &mut RequantizeEffect, regions: &[AppliedRegion], cells: bool) {
    effect.mark_row = map_row_inverse(effect.mark_row, regions);
    if cells {
        effect.anchor_before = map_row_inverse(effect.anchor_before, regions);
        effect.anchor_after = map_row_inverse(effect.anchor_after, regions);
        for cell in &mut effect.cells {
            cell.0 = map_row_inverse(cell.0, regions);
        }
    }
}

/// Move notes and inserted beats back to where they were before `effect`.
/// Timing markers are restored by the caller from `prior_markers` / `prior_split`.
pub fn undo_recorded_notes(charts: &mut [Chart], chart_index: usize, effect: &RequantizeEffect) {
    for region in effect.regions.iter().rev() {
        // A whole-row effect with columns switched off was applied per note,
        // so undo whichever kind of move the region recorded.
        if !region.moves.is_empty() {
            let indexes: Vec<usize> = if effect.split {
                vec![chart_index]
            } else {
                (0..charts.len())
                    .filter(|index| charts[*index].split_timing.is_none())
                    .collect()
            };
            for index in indexes {
                if let Some(chart) = charts.get_mut(index) {
                    inverse_row_moves(chart, &region.moves);
                }
            }
        }
        if let Some(chart) = charts.get_mut(chart_index) {
            let back: Vec<(i64, usize, i64)> = region
                .note_moves
                .iter()
                .map(|&(old_row, lane, new_row)| (new_row, lane, old_row))
                .collect();
            move_note_lanes(chart, &back);
        }
        if region.inserted > 0 {
            let from = region.shift_from + region.inserted;
            if effect.split {
                if let Some(chart) = charts.get_mut(chart_index) {
                    let lost = chart.shift_all_rows_from(from, -region.inserted);
                    debug_assert_eq!(lost, 0, "requantize undo overwrote notes");
                }
            } else {
                for chart in charts.iter_mut() {
                    if chart.split_timing.is_some() {
                        continue;
                    }
                    let lost = chart.shift_all_rows_from(from, -region.inserted);
                    debug_assert_eq!(lost, 0, "requantize undo overwrote notes");
                }
            }
        }
    }
}

fn inverse_row_moves(chart: &mut Chart, moves: &[(i64, i64)]) {
    let taken: Vec<(i64, Vec<Note>)> = moves
        .iter()
        .filter_map(|(from, to)| chart.notes.remove(to).map(|notes| (*from, notes)))
        .collect();
    for (row, notes) in taken {
        chart.notes.insert(row, notes);
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeometricUndo {
    pub anchor_before: i64,
    pub anchor_after: i64,
    pub inserted: i64,
    /// `(placed_row, lane, restored_row)` in the current coordinate space.
    pub moves: Vec<(i64, usize, i64)>,
}

/// Recover pre-requantize rows from audio time and the tempo outside the warp.
pub fn plan_geometric_undo(track: &SyncTrack, effect: &RequantizeEffect) -> Option<GeometricUndo> {
    if effect.cells.is_empty() || effect.anchor_after <= effect.anchor_before {
        return None;
    }
    let anchor_before = effect.anchor_before;
    let anchor_after = effect.anchor_after;
    let sample_before = track.sample_at_position(anchor_before as f64);
    let sample_after = track.sample_at_position(anchor_after as f64);
    let bpm = if effect.baseline_bpm > 1.0 {
        effect.baseline_bpm
    } else {
        track.bpm_at_row(anchor_before).max(1.0)
    };
    let rate = track.sample_rate.max(1) as f64;
    let rows_between = |sample: i64| {
        let seconds = (sample - sample_before) as f64 / rate;
        (seconds * bpm / 60.0 * ROWS_PER_BEAT as f64).round() as i64
    };
    let expected_span = rows_between(sample_after).max(0);
    let raw_inserted = anchor_after - anchor_before - expected_span;
    let inserted = if raw_inserted.abs() < ROWS_PER_BEAT / 2 {
        0
    } else {
        (raw_inserted as f64 / ROWS_PER_BEAT as f64).round() as i64 * ROWS_PER_BEAT
    };
    let mut moves = Vec::new();
    for &(row, lane) in &effect.cells {
        let sample = track.sample_at_position(row as f64);
        let mut restored = anchor_before + rows_between(sample);
        if restored < anchor_before {
            restored = anchor_before;
        }
        let limit = anchor_after - inserted.max(0);
        if restored >= limit {
            restored = (limit - 1).max(anchor_before);
        }
        if restored != row {
            moves.push((row, lane, restored));
        }
    }
    Some(GeometricUndo {
        anchor_before,
        anchor_after,
        inserted,
        moves,
    })
}

/// Where each kept time lands after an inferred undo.
///
/// `before` maps a row to the sample it had before notes moved. A moved note
/// keeps the sample of the row it left. Every other row keeps its own sample,
/// shifted back when the undo removes inserted beats.
pub fn samples_after_inferred_undo(
    before: &BTreeMap<i64, i64>,
    undo: &GeometricUndo,
) -> BTreeMap<i64, i64> {
    let inserted = undo.inserted.max(0);
    let placed: BTreeSet<i64> = undo.moves.iter().map(|move_| move_.0).collect();
    let mut pins = BTreeMap::new();
    for (&row, &sample) in before {
        if placed.contains(&row) {
            continue;
        }
        let new_row = if inserted > 0 && row >= undo.anchor_after {
            row - inserted
        } else {
            row
        };
        pins.insert(new_row, sample);
    }
    for &(placed_row, _, restored) in &undo.moves {
        let Some(&sample) = before.get(&placed_row) else {
            continue;
        };
        let new_row = if inserted > 0 && restored >= undo.anchor_after {
            restored - inserted
        } else {
            restored
        };
        pins.insert(new_row, sample);
    }
    pins
}

/// Replace timing markers from `start` through `end` so those rows land on
/// `pins`. Rows outside the span keep their markers. Returns `false` without
/// changing the track when a pin would have to move backward or past the next
/// marker; those cases used to clamp and drop pins, which broke the clock.
pub fn repin_span(track: &mut SyncTrack, start: i64, end: i64, pins: &BTreeMap<i64, i64>) -> bool {
    if end <= start {
        return false;
    }
    let mut markers: Vec<Marker> = track
        .markers
        .iter()
        .filter(|marker| marker.position_48 < start || marker.position_48 > end)
        .cloned()
        .collect();
    let mut ordered: Vec<(i64, i64)> = pins
        .iter()
        .filter(|(row, _)| **row >= start && **row <= end)
        .map(|(row, sample)| (*row, *sample))
        .collect();
    ordered.sort_by_key(|(row, _)| *row);
    ordered.dedup_by_key(|(row, _)| *row);
    let mut previous = markers
        .iter()
        .filter(|marker| marker.position_48 < start)
        .map(|marker| marker.sample)
        .max();
    let next_limit = markers
        .iter()
        .filter(|marker| marker.position_48 > end)
        .map(|marker| marker.sample)
        .min();
    for (row, sample) in ordered {
        if let Some(prev) = previous {
            if sample <= prev {
                return false;
            }
        }
        if let Some(limit) = next_limit {
            if sample >= limit {
                return false;
            }
        }
        previous = Some(sample);
        markers.push(Marker {
            sample,
            position_48: row,
            selected: false,
            locked: false,
            bpm_change: false,
        });
    }
    track.replace_markers(markers);
    true
}

/// Heads whose audio time is within `seconds` of a seed cell, plus the seeds.
/// `occupied` cells belong to another effect and stay with it.
pub fn merge_vicinity_cells(
    chart: &Chart,
    track: &SyncTrack,
    seeds: &[(i64, usize)],
    occupied: &BTreeSet<(i64, usize)>,
    seconds: f64,
) -> Vec<(i64, usize)> {
    let rate = track.sample_rate.max(1) as f64;
    let window = (seconds.abs() * rate).round().max(1.0) as i64;
    let seed_samples: Vec<i64> = seeds
        .iter()
        .map(|(row, _)| track.sample_at_position(*row as f64))
        .collect();
    let mut cells = Vec::new();
    for (row, notes) in &chart.notes {
        for (lane, note) in notes.iter().enumerate() {
            if !is_head(note.kind) {
                continue;
            }
            let cell = (*row, lane);
            if occupied.contains(&cell) && !seeds.contains(&cell) {
                continue;
            }
            let sample = track.sample_at_position(*row as f64);
            let near = seed_samples
                .iter()
                .any(|seed| (sample - *seed).abs() <= window);
            if near || seeds.contains(&cell) {
                cells.push(cell);
            }
        }
    }
    for &seed in seeds {
        if !cells.contains(&seed) {
            cells.push(seed);
        }
    }
    cells.sort_unstable();
    cells.dedup();
    cells
}

pub fn apply_geometric_notes(
    charts: &mut [Chart],
    chart_index: usize,
    undo: &GeometricUndo,
    split: bool,
    whole_row: bool,
) {
    if let Some(chart) = charts.get_mut(chart_index) {
        move_note_lanes(chart, &undo.moves);
    }
    if whole_row && !split {
        let mut pairs = Vec::new();
        let mut seen = BTreeSet::new();
        for &(placed, _, restored) in &undo.moves {
            if seen.insert((placed, restored)) {
                // `(original, current)` so the row at `current` moves back to `original`.
                pairs.push((restored, placed));
            }
        }
        for (index, chart) in charts.iter_mut().enumerate() {
            if index == chart_index || chart.split_timing.is_some() {
                continue;
            }
            inverse_row_moves(chart, &pairs);
        }
    }
    if undo.inserted > 0 {
            if split {
            if let Some(chart) = charts.get_mut(chart_index) {
                let lost = chart.shift_all_rows_from(undo.anchor_after, -undo.inserted);
                debug_assert_eq!(lost, 0, "requantize undo overwrote notes");
            }
        } else {
            for chart in charts.iter_mut() {
                if chart.split_timing.is_some() {
                    continue;
                }
                let lost = chart.shift_all_rows_from(undo.anchor_after, -undo.inserted);
                debug_assert_eq!(lost, 0, "requantize undo overwrote notes");
            }
        }
    }
}

fn same_tempo(left: f64, right: f64) -> bool {
    let scale = left.abs().max(right.abs()).max(1.0);
    (left - right).abs() <= (scale * 0.01).max(0.05)
}

/// Tempo shared by the most segments. A requantize leaves the song tempo in
/// place and only warps a short span, so that tempo is the one to measure
/// original rows against. Ties prefer the later segment, which is the tempo
/// a warp returns to when the opening segment was overwritten.
/// The winning tempo is clear when the next most common tempo has fewer than
/// half as many segments. A song that spends similar time at two tempos is a
/// tempo change, not a requantize.
fn baseline_is_clear(segments: &[BpmSegment], baseline: f64) -> bool {
    let winner = segments
        .iter()
        .filter(|segment| same_tempo(segment.bpm, baseline))
        .count();
    let mut best_other = 0usize;
    let mut seen: Vec<f64> = Vec::new();
    for segment in segments {
        if same_tempo(segment.bpm, baseline) {
            continue;
        }
        if seen.iter().any(|bpm| same_tempo(*bpm, segment.bpm)) {
            continue;
        }
        seen.push(segment.bpm);
        let count = segments
            .iter()
            .filter(|other| same_tempo(other.bpm, segment.bpm))
            .count();
        best_other = best_other.max(count);
    }
    // One-off warp tempos are not a second song tempo. Ageha-shaped files
    // repeat both tempos, and the runner-up is then at least half the winner.
    best_other < 2 || best_other * 2 < winner
}

fn song_baseline_bpm(segments: &[BpmSegment]) -> f64 {
    let mut best_bpm = segments[0].bpm;
    let mut best_count = 0usize;
    let mut best_row = i64::MIN;
    for candidate in segments {
        let count = segments
            .iter()
            .filter(|segment| same_tempo(segment.bpm, candidate.bpm))
            .count();
        if count > best_count || (count == best_count && candidate.row >= best_row) {
            best_count = count;
            best_bpm = candidate.bpm;
            best_row = candidate.row;
        }
    }
    best_bpm
}

fn row_seconds(segments: &[BpmSegment], row: i64) -> f64 {
    let mut time = 0.0;
    for window in segments.windows(2) {
        let start = window[0].row;
        let end = window[1].row;
        let bpm = window[0].bpm.max(0.001);
        if row <= start {
            return time;
        }
        let stop = row.min(end);
        time += (stop - start) as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm;
        if row <= end {
            return time;
        }
    }
    if let Some(last) = segments.last() {
        if row > last.row {
            let bpm = last.bpm.max(0.001);
            time += (row - last.row) as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm;
        }
    }
    time
}

fn head_cells_at(chart: &Chart, row: i64) -> Vec<(i64, usize)> {
    chart
        .notes
        .get(&row)
        .map(|notes| {
            notes
                .iter()
                .enumerate()
                .filter(|(_, note)| is_head(note.kind))
                .map(|(lane, _)| (row, lane))
                .collect()
        })
        .unwrap_or_default()
}

/// Rows a requantize rewrote, from its regions alone.
pub fn span_from_regions(regions: &[AppliedRegion]) -> Option<(i64, i64)> {
    let mut lo = i64::MAX;
    let mut hi = i64::MIN;
    let mut any = false;
    for region in regions {
        if region.inserted > 0 {
            any = true;
            lo = lo.min(region.shift_from);
            hi = hi.max(region.shift_from.saturating_add(region.inserted));
        }
        for &(from, to) in &region.moves {
            any = true;
            lo = lo.min(from.min(to));
            hi = hi.max(from.max(to));
        }
        for &(from, _, to) in &region.note_moves {
            any = true;
            lo = lo.min(from.min(to));
            hi = hi.max(from.max(to));
        }
    }
    any.then_some((lo, hi))
}

/// Widen `span` to the marker at or before the start and at or after the end.
pub fn extend_span_to_markers(span: (i64, i64), positions: impl IntoIterator<Item = i64>) -> (i64, i64) {
    let (mut lo, mut hi) = span;
    let positions: Vec<i64> = positions.into_iter().collect();
    if let Some(edge) = positions.iter().copied().filter(|position| *position <= lo).max() {
        lo = edge;
    }
    if let Some(edge) = positions.iter().copied().filter(|position| *position >= hi).min() {
        hi = edge;
    }
    (lo, hi)
}

/// Markers whose position is inside `span`, as `(position_48, sample)`, sorted.
pub fn markers_in_span(markers: &[(i64, i64)], span: (i64, i64)) -> Vec<(i64, i64)> {
    let mut inside: Vec<(i64, i64)> = markers
        .iter()
        .copied()
        .filter(|(position, _)| *position >= span.0 && *position <= span.1)
        .collect();
    inside.sort_by_key(|(position, _)| *position);
    inside
}

/// Sample difference of the marker at `edge`. Zero when either side lacks it.
pub fn sample_delta_at_edge(current: &[(i64, i64)], recorded: &[(i64, i64)], edge: i64) -> i64 {
    let current = current.iter().find(|(position, _)| *position == edge).map(|(_, sample)| *sample);
    let recorded = recorded.iter().find(|(position, _)| *position == edge).map(|(_, sample)| *sample);
    match (current, recorded) {
        (Some(current), Some(recorded)) => current - recorded,
        _ => 0,
    }
}

/// True when `current` is `recorded` with every sample shifted by `sample_delta`.
pub fn span_markers_match(current: &[(i64, i64)], recorded: &[(i64, i64)], sample_delta: i64) -> bool {
    if current.len() != recorded.len() {
        return false;
    }
    current.iter().zip(recorded).all(|(left, right)| {
        left.0 == right.0 && left.1 == right.1.saturating_add(sample_delta)
    })
}

/// A guessed undo that would delete beats under unrelated notes, land on an
/// occupied cell, or remove more beats than the region contains.
pub fn geometric_undo_is_lossless(
    charts: &[Chart],
    chart_index: usize,
    split: bool,
    undo: &GeometricUndo,
    effect_cells: &[(i64, usize)],
) -> bool {
    let span = undo.anchor_after - undo.anchor_before;
    if undo.inserted > span {
        return false;
    }
    let cells: BTreeSet<(i64, usize)> = effect_cells.iter().copied().collect();
    if undo.inserted > 0 {
        let start = undo.anchor_after - undo.inserted;
        let indexes: Vec<usize> = if split {
            vec![chart_index]
        } else {
            (0..charts.len()).collect()
        };
        for index in indexes {
            let Some(chart) = charts.get(index) else {
                continue;
            };
            for (row, notes) in chart.notes.range(start..undo.anchor_after) {
                for (lane, note) in notes.iter().enumerate() {
                    if matches!(note.kind, NoteKind::Empty | NoteKind::HoldEnd) {
                        continue;
                    }
                    if !cells.contains(&(*row, lane)) {
                        return false;
                    }
                }
            }
        }
    }
    let Some(chart) = charts.get(chart_index) else {
        return false;
    };
    for &(placed, lane, restored) in &undo.moves {
        if restored == placed {
            continue;
        }
        let occupant = chart
            .notes
            .get(&restored)
            .and_then(|notes| notes.get(lane))
            .map(|note| note.kind)
            .unwrap_or(NoteKind::Empty);
        if !matches!(occupant, NoteKind::Empty | NoteKind::HoldEnd) {
            return false;
        }
    }
    true
}

/// Shift every row this effect stores. Returns `false` when a deleted beat
/// contained one of its notes or a span edge; the rows are still moved so
/// nothing keeps pointing at the deleted area.
pub fn shift_effect_rows(effect: &mut RequantizeEffect, from: i64, delta: i64) -> bool {
    if delta == 0 {
        return true;
    }
    let mut reversible = true;
    if delta < 0 {
        let deleted_lo = from + delta;
        let deleted_hi = from;
        let in_gap = |row: i64| row >= deleted_lo && row < deleted_hi;
        if effect.cells.iter().any(|(row, _)| in_gap(*row))
            || (effect.span.1 > effect.span.0 && (in_gap(effect.span.0) || in_gap(effect.span.1)))
        {
            reversible = false;
        }
        for region in &effect.regions {
            if in_gap(region.anchor_before)
                || in_gap(region.anchor_after)
                || in_gap(region.shift_from)
                || region.added_markers.iter().any(|(row, _)| in_gap(*row))
                || region.removed_markers.iter().any(|(row, _)| in_gap(*row))
            {
                reversible = false;
            }
        }
        effect.cells.retain(|(row, _)| !in_gap(*row));
    }
    let shift = |row: &mut i64| {
        if *row >= from {
            *row += delta;
        }
    };
    for cell in &mut effect.cells {
        shift(&mut cell.0);
    }
    shift(&mut effect.mark_row);
    shift(&mut effect.anchor_before);
    shift(&mut effect.anchor_after);
    shift(&mut effect.span.0);
    shift(&mut effect.span.1);
    for marker in effect
        .span_before
        .iter_mut()
        .chain(effect.span_after.iter_mut())
    {
        shift(&mut marker.0);
    }
        for region in &mut effect.regions {
        shift(&mut region.shift_from);
        shift(&mut region.anchor_before);
        shift(&mut region.anchor_after);
        for (from_row, to_row) in &mut region.moves {
            shift(from_row);
            shift(to_row);
        }
        for (from_row, _, to_row) in &mut region.note_moves {
            shift(from_row);
            shift(to_row);
        }
        for marker in region
            .removed_markers
            .iter_mut()
            .chain(region.added_markers.iter_mut())
        {
            shift(&mut marker.0);
        }
    }
    for (_, position) in &mut effect.prior_markers {
        shift(position);
    }
    for segment in &mut effect.prior_bpms {
        shift(&mut segment.row);
    }
    for stop in &mut effect.prior_stops {
        shift(&mut stop.row);
    }
    if let Some(timing) = &mut effect.prior_split {
        for segment in &mut timing.bpms {
            shift(&mut segment.row);
        }
        for stop in &mut timing.stops {
            shift(&mut stop.row);
        }
        for delay in &mut timing.delays {
            shift(&mut delay.row);
        }
        for warp in &mut timing.warps {
            shift(&mut warp.row);
        }
    }
    reversible
}

/// BPM warps that leave the song tempo and return to it. Notes that keep their
/// original row are anchors. Notes whose audio time belongs on a different row
/// were moved, and each snap among them is one requantize.
///
/// Real tempo changes are not requantizes. A warp that starts at the first BPM
/// segment, covers a stop, lasts four beats or more, or sits in a song whose
/// two most common tempos are close in count is left alone.
pub fn detect_requantize_effects(
    chart: &Chart,
    bpms: &[BpmSegment],
    stops: &[StopSegment],
    delays: &[DelaySegment],
    warps: &[WarpSegment],
) -> Vec<RequantizeEffect> {
    if bpms.len() < 2 {
        return Vec::new();
    }
    let mut segments = bpms.to_vec();
    segments.sort_by_key(|segment| segment.row);
    segments.dedup_by(|right, left| right.row == left.row);
    let baseline = song_baseline_bpm(&segments);
    if !baseline_is_clear(&segments, baseline) {
        return Vec::new();
    }
    let mut effects = Vec::new();
    let mut index = 0;
    while index < segments.len() {
        if same_tempo(segments[index].bpm, baseline) {
            index += 1;
            continue;
        }
        let start = index;
        while index < segments.len() && !same_tempo(segments[index].bpm, baseline) {
            index += 1;
        }
        let end = index;
        if end >= segments.len() {
            break;
        }
        // A departure that opens the song has no earlier anchor. A long one is
        // rejected below as a real tempo change. A short one is still a
        // requantize of the first notes, which the existing round-trip tests cover.
        let left = if start == 0 { 0 } else { start - 1 };
        let left_row = segments[left].row;
        let right_row = segments[end].row;
        let blocked = stops.iter().any(|stop| stop.row >= left_row && stop.row < right_row)
            || delays
                .iter()
                .any(|delay| delay.row >= left_row && delay.row < right_row)
            || warps
                .iter()
                .any(|warp| warp.row >= left_row && warp.row < right_row);
        if blocked {
            continue;
        }
        let long_tempo = segments[start..end].iter().enumerate().any(|(offset, segment)| {
            let next = segments
                .get(start + offset + 1)
                .map(|next| next.row)
                .unwrap_or(right_row);
            next - segment.row >= 4 * ROWS_PER_BEAT
        });
        if long_tempo {
            continue;
        }
        let origin = row_seconds(&segments, left_row);
        let mut pins: Vec<(i64, bool, u16)> = Vec::new();
        for segment in &segments[left..=end] {
            let cells = head_cells_at(chart, segment.row);
            if cells.is_empty() {
                continue;
            }
            let elapsed = row_seconds(&segments, segment.row) - origin;
            let original =
                left_row + (elapsed * baseline / 60.0 * ROWS_PER_BEAT as f64).round() as i64;
            let snap = quantization_for_row(segment.row);
            pins.push((segment.row, (original - segment.row).abs() > 1, snap));
        }
        let mut bounds = vec![left_row];
        for &(row, moved, _) in &pins {
            if !moved {
                bounds.push(row);
            }
        }
        bounds.push(right_row);
        bounds.sort_unstable();
        bounds.dedup();
        for pair in bounds.windows(2) {
            let (before, after) = (pair[0], pair[1]);
            let mut snaps: Vec<u16> = pins
                .iter()
                .filter(|pin| pin.1 && pin.0 > before && pin.0 < after)
                .map(|pin| pin.2)
                .collect();
            snaps.sort_unstable();
            snaps.dedup();
            for snap in snaps {
                let mut cells = Vec::new();
                for &(row, moved, pin_snap) in &pins {
                    if moved && pin_snap == snap && row > before && row < after {
                        cells.extend(head_cells_at(chart, row));
                    }
                }
                if cells.is_empty() {
                    continue;
                }
                let timed: Vec<((i64, usize), f64)> = cells
                    .iter()
                    .map(|cell| (*cell, row_seconds(&segments, cell.0)))
                    .collect();
                for group in cluster_timepoints(&timed, VICINITY_SECONDS) {
                    let mut group_lanes: Vec<usize> = group.iter().map(|(_, lane)| *lane).collect();
                    group_lanes.sort_unstable();
                    group_lanes.dedup();
                    let mark_row = group.iter().map(|(row, _)| *row).min().unwrap_or(before);
                    effects.push(RequantizeEffect {
                        snap,
                        lanes: group_lanes,
                        cells: group,
                        whole_row: true,
                        regions: Vec::new(),
                        mark_row,
                        split: false,
                        recorded: false,
                        anchor_before: before,
                        anchor_after: after,
                        baseline_bpm: baseline,
                        prior_markers: Vec::new(),
                        prior_bpms: Vec::new(),
                        prior_stops: Vec::new(),
                        prior_split: None,
                        span: (0, 0),
                        span_before: Vec::new(),
                        span_after: Vec::new(),
                        operation: 0,
                    });
                }
            }
        }
    }
    effects
}

pub fn shift_timing_row(row: &mut i64, from: i64, delta: i64) {
    if delta != 0 && *row >= from {
        *row += delta;
    }
}

/// Drop a split-timing requantize warp and put the rows back where they were.
///
/// The tempo written on `anchor_before` is the warp's opening pin, not the
/// song tempo. Clearing only the interior pins would leave that slow (or
/// fast) tempo in force until `anchor_after`, so every later note would
/// drift. The cleared span is given the single tempo that keeps the same
/// audio duration, including when inserted beats are removed.
pub fn unshift_split_timing(
    timing: &mut SplitTiming,
    anchor_before: i64,
    anchor_after: i64,
    inserted: i64,
    baseline_bpm: f64,
) {
    let removed = inserted.max(0);
    let span_rows = anchor_after - removed - anchor_before;
    let seconds =
        row_seconds(&timing.bpms, anchor_after) - row_seconds(&timing.bpms, anchor_before);
    let bpm = if span_rows > 0 && seconds > 1e-9 {
        span_rows as f64 / ROWS_PER_BEAT as f64 * 60.0 / seconds
    } else if baseline_bpm > 1.0 {
        baseline_bpm
    } else {
        0.0
    };
    timing.bpms.retain(|segment| {
        segment.row <= anchor_before || segment.row >= anchor_after
    });
    if inserted > 0 {
        for segment in &mut timing.bpms {
            shift_timing_row(&mut segment.row, anchor_after, -inserted);
        }
        for stop in &mut timing.stops {
            shift_timing_row(&mut stop.row, anchor_after, -inserted);
        }
        for delay in &mut timing.delays {
            shift_timing_row(&mut delay.row, anchor_after, -inserted);
        }
        for warp in &mut timing.warps {
            shift_timing_row(&mut warp.row, anchor_after, -inserted);
        }
        for fake in &mut timing.fakes {
            shift_timing_row(&mut fake.row, anchor_after, -inserted);
        }
        for scroll in &mut timing.scrolls {
            shift_timing_row(&mut scroll.row, anchor_after, -inserted);
        }
        for speed in &mut timing.speeds {
            shift_timing_row(&mut speed.row, anchor_after, -inserted);
        }
        for label in &mut timing.labels {
            shift_timing_row(&mut label.row, anchor_after, -inserted);
        }
    }
    if bpm > 1.0 && span_rows > 0 {
        if let Some(segment) = timing
            .bpms
            .iter_mut()
            .find(|segment| segment.row == anchor_before)
        {
            segment.bpm = bpm;
        } else {
            timing.bpms.push(BpmSegment {
                row: anchor_before,
                bpm,
            });
        }
    }
    timing.bpms = crate::model::collapse_duplicate_bpms(&timing.bpms);
}

/// Put markers inside a recorded requantize back. Markers outside `span` stay.
///
/// The closed span is replaced by `span_before`, edges included. Leaving the
/// current edge in place kept a note-preserving sub-beat when the effect had
/// pinned that boundary row.
pub fn restore_span_markers(track: &mut SyncTrack, effect: &RequantizeEffect) {
    let inserted: i64 = effect.regions.iter().map(|region| region.inserted.max(0)).sum();
    let end = effect.span.1;
    if inserted > 0 {
        track.shift_positions_from(end, -inserted);
    }
    let pre_end = end - inserted;
    let current_edge = track
        .markers
        .iter()
        .find(|marker| marker.position_48 == effect.span.0)
        .map(|marker| marker.sample);
    let recorded_edge = effect
        .span_before
        .iter()
        .find(|(position, _)| *position == effect.span.0)
        .map(|(_, sample)| *sample);
    let delta = match (current_edge, recorded_edge) {
        (Some(current), Some(recorded)) => current - recorded,
        _ => 0,
    };
    track
        .markers
        .retain(|marker| marker.position_48 < effect.span.0 || marker.position_48 > pre_end);
    for &(position, sample) in &effect.span_before {
        if position < effect.span.0 || position > pre_end {
            continue;
        }
        track.markers.push(Marker {
            sample: sample + delta,
            position_48: position,
            selected: false,
            locked: false,
            bpm_change: false,
        });
    }
    let markers = track.markers.clone();
    track.replace_markers(markers);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::model::{BpmSegment, Note, Song, SplitTiming};

    const SAMPLE_RATE: u32 = 48_000;

    fn chart(rows: &[(i64, &[NoteKind])]) -> Chart {
        Chart {
            step_type: "dance-single".to_owned(),
            notes: rows
                .iter()
                .map(|(row, kinds)| {
                    (
                        *row,
                        kinds
                            .iter()
                            .map(|kind| Note {
                                kind: *kind,
                                player: 0,
                            })
                            .collect(),
                    )
                })
                .collect(),
            measure_rows: vec![4],
            ..Default::default()
        }
    }

    fn tap_row(row: i64) -> (i64, &'static [NoteKind]) {
        (
            row,
            &[
                NoteKind::Tap,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ],
        )
    }

    fn track_at_120() -> SyncTrack {
        let song = Song {
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            ..Default::default()
        };
        SyncTrack::from_song(&song, SAMPLE_RATE, SAMPLE_RATE as i64 * 60)
    }

    fn times(track: &SyncTrack, chart: &Chart) -> BTreeMap<i64, i64> {
        chart
            .notes
            .keys()
            .map(|row| (*row, track.sample_at_position(*row as f64)))
            .collect()
    }

    #[test]
    fn apply_row_ops_replays_shifts_and_simultaneous_moves() {
        let ops = vec![
            RowOp::Move(vec![(12, 24), (24, 32)]),
            RowOp::Shift {
                from: 48,
                delta: 48,
            },
        ];
        assert_eq!(apply_row_ops(12, &ops), 24);
        assert_eq!(apply_row_ops(24, &ops), 32);
        assert_eq!(apply_row_ops(40, &ops), 40);
        assert_eq!(apply_row_ops(48, &ops), 96);
    }

    #[test]
    fn single_note_moves_within_its_beat_and_keeps_every_time() {
        let mut charts = vec![chart(&[tap_row(0), tap_row(20), tap_row(48), tap_row(96)])];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([20]),
            8,
            DEFAULT_BPM_CAP,
            false,
        );
        assert_eq!(outcome.recolored, 1);
        assert_eq!(outcome.timing_adjusted, 0);
        assert_eq!(
            outcome.ops,
            vec![RowOp::Move(vec![(20, 24)])],
            "no beat needed: the 8th row 24 is free inside the beat"
        );
        let rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        assert_eq!(rows, vec![0, 24, 48, 96]);
        let after = times(&track, &charts[0]);
        assert_eq!(after[&24], before[&20]);
        assert_eq!(after[&0], before[&0]);
        assert_eq!(after[&48], before[&48]);
        assert_eq!(after[&96], before[&96]);
        // BPM changes sit only around the moved note.
        let rows_with_bpm_change: Vec<i64> = track
            .timing_segments()
            .iter()
            .map(|segment| segment.row)
            .collect();
        assert_eq!(rows_with_bpm_change, vec![0, 24, 48]);
    }

    #[test]
    fn recolouring_to_a_quarter_inserts_a_beat_and_keeps_later_colours() {
        let mut charts = vec![chart(&[tap_row(0), tap_row(4), tap_row(60), tap_row(96)])];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([4]),
            4,
            DEFAULT_BPM_CAP,
            false,
        );
        assert_eq!(outcome.recolored, 1);
        assert_eq!(
            outcome.ops,
            vec![
                RowOp::Shift {
                    from: 48,
                    delta: 48
                },
                RowOp::Move(vec![(4, 48)])
            ]
        );
        let rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        assert_eq!(rows, vec![0, 48, 108, 144]);
        assert_eq!(quantization_for_row(48), 4);
        assert_eq!(quantization_for_row(108), quantization_for_row(60));
        let after = times(&track, &charts[0]);
        assert_eq!(after[&48], before[&4]);
        assert_eq!(after[&108], before[&60]);
        assert_eq!(after[&144], before[&96]);
        // The beat at row 96 (old 48) is pinned to its old time too.
        assert_eq!(track.sample_at_position(96.0), SAMPLE_RATE as i64 / 2);
    }

    #[test]
    fn other_charts_follow_shared_rows_and_keep_their_own() {
        let mut charts = vec![
            chart(&[tap_row(0), tap_row(20), tap_row(48)]),
            chart(&[tap_row(0), tap_row(20), tap_row(30), tap_row(48)]),
        ];
        let mut track = track_at_120();
        let before_other = times(&track, &charts[1]);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([20]),
            8,
            DEFAULT_BPM_CAP,
            false,
        );
        assert_eq!(outcome.recolored, 1);
        // Row 30 in the other chart is protected, so the 8th (row 24) is
        // used between 20 and 30; both charts' row 20 move together.
        let other_rows: Vec<i64> = charts[1].notes.keys().copied().collect();
        assert_eq!(other_rows, vec![0, 24, 30, 48]);
        let after_other = times(&track, &charts[1]);
        assert_eq!(after_other[&24], before_other[&20]);
        assert_eq!(after_other[&30], before_other[&30]);
        assert_eq!(after_other[&48], before_other[&48]);
    }

    #[test]
    fn a_stream_is_relaid_as_one_region_like_the_recolorizer() {
        // 16ths over two beats, followed by a note that must not move.
        let rows: Vec<i64> = (0..8).map(|index| index * 12).collect();
        let mut all: Vec<(i64, &[NoteKind])> = rows.iter().map(|row| tap_row(*row)).collect();
        all.push(tap_row(144));
        let mut charts = vec![chart(&all)];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let selected: BTreeSet<i64> = rows.iter().copied().skip(1).collect();
        let outcome = recolor_rows(&mut charts, &mut track, 0, &selected, 12, DEFAULT_BPM_CAP, false);
        assert_eq!(outcome.recolored, 7);
        assert_eq!(outcome.already_matching, 0);
        let new_rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        // Head of the stream and the protected note bracket the region.
        assert_eq!(new_rows[0], 0);
        for row in &new_rows[1..8] {
            assert_eq!(quantization_for_row(*row), 12, "row {row}");
        }
        let after = times(&track, &charts[0]);
        for (old, new) in rows.iter().zip(&new_rows) {
            assert_eq!(after[new], before[old]);
        }
        let last = *new_rows.last().unwrap();
        assert_eq!(after[&last], before[&144]);
        assert_eq!(quantization_for_row(last), quantization_for_row(144));
    }

    #[test]
    fn matching_rows_are_left_alone_and_hold_tails_protect_the_region() {
        let hold: &[NoteKind] = &[
            NoteKind::HoldStart,
            NoteKind::Empty,
            NoteKind::Empty,
            NoteKind::Empty,
        ];
        let tail: &[NoteKind] = &[
            NoteKind::HoldEnd,
            NoteKind::Empty,
            NoteKind::Empty,
            NoteKind::Empty,
        ];
        let mut charts = vec![chart(&[tap_row(0), (12, hold), (36, tail), tap_row(48)])];
        let mut track = track_at_120();
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([0, 12]),
            12,
            DEFAULT_BPM_CAP,
            false,
        );
        assert_eq!(outcome.already_matching, 0);
        // Row 0 is a 4th selected for 12ths: there is nothing before it to
        // anchor to, so it is skipped; the hold head lands on row 16 and its
        // tail stays put.
        assert_eq!(outcome.skipped_no_anchor, 1);
        assert_eq!(outcome.recolored, 1);
        let rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        assert_eq!(rows, vec![0, 16, 36, 48]);
        assert_eq!(charts[0].notes[&16][0].kind, NoteKind::HoldStart);

        let mut charts = vec![chart(&[tap_row(0), tap_row(16), tap_row(48)])];
        let mut track = track_at_120();
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([16]),
            12,
            DEFAULT_BPM_CAP,
            false,
        );
        assert_eq!(outcome.already_matching, 1);
        assert!(!outcome.changed());
        assert_eq!(outcome.message("12ths"), "1 already 12ths.");
    }

    #[test]
    fn bpm_cap_nudges_or_refuses_impossible_timing() {
        // Two notes one row apart at 120 BPM are 1/48 beat (~521 samples) apart.
        let mut charts = vec![chart(&[tap_row(0), tap_row(1), tap_row(2), tap_row(48)])];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        // Asking for a 4th between rows 0 and 2 needs a whole beat in ~521
        // samples: 5,520 BPM. A 1,000 BPM cap cannot keep the note before row 2.
        let outcome = recolor_rows(&mut charts, &mut track, 0, &BTreeSet::from([1]), 4, 1_000.0, false);
        assert_eq!(outcome.skipped_bpm_cap, 1);
        assert!(!outcome.changed());
        assert_eq!(times(&track, &charts[0]), before);

        // With the default cap the beat fits; with a cap just under the
        // required tempo the note slips later but the next note holds.
        let mut charts = vec![chart(&[tap_row(0), tap_row(1), tap_row(48)])];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let outcome = recolor_rows(&mut charts, &mut track, 0, &BTreeSet::from([1]), 4, 4_000.0, false);
        assert_eq!(outcome.recolored, 1);
        assert_eq!(outcome.timing_adjusted, 1);
        let after = times(&track, &charts[0]);
        assert!(after[&48] > before[&1]);
        assert_eq!(after[&96], before[&48]);
        assert!(track.bpm_at_row(24) <= 4_000.0 + 1e-6);
    }

    fn chord_row(chord: i64, lanes: &[usize]) -> (i64, Vec<Note>) {
        let mut notes = vec![Note::default(); 4];
        for &lane in lanes {
            notes[lane] = Note {
                kind: NoteKind::Tap,
                player: 0,
            };
        }
        (chord, notes)
    }

    #[test]
    fn selected_lane_recolor_leaves_other_lanes_and_charts() {
        let mut charts = vec![
            chart(&[tap_row(0), tap_row(48)]),
            {
                let mut c = chart(&[tap_row(0), tap_row(48)]);
                c.notes.insert(20, chord_row(20, &[0, 1, 2]).1);
                c
            },
        ];
        let mut track = track_at_120();
        let before_other = times(&track, &charts[1]);
        let selected = BTreeSet::from([(20, 0)]);
        let outcome = recolor_selected_notes(
            &mut charts,
            &mut track,
            1,
            &selected,
            8,
            DEFAULT_BPM_CAP,
            false,
        );
        assert_eq!(outcome.recolored, 1);
        assert_eq!(outcome.timing_adjusted, 1);
        assert_eq!(outcome.note_moves, vec![(20, 0, 24)]);
        assert!(outcome.ops.is_empty());
        assert_eq!(charts[1].notes[&20][1].kind, NoteKind::Tap);
        assert_eq!(charts[1].notes[&20][2].kind, NoteKind::Tap);
        assert_eq!(charts[1].notes[&24][0].kind, NoteKind::Tap);
        assert_eq!(quantization_for_row(24), 8);
        let after_other = times(&track, &charts[1]);
        assert_eq!(after_other[&20], before_other[&20]);
        assert_eq!(after_other[&24], before_other[&20] + 5);
        assert_eq!(after_other[&48], before_other[&48]);
        assert_eq!(charts[0].notes.contains_key(&24), false);
    }

    #[test]
    fn a_chord_note_can_be_recolored_beside_another_difficultys_recolored_note() {
        for (first, second) in [(32, 64), (32, 48), (16, 32), (64, 32), (48, 192), (8, 16), (32, 32), (64, 64), (16, 16), (192, 192)] {
            let mut charts = vec![chart(&[tap_row(0), tap_row(96)]), chart(&[tap_row(0), tap_row(96)])];
            for chart in &mut charts {
                chart.notes.insert(48, chord_row(48, &[0, 1, 2, 3]).1);
            }
            let mut track = track_at_120();
            let before = times(&track, &charts[1]);
            let outcome = recolor_selected_notes(&mut charts, &mut track, 0, &BTreeSet::from([(48, 2)]), first, DEFAULT_BPM_CAP, false);
            assert_eq!(outcome.recolored, 1, "{first} then {second}: first");
            let outcome = recolor_selected_notes(&mut charts, &mut track, 1, &BTreeSet::from([(48, 1)]), second, DEFAULT_BPM_CAP, false);
            assert_eq!(outcome.recolored, 1, "{first} then {second}: {}", outcome.message("x"));
            let (&row, _) = charts[1]
                .notes
                .iter()
                .find(|(_, notes)| notes[1].kind == NoteKind::Tap && notes[0].kind == NoteKind::Empty)
                .expect("the recolored note");
            assert_eq!(quantization_for_row(row), second, "{first} then {second}");
            let after = times(&track, &charts[1]);
            assert_eq!(after[&48], before[&48], "{first} then {second}: the chord keeps its time");
            assert!((after[&row] - before[&48]).abs() < 200, "{first} then {second}: the note stays with its chord");
            assert_eq!(after[&96], before[&96]);
        }
    }

    #[test]
    fn a_note_in_a_pinned_cluster_can_be_recolored_beside_another_difficultys_note() {
        // A 4th and a 96th pinned at the BPM cap, so they sound together.
        for snap in [64, 32, 16, 48, 192] {
            let mut easy = chart(&[tap_row(0), tap_row(96)]);
            let mut beginner = chart(&[tap_row(0), tap_row(96)]);
            let row_of = |lanes: &[usize]| chord_row(0, lanes).1;
            easy.notes.insert(48, row_of(&[0, 2, 3]));
            easy.notes.insert(50, row_of(&[1]));
            beginner.notes.insert(48, row_of(&[0]));
            beginner.notes.insert(50, row_of(&[1, 2, 3]));
            let mut charts = vec![beginner, easy];
            let mut track = track_at_120();
            let beat = track.sample_at_position(48.0);
            assert!(track.pin_position_at_sample(beat, 48));
            assert!(track.pin_position_at_sample(beat + min_samples_for_rows(SAMPLE_RATE, 2, DEFAULT_BPM_CAP), 50));
            let outcome = recolor_selected_notes(&mut charts, &mut track, 0, &BTreeSet::from([(50, 2)]), 32, DEFAULT_BPM_CAP, false);
            assert_eq!(outcome.recolored, 1, "beginner 32nd");
            let before = times(&track, &charts[1]);
            let outcome = recolor_selected_notes(&mut charts, &mut track, 1, &BTreeSet::from([(48, 2)]), snap, DEFAULT_BPM_CAP, false);
            assert_eq!(outcome.recolored, 1, "easy {snap}: {}", outcome.message("x"));
            let (&row, _) = charts[1]
                .notes
                .iter()
                .find(|(_, notes)| notes[2].kind == NoteKind::Tap)
                .expect("the recolored note");
            assert_eq!(quantization_for_row(row), snap);
            let after = times(&track, &charts[1]);
            for kept in [0, 48, 50, 96] {
                assert_eq!(after[&kept], before[&kept], "easy {snap}: row {kept} keeps its time");
            }
            assert!((after[&row] - before[&48]).abs() < 400, "easy {snap}: the note stays with its chord");
        }
    }

    #[test]
    fn selected_recolor_keeps_unselected_chord_lanes_on_same_row_timed() {
        let row = 2;
        let mut charts = vec![chart(&[tap_row(0), tap_row(48)])];
        charts[0].notes.insert(row, chord_row(row, &[0, 1, 2, 3]).1);
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let selected = BTreeSet::from([(row, 0), (row, 2)]);
        let outcome = recolor_selected_notes(
            &mut charts,
            &mut track,
            0,
            &selected,
            48,
            DEFAULT_BPM_CAP,
            false,
        );
        assert!(outcome.changed());
        let after = times(&track, &charts[0]);
        assert_eq!(after[&row], before[&row]);
        assert_eq!(charts[0].notes[&row][1].kind, NoteKind::Tap);
        assert_eq!(charts[0].notes[&row][3].kind, NoteKind::Tap);
    }

    #[test]
    fn selected_two_lanes_on_same_row_recolor_to_48ths() {
        let row = 2;
        let mut charts = vec![chart(&[tap_row(0), tap_row(48)])];
        charts[0].step_type = "dance-double".to_owned();
        let mut chord = vec![Note::default(); 8];
        for lane in 0..8 {
            chord[lane] = Note {
                kind: NoteKind::Tap,
                player: 0,
            };
        }
        charts[0].notes.insert(row, chord);
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let selected = BTreeSet::from([(row, 1), (row, 4)]);
        let outcome = recolor_selected_notes(
            &mut charts,
            &mut track,
            0,
            &selected,
            48,
            DEFAULT_BPM_CAP,
            false,
        );
        assert_eq!(outcome.note_moves.len(), 2);
        for &(_, lane, new_row) in &outcome.note_moves {
            assert!(lane == 1 || lane == 4);
            assert_eq!(quantization_for_row(new_row), 48);
        }
        let after = times(&track, &charts[0]);
        assert_eq!(after[&row], before[&row]);
        assert_eq!(charts[0].notes[&row][0].kind, NoteKind::Tap);
        assert_eq!(charts[0].notes[&row][2].kind, NoteKind::Tap);
    }

    #[test]
    fn selected_recolor_with_beat_insertion_moves_only_selected_lane() {
        let mut charts = vec![chart(&[tap_row(0), tap_row(60), tap_row(96)])];
        charts[0].notes.insert(4, chord_row(4, &[0, 1]).1);
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let selected = BTreeSet::from([(4, 0)]);
        let outcome = recolor_selected_notes(
            &mut charts,
            &mut track,
            0,
            &selected,
            4,
            DEFAULT_BPM_CAP,
            false,
        );
        assert!(outcome.changed());
        assert_eq!(charts[0].notes[&48][0].kind, NoteKind::Tap);
        assert_eq!(charts[0].notes[&4][1].kind, NoteKind::Tap);
        assert_eq!(quantization_for_row(48), 4);
        assert_eq!(times(&track, &charts[0])[&4], before[&4]);
    }

    #[test]
    fn remap_note_selection_follows_shifts_and_lane_moves() {
        let selected = BTreeSet::from([(20, 0), (60, 1)]);
        let ops = vec![RowOp::Shift {
            from: 48,
            delta: 48,
        }];
        let note_moves = vec![(20, 0, 24)];
        let remapped = remap_note_selection(&selected, &ops, &note_moves);
        assert_eq!(remapped, BTreeSet::from([(24, 0), (108, 1)]));
    }

    #[test]
    fn chart_local_recolor_leaves_other_difficulties_and_writes_split_bpms() {
        use crate::model::{DelaySegment, SplitTiming, StopSegment};

        let mut charts = vec![
            chart(&[tap_row(0), tap_row(20), tap_row(96)]),
            chart(&[tap_row(0), tap_row(20), tap_row(96)]),
        ];
        let other_before = charts[1].notes.clone();
        let mut timing = SplitTiming {
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            stops: vec![StopSegment {
                row: 192,
                seconds: 0.5,
                collapsed_rows: 0,
            }],
            delays: vec![DelaySegment {
                row: 192,
                seconds: 0.25,
            }],
            ..SplitTiming::default()
        };
        let mut track = sync_track_from_split(&timing, SAMPLE_RATE, SAMPLE_RATE as i64 * 60);
        let before: Vec<(i64, i64)> = charts[0]
            .notes
            .keys()
            .map(|row| (*row, track.sample_at_position(*row as f64)))
            .collect();
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([20]),
            8,
            DEFAULT_BPM_CAP,
            true,
        );
        assert!(outcome.changed());
        assert_eq!(charts[1].notes, other_before);
        write_split_recolor(&mut timing, &mut track, &outcome.ops);
        assert!(
            timing.bpms.len() > 1,
            "split requantize should insert BPM changes, got {:?}",
            timing.bpms
        );
        assert!(timing.stops.iter().all(|stop| stop.row >= 192));
        assert!(timing.delays.iter().all(|delay| delay.row >= 192));
        let rebuilt = sync_track_from_split(&timing, SAMPLE_RATE, SAMPLE_RATE as i64 * 60);
        for (old_row, sample) in before {
            let new_row = apply_row_ops(old_row, &outcome.ops);
            let got = rebuilt.sample_at_position(new_row as f64);
            assert!(
                (got - sample).abs() <= 2,
                "row {old_row} -> {new_row} moved in time: {sample} -> {got}"
            );
        }
    }

    #[test]
    fn recorded_undo_puts_a_recolored_note_back() {
        let mut charts = vec![chart(&[tap_row(0), tap_row(20), tap_row(48), tap_row(96)])];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([20]),
            8,
            DEFAULT_BPM_CAP,
            false,
        );
        assert!(outcome.changed());
        let effect = RequantizeEffect {
            snap: 8,
            lanes: vec![0],
            cells: vec![(20, 0)],
            whole_row: true,
            regions: outcome.regions.clone(),
            mark_row: effect_mark_row(&outcome.regions).unwrap_or(20),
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
            operation: 0,
        };
        undo_recorded_notes(&mut charts, 0, &effect);
        let rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        assert_eq!(rows, vec![0, 20, 48, 96]);
        let _ = before;
    }

    #[test]
    fn inferred_warp_round_trips_back_to_the_original_rows() {
        let mut charts = vec![chart(&[tap_row(0), tap_row(4), tap_row(60), tap_row(96)])];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([4]),
            4,
            DEFAULT_BPM_CAP,
            false,
        );
        assert!(outcome.changed());
        let segments = track.timing_segments();
        let mut found = detect_requantize_effects(&charts[0], &segments, &[], &[], &[]);
        assert_eq!(found.len(), 1, "segments {segments:?}");
        assert_eq!(found[0].snap, 4);
        let undo = plan_geometric_undo(&track, &found[0]).expect("plan");
        apply_geometric_notes(&mut charts, 0, &undo, false, true);
        track.remove_markers_between(undo.anchor_before, undo.anchor_after);
        if undo.inserted > 0 {
            track.shift_positions_from(undo.anchor_after, -undo.inserted);
        }
        let rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        assert_eq!(rows, vec![0, 4, 60, 96], "undo {undo:?}");
        let after = times(&track, &charts[0]);
        for (row, sample) in &before {
            assert!(
                (after[row] - sample).abs() <= 2,
                "row {row} time {} -> {}",
                sample,
                after[row]
            );
        }
        let _ = found.pop();
    }

    #[test]
    fn adjacent_requantizes_around_measure_seven_are_recognized() {
        // Hard chart of Night and Day, beat 29.75 through 32.5. Three notes
        // that were on the beat were moved onto 192nds, 32nds, and 48ths.
        // Beat markers inside the warp have no notes, and the song tempo
        // jitters by a few hundredths of a BPM.
        let mut segments = vec![
            BpmSegment { row: 0, bpm: 167.957344 },
            BpmSegment { row: 1344, bpm: 167.968006 },
            BpmSegment { row: 1392, bpm: 167.950237 },
            BpmSegment { row: 1428, bpm: 13.998222 },
            BpmSegment { row: 1429, bpm: 244.90105 },
            BpmSegment { row: 1440, bpm: 244.954638 },
            BpmSegment { row: 1464, bpm: 41.989336 },
            BpmSegment { row: 1470, bpm: 293.912915 },
            BpmSegment { row: 1488, bpm: 293.934681 },
            BpmSegment { row: 1512, bpm: 27.992891 },
            BpmSegment { row: 1516, bpm: 307.960894 },
            BpmSegment { row: 1536, bpm: 307.889225 },
            BpmSegment { row: 1560, bpm: 167.957344 },
            BpmSegment { row: 1632, bpm: 167.968006 },
        ];
        let chart = chart(&[
            tap_row(1392),
            tap_row(1428),
            tap_row(1429),
            tap_row(1464),
            tap_row(1470),
            tap_row(1512),
            tap_row(1516),
            tap_row(1560),
        ]);
        let mut found = detect_requantize_effects(&chart, &segments, &[], &[], &[]);
        found.sort_by_key(|effect| effect.mark_row);
        let snaps: Vec<_> = found.iter().map(|effect| (effect.snap, effect.mark_row)).collect();
        assert_eq!(snaps, vec![(192, 1429), (32, 1470), (48, 1516)]);
        let song = Song {
            bpms: segments.split_off(0),
            offset_seconds: 0.0,
            ..Song::default()
        };
        let track = crate::sync::SyncTrack::from_song(&song, SAMPLE_RATE, SAMPLE_RATE as i64 * 30);
        let restored: Vec<i64> = found
            .iter()
            .map(|effect| {
                let undo = plan_geometric_undo(&track, effect).expect("plan");
                assert_eq!(undo.moves.len(), 1, "{undo:?}");
                undo.moves[0].2
            })
            .collect();
        assert_eq!(restored, vec![1440, 1488, 1536]);
    }

    fn measure_seven_segments() -> Vec<BpmSegment> {
        vec![
            BpmSegment { row: 0, bpm: 167.957344 },
            BpmSegment { row: 1344, bpm: 167.968006 },
            BpmSegment { row: 1392, bpm: 167.950237 },
            BpmSegment { row: 1428, bpm: 13.998222 },
            BpmSegment { row: 1429, bpm: 244.90105 },
            BpmSegment { row: 1440, bpm: 244.954638 },
            BpmSegment { row: 1464, bpm: 41.989336 },
            BpmSegment { row: 1470, bpm: 293.912915 },
            BpmSegment { row: 1488, bpm: 293.934681 },
            BpmSegment { row: 1512, bpm: 27.992891 },
            BpmSegment { row: 1516, bpm: 307.960894 },
            BpmSegment { row: 1536, bpm: 307.889225 },
            BpmSegment { row: 1560, bpm: 167.957344 },
            BpmSegment { row: 1632, bpm: 167.968006 },
        ]
    }

    fn measure_seven_chart() -> Chart {
        chart(&[
            tap_row(1392),
            tap_row(1428),
            tap_row(1429),
            tap_row(1464),
            tap_row(1470),
            tap_row(1512),
            tap_row(1516),
            tap_row(1560),
        ])
    }

    fn split_track(timing: &SplitTiming) -> SyncTrack {
        sync_track_from_split(timing, SAMPLE_RATE, SAMPLE_RATE as i64 * 30)
    }

    fn undo_inferred_split(
        charts: &mut [Chart],
        timing: &mut SplitTiming,
        effect: &RequantizeEffect,
    ) -> GeometricUndo {
        let track = split_track(timing);
        let undo = plan_geometric_undo(&track, effect).expect("plan");
        let mut samples = times(&track, &charts[0]);
        samples.insert(
            undo.anchor_before,
            track.sample_at_position(undo.anchor_before as f64),
        );
        samples.insert(
            undo.anchor_after,
            track.sample_at_position(undo.anchor_after as f64),
        );
        let pins = samples_after_inferred_undo(&samples, &undo);
        let span_end = undo.anchor_after - undo.inserted.max(0);
        apply_geometric_notes(charts, 0, &undo, true, effect.whole_row);
        unshift_split_timing(
            timing,
            undo.anchor_before,
            undo.anchor_after,
            undo.inserted,
            effect.baseline_bpm,
        );
        let mut local = track;
        if undo.inserted > 0 {
            local.shift_positions_from(undo.anchor_after, -undo.inserted);
        }
        repin_span(&mut local, undo.anchor_before, span_end, &pins);
        local.replace_stops(timing.stops.clone());
        let segments = local.timing_segments();
        assert!(!segments.is_empty());
        timing.bpms = segments;
        undo
    }

    fn close_span_chart() -> (Vec<Chart>, SplitTiming) {
        let charts = vec![chart(&[
            tap_row(0),
            tap_row(96),
            tap_row(97),
            tap_row(100),
            tap_row(144),
            tap_row(192),
        ])];
        let timing = SplitTiming {
            bpms: vec![
                BpmSegment { row: 0, bpm: 168.0 },
                BpmSegment { row: 96, bpm: 14.0 },
                BpmSegment { row: 97, bpm: 250.0 },
                BpmSegment { row: 100, bpm: 300.0 },
                BpmSegment { row: 144, bpm: 168.0 },
            ],
            ..SplitTiming::default()
        };
        (charts, timing)
    }

    fn assert_close(label: &str, got: i64, expected: i64) {
        assert!(
            (got - expected).abs() <= 2,
            "{label} moved in time: {expected} -> {got}"
        );
    }

    #[test]
    fn deleting_inferred_split_requantizes_keeps_note_times() {
        let mut charts = vec![measure_seven_chart()];
        let mut timing = SplitTiming {
            bpms: measure_seven_segments(),
            ..SplitTiming::default()
        };
        let before_track = split_track(&timing);
        let before = times(&before_track, &charts[0]);
        let tail_before = before_track.sample_at_position(1632.0);
        let mut found = detect_requantize_effects(&charts[0], &timing.bpms, &[], &[], &[]);
        found.sort_by_key(|effect| effect.mark_row);
        assert_eq!(found.len(), 3);
        for effect in found.into_iter().rev() {
            let track = split_track(&timing);
            let undo = plan_geometric_undo(&track, &effect).expect("plan");
            assert_eq!(undo.inserted, 0, "a colour pin is not an inserted beat: {undo:?}");
            apply_geometric_notes(&mut charts, 0, &undo, true, true);
            unshift_split_timing(
                &mut timing,
                undo.anchor_before,
                undo.anchor_after,
                undo.inserted,
                effect.baseline_bpm,
            );
        }
        let rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        assert_eq!(rows, vec![1392, 1428, 1440, 1464, 1488, 1512, 1536, 1560]);
        let track = split_track(&timing);
        let after = times(&track, &charts[0]);
        for (old_row, new_row) in [(1429, 1440), (1470, 1488), (1516, 1536)] {
            assert_close("restored note", after[&new_row], before[&old_row]);
        }
        for row in [1392, 1428, 1464, 1512, 1560] {
            assert_close("anchor", after[&row], before[&row]);
        }
        assert_close("later row", track.sample_at_position(1632.0), tail_before);
        assert!(
            timing.bpms.iter().all(|segment| segment.bpm > 100.0),
            "warp tempos should be gone, got {:?}",
            timing.bpms
        );
    }

    #[test]
    fn changing_inferred_split_requantize_color_keeps_note_times() {
        let mut charts = vec![measure_seven_chart()];
        let mut timing = SplitTiming {
            bpms: measure_seven_segments(),
            ..SplitTiming::default()
        };
        let before_track = split_track(&timing);
        let before = times(&before_track, &charts[0]);
        let tail_before = before_track.sample_at_position(1632.0);
        let mut found = detect_requantize_effects(&charts[0], &timing.bpms, &[], &[], &[]);
        found.sort_by_key(|effect| effect.mark_row);
        let effect = found.pop().expect("48th requantize");
        assert_eq!(effect.snap, 48);
        let track = split_track(&timing);
        let undo = plan_geometric_undo(&track, &effect).expect("plan");
        apply_geometric_notes(&mut charts, 0, &undo, true, true);
        unshift_split_timing(
            &mut timing,
            undo.anchor_before,
            undo.anchor_after,
            undo.inserted,
            effect.baseline_bpm,
        );
        let restored = undo.moves[0].2;
        let mut track = split_track(&timing);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([restored]),
            16,
            DEFAULT_BPM_CAP,
            true,
        );
        assert!(outcome.changed(), "16th should move the restored quarter");
        write_split_recolor(&mut timing, &mut track, &outcome.ops);
        let kept = BTreeSet::from([1392, 1428, 1429, 1464, 1470, 1512, 1560]);
        let new_row = charts[0]
            .notes
            .keys()
            .copied()
            .find(|row| !kept.contains(row))
            .expect("recolored row");
        assert_eq!(quantization_for_row(new_row), 16);
        let track = split_track(&timing);
        let after = times(&track, &charts[0]);
        assert_close("recolored note", after[&new_row], before[&1516]);
        for row in [1392, 1428, 1429, 1464, 1470, 1512, 1560] {
            assert_close("untouched note", after[&row], before[&row]);
        }
        assert_close("later row", track.sample_at_position(1632.0), tail_before);
    }

    #[test]
    fn undoing_a_split_requantize_that_inserted_a_beat_keeps_note_times() {
        let mut charts = vec![chart(&[tap_row(0), tap_row(4), tap_row(60), tap_row(96)])];
        let mut timing = SplitTiming {
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            ..SplitTiming::default()
        };
        let mut track = sync_track_from_split(&timing, SAMPLE_RATE, SAMPLE_RATE as i64 * 60);
        let before = times(&track, &charts[0]);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([4]),
            4,
            DEFAULT_BPM_CAP,
            true,
        );
        assert!(outcome.changed());
        write_split_recolor(&mut timing, &mut track, &outcome.ops);
        let mut found = detect_requantize_effects(&charts[0], &timing.bpms, &[], &[], &[]);
        assert_eq!(found.len(), 1, "segments {:?}", timing.bpms);
        let effect = found.pop().unwrap();
        let track = sync_track_from_split(&timing, SAMPLE_RATE, SAMPLE_RATE as i64 * 60);
        let undo = plan_geometric_undo(&track, &effect).expect("plan");
        assert!(undo.inserted > 0, "the quarter past the next beat inserts a beat: {undo:?}");
        apply_geometric_notes(&mut charts, 0, &undo, true, true);
        unshift_split_timing(
            &mut timing,
            undo.anchor_before,
            undo.anchor_after,
            undo.inserted,
            effect.baseline_bpm,
        );
        let rows: Vec<i64> = charts[0].notes.keys().copied().collect();
        assert_eq!(rows, vec![0, 4, 60, 96], "undo {undo:?} bpms {:?}", timing.bpms);
        let track = sync_track_from_split(&timing, SAMPLE_RATE, SAMPLE_RATE as i64 * 60);
        let after = times(&track, &charts[0]);
        for (row, sample) in &before {
            assert_close("round trip", after[row], *sample);
        }
    }

    #[test]
    fn vicinity_includes_the_other_column_and_a_note_within_a_millisecond() {
        let song = Song {
            bpms: vec![BpmSegment {
                row: 0,
                bpm: 6_000.0,
            }],
            ..Default::default()
        };
        let track = SyncTrack::from_song(&song, SAMPLE_RATE, SAMPLE_RATE as i64 * 10);
        let chord = [
            NoteKind::Tap,
            NoteKind::Tap,
            NoteKind::Empty,
            NoteKind::Empty,
        ];
        let tap = [
            NoteKind::Tap,
            NoteKind::Empty,
            NoteKind::Empty,
            NoteKind::Empty,
        ];
        // 6_000 BPM is 10 samples per row, so 4 rows is 0.833ms and 6 rows is 1.25ms.
        let notes = chart(&[(0, &chord), (4, &tap), (6, &tap)]);
        let cells = merge_vicinity_cells(
            &notes,
            &track,
            &[(0, 0)],
            &BTreeSet::new(),
            VICINITY_SECONDS,
        );
        assert!(cells.contains(&(0, 0)));
        assert!(cells.contains(&(0, 1)), "the other column of the chord");
        assert!(cells.contains(&(4, 0)), "a note inside 0.001s");
        assert!(!cells.contains(&(6, 0)), "a note past 0.001s");

        let occupied = BTreeSet::from([(4, 0)]);
        let cells = merge_vicinity_cells(&notes, &track, &[(0, 0)], &occupied, VICINITY_SECONDS);
        assert!(cells.contains(&(0, 1)));
        assert!(!cells.contains(&(4, 0)), "a note owned by another effect");
    }

    #[test]
    fn removing_one_close_requantize_keeps_the_neighbor_note_time() {
        // Two different snaps between the same stayed anchors. Flattening the
        // span onto one tempo moves the note that was not undone.
        let (mut charts, mut timing) = close_span_chart();
        let before = times(&split_track(&timing), &charts[0]);
        let mut found = detect_requantize_effects(&charts[0], &timing.bpms, &[], &[], &[]);
        found.sort_by_key(|effect| effect.mark_row);
        assert!(
            found.len() >= 2,
            "two snaps should be two effects, got {found:?}"
        );
        assert!(
            found.windows(2).any(|pair| {
                pair[0].anchor_before == pair[1].anchor_before
                    && pair[0].anchor_after == pair[1].anchor_after
                    && pair[0].snap != pair[1].snap
            }),
            "the two snaps should share a span, got {found:?}"
        );
        // Undo the later snap. Its restored row sits past the earlier note, so
        // the span stays in time order. Flattening that span without repinning
        // still moves the earlier note.
        let effect = found.pop().expect("later effect");
        let undo = undo_inferred_split(&mut charts, &mut timing, &effect);
        let after = times(&split_track(&timing), &charts[0]);
        let moved: BTreeSet<i64> = undo.moves.iter().map(|move_| move_.0).collect();
        for &(placed, _, restored) in &undo.moves {
            assert_close("undone note", after[&restored], before[&placed]);
        }
        for (row, sample) in &before {
            if moved.contains(row) {
                continue;
            }
            assert!(
                charts[0].notes.contains_key(row),
                "row {row} should stay put, undo {undo:?}"
            );
            assert_close("neighbor", after[row], *sample);
        }
    }

    #[test]
    fn deleting_the_earlier_close_requantize_then_restores_the_later_one() {
        let (mut charts, mut timing) = close_span_chart();
        let before = times(&split_track(&timing), &charts[0]);
        let mut found = detect_requantize_effects(&charts[0], &timing.bpms, &[], &[], &[]);
        found.sort_by_key(|effect| effect.mark_row);
        let later = found.pop().expect("later");
        let earlier = found.pop().expect("earlier");
        let later_snap = later.snap;
        // The editor reverts every later effect before the one being removed.
        let later_undo = undo_inferred_split(&mut charts, &mut timing, &later);
        let earlier_undo = undo_inferred_split(&mut charts, &mut timing, &earlier);
        let restored_later = later_undo.moves[0].2;
        let mut track = split_track(&timing);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([restored_later]),
            later_snap,
            DEFAULT_BPM_CAP,
            true,
        );
        assert!(outcome.changed(), "the kept effect should reapply");
        write_split_recolor(&mut timing, &mut track, &outcome.ops);
        let after = times(&split_track(&timing), &charts[0]);
        let restored_earlier = earlier_undo.moves[0].2;
        assert_close(
            "removed note",
            after[&restored_earlier],
            before[&earlier_undo.moves[0].0],
        );
        let kept_row = charts[0]
            .notes
            .keys()
            .copied()
            .find(|row| {
                *row != restored_earlier
                    && !matches!(*row, 0 | 96 | 144 | 192)
                    && *row != later_undo.moves[0].0
            })
            .expect("reapplied row");
        assert_close("kept note", after[&kept_row], before[&later_undo.moves[0].0]);
        for row in [0, 96, 144, 192] {
            assert_close("anchor", after[&row], before[&row]);
        }
    }

    #[test]
    fn a_requantize_that_spans_timepoints_gets_one_marker_each() {
        let mut charts = vec![chart(&[
            tap_row(0),
            tap_row(12),
            tap_row(36),
            tap_row(96),
        ])];
        let mut track = track_at_120();
        let before = times(&track, &charts[0]);
        let outcome = recolor_rows(
            &mut charts,
            &mut track,
            0,
            &BTreeSet::from([12, 36]),
            8,
            DEFAULT_BPM_CAP,
            false,
        );
        assert!(outcome.changed(), "both notes should move");
        let effect = RequantizeEffect {
            snap: 8,
            lanes: vec![0],
            cells: vec![(12, 0), (36, 0)],
            whole_row: true,
            regions: outcome.regions,
            mark_row: 0,
            split: false,
            recorded: true,
            anchor_before: 0,
            anchor_after: 0,
            baseline_bpm: 120.0,
            prior_markers: vec![(0, 0)],
            prior_bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            prior_stops: Vec::new(),
            prior_split: None,
            span: (0, 96),
            span_before: vec![(0, 1), (48, 2)],
            span_after: vec![(0, 1), (36, 3)],
            operation: 1,
        };
        let pieces = split_effect_into_timepoints(&effect, &track);
        assert_eq!(pieces.len(), 2, "one marker per timepoint: {pieces:?}");
        assert!(pieces.iter().all(|piece| {
            piece.span == effect.span
                && piece.span_before == effect.span_before
                && piece.span_after == effect.span_after
        }));
        assert!(pieces.windows(2).all(|pair| pair[0].mark_row < pair[1].mark_row));
        assert!(pieces.iter().all(|piece| piece.regions == effect.regions));
        assert!(pieces.iter().all(|piece| piece.prior_bpms.is_empty() && piece.prior_markers.is_empty()));
        let kept_row = pieces[0].cells[0].0;
        let removed_row = pieces[1].cells[0].0;
        let mut requantize = vec![pieces];
        let mut stops = Vec::new();
        crate::requantize::requantize_rewrite(
            &mut charts,
            0,
            &mut track,
            &mut crate::requantize::RequantizeTiming::Song(&mut stops),
            &mut requantize,
            1,
            false,
            None,
            None,
            DEFAULT_BPM_CAP,
        )
        .expect("deleting one timepoint keeps the other note's time");
        let after = times(&track, &charts[0]);
        assert!(
            after.values().any(|sample| (*sample - before[&kept_row]).abs() <= 1),
            "the timepoint left in place keeps its time"
        );
        assert_close("removed timepoint", after[&removed_row], before[&removed_row]);
    }

    #[test]
    fn notes_within_a_millisecond_share_one_requantize_marker() {
        let song = Song {
            bpms: vec![BpmSegment { row: 0, bpm: 6_000.0 }],
            ..Default::default()
        };
        let track = SyncTrack::from_song(&song, SAMPLE_RATE, SAMPLE_RATE as i64 * 10);
        let close = RequantizeEffect {
            snap: 16,
            lanes: vec![0],
            cells: vec![(0, 0), (4, 0)],
            whole_row: true,
            regions: vec![AppliedRegion {
                shift_from: 48,
                inserted: 0,
                moves: vec![(0, 1), (4, 5)],
                note_moves: Vec::new(),
                ..AppliedRegion::default()
            }],
            mark_row: 1,
            split: false,
            recorded: true,
            anchor_before: 0,
            anchor_after: 48,
            baseline_bpm: 6_000.0,
            prior_markers: vec![(1, 0)],
            prior_bpms: vec![BpmSegment { row: 0, bpm: 6_000.0 }],
            prior_stops: Vec::new(),
            prior_split: None,
            span: (0, 0),
            span_before: Vec::new(),
            span_after: Vec::new(),
            operation: 0,
        };
        let pieces = split_effect_into_timepoints(&close, &track);
        assert_eq!(pieces.len(), 1, "0.833ms apart is one timepoint");
        assert!(!pieces[0].prior_bpms.is_empty());

        let mut apart = close.clone();
        apart.cells = vec![(0, 0), (8, 0)];
        apart.regions[0].moves = vec![(0, 1), (8, 9)];
        let pieces = split_effect_into_timepoints(&apart, &track);
        assert_eq!(pieces.len(), 2, "1.67ms apart is two timepoints: {pieces:?}");
    }

    #[test]
    fn requantize_tag_round_trips_per_chart() {
        let charts = vec![chart(&[tap_row(0)])];
        let effect = RequantizeEffect {
            snap: 16,
            lanes: vec![0, 2],
            cells: vec![(12, 0)],
            whole_row: false,
            regions: Vec::new(),
            mark_row: 24,
            split: false,
            recorded: false,
            anchor_before: 0,
            anchor_after: 48,
            baseline_bpm: 120.0,
            prior_markers: Vec::new(),
            prior_bpms: Vec::new(),
            prior_stops: Vec::new(),
            prior_split: None,
            span: (0, 0),
            span_before: Vec::new(),
            span_after: Vec::new(),
            operation: 0,
        };
        let payload = encode_requantize(&charts, &[vec![effect.clone()]]);
        let loaded = apply_requantize_records(&charts, &payload);
        assert_eq!(loaded, vec![vec![effect]]);
    }

    fn stored_effect(cells: Vec<(i64, usize)>, span: (i64, i64)) -> RequantizeEffect {
        RequantizeEffect {
            snap: 4,
            lanes: vec![0],
            cells,
            whole_row: true,
            regions: vec![AppliedRegion {
                shift_from: span.0,
                inserted: 48,
                moves: Vec::new(),
                note_moves: Vec::new(),
                ..AppliedRegion::default()
            }],
            mark_row: span.0,
            split: false,
            recorded: true,
            anchor_before: span.0,
            anchor_after: span.1,
            baseline_bpm: 120.0,
            prior_markers: Vec::new(),
            prior_bpms: Vec::new(),
            prior_stops: Vec::new(),
            prior_split: None,
            span,
            span_before: vec![(span.0, 10_000), ((span.0 + span.1) / 2, 20_000)],
            span_after: vec![(span.0, 10_000)],
            operation: 0,
        }
    }

    #[test]
    fn ageha_shaped_tempos_are_not_requantizes() {
        use crate::model::{DelaySegment, StopSegment, WarpSegment};

        let beat = |beat: i64| beat * ROWS_PER_BEAT;
        let bpms = vec![
            BpmSegment { row: beat(0), bpm: 180.0 },
            BpmSegment { row: beat(36), bpm: 45.0 },
            BpmSegment { row: beat(37), bpm: 90.0 },
            BpmSegment { row: beat(53), bpm: 180.0 },
            BpmSegment { row: beat(187), bpm: 88.85 },
            BpmSegment { row: beat(188), bpm: 86.77 },
            BpmSegment { row: beat(189), bpm: 90.0 },
            BpmSegment { row: beat(200), bpm: 90.0 },
            BpmSegment { row: beat(210), bpm: 90.0 },
            BpmSegment { row: beat(220), bpm: 90.0 },
            BpmSegment { row: beat(230), bpm: 90.0 },
            BpmSegment { row: beat(240), bpm: 90.0 },
            BpmSegment { row: beat(250), bpm: 90.0 },
            BpmSegment { row: beat(260), bpm: 90.0 },
            BpmSegment { row: beat(270), bpm: 180.0 },
            BpmSegment { row: beat(280), bpm: 180.0 },
            BpmSegment { row: beat(290), bpm: 180.0 },
        ];
        let chart = chart(&[
            tap_row(beat(36)),
            tap_row(beat(37)),
            tap_row(beat(187)),
            tap_row(beat(188)),
        ]);
        let stops = [StopSegment {
            row: beat(21),
            seconds: 3.347,
            collapsed_rows: 0,
        }];
        let delays: [DelaySegment; 0] = [];
        let warps: [WarpSegment; 0] = [];
        assert!(detect_requantize_effects(&chart, &bpms, &stops, &delays, &warps).is_empty());
    }

    #[test]
    fn a_guessed_undo_that_would_delete_other_notes_is_not_lossless() {
        let chart = chart(&[tap_row(96)]);
        let before = chart.notes.clone();
        let undo = GeometricUndo {
            anchor_before: 0,
            anchor_after: 192,
            inserted: 96,
            moves: vec![(144, 0, 48)],
        };
        assert!(!geometric_undo_is_lossless(
            std::slice::from_ref(&chart),
            0,
            false,
            &undo,
            &[(144, 0)],
        ));
        assert_eq!(chart.notes, before);
    }

    #[test]
    fn repin_span_refuses_pins_that_go_backwards_in_time() {
        let mut track = track_at_120();
        let before = track.markers.clone();
        let pins = BTreeMap::from([(48, 80_000), (96, 40_000)]);
        assert!(!repin_span(&mut track, 0, 192, &pins));
        assert_eq!(track.markers, before);
    }

    #[test]
    fn shift_effect_rows_follows_inserted_beats_and_refuses_a_deleted_cell() {
        let mut effect = stored_effect(vec![(192, 0)], (96, 288));
        assert!(shift_effect_rows(&mut effect, 0, 48));
        assert_eq!(effect.cells, vec![(240, 0)]);
        assert_eq!(effect.span, (144, 336));

        let mut inside = stored_effect(vec![(192, 0)], (96, 288));
        assert!(shift_effect_rows(&mut inside, 200, 48));
        assert_eq!(inside.cells, vec![(192, 0)]);
        assert_eq!(inside.span, (96, 336));

        let mut after = stored_effect(vec![(192, 0)], (96, 288));
        assert!(shift_effect_rows(&mut after, 400, 48));
        assert_eq!(after.cells, vec![(192, 0)]);
        assert_eq!(after.span, (96, 288));

        let mut deleted = stored_effect(vec![(192, 0)], (96, 288));
        assert!(!shift_effect_rows(&mut deleted, 240, -48));
        assert!(deleted.cells.is_empty());
    }

    #[test]
    fn restoring_a_span_leaves_markers_outside_it() {
        let mut track = SyncTrack::new(SAMPLE_RATE);
        track.markers = vec![
            Marker {
                sample: 0,
                position_48: 0,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 48_000,
                position_48: 48,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 90_000,
                position_48: 96,
                selected: true,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 200_000,
                position_48: 400,
                selected: false,
                locked: false,
                bpm_change: false,
            },
        ];
        let mut effect = stored_effect(vec![(96, 0)], (48, 200));
        effect.regions[0].inserted = 0;
        effect.span_before = vec![(48, 48_000), (96, 50_000)];
        restore_span_markers(&mut track, &effect);
        let outside: Vec<(i64, i64)> = track
            .markers
            .iter()
            .filter(|marker| marker.position_48 < 48 || marker.position_48 > 200)
            .map(|marker| (marker.position_48, marker.sample))
            .collect();
        assert_eq!(outside, vec![(0, 0), (400, 200_000)]);
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.position_48 == 96 && marker.sample == 50_000));
    }
}
