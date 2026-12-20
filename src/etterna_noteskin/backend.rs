// SPDX-License-Identifier: GPL-3.0-or-later

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use eframe::egui::{self, Color32, Pos2, Rect, Vec2};
use serde::{Deserialize, Deserializer, Serialize};

use super::explosion::{expand_queued_commands, hidden_on_bright, native_command_script, pose_at, ExplosionPose};
use super::{DrawTree, LuaRuntime, NoteSkinData, NoteSkinManager, SpriteActor};

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
#[serde(default)]
pub struct NoteskinSelection {
    pub game: String,
    pub name: String,
}

impl Default for NoteskinSelection {
    fn default() -> Self {
        Self {
            game: "dance".to_owned(),
            name: default_noteskin_for_game("dance"),
        }
    }
}

pub const NOTESKIN_GAMES: &[&str] = &["dance", "pump", "kb7", "beat", "popn"];

pub fn preferred_noteskin(selections: &BTreeMap<String, String>, game: &str) -> String {
    selections
        .get(game)
        .map(String::as_str)
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| default_noteskin_for_game(game))
}

/// Built-in noteskin for a game mode. Dance uses standard-note. Pop'n uses
/// standard-popn. The other modes keep Etterna's `default` skin.
pub fn default_noteskin_for_game(game: &str) -> String {
    if game.eq_ignore_ascii_case("dance") {
        "standard-note".to_owned()
    } else if game.eq_ignore_ascii_case("popn") {
        "standard-popn".to_owned()
    } else {
        "default".to_owned()
    }
}

pub fn resolve_noteskin_name(available: &[String], preferred: &str) -> Option<String> {
    let available = noteskin_menu_names(available);
    if preferred.is_empty() {
        return available.first().cloned();
    }
    if let Some(name) = available
        .iter()
        .find(|name| name.eq_ignore_ascii_case(preferred))
    {
        return Some(name.clone());
    }
    available.first().cloned()
}

/// Names shown in the Options noteskin list. `default` is Etterna's implicit
/// fallback skin; hide it when the mode already ships named skins so the
/// combo does not offer a placeholder next to Delta and any user-installed
/// packs.
pub fn noteskin_menu_names(available: &[String]) -> Vec<String> {
    let named: Vec<String> = available
        .iter()
        .filter(|name| !name.eq_ignore_ascii_case("default"))
        .cloned()
        .collect();
    if named.is_empty() {
        available.to_vec()
    } else {
        named
    }
}

pub fn default_noteskin_selections() -> BTreeMap<String, String> {
    NOTESKIN_GAMES
        .iter()
        .map(|game| ((*game).to_owned(), default_noteskin_for_game(game)))
        .collect()
}

impl<'de> Deserialize<'de> for NoteskinSelection {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(untagged)]
        #[allow(dead_code)]
        enum StoredSelection {
            Current { game: String, name: String },
            Legacy(String),
        }
        Ok(match StoredSelection::deserialize(deserializer)? {
            StoredSelection::Current { game, name } => Self { game, name },
            StoredSelection::Legacy(_) => Self::default(),
        })
    }
}

struct TextureAsset {
    handle: egui::TextureHandle,
    pixel_size: Vec2,
    /// Same image with black knocked out, for `BlendMode_Add` sprites.
    additive: RefCell<Option<egui::TextureHandle>>,
}

#[derive(Clone)]
struct LoadedSprite {
    actor: SpriteActor,
    texture: Arc<TextureAsset>,
}

/// `None` records an element the skin does not provide so the lookup is not repeated.
type ActorCache = HashMap<(u8, &'static str, u8), Option<Arc<Vec<LoadedSprite>>>>;

struct DrawBatch {
    meshes: Vec<egui::Mesh>,
}

/// Fully resolved state for one step type, parked while another pane's mode is active.
struct PreparedSkin {
    data: Option<Arc<NoteSkinData>>,
    game: String,
    buttons: Vec<&'static str>,
    actors: ActorCache,
    animation: AnimationMetrics,
    hold_layout: Vec<HoldLayoutMetrics>,
}

/// Hold layout metrics from `metrics.ini`, resolved per button the way
/// Etterna's `NoteMetricCache_t::Load` does (`[Button]` first, then
/// `[NoteDisplay]`). See `NoteDisplay::DrawHold`/`DrawHoldBody`.
///
/// The defaults (all unset) match `Noteskins/common/common/metrics.ini`, the
/// fallback every skin inherits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HoldLayoutMetrics {
    /// Reverse scroll mirrors the body/cap textures and swaps which cap sits
    /// at which end of the hold.
    pub flip_hold_body_when_reverse: bool,
    /// Reverse scroll keeps the head at the hold start; when unset the head
    /// is drawn at the screen-top end of the hold (the SM 3.9 behaviour).
    pub flip_head_and_tail_when_reverse: bool,
    /// Reverse scroll anchors the body texture to the screen-top end instead
    /// of the screen-bottom end.
    pub top_hold_anchor_when_reverse: bool,
    /// Stretch the body texture over the hold instead of tiling it.
    pub use_stretch_holds: bool,
    /// `StartDrawingHoldBodyOffsetFromHead` from metrics.ini.
    pub start_drawing_hold_body_offset_from_head: f32,
    /// `StopDrawingHoldBodyOffsetFromTail` from metrics.ini.
    pub stop_drawing_hold_body_offset_from_tail: f32,
}

impl HoldLayoutMetrics {
    fn from_metrics(metrics: &super::manager::IniMetrics, button: &str) -> Self {
        let defaults = Self::default();
        let flag =
            |key: &str, fallback: bool| metric_flag(metrics, button, key).unwrap_or(fallback);
        let offset = |key: &str, fallback: f32| {
            metric_f64(metrics, button, key)
                .map(|value| value as f32)
                .unwrap_or(fallback)
        };
        Self {
            flip_hold_body_when_reverse: flag(
                "FlipHoldBodyWhenReverse",
                defaults.flip_hold_body_when_reverse,
            ),
            flip_head_and_tail_when_reverse: flag(
                "FlipHeadAndTailWhenReverse",
                defaults.flip_head_and_tail_when_reverse,
            ),
            top_hold_anchor_when_reverse: flag(
                "TopHoldAnchorWhenReverse",
                defaults.top_hold_anchor_when_reverse,
            ),
            use_stretch_holds: flag("UseStretchHolds", defaults.use_stretch_holds),
            start_drawing_hold_body_offset_from_head: offset(
                "StartDrawingHoldBodyOffsetFromHead",
                defaults.start_drawing_hold_body_offset_from_head,
            ),
            stop_drawing_hold_body_offset_from_tail: offset(
                "StopDrawingHoldBodyOffsetFromTail",
                defaults.stop_drawing_hold_body_offset_from_tail,
            ),
        }
    }

    /// Metrics.ini offsets are authored in 64px noteskin space. Scale them to
    /// the on-screen note width so a -32 tail inset stays half an arrow.
    fn scaled_to_note_width(self, dest_width: f32) -> Self {
        let scale = dest_width / NOTESKIN_PIXEL_SPACE;
        Self {
            start_drawing_hold_body_offset_from_head: self
                .start_drawing_hold_body_offset_from_head
                * scale,
            stop_drawing_hold_body_offset_from_tail: self
                .stop_drawing_hold_body_offset_from_tail
                * scale,
            ..self
        }
    }
}

impl Default for HoldLayoutMetrics {
    fn default() -> Self {
        Self {
            flip_hold_body_when_reverse: false,
            flip_head_and_tail_when_reverse: false,
            top_hold_anchor_when_reverse: false,
            use_stretch_holds: false,
            start_drawing_hold_body_offset_from_head: 0.0,
            stop_drawing_hold_body_offset_from_tail: -32.0,
        }
    }
}

struct HoldDrawBatch {
    phases: BTreeMap<u16, Vec<HoldMeshSegment>>,
}

#[derive(Default)]
struct HoldMeshSegment {
    meshes: Vec<BoundedMesh>,
}

struct BoundedMesh {
    mesh: egui::Mesh,
    bounds: Rect,
}

struct AnimationClock {
    playing: bool,
    beat: f64,
    seconds: f64,
}

struct AnimationMetrics {
    beat_based: bool,
    tap_vivid: bool,
    tap_length: f64,
    mine_length: f64,
    lift_length: f64,
    fake_length: f64,
    hold_body_length: f64,
    hold_bottom_length: f64,
    hold_top_length: f64,
    roll_body_length: f64,
    roll_bottom_length: f64,
    roll_top_length: f64,
    receptor_length: f64,
}

impl Default for AnimationMetrics {
    fn default() -> Self {
        Self {
            beat_based: true,
            tap_vivid: false,
            tap_length: 1.0,
            mine_length: 1.0,
            lift_length: 1.0,
            fake_length: 1.0,
            hold_body_length: 1.0,
            hold_bottom_length: 1.0,
            hold_top_length: 1.0,
            roll_body_length: 1.0,
            roll_bottom_length: 1.0,
            roll_top_length: 1.0,
            receptor_length: 1.0,
        }
    }
}

pub struct EtternaNoteskin {
    manager: NoteSkinManager,
    runtime: LuaRuntime,
    selections: BTreeMap<String, String>,
    step_type: String,
    game: String,
    buttons: Vec<&'static str>,
    data: Option<Arc<NoteSkinData>>,
    textures: RefCell<HashMap<PathBuf, Arc<TextureAsset>>>,
    actors: RefCell<ActorCache>,
    prepared: HashMap<String, PreparedSkin>,
    batch: RefCell<Option<DrawBatch>>,
    hold_batch: RefCell<Option<HoldDrawBatch>>,
    clock: RefCell<AnimationClock>,
    animation: AnimationMetrics,
    hold_layout: Vec<HoldLayoutMetrics>,
    /// When set, replaces noteskin Start/StopDrawingHoldBodyOffset* metrics.
    hold_body_offset_override: Option<(f32, f32)>,
    /// Options → Noteskins. Lift notes stay on animation frame 0.
    lift_animation_disabled: bool,
    /// The skin is drawn with full StepMania actor semantics
    /// (see [`super::runtime::skin_uses_full_emulation`]).
    full_emulation: bool,
}

impl EtternaNoteskin {
    pub fn new(roots: Vec<PathBuf>) -> Self {
        let manager = NoteSkinManager::with_roots(roots);
        let runtime = LuaRuntime::new(manager.clone());
        Self {
            manager,
            runtime,
            selections: default_noteskin_selections(),
            step_type: String::new(),
            game: String::new(),
            buttons: Vec::new(),
            data: None,
            textures: RefCell::new(HashMap::new()),
            actors: RefCell::new(HashMap::new()),
            prepared: HashMap::new(),
            batch: RefCell::new(None),
            hold_batch: RefCell::new(None),
            clock: RefCell::new(AnimationClock {
                playing: false,
                beat: 0.0,
                seconds: 0.0,
            }),
            animation: AnimationMetrics::default(),
            hold_layout: Vec::new(),
            hold_body_offset_override: None,
            lift_animation_disabled: false,
            full_emulation: false,
        }
    }

    /// Replace noteskin hold-body Start/Stop offsets, or clear the override.
    pub fn set_hold_body_draw_options(&mut self, options: HoldBodyDrawOptions) {
        self.hold_body_offset_override = options.sanitized().offset_override();
    }

    /// When `disabled`, Tap Lift notes draw their first animation frame only.
    pub fn set_lift_animation_disabled(&mut self, disabled: bool) {
        self.lift_animation_disabled = disabled;
    }

    pub fn set_clock(&self, playing: bool, beat: f64, seconds: f64) {
        *self.clock.borrow_mut() = AnimationClock {
            playing,
            beat,
            seconds,
        };
    }

    pub fn root(&self) -> &Path {
        self.manager.root()
    }

    pub fn skin_names(&self, game: &str) -> Vec<String> {
        noteskin_menu_names(&self.manager.skin_names(game))
    }

    pub fn set_selections(&mut self, selections: BTreeMap<String, String>) {
        if self.selections != selections {
            self.selections = selections;
            self.step_type.clear();
            self.data = None;
            self.actors.borrow_mut().clear();
            self.prepared.clear();
        }
    }

