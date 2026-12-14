// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::path::Path;

use crate::model::{
    lanes_for_step_type, BpmSegment, Chart, Difficulty, DisplayBpm, Note, NoteKind, SmDocument,
    StopSegment,
};
use crate::sm::{scan_tags, SmError};

pub use crate::sm::read_file;

pub fn parse(source: &str) -> Result<SmDocument, SmError> {
    let tags = scan_tags(source)?;
    let mut document = SmDocument {
        tags,
        ..Default::default()
    };

    for tag in &document.tags {
        let name = tag.name.to_ascii_uppercase();
        match name.as_str() {
            "TITLE" => document.song.title = tag.value.trim().to_owned(),
            "ARTIST" => document.song.artist = tag.value.trim().to_owned(),
            "FILE" | "MUSIC" => document.song.music = tag.value.trim().to_owned(),
            "GAP" => {
                if let Ok(gap_ms) = tag.value.trim().parse::<f64>() {
                    document.song.offset_seconds = -gap_ms * 0.001;
                }
            }
            "BPM" => {
                if let Ok(bpm) = tag.value.trim().parse::<f64>() {
                    if bpm > 0.0 {
                        document.song.bpms.push(BpmSegment { row: 0, bpm });
                    }
                }
            }
            "CHANGEBPM" => document.song.bpms.extend(parse_dwi_bpm_list(&tag.value)?),
            "FREEZE" => document
                .song
                .stops
                .extend(parse_dwi_freeze_list(&tag.value)?),
            "DISPLAYBPM" => {
                document.song.display_bpm = parse_dwi_display_bpm(tag.value.trim())?;
            }
            "SAMPLESTART" => {
                document.song.sample_start_seconds = parse_number("SAMPLESTART", tag.value.trim())?;
            }
            "SAMPLELENGTH" => {
                document.song.sample_length_seconds =
                    parse_number("SAMPLELENGTH", tag.value.trim())?;
            }
            "CDTITLE" => document.song.cd_title = tag.value.trim().to_owned(),
            "SINGLE" => {
                if let Some(chart) = parse_dwi_chart(&tag.value, "dance-single", 1, 4)? {
                    document.song.charts.push(chart);
                }
            }
            "DOUBLE" => {
                if let Some(chart) = parse_dwi_chart(&tag.value, "dance-double", 2, 8)? {
                    document.song.charts.push(chart);
                }
            }
            "COUPLE" => {
                if let Some(chart) = parse_dwi_chart(&tag.value, "dance-couple", 2, 8)? {
                    document.song.charts.push(chart);
                }
            }
            "SOLO" => {
                if let Some(chart) = parse_dwi_chart(&tag.value, "dance-solo", 1, 6)? {
                    document.song.charts.push(chart);
                }
            }
            _ => {}
        }
    }

    document.song.bpms.sort_by_key(|segment| segment.row);
    document.song.stops.sort_by_key(|segment| segment.row);
    Ok(document)
}

pub fn parse_file(path: &Path) -> Result<SmDocument, SmError> {
    let source = read_file(path).map_err(|error| SmError::InvalidNumber {
        tag: "FILE".to_owned(),
        value: error.to_string(),
    })?;
    let mut document = parse(&source)?;
    guess_assets(path, &mut document);
    Ok(document)
}

fn guess_assets(path: &Path, document: &mut SmDocument) {
    let parent = path.parent().unwrap_or_else(|| Path::new("."));
    let stem = path
        .file_stem()
        .map(|value| value.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    let entries = std::fs::read_dir(parent).ok();
    let song = &mut document.song;
    if song.music.is_empty() && !stem.is_empty() {
        for ext in ["mp3", "ogg", "wav"] {
            let candidate = format!("{stem}.{ext}");
            if parent.join(&candidate).is_file() {
                song.music = candidate;
                break;
            }
        }
    }
    if song.banner.is_empty() && !stem.is_empty() {
        let candidate = format!("{stem}-bn.png");
        if parent.join(&candidate).is_file() {
            song.banner = candidate;
        } else {
            let candidate = format!("{stem}.png");
            if parent.join(&candidate).is_file() {
                song.banner = candidate;
            }
        }
    }
    if song.background.is_empty() && !stem.is_empty() {
        let candidate = format!("{stem}-bg.png");
        if parent.join(&candidate).is_file() {
            song.background = candidate;
        }
    }
    if song.cd_title.is_empty() {
        if let Some(entries) = entries {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with('!') {
                    song.cd_title = name;
                    break;
                }
            }
        }
    }
}

