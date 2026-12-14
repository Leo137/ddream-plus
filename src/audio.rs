// SPDX-License-Identifier: GPL-3.0-or-later

use std::fs::File;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{anyhow, Context, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{Decoder, DecoderOptions};
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;
use symphonia::core::units::{Time, TimeBase};

use crate::waveform::{PeakAccumulator, WaveFilterSettings, WaveformMipMap};

/// Keep at most this many interleaved samples in RAM (~192 MiB of f32).
/// Longer songs stream from the original file so a 6-hour chart cannot OOM.
const MAX_RESIDENT_SAMPLES: usize = 48 * 1024 * 1024;

/// Whole frames of silence for `seconds` at `sample_rate`.
pub fn silence_frame_count(sample_rate: u32, seconds: f64) -> i64 {
    if sample_rate == 0 || !seconds.is_finite() || seconds <= 0.0 {
        return 0;
    }
    let frames = (seconds * f64::from(sample_rate)).round();
    if frames < 1.0 || frames > i64::MAX as f64 {
        return 0;
    }
    frames as i64
}

/// Insert `silence_frames` of zeros at the start or the end of interleaved PCM.
pub fn insert_silence_samples(
    samples: &[f32],
    channels: usize,
    silence_frames: i64,
    at_end: bool,
) -> Vec<f32> {
    let channels = channels.max(1);
    let silence_len = silence_frames.max(0) as usize * channels;
    let mut silence = Vec::new();
    silence.resize(silence_len, 0.0);
    if at_end {
        let mut out = samples.to_vec();
        out.extend(silence);
        out
    } else {
        silence.extend_from_slice(samples);
        silence
    }
}

/// Hidden copy of the audio file from before an unsaved silence edit.
///
/// The edited file is written immediately so playback matches it. Saving the
/// simfile deletes this copy. Opening the song again without that save puts
/// the original audio back, so the chart and the file stay in step.
pub fn audio_edit_backup_path(music: &Path) -> PathBuf {
    let name = music
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("audio");
    music.with_file_name(format!(".{name}.ddream-audio-bak"))
}

/// Copies `music` aside once. A later edit keeps the first copy, which is the
/// file from before any unsaved silence was added.
pub fn preserve_original_audio(music: &Path) -> Result<()> {
    let backup = audio_edit_backup_path(music);
    if backup.is_file() {
        return Ok(());
    }
    std::fs::copy(music, &backup)
        .with_context(|| format!("failed to back up {}", music.display()))?;
    Ok(())
}

/// Puts the pre-edit audio back when a silence edit was never saved with the simfile.
pub fn restore_uncommitted_audio_backup(music: &Path) -> Result<()> {
    let backup = audio_edit_backup_path(music);
    if !backup.is_file() {
        return Ok(());
    }
    std::fs::copy(&backup, music).with_context(|| {
        format!(
            "failed to restore {} from {}",
            music.display(),
            backup.display()
        )
    })?;
    std::fs::remove_file(&backup)
        .with_context(|| format!("failed to remove {}", backup.display()))?;
    Ok(())
}

/// Writes `audio` over `path`, leaving the original in place if encoding fails.
pub fn replace_audio_file(audio: &AudioData, path: &Path) -> Result<()> {
    let stem = path
        .file_stem()
        .and_then(|name| name.to_str())
        .unwrap_or("audio");
    let extension = path
        .extension()
        .and_then(|name| name.to_str())
        .unwrap_or("audio");
    let temp = path.with_file_name(format!(".{stem}.ddream-writing.{extension}"));
    if let Err(error) = audio.export_to(&temp) {
        let _ = std::fs::remove_file(&temp);
        return Err(error);
    }
    if std::fs::rename(&temp, path).is_err() {
        if std::fs::remove_file(path).is_ok() && std::fs::rename(&temp, path).is_ok() {
            return Ok(());
        }
        let _ = std::fs::remove_file(&temp);
        anyhow::bail!("failed to replace {}", path.display());
    }
    Ok(())
}

const PREFETCH_SECONDS: u32 = 12;
const PREFETCH_REFILL_SECONDS: u32 = 4;
const PREFETCH_PREROLL_MILLIS: u32 = 250;

#[derive(Clone, Debug, Default)]
pub struct AudioData {
    pub sample_rate: u32,
    pub channels: usize,
    /// Interleaved normalized samples when the song fits in RAM.
    pub samples: Vec<f32>,
    pub(crate) source_path: Option<PathBuf>,
    pub(crate) frame_len: i64,
    /// Decoded PCM of a long song kept on disk when no streaming decoder can
    /// read its format (MP3 decodes through libmad, which cannot seek).
    pub(crate) pcm_spill: Option<Arc<PcmSpill>>,
}

/// Interleaved signed 16-bit PCM in a temp file, removed on drop. libmad
/// output is already quantized to 16 bits, so this is lossless.
#[derive(Debug)]
pub(crate) struct PcmSpill {
    path: PathBuf,
    channels: usize,
    frames: i64,
}

impl PcmSpill {
    fn create(channels: usize) -> Result<(Self, std::io::BufWriter<File>)> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "ddream-pcm-{}-{}.raw",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        let file = File::create(&path)
            .with_context(|| format!("failed to create {}", path.display()))?;
        Ok((
            Self {
                path,
                channels: channels.max(1),
                frames: 0,
            },
            std::io::BufWriter::with_capacity(1 << 20, file),
        ))
    }

    fn write(writer: &mut std::io::BufWriter<File>, samples: &[f32]) -> std::io::Result<()> {
        use std::io::Write;
        let mut bytes = Vec::with_capacity(samples.len() * 2);
        for sample in samples {
            let value = (sample * 32768.0).round().clamp(-32768.0, 32767.0) as i16;
            bytes.extend_from_slice(&value.to_le_bytes());
        }
        writer.write_all(&bytes)
    }

    fn read_frames(&self, start: i64, frames: usize) -> Result<Vec<f32>> {
        use std::io::{Read, Seek, SeekFrom};
        let start = start.max(0);
        if frames == 0 || start >= self.frames {
            return Ok(Vec::new());
        }
        let frames = frames.min((self.frames - start) as usize);
        let mut file = File::open(&self.path)
            .with_context(|| format!("failed to open {}", self.path.display()))?;
        file.seek(SeekFrom::Start(start as u64 * self.channels as u64 * 2))?;
        let mut bytes = vec![0_u8; frames * self.channels * 2];
        file.read_exact(&mut bytes)?;
        Ok(bytes
            .chunks_exact(2)
            .map(|pair| f32::from(i16::from_le_bytes([pair[0], pair[1]])) / 32768.0)
            .collect())
    }
}

impl Drop for PcmSpill {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What a decode that outgrows RAM keeps of the PCM.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SpillMode {
    /// Nothing. Playback streams from the source file.
    Stream,
    /// A 16-bit temp file that playback reads from.
    Pcm16File,
}

pub struct DecodedAudio {
    pub audio: AudioData,
    pub waveform: WaveformMipMap,
}

impl AudioData {
    pub fn frame_count(&self) -> i64 {
        if self.frame_len > 0 {
            self.frame_len
        } else {
            self.samples
                .len()
                .checked_div(self.channels)
                .unwrap_or_default() as i64
        }
    }

    pub fn is_resident(&self) -> bool {
        !self.samples.is_empty()
    }

    pub fn duration_seconds(&self) -> f64 {
        if self.sample_rate == 0 {
            0.0
        } else {
            self.frame_count() as f64 / self.sample_rate as f64
        }
    }

    /// PCM with `seconds` of silence inserted at the start (`at_end == false`)
    /// or the end. The returned frame count is the inserted silence.
    pub fn with_inserted_silence(&self, seconds: f64, at_end: bool) -> Result<(Self, i64)> {
        let frames = silence_frame_count(self.sample_rate, seconds);
        if frames <= 0 {
            anyhow::bail!("enter a silence length greater than zero");
        }
        let channels = self.channels.max(1);
        let samples = self.copy_resident_samples()?;
        let extra = frames as usize * channels;
        if samples.len().saturating_add(extra) > MAX_RESIDENT_SAMPLES {
            anyhow::bail!("adding this much silence would make the audio too long to edit");
        }
        let samples = insert_silence_samples(&samples, channels, frames, at_end);
        let frame_len = (samples.len() / channels) as i64;
        Ok((
            Self {
                sample_rate: self.sample_rate,
                channels: self.channels,
                samples,
                source_path: self.source_path.clone(),
                frame_len,
                pcm_spill: None,
            },
            frames,
        ))
    }

