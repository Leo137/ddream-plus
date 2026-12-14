// SPDX-License-Identifier: GPL-3.0-or-later

//! Simfile `#BGCHANGES` parsing and Etterna-style playback scheduling helpers.

use std::path::{Path, PathBuf};

use crate::model::{Chart, Song, ROWS_PER_BEAT};

pub const NUM_BG_LAYERS: usize = 2;
pub const NO_SONG_BG_FILE: &str = "-nosongbg-";
pub const SONG_BACKGROUND_SENTINEL: &str = "songbackground";

/// One background change after simfile parse (playback-only; not written on save).
#[derive(Clone, Debug, PartialEq)]
pub struct BgChange {
    pub start_beat: f64,
    pub file1: String,
    pub rate: f64,
    /// Legacy field 4. CrossFade when set and `transition` is empty.
    pub cross_fade: bool,
    /// Legacy field 5. StretchRewind when set and `effect` is empty.
    pub stretch_rewind: bool,
    /// Legacy field 6. StretchNoLoop when set and `effect` is empty.
    pub stretch_no_loop: bool,
    pub effect: String,
    pub file2: String,
    pub transition: String,
    pub color1: String,
    pub color2: String,
}

impl Default for BgChange {
    fn default() -> Self {
        Self {
            start_beat: -1.0,
            file1: String::new(),
            rate: 1.0,
            cross_fade: false,
            stretch_rewind: false,
            stretch_no_loop: false,
            effect: String::new(),
            file2: String::new(),
            transition: String::new(),
            color1: String::new(),
            color2: String::new(),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgPlacement {
    CoverCenter,
    NativeCenter,
    NativeTopLeft,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgMediaMode {
    Still,
    /// `StretchNormal` — resume playback time across revisits.
    Continuous,
    /// `StretchNoLoop` — zero on each activation.
    OneShot,
    /// `StretchRewind` — zero on each activation, then loop when duration known.
    Rewind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BgEffectKind {
    StretchNormal,
    StretchPaused,
    StretchAlignLeft,
    StretchNoLoop,
    StretchRewind,
    StretchTinted { channel: usize },
    Centered,
    UpperLeft,
    File2Normal,
    FallbackStretch,
}

const MOVIE_EXTENSIONS: &[&str] = &[
    "avi", "f4v", "flv", "gif", "mkv", "mp4", "mpeg", "mpg", "mov", "ogv", "webm", "wmv",
];

pub fn is_movie_extension(ext: &str) -> bool {
    MOVIE_EXTENSIONS
        .iter()
        .any(|candidate| ext.eq_ignore_ascii_case(candidate))
}

pub fn is_scripted_bg_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains(".ini") || lower.contains(".xml") || lower.ends_with(".lua")
}

/// `#BGCHANGES`, `#BGCHANGES1`, `#ANIMATIONS` → 0; `#BGCHANGES2` → 1; other `BGCHANGESn` out of range → `None`.
pub fn layer_index_from_tag(tag_name: &str) -> Option<usize> {
    let name = tag_name.to_ascii_uppercase();
    if name == "BGCHANGES" || name == "BGCHANGES1" || name == "ANIMATIONS" {
        return Some(0);
    }
    if name == "BGCHANGES2" {
        return Some(1);
    }
    let suffix = name.strip_prefix("BGCHANGES")?;
    let number: i32 = suffix.parse().ok()?;
    let layer = number - 1;
    (0..NUM_BG_LAYERS).contains(&(layer as usize)).then_some(layer as usize)
}

/// Parse a comma-separated `#BGCHANGES` tag body.
pub fn parse_bg_changes_tag(value: &str) -> Vec<BgChange> {
    let mut out = Vec::new();
    for expression in value.split(',') {
        let expression = expression.trim();
        if expression.is_empty() {
            continue;
        }
        if let Some(change) = parse_bg_change_expression(expression) {
            add_bg_change(&mut out, change);
        }
    }
    out
}

/// Etterna `SMLoader::LoadFromBGChangesString`.
pub fn parse_bg_change_expression(expression: &str) -> Option<BgChange> {
    let mut fields: Vec<&str> = expression.split('=').collect();
    if fields.len() < 2 {
        return None;
    }
    fields.truncate(fields.len().min(11));

    let mut change = BgChange::default();
    let len = fields.len();

    if len >= 11 {
        change.color2 = normalize_color_field(fields[10]);
    }
    if len >= 10 {
        change.color1 = normalize_color_field(fields[9]);
    }
    if len >= 9 {
        change.transition = fields[8].trim().to_owned();
    }
    if len >= 8 {
        let file2 = fields[7].trim();
        if is_scripted_bg_path(file2) {
            return None;
        }
        change.file2 = file2.to_owned();
    }
    if len >= 7 {
        change.effect = fields[6].trim().to_owned();
    }
    if len >= 6 {
        change.stretch_no_loop = parse_legacy_bool(fields[5]) == Some(true);
        if change.effect.is_empty() && change.stretch_no_loop {
            change.effect = "StretchNoLoop".to_owned();
        }
    }
    if len >= 5 {
        change.stretch_rewind = parse_legacy_bool(fields[4]) == Some(true);
        if change.effect.is_empty() && change.stretch_rewind {
            change.effect = "StretchRewind".to_owned();
        }
    }
    if len >= 4 {
        change.cross_fade = parse_legacy_bool(fields[3]) == Some(true);
        if change.transition.is_empty() && change.cross_fade {
            change.transition = "CrossFade".to_owned();
        }
    }
    if len >= 3 {
        change.rate = fields[2].trim().parse().unwrap_or(1.0);
    }
    if len >= 2 {
        let file1 = fields[1].trim();
        if is_scripted_bg_path(file1) {
            return None;
        }
        change.file1 = file1.to_owned();
    }
    if len >= 1 {
        change.start_beat = fields[0].trim().parse().ok()?;
    }

    Some(change)
}

fn normalize_color_field(raw: &str) -> String {
    raw.trim().replace('^', ",")
}

fn parse_legacy_bool(raw: &str) -> Option<bool> {
    let value: i32 = raw.trim().parse().ok()?;
    Some(value != 0)
}

/// Insert sorted by beat; replace any existing change at the same beat.
pub fn add_bg_change(layer: &mut Vec<BgChange>, change: BgChange) {
    layer.retain(|existing| {
        (existing.start_beat - change.start_beat).abs() > f64::EPSILON
    });
    let insert_at = layer
        .iter()
        .position(|existing| existing.start_beat > change.start_beat)
        .unwrap_or(layer.len());
    layer.insert(insert_at, change);
}

pub fn merge_bg_changes_tag(layer: &mut Vec<BgChange>, value: &str) {
    for change in parse_bg_changes_tag(value) {
        add_bg_change(layer, change);
    }
}

/// Effect names from the Etterna BGChanges generator. An empty name means none.
/// `Visualization` is kept so older files can be reselected.
pub const BG_EFFECTS: &[&str] = &[
    "",
    "Centered",
    "CenteredFit",
    "CenteredFitOverlay",
    "Checkerboard1File2x2",
    "Checkerboard2File2x2",
    "Checkerboard2x2",
    "File1FlashOverlay",
    "File2Flash",
    "File2Normal",
    "Kaleidoscope2x2",
    "OverlayAdd",
    "SongBgWithMovieViz",
    "StretchNoLoop",
    "StretchNormal",
    "StretchNormalAlignLeft",
    "StretchNormalBlue",
    "StretchNormalGreen",
    "StretchNormalRed",
    "StretchPaused",
    "StretchRewind",
    "UpperLeft",
    "Visualization2File",
    "Visualization2FileFlash",
    "Visualization",
];

/// Transition names from the Etterna BGChanges generator. An empty name means none.
pub const BG_TRANSITIONS: &[&str] = &[
    "",
    "CrossFade",
    "CrossFade_Faster",
    "CrossFade_Fastest",
    "FadeCenterHorizontal",
    "FadeCenterVertical",
    "FadeDown",
    "FadeLeft",
    "FadeRight",
    "FadeUp",
    "SlideDown",
    "SlideLeft",
    "SlideRight",
    "SlideUp",
];

/// Write a layer back to a `#BGCHANGES` body. Empty colors are omitted as empty fields.
pub fn format_bg_changes(changes: &[BgChange]) -> String {
    changes
        .iter()
        .map(format_bg_change)
        .collect::<Vec<_>>()
        .join(",")
}

fn format_bg_change(change: &BgChange) -> String {
    [
        trim_float(change.start_beat),
        escape_bg_field(&change.file1),
        trim_float(change.rate),
        u8::from(change.cross_fade).to_string(),
        u8::from(change.stretch_rewind).to_string(),
        u8::from(change.stretch_no_loop).to_string(),
        escape_bg_field(&change.effect),
        escape_bg_field(&change.file2),
        escape_bg_field(&change.transition),
        escape_bg_field(&color_for_file(&change.color1)),
        escape_bg_field(&color_for_file(&change.color2)),
    ]
    .join("=")
}

fn trim_float(value: f64) -> String {
    let text = format!("{value:.3}");
    text.trim_end_matches('0').trim_end_matches('.').to_owned()
}

fn escape_bg_field(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if matches!(ch, '\\' | ':' | ';' | '#' | '=' | ',') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

fn color_for_file(stored: &str) -> String {
    stored.trim().replace(',', "^")
}

/// Accept `r^g^b`, `r^g^b^a` in 0..1, or `#RRGGBB` / `#RRGGBBAA`.
pub fn parse_bg_color_text(text: &str) -> Option<[u8; 4]> {
    let text = text.trim();
    if text.is_empty() || text.eq_ignore_ascii_case("<none>") {
        return None;
    }
    if let Some(hex) = text.strip_prefix('#') {
        let hex = hex.trim();
        let byte = |index: usize| u8::from_str_radix(&hex[index..index + 2], 16).ok();
        return match hex.len() {
            6 => Some([byte(0)?, byte(2)?, byte(4)?, 255]),
            8 => Some([byte(0)?, byte(2)?, byte(4)?, byte(6)?]),
            _ => None,
        };
    }
    let parts: Vec<&str> = text.split(['^', ',']).map(str::trim).collect();
    if parts.len() != 3 && parts.len() != 4 {
        return None;
    }
    let channel = |part: &str| {
        let value: f64 = part.parse().ok()?;
        if (0.0..=1.0).contains(&value) {
            Some((value * 255.0).round() as u8)
        } else {
            None
        }
    };
    let red = channel(parts[0])?;
    let green = channel(parts[1])?;
    let blue = channel(parts[2])?;
    let alpha = if parts.len() == 4 { channel(parts[3])? } else { 255 };
    Some([red, green, blue, alpha])
}

pub fn format_bg_color_channels(color: [u8; 4]) -> String {
    let channel = |value: u8| {
        let unit = f64::from(value) / 255.0;
        trim_float(unit)
    };
    format!(
        "{}^{}^{}^{}",
        channel(color[0]),
        channel(color[1]),
        channel(color[2]),
        channel(color[3])
    )
}

/// Store a typed color in the comma form the rest of playback expects.
pub fn store_bg_color_text(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("<none>") {
        return String::new();
    }
    if let Some(color) = parse_bg_color_text(trimmed) {
        format_bg_color_channels(color).replace('^', ",")
    } else {
        trimmed.replace('^', ",")
    }
}

pub fn has_parsed_bg_changes(layers: &[Vec<BgChange>; NUM_BG_LAYERS]) -> bool {
    layers.iter().any(|layer| !layer.is_empty())
}

pub fn last_note_beat(song: &Song) -> f64 {
    let mut max_row = 0_i64;
    for chart in &song.charts {
        max_row = max_row.max(chart_last_row(chart));
    }
    max_row as f64 / ROWS_PER_BEAT as f64
}

fn chart_last_row(chart: &Chart) -> i64 {
    chart.notes.keys().copied().max().unwrap_or(0)
}

pub fn movie_files_in_directory(dir: &Path) -> Vec<PathBuf> {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    read.filter_map(Result::ok)
        .filter(|entry| entry.path().is_file())
        .filter(|entry| {
            entry
                .path()
                .extension()
                .and_then(|ext| ext.to_str())
                .is_some_and(is_movie_extension)
        })
        .map(|entry| entry.path())
        .collect()
}

#[derive(Clone, Debug)]
pub struct BgPlaybackPlan {
    pub layers: [Vec<BgChange>; NUM_BG_LAYERS],
    /// When false, the editor keeps the legacy static `#BACKGROUND` blit only.
    pub use_scheduler: bool,
}

impl Default for BgPlaybackPlan {
    fn default() -> Self {
        Self {
            layers: std::array::from_fn(|_| Vec::new()),
            use_scheduler: false,
        }
    }
}

impl BgPlaybackPlan {
    pub fn build(song: &Song, song_dir: &Path, background_file: Option<&Path>) -> Self {
        let mut layers = song.background_layers.clone();
        if !has_parsed_bg_changes(&layers) {
            let movies = movie_files_in_directory(song_dir);
            if movies.len() == 1 {
                let file = movies[0]
                    .file_name()
                    .map(|name| name.to_string_lossy().into_owned())
                    .unwrap_or_default();
                add_bg_change(
                    &mut layers[0],
                    BgChange {
                        start_beat: 0.0,
                        file1: file,
                        effect: "StretchNoLoop".to_owned(),
                        ..BgChange::default()
                    },
                );
            }
        }

        let use_scheduler = has_parsed_bg_changes(&layers);
        if !use_scheduler {
            return Self {
                layers,
                use_scheduler: false,
            };
        }

        tidy_layer_one(&mut layers[0], song, background_file);

        layers[0].insert(
            0,
            BgChange {
                start_beat: -10_000.0,
                file1: SONG_BACKGROUND_SENTINEL.to_owned(),
                ..BgChange::default()
            },
        );

        Self {
            layers,
            use_scheduler: true,
        }
    }
}

fn tidy_layer_one(layer: &mut Vec<BgChange>, song: &Song, background_file: Option<&Path>) {
    let mut suppress_end_background = false;
    layer.retain(|change| {
        if change.file1.eq_ignore_ascii_case(NO_SONG_BG_FILE) {
            suppress_end_background = true;
            return false;
        }
        true
    });

    if suppress_end_background || layer.is_empty() {
        return;
    }

    let Some(_background_file) = background_file.filter(|path| path.is_file()) else {
        return;
    };

    let last_beat = last_note_beat(song);
    if layer
        .iter()
        .any(|change| change.start_beat + 1e-4 >= last_beat)
    {
        return;
    }

    let background_name = song.background.trim();
    if background_name.is_empty() {
        return;
    }

    if layer.last().is_some_and(|change| {
        change.file1.eq_ignore_ascii_case(background_name)
            || change.file1.eq_ignore_ascii_case(SONG_BACKGROUND_SENTINEL)
    }) {
        return;
    }

    add_bg_change(
        layer,
        BgChange {
            start_beat: last_beat,
            file1: background_name.to_owned(),
            effect: "Centered".to_owned(),
            ..BgChange::default()
        },
    );
}

/// Last change with `start_beat <= beat`, or `-1` if beat is before the first change.
pub fn active_change_index(changes: &[BgChange], beat: f64) -> isize {
    if changes.is_empty() || beat < changes[0].start_beat {
        return -1;
    }
    for index in (0..changes.len()).rev() {
        if beat + f64::EPSILON >= changes[index].start_beat {
            return index as isize;
        }
    }
    -1
}

pub fn crossfade_duration_seconds(transition: &str) -> f64 {
    match transition {
        "" => 0.0,
        "CrossFade_Faster" => 0.75,
        "CrossFade_Fastest" => 0.5,
        _ => 1.0,
    }
}

/// Alpha for the leaving picture during a crossfade (1 → 0).
pub fn crossfade_leaving_alpha(elapsed_seconds: f64, duration_seconds: f64) -> f32 {
    if duration_seconds <= f64::EPSILON {
        return 0.0;
    }
    let t = (elapsed_seconds / duration_seconds).clamp(0.0, 1.0);
    (1.0 - t) as f32
}

pub fn changes_share_definition(left: &BgChange, right: &BgChange) -> bool {
    left.file1.eq_ignore_ascii_case(&right.file1)
        && left.file2.eq_ignore_ascii_case(&right.file2)
        && left.effect.eq_ignore_ascii_case(&right.effect)
        && left.rate.to_bits() == right.rate.to_bits()
        && left.color1 == right.color1
        && left.color2 == right.color2
}

pub fn normalized_effect(change: &BgChange, is_movie: bool) -> BgEffectKind {
    let effect = change.effect.as_str();
    let resolved = if effect.is_empty() {
        if is_movie {
            "StretchNormal"
        } else {
            "StretchNormal"
        }
    } else {
        effect
    };

    match resolved {
        "StretchNormal" => BgEffectKind::StretchNormal,
        "StretchPaused" => BgEffectKind::StretchPaused,
        "StretchNormalAlignLeft" => BgEffectKind::StretchAlignLeft,
        "StretchNoLoop" => BgEffectKind::StretchNoLoop,
        "StretchRewind" => BgEffectKind::StretchRewind,
        "StretchNormalRed" => BgEffectKind::StretchTinted { channel: 0 },
        "StretchNormalGreen" => BgEffectKind::StretchTinted { channel: 1 },
        "StretchNormalBlue" => BgEffectKind::StretchTinted { channel: 2 },
        "Centered" => BgEffectKind::Centered,
        "UpperLeft" => BgEffectKind::UpperLeft,
        "File2Normal" => BgEffectKind::File2Normal,
        _ => BgEffectKind::FallbackStretch,
    }
}

pub fn effect_placement(kind: BgEffectKind) -> BgPlacement {
    match kind {
        BgEffectKind::Centered => BgPlacement::NativeCenter,
        BgEffectKind::UpperLeft => BgPlacement::NativeTopLeft,
        _ => BgPlacement::CoverCenter,
    }
}

pub fn effect_media_mode(kind: BgEffectKind) -> BgMediaMode {
    match kind {
        BgEffectKind::StretchNoLoop => BgMediaMode::OneShot,
        BgEffectKind::StretchRewind => BgMediaMode::Rewind,
        BgEffectKind::Centered | BgEffectKind::UpperLeft => BgMediaMode::Still,
        _ => BgMediaMode::Continuous,
    }
}

pub fn effect_tint(kind: BgEffectKind, color1: [u8; 4]) -> [u8; 4] {
    match kind {
        BgEffectKind::StretchTinted { channel } => {
            let mut out = [0, 0, 0, 255];
            out[channel] = 255;
            out
        }
        _ => color1,
    }
}

pub fn parse_color_string(raw: &str) -> [u8; 4] {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return [255, 255, 255, 255];
    }
    if let Some(hex) = trimmed.strip_prefix('#') {
        return parse_hex_color(hex);
    }
    let parts: Vec<f64> = trimmed
        .split(',')
        .filter_map(|part| part.trim().parse().ok())
        .collect();
    match parts.len() {
        3 => [
            float_color_byte(parts[0]),
            float_color_byte(parts[1]),
            float_color_byte(parts[2]),
            255,
        ],
        4 => [
            float_color_byte(parts[0]),
            float_color_byte(parts[1]),
            float_color_byte(parts[2]),
            float_color_byte(parts[3]),
        ],
        _ => [255, 255, 255, 255],
    }
}

fn float_color_byte(value: f64) -> u8 {
    if value <= 1.0 + f64::EPSILON {
        (value.clamp(0.0, 1.0) * 255.0).round() as u8
    } else {
        value.clamp(0.0, 255.0).round() as u8
    }
}

fn parse_hex_color(hex: &str) -> [u8; 4] {
    let hex = hex.trim();
    match hex.len() {
        6 => {
            let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(255);
            let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(255);
            let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(255);
            [r, g, b, 255]
        }
        8 => {
            let r = u8::from_str_radix(&hex[0..2], 16).unwrap_or(255);
            let g = u8::from_str_radix(&hex[2..4], 16).unwrap_or(255);
            let b = u8::from_str_radix(&hex[4..6], 16).unwrap_or(255);
            let a = u8::from_str_radix(&hex[6..8], 16).unwrap_or(255);
            [r, g, b, a]
        }
        _ => [255, 255, 255, 255],
    }
}

pub const MIN_MOVIE_CLOCK_TRIM_PERCENT: f64 = -5.0;
pub const MAX_MOVIE_CLOCK_TRIM_PERCENT: f64 = 5.0;

pub fn clamped_movie_clock_trim_percent(value: f64) -> f64 {
    if value.is_finite() {
        value.clamp(MIN_MOVIE_CLOCK_TRIM_PERCENT, MAX_MOVIE_CLOCK_TRIM_PERCENT)
    } else {
        0.0
    }
}

/// Movie speed against the music. A trim of 0 is 1×, which is Etterna's clock.
pub fn movie_clock_speed(trim_percent: f64) -> f64 {
    1.0 + clamped_movie_clock_trim_percent(trim_percent) / 100.0
}

/// Loop `elapsed` over `[skip, duration)`. A skip of 0 is `elapsed % duration`.
fn loop_from_rewind_landing(elapsed: f64, duration: f64, skip: f64) -> f64 {
    if duration <= f64::EPSILON {
        return elapsed + skip;
    }
    if skip <= 0.0 {
        return elapsed % duration;
    }
    let span = duration - skip;
    if span <= f64::EPSILON {
        skip
    } else {
        skip + elapsed % span
    }
}

/// Media playback time within the active change (seconds), for scrub seeks.
///
/// Etterna advances movies on the music clock at 1×. `movie_clock_speed` is
/// that rate plus the trim. A picture ignores the speed and the rewind skip.
///
/// `rewind_skip_seconds` is how far `position(0)` lands into a movie whose
/// first keyframe has a negative decode timestamp. One-shot and rewind
/// playback start there. A looping stretch plays from 0 once, then each later
/// pass starts at the skip, because the loop seeks the same way.
pub fn media_time_for_change(
    changes: &[BgChange],
    active_index: usize,
    playback_beat: f64,
    seconds_at_beat: impl Fn(f64) -> f64,
    is_movie: bool,
    media_duration: Option<f64>,
    rewind_delay_seconds: f64,
    movie_clock_speed: f64,
    rewind_skip_seconds: f64,
) -> f64 {
    if active_index >= changes.len() {
        return 0.0;
    }
    let change = &changes[active_index];
    let kind = normalized_effect(change, is_movie);
    let mode = effect_media_mode(kind);
    if matches!(mode, BgMediaMode::Still) {
        return 0.0;
    }

    let clock_scale = if is_movie { movie_clock_speed } else { 1.0 };
    let rate = change.rate * clock_scale;
    if rate.abs() < f64::EPSILON {
        return 0.0;
    }
    let skip = if is_movie && rewind_skip_seconds.is_finite() {
        rewind_skip_seconds.max(0.0)
    } else {
        0.0
    };

    let now_seconds = seconds_at_beat(playback_beat);
    match mode {
        BgMediaMode::OneShot => {
            let started = seconds_at_beat(change.start_beat);
            let elapsed =
                ((now_seconds - started) * rate - rewind_delay_seconds).max(0.0) + skip;
            media_duration.map_or(elapsed, |duration| elapsed.min(duration))
        }
        BgMediaMode::Rewind => {
            let started = seconds_at_beat(change.start_beat);
            let elapsed =
                ((now_seconds - started) * rate - rewind_delay_seconds).max(0.0);
            media_duration.map_or(elapsed + skip, |duration| {
                loop_from_rewind_landing(elapsed, duration, skip)
            })
        }
        BgMediaMode::Continuous => {
            // Only this file's own stretches count. The still that covers the
            // song before the first change starts at beat -10000; folding that
            // span in seeks a movie hours past its last frame.
            let file = change.file1.as_str();
            let mut accumulated = 0.0;
            for index in 0..=active_index {
                let segment = &changes[index];
                if !segment.file1.eq_ignore_ascii_case(file) {
                    continue;
                }
                if !matches!(
                    effect_media_mode(normalized_effect(segment, is_movie)),
                    BgMediaMode::Continuous
                ) {
                    continue;
                }
                let segment_rate = segment.rate * clock_scale;
                if segment_rate.abs() < f64::EPSILON {
                    continue;
                }
                let start = segment.start_beat;
                let end = if index == active_index {
                    playback_beat
                } else {
                    changes[index + 1].start_beat
                };
                if end <= start {
                    continue;
                }
                let delta =
                    (seconds_at_beat(end) - seconds_at_beat(start)).max(0.0) * segment_rate;
                accumulated += delta;
            }
            media_duration.map_or(accumulated, |duration| {
                // The opening pass never seeks. Later passes do, through Rewind().
                if duration > f64::EPSILON && skip > 0.0 && accumulated >= duration {
                    loop_from_rewind_landing(accumulated - duration, duration, skip)
                } else if duration > f64::EPSILON {
                    accumulated % duration
                } else {
                    accumulated
                }
            })
        }
        BgMediaMode::Still => 0.0,
    }
}

pub fn resolve_bg_file(
    song_dir: &Path,
    background_field: &str,
    background_path: Option<&Path>,
    file: &str,
) -> Option<PathBuf> {
    let file = file.trim();
    if file.is_empty() {
        return None;
    }
    if file.eq_ignore_ascii_case(SONG_BACKGROUND_SENTINEL) {
        return background_path
            .filter(|path| path.is_file())
            .map(Path::to_path_buf);
    }
    let relative = PathBuf::from(file.replace('\\', "/"));
    if relative.is_absolute() && relative.is_file() {
        return Some(relative);
    }
    let direct = song_dir.join(&relative);
    if direct.is_file() {
        return Some(direct);
    }
    let expected = relative
        .file_name()
        .map(|name| name.to_string_lossy().to_ascii_lowercase());
    if let Some(expected) = expected {
        if let Ok(entries) = std::fs::read_dir(song_dir) {
            for entry in entries.flatten() {
                if !entry.path().is_file() {
                    continue;
                }
                if entry
                    .file_name()
                    .to_string_lossy()
                    .eq_ignore_ascii_case(&expected)
                {
                    return Some(entry.path());
                }
            }
        }
    }
    if background_field.eq_ignore_ascii_case(file) {
        return background_path
            .filter(|path| path.is_file())
            .map(Path::to_path_buf);
    }
    direct.is_file().then_some(direct)
}

/// When a change's own file is missing, use `#BACKGROUND` if that path is a still image on disk.
pub fn existing_background_graphic(path: Option<&Path>) -> Option<&Path> {
    let path = path.filter(|path| path.is_file())?;
    let extension = path.extension().and_then(|ext| ext.to_str()).unwrap_or("");
    if is_movie_extension(extension) || is_scripted_bg_path(extension) {
        return None;
    }
    Some(path)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Chart;

    #[test]
    fn parse_full_expression() {
        let change = parse_bg_change_expression(
            "12.5=bg.png=1.5=0=1=0=StretchRewind=fg.png=CrossFade=1^0^0^1=0^1^0^1",
        )
        .expect("parse");
        assert!((change.start_beat - 12.5).abs() < 1e-6);
        assert_eq!(change.file1, "bg.png");
        assert!((change.rate - 1.5).abs() < 1e-6);
        assert_eq!(change.effect, "StretchRewind");
        assert_eq!(change.file2, "fg.png");
        assert_eq!(change.transition, "CrossFade");
        assert_eq!(change.color1, "1,0,0,1");
        assert_eq!(change.color2, "0,1,0,1");
    }

    #[test]
    #[test]
    fn generator_effects_and_transitions_round_trip() {
        for (effect, transition) in BG_EFFECTS.iter().zip(BG_TRANSITIONS.iter().cycle()) {
            if effect.is_empty() {
                continue;
            }
            let source = format!("4=bg.png=2=0=0=0={effect}=other.png={transition}");
            let change = parse_bg_change_expression(&source).expect(effect);
            let again = parse_bg_changes_tag(&format_bg_changes(&[change]))
                .pop()
                .unwrap();
            assert_eq!(again.effect, *effect);
            assert_eq!(again.transition, *transition);
            assert_eq!(again.file2, "other.png");
        }
    }

    fn legacy_flags_respect_explicit_effect_and_transition() {
        let change = parse_bg_change_expression("0=test=1=1=1=0=StretchNormal==CrossFade_Faster")
            .expect("parse");
        assert_eq!(change.effect, "StretchNormal");
        assert_eq!(change.transition, "CrossFade_Faster");
    }

    #[test]
    fn reject_xml_and_ini() {
        assert!(parse_bg_change_expression("0=evil.xml").is_none());
        assert!(parse_bg_change_expression("0=evil.ini").is_none());
    }

    #[test]
    fn negative_beats_save_with_a_minus_and_load_back() {
        let change = BgChange {
            start_beat: -1.5,
            file1: "intro.png".to_owned(),
            ..BgChange::default()
        };
        let text = format_bg_changes(&[change]);
        assert!(
            text.starts_with("-1.5="),
            "negative beats are written with a leading minus, got {text}"
        );
        let parsed = parse_bg_changes_tag(&text);
        assert_eq!(parsed.len(), 1);
        assert!((parsed[0].start_beat + 1.5).abs() < 1e-9);
        assert_eq!(parsed[0].file1, "intro.png");
    }

    #[test]
    fn same_beat_replaces() {
        let mut layer = Vec::new();
        add_bg_change(
            &mut layer,
            BgChange {
                start_beat: 4.0,
                file1: "a".to_owned(),
                ..BgChange::default()
            },
        );
        add_bg_change(
            &mut layer,
            BgChange {
                start_beat: 4.0,
                file1: "b".to_owned(),
                ..BgChange::default()
            },
        );
        assert_eq!(layer.len(), 1);
        assert_eq!(layer[0].file1, "b");
    }

    #[test]
    fn layer_indices_from_tags() {
        assert_eq!(layer_index_from_tag("BGCHANGES"), Some(0));
        assert_eq!(layer_index_from_tag("ANIMATIONS"), Some(0));
        assert_eq!(layer_index_from_tag("BGCHANGES2"), Some(1));
        assert_eq!(layer_index_from_tag("BGCHANGES99"), None);
    }

    #[test]
    fn active_segment() {
        let changes = vec![
            BgChange {
                start_beat: 0.0,
                file1: "a".to_owned(),
                ..BgChange::default()
            },
            BgChange {
                start_beat: 16.0,
                file1: "b".to_owned(),
                ..BgChange::default()
            },
        ];
        assert_eq!(active_change_index(&changes, -1.0), -1);
        assert_eq!(active_change_index(&changes, 0.0), 0);
        assert_eq!(active_change_index(&changes, 8.0), 0);
        assert_eq!(active_change_index(&changes, 16.0), 1);
    }

    #[test]
    fn nosongbg_suppresses_end_background() {
        let song = Song::default();
        let mut layer = vec![BgChange {
            start_beat: 0.0,
            file1: "clip".to_owned(),
            ..BgChange::default()
        }];
        layer.push(BgChange {
            start_beat: 99999.0,
            file1: NO_SONG_BG_FILE.to_owned(),
            ..BgChange::default()
        });
        tidy_layer_one(&mut layer, &song, Some(Path::new("/tmp/bg.png")));
        assert!(
            !layer
                .iter()
                .any(|c| c.file1.eq_ignore_ascii_case(NO_SONG_BG_FILE))
        );
        assert!(layer.iter().all(|c| c.start_beat < 100.0));
    }

    #[test]
    fn crossfade_curve() {
        assert_eq!(crossfade_leaving_alpha(0.0, 1.0), 1.0);
        assert!((crossfade_leaving_alpha(0.5, 1.0) - 0.5).abs() < 0.01);
        assert_eq!(crossfade_leaving_alpha(1.0, 1.0), 0.0);
        assert_eq!(crossfade_leaving_alpha(2.0, 1.0), 0.0);
        assert_eq!(crossfade_duration_seconds("CrossFade_Faster"), 0.75);
    }

    #[test]
    fn append_song_background_after_last_beat() {
        let temp = tempfile::NamedTempFile::new().expect("temp file");
        let mut song = Song::default();
        song.background = "static.png".to_owned();
        song.charts.push(Chart {
            notes: [(48, vec![])].into_iter().collect(),
            ..Chart::default()
        });
        let mut layer = vec![BgChange {
            start_beat: 0.0,
            file1: "mov.avi".to_owned(),
            ..BgChange::default()
        }];
        tidy_layer_one(&mut layer, &song, Some(temp.path()));
        assert!(layer.iter().any(|change| {
            (change.start_beat - 1.0).abs() < 1e-6
                && change.file1 == "static.png"
                && change.effect == "Centered"
        }));
    }

    #[test]
    fn missing_change_uses_only_an_existing_background_graphic() {
        let dir = tempfile::tempdir().expect("temp dir");
        let graphic = dir.path().join("csbg.png");
        std::fs::write(&graphic, b"png").expect("graphic");
        let movie = dir.path().join("csbg.mp4");
        assert_eq!(
            existing_background_graphic(Some(graphic.as_path())),
            Some(graphic.as_path())
        );
        assert!(existing_background_graphic(Some(movie.as_path())).is_none());
        assert!(existing_background_graphic(None).is_none());
    }

    #[test]
    fn media_time_modes() {
        let changes = vec![
            BgChange {
                start_beat: 0.0,
                file1: "a".to_owned(),
                rate: 1.0,
                effect: "StretchNormal".to_owned(),
                ..BgChange::default()
            },
            BgChange {
                start_beat: 4.0,
                file1: "b".to_owned(),
                rate: 2.0,
                effect: "StretchNoLoop".to_owned(),
                ..BgChange::default()
            },
        ];
        let seconds = |beat: f64| beat;
        let continuous = media_time_for_change(&changes, 0, 2.0, &seconds, true, None, 0.0, 1.0, 0.0);
        assert!((continuous - 2.0).abs() < 1e-6);
        let with_leading_still = media_time_for_change(
            &[
                BgChange {
                    start_beat: -10_000.0,
                    file1: "__song_background".to_owned(),
                    ..BgChange::default()
                },
                BgChange {
                    start_beat: 0.130,
                    file1: "Bonkumiru.mp4".to_owned(),
                    ..BgChange::default()
                },
            ],
            1,
            1.0,
            &seconds,
            true,
            Some(124.0),
            0.0,
            1.0,
            0.0,
        );
        assert!((with_leading_still - 0.870).abs() < 1e-6);
        let noloop = media_time_for_change(&changes, 1, 5.0, &seconds, true, Some(10.0), 0.0, 1.0, 0.0);
        assert!((noloop - 2.0).abs() < 1e-6);
        let rewind = media_time_for_change(
            &[BgChange {
                start_beat: 0.0,
                file1: "v".to_owned(),
                rate: 1.0,
                effect: "StretchRewind".to_owned(),
                ..BgChange::default()
            }],
            0,
            7.0,
            &seconds,
            true,
            Some(3.0),
            0.0,
            1.0,
            0.0,
        );
        assert!((rewind - 1.0).abs() < 1e-6);
    }

    #[test]
    fn movie_that_starts_before_beat_zero_keeps_its_lead_in() {
        // #OFFSET:-0.462 and 145 BPM put beat -1.700 at song time -0.241s.
        // Played through, the movie is that far in by song second 0, and
        // 1.7 beats (0.703s) in at beat 0. Treating the start as song second
        // 0 would show 0.462s there instead.
        let offset = -0.462;
        let bpm = 145.0;
        let seconds = |beat: f64| -offset + beat * 60.0 / bpm;
        let changes = [BgChange {
            start_beat: -1.7,
            file1: "aeiueobg.mp4".to_owned(),
            rate: 1.0,
            effect: "StretchNoLoop".to_owned(),
            ..BgChange::default()
        }];
        let at_beat_zero =
            media_time_for_change(&changes, 0, 0.0, seconds, true, Some(91.115), 0.0, 1.0, 0.0);
        let lead_in = -seconds(-1.7);
        assert!((lead_in - 0.241448275862069).abs() < 1e-9);
        assert!((at_beat_zero - (seconds(0.0) + lead_in)).abs() < 1e-9);
        assert!((at_beat_zero - 1.7 * 60.0 / bpm).abs() < 1e-9);
    }

    #[test]
    fn rewound_movie_starts_one_source_frame_behind_the_beat() {
        // #OFFSET:-0.178, 178 BPM, movie at beat -6.700, 24000/1001 fps.
        // At beat 0 the beat clock is 2.258s into the file. Etterna's
        // position(0) rewind holds the picture back one source frame.
        let offset = -0.178;
        let bpm = 178.0;
        let seconds = |beat: f64| -offset + beat * 60.0 / bpm;
        let delay = 1001.0 / 24000.0;
        let changes = [BgChange {
            start_beat: -6.7,
            file1: "cccbg.mp4".to_owned(),
            rate: 1.0,
            effect: "StretchNoLoop".to_owned(),
            ..BgChange::default()
        }];
        let at_beat_zero =
            media_time_for_change(&changes, 0, 0.0, seconds, true, Some(98.974), delay, 1.0, 0.0);
        let expected = seconds(0.0) - seconds(-6.7) - delay;
        assert!((expected - 2.216718632958802).abs() < 1e-9);
        assert!((at_beat_zero - expected).abs() < 1e-9);

        let rewind = media_time_for_change(
            &[BgChange {
                start_beat: 0.0,
                file1: "v".to_owned(),
                rate: 1.0,
                effect: "StretchRewind".to_owned(),
                ..BgChange::default()
            }],
            0,
            7.0,
            |beat| beat,
            true,
            Some(3.0),
            0.1,
            1.0,
            0.0,
        );
        assert!((rewind - 0.9).abs() < 1e-9);

        let continuous = media_time_for_change(
            &[BgChange {
                start_beat: 0.0,
                file1: "a".to_owned(),
                rate: 1.0,
                effect: "StretchNormal".to_owned(),
                ..BgChange::default()
            }],
            0,
            2.0,
            |beat| beat,
            true,
            None,
            0.5,
            1.0,
            0.0,
        );
        assert!((continuous - 2.0).abs() < 1e-9);

        let clamped = media_time_for_change(
            &[BgChange {
                start_beat: 0.0,
                file1: "v".to_owned(),
                rate: 1.0,
                effect: "StretchNoLoop".to_owned(),
                ..BgChange::default()
            }],
            0,
            0.05,
            |beat| beat,
            true,
            None,
            0.1,
            1.0,
            0.0,
        );
        assert_eq!(clamped, 0.0);
    }

    #[test]
    fn etterna_movie_clock_follows_the_music_kick_back() {
        // #OFFSET:-0.282, 204 BPM, StretchNoLoop movie at beat -5.
        // Measured cut: the game shows movie time 85.669s at song time 84.51s,
        // which is 1× the music since the movie started.
        let offset = -0.282;
        let bpm = 204.0;
        let seconds = |beat: f64| -offset + beat * 60.0 / bpm;
        let delay = 1001.0 / 24000.0;
        let speed = movie_clock_speed(0.0);
        let changes = [BgChange {
            start_beat: -5.0,
            file1: "kbbg.mp4".to_owned(),
            rate: 1.0,
            effect: "StretchNoLoop".to_owned(),
            ..BgChange::default()
        }];
        let song_seconds = 84.514;
        let beat = (song_seconds + offset) * bpm / 60.0;
        assert!((seconds(beat) - song_seconds).abs() < 1e-9);
        let at_cut = media_time_for_change(
            &changes,
            0,
            beat,
            seconds,
            true,
            Some(92.05),
            delay,
            speed,
            0.0,
        );
        assert!((at_cut - 85.669).abs() < 0.05);

        let beat_at_song_zero = offset * bpm / 60.0;
        let at_song_zero = media_time_for_change(
            &changes,
            0,
            beat_at_song_zero,
            seconds,
            true,
            Some(92.05),
            delay,
            speed,
            0.0,
        );
        assert!((at_song_zero - (1.189 - 0.0417)).abs() < 0.05);

        let picture = media_time_for_change(
            &changes,
            0,
            beat,
            seconds,
            false,
            Some(92.05),
            delay,
            1.5,
            0.0,
        );
        let picture_at_chart_rate = media_time_for_change(
            &changes,
            0,
            beat,
            seconds,
            false,
            Some(92.05),
            delay,
            1.0,
            0.0,
        );
        assert!((picture - picture_at_chart_rate).abs() < 1e-9);
    }

    #[test]
    fn etterna_movie_rewind_skips_the_negative_dts_keyframe_ccc() {
        // #OFFSET:-0.178, 178 BPM, StretchNoLoop movie at beat -6.700.
        // cccbg.mp4's first keyframe has dts -7507, so Etterna's position(0)
        // seek lands on the next keyframe, 1.7935s into the file, and then
        // treats that frame as time 0. At song 87.97s the game shows 91.80s.
        let offset = -0.178;
        let bpm = 178.0;
        let seconds = |beat: f64| -offset + beat * 60.0 / bpm;
        let delay = 1.0 / 23.976;
        let skip = 1.7935;
        let changes = [BgChange {
            start_beat: -6.7,
            file1: "cccbg.mp4".to_owned(),
            rate: 1.0,
            effect: "StretchNoLoop".to_owned(),
            ..BgChange::default()
        }];
        let song_seconds = 87.97;
        let beat = (song_seconds + offset) * bpm / 60.0;
        let shown = media_time_for_change(
            &changes,
            0,
            beat,
            seconds,
            true,
            Some(98.974),
            delay,
            1.0,
            skip,
        );
        assert!((shown - 91.80).abs() < 0.05);
    }

    #[test]
    fn rewind_movie_loops_from_the_seek_landing() {
        let changes = [BgChange {
            start_beat: 0.0,
            file1: "v".to_owned(),
            rate: 1.0,
            effect: "StretchRewind".to_owned(),
            ..BgChange::default()
        }];
        let at_start = media_time_for_change(
            &changes, 0, 0.0, |beat| beat, true, Some(4.0), 0.0, 1.0, 1.0,
        );
        assert!((at_start - 1.0).abs() < 1e-9);
        let later = media_time_for_change(
            &changes, 0, 5.0, |beat| beat, true, Some(4.0), 0.0, 1.0, 1.0,
        );
        assert!((later - 3.0).abs() < 1e-9);
        let stuck = media_time_for_change(
            &changes, 0, 5.0, |beat| beat, true, Some(1.0), 0.0, 1.0, 1.0,
        );
        assert!((stuck - 1.0).abs() < 1e-9);
    }

    #[test]
    fn continuous_movie_seeks_only_after_the_first_pass() {
        let changes = [BgChange {
            start_beat: 0.0,
            file1: "a".to_owned(),
            rate: 1.0,
            effect: "StretchNormal".to_owned(),
            ..BgChange::default()
        }];
        let first = media_time_for_change(
            &changes, 0, 3.0, |beat| beat, true, Some(10.0), 0.0, 1.0, 2.0,
        );
        assert!((first - 3.0).abs() < 1e-9);
        let second = media_time_for_change(
            &changes, 0, 12.0, |beat| beat, true, Some(10.0), 0.0, 1.0, 2.0,
        );
        assert!((second - 4.0).abs() < 1e-9);
        let boundary = media_time_for_change(
            &changes, 0, 10.0, |beat| beat, true, Some(10.0), 0.0, 1.0, 2.0,
        );
        assert!((boundary - 2.0).abs() < 1e-9);
    }

    #[test]
    fn movie_clock_speed_is_one_plus_trim() {
        assert!((movie_clock_speed(0.0) - 1.0).abs() < 1e-12);
        assert!((movie_clock_speed(1.0) - 1.01).abs() < 1e-9);
        assert!((movie_clock_speed(f64::NAN) - 1.0).abs() < 1e-12);
        assert!((movie_clock_speed(9.0) - 1.05).abs() < 1e-9);
    }
}
