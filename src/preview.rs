//! Etterna notefield motion for the chart preview.
//!
//! Beat spacing follows `ArrowEffects::GetYOffset` plus `TimingData`
//! displayed-beat and displayed-speed. Time spacing is C-mod.
//!
//! Til Death draws on a 480px-tall field with receptors 164px above center
//! and an arrow spacing of 64, so a note crosses 404px before the receptor.
//! [`scroll_scale_to_etterna`] stretches the preview's column pitch so that
//! same C-mod, X-mod, or variable value takes that long to cross the pane.

use crate::model::{
    BpmSegment, DelaySegment, DisplayBpm, FakeRegion, ROWS_PER_BEAT, ScrollSegment, SpeedSegment,
    StopSegment, WarpSegment,
};

const BEAT_EPS: f64 = 1e-6;

/// Logical screen half-height in Til Death. `SCREEN_HEIGHT` is 480.
const ETTERNA_SCREEN_CENTER_Y: f64 = 240.0;
/// `Player` metric `ReceptorArrowsYStandard` in Til Death, above center.
const ETTERNA_RECEPTOR_OFFSET: f64 = 164.0;
/// `ArrowEffects` metric `ArrowSpacing`.
const ETTERNA_ARROW_SPACING: f64 = 64.0;

/// Pixels an upscroll note travels from the bottom of the field to the receptor.
pub fn etterna_approach_px() -> f64 {
    ETTERNA_SCREEN_CENTER_Y + ETTERNA_RECEPTOR_OFFSET
}

/// Multiply the preview's column pitch by this so the approach takes as long
/// as Etterna's. `visible_px` is the distance from the receptor to the far
/// edge. `column_pitch` is that distance's column width before zoom.
pub fn scroll_scale_to_etterna(visible_px: f64, column_pitch: f64) -> f64 {
    let pitch = if column_pitch.is_finite() && column_pitch > 1.0 {
        column_pitch
    } else {
        1.0
    };
    let visible = if visible_px.is_finite() && visible_px > 0.0 {
        visible_px
    } else {
        pitch
    };
    let etterna_heights = etterna_approach_px() / ETTERNA_ARROW_SPACING;
    (visible / pitch) / etterna_heights
}

/// Undocked level-pane chrome. Shared by every floating level pane.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct LevelFloatSettings {
    /// 0–100. Window fill only.
    pub background_opacity: u8,
    pub window_shadow: bool,
}

impl Default for LevelFloatSettings {
    fn default() -> Self {
        Self {
            background_opacity: 20,
            window_shadow: true,
        }
    }
}