    fn copy_resident_samples(&self) -> Result<Vec<f32>> {
        let channels = self.channels.max(1);
        if !self.samples.is_empty() {
            return Ok(self.samples.clone());
        }
        let frame_count = self.frame_count();
        if frame_count <= 0 {
            anyhow::bail!("the open song has no audio to edit");
        }
        let expected = frame_count as usize * channels;
        if expected > MAX_RESIDENT_SAMPLES {
            anyhow::bail!("this audio is too long to edit in memory");
        }
        let decoded = self.decode_frames(0, frame_count as usize)?;
        if decoded.len() + channels < expected {
            anyhow::bail!("could not read the whole audio file into memory");
        }
        Ok(decoded)
    }

    fn mono_frame(&self, frame: i64) -> f32 {
        if self.channels == 0 || frame < 0 || frame >= self.frame_count() {
            return 0.0;
        }
        if self.samples.is_empty() {
            return 0.0;
        }
        let start = frame as usize * self.channels;
        let end = start + self.channels;
        self.samples.get(start..end).map_or(0.0, |samples| {
            samples.iter().sum::<f32>() / self.channels as f32
        })
    }

    pub fn decode(path: &Path) -> Result<Self> {
        Ok(Self::decode_with_waveform(path)?.audio)
    }

    pub fn decode_with_waveform(path: &Path) -> Result<DecodedAudio> {
        Self::decode_with_waveform_limit(path, MAX_RESIDENT_SAMPLES)
    }

    fn decode_with_waveform_limit(
        path: &Path,
        max_resident_samples: usize,
    ) -> Result<DecodedAudio> {
        Self::decode_with_waveform_spill(path, max_resident_samples, SpillMode::Pcm16File)
    }

    fn decode_with_waveform_spill(
        path: &Path,
        max_resident_samples: usize,
        mp3_spill: SpillMode,
    ) -> Result<DecodedAudio> {
        if path
            .extension()
            .and_then(|extension| extension.to_str())
            .is_some_and(|extension| extension.eq_ignore_ascii_case("mp3"))
        {
            return Self::decode_mp3_libmad(path, max_resident_samples, mp3_spill);
        }
        Self::decode_with_symphonia(path, max_resident_samples)
    }

    pub fn waveform_from_source(&self) -> Result<WaveformMipMap> {
        let path = self
            .source_path
            .as_deref()
            .ok_or_else(|| anyhow!("audio has no source file to rebuild the waveform from"))?;
        Ok(Self::decode_with_waveform_spill(path, MAX_RESIDENT_SAMPLES, SpillMode::Stream)?.waveform)
    }

    pub fn filtered_waveform_from_source(
        &self,
        settings: &WaveFilterSettings,
    ) -> Result<WaveformMipMap> {
        if !self.samples.is_empty() {
            return Ok(WaveformMipMap::build_filtered(self, settings).mip);
        }
        self.waveform_from_source()
    }

    pub fn decode_frames(&self, start: i64, frames: usize) -> Result<Vec<f32>> {
        if frames == 0 || self.channels == 0 {
            return Ok(Vec::new());
        }
        if !self.samples.is_empty() {
            let start = start.max(0) as usize;
            let available = self.frame_count().max(0) as usize;
            if start >= available {
                return Ok(Vec::new());
            }
            let end = (start + frames).min(available);
            let channels = self.channels;
            return Ok(self.samples[start * channels..end * channels].to_vec());
        }
        if let Some(spill) = &self.pcm_spill {
            return spill.read_frames(start, frames);
        }
        let path = self
            .source_path
            .as_deref()
            .ok_or_else(|| anyhow!("streamed audio is missing its source path"))?;
        decode_source_frames(path, start.max(0), frames)
    }

    fn decode_mp3_libmad(
        path: &Path,
        max_resident_samples: usize,
        spill: SpillMode,
    ) -> Result<DecodedAudio> {
        let mut encoded = std::fs::read(path)
            .with_context(|| format!("failed to open audio {}", path.display()))?;
        let skip_xing_frame = first_mpeg_frame_has_xing(&encoded);
        // ID3v2 (often a large APIC image) is not audio, but libmad will still
        // accept sync-like bytes inside it. The first decoded frame then locks
        // the sample rate and channel count, and the real song frames are
        // dropped. Skip the tag. Xing detection above already starts after it.
        if let Some(start) = id3v2_size(&encoded) {
            let start = start.min(encoded.len());
            encoded.drain(..start);
        }
        let decoder = simplemad::Decoder::decode(Cursor::new(encoded))
            .map_err(|error| anyhow!("libmad could not initialize: {error:?}"))?;
        let mut sample_rate = 0;
        let mut channels = 0;
        let mut sink = DecodeSink::new(max_resident_samples, 64);
        sink.spill_mode = spill;
        let mut decoded_frames = 0_usize;
        let mut frame_buf = Vec::new();

        for result in decoder {
            let frame = match result {
                Ok(frame) => frame,
                // Metadata and damaged MPEG data are reported inline by libmad. Keep
                // scanning, matching ArrowVortex's recoverable-error behavior.
                Err(_) => continue,
            };
            if skip_xing_frame && decoded_frames == 0 {
                decoded_frames += 1;
                continue;
            }
            decoded_frames += 1;
            if sample_rate == 0 {
                sample_rate = frame.sample_rate;
                channels = frame.samples.len();
                sink.set_channels(channels);
            }
            if frame.sample_rate != sample_rate || frame.samples.len() != channels || channels == 0
            {
                continue;
            }
            let frame_samples = frame.samples[0].len();
            frame_buf.clear();
            frame_buf.reserve(frame_samples * channels);
            for index in 0..frame_samples {
                for channel in &frame.samples {
                    // ArrowVortex quantizes libmad's fixed-point output to signed
                    // 16-bit PCM before editing and playback. Do the same so sample
                    // values and timing agree with StepMania-family tools.
                    frame_buf.push(channel[index].to_i16() as f32 / 32768.0);
                }
            }
            sink.push_interleaved(&frame_buf);
        }
        if sample_rate == 0 || channels == 0 || sink.frames == 0 {
            anyhow::bail!("libmad found no MPEG audio frames in {}", path.display());
        }
        sink.finish_checked(path, sample_rate, channels)
    }

    fn decode_with_symphonia(path: &Path, max_resident_samples: usize) -> Result<DecodedAudio> {
        let file_len = std::fs::metadata(path).map(|meta| meta.len()).unwrap_or(0);
        let base_frames = if file_len > 20 * 1024 * 1024 { 256 } else { 64 };
        let mut format = open_symphonia_format(path)?;
        let track = format
            .default_track()
            .ok_or_else(|| anyhow!("audio has no supported track"))?;
        let track_id = track.id;
        let sample_rate = track
            .codec_params
            .sample_rate
            .ok_or_else(|| anyhow!("audio track has no sample rate"))?;
        let channels = track
            .codec_params
            .channels
            .ok_or_else(|| anyhow!("audio track has no channel layout"))?
            .count();
        let mut decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())?;
        let mut sink = DecodeSink::new(max_resident_samples, base_frames);
        sink.set_channels(channels);

