// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::{BTreeMap, BTreeSet};
use std::sync::OnceLock;

use crate::model::{
    collapse_duplicate_bpms, BpmSegment, DelaySegment, Song, StopSegment, WarpSegment, ROWS_PER_BEAT,
};

/// Marker labels closer than this already print as the same BPM.
const AUTHORED_BPM_FIT: f64 = 0.000_5;

/// Song timing the markers were built from, kept so a later sample rebuild
/// does not rewrite values the beats still represent.
#[derive(Clone, Debug, Default)]
struct AuthoredTiming {
    offset_seconds: f64,
    bpms: Vec<BpmSegment>,
    stops: Vec<StopSegment>,
    delays: Vec<DelaySegment>,
    warps: Vec<WarpSegment>,
    first_marker: Option<(i64, i64)>,
}

impl AuthoredTiming {
    fn from_song(song: &Song) -> Self {
        Self {
            offset_seconds: song.offset_seconds,
            bpms: song.bpms.clone(),
            stops: song.stops.clone(),
            delays: song.delays.clone(),
            warps: song.warps.clone(),
            first_marker: None,
        }
    }

    fn to_song(&self) -> Song {
        Song {
            offset_seconds: self.offset_seconds,
            bpms: self.bpms.clone(),
            stops: self.stops.clone(),
            delays: self.delays.clone(),
            warps: self.warps.clone(),
            ..Song::default()
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marker {
    /// Frame index from the start of decoded audio.
    pub sample: i64,
    /// Musical position in 1/48ths of a quarter note. UI beat 1 is position 0.
    pub position_48: i64,
    pub selected: bool,
    pub locked: bool,
    /// Authored, inserted, or moved BPM change. Display keeps this row even
    /// when a short sub-beat span cannot reconstruct a different pair BPM.
    pub bpm_change: bool,
}

impl Marker {
    pub fn is_subbeat(self) -> bool {
        self.position_48.rem_euclid(ROWS_PER_BEAT) != 0
    }
}

#[derive(Clone, Debug)]
struct MarkerHistory {
    markers: Vec<Marker>,
    row_shifts: Vec<(i64, i64)>,
    stops: Vec<StopSegment>,
    /// Shared with chart history so undo prefers whichever edit happened last.
    clock: u64,
}

/// Per-marker timing derived from markers, stops, and delays.
#[derive(Clone, Debug, Default)]
struct TimingCache {
    /// `sample_at_position(marker.position_48)` for every marker: its sample plus
    /// every earlier delay and every stop that overflows its marker span.
    marker_times: Vec<i64>,
    stops_exceed_marker_span: bool,
    segments: OnceLock<Vec<BpmSegment>>,
    fingerprint: OnceLock<u64>,
    /// Wall-clock span of each positive stop, filled on first chart lookup.
    stop_spans: OnceLock<Vec<StopSpan>>,
}

#[derive(Clone, Debug)]
struct StopSpan {
    row: i64,
    start: i64,
    end: i64,
}

#[derive(Clone, Debug)]
pub struct SyncTrack {
    pub sample_rate: u32,
    /// Call `invalidate_timing` after writing to this or `sample_rate` directly.
    pub markers: Vec<Marker>,
    /// Stops copied from the song. A stop freezes its row, then delays every
    /// later row by its full length (ArrowVortex `RowToTime`).
    stops: Vec<StopSegment>,
    delays: Vec<DelaySegment>,
    undo: Vec<MarkerHistory>,
    redo: Vec<MarkerHistory>,
    /// Clock of the undo entry that matches the last save. `0` is an empty undo stack.
    saved_clock: u64,
    drag_snapshot: Option<Vec<Marker>>,
    applied_row_shifts: Vec<(i64, i64)>,
    timing: OnceLock<TimingCache>,
    history_clock: u64,
    authored: AuthoredTiming,
}

impl SyncTrack {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate,
            markers: Vec::new(),
            stops: Vec::new(),
            delays: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            saved_clock: 0,
            drag_snapshot: None,
            applied_row_shifts: Vec::new(),
            timing: OnceLock::new(),
            history_clock: 0,
            authored: AuthoredTiming::default(),
        }
    }

    pub fn history_clock(&self) -> u64 {
        self.history_clock
    }

    pub fn set_history_clock(&mut self, clock: u64) {
        self.history_clock = self.history_clock.max(clock);
    }

    pub fn last_undo_clock(&self) -> Option<u64> {
        self.undo.last().map(|entry| entry.clock)
    }

    pub fn last_redo_clock(&self) -> Option<u64> {
        self.redo.last().map(|entry| entry.clock)
    }

    /// Drop derived timing. Every `&mut self` method calls this first.
    pub fn invalidate_timing(&mut self) {
        self.timing = OnceLock::new();
    }

    fn timing(&self) -> &TimingCache {
        self.timing.get_or_init(|| {
            let mut marker_times = Vec::with_capacity(self.markers.len());
            let slack = self.timing_rounding_slack_samples().ceil() as i64;
            for marker in &self.markers {
                let time = self.sample_at_position_from(marker.position_48 as f64, &marker_times);
                // Stop lengths round to a sample, so a recomputed chain drifts a
                // few samples ahead of every later beat. A real overflow or a
                // delay is much further from the baked sample and stays.
                let time = if (time - marker.sample).abs() <= slack {
                    marker.sample
                } else {
                    time
                };
                marker_times.push(time);
            }
            TimingCache {
                marker_times,
                stops_exceed_marker_span: self.compute_stops_exceed_marker_span(),
                segments: OnceLock::new(),
                fingerprint: OnceLock::new(),
                stop_spans: OnceLock::new(),
            }
        })
    }

    pub fn stops(&self) -> &[StopSegment] {
        &self.stops
    }

    /// Hash of the sample rate, every marker's sample and row, and the stops,
    /// kept until the next timing edit. Cache keys use it so they do not walk
    /// every marker on each frame.
    pub fn timing_fingerprint(&self) -> u64 {
        *self.timing().fingerprint.get_or_init(|| {
            let mut hash = 0xcbf29ce484222325_u64;
            let mut mix = |value: u64| {
                hash = hash.wrapping_mul(0x100000001b3).wrapping_add(value);
            };
            mix(u64::from(self.sample_rate));
            mix(self.markers.len() as u64);
            for marker in &self.markers {
                mix(marker.sample as u64);
                mix(marker.position_48 as u64);
            }
            mix(self.stops.len() as u64);
            for stop in &self.stops {
                mix(stop.row as u64);
                mix(stop.seconds.to_bits());
            }
            hash
        })
    }

    /// Replace stops and shift later marker samples so baked wall-clock times
    /// still match. Beat rows and musical BPM stay put; only audio times move.
    pub fn set_stops(&mut self, stops: Vec<StopSegment>) {
        self.invalidate_timing();
        let stops = Self::sorted_stops(stops);
        self.apply_stop_sample_delta(&self.stops.clone(), &stops);
        self.stops = stops;
    }

    /// Replace the stop list without moving marker samples. Use this when
    /// markers were already rewritten (convert/expand, undo restore).
    pub fn replace_stops(&mut self, stops: Vec<StopSegment>) {
        self.invalidate_timing();
        self.stops = Self::sorted_stops(stops);
    }

    /// Delays insert time before their beat. Marker samples stay musical.
    pub fn set_delays(&mut self, mut delays: Vec<DelaySegment>) {
        self.invalidate_timing();
        delays.retain(|delay| delay.seconds > 0.0);
        delays.sort_by_key(|delay| delay.row);
        self.delays = delays;
    }

    fn sorted_stops(mut stops: Vec<StopSegment>) -> Vec<StopSegment> {
        stops.sort_by_key(|stop| stop.row);
        stops
    }

    fn hold_seconds_before(stops: &[StopSegment], row: i64) -> f64 {
        stops
            .iter()
            .filter(|stop| stop.seconds > 0.0 && stop.row < row)
            .map(|stop| stop.seconds)
            .sum()
    }

    fn apply_stop_sample_delta(&mut self, old_stops: &[StopSegment], new_stops: &[StopSegment]) {
        self.invalidate_timing();
        if self.markers.is_empty() || self.sample_rate == 0 || old_stops == new_stops {
            return;
        }
        let rate = f64::from(self.sample_rate);
        for marker in &mut self.markers {
            let delta = (Self::hold_seconds_before(new_stops, marker.position_48)
                - Self::hold_seconds_before(old_stops, marker.position_48))
                * rate;
            marker.sample += delta.round() as i64;
        }
        for index in 1..self.markers.len() {
            if self.markers[index].sample <= self.markers[index - 1].sample {
                self.markers[index].sample = self.markers[index - 1].sample + 1;
            }
        }
    }

    /// Row at `sample` as if stop `index` added no time. Dragging a pause uses
    /// this so the frozen region does not pin the pointer to its own row.
    pub fn position_at_sample_ignoring_stop(&mut self, index: usize, sample: i64) -> f64 {
        self.invalidate_timing();
        self.with_stop_silenced(index, |track| track.position_at_sample(sample))
    }

    /// Audio sample of `position` as if stop `index` added no time.
    pub fn sample_at_position_ignoring_stop(&mut self, index: usize, position: f64) -> i64 {
        self.invalidate_timing();
        self.with_stop_silenced(index, |track| track.sample_at_position(position))
    }

    /// Remember `before` when the stop list actually changed. Marker edits keep
    /// their own snapshots; this is the pause-edit entry on that same stack.
    pub fn commit_stops_history(&mut self, before: Vec<StopSegment>) -> bool {
        self.invalidate_timing();
        if before == self.stops {
            return false;
        }
        let mut before_markers = self.markers.clone();
        let rate = f64::from(self.sample_rate.max(1));
        for marker in &mut before_markers {
            let delta = (Self::hold_seconds_before(&before, marker.position_48)
                - Self::hold_seconds_before(&self.stops, marker.position_48))
                * rate;
            marker.sample += delta.round() as i64;
        }
        self.history_clock = self.history_clock.saturating_add(1);
        self.undo.push(MarkerHistory {
            clock: self.history_clock,
            markers: before_markers,
            row_shifts: Vec::new(),
            stops: before,
        });
        if self.undo.len() > 256 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.applied_row_shifts.clear();
        true
    }

    fn with_stop_silenced<T>(&mut self, index: usize, body: impl FnOnce(&mut Self) -> T) -> T {
        let saved = self.stops.get(index).map(|stop| stop.seconds);
        if let Some(stop) = self.stops.get_mut(index) {
            stop.seconds = 0.0;
        }
        self.invalidate_timing();
        let value = body(self);
        if let (Some(stop), Some(saved)) = (self.stops.get_mut(index), saved) {
            stop.seconds = saved;
        }
        self.invalidate_timing();
        value
    }

    pub fn shift_stops_from(&mut self, from: i64, delta: i64) {
        self.invalidate_timing();
        if delta == 0 {
            return;
        }
        for stop in &mut self.stops {
            if stop.row >= from {
                stop.row += delta;
            }
        }
        self.stops.sort_by_key(|stop| stop.row);
    }

    pub fn from_song(song: &Song, sample_rate: u32, duration_samples: i64) -> Self {
        let mut track = Self::new(sample_rate);
        if song.bpms.is_empty() || sample_rate == 0 {
            track.remember_authored_timing(song);
            return track;
        }
        let first_time = -song.offset_seconds;
        let segments = sorted_bpm_segments(song);
        let mut stops = song.stops.clone();
        stops.sort_by_key(|stop| stop.row);
        let sample_rate_f = f64::from(sample_rate);
        let duration_limit = duration_samples as f64 + sample_rate_f;
        // Warped beats take chart time but no song time, so a warped chart runs
        // past the audio in chart time. Without markers there, every later BPM
        // change would be extrapolated away.
        let warp_sets = WarpTimeSets::new(song, &segments, &stops, first_time);
        let mut positions: Vec<i64> = song.bpms.iter().map(|segment| segment.row).collect();
        let mut beat = 0_i64;
        let mut cursor = 0_i64;
        let mut time = first_time;
        let mut bpm = segments[0].bpm;
        let mut next_seg = 1_usize;
        let mut next_stop = 0_usize;
        let mut stop_time = 0.0;
        loop {
            let position = beat * ROWS_PER_BEAT;
            while next_seg < segments.len() && segments[next_seg].row < position {
                let segment = &segments[next_seg];
                time += (segment.row - cursor) as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm;
                cursor = segment.row;
                bpm = segment.bpm;
                next_seg += 1;
            }
            while next_stop < stops.len() && stops[next_stop].row < position {
                stop_time += stops[next_stop].seconds;
                next_stop += 1;
            }
            let beat_time =
                time + (position - cursor) as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm + stop_time;
            let song_time = beat_time - warp_sets.skipped_seconds(position);
            if song_time * sample_rate_f > duration_limit {
                break;
            }
            if beat_time >= 0.0 {
                positions.push(position);
            }
            beat += 1;
            if beat > 1_000_000 {
                break;
            }
        }
        positions.sort_unstable();
        positions.dedup();
        track.stops = stops;
        track.set_delays(song.delays.clone());
        let bpm_rows: BTreeSet<i64> = song.bpms.iter().map(|segment| segment.row).collect();
        track.markers = positions
            .into_iter()
            .filter_map(|position_48| {
                let time = time_at_row(&segments, &track.stops, position_48, first_time);
                let sample = (time * sample_rate_f).round() as i64;
                let song_sample =
                    ((time - warp_sets.skipped_seconds(position_48)) * sample_rate_f).round() as i64;
                (sample >= 0 && song_sample <= duration_samples).then_some(Marker {
                    sample,
                    position_48,
                    selected: false,
                    locked: false,
                    bpm_change: bpm_rows.contains(&position_48),
                })
            })
            .collect();
        if let Some(first) = track.markers.first_mut() {
            first.bpm_change = true;
        }
        // A huge BPM puts several beats on one sample. Validation would drop all
        // but the first, and the beats after it would be stretched across the
        // next real beat. One sample apart keeps every beat in place.
        for index in 1..track.markers.len() {
            let floor = track.markers[index - 1].sample + 1;
            if track.markers[index].sample < floor {
                track.markers[index].sample = floor;
            }
        }
        track.sort_and_validate();
        track.remember_authored_timing(song);
        track
    }

    /// Keep the song timing these markers were built from.
    fn remember_authored_timing(&mut self, song: &Song) {
        self.authored = AuthoredTiming::from_song(song);
        self.authored.first_marker = self
            .markers
            .first()
            .map(|marker| (marker.position_48, marker.sample));
    }

    /// Appends the beats `fresh` has past this track's last marker.
    ///
    /// A warp adds chart time but no song time, so a track built before the
    /// warp stops short of the audio end in chart time. Past the last marker
    /// the tempo is extrapolated, which rewrites later BPM changes on save.
    /// Existing markers are left alone; `fresh` only supplies the missing tail,
    /// shifted to join this track's last marker.
    pub fn extend_from(&mut self, fresh: &SyncTrack) {
        let Some(last) = self.markers.last().copied() else {
            return;
        };
        let delta = last.sample - fresh.sample_at_position(last.position_48 as f64);
        let tail: Vec<Marker> = fresh
            .markers
            .iter()
            .filter(|marker| marker.position_48 > last.position_48)
            .map(|marker| Marker {
                sample: marker.sample + delta,
                ..*marker
            })
            .collect();
        if tail.is_empty() {
            return;
        }
        self.invalidate_timing();
        self.markers.extend(tail);
        self.sort_and_validate();
    }

    pub fn gap_seconds(&self) -> f64 {
        self.markers.first().map_or(0.0, |marker| {
            marker.sample as f64 / self.sample_rate.max(1) as f64
        })
    }

    /// Earliest whole beat, if sync has placed one.
    /// A pause that collapses rows shifts every later marker by that many rows,
    /// so beats after a half-beat pause no longer land on a multiple of
    /// `ROWS_PER_BEAT`. Judge them by their row before the collapse.
    fn is_whole_beat(&self, marker: &Marker) -> bool {
        let collapsed: i64 = self
            .stops
            .iter()
            .take_while(|stop| stop.row < marker.position_48)
            .map(|stop| stop.collapsed_rows)
            .sum();
        (marker.position_48 + collapsed).rem_euclid(ROWS_PER_BEAT) == 0
    }

    fn first_whole_beat(&self) -> Option<&Marker> {
        self.markers.iter().find(|marker| self.is_whole_beat(marker))
    }

    /// Sample of the earliest whole beat, if sync has placed one.
    pub fn first_beat_sample(&self) -> Option<i64> {
        self.first_whole_beat().map(|marker| marker.sample)
    }

    /// Row of the earliest whole beat. Chart beat 1 and measure 0 start here.
    pub fn first_beat_position(&self) -> Option<i64> {
        self.first_whole_beat().map(|marker| marker.position_48)
    }

    /// Latest whole beat, if sync has placed one.
    fn last_whole_beat(&self) -> Option<&Marker> {
        self.markers
            .iter()
            .rev()
            .find(|marker| self.is_whole_beat(marker))
    }

    /// Sample of the latest whole beat, if sync has placed one.
    pub fn last_beat_sample(&self) -> Option<i64> {
        self.last_whole_beat().map(|marker| marker.sample)
    }

    /// Row of the latest whole beat. Level editing does not continue past it.
    pub fn last_beat_position(&self) -> Option<i64> {
        self.last_whole_beat().map(|marker| marker.position_48)
    }

    fn marker_segment_at_sample(&self, sample: i64) -> Option<(&Marker, &Marker)> {
        let len = self.markers.len();
        if len < 2 {
            return None;
        }
        let index = self
            .markers
            .partition_point(|marker| marker.sample < sample)
            .clamp(1, len - 1);
        Some((&self.markers[index - 1], &self.markers[index]))
    }

    fn marker_segment_at_position(&self, position_48: f64) -> Option<(&Marker, &Marker)> {
        let len = self.markers.len();
        if len < 2 {
            return None;
        }
        let index = self
            .markers
            .partition_point(|marker| (marker.position_48 as f64) < position_48)
            .clamp(1, len - 1);
        Some((&self.markers[index - 1], &self.markers[index]))
    }

    pub fn bpm_at_sample(&self, sample: i64) -> f64 {
        self.marker_segment_at_sample(sample)
            .map_or(0.0, |(first, second)| self.bpm_between(first, second))
    }

    /// Stored tempo between beat markers from their samples (pause holds are inserted
    /// separately in `sample_at_position` and do not rewrite marker timing).
    pub fn bpm_between_markers(&self, first: &Marker, second: &Marker) -> f64 {
        let sample_delta = second.sample - first.sample;
        if sample_delta <= 0 || self.sample_rate == 0 {
            return 0.0;
        }
        let seconds = sample_delta as f64 / self.sample_rate as f64;
        if seconds <= 1.0e-9 {
            return 0.0;
        }
        60.0 * ((second.position_48 - first.position_48) as f64 / ROWS_PER_BEAT as f64) / seconds
    }

    /// Chart drawing sample: `sample_at_position` with rows strictly inside a pause
    /// gap drawn at the gap end instead.
    pub fn chart_sample_at_row(&self, position_48: i64) -> i64 {
        let sample = self.sample_at_position(position_48 as f64);
        let mut adjusted = sample;
        // Stop wall times do not depend on the row being queried. Rebuilding
        // them for every note makes a chart with a stop on nearly every beat
        // walk the whole stop list per arrow.
        for span in self.stop_spans() {
            if span.row > position_48 || span.start >= sample {
                continue;
            }
            if sample < span.end {
                adjusted = adjusted.max(span.end);
            }
        }
        adjusted
    }

    fn stop_spans(&self) -> &[StopSpan] {
        self.timing().stop_spans.get_or_init(|| {
            let rate = f64::from(self.sample_rate.max(1));
            self.stops
                .iter()
                .filter(|stop| stop.seconds > 0.0)
                .map(|stop| {
                    let start = self.sample_at_position(stop.row as f64);
                    StopSpan {
                        row: stop.row,
                        start,
                        end: start + (stop.seconds * rate).round() as i64,
                    }
                })
                .collect()
        })
    }

    pub fn position_at_sample(&self, sample: i64) -> f64 {
        // Delays are inserted on top of the beat grid, so a sample after a delay
        // is not inside the marker span that raw sample lookup would pick.
        if !self.delays.is_empty() {
            return self.position_at_sample_across_delays(sample);
        }
        if self.stops_exceed_marker_span() {
            return self.position_at_sample_from_inserted_stops(sample);
        }
        let Some((first, second)) = self.marker_segment_at_sample(sample) else {
            return 0.0;
        };
        let sample_delta = second.sample - first.sample;
        if sample_delta <= 0 {
            return first.position_48 as f64;
        }
        let row_delta = second.position_48 - first.position_48;
        if row_delta <= 0 || (self.stops.is_empty() && self.delays.is_empty()) {
            let ratio = (sample - first.sample) as f64 / sample_delta as f64;
            return first.position_48 as f64 + ratio * row_delta as f64;
        }
        let past_end = self.markers.last().is_some_and(|marker| {
            marker.position_48 == second.position_48 && sample > second.sample
        });
        self.position_in_segment(first, second, sample, past_end)
    }

    pub fn sample_at_position(&self, position_48: f64) -> i64 {
        if self.stops.is_empty() && self.delays.is_empty() {
            let Some((first, second)) = self.marker_segment_at_position(position_48) else {
                return 0;
            };
            let position_delta = second.position_48 - first.position_48;
            if position_delta <= 0 {
                return first.sample;
            }
            let ratio = (position_48 - first.position_48 as f64) / position_delta as f64;
            return first.sample + (ratio * (second.sample - first.sample) as f64).round() as i64;
        }
        self.sample_at_position_from(position_48, &self.timing().marker_times)
    }

    /// `sample_at_position` with stops or delays, starting each interval at
    /// `marker_times[index]`. While the cache builds, it holds every earlier marker.
    fn sample_at_position_from(&self, position_48: f64, marker_times: &[i64]) -> i64 {
        let len = self.markers.len();
        if len < 2 {
            return 0;
        }
        let index = self
            .markers
            .partition_point(|marker| (marker.position_48 as f64) < position_48)
            .clamp(1, len - 1);
        let (first, second) = (&self.markers[index - 1], &self.markers[index]);
        if second.position_48 - first.position_48 <= 0 {
            return first.sample;
        }
        let past_end = self.markers[len - 1].position_48 == second.position_48
            && position_48 > second.position_48 as f64;
        let start = marker_times.get(index - 1).copied().unwrap_or(first.sample);
        self.sample_in_segment(first, second, position_48, past_end, start)
    }

    /// Stops whose row is in `[start_row, end_row)`.
    fn stops_in_interval(&self, start_row: i64, end_row: i64) -> &[StopSegment] {
        if self.stops.is_empty() || start_row >= end_row {
            return &[];
        }
        let start = self.stops.partition_point(|stop| stop.row < start_row);
        let end = self.stops.partition_point(|stop| stop.row < end_row);
        &self.stops[start..end]
    }

    /// Sample span of a marker interval once stop holds are removed.
    fn musical_sample_span(&self, first: &Marker, second: &Marker) -> f64 {
        let stop_seconds: f64 = self
            .stops_in_interval(first.position_48, second.position_48)
            .iter()
            .map(|stop| stop.seconds)
            .sum();
        let span = (second.sample - first.sample) as f64
            - stop_seconds * f64::from(self.sample_rate.max(1));
        span.max(0.0)
    }

    fn stops_exceed_marker_span(&self) -> bool {
        !self.stops.is_empty() && self.timing().stops_exceed_marker_span
    }

    fn compute_stops_exceed_marker_span(&self) -> bool {
        if self.stops.is_empty() || self.markers.len() < 2 || self.sample_rate == 0 {
            return false;
        }
        let rate = f64::from(self.sample_rate);
        self.markers.windows(2).any(|pair| {
            let wall = (pair[1].sample - pair[0].sample) as f64;
            let held: f64 = self
                .stops_in_interval(pair[0].position_48, pair[1].position_48)
                .iter()
                .map(|stop| stop.seconds * rate)
                .sum();
            held > wall + self.timing_rounding_slack_samples()
        })
    }

    /// Samples a stop may differ from its marker gap before it counts as
    /// overflow. One rounded stop is a sample or two; a chain of them at a
    /// huge BPM is still well under this. A stop the markers do not contain
    /// is longer.
    fn timing_rounding_slack_samples(&self) -> f64 {
        (f64::from(self.sample_rate.max(1)) * 0.002).max(2.0)
    }

    /// Row at `sample` when delays insert time that the beat markers do not contain.
    fn position_at_sample_across_delays(&self, sample: i64) -> f64 {
        let Some(first_marker) = self.markers.first() else {
            return 0.0;
        };
        let sample_f = sample as f64;
        let rate = f64::from(self.sample_rate.max(1));
        let mut time = first_marker.sample as f64;
        let mut cursor = first_marker.position_48 as f64;
        if sample_f <= time {
            return cursor;
        }
        for pair in self.markers.windows(2) {
            let first = &pair[0];
            let second = &pair[1];
            let row_span = (second.position_48 - first.position_48) as f64;
            if row_span <= 0.0 {
                continue;
            }
            let musical = self.musical_sample_span(first, second);
            for stop in self.stops_in_interval(first.position_48, second.position_48) {
                if let Some(position) = self.position_through_delays(
                    &mut time,
                    &mut cursor,
                    stop.row as f64,
                    sample_f,
                    row_span,
                    musical,
                    rate,
                ) {
                    return position;
                }
                let stop_row = stop.row as f64;
                if stop_row > cursor {
                    let musical_end = time + (stop_row - cursor) / row_span * musical;
                    if sample_f <= musical_end {
                        if musical_end <= time {
                            return cursor;
                        }
                        let ratio = (sample_f - time) / (musical_end - time);
                        return cursor + ratio * (stop_row - cursor);
                    }
                    time = musical_end;
                    cursor = stop_row;
                }
                let stop_end = time + stop.seconds * rate;
                if sample_f < stop_end {
                    return stop_row;
                }
                time = stop_end;
                cursor = cursor.max(stop_row);
            }
            let end_row = second.position_48 as f64;
            if let Some(position) = self.position_through_delays(
                &mut time,
                &mut cursor,
                end_row,
                sample_f,
                row_span,
                musical,
                rate,
            ) {
                return position;
            }
            let arrive = time + (end_row - cursor).max(0.0) / row_span * musical;
            if sample_f <= arrive {
                if arrive <= time {
                    return end_row;
                }
                let ratio = (sample_f - time) / (arrive - time);
                return cursor + ratio * (end_row - cursor).max(0.0);
            }
            time = arrive;
            cursor = end_row;
        }
        if let Some(pair) = self.markers.windows(2).last() {
            let row_span = (pair[1].position_48 - pair[0].position_48) as f64;
            let musical = self.musical_sample_span(&pair[0], &pair[1]).max(f64::EPSILON);
            if row_span > 0.0 {
                if let Some(position) = self.position_through_delays(
                    &mut time,
                    &mut cursor,
                    f64::MAX,
                    sample_f,
                    row_span,
                    musical,
                    rate,
                ) {
                    return position;
                }
                return cursor + (sample_f - time) * row_span / musical;
            }
        }
        cursor
    }

    /// Inverse of `sample_at_position` when a stop is longer than its marker span.
    fn position_at_sample_from_inserted_stops(&self, sample: i64) -> f64 {
        let Some(first_marker) = self.markers.first() else {
            return 0.0;
        };
        let sample_f = sample as f64;
        let rate = f64::from(self.sample_rate.max(1));
        let mut time = first_marker.sample as f64;
        let mut cursor = first_marker.position_48 as f64;
        if sample_f <= time {
            return cursor;
        }
        for pair in self.markers.windows(2) {
            let first = &pair[0];
            let second = &pair[1];
            let row_span = (second.position_48 - first.position_48) as f64;
            if row_span <= 0.0 {
                continue;
            }
            let musical = self.musical_sample_span(first, second);
            for stop in self.stops_in_interval(first.position_48, second.position_48) {
                if let Some(position) = self.position_through_delays(
                    &mut time,
                    &mut cursor,
                    stop.row as f64,
                    sample_f,
                    row_span,
                    musical,
                    rate,
                ) {
                    return position;
                }
                let stop_row = stop.row as f64;
                if stop_row > cursor {
                    let musical_end = time + (stop_row - cursor) / row_span * musical;
                    if sample_f <= musical_end {
                        if musical_end <= time {
                            return cursor;
                        }
                        let ratio = (sample_f - time) / (musical_end - time);
                        return cursor + ratio * (stop_row - cursor);
                    }
                    time = musical_end;
                    cursor = stop_row;
                }
                let stop_end = time + stop.seconds * rate;
                if sample_f < stop_end {
                    return stop_row;
                }
                time = stop_end;
                cursor = cursor.max(stop_row);
            }
            let end_row = second.position_48 as f64;
            if let Some(position) = self.position_through_delays(
                &mut time,
                &mut cursor,
                end_row,
                sample_f,
                row_span,
                musical,
                rate,
            ) {
                return position;
            }
            let arrive = time + (end_row - cursor).max(0.0) / row_span * musical;
            if arrive > time && sample_f <= arrive {
                let ratio = (sample_f - time) / (arrive - time);
                return cursor + ratio * (end_row - cursor).max(0.0);
            }
            time = arrive.max(time);
            cursor = end_row;
        }
        if let Some(pair) = self.markers.windows(2).last() {
            let row_span = (pair[1].position_48 - pair[0].position_48) as f64;
            let musical = self.musical_sample_span(&pair[0], &pair[1]).max(1.0);
            if row_span > 0.0 {
                return cursor + (sample_f - time) * row_span / musical;
            }
        }
        cursor
    }

    /// Row at `sample` inside one marker interval, holding still through stops.
    /// `past_end` applies stops on the last marker when the sample is beyond it.
    fn position_in_segment(
        &self,
        first: &Marker,
        second: &Marker,
        sample: i64,
        past_end: bool,
    ) -> f64 {
        let row_span = (second.position_48 - first.position_48) as f64;
        let musical = self.musical_sample_span(first, second);
        if row_span <= 0.0 {
            return first.position_48 as f64;
        }
        if musical <= f64::EPSILON
            && self
                .stops_in_interval(first.position_48, second.position_48)
                .is_empty()
            && self.delays.is_empty()
        {
            return first.position_48 as f64;
        }
        let rate = f64::from(self.sample_rate.max(1));
        let sample_f = sample as f64;
        let mut time = first.sample as f64;
        let mut cursor = first.position_48 as f64;
        if sample_f < time {
            return cursor + (sample_f - time) * row_span / musical;
        }
        for stop in self.stops_in_interval(first.position_48, second.position_48) {
            if let Some(position) = self.position_through_delays(
                &mut time,
                &mut cursor,
                stop.row as f64,
                sample_f,
                row_span,
                musical,
                rate,
            ) {
                return position;
            }
            let stop_row = stop.row as f64;
            if stop_row > cursor {
                let musical_end = time + (stop_row - cursor) / row_span * musical;
                if sample_f <= musical_end {
                    let ratio = (sample_f - time) / (musical_end - time).max(f64::EPSILON);
                    return cursor + ratio * (stop_row - cursor);
                }
                time = musical_end;
                cursor = stop_row;
            }
            let stop_end = time + stop.seconds * rate;
            if sample_f < stop_end {
                return stop_row;
            }
            time = stop_end;
            cursor = cursor.max(stop_row);
        }
        let end_row = second.position_48 as f64;
        if let Some(position) = self.position_through_delays(
            &mut time,
            &mut cursor,
            end_row,
            sample_f,
            row_span,
            musical,
            rate,
        ) {
            return position;
        }
        let arrive = time + (end_row - cursor).max(0.0) / row_span * musical;
        if (arrive > time && sample_f <= arrive) || (!past_end && sample_f <= arrive) {
            if arrive <= time {
                return end_row;
            }
            let ratio = (sample_f - time) / (arrive - time);
            return cursor + ratio * (end_row - cursor).max(0.0);
        }
        time = arrive;
        cursor = end_row;
        for stop in self.stops_in_interval(second.position_48, i64::MAX) {
            if let Some(position) = self.position_through_delays(
                &mut time,
                &mut cursor,
                stop.row as f64,
                sample_f,
                row_span,
                musical,
                rate,
            ) {
                return position;
            }
            let stop_row = stop.row as f64;
            if stop_row > cursor {
                let musical_end = time + (stop_row - cursor) / row_span * musical;
                if sample_f <= musical_end {
                    let ratio = (sample_f - time) / (musical_end - time).max(f64::EPSILON);
                    return cursor + ratio * (stop_row - cursor);
                }
                time = musical_end;
                cursor = stop_row;
            }
            let stop_end = time + stop.seconds * rate;
            if sample_f < stop_end {
                return stop_row;
            }
            time = stop_end;
            cursor = cursor.max(stop_row);
        }
        cursor + (sample_f - time) * row_span / musical
    }

    /// Inverse of `add_delays_before` up to `until`.
    ///
    /// A delay is time inserted before its beat, so samples inside that gap stay
    /// on the delay's row and the beat itself is the sample at the end of the gap.
    /// Returns the row when `sample` is reached. Otherwise `time` and `cursor`
    /// move past every delay that ends at or before `sample`.
    fn position_through_delays(
        &self,
        time: &mut f64,
        cursor: &mut f64,
        until: f64,
        sample: f64,
        row_span: f64,
        musical: f64,
        rate: f64,
    ) -> Option<f64> {
        if row_span <= 0.0 {
            return None;
        }
        for delay in &self.delays {
            if delay.seconds <= 0.0 {
                continue;
            }
            let row = delay.row as f64;
            if row <= *cursor || row > until {
                continue;
            }
            let arrive = *time + (row - *cursor) / row_span * musical;
            if sample <= arrive {
                if arrive <= *time {
                    return Some(*cursor);
                }
                let ratio = (sample - *time) / (arrive - *time);
                return Some(*cursor + ratio * (row - *cursor));
            }
            let delay_end = arrive + delay.seconds * rate;
            if sample < delay_end {
                return Some(row);
            }
            *time = delay_end;
            *cursor = row;
        }
        None
    }

    /// Insert every delay whose beat is still ahead of `cursor` and at or before `until`.
    /// A delay is time before that beat, so the beat's sample is the end of the gap.
    fn add_delays_before(
        &self,
        time: &mut f64,
        cursor: &mut f64,
        until: f64,
        row_span: f64,
        musical: f64,
        rate: f64,
    ) {
        if row_span <= 0.0 {
            return;
        }
        for delay in &self.delays {
            if delay.seconds <= 0.0 {
                continue;
            }
            let row = delay.row as f64;
            if row <= *cursor || row > until {
                continue;
            }
            *time += (row - *cursor) / row_span * musical;
            *time += delay.seconds * rate;
            *cursor = row;
        }
    }

    /// Audio sample of a row. Rows after a stop land after the whole hold,
    /// not part-way through it.
    fn sample_in_segment(
        &self,
        first: &Marker,
        second: &Marker,
        position: f64,
        past_end: bool,
        first_time: i64,
    ) -> i64 {
        let row_span = (second.position_48 - first.position_48) as f64;
        if row_span <= 0.0 {
            return first.sample;
        }
        let musical = self.musical_sample_span(first, second);
        let rate = f64::from(self.sample_rate.max(1));
        let mut time = first.sample as f64;
        let mut cursor = first.position_48 as f64;
        if position > first.position_48 as f64 {
            time = first_time as f64;
        }
        for stop in self.stops_in_interval(first.position_48, second.position_48) {
            if stop.row as f64 >= position {
                break;
            }
            self.add_delays_before(
                &mut time,
                &mut cursor,
                stop.row as f64,
                row_span,
                musical,
                rate,
            );
            if stop.row as f64 > cursor {
                time += (stop.row as f64 - cursor) / row_span * musical;
                cursor = stop.row as f64;
            }
            time += stop.seconds * rate;
            cursor = cursor.max(stop.row as f64);
        }
        if past_end {
            for stop in self.stops_in_interval(second.position_48, i64::MAX) {
                if stop.row as f64 >= position {
                    break;
                }
                self.add_delays_before(
                    &mut time,
                    &mut cursor,
                    stop.row as f64,
                    row_span,
                    musical,
                    rate,
                );
                if stop.row as f64 > cursor {
                    time += (stop.row as f64 - cursor) / row_span * musical;
                    cursor = stop.row as f64;
                }
                time += stop.seconds * rate;
                cursor = cursor.max(stop.row as f64);
            }
        }
        self.add_delays_before(&mut time, &mut cursor, position, row_span, musical, rate);
        time += (position - cursor) / row_span * musical;
        time.round() as i64
    }

    pub fn marker_indices_in_sample_range(&self, start: i64, end: i64) -> (usize, usize) {
        let len = self.markers.len();
        if len == 0 {
            return (0, 0);
        }
        let (start, end) = (start.min(end), start.max(end));
        let first = self.markers.partition_point(|marker| marker.sample < start);
        let last = self.markers.partition_point(|marker| marker.sample <= end);
        (first.min(len), last.min(len))
    }

    pub fn bpm_between(&self, first: &Marker, second: &Marker) -> f64 {
        let sample_delta = second.sample - first.sample;
        if sample_delta <= 0 || self.sample_rate == 0 {
            return 0.0;
        }
        let stop_seconds: f64 = self
            .stops_in_interval(first.position_48, second.position_48)
            .iter()
            .map(|stop| stop.seconds)
            .sum();
        let sample_seconds = 1.0 / self.sample_rate as f64;
        let mut musical_seconds = sample_delta as f64 * sample_seconds - stop_seconds;
        if musical_seconds <= 1.0e-9 {
            // Marker samples are rounded, so a stop that fills the whole span
            // (a huge BPM right after it) can come out a few samples longer
            // than the span. That beat still takes no time; it is not missing.
            // A stop that really overruns the markers is still 0.
            let slack_seconds = self.timing_rounding_slack_samples() / self.sample_rate as f64;
            if stop_seconds <= 0.0 || musical_seconds < -slack_seconds {
                return 0.0;
            }
            musical_seconds = musical_seconds.max(0.5 * sample_seconds);
        }
        60.0 * ((second.position_48 - first.position_48) as f64 / ROWS_PER_BEAT as f64)
            / musical_seconds
    }

    pub fn clear_selection(&mut self) {
        self.invalidate_timing();
        for marker in &mut self.markers {
            marker.selected = false;
        }
    }

    /// Moves every beat marker by the same number of frames.
    ///
    /// Used when silence is inserted at the start of the audio. Marker spacing
    /// stays the same, so BPM and stops do not change. Undo history is dropped
    /// because those snapshots still point at the old audio.
    pub fn shift_all_samples(&mut self, delta: i64) {
        self.invalidate_timing();
        if delta == 0 {
            return;
        }
        for marker in &mut self.markers {
            marker.sample = marker.sample.saturating_add(delta);
        }
        self.undo.clear();
        self.redo.clear();
        self.drag_snapshot = None;
    }

    pub fn select_all(&mut self) {
        self.invalidate_timing();
        for marker in &mut self.markers {
            marker.selected = true;
        }
    }

    pub fn select(&mut self, index: usize, additive: bool) {
        self.invalidate_timing();
        if !additive {
            self.clear_selection();
        }
        if let Some(marker) = self.markers.get_mut(index) {
            marker.selected = additive && marker.selected || !marker.selected;
        }
    }

    pub fn select_sample_range(&mut self, start: i64, end: i64, additive: bool) {
        self.select_sample_range_f64(start as f64, end as f64, additive);
    }

    /// Selects markers whose sample lies on the closed interval. The edges stay
    /// fractional so a drag at high zoom does not include the next whole sample.
    pub fn select_sample_range_f64(&mut self, start: f64, end: f64, additive: bool) {
        self.invalidate_timing();
        if !additive {
            self.clear_selection();
        }
        let (start, end) = (start.min(end), start.max(end));
        for marker in &mut self.markers {
            let sample = marker.sample as f64;
            if sample >= start && sample <= end {
                marker.selected = true;
            }
        }
    }

    pub fn toggle_lock_selected(&mut self) {
        self.invalidate_timing();
        self.record_undo();
        for marker in &mut self.markers {
            if marker.selected {
                marker.locked = !marker.locked;
            }
        }
    }

    pub fn delete_selected(&mut self) -> Vec<(i64, i64)> {
        self.invalidate_timing();
        if !self
            .markers
            .iter()
            .any(|marker| marker.selected && !marker.locked)
        {
            return Vec::new();
        }
        let beats_removed = self
            .markers
            .iter()
            .filter(|marker| marker.selected && !marker.locked && !marker.is_subbeat())
            .map(|marker| marker.position_48)
            .collect::<Vec<_>>();
        self.record_undo();
        self.markers
            .retain(|marker| !marker.selected || marker.locked);

        let mut shifts = Vec::new();
        let mut beats_removed = beats_removed;
        beats_removed.sort_unstable();
        beats_removed.dedup();
        for position in beats_removed.into_iter().rev() {
            self.markers.retain(|marker| {
                !(marker.position_48 > position
                    && marker.position_48 < position + ROWS_PER_BEAT
                    && marker.is_subbeat())
            });
            for marker in &mut self.markers {
                if marker.position_48 >= position + ROWS_PER_BEAT {
                    marker.position_48 -= ROWS_PER_BEAT;
                }
            }
            shifts.push((position, -ROWS_PER_BEAT));
        }
        self.sort_and_validate();
        if let Some(history) = self.undo.last_mut() {
            history.row_shifts.clone_from(&shifts);
        }
        shifts
    }

    pub fn insert_beat(&mut self, sample: i64) -> Vec<(i64, i64)> {
        self.invalidate_timing();
        if self.markers.iter().any(|marker| marker.sample == sample) {
            return Vec::new();
        }
        self.record_undo();
        let mut row_shifts = Vec::new();
        let position = if self.markers.is_empty() {
            0
        } else if sample < self.markers[0].sample {
            let (anchor, shifts) = self.open_row_before_first_beat();
            row_shifts = shifts;
            anchor
        } else if sample > self.markers.last().unwrap().sample {
            next_quarter_after(self.markers.last().unwrap().position_48)
        } else {
            let previous = self
                .markers
                .iter()
                .rev()
                .find(|marker| marker.sample < sample)
                .copied()
                .expect("previous beat");
            let next = self
                .markers
                .iter()
                .find(|marker| marker.sample > sample)
                .copied()
                .expect("next beat");
            let position = next_quarter_after(previous.position_48);
            if position >= next.position_48 {
                let shift = ((position - next.position_48) / ROWS_PER_BEAT + 1) * ROWS_PER_BEAT;
                for marker in &mut self.markers {
                    if marker.position_48 >= next.position_48 {
                        marker.position_48 += shift;
                    }
                }
                row_shifts.push((position, shift));
            }
            position
        };
        self.push_marker(sample, position);
        if let Some(history) = self.undo.last_mut() {
            history.row_shifts.clone_from(&row_shifts);
        }
        row_shifts
    }

    /// Insert a sub-beat between the markers around `sample`. A beat can hold
    /// several sub-beats. Each one splits the segment it lands in, so later
    /// fraction edits only change the BPM on either side of that marker.
    pub fn insert_subbeat(&mut self, sample: i64) -> Option<usize> {
        self.invalidate_timing();
        // An existing sub-beat at this sample is a no-op. Landing on a whole
        // beat still inserts just inside the adjacent segment.
        if self
            .markers
            .iter()
            .any(|marker| marker.sample == sample && marker.is_subbeat())
        {
            return None;
        }
        let pair = self
            .markers
            .windows(2)
            .find(|pair| sample >= pair[0].sample && sample <= pair[1].sample)?;
        let pair = [pair[0], pair[1]];
        let min_sample = pair[0].sample + 1;
        let max_sample = pair[1].sample - 1;
        let min_position = pair[0].position_48 + 1;
        let max_position = pair[1].position_48 - 1;
        if min_sample > max_sample || min_position > max_position {
            return None;
        }
        let sample = sample.clamp(min_sample, max_sample);
        let ratio = (sample - pair[0].sample) as f64 / (pair[1].sample - pair[0].sample) as f64;
        let position = pair[0].position_48
            + (ratio * (pair[1].position_48 - pair[0].position_48) as f64).round() as i64;
        let position = position.clamp(min_position, max_position);
        if position.rem_euclid(ROWS_PER_BEAT) == 0 {
            // A segment longer than one beat would land a "sub-beat" on a whole beat.
            return None;
        }
        if self
            .markers
            .iter()
            .any(|marker| marker.sample == sample || marker.position_48 == position)
        {
            return None;
        }
        self.record_undo();
        Some(self.push_marker(sample, position))
    }

    pub fn append_beat(&mut self) -> usize {
        self.invalidate_timing();
        let (sample, position) = match self.markers.as_slice() {
            [] => (0, 0),
            [only] => (
                only.sample + self.sample_rate.max(1) as i64 / 2,
                only.position_48 + ROWS_PER_BEAT,
            ),
            markers => {
                let last = markers[markers.len() - 1];
                let previous = markers[markers.len() - 2];
                (
                    last.sample + last.sample - previous.sample,
                    last.position_48 + ROWS_PER_BEAT,
                )
            }
        };
        self.record_undo();
        self.push_marker(sample, position)
    }

    pub fn prepend_beat(&mut self) -> Vec<(i64, i64)> {
        self.invalidate_timing();
        if self.markers.is_empty() {
            self.record_undo();
            self.push_marker(0, 0);
            return Vec::new();
        }
        let gap = if self.markers.len() == 1 {
            self.sample_rate.max(1) as i64 / 2
        } else {
            self.markers[1].sample - self.markers[0].sample
        };
        let sample = (self.markers[0].sample - gap).max(0);
        if self.markers.iter().any(|marker| marker.sample == sample) {
            return Vec::new();
        }
        self.record_undo();
        let (position, row_shifts) = self.open_row_before_first_beat();
        self.push_marker(sample, position);
        if let Some(history) = self.undo.last_mut() {
            history.row_shifts.clone_from(&row_shifts);
        }
        row_shifts
    }

    /// Vacate the earliest marker's row for a beat placed before it.
    /// Existing markers move one beat later. The shift keeps notes and stops
    /// on those markers, so content that was on beat 1 lands on beat 2.
    fn open_row_before_first_beat(&mut self) -> (i64, Vec<(i64, i64)>) {
        self.invalidate_timing();
        let anchor = self.markers[0].position_48;
        for marker in &mut self.markers {
            marker.position_48 += ROWS_PER_BEAT;
        }
        (anchor, vec![(anchor, ROWS_PER_BEAT)])
    }

    pub fn move_selected(&mut self, delta_samples: i64) {
        self.invalidate_timing();
        if delta_samples == 0 {
            return;
        }
        if self.drag_snapshot.is_none() {
            self.record_undo();
        }
        // The selection moves as one rigid group: the marker that reaches a
        // fixed neighbour first stops all of them, so the gaps between the
        // selected markers never shrink.
        let original = self.markers.clone();
        let moving = |marker: &Marker| marker.selected && !marker.locked;
        let mut min_delta = i64::MIN;
        let mut max_delta = i64::MAX;
        for (index, marker) in original.iter().enumerate() {
            if !moving(marker) {
                continue;
            }
            let lower = original[..index]
                .iter()
                .rfind(|other| !moving(other))
                .map_or(0, |other| other.sample + 1);
            let upper = original[index + 1..]
                .iter()
                .find(|other| !moving(other))
                .map_or(i64::MAX, |other| other.sample - 1);
            min_delta = min_delta.max(lower - marker.sample);
            max_delta = max_delta.min(upper.saturating_sub(marker.sample));
        }
        if min_delta > max_delta {
            return;
        }
        let delta = delta_samples.clamp(min_delta.min(0), max_delta.max(0));
        if delta == 0 {
            return;
        }
        for marker in &mut self.markers {
            if moving(marker) {
                marker.sample += delta;
            }
        }
        self.sort_and_validate();
    }

    pub fn begin_marker_drag(&mut self) {
        self.invalidate_timing();
        if self.drag_snapshot.is_none() {
            self.drag_snapshot = Some(self.markers.clone());
        }
    }

    pub fn end_marker_drag(&mut self) {
        self.invalidate_timing();
        let Some(snapshot) = self.drag_snapshot.take() else {
            return;
        };
        if snapshot != self.markers {
            self.history_clock = self.history_clock.saturating_add(1);
            self.undo.push(MarkerHistory {
                markers: snapshot,
                row_shifts: Vec::new(),
                stops: self.stops.clone(),
                clock: self.history_clock,
            });
            if self.undo.len() > 256 {
                self.undo.remove(0);
            }
            self.redo.clear();
        }
    }

    pub fn set_subbeat_fraction(&mut self, index: usize, fraction: i64) -> bool {
        self.invalidate_timing();
        if !(1..ROWS_PER_BEAT).contains(&fraction) || index >= self.markers.len() {
            return false;
        }
        let marker = self.markers[index];
        if !marker.is_subbeat() {
            return false;
        }
        let beat_start = marker.position_48.div_euclid(ROWS_PER_BEAT) * ROWS_PER_BEAT;
        let position = beat_start + fraction;
        // Other sub-beats in the beat stay on their sides of this one.
        let after_previous = index == 0 || self.markers[index - 1].position_48 < position;
        let before_next = self
            .markers
            .get(index + 1)
            .is_none_or(|next| position < next.position_48);
        if !after_previous || !before_next {
            return false;
        }
        if position == marker.position_48 {
            return true;
        }
        self.record_undo();
        self.markers[index].position_48 = position;
        self.sort_and_validate();
        true
    }

    pub fn nudge_tail(&mut self, anchor_sample: i64, delta_samples: i64) {
        self.invalidate_timing();
        self.record_undo();
        let selected_start = self
            .markers
            .iter()
            .filter(|marker| marker.selected)
            .map(|marker| marker.sample)
            .min()
            .unwrap_or(anchor_sample);
        for marker in &mut self.markers {
            if marker.sample >= selected_start && !marker.locked {
                marker.sample = (marker.sample + delta_samples).max(0);
            }
        }
        self.sort_and_validate();
    }

    pub fn grow_region(&mut self, cursor_sample: i64, bpm: f64) -> bool {
        self.invalidate_timing();
        if bpm <= 0.0 || self.markers.is_empty() {
            return false;
        }
        let selected: Vec<usize> = self
            .markers
            .iter()
            .enumerate()
            .filter_map(|(index, marker)| marker.selected.then_some(index))
            .collect();
        let (start, end) = match selected.as_slice() {
            [] => {
                let start = self
                    .markers
                    .iter()
                    .position(|marker| marker.sample >= cursor_sample)
                    .unwrap_or(self.markers.len() - 1);
                (start, self.markers.len() - 1)
            }
            [start] => (*start, self.markers.len() - 1),
            many => (*many.first().unwrap(), *many.last().unwrap()),
        };
        self.record_undo();
        let anchor = self.markers[start];
        let end_sample_before = self.markers[end].sample;
        for marker in &mut self.markers[start + 1..=end] {
            if marker.locked {
                continue;
            }
            let beats = (marker.position_48 - anchor.position_48) as f64 / ROWS_PER_BEAT as f64;
            marker.sample =
                anchor.sample + (beats * 60.0 / bpm * self.sample_rate as f64).round() as i64;
        }
        // Everything after the region keeps its distance in time from the
        // region's last beat, so it is pushed or pulled along with it.
        let tail_delta = self.markers[end].sample - end_sample_before;
        if tail_delta != 0 {
            for marker in &mut self.markers[end + 1..] {
                if !marker.locked {
                    marker.sample = (marker.sample + tail_delta).max(0);
                }
            }
        }
        self.sort_and_validate();
        true
    }

    pub fn autofill_between_selected(&mut self, count: usize) -> usize {
        self.invalidate_timing();
        if count == 0 {
            return 0;
        }
        let anchors: Vec<Marker> = self
            .markers
            .iter()
            .filter(|marker| marker.selected)
            .copied()
            .collect();
        if anchors.len() < 2 {
            return 0;
        }
        self.record_undo();
        let mut inserted = 0;
        for pair in anchors.windows(2) {
            for step in 1..=count {
                let ratio = step as f64 / (count + 1) as f64;
                let sample = pair[0].sample
                    + ((pair[1].sample - pair[0].sample) as f64 * ratio).round() as i64;
                let position = pair[0].position_48
                    + ((pair[1].position_48 - pair[0].position_48) as f64 * ratio).round() as i64;
                self.markers.push(Marker {
                    sample,
                    position_48: position,
                    selected: false,
                    locked: false,
                    bpm_change: false,
                });
                inserted += 1;
            }
        }
        self.sort_and_validate();
        inserted
    }

    pub fn autofill_single_bpm(
        &mut self,
        bpm: f64,
        sm_offset_seconds: f64,
        end_sample: i64,
    ) -> usize {
        self.invalidate_timing();
        if bpm <= 0.0 || self.markers.is_empty() {
            return 0;
        }
        self.record_undo();
        let mut first = self.markers[0];
        first.sample = (-sm_offset_seconds * self.sample_rate.max(1) as f64).round() as i64;
        first.position_48 = 0;
        self.markers.truncate(1);
        first.bpm_change = true;
        self.markers[0] = first;
        let spacing = 60.0 / bpm * self.sample_rate as f64;
        let mut index = 1;
        while first.sample + (index as f64 * spacing).round() as i64 <= end_sample {
            self.markers.push(Marker {
                sample: first.sample + (index as f64 * spacing).round() as i64,
                position_48: first.position_48 + index * ROWS_PER_BEAT,
                selected: false,
                locked: false,
                bpm_change: false,
            });
            index += 1;
        }
        for marker in &mut self.markers {
            marker.selected = false;
        }
        self.markers.len().saturating_sub(1)
    }

    pub fn average_bpm(&self, start: usize, end: usize) -> f64 {
        let Some(first) = self.markers.get(start) else {
            return 0.0;
        };
        let Some(last) = self.markers.get(end) else {
            return 0.0;
        };
        self.bpm_between(first, last)
    }

    pub fn selected_indices(&self) -> Vec<usize> {
        self.markers
            .iter()
            .enumerate()
            .filter_map(|(index, marker)| marker.selected.then_some(index))
            .collect()
    }

    pub fn grow_bounds(&self, cursor_sample: i64) -> Option<(usize, usize)> {
        if self.markers.is_empty() {
            return None;
        }
        let selected = self.selected_indices();
        Some(match selected.as_slice() {
            [] => {
                let start = self
                    .markers
                    .iter()
                    .position(|marker| marker.sample >= cursor_sample)
                    .unwrap_or(self.markers.len() - 1);
                (start, self.markers.len() - 1)
            }
            [start] => (*start, self.markers.len() - 1),
            many => (*many.first().unwrap(), *many.last().unwrap()),
        })
    }

    pub fn first_bpm_in_region(&self, cursor_sample: i64) -> f64 {
        self.grow_bounds(cursor_sample)
            .and_then(|(start, _)| {
                self.markers
                    .get(start..=start.saturating_add(1))
                    .filter(|pair| pair.len() == 2)
            })
            .map_or(0.0, |pair| self.bpm_between(&pair[0], &pair[1]))
    }

    /// Collapse the chart rows `(begin_row, end_row]` into a pause anchor at
    /// `begin_row`. Markers whose samples fall strictly inside the region are
    /// dropped first so sample order stays valid. Returns how many rows were
    /// removed.
    pub fn collapse_rows_for_pause(
        &mut self,
        start_sample: i64,
        end_sample: i64,
        begin_row: i64,
        end_row: i64,
    ) -> i64 {
        self.invalidate_timing();
        let row_delta = end_row.saturating_sub(begin_row);
        if row_delta <= 0 {
            return 0;
        }
        let (start_sample, end_sample) = (start_sample.min(end_sample), start_sample.max(end_sample));
        self.markers.retain(|marker| {
            marker.sample <= start_sample || marker.sample >= end_sample
        });
        self.markers.retain(|marker| {
            marker.position_48 <= begin_row || marker.position_48 > end_row
        });
        // Subbeats in the beat after `end_row` share the collapsed audio. If they
        // survive, the row shift lands them inside the pause band and breaks
        // sample/row mapping so later beats stop rendering.
        let tail_end = end_row.saturating_add(row_delta);
        self.markers.retain(|marker| {
            !(marker.is_subbeat()
                && marker.position_48 > end_row
                && marker.position_48 <= tail_end)
        });
        self.shift_positions_from(end_row + 1, -row_delta);
        row_delta
    }

    /// Undo [`Self::collapse_rows_for_pause`]: reopen `(begin_row, end_row]` and
    /// interpolate beat markers across the pause's audio span.
    pub fn expand_rows_for_pause(
        &mut self,
        start_sample: i64,
        end_sample: i64,
        begin_row: i64,
        end_row: i64,
    ) -> i64 {
        self.invalidate_timing();
        let row_delta = end_row.saturating_sub(begin_row);
        if row_delta <= 0 {
            return 0;
        }
        let (start_sample, end_sample) = (start_sample.min(end_sample), start_sample.max(end_sample));
        self.shift_positions_from(begin_row + 1, row_delta);
        self.markers.retain(|marker| {
            marker.position_48 <= begin_row || marker.position_48 > end_row
        });
        let mut position = begin_row + ROWS_PER_BEAT;
        while position <= end_row {
            let span = end_row - begin_row;
            let ratio = if span == 0 {
                0.0
            } else {
                (position - begin_row) as f64 / span as f64
            };
            let sample = start_sample
                + (ratio * (end_sample - start_sample) as f64).round() as i64;
            let _ = self.pin_position_at_sample(sample, position);
            position += ROWS_PER_BEAT;
        }
        self.sort_and_validate();
        row_delta
    }

    /// Shifts every marker at or after `from` by `delta` rows. No undo entry is
    /// recorded; callers that need one snapshot the markers themselves.
    pub fn shift_positions_from(&mut self, from: i64, delta: i64) {
        self.invalidate_timing();
        self.shift_marker_positions_from(from, delta);
        self.sort_and_validate();
    }

    /// Removes markers strictly between the positions `from` and `to`.
    pub fn remove_markers_between(&mut self, from: i64, to: i64) -> usize {
        self.invalidate_timing();
        let (from, to) = (from.min(to), from.max(to));
        let before = self.markers.len();
        self.markers
            .retain(|marker| marker.position_48 <= from || marker.position_48 >= to);
        before - self.markers.len()
    }

    /// Makes `position_48` map exactly to `sample`, moving the marker already at
    /// that sample or inserting one. Returns `false` (leaving the track
    /// untouched) if that would break the strict ordering of markers.
    /// No undo entry is recorded.
    pub fn pin_position_at_sample(&mut self, sample: i64, position_48: i64) -> bool {
        self.invalidate_timing();
        if sample < 0 {
            return false;
        }
        if let Some(index) = self
            .markers
            .iter()
            .position(|marker| marker.sample == sample)
        {
            if index > 0 && position_48 <= self.markers[index - 1].position_48 {
                return false;
            }
            if index + 1 < self.markers.len() && position_48 >= self.markers[index + 1].position_48
            {
                return false;
            }
            self.markers[index].position_48 = position_48;
            return true;
        }
        let index = self
            .markers
            .partition_point(|marker| marker.position_48 < position_48);
        if index > 0 {
            let previous = &self.markers[index - 1];
            if previous.position_48 >= position_48 || previous.sample >= sample {
                return false;
            }
        }
        if let Some(next) = self.markers.get(index) {
            if next.position_48 <= position_48 || next.sample <= sample {
                return false;
            }
        }
        self.markers.insert(
            index,
            Marker {
                sample,
                position_48,
                selected: false,
                locked: false,
                bpm_change: false,
            },
        );
        true
    }

    /// Replaces the marker list wholesale (used by editor-level undo/redo).
    /// The track's own undo history is left alone.
    pub fn replace_markers(&mut self, markers: Vec<Marker>) {
        self.invalidate_timing();
        self.markers = markers;
        self.sort_and_validate();
    }

    fn shift_marker_positions_from(&mut self, from: i64, delta: i64) {
        self.invalidate_timing();
        if delta == 0 {
            return;
        }
        for marker in &mut self.markers {
            if marker.position_48 >= from {
                marker.position_48 += delta;
            }
        }
    }

    pub fn fill_beats_to_end(&mut self, bpm: f64, end_sample: i64) -> usize {
        self.invalidate_timing();
        if bpm <= 0.0 || self.markers.is_empty() {
            return 0;
        }
        self.record_undo();
        let last = *self.markers.last().unwrap();
        let spacing = 60.0 / bpm * self.sample_rate as f64;
        let mut index = 1_i64;
        while last.sample + (index as f64 * spacing).round() as i64 <= end_sample {
            self.markers.push(Marker {
                sample: last.sample + (index as f64 * spacing).round() as i64,
                position_48: last.position_48 + index * ROWS_PER_BEAT,
                selected: false,
                locked: false,
                bpm_change: false,
            });
            index += 1;
        }
        (index - 1) as usize
    }

    pub fn timing_segments(&self) -> Vec<BpmSegment> {
        self.timing()
            .segments
            .get_or_init(|| self.compute_timing_segments())
            .clone()
    }

    fn compute_timing_segments(&self) -> Vec<BpmSegment> {
        let mut segments = Vec::new();
        let mut previous = None;
        for pair in self.markers.windows(2) {
            let bpm = self.bpm_between(&pair[0], &pair[1]);
            if bpm <= 0.0 {
                continue;
            }
            // A span shorter than a beat cannot hold a 0.011 rounding label
            // such as 169.997 / 170.008, so those pairs use the sample slack.
            let span_rows = pair[1].position_48 - pair[0].position_48;
            let threshold = if span_rows < ROWS_PER_BEAT {
                self.bpm_rounding_tolerance(&pair[0], &pair[1])
                    .max(0.000_5)
            } else {
                0.000_5
            };
            let reconstructed = previous.is_none_or(|value: f64| (value - bpm).abs() > threshold);
            if reconstructed || pair[0].bpm_change {
                segments.push(BpmSegment {
                    row: pair[0].position_48,
                    bpm,
                });
                previous = Some(bpm);
            }
        }
        segments
    }

    pub fn bpm_at_row(&self, row: i64) -> f64 {
        self.bpm_at_sample(self.sample_at_position(row as f64))
    }

    /// Place a marker on `row` without moving later beats. The new marker keeps
    /// the current tempo, so later BPM edits can start from that row.
    pub fn insert_marker_at_row(&mut self, row: i64) -> bool {
        self.invalidate_timing();
        if self.markers.len() < 2 || self.sample_rate == 0 {
            return false;
        }
        if self.markers.iter().any(|marker| marker.position_48 == row) {
            return true;
        }
        let sample = self.sample_for_new_row(row);
        let Some(sample) = self.unique_sample_for_row(row, sample) else {
            return false;
        };
        self.markers.push(Marker {
            sample,
            position_48: row,
            selected: false,
            locked: false,
            bpm_change: false,
        });
        self.sort_and_validate();
        self.markers.iter().any(|marker| marker.position_48 == row)
    }

    /// Change tempo from `row` until the next BPM change, then shift later beats
    /// so they keep their distance from the end of that span.
    pub fn set_bpm_from_row(&mut self, row: i64, bpm: f64) -> bool {
        self.invalidate_timing();
        if bpm <= 0.0 || self.markers.len() < 2 || self.sample_rate == 0 {
            return false;
        }
        let next_row = self.next_timing_change_row(row);
        self.record_undo();
        if !self.insert_marker_at_row(row) {
            self.undo.pop();
            return false;
        }
        self.retime_span_to_bpm(row, next_row, bpm);
        self.set_bpm_change_at_row(row, true);
        true
    }

    /// Drop a BPM change so the previous tempo continues through that span.
    /// The first BPM stays.
    pub fn remove_bpm_change_at_row(&mut self, row: i64) -> bool {
        self.invalidate_timing();
        let segments = self.timing_segments();
        let Some(index) = segments.iter().position(|segment| segment.row == row) else {
            return false;
        };
        if index == 0 {
            return false;
        }
        let previous = segments[index - 1];
        let current_bpm = segments[index].bpm;
        // Sample rounding can split one tempo into neighboring BPM labels, so
        // the next real change is the first later span that leaves this tempo.
        let next_row = self.next_divergent_bpm_row(row, current_bpm);
        self.record_undo();
        if !self.insert_marker_at_row(previous.row) {
            self.undo.pop();
            return false;
        }
        self.retime_span_to_bpm(previous.row, next_row, previous.bpm);
        self.set_bpm_change_at_row(row, false);
        self.drop_subbeat_at_row(row);
        self.drop_colinear_subbeats_between(previous.row, next_row, None);
        true
    }

    /// Move a BPM change to another row. The first BPM stays on its row.
    /// Beats follow the previous tempo up to the new row, then keep the moved
    /// BPM until the next real tempo change. The old row is not kept as a
    /// second change just to pin that beat in place.
    pub fn move_bpm_change(&mut self, from_row: i64, to_row: i64) -> bool {
        if from_row == to_row {
            return true;
        }
        let segments = self.timing_segments();
        let Some(index) = segments.iter().position(|segment| segment.row == from_row) else {
            return false;
        };
        if index == 0 {
            return false;
        }
        let bpm = segments[index].bpm;
        let previous = segments[index - 1];
        let next_row = segments
            .iter()
            .find(|segment| segment.row > from_row)
            .map(|segment| segment.row);
        if to_row <= previous.row {
            return false;
        }
        if next_row.is_some_and(|row| to_row >= row) {
            return false;
        }
        self.record_undo();
        if !self.insert_marker_at_row(previous.row) || !self.insert_marker_at_row(to_row) {
            self.undo.pop();
            return false;
        }
        self.retime_span_to_bpm(previous.row, Some(to_row), previous.bpm);
        self.retime_span_to_bpm(to_row, next_row, bpm);
        self.set_bpm_change_at_row(from_row, false);
        self.set_bpm_change_at_row(to_row, true);
        if from_row != to_row {
            self.drop_subbeat_at_row(from_row);
        }
        self.drop_colinear_subbeats_between(previous.row, next_row, Some(to_row));
        // A 16th move can land on a row whose outgoing tempo still rounds to the
        // previous BPM. That sub-beat is unused unless the change actually moved.
        if to_row.rem_euclid(ROWS_PER_BEAT) != 0
            && !self
                .timing_segments()
                .iter()
                .any(|segment| segment.row == to_row)
        {
            self.drop_subbeat_at_row(to_row);
        }
        true
    }

    fn set_bpm_change_at_row(&mut self, row: i64, bpm_change: bool) {
        self.invalidate_timing();
        if let Some(marker) = self
            .markers
            .iter_mut()
            .find(|marker| marker.position_48 == row)
        {
            marker.bpm_change = bpm_change;
        }
    }

    /// A BPM change on a row that is not a beat lives on a sub-beat. Once that
    /// change is gone, the sub-beat is unused unless it is locked.
    fn drop_subbeat_at_row(&mut self, row: i64) {
        if row.rem_euclid(ROWS_PER_BEAT) == 0 {
            return;
        }
        let Some(index) = self
            .markers
            .iter()
            .position(|marker| marker.position_48 == row)
        else {
            return;
        };
        if self.markers[index].locked || index == 0 || index + 1 >= self.markers.len() {
            return;
        }
        self.invalidate_timing();
        self.markers.remove(index);
        self.sort_and_validate();
    }

    /// Drop unlocked sub-beats that sit on the line between their neighbors.
    /// Those markers do not change tempo, so a moved BPM change does not need them.
    fn drop_colinear_subbeats_between(
        &mut self,
        start_row: i64,
        end_row: Option<i64>,
        keep_row: Option<i64>,
    ) {
        let end_row = end_row.unwrap_or_else(|| {
            self.markers
                .last()
                .map(|marker| marker.position_48)
                .unwrap_or(start_row)
        });
        let slack = self.timing_rounding_slack_samples().round() as i64;
        let mut index = self.markers.len().saturating_sub(2);
        let mut removed = false;
        while index > 0 {
            if index + 1 >= self.markers.len() {
                break;
            }
            let marker = self.markers[index];
            let in_span = marker.position_48 > start_row && marker.position_48 < end_row;
            if in_span
                && keep_row != Some(marker.position_48)
                && marker.is_subbeat()
                && !marker.locked
                && self.subbeat_is_colinear(index, slack)
            {
                self.markers.remove(index);
                removed = true;
                continue;
            }
            index -= 1;
        }
        if removed {
            self.sort_and_validate();
        }
    }

    /// Next displayed BPM change after `row`.
    fn next_timing_change_row(&self, row: i64) -> Option<i64> {
        self.timing_segments()
            .into_iter()
            .find(|segment| segment.row > row)
            .map(|segment| segment.row)
    }

    /// First later row whose outgoing tempo is not `bpm`, allowing for sample rounding.
    fn next_divergent_bpm_row(&self, row: i64, bpm: f64) -> Option<i64> {
        let start = self
            .markers
            .iter()
            .position(|marker| marker.position_48 == row)?;
        for index in start..self.markers.len().saturating_sub(1) {
            let first = &self.markers[index];
            let second = &self.markers[index + 1];
            let pair_bpm = self.bpm_between(first, second);
            if (pair_bpm - bpm).abs() > self.bpm_rounding_tolerance(first, second)
                && first.position_48 > row
            {
                return Some(first.position_48);
            }
        }
        None
    }

    fn bpm_rounding_tolerance(&self, first: &Marker, second: &Marker) -> f64 {
        let sample_delta = (second.sample - first.sample).max(1) as f64;
        let pair_bpm = self.bpm_between(first, second).abs().max(1.0);
        (pair_bpm * 2.0 / sample_delta).max(0.002)
    }

    fn subbeat_is_colinear(&self, index: usize, slack: i64) -> bool {
        let previous = self.markers[index - 1];
        let marker = self.markers[index];
        let next = self.markers[index + 1];
        let bpm = self.bpm_between(&previous, &next);
        if bpm <= 0.0 {
            return false;
        }
        let expected = self.sample_from_anchor(&previous, marker.position_48, bpm);
        (marker.sample - expected).abs() <= slack.max(1)
    }

    fn sample_for_new_row(&self, row: i64) -> i64 {
        let first = self.markers[0];
        let last = *self.markers.last().unwrap();
        if row > first.position_48 && row < last.position_48 {
            return self.sample_at_position(row as f64);
        }
        if row <= first.position_48 {
            let bpm = self
                .bpm_between(&self.markers[0], &self.markers[1])
                .max(1.0);
            let beats = (row - first.position_48) as f64 / ROWS_PER_BEAT as f64;
            return first.sample + (beats * 60.0 / bpm * self.sample_rate as f64).round() as i64;
        }
        let bpm = self
            .bpm_between(&self.markers[self.markers.len() - 2], &last)
            .max(1.0);
        let beats = (row - last.position_48) as f64 / ROWS_PER_BEAT as f64;
        last.sample + (beats * 60.0 / bpm * self.sample_rate as f64).round() as i64
    }

    fn unique_sample_for_row(&self, row: i64, sample: i64) -> Option<i64> {
        let previous = self
            .markers
            .iter()
            .rev()
            .find(|marker| marker.position_48 < row);
        let next = self.markers.iter().find(|marker| marker.position_48 > row);
        let min_sample = previous.map(|marker| marker.sample + 1).unwrap_or(i64::MIN / 4);
        let max_sample = next.map(|marker| marker.sample - 1).unwrap_or(i64::MAX / 4);
        if min_sample > max_sample {
            return None;
        }
        Some(sample.clamp(min_sample, max_sample))
    }

    fn sample_from_anchor(&self, anchor: &Marker, row: i64, bpm: f64) -> i64 {
        let beats = (row - anchor.position_48) as f64 / ROWS_PER_BEAT as f64;
        let musical = beats * 60.0 / bpm * self.sample_rate as f64;
        let stops: f64 = self
            .stops_in_interval(anchor.position_48, row)
            .iter()
            .map(|stop| stop.seconds)
            .sum();
        anchor.sample + (musical + stops * self.sample_rate as f64).round() as i64
    }

    fn retime_span_to_bpm(&mut self, start_row: i64, end_row: Option<i64>, bpm: f64) {
        self.invalidate_timing();
        let Some(start) = self
            .markers
            .iter()
            .position(|marker| marker.position_48 == start_row)
        else {
            return;
        };
        let end = match end_row {
            Some(row) => {
                let _ = self.insert_marker_at_row(row);
                match self
                    .markers
                    .iter()
                    .position(|marker| marker.position_48 == row)
                {
                    Some(index) => index,
                    None => return,
                }
            }
            None => self.markers.len().saturating_sub(1),
        };
        if end <= start {
            return;
        }
        let anchor = self.markers[start];
        let end_sample_before = self.markers[end].sample;
        let mut previous_sample = anchor.sample;
        for index in (start + 1)..=end {
            if self.markers[index].locked {
                previous_sample = self.markers[index].sample;
                continue;
            }
            let sample = self
                .sample_from_anchor(&anchor, self.markers[index].position_48, bpm)
                .max(previous_sample + 1);
            self.markers[index].sample = sample;
            previous_sample = sample;
        }
        let tail_delta = self.markers[end].sample - end_sample_before;
        if tail_delta != 0 {
            for marker in &mut self.markers[end + 1..] {
                if !marker.locked {
                    marker.sample = (marker.sample + tail_delta).max(previous_sample + 1);
                    previous_sample = marker.sample;
                } else {
                    previous_sample = marker.sample;
                }
            }
        }
        self.sort_and_validate();
    }

    pub fn apply_to_song(&self, song: &mut Song, remove_duplicate_bpms: bool) {
        song.offset_seconds = -self.gap_seconds();
        let mut by_row = BTreeMap::new();
        for segment in self.timing_segments() {
            by_row.insert(segment.row, segment.bpm);
        }
        for existing in &song.bpms {
            let bpm = self.bpm_at_row(existing.row);
            if bpm > 0.0 {
                by_row.entry(existing.row).or_insert(bpm);
            }
        }
        let merged: Vec<BpmSegment> = by_row
            .into_iter()
            .map(|(row, bpm)| BpmSegment { row, bpm })
            .collect();
        song.bpms = if remove_duplicate_bpms {
            collapse_duplicate_bpms(&merged)
        } else {
            merged
        };
    }

    /// True when every marker is still the sample-rounded form of `song`.
    ///
    /// Loading a simfile snaps each beat to an integer audio sample. Rebuilding
    /// `#OFFSET` and `#BPMS` from those samples moves authored values, so a save
    /// that did not edit sync must keep the song timing instead.
    pub fn matches_song_timing(&self, song: &Song, duration_samples: i64) -> bool {
        let rebuilt = Self::from_song(song, self.sample_rate, duration_samples);
        self.markers.len() == rebuilt.markers.len()
            && self
                .markers
                .iter()
                .zip(rebuilt.markers.iter())
                .all(|(live, built)| {
                    live.sample == built.sample && live.position_48 == built.position_48
                })
    }

    /// True when every marker is still the sample-rounded form of the timing
    /// this track was loaded from.
    pub fn matches_authored_timing(&self, duration_samples: i64) -> bool {
        !self.authored.bpms.is_empty()
            && self.matches_song_timing(&self.authored.to_song(), duration_samples)
    }

    fn first_marker_matches_authored(&self) -> bool {
        match (self.markers.first(), self.authored.first_marker) {
            (Some(live), Some((position_48, sample))) => {
                live.position_48 == position_48 && live.sample == sample
            }
            _ => false,
        }
    }

    fn restore_authored_offset_if_unmoved(&self, song: &mut Song) {
        if !self.authored.bpms.is_empty() && self.first_marker_matches_authored() {
            song.offset_seconds = self.authored.offset_seconds;
        }
    }

    fn restore_authored_timing(&self, song: &mut Song) {
        song.offset_seconds = self.authored.offset_seconds;
        song.bpms = self.authored.bpms.clone();
    }

    /// After save smoothing, put authored BPMs back when the rebuilt labels
    /// still print as those same values.
    pub fn restore_authored_bpms_if_close(&self, song: &mut Song) {
        if self.authored.bpms.is_empty() || song.bpms.len() != self.authored.bpms.len() {
            return;
        }
        let close = song.bpms.iter().zip(self.authored.bpms.iter()).all(
            |(current, authored)| {
                current.row == authored.row
                    && (current.bpm - authored.bpm).abs() <= AUTHORED_BPM_FIT
            },
        );
        if close {
            song.bpms = self.authored.bpms.clone();
        }
    }

    /// Copy this track onto `song` for a write. Authored offset and BPMs stay
    /// when the markers still represent them.
    pub fn apply_to_song_for_write(
        &self,
        song: &mut Song,
        duration_samples: i64,
        remove_duplicate_bpms: bool,
    ) {
        if self.matches_song_timing(song, duration_samples) {
            self.restore_authored_offset_if_unmoved(song);
            return;
        }
        if self.matches_authored_timing(duration_samples) {
            self.restore_authored_timing(song);
            return;
        }
        self.apply_to_song(song, remove_duplicate_bpms);
        self.restore_authored_offset_if_unmoved(song);
    }

    /// Copy this track onto `song` after a sync edit. Sample reconstruction
    /// stays unsmoothed; save still owns oscillation smoothing.
    pub fn apply_to_song_for_commit(&self, song: &mut Song, duration_samples: i64) {
        if self.matches_song_timing(song, duration_samples) {
            self.restore_authored_offset_if_unmoved(song);
            return;
        }
        if self.matches_authored_timing(duration_samples) {
            self.restore_authored_timing(song);
            return;
        }
        self.apply_to_song(song, false);
        let segments = self.timing_segments();
        if !segments.is_empty() {
            song.bpms = segments;
        }
        self.restore_authored_offset_if_unmoved(song);
    }

    pub fn undo(&mut self) -> bool {
        self.invalidate_timing();
        let Some(previous) = self.undo.pop() else {
            return false;
        };
        // Row-shift edits move stops in the app after undo. Restoring the
        // snapshot as well would shift those stops twice. Pause edits have no
        // row shift, so the snapshot is the whole change.
        let restore_stops = previous.row_shifts.is_empty();
        self.applied_row_shifts = previous
            .row_shifts
            .iter()
            .rev()
            .map(|(from, delta)| (*from, -delta))
            .collect();
        let MarkerHistory {
            markers,
            row_shifts,
            stops,
            clock,
        } = previous;
        let redo_stops = if restore_stops {
            std::mem::replace(&mut self.stops, stops)
        } else {
            self.stops.clone()
        };
        self.redo.push(MarkerHistory {
            markers: std::mem::replace(&mut self.markers, markers),
            row_shifts,
            stops: redo_stops,
            clock,
        });
        true
    }

    pub fn redo(&mut self) -> bool {
        self.invalidate_timing();
        let Some(next) = self.redo.pop() else {
            return false;
        };
        let restore_stops = next.row_shifts.is_empty();
        self.applied_row_shifts = next.row_shifts.clone();
        let MarkerHistory {
            markers,
            row_shifts,
            stops,
            clock,
        } = next;
        let undo_stops = if restore_stops {
            std::mem::replace(&mut self.stops, stops)
        } else {
            self.stops.clone()
        };
        self.undo.push(MarkerHistory {
            markers: std::mem::replace(&mut self.markers, markers),
            row_shifts,
            stops: undo_stops,
            clock,
        });
        true
    }

    pub fn take_row_shifts(&mut self) -> Vec<(i64, i64)> {
        self.invalidate_timing();
        std::mem::take(&mut self.applied_row_shifts)
    }

    fn history_position(&self) -> u64 {
        self.undo.last().map(|entry| entry.clock).unwrap_or(0)
    }

    /// Smallest sample whose position or sample differs. Selection is ignored.
    pub fn first_changed_marker_sample(before: &[Marker], after: &[Marker]) -> Option<i64> {
        let same = |marker: &Marker, others: &[Marker]| {
            others.iter().any(|other| {
                other.sample == marker.sample && other.position_48 == marker.position_48
            })
        };
        let mut samples = Vec::new();
        for marker in before {
            if !same(marker, after) {
                samples.push(marker.sample);
            }
        }
        for marker in after {
            if !same(marker, before) {
                samples.push(marker.sample);
            }
        }
        samples.into_iter().min()
    }

    pub fn has_edits_since_baseline(&self) -> bool {
        self.history_position() != self.saved_clock
    }

    /// Remember the current marker stack as the saved file, without dropping undo.
    pub fn mark_saved(&mut self) {
        self.saved_clock = self.history_position();
    }

    pub fn clear_edit_history(&mut self) {
        self.invalidate_timing();
        self.undo.clear();
        self.redo.clear();
        self.applied_row_shifts.clear();
        self.saved_clock = 0;
    }

    fn push_marker(&mut self, sample: i64, position_48: i64) -> usize {
        self.invalidate_timing();
        self.markers.push(Marker {
            sample,
            position_48,
            selected: false,
            locked: false,
            bpm_change: false,
        });
        self.sort_and_validate();
        self.markers
            .iter()
            .position(|marker| marker.sample == sample)
            .unwrap_or(0)
    }

    fn record_undo(&mut self) {
        self.invalidate_timing();
        self.history_clock = self.history_clock.saturating_add(1);
        self.undo.push(MarkerHistory {
            markers: self.markers.clone(),
            row_shifts: Vec::new(),
            stops: self.stops.clone(),
            clock: self.history_clock,
        });
        if self.undo.len() > 256 {
            self.undo.remove(0);
        }
        self.redo.clear();
        self.applied_row_shifts.clear();
    }

    fn sort_and_validate(&mut self) {
        self.invalidate_timing();
        self.markers.sort_by(|left, right| {
            left.position_48
                .cmp(&right.position_48)
                .then_with(|| left.sample.cmp(&right.sample))
        });
        self.markers.dedup_by(|left, right| {
            left.position_48 == right.position_48 || left.sample == right.sample
        });
        for pair in self.markers.windows(2) {
            debug_assert!(
                pair[0].position_48 < pair[1].position_48 && pair[0].sample < pair[1].sample,
                "sync markers must be strictly ordered"
            );
        }
    }
}

fn next_quarter_after(position_48: i64) -> i64 {
    position_48.div_euclid(ROWS_PER_BEAT) * ROWS_PER_BEAT + ROWS_PER_BEAT
}

/// Chart seconds skipped by warps, per warp list (the song's and each split
/// chart's). Markers have to reach the audio end for whichever list warps most.
struct WarpTimeSets {
    segments: Vec<BpmSegment>,
    stops: Vec<StopSegment>,
    first_time: f64,
    /// Merged warp row spans and the seconds skipped before each span ends.
    sets: Vec<(Vec<(i64, i64)>, Vec<f64>)>,
}

impl WarpTimeSets {
    fn new(song: &Song, segments: &[BpmSegment], stops: &[StopSegment], first_time: f64) -> Self {
        let lists = std::iter::once(song.warps.as_slice()).chain(
            song.charts
                .iter()
                .filter_map(|chart| chart.split_timing.as_ref())
                .map(|timing| timing.warps.as_slice()),
        );
        let mut sets = Vec::new();
        for warps in lists {
            let mut spans: Vec<(i64, i64)> = warps
                .iter()
                .filter(|warp| warp.length_rows > 0)
                .map(|warp| (warp.row, warp.row + warp.length_rows))
                .collect();
            if spans.is_empty() {
                continue;
            }
            spans.sort_unstable();
            let mut merged: Vec<(i64, i64)> = Vec::with_capacity(spans.len());
            for (start, end) in spans {
                match merged.last_mut() {
                    Some(last) if start <= last.1 => last.1 = last.1.max(end),
                    _ => merged.push((start, end)),
                }
            }
            let mut total = 0.0;
            let cumulative = merged
                .iter()
                .map(|&(start, end)| {
                    total += time_at_row(segments, stops, end, first_time)
                        - time_at_row(segments, stops, start, first_time);
                    total
                })
                .collect();
            sets.push((merged, cumulative));
        }
        let used = !sets.is_empty();
        Self {
            segments: if used { segments.to_vec() } else { Vec::new() },
            stops: if used { stops.to_vec() } else { Vec::new() },
            first_time,
            sets,
        }
    }