impl LevelFloatSettings {
    pub fn sanitized(mut self) -> Self {
        self.background_opacity = self.background_opacity.min(100);
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ScrollMode {
    Cmod,
    Xmod,
    Variable,
}

impl Default for ScrollMode {
    fn default() -> Self {
        Self::Xmod
    }
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct PreviewSettings {
    pub mode: ScrollMode,
    pub cmod: f64,
    pub xmod: f64,
    pub variable: f64,
    pub crop: bool,
    /// Preview notefield only. Level panes keep `EditorApp::reverse_scroll`.
    pub reverse_scroll: bool,
    /// Same ladder as level panes. Higher is more zoomed in. Does not change those panes.
    pub zoom_level: i32,
    /// Same ladder as level panes. Higher draws larger notes. Does not change those panes.
    pub note_size_level: i32,
    /// Beat and sub-beat lines in the preview. Level panes use the beat layer instead.
    pub show_beat_lines: bool,
    /// 0–100. Undocked window fill only; notefield and notes stay opaque.
    pub float_background_opacity: u8,
    /// Drop shadow on the undocked preview window.
    pub window_shadow: bool,
    /// 0–100.
    pub fake_region_opacity: u8,
    /// judgement.png and the combo count, while the song is playing.
    pub show_judgement: bool,
    /// 0–100. Receptor tap explosion while the song is playing.
    pub receptor_tap_explosion_opacity: u8,
    /// 0–100. Preview receptors only.
    pub receptor_opacity: u8,
}

impl Default for PreviewSettings {
    fn default() -> Self {
        Self {
            mode: ScrollMode::Xmod,
            cmod: 800.0,
            xmod: 4.0,
            variable: 800.0,
            crop: false,
            reverse_scroll: false,
            zoom_level: 15,
            note_size_level: 10,
            show_beat_lines: true,
            float_background_opacity: 20,
            window_shadow: false,
            fake_region_opacity: 20,
            show_judgement: true,
            receptor_tap_explosion_opacity: 100,
            receptor_opacity: 100,
        }
    }
}

impl PreviewSettings {
    pub fn sanitized(mut self) -> Self {
        self.cmod = (clamp_finite(self.cmod, 200.0, 1200.0, 800.0) / 10.0).round() * 10.0;
        self.xmod = (clamp_finite(self.xmod, 0.5, 10.0, 4.0) * 100.0).round() / 100.0;
        self.variable = (clamp_finite(self.variable, 200.0, 1600.0, 800.0) / 10.0).round() * 10.0;
        self.fake_region_opacity = self.fake_region_opacity.min(100);
        self.float_background_opacity = self.float_background_opacity.min(100);
        self.receptor_tap_explosion_opacity = self.receptor_tap_explosion_opacity.min(100);
        self.receptor_opacity = self.receptor_opacity.min(100);
        self.zoom_level = self.zoom_level.clamp(1, 80);
        self.note_size_level = self.note_size_level.clamp(1, 40);
        self
    }
}

/// Crop hides a note only after it has scrolled past the receptor.
///
/// `offset` is the signed distance ahead of the receptor. A note that a scroll
/// or warp draws on the far side before its time arrives stays visible.
pub fn crop_hides_note(offset: f64, note_time: f64, song_seconds: f64) -> bool {
    offset < -0.5 && note_time + 1e-3 < song_seconds
}

fn clamp_finite(value: f64, min: f64, max: f64, fallback: f64) -> f64 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

#[derive(Clone, Copy, Debug)]
pub struct TimingParts<'a> {
    pub offset_seconds: f64,
    pub bpms: &'a [BpmSegment],
    pub stops: &'a [StopSegment],
    pub delays: &'a [DelaySegment],
    pub warps: &'a [WarpSegment],
    pub scrolls: &'a [ScrollSegment],
    pub speeds: &'a [SpeedSegment],
    pub fakes: &'a [FakeRegion],
    pub display_bpm: DisplayBpm,
}

#[derive(Clone, Copy)]
struct Knot {
    beat: f64,
    /// Chart time at this beat, before a pause that sits on the beat.
    time: f64,
    /// Extra time inserted at this beat (stop + delay). Beat does not move.
    pause: f64,
    bpm: f64,
}

#[derive(Clone, Copy)]
struct WarpSpan {
    start: f64,
    end: f64,
}

#[derive(Clone, Copy)]
struct ScrollPiece {
    beat: f64,
    ratio: f64,
    displayed: f64,
}

#[derive(Clone)]
struct SpeedPiece {
    beat: f64,
    ratio: f64,
    ease: f64,
    unit_seconds: bool,
}

/// Cached timing for one chart.
#[derive(Clone)]
pub struct PreviewTiming {
    key: u128,
    offset: f64,
    knots: Vec<Knot>,
    warps: Vec<WarpSpan>,
    scrolls: Vec<ScrollPiece>,
    speeds: Vec<SpeedPiece>,
    delays: Vec<(f64, f64)>,
    fakes: Vec<(f64, f64)>,
    read_bpm: f64,
}

impl PreviewTiming {
    pub fn parts_key(parts: TimingParts<'_>) -> u128 {
        let bpms = last_wins_rows(parts.bpms.iter().filter(|s| s.bpm.is_finite() && s.bpm > 0.0).map(|s| (s.row, s.bpm)));
        let stops = last_wins_rows(parts.stops.iter().filter(|s| s.seconds.is_finite()).map(|s| (s.row, s.seconds.max(0.0))));
        let delays = last_wins_rows(parts.delays.iter().filter(|s| s.seconds.is_finite()).map(|s| (s.row, s.seconds.max(0.0))));
        let warps = last_wins_rows(parts.warps.iter().filter(|s| s.length_rows > 0).map(|s| (s.row, s.length_rows as f64)));
        let scrolls = last_wins_rows(parts.scrolls.iter().filter(|s| s.ratio.is_finite()).map(|s| (s.row, s.ratio)));
        let mut speeds = Vec::new();
        let mut raw: Vec<_> = parts.speeds.iter().filter(|s| s.ratio.is_finite() && s.ease.is_finite()).map(|s| (s.row, (s.ratio, s.ease.max(0.0), s.unit_seconds))).collect();
        raw.sort_by_key(|row| row.0);
        for item in raw {
            if speeds.last().is_some_and(|prev: &(i64, (f64, f64, bool))| prev.0 == item.0) {
                speeds.pop();
            }
            speeds.push(item);
        }
        timing_key(parts.offset_seconds, &bpms, &stops, &delays, &warps, &scrolls, &speeds, parts.display_bpm)
    }

    pub fn build(parts: TimingParts<'_>) -> Self {
        let bpms = last_wins_rows(parts.bpms.iter().filter(|s| s.bpm.is_finite() && s.bpm > 0.0).map(|s| (s.row, s.bpm)));
        let stops = last_wins_rows(parts.stops.iter().filter(|s| s.seconds.is_finite()).map(|s| (s.row, s.seconds.max(0.0))));
        let delays = last_wins_rows(parts.delays.iter().filter(|s| s.seconds.is_finite()).map(|s| (s.row, s.seconds.max(0.0))));
        let warps = last_wins_rows(parts.warps.iter().filter(|s| s.length_rows > 0).map(|s| (s.row, s.length_rows as f64)));
        let scrolls = last_wins_rows(parts.scrolls.iter().filter(|s| s.ratio.is_finite()).map(|s| (s.row, s.ratio)));
        let speeds: Vec<(i64, (f64, f64, bool))> = {
            let mut rows: Vec<(i64, (f64, f64, bool))> = parts
                .speeds
                .iter()
                .filter(|s| s.ratio.is_finite() && s.ease.is_finite())
                .map(|s| (s.row, (s.ratio, s.ease.max(0.0), s.unit_seconds)))
                .collect();
            rows.sort_by_key(|row| row.0);
            rows.dedup_by(|a, b| a.0 == b.0); // last kept? dedup keeps first. reverse.
            // last wins:
            let mut out: Vec<(i64, (f64, f64, bool))> = Vec::new();
            for item in rows {
                if out.last().is_some_and(|prev| prev.0 == item.0) {
                    out.pop();
                }
                out.push(item);
            }
            out
        };
        let fakes: Vec<(f64, f64)> = parts
            .fakes
            .iter()
            .filter(|fake| fake.length_rows > 0)
            .map(|fake| (row_beat(fake.row), row_beat(fake.row + fake.length_rows)))
            .collect();

        let bpm_fn = |beat: f64| -> f64 {
            let row = beat_row(beat);
            match bpms.iter().rfind(|segment| segment.0 <= row) {
                Some(segment) => segment.1,
                None => bpms.first().map(|segment| segment.1).unwrap_or(60.0),
            }
        };

        let warp_spans: Vec<WarpSpan> = warps
            .iter()
            .map(|(row, length)| WarpSpan {
                start: row_beat(*row),
                end: row_beat(*row) + length / ROWS_PER_BEAT as f64,
            })
            .filter(|warp| warp.end > warp.start)
            .collect();

        let in_warp = |beat: f64| -> Option<f64> {
            warp_spans.iter().find(|warp| beat >= warp.start - BEAT_EPS && beat < warp.end - BEAT_EPS).map(|warp| warp.end)
        };

        let mut event_beats = vec![0.0_f64];
        for (row, _) in bpms.iter().chain(stops.iter()).chain(delays.iter()) {
            event_beats.push(row_beat(*row));
        }
        for warp in &warp_spans {
            event_beats.push(warp.start);
            event_beats.push(warp.end);
        }
        event_beats.retain(|beat| beat.is_finite());
        event_beats.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
        event_beats.dedup_by(|a, b| (*a - *b).abs() < BEAT_EPS);

        let mut knots = Vec::new();
        let mut beat = event_beats.iter().copied().fold(0.0_f64, f64::min).min(0.0);
        // Cover negative rows a long way back with one opening knot.
        if beat > -4096.0 {
            beat = -4096.0;
        }
        let mut time = -parts.offset_seconds + beat * 60.0 / bpm_fn(beat);
        let end_beat = event_beats.iter().copied().fold(0.0, f64::max) + 4096.0;
        while beat < end_beat - BEAT_EPS {
            if let Some(warp_end) = in_warp(beat + BEAT_EPS) {
                // bpm 0 marks a warp: time stays put until `warp_end`.
                knots.push(Knot { beat, time, pause: 0.0, bpm: 0.0 });
                beat = warp_end;
                continue;
            }
            let bpm = bpm_fn(beat);
            let next = event_beats
                .iter()
                .copied()
                .find(|event| *event > beat + BEAT_EPS)
                .unwrap_or(end_beat)
                .min(end_beat);
            let mut limit = next;
            if let Some(warp) = warp_spans.iter().find(|warp| warp.start > beat + BEAT_EPS && warp.start < next) {
                limit = warp.start;
            }
            let row = beat_row(beat);
            let pause = stops.iter().chain(delays.iter()).filter(|(stop_row, _)| *stop_row == row).map(|(_, seconds)| *seconds).sum();
            knots.push(Knot { beat, time, pause, bpm });
            time += pause;
            let delta = limit - beat;
            time += delta * 60.0 / bpm;
            beat = limit;
            if knots.len() > 100_000 {
                break;
            }
        }
        knots.push(Knot { beat, time, pause: 0.0, bpm: bpm_fn(beat) });

        let mut displayed = 0.0;
        let mut scroll_pieces = Vec::new();
        if scrolls.is_empty() {
            scroll_pieces.push(ScrollPiece { beat: -4096.0, ratio: 1.0, displayed: -4096.0 });
        } else {
            let first = row_beat(scrolls[0].0);
            scroll_pieces.push(ScrollPiece {
                beat: first,
                ratio: scrolls[0].1,
                displayed: 0.0,
            });
            for window in scrolls.windows(2) {
                let a = row_beat(window[0].0);
                let b = row_beat(window[1].0);
                displayed += (b - a) * window[0].1;
                scroll_pieces.push(ScrollPiece {
                    beat: b,
                    ratio: window[1].1,
                    displayed,
                });
            }
        }

        let speed_pieces = speeds
            .iter()
            .map(|(row, (ratio, ease, unit))| SpeedPiece {
                beat: row_beat(*row),
                ratio: *ratio,
                ease: *ease,
                unit_seconds: *unit,
            })
            .collect();

        let read_bpm = read_bpm(parts.display_bpm, &bpms);
        let key = timing_key(parts.offset_seconds, &bpms, &stops, &delays, &warps, &scrolls, &speeds, parts.display_bpm);

        Self {
            key,
            offset: parts.offset_seconds,
            knots,
            warps: warp_spans,
            scrolls: scroll_pieces,
            speeds: speed_pieces,
            delays: delays.iter().map(|(row, seconds)| (row_beat(*row), *seconds)).collect(),
            fakes,
            read_bpm,
        }
    }

    pub fn key(&self) -> u128 {
        self.key
    }

    pub fn read_bpm(&self) -> f64 {
        self.read_bpm
    }

    pub fn time_at_beat(&self, beat: f64) -> f64 {
        let knot = self.knot_at_beat(beat);
        if knot.bpm <= 0.0 || beat <= knot.beat + BEAT_EPS {
            return knot.time;
        }
        // The pause is stored on this knot and applied before the beat moves on.
        // Leaving it out makes every later note early by the length of the stops.
        knot.time + knot.pause + (beat - knot.beat) * 60.0 / knot.bpm
    }

    /// Song beat at a chart time. A warp returns its end. A pause stays on its beat.
    pub fn beat_at_time(&self, time: f64) -> f64 {
        if self.knots.is_empty() {
            return 0.0;
        }
        let mut index = self.knots.partition_point(|knot| knot.time < time);
        if index == 0 {
            let knot = self.knots[0];
            return knot.beat + (time - knot.time) * knot.bpm / 60.0;
        }
        index -= 1;
        let knot = self.knots[index];
        if knot.bpm <= 0.0 {
            return self.knots.get(index + 1).map(|next| next.beat).unwrap_or(knot.beat);
        }
        if time < knot.time + knot.pause {
            return knot.beat;
        }
        let after = knot.time + knot.pause;
        let next_beat = self.knots.get(index + 1).map(|next| next.beat).unwrap_or(knot.beat + 4096.0);
        let bpm = knot.bpm.max(1e-6);
        let beat = knot.beat + (time - after) * bpm / 60.0;
        let beat = beat.min(next_beat);
        if let Some(warp) = self
            .warps
            .iter()
            .find(|warp| beat >= warp.start - BEAT_EPS && beat < warp.end - BEAT_EPS)
        {
            return warp.end;
        }
        beat
    }

    pub fn displayed_beat(&self, beat: f64) -> f64 {
        if self.scrolls.is_empty() {
            return beat;
        }
        let mut index = self.scrolls.partition_point(|piece| piece.beat <= beat);
        if index == 0 {
            let piece = self.scrolls[0];
            return piece.displayed + (beat - piece.beat) * piece.ratio;
        }
        index -= 1;
        let piece = self.scrolls[index];
        piece.displayed + (beat - piece.beat) * piece.ratio
    }

    pub fn speed_percent(&self, beat: f64, music_seconds: f64) -> f64 {
        if self.speeds.is_empty() {
            return 1.0;
        }
        let mut index = self.speeds.partition_point(|piece| piece.beat <= beat + BEAT_EPS);
        if index == 0 {
            return 1.0;
        }
        index -= 1;
        let seg = &self.speeds[index];
        let start_time = self.time_at_beat(seg.beat) - self.delay_at_beat(seg.beat);
        let end_time = if seg.unit_seconds {
            start_time + seg.ease
        } else {
            let end_beat = seg.beat + seg.ease;
            self.time_at_beat(end_beat) - self.delay_at_beat(end_beat)
        };
        let first = &self.speeds[0];
        if index == 0 && first.ease > 0.0 && music_seconds < start_time {
            return 1.0;
        }
        if end_time >= music_seconds && (index > 0 || first.ease > 0.0) {
            let prior = if index == 0 { 1.0 } else { self.speeds[index - 1].ratio };
            let used = music_seconds - start_time;
            let duration = end_time - start_time;
            let ratio_used = if duration.abs() < 1e-12 { 1.0 } else { used / duration };
            let distance = prior - seg.ratio;
            return prior + ratio_used * -distance;
        }
        seg.ratio
    }

    pub fn row_in_fake(&self, row: i64) -> bool {
        let beat = row_beat(row);
        self.fakes.iter().any(|(start, end)| beat >= *start && beat < *end - BEAT_EPS)
    }

    pub fn y_offset(
        &self,
        mode: ScrollMode,
        speed: f64,
        note_beat: f64,
        song_seconds: f64,
        playback_rate: f64,
        arrow: f64,
    ) -> f64 {
        let rate = if playback_rate.is_finite() && playback_rate > 0.0 {
            playback_rate
        } else {
            1.0
        };
        match mode {
            ScrollMode::Cmod => {
                let note_time = self.time_at_beat(note_beat);
                (note_time - song_seconds) * (speed / 60.0) / rate * arrow
            }
            ScrollMode::Xmod | ScrollMode::Variable => {
                let song_beat = self.beat_at_time(song_seconds);
                let displayed = self.displayed_beat(note_beat) - self.displayed_beat(song_beat);
                let mult = match mode {
                    ScrollMode::Variable => speed / self.read_bpm.max(1e-6),
                    _ => speed,
                };
                displayed * self.speed_percent(song_beat, song_seconds) * arrow * mult
            }
        }
    }

    /// C-mod hold tails keep their beat length when a warp starts just before the end.
    /// X-mod and Variable already space that tail by displayed beats, so scroll
    /// changes inside the warp stay on the tail instead of the scroll before it.
    pub fn hold_y_offset(
        &self,
        mode: ScrollMode,
        speed: f64,
        note_beat: f64,
        song_seconds: f64,
        playback_rate: f64,
        arrow: f64,
    ) -> f64 {
        if !matches!(mode, ScrollMode::Cmod) {
            return self.y_offset(mode, speed, note_beat, song_seconds, playback_rate, arrow);
        }
        let Some(warp) = self.warps.iter().find(|warp| {
            note_beat > warp.start + BEAT_EPS && note_beat < warp.end - BEAT_EPS
        }) else {
            return self.y_offset(mode, speed, note_beat, song_seconds, playback_rate, arrow);
        };
        let start_y = self.y_offset(mode, speed, warp.start, song_seconds, playback_rate, arrow);
        let rate = if playback_rate.is_finite() && playback_rate > 0.0 {
            playback_rate
        } else {
            1.0
        };
        let bpm = {
            let bpm = self.knot_at_beat(warp.start - BEAT_EPS).bpm;
            if bpm.is_finite() && bpm > 0.0 { bpm } else { 60.0 }
        };
        let pixels_per_beat = speed / bpm / rate * arrow;
        start_y + (note_beat - warp.start) * pixels_per_beat
    }

    /// Beats whose Y can intersect `[y_min, y_max]` at this song time.
    pub fn visible_beat_ranges(
        &self,
        mode: ScrollMode,
        speed: f64,
        song_seconds: f64,
        playback_rate: f64,
        arrow: f64,
        y_min: f64,
        y_max: f64,
    ) -> Vec<(f64, f64)> {
        if matches!(mode, ScrollMode::Cmod) {
            // Time is monotonic aside from warps. Scan knots whose time is near the window.
            let rate = playback_rate.max(1e-6);
            let seconds_per_px = 60.0 / speed.max(1e-6) * rate / arrow.max(1e-6);
            let t0 = song_seconds + y_min * seconds_per_px;
            let t1 = song_seconds + y_max * seconds_per_px;
            let (lo, hi) = if t0 <= t1 { (t0, t1) } else { (t1, t0) };
            return self
                .knots
                .windows(2)
                .filter_map(|pair| {
                    let a = pair[0];
                    let b = pair[1];
                    let start = a.time;
                    let end = b.time;
                    if end < lo && start < lo || start > hi && end > hi {
                        if !(start <= hi && end >= lo) {
                            return None;
                        }
                    }
                    if end < lo || start > hi {
                        return None;
                    }
                    Some((a.beat, b.beat))
                })
                .collect();
        }
        let song_beat = self.beat_at_time(song_seconds);
        let scale = self.speed_percent(song_beat, song_seconds)
            * arrow
            * match mode {
                ScrollMode::Variable => speed / self.read_bpm.max(1e-6),
                _ => speed,
            };
        let displayed_now = self.displayed_beat(song_beat);
        let mut ranges = Vec::new();
        if self.scrolls.is_empty() || scale.abs() < 1e-9 {
            return vec![(-4096.0, 4096.0)];
        }
        for (index, piece) in self.scrolls.iter().enumerate() {
            let end = self.scrolls.get(index + 1).map(|next| next.beat).unwrap_or(piece.beat + 8192.0);
            if piece.ratio.abs() < 1e-9 {
                let y = (piece.displayed - displayed_now) * scale;
                if y >= y_min && y <= y_max {
                    ranges.push((piece.beat, end));
                }
                continue;
            }
            // y = (displayed(beat) - displayed_now) * scale
            // displayed = piece.displayed + (beat - piece.beat) * ratio
            let beat_for = |y: f64| {
                let displayed = y / scale + displayed_now;
                piece.beat + (displayed - piece.displayed) / piece.ratio
            };
            let mut a = beat_for(y_min);
            let mut b = beat_for(y_max);
            if a > b {
                std::mem::swap(&mut a, &mut b);
            }
            let lo = a.max(piece.beat);
            let hi = b.min(end);
            if hi > lo {
                ranges.push((lo, hi));
            }
        }
        ranges
    }

    fn delay_at_beat(&self, beat: f64) -> f64 {
        self.delays
            .iter()
            .find(|(row, _)| (*row - beat).abs() < BEAT_EPS)
            .map(|(_, seconds)| *seconds)
            .unwrap_or(0.0)
    }

    fn knot_at_beat(&self, beat: f64) -> Knot {
        let mut index = self.knots.partition_point(|knot| knot.beat <= beat + BEAT_EPS);
        if index == 0 {
            return self.knots[0];
        }
        index -= 1;
        self.knots[index]
    }
}

fn row_beat(row: i64) -> f64 {
    row as f64 / ROWS_PER_BEAT as f64
}

fn beat_row(beat: f64) -> i64 {
    (beat * ROWS_PER_BEAT as f64).round() as i64
}

fn last_wins_rows(items: impl Iterator<Item = (i64, f64)>) -> Vec<(i64, f64)> {
    let mut rows: Vec<(i64, f64)> = items.filter(|(_, value)| value.is_finite()).collect();
    rows.sort_by_key(|row| row.0);
    let mut out = Vec::new();
    for item in rows {
        if out.last().is_some_and(|prev: &(i64, f64)| prev.0 == item.0) {
            out.pop();
        }
        out.push(item);
    }
    out
}

fn read_bpm(display: DisplayBpm, bpms: &[(i64, f64)]) -> f64 {
    let actual = bpms.iter().map(|(_, bpm)| *bpm).fold(0.0_f64, f64::max);
    let chosen = match display {
        DisplayBpm::Custom { maximum, .. } if maximum.is_finite() && maximum > 0.0 => maximum,
        _ => actual,
    };
    if chosen.is_finite() && chosen > 0.0 {
        chosen
    } else {
        60.0
    }
}

fn timing_key(
    offset: f64,
    bpms: &[(i64, f64)],
    stops: &[(i64, f64)],
    delays: &[(i64, f64)],
    warps: &[(i64, f64)],
    scrolls: &[(i64, f64)],
    speeds: &[(i64, (f64, f64, bool))],
    display: DisplayBpm,
) -> u128 {
    let mut hash = offset.to_bits() as u128;
    let mix = |hash: &mut u128, value: u128| {
        *hash = hash.wrapping_mul(0x100000001b3).wrapping_add(value);
    };
    for (row, value) in bpms.iter().chain(stops).chain(delays).chain(warps).chain(scrolls) {
        mix(&mut hash, *row as u128);
        mix(&mut hash, value.to_bits() as u128);
    }
    for (row, (ratio, ease, unit)) in speeds {
        mix(&mut hash, *row as u128);
        mix(&mut hash, ratio.to_bits() as u128);
        mix(&mut hash, ease.to_bits() as u128);
        mix(&mut hash, u128::from(*unit));
    }
    match display {
        DisplayBpm::Actual => mix(&mut hash, 1),
        DisplayBpm::Random => mix(&mut hash, 2),
        DisplayBpm::Custom { minimum, maximum } => {
            mix(&mut hash, 3);
            mix(&mut hash, minimum.to_bits() as u128);
            mix(&mut hash, maximum.to_bits() as u128);
        }
    }
    hash
}

/// Scroll-segment beats strictly inside `(start, end)`.
pub fn scroll_breaks(scrolls: &[ScrollSegment], start_row: i64, end_row: i64) -> Vec<f64> {
    let mut beats = vec![row_beat(start_row), row_beat(end_row)];
    for scroll in scrolls {
        if scroll.row > start_row && scroll.row < end_row {
            beats.push(row_beat(scroll.row));
        }
    }
    beats.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    beats.dedup_by(|a, b| (*a - *b).abs() < BEAT_EPS);
    beats
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bpm(row: i64, bpm: f64) -> BpmSegment {
        BpmSegment { row, bpm }
    }

    fn parts<'a>(
        bpms: &'a [BpmSegment],
        stops: &'a [StopSegment],
        delays: &'a [DelaySegment],
        warps: &'a [WarpSegment],
        scrolls: &'a [ScrollSegment],
        speeds: &'a [SpeedSegment],
    ) -> TimingParts<'a> {
        TimingParts {
            offset_seconds: 0.0,
            bpms,
            stops,
            delays,
            warps,
            scrolls,
            speeds,
            fakes: &[],
            display_bpm: DisplayBpm::Actual,
        }
    }

