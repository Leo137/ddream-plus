// SPDX-License-Identifier: GPL-3.0-or-later

use serde::{Deserialize, Serialize};

use crate::waveform::WaveSource;

/// Device-pixel rows in one cached waveform tile.
pub const TILE_ROWS: usize = 128;

/// Rectified mirrors the loudest sample around the center. Signed draws min to max.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveformShape {
    #[default]
    Rectified,
    Signed,
}

/// Uniform fills every row fully. Amplitude dims quiet rows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveformLuminance {
    #[default]
    Uniform,
    Amplitude,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TileParams {
    /// Chart samples covered by one device-pixel row.
    pub samples_per_row: f64,
    pub channels: usize,
    /// Texture columns per channel.
    pub channel_width_px: usize,
    /// Device pixels from the channel center for a sample of magnitude 1.
    pub amplitude_px: f32,
    /// Sub-rows averaged into each device row. Clamped to 1..=4.
    pub supersample: u32,
    pub shape: WaveformShape,
    pub luminance: WaveformLuminance,
}

/// Add the covered fraction of `[l, r)` into `acc`, scaled by `weight`.
pub fn accumulate_span(acc: &mut [f32], l: f32, r: f32, weight: f32) {
    if !(l.is_finite() && r.is_finite()) || r <= l || weight == 0.0 {
        return;
    }
    let start = l.floor().max(0.0) as usize;
    let end = (r.ceil() as usize).min(acc.len());
    for x in start..end {
        let cover = (r.min(x as f32 + 1.0) - l.max(x as f32)).max(0.0);
        acc[x] += cover * weight;
    }
}

/// Where tile `k` lands in device pixels, and the texture v range to sample.
///
/// Returns `(y0, y1, vt, vb)`. `vt` is the v at the top of the quad. Reverse
/// scroll mirrors the quad and swaps `vt` with `vb`.
pub fn tile_screen_rows(
    k: i64,
    r0: i64,
    height: i64,
    top_dev: i64,
    bottom_dev: i64,
    reverse: bool,
) -> Option<(i64, i64, f32, f32)> {
    if height <= 0 {
        return None;
    }
    let rows = TILE_ROWS as i64;
    let vs = (k * rows).max(r0);
    let ve = (k * rows + rows).min(r0 + height);
    if ve <= vs {
        return None;
    }
    let v0 = (vs - k * rows) as f32 / TILE_ROWS as f32;
    let v1 = (ve - k * rows) as f32 / TILE_ROWS as f32;
    if reverse {
        Some((bottom_dev - (ve - r0), bottom_dev - (vs - r0), v1, v0))
    } else {
        Some((top_dev + (vs - r0), top_dev + (ve - r0), v0, v1))
    }
}

