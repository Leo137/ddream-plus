// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};

use crate::chart_render::{matching_hold_end, matching_hold_start};
use crate::model::{Chart, Note, NoteKind, ROWS_PER_BEAT};

pub const SNAP_VALUES: [u16; 10] = [4, 8, 12, 16, 24, 32, 48, 64, 96, 192];

const MODE1_COLLISION_GAP_SNAP: u16 = 192;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HoldAdjustMode {
    FixedLength,
    ExtendToNextOnColumn,
    ExtendToNextOnAnyColumn,
}

impl HoldAdjustMode {
    pub const ALL: [Self; 3] = [
        Self::FixedLength,
        Self::ExtendToNextOnColumn,
        Self::ExtendToNextOnAnyColumn,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::FixedLength => "Fixed length",
            Self::ExtendToNextOnColumn => "To next note (column)",
            Self::ExtendToNextOnAnyColumn => "To next note (any column)",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::FixedLength => {
                "Extend or retract by a snap amount. Single notes become holds when extending."
            }
            Self::ExtendToNextOnColumn => {
                "Extend holds, rolls, and taps until the next note on the same column."
            }
            Self::ExtendToNextOnAnyColumn => {
                "Extend until the next note on any column, limited by the same column."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnapQuantity {
    pub snap: u16,
    pub count: u32,
}

impl Default for SnapQuantity {
    fn default() -> Self {
        Self {
            snap: 16,
            count: 1,
        }
    }
}

impl SnapQuantity {
    pub fn rows(self) -> i64 {
        self.count as i64 * snap_step_rows(self.snap)
    }

    pub fn default_mode2_gap() -> Self {
        Self {
            snap: 192,
            count: 1,
        }
    }

    pub fn default_mode3_gap() -> Self {
        Self {
            snap: 192,
            count: 0,
        }
    }
}

pub fn snap_step_rows(snap: u16) -> i64 {
    (ROWS_PER_BEAT * 4 / snap as i64).max(1)
}

pub fn snap_name(snap: u16) -> String {
    match snap {
        32 => "32nds".to_owned(),
        64 => "64ths".to_owned(),
        96 => "96ths".to_owned(),
        192 => "192nds".to_owned(),
        n => format!("{n}ths"),
    }
}

pub fn snap_hud_name(snap: u16) -> String {
    match snap {
        32 => "32nd".to_owned(),
        64 => "64th".to_owned(),
        96 => "96th".to_owned(),
        192 => "192nd".to_owned(),
        n => format!("{n}th"),
    }
}

pub fn snap_quantity_phrase(quantity: SnapQuantity) -> String {
    let fraction = if quantity.count == 1 {
        snap_hud_name(quantity.snap)
    } else {
        snap_name(quantity.snap)
    };
    format!("{} {fraction}", quantity.count)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldAdjustOptions {
    pub mode: HoldAdjustMode,
    pub extend: bool,
    pub amount: SnapQuantity,
    pub gap: SnapQuantity,
    pub max_row: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HoldAdjustOutcome {
    pub changed: usize,
    pub skipped: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LogicalHoldNote {
    pub row: i64,
    pub end_row: i64,
    pub lane: usize,
    pub note: Note,
}

pub fn adjust_selected_holds(
    chart: &Chart,
    selected: &BTreeSet<(i64, usize)>,
    options: HoldAdjustOptions,
) -> (Vec<LogicalHoldNote>, Vec<LogicalHoldNote>, HoldAdjustOutcome) {
    let originals = logical_notes_from_selection(chart, selected);
    let mut outcome = HoldAdjustOutcome::default();
    let mut replacements = Vec::new();
    for note in &originals {
        if let Some(updated) = adjust_one_note(chart, *note, options) {
            if updated.end_row != note.end_row || updated.note.kind != note.note.kind {
                replacements.push(updated);
                outcome.changed += 1;
            } else {
                outcome.skipped += 1;
            }
        } else {
            outcome.skipped += 1;
        }
    }
    (originals, replacements, outcome)
}

fn adjust_one_note(
    chart: &Chart,
    note: LogicalHoldNote,
    options: HoldAdjustOptions,
) -> Option<LogicalHoldNote> {
    if !note_is_adjustable(note.note.kind) {
        return None;
    }
    let start = note.row;
    let current_end = if note.end_row > note.row {
        note.end_row
    } else {
        note.row
    };
    let column_cap = max_end_on_column(chart, start, current_end, note.lane, options.max_row);
    let new_end = match options.mode {
        HoldAdjustMode::FixedLength => {
            if options.extend {
                let desired = current_end.saturating_add(options.amount.rows());
                let capped = desired.min(column_cap);
                if capped <= start && note.end_row <= note.row {
                    return None;
                }
                capped.max(start)
            } else {
                if note.end_row <= note.row {
                    return None;
                }
                let desired = current_end.saturating_sub(options.amount.rows());
                desired.max(start)
            }
        }
        HoldAdjustMode::ExtendToNextOnColumn => {
            if !options.extend {
                return None;
            }
            let target = target_before_next_on_column(
                chart,
                current_end,
                note.lane,
                options.gap.rows(),
                options.max_row,
            );
            target.max(start)
        }
        HoldAdjustMode::ExtendToNextOnAnyColumn => {
            if !options.extend {
                return None;
            }
            let any_target = target_before_next_any_column(
                chart,
                current_end,
                options.gap.rows(),
                options.max_row,
            );
            let capped = any_target.min(column_cap);
            capped.max(start)
        }
    };

    let mut kind = note.note.kind;
    if new_end <= start {
        kind = match note.note.kind {
            NoteKind::RollStart | NoteKind::HoldStart => NoteKind::Tap,
            other => other,
        };
        return Some(LogicalHoldNote {
            row: start,
            end_row: start,
            lane: note.lane,
            note: Note {
                kind,
                player: note.note.player,
            },
        });
    }
    if options.extend
        && note.end_row <= note.row
        && matches!(kind, NoteKind::Tap | NoteKind::KeySound)
    {
        kind = NoteKind::HoldStart;
    }
    Some(LogicalHoldNote {
        row: start,
        end_row: new_end,
        lane: note.lane,
        note: Note {
            kind,
            player: note.note.player,
        },
    })
}

fn note_is_adjustable(kind: NoteKind) -> bool {
    matches!(
        kind,
        NoteKind::Tap
            | NoteKind::KeySound
            | NoteKind::HoldStart
            | NoteKind::RollStart
    )
}

fn max_end_on_column(
    chart: &Chart,
    start_row: i64,
    after_row: i64,
    lane: usize,
    max_row: i64,
) -> i64 {
    let gap = snap_step_rows(MODE1_COLLISION_GAP_SNAP);
    let next = next_note_row_on_lane(chart, after_row, lane, start_row);
    let cap = next.map(|row| row - gap).unwrap_or(max_row);
    cap.min(max_row)
}

fn target_before_next_on_column(
    chart: &Chart,
    after_row: i64,
    lane: usize,
    gap_rows: i64,
    max_row: i64,
) -> i64 {
    let next = next_note_row_on_lane(chart, after_row, lane, after_row);
    next.map(|row| (row - gap_rows).min(max_row))
        .unwrap_or(max_row)
}

fn target_before_next_any_column(
    chart: &Chart,
    after_row: i64,
    gap_rows: i64,
    max_row: i64,
) -> i64 {
    let next = next_note_row_any_column(chart, after_row);
    next.map(|row| (row - gap_rows).min(max_row))
        .unwrap_or(max_row)
}

fn next_note_row_on_lane(
    chart: &Chart,
    after_row: i64,
    lane: usize,
    skip_at_or_below: i64,
) -> Option<i64> {
    chart
        .notes
        .range((after_row + 1)..)
        .find_map(|(row, notes)| {
            if *row <= skip_at_or_below {
                return None;
            }
            notes.get(lane).and_then(|note| {
                (note.kind != NoteKind::Empty).then_some(*row)
            })
        })
}

fn next_note_row_any_column(chart: &Chart, after_row: i64) -> Option<i64> {
    chart.notes.range((after_row + 1)..).find_map(|(row, notes)| {
        notes
            .iter()
            .any(|note| note.kind != NoteKind::Empty)
            .then_some(*row)
    })
}

fn logical_notes_from_selection(
    chart: &Chart,
    selected: &BTreeSet<(i64, usize)>,
) -> Vec<LogicalHoldNote> {
    let events = expand_selected_note_events(chart, selected);
    let mut notes = Vec::new();
    let mut seen_holds = BTreeSet::new();
    for &(row, lane) in &events {
        let Some(note) = chart
            .notes
            .get(&row)
            .and_then(|notes| notes.get(lane))
            .copied()
        else {
            continue;
        };
        if !note_is_adjustable(note.kind) {
            continue;
        }
        match note.kind {
            NoteKind::HoldStart | NoteKind::RollStart => {
                if seen_holds.insert((row, lane)) {
                    notes.push(LogicalHoldNote {
                        row,
                        end_row: matching_hold_end(chart, row, lane).unwrap_or(row),
                        lane,
                        note,
                    });
                }
            }
            _ => notes.push(LogicalHoldNote {
                row,
                end_row: row,
                lane,
                note,
            }),
        }
    }
    notes
}

fn expand_selected_note_events(
    chart: &Chart,
    selected: &BTreeSet<(i64, usize)>,
) -> BTreeSet<(i64, usize)> {
    let mut events = selected.clone();
    for &(row, lane) in selected {
        let kind = chart
            .notes
            .get(&row)
            .and_then(|notes| notes.get(lane))
            .map(|note| note.kind);
        match kind {
            Some(NoteKind::HoldStart | NoteKind::RollStart) => {
                if let Some(end) = matching_hold_end(chart, row, lane) {
                    events.insert((end, lane));
                }
            }
            Some(NoteKind::HoldEnd) => {
                if let Some(start) = matching_hold_start(chart, row, lane) {
                    events.insert((start, lane));
                }
            }
            _ => {}
        }
    }
    events
}

pub fn merge_replacements(
    originals: &[LogicalHoldNote],
    replacements: &[LogicalHoldNote],
) -> Vec<LogicalHoldNote> {
    let mut by_key: BTreeMap<(i64, usize), LogicalHoldNote> = originals
        .iter()
        .copied()
        .map(|note| ((note.row, note.lane), note))
        .collect();
    for note in replacements {
        by_key.insert((note.row, note.lane), *note);
    }
    by_key.into_values().collect()
}

pub fn status_message(outcome: &HoldAdjustOutcome, extend: bool) -> String {
    if outcome.changed == 0 {
        return "Hold retract/extend made no changes.".to_owned();
    }
    let verb = if extend { "Extended" } else { "Retracted" };
    match outcome.changed {
        1 => format!("{verb} 1 note."),
        count => format!("{verb} {count} notes."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Chart;

    fn note(kind: NoteKind) -> Note {
        Note { kind, player: 0 }
    }

    fn chart(notes: BTreeMap<i64, Vec<Note>>) -> Chart {
        Chart {
            notes,
            ..Chart::default()
        }
    }

    fn kind_at(chart: &Chart, row: i64, lane: usize) -> NoteKind {
        chart
            .notes
            .get(&row)
            .and_then(|notes| notes.get(lane))
            .map(|note| note.kind)
            .unwrap_or(NoteKind::Empty)
    }

    #[test]
    fn extend_tap_by_sixteenth() {
        let mut notes = BTreeMap::new();
        notes.insert(0, vec![note(NoteKind::Tap); 4]);
        let chart = chart(notes);
        let selected = BTreeSet::from([(0, 0)]);
        let options = HoldAdjustOptions {
            mode: HoldAdjustMode::FixedLength,
            extend: true,
            amount: SnapQuantity {
                snap: 16,
                count: 1,
            },
            gap: SnapQuantity::default(),
            max_row: 10_000,
        };
        let (_, replacements, outcome) = adjust_selected_holds(&chart, &selected, options);
        assert_eq!(outcome.changed, 1);
        assert_eq!(replacements[0].end_row, 12);
        assert_eq!(replacements[0].note.kind, NoteKind::HoldStart);
    }

    #[test]
    fn retract_hold_to_tap() {
        let mut notes = BTreeMap::new();
        notes.insert(
            0,
            vec![
                note(NoteKind::HoldStart),
                note(NoteKind::Empty),
                note(NoteKind::Empty),
                note(NoteKind::Empty),
            ],
        );
        notes.insert(48, vec![note(NoteKind::HoldEnd); 4]);
        let chart = chart(notes);
        let selected = BTreeSet::from([(0, 0)]);
        let options = HoldAdjustOptions {
            mode: HoldAdjustMode::FixedLength,
            extend: false,
            amount: SnapQuantity {
                snap: 4,
                count: 1,
            },
            gap: SnapQuantity::default(),
            max_row: 10_000,
        };
        let (_, replacements, outcome) = adjust_selected_holds(&chart, &selected, options);
        assert_eq!(outcome.changed, 1);
        assert_eq!(replacements[0].note.kind, NoteKind::Tap);
        assert_eq!(replacements[0].end_row, 0);
    }

    #[test]
    fn extend_clamps_before_next_column_note() {
        let mut notes = BTreeMap::new();
        notes.insert(0, vec![note(NoteKind::HoldStart); 4]);
        notes.insert(48, vec![note(NoteKind::HoldEnd); 4]);
        notes.insert(96, vec![note(NoteKind::Tap); 4]);
        let chart = chart(notes);
        let selected = BTreeSet::from([(0, 0)]);
        let options = HoldAdjustOptions {
            mode: HoldAdjustMode::FixedLength,
            extend: true,
            amount: SnapQuantity {
                snap: 4,
                count: 4,
            },
            gap: SnapQuantity::default(),
            max_row: 10_000,
        };
        let (_, replacements, _) = adjust_selected_holds(&chart, &selected, options);
        assert_eq!(replacements[0].end_row, 95);
    }

    #[test]
    fn roll_stays_roll_when_extending() {
        let mut notes = BTreeMap::new();
        notes.insert(0, vec![note(NoteKind::RollStart); 4]);
        notes.insert(24, vec![note(NoteKind::HoldEnd); 4]);
        let chart = chart(notes);
        let selected = BTreeSet::from([(0, 0)]);
        let options = HoldAdjustOptions {
            mode: HoldAdjustMode::FixedLength,
            extend: true,
            amount: SnapQuantity {
                snap: 16,
                count: 1,
            },
            gap: SnapQuantity::default(),
            max_row: 10_000,
        };
        let (_, replacements, _) = adjust_selected_holds(&chart, &selected, options);
        assert_eq!(replacements[0].note.kind, NoteKind::RollStart);
    }

    #[test]
    fn mine_is_skipped() {
        let mut notes = BTreeMap::new();
        notes.insert(0, vec![note(NoteKind::Mine); 4]);
        let chart = chart(notes);
        let selected = BTreeSet::from([(0, 0)]);
        let options = HoldAdjustOptions {
            mode: HoldAdjustMode::FixedLength,
            extend: true,
            amount: SnapQuantity::default(),
            gap: SnapQuantity::default(),
            max_row: 10_000,
        };
        let (_, replacements, outcome) = adjust_selected_holds(&chart, &selected, options);
        assert!(replacements.is_empty());
        assert_eq!(outcome.changed, 0);
        assert_eq!(outcome.skipped, 0);
    }

    #[test]
    fn extend_to_next_on_column_uses_gap() {
        let mut notes = BTreeMap::new();
        notes.insert(0, vec![note(NoteKind::Tap); 4]);
        notes.insert(48, vec![note(NoteKind::Tap); 4]);
        let chart = chart(notes);
        let selected = BTreeSet::from([(0, 0)]);
        let options = HoldAdjustOptions {
            mode: HoldAdjustMode::ExtendToNextOnColumn,
            extend: true,
            amount: SnapQuantity::default(),
            gap: SnapQuantity {
                snap: 192,
                count: 1,
            },
            max_row: 10_000,
        };
        let (_, replacements, _) = adjust_selected_holds(&chart, &selected, options);
        assert_eq!(replacements[0].end_row, 47);
        assert_eq!(replacements[0].note.kind, NoteKind::HoldStart);
    }
}
