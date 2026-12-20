// SPDX-License-Identifier: GPL-3.0-or-later

//! Judgement graphics loaded from a `Judgements` folder, one pack per subfolder.
//!
//! Each pack holds a sheet whose file name carries the grid, such as
//! `Judgment Normal 1x6.png` or `... 2x6 doubleres.png`. Columns are frames
//! across, rows are the six judgments from Marvelous at the top to Miss at
//! the bottom. A 2-wide sheet keeps a second image on every row.

use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use eframe::egui::{self, Color32, Context, Pos2, Rect, TextureHandle, Vec2};
use serde::{Deserialize, Serialize};

use crate::bundled_assets::judgement_search_roots;

pub const DEFAULT_PACK: &str = "Default";
pub const JUDGEMENT_LABELS: [&str; 6] = [
    "Marvelous",
    "Perfect",
    "Great",
    "Good",
    "Bad",
    "Miss",
];
pub const DEFAULT_JUDGEMENT_COMMAND: &str = r#"shadowlength,0;diffusealpha,1;zoom,1.1;linear,0.05;zoom,1;sleep,0.8;smooth,0.1;zoomy,0.5;zoomx,2;diffusealpha,0;glowblink;effectperiod,0.05;effectcolor1,color("1,1,1,0");effectcolor2,color("1,1,1,0.25")"#;
const STATIC_HOLD: Duration = Duration::from_millis(420);
const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "bmp", "gif"];

/// Options → Judgement Graphics.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct JudgementGraphicsOptions {
    /// Folder name inside `Judgements`. `Default` is the shipped pack.
    pub pack: String,
    /// Row on the sheet. 0 is Marvelous.
    pub row: u8,
    /// Column on the sheet. 0 is the first image on that row.
    pub column: u8,
    /// Drawn opacity, as a percent. 100 is fully opaque.
    pub opacity: u8,
    /// Horizontal shift from the usual judgement spot, in pixels.
    pub offset_x: f32,
    /// Vertical shift from the usual judgement spot, in pixels.
    pub offset_y: f32,
    /// Etterna `JudgmentW1Command`-style actor commands.
    pub command: String,
}

impl Default for JudgementGraphicsOptions {
    fn default() -> Self {
        Self {
            pack: DEFAULT_PACK.to_owned(),
            row: 0,
            column: 0,
            opacity: 100,
            offset_x: 0.0,
            offset_y: 0.0,
            command: DEFAULT_JUDGEMENT_COMMAND.to_owned(),
        }
    }
}

impl JudgementGraphicsOptions {
    pub fn sanitized(mut self) -> Self {
        if self.pack.trim().is_empty() {
            self.pack = DEFAULT_PACK.to_owned();
        }
        self.row = self.row.min(5);
        self.column = self.column.min(7);
        self.opacity = self.opacity.min(100);
        if !self.offset_x.is_finite() {
            self.offset_x = 0.0;
        }
        if !self.offset_y.is_finite() {
            self.offset_y = 0.0;
        }
        self.offset_x = self.offset_x.clamp(-400.0, 400.0);
        self.offset_y = self.offset_y.clamp(-400.0, 400.0);
        self
    }

    pub fn hold_duration(&self) -> Duration {
        command_duration(&self.command)
    }
}

/// One loaded judgement sheet.
pub struct JudgementGraphic {
    texture: TextureHandle,
    columns: usize,
    rows: usize,
    cell: Vec2,
    texel: Vec2,
}

impl JudgementGraphic {
    pub fn columns(&self) -> usize {
        self.columns
    }

    pub fn rows(&self) -> usize {
        self.rows
    }

    fn load(ctx: &Context, name: &str, path: &Path, columns: usize, rows: usize) -> Option<Self> {
        let image = image::open(path).ok()?.into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        if size[0] == 0 || size[1] == 0 || columns == 0 || rows == 0 {
            return None;
        }
        let pixels = image.into_raw();
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
        let texture = ctx.load_texture(
            name,
            color_image,
            egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
        );
        Some(Self {
            texture,
            columns,
            rows,
            cell: Vec2::new(
                size[0] as f32 / columns as f32,
                size[1] as f32 / rows as f32,
            ),
            texel: Vec2::new(1.0 / size[0] as f32, 1.0 / size[1] as f32),
        })
    }