/// Coverage for one tile. Row 0 is the earliest time.
///
/// The buffer is row-major, `TILE_ROWS` by `channels * channel_width_px`.
/// Channel `c` owns columns `[c * w, (c + 1) * w)`.
pub fn rasterize_tile(
    source: &WaveSource<'_>,
    spans: &[(i64, i64, i64)],
    params: &TileParams,
    index: i64,
) -> Vec<u8> {
    let channels = params.channels.max(1);
    let width_px = params.channel_width_px.max(1);
    let stride = channels * width_px;
    let mut out = vec![0_u8; TILE_ROWS * stride];
    if !(params.samples_per_row.is_finite() && params.samples_per_row > 0.0) {
        return out;
    }
    let supersample = params.supersample.clamp(1, 4);
    let center = width_px as f32 / 2.0;
    let amplitude = if params.amplitude_px.is_finite() {
        params.amplitude_px.max(0.0)
    } else {
        0.0
    };
    if amplitude <= f32::EPSILON {
        return out;
    }
    let mut acc = vec![0.0_f32; width_px];
    for row in 0..TILE_ROWS {
        let abs = index * TILE_ROWS as i64 + row as i64;
        for channel in 0..channels {
            acc.fill(0.0);
            for sub in 0..supersample {
                let start = (abs as f64 + sub as f64 / supersample as f64) * params.samples_per_row;
                let end =
                    (abs as f64 + (sub + 1) as f64 / supersample as f64) * params.samples_per_row;
                let Some(peak) = source.envelope(channel, start, end, spans) else {
                    continue;
                };
                let (lo, hi) = if peak.min <= peak.max {
                    (peak.min, peak.max)
                } else {
                    (peak.max, peak.min)
                };
                let lo = lo.clamp(-1.0, 1.0);
                let hi = hi.clamp(-1.0, 1.0);
                let mag = lo.abs().max(hi.abs());
                if mag <= f32::EPSILON && (hi - lo) <= f32::EPSILON {
                    continue;
                }
                let (mut left, mut right) = match params.shape {
                    WaveformShape::Rectified => {
                        (center - mag * amplitude, center + mag * amplitude)
                    }
                    WaveformShape::Signed => (center + lo * amplitude, center + hi * amplitude),
                };
                if right - left < 1.0 {
                    let mid = (left + right) * 0.5;
                    left = mid - 0.5;
                    right = mid + 0.5;
                }
                let lum = match params.luminance {
                    WaveformLuminance::Uniform => 1.0,
                    WaveformLuminance::Amplitude => mag,
                };
                accumulate_span(
                    &mut acc,
                    left.max(0.0),
                    right.min(width_px as f32),
                    lum / supersample as f32,
                );
            }
            let row_start = row * stride + channel * width_px;
            for x in 0..width_px {
                out[row_start + x] = (acc[x].min(1.0) * 255.0).round() as u8;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AudioData;
    use crate::waveform::{RawSamples, WaveformMipMap};

    fn source_from(samples: &[f32], channels: usize) -> (WaveformMipMap, Vec<f32>) {
        let owned = samples.to_vec();
        let audio = AudioData {
            sample_rate: 48_000,
            channels,
            samples: owned.clone(),
            ..Default::default()
        };
        (WaveformMipMap::build(&audio), owned)
    }

    #[test]
    fn accumulate_span_partial_edges() {
        let mut acc = vec![0.0; 8];
        accumulate_span(&mut acc, 2.25, 5.5, 1.0);
        let expect = [0.0, 0.0, 0.75, 1.0, 1.0, 0.5, 0.0, 0.0];
        for (got, want) in acc.iter().zip(expect) {
            assert!((got - want).abs() < 1e-5, "{acc:?}");
        }
    }

    #[test]
    fn rectified_is_symmetric() {
        let mut samples = Vec::new();
        let mut state = 7_u64;
        for _ in 0..8_000 {
            state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let unit = ((state >> 16) as u32 % 1000) as f32 / 500.0 - 1.0;
            samples.push(unit);
        }
        let (mip, samples) = source_from(&samples, 1);
        let source = crate::waveform::WaveSource {
            mip: &mip,
            raw: RawSamples::F32(&samples),
            frames: samples.len() as i64,
        };
        let width = 16;
        let params = TileParams {
            samples_per_row: 40.0,
            channels: 1,
            channel_width_px: width,
            amplitude_px: width as f32 / 2.0,
            supersample: 4,
            shape: WaveformShape::Rectified,
            luminance: WaveformLuminance::Uniform,
        };
        let tile = rasterize_tile(&source, &[(0, samples.len() as i64, 0)], &params, 0);
        for row in 0..TILE_ROWS {
            for x in 0..width / 2 {
                let left = tile[row * width + x];
                let right = tile[row * width + (width - 1 - x)];
                assert!(
                    left.abs_diff(right) <= 1,
                    "row {row} column {x}: {left} vs {right}"
                );
            }
        }
    }

    #[test]
    fn tile_depends_only_on_index() {
        let samples: Vec<f32> = (0..2_000).map(|i| ((i % 50) as f32 / 25.0) - 1.0).collect();
        let (mip, samples) = source_from(&samples, 1);
        let source = crate::waveform::WaveSource {
            mip: &mip,
            raw: RawSamples::F32(&samples),
            frames: samples.len() as i64,
        };
        let params = TileParams {
            samples_per_row: 8.0,
            channels: 1,
            channel_width_px: 8,
            amplitude_px: 4.0,
            supersample: 2,
            shape: WaveformShape::Signed,
            luminance: WaveformLuminance::Amplitude,
        };
        let spans = [(0_i64, samples.len() as i64, 0)];
        assert_eq!(
            rasterize_tile(&source, &spans, &params, 5),
            rasterize_tile(&source, &spans, &params, 5)
        );
        let first = tile_screen_rows(2, 100, 400, 0, 400, false).unwrap();
        let shifted = tile_screen_rows(2, 103, 400, 0, 400, false).unwrap();
        assert_eq!(first.0 - shifted.0, 3);
        assert_eq!(first.1 - shifted.1, 3);
        assert!((first.2 - shifted.2).abs() < 1e-6);
        assert!((first.3 - shifted.3).abs() < 1e-6);
    }

    #[test]
    fn reverse_scroll_flips_v() {
        let forward = tile_screen_rows(2, 100, 400, 0, 400, false).unwrap();
        let reverse = tile_screen_rows(2, 100, 400, 0, 400, true).unwrap();
        assert_eq!(reverse.0, 400 - forward.1);
        assert_eq!(reverse.1, 400 - forward.0);
        assert!((reverse.2 - forward.3).abs() < 1e-6);
        assert!((reverse.3 - forward.2).abs() < 1e-6);
    }

    #[test]
    fn silence_before_song_is_empty() {
        let (mip, samples) = source_from(&[0.2; 64], 1);
        let source = crate::waveform::WaveSource {
            mip: &mip,
            raw: RawSamples::F32(&samples),
            frames: samples.len() as i64,
        };
        let params = TileParams {
            samples_per_row: 10.0,
            channels: 1,
            channel_width_px: 8,
            amplitude_px: 4.0,
            supersample: 1,
            shape: WaveformShape::Rectified,
            luminance: WaveformLuminance::Uniform,
        };
        let tile = rasterize_tile(&source, &[(0, 64, 0)], &params, -1);
        assert!(tile.iter().all(|value| *value == 0));
    }

    #[test]
    fn supersampling_softens_vertical_edges() {
        let mut samples = vec![0.0_f32; 200];
        for sample in &mut samples[50..] {
            *sample = 1.0;
        }
        let (mip, samples) = source_from(&samples, 1);
        let source = crate::waveform::WaveSource {
            mip: &mip,
            raw: RawSamples::F32(&samples),
            frames: samples.len() as i64,
        };
        let params = TileParams {
            samples_per_row: 100.0,
            channels: 1,
            channel_width_px: 8,
            amplitude_px: 4.0,
            supersample: 4,
            shape: WaveformShape::Rectified,
            luminance: WaveformLuminance::Uniform,
        };
        let tile = rasterize_tile(&source, &[(0, 200, 0)], &params, 0);
        let center = tile[4];
        assert!(center > 0 && center < 255, "{center}");
    }
}