    #[test]
    fn preview_time_matches_the_sync_track() {
        let mut song = crate::model::Song::default();
        song.offset_seconds = 0.08;
        song.bpms.push(crate::model::BpmSegment { row: 0, bpm: 140.0 });
        song.stops.push(crate::model::StopSegment { row: 48, seconds: 0.25, collapsed_rows: 0 });
        let rate = 48_000_u32;
        let track = crate::sync::SyncTrack::from_song(&song, rate, rate as i64 * 30);
        let rate_f = rate as f64;
        let offset = -(track.sample_at_position(0.0) as f64 / rate_f);
        let parts = TimingParts {
            offset_seconds: offset,
            bpms: &song.bpms,
            stops: &song.stops,
            delays: &song.delays,
            warps: &song.warps,
            scrolls: &song.scrolls,
            speeds: &song.speeds,
            fakes: &[],
            display_bpm: song.display_bpm,
        };
        let timing = PreviewTiming::build(parts);
        for row in [0_i64, 48, 96, 192] {
            let preview = timing.time_at_beat(row as f64 / 48.0);
            let sync = track.sample_at_position(row as f64) as f64 / rate as f64;
            assert!((preview - sync).abs() < 0.002, "row {row}: preview {preview} sync {sync}");
        }
    }

    #[test]
    fn scroll_scale_matches_etterna_reaction_time() {
        let height = 1000.0;
        let fraction = 0.08;
        let pitch = fraction * height * 1.25 * 0.72;
        let visible = (1.0 - fraction) * height;
        let scale = scroll_scale_to_etterna(visible, pitch);
        let px_per_sec = 800.0 / 60.0 * pitch * scale;
        let millis = visible / px_per_sec * 1000.0;
        let etterna = etterna_approach_px() / (800.0 / 60.0 * 64.0) * 1000.0;
        assert!((millis - etterna).abs() < 0.01, "{millis} vs {etterna}");
        // Zoom still changes the time. Twice the pitch is half the wait.
        let zoomed = visible / (800.0 / 60.0 * pitch * 2.0 * scale) * 1000.0;
        assert!((zoomed - etterna * 0.5).abs() < 0.01);
    }

