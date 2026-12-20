// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::fmt::Write;
use std::path::{Path, PathBuf};

use thiserror::Error;

use crate::bg_changes::{format_bg_changes, layer_index_from_tag, merge_bg_changes_tag};
use crate::model::{
    canonical_step_type, lanes_for_step_type, BpmSegment, Chart, DelaySegment, Difficulty,
    DisplayBpm, FakeRegion,
    LabelSegment, Note, NoteKind, RawTag, ScrollSegment, SmDocument, SpeedSegment, SplitTiming,
    StopSegment, WarpSegment, ROWS_PER_BEAT,
};

#[derive(Debug, Error)]
pub enum SmError {
    #[error("tag #{0} has no terminating semicolon")]
    UnterminatedTag(String),
    #[error("invalid number `{value}` in #{tag}")]
    InvalidNumber { tag: String, value: String },
    #[error("invalid #NOTES block: {0}")]
    InvalidNotes(String),
}

pub fn read_file(path: &Path) -> std::io::Result<String> {
    let bytes = std::fs::read(path)?;
    Ok(decode_bytes(&bytes))
}

pub fn decode_bytes(bytes: &[u8]) -> String {
    let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    if let Ok(text) = std::str::from_utf8(bytes) {
        return text.to_owned();
    }
    // Japanese simfiles are usually Shift_JIS. Western StepMania exports often use
    // Windows-1252 bytes (e.g. 0x85 for … in #MUSIC) that Shift_JIS cannot decode.
    let (shift_jis, _, had_errors) = encoding_rs::SHIFT_JIS.decode(bytes);
    if !had_errors {
        return shift_jis.into_owned();
    }
    encoding_rs::WINDOWS_1252.decode(bytes).0.into_owned()
}

/// Resolve `#MUSIC` relative to a simfile directory (exact path, then case-insensitive name).
pub fn resolve_music_path(simfile_dir: &Path, music: &str) -> PathBuf {
    let music = music.trim();
    if music.is_empty() {
        return PathBuf::new();
    }
    let relative = PathBuf::from(music.replace('\\', "/"));
    if relative.is_absolute() {
        if relative.is_file() {
            return relative;
        }
        return relative;
    }
    let direct = simfile_dir.join(&relative);
    if direct.is_file() {
        return direct;
    }
    let Some(expected_name) = relative.file_name() else {
        return direct;
    };
    let expected = expected_name.to_string_lossy().to_ascii_lowercase();
    if let Ok(entries) = std::fs::read_dir(simfile_dir) {
        for entry in entries.flatten() {
            if !entry.file_type().is_ok_and(|kind| kind.is_file()) {
                continue;
            }
            if entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(&expected)
            {
                return entry.path();
            }
        }
    }
    direct
}

pub fn parse(source: &str) -> Result<SmDocument, SmError> {
    let tags = scan_tags(source)?;
    let mut document = SmDocument {
        tags,
        ..Default::default()
    };
    apply_document_tags(&mut document)?;
    Ok(document)
}

fn apply_document_tags(document: &mut SmDocument) -> Result<(), SmError> {
    let mut loaded_comments = false;
    let mut loaded_note_layers = false;
    let mut requantize_payload = None;
    let mut in_chart = false;
    let ssc = document
        .tags
        .iter()
        .any(|tag| tag.name.eq_ignore_ascii_case("NOTEDATA"));
    if ssc {
        document.song.opened_as_ssc = true;
    }

    for tag in document.tags.clone() {
        let name = tag.name.to_ascii_uppercase();
        if ssc && is_ssc_cache_tag(&name) {
            continue;
        }
        if name == "NOTEDATA" {
            document.song.charts.push(Chart::default());
            in_chart = true;
            continue;
        }
        if ssc && name == "NOTES" && in_chart {
            if let Some(chart) = document.song.charts.last_mut() {
                apply_ssc_notes_body(chart, &tag.value)?;
            }
            continue;
        }
        if in_chart {
            if apply_chart_tag(document.song.charts.last_mut().unwrap(), &name, &tag)? {
                continue;
            }
            document
                .song
                .charts
                .last_mut()
                .unwrap()
                .preserved_tags
                .push(tag);
            continue;
        }
        match name.as_str() {
            "TITLE" => document.song.title = tag.value.trim().to_owned(),
            "SUBTITLE" => document.song.subtitle = tag.value.trim().to_owned(),
            "ARTIST" => document.song.artist = tag.value.trim().to_owned(),
            "TITLETRANSLIT" => document.song.title_translit = tag.value.trim().to_owned(),
            "SUBTITLETRANSLIT" => {
                document.song.subtitle_translit = tag.value.trim().to_owned();
            }
            "ARTISTTRANSLIT" => document.song.artist_translit = tag.value.trim().to_owned(),
            "CREDIT" => document.song.credit = tag.value.trim().to_owned(),
            "SELECTABLE" => {
                document.song.selectable = !tag.value.trim().eq_ignore_ascii_case("NO");
            }
            "DISPLAYBPM" => document.song.display_bpm = parse_display_bpm(tag.value.trim())?,
            "SAMPLESTART" => {
                document.song.sample_start_seconds = parse_number("SAMPLESTART", tag.value.trim())?;
            }
            "SAMPLELENGTH" => {
                document.song.sample_length_seconds =
                    parse_number("SAMPLELENGTH", tag.value.trim())?;
            }
            "MUSIC" => document.song.music = tag.value.trim().to_owned(),
            "BANNER" => document.song.banner = tag.value.trim().to_owned(),
            "BACKGROUND" => document.song.background = tag.value.trim().to_owned(),
            "CDTITLE" => document.song.cd_title = tag.value.trim().to_owned(),
            "OFFSET" => {
                document.song.offset_seconds = parse_number("OFFSET", tag.value.trim())?;
            }
            "BPMS" => document.song.bpms = parse_segments("BPMS", &tag.value, true)?,
            "STOPS" => document.song.stops = parse_stops(&tag.value)?,
            "DELAYS" => document.song.delays = parse_delays(&tag.value)?,
            "WARPS" => document.song.warps = parse_warps(&tag.value)?,
            "FAKES" => document.song.fakes = parse_fakes(&tag.value)?,
            "SCROLLS" => document.song.scrolls = parse_scrolls(&tag.value)?,
            "SPEEDS" => document.song.speeds = parse_speeds(&tag.value)?,
            "LABELS" => document.song.labels = parse_labels(&tag.value)?,
            _ if layer_index_from_tag(&name).is_some() => {
                if let Some(layer) = layer_index_from_tag(&name) {
                    merge_bg_changes_tag(&mut document.song.background_layers[layer], &tag.value);
                }
            }
            "NOTES" => {
                if !ssc {
                    document.song.charts.push(parse_chart(&tag.value)?);
                }
            }
            "DDREAMCOMMENTS" => {
                if let Some(comments) = crate::comments::decode(&tag.value) {
                    document.song.comments = comments;
                    loaded_comments = true;
                }
            }
            "DDREAMNOTELAYERS" => {
                if let Some(records) = crate::note_layers::decode(&tag.value) {
                    crate::note_layers::apply_records(&mut document.song.charts, &records);
                    loaded_note_layers = true;
                }
            }
            "DDREAMREQUANT" => {
                requantize_payload = Some(tag.value);
            }
            _ => {
                if ssc && !in_chart && !is_song_tag(&name) {
                    document.song.preserved_tags.push(tag);
                }
            }
        }
    }

    document.song.bpms.sort_by_key(|segment| segment.row);
    document.song.stops.sort_by_key(|segment| segment.row);
    document.song.delays.sort_by_key(|segment| segment.row);
    document.song.warps.sort_by_key(|segment| segment.row);
    document.song.fakes.sort_by_key(|segment| segment.row);
    document.song.scrolls.sort_by_key(|segment| segment.row);
    document.song.speeds.sort_by_key(|segment| segment.row);
    document.song.labels.sort_by_key(|segment| segment.row);
    for chart in &mut document.song.charts {
        crate::note_layers::ensure_stack(chart);
        crate::note_layers::load_active_layer_into_chart_notes(chart);
    }
    if loaded_comments {
        document
            .tags
            .retain(|tag| !tag.name.eq_ignore_ascii_case(crate::comments::TAG));
    }
    if loaded_note_layers {
        document
            .tags
            .retain(|tag| !tag.name.eq_ignore_ascii_case(crate::note_layers::TAG));
    }
    if let Some(payload) = requantize_payload {
        document.song.requantize =
            crate::recolor::apply_requantize_records(&document.song.charts, &payload);
        document
            .tags
            .retain(|tag| !tag.name.eq_ignore_ascii_case(crate::recolor::TAG));
    }
    Ok(())
}

const SSC_CACHE_TAGS: &[&str] = &[
    "FIRSTSECOND",
    "LASTSECOND",
    "SONGFILENAME",
    "HASMUSIC",
    "HASBANNER",
    "MUSICLENGTH",
    "STEPFILENAME",
];

fn is_ssc_cache_tag(name: &str) -> bool {
    SSC_CACHE_TAGS.contains(&name)
}

fn is_ssc_only_tag(name: &str) -> bool {
    matches!(
        name,
        "VERSION" | "NOTEDATA" | "NOTES2" | "DELAYS" | "WARPS" | "FAKES" | "SCROLLS" | "SPEEDS"
            | "LABELS"
            | "STEPSTYPE"
            | "DESCRIPTION"
            | "DIFFICULTY"
            | "METER"
    ) || is_ssc_cache_tag(name)
}

