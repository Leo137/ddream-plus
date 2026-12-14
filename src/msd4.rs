// SPDX-License-Identifier: GPL-3.0-or-later

//! Four-panel MSD for `dance-single`, using Etterna 0.75.1's MinaCalc (v527).
//!
//! Song-select MSD is `CalcMain` with `ssr = false`, music rate 1.00x, and the
//! 93% Wife goal. Note times are shifted to the first tap so offset cannot
//! change the rating, matching `NoteData::SerializeNoteData2`.

use crate::model::{Chart, NoteKind};
use crate::msd::MsdAxis;

const LANES: usize = 4;
const INTERVAL_SECONDS: f64 = 0.5;
const MUSIC_RATE: f32 = 1.0;

#[repr(C)]
#[derive(Clone, Copy)]
struct MinaNote {
    notes: u32,
    row_time: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct MinaSkillsets {
    overall: f32,
    stream: f32,
    jumpstream: f32,
    handstream: f32,
    stamina: f32,
    jackspeed: f32,
    chordjack: f32,
    technical: f32,
}

extern "C" {
    fn minacalc_msd(
        rows: *const MinaNote,
        num_rows: usize,
        music_rate: f32,
        keycount: u32,
    ) -> MinaSkillsets;
}

#[cfg(test)]
extern "C" {
    fn minacalc_version() -> i32;
}

#[derive(Clone, Copy, Debug, Default)]
struct TimedRow {
    time: f64,
    mask: u32,
}

/// Overall 4k rating plus the seven MinaCalc skillsets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Msd4Breakdown {
    pub overall: f64,
    pub stream: f64,
    pub jumpstream: f64,
    pub handstream: f64,
    pub stamina: f64,
    pub jackspeed: f64,
    pub chordjack: f64,
    pub technical: f64,
}

impl Msd4Breakdown {
    fn zero() -> Self {
        Self {
            overall: 0.0,
            stream: 0.0,
            jumpstream: 0.0,
            handstream: 0.0,
            stamina: 0.0,
            jackspeed: 0.0,
            chordjack: 0.0,
            technical: 0.0,
        }
    }

    pub fn radar_axes(self) -> [MsdAxis; 7] {
        [
            MsdAxis {
                name: "Stream",
                value: self.stream,
                tip: "Single-note streams. Jumps, hands, and dense jacks pull this down.",
            },
            MsdAxis {
                name: "Jumpstream",
                value: self.jumpstream,
                tip: "Streams mixed with 2-note jumps. Pure stream or heavy hands sit lower.",
            },
            MsdAxis {
                name: "Handstream",
                value: self.handstream,
                tip: "Streams mixed with 3-note hands. Light jumpstream and chordjacks sit lower.",
            },
            MsdAxis {
                name: "Stamina",
                value: self.stamina,
                tip: "How much holding the pattern wears you down. Long, even files raise this.",
            },
            MsdAxis {
                name: "Jackspeed",
                value: self.jackspeed,
                tip: "Repeating the same column in a short gap. Isolated minijacks stay low.",
            },
            MsdAxis {
                name: "Chordjack",
                value: self.chordjack,
                tip: "Jacks made of chords. Broken jumpstream is not enough to set this.",
            },
            MsdAxis {
                name: "Technical",
                value: self.technical,
                tip: "Awkward rhythms and pattern transitions that are not clean stream, JS, HS, or jacks.",
            },
        ]
    }

    pub fn into_view(self) -> crate::msd::MsdView {
        crate::msd::MsdView {
            heading: "MSD rating (4k)",
            overall_tip: concat!(
                "Etterna 0.75.1 file MSD (MinaCalc 527) for this dance-single chart at 1.00x. ",
                "Stream, jumpstream, handstream, stamina, jackspeed, chordjack, and technical ",
                "are the same skillsets the game shows on song select.",
            ),
            keymode_label: "4k",
            overall: self.overall,
            axes: self.radar_axes().to_vec(),
        }
    }
}