    #[test]
    fn cmod_moves_during_a_stop_and_xmod_holds() {
        let bpms = [bpm(0, 120.0)];
        let stops = [StopSegment { row: 48, seconds: 1.0, collapsed_rows: 0 }];
        let timing = PreviewTiming::build(parts(&bpms, &stops, &[], &[], &[], &[]));
        let before = timing.time_at_beat(1.0);
        let during = before + 0.5;
        let c_before = timing.y_offset(ScrollMode::Cmod, 600.0, 2.0, before, 1.0, 64.0);
        let c_during = timing.y_offset(ScrollMode::Cmod, 600.0, 2.0, during, 1.0, 64.0);
        assert!(c_during < c_before);
        let x_before = timing.y_offset(ScrollMode::Xmod, 1.0, 2.0, before, 1.0, 64.0);
        let x_during = timing.y_offset(ScrollMode::Xmod, 1.0, 2.0, during, 1.0, 64.0);
        assert!((x_before - x_during).abs() < 1e-6);
    }

    #[test]
    fn xmod_holds_during_a_delay() {
        let bpms = [bpm(0, 120.0)];
        let delays = [DelaySegment { row: 48, seconds: 1.0 }];
        let timing = PreviewTiming::build(parts(&bpms, &[], &delays, &[], &[], &[]));
        let at = timing.time_at_beat(1.0) + 0.25;
        assert!((timing.beat_at_time(at) - 1.0).abs() < 1e-6);
    }

