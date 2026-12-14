// DDream Plus - a sample-accurate StepMania chart editor.
// Copyright (C) 2026 DDream Plus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Where an edit happened, derived by comparing the before and after snapshots.
//! Undo and redo jump to the earliest of these.

use std::collections::{BTreeMap, BTreeSet};

use crate::bg_changes::BgChange;
use crate::comments::{ChartComment, CommentPlace};
use crate::model::{
    BpmSegment, DelaySegment, FakeRegion, LabelSegment, Note, NoteKind, ScrollSegment,
    SpeedSegment, SplitTiming, StopSegment, WarpSegment, ROWS_PER_BEAT,
};
use crate::recolor::RequantizeEffect;
use crate::sync::Marker;

#[derive(Clone, Debug, PartialEq)]
pub enum EditFocus {
    /// A chart row. `chart` is `None` for song-wide timing on the song clock.
    Row { chart: Option<usize>, row: i64 },
    /// An audio position in samples (comments, sync markers, preview start).
    Sample(i64),
}

/// The slices undo compares. Each pair is `(before, after)`.
pub struct TimingSides<'a> {
    pub chart_notes: (&'a [BTreeMap<i64, Vec<Note>>], &'a [BTreeMap<i64, Vec<Note>>]),
    pub markers: (&'a [Marker], &'a [Marker]),
    pub bpms: (&'a [BpmSegment], &'a [BpmSegment]),
    pub stops: (&'a [StopSegment], &'a [StopSegment]),
    pub delays: (&'a [DelaySegment], &'a [DelaySegment]),
    pub warps: (&'a [WarpSegment], &'a [WarpSegment]),
    pub fakes: (&'a [FakeRegion], &'a [FakeRegion]),
    pub scrolls: (&'a [ScrollSegment], &'a [ScrollSegment]),
    pub speeds: (&'a [SpeedSegment], &'a [SpeedSegment]),
    pub labels: (&'a [LabelSegment], &'a [LabelSegment]),
    pub split_timings: (&'a [Option<SplitTiming>], &'a [Option<SplitTiming>]),
    pub background_layers: (
        &'a [Vec<BgChange>; crate::bg_changes::NUM_BG_LAYERS],
        &'a [Vec<BgChange>; crate::bg_changes::NUM_BG_LAYERS],
    ),
    pub offset_seconds: (f64, f64),
    pub sample_start_seconds: (f64, f64),
    pub comments: (&'a [ChartComment], &'a [ChartComment]),
    pub requantize: (&'a [Vec<RequantizeEffect>], &'a [Vec<RequantizeEffect>]),
}

fn row_is_empty(notes: &BTreeMap<i64, Vec<Note>>, row: i64) -> bool {
    notes
        .get(&row)
        .is_none_or(|lane_notes| lane_notes.iter().all(|note| note.kind == NoteKind::Empty))
}

/// First row whose notes differ. A missing row and a row of empty cells match.
pub fn first_changed_note_row(
    before: &BTreeMap<i64, Vec<Note>>,
    after: &BTreeMap<i64, Vec<Note>>,
) -> Option<i64> {
    let mut rows: BTreeSet<i64> = before.keys().copied().collect();
    rows.extend(after.keys().copied());
    rows.into_iter().find(|row| {
        let left_empty = row_is_empty(before, *row);
        let right_empty = row_is_empty(after, *row);
        if left_empty && right_empty {
            return false;
        }
        before.get(row) != after.get(row)
    })
}

/// Smallest row present in only one of the two lists.
pub fn first_changed_row<T: PartialEq>(
    before: &[T],
    after: &[T],
    row_of: impl Fn(&T) -> i64,
) -> Option<i64> {
    let mut rows = Vec::new();
    for item in before {
        if !after.iter().any(|other| other == item) {
            rows.push(row_of(item));
        }
    }
    for item in after {
        if !before.iter().any(|other| other == item) {
            rows.push(row_of(item));
        }
    }
    rows.into_iter().min()
}

fn push_row_change<T: PartialEq>(
    focuses: &mut Vec<EditFocus>,
    before: &[T],
    after: &[T],
    chart: Option<usize>,
    row_of: impl Fn(&T) -> i64,
) {
    if let Some(row) = first_changed_row(before, after, row_of) {
        focuses.push(EditFocus::Row { chart, row });
    }
}

fn comment_sample(comment: &ChartComment, sample_rate: u32) -> i64 {
    let seconds = match comment.place {
        CommentPlace::Time { time } => time,
        CommentPlace::Region { region_start, region_end } => region_start.min(region_end),
    };
    (seconds * f64::from(sample_rate.max(1))).round() as i64
}

