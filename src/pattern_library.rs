// SPDX-License-Identifier: GPL-3.0-or-later

//! Saved note patterns (JSON) beside the executable under `patterns/`.

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::chart_render::{matching_hold_end, matching_hold_start};
use crate::input::KeyChord;
use crate::model::{
    BpmSegment, Chart, DelaySegment, FakeRegion, LabelSegment, Note, NoteKind, ScrollSegment,
    SpeedSegment, StopSegment, WarpSegment,
};

pub const PATTERN_DIR_NAME: &str = "patterns";
pub const PATTERN_FILE_EXT: &str = "json";
pub(crate) const FORMAT_ID: &str = "ddream-pattern";
pub(crate) const FORMAT_VERSION: u32 = 1;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PatternFileV1 {
    pub format: String,
    pub version: u32,
    pub step_type: String,
    pub lanes: usize,
    pub notes: Vec<PatternNoteCell>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotkey: Option<KeyChord>,
    /// X-Mod segments relative to the pattern's first beat.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub xmod: Vec<PatternXmod>,
    /// BPM changes relative to the pattern origin. These are ordinary tempo
    /// changes, not a separate marker kind.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bpms: Vec<PatternBpm>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PatternBpm {
    pub row: i64,
    pub bpm: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PatternXmod {
    pub kind: String,
    pub row: i64,
    #[serde(default)]
    pub a: f64,
    #[serde(default)]
    pub b: f64,
    #[serde(default)]
    pub unit_seconds: bool,
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_rate")]
    pub rate: f64,
    #[serde(default)]
    pub cross_fade: bool,
    #[serde(default)]
    pub stretch_rewind: bool,
    #[serde(default)]
    pub stretch_no_loop: bool,
    #[serde(default)]
    pub effect: String,
    #[serde(default)]
    pub file2: String,
    #[serde(default)]
    pub transition: String,
    #[serde(default)]
    pub color1: String,
    #[serde(default)]
    pub color2: String,
}

fn default_rate() -> f64 {
    1.0
}

impl PatternXmod {
    fn segment(kind: &str, row: i64, a: f64, b: f64, unit_seconds: bool, text: String) -> Self {
        Self {
            kind: kind.to_owned(),
            row,
            a,
            b,
            unit_seconds,
            text,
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

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PatternNoteCell {
    pub row: i64,
    pub lane: usize,
    pub kind: char,
    pub player: u8,
}

#[derive(Clone, Debug)]
pub struct PatternFolderNode {
    pub path: PathBuf,
    pub display_name: String,
    pub children: Vec<PatternFolderNode>,
    pub patterns: Vec<PatternFileEntry>,
}

#[derive(Clone, Debug)]
pub struct PatternFileEntry {
    pub path: PathBuf,
    pub name: String,
}

/// `patterns/` next to the running executable, if known.
pub fn patterns_root_dir() -> Option<PathBuf> {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|p| p.join(PATTERN_DIR_NAME)))
}

pub fn ensure_patterns_dir() -> io::Result<PathBuf> {
    let Some(root) = patterns_root_dir() else {
        return Err(io::Error::new(
            io::ErrorKind::NotFound,
            "could not resolve executable directory",
        ));
    };
    fs::create_dir_all(&root)?;
    Ok(root)
}

pub fn scan_pattern_tree(root: &Path) -> io::Result<PatternFolderNode> {
    scan_folder(root)
}

fn scan_folder(dir: &Path) -> io::Result<PatternFolderNode> {
    let display_name = dir
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("patterns")
        .to_owned();
    let mut subdirs: Vec<PathBuf> = Vec::new();
    let mut files: Vec<PathBuf> = Vec::new();
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let meta = entry.metadata()?;
        if meta.is_dir() {
            subdirs.push(path);
        } else if meta.is_file() {
            if path
                .extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| e.eq_ignore_ascii_case(PATTERN_FILE_EXT))
            {
                files.push(path);
            }
        }
    }
    subdirs.sort_by(|a, b| cmp_path_names(a, b));
    files.sort_by(|a, b| cmp_path_names(a, b));
    let children: Vec<PatternFolderNode> = subdirs
        .into_iter()
        .map(|p| scan_folder(&p))
        .collect::<io::Result<_>>()?;
    let patterns: Vec<PatternFileEntry> = files
        .into_iter()
        .filter_map(|path| {
            let name = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("")
                .to_owned();
            if name.is_empty() {
                None
            } else {
                Some(PatternFileEntry { path, name })
            }
        })
        .collect();
    Ok(PatternFolderNode {
        path: dir.to_path_buf(),
        display_name,
        children,
        patterns,
    })
}