fn parse_number<T>(tag: &str, value: &str) -> Result<T, SmError>
where
    T: std::str::FromStr,
{
    value.parse().map_err(|_| SmError::InvalidNumber {
        tag: tag.to_owned(),
        value: value.to_owned(),
    })
}

fn parse_dwi_display_bpm(value: &str) -> Result<DisplayBpm, SmError> {
    if value.is_empty() {
        return Ok(DisplayBpm::Actual);
    }
    if value == "*" {
        return Ok(DisplayBpm::Random);
    }
    if let Some((minimum, maximum)) = value.split_once("..") {
        return Ok(DisplayBpm::Custom {
            minimum: parse_number("DISPLAYBPM", minimum.trim())?,
            maximum: parse_number("DISPLAYBPM", maximum.trim())?,
        });
    }
    let bpm = parse_number::<f64>("DISPLAYBPM", value)?;
    Ok(DisplayBpm::Custom {
        minimum: bpm,
        maximum: bpm,
    })
}

fn parse_dwi_bpm_list(value: &str) -> Result<Vec<BpmSegment>, SmError> {
    value
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let (beat, bpm) = entry
                .split_once('=')
                .ok_or_else(|| SmError::InvalidNumber {
                    tag: "CHANGEBPM".to_owned(),
                    value: entry.trim().to_owned(),
                })?;
            let bpm: f64 = parse_number("CHANGEBPM", bpm.trim())?;
            if bpm <= 0.0 {
                return Err(SmError::InvalidNumber {
                    tag: "CHANGEBPM".to_owned(),
                    value: entry.trim().to_owned(),
                });
            }
            Ok(BpmSegment {
                row: dwi_beat_to_row(beat.trim())?,
                bpm,
            })
        })
        .collect()
}

fn parse_dwi_freeze_list(value: &str) -> Result<Vec<StopSegment>, SmError> {
    value
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let (beat, ms) = entry
                .split_once('=')
                .ok_or_else(|| SmError::InvalidNumber {
                    tag: "FREEZE".to_owned(),
                    value: entry.trim().to_owned(),
                })?;
            Ok(StopSegment {
                row: dwi_beat_to_row(beat.trim())?,
                seconds: parse_number::<f64>("FREEZE", ms.trim())? * 0.001,
                collapsed_rows: 0,
            })
        })
        .collect()
}

fn dwi_beat_to_row(beat: &str) -> Result<i64, SmError> {
    let beat: f64 = parse_number("beat", beat)?;
    Ok((beat * 12.0).round() as i64)
}

fn parse_dwi_chart(
    value: &str,
    step_type: &str,
    num_pads: usize,
    num_cols: usize,
) -> Result<Option<Chart>, SmError> {
    let parts: Vec<&str> = value.splitn(2 + num_pads, ':').collect();
    if parts.len() != 2 + num_pads {
        return Ok(None);
    }
    let difficulty = Difficulty::parse(parts[0].trim());
    let meter = parts[1].trim().parse().unwrap_or(0);
    let lanes = lanes_for_step_type(step_type).max(num_cols);
    let mut notes = BTreeMap::new();
    for (pad_index, pad_notes) in parts[2..].iter().enumerate() {
        let player = pad_index as u8;
        let map = column_map(num_cols, pad_index);
        parse_dwi_pad_notes(pad_notes, &map, lanes, player, &mut notes);
    }
    if notes.is_empty() {
        return Ok(None);
    }
    Ok(Some(Chart {
        step_type: step_type.to_owned(),
        description: String::new(),
        difficulty,
        meter,
        radar_values: String::new(),
        layer_stack: crate::note_layers::ChartLayerStack::default(),
        notes,
        measure_rows: Vec::new(),
        edit_source: String::new(),
        ephemeral: false,
        unlaunched: false,
        split_timing: None,
        preserved_tags: Vec::new(),
    }))
}

