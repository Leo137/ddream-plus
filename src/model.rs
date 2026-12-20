// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::bg_changes::BgChange;

pub const ROWS_PER_BEAT: i64 = 48;
/// Row of beat 1 before any beats are inserted ahead of it.
pub const CHART_MIN_ROW: i64 = 0;

/// Notes may be placed on `earliest_row` and later. That row is the first
/// beat, which moves earlier when sync inserts beats before the old one.
#[inline]
pub fn chart_row_allows_placement(row: i64, earliest_row: i64) -> bool {
    row >= earliest_row
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Song {
    pub title: String,
    pub subtitle: String,
    pub artist: String,
    pub title_translit: String,
    pub subtitle_translit: String,
    pub artist_translit: String,
    pub credit: String,
    pub selectable: bool,
    pub display_bpm: DisplayBpm,
    pub sample_start_seconds: f64,
    pub sample_length_seconds: f64,
    pub music: String,
    pub banner: String,
    pub background: String,
    pub cd_title: String,
    pub offset_seconds: f64,
    pub bpms: Vec<BpmSegment>,
    pub stops: Vec<StopSegment>,
    /// `#DELAYS`. Time inserted before the beat. Rows and BPM markers stay put.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delays: Vec<DelaySegment>,
    /// `#WARPS`. Beat length skipped in zero time. Notes stay on their rows.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warps: Vec<WarpSegment>,
    /// `#FAKES`. Beats that are drawn and not judged. Not mines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub fakes: Vec<FakeRegion>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub scrolls: Vec<ScrollSegment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub speeds: Vec<SpeedSegment>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub labels: Vec<LabelSegment>,
    /// Parsed `#BGCHANGES` layers for playback only (not written on save).
    #[serde(skip)]
    pub background_layers: [Vec<BgChange>; crate::bg_changes::NUM_BG_LAYERS],
    /// Song tags this editor does not edit, written back on `.ssc` save.
    #[serde(skip)]
    pub preserved_tags: Vec<RawTag>,
    /// The file that was opened was `.ssc`, so save keeps that format.
    #[serde(skip)]
    pub opened_as_ssc: bool,
    pub charts: Vec<Chart>,
    /// Chart comments stored in `#DDREAMCOMMENTS`. Not a StepMania field.
    #[serde(skip)]
    pub comments: Vec<crate::comments::ChartComment>,
    /// Requantize marks, one list per chart, parallel to `charts`.
    /// Stored in `#DDREAMREQUANT`, not derived from the chart struct.
    #[serde(skip)]
    pub requantize: Vec<Vec<crate::recolor::RequantizeEffect>>,
    #[serde(skip)]
    pub source_path: Option<PathBuf>,
}

impl Default for Song {
    fn default() -> Self {
        Self {
            title: String::new(),
            subtitle: String::new(),
            artist: String::new(),
            title_translit: String::new(),
            subtitle_translit: String::new(),
            artist_translit: String::new(),
            credit: String::new(),
            selectable: true,
            display_bpm: DisplayBpm::Actual,
            sample_start_seconds: 0.0,
            sample_length_seconds: 0.0,
            music: String::new(),
            banner: String::new(),
            background: String::new(),
            cd_title: String::new(),
            offset_seconds: 0.0,
            bpms: Vec::new(),
            stops: Vec::new(),
            delays: Vec::new(),
            warps: Vec::new(),
            fakes: Vec::new(),
            scrolls: Vec::new(),
            speeds: Vec::new(),
            labels: Vec::new(),
            background_layers: std::array::from_fn(|_| Vec::new()),
            preserved_tags: Vec::new(),
            opened_as_ssc: false,
            charts: Vec::new(),
            comments: Vec::new(),
            requantize: Vec::new(),
            source_path: None,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub enum DisplayBpm {
    #[default]
    Actual,
    Custom {
        minimum: f64,
        maximum: f64,
    },
    Random,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct BpmSegment {
    pub row: i64,
    pub bpm: f64,
}

const BPM_EPSILON: f64 = 0.000_5;

/// Default max BPM swing treated as beat-rounding jitter when saving `#BPMS`.
pub const DEFAULT_BPM_OSCILLATION_THRESHOLD: f64 = 0.05;

/// Drops consecutive `#BPMS` entries that do not change tempo.
///
/// `100` at measure 1 and `100` at measure 3 with nothing else between is redundant.
/// `100`, then `200`, then `100` are all kept because each value is a real change.
pub fn collapse_duplicate_bpms(segments: &[BpmSegment]) -> Vec<BpmSegment> {
    let mut sorted: Vec<BpmSegment> = segments
        .iter()
        .copied()
        .filter(|segment| segment.bpm > 0.0)
        .collect();
    sorted.sort_by_key(|segment| segment.row);
    let mut collapsed = Vec::new();
    for segment in sorted {
        if collapsed
            .last()
            .is_some_and(|last: &BpmSegment| last.row == segment.row)
        {
            if let Some(last) = collapsed.last_mut() {
                *last = segment;
            }
            continue;
        }
        if collapsed
            .last()
            .is_none_or(|last| (last.bpm - segment.bpm).abs() > BPM_EPSILON)
        {
            collapsed.push(segment);
        }
    }
    collapsed
}

/// Collapses runs of `#BPMS` values that only jitter within `threshold`.
///
/// Sample-accurate beat markers often alternate by a few thousandths of a BPM
/// (one audio sample). Those runs become a single duration-weighted BPM.
/// Swings larger than `threshold` are kept as real tempo changes.
pub fn smooth_bpm_oscillations(segments: &[BpmSegment], threshold: f64) -> Vec<BpmSegment> {
    let mut sorted: Vec<BpmSegment> = segments
        .iter()
        .copied()
        .filter(|segment| segment.bpm > 0.0)
        .collect();
    sorted.sort_by_key(|segment| segment.row);
    if sorted.is_empty() || threshold <= 0.0 {
        return sorted;
    }

    let mut smoothed = Vec::new();
    let mut start = 0;
    while start < sorted.len() {
        let mut min_bpm = sorted[start].bpm;
        let mut max_bpm = sorted[start].bpm;
        let mut end = start;
        while end + 1 < sorted.len() {
            let next = sorted[end + 1].bpm;
            let new_min = min_bpm.min(next);
            let new_max = max_bpm.max(next);
            if new_max - new_min > threshold {
                break;
            }
            min_bpm = new_min;
            max_bpm = new_max;
            end += 1;
        }
        let group = &sorted[start..=end];
        let next_row = sorted.get(end + 1).map(|segment| segment.row);
        smoothed.push(BpmSegment {
            row: group[0].row,
            bpm: round_bpm(weighted_group_bpm(group, next_row)),
        });
        start = end + 1;
    }
    smoothed
}

fn weighted_group_bpm(group: &[BpmSegment], next_row: Option<i64>) -> f64 {
    if group.len() == 1 {
        return group[0].bpm;
    }
    let mut weighted = 0.0;
    let mut weight = 0.0;
    for index in 0..group.len() {
        let end = if index + 1 < group.len() {
            group[index + 1].row
        } else {
            next_row.unwrap_or(group[index].row + ROWS_PER_BEAT)
        };
        let duration = (end - group[index].row).max(1) as f64;
        weighted += group[index].bpm * duration;
        weight += duration;
    }
    weighted / weight
}

impl Song {
    /// `.ssc` is required when the open file was `.ssc`, any chart has its own clock,
    /// or a delay, warp, fake, scroll, speed, or label exists.
    pub fn prefers_ssc(&self) -> bool {
        if self.opened_as_ssc || self.charts.iter().any(|chart| chart.split_timing.is_some()) {
            return true;
        }
        if Chart::has_ssc_segments(
            &self.delays,
            &self.warps,
            &self.fakes,
            &self.scrolls,
            &self.speeds,
            &self.labels,
        ) {
            return true;
        }
        self.charts.iter().any(|chart| {
            chart.split_timing.as_ref().is_some_and(|timing| {
                Chart::has_ssc_segments(
                    &timing.delays,
                    &timing.warps,
                    &timing.fakes,
                    &timing.scrolls,
                    &timing.speeds,
                    &timing.labels,
                )
            })
        })
    }

    pub fn copy_split_timing(&self) -> SplitTiming {
        SplitTiming {
            offset_seconds: self.offset_seconds,
            bpms: self.bpms.clone(),
            stops: self.stops.clone(),
            delays: self.delays.clone(),
            warps: self.warps.clone(),
            fakes: self.fakes.clone(),
            scrolls: self.scrolls.clone(),
            speeds: self.speeds.clone(),
            labels: self.labels.clone(),
        }
    }
}

fn round_bpm(bpm: f64) -> f64 {
    (bpm * 1_000_000.0).round() / 1_000_000.0
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct StopSegment {
    pub row: i64,
    pub seconds: f64,
    /// Chart rows removed when this pause came from Convert selection region to Pause.
    /// Not stored in simfiles; dragged or resized pauses keep this at zero.
    #[serde(default, skip_serializing)]
    pub collapsed_rows: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct DelaySegment {
    pub row: i64,
    pub seconds: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WarpSegment {
    pub row: i64,
    pub length_rows: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct FakeRegion {
    pub row: i64,
    pub length_rows: i64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct ScrollSegment {
    pub row: i64,
    pub ratio: f64,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct SpeedSegment {
    pub row: i64,
    pub ratio: f64,
    pub ease: f64,
    /// `false` is beats (`unit` 0). `true` is seconds (`unit` 1).
    pub unit_seconds: bool,
}

impl Default for SpeedSegment {
    fn default() -> Self {
        Self {
            row: 0,
            ratio: 1.0,
            ease: 0.0,
            unit_seconds: false,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct LabelSegment {
    pub row: i64,
    pub text: String,
}

/// Timing owned by one chart after Split Sync, or loaded from chart tags.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct SplitTiming {
    pub offset_seconds: f64,
    pub bpms: Vec<BpmSegment>,
    pub stops: Vec<StopSegment>,
    pub delays: Vec<DelaySegment>,
    pub warps: Vec<WarpSegment>,
    pub fakes: Vec<FakeRegion>,
    pub scrolls: Vec<ScrollSegment>,
    pub speeds: Vec<SpeedSegment>,
    pub labels: Vec<LabelSegment>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Chart {
    pub step_type: String,
    pub description: String,
    pub difficulty: Difficulty,
    pub meter: u16,
    pub radar_values: String,
    /// Per-layer note data for the editor. Stored in `#DDREAMNOTELAYERS`.
    #[serde(skip)]
    pub layer_stack: crate::note_layers::ChartLayerStack,
    pub notes: BTreeMap<i64, Vec<Note>>,
    pub measure_rows: Vec<usize>,
    /// osu! version or filename for an Edit chart that came from its own `.osu` file.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub edit_source: String,
    #[serde(skip)]
    pub ephemeral: bool,
    /// Set when the level has no notes and should appear as not launched.
    #[serde(skip)]
    pub unlaunched: bool,
    /// Present when this chart has its own clock. Missing fields are not filled from the song.
    #[serde(skip)]
    pub split_timing: Option<SplitTiming>,
    /// Chart tags this editor does not edit (`CREDIT`, `MUSIC`, time signatures, and the rest).
    #[serde(skip)]
    pub preserved_tags: Vec<RawTag>,
}

impl Chart {
    pub fn note_count(&self) -> usize {
        self.notes
            .values()
            .flatten()
            .filter(|note| !matches!(note.kind, NoteKind::Empty | NoteKind::HoldEnd))
            .count()
    }

    pub fn lane_count(&self) -> usize {
        self.notes
            .values()
            .next()
            .map_or_else(|| lanes_for_step_type(&self.step_type), |notes| notes.len())
    }

    pub fn is_launched(&self) -> bool {
        !self.unlaunched
    }

    pub fn should_persist(&self) -> bool {
        self.is_launched() && (!self.ephemeral || self.note_count() > 0)
    }

    pub fn mark_notes_placed(&mut self) {
        if self.meter == 0 {
            self.meter = 1;
        }
        self.ephemeral = false;
        self.unlaunched = false;
    }

    pub fn has_ssc_segments(timing_delays: &[DelaySegment], warps: &[WarpSegment], fakes: &[FakeRegion], scrolls: &[ScrollSegment], speeds: &[SpeedSegment], labels: &[LabelSegment]) -> bool {
        !timing_delays.is_empty()
            || !warps.is_empty()
            || !fakes.is_empty()
            || !scrolls.is_empty()
            || !speeds.is_empty()
            || !labels.is_empty()
    }

    /// A note row is inside a fake region on `[start, start + length)`.
    pub fn row_in_fake(fakes: &[FakeRegion], row: i64) -> bool {
        fakes.iter().any(|fake| {
            fake.length_rows > 0 && row >= fake.row && row < fake.row + fake.length_rows
        })
    }

    /// Etterna `IsWarpAtRow` before the stop/delay exception: `[start, start + length)`.
    pub fn row_in_warp(warps: &[WarpSegment], row: i64) -> bool {
        warps.iter().any(|warp| {
            warp.length_rows > 0 && row >= warp.row && row < warp.row + warp.length_rows
        })
    }

    fn row_has_pause_or_delay(stops: &[StopSegment], delays: &[DelaySegment], row: i64) -> bool {
        stops.iter().any(|stop| stop.row == row && stop.seconds > 0.0)
            || delays.iter().any(|delay| delay.row == row && delay.seconds > 0.0)
    }

    /// Notes on this row are not judged. A pause or delay on the same beat still is.
    pub fn warp_skips_judgment(
        warps: &[WarpSegment],
        stops: &[StopSegment],
        delays: &[DelaySegment],
        row: i64,
    ) -> bool {
        Self::row_in_warp(warps, row) && !Self::row_has_pause_or_delay(stops, delays, row)
    }

    /// Playback beat at `position`. Inside a warp this is the warp's end, in zero time.
    /// A pause or delay beat stays put so that freeze is still judged.
    pub fn playback_beat_position(
        position: f64,
        warps: &[WarpSegment],
        stops: &[StopSegment],
        delays: &[DelaySegment],
    ) -> f64 {
        let mut position = position;
        for _ in 0..warps.len().saturating_add(1) {
            let row = position.floor() as i64;
            if (position - row as f64).abs() < 1e-6
                && Self::row_has_pause_or_delay(stops, delays, row)
            {
                break;
            }
            let mut destination = position;
            for warp in warps {
                if warp.length_rows <= 0 {
                    continue;
                }
                let start = warp.row as f64;
                let end = (warp.row + warp.length_rows) as f64;
                if position >= start && position < end {
                    destination = destination.max(end);
                }
            }
            if destination <= position {
                break;
            }
            position = destination;
        }
        position
    }

    pub fn mark_unlaunched(&mut self) {
        self.unlaunched = true;
        self.ephemeral = true;
    }

    /// Empty levels are not launched, so a later save leaves them out of the simfile.
    pub fn retire_empty_charts(charts: &mut [Chart]) {
        for chart in charts {
            if chart.note_count() == 0 {
                chart.mark_unlaunched();
            }
        }
    }

    pub fn shift_rows_from(&mut self, from: i64, delta: i64) -> usize {
        shift_note_rows_from(&mut self.notes, from, delta)
    }

    /// Shifts chart rows and every note layer together (required after timing
    /// edits such as recolorize beat insertion). Returns how many rows landed
    /// on a row that already had notes.
    pub fn shift_all_rows_from(&mut self, from: i64, delta: i64) -> usize {
        let mut overwritten = self.shift_rows_from(from, delta);
        for layer in &mut self.layer_stack.layers {
            overwritten += shift_note_rows_from(&mut layer.notes, from, delta);
        }
        overwritten
    }
}

/// Merge overlapping half-open sample intervals `[start, end)`.
pub fn merge_sample_spans(spans: impl IntoIterator<Item = (i64, i64)>) -> Vec<(i64, i64)> {
    let mut spans: Vec<(i64, i64)> = spans
        .into_iter()
        .filter(|(start, end)| end > start)
        .collect();
    spans.sort_unstable();
    let mut merged = Vec::new();
    for (start, end) in spans {
        if let Some((_, last_end)) = merged.last_mut() {
            if start <= *last_end {
                *last_end = (*last_end).max(end);
                continue;
            }
        }
        merged.push((start, end));
    }
    merged
}

/// `spans` with every interval in `cuts` removed. Both sides are half-open.
pub fn subtract_sample_spans(spans: &[(i64, i64)], cuts: &[(i64, i64)]) -> Vec<(i64, i64)> {
    let cuts = merge_sample_spans(cuts.iter().copied());
    let mut out = Vec::new();
    for &(start, end) in spans {
        let mut cursor = start;
        for &(cut_start, cut_end) in &cuts {
            let cut_start = cut_start.max(start);
            let cut_end = cut_end.min(end);
            if cut_end <= cut_start {
                continue;
            }
            if cursor < cut_start {
                out.push((cursor, cut_start));
            }
            cursor = cursor.max(cut_end);
        }
        if cursor < end {
            out.push((cursor, end));
        }
    }
    out
}

/// View range `[view_start, view_end)` with `silent` intervals removed.
pub fn samples_outside_spans(
    view_start: i64,
    view_end: i64,
    silent: &[(i64, i64)],
) -> Vec<(i64, i64)> {
    if view_end <= view_start {
        return Vec::new();
    }
    subtract_sample_spans(&[(view_start, view_end)], silent)
}

/// Song sample drawn at a chart sample.
///
/// A warp gap is chart space with no song time. Inside a gap the song stays at
/// the instant the warp began. After the gap, the song continues from there.
pub fn song_sample_at_chart(chart: i64, gaps: &[(i64, i64)]) -> i64 {
    let mut shift = 0_i64;
    for &(start, end) in gaps {
        if chart < start {
            return chart - shift;
        }
        if chart < end {
            return start - shift;
        }
        shift += end - start;
    }
    chart - shift
}

/// Chart sample for a song sample. Entering a warp gap lands on its end.
pub fn chart_sample_at_song(audio: i64, gaps: &[(i64, i64)]) -> i64 {
    let mut shift = 0_i64;
    for &(start, end) in gaps {
        let audio_start = start - shift;
        if audio < audio_start {
            return audio + shift;
        }
        shift += end - start;
    }
    audio + shift
}

fn shift_note_rows_from(notes: &mut BTreeMap<i64, Vec<Note>>, from: i64, delta: i64) -> usize {
    if delta == 0 {
        return 0;
    }
    let mut map = std::mem::take(notes);
    let mut rows: Vec<i64> = map.keys().copied().filter(|row| *row >= from).collect();
    if delta > 0 {
        rows.sort_unstable_by(|left, right| right.cmp(left));
    } else {
        rows.sort_unstable();
    }
    let mut overwritten = 0;
    for row in rows {
        if let Some(lane_notes) = map.remove(&row) {
            if map.insert(row + delta, lane_notes).is_some() {
                overwritten += 1;
            }
        }
    }
    *notes = map;
    overwritten
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum Difficulty {
    Beginner,
    Easy,
    Medium,
    Hard,
    Challenge,
    Edit,
    #[default]
    Unknown,
}

impl Difficulty {
    pub fn parse(value: &str) -> Self {
        match value.trim().to_ascii_lowercase().as_str() {
            "beginner" => Self::Beginner,
            "easy" | "basic" | "light" => Self::Easy,
            "medium" | "another" | "trick" | "standard" => Self::Medium,
            "hard" | "maniac" | "heavy" => Self::Hard,
            "challenge" | "oni" | "smaniac" => Self::Challenge,
            "edit" => Self::Edit,
            _ => Self::Unknown,
        }
    }

    pub fn as_sm(&self) -> &'static str {
        match self {
            Self::Beginner => "Beginner",
            Self::Easy => "Easy",
            Self::Medium => "Medium",
            Self::Hard => "Hard",
            Self::Challenge => "Challenge",
            Self::Edit => "Edit",
            Self::Unknown => "Edit",
        }
    }
}

impl std::fmt::Display for Difficulty {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_sm())
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Note {
    pub kind: NoteKind,
    pub player: u8,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub enum NoteKind {
    #[default]
    Empty,
    Tap,
    HoldStart,
    HoldEnd,
    RollStart,
    Mine,
    Lift,
    Fake,
    KeySound,
}

impl NoteKind {
    pub fn from_sm(value: char) -> Self {
        match value {
            '1' => Self::Tap,
            '2' => Self::HoldStart,
            '3' => Self::HoldEnd,
            '4' => Self::RollStart,
            'M' | 'm' => Self::Mine,
            'L' | 'l' => Self::Lift,
            'F' | 'f' => Self::Fake,
            'K' | 'k' => Self::KeySound,
            _ => Self::Empty,
        }
    }

    pub fn as_sm(self) -> char {
        match self {
            Self::Empty => '0',
            Self::Tap => '1',
            Self::HoldStart => '2',
            Self::HoldEnd => '3',
            Self::RollStart => '4',
            Self::Mine => 'M',
            Self::Lift => 'L',
            Self::Fake => 'F',
            Self::KeySound => 'K',
        }
    }
}

pub const STANDARD_GAME_MODES: &[&str] = &[
    "dance-single",
    "dance-solo",
    "dance-double",
    "dance-couple",
    "pump-single",
    "pump-halfdouble",
    "pump-double",
    "pump-couple",
    "kb7-single",
    "pnm-five",
    "pnm-nine",
];

/// StepMania stores Pop'n charts as `pnm-five` and `pnm-nine`.
/// `popn-five` and `popn-nine` are style names, not the StepsType in simfiles.
pub fn canonical_step_type(step_type: &str) -> String {
    let trimmed = step_type.trim();
    match trimmed.to_ascii_lowercase().as_str() {
        "pnm-five" | "popn-five" => "pnm-five".to_owned(),
        "pnm-nine" | "popn-nine" | "pnm-single" | "popn-single" => "pnm-nine".to_owned(),
        _ => trimmed.to_owned(),
    }
}

pub fn lanes_for_step_type(step_type: &str) -> usize {
    match canonical_step_type(step_type).to_ascii_lowercase().as_str() {
        "dance-single" => 4,
        "dance-double" | "dance-couple" | "dance-routine" => 8,
        "dance-solo" => 6,
        "pump-single" => 5,
        "pump-halfdouble" => 6,
        "pump-double" | "pump-couple" | "pump-routine" => 10,
        "kb7-single" => 7,
        "pnm-five" => 5,
        "pnm-nine" => 9,
        _ => 4,
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NoteTurn {
    Left90,
    Right90,
    MirrorFull,
    MirrorLeftRight,
    MirrorUpDown,
}

pub fn turn_lane_map(step_type: &str, lanes: usize, turn: NoteTurn) -> Vec<usize> {
    let step_type = canonical_step_type(step_type).to_ascii_lowercase();
    match lanes {
        4 => dance_4_map(turn).to_vec(),
        5 if is_popn_step_type(&step_type) => generic_map(5, turn),
        5 => pump_5_map(turn).to_vec(),
        6 if step_type.contains("pump") => pump_halfdouble_map(turn).to_vec(),
        6 => dance_solo_map(turn).to_vec(),
        7 if step_type == "kb7-single" => kb7_7_map(turn).to_vec(),
        8 => tiled_map(2, &dance_4_map(turn)),
        9 if is_popn_step_type(&step_type) => generic_map(9, turn),
        10 => tiled_map(2, &pump_5_map(turn)),
        n => generic_map(n, turn),
    }
}

fn is_popn_step_type(step_type: &str) -> bool {
    matches!(
        canonical_step_type(step_type).as_str(),
        "pnm-five" | "pnm-nine"
    )
}

fn dance_4_map(turn: NoteTurn) -> [usize; 4] {
    // Left, Down, Up, Right
    match turn {
        NoteTurn::Left90 => [1, 3, 0, 2],
        NoteTurn::Right90 => [2, 0, 3, 1],
        NoteTurn::MirrorFull => [3, 2, 1, 0],
        NoteTurn::MirrorLeftRight => [3, 1, 2, 0],
        NoteTurn::MirrorUpDown => [0, 2, 1, 3],
    }
}

fn pump_5_map(turn: NoteTurn) -> [usize; 5] {
    // DownLeft, UpLeft, Center, UpRight, DownRight
    match turn {
        NoteTurn::Left90 => [4, 0, 2, 1, 3],
        NoteTurn::Right90 => [1, 3, 2, 4, 0],
        NoteTurn::MirrorFull | NoteTurn::MirrorLeftRight => [4, 3, 2, 1, 0],
        NoteTurn::MirrorUpDown => [1, 0, 2, 4, 3],
    }
}

fn dance_solo_map(turn: NoteTurn) -> [usize; 6] {
    // Left, UpLeft, Down, Up, UpRight, Right
    match turn {
        NoteTurn::Left90 => [2, 1, 5, 0, 4, 3],
        NoteTurn::Right90 => [3, 1, 0, 5, 4, 2],
        NoteTurn::MirrorFull => [5, 4, 3, 2, 1, 0],
        NoteTurn::MirrorLeftRight => [5, 4, 2, 3, 1, 0],
        NoteTurn::MirrorUpDown => [0, 1, 3, 2, 4, 5],
    }
}

fn pump_halfdouble_map(turn: NoteTurn) -> [usize; 6] {
    // DownLeft, UpLeft, Center, Center, UpRight, DownRight
    match turn {
        NoteTurn::Left90 => [5, 0, 2, 3, 1, 4],
        NoteTurn::Right90 => [1, 4, 2, 3, 5, 0],
        NoteTurn::MirrorFull | NoteTurn::MirrorLeftRight => [5, 4, 3, 2, 1, 0],
        NoteTurn::MirrorUpDown => [1, 0, 2, 3, 5, 4],
    }
}

fn kb7_7_map(turn: NoteTurn) -> [usize; 7] {
    // Keyboard columns have no meaningful 90-degree rotation. Horizontal
    // mirrors reverse the keys while vertical mirrors preserve them.
    match turn {
        NoteTurn::MirrorFull | NoteTurn::MirrorLeftRight => [6, 5, 4, 3, 2, 1, 0],
        NoteTurn::Left90 | NoteTurn::Right90 | NoteTurn::MirrorUpDown => [0, 1, 2, 3, 4, 5, 6],
    }
}

fn tiled_map(copies: usize, group: &[usize]) -> Vec<usize> {
    let width = group.len();
    (0..copies * width)
        .map(|lane| {
            let pad = lane / width;
            let local = lane % width;
            pad * width + group[local]
        })
        .collect()
}

fn generic_map(lanes: usize, turn: NoteTurn) -> Vec<usize> {
    match turn {
        NoteTurn::MirrorFull | NoteTurn::MirrorLeftRight => (0..lanes).rev().collect(),
        _ => (0..lanes).collect(),
    }
}

/// Builds a source→destination lane map from a 1-based permutation string.
/// Digit *i* is the source column for destination column *i* (e.g. `321654` on 6k).
pub fn permutation_lane_map(lanes: usize, permutation: &str) -> Result<Vec<usize>, String> {
    if lanes == 0 {
        return Err("Chart has no columns.".to_owned());
    }
    let digits: Vec<char> = permutation
        .trim()
        .chars()
        .filter(|ch| !ch.is_whitespace())
        .collect();
    if digits.len() != lanes {
        return Err(format!("Enter exactly {lanes} column digits."));
    }
    let mut seen = vec![false; lanes];
    let mut sources = Vec::with_capacity(lanes);
    for ch in digits {
        let digit = ch
            .to_digit(10)
            .ok_or_else(|| format!("Use only digits 1 through {lanes}."))?;
        let source = digit as usize;
        if source < 1 || source > lanes {
            return Err(format!("Digits must be from 1 to {lanes}."));
        }
        let index = source - 1;
        if seen[index] {
            return Err("Each column digit must appear exactly once.".to_owned());
        }
        seen[index] = true;
        sources.push(index);
    }
    let mut map = vec![0_usize; lanes];
    for (dest, src) in sources.into_iter().enumerate() {
        map[src] = dest;
    }
    Ok(map)
}

pub fn identity_permutation_digits(lanes: usize) -> String {
    (1..=lanes)
        .map(|lane| char::from_digit(lane as u32, 10).unwrap_or('?'))
        .collect()
}

pub fn random_permutation_digits(lanes: usize, seed: u64) -> String {
    if lanes == 0 {
        return String::new();
    }
    let mut values: Vec<usize> = (1..=lanes).collect();
    let mut state = seed;
    for i in (1..values.len()).rev() {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        let j = (state as usize) % (i + 1);
        values.swap(i, j);
    }
    values
        .iter()
        .map(|lane| char::from_digit(*lane as u32, 10).unwrap_or('?'))
        .collect()
}

pub fn apply_lane_map(notes: &[Note], map: &[usize], move_src: Option<&[bool]>) -> Vec<Note> {
    let lanes = notes.len();
    if lanes == 0 {
        return Vec::new();
    }
    let mut remapped = vec![Note::default(); lanes];
    let mut taken = vec![false; lanes];
    for (src, note) in notes.iter().enumerate() {
        if move_src.is_some_and(|mask| !mask.get(src).copied().unwrap_or(false)) {
            continue;
        }
        let dest = map.get(src).copied().unwrap_or(src).min(lanes - 1);
        remapped[dest] = *note;
        taken[dest] = true;
    }
    let leftover: Vec<Note> = notes
        .iter()
        .enumerate()
        .filter(|(src, _)| move_src.is_some_and(|mask| !mask.get(*src).copied().unwrap_or(false)))
        .map(|(_, note)| *note)
        .collect();
    let mut leftover = leftover.into_iter();
    for dest in 0..lanes {
        if !taken[dest] {
            remapped[dest] = leftover.next().unwrap_or_default();
        }
    }
    remapped
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_game_modes_match_ddream_cycle() {
        assert_eq!(
            STANDARD_GAME_MODES,
            [
                "dance-single",
                "dance-solo",
                "dance-double",
                "dance-couple",
                "pump-single",
                "pump-halfdouble",
                "pump-double",
                "pump-couple",
                "kb7-single",
                "pnm-five",
                "pnm-nine",
            ]
        );
        assert_eq!(lanes_for_step_type("dance-solo"), 6);
        assert_eq!(lanes_for_step_type("pump-halfdouble"), 6);
        assert_eq!(lanes_for_step_type("pump-couple"), 10);
        assert_eq!(lanes_for_step_type("kb7-single"), 7);
        assert_eq!(lanes_for_step_type("pnm-five"), 5);
        assert_eq!(lanes_for_step_type("pnm-nine"), 9);
        assert_eq!(lanes_for_step_type("popn-five"), 5);
        assert_eq!(lanes_for_step_type("popn-nine"), 9);
        assert_eq!(lanes_for_step_type("popn-single"), 9);
        assert_eq!(canonical_step_type("popn-nine"), "pnm-nine");
        assert_eq!(canonical_step_type("popn-five"), "pnm-five");
        assert_eq!(
            turn_lane_map("kb7-single", 7, NoteTurn::MirrorLeftRight),
            vec![6, 5, 4, 3, 2, 1, 0]
        );
        assert_eq!(
            turn_lane_map("pnm-five", 5, NoteTurn::MirrorLeftRight),
            vec![4, 3, 2, 1, 0]
        );
        assert_eq!(
            turn_lane_map("pnm-nine", 9, NoteTurn::MirrorLeftRight),
            vec![8, 7, 6, 5, 4, 3, 2, 1, 0]
        );
        assert_eq!(
            turn_lane_map("pnm-five", 5, NoteTurn::Left90),
            vec![0, 1, 2, 3, 4]
        );
    }

    #[test]
    fn first_note_assigns_difficulty_one() {
        let mut chart = Chart::default();
        assert_eq!(chart.meter, 0);
        chart.mark_notes_placed();
        assert_eq!(chart.meter, 1);
        assert!(chart.is_launched());

        chart.meter = 8;
        chart.mark_unlaunched();
        chart.mark_notes_placed();
        assert_eq!(chart.meter, 8);
    }

    #[test]
    fn empty_ephemeral_charts_are_not_persisted() {
        let mut chart = Chart {
            ephemeral: true,
            ..Default::default()
        };
        assert!(!chart.should_persist());
        chart.notes.insert(
            0,
            vec![Note {
                kind: NoteKind::Tap,
                player: 0,
            }],
        );
        assert!(chart.should_persist());
        chart.mark_notes_placed();
        chart.notes.clear();
        assert!(chart.should_persist());
        assert!(!chart.ephemeral);
        chart.mark_unlaunched();
        assert!(!chart.is_launched());
        assert!(!chart.should_persist());
    }

    #[test]
    fn retiring_empty_charts_marks_only_levels_with_no_notes() {
        let tap = vec![Note {
            kind: NoteKind::Tap,
            player: 0,
        }];
        let mut charts = vec![
            Chart {
                difficulty: Difficulty::Medium,
                notes: BTreeMap::from([(0, tap.clone())]),
                ..Default::default()
            },
            Chart {
                difficulty: Difficulty::Hard,
                ephemeral: false,
                ..Default::default()
            },
        ];
        Chart::retire_empty_charts(&mut charts);
        assert!(charts[0].is_launched());
        assert!(charts[0].should_persist());
        assert!(!charts[1].is_launched());
        assert!(!charts[1].should_persist());
    }

    #[test]
    fn shift_rows_from_moves_later_notes_without_clobbering() {
        let tap = vec![Note {
            kind: NoteKind::Tap,
            player: 0,
        }];
        let mut chart = Chart {
            notes: BTreeMap::from([(0, tap.clone()), (48, tap.clone()), (96, tap)]),
            ..Default::default()
        };
        chart.shift_rows_from(48, 48);
        assert!(chart.notes.contains_key(&0));
        assert!(!chart.notes.contains_key(&48));
        assert!(chart.notes.contains_key(&96));
        assert!(chart.notes.contains_key(&144));
    }

    #[test]
    fn shift_note_rows_from_reports_an_overwrite() {
        let tap = vec![Note {
            kind: NoteKind::Tap,
            player: 0,
        }];
        let mut notes = BTreeMap::from([(0, tap.clone()), (48, tap)]);
        assert_eq!(super::shift_note_rows_from(&mut notes, 48, -48), 1);
        assert!(notes.contains_key(&0));
        assert!(!notes.contains_key(&48));
    }

    #[test]
    fn dance_single_turns_follow_the_pad() {
        let left = turn_lane_map("dance-single", 4, NoteTurn::Left90);
        assert_eq!(left[0], 1);
        assert_eq!(left[1], 3);
        assert_eq!(left[2], 0);
        assert_eq!(left[3], 2);
        let right = turn_lane_map("dance-single", 4, NoteTurn::Right90);
        assert_eq!(right[0], 2);
        assert_eq!(right[1], 0);
        assert_eq!(right[2], 3);
        assert_eq!(right[3], 1);
        assert_eq!(
            turn_lane_map("dance-single", 4, NoteTurn::MirrorFull),
            vec![3, 2, 1, 0]
        );
        assert_eq!(
            turn_lane_map("dance-single", 4, NoteTurn::MirrorLeftRight),
            vec![3, 1, 2, 0]
        );
        assert_eq!(
            turn_lane_map("dance-single", 4, NoteTurn::MirrorUpDown),
            vec![0, 2, 1, 3]
        );
    }

    #[test]
    fn pump_center_stays_fixed_during_rotation() {
        let left = turn_lane_map("pump-single", 5, NoteTurn::Left90);
        assert_eq!(left[2], 2);
        assert_eq!(left[1], 0);
        assert_eq!(left[0], 4);
        assert_eq!(left[4], 3);
        assert_eq!(left[3], 1);
        let right = turn_lane_map("pump-single", 5, NoteTurn::Right90);
        assert_eq!(right[2], 2);
        assert_eq!(
            turn_lane_map("pump-single", 5, NoteTurn::MirrorUpDown),
            vec![1, 0, 2, 4, 3]
        );
    }

    #[test]
    fn permutation_lane_map_matches_dance_solo_example() {
        let map = permutation_lane_map(6, "321654").expect("valid permutation");
        let notes = [
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
            Note::default(),
            Note::default(),
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
        ];
        let permuted = apply_lane_map(&notes, &map, None);
        assert_eq!(
            permuted
                .iter()
                .map(|note| note.kind != NoteKind::Empty)
                .collect::<Vec<_>>(),
            [false, true, true, true, true, false]
        );

        let row = [
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
            Note::default(),
            Note::default(),
            Note::default(),
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
        ];
        let permuted_row = apply_lane_map(&row, &map, None);
        assert_eq!(
            permuted_row
                .iter()
                .map(|note| note.kind != NoteKind::Empty)
                .collect::<Vec<_>>(),
            [false, false, true, true, true, false]
        );
    }

    #[test]
    fn apply_lane_map_moves_left_column_to_down() {
        let notes = [
            Note {
                kind: NoteKind::Tap,
                player: 0,
            },
            Note::default(),
            Note::default(),
            Note::default(),
        ];
        let map = turn_lane_map("dance-single", 4, NoteTurn::Left90);
        let turned = apply_lane_map(&notes, &map, None);
        assert_eq!(turned[1].kind, NoteKind::Tap);
        assert_eq!(turned[0].kind, NoteKind::Empty);
    }

    #[test]
    fn double_turns_each_pad_independently() {
        let map = turn_lane_map("dance-double", 8, NoteTurn::Left90);
        assert_eq!(&map[..4], &[1, 3, 0, 2]);
        assert_eq!(&map[4..], &[5, 7, 4, 6]);
    }

    #[test]
    fn collapse_duplicate_bpms_drops_redundant_same_tempo_markers() {
        let segments = [
            BpmSegment { row: 0, bpm: 100.0 },
            BpmSegment {
                row: 384,
                bpm: 100.0,
            },
        ];
        assert_eq!(
            collapse_duplicate_bpms(&segments),
            vec![BpmSegment { row: 0, bpm: 100.0 }]
        );
    }

    #[test]
    fn collapse_duplicate_bpms_keeps_real_tempo_changes() {
        let segments = [
            BpmSegment { row: 0, bpm: 100.0 },
            BpmSegment {
                row: 96,
                bpm: 200.0,
            },
            BpmSegment {
                row: 384,
                bpm: 100.0,
            },
        ];
        assert_eq!(collapse_duplicate_bpms(&segments), segments);
    }

    #[test]
    fn smooth_bpm_oscillations_flattens_sample_jitter_around_one_tempo() {
        let mut segments = Vec::new();
        for index in 0..40 {
            segments.push(BpmSegment {
                row: index * ROWS_PER_BEAT,
                bpm: if index % 2 == 0 {
                    157.004688
                } else {
                    156.995372
                },
            });
        }
        let smoothed = smooth_bpm_oscillations(&segments, DEFAULT_BPM_OSCILLATION_THRESHOLD);
        assert_eq!(smoothed.len(), 1);
        assert_eq!(smoothed[0].row, 0);
        assert!((smoothed[0].bpm - 157.0).abs() < 0.001);
        assert_eq!(smooth_bpm_oscillations(&segments, 0.0).len(), 40);
    }

    #[test]
    fn dance_single_quarter_turns_swap_pad_directions() {
        assert_eq!(
            turn_lane_map("dance-single", 4, NoteTurn::Left90),
            vec![1, 3, 0, 2]
        );
        assert_eq!(
            turn_lane_map("dance-single", 4, NoteTurn::Right90),
            vec![2, 0, 3, 1]
        );
    }

    #[test]
    fn smooth_bpm_oscillations_keeps_larger_tempo_changes() {
        let segments = [
            BpmSegment {
                row: 0,
                bpm: 157.004688,
            },
            BpmSegment {
                row: ROWS_PER_BEAT,
                bpm: 156.995372,
            },
            BpmSegment {
                row: ROWS_PER_BEAT * 2,
                bpm: 180.0,
            },
            BpmSegment {
                row: ROWS_PER_BEAT * 3,
                bpm: 180.04,
            },
        ];
        let smoothed = smooth_bpm_oscillations(&segments, DEFAULT_BPM_OSCILLATION_THRESHOLD);
        assert_eq!(smoothed.len(), 2);
        assert!((smoothed[0].bpm - 157.0).abs() < 0.001);
        assert_eq!(smoothed[1].row, ROWS_PER_BEAT * 2);
        assert!((smoothed[1].bpm - 180.02).abs() < 0.001);
    }

    #[test]
    fn warp_skips_interior_rows_but_keeps_a_pause_on_the_same_beat() {
        let warps = vec![WarpSegment {
            row: 0,
            length_rows: ROWS_PER_BEAT * 4,
        }];
        let stops = vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 0.5,
            collapsed_rows: 0,
        }];
        let delays = vec![DelaySegment {
            row: ROWS_PER_BEAT * 2,
            seconds: 0.25,
        }];
        assert!(Chart::warp_skips_judgment(&warps, &stops, &delays, 0));
        assert!(Chart::warp_skips_judgment(
            &warps,
            &stops,
            &delays,
            ROWS_PER_BEAT * 3
        ));
        assert!(!Chart::warp_skips_judgment(
            &warps,
            &stops,
            &delays,
            ROWS_PER_BEAT
        ));
        assert!(!Chart::warp_skips_judgment(
            &warps,
            &stops,
            &delays,
            ROWS_PER_BEAT * 2
        ));
        assert!(!Chart::warp_skips_judgment(
            &warps,
            &stops,
            &delays,
            ROWS_PER_BEAT * 4
        ));
        assert_eq!(
            Chart::playback_beat_position(ROWS_PER_BEAT as f64 * 0.5, &warps, &[], &[]),
            ROWS_PER_BEAT as f64 * 4.0
        );
        assert_eq!(
            Chart::playback_beat_position(ROWS_PER_BEAT as f64, &warps, &stops, &delays),
            ROWS_PER_BEAT as f64
        );
    }

    #[test]
    fn warp_gap_skips_song_time_and_keeps_a_pause_hold() {
        let gaps = subtract_sample_spans(&[(100, 200)], &[(150, 170)]);
        assert_eq!(gaps, vec![(100, 150), (170, 200)]);
        assert_eq!(song_sample_at_chart(99, &gaps), 99);
        assert_eq!(song_sample_at_chart(100, &gaps), 100);
        assert_eq!(song_sample_at_chart(149, &gaps), 100);
        assert_eq!(song_sample_at_chart(150, &gaps), 100);
        assert_eq!(song_sample_at_chart(169, &gaps), 119);
        assert_eq!(song_sample_at_chart(200, &gaps), 120);
        assert_eq!(chart_sample_at_song(99, &gaps), 99);
        assert_eq!(chart_sample_at_song(100, &gaps), 150);
        assert_eq!(chart_sample_at_song(119, &gaps), 169);
        assert_eq!(chart_sample_at_song(120, &gaps), 200);
        assert_eq!(chart_sample_at_song(121, &gaps), 201);
        assert_eq!(
            samples_outside_spans(80, 220, &gaps),
            vec![(80, 100), (150, 170), (200, 220)]
        );
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct RawTag {
    pub name: String,
    pub value: String,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct SmDocument {
    pub song: Song,
    pub tags: Vec<RawTag>,
}