fn cmp_path_names(a: &Path, b: &Path) -> std::cmp::Ordering {
    let sa = a.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let sb = b.file_name().and_then(|s| s.to_str()).unwrap_or("");
    sa.to_lowercase().cmp(&sb.to_lowercase())
}

/// Build a pattern from note cells on the active layer (`layer_notes` as chart data).
pub fn pattern_from_layer_events(
    chart: &Chart,
    layer_notes: &BTreeMap<i64, Vec<Note>>,
    events: &BTreeSet<(i64, usize)>,
) -> Option<PatternFileV1> {
    let lanes = chart.lane_count().max(1);
    if events.is_empty() {
        return None;
    }
    let layer_chart = Chart {
        notes: layer_notes.clone(),
        ..chart.clone()
    };
    let mut cells: Vec<PatternNoteCell> = Vec::new();
    for &(row, lane) in events {
        if lane >= lanes {
            continue;
        }
        let Some(note) = layer_chart
            .notes
            .get(&row)
            .and_then(|notes| notes.get(lane))
            .copied()
        else {
            continue;
        };
        if matches!(note.kind, NoteKind::Empty) {
            continue;
        }
        cells.push(PatternNoteCell {
            row,
            lane,
            kind: note.kind.as_sm(),
            player: note.player,
        });
    }
    if cells.is_empty() {
        return None;
    }
    let min_row = cells.iter().map(|c| c.row).min().unwrap_or(0);
    for cell in &mut cells {
        cell.row -= min_row;
    }
    cells.sort_by(|a, b| {
        (a.row, a.lane, a.kind, a.player).cmp(&(b.row, b.lane, b.kind, b.player))
    });
    cells.dedup_by(|a, b| {
        a.row == b.row && a.lane == b.lane && a.kind == b.kind && a.player == b.player
    });
    Some(PatternFileV1 {
        format: FORMAT_ID.to_owned(),
        version: FORMAT_VERSION,
        step_type: chart.step_type.clone(),
        lanes,
        notes: cells,
        hotkey: None,
        xmod: Vec::new(),
        bpms: Vec::new(),
    })
}

/// BPM changes inside `[origin, last]`, plus the tempo already in effect at `origin`.
pub fn bpms_in_rows(origin: i64, last: i64, segments: &[BpmSegment]) -> Vec<PatternBpm> {
    if segments.is_empty() || last < origin {
        return Vec::new();
    }
    let mut sorted = segments.to_vec();
    sorted.sort_by_key(|segment| segment.row);
    let mut current = sorted[0];
    for segment in &sorted {
        if segment.row <= origin {
            current = *segment;
        } else {
            break;
        }
    }
    let mut out = vec![PatternBpm {
        row: 0,
        bpm: current.bpm,
    }];
    for segment in sorted {
        if segment.row > origin && segment.row <= last {
            out.push(PatternBpm {
                row: segment.row - origin,
                bpm: segment.bpm,
            });
        }
    }
    let mut collapsed = Vec::new();
    for item in out {
        if collapsed
            .last()
            .is_some_and(|previous: &PatternBpm| (previous.bpm - item.bpm).abs() <= 0.000_5)
        {
            continue;
        }
        collapsed.push(item);
    }
    collapsed
}