    fn uv(&self, column: usize, row: usize) -> Rect {
        let column = column.min(self.columns.saturating_sub(1));
        let row = row.min(self.rows.saturating_sub(1));
        let cell_width = 1.0 / self.columns as f32;
        let cell_height = 1.0 / self.rows as f32;
        let inset_x = self.texel.x * 0.5;
        let inset_y = self.texel.y * 0.5;
        Rect::from_min_max(
            Pos2::new(
                column as f32 * cell_width + inset_x,
                row as f32 * cell_height + inset_y,
            ),
            Pos2::new(
                (column + 1) as f32 * cell_width - inset_x,
                (row + 1) as f32 * cell_height - inset_y,
            ),
        )
    }

    /// Draw one cell. `width` is the unzoomed width; height follows the cell.
    pub fn paint(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        width: f32,
        options: &JudgementGraphicsOptions,
        elapsed: f32,
    ) {
        let pose = pose_at(&options.command, elapsed, elapsed);
        if !pose.visible {
            return;
        }
        let opacity = f32::from(options.opacity.min(100)) / 100.0;
        let alpha = (pose.color[3] * opacity).clamp(0.0, 1.0);
        if alpha <= 0.01 {
            return;
        }
        let column = usize::from(options.column).min(self.columns.saturating_sub(1));
        let row = usize::from(options.row).min(self.rows.saturating_sub(1));
        let aspect = if self.cell.x > 0.0 {
            self.cell.y / self.cell.x
        } else {
            0.19
        };
        let size = Vec2::new(width * pose.zoom_x, width * aspect * pose.zoom_y);
        let center = Pos2::new(
            center.x + options.offset_x + pose.x,
            center.y + options.offset_y + pose.y,
        );
        let color = [
            pose.color[0],
            pose.color[1],
            pose.color[2],
            alpha,
        ];
        if pose.shadow > 0.05 {
            let shadow_center = Pos2::new(center.x + pose.shadow, center.y + pose.shadow);
            paint_cell(
                painter,
                &self.texture,
                self.uv(column, row),
                shadow_center,
                size,
                pose.rotation_degrees,
                Color32::from_rgba_unmultiplied(0, 0, 0, (alpha * 90.0) as u8),
            );
        }
        paint_cell(
            painter,
            &self.texture,
            self.uv(column, row),
            center,
            size,
            pose.rotation_degrees,
            tint(color),
        );
        let glow_alpha = (pose.glow[3] * opacity).clamp(0.0, 1.0);
        if glow_alpha > 0.0001 {
            paint_cell(
                painter,
                &self.texture,
                self.uv(column, row),
                center,
                size,
                pose.rotation_degrees,
                tint([pose.glow[0], pose.glow[1], pose.glow[2], glow_alpha]),
            );
        }
    }

    pub fn preview(&self, ui: &mut egui::Ui, row: u8, column: u8, max_width: f32) {
        let column = usize::from(column).min(self.columns.saturating_sub(1));
        let row = usize::from(row).min(self.rows.saturating_sub(1));
        let aspect = if self.cell.x > 0.0 {
            self.cell.y / self.cell.x
        } else {
            0.19
        };
        let width = max_width.max(32.0);
        let height = (width * aspect).clamp(12.0, 96.0);
        let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), egui::Sense::hover());
        paint_cell(
            ui.painter(),
            &self.texture,
            self.uv(column, row),
            rect.center(),
            Vec2::new(width, height),
            0.0,
            Color32::WHITE,
        );
    }
}

/// Packs found under the `Judgements` search roots, Default first.
pub fn judgement_pack_names() -> Vec<String> {
    let mut names = Vec::new();
    for root in judgement_search_roots() {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            if find_sheet(&path).is_none() {
                continue;
            }
            let name = display_pack_name(&entry.file_name().to_string_lossy());
            if !names
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(&name))
            {
                names.push(name);
            }
        }
        if !names.is_empty() {
            break;
        }
    }
    names.sort_by(|left, right| {
        let left_default = left.eq_ignore_ascii_case(DEFAULT_PACK);
        let right_default = right.eq_ignore_ascii_case(DEFAULT_PACK);
        right_default
            .cmp(&left_default)
            .then_with(|| left.to_ascii_lowercase().cmp(&right.to_ascii_lowercase()))
    });
    names
}