    /// Most chart seconds any warp list skips before `position`.
    fn skipped_seconds(&self, position: i64) -> f64 {
        let mut most = 0.0_f64;
        for (spans, cumulative) in &self.sets {
            let count = spans.partition_point(|span| span.0 < position);
            if count == 0 {
                continue;
            }
            let (start, end) = spans[count - 1];
            let before = if count >= 2 { cumulative[count - 2] } else { 0.0 };
            let skipped = if position >= end {
                cumulative[count - 1]
            } else {
                before
                    + time_at_row(&self.segments, &self.stops, position, self.first_time)
                    - time_at_row(&self.segments, &self.stops, start, self.first_time)
            };
            most = most.max(skipped);
        }
        most
    }
}

fn sorted_bpm_segments(song: &Song) -> Vec<BpmSegment> {
    let mut segments = song.bpms.clone();
    segments.sort_by_key(|segment| segment.row);
    segments
}

fn time_at_row(
    segments: &[BpmSegment],
    stops: &[StopSegment],
    position: i64,
    first_time: f64,
) -> f64 {
    let mut time = first_time;
    if !segments.is_empty() {
        let mut cursor = 0_i64;
        let mut bpm = segments[0].bpm;
        for segment in segments.iter().skip(1) {
            if segment.row >= position {
                break;
            }
            time += (segment.row - cursor) as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm;
            cursor = segment.row;
            bpm = segment.bpm;
        }
        time += (position - cursor) as f64 / ROWS_PER_BEAT as f64 * 60.0 / bpm;
    }
    for stop in stops {
        if stop.row < position {
            time += stop.seconds;
        }
    }
    time
}

fn time_at_position(song: &Song, position: i64, first_time: f64) -> f64 {
    time_at_row(
        &sorted_bpm_segments(song),
        &song.stops,
        position,
        first_time,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track() -> SyncTrack {
        SyncTrack {
            sample_rate: 48_000,
            markers: (0..4)
                .map(|index| Marker {
                    sample: index * 24_000,
                    position_48: index * ROWS_PER_BEAT,
                    selected: false,
                    locked: false,
                    bpm_change: false,
                })
                .collect(),
            stops: Vec::new(),
            delays: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            saved_clock: 0,
            drag_snapshot: None,
            applied_row_shifts: Vec::new(),
            timing: OnceLock::new(),
            history_clock: 0,
            authored: AuthoredTiming::default(),
        }
    }

    #[test]
    fn collapse_rows_for_pause_removes_the_interval_and_shifts_later_beats() {
        let mut track = track();
        let delta = track.collapse_rows_for_pause(
            track.markers[1].sample,
            track.markers[2].sample,
            ROWS_PER_BEAT,
            ROWS_PER_BEAT * 2,
        );
        assert_eq!(delta, ROWS_PER_BEAT);
        assert_eq!(
            track
                .markers
                .iter()
                .map(|marker| marker.position_48)
                .collect::<Vec<_>>(),
            vec![0, ROWS_PER_BEAT, ROWS_PER_BEAT * 2]
        );
    }

    #[test]
    fn collapse_rows_for_pause_drops_tail_subbeats_before_shift() {
        let mut track = track();
        track.markers.push(Marker {
            sample: 50_000,
            position_48: ROWS_PER_BEAT * 2 + 4,
            selected: false,
            locked: false,
            bpm_change: false,
        });
        track.markers.sort_by_key(|marker| (marker.position_48, marker.sample));
        let delta = track.collapse_rows_for_pause(
            track.markers[1].sample,
            track.markers[2].sample,
            ROWS_PER_BEAT,
            ROWS_PER_BEAT * 2,
        );
        assert_eq!(delta, ROWS_PER_BEAT);
        let begin_row = ROWS_PER_BEAT;
        let end_row = ROWS_PER_BEAT * 2;
        assert!(
            track
                .markers
                .iter()
                .all(|marker| marker.position_48 <= begin_row
                    || marker.position_48 > end_row
                    || !marker.is_subbeat()),
            "subbeats must not remain in the collapsed tail band"
        );
        for pair in track.markers.windows(2) {
            assert!(pair[0].position_48 < pair[1].position_48);
            assert!(pair[0].sample < pair[1].sample);
        }
    }

    #[test]
    fn expand_rows_for_pause_reopens_a_collapsed_interval() {
        let mut track = track();
        let delta = track.collapse_rows_for_pause(
            track.markers[1].sample,
            track.markers[2].sample,
            ROWS_PER_BEAT,
            ROWS_PER_BEAT * 2,
        );
        assert_eq!(delta, ROWS_PER_BEAT);
        assert_eq!(
            track
                .markers
                .iter()
                .map(|marker| marker.position_48)
                .collect::<Vec<_>>(),
            vec![0, ROWS_PER_BEAT, ROWS_PER_BEAT * 2]
        );
        let start = 24_000;
        let end = 48_000;
        let expanded = track.expand_rows_for_pause(
            start,
            end,
            ROWS_PER_BEAT,
            ROWS_PER_BEAT * 2,
        );
        assert_eq!(expanded, ROWS_PER_BEAT);
        assert_eq!(
            track
                .markers
                .iter()
                .map(|marker| marker.position_48)
                .collect::<Vec<_>>(),
            vec![0, ROWS_PER_BEAT, ROWS_PER_BEAT * 2, ROWS_PER_BEAT * 3]
        );
        for pair in track.markers.windows(2) {
            assert!(pair[0].position_48 < pair[1].position_48);
            assert!(pair[0].sample < pair[1].sample);
        }
    }

    #[test]
    fn half_beat_pause_keeps_later_beats_whole() {
        let mut track = track();
        let begin = ROWS_PER_BEAT;
        let end = ROWS_PER_BEAT + ROWS_PER_BEAT / 2;
        let start_sample = track.sample_at_position(begin as f64);
        let end_sample = track.sample_at_position(end as f64);
        let collapsed = track.collapse_rows_for_pause(start_sample, end_sample, begin, end);
        track.replace_stops(vec![StopSegment {
            row: begin,
            seconds: (end_sample - start_sample) as f64 / track.sample_rate as f64,
            collapsed_rows: collapsed,
        }]);
        let last = track.markers.last().unwrap().position_48;
        assert!(last > end);
        assert_ne!(last.rem_euclid(ROWS_PER_BEAT), 0);
        assert_eq!(track.first_beat_position(), Some(0));
        assert_eq!(track.last_beat_position(), Some(last));
    }

    fn collapse_rows_for_pause_with_stop_still_maps_later_beats() {
        let mut track = track();
        track.markers.push(Marker {
            sample: 50_000,
            position_48: ROWS_PER_BEAT * 2 + 4,
            selected: false,
            locked: false,
            bpm_change: false,
        });
        track.markers.sort_by_key(|marker| (marker.position_48, marker.sample));
        let start = track.markers[1].sample;
        let end = track.markers[2].sample;
        track.collapse_rows_for_pause(start, end, ROWS_PER_BEAT, ROWS_PER_BEAT * 2);
        let pause_seconds = (end - start) as f64 / track.sample_rate as f64;
        track.replace_stops(vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: pause_seconds,
            collapsed_rows: 0,
        }]);
        let after_row = ROWS_PER_BEAT * 2;
        let sample = track.sample_at_position(after_row as f64);
        assert!(sample > end);
        assert_eq!(track.position_at_sample(sample).round() as i64, after_row);
        assert_eq!(track.last_beat_position(), Some(after_row));
    }

