// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::io::Read;
use std::process::{Child, Command, Stdio};

#[cfg(windows)]
use std::os::windows::process::CommandExt;

/// Console-subsystem tools (ffmpeg) otherwise open a new window on every spawn.
#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn tool_command(program: &str) -> Command {
    let mut command = Command::new(program);
    #[cfg(windows)]
    command.creation_flags(CREATE_NO_WINDOW);
    command
}

/// Restart the sequential decoder when the playhead jumps backward or far ahead.
/// Small forward gaps are read from the open stream so playback stays smooth.
pub fn stream_should_restart(cursor: f64, target: f64) -> bool {
    target + 0.08 < cursor || target > cursor + 2.0
}
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use eframe::egui::{Color32, ColorImage, TextureHandle, TextureOptions, Vec2};
use image::RgbaImage;
use crate::bg_changes::{is_movie_extension, resolve_bg_file};

pub const STILL_MAX_EDGE: u32 = 4096;
/// Background video is stretched under the notefield, so 960px is enough and
/// keeps a 1080p60 file from filling the GPU at 2× playback.
pub const MOVIE_MAX_EDGE: u32 = 960;
const MOVIE_OUTPUT_FPS: f64 = 30.0;

/// Frame rate ffmpeg is asked to emit, and the rate used to timestamp those frames.
/// A 24 fps file stays at 24; asking for 30 while labeling frames at 24 plays it at 0.8×.
fn movie_output_fps(source_fps: f64) -> f64 {
    if !source_fps.is_finite() || source_fps < 1.0 {
        return 1.0;
    }
    source_fps.min(MOVIE_OUTPUT_FPS)
}

