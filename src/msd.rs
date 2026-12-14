// SPDX-License-Identifier: GPL-3.0-or-later

//! A six-panel difficulty estimate inspired by Etterna's MinaCalc.
//!
//! The chart is divided into half-second intervals. Each skill produces a
//! local strain graph and `chisel` finds the skill required to retain 93% of
//! the notes. This measures clear difficulty rather than the average or the
//! single hardest instant.

use std::io::Write;
use std::path::Path;

use crate::model::{Chart, NoteKind};

const LANES: usize = 6;
const LANES_PER_FOOT: usize = 3;
const INTERVAL_SECONDS: f64 = 0.5;
const CLEAR_GOAL: f64 = 0.93;
const MAX_RATING: f64 = 200.0;
/// Brings interval strain onto a scale comparable to the human meters in
/// `msd-samples` without fitting a separate model per pack.
const OVERALL_SCALE: f64 = 1.04;
const SKILLS: [Skill; 5] = [
    Skill::Density,
    Skill::Dexterity,
    Skill::Jacks,
    Skill::Holds,
    Skill::Brackets,
];

#[derive(Clone, Copy, Debug, Default)]
struct TimedRow {
    time: f64,
    attacks: [u8; 2],
    held: [u8; 2],
}

#[derive(Clone, Copy, Debug, Default)]
struct Interval {
    note_points: f64,
    jack_points: f64,
    hold_points: f64,
    bracket_points: f64,
    chord_taps: f64,
    density: f64,
    dexterity: f64,
    jacks: f64,
    holds: f64,
    brackets: f64,
}

#[derive(Clone, Copy)]
enum Skill {
    Density,
    Dexterity,
    Jacks,
    Holds,
    Brackets,
}

/// One skill spoke on the Chart Information groove radar, clockwise from the top.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MsdAxis {
    pub name: &'static str,
    pub value: f64,
    pub tip: &'static str,
}

/// Overall 6k rating plus the five skills that feed it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MsdBreakdown {
    pub overall: f64,
    pub density: f64,
    pub dexterity: f64,
    pub jacks: f64,
    pub holds: f64,
    pub brackets: f64,
}

impl MsdBreakdown {
    pub const RADAR_FULL: f64 = 25.0;

    /// Pentagon order matching a DDR groove radar: top, then clockwise.
    pub fn radar_axes(self) -> [MsdAxis; 5] {
        [
            MsdAxis {
                name: "Density",
                value: self.density,
                tip: "How packed the notes are over time. Long, busy streams raise this.",
            },
            MsdAxis {
                name: "Dexterity",
                value: self.dexterity,
                tip: "Awkward one-note patterns and irregular rhythms. Mashable trills stay lower.",
            },
            MsdAxis {
                name: "Holds",
                value: self.holds,
                tip: "Tapping other notes while a note is already held. Isolated freezes stay low.",
            },
            MsdAxis {
                name: "Brackets",
                value: self.brackets,
                tip: "Outer-middle-outer 13-2-13 patterns. A couple of fast brackets do not define Overall.",
            },
            MsdAxis {
                name: "Jacks",
                value: self.jacks,
                tip: "Repeating the same column in a short gap. Chordjacks rate above a split stream.",
            },
        ]
    }

    pub fn into_view(self) -> MsdView {
        MsdView {
            heading: "MSD rating (6k)",
            overall_tip: concat!(
                "Estimated skill needed to clear about 93% of this dance-solo chart at 1.00x. ",
                "Density, dexterity, jacks, holds, brackets, and stamina contribute. Other ",
                "keymodes use a different calculator.",
            ),
            keymode_label: "6k",
            overall: self.overall,
            axes: self.radar_axes().to_vec(),
        }
    }
}

/// Chart Information MSD card: 4k MinaCalc, 6k estimator, or empty.
#[derive(Clone, Debug, PartialEq)]
pub struct MsdView {
    pub heading: &'static str,
    pub overall_tip: &'static str,
    pub keymode_label: &'static str,
    pub overall: f64,
    pub axes: Vec<MsdAxis>,
}

