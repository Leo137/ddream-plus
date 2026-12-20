// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use eframe::egui::{self, Color32, Context, Pos2, Rect, Vec2};

use crate::bundled_assets::{find_graphics_root, noteskin_search_roots};
use crate::etterna_noteskin::{
    default_noteskin_selections, EtternaNoteskin, HoldBodyDrawOptions,
};
use crate::judgement::{load_judgement_graphic, JudgementGraphic, JudgementGraphicsOptions};

struct SpriteSheet {
    texture: egui::TextureHandle,
    columns: usize,
    rows: usize,
    texel: Vec2,
}

impl SpriteSheet {
    fn load(
        ctx: &egui::Context,
        name: &str,
        path: &Path,
        columns: usize,
        rows: usize,
    ) -> anyhow::Result<Self> {
        let image = image::open(path)?.into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let pixels = image.into_raw();
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
        Ok(Self {
            texture: ctx.load_texture(
                name,
                color_image,
                egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
            ),
            columns,
            rows,
            texel: Vec2::new(1.0 / size[0].max(1) as f32, 1.0 / size[1].max(1) as f32),
        })
    }

    fn uv(&self, column: usize, row: usize) -> Rect {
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
}

pub struct DdreamAssets {
    root: Option<PathBuf>,
    noteskins: BTreeMap<String, String>,
    etterna_noteskin: RefCell<Option<EtternaNoteskin>>,
    judgement: Option<JudgementGraphic>,
    judgement_fallback: Option<PathBuf>,
    judgement_pack: String,
    combo_numbers: Option<SpriteSheet>,
    combo_label: Option<SpriteSheet>,
}

impl DdreamAssets {
    pub fn load(ctx: &egui::Context) -> Self {
        let roots = noteskin_search_roots();
        let graphics_root = find_graphics_root();
        let mut assets = Self {
            root: roots.first().cloned(),
            noteskins: default_noteskin_selections(),
            etterna_noteskin: RefCell::new(
                (!roots.is_empty()).then(|| EtternaNoteskin::new(roots)),
            ),
            judgement: None,
            judgement_fallback: None,
            judgement_pack: crate::judgement::DEFAULT_PACK.to_owned(),
            combo_numbers: None,
            combo_label: None,
        };
        let Some(root) = graphics_root else {
            assets.judgement = load_judgement_graphic(ctx, &assets.judgement_pack, None);
            return assets;
        };
        let common = root.join("common");
        assets.judgement_fallback = Some(common.join("judgement.png"));
        assets.judgement = load_judgement_graphic(
            ctx,
            &assets.judgement_pack,
            assets.judgement_fallback.as_deref(),
        );
        assets.combo_numbers = SpriteSheet::load(
            ctx,
            "ddream-combo-numbers",
            &common.join("combonumbers.png"),
            10,
            1,
        )
        .ok();
        assets.combo_label = SpriteSheet::load(
            ctx,
            "ddream-combo-label",
            &common.join("combolabel.png"),
            1,
            1,
        )
        .ok();
        assets
    }

    pub fn is_loaded(&self) -> bool {
        self.etterna_noteskin.borrow().is_some()
    }

    pub fn noteskin_names(&self, game: &str) -> Vec<String> {
        self.etterna_noteskin
            .borrow()
            .as_ref()
            .map(|skin| skin.skin_names(game))
            .unwrap_or_default()
    }

    pub fn set_noteskins(&mut self, noteskins: BTreeMap<String, String>) {
        if self.noteskins == noteskins {
            return;
        }
        self.noteskins = noteskins.clone();
        if let Some(renderer) = self.etterna_noteskin.get_mut().as_mut() {
            renderer.set_selections(noteskins);
        }
    }

    /// Options → Noteskins: freeze lift notes on their first animation frame.
    pub fn set_lift_animation_disabled(&mut self, disabled: bool) {
        if let Some(renderer) = self.etterna_noteskin.get_mut().as_mut() {
            renderer.set_lift_animation_disabled(disabled);
        }
    }

    /// Apply Options → Noteskins hold-body Start/StopDrawing offsets.
    pub fn set_hold_body_draw_options(&mut self, options: HoldBodyDrawOptions) {
        if let Some(renderer) = self.etterna_noteskin.get_mut().as_mut() {
            renderer.set_hold_body_draw_options(options);
        }
    }

    pub fn prepare_noteskin(&self, ctx: &Context, step_type: &str) -> bool {
        let _ = ctx;
        self.etterna_noteskin
            .borrow_mut()
            .as_mut()
            .is_some_and(|renderer| renderer.prepare(step_type))
    }