fn decode_filter(out_w: u32, out_h: u32, output_fps: f64) -> String {
    format!("scale={out_w}:{out_h}:flags=fast_bilinear,fps={output_fps:.6}")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MediaKind {
    Still,
    Movie,
    Unsupported,
}

pub fn media_kind(path: &Path) -> MediaKind {
    if path.is_dir() {
        return MediaKind::Unsupported;
    }
    let Some(ext) = path.extension().and_then(|ext| ext.to_str()) else {
        return MediaKind::Still;
    };
    if is_movie_extension(ext) {
        return MediaKind::Movie;
    }
    match ext.to_ascii_lowercase().as_str() {
        "lua" | "xml" | "ini" => MediaKind::Unsupported,
        _ => MediaKind::Still,
    }
}

pub fn probe_ffmpeg() -> bool {
    tool_command("ffmpeg")
        .arg("-version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

#[derive(Clone)]
struct MovieTarget {
    path: PathBuf,
    time: f64,
}

struct MovieFrame {
    path: PathBuf,
    time: f64,
    rgba: Result<RgbaImage, String>,
}

struct MovieSlot {
    shown_time: Option<f64>,
    failed: bool,
}

struct MovieWorker {
    target: Arc<Mutex<Option<MovieTarget>>>,
    /// Only the newest frame is kept. Faster playback must not queue every decode.
    latest: Arc<Mutex<Option<MovieFrame>>>,
}

struct LiveDecode {
    path: PathBuf,
    child: Child,
    stdout: std::process::ChildStdout,
    width: u32,
    height: u32,
    frame_bytes: usize,
    fps: f64,
    next_index: u64,
    origin: f64,
    latest_pts: Option<f64>,
}

impl Drop for LiveDecode {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl LiveDecode {
    fn open(path: &Path, origin: f64, info: (u32, u32, f64)) -> Result<Self, String> {
        let (width, height, fps) = info;
        let (out_w, out_h) = scale_dimensions(width, height, MOVIE_MAX_EDGE);
        let output_fps = movie_output_fps(fps);
        let filter = decode_filter(out_w, out_h, output_fps);
        let start = format!("{origin:.3}");
        let mut child = tool_command("ffmpeg")
            .args([
                "-hide_banner",
                "-loglevel",
                "error",
                "-ss",
                &start,
                "-i",
                &path.to_string_lossy(),
                "-an",
                "-vf",
                &filter,
                "-f",
                "rawvideo",
                "-pix_fmt",
                "rgba",
                "pipe:1",
            ])
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|error| error.to_string())?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| "ffmpeg produced no frames".to_owned())?;
        Ok(Self {
            path: path.to_path_buf(),
            child,
            stdout,
            width: out_w,
            height: out_h,
            frame_bytes: (out_w as usize) * (out_h as usize) * 4,
            fps: output_fps,
            next_index: 0,
            origin,
            latest_pts: None,
        })
    }

    fn next_pts(&self) -> f64 {
        self.origin + self.next_index as f64 / self.fps
    }

    fn read_frame(&mut self) -> Option<(f64, RgbaImage)> {
        let mut buffer = vec![0_u8; self.frame_bytes];
        self.stdout.read_exact(&mut buffer).ok()?;
        let pts = self.next_pts();
        self.next_index += 1;
        self.latest_pts = Some(pts);
        let image = RgbaImage::from_raw(self.width, self.height, buffer)?;
        Some((pts, image))
    }
}

impl MovieWorker {
    fn new() -> Option<Self> {
        if !probe_ffmpeg() {
            return None;
        }
        let target = Arc::new(Mutex::new(None));
        let latest = Arc::new(Mutex::new(None));
        let target_thread = Arc::clone(&target);
        let latest_thread = Arc::clone(&latest);
        thread::spawn(move || stream_movies(target_thread, latest_thread));
        Some(Self { target, latest })
    }

    fn set_target(&self, path: PathBuf, time: f64) {
        if let Ok(mut target) = self.target.lock() {
            *target = Some(MovieTarget { path, time });
        }
    }

    fn take_latest(&self) -> Option<MovieFrame> {
        self.latest.lock().ok().and_then(|mut latest| latest.take())
    }
}

fn publish_frame(latest: &Mutex<Option<MovieFrame>>, frame: MovieFrame) {
    if let Ok(mut slot) = latest.lock() {
        *slot = Some(frame);
    }
}

fn stream_movies(target: Arc<Mutex<Option<MovieTarget>>>, latest: Arc<Mutex<Option<MovieFrame>>>) {
    let mut info_cache: HashMap<PathBuf, Option<(u32, u32, f64)>> = HashMap::new();
    let mut decode: Option<LiveDecode> = None;
    let mut sent_pts: Option<f64> = None;
    loop {
        let wanted = target.lock().ok().and_then(|target| target.clone());
        let Some(wanted) = wanted else {
            thread::sleep(Duration::from_millis(8));
            continue;
        };
        let info = info_cache
            .entry(wanted.path.clone())
            .or_insert_with(|| ffprobe_video(&wanted.path));
        let Some(info) = *info else {
            publish_frame(
                &latest,
                MovieFrame {
                    path: wanted.path,
                    time: wanted.time,
                    rgba: Err("could not read video".to_owned()),
                },
            );
            thread::sleep(Duration::from_millis(200));
            continue;
        };
        let restart = match decode.as_ref() {
            Some(current) => {
                current.path != wanted.path
                    || stream_should_restart(current.latest_pts.unwrap_or(current.origin), wanted.time)
            }
            None => true,
        };
        if restart {
            match LiveDecode::open(&wanted.path, wanted.time.max(0.0), info) {
                Ok(opened) => {
                    sent_pts = None;
                    decode = Some(opened);
                }
                Err(error) => {
                    publish_frame(
                        &latest,
                        MovieFrame {
                            path: wanted.path,
                            time: wanted.time,
                            rgba: Err(error),
                        },
                    );
                    thread::sleep(Duration::from_millis(200));
                    continue;
                }
            }
        }
        let Some(current) = decode.as_mut() else {
            continue;
        };
        let mut reads = 0;
        let mut pending: Option<(f64, RgbaImage)> = None;
        while current.latest_pts.is_none() || current.next_pts() < wanted.time {
            if reads >= 2 {
                break;
            }
            match current.read_frame() {
                Some((pts, image)) => {
                    reads += 1;
                    pending = Some((pts, image));
                }
                None => break,
            }
        }
        if let Some((pts, image)) = pending {
            if sent_pts != Some(pts) {
                sent_pts = Some(pts);
                publish_frame(
                    &latest,
                    MovieFrame {
                        path: current.path.clone(),
                        time: pts,
                        rgba: Ok(image),
                    },
                );
            }
        }
        thread::sleep(Duration::from_millis(2));
    }
}

fn ffprobe_video(path: &Path) -> Option<(u32, u32, f64)> {
    let output = tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height,avg_frame_rate",
            "-of",
            "csv=p=0:s=x",
            &path.to_string_lossy(),
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    parse_ffprobe_video_line(&text)
}

/// `width x height x rate`, for example `1920x1080x60/1`.
pub fn parse_ffprobe_video_line(text: &str) -> Option<(u32, u32, f64)> {
    let text = text.trim();
    let (width, rest) = text.split_once('x')?;
    let (height, rate) = rest.split_once('x')?;
    let width: u32 = width.trim().parse().ok()?;
    let height: u32 = height.trim().parse().ok()?;
    let fps = parse_frame_rate(rate).unwrap_or(30.0);
    (width > 0 && height > 0).then_some((width, height, fps))
}

fn parse_frame_rate(raw: &str) -> Option<f64> {
    let raw = raw.trim();
    if let Some((num, den)) = raw.split_once('/') {
        let num: f64 = num.trim().parse().ok()?;
        let den: f64 = den.trim().parse().ok()?;
        return (den > 0.0 && num > 0.0).then_some(num / den);
    }
    let value: f64 = raw.parse().ok()?;
    (value > 0.0).then_some(value)
}

fn ffprobe_dimensions(path: &Path) -> Option<(u32, u32)> {
    let output = tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=width,height",
            "-of",
            "csv=p=0:s=x",
            &path.to_string_lossy(),
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&output.stdout);
    let (w, h) = text.trim().split_once('x')?;
    let w: u32 = w.trim().parse().ok()?;
    let h: u32 = h.trim().parse().ok()?;
    (w > 0 && h > 0).then_some((w, h))
}

fn scale_dimensions(width: u32, height: u32, max_edge: u32) -> (u32, u32) {
    let long = width.max(height);
    let (width, height) = if long <= max_edge {
        (width.max(1), height.max(1))
    } else {
        let scale = max_edge as f64 / long as f64;
        (
            ((width as f64 * scale).round() as u32).max(1),
            ((height as f64 * scale).round() as u32).max(1),
        )
    };
    (even_dimension(width), even_dimension(height))
}

fn even_dimension(value: u32) -> u32 {
    let even = value / 2 * 2;
    if even == 0 { value.max(1) } else { even }
}

pub fn load_still_rgba(path: &Path, fallback: [u8; 3]) -> Result<RgbaImage, String> {
    let mut reader = image::ImageReader::open(path).map_err(|error| error.to_string())?;
    reader.no_limits();
    let decoded = reader
        .with_guessed_format()
        .map_err(|error| error.to_string())?
        .decode()
        .map_err(|error| error.to_string())?;
    let mut rgba = decoded.to_rgba8();
    if rgba.width() == 0 || rgba.height() == 0 {
        return Err("image has no pixels".to_owned());
    }
    flatten_background_rgba(&mut rgba, fallback);
    Ok(downscale_rgba(rgba, STILL_MAX_EDGE))
}

fn flatten_background_rgba(image: &mut RgbaImage, fallback: [u8; 3]) {
    for pixel in image.pixels_mut() {
        let alpha = u16::from(pixel[3]);
        if alpha == 255 {
            continue;
        }
        let inverse = 255 - alpha;
        pixel[0] =
            ((u16::from(pixel[0]) * alpha + u16::from(fallback[0]) * inverse) / 255) as u8;
        pixel[1] =
            ((u16::from(pixel[1]) * alpha + u16::from(fallback[1]) * inverse) / 255) as u8;
        pixel[2] =
            ((u16::from(pixel[2]) * alpha + u16::from(fallback[2]) * inverse) / 255) as u8;
        pixel[3] = 255;
    }
}

fn downscale_rgba(image: RgbaImage, max_edge: u32) -> RgbaImage {
    let long = image.width().max(image.height());
    if long <= max_edge {
        return image;
    }
    let scale = max_edge as f32 / long as f32;
    let width = ((image.width() as f32 * scale).round() as u32).max(1);
    let height = ((image.height() as f32 * scale).round() as u32).max(1);
    image::imageops::resize(&image, width, height, image::imageops::FilterType::Triangle)
}

#[derive(Clone)]
pub struct BgTextureEntry {
    pub texture: TextureHandle,
    pub size: Vec2,
}

pub struct BgMediaCache {
    entries: HashMap<PathBuf, BgTextureEntry>,
    movie_worker: Option<MovieWorker>,
    movie_duration: HashMap<PathBuf, f64>,
    movie_frame: HashMap<PathBuf, f64>,
    movie_rewind_skip: HashMap<PathBuf, f64>,
    movie_slots: HashMap<PathBuf, MovieSlot>,
    last_movie_frame: HashMap<PathBuf, BgTextureEntry>,
    ffmpeg_warning: Option<String>,
}

impl Default for BgMediaCache {
    fn default() -> Self {
        Self::new()
    }
}

impl BgMediaCache {
    pub fn new() -> Self {
        Self {
            entries: HashMap::new(),
            movie_worker: MovieWorker::new(),
            movie_duration: HashMap::new(),
            movie_frame: HashMap::new(),
            movie_rewind_skip: HashMap::new(),
            movie_slots: HashMap::new(),
            last_movie_frame: HashMap::new(),
            ffmpeg_warning: None,
        }
    }

    pub fn take_ffmpeg_warning(&mut self) -> Option<String> {
        self.ffmpeg_warning.take()
    }

    pub fn clear(&mut self) {
        self.entries.clear();
        self.movie_duration.clear();
        self.movie_frame.clear();
        self.movie_rewind_skip.clear();
        self.movie_slots.clear();
        self.last_movie_frame.clear();
    }

    pub fn ensure_still(
        &mut self,
        ctx: &eframe::egui::Context,
        path: &Path,
        fallback: [u8; 3],
    ) -> Option<BgTextureEntry> {
        if let Some(entry) = self.entries.get(path) {
            return Some(entry.clone());
        }
        let rgba = load_still_rgba(path, fallback).ok()?;
        let entry = upload_rgba(ctx, path, &rgba)?;
        self.entries.insert(path.to_path_buf(), entry.clone());
        Some(entry)
    }

    pub fn request_movie_frame(&mut self, path: &Path, time: f64) -> bool {
        let slot = self.movie_slots.entry(path.to_path_buf()).or_insert(MovieSlot {
            shown_time: None,
            failed: false,
        });
        if slot.failed {
            return false;
        }
        let Some(worker) = &self.movie_worker else {
            if self.ffmpeg_warning.is_none() {
                self.ffmpeg_warning =
                    Some("ffmpeg not found; video backgrounds are unavailable.".to_owned());
            }
            return false;
        };
        let behind = slot
            .shown_time
            .map(|shown| (time - shown).abs() > 0.5 / 30.0)
            .unwrap_or(true);
        worker.set_target(path.to_path_buf(), time);
        behind
    }

    pub fn poll_movie_frames(&mut self, ctx: &eframe::egui::Context) {
        let Some(worker) = self.movie_worker.as_ref() else {
            return;
        };
        let Some(frame) = worker.take_latest() else {
            return;
        };
        {
            if let Some(slot) = self.movie_slots.get_mut(&frame.path) {
                slot.shown_time = Some(frame.time);
                slot.failed = frame.rgba.is_err();
            }
            match frame.rgba {
                Ok(rgba) => {
                    if let Some(entry) = upload_rgba(ctx, &frame.path, &rgba) {
                        self.last_movie_frame.insert(frame.path.clone(), entry);
                    }
                }
                Err(error) => {
                    if self.ffmpeg_warning.is_none() {
                        self.ffmpeg_warning = Some(error);
                    }
                }
            }
        }
    }

    pub fn movie_frame(&self, path: &Path) -> Option<BgTextureEntry> {
        self.last_movie_frame
            .get(path)
            .or_else(|| self.entries.get(path))
            .cloned()
    }

    /// One source frame, in seconds. Etterna rewinds a `StretchNoLoop` or
    /// `StretchRewind` movie by this much when the change becomes active.
    pub fn movie_frame_seconds(&mut self, path: &Path) -> Option<f64> {
        if let Some(seconds) = self.movie_frame.get(path) {
            return (*seconds > 0.0).then_some(*seconds);
        }
        let seconds = ffprobe_video(path)
            .and_then(|(_, _, fps)| (fps >= 1.0).then_some(1.0 / fps))
            .unwrap_or(0.0);
        self.movie_frame.insert(path.to_path_buf(), seconds);
        (seconds > 0.0).then_some(seconds)
    }

    pub fn movie_duration_seconds(&mut self, path: &Path) -> Option<f64> {
        if let Some(duration) = self.movie_duration.get(path) {
            return (*duration > 0.0).then_some(*duration);
        }
        let duration = ffprobe_duration(path).unwrap_or(0.0);
        self.movie_duration.insert(path.to_path_buf(), duration);
        (duration > 0.0).then_some(duration)
    }

    /// How far Etterna's `position(0)` rewind lands into this file.
    /// `0` when the first keyframe's decode timestamp is already ≥ 0.
    pub fn movie_rewind_skip_seconds(&mut self, path: &Path) -> f64 {
        if let Some(seconds) = self.movie_rewind_skip.get(path) {
            return *seconds;
        }
        let seconds = ffprobe_rewind_skip(path);
        self.movie_rewind_skip.insert(path.to_path_buf(), seconds);
        seconds
    }
}

fn ffprobe_duration(path: &Path) -> Option<f64> {
    let output = tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-show_entries",
            "format=duration",
            "-of",
            "default=noprint_wrappers=1:nokey=1",
            &path.to_string_lossy(),
        ])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .trim()
        .parse::<f64>()
        .ok()
        .filter(|value| *value > 0.0)
}

