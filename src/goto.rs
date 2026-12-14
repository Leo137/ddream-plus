// SPDX-License-Identifier: GPL-3.0-or-later

use crate::model::ROWS_PER_BEAT;
use crate::sync::SyncTrack;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum GoToTarget {
    Seconds(f64),
    Beats { beat: i64, ticks: i64 },
    Samples(i64),
    Measure(i64),
}

pub fn parse_go_to(input: &str) -> Result<GoToTarget, String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err("Enter a time to go to.".to_owned());
    }
    if let Some(measure_text) = trimmed.strip_prefix(['M', 'm']).map(str::trim) {
        let measure = measure_text
            .parse::<i64>()
            .map_err(|_| "Measure number must be a whole number.".to_owned())?;
        if measure < 1 {
            return Err("Measure number must be at least 1.".to_owned());
        }
        return Ok(GoToTarget::Measure(measure));
    }
    if trimmed.contains(':') {
        let (beat_text, tick_text) = trimmed
            .split_once(':')
            .ok_or_else(|| "Invalid beat time.".to_owned())?;
        let beat = beat_text
            .trim()
            .parse::<i64>()
            .map_err(|_| "Beat time must use the form beats:ticks.".to_owned())?;
        let ticks = tick_text
            .trim()
            .parse::<i64>()
            .map_err(|_| "Beat time must use the form beats:ticks.".to_owned())?;
        if beat < 1 {
            return Err("Beat number must be at least 1.".to_owned());
        }
        if !(0..ROWS_PER_BEAT).contains(&ticks) {
            return Err(format!(
                "Ticks must be between 0 and {}.",
                ROWS_PER_BEAT - 1
            ));
        }
        return Ok(GoToTarget::Beats { beat, ticks });
    }
    if trimmed.contains('.') {
        let seconds = trimmed
            .parse::<f64>()
            .map_err(|_| "Time in seconds must be a number.".to_owned())?;
        if !seconds.is_finite() || seconds < 0.0 {
            return Err("Time in seconds must be zero or positive.".to_owned());
        }
        return Ok(GoToTarget::Seconds(seconds));
    }
    let samples = trimmed
        .parse::<i64>()
        .map_err(|_| "Time in samples must be a whole number.".to_owned())?;
    if samples < 0 {
        return Err("Time in samples must be zero or positive.".to_owned());
    }
    Ok(GoToTarget::Samples(samples))
}

pub fn go_to_sample(
    target: GoToTarget,
    sample_rate: u32,
    sync_track: Option<&SyncTrack>,
    max_sample: i64,
) -> Result<i64, String> {
    let sample = match target {
        GoToTarget::Seconds(seconds) => (seconds * sample_rate.max(1) as f64).round() as i64,
        GoToTarget::Samples(samples) => samples,
        GoToTarget::Beats { beat, ticks } => {
            let track = sync_track.ok_or_else(|| {
                "Go to beats or measures requires a loaded sync track.".to_owned()
            })?;
            if track.markers.len() < 2 {
                return Err(
                    "Go to beats or measures requires at least two sync markers.".to_owned(),
                );
            }
            let position = (beat - 1) * ROWS_PER_BEAT + ticks;
            track.sample_at_position(position as f64)
        }
        GoToTarget::Measure(measure) => {
            let track = sync_track.ok_or_else(|| {
                "Go to beats or measures requires a loaded sync track.".to_owned()
            })?;
            if track.markers.len() < 2 {
                return Err(
                    "Go to beats or measures requires at least two sync markers.".to_owned(),
                );
            }
            let position = (measure - 1) * ROWS_PER_BEAT * 4;
            track.sample_at_position(position as f64)
        }
    };
    Ok(sample.clamp(0, max_sample.max(0)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BpmSegment, Song};
    use crate::sync::SyncTrack;

    #[test]
    fn parse_go_to_formats() {
        assert_eq!(parse_go_to("12.345").unwrap(), GoToTarget::Seconds(12.345));
        assert_eq!(
            parse_go_to("12:24").unwrap(),
            GoToTarget::Beats {
                beat: 12,
                ticks: 24
            }
        );
        assert_eq!(parse_go_to("427719").unwrap(), GoToTarget::Samples(427719));
        assert_eq!(parse_go_to("M20").unwrap(), GoToTarget::Measure(20));
        assert_eq!(parse_go_to("m3").unwrap(), GoToTarget::Measure(3));
    }

    #[test]
    fn go_to_measure_uses_sync_mapping() {
        let song = Song {
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            charts: Vec::new(),
            ..Song::default()
        };
        let track = SyncTrack::from_song(&song, 44_100, 44_100 * 120);
        let sample = go_to_sample(GoToTarget::Measure(2), 44_100, Some(&track), 1_000_000)
            .expect("measure go-to");
        let position = track.position_at_sample(sample);
        assert_eq!(position.round() as i64, ROWS_PER_BEAT * 4);
    }
}
