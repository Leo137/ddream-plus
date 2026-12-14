// SPDX-License-Identifier: GPL-3.0-or-later

//! Counts and densities for the Chart Information window.
//!
//! A jump, hand, quad, quint, or sext is a row with exactly that many playable
//! notes. Mines, fakes, and hold tails are listed on their own and do not join
//! those chords.
//!
//! Hands split the columns in half. On an odd layout the center column belongs
//! to the right hand, so 5 columns are left = 1–2 and right = 3–5.
//!
//! A one-handed trill alternates between two columns of the same hand for at
//! least four notes (`1 2 1 2`).
//!
//! A bracket is both neighbors of a column, then that column, then the
//! neighbors again. The neighbors have to sit inside the same hand, so in 7
//! columns `4 6 → 5 → 4 6` counts and `4 7 → 6 → 4 7` does not. Brackets are
//! counted from 5 columns upward. A half bracket is every move from those
//! outers to the center, including the move inside a full bracket.

use crate::model::{BpmSegment, Chart, NoteKind, StopSegment, ROWS_PER_BEAT};

const TRILL_MIN_NOTES: usize = 4;
pub const CHART_BRACKET_MIN_LANES: usize = 5;

#[derive(Clone, Debug, PartialEq)]
pub struct ChartStats {
    pub steps: usize,
    pub jumps: usize,
    pub hands: usize,
    pub quads: usize,
    pub quints: usize,
    pub sexts: usize,
    pub holds: usize,
    pub rolls: usize,
    pub fakes: usize,
    pub mines: usize,
    pub column_steps: Vec<usize>,
    /// Column notes divided by [`ChartStats::duration_seconds`].
    pub column_density: Vec<Option<f64>>,
    pub left: HandStats,
    pub right: HandStats,
    /// Steps divided by [`ChartStats::duration_seconds`].
    pub note_density: Option<f64>,
    /// Highest notes-per-second of any measure in the interval.
    pub peak_density: Option<f64>,
    /// Notes that sit inside a one-handed trill.
    pub trill_notes: usize,
    /// Trill notes divided by [`ChartStats::duration_seconds`].
    pub trill_density: Option<f64>,
    pub brackets: usize,
    pub half_brackets: usize,
    /// False below 5 columns. Counts stay at zero.
    pub brackets_available: bool,
    /// Seconds used as the denominator for every density.
    pub duration_seconds: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandStats {
    /// First column, 0-based, inclusive.
    pub start: usize,
    /// One past the last column.
    pub end: usize,
    pub steps: usize,
    pub density: Option<f64>,
}

impl HandStats {
    pub fn is_empty(self) -> bool {
        self.start >= self.end
    }
}

impl ChartStats {
    pub fn rate(&self, count: usize) -> Option<f64> {
        if self.duration_seconds > 1.0e-6 {
            Some(count as f64 / self.duration_seconds)
        } else {
            None
        }
    }

    pub fn note_density(&self) -> Option<f64> {
        self.note_density
    }