pub fn resolve_pack_name(requested: &str) -> String {
    resolve_pack_name_from(&judgement_pack_names(), requested)
}

/// Pick `requested` from an already scanned pack list, or the default pack.
pub fn resolve_pack_name_from(names: &[String], requested: &str) -> String {
    names
        .iter()
        .find(|name| name.eq_ignore_ascii_case(requested))
        .cloned()
        .or_else(|| {
            names
                .iter()
                .find(|name| name.eq_ignore_ascii_case(DEFAULT_PACK))
                .cloned()
        })
        .or_else(|| names.first().cloned())
        .unwrap_or_else(|| DEFAULT_PACK.to_owned())
}

pub fn load_judgement_graphic(
    ctx: &Context,
    pack: &str,
    fallback: Option<&Path>,
) -> Option<JudgementGraphic> {
    let resolved = resolve_pack_name(pack);
    if let Some(path) = find_pack_dir(&resolved).and_then(|dir| find_sheet(&dir)) {
        if let Some((columns, rows)) = parse_sheet_grid(
            path.file_name()
                .and_then(|name| name.to_str())
                .unwrap_or_default(),
        ) {
            if let Some(graphic) = JudgementGraphic::load(
                ctx,
                &format!("judgement-pack-{resolved}"),
                &path,
                columns,
                rows,
            ) {
                return Some(graphic);
            }
        }
    }
    let fallback = fallback?;
    JudgementGraphic::load(ctx, "ddream-judgement", fallback, 1, 6)
}

fn display_pack_name(folder: &str) -> String {
    if folder.eq_ignore_ascii_case("default") {
        DEFAULT_PACK.to_owned()
    } else {
        folder.to_owned()
    }
}

fn find_pack_dir(pack: &str) -> Option<PathBuf> {
    for root in judgement_search_roots() {
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let folder = entry.file_name().to_string_lossy().into_owned();
            if display_pack_name(&folder).eq_ignore_ascii_case(pack)
                || folder.eq_ignore_ascii_case(pack)
            {
                return Some(path);
            }
        }
    }
    None
}

fn find_sheet(dir: &Path) -> Option<PathBuf> {
    let mut sheets = Vec::new();
    let entries = fs::read_dir(dir).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = path
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default();
        let extension = path
            .extension()
            .and_then(|extension| extension.to_str())
            .unwrap_or_default()
            .to_ascii_lowercase();
        if !IMAGE_EXTENSIONS.contains(&extension.as_str()) {
            continue;
        }
        if parse_sheet_grid(name).is_some() {
            sheets.push(path);
        }
    }
    sheets.sort();
    sheets.into_iter().next()
}

/// `1x6` is one column and six rows. `2x6` is two images on every row.
pub fn parse_sheet_grid(filename: &str) -> Option<(usize, usize)> {
    let lower = filename.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut index = 0;
    while index < bytes.len() {
        if !bytes[index].is_ascii_digit() {
            index += 1;
            continue;
        }
        let start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        let columns: usize = lower[start..index].parse().ok()?;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        if index >= bytes.len() || bytes[index] != b'x' {
            continue;
        }
        index += 1;
        while index < bytes.len() && bytes[index].is_ascii_whitespace() {
            index += 1;
        }
        let rows_start = index;
        while index < bytes.len() && bytes[index].is_ascii_digit() {
            index += 1;
        }
        if rows_start == index {
            continue;
        }
        let rows: usize = lower[rows_start..index].parse().ok()?;
        if columns > 0 && rows > 0 {
            return Some((columns, rows));
        }
    }
    None
}

