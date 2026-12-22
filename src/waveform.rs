// SPDX-License-Identifier: GPL-3.0-or-later

use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use crate::audio::AudioData;

static NEXT_WAVEFORM_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveFilterType {
    HighPass,
    LowPass,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImpulseResponse {
    Infinite,
    Finite,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WaveFilterSettings {
    pub enabled: bool,
    pub filter_type: WaveFilterType,
    pub response: ImpulseResponse,
    pub strength: u8,
    pub show_original: bool,
    pub rescale: bool,
}

impl Default for WaveFilterSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            filter_type: WaveFilterType::HighPass,
            response: ImpulseResponse::Infinite,
            strength: 10,
            show_original: true,
            rescale: true,
        }
    }
}

impl WaveFilterSettings {
    /// Settings shown before the filter has been applied. The checkbox starts
    /// on so Enter can apply it; the live waveform stays unfiltered until OK.
    pub fn dialog_default() -> Self {
        Self {
            enabled: true,
            ..Self::default()
        }
    }

    pub fn sanitized(mut self) -> Self {
        self.strength = self.strength.clamp(1, 10);
        self
    }
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Peak {
    pub min: f32,
    pub max: f32,
}

#[derive(Clone, Debug, Default)]
pub struct WaveformMipMap {
    /// Unique for every built map. `0` is only the empty default value.
    pub id: u64,
    pub channels: usize,
    /// Level zero represents one peak for every 64 source frames. Each later
    /// level combines two entries from the previous level.
    pub levels: Vec<Vec<Peak>>,
    pub base_frames_per_peak: usize,
}

/// Builds waveform peaks from a stream of interleaved frames.
pub struct PeakAccumulator {
    channels: usize,
    base_frames_per_peak: usize,
    frames_in_peak: usize,
    current: Vec<Peak>,
    base: Vec<Peak>,
}

impl PeakAccumulator {
    pub fn new(channels: usize, base_frames_per_peak: usize) -> Self {
        let channels = channels.max(1);
        Self {
            channels,
            base_frames_per_peak: base_frames_per_peak.max(1),
            frames_in_peak: 0,
            current: vec![
                Peak {
                    min: f32::INFINITY,
                    max: f32::NEG_INFINITY,
                };
                channels
            ],
            base: Vec::new(),
        }
    }

    pub fn push_frame(&mut self, frame: &[f32]) {
        for channel in 0..self.channels {
            let value = frame.get(channel).copied().unwrap_or(0.0);
            let peak = &mut self.current[channel];
            peak.min = peak.min.min(value);
            peak.max = peak.max.max(value);
        }
        self.frames_in_peak += 1;
        if self.frames_in_peak >= self.base_frames_per_peak {
            self.flush_peak();
        }
    }

    pub fn push_interleaved(&mut self, samples: &[f32]) {
        let mut offset = 0;
        while offset < samples.len() {
            let end = (offset + self.channels).min(samples.len());
            self.push_frame(&samples[offset..end]);
            offset = end;
        }
    }

    fn flush_peak(&mut self) {
        for peak in &mut self.current {
            if !peak.min.is_finite() {
                *peak = Peak::default();
            }
            self.base.push(*peak);
            *peak = Peak {
                min: f32::INFINITY,
                max: f32::NEG_INFINITY,
            };
        }
        self.frames_in_peak = 0;
    }

    pub fn finish(mut self) -> WaveformMipMap {
        if self.frames_in_peak > 0 {
            self.flush_peak();
        }
        WaveformMipMap::from_base_peaks(self.channels, self.base, self.base_frames_per_peak)
    }
}

impl WaveformMipMap {
    pub fn from_base_peaks(channels: usize, base: Vec<Peak>, base_frames_per_peak: usize) -> Self {
        let channels = channels.max(1);
        let mut levels = if base.is_empty() {
            Vec::new()
        } else {
            vec![base]
        };
        while levels.last().map_or(0, |level| level.len() / channels) > 1 {
            let previous = levels.last().expect("waveform level");
            let previous_count = previous.len() / channels;
            let mut next = Vec::with_capacity(previous_count.div_ceil(2) * channels);
            for pair in (0..previous_count).step_by(2) {
                for channel in 0..channels {
                    let first = previous[pair * channels + channel];
                    let second = previous
                        .get((pair + 1) * channels + channel)
                        .copied()
                        .unwrap_or(first);
                    next.push(Peak {
                        min: first.min.min(second.min),
                        max: first.max.max(second.max),
                    });
                }
            }
            levels.push(next);
        }

        Self {
            id: NEXT_WAVEFORM_ID.fetch_add(1, Ordering::Relaxed),
            channels,
            levels,
            base_frames_per_peak: base_frames_per_peak.max(1),
        }
    }