fn is_song_tag(name: &str) -> bool {
    matches!(
        name,
        "TITLE"
            | "SUBTITLE"
            | "ARTIST"
            | "TITLETRANSLIT"
            | "SUBTITLETRANSLIT"
            | "ARTISTTRANSLIT"
            | "CREDIT"
            | "SELECTABLE"
            | "DISPLAYBPM"
            | "SAMPLESTART"
            | "SAMPLELENGTH"
            | "MUSIC"
            | "BANNER"
            | "BACKGROUND"
            | "CDTITLE"
            | "OFFSET"
            | "BPMS"
            | "STOPS"
            | "DELAYS"
            | "WARPS"
            | "FAKES"
            | "SCROLLS"
            | "SPEEDS"
            | "LABELS"
            | "BGCHANGES"
            | "BGCHANGES1"
            | "BGCHANGES2"
            | "ANIMATIONS"
            | "NOTES"
            | "NOTES2"
            | "NOTEDATA"
            | "VERSION"
            | "DDREAMCOMMENTS"
            | "DDREAMNOTELAYERS"
            | "DDREAMREQUANT"
    )
}

fn ensure_split(chart: &mut Chart) -> &mut SplitTiming {
    if chart.split_timing.is_none() {
        chart.split_timing = Some(SplitTiming::default());
    }
    chart.split_timing.as_mut().unwrap()
}

/// `true` when the tag belongs to the open chart and was stored.
fn apply_chart_tag(chart: &mut Chart, name: &str, tag: &RawTag) -> Result<bool, SmError> {
    match name {
        "STEPSTYPE" => chart.step_type = canonical_step_type(&tag.value),
        "DESCRIPTION" => chart.description = tag.value.trim().to_owned(),
        "DIFFICULTY" => chart.difficulty = Difficulty::parse(tag.value.trim()),
        "METER" => chart.meter = tag.value.trim().parse().unwrap_or(0),
        "RADARVALUES" => chart.radar_values = tag.value.trim().to_owned(),
        "OFFSET" => ensure_split(chart).offset_seconds = parse_number("OFFSET", tag.value.trim())?,
        "BPMS" => ensure_split(chart).bpms = parse_segments("BPMS", &tag.value, true)?,
        "STOPS" => ensure_split(chart).stops = parse_stops(&tag.value)?,
        "DELAYS" => ensure_split(chart).delays = parse_delays(&tag.value)?,
        "WARPS" => ensure_split(chart).warps = parse_warps(&tag.value)?,
        "FAKES" => ensure_split(chart).fakes = parse_fakes(&tag.value)?,
        "SCROLLS" => ensure_split(chart).scrolls = parse_scrolls(&tag.value)?,
        "SPEEDS" => ensure_split(chart).speeds = parse_speeds(&tag.value)?,
        "LABELS" => ensure_split(chart).labels = parse_labels(&tag.value)?,
        _ => return Ok(false),
    }
    Ok(true)
}

fn apply_ssc_notes_body(chart: &mut Chart, body: &str) -> Result<(), SmError> {
    let step_type = if chart.step_type.trim().is_empty() {
        "dance-single"
    } else {
        chart.step_type.as_str()
    };
    let fields: Vec<&str> = body.splitn(6, ':').collect();
    let body = if fields.len() == 6 { fields[5] } else { body };
    let (notes, measure_rows) = notes_from_body(step_type, body);
    if chart.step_type.trim().is_empty() {
        chart.step_type = step_type.to_owned();
    }
    chart.notes = notes;
    chart.measure_rows = measure_rows;
    Ok(())
}

fn beat_pairs(tag: &str, value: &str) -> Result<Vec<(i64, f64)>, SmError> {
    value
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let (beat, number) = entry.split_once('=').ok_or_else(|| SmError::InvalidNumber {
                tag: tag.to_owned(),
                value: entry.trim().to_owned(),
            })?;
            let beat: f64 = parse_number(tag, beat.trim())?;
            let number: f64 = parse_number(tag, number.trim())?;
            Ok(((beat * ROWS_PER_BEAT as f64).round() as i64, number))
        })
        .collect()
}

fn parse_delays(value: &str) -> Result<Vec<DelaySegment>, SmError> {
    Ok(beat_pairs("DELAYS", value)?
        .into_iter()
        .filter(|(_, seconds)| *seconds > 0.0)
        .map(|(row, seconds)| DelaySegment { row, seconds })
        .collect())
}

fn parse_warps(value: &str) -> Result<Vec<WarpSegment>, SmError> {
    Ok(beat_pairs("WARPS", value)?
        .into_iter()
        .filter(|(_, beats)| *beats > 0.0)
        .map(|(row, beats)| WarpSegment {
            row,
            length_rows: (beats * ROWS_PER_BEAT as f64).round() as i64,
        })
        .collect())
}

fn parse_fakes(value: &str) -> Result<Vec<FakeRegion>, SmError> {
    Ok(beat_pairs("FAKES", value)?
        .into_iter()
        .filter(|(_, beats)| *beats > 0.0)
        .map(|(row, beats)| FakeRegion {
            row,
            length_rows: (beats * ROWS_PER_BEAT as f64).round() as i64,
        })
        .collect())
}

fn parse_scrolls(value: &str) -> Result<Vec<ScrollSegment>, SmError> {
    Ok(beat_pairs("SCROLLS", value)?
        .into_iter()
        .map(|(row, ratio)| ScrollSegment { row, ratio })
        .collect())
}

fn parse_speeds(value: &str) -> Result<Vec<SpeedSegment>, SmError> {
    value
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let parts: Vec<&str> = entry.split('=').collect();
            if parts.len() < 3 {
                return Err(SmError::InvalidNumber {
                    tag: "SPEEDS".to_owned(),
                    value: entry.trim().to_owned(),
                });
            }
            let beat: f64 = parse_number("SPEEDS", parts[0].trim())?;
            let ratio: f64 = parse_number("SPEEDS", parts[1].trim())?;
            let ease: f64 = parse_number("SPEEDS", parts[2].trim())?;
            let unit = parts
                .get(3)
                .map(|unit| unit.trim() == "1")
                .unwrap_or(false);
            Ok(SpeedSegment {
                row: (beat * ROWS_PER_BEAT as f64).round() as i64,
                ratio,
                ease,
                unit_seconds: unit,
            })
        })
        .collect()
}

fn parse_labels(value: &str) -> Result<Vec<LabelSegment>, SmError> {
    Ok(value
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .filter_map(|entry| {
            let (beat, text) = entry.split_once('=')?;
            let beat: f64 = parse_number("LABELS", beat.trim()).ok()?;
            Some(LabelSegment {
                row: (beat * ROWS_PER_BEAT as f64).round() as i64,
                text: unescape_tag(text.trim()),
            })
        })
        .collect())
}

fn unescape_tag(value: &str) -> String {
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(ch) = chars.next() {
        if ch == '\\' {
            if let Some(next) = chars.next() {
                out.push(next);
            }
        } else {
            out.push(ch);
        }
    }
    out
}

