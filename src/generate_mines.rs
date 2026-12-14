// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};

use crate::chart_render::{chart_notes_in_row_range, holds_intersecting_row_range, matching_hold_end};
use crate::hold_retract_extend::SnapQuantity;
use crate::model::{chart_row_allows_placement, Chart, Note, NoteKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RegionRows {
    pub begin: i64,
    pub end: i64,
}

impl RegionRows {
    pub fn bounds(self) -> (i64, i64) {
        (self.begin.min(self.end), self.begin.max(self.end))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerateMinesMode {
    AfterSelected,
    BeforeSelected,
    FillEveryNth,
}

impl GenerateMinesMode {
    pub const ALL: [Self; 3] = [
        Self::AfterSelected,
        Self::BeforeSelected,
        Self::FillEveryNth,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::AfterSelected => "After notes",
            Self::BeforeSelected => "Before notes",
            Self::FillEveryNth => "Fill every Nth",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::AfterSelected => {
                "Place a mine after each note in the region by the chosen distance. \
                 Existing mines in the region are not used as sources."
            }
            Self::BeforeSelected => {
                "Place a mine before each note in the region by the chosen distance. \
                 Existing mines in the region are not used as sources."
            }
            Self::FillEveryNth => {
                "Fill the region’s time range with mines on a snap grid. \
                 Only empty cells are used; occupied rows are skipped."
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GenerateMinesOptions {
    pub mode: GenerateMinesMode,
    pub distance: SnapQuantity,
    pub interval: SnapQuantity,
    pub offset: SnapQuantity,
    pub earliest_row: i64,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct GenerateMinesOutcome {
    pub placed: usize,
    pub skipped: usize,
}

pub fn notes_in_region(chart: &Chart, region: RegionRows) -> BTreeSet<(i64, usize)> {
    let (min_row, max_row) = region.bounds();
    let mut cells = BTreeSet::new();
    for (row, notes) in chart_notes_in_row_range(chart, min_row, max_row) {
        for (lane, note) in notes.iter().enumerate() {
            if !matches!(note.kind, NoteKind::Empty | NoteKind::HoldEnd) {
                cells.insert((*row, lane));
            }
        }
    }
    for hold in holds_intersecting_row_range(chart, min_row, max_row) {
        cells.insert((hold.start_row, hold.lane));
    }
    cells
}

pub fn plan_mine_placements(
    chart: &Chart,
    region: RegionRows,
    options: GenerateMinesOptions,
) -> BTreeSet<(i64, usize)> {
    let lane_count = chart.lane_count();
    if lane_count == 0 {
        return BTreeSet::new();
    }
    let (region_start, region_end) = region.bounds();
    if region_end < region_start {
        return BTreeSet::new();
    }
    let mut targets = BTreeSet::new();
    match options.mode {
        GenerateMinesMode::AfterSelected | GenerateMinesMode::BeforeSelected => {
            let delta = options.distance.rows();
            if delta == 0 {
                return BTreeSet::new();
            }
            let sign = if options.mode == GenerateMinesMode::AfterSelected {
                1
            } else {
                -1
            };
            for &(row, lane) in &notes_in_region(chart, region) {
                if !source_note_for_mine(chart, row, lane) {
                    continue;
                }
                let target_row = row + sign * delta;
                if mine_can_place(chart, target_row, lane, options.earliest_row) {
                    targets.insert((target_row, lane));
                }
            }
        }
        GenerateMinesMode::FillEveryNth => {
            let interval = options.interval.rows();
            if interval == 0 {
                return BTreeSet::new();
            }
            let offset = options.offset.rows();
            let mut row = region_start.saturating_add(offset);
            while row <= region_end {
                for lane in 0..lane_count {
                    if mine_can_place(chart, row, lane, options.earliest_row) {
                        targets.insert((row, lane));
                    }
                }
                row = row.saturating_add(interval);
            }
        }
    }
    targets
}

pub fn apply_mine_placements(
    chart: &mut Chart,
    placements: &BTreeSet<(i64, usize)>,
    earliest_row: i64,
) -> GenerateMinesOutcome {
    let lanes = chart.lane_count();
    let mut outcome = GenerateMinesOutcome::default();
    for &(row, lane) in placements {
        if lane >= lanes {
            outcome.skipped += 1;
            continue;
        }
        if !mine_can_place(chart, row, lane, earliest_row) {
            outcome.skipped += 1;
            continue;
        }
        if place_mine(chart, row, lane, lanes, earliest_row) {
            outcome.placed += 1;
        } else {
            outcome.skipped += 1;
        }
    }
    outcome
}

pub fn generate_mines(
    chart: &mut Chart,
    region: RegionRows,
    options: GenerateMinesOptions,
) -> GenerateMinesOutcome {
    let placements = plan_mine_placements(chart, region, options);
    apply_mine_placements(chart, &placements, options.earliest_row)
}

pub fn status_message(outcome: &GenerateMinesOutcome) -> String {
    match outcome.placed {
        0 => "No mines were placed.".to_owned(),
        1 => "Placed 1 mine.".to_owned(),
        count => format!("Placed {count} mines."),
    }
}

fn source_note_for_mine(chart: &Chart, row: i64, lane: usize) -> bool {
    let Some(note) = chart
        .notes
        .get(&row)
        .and_then(|notes| notes.get(lane))
    else {
        return false;
    };
    !matches!(
        note.kind,
        NoteKind::Empty | NoteKind::HoldEnd | NoteKind::Mine
    )
}

fn mine_can_place(chart: &Chart, row: i64, lane: usize, earliest_row: i64) -> bool {
    if row < 0 || !chart_row_allows_placement(row, earliest_row) {
        return false;
    }
    let kind = chart
        .notes
        .get(&row)
        .and_then(|notes| notes.get(lane))
        .map(|note| note.kind)
        .unwrap_or(NoteKind::Empty);
    if kind != NoteKind::Empty {
        return false;
    }
    hold_body_covers(chart, row, lane).is_none()
}

fn hold_body_covers(chart: &Chart, row: i64, lane: usize) -> Option<()> {
    let (start, _) = chart.notes.range(..=row).rev().find_map(|(start, notes)| {
        let note = notes.get(lane)?;
        matches!(note.kind, NoteKind::HoldStart | NoteKind::RollStart)
            .then_some((*start, note.kind))
    })?;
    let end = matching_hold_end(chart, start, lane)?;
    (start <= row && row <= end).then_some(())
}

fn place_mine(
    chart: &mut Chart,
    row: i64,
    lane: usize,
    lanes: usize,
    earliest_row: i64,
) -> bool {
    if !mine_can_place(chart, row, lane, earliest_row) {
        return false;
    }
    let notes = chart
        .notes
        .entry(row)
        .or_insert_with(|| vec![Note::default(); lanes]);
    if notes.len() < lanes {
        notes.resize(lanes, Note::default());
    }
    notes[lane] = Note {
        kind: NoteKind::Mine,
        player: 0,
    };
    chart.mark_notes_placed();
    true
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
    fn places_mine_after_tap() {
        let mut notes = BTreeMap::new();
        notes.insert(
            0,
            vec![
                note(NoteKind::Tap),
                note(NoteKind::Empty),
                note(NoteKind::Empty),
                note(NoteKind::Empty),
            ],
        );
        let mut chart = chart(notes);
        let region = RegionRows { begin: 0, end: 48 };
        let options = GenerateMinesOptions {
            mode: GenerateMinesMode::AfterSelected,
            distance: SnapQuantity {
                snap: 16,
                count: 1,
            },
            interval: SnapQuantity::default(),
            offset: SnapQuantity::default(),
            earliest_row: 0,
        };
        let outcome = generate_mines(&mut chart, region, options);
        assert_eq!(outcome.placed, 1);
        assert_eq!(kind_at(&chart, 12, 0), NoteKind::Mine);
    }

    #[test]
    fn skips_mine_as_source_in_region() {
        let mut notes = BTreeMap::new();
        notes.insert(0, vec![note(NoteKind::Mine); 4]);
        let mut chart = chart(notes);
        let region = RegionRows { begin: 0, end: 48 };
        let options = GenerateMinesOptions {
            mode: GenerateMinesMode::AfterSelected,
            distance: SnapQuantity::default(),
            interval: SnapQuantity::default(),
            offset: SnapQuantity::default(),
            earliest_row: 0,
        };
        let outcome = generate_mines(&mut chart, region, options);
        assert_eq!(outcome.placed, 0);
    }

    #[test]
    fn does_not_place_on_hold_body() {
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
        let mut chart = chart(notes);
        let region = RegionRows { begin: 0, end: 48 };
        let options = GenerateMinesOptions {
            mode: GenerateMinesMode::AfterSelected,
            distance: SnapQuantity {
                snap: 16,
                count: 1,
            },
            interval: SnapQuantity::default(),
            offset: SnapQuantity::default(),
            earliest_row: 0,
        };
        let outcome = generate_mines(&mut chart, region, options);
        assert_eq!(outcome.placed, 0);
        assert_eq!(kind_at(&chart, 12, 0), NoteKind::Empty);
    }

    #[test]
    fn fill_every_nth_respects_offset_and_interval() {
        let mut notes = BTreeMap::new();
        notes.insert(0, vec![note(NoteKind::Tap); 4]);
        notes.insert(96, vec![note(NoteKind::Tap); 4]);
        let mut chart = chart(notes);
        let region = RegionRows { begin: 0, end: 96 };
        let options = GenerateMinesOptions {
            mode: GenerateMinesMode::FillEveryNth,
            distance: SnapQuantity::default(),
            interval: SnapQuantity {
                snap: 8,
                count: 1,
            },
            offset: SnapQuantity {
                snap: 8,
                count: 1,
            },
            earliest_row: 0,
        };
        let outcome = generate_mines(&mut chart, region, options);
        assert!(outcome.placed >= 2);
        assert_eq!(kind_at(&chart, 24, 0), NoteKind::Mine);
        assert_eq!(kind_at(&chart, 48, 0), NoteKind::Mine);
    }
}