    pub fn build(audio: &AudioData) -> Self {
        if audio.samples.is_empty() {
            if let Ok(waveform) = audio.waveform_from_source() {
                return waveform;
            }
            return Self::default();
        }
        let channels = audio.channels.max(1);
        let mut peaks = PeakAccumulator::new(channels, 64);
        peaks.push_interleaved(&audio.samples);
        peaks.finish()
    }

    pub fn build_filtered(audio: &AudioData, settings: &WaveFilterSettings) -> FilteredWave {
        if audio.channels == 0 {
            return FilteredWave::default();
        }
        if audio.samples.is_empty() {
            return FilteredWave {
                mip: audio
                    .filtered_waveform_from_source(settings)
                    .unwrap_or_default(),
                samples: Vec::new(),
            };
        }
        let strength = settings.strength.clamp(1, 10) as f64 / 10.0;
        let sample_rate = audio.sample_rate.max(1) as f64;
        let cutoff = match settings.filter_type {
            WaveFilterType::HighPass => (2.0 * 10_f64.powf(4.0 * strength)).clamp(0.5, 20_000.0),
            WaveFilterType::LowPass => {
                (2.0 * 10_f64.powf(4.0 * (1.0 - strength)) + 49.0).clamp(50.0, 20_050.0)
            }
        }
        .min(sample_rate * 0.49);
        let mut filtered = audio.clone();
        for channel in 0..audio.channels {
            let source: Vec<f32> = audio
                .samples
                .iter()
                .skip(channel)
                .step_by(audio.channels)
                .copied()
                .collect();
            let output = match settings.response {
                ImpulseResponse::Infinite => {
                    filter_iir(&source, sample_rate, cutoff, settings.filter_type)
                }
                ImpulseResponse::Finite => {
                    filter_fir(&source, sample_rate, cutoff, settings.filter_type)
                }
            };
            for (frame, value) in output.into_iter().enumerate() {
                filtered.samples[frame * audio.channels + channel] = value;
            }
        }
        if settings.rescale {
            let original_peak = audio
                .samples
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
            let filtered_peak = filtered
                .samples
                .iter()
                .fold(0.0_f32, |peak, sample| peak.max(sample.abs()));
            if filtered_peak > f32::EPSILON {
                let scale = original_peak / filtered_peak;
                for sample in &mut filtered.samples {
                    *sample *= scale;
                }
            }
        }
        let mip = Self::build(&filtered);
        let samples = filtered
            .samples
            .iter()
            .map(|sample| (*sample as f64 * 32767.0).round().clamp(-32768.0, 32767.0) as i16)
            .collect();
        FilteredWave { mip, samples }
    }
}

/// Filtered waveform plus the filtered PCM, so the overlay can be drawn
/// from the same samples the peaks were measured on.
#[derive(Clone, Debug, Default)]
pub struct FilteredWave {
    pub mip: WaveformMipMap,
    pub samples: Vec<i16>,
}

/// Interleaved PCM a [`WaveSource`] can read while measuring a pixel row.
#[derive(Clone, Copy)]
pub enum RawSamples<'a> {
    None,
    /// Interleaved samples in `-1..=1`.
    F32(&'a [f32]),
    /// Interleaved samples. A value is divided by `32768` to reach `-1..=1`.
    I16(&'a [i16]),
}

impl RawSamples<'_> {
    fn sample(self, frame: usize, channel: usize, channels: usize) -> f32 {
        let index = frame * channels + channel;
        match self {
            Self::None => 0.0,
            Self::F32(samples) => samples.get(index).copied().unwrap_or(0.0),
            Self::I16(samples) => samples
                .get(index)
                .map(|value| f32::from(*value) / 32768.0)
                .unwrap_or(0.0),
        }
    }
}

/// Mip map plus the PCM it was built from, when that PCM is still available.
pub struct WaveSource<'a> {
    pub mip: &'a WaveformMipMap,
    pub raw: RawSamples<'a>,
    pub frames: i64,
}