/// Seconds from the start of the file to the first keyframe whose decode
/// timestamp is ≥ 0. Etterna's rewind seek, `av_seek_frame` without the
/// backward flag, stops there and then calls that frame time 0, so the
/// picture runs ahead by this much. A file with no such keyframe, or with
/// no decode timestamps, contributes nothing.
pub fn etterna_rewind_skip_seconds(
    packets: &[(Option<i64>, Option<i64>, bool)],
    time_base: f64,
    start_pts: Option<i64>,
) -> f64 {
    if !time_base.is_finite() || time_base <= 0.0 {
        return 0.0;
    }
    let Some((pts, _, _)) = packets
        .iter()
        .find(|(_, dts, key)| *key && dts.is_some_and(|tick| tick >= 0))
    else {
        return 0.0;
    };
    let Some(pts) = *pts else {
        return 0.0;
    };
    let ticks = pts.checked_sub(start_pts.unwrap_or(0)).unwrap_or(0);
    if ticks <= 0 {
        return 0.0;
    }
    let seconds = ticks as f64 * time_base;
    if seconds.is_finite() {
        seconds
    } else {
        0.0
    }
}

fn ffprobe_rewind_skip(path: &Path) -> f64 {
    let output = tool_command("ffprobe")
        .args([
            "-v",
            "error",
            "-select_streams",
            "v:0",
            "-show_entries",
            "stream=time_base,start_pts:packet=pts,dts,flags",
            "-of",
            "compact",
            "-read_intervals",
            "%+60",
            &path.to_string_lossy(),
        ])
        .output();
    let Ok(output) = output else {
        return 0.0;
    };
    if !output.status.success() {
        return 0.0;
    }
    parse_ffprobe_rewind_skip(&String::from_utf8_lossy(&output.stdout))
}

