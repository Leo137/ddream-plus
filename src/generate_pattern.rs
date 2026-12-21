// SPDX-License-Identifier: GPL-3.0-or-later

//! Random tap patterns after qqwref's 4/6/8-key generators.
//!
//! Chord sizes come from a repeating pattern string. Each step picks a chord
//! of that size, with jack and trill limits and affinities applied the same
//! way as the original tools. Note rows follow a snap; snaps that do not
//! divide 192 use kangalioo's 192nds spacing sequences.

use std::collections::BTreeMap;

use crate::generate_mines::RegionRows;
use crate::model::{chart_row_allows_placement, Note, NoteKind};

const ROWS_PER_MEASURE: i64 = 192;
const MAX_LANES: usize = 32;
const MAX_COMBINATIONS: usize = 100_000;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PatternStyle {
    #[default]
    Stream,
    Jumpstream2,
    Jumpstream3,
    Jumpstream4,
    Jumpstream6,
    Jumpstream8,
    Handstream4,
    HandTapJumpTap,
    QuadTapTapTap,
    Jumps,
    Swing,
    Jumpswing,
    ThreeEighths,
    Polyrhythm32,
    Polyrhythm32Jumps,
    Polyrhythm43,
    Polyrhythm43Jumps,
    Custom,
}

impl PatternStyle {
    pub const ALL: [Self; 18] = [
        Self::Stream,
        Self::Jumpstream2,
        Self::Jumpstream3,
        Self::Jumpstream4,
        Self::Jumpstream6,
        Self::Jumpstream8,
        Self::Handstream4,
        Self::HandTapJumpTap,
        Self::QuadTapTapTap,
        Self::Jumps,
        Self::Swing,
        Self::Jumpswing,
        Self::ThreeEighths,
        Self::Polyrhythm32,
        Self::Polyrhythm32Jumps,
        Self::Polyrhythm43,
        Self::Polyrhythm43Jumps,
        Self::Custom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Stream => "stream",
            Self::Jumpstream2 => "jumpstream 2",
            Self::Jumpstream3 => "jumpstream 3",
            Self::Jumpstream4 => "jumpstream 4",
            Self::Jumpstream6 => "jumpstream 6",
            Self::Jumpstream8 => "jumpstream 8",
            Self::Handstream4 => "handstream 4",
            Self::HandTapJumpTap => "hand tap jump tap",
            Self::QuadTapTapTap => "quad tap tap tap",
            Self::Jumps => "jumps",
            Self::Swing => "swing",
            Self::Jumpswing => "jumpswing",
            Self::ThreeEighths => "3/8ths",
            Self::Polyrhythm32 => "3-2 polyrhythm",
            Self::Polyrhythm32Jumps => "3-2 polyrhythm + jumps",
            Self::Polyrhythm43 => "4-3 polyrhythm",
            Self::Polyrhythm43Jumps => "4-3 polyrhythm + jumps",
            Self::Custom => "custom",
        }
    }

    pub fn digits(self) -> &'static str {
        match self {
            Self::Stream => "1",
            Self::Jumpstream2 => "21",
            Self::Jumpstream3 => "211",
            Self::Jumpstream4 => "2111",
            Self::Jumpstream6 => "211111",
            Self::Jumpstream8 => "21111111",
            Self::Handstream4 => "3111",
            Self::HandTapJumpTap => "3121",
            Self::QuadTapTapTap => "4111",
            Self::Jumps => "2",
            Self::Swing => "101",
            Self::Jumpswing => "201",
            Self::ThreeEighths => "10010010",
            Self::Polyrhythm32 => "101110",
            Self::Polyrhythm32Jumps => "201110",
            Self::Polyrhythm43 => "100110101100",
            Self::Polyrhythm43Jumps => "200110101100",
            Self::Custom => "",
        }
    }
}

/// Named snaps include 6ths, which sit on every other 12th.
pub const PATTERN_SNAP_VALUES: [u16; 11] = [4, 6, 8, 12, 16, 24, 32, 48, 64, 96, 192];

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PatternSnap {
    Named(u16),
    Other(f64),
}