        loop {
            let packet = match format.next_packet() {
                Ok(packet) => packet,
                Err(symphonia::core::errors::Error::IoError(error))
                    if error.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    break;
                }
                Err(error) => return Err(error.into()),
            };
            if packet.track_id() != track_id {
                continue;
            }
            let decoded = match decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
                Err(error) => return Err(error.into()),
            };
            let spec = *decoded.spec();
            let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            buffer.copy_interleaved_ref(decoded);
            sink.push_interleaved(buffer.samples());
        }

        if sink.frames == 0 {
            anyhow::bail!("audio track produced no samples in {}", path.display());
        }
        Ok(sink.finish(path, sample_rate, channels))
    }

    pub fn export_to(&self, path: &Path) -> Result<()> {
        if self.channels == 0 || self.sample_rate == 0 || self.frame_count() <= 0 {
            anyhow::bail!("there is no audio to export");
        }
        if self.samples.is_empty() {
            let source = self
                .source_path
                .as_deref()
                .ok_or_else(|| anyhow!("streamed audio is missing its source file"))?;
            let same_ext = source
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(|ext| {
                    path.extension()
                        .and_then(|other| other.to_str())
                        .is_some_and(|other| other.eq_ignore_ascii_case(ext))
                });
            if same_ext {
                std::fs::copy(source, path)
                    .with_context(|| format!("failed to copy {}", source.display()))?;
                return Ok(());
            }
            anyhow::bail!("export this long audio in its original format, or as a shorter clip");
        }
        let extension = path
            .extension()
            .and_then(|value| value.to_str())
            .map(str::to_ascii_lowercase);
        match extension.as_deref() {
            Some("wav") => self.write_wav(path),
            Some("ogg") => self.write_ogg(path),
            Some("mp3") => self.write_mp3(path),
            _ => anyhow::bail!(
                "unsupported export format (use .wav, .ogg, or .mp3): {}",
                path.display()
            ),
        }
    }

    fn write_wav(&self, path: &Path) -> Result<()> {
        use hound::{SampleFormat, WavSpec, WavWriter};
        let spec = WavSpec {
            channels: self.channels as u16,
            sample_rate: self.sample_rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::create(path, spec)
            .with_context(|| format!("failed to create {}", path.display()))?;
        for sample in &self.samples {
            writer.write_sample(Self::f32_to_i16(*sample))?;
        }
        writer
            .finalize()
            .with_context(|| format!("failed to finalize {}", path.display()))?;
        Ok(())
    }

    fn write_ogg(&self, path: &Path) -> Result<()> {
        use ogg::writing::PacketWriteEndInfo;
        use ogg::PacketWriter;
        use rusty_vorbis::{Error as VorbisError, VorbisEncoder};

        // Default Vorbis quality is about 128 kbps. The audio editor rewrites the
        // whole file, so use the top of the encoder's quality scale.
        let mut encoder = VorbisEncoder::new(rusty_vorbis::VorbisEncoderConfig {
            bitrate_bps: rusty_vorbis::BITRATE_NOMINAL,
            quality: rusty_vorbis::quality01_from_vorbis_q(10.0),
        });
        encoder.push_pcm_f32(&self.samples, self.channels as u16, self.sample_rate)?;
        encoder.finish();

        let mut packets = Vec::new();
        loop {
            match encoder.next_packet() {
                Ok(packet) => packets.push(packet),
                Err(VorbisError::Eof) => break,
                Err(VorbisError::Again) => continue,
                Err(error) => return Err(anyhow!("Vorbis encode failed: {error}")),
            }
        }

        let file =
            File::create(path).with_context(|| format!("failed to create {}", path.display()))?;
        let mut writer = PacketWriter::new(file);
        let serial = 0x4D_52_53_54u32; // "MRST"
        for (index, packet) in packets.iter().enumerate() {
            let end = if index == packets.len() - 1 {
                PacketWriteEndInfo::EndStream
            } else if index < 3 {
                PacketWriteEndInfo::EndPage
            } else {
                PacketWriteEndInfo::NormalPacket
            };
            let granule = packet.pts.max(0) as u64;
            writer.write_packet(packet.data.clone(), serial, end, granule)?;
        }
        Ok(())
    }

    fn write_mp3(&self, path: &Path) -> Result<()> {
        use mp3lame_encoder::{
            max_required_buffer_size, Bitrate, Builder, FlushNoGap, InterleavedPcm, MonoPcm,
            Quality,
        };

        if self.channels > 2 {
            anyhow::bail!("MP3 export supports mono or stereo audio only");
        }
        let channels = self.channels.clamp(1, 2) as u8;
        let mut builder = Builder::new()
            .ok_or_else(|| anyhow!("failed to create MP3 encoder (libmp3lame unavailable)"))?;
        // LAME's default rate is about 128 kbps. The audio editor rewrites the
        // whole file, so keep constant 320 kbps, the highest MPEG-1 rate.
        builder = builder
            .with_num_channels(channels)
            .map_err(|error| anyhow!("{error}"))?
            .with_sample_rate(self.sample_rate)
            .map_err(|error| anyhow!("{error}"))?
            .with_brate(Bitrate::Kbps320)
            .map_err(|error| anyhow!("{error}"))?
            .with_quality(Quality::Best)
            .map_err(|error| anyhow!("{error}"))?;
        let mut encoder = builder.build().map_err(|error| {
            anyhow!("MP3 encoder init failed ({error}); is libmp3lame installed?")
        })?;

        let pcm_i16: Vec<i16> = self
            .samples
            .iter()
            .map(|sample| Self::f32_to_i16(*sample))
            .collect();
        let frame_count = self.frame_count() as usize;
        let mut output = Vec::new();
        const CHUNK_FRAMES: usize = 1152;

        for chunk_start in (0..frame_count).step_by(CHUNK_FRAMES) {
            let chunk_end = (chunk_start + CHUNK_FRAMES).min(frame_count);
            let chunk_frames = chunk_end - chunk_start;
            if chunk_frames == 0 {
                continue;
            }
            let start = chunk_start * self.channels;
            let end = chunk_end * self.channels;
            let chunk = &pcm_i16[start..end];
            output.reserve(max_required_buffer_size(chunk.len()));
            if channels == 1 {
                encoder
                    .encode_to_vec(MonoPcm(chunk), &mut output)
                    .map_err(|error| anyhow!("{error}"))?;
            } else {
                encoder
                    .encode_to_vec(InterleavedPcm(chunk), &mut output)
                    .map_err(|error| anyhow!("{error}"))?;
            }
        }

        output.reserve(max_required_buffer_size(0));
        encoder
            .flush_to_vec::<FlushNoGap>(&mut output)
            .map_err(|error| anyhow!("{error}"))?;

        std::fs::write(path, output)
            .with_context(|| format!("failed to write {}", path.display()))?;
        Ok(())
    }

    fn f32_to_i16(sample: f32) -> i16 {
        (sample.clamp(-1.0, 1.0) * 32767.0).round() as i16
    }
}

struct DecodeSink {
    samples: Vec<f32>,
    spilled: bool,
    max_resident: usize,
    peaks: PeakAccumulator,
    frames: i64,
    channels: usize,
    base_frames_per_peak: usize,
    spill_mode: SpillMode,
    spill: Option<(PcmSpill, std::io::BufWriter<File>)>,
    spill_error: Option<anyhow::Error>,
}

impl DecodeSink {
    fn new(max_resident: usize, base_frames_per_peak: usize) -> Self {
        let base_frames_per_peak = base_frames_per_peak.max(1);
        Self {
            samples: Vec::new(),
            spilled: false,
            max_resident,
            peaks: PeakAccumulator::new(1, base_frames_per_peak),
            frames: 0,
            channels: 1,
            base_frames_per_peak,
            spill_mode: SpillMode::Stream,
            spill: None,
            spill_error: None,
        }
    }

    fn write_spill(&mut self, data: &[f32]) {
        if self.spill_error.is_some() {
            return;
        }
        if let Some((_, writer)) = self.spill.as_mut() {
            if let Err(error) = PcmSpill::write(writer, data) {
                self.spill_error = Some(error.into());
            }
        }
    }

    fn start_spill(&mut self) {
        if self.spill_mode != SpillMode::Pcm16File {
            return;
        }
        match PcmSpill::create(self.channels) {
            Ok(created) => {
                self.spill = Some(created);
                let resident = std::mem::take(&mut self.samples);
                self.write_spill(&resident);
            }
            Err(error) => self.spill_error = Some(error),
        }
    }

    /// `finish`, failing when a PCM spill file could not be written.
    fn finish_checked(
        mut self,
        path: &Path,
        sample_rate: u32,
        channels: usize,
    ) -> Result<DecodedAudio> {
        if let Some(error) = self.spill_error.take() {
            return Err(error.context("could not cache the decoded audio on disk"));
        }
        if let Some((_, writer)) = self.spill.as_mut() {
            use std::io::Write;
            writer
                .flush()
                .context("could not cache the decoded audio on disk")?;
        }
        Ok(self.finish(path, sample_rate, channels))
    }

    fn set_channels(&mut self, channels: usize) {
        self.channels = channels.max(1);
        self.peaks = PeakAccumulator::new(self.channels, self.base_frames_per_peak);
    }

    fn push_interleaved(&mut self, data: &[f32]) {
        if data.is_empty() {
            return;
        }
        self.peaks.push_interleaved(data);
        self.frames += (data.len() / self.channels.max(1)) as i64;
        if self.spilled {
            self.write_spill(data);
            return;
        }
        if self.samples.len().saturating_add(data.len()) > self.max_resident {
            self.start_spill();
            self.write_spill(data);
            self.samples.clear();
            self.samples.shrink_to_fit();
            self.spilled = true;
            return;
        }
        self.samples.extend_from_slice(data);
    }

    fn finish(self, path: &Path, sample_rate: u32, channels: usize) -> DecodedAudio {
        let channels = channels.max(self.channels);
        let frames = self.frames;
        let waveform = self.peaks.finish();
        let pcm_spill = self.spill.map(|(mut spill, writer)| {
            drop(writer);
            spill.frames = frames;
            Arc::new(spill)
        });
        DecodedAudio {
            audio: AudioData {
                sample_rate,
                channels,
                samples: if self.spilled {
                    Vec::new()
                } else {
                    self.samples
                },
                source_path: Some(path.to_owned()),
                frame_len: frames,
                pcm_spill,
            },
            waveform,
        }
    }
}

fn open_symphonia_format(path: &Path) -> Result<Box<dyn symphonia::core::formats::FormatReader>> {
    let file =
        File::open(path).with_context(|| format!("failed to open audio {}", path.display()))?;
    let stream = MediaSourceStream::new(Box::new(file), Default::default());
    let mut hint = Hint::new();
    if let Some(extension) = path.extension().and_then(|value| value.to_str()) {
        hint.with_extension(extension);
    }
    let probed = symphonia::default::get_probe().format(
        &hint,
        stream,
        &FormatOptions::default(),
        &MetadataOptions::default(),
    )?;
    Ok(probed.format)
}