/// Compact ffprobe lines (`packet|pts=…|dts=…|flags=K_` and
/// `stream|time_base=1/90000|start_pts=0`) for [`etterna_rewind_skip_seconds`].
pub fn parse_ffprobe_rewind_skip(text: &str) -> f64 {
    let mut time_base = None;
    let mut start_pts = None;
    let mut packets = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() {
            continue;
        }
        let mut parts = line.split('|');
        let kind = parts.next().unwrap_or("");
        let fields: Vec<(&str, &str)> = parts.filter_map(|part| part.split_once('=')).collect();
        let value = |key: &str| {
            fields
                .iter()
                .find(|(name, _)| *name == key)
                .map(|(_, field)| *field)
        };
        match kind {
            "stream" => {
                time_base = value("time_base").and_then(parse_time_base);
                start_pts = value("start_pts").and_then(|text| text.parse().ok());
            }
            "packet" => packets.push((
                value("pts").and_then(|text| text.parse().ok()),
                value("dts").and_then(|text| text.parse().ok()),
                value("flags").is_some_and(|flags| flags.contains('K')),
            )),
            _ => {}
        }
    }
    let Some(time_base) = time_base else {
        return 0.0;
    };
    etterna_rewind_skip_seconds(&packets, time_base, start_pts)
}