    pub fn prepare(&mut self, step_type: &str) -> bool {
        // Selections changes clear `step_type`, so a matching step type means the
        // resolved skin is still current. Re-listing the skin directories here
        // would hit the filesystem on every frame for every pane.
        if self.step_type == step_type {
            return self.data.is_some();
        }
        // Panes of different modes take turns every frame; park the current
        // state so switching back is a map lookup instead of a Lua reload.
        if !self.step_type.is_empty() {
            let parked = PreparedSkin {
                data: self.data.take(),
                game: std::mem::take(&mut self.game),
                buttons: std::mem::take(&mut self.buttons),
                actors: std::mem::take(self.actors.get_mut()),
                animation: std::mem::take(&mut self.animation),
                hold_layout: std::mem::take(&mut self.hold_layout),
            };
            self.prepared
                .insert(std::mem::take(&mut self.step_type), parked);
        }
        if let Some(restored) = self.prepared.remove(step_type) {
            self.data = restored.data;
            self.game = restored.game;
            self.buttons = restored.buttons;
            *self.actors.get_mut() = restored.actors;
            self.animation = restored.animation;
            self.hold_layout = restored.hold_layout;
            self.step_type = step_type.to_owned();
            self.sync_full_emulation();
            return self.data.is_some();
        }
        let Some((game, buttons)) = noteskin_game_and_buttons(step_type) else {
            self.data = None;
            self.hold_layout.clear();
            self.step_type = step_type.to_owned();
            return false;
        };
        let preferred = preferred_noteskin(&self.selections, game);
        let available = self.skin_names(game);
        let preferred = resolve_noteskin_name(&available, &preferred).unwrap_or(preferred);
        self.data = self
            .manager
            .load(game, &preferred)
            .or_else(|_| self.manager.load(game, "default"))
            .ok();
        self.step_type = step_type.to_owned();
        self.game = game.to_owned();
        self.buttons = buttons;
        self.actors.borrow_mut().clear();
        self.sync_full_emulation();
        self.animation = self
            .data
            .as_ref()
            .map(|data| {
                let length = |key: &str, fallback: f64| {
                    metric_f64(&data.metrics, "NoteDisplay", key).unwrap_or(fallback)
                };
                let tap_length = length("TapNoteAnimationLength", 1.0);
                AnimationMetrics {
                    beat_based: metric_flag(&data.metrics, "NoteDisplay", "AnimationIsBeatBased")
                        .unwrap_or(true),
                    tap_vivid: metric_flag(&data.metrics, "NoteDisplay", "TapNoteAnimationIsVivid")
                        .unwrap_or(false),
                    tap_length,
                    mine_length: length("TapMineAnimationLength", tap_length),
                    lift_length: length("TapLiftAnimationLength", tap_length),
                    fake_length: length("TapFakeAnimationLength", tap_length),
                    hold_body_length: length("HoldBodyAnimationLength", tap_length),
                    hold_bottom_length: length("HoldBottomCapAnimationLength", tap_length),
                    hold_top_length: length("HoldTopCapAnimationLength", tap_length),
                    roll_body_length: length("RollBodyAnimationLength", tap_length),
                    roll_bottom_length: length("RollBottomCapAnimationLength", tap_length),
                    roll_top_length: length("RollTopCapAnimationLength", tap_length),
                    receptor_length: length("ReceptorAnimationLength", tap_length),
                }
            })
            .unwrap_or_default();
        self.hold_layout = self
            .data
            .as_ref()
            .map(|data| {
                self.buttons
                    .iter()
                    .map(|button| HoldLayoutMetrics::from_metrics(&data.metrics, button))
                    .collect()
            })
            .unwrap_or_default();
        self.data.is_some()
    }

    /// Hold layout metrics for `lane`'s button in the current skin.
    fn sync_full_emulation(&mut self) {
        self.full_emulation = self
            .data
            .as_deref()
            .is_some_and(super::runtime::skin_uses_full_emulation);
        self.runtime
            .set_steps_type(&self.step_type, self.buttons.len());
    }

    pub fn hold_layout_metrics(&self, lane: usize) -> HoldLayoutMetrics {
        let mut metrics = self.hold_layout.get(lane).copied().unwrap_or_default();
        if let Some((start, stop)) = self.hold_body_offset_override {
            metrics.start_drawing_hold_body_offset_from_head = start;
            metrics.stop_drawing_hold_body_offset_from_tail = stop;
        }
        metrics
    }

    /// Whether the hold head graphic belongs at the hold *end* under reverse
    /// scroll (`FlipHeadAndTailWhenReverse=0`, the SM 3.9 behaviour kept by
    /// Etterna's `NoteDisplay::DrawHold`).
    pub fn hold_head_at_tail_when_reversed(&self, lane: usize) -> bool {
        self.data.is_some()
            && !self
                .hold_layout_metrics(lane)
                .flip_head_and_tail_when_reverse
    }

    pub fn begin_batch(&self) {
        *self.batch.borrow_mut() = Some(DrawBatch { meshes: Vec::new() });
    }

    pub fn flush_batch(&self, painter: &egui::Painter) {
        self.end_hold_batch(painter);
        let Some(batch) = self.batch.borrow_mut().take() else {
            return;
        };
        for mesh in batch.meshes {
            if !mesh.vertices.is_empty() {
                painter.add(egui::Shape::mesh(mesh));
            }
        }
    }

    pub fn begin_hold_batch(&self, enabled: bool) {
        *self.hold_batch.borrow_mut() = enabled.then(|| HoldDrawBatch {
            phases: BTreeMap::new(),
        });
    }

    pub fn end_hold_batch(&self, painter: &egui::Painter) {
        let Some(hold_batch) = self.hold_batch.borrow_mut().take() else {
            return;
        };
        let mut slot = self.batch.borrow_mut();
        if let Some(batch) = slot.as_mut() {
            for segments in hold_batch.phases.into_values() {
                for segment in segments {
                    batch
                        .meshes
                        .extend(segment.meshes.into_iter().map(|bounded| bounded.mesh));
                }
            }
            return;
        }
        drop(slot);
        for segments in hold_batch.phases.into_values() {
            for segment in segments {
                for bounded in segment.meshes {
                    painter.add(egui::Shape::mesh(bounded.mesh));
                }
            }
        }
    }

    fn emit_hold_quad(
        &self,
        painter: &egui::Painter,
        phase: u16,
        texture_id: egui::TextureId,
        positions: [Pos2; 4],
        uvs: [Pos2; 4],
        tint: Color32,
    ) {
        let bounds = quad_bounds(positions);
        let mut mesh = new_texture_mesh(texture_id);
        push_quad(&mut mesh, positions, uvs, tint);
        self.emit_hold_mesh(painter, phase, mesh, bounds);
    }

    fn emit_hold_mesh(&self, painter: &egui::Painter, phase: u16, mesh: egui::Mesh, bounds: Rect) {
        let mut slot = self.hold_batch.borrow_mut();
        if let Some(batch) = slot.as_mut() {
            push_hold_mesh(batch.phases.entry(phase).or_default(), mesh, bounds);
            return;
        }
        drop(slot);
        let mut batch_slot = self.batch.borrow_mut();
        if let Some(batch) = batch_slot.as_mut() {
            append_textured_mesh(batch, mesh);
            return;
        }
        drop(batch_slot);
        painter.add(egui::Shape::mesh(mesh));
    }