fn timestamp_to_frames(ts: u64, time_base: Option<TimeBase>, sample_rate: u32) -> i64 {
    if let Some(time_base) = time_base {
        let time = time_base.calc_time(ts);
        ((time.seconds as f64 + time.frac) * f64::from(sample_rate)).round() as i64
    } else {
        ts as i64
    }
}

struct StreamDecoder {
    path: PathBuf,
    format: Box<dyn FormatReader>,
    decoder: Box<dyn Decoder>,
    track_id: u32,
    sample_rate: u32,
    channels: usize,
    time_base: Option<TimeBase>,
    /// Absolute frame index of `leftover[0]`, or of the next packet if empty.
    next_frame: i64,
    leftover: Vec<f32>,
}

impl StreamDecoder {
    fn skip_threshold(sample_rate: u32) -> i64 {
        i64::from(sample_rate.max(1))
    }

    fn open(path: &Path) -> Result<Self> {
        let format = open_symphonia_format(path)?;
        let track = format
            .default_track()
            .ok_or_else(|| anyhow!("audio has no supported track"))?;
        let track_id = track.id;
        let sample_rate = track
            .codec_params
            .sample_rate
            .ok_or_else(|| anyhow!("audio track has no sample rate"))?;
        let channels = track
            .codec_params
            .channels
            .ok_or_else(|| anyhow!("audio track has no channel layout"))?
            .count()
            .max(1);
        let time_base = track.codec_params.time_base;
        let decoder = symphonia::default::get_codecs()
            .make(&track.codec_params, &DecoderOptions::default())?;
        Ok(Self {
            path: path.to_owned(),
            format,
            decoder,
            track_id,
            sample_rate,
            channels,
            time_base,
            next_frame: 0,
            leftover: Vec::new(),
        })
    }

    fn seek_to(&mut self, frame: i64) -> Result<i64> {
        let frame = frame.max(0);
        if frame == self.next_frame {
            return Ok(self.next_frame);
        }
        if frame < self.next_frame {
            let path = self.path.clone();
            *self = Self::open(&path)?;
            if frame == 0 {
                return Ok(0);
            }
        }
        if frame > self.next_frame
            && frame - self.next_frame <= Self::skip_threshold(self.sample_rate)
        {
            self.skip_frames(frame - self.next_frame)?;
            return Ok(self.next_frame);
        }
        if self.sample_rate == 0 {
            return Ok(self.next_frame);
        }
        let seconds = frame as f64 / f64::from(self.sample_rate);
        let seeked = self.format.seek(
            SeekMode::Accurate,
            SeekTo::Time {
                time: Time::new(seconds.floor() as u64, seconds.fract()),
                track_id: Some(self.track_id),
            },
        )?;
        self.decoder.reset();
        self.leftover.clear();
        self.next_frame = timestamp_to_frames(seeked.actual_ts, self.time_base, self.sample_rate);
        if self.next_frame < frame {
            self.skip_frames(frame - self.next_frame)?;
        }
        Ok(self.next_frame)
    }

    fn skip_frames(&mut self, frames: i64) -> Result<()> {
        if frames <= 0 {
            return Ok(());
        }
        let mut dump = Vec::new();
        self.read_frames(&mut dump, frames as usize)?;
        Ok(())
    }

    fn read_frames(&mut self, dest: &mut Vec<f32>, frames: usize) -> Result<usize> {
        if frames == 0 || self.channels == 0 {
            return Ok(0);
        }
        let want_samples = frames.saturating_mul(self.channels);
        let start_len = dest.len();
        let mut taken_from_leftover = 0;
        if !self.leftover.is_empty() {
            let take = want_samples.min(self.leftover.len());
            dest.extend_from_slice(&self.leftover[..take]);
            self.leftover.drain(..take);
            taken_from_leftover = take;
            self.next_frame += (take / self.channels) as i64;
        }
        while dest.len() - start_len < want_samples {
            match self.decode_next_packet()? {
                Some(packet_samples) => dest.extend_from_slice(&packet_samples),
                None => break,
            }
        }
        let got = dest.len() - start_len;
        if got > want_samples {
            self.leftover
                .extend_from_slice(&dest[start_len + want_samples..]);
            dest.truncate(start_len + want_samples);
        }
        let decoded_kept = dest.len() - start_len - taken_from_leftover;
        self.next_frame += (decoded_kept / self.channels) as i64;
        Ok((dest.len() - start_len) / self.channels)
    }

    fn decode_next_packet(&mut self) -> Result<Option<Vec<f32>>> {
        loop {
            let packet = match self.format.next_packet() {
                Ok(packet) => packet,
                Err(symphonia::core::errors::Error::IoError(error))
                    if error.kind() == std::io::ErrorKind::UnexpectedEof =>
                {
                    return Ok(None);
                }
                Err(error) => return Err(error.into()),
            };
            if packet.track_id() != self.track_id {
                continue;
            }
            let decoded = match self.decoder.decode(&packet) {
                Ok(decoded) => decoded,
                Err(symphonia::core::errors::Error::DecodeError(_)) => continue,
                Err(error) => return Err(error.into()),
            };
            let spec = *decoded.spec();
            let mut buffer = SampleBuffer::<f32>::new(decoded.capacity() as u64, spec);
            buffer.copy_interleaved_ref(decoded);
            return Ok(Some(buffer.samples().to_vec()));
        }
    }
}

fn decode_source_frames(path: &Path, start: i64, frames: usize) -> Result<Vec<f32>> {
    let mut decoder = StreamDecoder::open(path)?;
    let start = start.max(0);
    let actual = if start > 0 {
        decoder.seek_to(start)?
    } else {
        0
    };
    let mut samples = Vec::new();
    if actual > start {
        samples.resize(
            ((actual - start) as usize).saturating_mul(decoder.channels),
            0.0,
        );
    }
    let already = if decoder.channels == 0 {
        0
    } else {
        samples.len() / decoder.channels
    };
    decoder.read_frames(&mut samples, frames.saturating_sub(already))?;
    samples.truncate(frames.saturating_mul(decoder.channels));
    Ok(samples)
}

fn fill_stream_window(
    decoder: &mut StreamDecoder,
    start: i64,
    frames: usize,
) -> Result<StreamWindow> {
    let start = start.max(0);
    let actual = decoder.seek_to(start)?;
    let mut samples = Vec::new();
    let start_frame = if actual > start {
        samples.resize(
            ((actual - start) as usize).saturating_mul(decoder.channels),
            0.0,
        );
        start
    } else {
        decoder.next_frame.min(start)
    };
    let already = if decoder.channels == 0 {
        0
    } else {
        samples.len() / decoder.channels
    };
    decoder.read_frames(&mut samples, frames.saturating_sub(already))?;
    Ok(StreamWindow {
        start_frame,
        channels: decoder.channels,
        samples,
    })
}

fn first_mpeg_frame_has_xing(encoded: &[u8]) -> bool {
    let mut offset = id3v2_size(encoded).unwrap_or(0);
    while offset + 4 <= encoded.len() {
        let header = &encoded[offset..offset + 4];
        let valid = header[0] == 0xff
            && header[1] & 0xe0 == 0xe0
            && (header[1] >> 3) & 0x03 != 0x01
            && (header[1] >> 1) & 0x03 != 0
            && (header[2] >> 4) & 0x0f != 0
            && (header[2] >> 4) & 0x0f != 0x0f
            && (header[2] >> 2) & 0x03 != 0x03;
        if valid {
            let mpeg1 = (header[1] >> 3) & 0x03 == 0x03;
            let mono = header[3] >> 6 == 0x03;
            let crc_bytes = if header[1] & 0x01 == 0 { 2 } else { 0 };
            let side_info_bytes = match (mpeg1, mono) {
                (true, true) => 17,
                (true, false) => 32,
                (false, true) => 9,
                (false, false) => 17,
            };
            let xing = offset + 4 + crc_bytes + side_info_bytes;
            return encoded.get(xing..xing + 4) == Some(b"Xing");
        }
        offset += 1;
    }
    false
}

fn id3v2_size(encoded: &[u8]) -> Option<usize> {
    if encoded.len() < 10 || &encoded[..3] != b"ID3" {
        return None;
    }
    let size = encoded[6..10].iter().try_fold(0_usize, |size, byte| {
        (*byte < 0x80).then_some((size << 7) | *byte as usize)
    })?;
    Some(10 + size + usize::from(encoded[5] & 0x10 != 0) * 10)
}