    #[test]
    fn cmod_ignores_scroll_and_xmod_scales_it() {
        let bpms = [bpm(0, 120.0)];
        let scrolls = [ScrollSegment { row: 0, ratio: 2.0 }];
        let speeds = [SpeedSegment { row: 0, ratio: 3.0, ease: 0.0, unit_seconds: false }];
        let timing = PreviewTiming::build(parts(&bpms, &[], &[], &[], &scrolls, &speeds));
        let c = timing.y_offset(ScrollMode::Cmod, 60.0, 1.0, 0.0, 1.0, 64.0);
        let plain = {
            let bare = PreviewTiming::build(parts(&bpms, &[], &[], &[], &[], &[]));
            bare.y_offset(ScrollMode::Cmod, 60.0, 1.0, 0.0, 1.0, 64.0)
        };
        assert!((c - plain).abs() < 1e-6);
        let x = timing.y_offset(ScrollMode::Xmod, 1.0, 1.0, 0.0, 1.0, 64.0);
        assert!((x - 64.0 * 2.0 * 3.0).abs() < 1e-4);
        let zero = [ScrollSegment { row: 0, ratio: 0.0 }];
        let held = PreviewTiming::build(parts(&bpms, &[], &[], &[], &zero, &[]));
        let y = held.y_offset(ScrollMode::Xmod, 1.0, 4.0, 0.0, 1.0, 64.0);
        assert!(y.abs() < 1e-6);
    }