/// Every place the two timing snapshots differ. An offset-only change yields nothing.
pub fn first_timing_change(sides: &TimingSides<'_>, sample_rate: u32) -> Vec<EditFocus> {
    let mut focuses = Vec::new();
    push_row_change(&mut focuses, sides.bpms.0, sides.bpms.1, None, |segment| segment.row);
    push_row_change(&mut focuses, sides.stops.0, sides.stops.1, None, |segment| segment.row);
    push_row_change(&mut focuses, sides.delays.0, sides.delays.1, None, |segment| segment.row);
    push_row_change(&mut focuses, sides.warps.0, sides.warps.1, None, |segment| segment.row);
    push_row_change(&mut focuses, sides.fakes.0, sides.fakes.1, None, |segment| segment.row);
    push_row_change(&mut focuses, sides.scrolls.0, sides.scrolls.1, None, |segment| segment.row);
    push_row_change(&mut focuses, sides.speeds.0, sides.speeds.1, None, |segment| segment.row);
    push_row_change(&mut focuses, sides.labels.0, sides.labels.1, None, |segment| segment.row);
    let layer_count = sides.background_layers.0.len().min(sides.background_layers.1.len());
    for layer in 0..layer_count {
        if let Some(row) = first_changed_row(
            &sides.background_layers.0[layer],
            &sides.background_layers.1[layer],
            |change| (change.start_beat * ROWS_PER_BEAT as f64).round() as i64,
        ) {
            focuses.push(EditFocus::Row { chart: None, row });
        }
    }
    let charts = sides.chart_notes.0.len().max(sides.chart_notes.1.len());
    for index in 0..charts {
        let empty = BTreeMap::new();
        let before = sides.chart_notes.0.get(index).unwrap_or(&empty);
        let after = sides.chart_notes.1.get(index).unwrap_or(&empty);
        if let Some(row) = first_changed_note_row(before, after) {
            focuses.push(EditFocus::Row {
                chart: Some(index),
                row,
            });
        }
    }
    let splits = sides.split_timings.0.len().max(sides.split_timings.1.len());
    for index in 0..splits {
        let before = sides.split_timings.0.get(index).and_then(|timing| timing.as_ref());
        let after = sides.split_timings.1.get(index).and_then(|timing| timing.as_ref());
        match (before, after) {
            (Some(before), Some(after)) => {
                push_row_change(
                    &mut focuses,
                    &before.speeds,
                    &after.speeds,
                    Some(index),
                    |segment| segment.row,
                );
                push_row_change(
                    &mut focuses,
                    &before.bpms,
                    &after.bpms,
                    Some(index),
                    |segment| segment.row,
                );
                push_row_change(
                    &mut focuses,
                    &before.stops,
                    &after.stops,
                    Some(index),
                    |segment| segment.row,
                );
                push_row_change(
                    &mut focuses,
                    &before.scrolls,
                    &after.scrolls,
                    Some(index),
                    |segment| segment.row,
                );
                push_row_change(
                    &mut focuses,
                    &before.labels,
                    &after.labels,
                    Some(index),
                    |segment| segment.row,
                );
            }
            (Some(timing), None) | (None, Some(timing)) => {
                if let Some(segment) = timing.bpms.first() {
                    focuses.push(EditFocus::Row {
                        chart: Some(index),
                        row: segment.row,
                    });
                }
            }
            (None, None) => {}
        }
    }
    let requantize_len = sides.requantize.0.len().max(sides.requantize.1.len());
    for index in 0..requantize_len {
        let before = sides.requantize.0.get(index).map(Vec::as_slice).unwrap_or(&[]);
        let after = sides.requantize.1.get(index).map(Vec::as_slice).unwrap_or(&[]);
        push_row_change(&mut focuses, before, after, Some(index), |effect| effect.mark_row);
    }
    let mut comment_ids: BTreeSet<u64> = sides.comments.0.iter().map(|comment| comment.id).collect();
    comment_ids.extend(sides.comments.1.iter().map(|comment| comment.id));
    for id in comment_ids {
        let before = sides.comments.0.iter().find(|comment| comment.id == id);
        let after = sides.comments.1.iter().find(|comment| comment.id == id);
        if before != after {
            if let Some(comment) = after.or(before) {
                focuses.push(EditFocus::Sample(comment_sample(comment, sample_rate)));
            }
        }
    }
    if let Some(sample) = crate::sync::SyncTrack::first_changed_marker_sample(sides.markers.0, sides.markers.1) {
        focuses.push(EditFocus::Sample(sample));
    }
    if sides.sample_start_seconds.0 != sides.sample_start_seconds.1 {
        let seconds = sides.sample_start_seconds.1;
        focuses.push(EditFocus::Sample(
            (seconds * f64::from(sample_rate.max(1))).round() as i64,
        ));
    }
    let _ = sides.offset_seconds;
    focuses
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bg_changes::BgChange;
    use crate::comments::{ChartComment, CommentPlace};
    use crate::model::{
        BpmSegment, DelaySegment, FakeRegion, LabelSegment, NoteKind, ScrollSegment, SpeedSegment,
        SplitTiming, StopSegment, WarpSegment,
    };
    use crate::sync::Marker;

    fn tap_map(rows: &[(i64, NoteKind)]) -> BTreeMap<i64, Vec<Note>> {
        rows.iter()
            .map(|(row, kind)| {
                (
                    *row,
                    vec![Note {
                        kind: *kind,
                        player: 0,
                    }],
                )
            })
            .collect()
    }

    #[test]
    fn note_changes_report_the_earliest_row() {
        let before = tap_map(&[(48, NoteKind::Tap)]);
        let mut after = before.clone();
        after.insert(
            96,
            vec![Note {
                kind: NoteKind::Tap,
                player: 0,
            }],
        );
        assert_eq!(first_changed_note_row(&before, &after), Some(96));
        let pasted = tap_map(&[(192, NoteKind::Tap), (384, NoteKind::Tap)]);
        assert_eq!(first_changed_note_row(&BTreeMap::new(), &pasted), Some(192));
        assert_eq!(first_changed_note_row(&before, &BTreeMap::new()), Some(48));
        assert_eq!(first_changed_note_row(&before, &before), None);
        let empty = tap_map(&[(48, NoteKind::Empty)]);
        assert_eq!(first_changed_note_row(&BTreeMap::new(), &empty), None);
    }

    #[test]
    fn a_moved_speed_segment_focuses_the_earlier_row() {
        let before = [SpeedSegment {
            row: 480,
            ratio: 1.0,
            ease: 0.0,
            unit_seconds: false,
        }];
        let changed = [SpeedSegment {
            row: 480,
            ratio: 2.0,
            ease: 0.0,
            unit_seconds: false,
        }];
        assert_eq!(
            first_changed_row(&before, &changed, |segment| segment.row),
            Some(480)
        );
        let moved = [SpeedSegment {
            row: 960,
            ratio: 1.0,
            ease: 0.0,
            unit_seconds: false,
        }];
        assert_eq!(
            first_changed_row(&before, &moved, |segment| segment.row),
            Some(480)
        );
    }

    #[test]
    fn offset_alone_is_not_a_place_to_jump() {
        let notes: &[BTreeMap<i64, Vec<Note>>] = &[];
        let markers: &[Marker] = &[];
        let bpms: &[BpmSegment] = &[];
        let stops: &[StopSegment] = &[];
        let delays: &[DelaySegment] = &[];
        let warps: &[WarpSegment] = &[];
        let fakes: &[FakeRegion] = &[];
        let scrolls: &[ScrollSegment] = &[];
        let speeds: &[SpeedSegment] = &[];
        let labels: &[LabelSegment] = &[];
        let splits: &[Option<SplitTiming>] = &[];
        let layers = std::array::from_fn(|_| Vec::new());
        let comments: &[ChartComment] = &[];
        let requantize: &[Vec<RequantizeEffect>] = &[];
        let sides = TimingSides {
            chart_notes: (notes, notes),
            markers: (markers, markers),
            bpms: (bpms, bpms),
            stops: (stops, stops),
            delays: (delays, delays),
            warps: (warps, warps),
            fakes: (fakes, fakes),
            scrolls: (scrolls, scrolls),
            speeds: (speeds, speeds),
            labels: (labels, labels),
            split_timings: (splits, splits),
            background_layers: (&layers, &layers),
            offset_seconds: (0.0, 0.5),
            sample_start_seconds: (0.0, 0.0),
            comments: (comments, comments),
            requantize: (requantize, requantize),
        };
        assert!(first_timing_change(&sides, 48_000).is_empty());
    }

    fn empty_sides<'a>(
        notes: &'a [BTreeMap<i64, Vec<Note>>],
        markers: &'a [Marker],
        bpms: &'a [BpmSegment],
        stops: &'a [StopSegment],
        delays: &'a [DelaySegment],
        warps: &'a [WarpSegment],
        fakes: &'a [FakeRegion],
        scrolls: &'a [ScrollSegment],
        speeds: &'a [SpeedSegment],
        labels: &'a [LabelSegment],
        splits: &'a [Option<SplitTiming>],
        layers: &'a [Vec<BgChange>; crate::bg_changes::NUM_BG_LAYERS],
        comments: &'a [ChartComment],
        requantize: &'a [Vec<RequantizeEffect>],
        offset: (f64, f64),
        sample_start: (f64, f64),
    ) -> TimingSides<'a> {
        TimingSides {
            chart_notes: (notes, notes),
            markers: (markers, markers),
            bpms: (bpms, bpms),
            stops: (stops, stops),
            delays: (delays, delays),
            warps: (warps, warps),
            fakes: (fakes, fakes),
            scrolls: (scrolls, scrolls),
            speeds: (speeds, speeds),
            labels: (labels, labels),
            split_timings: (splits, splits),
            background_layers: (layers, layers),
            offset_seconds: offset,
            sample_start_seconds: sample_start,
            comments: (comments, comments),
            requantize: (requantize, requantize),
        }
    }

    #[test]
    fn a_background_change_focuses_its_row() {
        let notes: &[BTreeMap<i64, Vec<Note>>] = &[];
        let markers: &[Marker] = &[];
        let bpms: &[BpmSegment] = &[];
        let stops: &[StopSegment] = &[];
        let delays: &[DelaySegment] = &[];
        let warps: &[WarpSegment] = &[];
        let fakes: &[FakeRegion] = &[];
        let scrolls: &[ScrollSegment] = &[];
        let speeds: &[SpeedSegment] = &[];
        let labels: &[LabelSegment] = &[];
        let splits: &[Option<SplitTiming>] = &[];
        let comments: &[ChartComment] = &[];
        let requantize: &[Vec<RequantizeEffect>] = &[];
        let before = std::array::from_fn(|_| Vec::new());
        let mut after = std::array::from_fn(|_| Vec::new());
        after[0].push(BgChange {
            start_beat: 10.0,
            ..BgChange::default()
        });
        let mut sides = empty_sides(
            notes, markers, bpms, stops, delays, warps, fakes, scrolls, speeds, labels, splits,
            &before, comments, requantize, (0.0, 0.0), (0.0, 0.0),
        );
        sides.background_layers = (&before, &after);
        assert!(first_timing_change(&sides, 48_000).contains(&EditFocus::Row {
            chart: None,
            row: 480,
        }));
    }

    #[test]
    fn an_edited_comment_focuses_its_sample() {
        let notes: &[BTreeMap<i64, Vec<Note>>] = &[];
        let markers: &[Marker] = &[];
        let bpms: &[BpmSegment] = &[];
        let stops: &[StopSegment] = &[];
        let delays: &[DelaySegment] = &[];
        let warps: &[WarpSegment] = &[];
        let fakes: &[FakeRegion] = &[];
        let scrolls: &[ScrollSegment] = &[];
        let speeds: &[SpeedSegment] = &[];
        let labels: &[LabelSegment] = &[];
        let splits: &[Option<SplitTiming>] = &[];
        let layers = std::array::from_fn(|_| Vec::new());
        let requantize: &[Vec<RequantizeEffect>] = &[];
        let before = [ChartComment {
            id: 1,
            author: String::new(),
            contents: "before".to_owned(),
            created_at: String::new(),
            edited_at: String::new(),
            step_type: String::new(),
            difficulty: String::new(),
            rating: None,
            place: CommentPlace::Time { time: 12.5 },
        }];
        let mut after = before.clone();
        after[0].contents = "after".to_owned();
        let mut sides = empty_sides(
            notes, markers, bpms, stops, delays, warps, fakes, scrolls, speeds, labels, splits,
            &layers, &before, requantize, (0.0, 0.0), (0.0, 0.0),
        );
        sides.comments = (&before, &after);
        assert_eq!(
            first_timing_change(&sides, 48_000),
            vec![EditFocus::Sample(600_000)]
        );
    }

    #[test]
    fn a_split_timing_speed_change_names_that_chart() {
        let notes: &[BTreeMap<i64, Vec<Note>>] = &[];
        let markers: &[Marker] = &[];
        let bpms: &[BpmSegment] = &[];
        let stops: &[StopSegment] = &[];
        let delays: &[DelaySegment] = &[];
        let warps: &[WarpSegment] = &[];
        let fakes: &[FakeRegion] = &[];
        let scrolls: &[ScrollSegment] = &[];
        let speeds: &[SpeedSegment] = &[];
        let labels: &[LabelSegment] = &[];
        let layers = std::array::from_fn(|_| Vec::new());
        let comments: &[ChartComment] = &[];
        let requantize: &[Vec<RequantizeEffect>] = &[];
        let before = vec![None, None, Some(SplitTiming::default())];
        let mut changed = SplitTiming::default();
        changed.speeds.push(SpeedSegment {
            row: 192,
            ratio: 2.0,
            ease: 0.0,
            unit_seconds: false,
        });
        let after = vec![None, None, Some(changed)];
        let mut sides = empty_sides(
            notes, markers, bpms, stops, delays, warps, fakes, scrolls, speeds, labels, &before,
            &layers, comments, requantize, (0.0, 0.0), (0.0, 0.0),
        );
        sides.split_timings = (&before, &after);
        assert!(first_timing_change(&sides, 48_000).contains(&EditFocus::Row {
            chart: Some(2),
            row: 192,
        }));
    }
}