fn column_map(num_cols: usize, pad: usize) -> [i32; 16] {
    const NOTE_L: usize = 1;
    const NOTE_UL: usize = 2;
    const NOTE_D: usize = 3;
    const NOTE_U: usize = 4;
    const NOTE_UR: usize = 5;
    const NOTE_R: usize = 6;
    let mut map = [-1i32; 16];
    match num_cols {
        4 => {
            map[NOTE_L] = 0;
            map[NOTE_D] = 1;
            map[NOTE_U] = 2;
            map[NOTE_R] = 3;
        }
        6 => {
            map[NOTE_L] = 0;
            map[NOTE_UL] = 1;
            map[NOTE_D] = 2;
            map[NOTE_U] = 3;
            map[NOTE_UR] = 4;
            map[NOTE_R] = 5;
        }
        8 => {
            let offset = (pad * 4) as i32;
            map[NOTE_L] = offset;
            map[NOTE_D] = offset + 1;
            map[NOTE_U] = offset + 2;
            map[NOTE_R] = offset + 3;
        }
        _ => {}
    }
    map
}

fn parse_dwi_pad_notes(
    data: &str,
    map: &[i32; 16],
    lanes: usize,
    player: u8,
    notes: &mut BTreeMap<i64, Vec<Note>>,
) {
    let mut cursor = 0;
    let bytes = data.as_bytes();
    let mut row = 0_i64;
    let mut quantization = 24_i64;
    let mut holds = [None::<i64>; 8];

    while cursor < bytes.len() {
        match bytes[cursor] {
            b'\t' | b'\n' | b'\r' | b' ' => {
                cursor += 1;
            }
            b'(' => {
                quantization = 12;
                cursor += 1;
            }
            b'[' => {
                quantization = 8;
                cursor += 1;
            }
            b'{' => {
                quantization = 3;
                cursor += 1;
            }
            b'`' => {
                quantization = 1;
                cursor += 1;
            }
            b')' | b']' | b'}' | b'\'' => {
                quantization = 24;
                cursor += 1;
            }
            _ => {
                let consumed =
                    read_dwi_note_row(&data[cursor..], row, map, lanes, player, &mut holds, notes);
                if consumed == 0 {
                    cursor += 1;
                } else {
                    cursor += consumed;
                    row += quantization;
                }
            }
        }
    }
}

fn read_dwi_note_row(
    data: &str,
    row: i64,
    map: &[i32; 16],
    lanes: usize,
    player: u8,
    holds: &mut [Option<i64>; 8],
    notes: &mut BTreeMap<i64, Vec<Note>>,
) -> usize {
    const STEP_BIT: u8 = 1;
    const HOLD_BIT: u8 = 2;

    let (begin, end, consumed) = if data.starts_with('<') {
        let close = data.find('>').map(|index| index + 1).unwrap_or(data.len());
        (1, close - 1, close)
    } else {
        let mut end = 1usize;
        if data.len() >= 2 && data.as_bytes()[1] == b'!' {
            end = 3;
        }
        (0, end.min(data.len()), end.min(data.len()))
    };

    let slice = data.get(begin..end).unwrap_or_default();
    let mut cols = [0u8; 8];
    let mut fill = STEP_BIT;
    for ch in slice.chars() {
        if ch == '!' {
            fill = HOLD_BIT;
        } else {
            let (first, second) = char_to_columns(ch, map);
            if (0..8).contains(&first) {
                cols[first as usize] |= fill;
            }
            if (0..8).contains(&second) {
                cols[second as usize] |= fill;
            }
        }
    }

    for col in 0..8 {
        if cols[col] == 0 {
            continue;
        }
        let lane = col;
        if lane >= lanes {
            continue;
        }
        if holds[col].is_some() {
            let start_row = holds[col].take().unwrap();
            place_hold_end(notes, row, lane, player, lanes);
            let _ = start_row;
        } else {
            let kind = if cols[col] & HOLD_BIT != 0 {
                holds[col] = Some(row);
                NoteKind::HoldStart
            } else {
                NoteKind::Tap
            };
            place_note(notes, row, lane, kind, player, lanes);
        }
    }

    consumed
}