    #[test]
    fn warp_takes_no_time_and_keeps_later_beat_distance() {
        let bpms = [bpm(0, 120.0)];
        let warps = [WarpSegment { row: 48, length_rows: 48 }];
        let timing = PreviewTiming::build(parts(&bpms, &[], &[], &warps, &[], &[]));
        assert!((timing.time_at_beat(1.0) - timing.time_at_beat(2.0)).abs() < 1e-6);
        assert!((timing.time_at_beat(3.0) - timing.time_at_beat(2.0) - 0.5).abs() < 1e-3);
        let y = timing.y_offset(ScrollMode::Xmod, 1.0, 3.0, timing.time_at_beat(0.0), 1.0, 64.0);
        assert!((y - 3.0 * 64.0).abs() < 1e-3);
        assert!((timing.beat_at_time(timing.time_at_beat(1.5)) - 2.0).abs() < 1e-3);
        // A tail just inside the warp stays past the warp start instead of collapsing onto it.
        let at_warp = timing.y_offset(ScrollMode::Cmod, 120.0, 1.0, 0.0, 1.0, 64.0);
        let tail = timing.hold_y_offset(ScrollMode::Cmod, 120.0, 1.25, 0.0, 1.0, 64.0);
        assert!(tail > at_warp + 8.0);
        let scrolls = [
            ScrollSegment { row: 0, ratio: 8.0 },
            ScrollSegment { row: 48, ratio: 1.0 },
        ];
        let scrolled = PreviewTiming::build(parts(&bpms, &[], &[], &warps, &scrolls, &[]));
        let variable_tail = scrolled.hold_y_offset(ScrollMode::Variable, 120.0, 1.25, 0.0, 1.0, 64.0);
        let variable_note = scrolled.y_offset(ScrollMode::Variable, 120.0, 1.25, 0.0, 1.0, 64.0);
        assert!((variable_tail - variable_note).abs() < 1e-3);
    }