/// How long a judgement stays on screen for this command.
pub fn command_duration(command: &str) -> Duration {
    if command.trim().is_empty() {
        return STATIC_HOLD;
    }
    let mut seconds = 0.0_f32;
    for piece in split_top(command, ';') {
        let mut args = split_top(&piece, ',');
        if args.is_empty() {
            continue;
        }
        let name = args.remove(0).to_ascii_lowercase();
        if matches!(
            name.as_str(),
            "linear" | "smooth" | "decelerate" | "accelerate" | "sleep"
        ) {
            seconds += args
                .first()
                .and_then(|value| parse_f32(value))
                .unwrap_or(0.0)
                .max(0.0);
        }
    }
    if seconds <= 0.0 {
        STATIC_HOLD
    } else {
        Duration::from_secs_f32(seconds)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct JudgementPose {
    pub visible: bool,
    pub color: [f32; 4],
    pub zoom_x: f32,
    pub zoom_y: f32,
    pub x: f32,
    pub y: f32,
    pub rotation_degrees: f32,
    /// Etterna glow overlay: RGB plus alpha. Alpha 0 hides the glow pass.
    pub glow: [f32; 4],
    pub shadow: f32,
}

impl JudgementPose {
    fn baseline() -> Self {
        Self {
            visible: true,
            color: [1.0, 1.0, 1.0, 1.0],
            zoom_x: 1.0,
            zoom_y: 1.0,
            x: 0.0,
            y: 0.0,
            rotation_degrees: 0.0,
            glow: [1.0, 1.0, 1.0, 0.0],
            shadow: 0.0,
        }
    }
}

/// Actor state after playing `command` for `elapsed` seconds.
pub fn pose_at(command: &str, elapsed: f32, phase: f32) -> JudgementPose {
    if command.trim().is_empty() {
        return JudgementPose::baseline();
    }
    let mut state = JudgementPose::baseline();
    let mut effects = Effects::default();
    let mut segments: Vec<Segment> = Vec::new();
    let mut open: Option<Segment> = None;

    for piece in split_top(command, ';') {
        let mut args = split_top(&piece, ',');
        if args.is_empty() {
            continue;
        }
        let name = args.remove(0).to_ascii_lowercase();
        match name.as_str() {
            "linear" | "smooth" | "decelerate" | "accelerate" | "sleep" => {
                if let Some(segment) = open.take() {
                    segments.push(segment);
                }
                let ease = match name.as_str() {
                    "smooth" => Ease::Smooth,
                    "decelerate" => Ease::Decelerate,
                    "accelerate" => Ease::Accelerate,
                    "sleep" => Ease::Sleep,
                    _ => Ease::Linear,
                };
                open = Some(Segment {
                    duration: args
                        .first()
                        .and_then(|value| parse_f32(value))
                        .unwrap_or(0.0),
                    ease,
                    targets: Targets::default(),
                });
            }
            "diffuse" => {
                if let Some(color) = parse_diffuse(&args) {
                    assign(&mut state, &mut open, |targets| targets.color = Some(color));
                }
            }
            "diffusealpha" => {
                if let Some(alpha) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| targets.alpha = Some(alpha));
                }
            }
            "zoom" => {
                if let Some(zoom) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| {
                        targets.zoom_x = Some(zoom);
                        targets.zoom_y = Some(zoom);
                    });
                }
            }
            "zoomx" => {
                if let Some(zoom) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| targets.zoom_x = Some(zoom));
                }
            }
            "zoomy" => {
                if let Some(zoom) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| targets.zoom_y = Some(zoom));
                }
            }
            "x" => {
                if let Some(value) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| targets.x = Some(value));
                }
            }
            "y" => {
                if let Some(value) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| targets.y = Some(value));
                }
            }
            "addx" => {
                if let Some(value) = args.first().and_then(|value| parse_f32(value)) {
                    let next = state.x + value;
                    assign(&mut state, &mut open, |targets| targets.x = Some(next));
                }
            }
            "addy" => {
                if let Some(value) = args.first().and_then(|value| parse_f32(value)) {
                    let next = state.y + value;
                    assign(&mut state, &mut open, |targets| targets.y = Some(next));
                }
            }
            "rotationz" => {
                if let Some(rotation) = args.first().and_then(|value| parse_f32(value)) {
                    assign(&mut state, &mut open, |targets| {
                        targets.rotation = Some(rotation);
                    });
                }
            }
            "shadowlength" => {
                if let Some(length) = args.first().and_then(|value| parse_f32(value)) {
                    state.shadow = length.abs();
                }
            }
            "visible" => {
                state.visible = args.first().is_some_and(|value| is_true(value));
            }
            "glowblink" => {
                effects.glow = GlowEffect::Blink;
                effects.color1 = [1.0, 1.0, 1.0, 0.2];
                effects.color2 = [1.0, 1.0, 1.0, 0.8];
                effects.period = 1.0;
            }
            "glowshift" => {
                effects.glow = GlowEffect::Shift;
                effects.color1 = [1.0, 1.0, 1.0, 0.2];
                effects.color2 = [1.0, 1.0, 1.0, 0.8];
                effects.period = 1.0;
            }
            "stopeffect" => effects.glow = GlowEffect::None,
            "effectcolor1" => {
                if let Some(color) = args.first().and_then(|value| parse_color(value)) {
                    effects.color1 = color;
                }
            }
            "effectcolor2" => {
                if let Some(color) = args.first().and_then(|value| parse_color(value)) {
                    effects.color2 = color;
                }
            }
            "effectperiod" => {
                if let Some(period) = args.first().and_then(|value| parse_f32(value)) {
                    effects.period = period.max(0.001);
                }
            }
            _ => {}
        }
    }
    if let Some(segment) = open.take() {
        segments.push(segment);
    }

    let mut time = 0.0_f32;
    for segment in &segments {
        let duration = segment.duration.max(0.0);
        let end = time + duration;
        if elapsed >= end || duration <= f32::EPSILON {
            apply_targets(&mut state, &segment.targets, 1.0);
            time = end;
            continue;
        }
        let mut amount = ((elapsed - time) / duration).clamp(0.0, 1.0);
        amount = match segment.ease {
            Ease::Linear | Ease::Sleep => amount,
            Ease::Smooth => 0.5 - 0.5 * (amount * std::f32::consts::PI).cos(),
            Ease::Decelerate => 1.0 - (1.0 - amount).powi(2),
            Ease::Accelerate => amount * amount,
        };
        if segment.ease != Ease::Sleep {
            apply_targets(&mut state, &segment.targets, amount);
        }
        break;
    }

    if effects.glow != GlowEffect::None {
        state.glow = glow_at(&effects, phase);
        state.glow[3] *= state.color[3];
    }

    state.visible = state.visible && state.color[3] > 0.01;
    state
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Ease {
    Linear,
    Smooth,
    Decelerate,
    Accelerate,
    Sleep,
}

