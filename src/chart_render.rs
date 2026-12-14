// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::ops::Bound;

use eframe::egui::{Color32, Painter, Pos2};

use crate::assets::quantization_for_row;
use crate::model::{Chart, Note, NoteKind};
use crate::sync::SyncTrack;

pub fn matching_hold_end(chart: &Chart, start_row: i64, lane: usize) -> Option<i64> {
    for (row, notes) in chart.notes.range(start_row.saturating_add(1)..) {
        let Some(note) = notes.get(lane) else {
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

pub fn matching_hold_start(chart: &Chart, end_row: i64, lane: usize) -> Option<i64> {
    for (row, notes) in chart.notes.range(..end_row).rev() {
        let Some(note) = notes.get(lane) else {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldSpan {
    pub start_row: i64,
    pub lane: usize,
    pub end_row: i64,
    pub roll: bool,
}

fn hold_intersects_row_range(start_row: i64, end_row: i64, min_row: i64, max_row: i64) -> bool {
    start_row <= max_row && end_row >= min_row
}

/// Lane columns needed to paint `notes` and every hold/roll head in them.
/// Hold lanes index into their rows, so the widest row already covers them.
pub fn chart_draw_lane_count(chart: &Chart, notes: &BTreeMap<i64, Vec<Note>>) -> usize {
    let from_notes = notes.values().map(|row| row.len()).max().unwrap_or(0);
    from_notes.max(chart.lane_count()).max(1)
}

/// Every matched hold/roll in the chart, in head-row/lane order.
pub fn collect_hold_spans(chart: &Chart) -> Vec<HoldSpan> {
    collect_hold_spans_in(chart, &chart.notes)
}

/// `collect_hold_spans` over another note map (a layer) with `chart`'s lane count.
pub fn collect_hold_spans_in(chart: &Chart, note_map: &BTreeMap<i64, Vec<Note>>) -> Vec<HoldSpan> {
    let lane_count = chart_draw_lane_count(chart, note_map);
    let mut open: Vec<Option<(i64, bool)>> = vec![None; lane_count];
    let mut holds = Vec::new();
    for (row, notes) in note_map {
        for (lane, note) in notes.iter().enumerate() {
            match note.kind {
                NoteKind::HoldStart | NoteKind::RollStart => {
                    // A second head invalidates an unmatched head in the same way as
                    // matching_hold_end: only the newer hold can consume a later tail.
                    open[lane] = Some((*row, note.kind == NoteKind::RollStart));
                }
                NoteKind::HoldEnd => {
                    let Some((start_row, roll)) = open[lane].take() else {
                        continue;
                    };
                    holds.push(HoldSpan {
                        start_row,
                        lane,
                        end_row: *row,
                        roll,
                    });
                }
                _ => {}
            }
        }
    }
    holds.sort_unstable_by_key(|hold| (hold.start_row, hold.lane));
    holds
}

pub fn holds_in_row_range(holds: &[HoldSpan], min_row: i64, max_row: i64) -> Vec<HoldSpan> {
    holds
        .iter()
        .copied()
        .filter(|hold| hold_intersects_row_range(hold.start_row, hold.end_row, min_row, max_row))
        .collect()
}

/// Holds whose span intersects `[min_row, max_row]`, including when only the body or tail
/// is visible and the head row is off-screen.
pub fn holds_intersecting_row_range(chart: &Chart, min_row: i64, max_row: i64) -> Vec<HoldSpan> {
    holds_in_row_range(&collect_hold_spans(chart), min_row, max_row)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HoldIndexKey {
    pub chart_index: usize,
    pub note_rows: usize,
    pub first_row: i64,
    pub last_row: i64,
    pub undo: usize,
    pub redo: usize,
}

#[derive(Clone, Debug, Default)]
struct HoldIndexInner {
    key: Option<HoldIndexKey>,
    holds: Vec<HoldSpan>,
}

/// Cached hold list so visible-range queries stay O(holds) on long charts.
#[derive(Clone, Debug, Default)]
pub struct ChartHoldIndex {
    inner: RefCell<HoldIndexInner>,
}

impl ChartHoldIndex {
    pub fn invalidate(&self) {
        let mut inner = self.inner.borrow_mut();
        inner.key = None;
        inner.holds.clear();
    }

    pub fn intersecting(
        &self,
        key: HoldIndexKey,
        chart: &Chart,
        min_row: i64,
        max_row: i64,
        skip_cache: bool,
    ) -> Vec<HoldSpan> {
        let mut inner = self.inner.borrow_mut();
        if skip_cache || inner.key != Some(key) {
            inner.holds = collect_hold_spans(chart);
            inner.key = (!skip_cache).then_some(key);
        }
        holds_in_row_range(&inner.holds, min_row, max_row)
    }
}

fn minimap_y(rect: eframe::egui::Rect, sample: i64, duration: i64, reverse_scroll: bool) -> f32 {
    if duration <= 0 {
        return if reverse_scroll {
            rect.bottom()
        } else {
            rect.top()
        };
    }
    let ratio = (sample as f32 / duration as f32).clamp(0.0, 1.0);
    if reverse_scroll {
        rect.bottom() - ratio * rect.height()
    } else {
        rect.top() + ratio * rect.height()
    }
}

fn minimap_tap_color(row: i64) -> Color32 {
    match quantization_for_row(row) {
        4 => Color32::from_rgb(245, 35, 35),
        8 => Color32::from_rgb(35, 65, 245),
        12 => Color32::from_rgb(180, 55, 235),
        16 => Color32::from_rgb(255, 190, 25),
        24 => Color32::from_rgb(245, 75, 160),
        32 => Color32::from_rgb(255, 125, 25),
        48 => Color32::from_rgb(0, 220, 230),
        64 => Color32::from_rgb(45, 210, 90),
        96 => Color32::from_rgb(155, 160, 175),
        192 => Color32::from_rgb(220, 220, 220),
        _ => Color32::WHITE,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MinimapCacheKey {
    pub chart_index: usize,
    pub note_rows: usize,
    pub max_note_row: i64,
    pub marker_count: usize,
    pub first_marker_sample: i64,
    pub last_marker_sample: i64,
    pub duration: i64,
}

#[derive(Clone, Copy, Debug)]
struct MinimapTap {
    sample: i64,
    lane: u8,
    color: Color32,
}

#[derive(Clone, Copy, Debug)]
struct MinimapHold {
    start_sample: i64,
    end_sample: i64,
    lane: u8,
    roll: bool,
}

#[derive(Clone, Debug, Default)]
pub struct ChartMinimapCache {
    key: Option<MinimapCacheKey>,
    taps: Vec<MinimapTap>,
    holds: Vec<MinimapHold>,
}

pub struct ChartMinimapPaint {
    pub lanes: usize,
    pub lane_gap: f32,
    pub note_w: f32,
    pub left: f32,
}

impl ChartMinimapCache {
    pub fn invalidate(&mut self) {
        self.key = None;
        self.taps.clear();
        self.holds.clear();
    }

    #[cfg(test)]
    fn hold_count(&self) -> usize {
        self.holds.len()
    }

    pub fn ensure(&mut self, chart_index: usize, chart: &Chart, track: &SyncTrack, duration: i64) {
        let (max_note_row, note_rows) = chart
            .notes
            .iter()
            .next_back()
            .map_or((0, 0), |(row, _)| (*row, chart.notes.len()));
        let marker_count = track.markers.len();
        let first_marker_sample = track.markers.first().map_or(0, |marker| marker.sample);
        let last_marker_sample = track.markers.last().map_or(0, |marker| marker.sample);
        let key = MinimapCacheKey {
            chart_index,
            note_rows,
            max_note_row,
            marker_count,
            first_marker_sample,
            last_marker_sample,
            duration,
        };
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.taps.clear();
        self.holds.clear();
        if duration <= 0 {
            return;
        }
        let lanes = chart.lane_count().max(1);
        let mut open: Vec<Option<(i64, bool)>> = vec![None; lanes];
        for (row, notes) in &chart.notes {
            let sample = track.sample_at_position(*row as f64);
            for (lane, note) in notes.iter().enumerate() {
                if lane >= lanes {
                    break;
                }
                match note.kind {
                    NoteKind::Empty => continue,
                    NoteKind::HoldEnd => {
                        if let Some((start_sample, roll)) = open[lane].take() {
                            self.holds.push(MinimapHold {
                                start_sample,
                                end_sample: sample,
                                lane: lane as u8,
                                roll,
                            });
                        }
                        continue;
                    }
                    NoteKind::HoldStart | NoteKind::RollStart => {
                        open[lane] = Some((sample, note.kind == NoteKind::RollStart));
                    }
                    _ => {}
                }
                let color = if note.kind == NoteKind::Mine {
                    Color32::from_rgb(192, 192, 192)
                } else {
                    minimap_tap_color(*row)
                };
                self.taps.push(MinimapTap {
                    sample,
                    lane: lane as u8,
                    color,
                });
            }
        }
    }

    fn downsampled_taps(
        &self,
        rect: eframe::egui::Rect,
        duration: i64,
        lanes: usize,
        reverse_scroll: bool,
    ) -> Vec<(u8, f32, Color32)> {
        if duration <= 0 || lanes == 0 {
            return Vec::new();
        }
        let height = rect.height().ceil().max(1.0) as usize;
        let stride = height + 1;
        let mut slots: Vec<Option<(f32, Color32)>> = vec![None; lanes.saturating_mul(stride)];
        for tap in &self.taps {
            let lane = tap.lane as usize;
            if lane >= lanes {
                continue;
            }
            let y = minimap_y(rect, tap.sample, duration, reverse_scroll);
            let yi = (y - rect.top()).round().clamp(0.0, height as f32) as usize;
            slots[lane * stride + yi] = Some((rect.top() + yi as f32, tap.color));
        }
        slots
            .into_iter()
            .enumerate()
            .filter_map(|(index, slot)| {
                let (y, color) = slot?;
                Some(((index / stride) as u8, y, color))
            })
            .collect()
    }

    pub fn paint(
        &self,
        painter: &Painter,
        rect: eframe::egui::Rect,
        duration: i64,
        reverse_scroll: bool,
        layout: &ChartMinimapPaint,
        selected: &std::collections::BTreeSet<(i64, usize)>,
        track: &SyncTrack,
    ) {
        if duration <= 0 {
            return;
        }
        for hold in &self.holds {
            let y0 = minimap_y(rect, hold.start_sample, duration, reverse_scroll);
            let y1 = minimap_y(rect, hold.end_sample, duration, reverse_scroll);
            let x = layout.left + hold.lane as f32 * layout.lane_gap;
            painter.rect_filled(
                eframe::egui::Rect::from_min_max(
                    Pos2::new(x - layout.note_w * 0.5, y0.min(y1)),
                    Pos2::new(x + layout.note_w * 0.5, y0.max(y1).max(y0.min(y1) + 1.0)),
                ),
                0.0,
                if hold.roll {
                    Color32::from_rgb(96, 96, 128)
                } else {
                    Color32::from_rgb(64, 128, 0)
                },
            );
        }
        for (lane, y, color) in self.downsampled_taps(rect, duration, layout.lanes, reverse_scroll)
        {
            let x = layout.left + lane as f32 * layout.lane_gap;
            painter.rect_filled(
                eframe::egui::Rect::from_center_size(
                    Pos2::new(x, y),
                    eframe::egui::vec2(layout.note_w, 2.0),
                ),
                0.0,
                color,
            );
        }
        if !selected.is_empty() {
            for &(row, lane) in selected {
                if lane >= layout.lanes {
                    continue;
                }
                let sample = track.sample_at_position(row as f64);
                let y = minimap_y(rect, sample, duration, reverse_scroll);
                let x = layout.left + lane as f32 * layout.lane_gap;
                painter.rect_filled(
                    eframe::egui::Rect::from_center_size(
                        Pos2::new(x, y),
                        eframe::egui::vec2(layout.note_w, 2.0),
                    ),
                    0.0,
                    Color32::WHITE,
                );
            }
        }
    }
}

pub fn visible_row_bounds(
    track: &SyncTrack,
    start_sample: i64,
    end_sample: i64,
    margin_rows: i64,
) -> (i64, i64) {
    let start_position = track.position_at_sample(start_sample.min(end_sample));
    let end_position = track.position_at_sample(start_sample.max(end_sample));
    let min_row = start_position.floor() as i64 - margin_rows;
    let max_row = end_position.ceil() as i64 + margin_rows;
    (min_row, max_row)
}

pub fn chart_notes_in_row_range(
    chart: &Chart,
    min_row: i64,
    max_row: i64,
) -> impl Iterator<Item = (&i64, &Vec<crate::model::Note>)> {
    chart
        .notes
        .range((Bound::Included(min_row), Bound::Included(max_row)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chart, Note, NoteKind, ROWS_PER_BEAT};

    fn lane_notes(kinds: [NoteKind; 4]) -> Vec<Note> {
        kinds.map(|kind| Note { kind, player: 0 }).into()
    }

    #[test]
    fn matching_hold_end_does_not_skip_a_later_hold_in_the_same_lane() {
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 2,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 4,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        assert_eq!(matching_hold_end(&chart, 0, 0), Some(ROWS_PER_BEAT));
        assert_eq!(
            matching_hold_end(&chart, ROWS_PER_BEAT * 2, 0),
            Some(ROWS_PER_BEAT * 4)
        );
        assert_eq!(matching_hold_start(&chart, ROWS_PER_BEAT, 0), Some(0));
        assert_eq!(
            matching_hold_start(&chart, ROWS_PER_BEAT * 4, 0),
            Some(ROWS_PER_BEAT * 2)
        );
        chart.notes.remove(&ROWS_PER_BEAT);
        assert_eq!(matching_hold_end(&chart, 0, 0), None);
        assert_eq!(
            matching_hold_start(&chart, ROWS_PER_BEAT * 4, 0),
            Some(ROWS_PER_BEAT * 2)
        );
        let holds = holds_intersecting_row_range(&chart, 0, ROWS_PER_BEAT * 8);
        assert_eq!(holds.len(), 1);
        assert_eq!(holds[0].start_row, ROWS_PER_BEAT * 2);
        assert_eq!(holds[0].end_row, ROWS_PER_BEAT * 4);
    }

    #[test]
    fn holds_intersecting_row_range_includes_tail_when_head_is_above_view() {
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 8,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        let holds = holds_intersecting_row_range(&chart, ROWS_PER_BEAT * 4, ROWS_PER_BEAT * 8);
        assert_eq!(holds.len(), 1);
        assert_eq!(holds[0].start_row, 0);
        assert_eq!(holds[0].end_row, ROWS_PER_BEAT * 8);
        let middle_only =
            holds_intersecting_row_range(&chart, ROWS_PER_BEAT * 2, ROWS_PER_BEAT * 4);
        assert_eq!(middle_only.len(), 1);
        assert!(
            holds_intersecting_row_range(&chart, ROWS_PER_BEAT * 9, ROWS_PER_BEAT * 10).is_empty()
        );
    }

    #[test]
    fn visible_row_bounds_include_margin() {
        let track = SyncTrack::new(44_100);
        let (min_row, max_row) = visible_row_bounds(&track, 0, 44_100, ROWS_PER_BEAT);
        assert!(min_row <= 0);
        assert!(max_row >= 0);
    }

    #[test]
    fn minimap_cache_rebuilds_when_note_count_changes() {
        let mut cache = ChartMinimapCache::default();
        let track = SyncTrack::new(44_100);
        let mut chart = Chart::default();
        cache.ensure(0, &chart, &track, 100_000);
        let first_key = cache.key;
        chart.notes.insert(0, vec![crate::model::Note::default()]);
        cache.ensure(0, &chart, &track, 100_000);
        assert_ne!(cache.key, first_key);
    }

    #[test]
    fn minimap_cache_hit_skips_rebuild_for_large_charts() {
        let mut cache = ChartMinimapCache::default();
        let track = SyncTrack::new(48_000);
        let mut chart = Chart::default();
        for row in 0..4_000 {
            chart.notes.insert(
                row * 12,
                vec![crate::model::Note {
                    kind: NoteKind::Tap,
                    player: 0,
                }],
            );
        }
        cache.ensure(0, &chart, &track, 500_000);
        let tap_count = cache.taps.len();
        assert!(tap_count >= 4_000);
        let start = std::time::Instant::now();
        for _ in 0..200 {
            cache.ensure(0, &chart, &track, 500_000);
        }
        assert!(
            start.elapsed().as_millis() < 200,
            "minimap cache hits took {:?}",
            start.elapsed()
        );
        assert_eq!(cache.taps.len(), tap_count);
    }

    #[test]
    fn chart_notes_in_row_range_only_visits_in_range_rows() {
        let mut chart = Chart::default();
        for row in [0, 96, 192, 10_000] {
            chart.notes.insert(
                row,
                vec![crate::model::Note {
                    kind: NoteKind::Tap,
                    player: 0,
                }],
            );
        }
        let rows: Vec<i64> = chart_notes_in_row_range(&chart, 80, 200)
            .map(|(row, _)| *row)
            .collect();
        assert_eq!(rows, vec![96, 192]);
    }

    #[test]
    fn hold_index_reuses_spans_until_the_chart_key_changes() {
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 8,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        let index = ChartHoldIndex::default();
        let key = HoldIndexKey {
            chart_index: 0,
            note_rows: chart.notes.len(),
            first_row: 0,
            last_row: ROWS_PER_BEAT * 8,
            undo: 0,
            redo: 0,
        };
        let first = index.intersecting(key, &chart, ROWS_PER_BEAT, ROWS_PER_BEAT * 2, false);
        assert_eq!(first.len(), 1);
        chart.notes.remove(&0);
        let stale = index.intersecting(key, &chart, ROWS_PER_BEAT, ROWS_PER_BEAT * 2, false);
        assert_eq!(stale.len(), 1);
        let live = index.intersecting(key, &chart, ROWS_PER_BEAT, ROWS_PER_BEAT * 2, true);
        assert!(live.is_empty());
    }

    #[test]
    fn hold_index_follows_a_drag_that_leaves_the_chart_key_unchanged() {
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::Tap,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            48,
            lane_notes([
                NoteKind::Empty,
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            96,
            lane_notes([
                NoteKind::Empty,
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            192,
            lane_notes([
                NoteKind::Tap,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        let index = ChartHoldIndex::default();
        let key = HoldIndexKey {
            chart_index: 0,
            note_rows: chart.notes.len(),
            first_row: 0,
            last_row: 192,
            undo: 0,
            redo: 0,
        };
        let before = index.intersecting(key, &chart, 0, 192, false);
        assert_eq!(before[0].start_row, 48);
        assert_eq!(before[0].end_row, 96);
        chart.notes.remove(&48);
        chart.notes.remove(&96);
        chart.notes.insert(
            60,
            lane_notes([
                NoteKind::Empty,
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            108,
            lane_notes([
                NoteKind::Empty,
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        let same_key = HoldIndexKey {
            note_rows: chart.notes.len(),
            first_row: 0,
            last_row: 192,
            ..key
        };
        let stale = index.intersecting(same_key, &chart, 0, 192, false);
        assert_eq!(stale[0].start_row, 48);
        let during_drag = index.intersecting(same_key, &chart, 0, 192, true);
        assert_eq!(during_drag[0].start_row, 60);
        assert_eq!(during_drag[0].end_row, 108);
    }

    #[test]
    fn minimap_downsample_keeps_one_tap_per_lane_pixel() {
        let mut cache = ChartMinimapCache::default();
        let track = SyncTrack::new(48_000);
        let mut chart = Chart::default();
        for row in 0..4_000 {
            chart.notes.insert(
                row,
                vec![crate::model::Note {
                    kind: NoteKind::Tap,
                    player: 0,
                }],
            );
        }
        cache.ensure(0, &chart, &track, 48_000);
        assert_eq!(cache.taps.len(), 4_000);
        let rect = eframe::egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(20.0, 200.0));
        let painted = cache.downsampled_taps(rect, 48_000, 1, false);
        assert!(painted.len() <= 201);
        assert!(!painted.is_empty());
        let reversed = cache.downsampled_taps(rect, 48_000, 1, true);
        assert_eq!(reversed.len(), painted.len());
        let forward_y = painted.iter().map(|tap| tap.1).fold(f32::MAX, f32::min);
        let reverse_y = reversed.iter().map(|tap| tap.1).fold(f32::MIN, f32::max);
        assert!(
            reverse_y > forward_y,
            "song start sits lower on the strip when scroll is reversed"
        );
    }

    #[test]
    fn chart_draw_lane_count_includes_hold_lane_beyond_first_row_width() {
        let mut chart = Chart::default();
        chart.step_type = "dance-single".to_owned();
        chart.notes.insert(0, vec![Note::default(); 4]);
        let mut wide = vec![Note::default(); 8];
        wide[5] = Note {
            kind: NoteKind::RollStart,
            player: 0,
        };
        chart.notes.insert(48, wide);
        chart.notes.insert(96, {
            let mut tail = vec![Note::default(); 8];
            tail[5] = Note {
                kind: NoteKind::HoldEnd,
                player: 0,
            };
            tail
        });
        assert_eq!(chart_draw_lane_count(&chart, &chart.notes), 8);
    }

    #[test]
    fn layer_hold_spans_match_a_chart_holding_those_notes() {
        let mut chart = Chart::default();
        chart.step_type = "dance-single".to_owned();
        chart.notes.insert(0, vec![Note::default(); 4]);
        let mut layer = BTreeMap::new();
        let mut head = vec![Note::default(); 4];
        head[2].kind = NoteKind::HoldStart;
        layer.insert(48, head);
        let mut tail = vec![Note::default(); 4];
        tail[2].kind = NoteKind::HoldEnd;
        layer.insert(96, tail);
        let layer_chart = Chart {
            notes: layer.clone(),
            ..chart.clone()
        };
        assert_eq!(
            collect_hold_spans_in(&chart, &layer),
            collect_hold_spans(&layer_chart)
        );
        assert_eq!(collect_hold_spans_in(&chart, &layer).len(), 1);
    }

    #[test]
    fn collect_hold_spans_uses_widest_row_for_lane_capacity() {
        let mut chart = Chart::default();
        chart.step_type = "dance-single".to_owned();
        chart.notes.insert(0, vec![Note::default(); 4]);
        let mut wide = vec![Note::default(); 8];
        wide[5] = Note {
            kind: NoteKind::HoldStart,
            player: 0,
        };
        chart.notes.insert(48, wide);
        let mut tail = vec![Note::default(); 8];
        tail[5] = Note {
            kind: NoteKind::HoldEnd,
            player: 0,
        };
        chart.notes.insert(96, tail);
        let holds = collect_hold_spans(&chart);
        assert_eq!(holds.len(), 1);
        assert_eq!(holds[0].lane, 5);
    }

    #[test]
    fn collect_hold_spans_matches_full_range_intersect() {
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::RollStart,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 4,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        let all = collect_hold_spans(&chart);
        assert_eq!(all.len(), 2);
        assert!(!all[0].roll);
        assert!(all[1].roll);
        assert_eq!(
            holds_intersecting_row_range(&chart, i64::MIN / 4, i64::MAX / 4),
            all
        );
        assert_eq!(
            holds_in_row_range(&all, ROWS_PER_BEAT * 5, ROWS_PER_BEAT * 6).len(),
            0
        );
        assert_eq!(
            holds_in_row_range(&all, ROWS_PER_BEAT, ROWS_PER_BEAT).len(),
            2
        );
    }

    #[test]
    fn a_second_head_invalidates_an_unmatched_hold() {
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 3,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        let holds = collect_hold_spans(&chart);
        assert_eq!(holds.len(), 1);
        assert_eq!(holds[0].start_row, ROWS_PER_BEAT);
        assert_eq!(holds[0].end_row, ROWS_PER_BEAT * 3);
    }

    #[test]
    fn hold_index_rebuilds_when_the_key_changes() {
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        let index = ChartHoldIndex::default();
        let key = HoldIndexKey {
            chart_index: 0,
            note_rows: 2,
            first_row: 0,
            last_row: ROWS_PER_BEAT,
            undo: 0,
            redo: 0,
        };
        assert_eq!(
            index
                .intersecting(key, &chart, 0, ROWS_PER_BEAT, false)
                .len(),
            1
        );
        chart.notes.clear();
        let updated = HoldIndexKey { undo: 1, ..key };
        assert!(index
            .intersecting(updated, &chart, 0, ROWS_PER_BEAT, false)
            .is_empty());
        index.invalidate();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 2,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        assert_eq!(
            index
                .intersecting(updated, &chart, ROWS_PER_BEAT, ROWS_PER_BEAT, true)
                .len(),
            1
        );
    }

    #[test]
    fn minimap_collects_holds_in_one_pass() {
        let mut cache = ChartMinimapCache::default();
        let track = SyncTrack::new(48_000);
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            lane_notes([
                NoteKind::HoldStart,
                NoteKind::RollStart,
                NoteKind::Tap,
                NoteKind::Mine,
            ]),
        );
        chart.notes.insert(
            ROWS_PER_BEAT * 4,
            lane_notes([
                NoteKind::HoldEnd,
                NoteKind::HoldEnd,
                NoteKind::Empty,
                NoteKind::Empty,
            ]),
        );
        cache.ensure(0, &chart, &track, 48_000);
        assert_eq!(cache.hold_count(), 2);
        assert_eq!(cache.taps.len(), 4);
    }

    #[test]
    fn minimap_downsample_keeps_the_later_color_on_a_pixel() {
        let mut cache = ChartMinimapCache::default();
        let track = SyncTrack::new(48_000);
        let mut chart = Chart::default();
        chart.notes.insert(
            0,
            vec![crate::model::Note {
                kind: NoteKind::Tap,
                player: 0,
            }],
        );
        chart.notes.insert(
            1,
            vec![crate::model::Note {
                kind: NoteKind::Mine,
                player: 0,
            }],
        );
        cache.ensure(0, &chart, &track, 48_000);
        let rect = eframe::egui::Rect::from_min_max(Pos2::new(0.0, 0.0), Pos2::new(8.0, 4.0));
        let painted = cache.downsampled_taps(rect, 48_000, 1, false);
        assert_eq!(painted.len(), 1);
        assert_eq!(painted[0].2, Color32::from_rgb(192, 192, 192));
        let reversed = cache.downsampled_taps(rect, 48_000, 1, true);
        assert_eq!(reversed.len(), 1);
        assert_eq!(reversed[0].2, Color32::from_rgb(192, 192, 192));
        assert!(reversed[0].1 > painted[0].1);
    }
}