    #[test]
    fn speed_transition_uses_elapsed_time() {
        let bpms = [bpm(0, 120.0), bpm(96, 60.0)];
        let speeds = [SpeedSegment { row: 0, ratio: 1.0, ease: 0.0, unit_seconds: false }, SpeedSegment {
            row: 48,
            ratio: 3.0,
            ease: 2.0,
            unit_seconds: false,
        }];
        let timing = PreviewTiming::build(parts(&bpms, &[], &[], &[], &[], &speeds));
        let start = timing.time_at_beat(1.0);
        assert!((timing.speed_percent(1.0, start) - 1.0).abs() < 1e-4);
        let end = timing.time_at_beat(3.0);
        assert!((timing.speed_percent(2.0, end) - 3.0).abs() < 1e-3);
        let mid = (start + end) * 0.5;
        let mid_speed = timing.speed_percent(1.5, mid);
        assert!((mid_speed - 2.0).abs() < 0.15);
    }

    #[test]
    fn variable_uses_display_or_actual_maximum() {
        let bpms = [bpm(0, 100.0), bpm(48, 180.0)];
        let mut custom = parts(&bpms, &[], &[], &[], &[], &[]);
        custom.display_bpm = DisplayBpm::Custom { minimum: 90.0, maximum: 200.0 };
        let timing = PreviewTiming::build(custom);
        assert!((timing.read_bpm() - 200.0).abs() < 1e-6);
        let actual = PreviewTiming::build(parts(&bpms, &[], &[], &[], &[], &[]));
        assert!((actual.read_bpm() - 180.0).abs() < 1e-6);
        let mut random = parts(&bpms, &[], &[], &[], &[], &[]);
        random.display_bpm = DisplayBpm::Random;
        assert!((PreviewTiming::build(random).read_bpm() - 180.0).abs() < 1e-6);
    }