#[derive(Clone, Copy, Default)]
struct Targets {
    color: Option<[f32; 4]>,
    alpha: Option<f32>,
    zoom_x: Option<f32>,
    zoom_y: Option<f32>,
    x: Option<f32>,
    y: Option<f32>,
    rotation: Option<f32>,
}

struct Segment {
    duration: f32,
    ease: Ease,
    targets: Targets,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum GlowEffect {
    None,
    Blink,
    Shift,
}

struct Effects {
    glow: GlowEffect,
    color1: [f32; 4],
    color2: [f32; 4],
    period: f32,
}

impl Default for Effects {
    fn default() -> Self {
        Self {
            glow: GlowEffect::None,
            color1: [1.0, 1.0, 1.0, 1.0],
            color2: [1.0, 1.0, 1.0, 1.0],
            period: 1.0,
        }
    }
}

/// Glow color at `phase` seconds, matching Etterna glowblink / glowshift.
fn glow_at(effects: &Effects, phase: f32) -> [f32; 4] {
    let period = effects.period.max(0.001);
    let percent = (phase.rem_euclid(period) / period).clamp(0.0, 1.0);
    match effects.glow {
        GlowEffect::None => [1.0, 1.0, 1.0, 0.0],
        GlowEffect::Blink => {
            if percent > 0.5 {
                effects.color1
            } else {
                effects.color2
            }
        }
        GlowEffect::Shift => {
            let between =
                ((percent + 0.25) * std::f32::consts::TAU).sin() * 0.5 + 0.5;
            [
                effects.color1[0] * between + effects.color2[0] * (1.0 - between),
                effects.color1[1] * between + effects.color2[1] * (1.0 - between),
                effects.color1[2] * between + effects.color2[2] * (1.0 - between),
                effects.color1[3] * between + effects.color2[3] * (1.0 - between),
            ]
        }
    }
}

fn assign(state: &mut JudgementPose, open: &mut Option<Segment>, set: impl FnOnce(&mut Targets)) {
    if let Some(segment) = open.as_mut() {
        set(&mut segment.targets);
        return;
    }
    let mut targets = Targets::default();
    set(&mut targets);
    apply_targets(state, &targets, 1.0);
}

fn apply_targets(state: &mut JudgementPose, targets: &Targets, amount: f32) {
    if let Some(color) = targets.color {
        for (channel, target) in state.color.iter_mut().zip(color) {
            *channel = lerp(*channel, target, amount);
        }
    }
    if let Some(alpha) = targets.alpha {
        state.color[3] = lerp(state.color[3], alpha, amount);
    }
    if let Some(zoom) = targets.zoom_x {
        state.zoom_x = lerp(state.zoom_x, zoom, amount);
    }
    if let Some(zoom) = targets.zoom_y {
        state.zoom_y = lerp(state.zoom_y, zoom, amount);
    }
    if let Some(x) = targets.x {
        state.x = lerp(state.x, x, amount);
    }
    if let Some(y) = targets.y {
        state.y = lerp(state.y, y, amount);
    }
    if let Some(rotation) = targets.rotation {
        state.rotation_degrees = lerp(state.rotation_degrees, rotation, amount);
    }
}

fn lerp(from: f32, to: f32, amount: f32) -> f32 {
    from + (to - from) * amount
}

fn tint(color: [f32; 4]) -> Color32 {
    Color32::from_rgba_unmultiplied(
        (color[0].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[1].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[2].clamp(0.0, 1.0) * 255.0).round() as u8,
        (color[3].clamp(0.0, 1.0) * 255.0).round() as u8,
    )
}

fn paint_cell(
    painter: &egui::Painter,
    texture: &TextureHandle,
    uv: Rect,
    center: Pos2,
    size: Vec2,
    rotation_degrees: f32,
    tint: Color32,
) {
    let rotation = rotation_degrees.to_radians();
    let (sin, cos) = rotation.sin_cos();
    let rotate = |point: Vec2| {
        Pos2::new(
            center.x + point.x * cos - point.y * sin,
            center.y + point.x * sin + point.y * cos,
        )
    };
    let half = size * 0.5;
    let positions = [
        rotate(Vec2::new(-half.x, -half.y)),
        rotate(Vec2::new(half.x, -half.y)),
        rotate(Vec2::new(half.x, half.y)),
        rotate(Vec2::new(-half.x, half.y)),
    ];
    let uvs = [
        uv.left_top(),
        uv.right_top(),
        uv.right_bottom(),
        uv.left_bottom(),
    ];
    let mut mesh = egui::Mesh::with_texture(texture.id());
    for (position, uv) in positions.into_iter().zip(uvs) {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: position,
            uv,
            color: tint,
        });
    }
    mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
    painter.add(egui::Shape::mesh(mesh));
}