    #[test]
    fn derives_bpm_from_neighboring_markers() {
        let track = track();
        assert_eq!(track.bpm_at_sample(12_000), 120.0);
    }

    #[test]
    fn leading_silence_shifts_beats_without_changing_bpm() {
        let mut track = track();
        let beat = ROWS_PER_BEAT as f64;
        let before = track.sample_at_position(beat);
        track.shift_all_samples(48_000);
        assert_eq!(track.sample_at_position(0.0), 48_000);
        assert_eq!(track.sample_at_position(beat), before + 48_000);
        assert_eq!(track.bpm_at_sample(48_000 + 12_000), 120.0);
        assert!(track.undo.is_empty());
    }

    #[test]
    fn subbeat_insertion_preserves_parent_bpm() {
        let mut track = track();
        let index = track.insert_subbeat(6_000).unwrap();
        assert_eq!(track.markers[index].position_48, 12);
        assert_eq!(
            track.bpm_between(&track.markers[0], &track.markers[1]),
            120.0
        );
        assert_eq!(
            track.bpm_between(&track.markers[1], &track.markers[2]),
            120.0
        );
    }

    #[test]
    fn insert_subbeat_works_when_cursor_is_on_a_quarter_beat() {
        let mut track = track();
        let index = track.insert_subbeat(track.markers[0].sample).unwrap();
        assert!(track.markers[index].is_subbeat());
        assert_eq!(track.markers[index].position_48, 1);
    }

