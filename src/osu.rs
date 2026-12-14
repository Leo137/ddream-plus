// SPDX-License-Identifier: GPL-3.0-or-later

//! osu!mania charts, matching ArrowVortex `LoadOsu` / `SaveOsu`.
//!
//! Opening one `.osu` file loads every osu!mania chart in that folder. Each
//! file becomes its own Edit difficulty. Saving writes one `.osu` per
//! difficulty that contains notes.

use std::collections::{BTreeMap, HashMap};
use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{anyhow, Context, Result};

use crate::model::{
    BpmSegment, Chart, Difficulty, Note, NoteKind, SmDocument, Song, StopSegment, ROWS_PER_BEAT,
};

const OSUMANIA: i32 = 3;
/// osu! rejects an uninherited timing point outside this range (about 1–10000 BPM).
const MIN_BEAT_MS: f64 = 6.0;
const MAX_BEAT_MS: f64 = 60_000.0;

#[derive(Clone, Debug)]
struct TimingPoint {
    bpm: f64,
}

#[derive(Clone, Debug)]
struct HitObject {
    x: i32,
    time: f64,
    end_time: f64,
    hold: bool,
}

#[derive(Clone, Debug)]
struct OsuFile {
    filename: String,
    game_mode: i32,
    columns: usize,
    meter: u16,
    version: String,
    music: String,
    artist: String,
    title: String,
    creator: String,
    background: String,
    timing: Vec<(f64, TimingPoint)>,
    hits: Vec<HitObject>,
}

#[derive(Clone, Copy, Debug)]
struct TimingEvent {
    row: i64,
    time: f64,
    row_time: f64,
    end_time: f64,
    /// Seconds per row.
    spr: f64,
}

enum TempoSeg {
    Bpm { row: i64, bpm: f64 },
    Stop { row: i64, seconds: f64 },
}

/// ArrowVortex picks the first style whose column count matches.
pub fn step_type_for_columns(columns: usize) -> String {
    let columns = columns.clamp(1, 32);
    match columns {
        3 => "dance-threepanel",
        4 => "dance-single",
        5 => "pump-single",
        6 => "dance-solo",
        8 => "dance-double",
        9 => "techno-single9",
        10 => "pump-double",
        16 => "techno-double8",
        18 => "techno-double9",
        other => return format!("kb{other}-single"),
    }
    .to_owned()
}

/// Stem used for `Name [Difficulty].osu`, with a trailing ` [..]` removed.
pub fn export_base_name(path: &Path) -> String {
    let mut stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("song")
        .to_owned();
    if let Some(begin) = stem.rfind('[') {
        if let Some(relative_end) = stem[begin..].find(']') {
            let end = begin + relative_end;
            stem.replace_range(begin..=end, "");
            if stem.ends_with(' ') {
                stem.pop();
            }
        }
    }
    let stem = stem.trim();
    if stem.is_empty() {
        "song".to_owned()
    } else {
        stem.to_owned()
    }
}