fn escape_tag(value: &str) -> String {
    let mut out = String::new();
    for ch in value.chars() {
        if matches!(ch, '\\' | ':' | ';' | '#') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

/// Timing and charts used to rate a simfile. `.sm` notes are parsed as usual.
/// `.ssc` chart blocks (`#NOTEDATA` plus a following `#NOTES` body) are read
/// when the file has no `.sm`-style charts.
#[derive(Clone, Debug)]
pub struct ChartRatingInput {
    pub offset_seconds: f64,
    pub bpms: Vec<BpmSegment>,
    pub stops: Vec<StopSegment>,
    pub charts: Vec<Chart>,
}

pub fn chart_rating_input(source: &str) -> ChartRatingInput {
    if let Ok(document) = parse(source) {
        if !document.song.charts.is_empty() {
            return ChartRatingInput {
                offset_seconds: document.song.offset_seconds,
                bpms: document.song.bpms,
                stops: document.song.stops,
                charts: document.song.charts,
            };
        }
    }
    let Ok(tags) = scan_tags(source) else {
        return ChartRatingInput {
            offset_seconds: 0.0,
            bpms: Vec::new(),
            stops: Vec::new(),
            charts: Vec::new(),
        };
    };
    ssc_rating_input(&tags)
}

fn ssc_rating_input(tags: &[RawTag]) -> ChartRatingInput {
    let mut offset_seconds = 0.0;
    let mut bpms = Vec::new();
    let mut stops = Vec::new();
    let mut step_type = String::new();
    let mut description = String::new();
    let mut difficulty = Difficulty::Edit;
    let mut meter = 0_u16;
    let mut charts = Vec::new();
    for tag in tags {
        match tag.name.to_ascii_uppercase().as_str() {
            "OFFSET" => offset_seconds = tag.value.trim().parse().unwrap_or(0.0),
            "BPMS" => bpms = parse_segments("BPMS", &tag.value, true).unwrap_or_default(),
            "STOPS" => stops = parse_stops(&tag.value).unwrap_or_default(),
            "NOTEDATA" => {
                step_type.clear();
                description.clear();
                difficulty = Difficulty::Edit;
                meter = 0;
            }
            "STEPSTYPE" => step_type = canonical_step_type(&tag.value),
            "DESCRIPTION" => description = tag.value.trim().to_owned(),
            "DIFFICULTY" => difficulty = Difficulty::parse(tag.value.trim()),
            "METER" => meter = tag.value.trim().parse().unwrap_or(0),
            "NOTES" => {
                if let Ok(chart) = parse_chart(&tag.value) {
                    charts.push(chart);
                } else if !step_type.is_empty() {
                    charts.push(chart_from_body(
                        step_type.clone(),
                        description.clone(),
                        difficulty,
                        meter,
                        &tag.value,
                    ));
                }
            }
            _ => {}
        }
    }
    bpms.sort_by_key(|segment| segment.row);
    stops.sort_by_key(|segment| segment.row);
    ChartRatingInput {
        offset_seconds,
        bpms,
        stops,
        charts,
    }
}

/// Charts written into a `.sm` file.
///
/// Level Manager shows one launched chart for each step type and difficulty.
/// A save keeps that chart and drops any later chart in the same slot. Edit
/// is the exception: that slot can hold more than one chart.
fn charts_for_sm(charts: &[Chart]) -> Vec<&Chart> {
    let mut written = Vec::new();
    let mut claimed = Vec::<(String, Difficulty)>::new();
    for chart in charts {
        if chart.difficulty == Difficulty::Edit {
            if chart.should_persist() {
                written.push(chart);
            }
            continue;
        }
        let step_type = chart.step_type.trim().to_ascii_lowercase();
        if claimed
            .iter()
            .any(|(seen, difficulty)| seen == &step_type && *difficulty == chart.difficulty)
        {
            continue;
        }
        if !chart.is_launched() {
            continue;
        }
        claimed.push((step_type, chart.difficulty));
        if chart.should_persist() {
            written.push(chart);
        }
    }
    written
}

pub fn write(document: &SmDocument) -> String {
    let mut output = String::new();
    let mut chart_index = 0;
    let mut saw_bpms = false;
    let mut saw_offset = false;
    let mut seen_tags = BTreeSet::new();
    let charts = charts_for_sm(&document.song.charts);

    for tag in &document.tags {
        let name = tag.name.to_ascii_uppercase();
        // DWI chart bodies and timing aliases are already converted into
        // #NOTES, #OFFSET, #BPMS, #STOPS, and #MUSIC.
        if is_dwi_only_tag(&name) || is_ssc_only_tag(&name) {
            continue;
        }
        if name == "NOTES" {
            // A removed or duplicate chart must not fall back to the original
            // #NOTES body. That copied the surviving chart into every leftover
            // slot and saved two charts for one Level Manager row.
            write_missing_display_bpm(&mut output, &mut seen_tags, document.song.display_bpm);
            seen_tags.insert(name);
            if let Some(chart) = charts.get(chart_index).copied() {
                chart_index += 1;
                let _ = writeln!(output, "#{}:{};", tag.name, format_chart(chart));
            }
            continue;
        }
        seen_tags.insert(name.clone());
        if name == "DISPLAYBPM" {
            write_display_bpm_tag(&mut output, &tag.name, document.song.display_bpm);
            continue;
        }
        let replacement = match name.as_str() {
            "TITLE" => Some(document.song.title.clone()),
            "SUBTITLE" => Some(document.song.subtitle.clone()),
            "ARTIST" => Some(document.song.artist.clone()),
            "TITLETRANSLIT" => Some(document.song.title_translit.clone()),
            "SUBTITLETRANSLIT" => Some(document.song.subtitle_translit.clone()),
            "ARTISTTRANSLIT" => Some(document.song.artist_translit.clone()),
            "CREDIT" => Some(document.song.credit.clone()),
            "SELECTABLE" => Some(
                if document.song.selectable {
                    "YES"
                } else {
                    "NO"
                }
                .to_owned(),
            ),
            "SAMPLESTART" => Some(format_float(document.song.sample_start_seconds)),
            "SAMPLELENGTH" => Some(format_float(document.song.sample_length_seconds)),
            "MUSIC" => Some(document.song.music.clone()),
            "BANNER" => Some(document.song.banner.clone()),
            "BACKGROUND" => Some(document.song.background.clone()),
            "CDTITLE" => Some(document.song.cd_title.clone()),
            "OFFSET" => {
                saw_offset = true;
                Some(format_float(document.song.offset_seconds))
            }
            "BPMS" => {
                saw_bpms = true;
                Some(format_bpms(&document.song.bpms))
            }
            "STOPS" => Some(format_stops(&document.song.stops)),
            "BGCHANGES" | "BGCHANGES1" => {
                Some(format_bg_changes(&document.song.background_layers[0]))
            }
            "ANIMATIONS" => {
                let has_primary = document.tags.iter().any(|tag| {
                    let name = tag.name.to_ascii_uppercase();
                    name == "BGCHANGES" || name == "BGCHANGES1"
                });
                if has_primary {
                    Some(String::new())
                } else {
                    Some(format_bg_changes(&document.song.background_layers[0]))
                }
            }
            "BGCHANGES2" => Some(format_bg_changes(&document.song.background_layers[1])),
            _ => None,
        };
        let value = replacement.as_deref().unwrap_or(&tag.value);
        let _ = writeln!(output, "#{}:{};", tag.name, value);
    }

    for (name, value) in [
        ("TITLE", document.song.title.as_str()),
        ("SUBTITLE", document.song.subtitle.as_str()),
        ("ARTIST", document.song.artist.as_str()),
        ("TITLETRANSLIT", document.song.title_translit.as_str()),
        ("SUBTITLETRANSLIT", document.song.subtitle_translit.as_str()),
        ("ARTISTTRANSLIT", document.song.artist_translit.as_str()),
        ("CREDIT", document.song.credit.as_str()),
        ("MUSIC", document.song.music.as_str()),
        ("BANNER", document.song.banner.as_str()),
        ("BACKGROUND", document.song.background.as_str()),
        ("CDTITLE", document.song.cd_title.as_str()),
    ] {
        if !seen_tags.contains(name) {
            let _ = writeln!(output, "#{name}:{value};");
        }
    }
    if !saw_offset {
        let _ = writeln!(
            output,
            "#OFFSET:{};",
            format_float(document.song.offset_seconds)
        );
    }
    if !saw_bpms {
        let _ = writeln!(output, "#BPMS:{};", format_bpms(&document.song.bpms));
    }
    if !seen_tags.contains("SELECTABLE") {
        let value = if document.song.selectable {
            "YES"
        } else {
            "NO"
        };
        let _ = writeln!(output, "#SELECTABLE:{value};");
    }
    write_missing_display_bpm(&mut output, &mut seen_tags, document.song.display_bpm);
    if !seen_tags.contains("SAMPLESTART") {
        let _ = writeln!(
            output,
            "#SAMPLESTART:{};",
            format_float(document.song.sample_start_seconds)
        );
    }
    if !seen_tags.contains("SAMPLELENGTH") {
        let _ = writeln!(
            output,
            "#SAMPLELENGTH:{};",
            format_float(document.song.sample_length_seconds)
        );
    }
    if !seen_tags.contains("STOPS") {
        let _ = writeln!(output, "#STOPS:{};", format_stops(&document.song.stops));
    }
    if !seen_tags.contains("BGCHANGES")
        && !seen_tags.contains("BGCHANGES1")
        && !seen_tags.contains("ANIMATIONS")
        && !document.song.background_layers[0].is_empty()
    {
        let _ = writeln!(
            output,
            "#BGCHANGES:{};",
            format_bg_changes(&document.song.background_layers[0])
        );
    }
    for chart in charts.iter().skip(chart_index) {
        let _ = writeln!(output, "#NOTES:{};", format_chart(chart));
    }
    if !document.song.comments.is_empty() {
        let _ = writeln!(
            output,
            "#{}:{};",
            crate::comments::TAG,
            crate::comments::encode(&document.song.comments)
        );
    }
    let layer_payload = crate::note_layers::encode(&document.song.charts);
    if !layer_payload.is_empty() {
        let _ = writeln!(
            output,
            "#{}:{};",
            crate::note_layers::TAG,
            layer_payload
        );
    }
    let requantize_payload =
        crate::recolor::encode_requantize(&document.song.charts, &document.song.requantize);
    if !requantize_payload.is_empty() {
        let _ = writeln!(
            output,
            "#{}:{};",
            crate::recolor::TAG,
            requantize_payload
        );
    }
    output
}

/// Tags that exist only in `.dwi` files. StepMania ignores them, and a saved
/// `.sm` already has the converted notes and timing.
fn is_dwi_only_tag(name: &str) -> bool {
    matches!(
        name,
        "FILE" | "BPM" | "GAP" | "CHANGEBPM" | "FREEZE" | "SINGLE" | "DOUBLE" | "COUPLE" | "SOLO"
    )
}

pub fn scan_tags(source: &str) -> Result<Vec<RawTag>, SmError> {
    let bytes = source.as_bytes();
    let mut tags = Vec::new();
    let mut cursor = 0;
    while let Some(relative) = source[cursor..].find('#') {
        let start = cursor + relative + 1;
        let Some(colon_relative) = source[start..].find(':') else {
            break;
        };
        let colon = start + colon_relative;
        let name = source[start..colon].trim();
        if name.contains('\n') || name.is_empty() {
            cursor = colon + 1;
            continue;
        }
        let value_start = colon + 1;
        let Some(end_relative) = source[value_start..].find(';') else {
            return Err(SmError::UnterminatedTag(name.to_owned()));
        };
        let end = value_start + end_relative;
        let value = source[value_start..end]
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        tags.push(RawTag {
            name: name.to_owned(),
            value,
        });
        cursor = end + 1;
        if cursor >= bytes.len() {
            break;
        }
    }
    Ok(tags)
}

fn parse_segments(tag: &str, value: &str, bpm: bool) -> Result<Vec<BpmSegment>, SmError> {
    value
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let (beat, number) = entry
                .split_once('=')
                .ok_or_else(|| SmError::InvalidNumber {
                    tag: tag.to_owned(),
                    value: entry.trim().to_owned(),
                })?;
            let beat: f64 = parse_number(tag, beat.trim())?;
            let value: f64 = parse_number(tag, number.trim())?;
            if bpm && value <= 0.0 {
                return Err(SmError::InvalidNumber {
                    tag: tag.to_owned(),
                    value: number.trim().to_owned(),
                });
            }
            Ok(BpmSegment {
                row: (beat * ROWS_PER_BEAT as f64).round() as i64,
                bpm: value,
            })
        })
        .collect()
}