    #[test]
    fn a_beat_holds_several_subbeats() {
        let mut track = track();
        let beat = track.markers[1].sample - track.markers[0].sample;
        let start = track.markers[0].sample;
        for quarter in 1..4 {
            let index = track.insert_subbeat(start + beat * quarter / 4).unwrap();
            assert_eq!(track.markers[index].position_48, quarter * 12);
        }
        assert_eq!(track.markers.iter().filter(|m| m.is_subbeat()).count(), 3);
        for pair in track.markers.windows(2).take(4) {
            assert!((track.bpm_between(&pair[0], &pair[1]) - 120.0).abs() < 0.001);
        }
        assert!(track.insert_subbeat(start + beat / 4).is_none());
        let triplet = track.insert_subbeat(start + beat / 3).unwrap();
        assert_eq!(track.markers[triplet].position_48, 16);
    }

    #[test]
    fn fraction_edit_cannot_cross_a_neighbouring_subbeat() {
        let mut track = track();
        let beat = track.markers[1].sample - track.markers[0].sample;
        let start = track.markers[0].sample;
        let first = track.insert_subbeat(start + beat / 4).unwrap();
        track.insert_subbeat(start + beat / 2).unwrap();
        assert!(!track.set_subbeat_fraction(first, 30));
        assert_eq!(track.markers[first].position_48, 12);
        assert!(track.set_subbeat_fraction(first, 16));
        assert_eq!(track.markers[first].position_48, 16);
        assert!((track.bpm_between(&track.markers[0], &track.markers[1]) - 160.0).abs() < 0.001);
    }