fn parse_time_base(text: &str) -> Option<f64> {
    let (num, den) = text.trim().split_once('/')?;
    let num: f64 = num.trim().parse().ok()?;
    let den: f64 = den.trim().parse().ok()?;
    (den > 0.0 && num.is_finite() && den.is_finite()).then_some(num / den)
}

fn upload_rgba(
    ctx: &eframe::egui::Context,
    path: &Path,
    rgba: &RgbaImage,
) -> Option<BgTextureEntry> {
    let size = [rgba.width() as usize, rgba.height() as usize];
    let display_size = Vec2::new(size[0] as f32, size[1] as f32);
    let color_image = ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
    let id = format!("bg-media-{}", path.display());
    let texture = ctx.load_texture(id, color_image, TextureOptions::LINEAR);
    Some(BgTextureEntry {
        texture,
        size: display_size,
    })
}

pub fn resolve_change_paths(
    song_dir: &Path,
    background_field: &str,
    background_path: Option<&Path>,
    change_file1: &str,
    change_file2: &str,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let primary = resolve_bg_file(song_dir, background_field, background_path, change_file1);
    let secondary = if change_file2.trim().is_empty() {
        None
    } else {
        resolve_bg_file(song_dir, background_field, background_path, change_file2)
    };
    (primary, secondary)
}

