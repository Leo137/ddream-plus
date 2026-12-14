// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::{Path, PathBuf};

use eframe::egui::{self, Painter, Pos2, Rect};

use crate::bg_changes::{
    active_change_index, changes_share_definition, crossfade_duration_seconds,
    crossfade_leaving_alpha, effect_placement, effect_tint, existing_background_graphic,
    media_time_for_change, normalized_effect, parse_color_string, BgChange, BgEffectKind,
    BgPlacement, BgPlaybackPlan, NUM_BG_LAYERS,
};
use crate::bg_media::{
    media_kind, modulate_color, resolve_change_paths, BgMediaCache, BgTextureEntry, MediaKind,
};
use crate::model::Song;

pub struct SongBgPlayer {
    plan: BgPlaybackPlan,
    song_dir: PathBuf,
    background_field: String,
    background_path: Option<PathBuf>,
    layers: [LayerRuntime; NUM_BG_LAYERS],
    cache: BgMediaCache,
}

#[derive(Clone)]
struct LayerRuntime {
    current_index: isize,
    fading_index: isize,
}

impl Default for LayerRuntime {
    fn default() -> Self {
        Self {
            current_index: -1,
            fading_index: -1,
        }
    }
}

pub struct BgDrawContext<'a> {
    pub ctx: &'a eframe::egui::Context,
    pub painter: &'a Painter,
    pub rect: Rect,
    pub playback_beat: f64,
    pub song_seconds: f64,
    pub layer_opacity: u8,
    pub fallback_rgb: [u8; 3],
    /// Movie clock relative to the music clock. `1.0` follows the chart rate.
    pub movie_clock_speed: f64,
}

impl SongBgPlayer {
    pub fn new() -> Self {
        Self {
            plan: BgPlaybackPlan {
                layers: Default::default(),
                use_scheduler: false,
            },
            song_dir: PathBuf::new(),
            background_field: String::new(),
            background_path: None,
            layers: Default::default(),
            cache: BgMediaCache::new(),
        }
    }

    pub fn rebuild(&mut self, song: &Song, song_dir: &Path, background_path: Option<PathBuf>) {
        self.cache.clear();
        self.song_dir = song_dir.to_path_buf();
        self.background_field = song.background.clone();
        self.background_path = background_path.clone();
        self.plan = BgPlaybackPlan::build(song, song_dir, background_path.as_deref());
        self.layers = Default::default();
    }

    pub fn clear(&mut self) {
        self.plan = BgPlaybackPlan {
            layers: Default::default(),
            use_scheduler: false,
        };
        self.cache.clear();
        self.background_field.clear();
        self.background_path = None;
        self.layers = Default::default();
    }

    pub fn uses_scheduler(&self) -> bool {
        self.plan.use_scheduler
    }

    pub fn take_status_warning(&mut self) -> Option<String> {
        self.cache.take_ffmpeg_warning()
    }

    pub fn poll(&mut self, ctx: &eframe::egui::Context) {
        self.cache.poll_movie_frames(ctx);
    }

    fn update_layer(
        &mut self,
        layer_index: usize,
        playback_beat: f64,
    ) {
        let changes = &self.plan.layers[layer_index];
        let next_index = active_change_index(changes, playback_beat);
        let runtime = &mut self.layers[layer_index];
        if next_index == runtime.current_index {
            return;
        }

        let previous_index = runtime.current_index;
        runtime.current_index = next_index;
        runtime.fading_index = -1;

        if previous_index < 0 || next_index < 0 {
            return;
        }

        let previous = &changes[previous_index as usize];
        let current = &changes[next_index as usize];
        if changes_share_definition(previous, current) {
            return;
        }
        let duration = crossfade_duration_seconds(&current.transition);
        if duration <= f64::EPSILON {
            return;
        }
        runtime.fading_index = previous_index;
    }