    #[test]
    fn fraction_edit_changes_only_touching_segments() {
        let mut track = track();
        let index = track.insert_subbeat(6_000).unwrap();
        track.set_subbeat_fraction(index, 24);
        assert_eq!(
            track.bpm_between(&track.markers[0], &track.markers[1]),
            240.0
        );
        assert!((track.bpm_between(&track.markers[1], &track.markers[2]) - 80.0).abs() < 0.001);
        assert_eq!(
            track.bpm_between(&track.markers[2], &track.markers[3]),
            120.0
        );
    }

    #[test]
    fn multi_drag_preserves_internal_bpm_and_undo() {
        let mut track = track();
        track.markers[1].selected = true;
        track.markers[2].selected = true;
        track.move_selected(1_000);
        assert_eq!(track.markers[2].sample - track.markers[1].sample, 24_000);
        assert!(track.undo());
        assert_eq!(track.markers[1].sample, 24_000);
        assert!(track.redo());
        assert_eq!(track.markers[1].sample, 25_000);
    }

    #[test]
    fn dragging_a_beat_and_sub_beat_past_a_fixed_beat_keeps_their_gaps() {
        let mut track = track();
        track.markers.insert(
            3,
            Marker {
                sample: 60_000,
                position_48: 2 * ROWS_PER_BEAT + ROWS_PER_BEAT / 2,
                selected: true,
                locked: false,
                bpm_change: false,
            },
        );
        track.markers[2].selected = true;
        track.markers[4].selected = true;
        let gaps = |track: &SyncTrack| {
            [
                track.markers[3].sample - track.markers[2].sample,
                track.markers[4].sample - track.markers[3].sample,
            ]
        };
        let before = gaps(&track);
        track.begin_marker_drag();
        for target in [40_000, 30_000, 20_000, 10_000, 0] {
            let current = track.markers[2].sample;
            track.move_selected(target - current);
            assert_eq!(gaps(&track), before);
        }
        track.end_marker_drag();
        assert_eq!(track.markers[2].sample, track.markers[1].sample + 1);
        assert_eq!(track.markers[0].sample, 0);
        assert_eq!(track.markers[1].sample, 24_000);
        let positions: Vec<i64> = track.markers.iter().map(|marker| marker.position_48).collect();
        assert_eq!(positions, [0, 48, 96, 120, 144]);
        assert!(track.undo());
        assert_eq!(track.markers[2].sample, 48_000);
        assert_eq!(gaps(&track), before);
    }

    #[test]
    fn pointer_drag_creates_one_undo_step() {
        let mut track = track();
        track.markers[1].selected = true;
        track.begin_marker_drag();
        track.move_selected(700);
        track.move_selected(900);
        track.end_marker_drag();
        assert_eq!(track.markers[1].sample, 25_600);

        assert!(track.undo());
        assert_eq!(track.markers[1].sample, 24_000);
        assert!(!track.undo());
    }

    #[test]
    fn dragged_beat_tracks_the_pointer_sample() {
        let mut track = track();
        track.markers[1].selected = true;
        track.begin_marker_drag();
        let grab_offset = 150;
        for pointer_sample in [24_150, 27_000, 32_500, 29_000] {
            let current = track.markers[1].sample;
            let target = pointer_sample - grab_offset;
            track.move_selected(target - current);
            assert_eq!(track.markers[1].sample, target);
        }
        track.end_marker_drag();
        assert_eq!(track.markers[1].sample, 28_850);
        assert!(track.undo());
        assert_eq!(track.markers[1].sample, 24_000);
    }

    #[test]
    fn first_beat_sample_is_the_earliest_whole_beat() {
        let empty = SyncTrack::new(44_100);
        assert_eq!(empty.first_beat_sample(), None);
        assert_eq!(empty.first_beat_position(), None);
        assert_eq!(empty.last_beat_sample(), None);
        assert_eq!(empty.last_beat_position(), None);

        let mut track = SyncTrack::new(44_100);
        track.markers = vec![
            Marker {
                sample: 8_000,
                position_48: 24,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 12_000,
                position_48: 0,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 36_000,
                position_48: ROWS_PER_BEAT,
                selected: false,
                locked: false,
                bpm_change: false,
            },
        ];
        assert_eq!(track.first_beat_sample(), Some(12_000));
        assert_eq!(track.first_beat_position(), Some(0));
        assert_eq!(track.last_beat_sample(), Some(36_000));
        assert_eq!(track.last_beat_position(), Some(ROWS_PER_BEAT));
        track.markers.remove(0);
        assert_eq!(track.first_beat_sample(), Some(12_000));
        assert_eq!(track.first_beat_position(), Some(0));
        assert_eq!(track.last_beat_position(), Some(ROWS_PER_BEAT));
    }

    #[test]
    fn sample_range_selects_beats_and_subbeats_inside_it() {
        let mut track = SyncTrack::new(44_100);
        track.markers = vec![
            Marker {
                sample: 1_000,
                position_48: 0,
                selected: true,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 8_000,
                position_48: 24,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 12_000,
                position_48: ROWS_PER_BEAT,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 36_000,
                position_48: ROWS_PER_BEAT * 2,
                selected: false,
                locked: false,
                bpm_change: false,
            },
        ];
        track.select_sample_range(12_000, 8_000, false);
        let selected: Vec<i64> = track
            .markers
            .iter()
            .filter(|marker| marker.selected)
            .map(|marker| marker.sample)
            .collect();
        assert_eq!(selected, vec![8_000, 12_000]);
    }

    #[test]
    fn fractional_sample_range_excludes_the_neighbouring_whole_sample() {
        let mut track = SyncTrack::new(44_100);
        track.markers = vec![
            Marker {
                sample: 100,
                position_48: 0,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 101,
                position_48: 24,
                selected: false,
                locked: false,
                bpm_change: false,
            },
            Marker {
                sample: 102,
                position_48: ROWS_PER_BEAT,
                selected: false,
                locked: false,
                bpm_change: false,
            },
        ];
        track.select_sample_range_f64(101.4, 100.6, false);
        let selected: Vec<i64> = track
            .markers
            .iter()
            .filter(|marker| marker.selected)
            .map(|marker| marker.sample)
            .collect();
        assert_eq!(selected, vec![101]);
    }

    #[test]
    fn selected_beat_bpm_ignores_a_cursor_in_another_region() {
        let mut track = track();
        track.markers[3].sample = 96_000;
        track.markers[2].selected = true;
        let at_cursor = track.bpm_at_sample(0);
        let at_selection = track.first_bpm_in_region(0);
        assert!(at_selection < at_cursor);
        assert!((at_selection - 60.0).abs() < 0.01);
    }

    #[test]
    fn grow_anchors_first_marker() {
        let mut track = track();
        track.markers[1].selected = true;
        track.grow_region(0, 60.0);
        assert_eq!(track.markers[1].sample, 24_000);
        assert_eq!(track.markers[2].sample, 72_000);
    }

    #[test]
    fn grow_moves_the_following_beats_with_the_region_end() {
        // Markers at 0, 24_000, 48_000, 72_000 (120 BPM). Grow the region
        // between the first two selected beats to 60 BPM: the end beat moves
        // 24_000 samples later and every later beat keeps its distance to it.
        let mut grown = track();
        grown.markers[0].selected = true;
        grown.markers[1].selected = true;
        assert!(grown.grow_region(0, 60.0));
        let samples: Vec<i64> = grown.markers.iter().map(|marker| marker.sample).collect();
        assert_eq!(samples, vec![0, 48_000, 72_000, 96_000]);

        // Pulling works the same way, and locked beats behind the region stay.
        let mut pulled = track();
        pulled.markers[0].selected = true;
        pulled.markers[1].selected = true;
        pulled.markers[3].locked = true;
        assert!(pulled.grow_region(0, 240.0));
        let samples: Vec<i64> = pulled.markers.iter().map(|marker| marker.sample).collect();
        assert_eq!(samples, vec![0, 12_000, 36_000, 72_000]);
    }