/// Block for at most `budget` when waiting on an in-flight ffmpeg frame.
pub fn wait_for_movie_poll(
    cache: &mut BgMediaCache,
    ctx: &eframe::egui::Context,
    budget: Duration,
) {
    let deadline = std::time::Instant::now() + budget;
    while std::time::Instant::now() < deadline {
        cache.poll_movie_frames(ctx);
        if cache
            .movie_slots
            .values()
            .all(|slot| slot.shown_time.is_some() || slot.failed)
        {
            break;
        }
        thread::sleep(Duration::from_millis(4));
        ctx.request_repaint();
    }
    cache.poll_movie_frames(ctx);
}

#[cfg(test)]
mod tests {
    use super::{parse_ffprobe_video_line, parse_frame_rate, stream_should_restart};

    #[test]
    fn sequential_playback_does_not_restart_the_decoder() {
        assert!(!stream_should_restart(1.0, 1.03));
        assert!(stream_should_restart(5.0, 1.0));
        assert!(!stream_should_restart(1.0, 2.0));
        assert!(stream_should_restart(1.0, 4.0));
        assert!((parse_frame_rate("30000/1001").unwrap() - 29.97).abs() < 0.01);
        let rush = parse_ffprobe_video_line("720x404x30000/1001").unwrap();
        assert_eq!((rush.0, rush.1), (720, 404));
        let he4d = parse_ffprobe_video_line("1920x1080x60/1").unwrap();
        assert_eq!((he4d.0, he4d.1), (1920, 1080));
        assert!((he4d.2 - 60.0).abs() < 0.01);
    }

    #[test]
    fn movie_output_rate_matches_the_filter_and_the_timestamps() {
        let film = 24_000.0 / 1_001.0;
        assert!((super::movie_output_fps(film) - film).abs() < 1e-9);
        assert!((super::movie_output_fps(60.0) - 30.0).abs() < 1e-9);
        assert!((super::movie_output_fps(30.0) - 30.0).abs() < 1e-9);
        assert!((super::movie_output_fps(0.0) - 1.0).abs() < 1e-9);
        assert!((super::movie_output_fps(f64::NAN) - 1.0).abs() < 1e-9);

        for source in [film, 30.0, 60.0, 0.0] {
            let output_fps = super::movie_output_fps(source);
            let filter = super::decode_filter(960, 540, output_fps);
            let fps = filter
                .split("fps=")
                .nth(1)
                .and_then(|rest| rest.parse::<f64>().ok())
                .unwrap_or(0.0);
            assert!(
                (fps - output_fps).abs() < 1e-5,
                "filter {filter} timestamps frames at {output_fps}"
            );
        }
    }