    /// Right-hand share of the notes. 50% is even, lower leans left, higher leans right.
    pub fn hand_balance_percent(&self) -> Option<f64> {
        let total = self.left.steps + self.right.steps;
        (total > 0).then_some(self.right.steps as f64 / total as f64 * 100.0)
    }
}

/// Audio time of a chart row from `#OFFSET`, `#BPMS`, and `#STOPS`.
///
/// A stop delays rows strictly after its row. The row the stop sits on is not
/// delayed.
pub fn row_time_seconds(
    bpms: &[BpmSegment],
    stops: &[StopSegment],
    offset_seconds: f64,
    row: i64,
) -> f64 {
    let mut segments: Vec<BpmSegment> = bpms
        .iter()
        .copied()
        .filter(|segment| segment.bpm > 0.0)
        .collect();
    segments.sort_by_key(|segment| segment.row);
    let mut time = -offset_seconds;
    if !segments.is_empty() {
        let mut cursor = 0_i64;
        let mut bpm = segments[0].bpm;
        for segment in segments.iter().skip(1) {
            if segment.row >= row {
                break;
            }
            time += beats_between(cursor, segment.row) * 60.0 / bpm;
            cursor = segment.row;
            bpm = segment.bpm;
        }
        time += beats_between(cursor, row) * 60.0 / bpm;
    }
    for stop in stops {
        if stop.row < row {
            time += stop.seconds;
        }
    }
    time
}

fn beats_between(from: i64, to: i64) -> f64 {
    (to - from) as f64 / ROWS_PER_BEAT as f64
}

/// `scoped_duration` is the selected region's length. `None` uses the span
/// from the first counted row to the last. `interval` is that region's
/// `[start, end]` in seconds; peak density clips each measure to it.
pub fn analyze_chart(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
    scoped_duration: Option<f64>,
    interval: Option<(f64, f64)>,
) -> ChartStats {
    let lanes = chart.lane_count();
    let (left_end, right_start) = hand_bounds(lanes);
    let mut stats = ChartStats {
        steps: 0,
        jumps: 0,
        hands: 0,
        quads: 0,
        quints: 0,
        sexts: 0,
        holds: 0,
        rolls: 0,
        fakes: 0,
        mines: 0,
        column_steps: vec![0; lanes],
        column_density: vec![None; lanes],
        left: HandStats {
            start: 0,
            end: left_end,
            steps: 0,
            density: None,
        },
        right: HandStats {
            start: right_start,
            end: lanes,
            steps: 0,
            density: None,
        },
        note_density: None,
        peak_density: None,
        trill_notes: 0,
        trill_density: None,
        brackets: 0,
        half_brackets: 0,
        brackets_available: lanes >= CHART_BRACKET_MIN_LANES,
        duration_seconds: 0.0,
    };

    let mut timed: Vec<(f64, Vec<NoteKind>)> = Vec::new();
    let mut measure_notes: std::collections::BTreeMap<i64, usize> =
        std::collections::BTreeMap::new();
    let measure_rows = ROWS_PER_BEAT * 4;
    let mut first = f64::MAX;
    let mut last = f64::MIN;
    for (row, notes) in &chart.notes {
        if !include_row(*row) {
            continue;
        }
        if !notes.iter().any(|note| counts_toward_span(note.kind)) {
            continue;
        }
        let seconds = row_seconds(*row);
        first = first.min(seconds);
        last = last.max(seconds);
        let mut playable = 0;
        let mut kinds = vec![NoteKind::Empty; lanes];
        for (lane, note) in notes.iter().enumerate() {
            if lane >= lanes {
                break;
            }
            kinds[lane] = note.kind;
            match note.kind {
                NoteKind::Tap | NoteKind::HoldStart | NoteKind::RollStart | NoteKind::Lift => {
                    playable += 1;
                    stats.steps += 1;
                    stats.column_steps[lane] += 1;
                    if lane < left_end {
                        stats.left.steps += 1;
                    } else {
                        stats.right.steps += 1;
                    }
                    if matches!(note.kind, NoteKind::HoldStart) {
                        stats.holds += 1;
                    } else if matches!(note.kind, NoteKind::RollStart) {
                        stats.rolls += 1;
                    }
                }
                NoteKind::Mine => stats.mines += 1,
                NoteKind::Fake => stats.fakes += 1,
                NoteKind::Empty | NoteKind::HoldEnd | NoteKind::KeySound => {}
            }
        }
        if playable > 0 {
            let measure = row.div_euclid(measure_rows);
            *measure_notes.entry(measure).or_default() += playable;
        }
        match playable {
            2 => stats.jumps += 1,
            3 => stats.hands += 1,
            4 => stats.quads += 1,
            5 => stats.quints += 1,
            6 => stats.sexts += 1,
            _ => {}
        }
        timed.push((seconds, kinds));
    }

    stats.duration_seconds = match scoped_duration {
        Some(duration) => duration.max(0.0),
        None => {
            if first <= last {
                (last - first).max(0.0)
            } else {
                0.0
            }
        }
    };

    stats.trill_notes = count_trills(lanes, left_end, &timed);
    if stats.brackets_available {
        let (brackets, half_brackets) = count_brackets(lanes, left_end, &timed);
        stats.brackets = brackets;
        stats.half_brackets = half_brackets;
    }
    let span = stats.duration_seconds;
    stats.note_density = count_density(stats.steps, span);
    stats.peak_density = peak_measure_density(&measure_notes, measure_rows, &row_seconds, interval);
    for lane in 0..lanes {
        stats.column_density[lane] = count_density(stats.column_steps[lane], span);
    }
    stats.left.density = count_density(stats.left.steps, span);
    stats.right.density = count_density(stats.right.steps, span);
    stats.trill_density = count_density(stats.trill_notes, span);
    stats
}

const DENSITY_BIN_SECONDS: f64 = 0.5;

/// How to draw the optional MSD overlay on the density graph.
#[derive(Clone, Copy, Debug)]
pub enum TimelineMsd<'a> {
    None,
    /// Interval ratings already aligned to song time.
    Series(&'a [(f64, f64)]),
    /// Scale each bin's NPS so the mean sits at this overall MSD.
    ScaleTo(f64),
}

/// One half-second column on the Chart Information density graph.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct DensityPoint {
    pub time: f64,
    pub nps: f64,
    pub msd: Option<f64>,
}

/// NPS / local MSD samples from the start of the song to `end`.
#[derive(Clone, Debug, PartialEq)]
pub struct DensityTimeline {
    pub start: f64,
    pub end: f64,
    pub average_nps: f64,
    pub has_msd: bool,
    pub y_max: f64,
    pub points: Vec<DensityPoint>,
}

impl DensityTimeline {
    pub fn y_max(&self) -> f64 {
        self.y_max
    }

    pub fn time_at(&self, fraction: f64) -> f64 {
        let span = (self.end - self.start).max(1.0e-6);
        self.start + fraction.clamp(0.0, 1.0) * span
    }

    pub fn sample_at(&self, time: f64) -> Option<DensityPoint> {
        if self.points.is_empty() {
            return None;
        }
        let index = ((time - self.start) / DENSITY_BIN_SECONDS).floor() as isize;
        let index = index.clamp(0, self.points.len() as isize - 1) as usize;
        self.points.get(index).copied()
    }
}

