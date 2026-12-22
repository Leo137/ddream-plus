// DDream Plus - a sample-accurate StepMania chart editor.
// Copyright (C) 2026 DDream Plus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

/// User-facing program title.
pub const PROGRAM_TITLE: &str = "DDReam Plus";

/// Application version. This follows the `version` field in `Cargo.toml`.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub mod ambient;
pub mod app;
pub mod assets;
pub mod audio;
pub mod bg_changes;
pub mod bg_media;
pub mod bg_playback;
pub mod backup;
pub mod bundled_assets;
pub mod chart_info;
pub mod chart_render;
pub mod note_layers;
pub mod pattern_library;
pub mod playlist;
pub mod preview;
pub mod comments;
pub mod custom_snaps;
pub mod dialog_focus;
pub mod dwi;
pub mod edit_focus;
pub mod etterna_noteskin;
pub mod fonts;
pub mod goto;
pub mod generate_chordstream;
pub mod generate_mines;
pub mod generate_pattern;
pub mod hold_retract_extend;
pub mod input;
pub mod judgement;
pub mod logo;
pub mod manual;
pub mod model;
pub mod msd;
pub mod msd4;
pub mod osu;
pub mod recolor;
pub mod requantize;
pub mod sm;
pub mod songlist;
pub mod sync;
pub mod waveform;
pub mod waveform_render;