fn is_true(value: &str) -> bool {
    let value = unquote(value);
    value.eq_ignore_ascii_case("true") || value == "1"
}

fn parse_diffuse(args: &[String]) -> Option<[f32; 4]> {
    if args.len() == 1 {
        return parse_color(&args[0]);
    }
    let numbers: Vec<f32> = args.iter().filter_map(|value| parse_f32(value)).collect();
    match numbers.as_slice() {
        [r, g, b, a] => Some([*r, *g, *b, *a]),
        [r, g, b] => Some([*r, *g, *b, 1.0]),
        _ => None,
    }
}

fn parse_color(value: &str) -> Option<[f32; 4]> {
    let value = unquote(value);
    let inner = value
        .strip_prefix("color(")
        .and_then(|rest| rest.strip_suffix(')'))
        .unwrap_or(value);
    let inner = unquote(inner);
    let numbers: Vec<f32> = inner
        .split(',')
        .filter_map(|part| part.trim().parse::<f32>().ok())
        .collect();
    match numbers.as_slice() {
        [r, g, b, a] => Some([*r, *g, *b, *a]),
        [r, g, b] => Some([*r, *g, *b, 1.0]),
        _ => None,
    }
}

fn parse_f32(value: &str) -> Option<f32> {
    unquote(value).parse::<f32>().ok()
}

fn unquote(value: &str) -> &str {
    value.trim().trim_matches('"').trim_matches('\'').trim()
}