/// Rates `dance-single` with MinaCalc 4k skills and `dance-solo` with the 6k estimator.
pub fn analyze_msd(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<MsdView> {
    if let Some(breakdown) = crate::msd4::analyze_4k(chart, &include_row, &row_seconds) {
        return Some(breakdown.into_view());
    }
    analyze_6k(chart, include_row, row_seconds).map(MsdBreakdown::into_view)
}

/// Local half-second MSD for the density graph. `None` if this keymode has no calculator.
pub fn local_msd_series(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<Vec<(f64, f64)>> {
    if let Some(points) = crate::msd4::local_msd_series(chart, &include_row, &row_seconds) {
        return Some(points);
    }
    local_msd_series_6k(chart, include_row, row_seconds)
}

/// Estimates the 1.00x clear difficulty of a `dance-solo` chart.
///
/// `include_row` scopes the calculation (for example to the editor's selected
/// region). `row_seconds` must include BPM changes, stops, and the song offset.
/// Other keymodes return `None` without walking the notes.
pub fn estimate_6k(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<f64> {
    analyze_6k(chart, include_row, row_seconds).map(|breakdown| breakdown.overall)
}

/// Same as [`estimate_6k`], including the five skill ratings for the radar.
pub fn analyze_6k(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<MsdBreakdown> {
    if !chart.step_type.trim().eq_ignore_ascii_case("dance-solo") || chart.lane_count() != LANES {
        return None;
    }

    let rows = collect_rows(chart, &include_row, &row_seconds);
    if rows.is_empty() {
        return Some(MsdBreakdown {
            overall: 0.0,
            density: 0.0,
            dexterity: 0.0,
            jacks: 0.0,
            holds: 0.0,
            brackets: 0.0,
        });
    }
    Some(breakdown_intervals(&build_intervals(&rows)))
}

fn local_msd_series_6k(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<Vec<(f64, f64)>> {
    if !chart.step_type.trim().eq_ignore_ascii_case("dance-solo") || chart.lane_count() != LANES {
        return None;
    }
    let rows = collect_rows(chart, &include_row, &row_seconds);
    if rows.is_empty() {
        return Some(Vec::new());
    }
    let origin = rows[0].time;
    let intervals = build_intervals(&rows);
    Some(
        intervals[0]
            .iter()
            .zip(intervals[1].iter())
            .enumerate()
            .map(|(index, (left, right))| {
                let value = SKILLS
                    .into_iter()
                    .map(|skill| strain(left, skill).max(strain(right, skill)))
                    .fold(0.0_f64, f64::max)
                    * OVERALL_SCALE;
                (origin + index as f64 * INTERVAL_SECONDS, value.max(0.0))
            })
            .collect(),
    )
}

/// How far the estimate sits from the player's sense of the chart.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RatingFeedback {
    TooLow,
    ABitLow,
    Accurate,
    ABitHigh,
    TooHigh,
}

impl RatingFeedback {
    pub fn as_user_text(self) -> &'static str {
        match self {
            Self::TooLow => "rated too low",
            Self::ABitLow => "rated a bit low",
            Self::Accurate => "rated accurately",
            Self::ABitHigh => "rated a bit high",
            Self::TooHigh => "rated too high",
        }
    }
}

/// One MSD rating judgment to append to `feedback.txt`.
pub fn format_rating_feedback(
    song_name: &str,
    file_path: &str,
    level_name: &str,
    meter: u16,
    estimated: Option<f64>,
    verdict: RatingFeedback,
    notes: &str,
) -> String {
    let estimated = estimated.map_or_else(|| "--".to_owned(), |rating| format!("{rating:.3}"));
    let verdict = verdict.as_user_text();
    let mut block = format!(
        "{song_name}\n{file_path}\n{level_name}, {meter}, {estimated}\nUser Feedback: {verdict}\n"
    );
    let notes = notes.trim();
    if !notes.is_empty() {
        block.push_str("Additional notes ");
        block.push_str(notes);
        block.push('\n');
    }
    block
}

/// Appends a rating-feedback block to `path`, separated from earlier entries.
pub fn append_rating_feedback_file(path: &Path, block: &str) -> std::io::Result<()> {
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    if file.metadata()?.len() > 0 {
        writeln!(file)?;
    }
    write!(file, "{block}")
}

fn breakdown_intervals(intervals: &[Vec<Interval>; 2]) -> MsdBreakdown {
    // Stamina is applied to every skill before Overall is chosen. Otherwise a
    // sparse-but-peaky skill (a couple of fast brackets) can freeze the rating
    // and hide a long, harder grind on another skill.
    let mut ratings = SKILLS.map(|skill| chisel(intervals, skill, true));
    let total_notes: f64 = intervals.iter().flatten().map(|i| i.note_points).sum();
    let bracket_notes: f64 = intervals.iter().flatten().map(|i| i.bracket_points).sum();
    let coverage = if total_notes > 1.0e-6 {
        bracket_notes / total_notes
    } else {
        0.0
    };
    // A file is only a bracket file if enough of its notes are actually in
    // 13-2-13s. Two fast brackets must not outrank a 12-meter stream.
    ratings[4] *= (coverage / 0.12).clamp(0.0, 1.0);
    let hold_notes: f64 = intervals.iter().flatten().map(|i| i.hold_points).sum();
    let hold_coverage = if total_notes > 1.0e-6 {
        hold_notes / total_notes
    } else {
        0.0
    };
    let tapping = ratings[0].max(ratings[1]).max(ratings[2]);
    // A long freeze with only a handful of taps is not a hold chart
    // (Quakes / COSMIC RAY / Ember Lights). Dense hold-dexterity files
    // (Let me be your cure Edit) need the opposite: they were a meter low.
    if hold_coverage < 0.10 {
        ratings[3] = ratings[3].min(tapping + 0.75);
    } else {
        ratings[3] *= 1.0 + (hold_coverage - 0.10) * 1.05;
    }
    // Holds that actually sit under a stream (Night sky, WHA) are not the
    // sparse-freeze case: the cap does not bind, and players mark them too low.
    let genuine_hold_stream =
        (0.04..0.10).contains(&hold_coverage) && ratings[3] + 1.0e-6 < tapping + 0.75;
    let peak = ratings.iter().copied().fold(0.0_f64, f64::max);
    let bracket_leads = peak > 0.0 && ratings[4] >= peak * 0.98;
    // Stream files with a real 13-2-13 layer (Stratofortress, Heaven) play
    // harder than their tapping peak. Rare brackets (Happy Angel) stay near
    // the stream number. Bracket-led files (Blue Noah) already take Overall
    // from brackets; a full extra bump overshoots.
    let bracket_support = ((coverage - 0.05) / 0.07).clamp(0.0, 1.0);
    let bracket_weight = if bracket_leads { 0.018 } else { 0.045 };
    let combined =
        peak.max(aggregate_skill(&ratings)).max(0.0) + if genuine_hold_stream { 1.25 } else { 0.0 };
    let overall = compress_high_ratings(
        combined * OVERALL_SCALE,
        bracket_leads || genuine_hold_stream,
    ) * (1.0 + bracket_support * bracket_weight);
    let scaled = ratings.map(|rating| (rating * OVERALL_SCALE).max(0.0));
    MsdBreakdown {
        overall,
        density: scaled[0],
        dexterity: scaled[1],
        jacks: scaled[2],
        holds: scaled[3],
        brackets: scaled[4],
    }
}

/// Chord-heavy DPS files were running away past 23 while stream 20s lagged.
/// Soft-cap that tail so a 24+ estimate still sits near a 23 meter.
/// Bracket-led files and genuine hold-streams are already gated; flattening
/// them hides charts that players mark too low (WHA, Night sky).
fn compress_high_ratings(rating: f64, bracket_leads: bool) -> f64 {
    const SOFT_CAP: f64 = 23.0;
    if bracket_leads || rating <= SOFT_CAP {
        rating
    } else {
        SOFT_CAP + (rating - SOFT_CAP) * 0.50
    }
}

fn collect_rows(
    chart: &Chart,
    include_row: &impl Fn(i64) -> bool,
    row_seconds: &impl Fn(i64) -> f64,
) -> Vec<TimedRow> {
    let mut held = [0_u8; 2];
    let mut rows = Vec::new();
    for (row, notes) in &chart.notes {
        let mut attacks = [0_u8; 2];
        for lane in 0..LANES {
            let kind = notes.get(lane).map_or(NoteKind::Empty, |note| note.kind);
            let foot = lane / LANES_PER_FOOT;
            let bit = 1_u8 << (lane % LANES_PER_FOOT);
            if kind == NoteKind::HoldEnd {
                held[foot] &= !bit;
            }
            if is_attack(kind) {
                attacks[foot] |= bit;
            }
            if matches!(kind, NoteKind::HoldStart | NoteKind::RollStart) {
                held[foot] |= bit;
            }
        }
        if include_row(*row) && attacks != [0, 0] {
            rows.push(TimedRow {
                time: row_seconds(*row),
                attacks,
                held,
            });
        }
    }
    rows.sort_by(|left, right| left.time.total_cmp(&right.time));
    rows
}

/// Lifts release a note that is already down, usually right after a tap or at
/// a hold end, so they add no tapping, density, or jack load.
fn is_attack(kind: NoteKind) -> bool {
    matches!(
        kind,
        NoteKind::Tap | NoteKind::HoldStart | NoteKind::RollStart
    )
}

fn build_intervals(rows: &[TimedRow]) -> [Vec<Interval>; 2] {
    let origin = rows.first().map_or(0.0, |row| row.time);
    let last = rows.last().map_or(origin, |row| row.time);
    let count = (((last - origin).max(0.0) / INTERVAL_SECONDS).floor() as usize + 1).max(1);
    let mut output = [
        vec![Interval::default(); count],
        vec![Interval::default(); count],
    ];

    for foot in 0..2 {
        let mut last_lane_time: [Option<f64>; LANES_PER_FOOT] = [None; LANES_PER_FOOT];
        let mut last_lane_gap: [Option<f64>; LANES_PER_FOOT] = [None; LANES_PER_FOOT];
        let mut bracket_state: Option<(f64, usize)> = None;

        for row in rows {
            let mask = row.attacks[foot];
            if mask == 0 {
                continue;
            }
            let index = interval_index(row.time, origin, count);
            let notes = mask.count_ones() as usize;
            output[foot][index].note_points += notes as f64;
            if notes >= 2 {
                output[foot][index].chord_taps += notes as f64;
            }

            let held_before_attack = row.held[foot] & !mask;
            let constrained_notes = (mask & !held_before_attack).count_ones() as usize;
            if held_before_attack != 0 && constrained_notes > 0 {
                let occupied = held_before_attack.count_ones() as f64;
                let pressure = constrained_notes as f64 * (1.0 + occupied * 0.45);
                output[foot][index].hold_points += constrained_notes as f64;
                output[foot][index].holds += pressure;
            }

            for lane in 0..LANES_PER_FOOT {
                if mask & (1 << lane) == 0 {
                    continue;
                }
                if let Some(previous) = last_lane_time[lane] {
                    let raw_gap = row.time - previous;
                    let gap = raw_gap.max(0.04);
                    // A one-off return under 0.12s is a minijack. The chordjack
                    // premium belongs to a run. A E I U E O AO!! Hard (meter 19)
                    // was reading 22 because those splashes set the jack spoke.
                    let continued = last_lane_gap[lane].is_some_and(|prior| prior <= 0.16);
                    let splash = !continued && raw_gap < 0.12;
                    let chord_multiplier = if notes > 1 && !splash { 1.12 } else { 1.0 };
                    let splash_scale = if splash { 0.85 } else { 1.0 };
                    let strain = 2.12 / gap * chord_multiplier * splash_scale;
                    let slot = &mut output[foot][index];
                    slot.jack_points += 1.0;
                    slot.jacks = slot.jacks.max(strain);
                    last_lane_gap[lane] = Some(row.time - previous);
                }
                last_lane_time[lane] = Some(row.time);
            }

            match (bracket_state, mask) {
                (None, 0b101) => bracket_state = Some((row.time, index)),
                (Some(_), 0b010) => bracket_state = Some((-row.time, index)),
                (Some((middle, middle_index)), 0b101) if middle < 0.0 => {
                    let middle_time = -middle;
                    let cadence = (row.time - middle_time).max(0.04);
                    let value = 7.0 + 1.45 / cadence;
                    output[foot][index].bracket_points += 2.0;
                    output[foot][index].brackets = output[foot][index].brackets.max(value);
                    output[foot][middle_index].bracket_points += 1.0;
                    output[foot][middle_index].brackets =
                        output[foot][middle_index].brackets.max(value * 0.92);
                    bracket_state = Some((row.time, index));
                }
                (_, 0b101) => bracket_state = Some((row.time, index)),
                _ => bracket_state = None,
            }
        }

        for interval in &mut output[foot] {
            let nps = interval.note_points / INTERVAL_SECONDS;
            interval.density = nps * 1.24;
            let chord_frac = if interval.note_points > 0.0 {
                (interval.chord_taps / interval.note_points).min(1.0)
            } else {
                0.0
            };
            // Fast singles are the 6k skill that human meters reward; dense
            // chords already show up as NPS and should not dominate Overall.
            interval.dexterity = nps * (1.18 - 0.12 * chord_frac);
            if interval.hold_points > 0.0 {
                interval.holds = (nps * 0.95 + interval.holds * 2.55).max(interval.holds);
            }
        }

        apply_dexterity_sequence(rows, foot, origin, &mut output[foot]);
        smooth_density_and_dexterity(&mut output[foot]);
    }
    output
}

fn apply_dexterity_sequence(
    rows: &[TimedRow],
    foot: usize,
    origin: f64,
    intervals: &mut [Interval],
) {
    let singles: Vec<(f64, usize)> = rows
        .iter()
        .filter_map(|row| {
            let mask = row.attacks[foot];
            (mask.count_ones() == 1).then_some((row.time, mask.trailing_zeros() as usize))
        })
        .collect();
    let mut mods = vec![1.0_f64; intervals.len()];
    for window in singles.windows(4) {
        let lanes = [window[0].1, window[1].1, window[2].1, window[3].1];
        let gaps = [
            window[1].0 - window[0].0,
            window[2].0 - window[1].0,
            window[3].0 - window[2].0,
        ];
        if gaps.iter().any(|gap| *gap <= 0.0 || *gap > 0.75) {
            continue;
        }
        let mean = gaps.iter().sum::<f64>() / gaps.len() as f64;
        let variance = gaps.iter().map(|gap| (gap - mean).powi(2)).sum::<f64>() / 3.0;
        let rhythm_irregularity = (variance.sqrt() / mean.max(0.001)).min(1.0);
        let movement = lanes
            .windows(2)
            .map(|pair| pair[0].abs_diff(pair[1]) as f64)
            .sum::<f64>()
            / 3.0;
        let simple_alternation =
            lanes[0] == lanes[2] && lanes[1] == lanes[3] && lanes[0] != lanes[1];
        let modifier = if simple_alternation {
            0.97
        } else {
            (1.0 + rhythm_irregularity * 0.32 + (movement - 1.0).max(0.0) * 0.12).min(1.14)
        };
        let index = interval_index(window[3].0, origin, intervals.len());
        mods[index] = (mods[index] * modifier).clamp(0.94, 1.32);
    }
    for index in 0..intervals.len() {
        intervals[index].dexterity *= mods[index];
    }
}

fn smooth_density_and_dexterity(intervals: &mut [Interval]) {
    let original = intervals.to_vec();
    for index in 0..intervals.len() {
        for skill in [Skill::Density, Skill::Dexterity] {
            let center = strain(&original[index], skill);
            let before = index
                .checked_sub(1)
                .map_or(center, |i| strain(&original[i], skill));
            let after = original
                .get(index + 1)
                .map_or(center, |interval| strain(interval, skill));
            let smoothed = before * 0.2 + center * 0.6 + after * 0.2;
            match skill {
                Skill::Density => intervals[index].density = smoothed,
                Skill::Dexterity => intervals[index].dexterity = smoothed,
                _ => {}
            }
        }
    }
}

fn interval_index(time: f64, origin: f64, count: usize) -> usize {
    (((time - origin).max(0.0) / INTERVAL_SECONDS).floor() as usize).min(count.saturating_sub(1))
}

fn strain(interval: &Interval, skill: Skill) -> f64 {
    match skill {
        Skill::Density => interval.density,
        Skill::Dexterity => interval.dexterity,
        Skill::Jacks => interval.jacks,
        Skill::Holds => interval.holds,
        Skill::Brackets => interval.brackets,
    }
}

fn points(interval: &Interval, skill: Skill) -> f64 {
    match skill {
        Skill::Density | Skill::Dexterity => interval.note_points,
        Skill::Jacks => interval.jack_points,
        Skill::Holds => interval.hold_points,
        Skill::Brackets => interval.bracket_points,
    }
}

fn chisel(intervals: &[Vec<Interval>; 2], skill: Skill, stamina: bool) -> f64 {
    let max_points = intervals
        .iter()
        .flatten()
        .map(|interval| points(interval, skill))
        .sum::<f64>();
    if max_points <= f64::EPSILON {
        return 0.0;
    }

    let graphs = if stamina {
        [
            stamina_adjusted(&intervals[0], skill),
            stamina_adjusted(&intervals[1], skill),
        ]
    } else {
        [
            intervals[0].iter().map(|itv| strain(itv, skill)).collect(),
            intervals[1].iter().map(|itv| strain(itv, skill)).collect(),
        ]
    };

    let mut lower = 0.0;
    let mut upper = 32.0;
    while score_at(upper, intervals, &graphs, skill) / max_points < CLEAR_GOAL && upper < MAX_RATING
    {
        upper *= 2.0;
    }
    upper = upper.min(MAX_RATING);
    for _ in 0..18 {
        let middle = (lower + upper) * 0.5;
        if score_at(middle, intervals, &graphs, skill) / max_points < CLEAR_GOAL {
            lower = middle;
        } else {
            upper = middle;
        }
    }
    lower
}

fn score_at(
    skill_value: f64,
    intervals: &[Vec<Interval>; 2],
    graphs: &[Vec<f64>; 2],
    skill: Skill,
) -> f64 {
    let exponent = match skill {
        Skill::Jacks => 1.9,
        Skill::Dexterity | Skill::Brackets => 2.0,
        _ => 1.75,
    };
    intervals
        .iter()
        .zip(graphs)
        .flat_map(|(foot, graph)| foot.iter().zip(graph))
        .map(|(interval, difficulty)| {
            let available = points(interval, skill);
            if available <= 0.0 || *difficulty <= skill_value {
                available
            } else {
                available * (skill_value / difficulty.max(0.001)).powf(exponent)
            }
        })
        .sum()
}

fn stamina_adjusted(intervals: &[Interval], skill: Skill) -> Vec<f64> {
    let mut run = 0.0_f64;
    let mut recent_peak = 0.0_f64;
    intervals
        .iter()
        .map(|interval| {
            let difficulty = strain(interval, skill);
            recent_peak = (recent_peak * 0.94).max(difficulty);
            if difficulty > 1.0 && difficulty >= recent_peak * 0.58 {
                run += 1.0;
            } else {
                run = (run - 2.0).max(0.0);
            }
            let multiplier = (1.0 + 0.032 * (run - 4.0).max(0.0).sqrt()).min(1.26);
            difficulty * multiplier
        })
        .collect()
}

/// MinaCalc's sigmoidal multi-skill aggregation. It may only raise Overall;
/// the caller floors the result at the strongest individual skill.
pub(crate) fn aggregate_skill(values: &[f64]) -> f64 {
    let values: Vec<f64> = values
        .iter()
        .copied()
        .filter(|value| *value > 0.0)
        .collect();
    if values.len() < 2 {
        return values.first().copied().unwrap_or(0.0);
    }
    let mut rating = 0.0;
    let mut resolution = 10.24;
    for _ in 0..11 {
        loop {
            rating += resolution;
            let sum = values
                .iter()
                .map(|value| (2.0 / erfc_approx(0.25 * (value - rating)) - 2.0).max(0.0))
                .sum::<f64>();
            if 2.0_f64.powf(rating * 0.1) >= sum || rating >= MAX_RATING {
                break;
            }
        }
        rating -= resolution;
        resolution *= 0.5;
    }
    (rating + resolution * 2.0).max(0.0) * 1.11
}

// Abramowitz and Stegun 7.1.26; sufficient for the smooth Overall combiner.
fn erfc_approx(value: f64) -> f64 {
    let sign = if value < 0.0 { -1.0 } else { 1.0 };
    let x = value.abs();
    let t = 1.0 / (1.0 + 0.327_591_1 * x);
    let erf = 1.0
        - (((((1.061_405_429 * t - 1.453_152_027) * t) + 1.421_413_741) * t - 0.284_496_736) * t
            + 0.254_829_592)
            * t
            * (-x * x).exp();
    1.0 - sign * erf
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chart_info::row_time_seconds;
    use crate::model::{Chart, Note, NoteKind, ROWS_PER_BEAT};
    use crate::sm;
    use std::path::{Path, PathBuf};

    fn solo_chart(rows: Vec<(i64, Vec<Note>)>) -> Chart {
        Chart {
            step_type: "dance-solo".to_owned(),
            notes: rows.into_iter().collect(),
            ..Chart::default()
        }
    }

    fn notes(lanes: usize, columns: &[usize], kind: NoteKind) -> Vec<Note> {
        let mut row = vec![Note::default(); lanes];
        for column in columns {
            row[*column].kind = kind;
        }
        row
    }

    fn tap(columns: &[usize]) -> Vec<Note> {
        notes(6, columns, NoteKind::Tap)
    }

    fn seconds(row: i64) -> f64 {
        row as f64 / ROWS_PER_BEAT as f64 * 0.5
    }

    fn rate(chart: &Chart) -> Option<f64> {
        estimate_6k(chart, |_| true, seconds)
    }

    #[test]
    fn analyze_msd_dispatches_4k_and_6k() {
        let four = Chart {
            step_type: "dance-single".to_owned(),
            notes: [(0, notes(4, &[0], NoteKind::Tap))].into_iter().collect(),
            ..Chart::default()
        };
        let view = analyze_msd(&four, |_| true, seconds).unwrap();
        assert_eq!(view.heading, "MSD rating (4k)");
        assert_eq!(view.keymode_label, "4k");
        assert_eq!(view.axes.len(), 7);

        let six = solo_chart(stream(16, &[0, 1, 3, 4], 12));
        let view = analyze_msd(&six, |_| true, seconds).unwrap();
        assert_eq!(view.heading, "MSD rating (6k)");
        assert_eq!(view.axes.len(), 5);

        let other = Chart {
            step_type: "pump-single".to_owned(),
            notes: [(0, notes(5, &[0], NoteKind::Tap))].into_iter().collect(),
            ..Chart::default()
        };
        assert!(analyze_msd(&other, |_| true, seconds).is_none());
        assert!(local_msd_series(&four, |_| true, seconds).is_some());
        assert!(local_msd_series(&six, |_| true, seconds).is_some());
        assert!(local_msd_series(&other, |_| true, seconds).is_none());
    }

    #[test]
    fn analyze_6k_overall_matches_estimate_and_exposes_radar_axes() {
        let chart = solo_chart(stream(64, &[0, 1, 3, 4], 12));
        let breakdown = analyze_6k(&chart, |_| true, seconds).unwrap();
        assert_eq!(rate(&chart), Some(breakdown.overall));
        let axes = breakdown.radar_axes();
        assert_eq!(
            axes.map(|axis| axis.name),
            ["Density", "Dexterity", "Holds", "Brackets", "Jacks"]
        );
        assert!(axes
            .iter()
            .all(|axis| axis.value.is_finite() && axis.value >= 0.0));
        assert!(!axes[0].tip.is_empty());
    }

    fn stream(steps: usize, columns: &[usize], spacing: i64) -> Vec<(i64, Vec<Note>)> {
        (0..steps)
            .map(|index| {
                (
                    index as i64 * spacing,
                    tap(&[columns[index % columns.len()]]),
                )
            })
            .collect()
    }

    fn brackets(repeats: usize, spacing: i64) -> Vec<(i64, Vec<Note>)> {
        (0..repeats)
            .map(|index| {
                let row = index as i64 * spacing;
                if index % 2 == 0 {
                    (row, tap(&[0, 2]))
                } else {
                    (row, tap(&[1]))
                }
            })
            .collect()
    }

    fn pearson(pairs: &[(u16, f64)]) -> f64 {
        let n = pairs.len() as f64;
        if n < 2.0 {
            return 0.0;
        }
        let mean_meter = pairs.iter().map(|(m, _)| *m as f64).sum::<f64>() / n;
        let mean_rating = pairs.iter().map(|(_, r)| *r).sum::<f64>() / n;
        let mut num = 0.0;
        let mut den_m = 0.0;
        let mut den_r = 0.0;
        for (meter, rating) in pairs {
            let dm = *meter as f64 - mean_meter;
            let dr = *rating - mean_rating;
            num += dm * dr;
            den_m += dm * dm;
            den_r += dr * dr;
        }
        if den_m > 0.0 && den_r > 0.0 {
            num / (den_m.sqrt() * den_r.sqrt())
        } else {
            0.0
        }
    }

    fn collect_chart_files(dir: &Path, files: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect_chart_files(&path, files);
            } else if path
                .extension()
                .is_some_and(|ext| ext == "sm" || ext == "ssc")
            {
                files.push(path);
            }
        }
    }

    /// Calibration charts live beside the repo and are not part of the checkout.
    fn calibration_samples() -> Option<PathBuf> {
        let samples = Path::new(env!("CARGO_MANIFEST_DIR")).join("../msd-samples");
        samples.is_dir().then_some(samples)
    }

    fn sample_pack_ratings(pack: &str) -> Vec<(u16, f64)> {
        let Some(samples) = calibration_samples() else {
            return Vec::new();
        };
        let mut files = Vec::new();
        collect_chart_files(&samples.join(pack), &mut files);
        let mut pairs = Vec::new();
        for path in files {
            let Ok(source) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(document) = sm::parse(&source) else {
                continue;
            };
            let bpms = document.song.bpms.clone();
            let stops = document.song.stops.clone();
            let offset = document.song.offset_seconds;
            for chart in &document.song.charts {
                let Some(rating) = estimate_6k(
                    chart,
                    |_| true,
                    |row| row_time_seconds(&bpms, &stops, offset, row),
                ) else {
                    continue;
                };
                assert!(
                    rating.is_finite() && rating >= 0.0 && rating < 80.0,
                    "{} rated {rating}",
                    path.display()
                );
                if chart.meter > 0 {
                    pairs.push((chart.meter, rating));
                }
            }
        }
        pairs
    }

    #[test]
    fn rating_feedback_block_includes_notes_only_when_present() {
        let high = format_rating_feedback(
            "Confiserie",
            "/songs/confiserie.sm",
            "Hard",
            21,
            Some(20.422),
            RatingFeedback::TooHigh,
            "  spike is mashable  ",
        );
        assert_eq!(
            high,
            "Confiserie\n\
             /songs/confiserie.sm\n\
             Hard, 21, 20.422\n\
             User Feedback: rated too high\n\
             Additional notes spike is mashable\n"
        );
        let low = format_rating_feedback(
            "Song",
            "file.sm",
            "Edit",
            20,
            None,
            RatingFeedback::TooLow,
            "",
        );
        let accurate = format_rating_feedback(
            "Song",
            "file.sm",
            "Hard",
            18,
            Some(18.0),
            RatingFeedback::Accurate,
            "",
        );
        assert_eq!(
            accurate,
            "Song\nfile.sm\nHard, 18, 18.000\nUser Feedback: rated accurately\n"
        );
        assert_eq!(
            low,
            "Song\nfile.sm\nEdit, 20, --\nUser Feedback: rated too low\n"
        );

        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("feedback.txt");
        append_rating_feedback_file(&path, &high).unwrap();
        append_rating_feedback_file(&path, &low).unwrap();
        let saved = std::fs::read_to_string(&path).unwrap();
        assert!(saved.starts_with(&high));
        assert!(saved.contains("\n\nSong\n"));
    }

    #[test]
    fn other_keymodes_are_not_rated() {
        let four = Chart {
            step_type: "dance-single".to_owned(),
            notes: [(0, notes(4, &[0], NoteKind::Tap))].into_iter().collect(),
            ..Chart::default()
        };
        assert_eq!(rate(&four), None);

        let half_double = Chart {
            step_type: "pump-halfdouble".to_owned(),
            notes: [(0, tap(&[0, 5]))].into_iter().collect(),
            ..Chart::default()
        };
        assert_eq!(rate(&half_double), None);
    }

    #[test]
    fn empty_solo_chart_is_zero() {
        assert_eq!(rate(&solo_chart(vec![])), Some(0.0));
    }

    #[test]
    fn a_plain_stream_is_a_positive_real() {
        let rating = rate(&solo_chart(stream(32, &[0, 1, 3, 4], 12))).unwrap();
        assert!(rating.is_finite() && rating > 0.0);
    }

    #[test]
    fn jacks_rate_above_sparse_taps() {
        let jacks = solo_chart(stream(64, &[0], 12));
        let sparse = solo_chart(stream(16, &[0, 5], 48));
        assert!(rate(&jacks).unwrap() > rate(&sparse).unwrap() + 2.0);
    }

    #[test]
    fn lifts_after_taps_add_no_rating() {
        let taps: Vec<_> = (0..32).map(|index| (index as i64 * 48, tap(&[0, 1, 2]))).collect();
        let mut with_lifts = taps.clone();
        with_lifts.extend(
            (0..32).map(|index| (index as i64 * 48 + 4, notes(6, &[0, 1, 2], NoteKind::Lift))),
        );
        with_lifts.sort_by_key(|(row, _)| *row);
        let plain = rate(&solo_chart(taps)).unwrap();
        let lifted = rate(&solo_chart(with_lifts)).unwrap();
        assert!((plain - lifted).abs() < 1.0e-9, "taps {plain:.3} vs with lifts {lifted:.3}");
    }

    #[test]
    fn chordjacks_rate_above_a_split_stream_at_the_same_spacing() {
        let chordjacks = solo_chart(
            (0..48)
                .map(|index| (index as i64 * 12, tap(&[0, 1])))
                .collect(),
        );
        let split = solo_chart(stream(48, &[0, 5], 12));
        assert!(rate(&chordjacks).unwrap() > rate(&split).unwrap());
    }

    #[test]
    fn brackets_rate_above_singles_at_the_same_nps() {
        let brackets = solo_chart(brackets(32, 12));
        let singles = solo_chart(stream(48, &[0, 1, 2], 12));
        assert!(rate(&brackets).unwrap() > rate(&singles).unwrap());
    }

    #[test]
    fn one_footed_notes_rate_above_the_same_nps_split_across_feet() {
        let piled = solo_chart(stream(64, &[0, 1, 2], 12));
        let split = solo_chart(stream(64, &[0, 5], 12));
        assert!(rate(&piled).unwrap() > rate(&split).unwrap());
    }

    #[test]
    fn a_mashable_trill_rates_below_an_irregular_one_footed_pattern() {
        let trill = solo_chart(stream(64, &[0, 1], 12));
        let mut irregular = Vec::new();
        let mut row = 0_i64;
        for index in 0..64 {
            let lane = [0, 2, 1, 0, 1, 2][index % 6];
            irregular.push((row, tap(&[lane])));
            row += if index % 3 == 0 { 8 } else { 16 };
        }
        let tricky = solo_chart(irregular);
        assert!(rate(&tricky).unwrap() > rate(&trill).unwrap());
    }

    #[test]
    fn holds_under_a_stream_rate_above_the_stream_alone() {
        let mut held = stream(48, &[1, 2], 12);
        held[0].1[0].kind = NoteKind::HoldStart;
        held.push((48 * 12, notes(6, &[0], NoteKind::HoldEnd)));
        let with_hold = solo_chart(held);
        let stream_only = solo_chart(stream(48, &[1, 2], 12));
        assert!(rate(&with_hold).unwrap() > rate(&stream_only).unwrap());
    }

    #[test]
    fn isolated_holds_stay_easier_than_holds_under_density() {
        let isolated = solo_chart(vec![
            (0, notes(6, &[0], NoteKind::HoldStart)),
            (192, notes(6, &[0], NoteKind::HoldEnd)),
            (240, notes(6, &[3], NoteKind::HoldStart)),
            (432, notes(6, &[3], NoteKind::HoldEnd)),
        ]);
        let mut dense = stream(48, &[1, 2], 12);
        dense[0].1[0].kind = NoteKind::HoldStart;
        dense.push((48 * 12, notes(6, &[0], NoteKind::HoldEnd)));
        assert!(rate(&solo_chart(dense)).unwrap() > rate(&isolated).unwrap() + 2.0);
    }

    #[test]
    fn a_long_grind_rates_above_a_short_copy() {
        let short = solo_chart(stream(32, &[0, 1, 3, 4], 12));
        let long = solo_chart(stream(256, &[0, 1, 3, 4], 12));
        assert!(rate(&long).unwrap() > rate(&short).unwrap());
    }

    #[test]
    fn a_density_spike_rates_above_a_flat_chart_with_the_same_average() {
        let mut spike = stream(24, &[0, 5], 48);
        for index in 0..80 {
            spike.push((24 * 48 + index as i64 * 12, tap(&[index % 6])));
        }
        spike.extend(
            stream(24, &[0, 5], 48)
                .into_iter()
                .map(|(row, notes)| (row + 24 * 48 + 80 * 12, notes)),
        );
        let spike_chart = solo_chart(spike);
        let flat = solo_chart(stream(128, &[0, 1, 3, 4], 24));
        assert!(rate(&spike_chart).unwrap() > rate(&flat).unwrap());
    }

    #[test]
    fn a_selected_region_rates_only_that_span() {
        let mut rows = stream(16, &[0, 5], 48);
        rows.extend(
            stream(64, &[0], 12)
                .into_iter()
                .map(|(row, notes)| (row + 16 * 48, notes)),
        );
        let chart = solo_chart(rows);
        let whole = rate(&chart).unwrap();
        let quiet = estimate_6k(&chart, |row| row < 16 * 48, seconds).unwrap();
        assert!(whole > quiet);
    }

    fn rate_sample(rel: &str, difficulty: &str, meter: u16) -> f64 {
        let path = calibration_samples().expect("msd-samples").join(rel);
        let source = std::fs::read_to_string(&path).unwrap();
        let document = sm::parse(&source).unwrap();
        let bpms = document.song.bpms.clone();
        let stops = document.song.stops.clone();
        let offset = document.song.offset_seconds;
        document
            .song
            .charts
            .iter()
            .find(|chart| {
                chart.step_type.eq_ignore_ascii_case("dance-solo")
                    && chart.difficulty.as_sm().eq_ignore_ascii_case(difficulty)
                    && chart.meter == meter
            })
            .and_then(|chart| {
                estimate_6k(
                    chart,
                    |_| true,
                    |row| row_time_seconds(&bpms, &stops, offset, row),
                )
            })
            .unwrap()
    }

    fn analyze_path(path: &Path, difficulty: &str, meter: u16) -> Option<MsdBreakdown> {
        let source = std::fs::read_to_string(path).ok()?;
        let document = sm::parse(&source).ok()?;
        let bpms = document.song.bpms.clone();
        let stops = document.song.stops.clone();
        let offset = document.song.offset_seconds;
        document
            .song
            .charts
            .iter()
            .find(|chart| {
                chart.step_type.eq_ignore_ascii_case("dance-solo")
                    && chart.difficulty.as_sm().eq_ignore_ascii_case(difficulty)
                    && chart.meter == meter
            })
            .and_then(|chart| {
                analyze_6k(
                    chart,
                    |_| true,
                    |row| row_time_seconds(&bpms, &stops, offset, row),
                )
            })
    }

    fn rate_workshop(rel: &str, difficulty: &str, meter: u16) -> Option<f64> {
        analyze_path(
            &Path::new("/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/BCMP-ish2").join(rel),
            difficulty,
            meter,
        )
        .map(|breakdown| breakdown.overall)
    }

    fn packito9_rate(rel: &str, difficulty: &str, meter: u16) -> Option<f64> {
        analyze_path(
            &Path::new("/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/Packito 9 (Exy)").join(rel),
            difficulty,
            meter,
        )
        .map(|breakdown| breakdown.overall)
    }

    #[test]
    fn packito9_feedback_raises_bracket_layers_without_moving_streams() {
        if !Path::new("/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/Packito 9 (Exy)").exists() {
            return;
        }
        let happy_angel = packito9_rate("Happy Angel (Leo137)/Happy Angel.sm", "Hard", 1).unwrap();
        let strato =
            packito9_rate("Stratofortress (Leo137)/stratofortress.sm", "Beginner", 1).unwrap();
        let heaven = packito9_rate("Heaven (Leo137)-/Heaven.sm", "Beginner", 1).unwrap();
        let gabber = packito9_rate(
            "untitled gabber song (Leo137)/untitled_gabber_song.sm",
            "Beginner",
            1,
        )
        .unwrap();
        let noah = packito9_rate("Blue Noah 2006 (Exy)/bn2006.sm", "Hard", 1).unwrap();
        let policy = packito9_rate("Policy in the Sky (Exy)/pits.sm", "Hard", 1).unwrap();
        let love = packito9_rate("Love Fighter (Leo137)/Love Fighter.sm", "Beginner", 1).unwrap();
        let mindblowin = packito9_rate("Mindblowin (Leo137)/Mindblowin.sm", "Beginner", 1).unwrap();
        let ernst = packito9_rate("Ernst (Leo137)/ernst.sm", "Easy", 1).unwrap();
        let candyman =
            packito9_rate("Candyman (Leo137)/Candyman -Speedy Mix-.sm", "Challenge", 1).unwrap();
        assert!(
            (22.7..23.7).contains(&happy_angel),
            "Happy Angel was marked accurate, got {happy_angel:.3}"
        );
        assert!(
            strato > happy_angel,
            "Stratofortress should sit above accurate Happy Angel; Strato {strato:.3} vs Angel {happy_angel:.3}"
        );
        assert!(
            strato > 23.2,
            "Stratofortress was marked a bit low, got {strato:.3}"
        );
        assert!(
            heaven > 17.55,
            "Heaven was marked a bit low, got {heaven:.3}"
        );
        assert!(
            heaven < 18.8,
            "Heaven should not jump a full meter, got {heaven:.3}"
        );
        assert!(
            heaven > gabber + 0.5,
            "Heaven should sit above accurate untitled gabber; Heaven {heaven:.3} vs gabber {gabber:.3}"
        );
        assert!(
            (16.4..17.3).contains(&gabber),
            "untitled gabber song was marked accurate, got {gabber:.3}"
        );
        assert!(
            (23.1..23.7).contains(&noah),
            "Blue Noah 2006 was marked a bit high at 23.9, got {noah:.3}"
        );
        assert!(
            (21.8..23.1).contains(&policy),
            "Policy in the Sky was marked accurate, got {policy:.3}"
        );
        assert!(
            (14.0..15.1).contains(&love),
            "Love Fighter was marked accurate, got {love:.3}"
        );
        assert!(
            (20.2..21.3).contains(&mindblowin),
            "Mindblowin' was marked accurate, got {mindblowin:.3}"
        );
        assert!(
            (21.2..22.2).contains(&ernst),
            "Ernst was marked accurate, got {ernst:.3}"
        );
        assert!(
            (14.7..15.6).contains(&candyman),
            "Candyman was marked accurate, got {candyman:.3}"
        );
    }

    #[test]
    fn compress_high_ratings_spares_bracket_led_files() {
        assert!((compress_high_ratings(24.0, false) - 23.5).abs() < 1.0e-9);
        assert!((compress_high_ratings(24.0, true) - 24.0).abs() < 1.0e-9);
        assert!((compress_high_ratings(21.5, false) - 21.5).abs() < 1.0e-9);
        assert!((compress_high_ratings(23.0, false) - 23.0).abs() < 1.0e-9);
    }

    #[test]
    fn packito9_feedback_txt_raises_blue_noah_and_keeps_voyage() {
        let root = Path::new("/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/Packito 9 (Exy)");
        if !root.exists() {
            return;
        }
        let voyage = analyze_path(&root.join("Voyage 1970 (Exy)/voyage1970.sm"), "Hard", 1)
            .unwrap()
            .overall;
        let noah = analyze_path(&root.join("Blue Noah 2006 (Exy)/bn2006.sm"), "Hard", 1)
            .unwrap()
            .overall;
        let strato = analyze_path(
            &root.join("Stratofortress (Leo137)/stratofortress.sm"),
            "Beginner",
            1,
        )
        .unwrap()
        .overall;
        assert!(
            (20.2..21.4).contains(&voyage),
            "Voyage 1970 was marked accurate, got {voyage:.3}"
        );
        assert!(
            (23.1..23.7).contains(&noah),
            "Blue Noah 2006 was marked a bit high at 23.9, got {noah:.3}"
        );
        assert!(
            strato > 23.2,
            "Stratofortress was marked too low, got {strato:.3}"
        );
        assert!(
            noah > voyage + 1.8,
            "Blue Noah should sit above accurate Voyage; Noah {noah:.3} vs Voyage {voyage:.3}"
        );
    }

    #[test]
    fn workshop_feedback_txt_drops_sparse_holds_and_lifts_high_streams() {
        let root = Path::new("/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/BCMP-ish2");
        if !root.exists() {
            return;
        }
        let quakes = rate_workshop("Quakes (Exy)/quakes.sm", "Hard", 19).unwrap();
        let cosmic = rate_workshop("COSMIC RAY (Exy)/cosmicray.sm", "Hard", 19).unwrap();
        let ember =
            rate_workshop("Ember Lights (Exy and Leo137)/emberlights.sm", "Edit", 17).unwrap();
        let cadenza = rate_workshop("CADENZA (Exy)/cadenza.sm", "Hard", 20).unwrap();
        let matt = rate_workshop("Matt Silver (Leo137)/Matt Silver.sm", "Edit", 20).unwrap();
        let somni_edit = rate_workshop(
            "Somnidiscotheque (Exy and Leo137)/Somnidiscotheque.sm",
            "Edit",
            21,
        )
        .unwrap();
        let wha = rate_workshop("WHA (Exy, Lemonguy and Leo137)/wha.sm", "Edit", 23).unwrap();
        let nightsky = rate_workshop("Night sky (Exy and Leo137)/nightsky.sm", "Edit", 21).unwrap();
        let lmbyc =
            rate_workshop("Let me be your cure (Exy and Leo137)/lmbyc.sm", "Edit", 17).unwrap();
        assert!(
            quakes < 20.2,
            "Quakes was marked too high because the hold is long, got {quakes:.3}"
        );
        assert!(
            cosmic < 19.2,
            "COSMIC RAY was marked too high, got {cosmic:.3}"
        );
        assert!(
            ember < 18.2,
            "Ember Lights was marked too high, got {ember:.3}"
        );
        assert!(
            (19.2..20.6).contains(&cadenza),
            "CADENZA was marked accurate, got {cadenza:.3}"
        );
        assert!(
            (19.8..22.0).contains(&matt),
            "Matt Silver was marked accurate, got {matt:.3}"
        );
        assert!(
            (20.5..22.3).contains(&somni_edit),
            "Somnidiscotheque Edit was marked accurate, got {somni_edit:.3}"
        );
        assert!(wha > 24.3, "WHA was marked too low, got {wha:.3}");
        assert!(
            wha < 26.2,
            "WHA should not jump two full meters, got {wha:.3}"
        );
        assert!(
            nightsky > 21.6,
            "Night sky was marked too low, got {nightsky:.3}"
        );
        assert!(
            nightsky < 23.2,
            "Night sky should not jump two full meters, got {nightsky:.3}"
        );
        assert!(
            lmbyc >= 17.2,
            "Let me be your cure Edit hold dexterity should be at least 17.2, got {lmbyc:.3}"
        );
        assert!(
            lmbyc < 18.8,
            "Let me be your cure Edit should not jump a full meter, got {lmbyc:.3}"
        );
    }

    #[test]
    fn workshop_feedback_txt_steers_high_and_low_files() {
        let root = Path::new("/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/BCMP-ish2");
        if !root.exists() {
            return;
        }
        let zigoq = rate_workshop("DEATH ZIGOQ (Exy)/deathzigoq.sm", "Challenge", 22).unwrap();
        let od20 = rate_workshop("OD20 (Exy)/od20.sm", "Challenge", 17).unwrap();
        let gungnir = rate_workshop("GuNGNiR (Exy)/gungnir.sm", "Hard", 20).unwrap();
        let somni = rate_workshop(
            "Somnidiscotheque (Exy and Leo137)/Somnidiscotheque.sm",
            "Hard",
            22,
        )
        .unwrap();
        let confiserie = rate_workshop("Confiserie (Exy)/confiserie.sm", "Hard", 21).unwrap();
        let cadenza = rate_workshop("CADENZA (Exy)/cadenza.sm", "Hard", 20).unwrap();
        assert!(
            zigoq < 23.5,
            "DEATH ZIGOQ was marked too high, got {zigoq:.3}"
        );
        assert!(od20 < 19.2, "OD20 was marked too high, got {od20:.3}");
        assert!(
            gungnir > 18.0,
            "GuNGNiR was marked too low, got {gungnir:.3}"
        );
        assert!(
            somni > 20.0,
            "Somnidiscotheque was marked too low, got {somni:.3}"
        );
        assert!(
            confiserie > 20.0,
            "Confiserie was marked too low, got {confiserie:.3}"
        );
        assert!(
            cadenza > 18.8,
            "CADENZA was marked too low, got {cadenza:.3}"
        );
        assert!(
            gungnir + 2.5 > od20,
            "a 20 should not sit below a 17 marked too high; GuNGNiR {gungnir:.3} vs OD20 {od20:.3}"
        );
    }

    #[test]
    fn release_feedback_txt_steers_high_and_low_files() {
        let root = Path::new("/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/BCMP-ish2");
        if !root.exists() {
            return;
        }
        let clown = rate_workshop(
            "The Clown of 24stairs (Exy and Leo137)/The Clown of 24stairs.sm",
            "Hard",
            21,
        )
        .unwrap();
        let cyber = rate_workshop("Cyber True Color (Exy)/cybertruecolor.sm", "Hard", 15).unwrap();
        let lmbyc_edit =
            rate_workshop("Let me be your cure (Exy and Leo137)/lmbyc.sm", "Edit", 17).unwrap();
        let line4 = rate_workshop("Line 4 Ruin (Exy)/line4ruin.sm", "Edit", 18).unwrap();
        let yellow = rate_workshop(
            "Yellow Sunrise (Exy and Leo137)/yellowsunrise.sm",
            "Edit",
            17,
        )
        .unwrap();
        let somni = rate_workshop(
            "Somnidiscotheque (Exy and Leo137)/Somnidiscotheque.sm",
            "Hard",
            22,
        )
        .unwrap();
        let phoenix = rate_workshop("Phoenix (Exy)/phoenix.sm", "Challenge", 21).unwrap();
        assert!(
            clown > 18.7,
            "Clown of 24stairs Hard was marked too low, got {clown:.3}"
        );
        assert!(
            cyber > 13.0,
            "Cyber True Color was marked too low, got {cyber:.3}"
        );
        assert!(
            lmbyc_edit >= 17.2,
            "Let me be your cure Edit hold dexterity should be at least 17.2, got {lmbyc_edit:.3}"
        );
        assert!(
            line4 < 20.4,
            "Line 4 Ruin was marked a bit high, got {line4:.3}"
        );
        assert!(
            yellow < 18.3,
            "Yellow Sunrise was marked a bit high, got {yellow:.3}"
        );
        assert!(
            somni > 20.5,
            "Somnidiscotheque Hard was marked a bit low, got {somni:.3}"
        );
        assert!(
            (20.5..23.0).contains(&phoenix),
            "Phoenix was marked accurate, got {phoenix:.3}"
        );
        assert!(
            clown + 0.2 > yellow,
            "a 21 marked too low should not sit under a 17 marked a bit high; Clown {clown:.3} vs Yellow {yellow:.3}"
        );
    }

    #[test]
    fn bcmpish2_feedback_charts_move_toward_their_meters() {
        if calibration_samples().is_none() {
            return;
        }
        let two_player = rate_sample("bcmpish2/2 Player (Exy)/2player.sm", "Hard", 12);
        let beyond = rate_sample(
            "bcmpish2/Beyond Evolution (Exy and Leo137)/Beyond Evolution.sm",
            "Hard",
            21,
        );
        let cleo = rate_sample("bcmpish2/Cleopatrysm (Exy)/cleopatrysm.sm", "Hard", 14);
        let confiserie = rate_sample("bcmpish2/Confiserie (Exy)/confiserie.sm", "Hard", 21);
        let matt = rate_sample("bcmpish2/Matt Silver (Leo137)/Matt Silver.sm", "Edit", 20);

        assert!(
            two_player < 14.0,
            "2 Player should not be defined by two fast brackets, got {two_player:.3}"
        );
        assert!(
            (18.5..22.5).contains(&beyond),
            "Beyond Evolution Hard 21 landed at {beyond:.3}"
        );
        assert!(
            cleo < 16.0,
            "Cleopatrysm should drop once sparse brackets stop dominating, got {cleo:.3}"
        );
        assert!(
            (19.0..22.5).contains(&confiserie),
            "Confiserie Hard 21 landed at {confiserie:.3}"
        );
        assert!(
            (18.5..21.5).contains(&matt),
            "Matt Silver Edit 20 landed at {matt:.3}"
        );
        assert!(
            confiserie + 1.5 > beyond,
            "Confiserie and Beyond Evolution are both 21s; Confiserie {confiserie:.3} vs Beyond {beyond:.3}"
        );
    }

    #[test]
    fn sample_solo_charts_follow_pack_meters_loosely() {
        if calibration_samples().is_none() {
            return;
        }

        for pack in ["bcmpish1", "bcmpish2", "solojapannrulz3"] {
            let mut pairs = sample_pack_ratings(pack);
            assert!(
                pairs.len() >= 40,
                "{pack} only produced {} dance-solo ratings",
                pairs.len()
            );
            let n = pairs.len() as f64;
            let mean_meter = pairs.iter().map(|(m, _)| *m as f64).sum::<f64>() / n;
            let mean_rating = pairs.iter().map(|(_, r)| *r).sum::<f64>() / n;
            let corr = pearson(&pairs);
            let mae = pairs
                .iter()
                .map(|(meter, rating)| (rating - *meter as f64).abs())
                .sum::<f64>()
                / n;

            assert!(
                corr > 0.6,
                "{pack} rating/meter correlation {corr:.3} is too weak"
            );
            assert!(
                (mean_rating - mean_meter).abs() < 4.0,
                "{pack} mean rating {mean_rating:.2} is far from mean meter {mean_meter:.2}"
            );
            assert!(
                mae < 6.0,
                "{pack} mean absolute error {mae:.2} is too large for a loose calibration"
            );

            pairs.sort_by_key(|(meter, _)| *meter);
            let cut = (pairs.len() / 4).max(1);
            let low_mean = pairs[..cut].iter().map(|(_, r)| *r).sum::<f64>() / cut as f64;
            let high_mean = pairs[pairs.len() - cut..]
                .iter()
                .map(|(_, r)| *r)
                .sum::<f64>()
                / cut as f64;
            assert!(
                high_mean > low_mean,
                "{pack} high-meter quartile averaged {high_mean:.2}, low-meter quartile averaged {low_mean:.2}"
            );
        }
    }
}