pub fn xmod_in_rows(
    origin: i64,
    last: i64,
    clip_regions: bool,
    stops: &[StopSegment],
    delays: &[DelaySegment],
    warps: &[WarpSegment],
    fakes: &[FakeRegion],
    scrolls: &[ScrollSegment],
    speeds: &[SpeedSegment],
    labels: &[LabelSegment],
    backgrounds: &[crate::bg_changes::BgChange],
) -> Vec<PatternXmod> {
    let mut out = Vec::new();
    let inside = |row: i64| row >= origin && row <= last;
    for stop in stops
        .iter()
        .filter(|segment| inside(segment.row) && segment.seconds > 0.0)
    {
        out.push(PatternXmod::segment(
            "pause",
            stop.row - origin,
            stop.seconds,
            0.0,
            false,
            String::new(),
        ));
    }
    for delay in delays.iter().filter(|segment| inside(segment.row)) {
        out.push(PatternXmod::segment(
            "delay",
            delay.row - origin,
            delay.seconds,
            0.0,
            false,
            String::new(),
        ));
    }
    let clip_span = |row: i64, length: i64| -> Option<(i64, i64)> {
        let length = length.max(1);
        if !clip_regions {
            return inside(row).then_some((row - origin, length));
        }
        let end = row.saturating_add(length);
        let clip_start = row.max(origin);
        let clip_end = end.min(last.saturating_add(1));
        (clip_end > clip_start).then_some((clip_start - origin, clip_end - clip_start))
    };
    for warp in warps {
        let Some((row, length)) = clip_span(warp.row, warp.length_rows) else {
            continue;
        };
        out.push(PatternXmod::segment(
            "warp",
            row,
            length as f64,
            0.0,
            false,
            String::new(),
        ));
    }
    for fake in fakes {
        let Some((row, length)) = clip_span(fake.row, fake.length_rows) else {
            continue;
        };
        out.push(PatternXmod::segment(
            "fake",
            row,
            length as f64,
            0.0,
            false,
            String::new(),
        ));
    }
    for scroll in scrolls.iter().filter(|segment| inside(segment.row)) {
        out.push(PatternXmod::segment(
            "scroll",
            scroll.row - origin,
            scroll.ratio,
            0.0,
            false,
            String::new(),
        ));
    }
    for speed in speeds.iter().filter(|segment| inside(segment.row)) {
        out.push(PatternXmod::segment(
            "speed",
            speed.row - origin,
            speed.ratio,
            speed.ease,
            speed.unit_seconds,
            String::new(),
        ));
    }
    for label in labels.iter().filter(|segment| inside(segment.row)) {
        out.push(PatternXmod::segment(
            "label",
            label.row - origin,
            0.0,
            0.0,
            false,
            label.text.clone(),
        ));
    }
    for change in backgrounds {
        let row = (change.start_beat * crate::model::ROWS_PER_BEAT as f64).round() as i64;
        if !inside(row) {
            continue;
        }
        let mut segment = PatternXmod::segment(
            "bganimation",
            row - origin,
            0.0,
            0.0,
            false,
            change.file1.clone(),
        );
        segment.rate = change.rate;
        segment.cross_fade = change.cross_fade;
        segment.stretch_rewind = change.stretch_rewind;
        segment.stretch_no_loop = change.stretch_no_loop;
        segment.effect = change.effect.clone();
        segment.file2 = change.file2.clone();
        segment.transition = change.transition.clone();
        segment.color1 = change.color1.clone();
        segment.color2 = change.color2.clone();
        out.push(segment);
    }
    out
}

pub fn pattern_to_json(pattern: &PatternFileV1) -> Result<String, serde_json::Error> {
    serde_json::to_string_pretty(pattern)
}

pub fn save_pattern_file(path: &Path, pattern: &PatternFileV1) -> Result<(), String> {
    let json = pattern_to_json(pattern).map_err(|e| e.to_string())?;
    fs::write(path, json).map_err(|e| format!("write: {e}"))
}

pub fn collect_hotkey_bindings(root: &PatternFolderNode) -> Vec<(KeyChord, PathBuf)> {
    let mut out = Vec::new();
    collect_hotkey_bindings_rec(root, &mut out);
    out
}

fn collect_hotkey_bindings_rec(node: &PatternFolderNode, out: &mut Vec<(KeyChord, PathBuf)>) {
    for entry in &node.patterns {
        if let Ok(pattern) = load_pattern_file(&entry.path) {
            if let Some(hotkey) = pattern.hotkey {
                out.push((hotkey, entry.path.clone()));
            }
        }
    }
    for child in &node.children {
        collect_hotkey_bindings_rec(child, out);
    }
}

pub fn load_pattern_file(path: &Path) -> Result<PatternFileV1, String> {
    let text = fs::read_to_string(path).map_err(|e| format!("read: {e}"))?;
    let p: PatternFileV1 = serde_json::from_str(&text).map_err(|e| format!("parse: {e}"))?;
    if p.format != FORMAT_ID {
        return Err("not a DDReam pattern file".to_owned());
    }
    if p.version != FORMAT_VERSION {
        return Err("unsupported pattern version".to_owned());
    }
    if p.lanes == 0 {
        return Err("invalid lane count".to_owned());
    }
    Ok(p)
}

/// Notes map for the pattern, shifted so the earliest row is 0.
pub fn notes_btree_from_pattern(pattern: &PatternFileV1) -> Option<BTreeMap<i64, Vec<Note>>> {
    let min_row = pattern.notes.iter().map(|c| c.row).min()?;
    let mut map: BTreeMap<i64, Vec<Note>> = BTreeMap::new();
    let lanes = pattern.lanes.max(1);
    for cell in &pattern.notes {
        let row = cell.row - min_row;
        let kind = NoteKind::from_sm(cell.kind);
        let notes = map.entry(row).or_insert_with(|| vec![Note::default(); lanes]);
        if notes.len() < lanes {
            notes.resize(lanes, Note::default());
        }
        if cell.lane < lanes {
            notes[cell.lane] = Note {
                kind,
                player: cell.player,
            };
        }
    }
    Some(map)
}