fn place_note(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    kind: NoteKind,
    player: u8,
    lanes: usize,
) {
    let row_notes = notes
        .entry(row)
        .or_insert_with(|| vec![Note::default(); lanes]);
    if row_notes.len() < lanes {
        row_notes.resize(lanes, Note::default());
    }
    row_notes[lane] = Note { kind, player };
}

fn place_hold_end(
    notes: &mut BTreeMap<i64, Vec<Note>>,
    row: i64,
    lane: usize,
    player: u8,
    lanes: usize,
) {
    place_note(notes, row, lane, NoteKind::HoldEnd, player, lanes);
}

fn char_to_columns(ch: char, map: &[i32; 16]) -> (i32, i32) {
    let (a, b) = match ch {
        '0' => (0, 0),
        '1' => (3, 1),
        '2' => (3, 0),
        '3' => (3, 6),
        '4' => (1, 0),
        '5' => (0, 0),
        '6' => (6, 0),
        '7' => (4, 1),
        '8' => (4, 0),
        '9' => (4, 6),
        'A' => (4, 3),
        'B' => (1, 6),
        'C' => (2, 0),
        'D' => (5, 0),
        'E' => (1, 2),
        'F' => (2, 3),
        'G' => (2, 4),
        'H' => (2, 6),
        'I' => (1, 5),
        'J' => (3, 5),
        'K' => (4, 5),
        'L' => (5, 6),
        'M' => (2, 5),
        _ => (0, 0),
    };
    let first = if a == 0 { -1 } else { map[a] };
    let second = if b == 0 { -1 } else { map[b] };
    (first, second)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const MINI: &str = r#"
#TITLE:Mini;
#FILE:song.ogg;
#BPM:120;
#GAP:100;
#CHANGEBPM:12.000=100.000;
#SINGLE:BASIC:5:
0000
22
;
"#;

    #[test]
    fn parses_metadata_and_timing() {
        let document = parse(MINI).unwrap();
        assert_eq!(document.song.title, "Mini");
        assert_eq!(document.song.music, "song.ogg");
        assert!((document.song.offset_seconds + 0.1).abs() < 1e-6);
        assert_eq!(document.song.bpms.len(), 2);
        assert_eq!(document.song.bpms[1].row, 144);
        assert_eq!(document.song.charts.len(), 1);
    }

    #[test]
    fn parses_solo_and_freeze_notation() {
        let source = r#"
#TITLE:Solo;
#FILE:song.ogg;
#BPM:120;
#GAP:0;
#FREEZE:4.000=500;
#SOLO:HARD:7:
1212
2[
0000
]
0000
;
"#;
        let document = parse(source).unwrap();
        assert_eq!(document.song.charts.len(), 1);
        assert_eq!(document.song.charts[0].step_type, "dance-solo");
        assert!(document.song.charts[0].note_count() >= 1);
        assert_eq!(document.song.stops.len(), 1);
        assert_eq!(document.song.stops[0].row, 48);
        assert!((document.song.stops[0].seconds - 0.5).abs() < 1e-6);
        let saved = crate::sm::write(&document);
        for tag in ["#FILE:", "#BPM:", "#GAP:", "#FREEZE:", "#SOLO:", "#SINGLE:"] {
            assert!(!saved.contains(tag), "{tag} remained in:\n{saved}");
        }
        assert!(!saved.contains('!'));
        assert!(!saved.contains('['));
        assert!(saved.contains("#MUSIC:song.ogg;"));
        assert!(saved.contains("#BPMS:"));
        assert!(saved.contains("#STOPS:"));
        assert!(saved.contains("#NOTES:"));
        assert!(saved.contains("dance-solo"));
    }

    #[test]
    fn parses_real_ernst_fixture_when_present() {
        let path =
            PathBuf::from("/mnt/z/sm-songs/Songs/Jumpjack Resteps/Ninshikou - Ernst/ernst.dwi");
        if !path.is_file() {
            return;
        }
        let document = parse_file(&path).unwrap();
        assert_eq!(document.song.title, "Ernst KBCIII");
        assert!(document.song.music.contains("Ernst.mp3"));
        assert_eq!(document.song.charts.len(), 2);
        assert!(document.song.charts[0].note_count() > 100);
    }
}