const MAX_SFX_VOICES: usize = 12;
pub const BEAT_ASSIST_VOLUME: f32 = 0.40;
pub const NOTE_ASSIST_VOLUME: f32 = 1.0;

struct SfxVoice {
    audio: Arc<AudioData>,
    position: f64,
    step: f64,
    volume: f32,
}

struct StreamWindow {
    start_frame: i64,
    channels: usize,
    samples: Vec<f32>,
}

impl StreamWindow {
    fn empty() -> Self {
        Self {
            start_frame: 0,
            channels: 0,
            samples: Vec::new(),
        }
    }

    fn end_frame(&self) -> i64 {
        if self.channels == 0 {
            self.start_frame
        } else {
            self.start_frame + (self.samples.len() / self.channels) as i64
        }
    }

    fn sample(&self, frame: i64, channel: usize) -> Option<f32> {
        if self.channels == 0 || frame < self.start_frame {
            return None;
        }
        let offset = (frame - self.start_frame) as usize;
        self.samples
            .get(offset * self.channels + channel.min(self.channels - 1))
            .copied()
    }

    fn covers(&self, start: i64, end: i64) -> bool {
        if self.samples.is_empty() || self.channels == 0 {
            return false;
        }
        start >= self.start_frame && end <= self.end_frame()
    }

    fn trim_before(&mut self, frame: i64) {
        if self.channels == 0 || frame <= self.start_frame {
            return;
        }
        let available = self.samples.len() / self.channels;
        let drop = ((frame - self.start_frame) as usize).min(available);
        if drop == 0 {
            return;
        }
        self.samples.drain(..drop * self.channels);
        self.start_frame += drop as i64;
    }

    fn append_samples(&mut self, samples: Vec<f32>) {
        self.samples.extend(samples);
    }
}

struct PlaybackState {
    audio: parking_lot::RwLock<Arc<AudioData>>,
    position: AtomicI64,
    fractional_position_bits: AtomicU64,
    playing: AtomicBool,
    volume_bits: AtomicU32,
    speed_bits: AtomicU32,
    sfx: parking_lot::Mutex<Vec<SfxVoice>>,
    stream: parking_lot::Mutex<StreamWindow>,
    stop: AtomicBool,
}

#[derive(Clone, Debug, Default)]
pub struct AssistSounds {
    pub beat: Option<Arc<AudioData>>,
    pub note: Option<Arc<AudioData>>,
    /// True when `beat` came from the user's file rather than the bundled tick.
    pub beat_using_custom: bool,
    /// True when `note` came from the user's file rather than the bundled tick.
    pub note_using_custom: bool,
}

impl AssistSounds {
    pub fn load() -> Self {
        Self::load_with_overrides(None, None)
    }

    /// `beat` and `note` replace the bundled ticks when those files decode.
    /// A missing or unreadable path keeps the bundled sound.
    pub fn load_with_overrides(beat: Option<&Path>, note: Option<&Path>) -> Self {
        let (beat_audio, beat_using_custom) = load_assist_override(beat, "beattick.wav");
        let (note_audio, note_using_custom) = load_assist_override(note, "notetick.wav");
        Self {
            beat: beat_audio,
            note: note_audio,
            beat_using_custom,
            note_using_custom,
        }
    }

    pub fn is_loaded(&self) -> bool {
        self.beat.is_some() && self.note.is_some()
    }
}

pub struct AudioPlayer {
    state: Arc<PlaybackState>,
    _stream: cpal::Stream,
    output_rate: u32,
}

impl AudioPlayer {
    pub fn new() -> Result<Self> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or_else(|| anyhow!("no default audio output device"))?;
        let supported = device.default_output_config()?;
        let output_rate = supported.sample_rate().0;
        let config: cpal::StreamConfig = supported.clone().into();
        let state = Arc::new(PlaybackState {
            audio: parking_lot::RwLock::new(Arc::new(AudioData::default())),
            position: AtomicI64::new(0),
            fractional_position_bits: AtomicU64::new(0.0_f64.to_bits()),
            playing: AtomicBool::new(false),
            volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            speed_bits: AtomicU32::new(1.0_f32.to_bits()),
            sfx: parking_lot::Mutex::new(Vec::new()),
            stream: parking_lot::Mutex::new(StreamWindow::empty()),
            stop: AtomicBool::new(false),
        });
        let prefetch_state = state.clone();
        std::thread::Builder::new()
            .name("ddream-audio-prefetch".into())
            .spawn(move || prefetch_loop(prefetch_state))
            .ok();

        let stream = match supported.sample_format() {
            cpal::SampleFormat::F32 => build_stream::<f32>(&device, &config, state.clone())?,
            cpal::SampleFormat::I16 => build_stream::<i16>(&device, &config, state.clone())?,
            cpal::SampleFormat::U16 => build_stream::<u16>(&device, &config, state.clone())?,
            format => return Err(anyhow!("unsupported output sample format {format:?}")),
        };
        stream.play()?;
        Ok(Self {
            state,
            _stream: stream,
            output_rate,
        })
    }

    pub fn set_audio(&self, audio: Arc<AudioData>) {
        *self.state.audio.write() = audio;
        *self.state.stream.lock() = StreamWindow::empty();
        self.seek(0);
    }

    pub fn play_pause(&self) {
        let current = self.state.playing.load(Ordering::Relaxed);
        self.state.playing.store(!current, Ordering::Relaxed);
    }

    pub fn set_playing(&self, playing: bool) {
        self.state.playing.store(playing, Ordering::Relaxed);
    }

    pub fn is_playing(&self) -> bool {
        self.state.playing.load(Ordering::Relaxed)
    }

    pub fn seek(&self, sample: i64) {
        let end = self.state.audio.read().frame_count();
        self.state
            .position
            .store(sample.clamp(0, end), Ordering::Relaxed);
        self.state
            .fractional_position_bits
            .store((sample.clamp(0, end) as f64).to_bits(), Ordering::Relaxed);
    }

    pub fn position(&self) -> i64 {
        self.state.position.load(Ordering::Relaxed)
    }

    pub fn set_volume(&self, volume: f32) {
        self.state
            .volume_bits
            .store(volume.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.state.volume_bits.load(Ordering::Relaxed))
    }

    pub fn set_speed(&self, speed: f32) {
        self.state
            .speed_bits
            .store(speed.clamp(0.25, 2.0).to_bits(), Ordering::Relaxed);
    }

    pub fn speed(&self) -> f32 {
        f32::from_bits(self.state.speed_bits.load(Ordering::Relaxed))
    }

    pub fn output_rate(&self) -> u32 {
        self.output_rate
    }

    pub fn play_sfx(&self, sound: Arc<AudioData>, volume: f32) {
        if sound.sample_rate == 0 || sound.frame_count() <= 0 {
            return;
        }
        let step = f64::from(sound.sample_rate) / f64::from(self.output_rate.max(1));
        let voice = SfxVoice {
            audio: sound,
            position: 0.0,
            step,
            volume: volume.clamp(0.0, 1.0),
        };
        let mut voices = self.state.sfx.lock();
        if voices.len() >= MAX_SFX_VOICES {
            voices.remove(0);
        }
        voices.push(voice);
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::Relaxed);
    }
}

fn prefetch_loop(state: Arc<PlaybackState>) {
    let mut decoder: Option<StreamDecoder> = None;
    while !state.stop.load(Ordering::Relaxed) {
        let audio = state.audio.read().clone();
        if audio.is_resident() || audio.source_path.is_none() || audio.sample_rate == 0 {
            decoder = None;
            std::thread::sleep(Duration::from_millis(50));
            continue;
        }
        if let Some(spill) = &audio.pcm_spill {
            decoder = None;
            prefetch_from_spill(&state, &audio, spill);
            continue;
        }
        let path = audio.source_path.as_ref().expect("checked above");
        if decoder.as_ref().map(|open| open.path.as_path()) != Some(path.as_path()) {
            match StreamDecoder::open(path) {
                Ok(opened) => {
                    decoder = Some(opened);
                    *state.stream.lock() = StreamWindow::empty();
                }
                Err(_) => {
                    decoder = None;
                    std::thread::sleep(Duration::from_millis(40));
                    continue;
                }
            }
        }
        let Some(decoder) = decoder.as_mut() else {
            std::thread::sleep(Duration::from_millis(40));
            continue;
        };

        let pos = state.position.load(Ordering::Relaxed);
        let rate = i64::from(audio.sample_rate.max(1));
        let window_frames = rate * i64::from(PREFETCH_SECONDS);
        let refill_frames = rate * i64::from(PREFETCH_REFILL_SECONDS);
        let preroll = rate * i64::from(PREFETCH_PREROLL_MILLIS) / 1000;
        let want_start = (pos - preroll).max(0);
        let want_end = want_start + window_frames;

        let (window_start, window_end, window_channels) = {
            let window = state.stream.lock();
            (window.start_frame, window.end_frame(), window.channels)
        };
        let playhead_in_window = pos >= window_start && pos <= window_end;
        let lookahead = window_end - pos;
        if playhead_in_window && lookahead >= refill_frames {
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }

        let decoder_desynced = window_channels != 0 && (decoder.next_frame - window_end).abs() > 8;
        let jump = !playhead_in_window || window_channels == 0 || decoder_desynced;
        if jump {
            match fill_stream_window(decoder, want_start, window_frames as usize) {
                Ok(window) => {
                    let current = state.audio.read();
                    if current.source_path.as_deref() == Some(decoder.path.as_path())
                        && !current.is_resident()
                    {
                        drop(current);
                        *state.stream.lock() = window;
                    }
                }
                Err(_) => std::thread::sleep(Duration::from_millis(40)),
            }
            continue;
        }

        let extra_frames = (want_end - window_end).max(0) as usize;
        if extra_frames == 0 {
            let mut window = state.stream.lock();
            window.trim_before(want_start);
            std::thread::sleep(Duration::from_millis(20));
            continue;
        }
        let mut extra = Vec::new();
        match decoder.read_frames(&mut extra, extra_frames) {
            Ok(_) => {
                let current = state.audio.read();
                if current.source_path.as_deref() != Some(decoder.path.as_path())
                    || current.is_resident()
                {
                    continue;
                }
                drop(current);
                let mut window = state.stream.lock();
                if window.channels == audio.channels && window.end_frame() == window_end {
                    window.append_samples(extra);
                    window.trim_before(want_start);
                }
            }
            Err(_) => std::thread::sleep(Duration::from_millis(40)),
        }
    }
}