/// Reads `path` and every other `.osu` file in the same folder.
pub fn load_file(path: &Path) -> Result<SmDocument> {
    let folder = path.parent().unwrap_or_else(|| Path::new("."));
    let mut paths = fs::read_dir(folder)
        .with_context(|| format!("failed to read {}", folder.display()))?
        .flatten()
        .map(|entry| entry.path())
        .filter(|candidate| is_osu(candidate))
        .collect::<Vec<_>>();
    if !paths.iter().any(|candidate| candidate == path) {
        paths.push(path.to_path_buf());
    }
    paths.sort_by(|left, right| {
        left.file_name()
            .map(|name| name.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default()
            .cmp(
                &right
                    .file_name()
                    .map(|name| name.to_string_lossy().to_ascii_lowercase())
                    .unwrap_or_default(),
            )
    });
    paths.dedup();
    let mut files = Vec::new();
    for candidate in paths {
        let text = fs::read_to_string(&candidate)
            .with_context(|| format!("failed to read {}", candidate.display()))?;
        let mut parsed = parse_osu(&text);
        parsed.filename = candidate
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_default();
        files.push(parsed);
    }
    document_from_files(&files, path)
}

/// Writes one `.osu` file per difficulty that has notes.
pub fn export_directory(song: &Song, folder: &Path, base_name: &str) -> Result<Vec<PathBuf>> {
    let charts = song
        .charts
        .iter()
        .filter(|chart| chart.is_launched() && chart.note_count() > 0)
        .collect::<Vec<_>>();
    if charts.is_empty() {
        anyhow::bail!("no difficulties with notes to export");
    }
    fs::create_dir_all(folder).with_context(|| format!("failed to create {}", folder.display()))?;
    let mut counters: HashMap<String, i32> = HashMap::new();
    let mut written = Vec::new();
    for chart in charts {
        let difficulty = chart.difficulty.as_sm().to_owned();
        let count = counters.entry(difficulty.clone()).or_insert(0);
        *count += 1;
        let file_name = if *count > 1 {
            format!("{base_name} [{difficulty} {count}].osu")
        } else {
            format!("{base_name} [{difficulty}].osu")
        };
        let path = folder.join(file_name);
        let text = render_chart(song, chart);
        fs::write(&path, text).with_context(|| format!("failed to write {}", path.display()))?;
        written.push(path);
    }
    Ok(written)
}

fn document_from_files(files: &[OsuFile], opened: &Path) -> Result<SmDocument> {
    let opened_name = opened
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let main = files
        .iter()
        .find(|file| file.filename == opened_name)
        .or_else(|| files.iter().find(|file| file.game_mode == OSUMANIA))
        .ok_or_else(|| anyhow!("no osu!mania charts were found in {}", opened.display()))?;
    let mania = files
        .iter()
        .filter(|file| file.game_mode == OSUMANIA && !file.hits.is_empty())
        .collect::<Vec<_>>();
    if mania.is_empty() {
        anyhow::bail!("no osu!mania charts were found in {}", opened.display());
    }
    let (offset_seconds, bpms) = timing_from_points(&main.timing);
    let mut labels = HashMap::<String, usize>::new();
    for file in &mania {
        let label = edit_label(file);
        *labels.entry(label).or_insert(0) += 1;
    }
    let charts = mania
        .iter()
        .map(|file| chart_from_file(file, &bpms, offset_seconds, &labels))
        .collect();
    Ok(SmDocument {
        song: Song {
            title: main.title.clone(),
            artist: main.artist.clone(),
            music: main.music.clone(),
            background: main.background.clone(),
            banner: main.background.clone(),
            offset_seconds,
            bpms,
            charts,
            ..Song::default()
        },
        ..SmDocument::default()
    })
}

fn edit_label(file: &OsuFile) -> String {
    if file.version.is_empty() {
        Path::new(&file.filename)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .unwrap_or_else(|| file.filename.clone())
    } else {
        file.version.clone()
    }
}

fn chart_from_file(
    file: &OsuFile,
    bpms: &[BpmSegment],
    offset_seconds: f64,
    labels: &HashMap<String, usize>,
) -> Chart {
    let columns = file.columns.clamp(1, 32);
    let step_type = step_type_for_columns(columns);
    let events = timing_events(bpms, &[], offset_seconds);
    let mut notes: BTreeMap<i64, Vec<Note>> = BTreeMap::new();
    let mut hits = file.hits.clone();
    hits.sort_by(|left, right| {
        left.time
            .partial_cmp(&right.time)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(left.x.cmp(&right.x))
    });
    for hit in hits {
        let column_width = 512 / columns.max(1);
        let column = (hit.x / column_width as i32).clamp(0, columns as i32 - 1) as usize;
        let row = time_to_row(&events, hit.time);
        if hit.hold && hit.end_time > hit.time {
            let end_row = time_to_row(&events, hit.end_time).max(row);
            if end_row > row {
                place_note(&mut notes, row, column, columns, NoteKind::HoldStart);
                place_note(&mut notes, end_row, column, columns, NoteKind::HoldEnd);
                continue;
            }
        }
        place_note(&mut notes, row, column, columns, NoteKind::Tap);
    }
    let max_row = notes.keys().next_back().copied().unwrap_or(0).max(0);
    let measures = (max_row / (ROWS_PER_BEAT * 4) + 1).max(1) as usize;
    let label = edit_label(file);
    let edit_source = if labels.get(&label).copied().unwrap_or(0) > 1 {
        format!("{label} ({})", file.filename)
    } else {
        label
    };
    Chart {
        step_type,
        description: file.creator.clone(),
        difficulty: Difficulty::Edit,
        meter: file.meter.max(1),
        radar_values: "0,0,0,0,0".to_owned(),
        layer_stack: crate::note_layers::ChartLayerStack::default(),
        notes,
        measure_rows: vec![4; measures],
        edit_source,
        ephemeral: false,
        unlaunched: false,
        split_timing: None,
        preserved_tags: Vec::new(),
    }
}

fn place_note(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    column: usize,
    columns: usize,
    kind: NoteKind,
) {
    let row_notes = notes
        .entry(row)
        .or_insert_with(|| vec![Note::default(); columns]);
    if row_notes.len() < columns {
        row_notes.resize(columns, Note::default());
    }
    if let Some(slot) = row_notes.get_mut(column) {
        slot.kind = kind;
    }
}

fn timing_from_points(points: &[(f64, TimingPoint)]) -> (f64, Vec<BpmSegment>) {
    if points.is_empty() {
        return (0.0, vec![BpmSegment { row: 0, bpm: 120.0 }]);
    }
    let mut sorted = points.to_vec();
    sorted.sort_by(|left, right| {
        left.0
            .partial_cmp(&right.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let mut bpms = vec![BpmSegment {
        row: 0,
        bpm: sorted[0].1.bpm,
    }];
    let offset = -sorted[0].0;
    let mut seconds_per_beat = 60.0 / sorted[0].1.bpm;
    let mut last_bpm = sorted[0].1.bpm;
    let mut previous_time = -offset;
    let mut previous_row = 0.0;
    for (time, point) in sorted.iter().skip(1) {
        if point.bpm <= 0.1 || point.bpm >= 10_000.0 {
            continue;
        }
        let delta_rows = 48.0 * (time - previous_time) / seconds_per_beat;
        let current_row = previous_row + delta_rows;
        if (last_bpm - point.bpm).abs() > f64::EPSILON {
            bpms.push(BpmSegment {
                row: current_row.round() as i64,
                bpm: point.bpm,
            });
            last_bpm = point.bpm;
        }
        seconds_per_beat = 60.0 / point.bpm;
        previous_time = *time;
        previous_row = current_row;
    }
    (offset, bpms)
}

fn timing_events(
    bpms: &[BpmSegment],
    stops: &[StopSegment],
    offset_seconds: f64,
) -> Vec<TimingEvent> {
    let mut segments = Vec::new();
    for segment in bpms {
        if segment.bpm > 0.0 {
            segments.push(TempoSeg::Bpm {
                row: segment.row,
                bpm: segment.bpm,
            });
        }
    }
    for stop in stops {
        segments.push(TempoSeg::Stop {
            row: stop.row,
            seconds: stop.seconds,
        });
    }
    segments.sort_by(|left, right| {
        seg_row(left)
            .cmp(&seg_row(right))
            .then(seg_rank(left).cmp(&seg_rank(right)))
    });
    if segments.is_empty() {
        return vec![TimingEvent {
            row: 0,
            time: -offset_seconds,
            row_time: -offset_seconds,
            end_time: -offset_seconds,
            spr: 1.0 / ROWS_PER_BEAT as f64,
        }];
    }
    let mut events = Vec::new();
    let mut time = -offset_seconds;
    let mut row = 0_i64;
    let mut spr = 1.0;
    let mut index = 0;
    while index < segments.len() {
        let mut stop = 0.0;
        loop {
            match segments[index] {
                TempoSeg::Bpm { bpm, .. } => spr = 60.0 / (bpm * ROWS_PER_BEAT as f64),
                TempoSeg::Stop { seconds, .. } => stop += seconds,
            }
            index += 1;
            if index >= segments.len() || seg_row(&segments[index]) >= row {
                break;
            }
        }
        let end_time = time + stop;
        events.push(TimingEvent {
            row,
            time,
            row_time: time,
            end_time,
            spr,
        });
        if index >= segments.len() {
            break;
        }
        let next_row = seg_row(&segments[index]);
        time = end_time + (next_row - row) as f64 * spr;
        row = next_row;
    }
    events
}

fn seg_row(segment: &TempoSeg) -> i64 {
    match segment {
        TempoSeg::Bpm { row, .. } | TempoSeg::Stop { row, .. } => *row,
    }
}

fn seg_rank(segment: &TempoSeg) -> u8 {
    match segment {
        TempoSeg::Stop { .. } => 0,
        TempoSeg::Bpm { .. } => 1,
    }
}

fn most_recent_row(events: &[TimingEvent], row: i64) -> TimingEvent {
    let mut chosen = events[0];
    for event in events {
        if event.row <= row {
            chosen = *event;
        } else {
            break;
        }
    }
    chosen
}

fn most_recent_time(events: &[TimingEvent], time: f64) -> TimingEvent {
    let mut chosen = events[0];
    for event in events {
        if event.time <= time {
            chosen = *event;
        } else {
            break;
        }
    }
    chosen
}

fn time_to_row(events: &[TimingEvent], time: f64) -> i64 {
    let event = most_recent_time(events, time);
    if time > event.end_time && event.spr > 0.0 {
        event.row + ((time - event.end_time) / event.spr).round() as i64
    } else {
        event.row
    }
}

fn row_to_time(events: &[TimingEvent], row: i64) -> f64 {
    let event = most_recent_row(events, row);
    if row > event.row {
        event.end_time + (row - event.row) as f64 * event.spr
    } else {
        event.row_time
    }
}

fn render_chart(song: &Song, chart: &Chart) -> String {
    let columns = chart.lane_count().clamp(1, 32);
    // osu! reads UTF-8 with a BOM and Windows line endings. Without them the
    // stable client reports that it will load what it can, then gives up.
    let mut out = String::from("\u{feff}");
    let push = |out: &mut String, text: &str| {
        out.push_str(text);
        out.push_str("\r\n");
    };
    push(&mut out, "osu file format v14");
    push(&mut out, "");
    push(&mut out, "[General]");
    push(&mut out, &format!("AudioFilename:{}", song.music));
    push(&mut out, "AudioLeadIn:0");
    push(&mut out, "PreviewTime:-1");
    push(&mut out, "Countdown:0");
    push(&mut out, "SampleSet:Soft");
    push(&mut out, "StackLeniency:0.7");
    push(&mut out, "Mode:3");
    push(&mut out, "LetterboxInBreaks:0");
    push(&mut out, "SpecialStyle:0");
    push(&mut out, "WidescreenStoryboard:0");
    push(&mut out, "");
    push(&mut out, "[Editor]");
    push(&mut out, "DistanceSpacing:0.8");
    push(&mut out, "BeatDivisor:2");
    push(&mut out, "GridSize:32");
    push(&mut out, "TimelineZoom:1");
    push(&mut out, "");
    push(&mut out, "[Metadata]");
    let title = if song.title_translit.is_empty() {
        &song.title
    } else {
        &song.title_translit
    };
    let artist = if song.artist_translit.is_empty() {
        &song.artist
    } else {
        &song.artist_translit
    };
    push(&mut out, &format!("Title:{title}"));
    push(&mut out, &format!("TitleUnicode:{}", song.title));
    push(&mut out, &format!("Artist:{artist}"));
    push(&mut out, &format!("ArtistUnicode:{}", song.artist));
    push(&mut out, &format!("Creator:{}", chart.description));
    push(&mut out, &format!("Version:{}", chart.difficulty.as_sm()));
    push(&mut out, "Source:");
    push(&mut out, "Tags:");
    push(&mut out, "BeatmapID:0");
    push(&mut out, "BeatmapSetID:-1");
    push(&mut out, "");
    push(&mut out, "[Difficulty]");
    push(&mut out, "HPDrainRate:5");
    push(&mut out, &format!("CircleSize:{columns}"));
    push(
        &mut out,
        &format!("OverallDifficulty:{}", chart.meter.min(10)),
    );
    push(&mut out, "ApproachRate:5");
    push(&mut out, "SliderMultiplier:1.4");
    push(&mut out, "SliderTickRate:1");
    push(&mut out, "");
    push(&mut out, "[Events]");
    push(&mut out, "//Background and Video events");
    if !song.background.is_empty() {
        push(&mut out, &format!("0,0,\"{}\",0,0", song.background));
    }
    push(&mut out, "//Break Periods");
    push(&mut out, "//Storyboard Layer 0 (Background)");
    push(&mut out, "//Storyboard Layer 1 (Fail");
    push(&mut out, "//Storyboard Layer 2 (Pass");
    push(&mut out, "//Storyboard Layer 3 (Foreground)");
    push(&mut out, "//Storyboard Sound Samples");
    let events = timing_events(&song.bpms, &song.stops, song.offset_seconds);
    push(&mut out, "");
    push(&mut out, "[TimingPoints]");
    write_timing_points(&mut out, chart, &events);
    push(&mut out, "");
    push(&mut out, "[HitObjects]");
    write_hit_objects(&mut out, chart, &events, columns);
    out
}

fn write_timing_points(out: &mut String, chart: &Chart, events: &[TimingEvent]) {
    let mut points = Vec::new();
    for (index, event) in events.iter().enumerate() {
        if event.end_time > event.time {
            let next = events.get(index + 1);
            let mut end_row = event.row + ROWS_PER_BEAT;
            if let Some(note_row) = next_note_row(chart, event.row + 1) {
                if note_row < end_row {
                    end_row = note_row;
                }
            }
            if let Some(next) = next {
                if next.row < end_row {
                    end_row = next.row;
                }
            }
            let row_diff = (end_row - event.row).max(1) as f64;
            let time_diff = (event.end_time - event.time) + row_diff * event.spr;
            points.push((event.time, time_diff / row_diff));
            points.push((event.end_time, event.spr));
        } else {
            points.push((event.time, event.spr));
        }
    }
    let mut emitted = Vec::new();
    for (time, spr) in points {
        let beat_ms = legal_beat_ms(spr);
        let time = nonnegative_timing_time(time, beat_ms).max(0.0);
        emitted.push((to_milliseconds(time).max(0), beat_ms));
    }
    // A stop that shares a row with a BPM change emits two points at one
    // timestamp. osu! refuses the map when that happens, so the later point,
    // which is the tempo that actually follows the stop, is the one kept.
    emitted.sort_by_key(|(time, _)| *time);
    let mut unique = Vec::new();
    for point in emitted {
        if unique.last().is_some_and(|(time, _)| *time == point.0) {
            unique.pop();
        }
        unique.push(point);
    }
    if unique.is_empty() {
        unique.push((0, 500.0));
    }
    for (time, beat_ms) in unique {
        out.push_str(&format!("{time},{beat_ms},4,1,0,100,1,0\r\n"));
    }
}

fn legal_beat_ms(spr: f64) -> f64 {
    let beat_ms = spr * ROWS_PER_BEAT as f64 * 1000.0;
    if !beat_ms.is_finite() || beat_ms <= 0.0 {
        return 500.0;
    }
    beat_ms.clamp(MIN_BEAT_MS, MAX_BEAT_MS)
}

fn nonnegative_timing_time(time: f64, beat_ms: f64) -> f64 {
    if time >= 0.0 {
        return time;
    }
    let seconds_per_measure = (beat_ms / 1000.0) * 4.0;
    if seconds_per_measure <= 0.0 {
        return 0.0;
    }
    seconds_per_measure - (-time).rem_euclid(seconds_per_measure)
}

fn next_note_row(chart: &Chart, after: i64) -> Option<i64> {
    chart.notes.range(after..).find_map(|(row, notes)| {
        notes
            .iter()
            .any(|note| {
                !matches!(
                    note.kind,
                    NoteKind::Empty | NoteKind::HoldEnd | NoteKind::Mine
                )
            })
            .then_some(*row)
    })
}

fn write_hit_objects(out: &mut String, chart: &Chart, events: &[TimingEvent], columns: usize) {
    let column_width = 512 / columns.max(1);
    for (row, notes) in &chart.notes {
        for (column, note) in notes.iter().enumerate() {
            if matches!(
                note.kind,
                NoteKind::Empty | NoteKind::HoldEnd | NoteKind::Mine
            ) {
                continue;
            }
            let x = column * column_width + column_width / 2;
            let time = row_to_time(events, *row);
            let end_row = if matches!(note.kind, NoteKind::HoldStart | NoteKind::RollStart) {
                hold_end_row(chart, *row, column)
            } else {
                None
            };
            out.push_str(&format!("{x},192,{}", to_milliseconds(time)));
            if let Some(end_row) = end_row {
                let end_time = row_to_time(events, end_row);
                if end_time > time {
                    out.push_str(&format!(
                        ",128,0,{}:0:0:0:0:\r\n",
                        to_milliseconds(end_time)
                    ));
                    continue;
                }
            }
            out.push_str(",1,0,0:0:0:0:\r\n");
        }
    }
}

fn hold_end_row(chart: &Chart, start: i64, column: usize) -> Option<i64> {
    chart.notes.range((start + 1)..).find_map(|(row, notes)| {
        notes
            .get(column)
            .and_then(|note| (note.kind == NoteKind::HoldEnd).then_some(*row))
    })
}

fn to_milliseconds(time: f64) -> i32 {
    (time * 1000.0 + 0.5) as i32
}

fn is_osu(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| extension.eq_ignore_ascii_case("osu"))
}

fn parse_osu(text: &str) -> OsuFile {
    let text = preprocess(text);
    let mut file = OsuFile {
        filename: String::new(),
        game_mode: 0,
        columns: 4,
        meter: 1,
        version: String::new(),
        music: String::new(),
        artist: String::new(),
        title: String::new(),
        creator: String::new(),
        background: String::new(),
        timing: Vec::new(),
        hits: Vec::new(),
    };
    let mut section = String::new();
    let mut bpm = 120.0;
    let mut saw_meter = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|rest| rest.strip_suffix(']'))
        {
            section = name.to_owned();
            continue;
        }
        match section.as_str() {
            "General" => {
                if let Some(value) = prop(line, "AudioFilename") {
                    file.music = value;
                } else if let Some(value) = prop(line, "Mode") {
                    file.game_mode = read_int(&value);
                }
            }
            "Metadata" => {
                if let Some(value) = prop(line, "Title") {
                    file.title = value;
                } else if let Some(value) = prop(line, "Artist") {
                    file.artist = value;
                } else if let Some(value) = prop(line, "Creator") {
                    file.creator = value;
                } else if let Some(value) = prop(line, "Version") {
                    file.version = value;
                }
            }
            "Difficulty" => {
                if let Some(value) = prop(line, "OverallDifficulty") {
                    file.meter = read_int(&value).clamp(0, 65535) as u16;
                    saw_meter = true;
                } else if let Some(value) = prop(line, "CircleSize") {
                    let columns = read_int(&value);
                    if columns > 0 {
                        file.columns = columns as usize;
                    }
                }
            }
            "Events" => {
                if file.background.is_empty() {
                    let fields = split_csv(line);
                    if fields.first().is_some_and(|field| field == "0") && fields.len() >= 3 {
                        file.background = unquote(&fields[2]);
                    }
                }
            }
            "TimingPoints" => {
                let fields = split_csv(line);
                if fields.len() >= 2 {
                    let time = read_f64(&fields[0]) / 1000.0;
                    let beat = read_f64(&fields[1]);
                    let seconds_per_beat = beat / 1000.0;
                    if seconds_per_beat > 0.0 {
                        let mut next = 60.0 * 1000.0 / beat;
                        let rounded = next.round();
                        if (next - rounded).abs() < 0.001 {
                            next = rounded;
                        }
                        upsert_timing(&mut file.timing, time, next);
                        bpm = next;
                    } else if seconds_per_beat != 0.0 {
                        upsert_timing(&mut file.timing, time, bpm);
                    }
                }
            }
            "HitObjects" if file.game_mode == OSUMANIA => {
                if let Some(hit) = parse_hit(line) {
                    file.hits.push(hit);
                }
            }
            _ => {}
        }
    }
    if !saw_meter {
        file.meter = 1;
    }
    file
}

fn preprocess(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut index = 0;
    while index < chars.len() {
        if chars[index] == '/' && chars.get(index + 1) == Some(&'/') {
            while index < chars.len() && chars[index] != '\n' {
                out.push(' ');
                index += 1;
            }
        } else if chars[index] == '\r' {
            out.push('\n');
            index += 1;
        } else if chars[index] == '\t' {
            out.push(' ');
            index += 1;
        } else {
            out.push(chars[index]);
            index += 1;
        }
    }
    out
}

fn prop(line: &str, name: &str) -> Option<String> {
    let rest = line.strip_prefix(name)?;
    if !(rest.is_empty() || rest.starts_with(':') || rest.starts_with(' ')) {
        return None;
    }
    line.split_once(':')
        .map(|(_, value)| value.trim().to_owned())
}

fn parse_hit(line: &str) -> Option<HitObject> {
    let fields = split_csv(line);
    if fields.len() < 4 {
        return None;
    }
    let x = read_int(&fields[0]).max(0);
    let time = read_f64(&fields[2]) * 0.001;
    let kind = read_int(&fields[3]);
    if kind & 128 != 0 {
        let end = fields
            .get(5)
            .map(|field| field.split(':').next().unwrap_or("0"))
            .unwrap_or("0");
        let end_time = (read_f64(end) * 0.001).max(time);
        Some(HitObject {
            x,
            time,
            end_time,
            hold: true,
        })
    } else if matches!(kind, 1 | 4 | 5 | 6) {
        Some(HitObject {
            x,
            time,
            end_time: time,
            hold: false,
        })
    } else {
        None
    }
}

fn upsert_timing(points: &mut Vec<(f64, TimingPoint)>, time: f64, bpm: f64) {
    if let Some((_, point)) = points.iter_mut().find(|(existing, _)| *existing == time) {
        point.bpm = bpm;
    } else {
        points.push((time, TimingPoint { bpm }));
    }
}

fn split_csv(line: &str) -> Vec<String> {
    line.split(',')
        .map(|field| field.trim().to_owned())
        .collect()
}

fn unquote(value: &str) -> String {
    let value = value.trim();
    if value.len() >= 2 && value.starts_with('"') && value.ends_with('"') {
        value[1..value.len() - 1].to_owned()
    } else {
        value.to_owned()
    }
}

fn read_int(value: &str) -> i32 {
    let value = value.trim();
    let end = value
        .char_indices()
        .skip_while(|(index, character)| {
            (*index == 0 && (*character == '+' || *character == '-')) || character.is_ascii_digit()
        })
        .map(|(index, _)| index)
        .next()
        .unwrap_or(value.len());
    value[..end].parse().unwrap_or(0)
}

fn read_f64(value: &str) -> f64 {
    let value = value.trim();
    let mut end = 0;
    for (index, character) in value.char_indices() {
        if !(character.is_ascii_digit()
            || character == '.'
            || character == '+'
            || character == '-'
            || character == 'e'
            || character == 'E')
        {
            break;
        }
        end = index + character.len_utf8();
    }
    value[..end].parse().unwrap_or(0.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_mania(version: &str, creator: &str, hits: &str) -> String {
        format!(
            "osu file format v14\n\n[General]\nAudioFilename: song.mp3\nMode: 3\n\n\
             [Metadata]\nTitle:Ageha\nArtist:Exy\nCreator:{creator}\nVersion:{version}\n\n\
             [Difficulty]\nCircleSize:4\nOverallDifficulty:7\n\n\
             [Events]\n0,0,\"bg.png\",0,0\n\n\
             [TimingPoints]\n0,500,4,1,0,100,1,0\n2000,333.333333333,4,1,0,100,1,0\n\
             1000,-100,4,1,0,100,0,0\n\n\
             [HitObjects]\n{hits}"
        )
    }

    #[test]
    fn opening_a_folder_makes_one_edit_chart_per_mania_file() {
        let dir = tempfile::tempdir().unwrap();
        let hard = dir.path().join("ageha [Hard].osu");
        let easy = dir.path().join("ageha [Easy].osu");
        fs::write(
            &hard,
            sample_mania(
                "Hard",
                "Mapper",
                "64,192,500,1,0,0:0:0:0:\n192,192,1000,128,0,1500:0:0:0:\n",
            ),
        )
        .unwrap();
        fs::write(
            &easy,
            sample_mania("Easy", "Mapper", "320,192,0,5,0,0:0:0:0:\n"),
        )
        .unwrap();
        fs::write(
            dir.path().join("standard.osu"),
            "osu file format v14\n[General]\nMode: 0\n",
        )
        .unwrap();
        let document = load_file(&hard).unwrap();
        assert_eq!(document.song.title, "Ageha");
        assert_eq!(document.song.artist, "Exy");
        assert_eq!(document.song.music, "song.mp3");
        assert_eq!(document.song.background, "bg.png");
        assert_eq!(document.song.banner, "bg.png");
        assert!((document.song.offset_seconds - 0.0).abs() < 1e-9);
        assert_eq!(document.song.bpms[0].bpm, 120.0);
        assert_eq!(document.song.charts.len(), 2);
        assert!(document
            .song
            .charts
            .iter()
            .all(|chart| chart.difficulty == Difficulty::Edit));
        assert_eq!(document.song.charts[0].edit_source, "Easy");
        assert_eq!(document.song.charts[1].edit_source, "Hard");
        assert_eq!(document.song.charts[1].description, "Mapper");
        assert_eq!(document.song.charts[1].step_type, "dance-single");
        assert_eq!(document.song.charts[1].meter, 7);
        let hard_chart = &document.song.charts[1];
        assert_eq!(
            hard_chart
                .notes
                .get(&48)
                .and_then(|notes| notes.first())
                .map(|note| note.kind),
            Some(NoteKind::Tap)
        );
        assert_eq!(
            hard_chart
                .notes
                .get(&96)
                .and_then(|notes| notes.get(1))
                .map(|note| note.kind),
            Some(NoteKind::HoldStart)
        );
        assert_eq!(
            hard_chart
                .notes
                .get(&168)
                .and_then(|notes| notes.get(1))
                .map(|note| note.kind),
            Some(NoteKind::HoldEnd)
        );
        // The velocity point is parsed after the later BPM line, so it inherits
        // 180 and moves that tempo change to row 96. ArrowVortex does the same.
        assert_eq!(document.song.bpms.len(), 2);
        assert_eq!(document.song.bpms[1].row, 96);
        assert_eq!(document.song.bpms[1].bpm, 180.0);
    }

    #[test]
    fn combo_flagged_holds_are_imported() {
        let parsed = parse_osu(&sample_mania(
            "Edit",
            "Mapper",
            "64,192,0,132,0,500:0:0:0:\n",
        ));
        assert!(parsed.hits[0].hold);
    }

    #[test]
    fn export_writes_one_file_per_difficulty_with_notes() {
        let mut song = Song {
            title: "Ageha".to_owned(),
            artist: "Exy".to_owned(),
            music: "song.mp3".to_owned(),
            background: "bg.png".to_owned(),
            offset_seconds: 0.0,
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            ..Song::default()
        };
        song.charts.push(chart_with_tap(Difficulty::Beginner, 0, 0));
        song.charts.push(Chart {
            difficulty: Difficulty::Easy,
            ..Chart::default()
        });
        song.charts.push(chart_with_tap(Difficulty::Edit, 48, 1));
        song.charts.push(chart_with_tap(Difficulty::Edit, 96, 2));
        let dir = tempfile::tempdir().unwrap();
        let written = export_directory(&song, dir.path(), "ageha").unwrap();
        let names = written
            .iter()
            .map(|path| path.file_name().unwrap().to_string_lossy().into_owned())
            .collect::<Vec<_>>();
        assert_eq!(
            names,
            vec![
                "ageha [Beginner].osu".to_owned(),
                "ageha [Edit].osu".to_owned(),
                "ageha [Edit 2].osu".to_owned(),
            ]
        );
        let text = exported_text(&written[0]);
        assert!(text.starts_with("osu file format v14\r\n"));
        assert!(text.contains("AudioFilename:song.mp3\r\n"));
        assert!(text.contains("Mode:3\r\n"));
        assert!(text.contains("Title:Ageha\r\n"));
        assert!(text.contains("TitleUnicode:Ageha\r\n"));
        assert!(text.contains("Version:Beginner\r\n"));
        assert!(text.contains("CircleSize:4\r\n"));
        assert!(text.contains("0,0,\"bg.png\",0,0\r\n"));
        assert!(text.contains("0,500,4,1,0,100,1,0\r\n"));
        assert!(text.contains("64,192,0,1,0,0:0:0:0:\r\n"));
        let edit = exported_text(&written[1]);
        assert!(edit.contains("192,192,500,1,0,0:0:0:0:\r\n"));
        assert!(edit.contains("//Storyboard Layer 1 (Fail\r\n"));
    }

    #[test]
    fn exported_hold_and_stop_match_arrowvortex_timing() {
        let mut song = Song {
            title: "Stops".to_owned(),
            music: "song.ogg".to_owned(),
            offset_seconds: 0.5,
            bpms: vec![BpmSegment { row: 0, bpm: 120.0 }],
            stops: vec![StopSegment {
                row: 48,
                seconds: 1.0,
                ..StopSegment::default()
            }],
            ..Song::default()
        };
        let mut chart = chart_with_tap(Difficulty::Hard, 0, 0);
        chart.notes.insert(
            96,
            vec![
                Note::default(),
                Note {
                    kind: NoteKind::HoldStart,
                    player: 0,
                },
                Note::default(),
                Note::default(),
            ],
        );
        chart.notes.insert(
            144,
            vec![
                Note::default(),
                Note {
                    kind: NoteKind::HoldEnd,
                    player: 0,
                },
                Note::default(),
                Note::default(),
            ],
        );
        song.charts.push(chart);
        let dir = tempfile::tempdir().unwrap();
        let written = export_directory(&song, dir.path(), "stops").unwrap();
        let text = exported_text(&written[0]);
        // Offset 0.5s at 120 BPM wraps into the last beat of the previous measure.
        assert!(text.contains("1500,500,4,1,0,100,1,0\r\n"), "{text}");
        assert!(text.contains(",128,0,"), "{text}");
        assert!(text.contains(":0:0:0:0:\r\n"), "{text}");
        let reloaded = parse_osu(&text);
        assert_eq!(reloaded.game_mode, OSUMANIA);
        assert!(reloaded.hits.iter().any(|hit| hit.hold));
    }

    #[test]
    fn export_base_name_strips_the_difficulty_suffix() {
        assert_eq!(
            export_base_name(Path::new("/songs/ageha [Edit 2].osu")),
            "ageha"
        );
        assert_eq!(export_base_name(Path::new("song.sm")), "song");
    }

    #[test]
    fn column_count_uses_the_first_arrowvortex_style() {
        assert_eq!(step_type_for_columns(4), "dance-single");
        assert_eq!(step_type_for_columns(6), "dance-solo");
        assert_eq!(step_type_for_columns(7), "kb7-single");
        assert_eq!(step_type_for_columns(8), "dance-double");
    }

    #[test]
    fn exported_timing_stays_inside_osu_limits() {
        let mut song = Song {
            title: "Ageha".to_owned(),
            music: "Ageha.mp3".to_owned(),
            offset_seconds: -1.442,
            bpms: vec![
                BpmSegment { row: 0, bpm: 180.0 },
                BpmSegment {
                    row: 32 * ROWS_PER_BEAT,
                    bpm: 90.0,
                },
            ],
            stops: vec![
                StopSegment {
                    row: ROWS_PER_BEAT,
                    seconds: 2.0,
                    ..StopSegment::default()
                },
                StopSegment {
                    row: 32 * ROWS_PER_BEAT,
                    seconds: 0.667,
                    ..StopSegment::default()
                },
            ],
            ..Song::default()
        };
        let mut chart = chart_with_tap(Difficulty::Hard, 0, 0);
        chart.meter = 11;
        chart.notes.insert(
            ROWS_PER_BEAT + 1,
            vec![
                Note {
                    kind: NoteKind::Tap,
                    player: 0,
                },
                Note::default(),
                Note::default(),
                Note::default(),
            ],
        );
        song.charts.push(chart);
        let dir = tempfile::tempdir().unwrap();
        let written = export_directory(&song, dir.path(), "ageha").unwrap();
        let text = exported_text(&written[0]);
        assert!(text.contains("OverallDifficulty:10\r\n"), "{text}");
        let timing = text
            .split("[TimingPoints]\r\n")
            .nth(1)
            .unwrap()
            .split("\r\n[HitObjects]")
            .next()
            .unwrap();
        let mut previous = -1;
        let mut timing_lines = 0;
        for line in timing.lines().filter(|line| !line.is_empty()) {
            let mut fields = line.split(',');
            let time: i32 = fields.next().unwrap().parse().unwrap();
            let beat_ms: f64 = fields.next().unwrap().parse().unwrap();
            assert!(
                time > previous,
                "timing points must be strictly increasing: {line}"
            );
            assert!(
                (MIN_BEAT_MS..=MAX_BEAT_MS).contains(&beat_ms),
                "beat length {beat_ms} is outside the range osu! loads"
            );
            previous = time;
            timing_lines += 1;
        }
        assert!(timing_lines >= 2, "{text}");
    }

    fn exported_text(path: &std::path::Path) -> String {
        let raw = fs::read(path).unwrap();
        assert_eq!(
            &raw[..3],
            b"\xef\xbb\xbf",
            "osu! files start with a UTF-8 BOM"
        );
        let text = String::from_utf8(raw).unwrap();
        let body = text.trim_start_matches('\u{feff}');
        assert!(body.contains("\r\n"), "osu! files use Windows line endings");
        assert!(
            !body
                .as_bytes()
                .windows(2)
                .any(|pair| pair[1] == b'\n' && pair[0] != b'\r'),
            "found a bare line feed"
        );
        body.to_owned()
    }

    fn chart_with_tap(difficulty: Difficulty, row: i64, lane: usize) -> Chart {
        let mut notes = vec![Note::default(); 4];
        notes[lane].kind = NoteKind::Tap;
        Chart {
            step_type: "dance-single".to_owned(),
            difficulty,
            meter: 1,
            notes: BTreeMap::from([(row, notes)]),
            ..Chart::default()
        }
    }
}