/// Half-second NPS (and optional local MSD) from `start` to `end`.
pub fn build_density_timeline(
    chart: &Chart,
    row_seconds: impl Fn(i64) -> f64,
    start: f64,
    end: f64,
    average_nps: Option<f64>,
    msd: TimelineMsd<'_>,
) -> DensityTimeline {
    let start = start.min(end);
    let end = end.max(start + DENSITY_BIN_SECONDS);
    let count = (((end - start) / DENSITY_BIN_SECONDS).ceil() as usize).max(1);
    let mut notes = vec![0_u32; count];
    for (row, row_notes) in &chart.notes {
        let playable = row_notes
            .iter()
            .filter(|note| is_playable(note.kind))
            .count();
        if playable == 0 {
            continue;
        }
        let time = row_seconds(*row);
        if time < start || time > end {
            continue;
        }
        let index = (((time - start) / DENSITY_BIN_SECONDS).floor() as usize).min(count - 1);
        notes[index] += playable as u32;
    }
    let mut points: Vec<DensityPoint> = notes
        .into_iter()
        .enumerate()
        .map(|(index, count)| {
            let time = start + index as f64 * DENSITY_BIN_SECONDS;
            DensityPoint {
                time,
                nps: count as f64 / DENSITY_BIN_SECONDS,
                msd: None,
            }
        })
        .collect();
    let mean = if count > 0 {
        points.iter().map(|point| point.nps).sum::<f64>() / count as f64
    } else {
        0.0
    };
    let has_msd = match msd {
        TimelineMsd::None => false,
        TimelineMsd::Series(series) => {
            fill_msd_from_series(&mut points, series);
            true
        }
        TimelineMsd::ScaleTo(overall) => {
            let scale = if mean > 1.0e-6 { overall / mean } else { 0.0 };
            for point in &mut points {
                point.msd = Some(point.nps * scale);
            }
            true
        }
    };
    let average_nps = average_nps.unwrap_or(mean).max(0.0);
    let peak = points
        .iter()
        .map(|point| point.nps.max(point.msd.unwrap_or(0.0)))
        .fold(average_nps, f64::max);
    DensityTimeline {
        start,
        end,
        average_nps,
        has_msd,
        y_max: (peak * 1.12).max(1.0),
        points,
    }
}

fn fill_msd_from_series(points: &mut [DensityPoint], series: &[(f64, f64)]) {
    let mut cursor = 0;
    for point in points {
        while cursor + 1 < series.len() && series[cursor + 1].0 <= point.time + 1.0e-9 {
            cursor += 1;
        }
        point.msd = series
            .get(cursor)
            .filter(|(start, _)| *start <= point.time + 1.0e-9)
            .map(|(_, value)| *value);
    }
}

/// `(time, bpm)` at each `#BPMS` change, sorted by time.
pub fn bpm_curve(
    bpms: &[BpmSegment],
    stops: &[StopSegment],
    offset_seconds: f64,
) -> Vec<(f64, f64)> {
    let mut segments: Vec<BpmSegment> = bpms
        .iter()
        .copied()
        .filter(|segment| segment.bpm > 0.0)
        .collect();
    segments.sort_by_key(|segment| segment.row);
    segments
        .into_iter()
        .map(|segment| {
            (
                row_time_seconds(bpms, stops, offset_seconds, segment.row),
                segment.bpm,
            )
        })
        .collect()
}

/// Last curve entry whose time is at or before `seconds`.
pub fn bpm_from_curve(curve: &[(f64, f64)], seconds: f64) -> f64 {
    let index = curve.partition_point(|(time, _)| *time <= seconds + 1.0e-9);
    if index == 0 {
        curve.first().map(|(_, bpm)| *bpm).unwrap_or(0.0)
    } else {
        curve[index - 1].1
    }
}

/// Tempo in effect at `seconds` from `#OFFSET`, `#BPMS`, and `#STOPS`.
pub fn bpm_at_seconds(
    bpms: &[BpmSegment],
    stops: &[StopSegment],
    offset_seconds: f64,
    seconds: f64,
) -> f64 {
    let mut segments: Vec<BpmSegment> = bpms
        .iter()
        .copied()
        .filter(|segment| segment.bpm > 0.0)
        .collect();
    segments.sort_by_key(|segment| segment.row);
    let Some(first) = segments.first() else {
        return 0.0;
    };
    let mut current = first.bpm;
    for segment in &segments {
        if row_time_seconds(bpms, stops, offset_seconds, segment.row) <= seconds + 1.0e-9 {
            current = segment.bpm;
        } else {
            break;
        }
    }
    current
}

/// `count / span`. Empty series and a zero span stay unset.
fn count_density(count: usize, span: f64) -> Option<f64> {
    (count > 0 && span > 1.0e-6).then_some(count as f64 / span)
}

/// Highest notes-per-second among measures. A region clips each measure to that interval.
fn peak_measure_density(
    measure_notes: &std::collections::BTreeMap<i64, usize>,
    measure_rows: i64,
    row_seconds: impl Fn(i64) -> f64,
    interval: Option<(f64, f64)>,
) -> Option<f64> {
    let mut peak = None;
    for (measure, count) in measure_notes {
        if *count == 0 {
            continue;
        }
        let start_row = measure * measure_rows;
        let mut start = row_seconds(start_row);
        let mut end = row_seconds(start_row + measure_rows);
        if let Some((interval_start, interval_end)) = interval {
            start = start.max(interval_start);
            end = end.min(interval_end);
        }
        let duration = end - start;
        if duration <= 1.0e-6 {
            continue;
        }
        let rate = *count as f64 / duration;
        peak = Some(peak.map_or(rate, |best: f64| best.max(rate)));
    }
    peak
}