fn split_top(input: &str, separator: char) -> Vec<String> {
    let mut parts = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut depth = 0_i32;
    for character in input.chars() {
        if let Some(mark) = quote {
            current.push(character);
            if character == mark {
                quote = None;
            }
            continue;
        }
        match character {
            '"' | '\'' => {
                quote = Some(character);
                current.push(character);
            }
            '(' => {
                depth += 1;
                current.push(character);
            }
            ')' => {
                depth = depth.saturating_sub(1);
                current.push(character);
            }
            found if found == separator && depth == 0 => {
                let trimmed = current.trim();
                if !trimmed.is_empty() {
                    parts.push(trimmed.to_owned());
                }
                current.clear();
            }
            _ => current.push(character),
        }
    }
    let trimmed = current.trim();
    if !trimmed.is_empty() {
        parts.push(trimmed.to_owned());
    }
    parts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_names_carry_columns_then_rows() {
        assert_eq!(parse_sheet_grid("Judgment Normal 1x6.png"), Some((1, 6)));
        assert_eq!(parse_sheet_grid("boom 1x6 (Doubleres).png"), Some((1, 6)));
        assert_eq!(
            parse_sheet_grid("765PRO LIVE THEATER STAGE 2x6 doubleres.png"),
            Some((2, 6))
        );
        assert_eq!(parse_sheet_grid("plain.png"), None);
    }

    #[test]
    fn shipped_packs_are_listed_with_default_first() {
        let names = judgement_pack_names();
        assert!(
            names.iter().any(|name| name == DEFAULT_PACK),
            "missing Default in {names:?}"
        );
        assert_eq!(names.first().map(String::as_str), Some(DEFAULT_PACK));
        assert!(names.iter().any(|name| name.eq_ignore_ascii_case("boom")));
        assert!(names
            .iter()
            .any(|name| name.to_ascii_lowercase().contains("765pro")));
    }

    #[test]
    fn resolve_pack_name_from_uses_the_given_list() {
        let names = vec!["Default".to_owned(), "boom".to_owned()];
        assert_eq!(resolve_pack_name_from(&names, "BOOM"), "boom");
        assert_eq!(resolve_pack_name_from(&names, "missing"), "Default");
        assert_eq!(resolve_pack_name_from(&[], "boom"), DEFAULT_PACK);
    }

    #[test]
    fn marvelous_command_zooms_then_fades() {
        let start = pose_at(DEFAULT_JUDGEMENT_COMMAND, 0.0, 0.0);
        assert!(start.visible);
        assert!((start.zoom_x - 1.1).abs() < 1e-4);
        let settled = pose_at(DEFAULT_JUDGEMENT_COMMAND, 0.05, 0.05);
        assert!((settled.zoom_x - 1.0).abs() < 1e-3);
        let fading = pose_at(DEFAULT_JUDGEMENT_COMMAND, 0.90, 0.90);
        assert!(fading.visible);
        assert!(fading.zoom_x > 1.0);
        assert!(fading.zoom_y < 1.0);
        let gone = pose_at(DEFAULT_JUDGEMENT_COMMAND, 0.95, 0.95);
        assert!(!gone.visible);
        assert!((command_duration(DEFAULT_JUDGEMENT_COMMAND).as_secs_f32() - 0.95).abs() < 1e-4);
    }

    #[test]
    fn empty_command_keeps_the_old_hold() {
        assert_eq!(command_duration(""), STATIC_HOLD);
        assert!(pose_at("", 0.0, 0.0).visible);
    }

    #[test]
    fn glowblink_uses_effect_colors_and_period() {
        let start = pose_at(DEFAULT_JUDGEMENT_COMMAND, 0.0, 0.0);
        assert!((start.glow[3] - 0.25).abs() < 1e-4, "start glow {:?}", start.glow);
        let blinked = pose_at(DEFAULT_JUDGEMENT_COMMAND, 0.03, 0.03);
        assert!(blinked.glow[3] < 1e-4, "blinked glow {:?}", blinked.glow);
        let fading = pose_at(DEFAULT_JUDGEMENT_COMMAND, 0.875, 0.875);
        assert!(fading.color[3] < 1.0);
        assert!(fading.glow[3] < start.glow[3]);
        assert!((fading.glow[3] - 0.25 * fading.color[3]).abs() < 1e-3);
    }

    #[test]
    fn glowblink_defaults_match_etterna() {
        let start = pose_at("glowblink", 0.0, 0.0);
        assert!((start.glow[3] - 0.8).abs() < 1e-4);
        let later = pose_at("glowblink", 0.6, 0.6);
        assert!((later.glow[3] - 0.2).abs() < 1e-4);
    }
}