    #[test]
    fn cmod_divides_by_playback_rate() {
        let bpms = [bpm(0, 120.0)];
        let timing = PreviewTiming::build(parts(&bpms, &[], &[], &[], &[], &[]));
        let normal = timing.y_offset(ScrollMode::Cmod, 120.0, 1.0, 0.0, 1.0, 64.0);
        let half = timing.y_offset(ScrollMode::Cmod, 120.0, 1.0, 0.0, 0.5, 64.0);
        assert!((half - normal * 2.0).abs() < 1e-3);
    }

    #[test]
    fn offset_moves_beat_zero() {
        let bpms = [bpm(0, 120.0)];
        let mut shifted = parts(&bpms, &[], &[], &[], &[], &[]);
        shifted.offset_seconds = -0.25;
        let timing = PreviewTiming::build(shifted);
        assert!((timing.time_at_beat(0.0) - 0.25).abs() < 1e-6);
    }

    #[test]
    fn duplicate_row_keeps_the_last_bpm() {
        let bpms = [bpm(0, 100.0), bpm(0, 150.0)];
        let timing = PreviewTiming::build(parts(&bpms, &[], &[], &[], &[], &[]));
        assert!((timing.time_at_beat(1.0) - 0.4).abs() < 1e-3);
    }

    #[test]
    fn settings_reject_non_finite_values() {
        let settings = PreviewSettings {
            mode: ScrollMode::Cmod,
            cmod: f64::NAN,
            xmod: -4.0,
            variable: f64::INFINITY,
            crop: false,
            reverse_scroll: false,
            zoom_level: 15,
            note_size_level: 10,
            show_beat_lines: true,
            float_background_opacity: 200,
            window_shadow: true,
            fake_region_opacity: 200,
            show_judgement: true,
            receptor_tap_explosion_opacity: 140,
            receptor_opacity: 140,
        }
        .sanitized();
        assert_eq!(settings.cmod, 800.0);
        assert_eq!(settings.xmod, 0.5);
        assert_eq!(settings.variable, 800.0);
        assert_eq!(settings.fake_region_opacity, 100);
        assert_eq!(settings.float_background_opacity, 100);
        assert_eq!(settings.receptor_tap_explosion_opacity, 100);
        assert_eq!(settings.receptor_opacity, 100);
    }

    #[test]
    fn crop_keeps_a_note_the_scroll_drew_past_the_receptor_early() {
        assert!(!crop_hides_note(-40.0, 12.0, 10.0));
        assert!(crop_hides_note(-40.0, 9.0, 10.0));
        assert!(!crop_hides_note(40.0, 9.0, 10.0));
        assert!(!crop_hides_note(-0.2, 9.0, 10.0));
    }

    #[test]
    fn zero_read_bpm_falls_back() {
        let timing = PreviewTiming::build(parts(&[], &[], &[], &[], &[], &[]));
        assert!((timing.read_bpm() - 60.0).abs() < 1e-6);
    }
}