    pub fn draw_scheduled<F>(&mut self, draw: BgDrawContext<'_>, seconds_at_beat: F)
    where
        F: Fn(f64) -> f64,
    {
        self.cache.poll_movie_frames(draw.ctx);
        for layer_index in 0..NUM_BG_LAYERS {
            self.update_layer(layer_index, draw.playback_beat);
        }

        for layer_index in 0..NUM_BG_LAYERS {
            let runtime = self.layers[layer_index].clone();
            if runtime.current_index >= 0 {
                self.draw_change(
                    &draw,
                    layer_index,
                    runtime.current_index as usize,
                    1.0,
                    &seconds_at_beat,
                );
            }
            if runtime.fading_index >= 0 && runtime.fading_index != runtime.current_index {
                let current = &self.plan.layers[layer_index][runtime.current_index as usize];
                let duration = crossfade_duration_seconds(&current.transition);
                let started = seconds_at_beat(current.start_beat);
                let elapsed = (draw.song_seconds - started).max(0.0);
                let alpha = crossfade_leaving_alpha(elapsed, duration);
                if alpha > 0.0 {
                    self.draw_change(
                        &draw,
                        layer_index,
                        runtime.fading_index as usize,
                        alpha,
                        &seconds_at_beat,
                    );
                } else {
                    self.layers[layer_index].fading_index = -1;
                }
            }
        }
    }

    fn draw_change(
        &mut self,
        draw: &BgDrawContext<'_>,
        layer_index: usize,
        change_index: usize,
        opacity_scale: f32,
        seconds_at_beat: &dyn Fn(f64) -> f64,
    ) {
        let Some(change) = self.plan.layers[layer_index].get(change_index).cloned() else {
            return;
        };

        let (primary, secondary) = resolve_change_paths(
            &self.song_dir,
            &self.background_field,
            self.background_path.as_deref(),
            &change.file1,
            &change.file2,
        );

        let fallback_graphic = existing_background_graphic(self.background_path.as_deref())
            .map(Path::to_path_buf);

        let Some(primary) = primary else {
            if let Some(path) = fallback_graphic.as_deref() {
                self.draw_path(
                    draw,
                    layer_index,
                    change_index,
                    &change,
                    path,
                    opacity_scale,
                    seconds_at_beat,
                );
            }
            return;
        };

        let primary_kind = media_kind(&primary);
        if matches!(primary_kind, MediaKind::Unsupported) {
            if let Some(path) = fallback_graphic.as_deref() {
                self.draw_path(
                    draw,
                    layer_index,
                    change_index,
                    &change,
                    path,
                    opacity_scale,
                    seconds_at_beat,
                );
            }
            return;
        }

        self.draw_path(
            draw,
            layer_index,
            change_index,
            &change,
            &primary,
            opacity_scale,
            seconds_at_beat,
        );

        let effect = normalized_effect(
            &change,
            matches!(primary_kind, MediaKind::Movie),
        );
        if matches!(effect, BgEffectKind::File2Normal) {
            if let Some(secondary) = secondary {
                if !matches!(media_kind(&secondary), MediaKind::Unsupported) {
                    self.draw_path(
                        draw,
                        layer_index,
                        change_index,
                        &change,
                        &secondary,
                        opacity_scale,
                        seconds_at_beat,
                    );
                }
            }
        }
    }

    fn draw_path(
        &mut self,
        draw: &BgDrawContext<'_>,
        layer_index: usize,
        change_index: usize,
        change: &BgChange,
        path: &Path,
        opacity_scale: f32,
        seconds_at_beat: &dyn Fn(f64) -> f64,
    ) {
        let kind = media_kind(path);
        let effect = normalized_effect(change, matches!(kind, MediaKind::Movie));
        let tint = effect_tint(effect, parse_color_string(&change.color1));
        let base_alpha = ((draw.layer_opacity as f32 / 100.0) * opacity_scale * 255.0).round() as u8;
        let color = modulate_color(tint, base_alpha);
        let placement = effect_placement(effect);

        let entry = match kind {
            MediaKind::Still => self
                .cache
                .ensure_still(draw.ctx, path, draw.fallback_rgb),
            MediaKind::Movie => {
                let duration = self.cache.movie_duration_seconds(path);
                // Etterna's position(0) rewind starts the movie clock one source frame back.
                let rewind_delay = self.cache.movie_frame_seconds(path).unwrap_or(0.0);
                let rewind_skip = self.cache.movie_rewind_skip_seconds(path);
                let media_time = media_time_for_change(
                    &self.plan.layers[layer_index],
                    change_index,
                    draw.playback_beat,
                    seconds_at_beat,
                    true,
                    duration,
                    rewind_delay,
                    draw.movie_clock_speed,
                    rewind_skip,
                );
                if self.cache.request_movie_frame(path, media_time) {
                    draw.ctx.request_repaint_after(std::time::Duration::from_millis(33));
                }
                if let Some(entry) = self.cache.movie_frame(path) {
                    Some(entry)
                } else if path
                    .extension()
                    .and_then(|ext| ext.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("gif"))
                {
                    self.cache
                        .ensure_still(draw.ctx, path, draw.fallback_rgb)
                } else {
                    None
                }
            }
            MediaKind::Unsupported => None,
        };

        let Some(entry) = entry else {
            return;
        };

        paint_texture(draw.painter, draw.rect, &entry, placement, color);
    }
}

fn paint_texture(
    painter: &Painter,
    rect: Rect,
    entry: &BgTextureEntry,
    placement: BgPlacement,
    color: egui::Color32,
) {
    match placement {
        BgPlacement::CoverCenter => {
            let uv = cover_uv(entry.size, rect.size());
            painter.image(entry.texture.id(), rect, uv, color);
        }
        BgPlacement::NativeCenter => {
            let top_left = Pos2::new(
                rect.center().x - entry.size.x * 0.5,
                rect.center().y - entry.size.y * 0.5,
            );
            let image_rect = Rect::from_min_size(top_left, entry.size);
            painter.image(
                entry.texture.id(),
                image_rect,
                egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                color,
            );
        }
        BgPlacement::NativeTopLeft => {
            let image_rect = Rect::from_min_size(rect.min, entry.size);
            painter.image(
                entry.texture.id(),
                image_rect,
                egui::Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                color,
            );
        }
    }
}

fn cover_uv(image: egui::Vec2, destination: egui::Vec2) -> egui::Rect {
    let image_aspect = image.x / image.y.max(1.0);
    let destination_aspect = destination.x / destination.y.max(1.0);
    if image_aspect > destination_aspect {
        let visible = destination_aspect / image_aspect;
        let margin = (1.0 - visible) * 0.5;
        egui::Rect::from_min_max(Pos2::new(margin, 0.0), Pos2::new(1.0 - margin, 1.0))
    } else {
        let visible = image_aspect / destination_aspect.max(f32::EPSILON);
        let margin = (1.0 - visible) * 0.5;
        egui::Rect::from_min_max(Pos2::new(0.0, margin), Pos2::new(1.0, 1.0 - margin))
    }
}