fn counts_toward_span(kind: NoteKind) -> bool {
    !matches!(
        kind,
        NoteKind::Empty | NoteKind::HoldEnd | NoteKind::KeySound
    )
}

fn is_playable(kind: NoteKind) -> bool {
    matches!(
        kind,
        NoteKind::Tap | NoteKind::HoldStart | NoteKind::RollStart | NoteKind::Lift
    )
}

/// Hash of every non-empty cell in `chart.notes`, for cache keys and invalidation.
pub fn chart_note_data_fingerprint(chart: &Chart) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    chart.lane_count().hash(&mut hasher);
    for (row, notes) in &chart.notes {
        row.hash(&mut hasher);
        for (lane, note) in notes.iter().enumerate() {
            if note.kind == NoteKind::Empty {
                continue;
            }
            lane.hash(&mut hasher);
            note_fingerprint_discriminant(note.kind).hash(&mut hasher);
            note.player.hash(&mut hasher);
        }
    }
    hasher.finish()
}

fn note_fingerprint_discriminant(kind: NoteKind) -> u8 {
    match kind {
        NoteKind::Empty => 0,
        NoteKind::Tap => 1,
        NoteKind::HoldStart => 2,
        NoteKind::HoldEnd => 3,
        NoteKind::RollStart => 4,
        NoteKind::Mine => 5,
        NoteKind::Lift => 6,
        NoteKind::Fake => 7,
        NoteKind::KeySound => 8,
    }
}

/// Left hand is the first half. The center column of an odd layout is the
/// first column of the right hand.
pub fn chart_hand_bounds(lanes: usize) -> (usize, usize) {
    let left = lanes / 2;
    (left, left)
}

fn hand_bounds(lanes: usize) -> (usize, usize) {
    chart_hand_bounds(lanes)
}