fn parse_stops(value: &str) -> Result<Vec<StopSegment>, SmError> {
    value
        .split(',')
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| {
            let (beat, seconds) = entry
                .split_once('=')
                .ok_or_else(|| SmError::InvalidNumber {
                    tag: "STOPS".to_owned(),
                    value: entry.trim().to_owned(),
                })?;
            Ok(StopSegment {
                row: (parse_number::<f64>("STOPS", beat.trim())? * ROWS_PER_BEAT as f64).round()
                    as i64,
                seconds: parse_number("STOPS", seconds.trim())?,
                collapsed_rows: 0,
            })
        })
        .collect()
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

fn parse_display_bpm(value: &str) -> Result<DisplayBpm, SmError> {
    if value.is_empty() {
        return Ok(DisplayBpm::Actual);
    }
    if value == "*" {
        return Ok(DisplayBpm::Random);
    }
    let (minimum, maximum) = value.split_once(':').unwrap_or((value, value));
    Ok(DisplayBpm::Custom {
        minimum: parse_number("DISPLAYBPM", minimum.trim())?,
        maximum: parse_number("DISPLAYBPM", maximum.trim())?,
    })
}

fn format_display_bpm(display: DisplayBpm) -> String {
    match display {
        DisplayBpm::Actual => String::new(),
        DisplayBpm::Custom { minimum, maximum } if (minimum - maximum).abs() < 1e-9 => {
            format_float(minimum)
        }
        DisplayBpm::Custom { minimum, maximum } => {
            format!("{}:{}", format_float(minimum), format_float(maximum))
        }
        DisplayBpm::Random => "*".to_owned(),
    }
}

fn write_display_bpm_tag(output: &mut String, name: &str, display: DisplayBpm) {
    if matches!(display, DisplayBpm::Actual) {
        return;
    }
    let _ = writeln!(output, "#{name}:{};", format_display_bpm(display));
}

fn write_missing_display_bpm(
    output: &mut String,
    seen_tags: &mut BTreeSet<String>,
    display: DisplayBpm,
) {
    if seen_tags.contains("DISPLAYBPM") || matches!(display, DisplayBpm::Actual) {
        return;
    }
    write_display_bpm_tag(output, "DISPLAYBPM", display);
    seen_tags.insert("DISPLAYBPM".to_owned());
}

fn parse_chart(value: &str) -> Result<Chart, SmError> {
    let fields: Vec<&str> = value.splitn(6, ':').collect();
    if fields.len() != 6 {
        return Err(SmError::InvalidNotes(
            "expected six colon-separated fields".to_owned(),
        ));
    }
    let step_type = canonical_step_type(fields[0]);
    let (notes, measure_rows) = notes_from_body(&step_type, fields[5]);
    Ok(Chart {
        step_type,
        description: fields[1].trim().to_owned(),
        difficulty: Difficulty::parse(fields[2]),
        meter: fields[3].trim().parse().unwrap_or_default(),
        radar_values: fields[4].trim().to_owned(),
        layer_stack: crate::note_layers::ChartLayerStack::default(),
        notes,
        measure_rows,
        edit_source: String::new(),
        ephemeral: false,
        unlaunched: false,
        split_timing: None,
        preserved_tags: Vec::new(),
    })
}

fn chart_from_body(
    step_type: String,
    description: String,
    difficulty: Difficulty,
    meter: u16,
    body: &str,
) -> Chart {
    let step_type = canonical_step_type(&step_type);
    let (notes, measure_rows) = notes_from_body(&step_type, body);
    Chart {
        step_type,
        description,
        difficulty,
        meter,
        radar_values: String::new(),
        layer_stack: crate::note_layers::ChartLayerStack::default(),
        notes,
        measure_rows,
        edit_source: String::new(),
        ephemeral: false,
        unlaunched: false,
        split_timing: None,
        preserved_tags: Vec::new(),
    }
}

fn notes_from_body(step_type: &str, body: &str) -> (BTreeMap<i64, Vec<Note>>, Vec<usize>) {
    let lanes = lanes_for_step_type(step_type);
    let mut notes = BTreeMap::new();
    let mut measure_rows = Vec::new();
    let measures: Vec<&str> = body.trim().split(',').collect();

    for (measure_index, measure) in measures.iter().enumerate() {
        let rows: Vec<&str> = measure
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty() && !line.starts_with("//"))
            .collect();
        measure_rows.push(rows.len().max(1));
        for (index, row_text) in rows.iter().enumerate() {
            let row = measure_index as i64 * ROWS_PER_BEAT * 4
                + (index as f64 * ROWS_PER_BEAT as f64 * 4.0 / rows.len() as f64).round() as i64;
            let mut row_notes = vec![Note::default(); lanes.max(row_text.chars().count())];
            for (lane, character) in row_text.chars().enumerate() {
                row_notes[lane].kind = NoteKind::from_sm(character);
            }
            if row_notes.iter().any(|note| note.kind != NoteKind::Empty) {
                notes.insert(row, row_notes);
            }
        }
    }
    (notes, measure_rows)
}