    /// A 23.976 fps file must not be emitted at 30 fps. Counting frames until
    /// the pipe closes is what fails if the filter and the timestamps disagree.
    #[test]
    fn film_rate_clip_emits_frames_at_its_own_rate() {
        if !super::probe_ffmpeg() {
            return;
        }
        let dir = std::env::temp_dir().join(format!("ddream-bg-fps-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("film.mp4");
        let status = super::tool_command("ffmpeg")
            .args([
                "-y",
                "-hide_banner",
                "-loglevel",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc=duration=2:size=160x120:rate=24000/1001",
                "-pix_fmt",
                "yuv420p",
                &path.to_string_lossy(),
            ])
            .status()
            .expect("ffmpeg");
        assert!(status.success(), "could not write {path:?}");
        let info = super::ffprobe_video(&path).expect("probe film clip");
        let output_fps = super::movie_output_fps(info.2);
        let mut decode = super::LiveDecode::open(&path, 0.0, info).expect("decode");
        let mut count = 0_u64;
        while decode.read_frame().is_some() {
            count += 1;
            if count > 120 {
                break;
            }
        }
        let expected = (2.0 * output_fps).round();
        assert!(
            (count as f64 - expected).abs() <= 3.0,
            "read {count} frames, expected about {expected} at {output_fps} fps"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn etterna_rewind_lands_on_the_first_nonnegative_dts_keyframe() {
        let time_base = 1.0 / 90_000.0;
        // cccbg.mp4: the first keyframe's dts is negative, so the seek skips
        // it and the non-key packet at dts 0. The next keyframe is the landing.
        let ccc = [
            (Some(0_i64), Some(-7507), true),
            (Some(15015), Some(-3754), false),
            (Some(7507), Some(0), false),
            (Some(161_411), Some(153_903), true),
        ];
        let skip = super::etterna_rewind_skip_seconds(&ccc, time_base, Some(0));
        assert!((skip - 1.7935).abs() < 1e-4);
        assert!((skip - 161_411.0 / 90_000.0).abs() < 1e-9);
        let shifted = super::etterna_rewind_skip_seconds(&ccc, time_base, Some(7507));
        assert!((shifted - (161_411 - 7507) as f64 / 90_000.0).abs() < 1e-9);
        assert_eq!(
            super::etterna_rewind_skip_seconds(&ccc, time_base, None),
            skip
        );

        // kbbg.mp4: the first keyframe is already at dts 0.
        let kick_back = [(Some(0_i64), Some(0), true), (Some(1001), Some(1001), false)];
        assert_eq!(
            super::etterna_rewind_skip_seconds(&kick_back, 1.0 / 24_000.0, Some(0)),
            0.0
        );

        let no_keyframe = [(Some(0_i64), Some(-1), true), (Some(100), Some(0), false)];
        assert_eq!(
            super::etterna_rewind_skip_seconds(&no_keyframe, time_base, None),
            0.0
        );

        let missing_dts = [(Some(0_i64), None, true), (Some(161_411), None, true)];
        assert_eq!(
            super::etterna_rewind_skip_seconds(&missing_dts, time_base, Some(0)),
            0.0
        );
    }

    #[test]
    fn parse_ffprobe_rewind_compact_lines() {
        let text = "\
packet|pts=0|dts=-7507|flags=K_
packet|pts=15015|dts=-3754|flags=__
packet|pts=7507|dts=0|flags=__
packet|pts=161411|dts=153903|flags=K_
stream|time_base=1/90000|start_pts=0
";
        let skip = super::parse_ffprobe_rewind_skip(text);
        assert!((skip - 161_411.0 / 90_000.0).abs() < 1e-9);
        assert_eq!(super::parse_ffprobe_rewind_skip("packet|pts=0|dts=0|flags=K_\n"), 0.0);
    }

    #[test]
    #[ignore = "needs the Tentative Anime Pack movies"]
    fn real_movies_match_etterna_rewind_landing() {
        let root = std::path::Path::new(
            "/mnt/c/Games/StepmaniaEtterna/SongsWorkshop/Tentative Anime Pack (Release)",
        );
        let ccc = root.join("Chikatto Chika Chika (Kinx)/cccbg.mp4");
        let kick = root.join("KICK BACK (Kinx)/kbbg.mp4");
        if !ccc.is_file() || !kick.is_file() {
            return;
        }
        let ccc_skip = super::ffprobe_rewind_skip(&ccc);
        assert!(
            (ccc_skip - 1.7935).abs() < 0.01,
            "cccbg.mp4 rewind skip was {ccc_skip}"
        );
        let kick_skip = super::ffprobe_rewind_skip(&kick);
        assert!(
            kick_skip.abs() < 1e-6,
            "kbbg.mp4 rewind skip was {kick_skip}"
        );
    }
}

pub fn modulate_color(tint: [u8; 4], layer_alpha: u8) -> Color32 {
    let layer = u16::from(layer_alpha);
    Color32::from_rgba_premultiplied(
        (u16::from(tint[0]) * layer / 255) as u8,
        (u16::from(tint[1]) * layer / 255) as u8,
        (u16::from(tint[2]) * layer / 255) as u8,
        (u16::from(tint[3]) * layer / 255) as u8,
    )
}