/// `(left_outer, center, right_outer)` triplets inside one hand, matching bracket counting.
pub fn hand_bracket_triplets(hand_start: usize, hand_end: usize) -> Vec<(usize, usize, usize)> {
    if hand_end.saturating_sub(hand_start) < 3 {
        return Vec::new();
    }
    let first_center = hand_start + 1;
    let last_center = hand_end.saturating_sub(1);
    (first_center..last_center)
        .map(|center| (center - 1, center, center + 1))
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum HandEvent {
    Single(usize),
    Break,
}

fn count_trills(lanes: usize, left_end: usize, rows: &[(f64, Vec<NoteKind>)]) -> usize {
    count_hand_trills(rows, 0, left_end) + count_hand_trills(rows, left_end, lanes)
}

fn count_hand_trills(rows: &[(f64, Vec<NoteKind>)], start: usize, end: usize) -> usize {
    if end.saturating_sub(start) < 2 {
        return 0;
    }
    let mut events = Vec::new();
    for (_seconds, kinds) in rows {
        let mut hit = None;
        let mut playable = 0;
        for lane in start..end {
            if kinds.get(lane).copied().is_some_and(is_playable) {
                playable += 1;
                hit = Some(lane);
            }
        }
        if playable == 0 {
            continue;
        }
        events.push(if playable == 1 {
            HandEvent::Single(hit.unwrap_or(start))
        } else {
            HandEvent::Break
        });
    }

    let mut notes = 0;
    let mut index = 0;
    while index < events.len() {
        let HandEvent::Single(first) = events[index] else {
            index += 1;
            continue;
        };
        let mut second = None;
        let mut length = 1;
        let mut cursor = index + 1;
        while cursor < events.len() {
            let HandEvent::Single(lane) = events[cursor] else {
                break;
            };
            match second {
                None => {
                    if lane == first {
                        break;
                    }
                    second = Some(lane);
                }
                Some(other) => {
                    let expected = if length % 2 == 0 { first } else { other };
                    if lane != expected {
                        break;
                    }
                }
            }
            length += 1;
            cursor += 1;
        }
        if length >= TRILL_MIN_NOTES && second.is_some() {
            notes += length;
            index = cursor;
        } else {
            index += 1;
        }
    }
    notes
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BracketEvent {
    Outers,
    Center,
    Other,
}

fn count_brackets(lanes: usize, left_end: usize, rows: &[(f64, Vec<NoteKind>)]) -> (usize, usize) {
    let mut brackets = 0;
    let mut half_brackets = 0;
    for hand in [0..left_end, left_end..lanes] {
        if hand.len() < 3 {
            continue;
        }
        // A center needs both immediate neighbors inside this hand.
        let first_center = hand.start + 1;
        let last_center = hand.end - 1;
        for center in first_center..last_center {
            let (full, half) = count_bracket_lane(rows, center - 1, center, center + 1);
            brackets += full;
            half_brackets += half;
        }
    }
    (brackets, half_brackets)
}

fn count_bracket_lane(
    rows: &[(f64, Vec<NoteKind>)],
    left: usize,
    center: usize,
    right: usize,
) -> (usize, usize) {
    let mut events = Vec::new();
    for (_, kinds) in rows {
        let left_hit = kinds.get(left).copied().is_some_and(is_playable);
        let center_hit = kinds.get(center).copied().is_some_and(is_playable);
        let right_hit = kinds.get(right).copied().is_some_and(is_playable);
        if !left_hit && !center_hit && !right_hit {
            continue;
        }
        events.push(if left_hit && right_hit && !center_hit {
            BracketEvent::Outers
        } else if center_hit && !left_hit && !right_hit {
            BracketEvent::Center
        } else {
            BracketEvent::Other
        });
    }

    let mut brackets = 0;
    let mut half_brackets = 0;
    let mut index = 0;
    while index < events.len() {
        if events[index] == BracketEvent::Outers
            && events.get(index + 1) == Some(&BracketEvent::Center)
        {
            // Every outers-to-center move is a half bracket, even when the
            // outers come back and the same move is also a full bracket.
            half_brackets += 1;
            if events.get(index + 2) == Some(&BracketEvent::Outers) {
                brackets += 1;
            }
            // The closing outers can open the next bracket.
            index += 2;
            continue;
        }
        index += 1;
    }
    (brackets, half_brackets)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Note;

    fn chart(step_type: &str, rows: Vec<(i64, Vec<Note>)>) -> Chart {
        Chart {
            step_type: step_type.to_owned(),
            notes: rows.into_iter().collect(),
            ..Chart::default()
        }
    }

    fn tap(lanes: usize, columns: &[usize]) -> Vec<Note> {
        notes(lanes, columns, NoteKind::Tap)
    }

    fn notes(lanes: usize, columns: &[usize], kind: NoteKind) -> Vec<Note> {
        let mut row = vec![Note::default(); lanes];
        for column in columns {
            row[*column].kind = kind;
        }
        row
    }

    fn analyze(chart: &Chart) -> ChartStats {
        analyze_chart(chart, |_| true, |row| row as f64, None, None)
    }

    #[test]
    fn chord_notes_count_toward_hand_density() {
        let mut chart = chart("dance-single", vec![(0, tap(4, &[0, 3]))]);
        let both = analyze(&chart);
        assert_eq!(both.steps, 2);
        assert_eq!(both.left.steps, 1);
        assert_eq!(both.right.steps, 1);
        let fp_both = chart_note_data_fingerprint(&chart);

        chart.notes.get_mut(&0).unwrap()[3].kind = NoteKind::Empty;
        chart
            .notes
            .retain(|_, notes| notes.iter().any(|note| note.kind != NoteKind::Empty));
        let left_only = analyze(&chart);
        assert_eq!(left_only.steps, 1);
        assert_eq!(left_only.left.steps, 1);
        assert_eq!(left_only.right.steps, 0);
        assert_ne!(chart_note_data_fingerprint(&chart), fp_both);
    }

    fn chords_count_exact_sizes_and_ignore_mines() {
        let chart = chart(
            "dance-single",
            vec![
                (0, tap(4, &[0, 1])),
                (48, tap(4, &[0, 1, 2])),
                (96, tap(4, &[0, 1, 2, 3])),
                (144, notes(4, &[0], NoteKind::Mine)),
                (192, {
                    let mut row = tap(4, &[0, 1]);
                    row[2].kind = NoteKind::Mine;
                    row
                }),
            ],
        );
        let stats = analyze(&chart);
        assert_eq!(stats.jumps, 2);
        assert_eq!(stats.hands, 1);
        assert_eq!(stats.quads, 1);
        assert_eq!(stats.mines, 2);
        assert_eq!(stats.steps, 2 + 3 + 4 + 2);
    }

    #[test]
    fn holds_rolls_fakes_and_lifts_are_listed() {
        let stats = analyze(&chart(
            "dance-single",
            vec![
                (0, notes(4, &[0], NoteKind::HoldStart)),
                (48, notes(4, &[0], NoteKind::HoldEnd)),
                (96, notes(4, &[1], NoteKind::RollStart)),
                (144, notes(4, &[1], NoteKind::HoldEnd)),
                (192, notes(4, &[2], NoteKind::Fake)),
                (240, notes(4, &[3], NoteKind::Lift)),
            ],
        ));
        assert_eq!(stats.holds, 1);
        assert_eq!(stats.rolls, 1);
        assert_eq!(stats.fakes, 1);
        assert_eq!(stats.steps, 3);
        assert_eq!(stats.column_steps, vec![1, 1, 0, 1]);
    }

    #[test]
    fn odd_layouts_give_the_center_column_to_the_right_hand() {
        let chart = chart(
            "pump-single",
            vec![(0, tap(5, &[0])), (48, tap(5, &[2])), (96, tap(5, &[4]))],
        );
        let stats = analyze(&chart);
        assert_eq!((stats.left.start, stats.left.end), (0, 2));
        assert_eq!((stats.right.start, stats.right.end), (2, 5));
        assert_eq!(stats.left.steps, 1);
        assert_eq!(stats.right.steps, 2);
    }

    #[test]
    fn four_key_trill_is_one_hand_only() {
        let left = chart(
            "dance-single",
            (0..8)
                .map(|index| (index as i64 * 12, tap(4, &[index % 2])))
                .collect(),
        );
        assert_eq!(analyze(&left).trill_notes, 8);

        let across = chart(
            "dance-single",
            (0..8)
                .map(|index| (index as i64 * 12, tap(4, &[1 + (index % 2)])))
                .collect(),
        );
        assert_eq!(analyze(&across).trill_notes, 0);
    }

    #[test]
    fn a_chord_breaks_a_trill_and_three_notes_are_too_short() {
        let short = chart(
            "dance-single",
            vec![(0, tap(4, &[0])), (12, tap(4, &[1])), (24, tap(4, &[0]))],
        );
        assert_eq!(analyze(&short).trill_notes, 0);

        let broken = chart(
            "dance-single",
            vec![
                (0, tap(4, &[0])),
                (12, tap(4, &[1])),
                (24, tap(4, &[0])),
                (36, tap(4, &[1])),
                (48, tap(4, &[0, 1])),
                (60, tap(4, &[0])),
                (72, tap(4, &[1])),
                (84, tap(4, &[0])),
                (96, tap(4, &[1])),
            ],
        );
        assert_eq!(analyze(&broken).trill_notes, 8);
    }

    #[test]
    fn six_key_brackets_and_half_brackets() {
        let full = chart(
            "dance-solo",
            vec![
                (0, tap(6, &[0, 2])),
                (12, tap(6, &[1])),
                (24, tap(6, &[0, 2])),
            ],
        );
        let stats = analyze(&full);
        assert!(stats.brackets_available);
        assert_eq!(stats.brackets, 1);
        assert_eq!(stats.half_brackets, 1);

        let half = chart("dance-solo", vec![(0, tap(6, &[3, 5])), (12, tap(6, &[4]))]);
        let stats = analyze(&half);
        assert_eq!(stats.brackets, 0);
        assert_eq!(stats.half_brackets, 1);

        // Outers, center, outers, center: one finished bracket and both
        // outers-to-center moves.
        let both = chart(
            "dance-solo",
            vec![
                (0, tap(6, &[0, 2])),
                (12, tap(6, &[1])),
                (24, tap(6, &[0, 2])),
                (36, tap(6, &[1])),
            ],
        );
        let stats = analyze(&both);
        assert_eq!(stats.brackets, 1);
        assert_eq!(stats.half_brackets, 2);
    }

    #[test]
    fn repeated_outers_count_as_separate_brackets() {
        let chart = chart(
            "dance-solo",
            vec![
                (0, tap(6, &[0, 2])),
                (12, tap(6, &[1])),
                (24, tap(6, &[0, 2])),
                (36, tap(6, &[1])),
                (48, tap(6, &[0, 2])),
            ],
        );
        let stats = analyze(&chart);
        assert_eq!(stats.brackets, 2);
        assert_eq!(stats.half_brackets, 2);
    }

    #[test]
    fn streams_and_single_outers_are_not_brackets() {
        let stream = chart(
            "dance-solo",
            vec![
                (0, tap(6, &[0])),
                (12, tap(6, &[2])),
                (24, tap(6, &[1])),
                (36, tap(6, &[0])),
                (48, tap(6, &[2])),
            ],
        );
        let stats = analyze(&stream);
        assert_eq!(stats.brackets, 0);
        assert_eq!(stats.half_brackets, 0);

        let one_outer = chart(
            "dance-solo",
            vec![(0, tap(6, &[0])), (12, tap(6, &[1])), (24, tap(6, &[0, 2]))],
        );
        let stats = analyze(&one_outer);
        assert_eq!(stats.brackets, 0);
        assert_eq!(stats.half_brackets, 0);
    }

    #[test]
    fn seven_key_brackets_require_neighboring_outers() {
        let valid = chart(
            "kb7-single",
            vec![
                (0, tap(7, &[3, 5])),
                (12, tap(7, &[4])),
                (24, tap(7, &[3, 5])),
            ],
        );
        assert_eq!(analyze(&valid).brackets, 1);

        let invalid = chart(
            "kb7-single",
            vec![
                (0, tap(7, &[3, 6])),
                (12, tap(7, &[5])),
                (24, tap(7, &[3, 6])),
            ],
        );
        let stats = analyze(&invalid);
        assert_eq!(stats.brackets, 0);
        assert_eq!(stats.half_brackets, 0);
    }

    #[test]
    fn brackets_start_at_five_columns() {
        let chart = chart(
            "dance-single",
            vec![
                (0, tap(4, &[0, 2])),
                (12, tap(4, &[1])),
                (24, tap(4, &[0, 2])),
            ],
        );
        let stats = analyze(&chart);
        assert!(!stats.brackets_available);
        assert_eq!(stats.brackets, 0);
        assert_eq!(stats.half_brackets, 0);
    }

    #[test]
    fn five_key_bracket_uses_the_right_hand() {
        let chart = chart(
            "pump-single",
            vec![
                (0, tap(5, &[2, 4])),
                (12, tap(5, &[3])),
                (24, tap(5, &[2, 4])),
            ],
        );
        assert_eq!(analyze(&chart).brackets, 1);
    }

    #[test]
    fn region_filter_limits_counts_and_uses_the_region_length() {
        let chart = chart(
            "dance-single",
            vec![(0, tap(4, &[0])), (48, tap(4, &[0, 1])), (96, tap(4, &[1]))],
        );
        let stats = analyze_chart(
            &chart,
            |row| (48..=96).contains(&row),
            |row| row as f64,
            Some(2.0),
            Some((48.0, 96.0)),
        );
        assert_eq!(stats.steps, 3);
        assert_eq!(stats.jumps, 1);
        assert_eq!(stats.duration_seconds, 2.0);
        assert_eq!(stats.note_density(), Some(1.5));
    }

    #[test]
    fn whole_chart_density_uses_the_first_to_last_span() {
        let chart = chart("dance-single", vec![(0, tap(4, &[0])), (48, tap(4, &[1]))]);
        let stats = analyze_chart(&chart, |_| true, |row| row as f64 / 48.0, None, None);
        assert_eq!(stats.duration_seconds, 1.0);
        assert_eq!(stats.note_density(), Some(2.0));
        assert_eq!(stats.rate(stats.column_steps[0]), Some(1.0));
    }

    #[test]
    fn density_is_the_note_count_divided_by_the_span() {
        let gap = 1.15 / 6.0;
        let rows = [
            vec![3],
            vec![2],
            vec![3],
            vec![2, 0],
            vec![1],
            vec![0],
            vec![1],
        ];
        let stats = density_at_gap(gap, &rows);
        let span = 6.0 * gap;
        assert!((stats.duration_seconds - span).abs() < 1.0e-9);
        assert_eq!(stats.steps, 8);
        assert_close(stats.note_density(), 8.0 / span);
        assert_close(stats.left.density, stats.left.steps as f64 / span);
        assert_close(stats.right.density, stats.right.steps as f64 / span);
        assert_eq!(stats.trill_notes, 8);
        assert_close(stats.trill_density, 8.0 / span);
        for (count, density) in stats.column_steps.iter().zip(&stats.column_density) {
            assert_close(*density, *count as f64 / span);
        }
    }

    #[test]
    fn density_uses_the_whole_span_rather_than_the_busiest_second() {
        let chart = chart(
            "dance-single",
            vec![
                (0, tap(4, &[0])),
                (1, tap(4, &[0])),
                (2, tap(4, &[0])),
                (3, tap(4, &[0])),
                (4, tap(4, &[0])),
                (100, tap(4, &[1])),
            ],
        );
        let stats = analyze_chart(
            &chart,
            |_| true,
            |row| if row < 10 { row as f64 * 0.1 } else { 10.0 },
            None,
            None,
        );
        assert!((stats.duration_seconds - 10.0).abs() < 1.0e-9);
        assert_close(stats.note_density(), 0.6);
        assert_close(stats.column_density[0], 0.5);
        assert_close(stats.column_density[1], 0.1);
        assert_close(stats.left.density, 0.6);
    }

    #[test]
    fn peak_density_is_the_busiest_measure() {
        let measure = ROWS_PER_BEAT * 4;
        let mut notes = Vec::new();
        for index in 0..8 {
            notes.push((index * 12, tap(4, &[0])));
        }
        notes.push((measure, tap(4, &[0])));
        notes.push((measure + ROWS_PER_BEAT, tap(4, &[1])));
        let chart = chart("dance-single", notes);
        let stats = analyze_chart(
            &chart,
            |_| true,
            |row| row as f64 / ROWS_PER_BEAT as f64,
            None,
            None,
        );
        assert_close(stats.peak_density, 2.0);
    }

    #[test]
    fn peak_density_clips_a_measure_to_the_selected_interval() {
        let mut notes = Vec::new();
        for index in 0..8 {
            notes.push((index * 12, tap(4, &[0])));
        }
        let chart = chart("dance-single", notes);
        let stats = analyze_chart(
            &chart,
            |row| row < ROWS_PER_BEAT * 2,
            |row| row as f64 / ROWS_PER_BEAT as f64,
            Some(2.0),
            Some((0.0, 2.0)),
        );
        assert_eq!(stats.steps, 8);
        assert_close(stats.peak_density, 4.0);
    }

    #[test]
    fn hand_balance_leans_toward_the_heavier_hand() {
        let even = chart("dance-single", vec![(0, tap(4, &[0])), (48, tap(4, &[2]))]);
        assert_eq!(analyze(&even).hand_balance_percent(), Some(50.0));

        let left = chart(
            "dance-single",
            vec![(0, tap(4, &[0, 1])), (48, tap(4, &[2]))],
        );
        let left_balance = analyze(&left).hand_balance_percent().unwrap();
        assert!((left_balance - 100.0 / 3.0).abs() < 1.0e-9);

        let right = chart(
            "dance-single",
            vec![(0, tap(4, &[0])), (48, tap(4, &[2, 3]))],
        );
        let right_balance = analyze(&right).hand_balance_percent().unwrap();
        assert!((right_balance - 200.0 / 3.0).abs() < 1.0e-9);

        let empty = chart("dance-single", vec![]);
        assert_eq!(analyze(&empty).hand_balance_percent(), None);
    }

    #[test]
    fn density_timeline_bins_nps_and_carries_msd() {
        let chart = chart(
            "dance-single",
            vec![(0, tap(4, &[0])), (1, tap(4, &[1])), (2, tap(4, &[2, 3]))],
        );
        let timeline = build_density_timeline(
            &chart,
            |row| row as f64 * 0.1,
            0.0,
            1.0,
            Some(8.0),
            TimelineMsd::Series(&[(0.0, 12.5)]),
        );
        assert_eq!(timeline.average_nps, 8.0);
        assert!(timeline.has_msd);
        assert!((timeline.points[0].nps - 8.0).abs() < 1.0e-9);
        assert_eq!(timeline.points[0].msd, Some(12.5));
        assert_eq!(timeline.sample_at(0.1).unwrap().nps, 8.0);
        assert!((timeline.time_at(0.0) - 0.0).abs() < 1.0e-9);
        assert!((timeline.time_at(1.0) - 1.0).abs() < 1.0e-9);
    }

    #[test]
    fn density_timeline_can_scale_nps_to_overall_msd() {
        let chart = chart("dance-single", vec![(0, tap(4, &[0])), (1, tap(4, &[1]))]);
        let timeline = build_density_timeline(
            &chart,
            |row| row as f64 * 0.25,
            0.0,
            1.0,
            None,
            TimelineMsd::ScaleTo(10.0),
        );
        assert!(timeline.has_msd);
        let mean_msd: f64 = timeline
            .points
            .iter()
            .filter_map(|point| point.msd)
            .sum::<f64>()
            / timeline.points.len() as f64;
        assert!((mean_msd - 10.0).abs() < 1.0e-9);
    }

    #[test]
    fn bpm_at_seconds_follows_bpm_changes() {
        let bpms = [
            BpmSegment { row: 0, bpm: 120.0 },
            BpmSegment {
                row: ROWS_PER_BEAT * 4,
                bpm: 180.0,
            },
        ];
        assert!((bpm_at_seconds(&bpms, &[], 0.0, 0.0) - 120.0).abs() < 1.0e-9);
        assert!((bpm_at_seconds(&bpms, &[], 0.0, 3.0) - 180.0).abs() < 1.0e-9);
        let curve = bpm_curve(&bpms, &[], 0.0);
        assert!((bpm_from_curve(&curve, 0.0) - 120.0).abs() < 1.0e-9);
        assert!((bpm_from_curve(&curve, 3.0) - 180.0).abs() < 1.0e-9);
    }

    fn assert_close(actual: Option<f64>, expected: f64) {
        let actual = actual.expect("missing density");
        assert!(
            (actual - expected).abs() < 1.0e-9,
            "density {actual} != {expected}"
        );
    }

    fn density_at_gap(gap: f64, columns: &[Vec<usize>]) -> ChartStats {
        let chart = chart(
            "dance-single",
            columns
                .iter()
                .enumerate()
                .map(|(index, columns)| (index as i64, tap(4, columns)))
                .collect(),
        );
        analyze_chart(&chart, |_| true, |row| row as f64 * gap, None, None)
    }

    #[test]
    fn density_timeline_ignores_notes_outside_the_window() {
        let chart = chart(
            "dance-single",
            vec![(0, tap(4, &[0])), (5, tap(4, &[1])), (20, tap(4, &[2]))],
        );
        let timeline = build_density_timeline(
            &chart,
            |row| row as f64 * 0.1,
            0.4,
            1.0,
            None,
            TimelineMsd::None,
        );
        assert!(!timeline.has_msd);
        assert_eq!(
            timeline.sample_at(-1.0).unwrap().time,
            timeline.points[0].time
        );
        assert_eq!(
            timeline.sample_at(99.0).unwrap().time,
            timeline.points.last().unwrap().time
        );
        let total_notes: f64 = timeline.points.iter().map(|point| point.nps * 0.5).sum();
        assert!((total_notes - 1.0).abs() < 1.0e-9);
    }

    #[test]
    fn density_timeline_fills_msd_from_a_stepped_series() {
        let chart = chart("dance-single", vec![(0, tap(4, &[0]))]);
        let series = [(0.0, 4.0), (1.0, 9.0)];
        let timeline = build_density_timeline(
            &chart,
            |_| 0.0,
            0.0,
            2.0,
            None,
            TimelineMsd::Series(&series),
        );
        assert!(timeline.has_msd);
        assert_eq!(
            timeline.sample_at(0.2).and_then(|point| point.msd),
            Some(4.0)
        );
        assert_eq!(
            timeline.sample_at(1.2).and_then(|point| point.msd),
            Some(9.0)
        );
    }

    #[test]
    fn empty_chart_still_builds_a_density_timeline() {
        let chart = chart("dance-single", vec![]);
        let timeline = build_density_timeline(&chart, |_| 0.0, 0.0, 1.0, None, TimelineMsd::None);
        assert!(!timeline.points.is_empty());
        assert!(timeline.points.iter().all(|point| point.nps == 0.0));
        assert!(timeline.y_max() >= 1.0);
    }

    #[test]
    fn stops_delay_rows_after_the_stop() {
        let bpms = [BpmSegment { row: 0, bpm: 120.0 }];
        let stops = [StopSegment {
            row: ROWS_PER_BEAT,
            seconds: 1.0,
            ..StopSegment::default()
        }];
        assert!((row_time_seconds(&bpms, &stops, 0.0, 0) - 0.0).abs() < 1e-9);
        assert!((row_time_seconds(&bpms, &stops, 0.0, ROWS_PER_BEAT) - 0.5).abs() < 1e-9);
        assert!((row_time_seconds(&bpms, &stops, 0.0, ROWS_PER_BEAT * 2) - 2.0).abs() < 1e-9);
    }
}