impl WaveSource<'_> {
    /// Min and max of `channel` over song frames `[s0, s1)`.
    pub fn extrema(&self, channel: usize, s0: i64, s1: i64) -> Option<Peak> {
        let channels = self.mip.channels.max(1);
        if channel >= channels {
            return None;
        }
        let frames = self.frames.max(0);
        let s0 = s0.clamp(0, frames);
        let s1 = s1.clamp(0, frames);
        if s1 <= s0 {
            return None;
        }
        let base = self.mip.base_frames_per_peak.max(1) as i64;
        if matches!(self.raw, RawSamples::None) {
            return self.level_query(channel, s0 / base, (s1 - 1) / base + 1);
        }
        if s1 - s0 <= 2 * base {
            return self.scan_raw(channel, s0, s1);
        }
        let b0 = (s0 + base - 1) / base;
        let b1 = s1 / base;
        let mut acc = None;
        if let Some(peak) = self.scan_raw(channel, s0, (b0 * base).min(s1)) {
            fold_peak(&mut acc, peak);
        }
        if let Some(peak) = self.level_query(channel, b0, b1) {
            fold_peak(&mut acc, peak);
        }
        if let Some(peak) = self.scan_raw(channel, (b1 * base).max(s0), s1) {
            fold_peak(&mut acc, peak);
        }
        acc
    }

    /// Linear sample at a fractional song frame. `None` without raw PCM,
    /// or when `pos` is outside the song.
    pub fn value_at(&self, channel: usize, pos: f64) -> Option<f32> {
        if matches!(self.raw, RawSamples::None) || !pos.is_finite() {
            return None;
        }
        let channels = self.mip.channels.max(1);
        if channel >= channels {
            return None;
        }
        let frame = pos.floor();
        if frame < 0.0 || frame >= self.frames.max(0) as f64 {
            return None;
        }
        let frame = frame as usize;
        let frames = self.frames.max(0) as usize;
        let next = (frame + 1).min(frames.saturating_sub(1));
        let start = self.raw.sample(frame, channel, channels);
        let end = self.raw.sample(next, channel, channels);
        let t = (pos - frame as f64) as f32;
        Some(start + (end - start) * t)
    }

    /// Min and max over chart-sample interval `[a, b)`, mapped through `spans`.
    ///
    /// Each span is `(chart_start, chart_end, song_start)`. Chart samples that
    /// fall in no span, including warp gaps, contribute nothing.
    pub fn envelope(
        &self,
        channel: usize,
        a: f64,
        b: f64,
        spans: &[(i64, i64, i64)],
    ) -> Option<Peak> {
        if !(a.is_finite() && b.is_finite()) || b <= a {
            return None;
        }
        let mut acc = None;
        for &(chart_start, chart_end, song_start) in spans {
            if chart_end <= chart_start {
                continue;
            }
            let ca = a.max(chart_start as f64);
            let cb = b.min(chart_end as f64);
            if cb <= ca {
                continue;
            }
            let sa = song_start as f64 + (ca - chart_start as f64);
            let sb = song_start as f64 + (cb - chart_start as f64);
            if let Some(peak) = self.extrema(channel, sa.ceil() as i64, sb.ceil() as i64) {
                fold_peak(&mut acc, peak);
            }
            if let Some(value) = self.value_at(channel, sa) {
                fold_peak(
                    &mut acc,
                    Peak {
                        min: value,
                        max: value,
                    },
                );
            }
            if let Some(value) = self.value_at(channel, sb) {
                fold_peak(
                    &mut acc,
                    Peak {
                        min: value,
                        max: value,
                    },
                );
            }
        }
        acc
    }

    fn scan_raw(&self, channel: usize, s0: i64, s1: i64) -> Option<Peak> {
        if s1 <= s0 {
            return None;
        }
        let channels = self.mip.channels.max(1);
        let mut min = f32::INFINITY;
        let mut max = f32::NEG_INFINITY;
        for frame in s0..s1 {
            let value = self.raw.sample(frame as usize, channel, channels);
            min = min.min(value);
            max = max.max(value);
        }
        (min.is_finite() && max.is_finite()).then_some(Peak { min, max })
    }

    /// Min/max of level-0 bins `[lo, hi)` by walking the mip.
    fn level_query(&self, channel: usize, mut lo: i64, mut hi: i64) -> Option<Peak> {
        let channels = self.mip.channels.max(1);
        let bin_count = self
            .mip
            .levels
            .first()
            .map(|level| level.len() / channels)
            .unwrap_or(0) as i64;
        lo = lo.max(0);
        hi = hi.min(bin_count);
        if lo >= hi {
            return None;
        }
        let mut acc = None;
        let mut level = 0;
        while lo < hi {
            if lo & 1 == 1 {
                self.take(level, lo, channel, &mut acc);
                lo += 1;
            }
            if hi & 1 == 1 {
                hi -= 1;
                self.take(level, hi, channel, &mut acc);
            }
            lo >>= 1;
            hi >>= 1;
            level += 1;
            if level > self.mip.levels.len() {
                break;
            }
        }
        acc
    }

    fn take(&self, level: usize, index: i64, channel: usize, acc: &mut Option<Peak>) {
        let channels = self.mip.channels.max(1);
        let Some(source) = self.mip.levels.get(level) else {
            return;
        };
        let slot = index as usize * channels + channel;
        if let Some(peak) = source.get(slot).copied() {
            fold_peak(acc, peak);
        }
    }
}