    #[test]
    fn insertion_mode_keeps_anchors() {
        let mut track = track();
        track.markers[0].selected = true;
        track.markers[2].selected = true;
        assert_eq!(track.autofill_between_selected(1), 1);
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.sample == 24_000 && marker.position_48 == 48));
    }

    #[test]
    fn pin_position_inserts_a_marker_and_keeps_the_sample_mapping() {
        let mut track = track();
        let sample_at_26 = track.sample_at_position(26.0);
        assert!(track.pin_position_at_sample(sample_at_26, 24));
        assert_eq!(track.markers.len(), 5);
        assert_eq!(track.sample_at_position(24.0), sample_at_26);
        assert!(track
            .timing_segments()
            .iter()
            .any(|segment| segment.row == 24));
        // Pinning an existing marker's sample moves that marker.
        assert!(track.pin_position_at_sample(24_000, 50));
        assert_eq!(track.markers[2].position_48, 50);
        // Ordering violations are refused and leave the track untouched.
        let before = track.markers.clone();
        assert!(!track.pin_position_at_sample(sample_at_26, 60));
        assert!(!track.pin_position_at_sample(30_000, 10));
        assert!(!track.pin_position_at_sample(-5, 10));
        assert_eq!(track.markers, before);
    }

    #[test]
    fn remove_and_shift_markers_keep_the_rest_in_place() {
        let mut track = track();
        assert_eq!(track.remove_markers_between(0, 96), 1);
        assert_eq!(track.markers.len(), 3);
        assert_eq!(track.markers[1].position_48, 96);
        track.shift_positions_from(96, ROWS_PER_BEAT);
        assert_eq!(track.markers[1].position_48, 144);
        assert_eq!(track.markers[2].position_48, 192);
        assert_eq!(track.markers[1].sample, 48_000);
        assert!(!track.has_edits_since_baseline());
        let snapshot = track.markers.clone();
        track.replace_markers(Vec::new());
        assert!(track.markers.is_empty());
        track.replace_markers(snapshot.clone());
        assert_eq!(track.markers, snapshot);
    }

    #[test]
    fn insert_beat_before_the_first_shifts_later_beats_forward() {
        let mut track = SyncTrack::new(44_100);
        assert!(track.insert_beat(20_000).is_empty());
        assert_eq!(track.first_beat_position(), Some(0));
        let shifts = track.insert_beat(1_000);
        assert_eq!(shifts, vec![(0, ROWS_PER_BEAT)]);
        assert_eq!(track.first_beat_position(), Some(0));
        assert_eq!(track.first_beat_sample(), Some(1_000));
        assert_eq!(track.markers[1].sample, 20_000);
        assert_eq!(track.markers[1].position_48, ROWS_PER_BEAT);

        let prepended = track.prepend_beat();
        assert_eq!(prepended, vec![(0, ROWS_PER_BEAT)]);
        assert_eq!(track.markers[0].position_48, 0);
        assert_eq!(track.markers[1].position_48, ROWS_PER_BEAT);
        assert_eq!(track.markers[2].position_48, ROWS_PER_BEAT * 2);
        assert_eq!(track.markers[2].sample, 20_000);
    }

    #[test]
    fn insert_beat_adds_a_marker_without_moving_neighbors() {
        let mut track = track();
        let next_sample = track.markers[1].sample;
        let shift = track.insert_beat(12_000);
        assert_eq!(shift, vec![(ROWS_PER_BEAT, ROWS_PER_BEAT)]);
        assert_eq!(track.markers.len(), 5);
        assert_eq!(track.markers[1].sample, 12_000);
        assert_eq!(track.markers[1].position_48, ROWS_PER_BEAT);
        assert_eq!(track.markers[2].sample, next_sample);
        assert_eq!(track.markers[2].position_48, ROWS_PER_BEAT * 2);
    }

    #[test]
    fn insert_beat_near_the_next_marker_does_not_reposition_it() {
        let mut track = track();
        let next_sample = track.markers[1].sample;
        track.insert_beat(20_000);
        assert_eq!(track.markers.len(), 5);
        assert!(track.markers.iter().any(|marker| marker.sample == 20_000));
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.sample == next_sample));
    }

    #[test]
    fn insert_beat_does_not_select_the_new_marker() {
        let mut track = track();
        track.markers[0].selected = true;
        track.insert_beat(12_000);
        let inserted = track
            .markers
            .iter()
            .find(|marker| marker.sample == 12_000)
            .expect("inserted beat");
        assert!(!inserted.selected);
        assert!(track.markers[0].selected);
    }

    #[test]
    fn delete_beat_collapses_positions_and_shifts_rows_back() {
        let mut track = track();
        track.markers[1].selected = true;
        let shifts = track.delete_selected();
        assert_eq!(shifts, vec![(ROWS_PER_BEAT, -ROWS_PER_BEAT)]);
        assert_eq!(track.markers.len(), 3);
        assert_eq!(track.markers[1].position_48, ROWS_PER_BEAT);
        assert_eq!(track.markers[2].position_48, ROWS_PER_BEAT * 2);
    }

    #[test]
    fn single_bpm_mode_applies_bpm_and_sm_offset() {
        let mut track = track();
        track.markers[0].selected = true;
        track.autofill_single_bpm(120.0, -0.25, 60_000);
        assert_eq!(track.markers[0].sample, 12_000);
        assert_eq!(track.markers[0].position_48, 0);
        assert_eq!(track.markers[1].sample, 36_000);
        assert_eq!(track.bpm_at_sample(24_000), 120.0);
        assert_eq!(
            track.markers.last().map(|marker| marker.sample),
            Some(60_000)
        );
        assert!(track.markers.iter().all(|marker| !marker.selected));
    }

    #[test]
    fn apply_to_song_strips_or_keeps_redundant_same_bpm_markers() {
        let track = track();
        let redundant = vec![
            BpmSegment { row: 0, bpm: 120.0 },
            BpmSegment {
                row: 96,
                bpm: 120.0,
            },
        ];

        let mut song = Song {
            bpms: redundant.clone(),
            ..Song::default()
        };
        track.apply_to_song(&mut song, true);
        assert_eq!(song.bpms, vec![BpmSegment { row: 0, bpm: 120.0 }]);

        song.bpms = redundant;
        track.apply_to_song(&mut song, false);
        assert_eq!(
            song.bpms,
            vec![
                BpmSegment { row: 0, bpm: 120.0 },
                BpmSegment {
                    row: 96,
                    bpm: 120.0,
                },
            ]
        );
    }

    #[test]
    fn apply_to_song_keeps_markers_when_tempo_actually_changes() {
        let track = SyncTrack {
            sample_rate: 48_000,
            markers: vec![
                Marker {
                    sample: 0,
                    position_48: 0,
                    selected: false,
                    locked: false,
                    bpm_change: false,
                },
                Marker {
                    sample: 14_400,
                    position_48: ROWS_PER_BEAT,
                    selected: false,
                    locked: false,
                    bpm_change: false,
                },
                Marker {
                    sample: 38_400,
                    position_48: ROWS_PER_BEAT * 2,
                    selected: false,
                    locked: false,
                    bpm_change: false,
                },
                Marker {
                    sample: 62_400,
                    position_48: ROWS_PER_BEAT * 3,
                    selected: false,
                    locked: false,
                    bpm_change: false,
                },
            ],
            stops: Vec::new(),
            delays: Vec::new(),
            undo: Vec::new(),
            redo: Vec::new(),
            saved_clock: 0,
            drag_snapshot: None,
            applied_row_shifts: Vec::new(),
            timing: OnceLock::new(),
            history_clock: 0,
            authored: AuthoredTiming::default(),
        };
        let mut song = Song {
            bpms: vec![
                BpmSegment { row: 0, bpm: 200.0 },
                BpmSegment {
                    row: ROWS_PER_BEAT,
                    bpm: 120.0,
                },
                BpmSegment {
                    row: ROWS_PER_BEAT * 2,
                    bpm: 120.0,
                },
            ],
            ..Song::default()
        };
        track.apply_to_song(&mut song, true);
        assert_eq!(
            song.bpms,
            vec![
                BpmSegment { row: 0, bpm: 200.0 },
                BpmSegment {
                    row: ROWS_PER_BEAT,
                    bpm: 120.0,
                },
            ]
        );
        song.bpms.push(BpmSegment {
            row: ROWS_PER_BEAT * 2,
            bpm: 120.0,
        });
        track.apply_to_song(&mut song, false);
        assert_eq!(
            song.bpms,
            vec![
                BpmSegment { row: 0, bpm: 200.0 },
                BpmSegment {
                    row: ROWS_PER_BEAT,
                    bpm: 120.0,
                },
                BpmSegment {
                    row: ROWS_PER_BEAT * 2,
                    bpm: 120.0,
                },
            ]
        );
    }

    #[test]
    fn undo_to_baseline_clears_edit_history_flag() {
        let mut track = SyncTrack::new(44_100);
        assert!(!track.has_edits_since_baseline());
        track.append_beat();
        assert!(track.has_edits_since_baseline());
        assert!(track.undo());
        assert!(!track.has_edits_since_baseline());
        track.append_beat();
        track.mark_saved();
        assert!(!track.has_edits_since_baseline());
        assert!(track.undo());
        assert!(track.has_edits_since_baseline());
        assert!(track.redo());
        assert!(!track.has_edits_since_baseline());
    }

    #[test]
    fn position_and_sample_round_trip_within_a_segment() {
        let track = track();
        for position in [0.0, 12.0, 24.0, 36.0, 48.0, 72.0] {
            let sample = track.sample_at_position(position);
            let back = track.position_at_sample(sample);
            assert!(
                (back - position).abs() < 0.5,
                "position {position} -> sample {sample} -> {back}"
            );
        }
    }

    #[test]
    fn marker_indices_in_sample_range_match_linear_scan() {
        let mut track = SyncTrack::new(48_000);
        for index in 0..2_000 {
            track.markers.push(Marker {
                sample: index * 50,
                position_48: index * ROWS_PER_BEAT,
                selected: false,
                locked: false,
                bpm_change: false,
            });
        }
        track.sort_and_validate();
        for start in [0, 12_345, 50_000, 99_000] {
            for span in [1, 500, 4_000] {
                let end = start + span;
                let (first, last) = track.marker_indices_in_sample_range(start, end);
                let (lo, hi) = (start.min(end), start.max(end));
                let expected_first = track.markers.partition_point(|marker| marker.sample < lo);
                let expected_last = track.markers.partition_point(|marker| marker.sample <= hi);
                assert_eq!(first, expected_first);
                assert_eq!(last, expected_last);
            }
        }
    }

    #[test]
    fn timing_segments_emit_subbeat_row_when_tempo_changes() {
        let mut track = track();
        let index = track.insert_subbeat(6_000).unwrap();
        track.set_subbeat_fraction(index, 24);
        let segments = track.timing_segments();
        assert_eq!(segments.len(), 3);
        assert_eq!(segments[0].row, 0);
        assert!((segments[0].bpm - 240.0).abs() < 0.01);
        assert_eq!(segments[1].row, 24);
        assert!((segments[1].bpm - 80.0).abs() < 0.01);
        assert_eq!(segments[2].row, ROWS_PER_BEAT);
        assert!((segments[2].bpm - 120.0).abs() < 0.01);
    }

    #[test]
    fn insert_marker_at_row_keeps_neighbor_samples() {
        let mut track = track();
        let before: Vec<(i64, i64)> = track
            .markers
            .iter()
            .map(|marker| (marker.position_48, marker.sample))
            .collect();
        assert!(track.insert_marker_at_row(24));
        assert!(track.markers.iter().any(|marker| marker.position_48 == 24));
        for (row, sample) in before {
            let marker = track
                .markers
                .iter()
                .find(|marker| marker.position_48 == row)
                .unwrap();
            assert_eq!(marker.sample, sample);
        }
        let segments = track.timing_segments();
        assert_eq!(segments.len(), 1);
        assert!((segments[0].bpm - 120.0).abs() < 0.01);
    }

    #[test]
    fn set_bpm_from_row_retimes_until_the_next_change() {
        let mut track = track();
        let later_before = track.markers.last().unwrap().sample;
        assert!(track.set_bpm_from_row(ROWS_PER_BEAT, 60.0));
        let segments = track.timing_segments();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[0].row, 0);
        assert!((segments[0].bpm - 120.0).abs() < 0.05);
        assert_eq!(segments[1].row, ROWS_PER_BEAT);
        assert!((segments[1].bpm - 60.0).abs() < 0.05);
        let change = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT)
            .unwrap();
        assert_eq!(change.sample, 24_000);
        let later = track.markers.last().unwrap();
        assert!(later.sample > later_before);
        assert!(track.remove_bpm_change_at_row(ROWS_PER_BEAT));
        let restored = track.timing_segments();
        assert_eq!(restored.len(), 1);
        assert!((restored[0].bpm - 120.0).abs() < 0.05);
        assert!(!track.remove_bpm_change_at_row(0));
    }

    #[test]
    fn moving_a_bpm_change_drops_subbeats_that_are_no_longer_needed() {
        let mut track = track();
        assert!(track.set_bpm_from_row(ROWS_PER_BEAT, 60.0));
        assert!(track.move_bpm_change(ROWS_PER_BEAT, ROWS_PER_BEAT + 12));
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.position_48 == ROWS_PER_BEAT + 12 && marker.is_subbeat()));

        assert!(track.move_bpm_change(ROWS_PER_BEAT + 12, ROWS_PER_BEAT + 20));
        assert!(!track
            .markers
            .iter()
            .any(|marker| marker.position_48 == ROWS_PER_BEAT + 12));
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.position_48 == ROWS_PER_BEAT + 20 && marker.is_subbeat()));

        assert!(track.move_bpm_change(ROWS_PER_BEAT + 20, ROWS_PER_BEAT * 2));
        assert!(track.markers.iter().all(|marker| !marker.is_subbeat()));
        let segments = track.timing_segments();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[1].row, ROWS_PER_BEAT * 2);
        assert!((segments[1].bpm - 60.0).abs() < 0.05);
    }

    #[test]
    fn deleting_a_bpm_change_on_a_subbeat_removes_that_subbeat() {
        let mut track = track();
        assert!(track.set_bpm_from_row(ROWS_PER_BEAT + 16, 90.0));
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.position_48 == ROWS_PER_BEAT + 16));
        assert!(track.remove_bpm_change_at_row(ROWS_PER_BEAT + 16));
        assert!(track.markers.iter().all(|marker| !marker.is_subbeat()));
        let segments = track.timing_segments();
        assert_eq!(segments.len(), 1);
        assert!((segments[0].bpm - 120.0).abs() < 0.05);
    }

    #[test]
    fn moving_a_bpm_change_keeps_a_locked_subbeat() {
        let mut track = track();
        assert!(track.set_bpm_from_row(ROWS_PER_BEAT + 12, 90.0));
        let index = track
            .markers
            .iter()
            .position(|marker| marker.position_48 == ROWS_PER_BEAT + 12)
            .unwrap();
        track.markers[index].locked = true;
        assert!(track.move_bpm_change(ROWS_PER_BEAT + 12, ROWS_PER_BEAT * 2));
        assert!(track.markers.iter().any(|marker| {
            marker.position_48 == ROWS_PER_BEAT + 12 && marker.locked && marker.is_subbeat()
        }));
    }

    #[test]
    fn moving_a_bpm_change_retimes_beats_until_the_next_change() {
        let mut track = track();
        assert!(track.set_bpm_from_row(ROWS_PER_BEAT, 60.0));
        let original_sample = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT)
            .unwrap()
            .sample;
        assert!(track.move_bpm_change(ROWS_PER_BEAT, ROWS_PER_BEAT - 12));
        let moved_sample = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT)
            .unwrap()
            .sample;
        assert_ne!(moved_sample, original_sample);
        let segments = track.timing_segments();
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[1].row, ROWS_PER_BEAT - 12);
        assert!((segments[1].bpm - 60.0).abs() < 0.05);
        assert!(!segments.iter().any(|segment| segment.row == ROWS_PER_BEAT));
    }

    #[test]
    fn moving_a_real_bpm_change_does_not_leave_a_marker_on_the_old_beat() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 170.0 }];
        let mut track = SyncTrack::from_song(&song, 44_100, 44_100 * 8);
        let change_row = ROWS_PER_BEAT * 2;
        assert!(track.set_bpm_from_row(change_row, 160.0));
        let dest = change_row + 8;
        assert!(track.move_bpm_change(change_row, dest));
        let segments = track.timing_segments();
        assert!(segments.iter().any(|segment| segment.row == dest));
        assert!(!segments.iter().any(|segment| segment.row == change_row));
        let dest_marker = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == dest)
            .unwrap();
        let later = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == change_row + ROWS_PER_BEAT)
            .unwrap();
        assert!((track.bpm_between(dest_marker, later) - 160.0).abs() < 0.05);
        assert!(track.move_bpm_change(dest, dest + 4));
        let after_second = track.timing_segments();
        assert!(after_second.iter().any(|segment| segment.row == dest + 4));
        assert!(!after_second.iter().any(|segment| segment.row == dest));
        assert!(!after_second.iter().any(|segment| segment.row == change_row));
    }

    #[test]
    fn be_your_star_keeps_displayed_bpm_changes() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment {
            row: 0,
            bpm: 169.999999,
        }];
        song.offset_seconds = -0.225986;
        let track = SyncTrack::from_song(&song, 44_100, 44_100 * 200);
        let segments = track.timing_segments();
        assert!(
            segments.len() > 1,
            "Be Your Star should keep later displayed BPM changes: {segments:?}"
        );
        assert_eq!(segments[0].row, 0);
        assert!((segments[0].bpm - 169.997).abs() < 0.001, "{segments:?}");
        let later = segments
            .iter()
            .find(|segment| segment.row == ROWS_PER_BEAT)
            .expect("row 48 is a displayed BPM change on Be Your Star");
        assert!((later.bpm - 170.008).abs() < 0.001, "{later:?}");
    }

    #[test]
    fn moving_a_rounded_bpm_marker_does_not_keep_the_old_beat_pinned() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 170.0 }];
        let mut track = SyncTrack::from_song(&song, 44_100, 44_100 * 8);
        let segments = track.timing_segments();
        let last_row = track.markers.last().unwrap().position_48;
        let change = segments
            .iter()
            .copied()
            .find(|segment| segment.row > 0 && segment.row + ROWS_PER_BEAT < last_row)
            .expect("44.1 kHz rounding labels later beats as BPM changes");
        let dest = change.row - 8;
        assert!(track.move_bpm_change(change.row, dest));
        let dest_marker = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == dest)
            .unwrap();
        let old_beat = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == change.row)
            .unwrap();
        let later = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == change.row + ROWS_PER_BEAT)
            .unwrap();
        let kept_to_old = track.bpm_between(dest_marker, old_beat);
        assert!((kept_to_old - change.bpm).abs() < 0.05);
        let next_change = segments
            .iter()
            .copied()
            .find(|segment| segment.row > change.row);
        if let Some(next_change) = next_change {
            assert!(track
                .timing_segments()
                .iter()
                .any(|segment| segment.row == next_change.row));
            if later.position_48 < next_change.row {
                let kept_after_old = track.bpm_between(old_beat, later);
                assert!((kept_after_old - change.bpm).abs() < 0.05);
            }
        }
        assert!(track.move_bpm_change(dest, dest - 4));
        let dest_marker = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == dest - 4)
            .unwrap();
        let old_beat = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == change.row)
            .unwrap();
        assert!((track.bpm_between(dest_marker, old_beat) - change.bpm).abs() < 0.05);
        assert!(!track
            .markers
            .iter()
            .any(|marker| marker.position_48 == dest && marker.is_subbeat()));
        if let Some(next_change) = next_change {
            assert!(track
                .timing_segments()
                .iter()
                .any(|segment| segment.row == next_change.row));
        }
    }

    #[test]
    fn moving_a_bpm_change_by_a_sixteenth_relocates_the_marker() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 170.0 }];
        let mut track = SyncTrack::from_song(&song, 44_100, 44_100 * 8);
        let change_row = ROWS_PER_BEAT * 2;
        assert!(track.set_bpm_from_row(change_row, 160.0));
        let dest = change_row - 12;
        assert!(track.move_bpm_change(change_row, dest));
        let segments = track.timing_segments();
        assert!(
            segments.iter().any(|segment| segment.row == dest),
            "moved change missing: {segments:?}"
        );
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.position_48 == dest && marker.is_subbeat()));
        let dest_marker = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == dest)
            .unwrap();
        let later = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == change_row)
            .unwrap();
        assert!((track.bpm_between(dest_marker, later) - 160.0).abs() < 0.1);
        let dest_segment = segments
            .iter()
            .find(|segment| segment.row == dest)
            .unwrap();
        assert!((dest_segment.bpm - 160.0).abs() < 0.1, "{segments:?}");
    }

    #[test]
    fn moving_a_bpm_change_by_an_eighth_keeps_the_next_change() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 170.0 }];
        let mut track = SyncTrack::from_song(&song, 44_100, 44_100 * 8);
        let before = track.timing_segments();
        let moved = before
            .iter()
            .copied()
            .find(|segment| segment.row == ROWS_PER_BEAT)
            .expect("beat 1 is a displayed BPM change on 44.1 kHz 170 BPM");
        let next = before
            .iter()
            .copied()
            .find(|segment| segment.row == ROWS_PER_BEAT * 2)
            .expect("beat 2 is a displayed BPM change on 44.1 kHz 170 BPM");
        let dest = ROWS_PER_BEAT - ROWS_PER_BEAT / 2;
        assert!(track.move_bpm_change(moved.row, dest));
        assert!(track.set_bpm_from_row(dest, moved.bpm));
        let after = track.timing_segments();
        assert!(
            after.iter().any(|segment| segment.row == dest),
            "moved change missing: {after:?} before {before:?}"
        );
        assert!(
            after.iter().any(|segment| segment.row == next.row),
            "next change disappeared: {after:?} before {before:?}"
        );
        let kept_next = after
            .iter()
            .find(|segment| segment.row == next.row)
            .unwrap();
        assert!((kept_next.bpm - next.bpm).abs() < 0.05);
        assert!(!after.iter().any(|segment| segment.row == moved.row));
    }

    #[test]
    fn deleting_a_subbeat_bpm_change_keeps_the_next_real_change() {
        let mut track = track();
        assert!(track.set_bpm_from_row(ROWS_PER_BEAT * 2, 60.0));
        assert!(track.set_bpm_from_row(ROWS_PER_BEAT + 16, 90.0));
        assert!(track.remove_bpm_change_at_row(ROWS_PER_BEAT + 16));
        assert!(track.markers.iter().all(|marker| !marker.is_subbeat()));
        let segments = track.timing_segments();
        assert_eq!(segments.len(), 2);
        assert!((segments[0].bpm - 120.0).abs() < 0.05);
        assert_eq!(segments[1].row, ROWS_PER_BEAT * 2);
        assert!((segments[1].bpm - 60.0).abs() < 0.05);
    }

    #[test]
    fn apply_to_song_writes_sm_offset_from_gap() {
        let track = track();
        let mut song = Song::default();
        track.apply_to_song(&mut song, true);
        assert!((song.offset_seconds + track.gap_seconds()).abs() < 1e-9);
    }

    fn authored_148_song() -> Song {
        let mut song = Song::default();
        song.offset_seconds = -0.426300;
        song.bpms = vec![BpmSegment {
            row: 0,
            bpm: 148.0,
        }];
        song
    }

    #[test]
    fn rebuilding_sample_markers_nudges_authored_offset_and_bpm() {
        let song = authored_148_song();
        let sample_rate = 48_000;
        let duration = sample_rate as i64 * 70;
        let track = SyncTrack::from_song(&song, sample_rate, duration);
        let mut rebuilt = song.clone();
        track.apply_to_song(&mut rebuilt, true);
        rebuilt.bpms = crate::model::smooth_bpm_oscillations(
            &rebuilt.bpms,
            crate::model::DEFAULT_BPM_OSCILLATION_THRESHOLD,
        );
        assert!(
            (rebuilt.offset_seconds + 0.426292).abs() < 1e-6,
            "sample-quantized offset {:?}",
            rebuilt.offset_seconds
        );
        assert_eq!(rebuilt.bpms.len(), 1);
        assert!(
            (rebuilt.bpms[0].bpm - 148.0).abs() > 1e-6,
            "sample-quantized bpm {:?}",
            rebuilt.bpms[0].bpm
        );
    }

    #[test]
    fn save_keeps_authored_offset_and_bpm_when_markers_still_match() {
        use crate::model::SmDocument;
        use crate::sm::{parse, write};

        let song = authored_148_song();
        let sample_rate = 48_000;
        let duration = sample_rate as i64 * 70;
        let track = SyncTrack::from_song(&song, sample_rate, duration);
        assert!(track.matches_song_timing(&song, duration));

        let mut written = song.clone();
        track.apply_to_song_for_write(&mut written, duration, true);
        written.bpms = crate::model::smooth_bpm_oscillations(
            &written.bpms,
            crate::model::DEFAULT_BPM_OSCILLATION_THRESHOLD,
        );
        written.bpms = crate::model::collapse_duplicate_bpms(&written.bpms);
        assert_eq!(written.offset_seconds, song.offset_seconds);
        assert_eq!(written.bpms, song.bpms);

        let mut document = SmDocument {
            song: written,
            ..Default::default()
        };
        document.tags.push(crate::model::RawTag {
            name: "OFFSET".to_owned(),
            value: String::new(),
        });
        document.tags.push(crate::model::RawTag {
            name: "BPMS".to_owned(),
            value: String::new(),
        });
        document.tags.push(crate::model::RawTag {
            name: "NOTES".to_owned(),
            value: String::new(),
        });
        document.song.charts.push(crate::model::Chart {
            step_type: "dance-single".to_owned(),
            difficulty: crate::model::Difficulty::Beginner,
            meter: 1,
            measure_rows: vec![4],
            ..Default::default()
        });
        let output = write(&document);
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.offset_seconds, song.offset_seconds);
        assert_eq!(reparsed.song.bpms, song.bpms);
        assert!(
            output.contains("#OFFSET:-0.4263;"),
            "authored offset should survive the write: {output}"
        );
        assert!(
            output.contains("#BPMS:0.0=148.0;"),
            "authored BPM should survive the write: {output}"
        );
    }

    #[test]
    fn save_rebuilds_timing_after_markers_move() {
        let song = authored_148_song();
        let sample_rate = 48_000;
        let duration = sample_rate as i64 * 8;
        let mut track = SyncTrack::from_song(&song, sample_rate, duration);
        track.shift_all_samples(24);
        assert!(!track.matches_song_timing(&song, duration));

        let mut written = song.clone();
        track.apply_to_song_for_write(&mut written, duration, true);
        assert_ne!(written.offset_seconds, song.offset_seconds);
        assert!((written.offset_seconds + track.gap_seconds()).abs() < 1e-9);
    }

    fn commit_song_timing(track: &SyncTrack, song: &mut Song, duration: i64) {
        track.apply_to_song_for_commit(song, duration);
        song.stops = track.stops().to_vec();
    }

    fn save_song_timing(track: &SyncTrack, song: &Song, duration: i64) -> Song {
        let mut written = song.clone();
        track.apply_to_song_for_write(&mut written, duration, true);
        written.bpms = crate::model::smooth_bpm_oscillations(
            &written.bpms,
            crate::model::DEFAULT_BPM_OSCILLATION_THRESHOLD,
        );
        track.restore_authored_bpms_if_close(&mut written);
        written.bpms = crate::model::collapse_duplicate_bpms(&written.bpms);
        written
    }

    fn write_sm_timing(song: Song) -> String {
        use crate::model::SmDocument;
        use crate::sm::write;

        let mut document = SmDocument {
            song,
            ..Default::default()
        };
        document.tags.push(crate::model::RawTag {
            name: "OFFSET".to_owned(),
            value: String::new(),
        });
        document.tags.push(crate::model::RawTag {
            name: "BPMS".to_owned(),
            value: String::new(),
        });
        document.tags.push(crate::model::RawTag {
            name: "NOTES".to_owned(),
            value: String::new(),
        });
        document.song.charts.push(crate::model::Chart {
            step_type: "dance-single".to_owned(),
            difficulty: crate::model::Difficulty::Beginner,
            meter: 1,
            measure_rows: vec![4],
            ..Default::default()
        });
        write(&document)
    }

    #[test]
    fn undo_after_bpm_insert_keeps_authored_offset_and_bpm_on_save() {
        let song = authored_148_song();
        let sample_rate = 48_000;
        let duration = sample_rate as i64 * 70;
        let mut track = SyncTrack::from_song(&song, sample_rate, duration);
        let mut committed = song.clone();
        let change_row = ROWS_PER_BEAT * 8;

        assert!(track.set_bpm_from_row(change_row, 160.0));
        commit_song_timing(&track, &mut committed, duration);
        assert!(track.undo());
        commit_song_timing(&track, &mut committed, duration);
        assert!(track.matches_authored_timing(duration));

        let written = save_song_timing(&track, &committed, duration);
        assert_eq!(written.offset_seconds, song.offset_seconds);
        assert_eq!(written.bpms, song.bpms);
        let output = write_sm_timing(written);
        assert!(
            output.contains("#OFFSET:-0.4263;"),
            "undo should keep the authored offset: {output}"
        );
        assert!(
            output.contains("#BPMS:0.0=148.0;"),
            "undo should keep the authored BPM: {output}"
        );
    }

    #[test]
    fn insert_then_remove_bpm_keeps_authored_offset_and_bpm_on_save() {
        let song = authored_148_song();
        let sample_rate = 48_000;
        let duration = sample_rate as i64 * 70;
        let mut track = SyncTrack::from_song(&song, sample_rate, duration);
        let mut committed = song.clone();
        let change_row = ROWS_PER_BEAT * 8;

        assert!(track.set_bpm_from_row(change_row, 160.0));
        commit_song_timing(&track, &mut committed, duration);
        assert!(track.remove_bpm_change_at_row(change_row));
        commit_song_timing(&track, &mut committed, duration);

        let written = save_song_timing(&track, &committed, duration);
        assert_eq!(written.offset_seconds, song.offset_seconds);
        assert_eq!(written.bpms, song.bpms);
        let output = write_sm_timing(written);
        assert!(
            output.contains("#OFFSET:-0.4263;"),
            "reverting the BPM change should keep the authored offset: {output}"
        );
        assert!(
            output.contains("#BPMS:0.0=148.0;"),
            "reverting the BPM change should keep the authored BPM: {output}"
        );
    }

    #[test]
    fn save_rebuilds_bpm_after_a_real_tempo_change() {
        let song = authored_148_song();
        let sample_rate = 48_000;
        let duration = sample_rate as i64 * 70;
        let mut track = SyncTrack::from_song(&song, sample_rate, duration);
        let mut committed = song.clone();

        let change_row = ROWS_PER_BEAT * 8;
        assert!(track.set_bpm_from_row(change_row, 160.0));
        commit_song_timing(&track, &mut committed, duration);
        let written = save_song_timing(&track, &committed, duration);
        assert!(
            written.bpms.iter().any(|segment| segment.row == change_row
                && (segment.bpm - 160.0).abs() < 0.05),
            "a real tempo edit should stay near 160: {:?}",
            written.bpms
        );
        assert_ne!(
            written.bpms, song.bpms,
            "authored 148 must not swallow a 160 edit: {:?}",
            written.bpms
        );
    }

    #[test]
    fn constant_148_sample_jitter_smooths_to_one_marker_bpm() {
        let song = authored_148_song();
        let sample_rate = 48_000;
        let duration = sample_rate as i64 * 70;
        let track = SyncTrack::from_song(&song, sample_rate, duration);
        let raw = track.timing_segments();
        assert!(
            raw.len() > 1,
            "sample rounding should emit oscillating BPM labels: {raw:?}"
        );
        assert!(
            raw.iter().any(|segment| (segment.bpm - 148.0).abs() > 0.001),
            "raw labels should leave 148: {raw:?}"
        );
        let smoothed = crate::model::smooth_bpm_oscillations(
            &raw,
            crate::model::DEFAULT_BPM_OSCILLATION_THRESHOLD,
        );
        assert_eq!(smoothed.len(), 1, "{smoothed:?}");
        assert_eq!(smoothed[0].row, 0);
        assert!(
            (smoothed[0].bpm - 148.0).abs() < 0.001,
            "smoothed marker bpm {:?}",
            smoothed[0].bpm
        );
        let unsmoothed = crate::model::smooth_bpm_oscillations(&raw, 0.0);
        assert_eq!(unsmoothed.len(), raw.len());
    }

    #[test]
    fn unedited_variable_bpm_still_matches_song_timing() {
        let mut song = Song::default();
        song.offset_seconds = -0.125;
        song.bpms = vec![
            BpmSegment {
                row: 0,
                bpm: 120.0,
            },
            BpmSegment {
                row: ROWS_PER_BEAT * 4,
                bpm: 150.0,
            },
        ];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT * 2,
            seconds: 0.5,
            collapsed_rows: 0,
        }];
        let track = SyncTrack::from_song(&song, 44_100, 44_100 * 12);
        assert!(track.matches_song_timing(&song, 44_100 * 12));
        let mut written = song.clone();
        track.apply_to_song_for_write(&mut written, 44_100 * 12, true);
        assert_eq!(written.offset_seconds, song.offset_seconds);
        assert_eq!(written.bpms, song.bpms);
    }

    #[test]
    fn sm_export_preserves_dynamic_bpm_and_subbeat_rows() {
        use crate::model::SmDocument;
        use crate::sm::{parse, write};

        let mut track = track();
        let sub_index = track.insert_subbeat(6_000).unwrap();
        track.set_subbeat_fraction(sub_index, 24);

        let mut song = Song::default();
        track.apply_to_song(&mut song, true);
        let expected_bpms = song.bpms.clone();

        let mut document = SmDocument {
            song,
            ..Default::default()
        };
        document.tags.push(crate::model::RawTag {
            name: "BPMS".to_owned(),
            value: String::new(),
        });
        document.tags.push(crate::model::RawTag {
            name: "OFFSET".to_owned(),
            value: String::new(),
        });
        document.tags.push(crate::model::RawTag {
            name: "NOTES".to_owned(),
            value: String::new(),
        });
        document.song.charts.push(crate::model::Chart {
            step_type: "dance-single".to_owned(),
            difficulty: crate::model::Difficulty::Beginner,
            meter: 1,
            measure_rows: vec![4],
            ..Default::default()
        });

        let output = write(&document);
        let reparsed = parse(&output).unwrap();
        assert!(
            (reparsed.song.offset_seconds + track.gap_seconds()).abs() < 1e-6,
            "offset {:?} gap {:?}",
            reparsed.song.offset_seconds,
            track.gap_seconds()
        );
        assert_eq!(reparsed.song.bpms.len(), expected_bpms.len());
        for (written, expected) in reparsed.song.bpms.iter().zip(expected_bpms.iter()) {
            assert_eq!(written.row, expected.row);
            assert!(
                (written.bpm - expected.bpm).abs() < 0.01,
                "row {} bpm {} vs {}",
                written.row,
                written.bpm,
                expected.bpm
            );
        }
        assert!(
            reparsed.song.bpms.iter().any(|segment| segment.row == 24),
            "subbeat row should appear in #BPMS: {:?}",
            reparsed.song.bpms
        );
        assert!(
            output.contains("0.5="),
            "expected half-beat BPM tag: {output}"
        );
    }

    #[test]
    fn marker_lookup_stays_fast_with_many_markers() {
        let mut track = SyncTrack::new(48_000);
        for index in 0..5_000 {
            track.markers.push(Marker {
                sample: index * 100,
                position_48: index * ROWS_PER_BEAT,
                selected: false,
                locked: false,
                bpm_change: false,
            });
        }
        track.sort_and_validate();
        let start = std::time::Instant::now();
        for sample in 0..200_000 {
            track.position_at_sample(sample % 500_000);
            track.bpm_at_sample(sample % 500_000);
        }
        assert!(
            start.elapsed().as_millis() < 750,
            "sync lookups took {:?}",
            start.elapsed()
        );
    }

    #[test]
    fn from_song_matches_per_beat_time_on_long_variable_bpm() {
        let mut song = Song::default();
        song.offset_seconds = 0.0;
        song.bpms = vec![
            BpmSegment { row: 0, bpm: 140.0 },
            BpmSegment {
                row: ROWS_PER_BEAT * 64,
                bpm: 170.0,
            },
            BpmSegment {
                row: ROWS_PER_BEAT * 256,
                bpm: 128.0,
            },
        ];
        let sample_rate = 44_100;
        let duration = sample_rate as i64 * 180;
        let start = std::time::Instant::now();
        let track = SyncTrack::from_song(&song, sample_rate, duration);
        assert!(
            start.elapsed().as_millis() < 250,
            "from_song took {:?}",
            start.elapsed()
        );
        assert!(track.markers.len() > 200);
        for marker in track.markers.iter().step_by(17) {
            let expected = (time_at_position(&song, marker.position_48, 0.0)
                * f64::from(sample_rate))
            .round() as i64;
            assert_eq!(marker.sample, expected);
        }
        let rows: Vec<i64> = track
            .markers
            .iter()
            .map(|marker| marker.position_48)
            .collect();
        assert!(rows.contains(&0));
        assert!(rows.contains(&(ROWS_PER_BEAT * 64)));
        assert!(rows.contains(&(ROWS_PER_BEAT * 256)));
    }

    #[test]
    fn from_song_stops_at_the_audio_duration() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 120.0 }];
        let short = SyncTrack::from_song(&song, 44_100, 44_100);
        let long = SyncTrack::from_song(&song, 44_100, 44_100 * 8);
        assert!(short.markers.len() < long.markers.len());
        assert!(short.markers.iter().all(|marker| marker.sample <= 44_100));
        let empty = SyncTrack::from_song(&Song::default(), 44_100, 44_100);
        assert!(empty.markers.is_empty());
    }

    #[test]
    fn from_song_keeps_markers_through_warped_chart_time() {
        let mut song = Song::default();
        song.bpms = vec![
            BpmSegment { row: 0, bpm: 120.0 },
            BpmSegment {
                row: ROWS_PER_BEAT * 110,
                bpm: 240.0,
            },
        ];
        song.warps = vec![crate::model::WarpSegment {
            row: ROWS_PER_BEAT * 4,
            length_rows: ROWS_PER_BEAT * 100,
        }];
        let rate = 48_000_i64;
        // 10 s of audio. Beat 104 is 2 s into the song but 52 s into the chart.
        let track = SyncTrack::from_song(&song, rate as u32, rate * 10);
        let rows: Vec<i64> = track.markers.iter().map(|marker| marker.position_48).collect();
        assert!(rows.contains(&(ROWS_PER_BEAT * 110)));
        assert!(rows.contains(&(ROWS_PER_BEAT * 112)));
        let at = |beat: i64| track.sample_at_position((beat * ROWS_PER_BEAT) as f64);
        assert_eq!(at(112) - at(110), rate / 2);
    }

    #[test]
    fn adding_a_warp_extends_markers_so_later_bpm_is_kept() {
        let mut song = Song::default();
        song.bpms = vec![
            BpmSegment { row: 0, bpm: 120.0 },
            BpmSegment {
                row: ROWS_PER_BEAT * 110,
                bpm: 240.0,
            },
        ];
        let rate = 48_000_i64;
        let mut track = SyncTrack::from_song(&song, rate as u32, rate * 10);
        let before = track.markers.len();
        let at = |track: &SyncTrack, beat: i64| track.sample_at_position((beat * ROWS_PER_BEAT) as f64);
        let early = (at(&track, 8), at(&track, 12));

        song.warps = vec![crate::model::WarpSegment {
            row: ROWS_PER_BEAT * 4,
            length_rows: ROWS_PER_BEAT * 100,
        }];
        // Without the extension the tempo past the last marker is extrapolated.
        assert!((track.bpm_at_row(ROWS_PER_BEAT * 111) - 240.0).abs() > 1.0);
        let fresh = SyncTrack::from_song(&song, rate as u32, rate * 10);
        track.extend_from(&fresh);

        assert!(track.markers.len() > before);
        assert_eq!((at(&track, 8), at(&track, 12)), early);
        assert!((track.bpm_at_row(ROWS_PER_BEAT * 8) - 120.0).abs() < 1e-6);
        assert!((track.bpm_at_row(ROWS_PER_BEAT * 111) - 240.0).abs() < 1e-6);
        assert_eq!(at(&track, 112) - at(&track, 110), rate / 2);
    }

    #[test]
    fn from_song_keeps_every_beat_of_a_huge_bpm() {
        let mut song = Song::default();
        song.bpms = vec![
            BpmSegment { row: 0, bpm: 120.0 },
            BpmSegment {
                row: ROWS_PER_BEAT * 4,
                bpm: 10_000_000_000.0,
            },
            BpmSegment {
                row: ROWS_PER_BEAT * 8,
                bpm: 120.0,
            },
        ];
        let rate = 48_000_i64;
        let track = SyncTrack::from_song(&song, rate as u32, rate * 30);
        let at = |beat: i64| track.sample_at_position((beat * ROWS_PER_BEAT) as f64);
        for beat in 4..=8 {
            assert!((at(beat) - rate * 2).abs() <= 4, "beat {beat} at {}", at(beat));
        }
        assert!((at(9) - rate * 5 / 2).abs() <= 4);
    }

    #[test]
    fn stop_that_rounds_past_its_span_keeps_the_huge_bpm() {
        let mut song = Song::default();
        song.bpms = vec![
            BpmSegment { row: 0, bpm: 155.0 },
            BpmSegment { row: ROWS_PER_BEAT * 3 / 4, bpm: 51.666 },
            BpmSegment { row: ROWS_PER_BEAT, bpm: 1.0e10 },
            BpmSegment { row: ROWS_PER_BEAT * 5 / 4, bpm: 155.0 },
        ];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 0.097,
            collapsed_rows: 0,
        }];
        let rate = 44_100_i64;
        let mut track = SyncTrack::from_song(&song, rate as u32, rate * 30);
        let start = track
            .markers
            .iter()
            .position(|marker| marker.position_48 == ROWS_PER_BEAT)
            .unwrap();
        // 0.097 s is 4277.7 samples; the rounded markers sit 4277 apart.
        let end = track.markers[start].sample + 4277;
        track.markers[start + 1].sample = end;
        track.invalidate_timing();
        let pair = (track.markers[start], track.markers[start + 1]);
        assert!(track.bpm_between(&pair.0, &pair.1) > 1.0e5);
        let segments = track.timing_segments();
        let at_stop = segments
            .iter()
            .rev()
            .find(|segment| segment.row <= ROWS_PER_BEAT)
            .unwrap();
        assert!(at_stop.bpm > 1.0e5, "{segments:?}");

        track.markers[start + 1].sample = track.markers[start].sample + 4000;
        track.invalidate_timing();
        let pair = (track.markers[start], track.markers[start + 1]);
        assert_eq!(track.bpm_between(&pair.0, &pair.1), 0.0);
    }

    #[test]
    fn cached_marker_times_follow_timing_edits() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 120.0 }];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            collapsed_rows: 0,
        }];
        let rate = 48_000_i64;
        let mut track = SyncTrack::from_song(&song, rate as u32, rate * 30);
        let row = ROWS_PER_BEAT * 3;
        let before = track.sample_at_position(row as f64);
        assert_eq!(before, rate * 5 / 2);

        track.set_delays(vec![DelaySegment {
            row: ROWS_PER_BEAT * 2,
            seconds: 0.5,
        }]);
        assert_eq!(track.sample_at_position(row as f64), before + rate / 2);

        let held = (ROWS_PER_BEAT * 3 / 2) as f64;
        assert_eq!(track.sample_at_position(held), rate * 7 / 4);
        assert_eq!(track.sample_at_position_ignoring_stop(0, held), rate * 5 / 4);
        assert_eq!(track.sample_at_position(held), rate * 7 / 4);
    }

    #[test]
    fn stops_hold_the_row_then_delay_every_later_row() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 120.0 }];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            collapsed_rows: 0,
        }];
        let rate = 48_000_i64;
        let track = SyncTrack::from_song(&song, rate as u32, rate * 30);
        let at = |row: i64| track.sample_at_position(row as f64);

        assert_eq!(at(0), 0);
        assert_eq!(at(ROWS_PER_BEAT), rate / 2);
        // The stop row itself is not delayed. The next row waits out the hold.
        assert_eq!(
            at(ROWS_PER_BEAT + 1),
            rate / 2 + rate + rate / 2 / ROWS_PER_BEAT
        );
        assert_eq!(at(ROWS_PER_BEAT * 2), rate * 2);
        assert_eq!(
            track.position_at_sample(rate / 2 + rate / 2),
            ROWS_PER_BEAT as f64
        );
        assert!(
            (track.position_at_sample(at(ROWS_PER_BEAT + 1)) - (ROWS_PER_BEAT + 1) as f64).abs()
                < 0.51
        );
        let stop_beat = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT)
            .unwrap();
        let next_beat = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT * 2)
            .unwrap();
        assert!((track.bpm_between(stop_beat, next_beat) - 120.0).abs() < 1.0e-6);
    }

    #[test]
    fn delay_keeps_backward_seeks_earlier_than_the_cursor() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 120.0 }];
        song.delays = vec![DelaySegment {
            row: ROWS_PER_BEAT * 4,
            seconds: 1.0,
        }];
        let rate = 48_000_i64;
        let track = SyncTrack::from_song(&song, rate as u32, rate * 30);
        let at = |row: i64| track.sample_at_position(row as f64);
        let beat = rate / 2;
        assert_eq!(at(ROWS_PER_BEAT * 3), beat * 3);
        assert_eq!(at(ROWS_PER_BEAT * 4), beat * 4 + rate);
        assert_eq!(at(ROWS_PER_BEAT * 5), beat * 5 + rate);
        let after = at(ROWS_PER_BEAT * 5);
        let row = track.position_at_sample(after);
        assert!((row - ROWS_PER_BEAT as f64 * 5.0).abs() < 0.51);
        let previous = track.sample_at_position(row - ROWS_PER_BEAT as f64);
        assert!(previous < after);
        let inside = beat * 4 + rate / 2;
        assert!((track.position_at_sample(inside) - ROWS_PER_BEAT as f64 * 4.0).abs() < 0.51);
    }

    #[test]
    fn stop_between_beats_still_opens_after_that_row() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 120.0 }];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            collapsed_rows: 0,
        }];
        let rate = 48_000_i64;
        // A stop between beats still opens after that row, not smeared across the beat.
        song.stops[0].row = 24;
        let mid = SyncTrack::from_song(&song, rate as u32, rate * 30);
        assert_eq!(mid.sample_at_position(24.0), rate / 4);
        assert_eq!(
            mid.sample_at_position(25.0),
            rate / 4 + rate + rate / 2 / ROWS_PER_BEAT
        );
        assert_eq!(mid.position_at_sample(rate / 4 + rate / 2), 24.0);

        // The beat after a stop can fall outside the audio and still must wait.
        song.stops[0].row = ROWS_PER_BEAT;
        let clipped = SyncTrack::from_song(&song, rate as u32, rate);
        assert_eq!(
            clipped.markers.last().map(|marker| marker.position_48),
            Some(ROWS_PER_BEAT)
        );
        assert_eq!(
            clipped.sample_at_position((ROWS_PER_BEAT + 1) as f64),
            rate / 2 + rate + rate / 2 / ROWS_PER_BEAT
        );
        assert_eq!(
            clipped.position_at_sample(rate / 2 + rate / 2),
            ROWS_PER_BEAT as f64
        );
    }

    #[test]
    fn ignoring_a_stop_maps_through_the_hold() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 120.0 }];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            collapsed_rows: 0,
        }];
        let rate = 48_000_i64;
        let mut track = SyncTrack::from_song(&song, rate as u32, rate * 30);
        let inside = rate / 2 + rate / 2;
        assert_eq!(track.position_at_sample(inside), ROWS_PER_BEAT as f64);
        let ignored = track.position_at_sample_ignoring_stop(0, inside);
        assert!(ignored > ROWS_PER_BEAT as f64);
        assert!(ignored < (ROWS_PER_BEAT * 2) as f64);
        assert_eq!(track.stops()[0].seconds, 1.0);

        let before = track.stops().to_vec();
        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 0.5,
            collapsed_rows: 0,
        }]);
        assert!(track.commit_stops_history(before));
        assert!(track.undo());
        assert_eq!(track.stops()[0].seconds, 1.0);
        assert!(track.redo());
        assert_eq!(track.stops()[0].seconds, 0.5);
    }

    #[test]
    fn bpm_at_sample_ignores_stop_hold_time() {
        let mut track = track();
        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 2.0,
            collapsed_rows: 0,
        }]);
        let bpm_before = track.bpm_between_markers(&track.markers[0], &track.markers[1]);
        assert!((track.bpm_at_sample(30_000) - 120.0).abs() < 1.0e-6);
        let inside = track.sample_at_position(ROWS_PER_BEAT as f64)
            + (2.0 * track.sample_rate as f64).round() as i64 / 2;
        assert!((track.bpm_at_sample(inside) - 120.0).abs() < 1.0e-6);
        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT * 2,
            seconds: 2.0,
            collapsed_rows: 0,
        }]);
        assert!((track.bpm_between_markers(&track.markers[0], &track.markers[1]) - bpm_before).abs()
            < 1.0e-9);
        assert!((track.bpm_at_sample(inside) - 120.0).abs() < 1.0e-6);
    }

    #[test]
    fn moving_pause_shifts_later_row_samples_without_touching_markers() {
        let mut track = track();
        let rate = track.sample_rate as i64;
        let seconds = 2.0;
        let hold = (seconds * rate as f64).round() as i64;
        let later_row = ROWS_PER_BEAT * 2;
        let before = track.sample_at_position(later_row as f64);
        let rows: Vec<_> = track.markers.iter().map(|marker| marker.position_48).collect();
        let count = track.markers.len();
        let bpm = track.bpm_at_sample(12_000);
        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds,
            collapsed_rows: 0,
        }]);
        let after = track.sample_at_position(later_row as f64);
        assert_eq!(after, before + hold);
        assert_eq!(track.markers.len(), count);
        assert_eq!(
            track
                .markers
                .iter()
                .map(|marker| marker.position_48)
                .collect::<Vec<_>>(),
            rows
        );
        assert!((track.bpm_at_sample(12_000) - bpm).abs() < 1.0e-6);
        assert_eq!(track.markers[0].sample, 0);
        assert_eq!(track.markers[1].sample, 24_000);
        assert_eq!(track.markers[2].sample, 48_000 + hold);
        let anchor = ROWS_PER_BEAT;
        let pause_start = track.sample_at_position(anchor as f64);
        let pause_end = pause_start + hold;
        assert_eq!(track.chart_sample_at_row(anchor), pause_start);
        for row in [ROWS_PER_BEAT * 2, ROWS_PER_BEAT * 3] {
            let chart = track.chart_sample_at_row(row);
            assert!(chart <= pause_start || chart >= pause_end, "row {row}");
        }
    }

    #[test]
    fn deleting_a_dragged_pause_restores_row_samples() {
        let mut track = track();
        let seconds = 1.0;
        let later_row = ROWS_PER_BEAT * 2;
        let baseline = track.sample_at_position(later_row as f64);
        let markers: Vec<_> = track
            .markers
            .iter()
            .map(|marker| (marker.position_48, marker.sample))
            .collect();
        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds,
            collapsed_rows: 0,
        }]);
        assert!(track.sample_at_position(later_row as f64) > baseline);
        track.set_stops(vec![]);
        assert_eq!(track.sample_at_position(later_row as f64), baseline);
        assert_eq!(
            track
                .markers
                .iter()
                .map(|marker| (marker.position_48, marker.sample))
                .collect::<Vec<_>>(),
            markers
        );
    }

    #[test]
    fn moving_a_loaded_pause_keeps_beat_rows_and_musical_bpm() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 120.0 }];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            collapsed_rows: 0,
        }];
        let rate = 48_000_i64;
        let mut track = SyncTrack::from_song(&song, rate as u32, rate * 30);
        let rows: Vec<_> = track.markers.iter().map(|marker| marker.position_48).collect();
        let count = track.markers.len();
        let bpm = track.bpm_at_sample(rate);
        let beat_two = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT * 2)
            .map(|marker| marker.sample)
            .unwrap();
        let beat_four = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT * 4)
            .map(|marker| marker.sample)
            .unwrap();

        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT * 2,
            seconds: 1.0,
            collapsed_rows: 0,
        }]);
        assert_eq!(track.markers.len(), count);
        assert_eq!(
            track
                .markers
                .iter()
                .map(|marker| marker.position_48)
                .collect::<Vec<_>>(),
            rows
        );
        assert!((track.bpm_at_sample(rate) - bpm).abs() < 1.0e-6);
        let beat_two_after = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT * 2)
            .map(|marker| marker.sample)
            .unwrap();
        let beat_four_after = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT * 4)
            .map(|marker| marker.sample)
            .unwrap();
        assert_eq!(beat_two_after, beat_two - rate);
        assert_eq!(beat_four_after, beat_four);

        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT * 2,
            seconds: 1.1,
            collapsed_rows: 0,
        }]);
        let beat_four_grown = track
            .markers
            .iter()
            .find(|marker| marker.position_48 == ROWS_PER_BEAT * 4)
            .map(|marker| marker.sample)
            .unwrap();
        assert_eq!(beat_four_grown, beat_four + rate / 10);
        assert_eq!(track.markers.len(), count);
        assert!((track.bpm_at_sample(rate) - 120.0).abs() < 1.0e-6);
    }

    #[test]
    fn pause_delete_uses_collapsed_rows_not_probe_band() {
        let stop = StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            collapsed_rows: 0,
        };
        assert_eq!(stop.collapsed_rows, 0);
        let converted = StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            collapsed_rows: ROWS_PER_BEAT,
        };
        assert_eq!(converted.collapsed_rows, ROWS_PER_BEAT);
    }

    #[test]
    fn shrinking_then_growing_a_stop_keeps_seek_inverses() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 180.0 }];
        song.stops = vec![StopSegment {
            row: ROWS_PER_BEAT * 22,
            seconds: 3.347,
            collapsed_rows: 0,
        }];
        let rate = 48_000_i64;
        let mut track = SyncTrack::from_song(&song, rate as u32, rate * 120);
        let later_row = ROWS_PER_BEAT * 40;
        let before = track.sample_at_position(later_row as f64);
        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT * 22,
            seconds: 0.001,
            collapsed_rows: 0,
        }]);
        track.set_stops(vec![StopSegment {
            row: ROWS_PER_BEAT * 22,
            seconds: 3.682,
            collapsed_rows: 0,
        }]);
        let markers: Vec<_> = track
            .markers
            .iter()
            .map(|marker| (marker.position_48, marker.sample))
            .collect();
        let mut previous_sample = i64::MIN;
        for row in (0..=ROWS_PER_BEAT * 80).step_by(ROWS_PER_BEAT as usize) {
            let sample = track.sample_at_position(row as f64);
            assert!(
                sample >= previous_sample,
                "sample_at_position went backward at row {row}: {previous_sample} -> {sample}"
            );
            previous_sample = sample;
            let mapped = track.position_at_sample(sample);
            let back = track.sample_at_position(mapped.round());
            assert!(
                (back - sample).abs() <= rate / 180,
                "seek inverse failed at row {row}: sample {sample} mapped {mapped} back {back}"
            );
        }
        let after = track.sample_at_position(later_row as f64);
        assert!(after >= before);
        let cursor = track.sample_at_position((ROWS_PER_BEAT * 50) as f64);
        let position = track.position_at_sample(cursor);
        let backward = track.sample_at_position((position - ROWS_PER_BEAT as f64).max(0.0));
        assert!(
            backward < cursor,
            "backward seek must land earlier: {backward} >= {cursor}"
        );
        assert_eq!(
            track
                .markers
                .iter()
                .map(|marker| (marker.position_48, marker.sample))
                .collect::<Vec<_>>(),
            markers
        );
    }

    #[test]
    fn huge_bpm_with_stops_keeps_tempo_and_beat_samples() {
        let rate = 48_000_u32;
        let mut song = Song::default();
        song.bpms = vec![
            BpmSegment { row: 0, bpm: 135.0 },
            BpmSegment {
                row: 4 * ROWS_PER_BEAT,
                bpm: 10_000_000_000.0,
            },
            BpmSegment {
                row: 856 * ROWS_PER_BEAT,
                bpm: 135.0,
            },
        ];
        let stop_seconds = [
            (8, 0.334),
            (16, 0.027),
            (24, 0.028),
            (32, 0.027),
            (40, 0.028),
            (48, 0.111),
            (56, 0.222),
            (64, 0.223),
            (72, 0.111),
            (80, 0.111),
        ];
        song.stops = stop_seconds
            .into_iter()
            .map(|(beat, seconds)| StopSegment {
                row: beat * ROWS_PER_BEAT,
                seconds,
                collapsed_rows: 0,
            })
            .collect();
        let track = SyncTrack::from_song(&song, rate, rate as i64 * 120);
        let row = (75.9 * ROWS_PER_BEAT as f64).round() as i64;
        let sample = track.sample_at_position(row as f64);
        let bpm = track.bpm_at_sample(sample);
        let position = track.position_at_sample(sample);
        let nearby: Vec<_> = track
            .markers
            .iter()
            .filter(|marker| {
                (72 * ROWS_PER_BEAT..=80 * ROWS_PER_BEAT).contains(&marker.position_48)
            })
            .map(|marker| (marker.position_48, marker.sample))
            .collect();
        assert!(
            bpm > 1000.0,
            "bpm {bpm} at sample {sample} position {position} row {row} markers {nearby:?}"
        );
        // Whole beats stay put, so a snap lands on the beat it aimed at.
        // Rows inside one of these beats share that beat's sample.
        for beat in [72_i64, 75, 76, 80] {
            let beat_row = beat * ROWS_PER_BEAT;
            let beat_sample = track.sample_at_position(beat_row as f64);
            let back = track.position_at_sample(beat_sample).round() as i64;
            assert!(
                (back - beat_row).abs() <= 1,
                "beat {beat} mapped to sample {beat_sample} came back as {back}"
            );
            assert!(
                track.bpm_at_sample(beat_sample) > 1000.0,
                "bpm {} at beat {beat}",
                track.bpm_at_sample(beat_sample)
            );
        }
    }

    #[test]
    fn marker_focus_uses_the_earlier_sample_and_ignores_selection() {
        let before = [Marker {
            sample: 96_000,
            position_48: 192,
            selected: false,
            locked: false,
            bpm_change: false,
        }];
        let moved = [Marker {
            sample: 90_000,
            position_48: 192,
            selected: false,
            locked: false,
            bpm_change: false,
        }];
        assert_eq!(
            SyncTrack::first_changed_marker_sample(&before, &moved),
            Some(90_000)
        );
        let selected = [Marker {
            sample: 96_000,
            position_48: 192,
            selected: true,
            locked: false,
            bpm_change: false,
        }];
        assert_eq!(SyncTrack::first_changed_marker_sample(&before, &selected), None);
    }

    #[test]
    fn moving_a_displayed_bpm_change_one_sixteenth_forward_relocates_the_marker() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment {
            row: 0,
            bpm: 169.999999,
        }];
        song.offset_seconds = -0.225986;
        let mut track = SyncTrack::from_song(&song, 44_100, 44_100 * 200);
        let from = ROWS_PER_BEAT;
        let dest = from + 12;
        let moved_bpm = track
            .timing_segments()
            .iter()
            .find(|segment| segment.row == from)
            .expect("beat 1 is a displayed BPM change on Be Your Star")
            .bpm;
        assert!(track.move_bpm_change(from, dest));
        assert!(track.set_bpm_from_row(dest, moved_bpm));
        let segments = track.timing_segments();
        assert!(
            segments.iter().any(|segment| segment.row == dest),
            "moved change missing: {segments:?}"
        );
        assert!(
            !segments.iter().any(|segment| segment.row == from),
            "old beat still shows a change: {segments:?}"
        );
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.position_48 == dest && marker.is_subbeat()));
        let dest_segment = segments
            .iter()
            .find(|segment| segment.row == dest)
            .unwrap();
        assert!(
            (dest_segment.bpm - moved_bpm).abs() < 0.05,
            "{segments:?}"
        );
    }

    #[test]
    fn moving_a_real_bpm_change_one_sixteenth_forward_relocates_the_marker() {
        let mut song = Song::default();
        song.bpms = vec![BpmSegment { row: 0, bpm: 170.0 }];
        let mut track = SyncTrack::from_song(&song, 44_100, 44_100 * 8);
        let change_row = ROWS_PER_BEAT * 2;
        assert!(track.set_bpm_from_row(change_row, 160.0));
        let dest = change_row + 12;
        assert!(track.move_bpm_change(change_row, dest));
        let segments = track.timing_segments();
        assert!(
            segments.iter().any(|segment| segment.row == dest),
            "moved change missing: {segments:?}"
        );
        assert!(
            !segments.iter().any(|segment| segment.row == change_row),
            "old beat still shows a change: {segments:?}"
        );
        assert!(track
            .markers
            .iter()
            .any(|marker| marker.position_48 == dest && marker.is_subbeat()));
    }
}