pub fn delete_pattern_file(path: &Path) -> io::Result<()> {
    fs::remove_file(path)
}

/// For preview: row range and lane count, including marker and region rows.
pub fn pattern_preview_span(pattern: &PatternFileV1) -> (i64, i64, usize) {
    let mut min_row = i64::MAX;
    let mut max_row = i64::MIN;
    let mut consider = |row: i64| {
        min_row = min_row.min(row);
        max_row = max_row.max(row);
    };
    for cell in &pattern.notes {
        consider(cell.row);
    }
    for segment in &pattern.xmod {
        consider(segment.row);
        if matches!(segment.kind.as_str(), "warp" | "fake") {
            consider(segment.row + (segment.a.round() as i64).max(1));
        }
    }
    for bpm in &pattern.bpms {
        consider(bpm.row);
    }
    if min_row == i64::MAX {
        return (0, 0, pattern.lanes.max(1));
    }
    (min_row, max_row, pattern.lanes.max(1))
}

pub fn expand_selected_pattern_region(
    chart: &Chart,
    selected: &BTreeSet<(i64, usize)>,
) -> BTreeSet<(i64, usize)> {
    let mut events = selected.clone();
    for &(row, lane) in selected {
        let kind = chart
            .notes
            .get(&row)
            .and_then(|notes| notes.get(lane))
            .map(|note| note.kind);
        match kind {
            Some(NoteKind::HoldStart | NoteKind::RollStart) => {
                if let Some(end) = matching_hold_end(chart, row, lane) {
                    events.insert((end, lane));
                }
            }
            Some(NoteKind::HoldEnd) => {
                if let Some(start) = matching_hold_start(chart, row, lane) {
                    events.insert((start, lane));
                }
            }
            _ => {}
        }
    }
    events
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkey_round_trip_in_json() {
        let pattern = PatternFileV1 {
            format: FORMAT_ID.to_owned(),
            version: FORMAT_VERSION,
            step_type: "dance-single".to_owned(),
            lanes: 4,
            notes: Vec::new(),
            hotkey: Some(KeyChord::ctrl("P")),
            xmod: Vec::new(),
            bpms: Vec::new(),
        };
        let json = pattern_to_json(&pattern).unwrap();
        let parsed: PatternFileV1 = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.hotkey, pattern.hotkey);
    }

    #[test]
    fn round_trip_shift_to_zero() {
        let pattern = PatternFileV1 {
            format: FORMAT_ID.to_owned(),
            version: FORMAT_VERSION,
            step_type: "dance-single".to_owned(),
            lanes: 4,
            hotkey: None,
            notes: vec![
                PatternNoteCell {
                    row: 192,
                    lane: 0,
                    kind: '1',
                    player: 0,
                },
                PatternNoteCell {
                    row: 240,
                    lane: 1,
                    kind: '2',
                    player: 0,
                },
                PatternNoteCell {
                    row: 288,
                    lane: 1,
                    kind: '3',
                    player: 0,
                },
            ],
            xmod: Vec::new(),
            bpms: Vec::new(),
        };
        let map = notes_btree_from_pattern(&pattern).unwrap();
        assert!(map.contains_key(&0));
        assert!(map.contains_key(&(240 - 192)));
        assert!(map.contains_key(&(288 - 192)));
    }

    #[test]
    fn bpms_in_rows_keep_the_tempo_at_the_origin() {
        let segments = [
            BpmSegment { row: 0, bpm: 120.0 },
            BpmSegment {
                row: 96,
                bpm: 180.0,
            },
            BpmSegment {
                row: 192,
                bpm: 90.0,
            },
        ];
        let saved = bpms_in_rows(48, 192, &segments);
        assert_eq!(
            saved,
            vec![
                PatternBpm {
                    row: 0,
                    bpm: 120.0
                },
                PatternBpm {
                    row: 48,
                    bpm: 180.0
                },
                PatternBpm {
                    row: 144,
                    bpm: 90.0
                },
            ]
        );
        let json = pattern_to_json(&PatternFileV1 {
            format: FORMAT_ID.to_owned(),
            version: FORMAT_VERSION,
            step_type: "dance-single".to_owned(),
            lanes: 4,
            notes: Vec::new(),
            hotkey: None,
            xmod: Vec::new(),
            bpms: saved.clone(),
        })
        .unwrap();
        let parsed: PatternFileV1 = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.bpms, saved);
        let legacy: PatternFileV1 = serde_json::from_str(
            r#"{"format":"ddream-pattern","version":1,"step_type":"dance-single","lanes":4,"notes":[]}"#,
        )
        .unwrap();
        assert!(legacy.bpms.is_empty());
    }
}