    pub fn set_noteskin_clock(&self, playing: bool, beat: f64, seconds: f64) {
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            skin.set_clock(playing, beat, seconds);
        }
    }

    pub fn begin_noteskin_batch(&self) {
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            skin.begin_batch();
        }
    }

    pub fn begin_noteskin_hold_batch(&self, enabled: bool) {
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            skin.begin_hold_batch(enabled);
        }
    }

    pub fn end_noteskin_hold_batch(&self, painter: &egui::Painter) {
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            skin.end_hold_batch(painter);
        }
    }

    pub fn flush_noteskin_batch(&self, painter: &egui::Painter) {
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            skin.flush_batch(painter);
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_note(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        lane: usize,
        lanes: usize,
        row: i64,
        mine: bool,
        lift: bool,
        opacity: u8,
    ) -> bool {
        let _ = lanes;
        self.etterna_noteskin.borrow().as_ref().is_some_and(|skin| {
            skin.paint_note(painter, center, size, lane, row, mine, lift, false, opacity)
        })
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_receptor(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        lane: usize,
        lanes: usize,
        animation_frame: usize,
        opacity: u8,
    ) {
        let _ = lanes;
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            skin.paint_receptor(painter, center, size, lane, animation_frame, opacity);
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_receptor_explosion(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        lane: usize,
        tap_age: Option<f32>,
        held_age: Option<f32>,
        mine_age: Option<f32>,
        holding: bool,
        rolling: bool,
        tap_opacity: u8,
        hold_opacity: u8,
    ) {
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            skin.paint_receptor_explosion(
                painter,
                center,
                size,
                lane,
                tap_age,
                held_age,
                mine_age,
                holding,
                rolling,
                tap_opacity,
                hold_opacity,
            );
        }
    }

    pub fn paint_receptor_glow(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        lane: usize,
        lanes: usize,
        opacity: u8,
    ) {
        let _ = (painter, center, size, lane, lanes, opacity);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_hold_body(
        &self,
        painter: &egui::Painter,
        center_x: f32,
        start_y: f32,
        end_y: f32,
        width: f32,
        lane: usize,
        lanes: usize,
        roll: bool,
        opacity: u8,
    ) -> bool {
        let _ = lanes;
        if let Some(skin) = self.etterna_noteskin.borrow().as_ref() {
            return skin.paint_hold_body(
                painter, center_x, start_y, end_y, width, lane, roll, opacity,
            );
        }
        false
    }

    /// Whether the current noteskin wants hold heads drawn at the hold *end*
    /// under reverse scroll (`FlipHeadAndTailWhenReverse=0` in metrics.ini).
    pub fn noteskin_hold_head_at_tail_when_reversed(&self, lane: usize) -> bool {
        self.etterna_noteskin
            .borrow()
            .as_ref()
            .is_some_and(|skin| skin.hold_head_at_tail_when_reversed(lane))
    }

    pub fn set_judgement_pack(&mut self, ctx: &Context, pack: &str) {
        if self.judgement_pack.eq_ignore_ascii_case(pack) && self.judgement.is_some() {
            return;
        }
        self.judgement_pack = pack.to_owned();
        self.judgement = load_judgement_graphic(ctx, pack, self.judgement_fallback.as_deref());
    }

    pub fn judgement_columns(&self) -> usize {
        self.judgement
            .as_ref()
            .map(JudgementGraphic::columns)
            .unwrap_or(1)
    }

    pub fn judgement_rows(&self) -> usize {
        self.judgement
            .as_ref()
            .map(JudgementGraphic::rows)
            .unwrap_or(6)
    }

    pub fn preview_judgement(&self, ui: &mut egui::Ui, row: u8, column: u8, max_width: f32) {
        if let Some(graphic) = &self.judgement {
            graphic.preview(ui, row, column, max_width);
        }
    }

    pub fn paint_judgement(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        width: f32,
        options: &JudgementGraphicsOptions,
        elapsed: f32,
    ) {
        let Some(graphic) = &self.judgement else {
            return;
        };
        graphic.paint(painter, center, width, options, elapsed);
    }

    pub fn paint_combo(&self, painter: &egui::Painter, center: Pos2, combo: u32, height: f32) {
        let Some(numbers) = &self.combo_numbers else {
            return;
        };
        let digits = combo.to_string();
        let digit_width = height * 0.82;
        let total_width = digit_width * digits.len() as f32;
        let left = center.x - total_width * 0.5;
        for (index, digit) in digits.chars().enumerate() {
            let column = digit.to_digit(10).unwrap_or_default() as usize;
            let digit_center = Pos2::new(left + (index as f32 + 0.5) * digit_width, center.y);
            paint_rotated(
                painter,
                numbers,
                digit_center,
                Vec2::new(digit_width, height),
                column,
                0,
                0.0,
                Color32::WHITE,
            );
        }
        if let Some(label) = &self.combo_label {
            paint_rotated(
                painter,
                label,
                Pos2::new(center.x, combo_label_y(center.y, height)),
                Vec2::new(height * 2.2, height * 0.35),
                0,
                0,
                0.0,
                Color32::WHITE,
            );
        }
    }
}

/// Combo caption sits under the digits, in both scroll directions.
pub(crate) fn combo_label_y(center_y: f32, height: f32) -> f32 {
    center_y + height * 0.72
}

pub(crate) struct RegularHoldLayout {
    pub body: Option<(f32, f32)>,
}

pub(crate) fn regular_hold_layout(start_y: f32, end_y: f32, tail_length: f32) -> RegularHoldLayout {
    let empty = RegularHoldLayout { body: None };
    let tail_length = tail_length.max(0.0);
    let (body_top, body_bottom) = if end_y >= start_y {
        (start_y, end_y - tail_length)
    } else {
        (end_y + tail_length, start_y)
    };
    if body_bottom - body_top < 1.0 {
        return empty;
    }
    RegularHoldLayout {
        body: Some((body_top, body_bottom)),
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_rotated(
    painter: &egui::Painter,
    sheet: &SpriteSheet,
    center: Pos2,
    size: Vec2,
    column: usize,
    row: usize,
    rotation: f32,
    tint: Color32,
) {
    let uv = sheet.uv(
        column.min(sheet.columns.saturating_sub(1)),
        row.min(sheet.rows.saturating_sub(1)),
    );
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
    let mut mesh = egui::Mesh::with_texture(sheet.texture.id());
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

pub(crate) fn quantization_for_row(row: i64) -> u16 {
    let row = row.rem_euclid(48);
    if row == 0 {
        4
    } else if row % 24 == 0 {
        8
    } else if row % 16 == 0 {
        12
    } else if row % 12 == 0 {
        16
    } else if row % 8 == 0 {
        24
    } else if row % 6 == 0 {
        32
    } else if row % 4 == 0 {
        48
    } else if row % 3 == 0 {
        64
    } else if row % 2 == 0 {
        96
    } else {
        192
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn row_quantization_matches_stepmania_grid() {
        assert_eq!(quantization_for_row(0), 4);
        assert_eq!(quantization_for_row(24), 8);
        assert_eq!(quantization_for_row(16), 12);
        assert_eq!(quantization_for_row(12), 16);
        assert_eq!(quantization_for_row(2), 96);
        assert_eq!(quantization_for_row(1), 192);
    }

    #[test]
    fn regular_hold_layout_fills_gap_when_tail_is_above_head() {
        let layout = regular_hold_layout(420.0, 120.0, 40.0);
        let (body_top, body_bottom) = layout.body.expect("hold body span");
        assert!((body_top - 160.0).abs() < f32::EPSILON);
        assert!((body_bottom - 420.0).abs() < f32::EPSILON);
        assert!(body_bottom - body_top > 200.0);
    }

    #[test]
    fn hold_shaft_stops_before_the_tail_cap() {
        let start_y = 100.0;
        let end_y = 200.0;
        let tail_length = 30.0;
        let layout = regular_hold_layout(start_y, end_y, tail_length);
        let (body_top, body_bottom) = layout.body.expect("expected hold body");
        assert!((body_top - start_y).abs() < f32::EPSILON);
        assert!((body_bottom - (end_y - tail_length)).abs() < f32::EPSILON);
        assert!(body_bottom < end_y);
        assert!(body_top >= start_y);
    }

    #[test]
    fn hold_body_meets_a_tail_centered_on_the_end() {
        let cap_height = 32.0;
        let inset = cap_height * 0.5;
        let layout = regular_hold_layout(100.0, 200.0, inset);
        let (_, body_bottom) = layout.body.expect("forward body");
        assert!((body_bottom - 184.0).abs() < f32::EPSILON);
        let layout = regular_hold_layout(220.0, 80.0, inset);
        let (body_top, _) = layout.body.expect("reverse body");
        assert!((body_top - 96.0).abs() < f32::EPSILON);
    }
}