/// One prefetch step for audio cached in a PCM spill file. Reads are random
/// access, so a refill rereads the whole window around the playhead.
fn prefetch_from_spill(state: &PlaybackState, audio: &AudioData, spill: &Arc<PcmSpill>) {
    let pos = state.position.load(Ordering::Relaxed);
    let rate = i64::from(audio.sample_rate.max(1));
    let window_frames = rate * i64::from(PREFETCH_SECONDS);
    let refill_frames = rate * i64::from(PREFETCH_REFILL_SECONDS);
    let preroll = rate * i64::from(PREFETCH_PREROLL_MILLIS) / 1000;
    let want_start = (pos - preroll).max(0);
    let (window_start, window_end, window_channels) = {
        let window = state.stream.lock();
        (window.start_frame, window.end_frame(), window.channels)
    };
    let playhead_in_window = window_channels == spill.channels
        && pos >= window_start
        && pos <= window_end;
    if playhead_in_window && (window_end - pos >= refill_frames || window_end >= spill.frames) {
        std::thread::sleep(Duration::from_millis(20));
        return;
    }
    match spill.read_frames(want_start, window_frames as usize) {
        Ok(samples) => {
            let current = state.audio.read();
            if current
                .pcm_spill
                .as_ref()
                .is_some_and(|current| Arc::ptr_eq(current, spill))
            {
                drop(current);
                *state.stream.lock() = StreamWindow {
                    start_frame: want_start,
                    channels: spill.channels,
                    samples,
                };
            }
        }
        Err(_) => std::thread::sleep(Duration::from_millis(40)),
    }
}

fn build_stream<T>(
    device: &cpal::Device,
    config: &cpal::StreamConfig,
    state: Arc<PlaybackState>,
) -> Result<cpal::Stream>
where
    T: cpal::SizedSample + cpal::FromSample<f32>,
{
    let output_channels = config.channels as usize;
    let output_rate = config.sample_rate.0;
    Ok(device.build_output_stream(
        config,
        move |output: &mut [T], _| {
            let audio = state.audio.read();
            let volume = f32::from_bits(state.volume_bits.load(Ordering::Relaxed));
            let mut voices = state.sfx.lock();
            let streamed = if audio.is_resident() {
                None
            } else {
                state.stream.try_lock()
            };
            for frame in output.chunks_mut(output_channels) {
                let playing = state.playing.load(Ordering::Relaxed);
                let source_frame = state.position.load(Ordering::Relaxed);
                let in_range = source_frame >= 0 && source_frame < audio.frame_count();
                let sfx = mix_sfx_voices(&mut voices);
                for (channel, sample) in frame.iter_mut().enumerate() {
                    let value = if playing && in_range && audio.channels > 0 {
                        let source_channel = channel.min(audio.channels - 1);
                        let pcm = if audio.is_resident() {
                            audio
                                .samples
                                .get((source_frame as usize * audio.channels) + source_channel)
                                .copied()
                                .unwrap_or(0.0)
                        } else {
                            streamed
                                .as_ref()
                                .and_then(|window| window.sample(source_frame, source_channel))
                                .unwrap_or(0.0)
                        };
                        pcm * volume
                    } else {
                        0.0
                    };
                    *sample = T::from_sample((value + sfx).clamp(-1.0, 1.0));
                }
                if playing {
                    // Keep the editor cursor in source-sample units. This accumulator is exact
                    // when rates match and bounded to one sample otherwise.
                    let speed = f32::from_bits(state.speed_bits.load(Ordering::Relaxed));
                    let advance = audio.sample_rate as f64 / output_rate as f64 * speed as f64;
                    let exact =
                        f64::from_bits(state.fractional_position_bits.load(Ordering::Relaxed))
                            + advance;
                    let next = exact.floor() as i64;
                    state
                        .fractional_position_bits
                        .store(exact.to_bits(), Ordering::Relaxed);
                    if next >= audio.frame_count() {
                        state.playing.store(false, Ordering::Relaxed);
                    }
                    state.position.store(next, Ordering::Relaxed);
                }
            }
        },
        |error| eprintln!("audio output error: {error}"),
        None,
    )?)
}

fn mix_sfx_voices(voices: &mut Vec<SfxVoice>) -> f32 {
    let mut mix = 0.0;
    voices.retain_mut(|voice| {
        let frame = voice.position.floor() as i64;
        let frac = (voice.position - frame as f64) as f32;
        let first = voice.audio.mono_frame(frame);
        let second = voice.audio.mono_frame(frame + 1);
        mix += (first + (second - first) * frac) * voice.volume;
        voice.position += voice.step;
        voice.position < voice.audio.frame_count() as f64
    });
    mix
}

fn load_assist_wav(file_name: &str) -> Option<Arc<AudioData>> {
    let path = assist_sound_path(file_name)?;
    AudioData::decode(&path).ok().map(Arc::new)
}

fn load_assist_override(path: Option<&Path>, fallback: &str) -> (Option<Arc<AudioData>>, bool) {
    if let Some(path) = path {
        if let Ok(audio) = AudioData::decode(path) {
            if audio.frame_count() > 0 {
                return (Some(Arc::new(audio)), true);
            }
        }
    }
    (load_assist_wav(fallback), false)
}

fn assist_sound_path(file_name: &str) -> Option<PathBuf> {
    crate::bundled_assets::find_sound_file(file_name)
}

#[cfg(test)]
mod mp3_tests {
    use super::*;

    #[test]
    fn recognizes_arrowvortex_xing_frame_rule() {
        // MPEG-1 Layer III, 128 kbps, 44.1 kHz, stereo, no CRC.
        let mut encoded = vec![0xff, 0xfb, 0x90, 0x00];
        encoded.extend_from_slice(&[0; 32]);
        encoded.extend_from_slice(b"Xing");
        assert!(first_mpeg_frame_has_xing(&encoded));

        encoded[36..40].copy_from_slice(b"Info");
        assert!(!first_mpeg_frame_has_xing(&encoded));
    }

    #[test]
    fn skips_id3v2_before_searching_for_mpeg_audio() {
        let mut encoded = b"ID3\x04\x00\x00\x00\x00\x00\x04meta".to_vec();
        encoded.extend_from_slice(&[0xff, 0xfb, 0x90, 0x00]);
        encoded.extend_from_slice(&[0; 32]);
        encoded.extend_from_slice(b"Xing");
        assert_eq!(id3v2_size(&encoded), Some(14));
        assert!(first_mpeg_frame_has_xing(&encoded));
    }

    fn wrap_id3v2_apic(payload: &[u8]) -> Vec<u8> {
        let mut frame = Vec::with_capacity(10 + payload.len());
        frame.extend_from_slice(b"APIC");
        frame.extend_from_slice(&(payload.len() as u32).to_be_bytes());
        frame.extend_from_slice(&[0, 0]);
        frame.extend_from_slice(payload);
        let size = frame.len();
        let mut tag = vec![b'I', b'D', b'3', 3, 0, 0];
        tag.push(((size >> 21) & 0x7f) as u8);
        tag.push(((size >> 14) & 0x7f) as u8);
        tag.push(((size >> 7) & 0x7f) as u8);
        tag.push((size & 0x7f) as u8);
        tag.extend(frame);
        tag
    }