fn fold_peak(acc: &mut Option<Peak>, peak: Peak) {
    if !(peak.min.is_finite() && peak.max.is_finite()) {
        return;
    }
    match acc {
        Some(current) => {
            current.min = current.min.min(peak.min);
            current.max = current.max.max(peak.max);
        }
        None => *acc = Some(peak),
    }
}

fn filter_iir(
    source: &[f32],
    sample_rate: f64,
    cutoff: f64,
    filter_type: WaveFilterType,
) -> Vec<f32> {
    let mut current = source.to_vec();
    for _ in 0..3 {
        let mut output = vec![0.0_f32; current.len()];
        match filter_type {
            WaveFilterType::LowPass => {
                let alpha =
                    (1.0 - (-2.0 * std::f64::consts::PI * cutoff / sample_rate).exp()) as f32;
                let mut previous = 0.0_f32;
                for (destination, sample) in output.iter_mut().zip(&current) {
                    previous += alpha * (*sample - previous);
                    *destination = previous;
                }
            }
            WaveFilterType::HighPass => {
                let dt = 1.0 / sample_rate;
                let rc = 1.0 / (2.0 * std::f64::consts::PI * cutoff);
                let alpha = (rc / (rc + dt)) as f32;
                let mut previous_input = 0.0_f32;
                let mut previous_output = 0.0_f32;
                for (destination, sample) in output.iter_mut().zip(&current) {
                    let value = alpha * (previous_output + *sample - previous_input);
                    *destination = value;
                    previous_input = *sample;
                    previous_output = value;
                }
            }
        }
        current = output;
    }
    current
}

