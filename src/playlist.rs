// DDream Plus - a sample-accurate StepMania chart editor.
// Copyright (C) 2026 DDream Plus contributors
// SPDX-License-Identifier: GPL-3.0-or-later

//! Playlist / radio playback: folder discovery, difficulty choice, and play order.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::model::{Chart, Difficulty};

const CHART_EXTENSIONS: &[&str] = &["ssc", "sm", "dwi"];

/// A folder the user added to the playlist. Order in the list is play order.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistEntry {
    pub path: PathBuf,
}

/// One song the playlist can open. `file` is missing when the folder has no chart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Track {
    pub entry: usize,
    pub file: Option<PathBuf>,
    pub folder: PathBuf,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoopMode {
    Off,
    One,
    All,
}

impl Default for LoopMode {
    fn default() -> Self {
        Self::Off
    }
}

impl LoopMode {
    pub const ALL: [Self; 3] = [Self::Off, Self::One, Self::All];

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "No loop",
            Self::One => "Repeat one",
            Self::All => "Repeat all",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Off => Self::One,
            Self::One => Self::All,
            Self::All => Self::Off,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DifficultyFilter {
    All,
    Single4k,
    Solo6k,
    Highest4k,
    Highest6k,
}

impl Default for DifficultyFilter {
    fn default() -> Self {
        Self::All
    }
}

impl DifficultyFilter {
    pub const ALL: [Self; 5] = [
        Self::All,
        Self::Single4k,
        Self::Solo6k,
        Self::Highest4k,
        Self::Highest6k,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::All => "Play all existing difficulties",
            Self::Single4k => "Play only 4k (dance-single) difficulties",
            Self::Solo6k => "Play only 6k (dance-solo) difficulties",
            Self::Highest4k => "Play highest 4k difficulty",
            Self::Highest6k => "Play highest 6k difficulty",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PreviewMode {
    Hidden,
    HighestDocked,
    UndockedEach,
    HighestUndocked,
    /// Undocked preview panes only. Playlist playback does not open level panes.
    Exclusive,
    /// Docked preview panes only. Playlist playback does not open level panes.
    ExclusiveDocked,
}

impl Default for PreviewMode {
    fn default() -> Self {
        Self::Hidden
    }
}

impl PreviewMode {
    pub const ALL: [Self; 6] = [
        Self::Hidden,
        Self::HighestDocked,
        Self::UndockedEach,
        Self::HighestUndocked,
        Self::Exclusive,
        Self::ExclusiveDocked,
    ];

    /// Preview panes replace the level panes.
    pub fn is_exclusive(self) -> bool {
        matches!(self, Self::Exclusive | Self::ExclusiveDocked)
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hidden => "Do not show",
            Self::HighestDocked => "Show (for highest difficulty only)",
            Self::UndockedEach => "Show as undocked, close to each level opened",
            Self::HighestUndocked => {
                "Show (for highest difficulty only) as undocked, close to level opened"
            }
            Self::Exclusive => "Show (Exclusively preview panes as undocked, no level panes)",
            Self::ExclusiveDocked => "Show (Exclusively preview panes, no level panes)",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistSettings {
    pub difficulty: DifficultyFilter,
    #[serde(default = "default_true")]
    pub skip_unsuitable: bool,
    pub preview: PreviewMode,
    /// Preferred width of each level pane playlist playback opens, in pixels.
    #[serde(default = "default_level_pane_width")]
    pub level_pane_width: f32,
}

fn default_level_pane_width() -> f32 {
    700.0
}

fn default_true() -> bool {
    true
}

impl Default for PlaylistSettings {
    fn default() -> Self {
        Self {
            difficulty: DifficultyFilter::All,
            skip_unsuitable: true,
            preview: PreviewMode::Hidden,
            level_pane_width: default_level_pane_width(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PlaylistFile {
    pub version: u32,
    pub entries: Vec<PlaylistEntry>,
    pub shuffle: bool,
    pub loop_mode: LoopMode,
    pub settings: PlaylistSettings,
}

impl Default for PlaylistFile {
    fn default() -> Self {
        Self {
            version: 1,
            entries: Vec::new(),
            shuffle: false,
            loop_mode: LoopMode::Off,
            settings: PlaylistSettings::default(),
        }
    }
}

/// Indices into the flattened track list, plus the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayOrder {
    sequence: Vec<usize>,
    cursor: usize,
}

impl PlayOrder {
    pub fn sequential(len: usize) -> Self {
        Self {
            sequence: (0..len).collect(),
            cursor: 0,
        }
    }

    /// A permutation of every track. `keep` stays at the front so the song
    /// that is already playing is not jumped away from.
    pub fn shuffled(len: usize, keep: Option<usize>, seed: u64) -> Self {
        let mut sequence: Vec<usize> = (0..len).collect();
        if let Some(keep) = keep.filter(|index| *index < len) {
            sequence.swap(0, keep);
            shuffle_from(&mut sequence, 1, seed);
        } else {
            shuffle_from(&mut sequence, 0, seed);
        }
        Self { sequence, cursor: 0 }
    }

    pub fn current(&self) -> Option<usize> {
        self.sequence.get(self.cursor).copied()
    }

    pub fn position_of(&self, track: usize) -> Option<usize> {
        self.sequence.iter().position(|index| *index == track)
    }

    /// Point the cursor at `track` when it is still in the sequence.
    pub fn focus(&mut self, track: usize) -> bool {
        if let Some(cursor) = self.position_of(track) {
            self.cursor = cursor;
            true
        } else {
            false
        }
    }

    pub fn next(&mut self, loop_mode: LoopMode) -> Option<usize> {
        if self.sequence.is_empty() {
            return None;
        }
        match loop_mode {
            LoopMode::One => self.current(),
            LoopMode::Off => {
                if self.cursor + 1 >= self.sequence.len() {
                    None
                } else {
                    self.cursor += 1;
                    self.current()
                }
            }
            LoopMode::All => {
                self.cursor = (self.cursor + 1) % self.sequence.len();
                self.current()
            }
        }
    }

    pub fn previous(&mut self, loop_mode: LoopMode) -> Option<usize> {
        if self.sequence.is_empty() {
            return None;
        }
        match loop_mode {
            LoopMode::One => self.current(),
            LoopMode::Off => {
                if self.cursor == 0 {
                    None
                } else {
                    self.cursor -= 1;
                    self.current()
                }
            }
            LoopMode::All => {
                self.cursor = if self.cursor == 0 {
                    self.sequence.len() - 1
                } else {
                    self.cursor - 1
                };
                self.current()
            }
        }
    }
}

fn shuffle_from(values: &mut [usize], start: usize, mut seed: u64) {
    if seed == 0 {
        seed = 0x9E37_79B9_7F4A_7C15;
    }
    let mut index = values.len();
    while index > start + 1 {
        seed = xorshift(seed);
        let pick = start + (seed as usize % (index - start));
        index -= 1;
        values.swap(index, pick);
    }
}

fn xorshift(mut state: u64) -> u64 {
    state ^= state << 13;
    state ^= state >> 7;
    state ^= state << 17;
    state
}

pub fn extension_rank(path: &Path) -> Option<usize> {
    let extension = path.extension()?.to_str()?;
    CHART_EXTENSIONS
        .iter()
        .position(|candidate| extension.eq_ignore_ascii_case(candidate))
}

/// Chart files under `root`, one per song folder, `.ssc` ahead of `.sm` ahead of `.dwi`.
pub fn discover_tracks(root: &Path) -> Vec<PathBuf> {
    let mut found = Vec::new();
    walk_song_folders(root, &mut found, true);
    found
}

fn walk_song_folders(dir: &Path, found: &mut Vec<PathBuf>, allow_parallel: bool) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut dirs = Vec::new();
    let mut best: Option<(usize, std::ffi::OsString, PathBuf)> = None;
    for entry in read.flatten() {
        let name = entry.file_name();
        if name.to_string_lossy().starts_with('.') {
            continue;
        }
        let path = entry.path();
        let Ok(kind) = entry.file_type() else {
            continue;
        };
        // `file_type` uses the directory listing. Symlinks still need a stat so a
        // linked song folder is walked the same way as a real directory.
        let is_dir = kind.is_dir() || (kind.is_symlink() && path.is_dir());
        if is_dir {
            dirs.push(path);
        } else if let Some(rank) = extension_rank(&path) {
            let replace = match &best {
                None => true,
                Some((best_rank, best_name, _)) => {
                    rank < *best_rank || (rank == *best_rank && name < *best_name)
                }
            };
            if replace {
                best = Some((rank, name, path));
            }
        }
    }
    if let Some((_, _, path)) = best {
        found.push(path);
    }
    dirs.sort_by(|left, right| {
        folder_name(left)
            .to_ascii_lowercase()
            .cmp(&folder_name(right).to_ascii_lowercase())
    });
    // One wide directory (a pack) is split across threads. Nested folders stay
    // on the worker that owns them so the thread count does not grow per level.
    if allow_parallel && dirs.len() >= 32 {
        let parts = discover_children_parallel(&dirs);
        for part in parts {
            found.extend(part);
        }
    } else {
        for child in dirs {
            walk_song_folders(&child, found, false);
        }
    }
}

fn discover_children_parallel(dirs: &[PathBuf]) -> Vec<Vec<PathBuf>> {
    let workers = std::thread::available_parallelism()
        .map(|count| count.get())
        .unwrap_or(4)
        .clamp(2, 8);
    let workers = workers.min(dirs.len());
    let chunk = dirs.len().div_ceil(workers);
    std::thread::scope(|scope| {
        let mut handles = Vec::with_capacity(workers);
        for group in dirs.chunks(chunk) {
            handles.push(scope.spawn(|| {
                group
                    .iter()
                    .map(|dir| {
                        let mut found = Vec::new();
                        walk_song_folders(dir, &mut found, false);
                        found
                    })
                    .collect::<Vec<_>>()
            }));
        }
        handles
            .into_iter()
            .flat_map(|handle| handle.join().unwrap_or_default())
            .collect()
    })
}

fn folder_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

pub fn flatten(entries: &[PlaylistEntry]) -> Vec<Track> {
    let mut tracks = Vec::new();
    for (entry, item) in entries.iter().enumerate() {
        let files = discover_tracks(&item.path);
        if files.is_empty() {
            tracks.push(Track {
                entry,
                file: None,
                folder: item.path.clone(),
            });
            continue;
        }
        for file in files {
            let folder = file
                .parent()
                .map(Path::to_path_buf)
                .unwrap_or_else(|| item.path.clone());
            tracks.push(Track {
                entry,
                file: Some(file),
                folder,
            });
        }
    }
    tracks
}

fn difficulty_rank(difficulty: Difficulty) -> u8 {
    match difficulty {
        Difficulty::Unknown => 0,
        Difficulty::Beginner => 1,
        Difficulty::Easy => 2,
        Difficulty::Medium => 3,
        Difficulty::Hard => 4,
        Difficulty::Challenge => 5,
        Difficulty::Edit => 6,
    }
}

fn step_is_4k(step_type: &str) -> bool {
    step_type.eq_ignore_ascii_case("dance-single")
}

fn step_is_6k(step_type: &str) -> bool {
    step_type.eq_ignore_ascii_case("dance-solo")
}

pub fn select_charts(charts: &[Chart], filter: DifficultyFilter) -> Vec<usize> {
    let matches = |chart: &Chart| match filter {
        DifficultyFilter::All => true,
        DifficultyFilter::Single4k | DifficultyFilter::Highest4k => step_is_4k(&chart.step_type),
        DifficultyFilter::Solo6k | DifficultyFilter::Highest6k => step_is_6k(&chart.step_type),
    };
    let candidates: Vec<usize> = charts
        .iter()
        .enumerate()
        .filter(|(_, chart)| matches(chart))
        .map(|(index, _)| index)
        .collect();
    match filter {
        DifficultyFilter::Highest4k | DifficultyFilter::Highest6k => candidates
            .into_iter()
            .max_by(|&left, &right| {
                let a = &charts[left];
                let b = &charts[right];
                difficulty_rank(a.difficulty)
                    .cmp(&difficulty_rank(b.difficulty))
                    .then(a.meter.cmp(&b.meter))
                    .then(right.cmp(&left))
            })
            .into_iter()
            .collect(),
        _ => {
            let mut candidates = candidates;
            candidates.sort_by(|&left, &right| {
                step_type_rank(charts, left)
                    .cmp(&step_type_rank(charts, right))
                    .then(difficulty_rank(charts[left].difficulty).cmp(&difficulty_rank(charts[right].difficulty)))
                    .then(charts[left].meter.cmp(&charts[right].meter))
                    .then(left.cmp(&right))
            });
            candidates
        }
    }
}

fn step_type_rank(charts: &[Chart], index: usize) -> usize {
    let name = crate::model::canonical_step_type(&charts[index].step_type);
    if let Some(position) = crate::model::STANDARD_GAME_MODES
        .iter()
        .position(|mode| mode.eq_ignore_ascii_case(&name))
    {
        return position;
    }
    let first = charts
        .iter()
        .position(|chart| {
            crate::model::canonical_step_type(&chart.step_type).eq_ignore_ascii_case(&name)
        })
        .unwrap_or(index);
    crate::model::STANDARD_GAME_MODES.len() + first
}

/// The strongest chart among `indices`, using the same rank as the highest-difficulty filters.
pub fn highest_among(charts: &[Chart], indices: &[usize]) -> Option<usize> {
    indices.iter().copied().filter(|index| *index < charts.len()).max_by(|&left, &right| {
        let a = &charts[left];
        let b = &charts[right];
        difficulty_rank(a.difficulty)
            .cmp(&difficulty_rank(b.difficulty))
            .then(a.meter.cmp(&b.meter))
            .then(right.cmp(&left))
    })
}

/// Axis-aligned box in editor points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Box2 {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

/// Pin a preview to the right edge of `level`. The bottom corner is used unless
/// `top` is set (reverse scroll). The result stays inside `level` and `area`.
pub fn place_in_corner(level: Box2, area: Box2, width: f32, height: f32, top: bool) -> Box2 {
    let width = width.min(level.w).min(area.w).max(1.0);
    let height = height.min(level.h).min(area.h).max(1.0);
    let gap = 8.0;
    let x = (level.x + level.w - width - gap).clamp(area.x, (area.x + area.w - width).max(area.x));
    let y = if top {
        level.y + gap
    } else {
        level.y + level.h - height - gap
    };
    let y = y.clamp(area.y, (area.y + area.h - height).max(area.y));
    Box2 { x, y, w: width, h: height }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Difficulty;
    use crate::note_layers::ChartLayerStack;

    fn chart(step: &str, difficulty: Difficulty, meter: u16) -> Chart {
        Chart {
            step_type: step.to_owned(),
            description: String::new(),
            difficulty,
            meter,
            radar_values: String::new(),
            layer_stack: ChartLayerStack::default(),
            notes: std::collections::BTreeMap::new(),
            measure_rows: Vec::new(),
            edit_source: String::new(),
            ephemeral: false,
            unlaunched: false,
            split_timing: None,
            preserved_tags: Vec::new(),
        }
    }

    fn temp_dir() -> PathBuf {
        let path = std::env::temp_dir().join(format!(
            "ddream-playlist-{}-{}",
            std::process::id(),
            crate::note_layers::shuffle_rng_seed()
        ));
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    #[test]
    fn discovery_prefers_ssc_then_sm_then_dwi_and_skips_hidden_folders() {
        let root = temp_dir();
        let pack = root.join("Pack");
        let song_a = pack.join("a song");
        let song_b = pack.join("B Song");
        let hidden = pack.join(".secret");
        std::fs::create_dir_all(&song_a).unwrap();
        std::fs::create_dir_all(&song_b).unwrap();
        std::fs::create_dir_all(hidden.join("nested")).unwrap();
        std::fs::write(song_a.join("notes.sm"), "sm").unwrap();
        std::fs::write(song_a.join("notes.ssc"), "ssc").unwrap();
        std::fs::write(song_a.join("notes.dwi"), "dwi").unwrap();
        std::fs::write(song_b.join("only.dwi"), "dwi").unwrap();
        std::fs::write(hidden.join("nested").join("hidden.ssc"), "x").unwrap();
        let found = discover_tracks(&pack);
        assert_eq!(found.len(), 2);
        assert!(found[0].ends_with("a song/notes.ssc") || found[0].ends_with("a song\\notes.ssc"));
        assert!(found[1].ends_with("B Song/only.dwi") || found[1].ends_with("B Song\\only.dwi"));
        let empty = temp_dir().join("empty");
        std::fs::create_dir_all(&empty).unwrap();
        let tracks = flatten(&[PlaylistEntry { path: empty.clone() }]);
        assert_eq!(tracks.len(), 1);
        assert!(tracks[0].file.is_none());
        assert_eq!(tracks[0].folder, empty);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn select_charts_filters_and_ranks_edit_above_challenge() {
        let charts = vec![
            chart("dance-single", Difficulty::Hard, 12),
            chart("dance-solo", Difficulty::Challenge, 15),
            chart("dance-single", Difficulty::Edit, 1),
            chart("dance-single", Difficulty::Challenge, 20),
            chart("dance-single", Difficulty::Challenge, 22),
            chart("pump-single", Difficulty::Edit, 30),
        ];
        assert_eq!(select_charts(&charts, DifficultyFilter::All), vec![0, 3, 4, 2, 1, 5]);
        assert_eq!(select_charts(&charts, DifficultyFilter::Single4k), vec![0, 3, 4, 2]);
        assert_eq!(select_charts(&charts, DifficultyFilter::Solo6k), vec![1]);
        assert_eq!(select_charts(&charts, DifficultyFilter::Highest4k), vec![2]);
        assert_eq!(select_charts(&charts, DifficultyFilter::Highest6k), vec![1]);
        let tied = vec![
            chart("dance-single", Difficulty::Hard, 10),
            chart("dance-single", Difficulty::Hard, 14),
        ];
        assert_eq!(select_charts(&tied, DifficultyFilter::Highest4k), vec![1]);
    }

    #[test]
    fn play_order_respects_loop_modes_and_keeps_the_current_track_first_when_shuffled() {
        let mut order = PlayOrder::sequential(3);
        assert_eq!(order.next(LoopMode::Off), Some(1));
        assert_eq!(order.next(LoopMode::Off), Some(2));
        assert_eq!(order.next(LoopMode::Off), None);
        let mut order = PlayOrder::sequential(3);
        assert_eq!(order.previous(LoopMode::Off), None);
        assert_eq!(order.next(LoopMode::All), Some(1));
        assert_eq!(order.next(LoopMode::All), Some(2));
        assert_eq!(order.next(LoopMode::All), Some(0));
        assert_eq!(order.previous(LoopMode::All), Some(2));
        let mut order = PlayOrder::sequential(3);
        order.focus(1);
        assert_eq!(order.next(LoopMode::One), Some(1));
        assert_eq!(order.previous(LoopMode::One), Some(1));

        let shuffled = PlayOrder::shuffled(5, Some(3), 42);
        assert_eq!(shuffled.sequence[0], 3);
        let mut sorted = shuffled.sequence.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, vec![0, 1, 2, 3, 4]);
    }

    #[test]
    fn playlist_json_round_trips_and_missing_fields_use_defaults() {
        let mut file = PlaylistFile::default();
        file.entries.push(PlaylistEntry {
            path: PathBuf::from("/songs/pack"),
        });
        file.shuffle = true;
        file.loop_mode = LoopMode::All;
        file.settings.difficulty = DifficultyFilter::Highest6k;
        file.settings.skip_unsuitable = false;
        file.settings.preview = PreviewMode::UndockedEach;
        let json = serde_json::to_string(&file).unwrap();
        let parsed: PlaylistFile = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, file);
        let empty: PlaylistFile = serde_json::from_str("{}").unwrap();
        assert!(empty.settings.skip_unsuitable);
        assert_eq!(empty.settings.preview, PreviewMode::Hidden);
        assert_eq!(empty.loop_mode, LoopMode::Off);
        assert_eq!(empty.settings.difficulty, DifficultyFilter::All);
        assert_eq!(empty.settings.level_pane_width, 700.0);
        assert!(!empty.shuffle);
    }

    #[test]
    fn preview_sits_in_the_bottom_right_and_the_top_right_when_reversed() {
        let area = Box2 { x: 0.0, y: 0.0, w: 800.0, h: 600.0 };
        let level = Box2 { x: 40.0, y: 80.0, w: 220.0, h: 400.0 };
        let placed = place_in_corner(level, area, 140.0, 200.0, false);
        assert!((placed.x - (40.0 + 220.0 - 140.0 - 8.0)).abs() < 0.01);
        assert!((placed.y - (80.0 + 400.0 - 200.0 - 8.0)).abs() < 0.01);
        let reversed = place_in_corner(level, area, 140.0, 200.0, true);
        assert!((reversed.x - placed.x).abs() < 0.01);
        assert!((reversed.y - (80.0 + 8.0)).abs() < 0.01);
        let edge = Box2 { x: 640.0, y: 0.0, w: 160.0, h: 600.0 };
        let placed = place_in_corner(edge, area, 140.0, 200.0, false);
        assert!(placed.x + placed.w <= edge.x + edge.w + 0.5);
        assert!(placed.x >= edge.x - 0.5);
    }
}