impl Default for PatternSnap {
    fn default() -> Self {
        Self::Named(16)
    }
}

impl PatternSnap {
    pub fn snap_value(self) -> f64 {
        match self {
            Self::Named(snap) => f64::from(snap.max(1)),
            Self::Other(snap) => snap.clamp(1.0, 192.0),
        }
    }

    pub fn label(self) -> String {
        match self {
            Self::Named(6) => "6ths".to_owned(),
            Self::Named(32) => "32nds".to_owned(),
            Self::Named(64) => "64ths".to_owned(),
            Self::Named(96) => "96ths".to_owned(),
            Self::Named(192) => "192nds".to_owned(),
            Self::Named(snap) => format!("{snap}ths"),
            Self::Other(snap) => format!("other ({snap})"),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct GeneratePatternOptions {
    pub style: PatternStyle,
    pub custom_pattern: String,
    pub note_interval: PatternSnap,
    pub shortest_jack: PatternSnap,
    pub max_jack_length: u16,
    pub jack_affinity: f32,
    pub max_trill_length: u16,
    pub trill_affinity: f32,
    pub earliest_row: i64,
}

impl Default for GeneratePatternOptions {
    fn default() -> Self {
        Self {
            style: PatternStyle::Stream,
            custom_pattern: "1".to_owned(),
            note_interval: PatternSnap::Named(16),
            shortest_jack: PatternSnap::Named(8),
            max_jack_length: 0,
            jack_affinity: -1.0,
            max_trill_length: 0,
            trill_affinity: 0.0,
            earliest_row: 0,
        }
    }
}

impl GeneratePatternOptions {
    pub fn normalized(mut self) -> Self {
        self.jack_affinity = self.jack_affinity.clamp(-1.0, 1.0);
        self.trill_affinity = self.trill_affinity.clamp(-1.0, 1.0);
        self.note_interval = normalize_snap(self.note_interval);
        self.shortest_jack = normalize_snap(self.shortest_jack);
        self
    }

    pub fn pattern_digits(&self, lane_count: usize) -> Vec<u8> {
        let source = if self.style == PatternStyle::Custom {
            self.custom_pattern.as_str()
        } else {
            self.style.digits()
        };
        parse_pattern_digits(source, lane_count)
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GeneratePatternOutcome {
    pub notes: usize,
    pub stopped_early: bool,
}

pub fn status_message(outcome: &GeneratePatternOutcome) -> String {
    if outcome.notes == 0 {
        return "Generate pattern made no changes.".to_owned();
    }
    let mut message = format!("Generated pattern ({} notes).", outcome.notes);
    if outcome.stopped_early {
        message.push_str(" Could not place any more notes.");
    }
    message
}

pub fn new_seed() -> u64 {
    crate::note_layers::shuffle_rng_seed().max(1)
}

/// Kangalioo spacing sequence for `snap` notes per measure, in 192nds.
pub fn snap_spacing_192nds(snap: f64) -> Vec<i64> {
    let snap = snap.clamp(1.0, 192.0);
    let mut lengths = Vec::new();
    let mut carry = 0.0;
    loop {
        let length = ROWS_PER_MEASURE as f64 / snap + carry;
        let rounded = (length - 1e-5).ceil();
        lengths.push((rounded as i64).max(1));
        carry = length - rounded;
        if carry.abs() < 1e-5 {
            break;
        }
        if lengths.len() > 10_000 {
            break;
        }
    }
    lengths
}

pub fn snap_gap_rows(snap: PatternSnap) -> i64 {
    let snap = snap.snap_value();
    ((ROWS_PER_MEASURE as f64) / snap).round().max(1.0) as i64
}

pub fn placement_rows(begin: i64, end: i64, interval: PatternSnap) -> Vec<i64> {
    if end < begin {
        return Vec::new();
    }
    let spacing = snap_spacing_192nds(interval.snap_value());
    if spacing.is_empty() {
        return Vec::new();
    }
    let mut rows = Vec::new();
    let mut row = begin;
    let mut index = 0usize;
    while row <= end {
        rows.push(row);
        let step = spacing[index % spacing.len()].max(1);
        row = row.saturating_add(step);
        index += 1;
    }
    rows
}

pub fn generate_pattern(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    region: RegionRows,
    options: GeneratePatternOptions,
    lane_count: usize,
    seed: u64,
) -> GeneratePatternOutcome {
    let lane_count = lane_count.clamp(1, MAX_LANES);
    let options = options.normalized();
    let (min_row, max_row) = region.bounds();
    if max_row < min_row {
        return GeneratePatternOutcome::default();
    }

    clear_region(notes, min_row, max_row);
    let chord_sizes = options.pattern_digits(lane_count);
    let rows = placement_rows(min_row, max_row, options.note_interval);
    let min_jack_rows = snap_gap_rows(options.shortest_jack);
    let chords_by_size = chord_tables(lane_count);
    let mut rng = seed.max(1);
    let mut history: Vec<(i64, u32)> = Vec::new();
    let mut cur_jack = vec![0u16; lane_count];
    let mut cur_trill = 0u16;
    let mut outcome = GeneratePatternOutcome::default();

    for (step, row) in rows.iter().copied().enumerate() {
        let chord_size = chord_sizes[step % chord_sizes.len()] as usize;
        let valid = chords_by_size
            .get(chord_size)
            .map(Vec::as_slice)
            .unwrap_or(&[]);
        if valid.is_empty() {
            history.push((row, 0));
            continue;
        }
        let mut prob = vec![1.0f64; valid.len()];
        let ult = last_nonzero(&history, 0);
        let penult = last_nonzero(&history, 1);

        for (index, &mask) in valid.iter().enumerate() {
            for &(prev_row, prev_mask) in history.iter().rev() {
                if row - prev_row >= min_jack_rows {
                    break;
                }
                if prev_mask & mask != 0 {
                    prob[index] = 0.0;
                    break;
                }
            }
        }

        if options.max_jack_length > 0 {
            for lane in 0..lane_count {
                if cur_jack[lane] >= options.max_jack_length {
                    let bit = lane_bit(lane, lane_count);
                    for (index, &mask) in valid.iter().enumerate() {
                        if mask & bit != 0 {
                            prob[index] = 0.0;
                        }
                    }
                }
            }
        }

        if step > 0 {
            apply_affinity(&mut prob, valid, ult, options.jack_affinity, |mask, last| {
                last & mask != 0
            });
        }

        if options.max_trill_length > 0 && cur_trill >= options.max_trill_length {
            for (index, &mask) in valid.iter().enumerate() {
                if penult == mask {
                    prob[index] = 0.0;
                }
            }
        }

        if step > 1 {
            apply_affinity(
                &mut prob,
                valid,
                penult,
                options.trill_affinity,
                |mask, last| last == mask,
            );
        }

        let Some(best) = pick_chord(&prob, &mut rng) else {
            outcome.stopped_early = true;
            break;
        };
        let chosen = valid[best];

        if chord_size > 0 {
            if step == 0 {
                for lane in 0..lane_count {
                    cur_jack[lane] = u16::from(chosen & lane_bit(lane, lane_count) != 0);
                }
            } else {
                let previous = history.last().map(|(_, mask)| *mask).unwrap_or(0);
                for lane in 0..lane_count {
                    let bit = lane_bit(lane, lane_count);
                    if chosen & bit != 0 && previous & bit != 0 {
                        cur_jack[lane] = cur_jack[lane].saturating_add(1);
                    } else {
                        cur_jack[lane] = u16::from(chosen & bit != 0);
                    }
                }
            }
            if step < 2 {
                cur_trill = (step as u16) + 1;
            } else if history.len() >= 2 && chosen == history[history.len() - 2].1 {
                cur_trill = cur_trill.saturating_add(1);
            } else {
                cur_trill = 2;
            }
        }

        history.push((row, chosen));
        if chart_row_allows_placement(row, options.earliest_row) {
            outcome.notes += place_mask(notes, row, chosen, lane_count);
        }
    }

    retain_non_empty_rows(notes);
    outcome
}

fn normalize_snap(snap: PatternSnap) -> PatternSnap {
    match snap {
        PatternSnap::Named(value) if PATTERN_SNAP_VALUES.contains(&value) => PatternSnap::Named(value),
        PatternSnap::Named(value) => PatternSnap::Other(f64::from(value.max(1))),
        PatternSnap::Other(value) => PatternSnap::Other(value.clamp(1.0, 192.0)),
    }
}

fn parse_pattern_digits(source: &str, lane_count: usize) -> Vec<u8> {
    let max_digit = lane_count.min(9) as u8;
    let mut digits = Vec::new();
    for ch in source.chars() {
        if let Some(digit) = ch.to_digit(10) {
            let digit = digit as u8;
            if digit <= max_digit {
                digits.push(digit);
            }
        }
    }
    if digits.is_empty() {
        digits.push(1.min(max_digit.max(1)));
    }
    digits
}

fn chord_tables(lane_count: usize) -> Vec<Vec<u32>> {
    let mut tables = vec![Vec::new(); lane_count + 1];
    tables[0] = vec![0];
    for size in 1..=lane_count {
        tables[size] = chord_masks(lane_count, size);
    }
    tables
}

fn chord_masks(lane_count: usize, size: usize) -> Vec<u32> {
    if size == 0 {
        return vec![0];
    }
    if size > lane_count {
        return Vec::new();
    }
    let count = combination_count(lane_count, size);
    if count == 0 || count > MAX_COMBINATIONS {
        return Vec::new();
    }
    let mut masks = Vec::with_capacity(count);
    collect_masks_lex(lane_count, size, 0, 0, &mut masks);
    if lane_count == 4 || lane_count == 6 {
        masks.sort_unstable();
    } else {
        masks.sort_by_key(|mask| colex_key(*mask, lane_count));
    }
    masks
}

fn collect_masks_lex(
    lane_count: usize,
    remaining: usize,
    start_lane: usize,
    mask: u32,
    out: &mut Vec<u32>,
) {
    if remaining == 0 {
        out.push(mask);
        return;
    }
    for lane in start_lane..=lane_count - remaining {
        collect_masks_lex(
            lane_count,
            remaining - 1,
            lane + 1,
            mask | lane_bit(lane, lane_count),
            out,
        );
    }
}

fn colex_key(mask: u32, lane_count: usize) -> Vec<usize> {
    let mut lanes: Vec<usize> = (0..lane_count)
        .filter(|&lane| mask & lane_bit(lane, lane_count) != 0)
        .collect();
    lanes.reverse();
    lanes
}

fn combination_count(n: usize, k: usize) -> usize {
    if k > n {
        return 0;
    }
    let k = k.min(n - k);
    let mut result = 1usize;
    for i in 0..k {
        result = result.saturating_mul(n - i) / (i + 1);
        if result > MAX_COMBINATIONS {
            return result;
        }
    }
    result
}

fn lane_bit(lane: usize, lane_count: usize) -> u32 {
    1u32 << (lane_count - 1 - lane)
}

fn last_nonzero(history: &[(i64, u32)], skip: usize) -> u32 {
    history
        .iter()
        .rev()
        .filter(|(_, mask)| *mask != 0)
        .nth(skip)
        .map(|(_, mask)| *mask)
        .unwrap_or(0)
}

fn apply_affinity(
    prob: &mut [f64],
    valid: &[u32],
    last: u32,
    affinity: f32,
    is_match: impl Fn(u32, u32) -> bool,
) {
    let affinity = f64::from(affinity);
    let a = if affinity < 0.0 { 1.0 } else { 1.0 - affinity };
    let b = if affinity < 0.0 { affinity + 1.0 } else { 1.0 };
    let mut sum = [0.0, 0.0];
    for (index, &mask) in valid.iter().enumerate() {
        sum[usize::from(!is_match(mask, last))] += prob[index];
    }
    if sum[0] * sum[1] > 0.0 {
        for (index, &mask) in valid.iter().enumerate() {
            if is_match(mask, last) {
                prob[index] *= b;
            } else {
                prob[index] *= a;
            }
        }
    }
}

fn pick_chord(prob: &[f64], rng: &mut u64) -> Option<usize> {
    if prob.is_empty() {
        return None;
    }
    let mut cumulative = prob.to_vec();
    let mut sum = cumulative[0];
    for index in 1..cumulative.len() {
        sum += cumulative[index];
        cumulative[index] += cumulative[index - 1];
    }
    if sum <= 0.0 {
        return None;
    }
    let choice = next_f64(rng);
    let mut best = None;
    for index in (0..cumulative.len()).rev() {
        if choice <= (cumulative[index] / sum) {
            best = Some(index);
        }
    }
    best
}

fn next_u64(state: &mut u64) -> u64 {
    let mut value = (*state).max(1);
    value ^= value << 13;
    value ^= value >> 7;
    value ^= value << 17;
    *state = value.max(1);
    *state
}

fn next_f64(state: &mut u64) -> f64 {
    (next_u64(state) >> 11) as f64 / ((1u64 << 53) as f64)
}

fn place_mask(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    mask: u32,
    lane_count: usize,
) -> usize {
    if mask == 0 {
        return 0;
    }
    let row_notes = notes
        .entry(row)
        .or_insert_with(|| vec![Note::default(); lane_count]);
    if row_notes.len() < lane_count {
        row_notes.resize(lane_count, Note::default());
    }
    let mut placed = 0;
    for lane in 0..lane_count {
        if mask & lane_bit(lane, lane_count) != 0 {
            row_notes[lane] = Note {
                kind: NoteKind::Tap,
                player: 0,
            };
            placed += 1;
        }
    }
    placed
}

fn clear_region(notes: &mut BTreeMap<i64, Vec<Note>>, min_row: i64, max_row: i64) {
    let mut doomed = Vec::new();
    let mut outside = Vec::new();
    for (&row, row_notes) in notes.iter() {
        for (lane, note) in row_notes.iter().enumerate() {
            if note.kind == NoteKind::Empty {
                continue;
            }
            if (min_row..=max_row).contains(&row) {
                doomed.push((row, lane));
            } else {
                outside.push((row, lane, note.kind));
            }
        }
    }
    for (row, lane, kind) in outside {
        if note_overlaps_span(notes, row, lane, kind, min_row, max_row) {
            doomed.push((row, lane));
        }
    }
    for (row, lane) in doomed {
        if let Some(row_notes) = notes.get_mut(&row) {
            if lane < row_notes.len() {
                row_notes[lane] = Note::default();
            }
        }
    }
    retain_non_empty_rows(notes);
}

fn note_overlaps_span(
    notes: &BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    kind: NoteKind,
    min_row: i64,
    max_row: i64,
) -> bool {
    if (min_row..=max_row).contains(&row) {
        return true;
    }
    match kind {
        NoteKind::HoldStart | NoteKind::RollStart => matching_hold_end_in_notes(notes, row, lane)
            .is_some_and(|end| row <= max_row && end >= min_row),
        NoteKind::HoldEnd => matching_hold_start_in_notes(notes, row, lane)
            .is_some_and(|start| start <= max_row && row >= min_row),
        _ => false,
    }
}

fn matching_hold_end_in_notes(
    notes: &BTreeMap<i64, Vec<Note>>,
    start_row: i64,
    lane: usize,
) -> Option<i64> {
    for (row, row_notes) in notes.range(start_row.saturating_add(1)..) {
        let Some(note) = row_notes.get(lane) else {
            continue;
        };
        match note.kind {
            NoteKind::HoldEnd => return Some(*row),
            NoteKind::HoldStart | NoteKind::RollStart => return None,
            _ => {}
        }
    }
    None
}

fn matching_hold_start_in_notes(
    notes: &BTreeMap<i64, Vec<Note>>,
    end_row: i64,
    lane: usize,
) -> Option<i64> {
    for (row, row_notes) in notes.range(..end_row).rev() {
        let Some(note) = row_notes.get(lane) else {
            continue;
        };
        match note.kind {
            NoteKind::HoldStart | NoteKind::RollStart => return Some(*row),
            NoteKind::HoldEnd => return None,
            _ => {}
        }
    }
    None
}

fn retain_non_empty_rows(notes: &mut BTreeMap<i64, Vec<Note>>) {
    notes.retain(|_, row| row.iter().any(|note| note.kind != NoteKind::Empty));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tap_count(notes: &BTreeMap<i64, Vec<Note>>) -> usize {
        notes
            .values()
            .flatten()
            .filter(|note| note.kind == NoteKind::Tap)
            .count()
    }

    fn row_mask(notes: &BTreeMap<i64, Vec<Note>>, row: i64, lanes: usize) -> u32 {
        let Some(row_notes) = notes.get(&row) else {
            return 0;
        };
        let mut mask = 0;
        for lane in 0..lanes {
            if row_notes
                .get(lane)
                .is_some_and(|note| note.kind == NoteKind::Tap)
            {
                mask |= lane_bit(lane, lanes);
            }
        }
        mask
    }

    #[test]
    fn four_and_six_key_chord_tables_match_qqwref() {
        assert_eq!(chord_masks(4, 1), vec![0x1, 0x2, 0x4, 0x8]);
        assert_eq!(chord_masks(4, 2), vec![0x3, 0x5, 0x6, 0x9, 0xA, 0xC]);
        assert_eq!(chord_masks(4, 3), vec![0x7, 0xB, 0xD, 0xE]);
        assert_eq!(chord_masks(4, 4), vec![0xF]);
        assert_eq!(
            chord_masks(6, 1),
            vec![0x1, 0x2, 0x4, 0x8, 0x10, 0x20]
        );
        assert_eq!(
            chord_masks(6, 2),
            vec![
                0x3, 0x5, 0x6, 0x9, 0xa, 0xc, 0x11, 0x12, 0x14, 0x18, 0x21, 0x22, 0x24, 0x28,
                0x30
            ]
        );
    }

    #[test]
    fn eight_key_chord_tables_match_qqwref() {
        assert_eq!(
            chord_masks(8, 1),
            vec![0x80, 0x40, 0x20, 0x10, 0x8, 0x4, 0x2, 0x1]
        );
        assert_eq!(
            chord_masks(8, 2),
            vec![
                0xc0, 0xa0, 0x60, 0x90, 0x50, 0x30, 0x88, 0x48, 0x28, 0x18, 0x84, 0x44, 0x24,
                0x14, 0xc, 0x82, 0x42, 0x22, 0x12, 0xa, 0x6, 0x81, 0x41, 0x21, 0x11, 0x9, 0x5,
                0x3
            ]
        );
        assert_eq!(chord_masks(8, 8), vec![0xff]);
        assert_eq!(
            &chord_masks(8, 3)[..5],
            &[0xe0, 0xd0, 0xb0, 0x70, 0xc8]
        );
    }

    #[test]
    fn sixths_use_every_other_twelfth() {
        assert_eq!(snap_spacing_192nds(12.0), vec![16]);
        assert_eq!(snap_spacing_192nds(6.0), vec![32]);
        let rows = placement_rows(0, 191, PatternSnap::Named(6));
        assert_eq!(rows, vec![0, 32, 64, 96, 128, 160]);
    }

    #[test]
    fn custom_snaps_follow_kangalio_spacing() {
        assert_eq!(snap_spacing_192nds(36.0), vec![6, 5, 5]);
        let rows = placement_rows(0, 16, PatternSnap::Other(36.0));
        assert_eq!(rows, vec![0, 6, 11, 16]);
    }

    #[test]
    fn same_seed_repeats_the_same_pattern() {
        let region = RegionRows {
            begin: 0,
            end: 191,
        };
        let options = GeneratePatternOptions::default();
        let mut first = BTreeMap::new();
        let mut second = BTreeMap::new();
        generate_pattern(&mut first, region, options.clone(), 4, 42);
        generate_pattern(&mut second, region, options, 4, 42);
        assert_eq!(first, second);
        assert_eq!(tap_count(&first), 16);
    }

    #[test]
    fn default_jack_gap_blocks_sixteenth_jacks() {
        let region = RegionRows {
            begin: 0,
            end: 191,
        };
        let mut notes = BTreeMap::new();
        generate_pattern(
            &mut notes,
            region,
            GeneratePatternOptions::default(),
            4,
            7,
        );
        let rows = placement_rows(0, 191, PatternSnap::Named(16));
        for pair in rows.windows(2) {
            let left = row_mask(&notes, pair[0], 4);
            let right = row_mask(&notes, pair[1], 4);
            assert_eq!(left & right, 0, "jack between {} and {}", pair[0], pair[1]);
        }
    }

    #[test]
    fn jumpstream_places_two_notes_on_the_first_step() {
        let region = RegionRows {
            begin: 0,
            end: 47,
        };
        let options = GeneratePatternOptions {
            style: PatternStyle::Jumpstream2,
            ..GeneratePatternOptions::default()
        };
        let mut notes = BTreeMap::new();
        generate_pattern(&mut notes, region, options, 4, 99);
        assert_eq!(row_mask(&notes, 0, 4).count_ones(), 2);
        assert_eq!(row_mask(&notes, 12, 4).count_ones(), 1);
    }

    #[test]
    fn generator_replaces_region_notes_and_overlapping_holds() {
        let mut notes = BTreeMap::new();
        notes.insert(
            0,
            vec![
                Note {
                    kind: NoteKind::HoldStart,
                    player: 0,
                },
                Note::default(),
                Note::default(),
                Note::default(),
            ],
        );
        notes.insert(
            96,
            vec![
                Note {
                    kind: NoteKind::HoldEnd,
                    player: 0,
                },
                Note {
                    kind: NoteKind::Mine,
                    player: 0,
                },
                Note::default(),
                Note::default(),
            ],
        );
        notes.insert(
            240,
            vec![
                Note {
                    kind: NoteKind::Tap,
                    player: 0,
                },
                Note::default(),
                Note::default(),
                Note::default(),
            ],
        );
        let outcome = generate_pattern(
            &mut notes,
            RegionRows {
                begin: 48,
                end: 120,
            },
            GeneratePatternOptions::default(),
            4,
            3,
        );
        assert!(outcome.notes > 0);
        assert!(notes
            .get(&0)
            .is_none_or(|row| row[0].kind == NoteKind::Empty));
        assert!(notes
            .get(&96)
            .is_none_or(|row| row.iter().all(|note| note.kind != NoteKind::Mine)));
        assert_eq!(
            notes.get(&240).map(|row| row[0].kind),
            Some(NoteKind::Tap)
        );
        assert!(notes
            .range(48..=120)
            .all(|(_, row)| row.iter().all(|note| matches!(
                note.kind,
                NoteKind::Empty | NoteKind::Tap
            ))));
    }

    #[test]
    fn other_modes_generate_for_five_and_ten_columns() {
        for lanes in [5usize, 7, 9, 10] {
            let mut notes = BTreeMap::new();
            let outcome = generate_pattern(
                &mut notes,
                RegionRows {
                    begin: 0,
                    end: 191,
                },
                GeneratePatternOptions {
                    style: PatternStyle::Jumps,
                    ..GeneratePatternOptions::default()
                },
                lanes,
                11,
            );
            assert!(outcome.notes > 0, "lanes {lanes}");
            assert!(notes.values().all(|row| row.len() == lanes));
            assert!(notes.values().all(|row| {
                row.iter().filter(|note| note.kind == NoteKind::Tap).count() == 2
            }));
        }
    }

    #[test]
    fn custom_pattern_reads_digits_up_to_the_lane_count() {
        let options = GeneratePatternOptions {
            style: PatternStyle::Custom,
            custom_pattern: "1a20".to_owned(),
            ..GeneratePatternOptions::default()
        };
        assert_eq!(options.pattern_digits(4), vec![1, 2, 0]);
    }
}