fn filter_fir(
    source: &[f32],
    sample_rate: f64,
    cutoff: f64,
    filter_type: WaveFilterType,
) -> Vec<f32> {
    let window = (sample_rate / cutoff).round().clamp(1.0, 4096.0) as usize;
    let mut low_pass = vec![0.0_f32; source.len()];
    let mut sum = 0.0_f64;
    for (index, sample) in source.iter().enumerate() {
        sum += *sample as f64;
        if index >= window {
            sum -= source[index - window] as f64;
        }
        let count = (index + 1).min(window);
        low_pass[index] = (sum / count as f64) as f32;
    }
    match filter_type {
        WaveFilterType::LowPass => low_pass,
        WaveFilterType::HighPass => source
            .iter()
            .zip(low_pass)
            .map(|(original, low)| *original - low)
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn peak_accumulator_matches_build_from_samples() {
        let samples: Vec<f32> = (0..256)
            .flat_map(|index| [index as f32 / 256.0, -(index as f32) / 256.0])
            .collect();
        let audio = AudioData {
            sample_rate: 48_000,
            channels: 2,
            samples: samples.clone(),
            ..Default::default()
        };
        let mut acc = PeakAccumulator::new(2, 64);
        acc.push_interleaved(&samples);
        let streamed = acc.finish();
        let built = WaveformMipMap::build(&audio);
        assert_eq!(streamed.base_frames_per_peak, 64);
        assert_eq!(streamed.levels.len(), built.levels.len());
        assert_eq!(streamed.levels[0].len(), built.levels[0].len());
        let last = streamed.levels.last().unwrap();
        assert!(last[0].max > 0.95);
        assert!(last[1].min < -0.95);
    }

    #[test]
    fn mipmap_preserves_extrema() {
        let audio = AudioData {
            sample_rate: 48_000,
            channels: 2,
            samples: (0..512)
                .flat_map(|index| [index as f32 / 512.0, -(index as f32) / 512.0])
                .collect(),
            ..Default::default()
        };
        let waveform = WaveformMipMap::build(&audio);
        let last = waveform.levels.last().unwrap();
        assert!(last[0].max > 0.99);
        assert!(last[1].min < -0.99);
    }

    #[test]
    fn wave_filter_dialog_starts_enabled_without_filtering_the_song() {
        let live = WaveFilterSettings::default();
        assert!(!live.enabled);
        let dialog = WaveFilterSettings::dialog_default();
        assert!(dialog.enabled);
        assert_eq!(dialog.filter_type, WaveFilterType::HighPass);
        assert_eq!(dialog.response, ImpulseResponse::Infinite);
        assert_eq!(dialog.strength, 10);
        assert!(dialog.show_original);
        assert!(dialog.rescale);
        let clamped = WaveFilterSettings {
            strength: 0,
            ..WaveFilterSettings::default()
        }
        .sanitized();
        assert_eq!(clamped.strength, 1);
        let json = serde_json::to_string(&WaveFilterSettings {
            enabled: true,
            filter_type: WaveFilterType::LowPass,
            response: ImpulseResponse::Finite,
            strength: 4,
            show_original: false,
            rescale: false,
        })
        .unwrap();
        let parsed: WaveFilterSettings = serde_json::from_str(&json).unwrap();
        assert!(parsed.enabled);
        assert_eq!(parsed.filter_type, WaveFilterType::LowPass);
        assert_eq!(parsed.response, ImpulseResponse::Finite);
        assert_eq!(parsed.strength, 4);
        assert!(!parsed.show_original);
        assert!(!parsed.rescale);
    }

    #[test]
    fn high_pass_removes_dc_from_waveform() {
        let audio = AudioData {
            sample_rate: 48_000,
            channels: 1,
            samples: vec![0.5; 48_000],
            ..Default::default()
        };
        let settings = WaveFilterSettings {
            strength: 5,
            rescale: false,
            ..Default::default()
        };
        let filtered = WaveformMipMap::build_filtered(&audio, &settings);
        let settled = &filtered.mip.levels[0][filtered.mip.levels[0].len() / 2..];
        assert!(settled
            .iter()
            .all(|peak| peak.min.abs() < 0.01 && peak.max.abs() < 0.01));
    }

    #[test]
    fn finite_low_pass_retains_constant_signal() {
        let source = vec![0.25; 2_000];
        let filtered = filter_fir(&source, 48_000.0, 1_000.0, WaveFilterType::LowPass);
        assert!((filtered[1_000] - 0.25).abs() < f32::EPSILON);
    }

    fn lcg(state: &mut u64) -> u32 {
        *state = state.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        (*state >> 16) as u32
    }

    #[test]
    fn extrema_matches_brute_force() {
        let mut state = 0x1234_5678_u64;
        let channels = 3;
        let frames = 50_000;
        let mut samples = Vec::with_capacity(frames * channels);
        for _ in 0..frames * channels {
            let unit = (lcg(&mut state) as f32 / 65535.0) * 2.0 - 1.0;
            samples.push(unit);
        }
        let audio = AudioData {
            sample_rate: 48_000,
            channels,
            samples: samples.clone(),
            ..Default::default()
        };
        let mip = WaveformMipMap::build(&audio);
        let source = WaveSource {
            mip: &mip,
            raw: RawSamples::F32(&audio.samples),
            frames: frames as i64,
        };
        let mut rng = 0xA5A5_u64;
        for n in 0..500 {
            let (s0, s1) = if n < 8 {
                let preset = [0, 1, 63, 64, 65, 129, frames, frames];
                (0_i64, preset[n] as i64)
            } else {
                let a = (lcg(&mut rng) as usize) % (frames + 1);
                let b = (lcg(&mut rng) as usize) % (frames + 1);
                (a.min(b) as i64, a.max(b) as i64)
            };
            for channel in 0..channels {
                let got = source.extrema(channel, s0, s1);
                let mut min = f32::INFINITY;
                let mut max = f32::NEG_INFINITY;
                for frame in s0.max(0)..s1.min(frames as i64) {
                    let value = samples[frame as usize * channels + channel];
                    min = min.min(value);
                    max = max.max(value);
                }
                match got {
                    None => assert!(s1 <= s0 || !min.is_finite()),
                    Some(peak) => {
                        assert_eq!(peak.min.to_bits(), min.to_bits());
                        assert_eq!(peak.max.to_bits(), max.to_bits());
                    }
                }
            }
        }
    }

    #[test]
    fn extrema_without_raw_covers_touching_bins() {
        let channels = 1;
        let frames = 4_000;
        let samples: Vec<f32> = (0..frames)
            .map(|frame| ((frame * 17) % 100) as f32 / 50.0 - 1.0)
            .collect();
        let audio = AudioData {
            sample_rate: 48_000,
            channels,
            samples: samples.clone(),
            ..Default::default()
        };
        let mip = WaveformMipMap::build(&audio);
        let source = WaveSource {
            mip: &mip,
            raw: RawSamples::None,
            frames: frames as i64,
        };
        let base = mip.base_frames_per_peak as i64;
        let level0 = &mip.levels[0];
        for (s0, s1) in [
            (0, 1),
            (10, 200),
            (63, 130),
            (0, frames as i64),
            (1000, 1000),
        ] {
            let got = source.extrema(0, s0, s1);
            if s1 <= s0 {
                assert!(got.is_none());
                continue;
            }
            let lo = s0 / base;
            let hi = (s1 - 1) / base + 1;
            let mut min = f32::INFINITY;
            let mut max = f32::NEG_INFINITY;
            for bin in lo..hi {
                let peak = level0[bin as usize];
                min = min.min(peak.min);
                max = max.max(peak.max);
            }
            let peak = got.expect("bins");
            assert_eq!(peak.min.to_bits(), min.to_bits());
            assert_eq!(peak.max.to_bits(), max.to_bits());
            let mut true_min = f32::INFINITY;
            let mut true_max = f32::NEG_INFINITY;
            for value in &samples[s0 as usize..s1 as usize] {
                true_min = true_min.min(*value);
                true_max = true_max.max(*value);
            }
            assert!(peak.min <= true_min);
            assert!(peak.max >= true_max);
        }
    }

    #[test]
    fn value_at_interpolates() {
        let samples = [0.0_f32, 1.0];
        let mip = WaveformMipMap {
            channels: 1,
            ..WaveformMipMap::default()
        };
        let source = WaveSource {
            mip: &mip,
            raw: RawSamples::F32(&samples),
            frames: 2,
        };
        assert!((source.value_at(0, 0.25).unwrap() - 0.25).abs() < 1e-6);
        assert!(source.value_at(0, -0.1).is_none());
        assert!(source.value_at(0, 2.0).is_none());
    }

    #[test]
    fn envelope_skips_warp_gaps() {
        let samples: Vec<f32> = (0..300).map(|frame| frame as f32 / 300.0).collect();
        let audio = AudioData {
            sample_rate: 48_000,
            channels: 1,
            samples: samples.clone(),
            ..Default::default()
        };
        let mip = WaveformMipMap::build(&audio);
        let source = WaveSource {
            mip: &mip,
            raw: RawSamples::F32(&audio.samples),
            frames: 300,
        };
        let spans = [(0_i64, 100, 0), (200, 300, 100)];
        assert!(source.envelope(0, 120.0, 180.0, &spans).is_none());
        let peak = source.envelope(0, 150.0, 250.0, &spans).unwrap();
        assert!((peak.min - 100.0 / 300.0).abs() < 1e-5);
        assert!((peak.max - 150.0 / 300.0).abs() < 1e-5);
    }
}