    fn decode_bytes(bytes: &[u8]) -> AudioData {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.mp3");
        std::fs::write(&path, bytes).unwrap();
        AudioData::decode(&path).unwrap()
    }

    #[test]
    fn benign_id3_does_not_change_mp3_samples() {
        let song = include_bytes!("../tests/fixtures/sine_44100.mp3");
        let mut tagged = wrap_id3v2_apic(b"cover art placeholder");
        tagged.extend_from_slice(song);
        let plain = decode_bytes(song);
        let with_tag = decode_bytes(&tagged);
        assert_eq!(with_tag.sample_rate, plain.sample_rate);
        assert_eq!(with_tag.channels, plain.channels);
        assert_eq!(with_tag.samples, plain.samples);
    }

    #[test]
    fn id3_embedded_mpeg_frame_does_not_replace_song_audio() {
        let song = include_bytes!("../tests/fixtures/sine_44100.mp3");
        let decoy = include_bytes!("../tests/fixtures/decoy_48000_frame.bin");
        let mut tagged = wrap_id3v2_apic(decoy);
        tagged.extend_from_slice(song);
        let plain = decode_bytes(song);
        let with_tag = decode_bytes(&tagged);
        assert_eq!(plain.sample_rate, 44_100);
        assert_eq!(with_tag.sample_rate, plain.sample_rate);
        assert_eq!(with_tag.channels, plain.channels);
        assert_eq!(with_tag.frame_count(), plain.frame_count());
        assert_eq!(with_tag.samples, plain.samples);
    }
}

