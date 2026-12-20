// SPDX-License-Identifier: GPL-3.0-or-later

use chrono::{DateTime, Local, SecondsFormat, Utc};
use serde::{Deserialize, Serialize};

/// `.sm` tag that holds every chart comment. Etterna ignores tags it does not know.
pub const TAG: &str = "DDREAMCOMMENTS";

/// Where a comment sits in the song. Times are seconds, rounded to milliseconds.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CommentPlace {
    Region { region_start: f64, region_end: f64 },
    Time { time: f64 },
}

impl CommentPlace {
    pub fn time(seconds: f64) -> Self {
        Self::Time {
            time: round_millis(seconds),
        }
    }

    pub fn region(start: f64, end: f64) -> Self {
        let start = round_millis(start);
        let end = round_millis(end);
        if end < start {
            Self::Region {
                region_start: end,
                region_end: start,
            }
        } else {
            Self::Region {
                region_start: start,
                region_end: end,
            }
        }
    }

    /// A finished region wins over the cursor. A cursor-only selection stays a time point.
    pub fn for_new_comment(cursor_seconds: f64, region: Option<(f64, f64)>) -> Self {
        match region {
            Some((start, end)) if (end - start).abs() > f64::EPSILON => Self::region(start, end),
            _ => Self::time(cursor_seconds),
        }
    }