    fn emit_quad(
        &self,
        painter: &egui::Painter,
        texture_id: egui::TextureId,
        positions: [Pos2; 4],
        uvs: [Pos2; 4],
        tint: Color32,
    ) {
        let mut slot = self.batch.borrow_mut();
        if let Some(batch) = slot.as_mut() {
            push_textured_quad(batch, texture_id, positions, uvs, tint);
            return;
        }
        drop(slot);
        let mut batch = DrawBatch { meshes: Vec::new() };
        push_textured_quad(&mut batch, texture_id, positions, uvs, tint);
        if let Some(mesh) = batch.meshes.into_iter().next() {
            painter.add(egui::Shape::mesh(mesh));
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn paint_note(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        lane: usize,
        row: i64,
        mine: bool,
        lift: bool,
        fake: bool,
        opacity: u8,
    ) -> bool {
        let element = if mine {
            "Tap Mine"
        } else if lift {
            "Tap Lift"
        } else if fake {
            "Tap Fake"
        } else {
            "Tap Note"
        };
        self.paint_element(
            painter,
            center,
            Vec2::splat(size),
            lane,
            element,
            note_color(row),
            note_color_index(row),
            self.element_animation_percent(element, row),
            opacity,
        )
    }

    pub fn paint_receptor(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        lane: usize,
        _animation_frame: usize,
        opacity: u8,
    ) -> bool {
        let Some(sprites) = self.loaded_element(painter.ctx(), lane, "Receptor", "4th") else {
            return false;
        };
        let anim_percent = self.element_animation_percent("Receptor", 0);
        for sprite in sprites.iter() {
            // Other skins' receptor overlays also start at diffusealpha,0, but
            // the editor keeps drawing those at rest.
            if self.full_emulation && sprite.actor.init_hidden {
                continue;
            }
            self.paint_loaded(
                painter,
                sprite,
                center,
                Vec2::splat(size),
                0,
                anim_percent,
                init_rgb_tint(sprite, opacity),
                1.0,
                0.0,
            );
        }
        !sprites.is_empty()
    }

    /// Receptor layers hidden at init that fade in on Press and out on Lift,
    /// such as a lane laser. Autoplay presses on the hit and lifts right away.
    #[allow(clippy::too_many_arguments)]
    fn paint_receptor_press_light(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: f32,
        lane: usize,
        age: Option<f32>,
        holding: bool,
        opacity: u8,
    ) {
        if opacity == 0 || (age.is_none() && !holding) {
            return;
        }
        let Some(sprites) = self.loaded_element(painter.ctx(), lane, "Receptor", "4th") else {
            return;
        };
        for sprite in sprites.iter() {
            let commands = &sprite.actor.commands;
            if !sprite.actor.init_hidden {
                continue;
            }
            let Some(press) = commands.get("press") else {
                continue;
            };
            let press = expand_queued_commands(commands, press);
            let pose = if holding {
                pose_at(&format!("diffusealpha,0;{press}"), f32::MAX, 0.0)
            } else {
                let lift = commands
                    .get("lift")
                    .map(|lift| expand_queued_commands(commands, lift))
                    .unwrap_or_default();
                pose_at(&format!("diffusealpha,0;{press};{lift}"), age.unwrap_or(0.0), 0.0)
            };
            if !pose.visible || pose.color[3] <= 0.0 {
                continue;
            }
            let alpha = (pose.color[3].clamp(0.0, 1.0) * f32::from(opacity)).round() as u8;
            self.paint_loaded(
                painter,
                sprite,
                center,
                Vec2::splat(size),
                0,
                0.0,
                init_rgb_tint(sprite, alpha),
                1.0,
                0.0,
            );
        }
    }

    /// Tap, hold, and mine explosions anchored on a receptor. `tap_opacity`
    /// scales the one-shot bursts; `hold_opacity` scales the hold/roll glow.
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
        if tap_age.is_none() && held_age.is_none() && mine_age.is_none() && !holding && !rolling {
            return;
        }
        let native = self.full_emulation;
        if native {
            self.paint_receptor_press_light(
                painter,
                center,
                size,
                lane,
                tap_age.or(held_age),
                holding || rolling,
                tap_opacity,
            );
        }
        let Some(sprites) = self.loaded_element(painter.ctx(), lane, "Explosion", "4th") else {
            return;
        };
        let phase = self.clock.borrow().seconds as f32;
        let anim_percent = self.element_animation_percent("Explosion", 0);
        if let Some(age) = tap_age {
            self.paint_explosion_command(
                painter,
                &sprites,
                center,
                size,
                "w1",
                age,
                phase,
                anim_percent,
                tap_opacity,
                native,
            );
        }
        if let Some(age) = held_age {
            self.paint_explosion_command(
                painter,
                &sprites,
                center,
                size,
                "held",
                age,
                phase,
                anim_percent,
                tap_opacity,
                native,
            );
        }
        if let Some(age) = mine_age {
            self.paint_explosion_command(
                painter,
                &sprites,
                center,
                size,
                "hitmine",
                age,
                phase,
                anim_percent,
                tap_opacity,
                native,
            );
        }
        if holding || rolling {
            self.paint_hold_explosion(
                painter,
                &sprites,
                center,
                size,
                rolling,
                phase,
                anim_percent,
                hold_opacity,
                native,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_explosion_command(
        &self,
        painter: &egui::Painter,
        sprites: &[LoadedSprite],
        center: Pos2,
        size: f32,
        command: &str,
        age: f32,
        phase: f32,
        anim_percent: f64,
        opacity: u8,
        native: bool,
    ) {
        if opacity == 0 {
            return;
        }
        let matched: Vec<&LoadedSprite> = sprites
            .iter()
            .filter(|sprite| sprite.actor.commands.contains_key(command))
            .collect();
        let bright: Vec<&LoadedSprite> = matched
            .iter()
            .copied()
            .filter(|sprite| !hidden_on_bright(&sprite.actor.commands))
            .collect();
        let mut chosen = if bright.is_empty() { matched } else { bright };
        if native {
            let preferred = if command == "hitmine" {
                "hitmine explosion"
            } else {
                "tap explosion bright"
            };
            let own: Vec<&LoadedSprite> = chosen
                .iter()
                .copied()
                .filter(|sprite| sprite.actor.element.eq_ignore_ascii_case(preferred))
                .collect();
            if !own.is_empty() {
                chosen = own;
            }
        }
        for sprite in chosen {
            let Some(script) = sprite.actor.commands.get(command) else {
                continue;
            };
            let pose = if native {
                pose_at(&native_command_script(&sprite.actor.commands, script), age, phase)
            } else {
                pose_at(script, age, phase)
            };
            self.paint_explosion_pose(
                painter,
                sprite,
                center,
                size,
                pose,
                anim_percent,
                opacity,
                native.then_some(age),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_hold_explosion(
        &self,
        painter: &egui::Painter,
        sprites: &[LoadedSprite],
        center: Pos2,
        size: f32,
        rolling: bool,
        phase: f32,
        anim_percent: f64,
        opacity: u8,
        native: bool,
    ) {
        if opacity == 0 {
            return;
        }
        let primary = if rolling { "rollon" } else { "holdingon" };
        let mut matched: Vec<&LoadedSprite> = sprites
            .iter()
            .filter(|sprite| sprite.actor.commands.contains_key(primary))
            .filter(|sprite| !hidden_on_bright(&sprite.actor.commands))
            .collect();
        if matched.is_empty() && rolling {
            matched = sprites
                .iter()
                .filter(|sprite| sprite.actor.commands.contains_key("holdingon"))
                .filter(|sprite| !hidden_on_bright(&sprite.actor.commands))
                .collect();
        }
        if matched.is_empty() {
            matched = sprites
                .iter()
                .filter(|sprite| {
                    let element = sprite.actor.element.to_ascii_lowercase();
                    if rolling {
                        element.contains("roll explosion") || element.contains("hold explosion")
                    } else {
                        element.contains("hold explosion")
                    }
                })
                .collect();
        }
        if native {
            let kind = if rolling { "roll explosion" } else { "hold explosion" };
            let own: Vec<&LoadedSprite> = matched
                .iter()
                .copied()
                .filter(|sprite| sprite.actor.element.to_ascii_lowercase().contains(kind))
                .collect();
            if !own.is_empty() {
                matched = own;
            }
        }
        for sprite in matched {
            let script = if rolling {
                sprite
                    .actor
                    .commands
                    .get("rollon")
                    .or_else(|| sprite.actor.commands.get("holdingon"))
            } else {
                sprite.actor.commands.get("holdingon")
            };
            let pose = script
                .map(|script| {
                    if native {
                        pose_at(&native_command_script(&sprite.actor.commands, script), f32::MAX, phase)
                    } else {
                        pose_at(script, f32::MAX, phase)
                    }
                })
                .unwrap_or(ExplosionPose {
                    visible: true,
                    color: [1.0, 1.0, 1.0, 1.0],
                    zoom: 1.0,
                    rotation_degrees: 0.0,
                });
            self.paint_explosion_pose(
                painter,
                sprite,
                center,
                size,
                pose,
                anim_percent,
                opacity,
                native.then_some(phase),
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_explosion_pose(
        &self,
        painter: &egui::Painter,
        sprite: &LoadedSprite,
        center: Pos2,
        size: f32,
        pose: ExplosionPose,
        anim_percent: f64,
        opacity: u8,
        native_clock: Option<f32>,
    ) {
        if !pose.visible || opacity == 0 {
            return;
        }
        let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        let alpha = (pose.color[3].clamp(0.0, 1.0) * f32::from(opacity))
            .round()
            .clamp(0.0, 255.0) as u8;
        if alpha == 0 {
            return;
        }
        // Skins built on `(res WxH)` sprites size explosions in native
        // noteskin pixels and run their frames from the moment of the hit.
        let (draw_size, anim_percent, zoom_mul) = match native_clock {
            Some(clock) => {
                let percent = sprite
                    .actor
                    .frames_seconds
                    .map(|seconds| f64::from((clock / seconds).max(0.0).fract()))
                    .unwrap_or(anim_percent);
                let draw_size = if sprite.actor.res_size.is_some() {
                    Vec2::splat(size)
                } else {
                    sprite_cell_size(sprite) * (size / NOTESKIN_PIXEL_SPACE)
                };
                // The pose already replays the InitCommand, zoom included.
                let init_zoom = sprite.actor.init_zoom[0];
                let zoom = if init_zoom.abs() > f32::EPSILON {
                    pose.zoom / init_zoom
                } else {
                    pose.zoom
                };
                (draw_size, percent, zoom)
            }
            None => (Vec2::splat(size), anim_percent, pose.zoom),
        };
        self.paint_loaded(
            painter,
            sprite,
            center,
            draw_size,
            0,
            anim_percent,
            Color32::from_rgba_unmultiplied(
                channel(pose.color[0]),
                channel(pose.color[1]),
                channel(pose.color[2]),
                alpha,
            ),
            zoom_mul,
            pose.rotation_degrees.to_radians(),
        );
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
        roll: bool,
        opacity: u8,
    ) -> bool {
        let body_element = if roll {
            "Roll Body Active"
        } else {
            "Hold Body Active"
        };
        let cap_element = if roll {
            "Roll Bottomcap Active"
        } else {
            "Hold Bottomcap Active"
        };
        let tail_element = if roll {
            "Roll Tail Active"
        } else {
            "Hold Tail Active"
        };
        let top_element = if roll {
            "Roll Topcap Active"
        } else {
            "Hold Topcap Active"
        };
        let color = "4th";
        let Some(body_sprites) = self.loaded_element(painter.ctx(), lane, body_element, color)
        else {
            return false;
        };
        let metrics = self.hold_layout_metrics(lane).scaled_to_note_width(width);
        let cap_sprites = self
            .loaded_element(painter.ctx(), lane, cap_element, color)
            .or_else(|| self.loaded_element(painter.ctx(), lane, tail_element, color));
        let top_sprites = self.loaded_element(painter.ctx(), lane, top_element, color);
        let cap_height_bottom = cap_sprites
            .as_ref()
            .and_then(|sprites| {
                sprites
                    .iter()
                    .map(|sprite| hold_part_size(sprite, width).y)
                    .reduce(f32::max)
            })
            .unwrap_or(0.0);
        let cap_height_top = top_sprites
            .as_ref()
            .and_then(|sprites| {
                sprites
                    .iter()
                    .map(|sprite| hold_part_size(sprite, width).y)
                    .reduce(f32::max)
            })
            .unwrap_or(0.0);
        let layout = hold_layout(
            start_y,
            end_y,
            cap_height_top,
            cap_height_bottom,
            metrics,
        );
        let later_sprites = if layout.swap_end_caps {
            cap_sprites.as_ref()
        } else {
            top_sprites.as_ref()
        };
        let earlier_sprites = if layout.swap_end_caps {
            top_sprites.as_ref()
        } else {
            cap_sprites.as_ref()
        };
        let clip = painter.clip_rect();
        if let Some((body_top, body_bottom)) = layout.body {
            let body_percent = self.element_animation_percent(body_element, 0);
            for (sprite_index, sprite) in body_sprites.iter().enumerate() {
                paint_hold_tiles(
                    self,
                    painter,
                    sprite_index as u16,
                    sprite,
                    center_x,
                    body_top,
                    body_bottom,
                    width,
                    HoldBodyTexture {
                        flip_v: layout.flip_textures,
                        anchor_top: layout.anchor_body_to_top,
                        stretch: metrics.use_stretch_holds,
                    },
                    body_percent,
                    0,
                    init_rgb_tint(sprite, opacity),
                    clip,
                );
            }
        }
        if let Some((cap_top, cap_bottom)) = layout.head_cap {
            if let Some(sprites) = later_sprites {
                let cap_percent = self.element_animation_percent(
                    if layout.swap_end_caps {
                        cap_element
                    } else {
                        top_element
                    },
                    0,
                );
                paint_hold_cap_span(
                    self,
                    painter,
                    sprites,
                    center_x,
                    cap_top,
                    cap_bottom,
                    width,
                    layout.flip_textures,
                    cap_percent,
                    0x8000,
                    opacity,
                );
            }
        }
        if let Some((cap_top, cap_bottom)) = layout.tail_cap {
            if let Some(sprites) = earlier_sprites {
                let cap_percent = self.element_animation_percent(
                    if layout.swap_end_caps {
                        top_element
                    } else {
                        cap_element
                    },
                    0,
                );
                paint_hold_cap_span(
                    self,
                    painter,
                    sprites,
                    center_x,
                    cap_top,
                    cap_bottom,
                    width,
                    layout.flip_textures,
                    cap_percent,
                    0x4000,
                    opacity,
                );
            }
        }
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_element(
        &self,
        painter: &egui::Painter,
        center: Pos2,
        size: Vec2,
        lane: usize,
        element: &'static str,
        color: &'static str,
        color_index: usize,
        anim_percent: f64,
        opacity: u8,
    ) -> bool {
        let Some(sprites) = self.loaded_element(painter.ctx(), lane, element, color) else {
            return false;
        };
        for sprite in sprites.iter() {
            if self.full_emulation && sprite.actor.init_hidden {
                continue;
            }
            self.paint_loaded(
                painter,
                sprite,
                center,
                size,
                color_index,
                anim_percent,
                init_rgb_tint(sprite, opacity),
                1.0,
                0.0,
            );
        }
        !sprites.is_empty()
    }

    fn element_animation_percent(&self, element: &str, row: i64) -> f64 {
        let length = match element {
            "Tap Note" => self.animation.tap_length,
            "Tap Mine" => self.animation.mine_length,
            "Tap Lift" => {
                if self.lift_animation_disabled {
                    return 0.0;
                }
                self.animation.lift_length
            }
            "Tap Fake" => self.animation.fake_length,
            "Hold Body Active" | "Hold Body Inactive" => self.animation.hold_body_length,
            "Hold Bottomcap Active" | "Hold Bottomcap Inactive" | "Hold Tail Active" => {
                self.animation.hold_bottom_length
            }
            "Hold Topcap Active" | "Hold Topcap Inactive" => self.animation.hold_top_length,
            "Roll Body Active" | "Roll Body Inactive" => self.animation.roll_body_length,
            "Roll Bottomcap Active" | "Roll Bottomcap Inactive" | "Roll Tail Active" => {
                self.animation.roll_bottom_length
            }
            "Roll Topcap Active" | "Roll Topcap Inactive" => self.animation.roll_top_length,
            "Receptor" => self.animation.receptor_length,
            _ => self.animation.tap_length,
        };
        let clock = self.clock.borrow();
        let value = if element.starts_with("Tap") && self.animation.tap_vivid {
            row as f64 / crate::model::ROWS_PER_BEAT as f64
        } else if self.animation.beat_based {
            clock.beat
        } else {
            clock.seconds
        };
        animation_percent(clock.playing, length, value)
    }

    fn loaded_element(
        &self,
        context: &egui::Context,
        lane: usize,
        element: &'static str,
        color: &'static str,
    ) -> Option<Arc<Vec<LoadedSprite>>> {
        let button = *self.buttons.get(lane)?;
        let key = (lane as u8, element, color_slot(color));
        if let Some(cached) = self.actors.borrow().get(&key) {
            return cached.clone();
        }
        let loaded = self.load_element_sprites(context, button, element, color);
        // Cache misses too: every miss would otherwise spin up a Lua VM and walk
        // the skin directories again on every frame for every note that asks.
        self.actors.borrow_mut().insert(key, loaded.clone());
        loaded
    }

    fn load_element_sprites(
        &self,
        context: &egui::Context,
        button: &str,
        element: &str,
        color: &str,
    ) -> Option<Arc<Vec<LoadedSprite>>> {
        let data = self.data.clone()?;
        let DrawTree { sprites } = self
            .runtime
            .load_element(data, button, element, color)
            .ok()?;
        let loaded: Vec<LoadedSprite> = sprites
            .into_iter()
            .filter_map(|actor| {
                let texture = self.load_texture(context, &actor.texture)?;
                Some(LoadedSprite { actor, texture })
            })
            .collect();
        if loaded.is_empty() {
            return None;
        }
        Some(Arc::new(loaded))
    }

    fn load_texture(&self, context: &egui::Context, path: &Path) -> Option<Arc<TextureAsset>> {
        if let Some(cached) = self.textures.borrow().get(path) {
            return Some(cached.clone());
        }
        let image = image::open(path).ok()?.into_rgba8();
        let size = [image.width() as usize, image.height() as usize];
        let color_image = egui::ColorImage::from_rgba_unmultiplied(size, &image.into_raw());
        let texture = Arc::new(TextureAsset {
            handle: context.load_texture(
                format!("etterna:{}", path.display()),
                color_image,
                egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
            ),
            pixel_size: Vec2::new(size[0] as f32, size[1] as f32),
            additive: RefCell::new(None),
        });
        self.textures
            .borrow_mut()
            .insert(path.to_path_buf(), texture.clone());
        Some(texture)
    }

    /// Stand-in for `BlendMode_Add`: egui only alpha-blends, so black pixels
    /// (which additive blending would leave invisible) become transparent.
    fn additive_texture_id(
        &self,
        context: &egui::Context,
        sprite: &LoadedSprite,
    ) -> egui::TextureId {
        if !self.full_emulation
            || !sprite
                .actor
                .commands
                .values()
                .any(|command| command.to_ascii_lowercase().contains("blendmode_add"))
        {
            return sprite.texture.handle.id();
        }
        if let Some(handle) = sprite.texture.additive.borrow().as_ref() {
            return handle.id();
        }
        let Some(image) = image::open(&sprite.actor.texture).ok() else {
            return sprite.texture.handle.id();
        };
        let mut image = image.into_rgba8();
        for pixel in image.pixels_mut() {
            let peak = pixel[0].max(pixel[1]).max(pixel[2]);
            pixel[3] = pixel[3].min(peak);
        }
        let size = [image.width() as usize, image.height() as usize];
        let handle = context.load_texture(
            format!("etterna-add:{}", sprite.actor.texture.display()),
            egui::ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
            egui::TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
        );
        let id = handle.id();
        *sprite.texture.additive.borrow_mut() = Some(handle);
        id
    }

    #[allow(clippy::too_many_arguments)]
    fn paint_loaded(
        &self,
        painter: &egui::Painter,
        sprite: &LoadedSprite,
        center: Pos2,
        size: Vec2,
        color_index: usize,
        anim_percent: f64,
        tint: Color32,
        zoom_mul: f32,
        extra_rotation: f32,
    ) {
        if !sprite.actor.visible || zoom_mul <= 0.0 {
            return;
        }
        let uv = hold_cell_uv(sprite, color_index, anim_percent);
        let lane_scale = size.x / NOTESKIN_PIXEL_SPACE;
        let size = match sprite.actor.res_size {
            Some([width, height]) => Vec2::new(
                size.x * width / sprite.actor.columns.max(1) as f32 / NOTESKIN_PIXEL_SPACE,
                size.x * height / sprite.actor.rows.max(1) as f32 / NOTESKIN_PIXEL_SPACE,
            ),
            None => size,
        };
        let size = Vec2::new(
            size.x * sprite.actor.zoom[0] * sprite.actor.init_zoom[0] * zoom_mul,
            size.y * sprite.actor.zoom[1] * sprite.actor.init_zoom[1] * zoom_mul,
        );
        let center = if sprite.actor.res_size.is_some() {
            center + Vec2::new(sprite.actor.offset[0], sprite.actor.offset[1]) * lane_scale
        } else {
            center
                + Vec2::new(
                    sprite.actor.offset[0] * size.x / 64.0,
                    sprite.actor.offset[1] * size.y / 64.0,
                )
        };
        let size = Vec2::new(
            if sprite.actor.flip[0] { -size.x } else { size.x },
            if sprite.actor.flip[1] { -size.y } else { size.y },
        );
        let (sin, cos) = (sprite.actor.rotation_radians + extra_rotation).sin_cos();
        let half = size * 0.5;
        let rotate = |point: Vec2| {
            Pos2::new(
                center.x + point.x * cos - point.y * sin,
                center.y + point.x * sin + point.y * cos,
            )
        };
        self.emit_quad(
            painter,
            self.additive_texture_id(painter.ctx(), sprite),
            [
                rotate(Vec2::new(-half.x, -half.y)),
                rotate(Vec2::new(half.x, -half.y)),
                rotate(Vec2::new(half.x, half.y)),
                rotate(Vec2::new(-half.x, half.y)),
            ],
            [
                uv.left_top(),
                uv.right_top(),
                uv.right_bottom(),
                uv.left_bottom(),
            ],
            tint,
        );
    }
}

fn hold_part_size(sprite: &LoadedSprite, dest_width: f32) -> Vec2 {
    let cell = sprite_cell_size(sprite);
    let width = (dest_width * sprite.actor.zoom[0]).max(1.0);
    let aspect = if cell.x <= 0.0 { 0.5 } else { cell.y / cell.x };
    Vec2::new(width, width * aspect * sprite.actor.zoom[1].max(0.0))
}

fn sprite_cell_size(sprite: &LoadedSprite) -> Vec2 {
    Vec2::new(
        sprite.texture.pixel_size.x / sprite.actor.columns.max(1) as f32,
        sprite.texture.pixel_size.y / sprite.actor.rows.max(1) as f32,
    )
}

/// Noteskin metric pixels (SM5/Etterna actor space). Hold body offsets in
/// metrics.ini are written for this size.
const NOTESKIN_PIXEL_SPACE: f32 = 64.0;

/// Editor overrides for Etterna `DrawHoldBody` body-span offsets.
///
/// When [`Self::use_noteskin_defaults`] is true, each noteskin's metrics.ini
/// values are used. Otherwise the numeric fields replace
/// `StartDrawingHoldBodyOffsetFromHead` / `StopDrawingHoldBodyOffsetFromTail`
/// for every lane (still scaled by note width at paint time).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HoldBodyDrawOptions {
    /// Prefer each noteskin's metrics.ini offsets.
    #[serde(default = "default_true_bool")]
    pub use_noteskin_defaults: bool,
    /// `StartDrawingHoldBodyOffsetFromHead` in 64px noteskin space.
    pub start_drawing_hold_body_offset_from_head: f32,
    /// `StopDrawingHoldBodyOffsetFromTail` in 64px noteskin space.
    pub stop_drawing_hold_body_offset_from_tail: f32,
}

fn default_true_bool() -> bool {
    true
}

impl Default for HoldBodyDrawOptions {
    fn default() -> Self {
        Self {
            use_noteskin_defaults: true,
            start_drawing_hold_body_offset_from_head: 0.0,
            stop_drawing_hold_body_offset_from_tail: -32.0,
        }
    }
}

impl HoldBodyDrawOptions {
    /// Clamp offsets to a usable noteskin-space range.
    pub fn sanitized(self) -> Self {
        const MIN: f32 = -128.0;
        const MAX: f32 = 128.0;
        let clamp = |value: f32, fallback: f32| {
            if value.is_finite() {
                value.clamp(MIN, MAX)
            } else {
                fallback
            }
        };
        let defaults = Self::default();
        Self {
            use_noteskin_defaults: self.use_noteskin_defaults,
            start_drawing_hold_body_offset_from_head: clamp(
                self.start_drawing_hold_body_offset_from_head,
                defaults.start_drawing_hold_body_offset_from_head,
            ),
            stop_drawing_hold_body_offset_from_tail: clamp(
                self.stop_drawing_hold_body_offset_from_tail,
                defaults.stop_drawing_hold_body_offset_from_tail,
            ),
        }
    }

    /// Override applied while painting, if any.
    pub fn offset_override(self) -> Option<(f32, f32)> {
        if self.use_noteskin_defaults {
            None
        } else {
            Some((
                self.start_drawing_hold_body_offset_from_head,
                self.stop_drawing_hold_body_offset_from_tail,
            ))
        }
    }
}

/// Screen-space placement of a hold's parts, following Etterna's
/// `NoteDisplay::DrawHoldBody` / `DrawHoldBodyInternal`.
#[derive(Clone, Copy, Debug, PartialEq)]
struct HoldLayout {
    /// Body span between the adjusted head and tail rows.
    body: Option<(f32, f32)>,
    /// Mirror body and cap textures vertically.
    flip_textures: bool,
    /// Use bottomcap sprites at the later-time end (screen-top in reverse).
    swap_end_caps: bool,
    /// Tile the body from its screen-top edge (else from its screen-bottom edge).
    anchor_body_to_top: bool,
    /// Cap at the later-time end in reverse (`end_y`); head-end in forward.
    head_cap: Option<(f32, f32)>,
    /// Cap at the earlier-time end in reverse (`start_y`); tail-end in forward.
    tail_cap: Option<(f32, f32)>,
}

fn hold_layout(
    start_y: f32,
    end_y: f32,
    cap_height_top: f32,
    cap_height_bottom: f32,
    metrics: HoldLayoutMetrics,
) -> HoldLayout {
    let reversed = end_y < start_y;
    let flip_textures = reversed && metrics.flip_hold_body_when_reverse;
    let (mut y_head, mut y_tail) = if reversed {
        (end_y, start_y)
    } else {
        (start_y, end_y)
    };
    // Reverse always insets StopDrawingHoldBodyOffsetFromTail at the later
    // (screen-top) end, matching Etterna after DrawHold's Y swap. The
    // FlipHoldBodyWhenReverse flag only mirrors textures; it must not move
    // the inset onto the head, or body height changes per noteskin.
    if reversed {
        y_head -= metrics.stop_drawing_hold_body_offset_from_tail;
        y_tail -= metrics.start_drawing_hold_body_offset_from_head;
    } else {
        y_head += metrics.start_drawing_hold_body_offset_from_head;
        y_tail += metrics.stop_drawing_hold_body_offset_from_tail;
    }
    let cap_top = cap_height_top.max(0.0);
    let cap_bottom = cap_height_bottom.max(0.0);
    // Reverse paints the tail/bottomcap on the later-time end. Size that cap
    // from the tail sprite (not the topcap, which is often missing).
    let later_sprite_h = if reversed { cap_bottom } else { cap_top };
    let earlier_sprite_h = if reversed { cap_top } else { cap_bottom };
    // Etterna draws the bottom cap from the adjusted tail through the full
    // sprite height so the hold reaches the end row. If the sprite is shorter
    // than |StopDrawingHoldBodyOffsetFromTail|, extend to the real end row
    // instead of leaving a gap.
    let later_row = start_y.min(end_y);
    let earlier_row = start_y.max(end_y);
    let has_body = y_tail - y_head >= 1.0;
    // Etterna clips the bottom cap at the adjusted head (`y_start_pos =
    // max(y_start_pos, y_head)`). After the reverse Y swap that head-side
    // edge is `y_tail`. A short hold must not draw its tail past the head.
    let clip = if reversed { y_tail } else { y_head };
    let mut later_cap = if later_sprite_h >= 1.0 {
        let span = later_sprite_h.max((y_head - later_row).max(0.0));
        let top = y_head - span;
        let bottom = y_head.min(clip);
        (bottom - top >= 1.0).then_some((top, bottom))
    } else {
        None
    };
    let mut earlier_cap = if earlier_sprite_h >= 1.0 {
        let span = earlier_sprite_h.max((earlier_row - y_tail).max(0.0));
        let top = y_tail.max(clip);
        let bottom = y_tail + span;
        (bottom - top >= 1.0).then_some((top, bottom))
    } else {
        None
    };
    // Topcap and body are drawn only while `y_head < y_tail`. The head-side
    // cap is the topcap: later in forward scroll, earlier in reverse.
    if !has_body {
        if reversed {
            earlier_cap = None;
        } else {
            later_cap = None;
        }
    }
    HoldLayout {
        body: has_body.then_some((y_head, y_tail)),
        flip_textures,
        swap_end_caps: reversed,
        anchor_body_to_top: reversed && metrics.top_hold_anchor_when_reverse,
        head_cap: later_cap,
        tail_cap: earlier_cap,
    }
}

fn paint_hold_cap_span(
    skin: &EtternaNoteskin,
    painter: &egui::Painter,
    sprites: &[LoadedSprite],
    center_x: f32,
    cap_top: f32,
    cap_bottom: f32,
    width: f32,
    flip_texture: bool,
    anim_percent: f64,
    phase_base: u16,
    opacity: u8,
) {
    let height = cap_bottom - cap_top;
    if height < 1.0 {
        return;
    }
    for (sprite_index, sprite) in sprites.iter().enumerate() {
        let size = hold_part_size(sprite, width);
        if size.y < 1.0 {
            continue;
        }
        paint_hold_rect(
            skin,
            painter,
            phase_base + sprite_index as u16,
            sprite,
            Pos2::new(center_x, (cap_top + cap_bottom) * 0.5),
            Vec2::new(size.x, height),
            height / size.y,
            true,
            flip_texture,
            anim_percent,
            0,
            init_rgb_tint(sprite, opacity),
        );
    }
}

/// InitCommand `diffuse` tints a noteskin sprite. Opacity stays the editor's.
fn init_rgb_tint(sprite: &LoadedSprite, opacity: u8) -> Color32 {
    let rgb = sprite
        .actor
        .commands
        .get("init")
        .filter(|command| !command.trim().is_empty())
        .map(|command| pose_at(command, f32::MAX, 0.0).color)
        .unwrap_or([1.0, 1.0, 1.0, 1.0]);
    let channel = |value: f32| (value.clamp(0.0, 1.0) * 255.0).round() as u8;
    Color32::from_rgba_unmultiplied(channel(rgb[0]), channel(rgb[1]), channel(rgb[2]), opacity)
}

/// Screen y of the first body tile to visit: tiles are laid on a grid of
/// `tile_h` anchored at `anchor_y`, and tiles entirely above `clip_top` are
/// skipped.
fn first_hold_tile(body_top: f32, anchor_y: f32, tile_h: f32, clip_top: f32) -> f32 {
    if tile_h <= 0.0 {
        return body_top;
    }
    let from = body_top.max(clip_top);
    anchor_y + ((from - anchor_y) / tile_h).floor() * tile_h
}

fn hold_cell_uv(sprite: &LoadedSprite, color_index: usize, anim_percent: f64) -> Rect {
    let (column, row) = sprite_cell(
        sprite.actor.columns,
        sprite.actor.rows,
        sprite.actor.anim_frames,
        color_index,
        anim_percent,
        sprite.actor.base_frame,
    );
    let columns = sprite.actor.columns.max(1);
    let rows = sprite.actor.rows.max(1);
    let inset = Vec2::new(
        0.5 / sprite.texture.pixel_size.x.max(1.0),
        0.5 / sprite.texture.pixel_size.y.max(1.0),
    );
    Rect::from_min_max(
        Pos2::new(
            column as f32 / columns as f32 + inset.x,
            row as f32 / rows as f32 + inset.y,
        ),
        Pos2::new(
            (column + 1) as f32 / columns as f32 - inset.x,
            (row + 1) as f32 / rows as f32 - inset.y,
        ),
    )
}

#[allow(clippy::too_many_arguments)]
fn push_textured_quad(
    batch: &mut DrawBatch,
    texture_id: egui::TextureId,
    positions: [Pos2; 4],
    uvs: [Pos2; 4],
    tint: Color32,
) {
    const MAX_MESH_VERTICES: usize = 24_000;
    let needs_new = match batch.meshes.last() {
        Some(mesh) => mesh.texture_id != texture_id || mesh.vertices.len() + 4 > MAX_MESH_VERTICES,
        None => true,
    };
    if needs_new {
        batch.meshes.push(new_texture_mesh(texture_id));
    }
    let mesh = batch.meshes.last_mut().expect("mesh just allocated");
    push_quad(mesh, positions, uvs, tint);
}

fn new_texture_mesh(texture_id: egui::TextureId) -> egui::Mesh {
    let mut mesh = egui::Mesh::with_texture(texture_id);
    mesh.vertices.reserve(256);
    mesh.indices.reserve(384);
    mesh
}

fn push_quad(mesh: &mut egui::Mesh, positions: [Pos2; 4], uvs: [Pos2; 4], tint: Color32) {
    let start = mesh.vertices.len() as u32;
    for (position, uv) in positions.into_iter().zip(uvs) {
        mesh.vertices.push(egui::epaint::Vertex {
            pos: position,
            uv,
            color: tint,
        });
    }
    mesh.indices
        .extend_from_slice(&[start, start + 1, start + 2, start, start + 2, start + 3]);
}

fn append_textured_mesh(batch: &mut DrawBatch, mesh: egui::Mesh) {
    const MAX_MESH_VERTICES: usize = 24_000;
    if let Some(last) = batch.meshes.last_mut() {
        if last.texture_id == mesh.texture_id
            && last.vertices.len() + mesh.vertices.len() <= MAX_MESH_VERTICES
        {
            last.append(mesh);
            return;
        }
    }
    batch.meshes.push(mesh);
}

fn push_hold_mesh(segments: &mut Vec<HoldMeshSegment>, mesh: egui::Mesh, bounds: Rect) {
    let texture_id = mesh.texture_id;
    let must_preserve_order = segments.last().is_some_and(|segment| {
        let Some(texture_index) = segment
            .meshes
            .iter()
            .position(|bounded| bounded.mesh.texture_id == texture_id)
        else {
            return false;
        };
        segment.meshes[texture_index + 1..]
            .iter()
            .any(|bounded| bounded.bounds.intersects(bounds))
    });
    if segments.is_empty() || must_preserve_order {
        segments.push(HoldMeshSegment::default());
    }
    let segment = segments.last_mut().expect("segment just allocated");
    if let Some(bounded) = segment
        .meshes
        .iter_mut()
        .find(|bounded| bounded.mesh.texture_id == texture_id)
    {
        bounded.mesh.append(mesh);
        bounded.bounds = bounded.bounds.union(bounds);
    } else {
        segment.meshes.push(BoundedMesh { mesh, bounds });
    }
}

fn quad_bounds(positions: [Pos2; 4]) -> Rect {
    let mut min = positions[0];
    let mut max = positions[0];
    for position in &positions[1..] {
        min.x = min.x.min(position.x);
        min.y = min.y.min(position.y);
        max.x = max.x.max(position.x);
        max.y = max.y.max(position.y);
    }
    Rect::from_min_max(min, max)
}

fn color_slot(color: &str) -> u8 {
    match color {
        "4th" => 0,
        "8th" => 1,
        "12th" => 2,
        "16th" => 3,
        "24th" => 4,
        "32nd" => 5,
        "48th" => 6,
        "64th" => 7,
        "96th" | "192nd" => 8,
        _ => 7,
    }
}

fn hold_quad_geometry(
    sprite: &LoadedSprite,
    center: Pos2,
    size: Vec2,
    uv_height: f32,
    crop_from_end: bool,
    flip_v: bool,
    cell: Rect,
) -> Option<([Pos2; 4], [Pos2; 4])> {
    let uv_height = uv_height.clamp(0.05, 1.0);
    let (v_top, v_bottom) = if crop_from_end {
        (1.0 - uv_height, 1.0)
    } else {
        (0.0, uv_height)
    };
    hold_quad_v_span(sprite, center, size, v_top, v_bottom, flip_v, cell)
}

/// Quad covering `size` around `center`, textured with the vertical fraction
/// `v_top..v_bottom` of `cell`. With `flip_v` the texture is mirrored, so the
/// quad's top edge shows `v_bottom`.
#[allow(clippy::too_many_arguments)]
fn hold_quad_v_span(
    sprite: &LoadedSprite,
    center: Pos2,
    size: Vec2,
    v_top: f32,
    v_bottom: f32,
    flip_v: bool,
    cell: Rect,
) -> Option<([Pos2; 4], [Pos2; 4])> {
    if !sprite.actor.visible || size.x < 1.0 || size.y < 1.0 {
        return None;
    }
    let v_top = v_top.clamp(0.0, 1.0);
    let v_bottom = v_bottom.clamp(0.0, 1.0);
    let uv = Rect::from_min_max(
        Pos2::new(cell.left(), cell.top() + cell.height() * v_top),
        Pos2::new(cell.right(), cell.top() + cell.height() * v_bottom),
    );
    let half = size * 0.5;
    let rect = Rect::from_min_max(
        Pos2::new(center.x - half.x, center.y - half.y),
        Pos2::new(center.x + half.x, center.y + half.y),
    );
    let uvs = if flip_v {
        [
            uv.left_bottom(),
            uv.right_bottom(),
            uv.right_top(),
            uv.left_top(),
        ]
    } else {
        [
            uv.left_top(),
            uv.right_top(),
            uv.right_bottom(),
            uv.left_bottom(),
        ]
    };
    Some((
        [
            rect.left_top(),
            rect.right_top(),
            rect.right_bottom(),
            rect.left_bottom(),
        ],
        uvs,
    ))
}

/// How the body texture is mapped onto the hold body.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct HoldBodyTexture {
    /// Mirror the texture vertically (`FlipHoldBodyWhenReverse`).
    flip_v: bool,
    /// Align the tile grid to the body's screen-top edge instead of its
    /// screen-bottom edge (`TopHoldAnchorWhenReverse`).
    anchor_top: bool,
    /// Stretch one copy of the texture over the body (`UseStretchHolds`).
    stretch: bool,
}

/// Tiles covering `body_top..body_bottom`, each as `(top, bottom, f_top,
/// f_bottom)` where the `f` values are the fraction of the tile covered,
/// measured from the tile's top. Tiles entirely outside
/// `clip_top..clip_bottom` are skipped.
fn hold_body_tiles(
    body_top: f32,
    body_bottom: f32,
    tile_h: f32,
    texture: HoldBodyTexture,
    clip_top: f32,
    clip_bottom: f32,
) -> Vec<(f32, f32, f32, f32)> {
    let mut tiles = Vec::new();
    if body_bottom - body_top < 1.0 || body_bottom < clip_top || body_top > clip_bottom {
        return tiles;
    }
    let tile_h = if texture.stretch {
        body_bottom - body_top
    } else {
        tile_h.max(1.0)
    };
    let anchor_y = if texture.anchor_top {
        body_top
    } else {
        body_bottom
    };
    let mut y = first_hold_tile(body_top, anchor_y, tile_h, clip_top);
    while y < body_bottom && y < clip_bottom {
        let tile_end = y + tile_h;
        let top = y.max(body_top);
        let bottom = tile_end.min(body_bottom);
        if bottom - top >= 1.0 {
            tiles.push((top, bottom, (top - y) / tile_h, (bottom - y) / tile_h));
        }
        y = tile_end;
    }
    tiles
}

#[allow(clippy::too_many_arguments)]
fn paint_hold_tiles(
    skin: &EtternaNoteskin,
    painter: &egui::Painter,
    phase: u16,
    sprite: &LoadedSprite,
    center_x: f32,
    body_top: f32,
    body_bottom: f32,
    dest_width: f32,
    texture: HoldBodyTexture,
    anim_percent: f64,
    color_index: usize,
    tint: Color32,
    clip: Rect,
) {
    if !sprite.actor.visible {
        return;
    }
    let size = hold_part_size(sprite, dest_width);
    let tiles = hold_body_tiles(
        body_top,
        body_bottom,
        size.y,
        texture,
        clip.top(),
        clip.bottom(),
    );
    if tiles.is_empty() {
        return;
    }
    let cell = hold_cell_uv(sprite, color_index, anim_percent);
    let texture_id = sprite.texture.handle.id();
    let mut mesh = new_texture_mesh(texture_id);
    let mut mesh_bounds: Option<Rect> = None;
    for (top, bottom, f_top, f_bottom) in tiles {
        // Tile fractions are measured from the tile's top; a mirrored texture
        // shows them from its bottom.
        let (v_top, v_bottom) = if texture.flip_v {
            (1.0 - f_bottom, 1.0 - f_top)
        } else {
            (f_top, f_bottom)
        };
        if let Some((positions, uvs)) = hold_quad_v_span(
            sprite,
            Pos2::new(center_x, (top + bottom) * 0.5),
            Vec2::new(size.x, bottom - top),
            v_top,
            v_bottom,
            texture.flip_v,
            cell,
        ) {
            let bounds = quad_bounds(positions);
            mesh_bounds = Some(mesh_bounds.map_or(bounds, |current| current.union(bounds)));
            push_quad(&mut mesh, positions, uvs, tint);
        }
    }
    if let Some(bounds) = mesh_bounds {
        skin.emit_hold_mesh(painter, phase, mesh, bounds);
    }
}

#[allow(clippy::too_many_arguments)]
fn paint_hold_rect(
    skin: &EtternaNoteskin,
    painter: &egui::Painter,
    phase: u16,
    sprite: &LoadedSprite,
    center: Pos2,
    size: Vec2,
    uv_height: f32,
    crop_from_end: bool,
    flip_v: bool,
    anim_percent: f64,
    color_index: usize,
    tint: Color32,
) {
    if !sprite.actor.visible || size.x < 1.0 || size.y < 1.0 {
        return;
    }
    let Some((positions, uvs)) = hold_quad_geometry(
        sprite,
        center,
        size,
        uv_height,
        crop_from_end,
        flip_v,
        hold_cell_uv(sprite, color_index, anim_percent),
    ) else {
        return;
    };
    skin.emit_hold_quad(
        painter,
        phase,
        sprite.texture.handle.id(),
        positions,
        uvs,
        tint,
    );
}

pub fn noteskin_game_and_buttons(step_type: &str) -> Option<(&'static str, Vec<&'static str>)> {
    let value = step_type.trim().to_ascii_lowercase();
    let result = match value.as_str() {
        "dance-single" => ("dance", vec!["Left", "Down", "Up", "Right"]),
        "dance-solo" => (
            "dance",
            vec!["Left", "UpLeft", "Down", "Up", "UpRight", "Right"],
        ),
        "dance-double" | "dance-couple" | "dance-routine" => (
            "dance",
            vec!["Left", "Down", "Up", "Right", "Left", "Down", "Up", "Right"],
        ),
        "pump-single" => (
            "pump",
            vec!["DownLeft", "UpLeft", "Center", "UpRight", "DownRight"],
        ),
        "pump-halfdouble" => (
            "pump",
            vec![
                "UpRight",
                "DownRight",
                "Center",
                "Center",
                "DownLeft",
                "UpLeft",
            ],
        ),
        "pump-double" | "pump-couple" | "pump-routine" => (
            "pump",
            vec![
                "DownLeft",
                "UpLeft",
                "Center",
                "UpRight",
                "DownRight",
                "DownLeft",
                "UpLeft",
                "Center",
                "UpRight",
                "DownRight",
            ],
        ),
        "kb7-single" => (
            "kb7",
            vec!["Key1", "Key2", "Key3", "Key4", "Key5", "Key6", "Key7"],
        ),
        "beat-single5" => (
            "beat",
            vec!["Scratch", "Key1", "Key2", "Key3", "Key4", "Key5"],
        ),
        "beat-single7" | "beat-single" => (
            "beat",
            vec![
                "Scratch", "Key1", "Key2", "Key3", "Key4", "Key5", "Key6", "Key7",
            ],
        ),
        "beat-double5" => (
            "beat",
            vec![
                "Scratch", "Key1", "Key2", "Key3", "Key4", "Key5", "Scratch", "Key1", "Key2",
                "Key3", "Key4", "Key5",
            ],
        ),
        "beat-double7" | "beat-double" => (
            "beat",
            vec![
                "Scratch", "Key1", "Key2", "Key3", "Key4", "Key5", "Key6", "Key7", "Scratch",
                "Key1", "Key2", "Key3", "Key4", "Key5", "Key6", "Key7",
            ],
        ),
        "pnm-five" | "popn-five" => (
            "popn",
            vec![
                "Left Yellow",
                "Left Blue",
                "Red",
                "Right Blue",
                "Right Yellow",
            ],
        ),
        "pnm-nine" | "popn-nine" | "pnm-single" | "popn-single" => (
            "popn",
            vec![
                "Left White",
                "Left Yellow",
                "Left Green",
                "Left Blue",
                "Red",
                "Right Blue",
                "Right Green",
                "Right Yellow",
                "Right White",
            ],
        ),
        _ => return None,
    };
    Some(result)
}

fn animation_percent(playing: bool, length: f64, value: f64) -> f64 {
    if !playing || length <= 0.0 {
        return 0.0;
    }
    value.rem_euclid(length) / length
}

fn sprite_cell(
    columns: usize,
    rows: usize,
    anim_frames: usize,
    color_index: usize,
    anim_percent: f64,
    base_frame: usize,
) -> (usize, usize) {
    let columns = columns.max(1);
    let rows = rows.max(1);
    let cells = columns.saturating_mul(rows);
    if anim_frames > columns {
        let anim_frames = anim_frames.clamp(1, cells);
        let frame =
            (base_frame + (anim_percent * anim_frames as f64).floor() as usize) % anim_frames;
        return (frame % columns, frame / columns);
    }
    let anim_frames = anim_frames.clamp(1, columns);
    let column = (base_frame + (anim_percent * anim_frames as f64).floor() as usize) % anim_frames;
    // Denominator colors are ordered 4th..64th, then 96th/192nd. A sheet that
    // stops at 64ths has no later row; clamp to that last row (Etterna clamps
    // to NoteColorCount - 1) instead of wrapping back onto the 4th.
    let row = color_index.min(rows - 1);
    (column, row)
}

fn metric_f64(metrics: &super::manager::IniMetrics, button: &str, key: &str) -> Option<f64> {
    metrics
        .get_with_note_display_fallback(button, key)?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

fn metric_flag(metrics: &super::manager::IniMetrics, button: &str, key: &str) -> Option<bool> {
    let value = metrics
        .get_with_note_display_fallback(button, key)?
        .split_whitespace()
        .next()?
        .to_ascii_lowercase();
    match value.as_str() {
        "0" | "false" | "no" | "off" => Some(false),
        "1" | "true" | "yes" | "on" => Some(true),
        _ => None,
    }
}

fn note_color(row: i64) -> &'static str {
    match crate::assets::quantization_for_row(row) {
        4 => "4th",
        8 => "8th",
        12 => "12th",
        16 => "16th",
        24 => "24th",
        32 => "32nd",
        48 => "48th",
        64 => "64th",
        96 => "96th",
        _ => "192nd",
    }
}

/// Texture row for rhythm-colored notes. Matches Etterna `GetNoteType` /
/// `BeatToNoteType` indexing used with `NoteColorType_Denominator`, not the
/// editor's separate 96th label in `quantization_for_row`.
fn note_color_index(row: i64) -> usize {
    let row = row.rem_euclid(crate::model::ROWS_PER_BEAT as i64);
    if row == 0 {
        0
    } else if row % 24 == 0 {
        1
    } else if row % 16 == 0 {
        2
    } else if row % 12 == 0 {
        3
    } else if row % 8 == 0 {
        4
    } else if row % 6 == 0 {
        5
    } else if row % 4 == 0 {
        6
    } else if row % 3 == 0 {
        7
    } else {
        8
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_color_index_uses_etterna_denominator_rows() {
        assert_eq!(note_color_index(0), 0);
        assert_eq!(note_color_index(24), 1);
        assert_eq!(note_color_index(12), 3);
        assert_eq!(note_color_index(3), 7, "64ths use row 7, not 192nds");
        assert_eq!(note_color_index(2), 8, "96ths share the 192nd texture row");
        assert_eq!(note_color_index(1), 8, "192nds use row 8");
    }

    #[test]
    fn maps_supported_game_modes_to_etterna_buttons() {
        assert_eq!(
            noteskin_game_and_buttons("dance-single").unwrap().1,
            vec!["Left", "Down", "Up", "Right"]
        );
        assert_eq!(noteskin_game_and_buttons("pump-single").unwrap().1.len(), 5);
        assert_eq!(noteskin_game_and_buttons("kb7-single").unwrap().1.len(), 7);
        assert_eq!(noteskin_game_and_buttons("beat-single7").unwrap().0, "beat");
        assert_eq!(noteskin_game_and_buttons("pnm-nine").unwrap().1.len(), 9);
        assert_eq!(
            noteskin_game_and_buttons("pnm-nine").unwrap().1[0],
            "Left White"
        );
        assert_eq!(noteskin_game_and_buttons("popn-nine").unwrap().1.len(), 9);
        assert_eq!(
            noteskin_game_and_buttons("pnm-five").unwrap().1,
            vec![
                "Left Yellow",
                "Left Blue",
                "Red",
                "Right Blue",
                "Right Yellow"
            ]
        );
    }

    #[test]
    fn preferred_noteskin_falls_back_to_default_per_game() {
        let mut selections = default_noteskin_selections();
        selections.insert("pump".to_owned(), "delta".to_owned());
        assert_eq!(preferred_noteskin(&selections, "pump"), "delta");
        assert_eq!(preferred_noteskin(&selections, "dance"), "standard-note");
        assert_eq!(preferred_noteskin(&selections, "beat"), "default");
        assert_eq!(preferred_noteskin(&BTreeMap::new(), "dance"), "standard-note");
        assert_eq!(preferred_noteskin(&BTreeMap::new(), "pump"), "default");
        assert_eq!(preferred_noteskin(&BTreeMap::new(), "popn"), "standard-popn");
    }

    #[test]
    fn resolve_noteskin_name_drops_skins_that_are_no_longer_installed() {
        let available = vec!["default".to_owned(), "delta".to_owned()];
        assert_eq!(
            resolve_noteskin_name(&available, "delta").as_deref(),
            Some("delta")
        );
        assert_eq!(
            resolve_noteskin_name(&available, "MissingSkin").as_deref(),
            Some("delta")
        );
        assert_eq!(
            resolve_noteskin_name(&["orbital".to_owned()], "MissingSkin").as_deref(),
            Some("orbital")
        );
        assert_eq!(
            resolve_noteskin_name(&["default".to_owned()], "MissingSkin").as_deref(),
            Some("default")
        );
        assert_eq!(resolve_noteskin_name(&[], "delta"), None);
    }

    #[test]
    fn noteskin_menu_hides_default_when_named_skins_exist() {
        assert_eq!(
            noteskin_menu_names(&["default".to_owned(), "Delta".to_owned()]),
            vec!["Delta".to_owned()]
        );
        assert_eq!(
            noteskin_menu_names(&[
                "Default".to_owned(),
                "delta".to_owned(),
                "Midare++".to_owned()
            ]),
            vec!["delta".to_owned(), "Midare++".to_owned()]
        );
        assert_eq!(
            noteskin_menu_names(&["default".to_owned()]),
            vec!["default".to_owned()]
        );
        assert!(noteskin_menu_names(&[]).is_empty());
        assert_eq!(
            resolve_noteskin_name(
                &[
                    "default".to_owned(),
                    "Delta".to_owned(),
                    "Wafles3-Fixed".to_owned()
                ],
                "default"
            )
            .as_deref(),
            Some("Delta")
        );
    }

    #[test]
    fn legacy_noteskin_preference_migrates_to_default() {
        let selection: NoteskinSelection =
            serde_json::from_str(r#""classic""#).expect("legacy selection");
        assert_eq!(selection, NoteskinSelection::default());
    }

    #[test]
    fn textured_quad_batch_keeps_draw_order_across_texture_changes() {
        let a = egui::TextureId::Managed(1);
        let b = egui::TextureId::Managed(2);
        let mut batch = DrawBatch { meshes: Vec::new() };
        let pos = [Pos2::ZERO; 4];
        let uv = [Pos2::ZERO; 4];
        push_textured_quad(&mut batch, a, pos, uv, Color32::WHITE);
        push_textured_quad(&mut batch, a, pos, uv, Color32::WHITE);
        push_textured_quad(&mut batch, b, pos, uv, Color32::WHITE);
        push_textured_quad(&mut batch, a, pos, uv, Color32::WHITE);
        assert_eq!(batch.meshes.len(), 3);
        assert_eq!(batch.meshes[0].texture_id, a);
        assert_eq!(batch.meshes[0].vertices.len(), 8);
        assert_eq!(batch.meshes[1].texture_id, b);
        assert_eq!(batch.meshes[1].vertices.len(), 4);
        assert_eq!(batch.meshes[2].texture_id, a);
        assert_eq!(batch.meshes[2].vertices.len(), 4);
    }

    #[test]
    fn missing_elements_and_mode_switches_do_not_reload_every_frame() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let mut skin = EtternaNoteskin::new(vec![root]);
        let context = egui::Context::default();
        assert!(skin.prepare("dance-single"));
        assert!(skin.prepare("dance-single"));
        let first = skin.loaded_element(&context, 0, "Tap Nonexistent", "4th");
        assert!(first.is_none());
        let key = (0_u8, "Tap Nonexistent", color_slot("4th"));
        assert!(matches!(skin.actors.borrow().get(&key), Some(None)));
        assert!(skin
            .loaded_element(&context, 0, "Tap Note", "4th")
            .is_some());

        assert!(skin.prepare("pump-single"));
        assert_eq!(skin.buttons.len(), 5);
        assert!(skin.prepared.contains_key("dance-single"));
        assert!(skin.prepare("dance-single"));
        assert_eq!(skin.buttons.len(), 4);
        // The parked cache came back with both the hit and the recorded miss.
        assert!(matches!(skin.actors.borrow().get(&key), Some(None)));
        assert!(matches!(
            skin.actors
                .borrow()
                .get(&(0_u8, "Tap Note", color_slot("4th"))),
            Some(Some(_))
        ));
    }

    #[test]
    fn hold_body_offsets_scale_with_note_width() {
        let metrics = HoldLayoutMetrics::default();
        assert_eq!(
            metrics.scaled_to_note_width(64.0).stop_drawing_hold_body_offset_from_tail,
            -32.0
        );
        assert_eq!(
            metrics.scaled_to_note_width(32.0).stop_drawing_hold_body_offset_from_tail,
            -16.0
        );
        let small = metrics.scaled_to_note_width(32.0);
        let layout = hold_layout(100.0, 300.0, 16.0, 16.0, small);
        assert_eq!(layout.body, Some((100.0, 284.0)));
        assert_eq!(layout.tail_cap, Some((284.0, 300.0)));
    }

    #[test]
    fn disabled_lift_animation_stays_on_the_first_frame() {
        let mut skin = EtternaNoteskin::new(Vec::new());
        skin.set_clock(true, 0.5, 0.5);
        assert!((skin.element_animation_percent("Tap Lift", 0) - 0.5).abs() < 1e-9);
        skin.set_lift_animation_disabled(true);
        assert_eq!(skin.element_animation_percent("Tap Lift", 0), 0.0);
        assert!((skin.element_animation_percent("Tap Note", 0) - 0.5).abs() < 1e-9);
        skin.set_lift_animation_disabled(false);
        assert!((skin.element_animation_percent("Tap Lift", 0) - 0.5).abs() < 1e-9);
    }

    #[test]
    fn hold_body_draw_options_override_noteskin_offsets() {
        assert_eq!(HoldBodyDrawOptions::default().offset_override(), None);
        let custom = HoldBodyDrawOptions {
            use_noteskin_defaults: false,
            start_drawing_hold_body_offset_from_head: 4.0,
            stop_drawing_hold_body_offset_from_tail: -8.0,
        };
        assert_eq!(custom.offset_override(), Some((4.0, -8.0)));

        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let mut skin = EtternaNoteskin::new(vec![root]);
        assert!(skin.prepare("dance-single"));
        let from_skin = skin.hold_layout_metrics(0).stop_drawing_hold_body_offset_from_tail;
        skin.set_hold_body_draw_options(custom);
        assert_eq!(
            skin.hold_layout_metrics(0).start_drawing_hold_body_offset_from_head,
            4.0
        );
        assert_eq!(
            skin.hold_layout_metrics(0).stop_drawing_hold_body_offset_from_tail,
            -8.0
        );
        skin.set_hold_body_draw_options(HoldBodyDrawOptions::default());
        assert_eq!(
            skin.hold_layout_metrics(0).stop_drawing_hold_body_offset_from_tail,
            from_skin
        );
    }

    #[test]
    fn hold_tail_cap_extends_past_the_tail_row_like_etterna() {
        let metrics = HoldLayoutMetrics::default();
        let forward = hold_layout(100.0, 300.0, 32.0, 32.0, metrics);
        assert_eq!(forward.body, Some((100.0, 268.0)));
        assert_eq!(forward.tail_cap, Some((268.0, 300.0)));
        assert_eq!(forward.head_cap, Some((68.0, 100.0)));
    }

    #[test]
    fn hold_tail_cap_reaches_the_end_row_when_the_sprite_is_shorter_than_the_offset() {
        let metrics = HoldLayoutMetrics::default();
        let forward = hold_layout(100.0, 300.0, 16.0, 16.0, metrics);
        assert_eq!(forward.body, Some((100.0, 268.0)));
        assert_eq!(forward.tail_cap, Some((268.0, 300.0)));
        let reverse = hold_layout(300.0, 100.0, 16.0, 16.0, metrics);
        assert_eq!(reverse.body, Some((132.0, 300.0)));
        assert_eq!(reverse.head_cap, Some((100.0, 132.0)));
    }

    #[test]
    fn reverse_scroll_hold_keeps_ada3cf4_geometry_and_swaps_caps() {
        let metrics = HoldLayoutMetrics::default();
        let reverse = hold_layout(300.0, 100.0, 32.0, 32.0, metrics);
        assert_eq!(reverse.body, Some((132.0, 300.0)));
        assert_eq!(reverse.head_cap, Some((100.0, 132.0)));
        assert_eq!(reverse.tail_cap, Some((300.0, 332.0)));
        assert!(reverse.swap_end_caps);
        assert!(!reverse.flip_textures);
        assert_eq!(reverse.head_cap.unwrap().1, reverse.body.unwrap().0);
        assert_eq!(reverse.body.unwrap().1, reverse.tail_cap.unwrap().0);
    }

    #[test]
    fn reverse_scroll_draws_the_tail_cap_without_a_topcap_sprite() {
        let metrics = HoldLayoutMetrics::default();
        let reverse = hold_layout(300.0, 100.0, 0.0, 32.0, metrics);
        assert_eq!(reverse.body, Some((132.0, 300.0)));
        assert_eq!(reverse.head_cap, Some((100.0, 132.0)));
        assert_eq!(reverse.tail_cap, None);
        assert!(reverse.swap_end_caps);
    }

    #[test]
    fn short_hold_tail_caps_never_extend_before_the_head() {
        let metrics = HoldLayoutMetrics::default();
        let short = hold_layout(100.0, 120.0, 32.0, 32.0, metrics);
        assert_eq!(short.body, None);
        assert_eq!(short.tail_cap, Some((100.0, 120.0)));
        assert_eq!(short.head_cap, None);
    }

    #[test]
    fn short_hold_in_reverse_clips_the_tail_at_the_head() {
        for flip in [false, true] {
            let metrics = HoldLayoutMetrics {
                flip_hold_body_when_reverse: flip,
                ..HoldLayoutMetrics::default()
            };
            let short = hold_layout(300.0, 280.0, 32.0, 32.0, metrics);
            assert_eq!(short.body, None, "flip={flip}");
            assert_eq!(short.tail_cap, None, "flip={flip}");
            let (top, bottom) = short.head_cap.expect("clipped tail cap");
            assert!(top >= 280.0 - f32::EPSILON, "flip={flip}");
            assert!(
                (bottom - 300.0).abs() < f32::EPSILON,
                "cap crossed the head row, flip={flip}"
            );
            assert_eq!(short.flip_textures, flip);
        }
    }

    #[test]
    fn zero_length_hold_draws_nothing_past_the_head() {
        let metrics = HoldLayoutMetrics::default();
        let forward = hold_layout(100.0, 100.0, 32.0, 32.0, metrics);
        assert_eq!(forward.body, None);
        assert_eq!(forward.head_cap, None);
        assert_eq!(forward.tail_cap, None);
        // Equal rows are not the reverse branch (`end_y < start_y`). A hold
        // that is only a fraction of a pixel still takes that branch.
        let reverse = hold_layout(100.0, 99.5, 32.0, 32.0, metrics);
        assert_eq!(reverse.body, None);
        assert_eq!(reverse.tail_cap, None);
        if let Some((top, bottom)) = reverse.head_cap {
            assert!(bottom <= 100.0 + f32::EPSILON, "cap crossed the head");
            assert!(bottom - top < 1.0 || top <= bottom);
        }
    }

    #[test]
    fn hold_batch_only_reorders_non_overlapping_texture_quads() {
        let a = egui::TextureId::Managed(1);
        let b = egui::TextureId::Managed(2);
        let uv = [Pos2::ZERO; 4];
        let quad = |left: f32, right: f32| {
            [
                Pos2::new(left, 0.0),
                Pos2::new(right, 0.0),
                Pos2::new(right, 10.0),
                Pos2::new(left, 10.0),
            ]
        };
        let mut segments = Vec::new();
        let push = |segments: &mut Vec<HoldMeshSegment>, texture, positions| {
            let bounds = quad_bounds(positions);
            let mut mesh = new_texture_mesh(texture);
            push_quad(&mut mesh, positions, uv, Color32::WHITE);
            push_hold_mesh(segments, mesh, bounds);
        };
        push(&mut segments, a, quad(0.0, 10.0));
        push(&mut segments, b, quad(20.0, 30.0));
        push(&mut segments, a, quad(40.0, 50.0));
        assert_eq!(segments.len(), 1);
        assert_eq!(segments[0].meshes[0].mesh.vertices.len(), 8);

        push(&mut segments, a, quad(25.0, 35.0));
        assert_eq!(segments.len(), 2);
        assert_eq!(segments[1].meshes[0].mesh.texture_id, a);
    }

    #[test]
    fn hold_body_tiles_keep_texture_aspect() {
        let cell = Vec2::new(128.0, 64.0);
        let dest_width = 64.0;
        let tile_height = dest_width * cell.y / cell.x;
        assert!((tile_height - 32.0).abs() < f32::EPSILON);
        // Grid anchored at the body top: the first tile starts at the body
        // top, or at the first grid line above the clip.
        assert!((first_hold_tile(0.0, 0.0, 32.0, -10.0) - 0.0).abs() < f32::EPSILON);
        assert!((first_hold_tile(0.0, 0.0, 32.0, 70.0) - 64.0).abs() < f32::EPSILON);
        assert!((first_hold_tile(10.0, 10.0, 32.0, 10.0) - 10.0).abs() < f32::EPSILON);
        // Grid anchored at the body bottom: tiles count back from there.
        assert!((first_hold_tile(0.0, 100.0, 32.0, -10.0) - -28.0).abs() < f32::EPSILON);
        assert!((first_hold_tile(0.0, 100.0, 32.0, 70.0) - 68.0).abs() < f32::EPSILON);
    }

    fn default_skin_hold_metrics() -> HoldLayoutMetrics {
        // dance/Delta, kb7/default, pump/default, …
        HoldLayoutMetrics {
            flip_hold_body_when_reverse: true,
            flip_head_and_tail_when_reverse: true,
            top_hold_anchor_when_reverse: false,
            use_stretch_holds: false,
            start_drawing_hold_body_offset_from_head: 0.0,
            stop_drawing_hold_body_offset_from_tail: -32.0,
        }
    }

    #[test]
    fn hold_body_tiles_anchor_to_the_bottom_unless_told_otherwise() {
        let bottom_anchored = HoldBodyTexture {
            flip_v: false,
            anchor_top: false,
            stretch: false,
        };
        // 100px body, 32px tiles: the partial tile sits at the head and
        // shows the bottom of the texture, so the tail tile is a full one.
        let tiles = hold_body_tiles(0.0, 100.0, 32.0, bottom_anchored, -1000.0, 1000.0);
        assert_eq!(tiles.len(), 4);
        assert_eq!(tiles[0].0, 0.0);
        assert_eq!(tiles[0].1, 4.0);
        assert!((tiles[0].2 - 28.0 / 32.0).abs() < 1e-5);
        assert_eq!(tiles[0].3, 1.0);
        assert_eq!(tiles[3], (68.0, 100.0, 0.0, 1.0));

        let top_anchored = HoldBodyTexture {
            anchor_top: true,
            ..bottom_anchored
        };
        let tiles = hold_body_tiles(0.0, 100.0, 32.0, top_anchored, -1000.0, 1000.0);
        assert_eq!(tiles.len(), 4);
        assert_eq!(tiles[0], (0.0, 32.0, 0.0, 1.0));
        assert_eq!(tiles[3].0, 96.0);
        assert_eq!(tiles[3].1, 100.0);
        assert_eq!(tiles[3].2, 0.0);
        assert!((tiles[3].3 - 4.0 / 32.0).abs() < 1e-5);

        // Stretch holds use a single tile spanning the body.
        let stretched = HoldBodyTexture {
            stretch: true,
            ..bottom_anchored
        };
        assert_eq!(
            hold_body_tiles(0.0, 100.0, 32.0, stretched, -1000.0, 1000.0),
            vec![(0.0, 100.0, 0.0, 1.0)]
        );

        // Clipping skips whole tiles but keeps the grid.
        let tiles = hold_body_tiles(0.0, 100.0, 32.0, bottom_anchored, 40.0, 1000.0);
        assert_eq!(tiles.first().map(|tile| tile.0), Some(36.0));
    }

    #[test]
    fn flipped_body_textures_are_mirrored_in_uv_space() {
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let mut skin = EtternaNoteskin::new(vec![root]);
        let context = egui::Context::default();
        assert!(skin.prepare("dance-single"));
        let sprites = skin
            .loaded_element(&context, 0, "Hold Body Active", "4th")
            .expect("dance/default hold body");
        let sprite = sprites.first().expect("one sprite");
        let cell = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
        let (_, plain) = hold_quad_v_span(
            sprite,
            Pos2::new(0.0, 0.0),
            Vec2::splat(10.0),
            0.25,
            1.0,
            false,
            cell,
        )
        .unwrap();
        assert!((plain[0].y - 0.25).abs() < 1e-6);
        assert!((plain[2].y - 1.0).abs() < 1e-6);
        let (_, flipped) = hold_quad_v_span(
            sprite,
            Pos2::new(0.0, 0.0),
            Vec2::splat(10.0),
            0.25,
            1.0,
            true,
            cell,
        )
        .unwrap();
        // The quad's top edge now shows the texture bottom.
        assert!((flipped[0].y - 1.0).abs() < 1e-6);
        assert!((flipped[2].y - 0.25).abs() < 1e-6);
    }

    #[test]
    fn hold_layout_honours_reverse_flags() {
        let metrics = default_skin_hold_metrics();
        // Forward scroll: body to adjusted tail row, tail cap extends below it.
        let forward = hold_layout(100.0, 300.0, 32.0, 32.0, metrics);
        assert_eq!(forward.body, Some((100.0, 268.0)));
        assert!(!forward.flip_textures);
        assert!(!forward.anchor_body_to_top);
        assert_eq!(forward.tail_cap, Some((268.0, 300.0)));

        // Reverse: tail inset is always at the later-time end; FlipHoldBody
        // WhenReverse only mirrors textures.
        let flipped = hold_layout(300.0, 100.0, 32.0, 32.0, metrics);
        assert_eq!(flipped.body, Some((132.0, 300.0)));
        assert!(flipped.flip_textures);
        assert!(flipped.swap_end_caps);
        assert!(!flipped.anchor_body_to_top);
        assert_eq!(flipped.head_cap, Some((100.0, 132.0)));
        assert_eq!(flipped.tail_cap, Some((300.0, 332.0)));
        assert_eq!(flipped.head_cap.unwrap().1, flipped.body.unwrap().0);
        assert_eq!(flipped.body.unwrap().1, flipped.tail_cap.unwrap().0);

        let legacy = hold_layout(
            300.0,
            100.0,
            32.0,
            32.0,
            HoldLayoutMetrics {
                flip_hold_body_when_reverse: false,
                ..metrics
            },
        );
        assert_eq!(legacy.body, Some((132.0, 300.0)));
        assert!(!legacy.flip_textures);
        assert!(legacy.swap_end_caps);
        assert_eq!(legacy.head_cap, Some((100.0, 132.0)));
        assert_eq!(legacy.tail_cap, Some((300.0, 332.0)));

        let anchored = HoldLayoutMetrics {
            top_hold_anchor_when_reverse: true,
            ..metrics
        };
        assert!(hold_layout(300.0, 100.0, 32.0, 32.0, anchored).anchor_body_to_top);
        assert!(!hold_layout(100.0, 300.0, 32.0, 32.0, anchored).anchor_body_to_top);
    }

    #[test]
    fn hold_layout_metrics_prefer_the_button_section() {
        let metrics = super::super::manager::IniMetrics::parse_str(
            "[NoteDisplay]\nFlipHoldBodyWhenReverse=1\nFlipHeadAndTailWhenReverse=1\n\
             TopHoldAnchorWhenReverse=0\n[UpLeft]\nTopHoldAnchorWhenReverse=1\nUseStretchHolds=1\n",
        );

        let down = HoldLayoutMetrics::from_metrics(&metrics, "Down");
        assert!(down.flip_hold_body_when_reverse);
        assert!(down.flip_head_and_tail_when_reverse);
        assert!(!down.top_hold_anchor_when_reverse);
        assert!(!down.use_stretch_holds);

        let up_left = HoldLayoutMetrics::from_metrics(&metrics, "UpLeft");
        assert!(up_left.flip_hold_body_when_reverse);
        assert!(up_left.top_hold_anchor_when_reverse);
        assert!(up_left.use_stretch_holds);

        // Missing keys fall back to the common skin's defaults.
        let empty = super::super::manager::IniMetrics::default();
        assert_eq!(
            HoldLayoutMetrics::from_metrics(&empty, "Down"),
            HoldLayoutMetrics::default()
        );

        // Real skins: dance/default flips in reverse; kb7/default also anchors
        // to the top, and kb7/retrobar inherits that through the game's
        // default skin (Etterna's implicit fallback chain).
        let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("Noteskins");
        let mut skin = EtternaNoteskin::new(vec![root]);
        skin.set_selections(BTreeMap::from([("dance".to_owned(), "Delta".to_owned())]));
        assert!(skin.prepare("dance-single"));
        assert_eq!(skin.hold_layout.len(), 4);
        assert_eq!(skin.hold_layout_metrics(1), default_skin_hold_metrics());
        assert!(!skin.hold_head_at_tail_when_reversed(0));

        skin.set_selections(BTreeMap::from([("kb7".to_owned(), "default".to_owned())]));
        assert!(skin.prepare("kb7-single"));
        assert!(skin.hold_layout_metrics(3).top_hold_anchor_when_reverse);
        assert!(skin.hold_layout_metrics(3).flip_hold_body_when_reverse);

        skin.set_selections(BTreeMap::from([("popn".to_owned(), "default".to_owned())]));
        assert!(skin.prepare("pnm-nine"));
        assert_eq!(skin.buttons.len(), 9);
        assert!(skin.prepare("pnm-five"));
        assert_eq!(skin.buttons.len(), 5);

        skin.set_selections(BTreeMap::from([(
            "popn".to_owned(),
            "standard-popn".to_owned(),
        )]));
        assert!(skin.prepare("pnm-nine"));
        assert_eq!(skin.buttons.len(), 9);
        assert!(skin.prepare("pnm-five"));
        assert_eq!(skin.buttons.len(), 5);

        skin.set_selections(BTreeMap::from([("kb7".to_owned(), "retrobar".to_owned())]));
        assert!(skin.prepare("kb7-single"));
        assert!(skin.hold_layout_metrics(0).top_hold_anchor_when_reverse);
        assert!(!skin.hold_head_at_tail_when_reversed(0));

        // No skin loaded: nothing is relocated.
        assert!(!skin.prepare("unknown-mode"));
        assert!(!skin.hold_head_at_tail_when_reversed(0));
    }

    #[test]
    fn four_by_two_mine_plays_all_eight_frames() {
        assert_eq!(sprite_cell(4, 2, 8, 3, 0.0, 0), (0, 0));
        assert_eq!(sprite_cell(4, 2, 8, 3, 0.5, 0), (0, 1));
        assert_eq!(sprite_cell(4, 2, 8, 0, 0.99, 0), (3, 1));
    }

    #[test]
    fn eight_by_eight_sheet_uses_columns_for_frames_and_rows_for_snaps() {
        assert_eq!(sprite_cell(8, 8, 8, 3, 0.0, 0), (0, 3));
        assert_eq!(sprite_cell(8, 8, 8, 3, 0.5, 0), (4, 3));
        assert_eq!(sprite_cell(1, 8, 1, 5, 0.75, 0), (0, 5));
        assert_eq!(sprite_cell(8, 1, 8, 5, 0.25, 0), (2, 0));
        assert_eq!(
            sprite_cell(8, 8, 8, 8, 0.0, 0),
            (0, 7),
            "96ths and 192nds without a dedicated row use the 64th graphic"
        );
        assert_eq!(
            sprite_cell(1, 9, 1, 8, 0.0, 0),
            (0, 8),
            "a ninth row stays the dedicated 96th/192nd graphic"
        );
    }

    #[test]
    fn animation_length_metric_limits_frames_on_wider_sheet() {
        assert_eq!(sprite_cell(8, 8, 4, 0, 0.0, 0), (0, 0));
        assert_eq!(sprite_cell(8, 8, 4, 1, 0.5, 0), (2, 1));
        assert_eq!(sprite_cell(8, 8, 4, 0, 0.99, 0), (3, 0));
    }

    #[test]
    fn noteskin_animation_freezes_on_first_frame_when_not_playing() {
        assert_eq!(animation_percent(false, 1.0, 1.5), 0.0);
        assert!((animation_percent(true, 1.0, 1.5) - 0.5).abs() < f64::EPSILON);
        assert_eq!(animation_percent(true, 0.0, 1.5), 0.0);
        assert_eq!(
            sprite_cell(8, 8, 4, 0, animation_percent(false, 4.0, 3.2), 0),
            (0, 0)
        );
    }
}