/// Estimates the 1.00x file MSD of a `dance-single` chart.
pub fn estimate_4k(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<f64> {
    analyze_4k(chart, include_row, row_seconds).map(|breakdown| breakdown.overall)
}

/// Same as [`estimate_4k`], including the seven MinaCalc skillsets.
pub fn analyze_4k(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<Msd4Breakdown> {
    if !chart.step_type.trim().eq_ignore_ascii_case("dance-single") || chart.lane_count() != LANES {
        return None;
    }

    let rows = collect_rows(chart, &include_row, &row_seconds);
    Some(calc_msd(&rows))
}

/// Per-interval NPS for the density graph. File MSD is applied as a scale
/// in [`crate::chart_info::build_density_timeline`]; this walk does not rerun MinaCalc.
pub fn local_msd_series(
    chart: &Chart,
    include_row: impl Fn(i64) -> bool,
    row_seconds: impl Fn(i64) -> f64,
) -> Option<Vec<(f64, f64)>> {
    if !chart.step_type.trim().eq_ignore_ascii_case("dance-single") || chart.lane_count() != LANES {
        return None;
    }
    let rows = collect_rows(chart, &include_row, &row_seconds);
    if rows.is_empty() {
        return Some(Vec::new());
    }
    let origin = rows[0].time;
    Some(
        interval_nps(&rows)
            .into_iter()
            .enumerate()
            .map(|(index, nps)| (origin + index as f64 * INTERVAL_SECONDS, nps))
            .collect(),
    )
}

fn collect_rows(
    chart: &Chart,
    include_row: &impl Fn(i64) -> bool,
    row_seconds: &impl Fn(i64) -> f64,
) -> Vec<TimedRow> {
    let mut rows = Vec::new();
    for (row, notes) in &chart.notes {
        let mut mask = 0_u32;
        for lane in 0..LANES {
            let kind = notes.get(lane).map_or(NoteKind::Empty, |note| note.kind);
            if is_calc_note(kind) {
                mask |= 1 << lane;
            }
        }
        if include_row(*row) && mask != 0 {
            rows.push(TimedRow {
                time: row_seconds(*row),
                mask,
            });
        }
    }
    rows.sort_by(|left, right| left.time.total_cmp(&right.time));
    rows
}

/// Etterna `TapNote::IsNote`: taps and hold/roll heads only.
fn is_calc_note(kind: NoteKind) -> bool {
    matches!(
        kind,
        NoteKind::Tap | NoteKind::HoldStart | NoteKind::RollStart
    )
}

fn calc_msd(rows: &[TimedRow]) -> Msd4Breakdown {
    if rows.len() <= 1 {
        return Msd4Breakdown::zero();
    }
    let origin = rows[0].time;
    let notes: Vec<MinaNote> = rows
        .iter()
        .map(|row| MinaNote {
            notes: row.mask,
            row_time: (row.time - origin) as f32,
        })
        .collect();
    // SAFETY: `notes` is a live packed array of MinaCalc NoteInfo-compatible
    // rows; the C++ calculator copies them before returning.
    let ratings = unsafe { minacalc_msd(notes.as_ptr(), notes.len(), MUSIC_RATE, LANES as u32) };
    Msd4Breakdown {
        overall: ratings.overall.max(0.0) as f64,
        stream: ratings.stream.max(0.0) as f64,
        jumpstream: ratings.jumpstream.max(0.0) as f64,
        handstream: ratings.handstream.max(0.0) as f64,
        stamina: ratings.stamina.max(0.0) as f64,
        jackspeed: ratings.jackspeed.max(0.0) as f64,
        chordjack: ratings.chordjack.max(0.0) as f64,
        technical: ratings.technical.max(0.0) as f64,
    }
}

fn interval_nps(rows: &[TimedRow]) -> Vec<f64> {
    let origin = rows.first().map_or(0.0, |row| row.time);
    let last = rows.last().map_or(origin, |row| row.time);
    let count = (((last - origin).max(0.0) / INTERVAL_SECONDS).floor() as usize + 1).max(1);
    let mut taps = vec![0.0_f64; count];
    for row in rows {
        let index =
            (((row.time - origin) / INTERVAL_SECONDS).floor().max(0.0) as usize).min(count - 1);
        taps[index] += row.mask.count_ones() as f64;
    }
    taps.into_iter()
        .map(|count| count / INTERVAL_SECONDS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chart, Note, NoteKind, ROWS_PER_BEAT};

    fn single_chart(rows: Vec<(i64, Vec<Note>)>) -> Chart {
        Chart {
            step_type: "dance-single".to_owned(),
            notes: rows.into_iter().collect(),
            ..Chart::default()
        }
    }

    fn tap(columns: &[usize]) -> Vec<Note> {
        let mut row = vec![Note::default(); LANES];
        for column in columns {
            row[*column].kind = NoteKind::Tap;
        }
        row
    }

    fn seconds(row: i64) -> f64 {
        row as f64 / ROWS_PER_BEAT as f64 * 0.5
    }

    fn rate(chart: &Chart) -> Option<f64> {
        estimate_4k(chart, |_| true, seconds)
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

    #[test]
    fn bundled_minacalc_is_etterna_0751() {
        // SAFETY: the version query takes no pointers.
        assert_eq!(unsafe { minacalc_version() }, 527);
    }

    #[test]
    fn analyze_4k_overall_matches_estimate_and_exposes_radar_axes() {
        let chart = single_chart(stream(64, &[0, 1, 2, 3], 12));
        let breakdown = analyze_4k(&chart, |_| true, seconds).unwrap();
        assert_eq!(rate(&chart), Some(breakdown.overall));
        let axes = breakdown.radar_axes();
        assert_eq!(
            axes.map(|axis| axis.name),
            [
                "Stream",
                "Jumpstream",
                "Handstream",
                "Stamina",
                "Jackspeed",
                "Chordjack",
                "Technical"
            ]
        );
        assert!(axes
            .iter()
            .all(|axis| axis.value.is_finite() && axis.value >= 0.0));
        assert!(!axes[0].tip.is_empty());
    }

    #[test]
    fn other_keymodes_are_not_rated() {
        let solo = Chart {
            step_type: "dance-solo".to_owned(),
            notes: [(0, tap(&[0]))].into_iter().collect(),
            ..Chart::default()
        };
        assert_eq!(rate(&solo), None);
        let pump = Chart {
            step_type: "pump-single".to_owned(),
            notes: [(0, tap(&[0]))].into_iter().collect(),
            ..Chart::default()
        };
        assert_eq!(rate(&pump), None);
    }

    #[test]
    fn empty_single_chart_is_zero() {
        assert_eq!(rate(&single_chart(vec![])), Some(0.0));
    }

    #[test]
    fn a_plain_stream_is_stream_led() {
        let breakdown = analyze_4k(
            &single_chart(stream(96, &[0, 1, 2, 3], 12)),
            |_| true,
            seconds,
        )
        .unwrap();
        assert!(breakdown.overall > 0.0 && breakdown.overall < 20.0);
        assert!(breakdown.stream > breakdown.jumpstream);
        assert!(breakdown.stream > breakdown.handstream);
        assert!(breakdown.stream > breakdown.chordjack);
    }

    #[test]
    fn jumpstream_rates_above_stream_on_jump_rows() {
        // Rolling JS: jumps on changing columns so the file is not a chordjack.
        const CYCLE: &[&[usize]] = &[&[0, 1], &[2], &[0, 3], &[1], &[2, 3], &[0], &[1, 2], &[3]];
        let rows: Vec<_> = (0..80)
            .map(|index| (index as i64 * 12, tap(CYCLE[index % CYCLE.len()])))
            .collect();
        let js = analyze_4k(&single_chart(rows), |_| true, seconds).unwrap();
        let stream = analyze_4k(
            &single_chart(stream(80, &[0, 1, 2, 3], 12)),
            |_| true,
            seconds,
        )
        .unwrap();
        assert!(js.jumpstream > stream.jumpstream);
        assert!(js.jumpstream > js.handstream);
        assert!(js.jumpstream > js.chordjack);
    }

    #[test]
    fn handstream_rates_above_jumpstream_on_hand_rows() {
        let rows: Vec<_> = (0..72)
            .map(|index| {
                let row = index as i64 * 12;
                if index % 2 == 0 {
                    (row, tap(&[0, 1, 2]))
                } else {
                    (row, tap(&[3]))
                }
            })
            .collect();
        let hs = analyze_4k(&single_chart(rows), |_| true, seconds).unwrap();
        assert!(hs.handstream > hs.jumpstream);
        assert!(hs.handstream > hs.stream);
    }

    #[test]
    fn jacks_lead_jackspeed() {
        let breakdown = analyze_4k(&single_chart(stream(80, &[0], 12)), |_| true, seconds).unwrap();
        assert!(breakdown.jackspeed > breakdown.stream);
        assert!(breakdown.jackspeed > breakdown.jumpstream);
        assert!(breakdown.overall > 4.0);
    }

    #[test]
    fn repeated_jumps_rate_more_chordjack_than_stream() {
        // Same-hand jumpjacks. MinaCalc 527 often leads these with Jackspeed;
        // Chordjack should still sit above a pure stream of the same length.
        let jacks = analyze_4k(
            &single_chart(
                (0..96)
                    .map(|index| (index as i64 * 12, tap(&[0, 1])))
                    .collect(),
            ),
            |_| true,
            seconds,
        )
        .unwrap();
        let stream = analyze_4k(
            &single_chart(stream(96, &[0, 1, 2, 3], 12)),
            |_| true,
            seconds,
        )
        .unwrap();
        assert!(jacks.chordjack > stream.chordjack);
        assert!(jacks.jackspeed > stream.jackspeed);
    }

    #[test]
    fn a_dense_stream_raises_stamina_above_a_sparse_one() {
        let dense = analyze_4k(
            &single_chart(stream(160, &[0, 1, 2, 3], 12)),
            |_| true,
            seconds,
        )
        .unwrap();
        let sparse = analyze_4k(
            &single_chart(stream(160, &[0, 1, 2, 3], 48)),
            |_| true,
            seconds,
        )
        .unwrap();
        assert!(
            dense.stamina > sparse.stamina,
            "dense stam {} vs sparse stam {}",
            dense.stamina,
            sparse.stamina
        );
    }

    #[test]
    fn local_msd_series_is_interval_nps_from_the_first_note() {
        let chart = single_chart(stream(16, &[0, 1, 2, 3], 12));
        let series = local_msd_series(&chart, |_| true, seconds).unwrap();
        assert!(!series.is_empty());
        assert!((series[0].0 - 0.0).abs() < 1.0e-9);
        assert!(series.iter().all(|(_, nps)| *nps >= 0.0 && nps.is_finite()));
        let later = local_msd_series(&chart, |_| true, |row| seconds(row) + 12.5).unwrap();
        assert!((later[0].0 - 12.5).abs() < 1.0e-9);
        assert_eq!(series.len(), later.len());
    }

    #[test]
    fn local_msd_series_respects_the_selected_rows() {
        let chart = single_chart(stream(16, &[0, 1, 2, 3], 12));
        let none = local_msd_series(&chart, |_| false, seconds).unwrap();
        assert!(none.is_empty());
        let head = local_msd_series(&chart, |row| row < 48, seconds).unwrap();
        let all = local_msd_series(&chart, |_| true, seconds).unwrap();
        assert!(head.len() <= all.len());
        let solo = Chart {
            step_type: "dance-solo".to_owned(),
            notes: [(0, tap(&[0]))].into_iter().collect(),
            ..Chart::default()
        };
        assert_eq!(local_msd_series(&solo, |_| true, seconds), None);
    }

    #[test]
    fn song_offset_does_not_change_msd() {
        let rows = stream(64, &[0, 1, 2, 3], 12);
        let chart = single_chart(rows);
        let shifted = |row: i64| seconds(row) + 12.5;
        assert_eq!(
            analyze_4k(&chart, |_| true, seconds).unwrap(),
            analyze_4k(&chart, |_| true, shifted).unwrap()
        );
    }
}