    pub fn anchor_seconds(&self) -> f64 {
        match self {
            Self::Time { time } => *time,
            Self::Region { region_start, .. } => *region_start,
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Time { time } => format!("{} s", format_seconds(*time)),
            Self::Region {
                region_start,
                region_end,
            } => format!(
                "{} s – {} s",
                format_seconds(*region_start),
                format_seconds(*region_end)
            ),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ChartComment {
    pub id: u64,
    pub author: String,
    pub contents: String,
    pub created_at: String,
    pub edited_at: String,
    pub step_type: String,
    pub difficulty: String,
    /// Optional 0–5 score in 0.5 steps. Omitted from JSON when unset.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rating: Option<f32>,
    #[serde(flatten)]
    pub place: CommentPlace,
}

impl ChartComment {
    pub fn matches_chart(&self, step_type: &str, difficulty: &str) -> bool {
        crate::model::canonical_step_type(&self.step_type)
            .eq_ignore_ascii_case(&crate::model::canonical_step_type(step_type))
            && self.difficulty.eq_ignore_ascii_case(difficulty)
    }
}

pub const MAX_COMMENT_RATING: f32 = 5.0;

/// Snap to the nearest half-star in `0.0..=5.0`. Values outside that range become `None`.
pub fn normalize_rating(value: Option<f32>) -> Option<f32> {
    let value = value?;
    if !value.is_finite() {
        return None;
    }
    let steps = (value * 2.0).round() as i32;
    if !(0..=10).contains(&steps) {
        return None;
    }
    let rating = steps as f32 * 0.5;
    Some(rating)
}

/// How much of star `index` (0-based) should draw filled: `0.0`, `0.5`, or `1.0`.
pub fn star_fill_amount(rating: Option<f32>, index: usize) -> f32 {
    let Some(rating) = normalize_rating(rating) else {
        return 0.0;
    };
    let star = index as f32 + 1.0;
    if rating >= star - f32::EPSILON {
        1.0
    } else if rating >= star - 0.5 - f32::EPSILON {
        0.5
    } else {
        0.0
    }
}

/// Clicking the same half-step again clears an optional rating.
pub fn toggle_rating_click(current: Option<f32>, clicked: f32) -> Option<f32> {
    let clicked = normalize_rating(Some(clicked))?;
    if current.is_some_and(|value| (value - clicked).abs() < f32::EPSILON) {
        None
    } else {
        Some(clicked)
    }
}

pub fn rating_from_picker_position(relative_x: f32, width: f32) -> Option<f32> {
    if width <= f32::EPSILON || !relative_x.is_finite() {
        return None;
    }
    let step = ((relative_x / width) * 10.0).round().clamp(0.0, 10.0) as i32;
    Some(step as f32 * 0.5)
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct CommentFile {
    comments: Vec<ChartComment>,
}

pub fn round_millis(seconds: f64) -> f64 {
    if !seconds.is_finite() {
        return 0.0;
    }
    (seconds * 1000.0).round() / 1000.0
}

pub fn format_seconds(seconds: f64) -> String {
    format!("{:.3}", round_millis(seconds))
}

pub fn now_timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

/// Header clock, in local time: `10:23 PM Today`.
pub fn format_created_label(rfc3339: &str) -> String {
    let Ok(parsed) = DateTime::parse_from_rfc3339(rfc3339) else {
        return rfc3339.to_owned();
    };
    let local = parsed.with_timezone(&Local);
    let now = Local::now();
    let hour = local.format("%I").to_string();
    let hour = hour.trim_start_matches('0');
    let hour = if hour.is_empty() { "0" } else { hour };
    let rest = local.format(":%M %p").to_string();
    let day = if local.date_naive() == now.date_naive() {
        "Today".to_owned()
    } else {
        local.format("%b %d").to_string()
    };
    format!("{hour}{rest} {day}")
}

pub fn next_id(comments: &[ChartComment]) -> u64 {
    comments
        .iter()
        .map(|comment| comment.id)
        .max()
        .unwrap_or(0)
        .saturating_add(1)
}

pub fn author_initial(author: &str) -> char {
    author
        .trim()
        .chars()
        .find(|character| !character.is_whitespace())
        .unwrap_or('?')
}

/// Badge color for an author. The same name always maps to the same color, and
/// the color stays readable under both white and black initials.
pub fn author_color(author: &str) -> [u8; 3] {
    let hue = (author_hash(author) % 360) as f32;
    let mut low = 0.0_f32;
    let mut high = 1.0_f32;
    let mut color = hsl_to_rgb(hue, AUTHOR_COLOR_SATURATION, 0.4);
    for _ in 0..24 {
        let mid = (low + high) * 0.5;
        color = hsl_to_rgb(hue, AUTHOR_COLOR_SATURATION, mid);
        let luminance = relative_luminance(color);
        if (luminance - AUTHOR_COLOR_LUMINANCE).abs() < 0.002 {
            break;
        }
        if luminance < AUTHOR_COLOR_LUMINANCE {
            low = mid;
        } else {
            high = mid;
        }
    }
    color
}

const AUTHOR_COLOR_SATURATION: f32 = 0.72;
/// Mid gray is the only range that contrasts with both white and black.
const AUTHOR_COLOR_LUMINANCE: f32 = 0.179;

fn author_hash(author: &str) -> u32 {
    let mut hash = 2166136261_u32;
    for byte in author.trim().to_lowercase().bytes() {
        hash ^= u32::from(byte);
        hash = hash.wrapping_mul(16777619);
    }
    hash
}

fn hsl_to_rgb(hue: f32, saturation: f32, lightness: f32) -> [u8; 3] {
    let hue = hue.rem_euclid(360.0);
    let chroma = (1.0 - (2.0 * lightness - 1.0).abs()) * saturation;
    let section = hue / 60.0;
    let x = chroma * (1.0 - (section.rem_euclid(2.0) - 1.0).abs());
    let (red, green, blue) = match section as i32 {
        0 => (chroma, x, 0.0),
        1 => (x, chroma, 0.0),
        2 => (0.0, chroma, x),
        3 => (0.0, x, chroma),
        4 => (x, 0.0, chroma),
        _ => (chroma, 0.0, x),
    };
    let match_light = lightness - chroma / 2.0;
    let channel = |value: f32| ((value + match_light).clamp(0.0, 1.0) * 255.0).round() as u8;
    [channel(red), channel(green), channel(blue)]
}

fn relative_luminance(color: [u8; 3]) -> f32 {
    let channel = |value: u8| {
        let value = f32::from(value) / 255.0;
        if value <= 0.04045 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * channel(color[0]) + 0.7152 * channel(color[1]) + 0.0722 * channel(color[2])
}

fn contrast_ratio(color: [u8; 3], background: f32) -> f32 {
    let luminance = relative_luminance(color);
    let (lighter, darker) = if luminance > background {
        (luminance, background)
    } else {
        (background, luminance)
    };
    (lighter + 0.05) / (darker + 0.05)
}

/// Base64url (no padding) of compact UTF-8 JSON. The result has no `;`, `:`, `#`, `/`, or `\`.
pub fn encode(comments: &[ChartComment]) -> String {
    let payload = CommentFile {
        comments: comments.to_vec(),
    };
    let json = serde_json::to_vec(&payload).unwrap_or_else(|_| b"{\"comments\":[]}".to_vec());
    base64url_encode(&json)
}

/// `None` when the payload is not valid Base64url JSON from this editor.
pub fn decode(payload: &str) -> Option<Vec<ChartComment>> {
    let bytes = base64url_decode(payload.trim())?;
    let file: CommentFile = serde_json::from_slice(&bytes).ok()?;
    Some(file.comments)
}

pub fn required_text(value: &str) -> Option<&str> {
    let trimmed = value.trim();
    (!trimmed.is_empty()).then_some(trimmed)
}

fn base64url_encode(data: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";
    let mut output = String::new();
    let mut index = 0;
    while index + 3 <= data.len() {
        let chunk = u32::from(data[index]) << 16
            | u32::from(data[index + 1]) << 8
            | u32::from(data[index + 2]);
        output.push(ALPHABET[((chunk >> 18) & 0x3F) as usize] as char);
        output.push(ALPHABET[((chunk >> 12) & 0x3F) as usize] as char);
        output.push(ALPHABET[((chunk >> 6) & 0x3F) as usize] as char);
        output.push(ALPHABET[(chunk & 0x3F) as usize] as char);
        index += 3;
    }
    let rest = data.len() - index;
    if rest == 1 {
        let chunk = u32::from(data[index]) << 16;
        output.push(ALPHABET[((chunk >> 18) & 0x3F) as usize] as char);
        output.push(ALPHABET[((chunk >> 12) & 0x3F) as usize] as char);
    } else if rest == 2 {
        let chunk = u32::from(data[index]) << 16 | u32::from(data[index + 1]) << 8;
        output.push(ALPHABET[((chunk >> 18) & 0x3F) as usize] as char);
        output.push(ALPHABET[((chunk >> 12) & 0x3F) as usize] as char);
        output.push(ALPHABET[((chunk >> 6) & 0x3F) as usize] as char);
    }
    output
}

fn base64url_decode(text: &str) -> Option<Vec<u8>> {
    fn value(byte: u8) -> Option<u8> {
        match byte {
            b'A'..=b'Z' => Some(byte - b'A'),
            b'a'..=b'z' => Some(byte - b'a' + 26),
            b'0'..=b'9' => Some(byte - b'0' + 52),
            b'-' => Some(62),
            b'_' => Some(63),
            _ => None,
        }
    }
    let bytes = text.as_bytes();
    if bytes.is_empty() {
        return Some(Vec::new());
    }
    if bytes.len() % 4 == 1 {
        return None;
    }
    let mut output = Vec::with_capacity(bytes.len() / 4 * 3);
    let mut index = 0;
    while index + 4 <= bytes.len() {
        let a = value(bytes[index])?;
        let b = value(bytes[index + 1])?;
        let c = value(bytes[index + 2])?;
        let d = value(bytes[index + 3])?;
        let chunk =
            (u32::from(a) << 18) | (u32::from(b) << 12) | (u32::from(c) << 6) | u32::from(d);
        output.push((chunk >> 16) as u8);
        output.push((chunk >> 8) as u8);
        output.push(chunk as u8);
        index += 4;
    }
    let rest = bytes.len() - index;
    if rest == 2 {
        let a = value(bytes[index])?;
        let b = value(bytes[index + 1])?;
        let chunk = (u32::from(a) << 18) | (u32::from(b) << 12);
        output.push((chunk >> 16) as u8);
    } else if rest == 3 {
        let a = value(bytes[index])?;
        let b = value(bytes[index + 1])?;
        let c = value(bytes[index + 2])?;
        let chunk = (u32::from(a) << 18) | (u32::from(b) << 12) | (u32::from(c) << 6);
        output.push((chunk >> 16) as u8);
        output.push((chunk >> 8) as u8);
    }
    Some(output)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> ChartComment {
        ChartComment {
            id: 1,
            author: "レナ".to_owned(),
            contents: "ジャケつよい 🎉; #keep //this".to_owned(),
            created_at: "2026-10-22T13:23:00.000Z".to_owned(),
            edited_at: "2026-10-22T13:23:00.000Z".to_owned(),
            step_type: "dance-single".to_owned(),
            difficulty: "Hard".to_owned(),
            rating: None,
            place: CommentPlace::region(1.2, 3.4567),
        }
    }

    #[test]
    fn encoded_payload_round_trips_unicode_and_avoids_simfile_delimiters() {
        let comments = vec![sample()];
        let encoded = encode(&comments);
        assert!(!encoded.contains([';', ':', '#', '/', '\\']));
        assert!(encoded.is_ascii());
        let decoded = decode(&encoded).expect("payload");
        assert_eq!(decoded, comments);
        assert_eq!(decoded[0].place.anchor_seconds(), 1.2);
    }

    #[test]
    fn region_is_used_only_when_it_has_a_span() {
        let point = CommentPlace::for_new_comment(4.25, None);
        assert_eq!(point, CommentPlace::time(4.25));
        let same = CommentPlace::for_new_comment(4.25, Some((8.0, 8.0)));
        assert_eq!(same, CommentPlace::time(4.25));
        let region = CommentPlace::for_new_comment(4.25, Some((9.0, 2.5)));
        assert_eq!(region, CommentPlace::region(2.5, 9.0));
        assert_eq!(region.label(), "2.500 s – 9.000 s");
    }

    #[test]
    fn created_labels_use_local_time_and_keep_unparsed_text() {
        use chrono::{Local, TimeZone};

        assert_eq!(format_created_label("not a date"), "not a date");
        let today = Local::now().to_rfc3339();
        let label = format_created_label(&today);
        assert!(label.ends_with("Today"), "{label}");
        assert!(label.contains("AM") || label.contains("PM"), "{label}");

        let morning = Local::now()
            .date_naive()
            .and_hms_opt(9, 5, 0)
            .expect("9:05");
        let morning = match morning.and_local_timezone(Local) {
            chrono::LocalResult::Single(time) | chrono::LocalResult::Ambiguous(time, _) => time,
            chrono::LocalResult::None => Local.from_utc_datetime(&chrono::Utc::now().naive_utc()),
        };
        let morning_label = format_created_label(&morning.to_rfc3339());
        assert!(morning_label.starts_with("9:05 AM"), "{morning_label}");
        assert!(morning_label.ends_with("Today"), "{morning_label}");

        let past = format_created_label("2020-01-15T15:00:00Z");
        assert!(!past.contains("Today"), "{past}");
        assert!(past.contains("Jan"), "{past}");
        assert!(past.contains("AM") || past.contains("PM"), "{past}");
    }

    #[test]
    fn author_initials_and_ids_follow_the_comment_list() {
        assert_eq!(author_initial("  レナ"), 'レ');
        assert_eq!(author_initial("A b"), 'A');
        assert_eq!(author_initial("   "), '?');
        assert_eq!(author_initial(""), '?');

        assert_eq!(next_id(&[]), 1);
        let mut first = sample();
        first.id = 4;
        let mut second = sample();
        second.id = 9;
        assert_eq!(next_id(&[first.clone(), second]), 10);
        first.id = u64::MAX;
        assert_eq!(next_id(&[first]), u64::MAX);

        assert!(sample().matches_chart("Dance-Single", "hard"));
        assert!(!sample().matches_chart("dance-single", "Easy"));
        let mut popn = sample();
        popn.step_type = "popn-nine".to_owned();
        assert!(popn.matches_chart("pnm-nine", "hard"));
        assert_eq!(round_millis(f64::NAN), 0.0);
        assert_eq!(round_millis(1.2346), 1.235);
    }

    #[test]
    fn blank_text_is_not_a_comment_field() {
        assert_eq!(required_text("  "), None);
        assert_eq!(required_text(" レナ "), Some("レナ"));
    }

    #[test]
    fn author_colors_are_stable_and_contrast_with_white_and_black() {
        let leo = author_color("Leo");
        assert_eq!(leo, author_color(" leo "));
        assert_eq!(leo, author_color("LEO"));
        assert_ne!(leo, author_color("Ren"));
        for name in ["Leo", "Ren", "レナ", "🎉", "A", "Leonardo Santis"] {
            let color = author_color(name);
            assert!(
                contrast_ratio(color, 1.0) >= 4.5,
                "{name} {color:?} is too light for white text"
            );
            assert!(
                contrast_ratio(color, 0.0) >= 4.5,
                "{name} {color:?} is too dark for black text"
            );
        }
    }

    #[test]
    fn rating_round_trips_through_encoded_payload() {
        let mut comment = sample();
        comment.rating = Some(4.5);
        let encoded = encode(&[comment.clone()]);
        let decoded = decode(&encoded).expect("payload");
        assert_eq!(decoded[0].rating, Some(4.5));
        comment.rating = None;
        let without = decode(&encode(&[comment])).expect("payload");
        assert_eq!(without[0].rating, None);
    }

    #[test]
    fn star_fill_amount_follows_half_steps() {
        assert_eq!(star_fill_amount(Some(4.5), 0), 1.0);
        assert_eq!(star_fill_amount(Some(4.5), 3), 1.0);
        assert_eq!(star_fill_amount(Some(4.5), 4), 0.5);
        assert_eq!(star_fill_amount(None, 2), 0.0);
    }

    #[test]
    fn corrupt_payload_is_rejected() {
        assert!(decode("not base64!!!").is_none());
        assert!(decode("").is_none());
        assert_eq!(decode(&encode(&[])).unwrap(), Vec::new());
    }
}