fn format_bpms(segments: &[BpmSegment]) -> String {
    segments
        .iter()
        .map(|segment| {
            format!(
                "{}={}",
                format_float(segment.row as f64 / ROWS_PER_BEAT as f64),
                format_float(segment.bpm)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n")
}

fn format_stops(segments: &[StopSegment]) -> String {
    segments
        .iter()
        .map(|segment| {
            format!(
                "{}={}",
                format_float(segment.row as f64 / ROWS_PER_BEAT as f64),
                format_float(segment.seconds)
            )
        })
        .collect::<Vec<_>>()
        .join(",\n")
}

/// Lines to write for `measure`: the parsed hint when it still reaches every
/// note row in the measure, otherwise the coarsest grid that does (so notes
/// moved off the original grid, e.g. by recolorizing, survive a save).
fn measure_line_count(
    notes: &BTreeMap<i64, Vec<Note>>,
    measure: usize,
    hint: usize,
) -> usize {
    let measure_rows = ROWS_PER_BEAT * 4;
    let start = measure as i64 * measure_rows;
    let offsets: Vec<i64> = notes
        .range(start..start + measure_rows)
        .filter(|(_, row_notes)| {
            row_notes
                .iter()
                .any(|note| note.kind != NoteKind::Empty)
        })
        .map(|(row, _)| row - start)
        .collect();
    let hint_row = |line: usize| (line as f64 * measure_rows as f64 / hint as f64).round() as i64;
    let hint_covers = offsets
        .iter()
        .all(|offset| (0..hint).any(|line| hint_row(line) == *offset));
    if hint_covers {
        return hint;
    }
    let step = offsets
        .iter()
        .fold(measure_rows, |acc, offset| gcd(acc, *offset));
    (measure_rows / step.max(1)) as usize
}

fn gcd(mut a: i64, mut b: i64) -> i64 {
    while b != 0 {
        (a, b) = (b, a.rem_euclid(b));
    }
    a.abs()
}

fn format_chart(chart: &Chart) -> String {
    let export_notes = crate::note_layers::export_notes(chart);
    format_chart_notes(chart, &export_notes)
}

fn format_chart_notes(chart: &Chart, notes: &BTreeMap<i64, Vec<Note>>) -> String {
    format!(
        "\n     {}:\n     {}:\n     {}:\n     {}:\n     {}:\n{}",
        canonical_step_type(&chart.step_type),
        chart.description,
        chart.difficulty.as_sm(),
        chart.meter,
        chart.radar_values,
        format_measures(chart, notes)
    )
}

/// Measure rows only. `.ssc` keeps the chart header in its own tags.
fn format_measures(chart: &Chart, notes: &BTreeMap<i64, Vec<Note>>) -> String {
    let lane_count = written_lane_count(chart, notes);
    let max_row = notes.keys().next_back().copied().unwrap_or(0);
    let measure_count =
        (max_row.div_euclid(ROWS_PER_BEAT * 4) + 1).max(chart.measure_rows.len() as i64) as usize;
    let mut measures = Vec::with_capacity(measure_count);
    for measure in 0..measure_count {
        let hint = chart.measure_rows.get(measure).copied().unwrap_or(4).max(1);
        let lines = measure_line_count(notes, measure, hint);
        let mut rendered = Vec::with_capacity(lines);
        for line in 0..lines {
            let row = measure as i64 * ROWS_PER_BEAT * 4
                + (line as f64 * ROWS_PER_BEAT as f64 * 4.0 / lines as f64).round() as i64;
            let row_notes = notes.get(&row);
            rendered.push(
                (0..lane_count)
                    .map(|lane| {
                        row_notes
                            .and_then(|notes| notes.get(lane))
                            .copied()
                            .unwrap_or_default()
                            .kind
                            .as_sm()
                    })
                    .collect::<String>(),
            );
        }
        measures.push(rendered.join("\n"));
    }
    measures.join("\n,\n")
}

/// Columns written for a chart. `Chart::lane_count` is only the first row, so a
/// cut/paste that removes that row (or a mine placed in a later, wider row)
/// would otherwise be dropped on save.
fn written_lane_count(chart: &Chart, notes: &BTreeMap<i64, Vec<Note>>) -> usize {
    let from_notes = notes.values().map(|row| row.len()).max().unwrap_or(0);
    from_notes
        .max(lanes_for_step_type(&chart.step_type))
        .max(1)
}

fn format_float(value: f64) -> String {
    let mut rendered = format!("{value:.6}");
    while rendered.contains('.') && rendered.ends_with('0') {
        rendered.pop();
    }
    if rendered.ends_with('.') {
        rendered.push('0');
    }
    rendered
}

pub struct SimfileWrite {
    pub text: String,
    pub omitted: Vec<&'static str>,
}

/// `ssc` writes `#VERSION:0.83` and chart blocks. `.sm` drops SSC-only segments
/// and does not turn warps into negative stops or delays into stops.
pub fn write_simfile(document: &SmDocument, ssc: bool) -> SimfileWrite {
    if ssc {
        SimfileWrite {
            text: write_ssc(document),
            omitted: Vec::new(),
        }
    } else {
        let mut omitted = Vec::new();
        if !document.song.delays.is_empty()
            || document
                .song
                .charts
                .iter()
                .any(|chart| chart.split_timing.as_ref().is_some_and(|t| !t.delays.is_empty()))
        {
            omitted.push("delays");
        }
        if !document.song.warps.is_empty()
            || document
                .song
                .charts
                .iter()
                .any(|chart| chart.split_timing.as_ref().is_some_and(|t| !t.warps.is_empty()))
        {
            omitted.push("warps");
        }
        if !document.song.fakes.is_empty()
            || document
                .song
                .charts
                .iter()
                .any(|chart| chart.split_timing.as_ref().is_some_and(|t| !t.fakes.is_empty()))
        {
            omitted.push("fakes");
        }
        if !document.song.scrolls.is_empty()
            || document
                .song
                .charts
                .iter()
                .any(|chart| chart.split_timing.as_ref().is_some_and(|t| !t.scrolls.is_empty()))
        {
            omitted.push("scrolls");
        }
        if !document.song.speeds.is_empty()
            || document
                .song
                .charts
                .iter()
                .any(|chart| chart.split_timing.as_ref().is_some_and(|t| !t.speeds.is_empty()))
        {
            omitted.push("speeds");
        }
        if !document.song.labels.is_empty()
            || document
                .song
                .charts
                .iter()
                .any(|chart| chart.split_timing.as_ref().is_some_and(|t| !t.labels.is_empty()))
        {
            omitted.push("labels");
        }
        if document
            .song
            .charts
            .iter()
            .any(|chart| chart.split_timing.is_some())
        {
            omitted.push("per-chart clocks");
        }
        SimfileWrite {
            text: write(document),
            omitted,
        }
    }
}

fn write_ssc(document: &SmDocument) -> String {
    let mut output = String::from("#VERSION:0.83;\n");
    let _ = writeln!(output, "#TITLE:{};", escape_tag(&document.song.title));
    let _ = writeln!(output, "#SUBTITLE:{};", escape_tag(&document.song.subtitle));
    let _ = writeln!(output, "#ARTIST:{};", escape_tag(&document.song.artist));
    let _ = writeln!(
        output,
        "#TITLETRANSLIT:{};",
        escape_tag(&document.song.title_translit)
    );
    let _ = writeln!(
        output,
        "#SUBTITLETRANSLIT:{};",
        escape_tag(&document.song.subtitle_translit)
    );
    let _ = writeln!(
        output,
        "#ARTISTTRANSLIT:{};",
        escape_tag(&document.song.artist_translit)
    );
    let _ = writeln!(output, "#CREDIT:{};", escape_tag(&document.song.credit));
    let _ = writeln!(
        output,
        "#SELECTABLE:{};",
        if document.song.selectable { "YES" } else { "NO" }
    );
    write_display_bpm_tag(&mut output, "DISPLAYBPM", document.song.display_bpm);
    let _ = writeln!(
        output,
        "#SAMPLESTART:{};",
        format_float(document.song.sample_start_seconds)
    );
    let _ = writeln!(
        output,
        "#SAMPLELENGTH:{};",
        format_float(document.song.sample_length_seconds)
    );
    let _ = writeln!(output, "#MUSIC:{};", escape_tag(&document.song.music));
    let _ = writeln!(output, "#BANNER:{};", escape_tag(&document.song.banner));
    let _ = writeln!(
        output,
        "#BACKGROUND:{};",
        escape_tag(&document.song.background)
    );
    let _ = writeln!(output, "#CDTITLE:{};", escape_tag(&document.song.cd_title));
    let _ = writeln!(
        output,
        "#OFFSET:{};",
        format_float(document.song.offset_seconds)
    );
    let _ = writeln!(output, "#BPMS:{};", format_bpms(&document.song.bpms));
    let _ = writeln!(output, "#STOPS:{};", format_stops(&document.song.stops));
    write_optional_timing(
        &mut output,
        "DELAYS",
        &format_beat_seconds(&rows_seconds(&document.song.delays)),
    );
    write_optional_timing(
        &mut output,
        "WARPS",
        &format_beat_seconds(&rows_beats(&document.song.warps.iter().map(|warp| {
            (warp.row, warp.length_rows)
        }).collect::<Vec<_>>())),
    );
    write_optional_timing(
        &mut output,
        "FAKES",
        &format_beat_seconds(&rows_beats(&document.song.fakes.iter().map(|fake| {
            (fake.row, fake.length_rows)
        }).collect::<Vec<_>>())),
    );
    write_optional_timing(&mut output, "SCROLLS", &format_scrolls(&document.song.scrolls));
    write_optional_timing(&mut output, "SPEEDS", &format_speeds(&document.song.speeds));
    write_optional_timing(&mut output, "LABELS", &format_labels(&document.song.labels));
    let _ = writeln!(
        output,
        "#BGCHANGES:{};",
        format_bg_changes(&document.song.background_layers[0])
    );
    if !document.song.background_layers[1].is_empty() {
        let _ = writeln!(
            output,
            "#BGCHANGES2:{};",
            format_bg_changes(&document.song.background_layers[1])
        );
    }
    for tag in &document.song.preserved_tags {
        if is_ssc_cache_tag(&tag.name.to_ascii_uppercase()) {
            continue;
        }
        let _ = writeln!(output, "#{}:{};", tag.name, tag.value);
    }
    if !document.song.comments.is_empty() {
        let _ = writeln!(
            output,
            "#{}:{};",
            crate::comments::TAG,
            crate::comments::encode(&document.song.comments)
        );
    }
    let layer_payload = crate::note_layers::encode(&document.song.charts);
    if !layer_payload.is_empty() {
        let _ = writeln!(
            output,
            "#{}:{};",
            crate::note_layers::TAG,
            layer_payload
        );
    }
    let requantize_payload =
        crate::recolor::encode_requantize(&document.song.charts, &document.song.requantize);
    if !requantize_payload.is_empty() {
        let _ = writeln!(
            output,
            "#{}:{};",
            crate::recolor::TAG,
            requantize_payload
        );
    }
    for chart in charts_for_sm(&document.song.charts) {
        write_ssc_chart(&mut output, chart);
    }
    output
}

fn write_optional_timing(output: &mut String, name: &str, value: &str) {
    if value.is_empty() {
        return;
    }
    let _ = writeln!(output, "#{name}:{value};");
}

fn rows_seconds(segments: &[DelaySegment]) -> Vec<(i64, f64)> {
    segments
        .iter()
        .map(|segment| (segment.row, segment.seconds))
        .collect()
}

fn rows_beats(segments: &[(i64, i64)]) -> Vec<(i64, f64)> {
    segments
        .iter()
        .map(|(row, length)| (*row, *length as f64 / ROWS_PER_BEAT as f64))
        .collect()
}

fn format_beat_seconds(pairs: &[(i64, f64)]) -> String {
    pairs
        .iter()
        .filter(|(_, value)| value.is_finite() && *value != 0.0)
        .map(|(row, value)| {
            format!(
                "{}={}",
                format_float(*row as f64 / ROWS_PER_BEAT as f64),
                format_float(*value)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn format_scrolls(segments: &[ScrollSegment]) -> String {
    segments
        .iter()
        .map(|segment| {
            format!(
                "{}={}",
                format_float(segment.row as f64 / ROWS_PER_BEAT as f64),
                format_float(segment.ratio)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn format_speeds(segments: &[SpeedSegment]) -> String {
    segments
        .iter()
        .map(|segment| {
            let beat = format_float(segment.row as f64 / ROWS_PER_BEAT as f64);
            let ratio = format_float(segment.ratio);
            let ease = format_float(segment.ease);
            let unit = if segment.unit_seconds { "1" } else { "0" };
            format!("{beat}={ratio}={ease}={unit}")
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn format_labels(segments: &[LabelSegment]) -> String {
    segments
        .iter()
        .map(|segment| {
            format!(
                "{}={}",
                format_float(segment.row as f64 / ROWS_PER_BEAT as f64),
                escape_tag(&segment.text)
            )
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn write_ssc_chart(output: &mut String, chart: &Chart) {
    let _ = writeln!(output, "#NOTEDATA:;");
    let _ = writeln!(
        output,
        "#STEPSTYPE:{};",
        canonical_step_type(&chart.step_type)
    );
    let _ = writeln!(output, "#DESCRIPTION:{};", escape_tag(&chart.description));
    let _ = writeln!(output, "#DIFFICULTY:{};", chart.difficulty.as_sm());
    let _ = writeln!(output, "#METER:{};", chart.meter);
    if !chart.radar_values.is_empty() {
        let _ = writeln!(output, "#RADARVALUES:{};", chart.radar_values);
    }
    if let Some(timing) = &chart.split_timing {
        let _ = writeln!(output, "#OFFSET:{};", format_float(timing.offset_seconds));
        let _ = writeln!(output, "#BPMS:{};", format_bpms(&timing.bpms));
        let _ = writeln!(output, "#STOPS:{};", format_stops(&timing.stops));
        write_optional_timing(output, "DELAYS", &format_beat_seconds(&rows_seconds(&timing.delays)));
        write_optional_timing(
            output,
            "WARPS",
            &format_beat_seconds(&rows_beats(
                &timing
                    .warps
                    .iter()
                    .map(|warp| (warp.row, warp.length_rows))
                    .collect::<Vec<_>>(),
            )),
        );
        write_optional_timing(
            output,
            "FAKES",
            &format_beat_seconds(&rows_beats(
                &timing
                    .fakes
                    .iter()
                    .map(|fake| (fake.row, fake.length_rows))
                    .collect::<Vec<_>>(),
            )),
        );
        write_optional_timing(output, "SCROLLS", &format_scrolls(&timing.scrolls));
        write_optional_timing(output, "SPEEDS", &format_speeds(&timing.speeds));
        write_optional_timing(output, "LABELS", &format_labels(&timing.labels));
    }
    for tag in &chart.preserved_tags {
        let _ = writeln!(output, "#{}:{};", tag.name, tag.value);
    }
    let notes = crate::note_layers::export_notes(chart);
    let body = format_measures(chart, &notes);
    let _ = writeln!(output, "#NOTES:\n{body}\n;");
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    const SAMPLE: &str = r#"
#TITLE:Test Song;
#MUSIC:test.ogg;
#OFFSET:-0.125;
#BPMS:0.000=120.000,4.000=150.000;
#UNKNOWN:keep me;
#NOTES:
     dance-single:
     chart author:
     Hard:
     9:
     0,0,0,0,0:
1000
0000
0100
0000
,
0000
00M0
0000
0000
;
"#;

    #[test]
    fn ssc_notedata_is_readable_for_rating() {
        let source = "\
#OFFSET:-0.100;
#BPMS:0.000=140.000;
#STOPS:;
#NOTEDATA:;
#STEPSTYPE:dance-single;
#DIFFICULTY:Challenge;
#METER:11;
#NOTES:
1000
0000
0100
0000
,
0010
0000
0001
0000
;
#NOTEDATA:;
#STEPSTYPE:dance-double;
#DIFFICULTY:Hard;
#METER:8;
#NOTES:
10000000
;
";
        let input = chart_rating_input(source);
        assert!((input.offset_seconds + 0.1).abs() < 1e-6);
        assert_eq!(input.bpms.len(), 1);
        assert_eq!(input.charts.len(), 2);
        assert_eq!(input.charts[0].meter, 11);
        assert_eq!(input.charts[0].step_type, "dance-single");
        assert!(input.charts[0].note_count() >= 2);
        assert_eq!(input.charts[1].meter, 8);
        assert_eq!(input.charts[1].step_type, "dance-double");
    }

    #[test]
    fn parses_song_timing_and_notes() {
        let document = parse(SAMPLE).unwrap();
        assert_eq!(document.song.title, "Test Song");
        assert_eq!(document.song.offset_seconds, -0.125);
        assert_eq!(document.song.bpms[1].row, 192);
        assert_eq!(document.song.charts[0].note_count(), 3);
        assert_eq!(document.song.charts[0].difficulty, Difficulty::Hard);
    }

    #[test]
    fn writing_keeps_notes_moved_off_the_parsed_measure_grid() {
        let mut document = parse(SAMPLE).unwrap();
        let chart = &mut document.song.charts[0];
        assert_eq!(chart.measure_rows[0], 4);
        // Move the 8th at row 96 onto a 12th row the 4-line grid cannot hold,
        // and drop a 16th into the second measure.
        let moved = chart.notes.remove(&96).unwrap();
        chart.notes.insert(80, moved);
        chart.notes.insert(
            192 + 12,
            [
                NoteKind::Empty,
                NoteKind::Empty,
                NoteKind::Tap,
                NoteKind::Empty,
            ]
            .map(|kind| Note { kind, player: 0 })
            .to_vec(),
        );
        crate::note_layers::sync_active_layer_from_chart_notes(chart);
        let reparsed = parse(&write(&document)).expect("round-trip moved notes");
        let chart = &reparsed.song.charts[0];
        assert_eq!(chart.notes[&80][1].kind, NoteKind::Tap);
        assert_eq!(chart.notes[&204][2].kind, NoteKind::Tap);
        assert_eq!(chart.notes[&240][2].kind, NoteKind::Mine);
        assert_eq!(chart.note_count(), 4);
        assert_eq!(chart.measure_rows, vec![12, 16]);
    }

    #[test]
    fn save_keeps_notes_wider_than_the_first_row() {
        let mut document = parse(SAMPLE).unwrap();
        let chart = &mut document.song.charts[0];
        let mut wide = vec![Note::default(); 6];
        wide[5] = Note {
            kind: NoteKind::Mine,
            player: 0,
        };
        chart.notes.insert(48, wide);
        crate::note_layers::sync_active_layer_from_chart_notes(chart);
        let reparsed = parse(&write(&document)).expect("round-trip wide row");
        assert_eq!(
            reparsed.song.charts[0].notes[&48][5].kind,
            NoteKind::Mine
        );
    }

    #[test]
    fn kb7_single_round_trip_preserves_seven_columns() {
        let source = r#"
#TITLE:KB7 Test;
#BPMS:0=120;
#NOTES:
     kb7-single:
     :
     Hard:
     8:
     :
1000000
0001000
0000001
0000000
;
"#;
        let document = parse(source).expect("parse kb7 chart");
        let chart = &document.song.charts[0];
        assert_eq!(chart.step_type, "kb7-single");
        assert_eq!(chart.lane_count(), 7);
        let reparsed = parse(&write(&document)).expect("round-trip kb7 chart");
        assert_eq!(reparsed.song.charts[0].lane_count(), 7);
        assert_eq!(reparsed.song.charts[0].notes, chart.notes);
    }

    #[test]
    fn popn_nine_round_trip_preserves_nine_columns() {
        let source = r#"
#TITLE:Popn Test;
#BPMS:0=120;
#NOTES:
     pnm-nine:
     :
     Hard:
     8:
     :
100000000
000010000
000000001
000000000
;
"#;
        let document = parse(source).expect("parse popn chart");
        let chart = &document.song.charts[0];
        assert_eq!(chart.step_type, "pnm-nine");
        assert_eq!(chart.lane_count(), 9);
        let written = write(&document);
        assert!(written.contains("pnm-nine"));
        let reparsed = parse(&written).expect("round-trip popn chart");
        assert_eq!(reparsed.song.charts[0].step_type, "pnm-nine");
        assert_eq!(reparsed.song.charts[0].lane_count(), 9);
        assert_eq!(reparsed.song.charts[0].notes, chart.notes);

        let aliased = parse(&source.replace("pnm-nine", "popn-nine")).expect("parse popn-nine alias");
        assert_eq!(aliased.song.charts[0].step_type, "pnm-nine");
        assert_eq!(aliased.song.charts[0].lane_count(), 9);
        assert!(write(&aliased).contains("pnm-nine"));

        let ssc = r#"
#VERSION:0.83;
#TITLE:Popn SSC;
#BPMS:0=120;
#NOTEDATA:;
#STEPSTYPE:popn-nine;
#DIFFICULTY:Hard;
#METER:8;
#NOTES:
100000000
000010000
000000001
000000000
;
"#;
        let ssc_document = parse(ssc).expect("parse popn-nine ssc alias");
        assert_eq!(ssc_document.song.charts[0].step_type, "pnm-nine");
        assert_eq!(ssc_document.song.charts[0].lane_count(), 9);
        let ssc_written = write_simfile(&ssc_document, true).text;
        assert!(ssc_written.contains("#STEPSTYPE:pnm-nine;"));
    }

    #[test]
    fn empty_popn_five_chart_keeps_five_columns() {
        let source = r#"
#TITLE:Popn Five;
#BPMS:0=120;
#NOTES:
     pnm-five:
     :
     Easy:
     3:
     :
00000
00000
00000
00000
;
"#;
        let document = parse(source).expect("parse pnm-five chart");
        assert_eq!(document.song.charts[0].step_type, "pnm-five");
        assert_eq!(document.song.charts[0].lane_count(), 5);
        let written = write(&document);
        assert!(written.contains("pnm-five"));
        assert!(written.contains("00000"));

        let aliased = parse(&source.replace("pnm-five", "popn-five")).expect("parse popn-five alias");
        assert_eq!(aliased.song.charts[0].step_type, "pnm-five");
        assert!(write(&aliased).contains("pnm-five"));
    }

    #[test]
    fn writes_current_values_and_preserves_unknown_tags() {
        let mut document = parse(SAMPLE).unwrap();
        document.song.title = "Changed".to_owned();
        let output = write(&document);
        assert!(output.contains("#TITLE:Changed;"));
        assert!(output.contains("#UNKNOWN:keep me;"));
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.charts, document.song.charts);
        assert_eq!(reparsed.song.bpms, document.song.bpms);
    }

    #[test]
    fn parse_bgchanges_tags_into_layers() {
        let source = r#"
#TITLE:Test;
#BGCHANGES:0=early.png=1=0,8.000=late.png=1=0=0=0=StretchNoLoop=;
#BGCHANGES2:4.000=layer2.png=1=0;
#ANIMATIONS:16.000=legacy.avi=1=0;
"#;
        let document = parse(source).unwrap();
        assert_eq!(document.song.background_layers[0].len(), 3);
        assert_eq!(document.song.background_layers[1].len(), 1);
        assert!(
            document
                .song
                .background_layers[0]
                .iter()
                .any(|change| (change.start_beat - 8.0).abs() < 1e-6 && change.effect == "StretchNoLoop")
        );
    }

    #[test]
    fn write_strips_dwi_chart_and_timing_tags() {
        let source = r#"
#TITLE:Ageha;
#ARTIST:Ryu*;
#MUSIC:Ageha.mp3;
#OFFSET:-0.109;
#BPMS:0.000=180.000;
#STOPS:36.000=0.667;
#FILE:Ageha.mp3;
#BPM:180.000;
#GAP:1442;
#FREEZE:128.000=667.000;
#CHANGEBPM:128.000=90.000;
#SINGLE:MANIAC:11:
B272B34A
(B040800006824000)
B!B0000000
B0000000;
#BGCHANGES:;
#NOTES:
     dance-single:
     :
     Hard:
     11:
     0,0,0,0,0:
1000
0000
0000
0000
;
"#;
        let document = parse(source).unwrap();
        let output = write(&document);
        for tag in [
            "#FILE:",
            "#BPM:",
            "#GAP:",
            "#FREEZE:",
            "#CHANGEBPM:",
            "#SINGLE:",
            "#DOUBLE:",
            "#COUPLE:",
            "#SOLO:",
        ] {
            assert!(!output.contains(tag), "{tag} remained in:\n{output}");
        }
        assert!(!output.contains("(B040800006824000)"));
        assert!(!output.contains('!'));
        assert!(output.contains("#MUSIC:Ageha.mp3;"));
        assert!(output.contains("#OFFSET:-0.109"));
        assert!(output.contains("#BPMS:"));
        assert!(output.contains("180"));
        assert!(output.contains("#STOPS:"));
        assert!(output.contains("0.667"));
        assert!(output.contains("#BGCHANGES:;"));
        assert!(output.contains("#NOTES:"));
        assert!(output.contains("dance-single"));
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.title, "Ageha");
        assert_eq!(reparsed.song.music, "Ageha.mp3");
        assert!((reparsed.song.offset_seconds + 0.109).abs() < 1e-6);
        assert_eq!(reparsed.song.bpms.len(), 1);
        assert_eq!(reparsed.song.stops.len(), 1);
        assert_eq!(reparsed.song.charts.len(), 1);
        assert_eq!(reparsed.song.charts[0].note_count(), 1);
        assert!(reparsed
            .tags
            .iter()
            .all(|tag| !is_dwi_only_tag(&tag.name.to_ascii_uppercase())));
    }

    #[test]
    fn writes_required_metadata_for_new_audio_projects() {
        let mut document = SmDocument::default();
        document.song.title = "Fresh Song".to_owned();
        document.song.music = "fresh.ogg".to_owned();
        document.song.charts.push(Chart {
            step_type: "dance-single".to_owned(),
            difficulty: Difficulty::Beginner,
            meter: 1,
            measure_rows: vec![4],
            ..Default::default()
        });
        let output = write(&document);
        assert!(output.contains("#TITLE:Fresh Song;"));
        assert!(output.contains("#MUSIC:fresh.ogg;"));
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.title, "Fresh Song");
        assert_eq!(reparsed.song.music, "fresh.ogg");
        assert_eq!(reparsed.song.charts.len(), 1);
    }

    #[test]
    fn write_skips_empty_ephemeral_charts() {
        let mut document = SmDocument::default();
        document.song.title = "Fresh Song".to_owned();
        document.song.charts.push(Chart {
            step_type: "dance-single".to_owned(),
            difficulty: Difficulty::Beginner,
            meter: 1,
            measure_rows: vec![4],
            ephemeral: true,
            ..Default::default()
        });
        document.song.charts.push(Chart {
            step_type: "dance-single".to_owned(),
            difficulty: Difficulty::Easy,
            meter: 3,
            measure_rows: vec![4],
            ephemeral: true,
            notes: BTreeMap::from([(
                0,
                vec![Note {
                    kind: NoteKind::Tap,
                    player: 0,
                }],
            )]),
            ..Default::default()
        });
        let output = write(&document);
        assert!(!output.contains("Beginner"));
        assert!(output.contains("Easy"));
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.charts.len(), 1);
        assert_eq!(reparsed.song.charts[0].difficulty, Difficulty::Easy);
        assert_eq!(reparsed.song.charts[0].note_count(), 1);
    }

    #[test]
    fn write_skips_unlaunched_charts() {
        let mut document = SmDocument::default();
        document.song.charts.push(Chart {
            step_type: "dance-single".to_owned(),
            difficulty: Difficulty::Medium,
            meter: 5,
            notes: BTreeMap::from([(
                0,
                vec![Note {
                    kind: NoteKind::Tap,
                    player: 0,
                }],
            )]),
            unlaunched: true,
            split_timing: None,
            preserved_tags: Vec::new(),
            ..Default::default()
        });
        document.song.charts.push(Chart {
            step_type: "dance-single".to_owned(),
            difficulty: Difficulty::Hard,
            meter: 8,
            notes: BTreeMap::from([(
                0,
                vec![Note {
                    kind: NoteKind::Tap,
                    player: 0,
                }],
            )]),
            ..Default::default()
        });
        let output = write(&document);
        assert!(!output.contains("Medium"));
        assert!(output.contains("Hard"));
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.charts.len(), 1);
        assert_eq!(reparsed.song.charts[0].difficulty, Difficulty::Hard);
    }

    fn chart_with_tap(step_type: &str, difficulty: Difficulty, meter: u16) -> Chart {
        Chart {
            step_type: step_type.to_owned(),
            difficulty,
            meter,
            measure_rows: vec![4],
            notes: BTreeMap::from([(
                0,
                vec![Note {
                    kind: NoteKind::Tap,
                    player: 0,
                }],
            )]),
            ..Default::default()
        }
    }

    #[test]
    fn write_keeps_one_chart_per_step_type_and_difficulty() {
        let mut document = SmDocument::default();
        document.song.title = "Ageha".to_owned();
        document
            .song
            .charts
            .push(chart_with_tap("dance-single", Difficulty::Beginner, 1));
        document
            .song
            .charts
            .push(chart_with_tap("Dance-Single", Difficulty::Beginner, 9));
        document
            .song
            .charts
            .push(chart_with_tap("dance-single", Difficulty::Easy, 3));
        document
            .song
            .charts
            .push(chart_with_tap("dance-double", Difficulty::Beginner, 2));
        document
            .song
            .charts
            .push(chart_with_tap("dance-single", Difficulty::Edit, 5));
        document
            .song
            .charts
            .push(chart_with_tap("dance-single", Difficulty::Edit, 7));
        let hidden = chart_with_tap("dance-single", Difficulty::Hard, 11);
        document.song.charts.push(Chart {
            unlaunched: true,
            split_timing: None,
            preserved_tags: Vec::new(),
            ..hidden
        });

        let reparsed = parse(&write(&document)).unwrap();
        let saved: Vec<_> = reparsed
            .song
            .charts
            .iter()
            .map(|chart| {
                (
                    chart.step_type.to_ascii_lowercase(),
                    chart.difficulty,
                    chart.meter,
                )
            })
            .collect();
        assert_eq!(
            saved,
            vec![
                ("dance-single".to_owned(), Difficulty::Beginner, 1),
                ("dance-single".to_owned(), Difficulty::Easy, 3),
                ("dance-double".to_owned(), Difficulty::Beginner, 2),
                ("dance-single".to_owned(), Difficulty::Edit, 5),
                ("dance-single".to_owned(), Difficulty::Edit, 7),
            ]
        );
    }

    #[test]
    fn write_does_not_copy_a_chart_into_a_removed_notes_slot() {
        let source = "\
#TITLE:Ageha;
#OFFSET:-0.109;
#BPMS:0.000=180.000;
#NOTES:
     dance-single:
     :
     Hard:
     11:
     0,0,0,0,0:
1000
0000
0000
0000
;
#NOTES:
     dance-solo:
     :
     Beginner:
     1:
     0,0,0,0,0:
000101
;
";
        let mut document = parse(source).unwrap();
        document.song.charts[0].mark_unlaunched();
        let output = write(&document);
        assert_eq!(output.matches("#NOTES:").count(), 1);
        assert!(output.contains("dance-solo"));
        assert!(!output.contains("dance-single"));
        assert!(!output.contains("1000"));
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.charts.len(), 1);
        assert_eq!(reparsed.song.charts[0].step_type, "dance-solo");
        assert_eq!(reparsed.song.charts[0].difficulty, Difficulty::Beginner);
        assert_eq!(reparsed.song.charts[0].note_count(), 2);
    }

    #[test]
    fn round_trips_song_properties() {
        let mut document = SmDocument::default();
        document.song.selectable = false;
        document.song.display_bpm = DisplayBpm::Custom {
            minimum: 100.0,
            maximum: 180.0,
        };
        document.song.sample_start_seconds = 12.5;
        document.song.sample_length_seconds = 8.25;
        document.song.background = "song-bg.png".to_owned();
        document.song.banner = "song-bn.png".to_owned();
        document.song.cd_title = "label.png".to_owned();
        document.song.title_translit = "Romaji Title".to_owned();
        document.song.subtitle_translit = "Romaji Sub".to_owned();
        document.song.artist_translit = "Romaji Artist".to_owned();

        let reparsed = parse(&write(&document)).unwrap();
        assert!(!reparsed.song.selectable);
        assert_eq!(reparsed.song.display_bpm, document.song.display_bpm);
        assert_eq!(reparsed.song.sample_start_seconds, 12.5);
        assert_eq!(reparsed.song.sample_length_seconds, 8.25);
        assert_eq!(reparsed.song.cd_title, "label.png");
        assert_eq!(reparsed.song.title_translit, "Romaji Title");
        assert_eq!(reparsed.song.subtitle_translit, "Romaji Sub");
        assert_eq!(reparsed.song.artist_translit, "Romaji Artist");
    }

    #[test]
    fn parses_transliteration_tags() {
        let source = "#TITLE:本題;\n#TITLETRANSLIT:Hon Dai;\n#SUBTITLETRANSLIT:Hon Sub;\n#ARTISTTRANSLIT:Hon Artist;\n#NOTES:\n     dance-single:\n     :\n     Beginner:\n     1:\n     0,0,0,0,0:\n0000\n;\n";
        let document = parse(source).unwrap();
        assert_eq!(document.song.title, "本題");
        assert_eq!(document.song.title_translit, "Hon Dai");
        assert_eq!(document.song.subtitle_translit, "Hon Sub");
        assert_eq!(document.song.artist_translit, "Hon Artist");
    }

    #[test]
    fn writes_custom_and_random_display_bpm_into_sm() {
        let mut document = parse(SAMPLE).unwrap();
        document.song.display_bpm = DisplayBpm::Custom {
            minimum: 100.0,
            maximum: 180.0,
        };
        let output = write(&document);
        assert!(
            output.contains("#DISPLAYBPM:100.0:180.0;"),
            "custom display BPM missing: {output}"
        );
        let notes_at = output.find("#NOTES:").unwrap();
        let display_at = output.find("#DISPLAYBPM:").unwrap();
        assert!(
            display_at < notes_at,
            "DISPLAYBPM should be written before NOTES"
        );
        assert_eq!(
            parse(&output).unwrap().song.display_bpm,
            document.song.display_bpm
        );

        document.song.display_bpm = DisplayBpm::Random;
        let output = write(&document);
        assert!(output.contains("#DISPLAYBPM:*;"));
        assert_eq!(parse(&output).unwrap().song.display_bpm, DisplayBpm::Random);

        document.song.display_bpm = DisplayBpm::Actual;
        let output = write(&document);
        assert!(
            !output.to_ascii_uppercase().contains("#DISPLAYBPM"),
            "default display should omit DISPLAYBPM: {output}"
        );
    }

    #[test]
    fn replacing_existing_display_bpm_updates_or_removes_the_tag() {
        let source = "#TITLE:Song;\n#DISPLAYBPM:140;\n#NOTES:\n     dance-single:\n     :\n     Beginner:\n     1:\n     0,0,0,0,0:\n0000\n;\n";
        let mut document = parse(source).unwrap();
        assert_eq!(
            document.song.display_bpm,
            DisplayBpm::Custom {
                minimum: 140.0,
                maximum: 140.0
            }
        );
        document.song.display_bpm = DisplayBpm::Random;
        let output = write(&document);
        assert_eq!(output.matches("#DISPLAYBPM:*;").count(), 1);
        document.song.display_bpm = DisplayBpm::Actual;
        let output = write(&document);
        assert!(!output.to_ascii_uppercase().contains("#DISPLAYBPM"));
    }

    #[test]
    fn decode_bytes_reads_utf8_and_shift_jis_japanese() {
        assert_eq!(decode_bytes("やっす～".as_bytes()), "やっす～");
        let shift_jis = [0x82, 0xE2, 0x82, 0xC1, 0x82, 0xB7, 0x81, 0x60];
        assert_eq!(decode_bytes(&shift_jis), "やっす～");
    }

    #[test]
    fn decode_bytes_reads_windows_1252_ellipsis_in_tags() {
        let bytes = b"#MUSIC:You are\x85.ogg;\r\n";
        assert_eq!(decode_bytes(bytes), "#MUSIC:You are\u{2026}.ogg;\r\n");
    }

    #[test]
    fn parses_simfile_with_cp1252_music_tag() {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/you_are_cp1252.sm");
        let bytes = std::fs::read(&path).expect("fixture sm");
        let source = decode_bytes(&bytes);
        let document = parse(&source).expect("parse cp1252 simfile");
        assert_eq!(document.song.music, "You are\u{2026}.ogg");
        assert!(!document.song.charts.is_empty());
        assert_eq!(document.song.charts[0].step_type, "dance-solo");
    }

    #[test]
    fn dynamic_bpm_sm_round_trip_keeps_tempo_change_row() {
        let source = r#"
#TITLE:Tempo;
#OFFSET:0.000;
#BPMS:0.000=120.000,
2.000=180.000;
#NOTES:
     dance-single:
     :
     Beginner:
     1:
     0,0,0,0,0:
0000
;
"#;
        let document = parse(source).unwrap();
        assert_eq!(document.song.bpms[0].row, 0);
        assert_eq!(document.song.bpms[1].row, ROWS_PER_BEAT * 2);
        let reparsed = parse(&write(&document)).unwrap();
        assert_eq!(reparsed.song.bpms, document.song.bpms);
    }

    #[test]
    fn comments_round_trip_without_breaking_the_following_tags() {
        use crate::comments::{ChartComment, CommentPlace};
        let comment = ChartComment {
            id: 7,
            author: "レナ".to_owned(),
            contents: "ジャケつよい 🎉; #TITLE:nope //keep".to_owned(),
            created_at: "2026-10-22T13:23:00.000Z".to_owned(),
            edited_at: "2026-10-22T13:40:00.000Z".to_owned(),
            step_type: "dance-single".to_owned(),
            difficulty: "Hard".to_owned(),
            rating: Some(3.5),
            place: CommentPlace::time(12.3456),
        };
        let mut document = parse(SAMPLE).unwrap();
        document.song.comments.push(comment.clone());
        let output = write(&document);
        assert!(output.contains("#DDREAMCOMMENTS:"));
        assert!(!output.contains("ジャケ"));
        let reparsed = parse(&output).unwrap();
        assert_eq!(reparsed.song.title, "Test Song");
        assert_eq!(reparsed.song.comments, vec![comment]);
        assert!(reparsed
            .tags
            .iter()
            .all(|tag| !tag.name.eq_ignore_ascii_case("DDREAMCOMMENTS")));
        assert_eq!(reparsed.song.charts[0].note_count(), 3);
    }

    #[test]
    fn note_layers_round_trip_without_breaking_the_following_tags() {
        use crate::note_layers::ChartLayerStack;
        let mut document = parse(SAMPLE).unwrap();
        {
            let chart = &mut document.song.charts[0];
            chart.layer_stack = ChartLayerStack::bootstrap_from_notes(chart.notes.clone());
            chart.layer_stack.create_layer();
            chart.layer_stack.layers[1].notes = chart.notes.clone();
            crate::note_layers::sync_active_layer_from_chart_notes(chart);
        }
        let export_len = document.song.charts[0].notes.len().max(1);
        let output = write(&document);
        assert!(output.contains("#DDREAMNOTELAYERS:"));
        let reparsed = parse(&output).unwrap();
        assert!(reparsed.tags.iter().all(|tag| {
            !tag.name.eq_ignore_ascii_case(crate::note_layers::TAG)
        }));
        assert_eq!(reparsed.song.charts[0].layer_stack.layers.len(), 2);
        assert_eq!(
            crate::note_layers::export_notes(&reparsed.song.charts[0]).len(),
            export_len
        );
    }

    #[test]
    fn ssc_round_trip_keeps_chart_timing_and_song_delay() {
        let source = r#"
#VERSION:0.83;
#TITLE:Delay Song;
#MUSIC:song.ogg;
#OFFSET:0.1;
#BPMS:0.000=120.000;
#STOPS:;
#DELAYS:4.000=0.5;
#LABELS:1.000=Hit;
#NOTEDATA:;
#STEPSTYPE:dance-single;
#DESCRIPTION:Author;
#DIFFICULTY:Hard;
#METER:8;
#CREDIT:chart credit;
#OFFSET:0.2;
#BPMS:0.000=140.000;
#NOTES:
0000
0000
0000
0000
,
1000
0000
0000
0000
;
"#;
        let document = parse(source).unwrap();
        assert!(document.song.opened_as_ssc);
        assert!((document.song.delays[0].seconds - 0.5).abs() < 1e-6);
        assert_eq!(document.song.labels[0].text, "Hit");
        assert_eq!(document.song.charts.len(), 1);
        let chart = &document.song.charts[0];
        assert_eq!(chart.meter, 8);
        assert!(chart.split_timing.is_some());
        assert!((chart.split_timing.as_ref().unwrap().offset_seconds - 0.2).abs() < 1e-3);
        assert_eq!(chart.preserved_tags[0].name.to_ascii_uppercase(), "CREDIT");
        let written = write_simfile(&document, true).text;
        let notes_body = &written[written.find("#NOTES:").unwrap()..];
        assert!(!notes_body.contains("dance-single:"), "{notes_body}");
        let again = parse(&written).unwrap();
        assert_eq!(again.song.delays.len(), 1);
        assert!(again.song.charts[0].split_timing.is_some());
        assert_eq!(again.song.charts[0].lane_count(), 4);
        assert_eq!(again.song.charts[0].notes, document.song.charts[0].notes);
        let twice = parse(&write_simfile(&again, true).text).unwrap();
        assert_eq!(twice.song.charts[0].notes, document.song.charts[0].notes);

        let stray_header = written.replacen(
            "#NOTES:\n",
            "#NOTES:\n     dance-single:\n     Author:\n     Hard:\n     8:\n     0,0,0,0,0:\n",
            1,
        );
        let repaired = parse(&stray_header).unwrap();
        assert_eq!(repaired.song.charts[0].lane_count(), 4);
        assert_eq!(repaired.song.charts[0].notes, document.song.charts[0].notes);
        let sm = write_simfile(&document, false);
        assert!(sm.omitted.iter().any(|name| *name == "delays"));
        assert!(sm.omitted.iter().any(|name| *name == "labels"));
        assert!(!sm.text.contains("#DELAYS"));
    }
}