#[cfg(test)]
mod export_tests {
    use super::*;
    #[test]
    fn exports_wav_and_reloads() {
        let audio = AudioData {
            sample_rate: 48_000,
            channels: 1,
            samples: vec![0.0, 0.5, -0.5, 1.0, -1.0],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.wav");
        audio.export_to(&path).unwrap();
        let decoded = AudioData::decode(&path).unwrap();
        assert_eq!(decoded.sample_rate, 48_000);
        assert_eq!(decoded.channels, 1);
        assert_eq!(decoded.frame_count(), audio.frame_count());
    }

    #[test]
    fn rejects_unknown_export_extension() {
        let audio = AudioData {
            sample_rate: 48_000,
            channels: 1,
            samples: vec![0.0],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("tone.flac");
        assert!(audio.export_to(&path).is_err());
    }

    #[test]
    fn exports_ogg_and_mp3() {
        let audio = AudioData {
            sample_rate: 48_000,
            channels: 2,
            samples: vec![
                0.0, 0.0, 0.25, -0.25, -0.25, 0.25, 0.5, -0.5, -0.5, 0.5, 0.0, 0.0,
            ],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let ogg = dir.path().join("tone.ogg");
        let mp3 = dir.path().join("tone.mp3");
        audio.export_to(&ogg).unwrap();
        audio.export_to(&mp3).unwrap();
        assert!(ogg.metadata().unwrap().len() > 0);
        assert!(mp3.metadata().unwrap().len() > 0);
    }
}

#[cfg(test)]
mod assist_tests {
    use super::*;

    #[test]
    fn loads_ddream_assist_tick_wavs() {
        let sounds = AssistSounds::load();
        let beat = sounds.beat.expect("beattick.wav");
        let note = sounds.note.expect("notetick.wav");
        assert!(beat.frame_count() > 0);
        assert!(note.frame_count() > 0);
        assert_eq!(beat.sample_rate, 44100);
        assert_eq!(note.sample_rate, 44100);
        assert!(!sounds.beat_using_custom);
        assert!(!sounds.note_using_custom);
    }

    #[test]
    fn custom_wav_replaces_one_tick_and_a_bad_path_keeps_the_default() {
        let defaults = AssistSounds::load();
        let default_note_frames = defaults.note.as_ref().unwrap().frame_count();
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("custom.wav");
        AudioData {
            sample_rate: 8_000,
            channels: 1,
            samples: vec![0.25; 80],
            ..Default::default()
        }
        .export_to(&path)
        .unwrap();
        let sounds =
            AssistSounds::load_with_overrides(Some(&path), Some(Path::new("missing-tick.wav")));
        assert!(sounds.beat_using_custom);
        assert_eq!(sounds.beat.unwrap().frame_count(), 80);
        assert!(!sounds.note_using_custom);
        assert_eq!(sounds.note.unwrap().frame_count(), default_note_frames);
    }
}

#[cfg(test)]
mod stream_tests {
    use super::*;

    #[test]
    fn long_decode_spills_samples_and_keeps_duration() {
        let audio = AudioData {
            sample_rate: 8_000,
            channels: 1,
            samples: (0..4_000)
                .map(|index| (index as f32 / 20.0).sin())
                .collect(),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.wav");
        audio.export_to(&path).unwrap();
        let decoded = AudioData::decode_with_waveform_limit(&path, 200).unwrap();
        assert!(
            decoded.audio.samples.is_empty(),
            "samples should spill when the resident cap is tiny"
        );
        assert_eq!(decoded.audio.frame_count(), 4_000);
        assert!(!decoded.waveform.levels.is_empty());
        let window = decoded.audio.decode_frames(80, 40).unwrap();
        assert_eq!(window.len(), 40);
    }

    #[test]
    fn spilled_mp3_plays_the_same_samples_as_resident_mp3() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/sine_44100.mp3")).unwrap();
        let resident = AudioData::decode_with_waveform_limit(&path, usize::MAX).unwrap();
        let spilled = AudioData::decode_with_waveform_limit(&path, 64).unwrap();
        assert!(resident.audio.is_resident());
        assert!(!spilled.audio.is_resident());
        assert_eq!(resident.audio.frame_count(), spilled.audio.frame_count());
        let frames = resident.audio.frame_count() as usize;
        let start = (frames / 3) as i64;
        let expected = resident.audio.decode_frames(start, 2_000).unwrap();
        assert!(expected.iter().any(|sample| *sample != 0.0));
        assert_eq!(spilled.audio.decode_frames(start, 2_000).unwrap(), expected);

        let spill = spilled.audio.pcm_spill.clone().expect("mp3 spills to a PCM file");
        let state = PlaybackState {
            audio: parking_lot::RwLock::new(Arc::new(spilled.audio.clone())),
            position: AtomicI64::new(start),
            fractional_position_bits: AtomicU64::new((start as f64).to_bits()),
            playing: AtomicBool::new(true),
            volume_bits: AtomicU32::new(1.0_f32.to_bits()),
            speed_bits: AtomicU32::new(1.0_f32.to_bits()),
            sfx: parking_lot::Mutex::new(Vec::new()),
            stream: parking_lot::Mutex::new(StreamWindow::empty()),
            stop: AtomicBool::new(false),
        };
        prefetch_from_spill(&state, &spilled.audio, &spill);
        let window = state.stream.lock();
        for (offset, expected) in expected.chunks(resident.audio.channels).enumerate() {
            for (channel, sample) in expected.iter().enumerate() {
                assert_eq!(window.sample(start + offset as i64, channel), Some(*sample));
            }
        }
        drop(window);

        let spill_path = spill.path.clone();
        assert!(spill_path.is_file());
        drop(state);
        drop(spill);
        drop(spilled);
        assert!(!spill_path.exists());
    }

    #[test]
    fn waveform_rebuild_of_a_long_mp3_does_not_spill() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long.mp3");
        std::fs::write(&path, include_bytes!("../tests/fixtures/sine_44100.mp3")).unwrap();
        let decoded = AudioData::decode_with_waveform_spill(&path, 64, SpillMode::Stream).unwrap();
        assert!(decoded.audio.pcm_spill.is_none());
    }

    #[test]
    fn spilled_decode_matches_resident_duration_and_window() {
        let source = AudioData {
            sample_rate: 8_000,
            channels: 1,
            samples: (0..2_000)
                .map(|index| (index as f32 / 16.0).sin())
                .collect(),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.wav");
        source.export_to(&path).unwrap();
        let resident = AudioData::decode_with_waveform_limit(&path, usize::MAX).unwrap();
        let spilled = AudioData::decode_with_waveform_limit(&path, 64).unwrap();
        assert!(resident.audio.is_resident());
        assert!(!spilled.audio.is_resident());
        assert_eq!(resident.audio.frame_count(), spilled.audio.frame_count());
        assert_eq!(resident.audio.sample_rate, 8_000);
        let from = 120_i64;
        let frames = 80_usize;
        let expected = resident.audio.decode_frames(from, frames).unwrap();
        let got = spilled.audio.decode_frames(from, frames).unwrap();
        assert_eq!(got.len(), expected.len());
        for (left, right) in expected.iter().zip(&got) {
            assert!((left - right).abs() < 0.02);
        }
    }

    #[test]
    fn decode_frames_handles_empty_and_past_end_windows() {
        let audio = AudioData {
            sample_rate: 8_000,
            channels: 1,
            samples: vec![0.1, 0.2, 0.3, 0.4],
            frame_len: 4,
            ..Default::default()
        };
        assert!(audio.decode_frames(0, 0).unwrap().is_empty());
        assert!(audio.decode_frames(4, 8).unwrap().is_empty());
        assert_eq!(audio.decode_frames(2, 8).unwrap(), vec![0.3, 0.4]);
        assert_eq!(audio.frame_count(), 4);
        assert!(audio.is_resident());
    }

    #[test]
    fn streamed_export_copies_the_original_file() {
        let source = AudioData {
            sample_rate: 8_000,
            channels: 1,
            samples: vec![0.0, 0.25, -0.25, 0.5],
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let original = dir.path().join("song.wav");
        let copy = dir.path().join("export.wav");
        source.export_to(&original).unwrap();
        let streamed = AudioData {
            sample_rate: 8_000,
            channels: 1,
            samples: Vec::new(),
            source_path: Some(original.clone()),
            frame_len: 4,
            pcm_spill: None,
        };
        streamed.export_to(&copy).unwrap();
        assert_eq!(
            std::fs::read(&original).unwrap(),
            std::fs::read(&copy).unwrap()
        );
    }

    #[test]
    fn stream_window_reports_coverage_and_samples() {
        let window = StreamWindow {
            start_frame: 10,
            channels: 2,
            samples: vec![0.1, -0.1, 0.2, -0.2, 0.3, -0.3],
        };
        assert!(window.covers(10, 13));
        assert!(!window.covers(9, 12));
        assert!(!window.covers(10, 14));
        assert_eq!(window.sample(11, 0), Some(0.2));
        assert_eq!(window.sample(11, 1), Some(-0.2));
        assert_eq!(window.sample(9, 0), None);
        assert_eq!(window.end_frame(), 13);
    }

    #[test]
    fn stream_window_trims_consumed_prefix() {
        let mut window = StreamWindow {
            start_frame: 10,
            channels: 1,
            samples: vec![0.1, 0.2, 0.3, 0.4, 0.5],
        };
        window.trim_before(12);
        assert_eq!(window.start_frame, 12);
        assert_eq!(window.samples, vec![0.3, 0.4, 0.5]);
        window.append_samples(vec![0.6, 0.7]);
        assert_eq!(window.end_frame(), 17);
        assert_eq!(window.sample(16, 0), Some(0.7));
    }

    fn sine_wav(
        frames: usize,
        sample_rate: u32,
    ) -> (tempfile::TempDir, std::path::PathBuf, AudioData) {
        let source = AudioData {
            sample_rate,
            channels: 1,
            samples: (0..frames)
                .map(|index| (index as f32 / 16.0).sin())
                .collect(),
            ..Default::default()
        };
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("clip.wav");
        source.export_to(&path).unwrap();
        (dir, path, source)
    }

    fn samples_close(left: &[f32], right: &[f32]) {
        assert_eq!(left.len(), right.len());
        for (index, (got, expected)) in left.iter().zip(right).enumerate() {
            assert!(
                (got - expected).abs() < 0.02,
                "sample {index}: {got} vs {expected}"
            );
        }
    }

    #[test]
    fn stream_decoder_reads_sequentially_without_reseeding() {
        let (_dir, path, source) = sine_wav(4_000, 8_000);
        let mut decoder = StreamDecoder::open(&path).unwrap();
        let mut first = Vec::new();
        let mut second = Vec::new();
        decoder.read_frames(&mut first, 250).unwrap();
        decoder.read_frames(&mut second, 250).unwrap();
        assert_eq!(decoder.next_frame, 500);
        first.extend(second);
        samples_close(&first, &source.samples[..500]);
    }

    #[test]
    fn stream_decoder_seek_does_not_skip_post_seek_frames() {
        let (_dir, path, source) = sine_wav(20_000, 8_000);
        let start = 12_000_i64;
        let frames = 80_usize;
        let mut decoder = StreamDecoder::open(&path).unwrap();
        let actual = decoder.seek_to(start).unwrap();
        assert!(
            actual <= start,
            "seek landed after the requested frame ({actual} > {start})"
        );
        let mut got = Vec::new();
        decoder.read_frames(&mut got, frames).unwrap();
        let expected = &source.samples[start as usize..start as usize + frames];
        samples_close(&got, expected);

        let decoded = decode_source_frames(&path, start, frames).unwrap();
        samples_close(&decoded, expected);
    }

    #[test]
    fn stream_decoder_rewind_then_reads_from_the_new_position() {
        let (_dir, path, source) = sine_wav(8_000, 8_000);
        let mut decoder = StreamDecoder::open(&path).unwrap();
        decoder.seek_to(4_000).unwrap();
        let mut ignored = Vec::new();
        decoder.read_frames(&mut ignored, 40).unwrap();
        decoder.seek_to(80).unwrap();
        let mut got = Vec::new();
        decoder.read_frames(&mut got, 40).unwrap();
        samples_close(&got, &source.samples[80..120]);

        decoder.seek_to(6_000).unwrap();
        decoder.seek_to(4_000).unwrap();
        got.clear();
        decoder.read_frames(&mut got, 40).unwrap();
        samples_close(&got, &source.samples[4_000..4_040]);
    }

    #[test]
    fn fill_stream_window_then_append_stays_contiguous() {
        let (_dir, path, source) = sine_wav(8_000, 8_000);
        let mut decoder = StreamDecoder::open(&path).unwrap();
        let mut window = fill_stream_window(&mut decoder, 100, 400).unwrap();
        assert!(window.covers(100, 500));
        let mut extra = Vec::new();
        decoder.read_frames(&mut extra, 200).unwrap();
        window.append_samples(extra);
        window.trim_before(200);
        assert_eq!(window.start_frame, 200);
        assert!(window.end_frame() >= 700);
        let got: Vec<f32> = (200..700)
            .map(|frame| window.sample(frame, 0).unwrap())
            .collect();
        samples_close(&got, &source.samples[200..700]);
    }
}

#[cfg(test)]
mod silence_tests {
    use super::*;

    #[test]
    fn silence_frames_round_to_the_sample_rate() {
        assert_eq!(silence_frame_count(44_100, 1.0), 44_100);
        assert_eq!(silence_frame_count(8_000, 0.001), 8);
        assert_eq!(silence_frame_count(44_100, 0.0), 0);
        assert_eq!(silence_frame_count(0, 1.0), 0);
    }

    #[test]
    fn insert_silence_at_the_start_shifts_existing_samples() {
        let samples = vec![0.5, -0.25, 0.125, -0.125];
        let edited = insert_silence_samples(&samples, 2, 2, false);
        assert_eq!(edited, vec![0.0, 0.0, 0.0, 0.0, 0.5, -0.25, 0.125, -0.125]);
    }

    #[test]
    fn insert_silence_at_the_end_keeps_the_start() {
        let samples = vec![0.5, -0.25];
        let edited = insert_silence_samples(&samples, 1, 3, true);
        assert_eq!(edited, vec![0.5, -0.25, 0.0, 0.0, 0.0]);
    }

    #[test]
    fn leading_silence_moves_a_note_forward_with_the_offset() {
        use crate::chart_info::row_time_seconds;
        use crate::model::{BpmSegment, StopSegment};
        let bpms = [BpmSegment { row: 0, bpm: 120.0 }];
        let stops: [StopSegment; 0] = [];
        let before = row_time_seconds(&bpms, &stops, 0.0, 48);
        let after = row_time_seconds(&bpms, &stops, -1.0, 48);
        assert!((after - before - 1.0).abs() < 1e-9);
    }

    #[test]
    fn wav_leading_silence_round_trips_and_unsaved_backup_restores() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.wav");
        let original = AudioData {
            sample_rate: 8_000,
            channels: 1,
            samples: vec![0.5, -0.5, 0.25, -0.25],
            source_path: Some(path.clone()),
            frame_len: 4,
            pcm_spill: None,
        };
        original.export_to(&path).unwrap();
        let (edited, frames) = original.with_inserted_silence(0.001, false).unwrap();
        assert_eq!(frames, 8);
        preserve_original_audio(&path).unwrap();
        replace_audio_file(&edited, &path).unwrap();
        let decoded = AudioData::decode(&path).unwrap();
        assert_eq!(decoded.frame_count(), 12);
        assert!(decoded.samples[..8]
            .iter()
            .all(|sample| sample.abs() < 1.0e-3));
        assert!(decoded.samples[8] > 0.4);

        restore_uncommitted_audio_backup(&path).unwrap();
        let restored = AudioData::decode(&path).unwrap();
        assert_eq!(restored.frame_count(), 4);
        assert!(!audio_edit_backup_path(&path).exists());
    }
}
