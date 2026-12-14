// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeMap;
use std::fs;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use ab_glyph::{point, Font, FontVec, PxScale, ScaleFont};
use image::codecs::jpeg::JpegEncoder;
use image::{imageops, ExtendedColorType, ImageEncoder, Rgba, RgbaImage};

pub const LIST_WIDTH: u32 = 1100;
/// Gap between a difficulty pill and the MSD pill under it.
pub const MSD_PILL_GAP: f32 = 3.0;
const LIST_PADDING: u32 = 8;
const CARD_PAD_X: u32 = 8;
const CARD_PAD_Y: u32 = 6;
const ITEM_GAP: u32 = 10;
const BANNER_W: u32 = 140;
const BANNER_H: u32 = 50;
const CDTITLE_MAX: u32 = 40;
const CARD_RADIUS: i32 = 6;
const PAGE_BG: [u8; 3] = [0x11, 0x11, 0x11];
const BANNER_BOX: [u8; 3] = [0x2b, 0x2b, 0x2b];

pub fn card_cdtitle_left(inner_left: f32) -> f32 {
    inner_left + BANNER_W as f32 + ITEM_GAP as f32
}

pub fn card_text_left(inner_left: f32) -> f32 {
    card_cdtitle_left(inner_left) + CDTITLE_MAX as f32 + ITEM_GAP as f32
}

#[derive(Clone, Debug)]
pub struct SongListEntry {
    pub title: String,
    pub artist: String,
    pub folder: String,
    pub meters: Vec<u16>,
    /// Overall MSD for each entry in `meters`, filled by [`ensure_songlist_msds`].
    pub msds: Vec<Option<f64>>,
    pub msds_ready: bool,
    pub simfile: Option<PathBuf>,
    pub banner_path: Option<PathBuf>,
    pub cdtitle_path: Option<PathBuf>,
}

/// Top of the difficulty pills. With MSD shown, the pair is centered and the
/// difficulty row sits above the single-row position.
pub fn pill_stack_top(inner_top: f32, inner_height: f32, pill_height: f32, show_msd: bool) -> f32 {
    let stack = pill_stack_height(pill_height, show_msd);
    inner_top + ((inner_height - stack) * 0.5).max(0.0)
}

pub fn pill_stack_height(pill_height: f32, show_msd: bool) -> f32 {
    if show_msd {
        pill_height * 2.0 + MSD_PILL_GAP
    } else {
        pill_height
    }
}

pub fn msd_pill_top(difficulty_top: f32, pill_height: f32) -> f32 {
    difficulty_top + pill_height + MSD_PILL_GAP
}

pub fn format_songlist_msd(value: Option<f64>) -> String {
    match value {
        Some(value) if value.is_finite() => format!("{value:.2}"),
        _ => "—".to_owned(),
    }
}

/// One label per displayed difficulty pill. Missing ratings use an em dash.
pub fn songlist_msd_labels(song: &SongListEntry) -> Vec<String> {
    let count = if song.meters.is_empty() {
        1
    } else {
        song.meters.len()
    };
    if !song.msds_ready {
        return vec!["—".to_owned(); count];
    }
    let mut labels: Vec<String> = song.msds.iter().copied().map(format_songlist_msd).collect();
    if labels.len() < count {
        labels.resize(count, "—".to_owned());
    }
    labels.truncate(count);
    labels
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SongListSort {
    #[default]
    None,
    TitleAsc,
    TitleDesc,
    ArtistAsc,
    ArtistDesc,
    DiffAsc,
    DiffDesc,
    FolderAsc,
    FolderDesc,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GradientStop {
    pub t: f32,
    pub color: [u8; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct SongListFill {
    pub stops: Vec<GradientStop>,
    pub gradient: bool,
    pub vertical: bool,
}

impl SongListFill {
    pub const MAX_STOPS: usize = 16;

    pub fn solid(color: [u8; 3]) -> Self {
        Self {
            stops: vec![GradientStop { t: 0.0, color }],
            gradient: false,
            vertical: false,
        }
    }

    pub fn gradient(start: [u8; 3], end: [u8; 3]) -> Self {
        Self {
            stops: vec![
                GradientStop {
                    t: 0.0,
                    color: start,
                },
                GradientStop { t: 1.0, color: end },
            ],
            gradient: true,
            vertical: false,
        }
    }

    pub fn color(&self) -> [u8; 3] {
        self.stops
            .first()
            .map(|stop| stop.color)
            .unwrap_or([0, 0, 0])
    }

    pub fn color_mut(&mut self) -> &mut [u8; 3] {
        if self.stops.is_empty() {
            self.stops.push(GradientStop {
                t: 0.0,
                color: [0xee, 0xee, 0xee],
            });
        }
        &mut self.stops[0].color
    }

    pub fn enable_gradient(&mut self) {
        self.gradient = true;
        if self.stops.is_empty() {
            self.stops.push(GradientStop {
                t: 0.0,
                color: [0, 0, 0],
            });
        }
        if self.stops.len() == 1 {
            self.stops.push(GradientStop {
                t: 1.0,
                color: [255, 255, 255],
            });
        }
        self.normalize_stops();
    }

    pub fn sorted_stops(&self) -> Vec<GradientStop> {
        let mut stops = self.stops.clone();
        if stops.is_empty() {
            stops.push(GradientStop {
                t: 0.0,
                color: [0, 0, 0],
            });
        }
        stops.sort_by(|left, right| left.t.total_cmp(&right.t));
        stops
    }

    pub fn normalize_stops(&mut self) {
        if self.stops.is_empty() {
            self.stops.push(GradientStop {
                t: 0.0,
                color: [0xee, 0xee, 0xee],
            });
        }
        for stop in &mut self.stops {
            stop.t = stop.t.clamp(0.0, 1.0);
        }
        self.stops.sort_by(|left, right| left.t.total_cmp(&right.t));
        if self.stops.len() > Self::MAX_STOPS {
            self.stops.truncate(Self::MAX_STOPS);
        }
    }

    pub fn add_stop(&mut self, t: f32) -> usize {
        self.enable_gradient();
        if self.stops.len() >= Self::MAX_STOPS {
            return self.nearest_stop(t);
        }
        let t = t.clamp(0.0, 1.0);
        let color = self.sample(t);
        self.stops.push(GradientStop { t, color });
        self.normalize_stops();
        self.nearest_stop(t)
    }

    pub fn nearest_stop(&self, t: f32) -> usize {
        self.stops
            .iter()
            .enumerate()
            .min_by(|(_, left), (_, right)| (left.t - t).abs().total_cmp(&(right.t - t).abs()))
            .map(|(index, _)| index)
            .unwrap_or(0)
    }

    pub fn remove_stop(&mut self, index: usize) {
        if self.stops.len() <= 2 || index >= self.stops.len() {
            return;
        }
        self.stops.remove(index);
    }

    pub fn sample(&self, t: f32) -> [u8; 3] {
        if !self.gradient {
            return self.color();
        }
        let stops = self.sorted_stops();
        if stops.len() == 1 {
            return stops[0].color;
        }
        let t = t.clamp(0.0, 1.0);
        if t <= stops[0].t {
            return stops[0].color;
        }
        let last = stops.len() - 1;
        if t >= stops[last].t {
            return stops[last].color;
        }
        for pair in stops.windows(2) {
            let left = pair[0];
            let right = pair[1];
            if t <= right.t {
                let span = (right.t - left.t).max(f32::EPSILON);
                let local = (t - left.t) / span;
                let lerp = |a: u8, b: u8| {
                    ((1.0 - local) * f32::from(a) + local * f32::from(b)).round() as u8
                };
                return [
                    lerp(left.color[0], right.color[0]),
                    lerp(left.color[1], right.color[1]),
                    lerp(left.color[2], right.color[2]),
                ];
            }
        }
        stops[last].color
    }

    pub fn at(&self, px: i32, py: i32, x: i32, y: i32, width: u32, height: u32) -> [u8; 3] {
        if !self.gradient || (width <= 1 && height <= 1) {
            return self.color();
        }
        let t = if self.vertical {
            if height <= 1 {
                0.0
            } else {
                (py - y) as f32 / (height.saturating_sub(1) as f32)
            }
        } else if width <= 1 {
            0.0
        } else {
            (px - x) as f32 / (width.saturating_sub(1) as f32)
        };
        self.sample(t)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SongListTextRole {
    Title,
    Artist,
    Difficulty,
}

impl SongListTextRole {
    pub fn label(self) -> &'static str {
        match self {
            Self::Title => "Title",
            Self::Artist => "Artist",
            Self::Difficulty => "Difficulty",
        }
    }

    pub fn id(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Artist => "artist",
            Self::Difficulty => "difficulty",
        }
    }

    pub fn all() -> [Self; 3] {
        [Self::Title, Self::Artist, Self::Difficulty]
    }
}

#[derive(Clone, Debug)]
pub struct SongListTextStyle {
    pub fill: SongListFill,
    pub font_path: Option<PathBuf>,
    pub font_index: u32,
    pub size: f32,
    pub shadow: bool,
    pub shadow_color: [u8; 3],
    pub shadow_offset: u32,
}

impl SongListTextStyle {
    fn new(size: f32, fill: [u8; 3]) -> Self {
        Self {
            fill: SongListFill::solid(fill),
            font_path: None,
            font_index: 0,
            size,
            shadow: true,
            shadow_color: [0, 0, 0],
            shadow_offset: 1,
        }
    }

    pub fn font_key(&self) -> Option<(PathBuf, u32)> {
        self.font_path.clone().map(|path| (path, self.font_index))
    }

    pub fn clamped_size(&self, min: f32, max: f32) -> f32 {
        self.size.clamp(min, max)
    }
}

#[derive(Clone, Debug)]
pub struct SongListStyle {
    pub gap: u32,
    pub card_bg: SongListFill,
    pub card_overlay: SongListFill,
    pub card_overlay_opacity: u8,
    pub card_border: SongListFill,
    pub card_border_size: u32,
    pub title: SongListTextStyle,
    pub artist: SongListTextStyle,
    pub difficulty: SongListTextStyle,
}

impl Default for SongListStyle {
    fn default() -> Self {
        Self {
            gap: 3,
            card_bg: SongListFill::solid([0, 0, 0]),
            card_overlay: SongListFill::gradient([0, 0, 0], [0, 0, 0]),
            card_overlay_opacity: 50,
            card_border: SongListFill::solid([0x33, 0x33, 0x33]),
            card_border_size: 1,
            title: SongListTextStyle::new(14.0, [0xee, 0xee, 0xee]),
            artist: SongListTextStyle::new(12.0, [0xee, 0xee, 0xee]),
            difficulty: SongListTextStyle::new(11.0, [0xff, 0xff, 0xff]),
        }
    }
}

impl SongListStyle {
    pub fn text(&self, role: SongListTextRole) -> &SongListTextStyle {
        match role {
            SongListTextRole::Title => &self.title,
            SongListTextRole::Artist => &self.artist,
            SongListTextRole::Difficulty => &self.difficulty,
        }
    }

    pub fn text_mut(&mut self, role: SongListTextRole) -> &mut SongListTextStyle {
        match role {
            SongListTextRole::Title => &mut self.title,
            SongListTextRole::Artist => &mut self.artist,
            SongListTextRole::Difficulty => &mut self.difficulty,
        }
    }

    pub fn title_size(&self) -> f32 {
        self.title.clamped_size(8.0, 64.0)
    }

    pub fn artist_size(&self) -> f32 {
        self.artist.clamped_size(8.0, 48.0)
    }

    pub fn pill_size(&self) -> f32 {
        self.difficulty.clamped_size(8.0, 32.0)
    }

    pub fn card_overlay_alpha(&self) -> u8 {
        let percent = u16::from(self.card_overlay_opacity.min(100));
        ((percent * 255 + 50) / 100) as u8
    }

    pub fn card_inner_height(&self, show_msd: bool) -> u32 {
        let text_h = (self.title_size() + self.artist_size() + 8.0).ceil() as u32;
        let mut height = BANNER_H.max(text_h);
        if show_msd {
            let pills = pill_stack_height(self.pill_size() + 7.0, true).ceil() as u32;
            height = height.max(pills);
        }
        height
    }
}

impl SongListSort {
    pub fn label(self) -> &'static str {
        match self {
            Self::None => "None",
            Self::TitleAsc => "Title ascending",
            Self::TitleDesc => "Title descending",
            Self::ArtistAsc => "Artist ascending",
            Self::ArtistDesc => "Artist descending",
            Self::DiffAsc => "Difficulty ascending",
            Self::DiffDesc => "Difficulty descending",
            Self::FolderAsc => "Folder ascending",
            Self::FolderDesc => "Folder descending",
        }
    }

    pub fn all() -> [Self; 9] {
        [
            Self::None,
            Self::TitleAsc,
            Self::TitleDesc,
            Self::ArtistAsc,
            Self::ArtistDesc,
            Self::DiffAsc,
            Self::DiffDesc,
            Self::FolderAsc,
            Self::FolderDesc,
        ]
    }
}

pub fn scan_pack(root: &Path) -> Result<Vec<SongListEntry>, String> {
    if !root.is_dir() {
        return Err(format!("Not a folder: {}", root.display()));
    }
    let mut songs = Vec::new();
    scan_dir(root, root, &mut songs);
    if songs.is_empty() {
        return Err("No .sm/.ssc files found in that folder.".to_owned());
    }
    Ok(songs)
}

fn scan_dir(root: &Path, dir: &Path, songs: &mut Vec<SongListEntry>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut files = Vec::new();
    let mut subdirs = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if is_plain_dir(&path) {
            subdirs.push(path);
        } else {
            files.push((name, path));
        }
    }
    if let Some(simfile) = pick_simfile(&files) {
        if let Ok(source) = crate::sm::read_file(&simfile) {
            let meta = parse_songlist_meta(&source);
            let folder = dir
                .strip_prefix(root)
                .unwrap_or(dir)
                .to_string_lossy()
                .replace('\\', "/");
            let cdtitle_path = resolve_cdtitle(dir, &files, &meta.cdtitle);
            let cdtitle_name = cdtitle_path
                .as_ref()
                .and_then(|path| path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            songs.push(SongListEntry {
                title: meta.title,
                artist: meta.artist,
                folder,
                meters: meta.meters,
                msds: Vec::new(),
                msds_ready: false,
                simfile: Some(simfile),
                banner_path: resolve_banner(dir, &files, &meta.banner, &cdtitle_name),
                cdtitle_path,
            });
        }
    }
    for subdir in subdirs {
        scan_dir(root, &subdir, songs);
    }
}

fn is_plain_dir(path: &Path) -> bool {
    path.metadata()
        .map(|meta| meta.is_dir() && !meta.file_type().is_symlink())
        .unwrap_or(false)
}

fn pick_simfile(files: &[(String, PathBuf)]) -> Option<PathBuf> {
    let mut sm = None;
    let mut ssc = None;
    for (name, path) in files {
        let ext = Path::new(name)
            .extension()
            .and_then(|ext| ext.to_str())
            .unwrap_or_default();
        if ext.eq_ignore_ascii_case("ssc") && ssc.is_none() {
            ssc = Some(path.clone());
        } else if ext.eq_ignore_ascii_case("sm") && sm.is_none() {
            sm = Some(path.clone());
        }
    }
    ssc.or(sm)
}

/// `#CDTITLE` when the tag names a file. Otherwise `cdtitle.png`, then `cdtitle.jpg`.
fn resolve_cdtitle(dir: &Path, files: &[(String, PathBuf)], tag: &str) -> Option<PathBuf> {
    if let Some(path) = resolve_named(dir, files, tag) {
        return Some(path);
    }
    if !tag.trim().is_empty() {
        return None;
    }
    for candidate in ["cdtitle.png", "cdtitle.jpg"] {
        if let Some((_, path)) = files
            .iter()
            .find(|(name, _)| name.eq_ignore_ascii_case(candidate))
        {
            return Some(path.clone());
        }
    }
    None
}

fn resolve_named(dir: &Path, files: &[(String, PathBuf)], name: &str) -> Option<PathBuf> {
    let name = name.trim().replace('\\', "/");
    if name.is_empty() {
        return None;
    }
    let file_name = Path::new(&name)
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())?;
    files
        .iter()
        .find(|(existing, _)| existing.eq_ignore_ascii_case(&file_name))
        .map(|(_, path)| path.clone())
        .or_else(|| {
            let path = dir.join(&name);
            path.is_file().then_some(path)
        })
}

fn resolve_banner(
    dir: &Path,
    files: &[(String, PathBuf)],
    banner: &str,
    cdtitle: &str,
) -> Option<PathBuf> {
    if let Some(path) = resolve_named(dir, files, banner) {
        return Some(path);
    }
    let cdtitle_name = Path::new(cdtitle.trim())
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    files
        .iter()
        .find(|(name, _)| name.to_ascii_lowercase().contains("banner"))
        .or_else(|| {
            files
                .iter()
                .find(|(name, _)| is_image_name(name) && !name.eq_ignore_ascii_case(&cdtitle_name))
        })
        .map(|(_, path)| path.clone())
}

fn is_image_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "bmp" | "gif"
            )
        })
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct SongListMeta {
    pub title: String,
    pub artist: String,
    pub banner: String,
    pub cdtitle: String,
    pub meters: Vec<u16>,
}

pub fn parse_songlist_meta(source: &str) -> SongListMeta {
    let mut meta = SongListMeta {
        title: "Unknown".to_owned(),
        artist: "Unknown".to_owned(),
        ..SongListMeta::default()
    };
    let mut meters = Vec::new();
    for (name, value) in scan_tags_forgiving(source) {
        match name.as_str() {
            "TITLE" => meta.title = value.trim().to_owned(),
            "ARTIST" => meta.artist = value.trim().to_owned(),
            "BANNER" => meta.banner = value.trim().to_owned(),
            "CDTITLE" => meta.cdtitle = value.trim().to_owned(),
            "METER" => {
                if let Ok(meter) = value.trim().parse::<u16>() {
                    meters.push(meter);
                }
            }
            "NOTES" => {
                let fields: Vec<&str> = value.splitn(6, ':').collect();
                if fields.len() >= 4 {
                    if let Ok(meter) = fields[3].trim().parse::<u16>() {
                        meters.push(meter);
                    }
                }
            }
            _ => {}
        }
    }
    meters.sort_unstable();
    meters.dedup();
    meta.meters = meters;
    meta
}

fn scan_tags_forgiving(source: &str) -> Vec<(String, String)> {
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
            break;
        };
        let end = value_start + end_relative;
        let value = source[value_start..end]
            .lines()
            .filter(|line| !line.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        tags.push((name.to_ascii_uppercase(), value));
        cursor = end + 1;
        if cursor >= source.len() {
            break;
        }
    }
    tags
}

pub fn sort_songs(songs: &mut [SongListEntry], sort: SongListSort) {
    if sort == SongListSort::None {
        return;
    }
    songs.sort_by(|left, right| {
        let ordering = match sort {
            SongListSort::TitleAsc | SongListSort::TitleDesc => left
                .title
                .to_ascii_lowercase()
                .cmp(&right.title.to_ascii_lowercase()),
            SongListSort::ArtistAsc | SongListSort::ArtistDesc => left
                .artist
                .to_ascii_lowercase()
                .cmp(&right.artist.to_ascii_lowercase()),
            SongListSort::FolderAsc | SongListSort::FolderDesc => left
                .folder
                .to_ascii_lowercase()
                .cmp(&right.folder.to_ascii_lowercase()),
            SongListSort::DiffAsc | SongListSort::DiffDesc => {
                max_meter(left).cmp(&max_meter(right))
            }
            SongListSort::None => std::cmp::Ordering::Equal,
        };
        match sort {
            SongListSort::TitleDesc
            | SongListSort::ArtistDesc
            | SongListSort::FolderDesc
            | SongListSort::DiffDesc => ordering.reverse(),
            _ => ordering,
        }
    });
}

fn max_meter(song: &SongListEntry) -> u16 {
    song.meters.iter().copied().max().unwrap_or(0)
}

/// Fill [`SongListEntry::msds`] from each song's simfile. Already-rated songs
/// are left alone.
pub fn ensure_songlist_msds(songs: &mut [SongListEntry]) {
    for song in songs {
        if song.msds_ready {
            continue;
        }
        song.msds = song
            .simfile
            .as_deref()
            .and_then(|path| crate::sm::read_file(path).ok())
            .map(|source| msds_for_source(&source, &song.meters))
            .unwrap_or_else(|| vec![None; song.meters.len()]);
        song.msds_ready = true;
    }
}

fn msds_for_source(source: &str, meters: &[u16]) -> Vec<Option<f64>> {
    let input = crate::sm::chart_rating_input(source);
    let rated: Vec<(u16, Option<f64>)> = input
        .charts
        .iter()
        .map(|chart| {
            let row_seconds = |row: i64| {
                crate::chart_info::row_time_seconds(
                    &input.bpms,
                    &input.stops,
                    input.offset_seconds,
                    row,
                )
            };
            let msd =
                crate::msd::analyze_msd(chart, |_| true, row_seconds).map(|view| view.overall);
            (chart.meter, msd)
        })
        .collect();
    meters
        .iter()
        .map(|meter| {
            rated
                .iter()
                .find(|(value, rating)| value == meter && rating.is_some())
                .or_else(|| rated.iter().find(|(value, _)| value == meter))
                .and_then(|(_, rating)| *rating)
        })
        .collect()
}

pub fn render_songlist(
    songs: &[SongListEntry],
    style: &SongListStyle,
    show_msd: bool,
) -> Result<RgbaImage, String> {
    if songs.is_empty() {
        return Err("Nothing to export.".to_owned());
    }
    let title_font =
        load_text_font(&style.title, true).or_else(|_| load_text_font(&style.title, false))?;
    let artist_font = load_text_font(&style.artist, false)?;
    let difficulty_font = load_text_font(&style.difficulty, false)?;
    let border = style.card_border_size;
    let card_h = style.card_inner_height(show_msd) + CARD_PAD_Y * 2 + border * 2;
    let height = LIST_PADDING * 2
        + songs.len() as u32 * card_h
        + songs.len().saturating_sub(1) as u32 * style.gap;
    let mut image = RgbaImage::from_pixel(LIST_WIDTH, height.max(1), rgb(PAGE_BG, 255));
    let mut y = LIST_PADDING as i32;
    let card_w = LIST_WIDTH - LIST_PADDING * 2;
    for song in songs {
        draw_card(
            &mut image,
            LIST_PADDING as i32,
            y,
            card_w,
            card_h,
            song,
            style,
            &title_font,
            &artist_font,
            &difficulty_font,
            show_msd,
        );
        y += card_h as i32 + style.gap as i32;
    }
    Ok(image)
}

pub fn save_songlist_image(image: &RgbaImage, path: &Path) -> Result<(), String> {
    let jpeg = path
        .extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg"))
        || image.height() > 4000;
    if jpeg {
        let rgb = image::DynamicImage::ImageRgba8(image.clone()).to_rgb8();
        let file = fs::File::create(path).map_err(|error| error.to_string())?;
        let mut writer = BufWriter::new(file);
        JpegEncoder::new_with_quality(&mut writer, 92)
            .write_image(
                rgb.as_raw(),
                rgb.width(),
                rgb.height(),
                ExtendedColorType::Rgb8,
            )
            .map_err(|error| error.to_string())?;
        writer.flush().map_err(|error| error.to_string())
    } else {
        image.save(path).map_err(|error| error.to_string())
    }
}

/// Write a `.zip` with `index.html`, `style.css`, and the banner, CD title,
/// and font files the page references.
pub fn save_songlist_html(
    songs: &[SongListEntry],
    style: &SongListStyle,
    show_msd: bool,
    path: &Path,
) -> Result<(), String> {
    if songs.is_empty() {
        return Err("Nothing to export.".to_owned());
    }
    let page = build_songlist_html(songs, style, show_msd)?;
    let file = fs::File::create(path).map_err(|error| error.to_string())?;
    let mut zip = zip::ZipWriter::new(BufWriter::new(file));
    let options = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated);
    for (name, bytes) in page {
        zip.start_file(name, options)
            .map_err(|error| error.to_string())?;
        zip.write_all(&bytes).map_err(|error| error.to_string())?;
    }
    zip.finish().map_err(|error| error.to_string())?;
    Ok(())
}

fn build_songlist_html(
    songs: &[SongListEntry],
    style: &SongListStyle,
    show_msd: bool,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    let mut files = Vec::new();
    let mut font_names = BTreeMap::new();
    let title_font = pack_font(&style.title, "title", &mut font_names, &mut files);
    let artist_font = pack_font(&style.artist, "artist", &mut font_names, &mut files);
    let difficulty_font = pack_font(&style.difficulty, "difficulty", &mut font_names, &mut files);

    let mut cards = String::new();
    for (index, song) in songs.iter().enumerate() {
        let banner = pack_image(song.banner_path.as_deref(), &format!("banner-{index:03}"));
        let cdtitle = pack_image(song.cdtitle_path.as_deref(), &format!("cdtitle-{index:03}"));
        if let Some((name, bytes)) = banner.clone() {
            files.push((name, bytes));
        }
        if let Some((name, bytes)) = cdtitle.clone() {
            files.push((name, bytes));
        }
        cards.push_str(&song_card_html(
            song,
            show_msd,
            banner.as_ref(),
            cdtitle.as_ref(),
        ));
    }

    let css = songlist_css(style, show_msd, &title_font, &artist_font, &difficulty_font);
    let html = format!(
        r#"<!DOCTYPE html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>Song List</title>
<link rel="stylesheet" href="style.css">
</head>
<body>
<main class="list">
{cards}</main>
</body>
</html>
"#
    );
    files.insert(0, ("style.css".to_owned(), css.into_bytes()));
    files.insert(0, ("index.html".to_owned(), html.into_bytes()));
    Ok(files)
}

fn song_card_html(
    song: &SongListEntry,
    show_msd: bool,
    banner: Option<&(String, Vec<u8>)>,
    cdtitle: Option<&(String, Vec<u8>)>,
) -> String {
    let meters: Vec<String> = if song.meters.is_empty() {
        vec!["—".to_owned()]
    } else {
        song.meters.iter().map(ToString::to_string).collect()
    };
    let msds = if show_msd {
        songlist_msd_labels(song)
    } else {
        Vec::new()
    };
    let wash = banner
        .map(|(name, _)| format!(r#"<img class="wash" src="{}" alt="">"#, html_escape(name)))
        .unwrap_or_default();
    let banner_img = banner
        .map(|(name, _)| format!(r#"<img src="{}" alt="">"#, html_escape(name)))
        .unwrap_or_default();
    let cd_img = cdtitle
        .map(|(name, _)| format!(r#"<img src="{}" alt="">"#, html_escape(name)))
        .unwrap_or_default();
    let mut pills = String::new();
    for (index, meter) in meters.iter().enumerate() {
        let msd = msds.get(index).map(|label| {
            format!(
                r#"<span class="pill msd"><span>{}</span></span>"#,
                html_escape(label)
            )
        });
        pills.push_str(&format!(
            r#"<div class="meter"><span class="pill"><span>{}</span></span>{}</div>"#,
            html_escape(meter),
            msd.unwrap_or_default()
        ));
    }
    format!(
        r#"<article class="card">
{wash}<div class="overlay"></div>
<div class="row">
<div class="banner">{banner_img}</div>
<div class="cdtitle">{cd_img}</div>
<div class="names">
<h2 class="title">{}</h2>
<p class="artist">{}</p>
</div>
<div class="pills">{pills}</div>
</div>
</article>
"#,
        html_escape(&song.title),
        html_escape(&song.artist)
    )
}

fn songlist_css(
    style: &SongListStyle,
    show_msd: bool,
    title_font: &Option<String>,
    artist_font: &Option<String>,
    difficulty_font: &Option<String>,
) -> String {
    let inner = style.card_inner_height(show_msd);
    let border = style.card_border_size;
    let pill_h = style.pill_size() + 7.0;
    let mut css = String::from(
        "/* Song list exported by DDReam Plus.\n   Edit this file to change colors, spacing, fonts, and layout. */\n",
    );
    css.push_str(&font_face_css("songlist-title", title_font));
    css.push_str(&font_face_css("songlist-artist", artist_font));
    css.push_str(&font_face_css("songlist-difficulty", difficulty_font));
    css.push_str(&format!(
        r#"body {{
  margin: 0;
  background: {page};
  color: #eee;
}}
.list {{
  width: {width}px;
  max-width: 100%;
  margin: 0 auto;
  padding: {pad}px;
  box-sizing: border-box;
  display: flex;
  flex-direction: column;
  gap: {gap}px;
}}
.card {{
  position: relative;
  overflow: hidden;
  border-radius: {radius}px;
  background: {card_bg};
  box-shadow: 0 0 0 {border}px {border_color};
}}
.wash {{
  position: absolute;
  inset: 0;
  width: 100%;
  height: 100%;
  object-fit: cover;
  opacity: 0.25;
}}
.overlay {{
  position: absolute;
  inset: 0;
  background: {overlay};
  opacity: {overlay_alpha};
}}
.row {{
  position: relative;
  z-index: 1;
  min-height: {inner}px;
  padding: {pad_y}px {pad_x}px;
  box-sizing: border-box;
  display: flex;
  align-items: center;
  gap: {item_gap}px;
}}
.banner {{
  width: {banner_w}px;
  height: {banner_h}px;
  flex: 0 0 {banner_w}px;
  border-radius: 4px;
  overflow: hidden;
  background: {banner_box};
}}
.banner img {{
  width: 100%;
  height: 100%;
  object-fit: cover;
  display: block;
}}
.cdtitle {{
  width: {cd}px;
  height: {cd}px;
  flex: 0 0 {cd}px;
  display: flex;
  align-items: center;
  justify-content: center;
}}
.cdtitle img {{
  max-width: 100%;
  max-height: 100%;
  object-fit: contain;
}}
.names {{
  min-width: 0;
  flex: 1;
}}
.names h2, .names p {{
  margin: 0;
}}
.artist {{
  margin-top: 2px;
}}
.pills {{
  margin-left: auto;
  display: flex;
  gap: 6px;
  align-items: center;
}}
.meter {{
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: {msd_gap}px;
}}
.pill {{
  min-width: 28px;
  height: {pill_h}px;
  padding: 0 6px;
  box-sizing: border-box;
  border-radius: 999px;
  background: #000;
  display: inline-flex;
  align-items: center;
  justify-content: center;
}}
"#,
        page = css_color(PAGE_BG),
        width = LIST_WIDTH,
        pad = LIST_PADDING,
        gap = style.gap,
        radius = CARD_RADIUS,
        card_bg = css_background(&style.card_bg),
        border = border,
        border_color = css_border_color(&style.card_border),
        overlay = css_background(&style.card_overlay),
        overlay_alpha = style.card_overlay_alpha() as f32 / 255.0,
        inner = inner,
        pad_y = CARD_PAD_Y,
        pad_x = CARD_PAD_X,
        item_gap = ITEM_GAP,
        banner_w = BANNER_W,
        banner_h = BANNER_H,
        banner_box = css_color(BANNER_BOX),
        cd = CDTITLE_MAX,
        msd_gap = MSD_PILL_GAP,
        pill_h = pill_h,
    ));
    css.push_str(&css_text_rule(
        ".title",
        &style.title,
        style.title_size(),
        &font_family("songlist-title", title_font.is_some()),
    ));
    css.push_str(&css_text_rule(
        ".artist",
        &style.artist,
        style.artist_size(),
        &font_family("songlist-artist", artist_font.is_some()),
    ));
    css.push_str(&css_text_rule(
        ".pill span",
        &style.difficulty,
        style.pill_size(),
        &font_family("songlist-difficulty", difficulty_font.is_some()),
    ));
    css
}

fn font_family(face: &str, custom: bool) -> String {
    if custom {
        format!("\"{face}\", sans-serif")
    } else {
        "sans-serif".to_owned()
    }
}

fn font_face_css(face: &str, file: &Option<String>) -> String {
    let Some(file) = file else {
        return String::new();
    };
    let format = match Path::new(file)
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("")
        .to_ascii_lowercase()
        .as_str()
    {
        "otf" => "opentype",
        "woff" => "woff",
        "woff2" => "woff2",
        "ttc" => "collection",
        _ => "truetype",
    };
    format!(
        "@font-face {{\n  font-family: \"{face}\";\n  src: url(\"{file}\") format(\"{format}\");\n}}\n"
    )
}

fn css_text_rule(selector: &str, style: &SongListTextStyle, size: f32, family: &str) -> String {
    let mut rule = format!(
        "{selector} {{\n  font-family: {family};\n  font-size: {size}px;\n  line-height: 1;\n"
    );
    if style.fill.gradient {
        rule.push_str(&format!("  background: {};\n", css_background(&style.fill)));
        rule.push_str(
            "  -webkit-background-clip: text;\n  background-clip: text;\n  color: transparent;\n",
        );
        if style.shadow {
            rule.push_str(&format!(
                "  filter: drop-shadow({}px {}px 0 {});\n",
                style.shadow_offset,
                style.shadow_offset,
                css_color(style.shadow_color)
            ));
        }
    } else {
        rule.push_str(&format!("  color: {};\n", css_color(style.fill.color())));
        if style.shadow {
            rule.push_str(&format!(
                "  text-shadow: {}px {}px 0 {};\n",
                style.shadow_offset,
                style.shadow_offset,
                css_color(style.shadow_color)
            ));
        }
    }
    rule.push_str("}\n");
    rule
}

fn css_background(fill: &SongListFill) -> String {
    if !fill.gradient {
        return css_color(fill.color());
    }
    let direction = if fill.vertical {
        "to bottom"
    } else {
        "to right"
    };
    let stops = fill
        .sorted_stops()
        .into_iter()
        .map(|stop| format!("{} {}%", css_color(stop.color), (stop.t * 100.0).round()))
        .collect::<Vec<_>>()
        .join(", ");
    format!("linear-gradient({direction}, {stops})")
}

fn css_border_color(fill: &SongListFill) -> String {
    css_color(fill.color())
}

fn css_color(color: [u8; 3]) -> String {
    format!("#{:02x}{:02x}{:02x}", color[0], color[1], color[2])
}

fn pack_font(
    style: &SongListTextStyle,
    role: &str,
    assigned: &mut BTreeMap<PathBuf, String>,
    files: &mut Vec<(String, Vec<u8>)>,
) -> Option<String> {
    let path = style.font_path.as_ref()?;
    if let Some(name) = assigned.get(path) {
        return Some(name.clone());
    }
    let bytes = fs::read(path).ok()?;
    let ext = path
        .extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or("ttf");
    let name = format!("fonts/{role}.{ext}");
    assigned.insert(path.clone(), name.clone());
    files.push((name.clone(), bytes));
    Some(name)
}

fn pack_image(path: Option<&Path>, stem: &str) -> Option<(String, Vec<u8>)> {
    let path = path?;
    let image = image::open(path).ok()?.into_rgba8();
    if image.width() == 0 || image.height() == 0 {
        return None;
    }
    let mut bytes = Vec::new();
    image::DynamicImage::ImageRgba8(image)
        .write_to(
            &mut std::io::Cursor::new(&mut bytes),
            image::ImageFormat::Png,
        )
        .ok()?;
    Some((format!("images/{stem}.png"), bytes))
}

fn html_escape(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len());
    for ch in text.chars() {
        match ch {
            '&' => escaped.push_str("&amp;"),
            '<' => escaped.push_str("&lt;"),
            '>' => escaped.push_str("&gt;"),
            '"' => escaped.push_str("&quot;"),
            '\'' => escaped.push_str("&#39;"),
            _ => escaped.push(ch),
        }
    }
    escaped
}

#[allow(clippy::too_many_arguments)]
fn draw_card(
    image: &mut RgbaImage,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    song: &SongListEntry,
    style: &SongListStyle,
    title_font: &FontVec,
    artist_font: &FontVec,
    difficulty_font: &FontVec,
    show_msd: bool,
) {
    fill_rounded_rect(image, x, y, width, height, CARD_RADIUS, &style.card_bg, 255);
    if let Some(banner) = song.banner_path.as_deref().and_then(load_rgba) {
        paint_card_background(image, x, y, width, height, &banner, style.card_border_size);
    }
    let overlay_alpha = style.card_overlay_alpha();
    if overlay_alpha > 0 {
        fill_rounded_rect(
            image,
            x,
            y,
            width,
            height,
            CARD_RADIUS,
            &style.card_overlay,
            overlay_alpha,
        );
    }
    stroke_rounded_rect(
        image,
        x,
        y,
        width,
        height,
        CARD_RADIUS,
        &style.card_border,
        style.card_border_size,
    );

    let inner_x = x + style.card_border_size as i32 + CARD_PAD_X as i32;
    let inner_y = y + style.card_border_size as i32 + CARD_PAD_Y as i32;
    let inner_h = style.card_inner_height(show_msd);
    let banner_y = inner_y + ((inner_h as i32 - BANNER_H as i32) / 2).max(0);
    fill_rounded_rect(
        image,
        inner_x,
        banner_y,
        BANNER_W,
        BANNER_H,
        4,
        &SongListFill::solid(BANNER_BOX),
        255,
    );
    if let Some(banner) = song.banner_path.as_deref().and_then(load_rgba) {
        let fitted = cover_resize(&banner, BANNER_W, BANNER_H);
        blit(image, inner_x, banner_y, &fitted);
    }

    let cd_x = card_cdtitle_left(inner_x as f32).round() as i32;
    if let Some(cdtitle) = song.cdtitle_path.as_deref().and_then(load_rgba) {
        let (cw, ch) = fit_inside(cdtitle.width(), cdtitle.height(), CDTITLE_MAX, CDTITLE_MAX);
        let fitted = imageops::resize(&cdtitle, cw, ch, imageops::FilterType::Triangle);
        let cx = cd_x + ((CDTITLE_MAX as i32 - cw as i32) / 2).max(0);
        let cy = inner_y + ((inner_h as i32 - ch as i32) / 2).max(0);
        blit(image, cx, cy, &fitted);
    }
    let cursor_x = card_text_left(inner_x as f32).round() as i32;

    let title_size = style.title_size();
    let artist_size = style.artist_size();
    let pill_size = style.pill_size();
    let pills: Vec<String> = if song.meters.is_empty() {
        vec!["—".to_owned()]
    } else {
        song.meters.iter().map(ToString::to_string).collect()
    };
    let pill_h = (pill_size + 7.0).round() as u32;
    let msd_labels = if show_msd {
        songlist_msd_labels(song)
    } else {
        Vec::new()
    };
    let pill_widths: Vec<u32> = pills
        .iter()
        .enumerate()
        .map(|(index, label)| {
            let meter_w =
                (text_width(difficulty_font, pill_size, label).ceil() as u32 + 12).max(28);
            let msd_w = msd_labels
                .get(index)
                .map(|label| {
                    (text_width(difficulty_font, pill_size, label).ceil() as u32 + 12).max(28)
                })
                .unwrap_or(0);
            meter_w.max(msd_w)
        })
        .collect();
    let pills_width = pill_widths.iter().sum::<u32>() + pills.len().saturating_sub(1) as u32 * 6;
    let pills_x = x + width as i32 - CARD_PAD_X as i32 - pills_width as i32;
    let info_right = (pills_x - ITEM_GAP as i32).max(cursor_x + 8);
    let title = ellipsize(
        title_font,
        title_size,
        &song.title,
        (info_right - cursor_x) as f32,
    );
    let artist = ellipsize(
        artist_font,
        artist_size,
        &song.artist,
        (info_right - cursor_x) as f32,
    );
    let text_block = title_size + artist_size + 4.0;
    let title_baseline =
        inner_y as f32 + ((inner_h as f32 - text_block) * 0.5 + title_size).max(title_size);
    let artist_baseline = title_baseline + artist_size + 2.0;
    let text_box = (
        cursor_x,
        inner_y,
        (info_right - cursor_x).max(1) as u32,
        inner_h,
    );
    draw_styled_text(
        image,
        title_font,
        title_size,
        cursor_x as f32,
        title_baseline,
        &title,
        &style.title,
        info_right as f32,
        text_box,
    );
    draw_styled_text(
        image,
        artist_font,
        artist_size,
        cursor_x as f32,
        artist_baseline,
        &artist,
        &style.artist,
        info_right as f32,
        text_box,
    );

    let mut pill_x = pills_x;
    let pill_y =
        pill_stack_top(inner_y as f32, inner_h as f32, pill_h as f32, show_msd).round() as i32;
    let msd_y = msd_pill_top(pill_y as f32, pill_h as f32).round() as i32;
    for (index, (label, pill_w)) in pills.iter().zip(pill_widths).enumerate() {
        fill_rounded_rect(
            image,
            pill_x,
            pill_y,
            pill_w,
            pill_h,
            (pill_h / 2) as i32,
            &SongListFill::solid([0, 0, 0]),
            255,
        );
        let label_w = text_width(difficulty_font, pill_size, label);
        draw_styled_text(
            image,
            difficulty_font,
            pill_size,
            pill_x as f32 + (pill_w as f32 - label_w) * 0.5,
            pill_y as f32 + pill_size + 1.0,
            label,
            &style.difficulty,
            (pill_x + pill_w as i32) as f32,
            (pill_x, pill_y, pill_w, pill_h),
        );
        if let Some(msd) = msd_labels.get(index) {
            fill_rounded_rect(
                image,
                pill_x,
                msd_y,
                pill_w,
                pill_h,
                (pill_h / 2) as i32,
                &SongListFill::solid([0, 0, 0]),
                255,
            );
            let msd_w = text_width(difficulty_font, pill_size, msd);
            draw_styled_text(
                image,
                difficulty_font,
                pill_size,
                pill_x as f32 + (pill_w as f32 - msd_w) * 0.5,
                msd_y as f32 + pill_size + 1.0,
                msd,
                &style.difficulty,
                (pill_x + pill_w as i32) as f32,
                (pill_x, msd_y, pill_w, pill_h),
            );
        }
        pill_x += pill_w as i32 + 6;
    }
}

fn load_rgba(path: &Path) -> Option<RgbaImage> {
    image::open(path).ok().map(|image| image.into_rgba8())
}

fn paint_card_background(
    image: &mut RgbaImage,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    banner: &RgbaImage,
    border: u32,
) {
    let inner_w = width.saturating_sub(border.saturating_mul(2));
    let inner_h = height.saturating_sub(border.saturating_mul(2));
    if inner_w == 0 || inner_h == 0 {
        return;
    }
    let cover = cover_resize(banner, inner_w, inner_h);
    blend_image(
        image,
        x + border as i32,
        y + border as i32,
        &cover,
        0.25,
        (CARD_RADIUS - border as i32).max(0),
    );
}

fn cover_resize(src: &RgbaImage, width: u32, height: u32) -> RgbaImage {
    if src.width() == 0 || src.height() == 0 {
        return RgbaImage::from_pixel(width.max(1), height.max(1), rgb(BANNER_BOX, 255));
    }
    let src_aspect = src.width() as f32 / src.height() as f32;
    let dst_aspect = width as f32 / height.max(1) as f32;
    let (crop_w, crop_h, x, y) = if src_aspect > dst_aspect {
        let crop_w = ((src.height() as f32 * dst_aspect).round() as u32).clamp(1, src.width());
        ((crop_w), src.height(), (src.width() - crop_w) / 2, 0)
    } else {
        let crop_h = ((src.width() as f32 / dst_aspect).round() as u32).clamp(1, src.height());
        (src.width(), crop_h, 0, (src.height() - crop_h) / 2)
    };
    let cropped = imageops::crop_imm(src, x, y, crop_w, crop_h).to_image();
    imageops::resize(
        &cropped,
        width.max(1),
        height.max(1),
        imageops::FilterType::Triangle,
    )
}

fn fit_inside(width: u32, height: u32, max_w: u32, max_h: u32) -> (u32, u32) {
    if width == 0 || height == 0 {
        return (1, 1);
    }
    let scale = (max_w as f32 / width as f32)
        .min(max_h as f32 / height as f32)
        .min(1.0);
    (
        ((width as f32 * scale).round() as u32).max(1),
        ((height as f32 * scale).round() as u32).max(1),
    )
}

fn load_text_font(style: &SongListTextStyle, bold: bool) -> Result<FontVec, String> {
    if let Some(path) = &style.font_path {
        let bytes = fs::read(path).map_err(|error| error.to_string())?;
        return FontVec::try_from_vec_and_index(bytes, style.font_index)
            .map_err(|error| error.to_string());
    }
    load_font(bold)
}

fn load_font(bold: bool) -> Result<FontVec, String> {
    for (path, index) in crate::fonts::font_candidates(bold) {
        if let Ok(bytes) = fs::read(&path) {
            if let Ok(font) = FontVec::try_from_vec_and_index(bytes, index) {
                return Ok(font);
            }
        }
    }
    if bold {
        return load_font(false);
    }
    Err("Could not find a system font (Yu Gothic, Meiryo, Arial, or DejaVu Sans).".to_owned())
}

fn text_width(font: &FontVec, scale: f32, text: &str) -> f32 {
    let scaled = font.as_scaled(PxScale::from(scale));
    text.chars()
        .map(|ch| scaled.h_advance(scaled.glyph_id(ch)))
        .sum()
}

fn ellipsize(font: &FontVec, scale: f32, text: &str, max_width: f32) -> String {
    if max_width <= 0.0 {
        return String::new();
    }
    if text_width(font, scale, text) <= max_width {
        return text.to_owned();
    }
    let ellipsis = "...";
    let mut end = text.len();
    while end > 0 {
        while end > 0 && !text.is_char_boundary(end) {
            end -= 1;
        }
        let candidate = format!("{}{ellipsis}", &text[..end]);
        if text_width(font, scale, &candidate) <= max_width {
            return candidate;
        }
        if end == 0 {
            break;
        }
        end -= 1;
    }
    ellipsis.to_owned()
}

#[allow(clippy::too_many_arguments)]
fn draw_styled_text(
    image: &mut RgbaImage,
    font: &FontVec,
    scale: f32,
    x: f32,
    baseline: f32,
    text: &str,
    style: &SongListTextStyle,
    max_x: f32,
    box_rect: (i32, i32, u32, u32),
) {
    if style.shadow {
        let offset = style.shadow_offset as f32;
        draw_text(
            image,
            font,
            scale,
            x + offset,
            baseline + offset,
            text,
            rgb(style.shadow_color, 255),
            max_x + offset,
            None,
        );
    }
    draw_text(
        image,
        font,
        scale,
        x,
        baseline,
        text,
        rgb(style.fill.color(), 255),
        max_x,
        Some((&style.fill, box_rect)),
    );
}

type StyledTextFill<'a> = Option<(&'a SongListFill, (i32, i32, u32, u32))>;

#[allow(clippy::too_many_arguments)]
fn draw_text(
    image: &mut RgbaImage,
    font: &FontVec,
    scale: f32,
    mut x: f32,
    baseline: f32,
    text: &str,
    color: Rgba<u8>,
    max_x: f32,
    fill: StyledTextFill<'_>,
) {
    let scaled = font.as_scaled(PxScale::from(scale));
    for ch in text.chars() {
        let id = scaled.glyph_id(ch);
        let glyph = id.with_scale_and_position(PxScale::from(scale), point(x, baseline));
        if let Some(outlined) = font.outline_glyph(glyph) {
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                if coverage <= 0.0 {
                    return;
                }
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if (px as f32) >= max_x {
                    return;
                }
                let pixel = if let Some((fill, (bx, by, bw, bh))) = fill {
                    rgb(fill.at(px, py, bx, by, bw, bh), 255)
                } else {
                    color
                };
                blend_pixel(image, px, py, pixel, coverage);
            });
        }
        x += scaled.h_advance(id);
        if x >= max_x {
            break;
        }
    }
}

fn rgb(color: [u8; 3], alpha: u8) -> Rgba<u8> {
    Rgba([color[0], color[1], color[2], alpha])
}

fn blend_pixel(image: &mut RgbaImage, x: i32, y: i32, color: Rgba<u8>, coverage: f32) {
    if x < 0 || y < 0 {
        return;
    }
    let (x, y) = (x as u32, y as u32);
    let Some(dst) = image.get_pixel_mut_checked(x, y) else {
        return;
    };
    let alpha = (f32::from(color[3]) * coverage).clamp(0.0, 255.0);
    let t = alpha / 255.0;
    for channel in 0..3 {
        dst[channel] = ((1.0 - t) * f32::from(dst[channel]) + t * f32::from(color[channel])) as u8;
    }
}

fn blit(image: &mut RgbaImage, x: i32, y: i32, src: &RgbaImage) {
    blend_image(image, x, y, src, 1.0, 0);
}

fn blend_image(
    image: &mut RgbaImage,
    x: i32,
    y: i32,
    src: &RgbaImage,
    opacity: f32,
    clip_radius: i32,
) {
    for (sx, sy, pixel) in src.enumerate_pixels() {
        let dx = x + sx as i32;
        let dy = y + sy as i32;
        if clip_radius > 0
            && !inside_rounded_rect(dx, dy, x, y, src.width(), src.height(), clip_radius)
        {
            continue;
        }
        let coverage = (f32::from(pixel[3]) / 255.0) * opacity;
        blend_pixel(image, dx, dy, *pixel, coverage);
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rounded_rect(
    image: &mut RgbaImage,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    radius: i32,
    fill: &SongListFill,
    alpha: u8,
) {
    if alpha == 0 {
        return;
    }
    let w = width as i32;
    let h = height as i32;
    for py in y..y + h {
        for px in x..x + w {
            if inside_rounded_rect(px, py, x, y, width, height, radius) {
                blend_pixel(
                    image,
                    px,
                    py,
                    rgb(fill.at(px, py, x, y, width, height), alpha),
                    1.0,
                );
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn stroke_rounded_rect(
    image: &mut RgbaImage,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    radius: i32,
    fill: &SongListFill,
    size: u32,
) {
    if size == 0 {
        return;
    }
    let inner = size as i32;
    for py in y..y + height as i32 {
        for px in x..x + width as i32 {
            if inside_rounded_rect(px, py, x, y, width, height, radius)
                && !inside_rounded_rect(
                    px,
                    py,
                    x + inner,
                    y + inner,
                    width.saturating_sub(size * 2),
                    height.saturating_sub(size * 2),
                    (radius - inner).max(0),
                )
            {
                blend_pixel(
                    image,
                    px,
                    py,
                    rgb(fill.at(px, py, x, y, width, height), 255),
                    1.0,
                );
            }
        }
    }
}

fn inside_rounded_rect(
    px: i32,
    py: i32,
    x: i32,
    y: i32,
    width: u32,
    height: u32,
    radius: i32,
) -> bool {
    if width == 0 || height == 0 {
        return false;
    }
    let w = width as i32;
    let h = height as i32;
    if px < x || py < y || px >= x + w || py >= y + h {
        return false;
    }
    let r = radius.min(w / 2).min(h / 2).max(0);
    if r <= 0 {
        return true;
    }
    let cx = if px < x + r {
        x + r
    } else if px >= x + w - r {
        x + w - 1 - r
    } else {
        return true;
    };
    let cy = if py < y + r {
        y + r
    } else if py >= y + h - r {
        y + h - 1 - r
    } else {
        return true;
    };
    let dx = f64::from(px - cx);
    let dy = f64::from(py - cy);
    dx * dx + dy * dy <= f64::from(r * r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn parse_songlist_meta_reads_sm_notes_and_ssc_meters() {
        let sm = "#TITLE:Love Fighter;\n#ARTIST:Brandy;\n#BANNER:bn.png;\n#CDTITLE:cd.png;\n#NOTES:\n     dance-single:\n     :\n     Challenge:\n     12:\n     0,0,0,0,0:\n0000\n;\n#NOTES:\n     dance-single:\n     :\n     Easy:\n     4:\n     0,0,0,0,0:\n0000\n;\n";
        let meta = parse_songlist_meta(sm);
        assert_eq!(meta.title, "Love Fighter");
        assert_eq!(meta.artist, "Brandy");
        assert_eq!(meta.banner, "bn.png");
        assert_eq!(meta.cdtitle, "cd.png");
        assert_eq!(meta.meters, vec![4, 12]);

        let ssc =
            "#TITLE:Ernst;\n#DIFFICULTY:Hard;\n#METER:10;\n#DIFFICULTY:Challenge;\n#METER:12;\n";
        assert_eq!(parse_songlist_meta(ssc).meters, vec![10, 12]);
    }

    #[test]
    fn sort_songs_orders_by_max_meter_and_title() {
        let mut songs = vec![
            SongListEntry {
                title: "Beta".to_owned(),
                artist: "Z".to_owned(),
                folder: "b".to_owned(),
                meters: vec![8],
                msds: Vec::new(),
                msds_ready: false,
                simfile: None,
                banner_path: None,
                cdtitle_path: None,
            },
            SongListEntry {
                title: "Alpha".to_owned(),
                artist: "A".to_owned(),
                folder: "a".to_owned(),
                meters: vec![1, 12],
                msds: Vec::new(),
                msds_ready: false,
                simfile: None,
                banner_path: None,
                cdtitle_path: None,
            },
        ];
        sort_songs(&mut songs, SongListSort::TitleAsc);
        assert_eq!(songs[0].title, "Alpha");
        sort_songs(&mut songs, SongListSort::DiffAsc);
        assert_eq!(songs[0].title, "Beta");
        sort_songs(&mut songs, SongListSort::DiffDesc);
        assert_eq!(songs[0].title, "Alpha");
    }

    fn listed_song(meters: Vec<u16>, msds: Vec<Option<f64>>, ready: bool) -> SongListEntry {
        SongListEntry {
            title: "Song".to_owned(),
            artist: "A".to_owned(),
            folder: "Song".to_owned(),
            meters,
            msds,
            msds_ready: ready,
            simfile: None,
            banner_path: None,
            cdtitle_path: None,
        }
    }

    #[test]
    fn songlist_msd_labels_pad_missing_ratings_and_drop_extras() {
        assert_eq!(format_songlist_msd(None), "—");
        assert_eq!(format_songlist_msd(Some(f64::NAN)), "—");
        assert_eq!(format_songlist_msd(Some(f64::INFINITY)), "—");
        assert_eq!(format_songlist_msd(Some(12.345)), "12.35");

        let waiting = listed_song(vec![3, 9], Vec::new(), false);
        assert_eq!(
            songlist_msd_labels(&waiting),
            vec!["—".to_owned(), "—".to_owned()]
        );
        let no_meters = listed_song(Vec::new(), Vec::new(), false);
        assert_eq!(songlist_msd_labels(&no_meters), vec!["—".to_owned()]);

        let short = listed_song(vec![1, 5, 12], vec![Some(1.5)], true);
        assert_eq!(
            songlist_msd_labels(&short),
            vec!["1.50".to_owned(), "—".to_owned(), "—".to_owned()]
        );
        let extra = listed_song(vec![8], vec![Some(8.0), Some(20.0)], true);
        assert_eq!(songlist_msd_labels(&extra), vec!["8.00".to_owned()]);
    }

    #[test]
    fn msd_row_lifts_the_difficulty_pills() {
        let pill_h = 18.0;
        let centered = pill_stack_top(0.0, 50.0, pill_h, false);
        let raised = pill_stack_top(0.0, 50.0, pill_h, true);
        assert!(raised < centered);
        let msd = msd_pill_top(raised, pill_h);
        assert!((msd - (raised + pill_h + MSD_PILL_GAP)).abs() < 1e-4);
        assert!(msd + pill_h <= 50.0);
    }

    #[test]
    fn ensure_songlist_msds_rates_the_matching_meter() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("song.sm");
        fs::write(
            &path,
            "#TITLE:Rated;\n#OFFSET:0.000;\n#BPMS:0.000=120.000;\n#NOTES:\n     dance-single:\n     :\n     Hard:\n     9:\n     0,0,0,0,0:\n1000\n0000\n0100\n0000\n,\n0010\n0000\n0001\n0000\n;\n#NOTES:\n     dance-double:\n     :\n     Easy:\n     3:\n     0,0,0,0,0,0,0,0,0:\n10000000\n;\n",
        )
        .unwrap();
        let mut songs = vec![SongListEntry {
            title: "Rated".to_owned(),
            artist: "A".to_owned(),
            folder: "Rated".to_owned(),
            meters: vec![3, 9],
            msds: Vec::new(),
            msds_ready: false,
            simfile: Some(path),
            banner_path: None,
            cdtitle_path: None,
        }];
        ensure_songlist_msds(&mut songs);
        assert!(songs[0].msds_ready);
        assert_eq!(songs[0].msds.len(), 2);
        assert!(songs[0].msds[0].is_none(), "dance-double has no MSD");
        let single = songs[0].msds[1].expect("dance-single MSD");
        assert!(single.is_finite() && single > 0.0, "{single}");
        assert_eq!(
            songlist_msd_labels(&songs[0]),
            vec!["—".to_owned(), format!("{single:.2}")]
        );
        ensure_songlist_msds(&mut songs);
        assert_eq!(songs[0].msds[1], Some(single));
    }

    #[test]
    fn scan_pack_finds_one_song_per_folder() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("Love Fighter");
        fs::create_dir(&song).unwrap();
        fs::write(
            song.join("song.sm"),
            "#TITLE:Love Fighter;\n#ARTIST:Brandy;\n#NOTES:\n     dance-single:\n     :\n     Easy:\n     1:\n     0,0,0,0,0:\n0000\n;\n",
        )
        .unwrap();
        fs::write(song.join("ignore.png"), []).unwrap();
        let songs = scan_pack(dir.path()).unwrap();
        assert_eq!(songs.len(), 1);
        assert_eq!(songs[0].title, "Love Fighter");
        assert_eq!(songs[0].meters, vec![1]);
        assert_eq!(songs[0].folder, "Love Fighter");
    }

    #[test]
    fn missing_cdtitle_tag_uses_cdtitle_png_then_jpg() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("Song");
        fs::create_dir(&song).unwrap();
        fs::write(
            song.join("song.sm"),
            "#TITLE:Song;\n#ARTIST:A;\n#NOTES:\n     dance-single:\n     :\n     Easy:\n     1:\n     0,0,0,0,0:\n0000\n;\n",
        )
        .unwrap();
        fs::write(song.join("CDTITLE.JPG"), []).unwrap();
        let songs = scan_pack(dir.path()).unwrap();
        assert_eq!(
            songs[0].cdtitle_path.as_deref(),
            Some(song.join("CDTITLE.JPG").as_path())
        );

        fs::write(song.join("cdtitle.png"), []).unwrap();
        let songs = scan_pack(dir.path()).unwrap();
        assert_eq!(
            songs[0].cdtitle_path.as_deref(),
            Some(song.join("cdtitle.png").as_path())
        );
        assert_ne!(songs[0].banner_path.as_deref(), songs[0].cdtitle_path.as_deref());
    }

    #[test]
    fn explicit_cdtitle_is_not_replaced_by_a_guess() {
        let dir = tempfile::tempdir().unwrap();
        let song = dir.path().join("Song");
        fs::create_dir(&song).unwrap();
        fs::write(
            song.join("song.sm"),
            "#TITLE:Song;\n#ARTIST:A;\n#CDTITLE:missing.png;\n#NOTES:\n     dance-single:\n     :\n     Easy:\n     1:\n     0,0,0,0,0:\n0000\n;\n",
        )
        .unwrap();
        fs::write(song.join("cdtitle.png"), []).unwrap();
        let songs = scan_pack(dir.path()).unwrap();
        assert!(songs[0].cdtitle_path.is_none());
    }

    #[test]
    fn fill_samples_solid_and_gradient() {
        let solid = SongListFill::solid([10, 20, 30]);
        assert_eq!(solid.sample(0.5), [10, 20, 30]);
        let gradient = SongListFill {
            stops: vec![
                GradientStop {
                    t: 0.0,
                    color: [0, 0, 0],
                },
                GradientStop {
                    t: 1.0,
                    color: [100, 50, 0],
                },
            ],
            gradient: true,
            vertical: false,
        };
        assert_eq!(gradient.sample(0.0), [0, 0, 0]);
        assert_eq!(gradient.sample(1.0), [100, 50, 0]);
        assert_eq!(gradient.sample(0.5), [50, 25, 0]);
        let three = SongListFill {
            stops: vec![
                GradientStop {
                    t: 0.0,
                    color: [255, 0, 0],
                },
                GradientStop {
                    t: 0.5,
                    color: [0, 255, 0],
                },
                GradientStop {
                    t: 1.0,
                    color: [0, 0, 255],
                },
            ],
            gradient: true,
            vertical: false,
        };
        assert_eq!(three.sample(0.0), [255, 0, 0]);
        assert_eq!(three.sample(0.5), [0, 255, 0]);
        assert_eq!(three.sample(1.0), [0, 0, 255]);
        assert_eq!(three.sample(0.25), [128, 128, 0]);
    }

    #[test]
    fn card_overlay_alpha_maps_percent_and_tints_background() {
        let mut style = SongListStyle::default();
        assert_eq!(style.card_overlay_opacity, 50);
        assert_eq!(style.card_overlay_alpha(), 128);
        style.card_overlay_opacity = 0;
        assert_eq!(style.card_overlay_alpha(), 0);
        style.card_overlay_opacity = 100;
        assert_eq!(style.card_overlay_alpha(), 255);
        style.card_overlay_opacity = 50;
        assert_eq!(style.card_overlay_alpha(), 128);

        let mut image = RgbaImage::from_pixel(12, 12, Rgba([200, 200, 200, 255]));
        fill_rounded_rect(
            &mut image,
            0,
            0,
            12,
            12,
            0,
            &SongListFill::solid([0, 0, 0]),
            0,
        );
        assert_eq!(image.get_pixel(6, 6).0, [200, 200, 200, 255]);
        fill_rounded_rect(
            &mut image,
            0,
            0,
            12,
            12,
            0,
            &SongListFill::solid([0, 0, 0]),
            128,
        );
        let pixel = image.get_pixel(6, 6).0;
        assert!(
            pixel[0] < 120 && pixel[0] > 70,
            "overlay should darken the background {pixel:?}"
        );
    }

    #[test]
    fn card_overlay_gradient_blends_above_background() {
        let mut image = RgbaImage::from_pixel(20, 8, Rgba([255, 255, 255, 255]));
        fill_rounded_rect(
            &mut image,
            0,
            0,
            20,
            8,
            0,
            &SongListFill::solid([0, 0, 255]),
            255,
        );
        let overlay = SongListFill {
            stops: vec![
                GradientStop {
                    t: 0.0,
                    color: [255, 0, 0],
                },
                GradientStop {
                    t: 1.0,
                    color: [0, 255, 0],
                },
            ],
            gradient: true,
            vertical: false,
        };
        fill_rounded_rect(&mut image, 0, 0, 20, 8, 0, &overlay, 128);
        let left = image.get_pixel(0, 4).0;
        let right = image.get_pixel(19, 4).0;
        assert!(left[0] > left[1] && left[0] > 80, "left overlay {left:?}");
        assert!(
            right[1] > right[0] && right[1] > 80,
            "right overlay {right:?}"
        );
    }

    #[test]
    fn add_stop_inserts_sampled_color_and_remove_keeps_two() {
        let mut fill = SongListFill::solid([255, 0, 0]);
        fill.enable_gradient();
        assert_eq!(fill.stops.len(), 2);
        let expected = fill.sample(0.5);
        let index = fill.add_stop(0.5);
        assert_eq!(fill.stops.len(), 3);
        assert!((fill.stops[index].t - 0.5).abs() < f32::EPSILON);
        assert_eq!(fill.stops[index].color, expected);
        fill.remove_stop(index);
        assert_eq!(fill.stops.len(), 2);
        fill.remove_stop(0);
        assert_eq!(fill.stops.len(), 2);
    }

    #[test]
    fn default_style_matches_generator_screenshot() {
        let style = SongListStyle::default();
        assert_eq!(style.gap, 3);
        assert!(!style.card_bg.gradient);
        assert_eq!(style.card_bg.color(), [0, 0, 0]);
        assert!(style.card_overlay.gradient);
        assert!(!style.card_overlay.vertical);
        assert_eq!(style.card_overlay.stops.len(), 2);
        assert_eq!(style.card_overlay.stops[0].color, [0, 0, 0]);
        assert_eq!(style.card_overlay.stops[1].color, [0, 0, 0]);
        assert_eq!(style.card_overlay_opacity, 50);
        assert!(!style.card_border.gradient);
        assert_eq!(style.card_border.color(), [0x33, 0x33, 0x33]);
        assert_eq!(style.card_border_size, 1);
        assert_eq!(style.title.size, 14.0);
        assert_eq!(style.artist.size, 12.0);
        assert_eq!(style.difficulty.size, 11.0);
        assert!(style.title.shadow && style.artist.shadow && style.difficulty.shadow);
        assert_eq!(style.title.shadow_offset, 1);
        assert_eq!(style.title.shadow_color, [0, 0, 0]);
        assert!(style.title.font_path.is_none());
        assert_eq!(SongListSort::default(), SongListSort::None);
    }

    #[test]
    fn text_styles_keep_independent_sizes_and_colors() {
        let mut style = SongListStyle::default();
        style.title.size = 20.0;
        style.artist.size = 10.0;
        style.difficulty.size = 8.0;
        style.title.fill = SongListFill::solid([255, 0, 0]);
        style.artist.fill = SongListFill::solid([0, 255, 0]);
        style.difficulty.fill = SongListFill::solid([0, 0, 255]);
        style.artist.shadow = true;
        style.title.shadow = false;
        assert_eq!(style.title_size(), 20.0);
        assert_eq!(style.artist_size(), 10.0);
        assert_eq!(style.pill_size(), 8.0);
        assert_eq!(style.title.fill.color(), [255, 0, 0]);
        assert_eq!(style.artist.fill.color(), [0, 255, 0]);
        assert_eq!(style.difficulty.fill.color(), [0, 0, 255]);
        assert!(style.artist.shadow);
        assert!(!style.title.shadow);
    }

    #[test]
    fn title_text_keeps_cdtitle_slot_when_missing() {
        let inner_left = 8.0;
        let with_slot = card_text_left(inner_left);
        assert_eq!(
            with_slot,
            inner_left + BANNER_W as f32 + ITEM_GAP as f32 + CDTITLE_MAX as f32 + ITEM_GAP as f32
        );
        assert_eq!(
            with_slot - card_cdtitle_left(inner_left),
            CDTITLE_MAX as f32 + ITEM_GAP as f32
        );
    }

    #[test]
    fn stroke_rounded_rect_paints_horizontal_border_gradient() {
        let mut image = RgbaImage::from_pixel(24, 12, Rgba([0, 0, 0, 255]));
        let fill = SongListFill {
            stops: vec![
                GradientStop {
                    t: 0.0,
                    color: [255, 0, 0],
                },
                GradientStop {
                    t: 1.0,
                    color: [0, 0, 255],
                },
            ],
            gradient: true,
            vertical: false,
        };
        stroke_rounded_rect(&mut image, 0, 0, 24, 12, 0, &fill, 1);
        let left = image.get_pixel(0, 6).0;
        let right = image.get_pixel(23, 6).0;
        let inner = image.get_pixel(12, 6).0;
        assert!(left[0] > 200 && left[2] < 40, "left border {left:?}");
        assert!(right[2] > 200 && right[0] < 40, "right border {right:?}");
        assert_eq!(inner, [0, 0, 0, 255]);
    }

    #[test]
    fn card_background_stays_inside_border_and_rounded_corners() {
        let mut image = RgbaImage::from_pixel(40, 24, Rgba([0x11, 0x11, 0x11, 255]));
        let banner = RgbaImage::from_pixel(40, 24, Rgba([255, 0, 0, 255]));
        let border = 4;
        paint_card_background(&mut image, 0, 0, 40, 24, &banner, border);
        stroke_rounded_rect(
            &mut image,
            0,
            0,
            40,
            24,
            CARD_RADIUS,
            &SongListFill::solid([0, 255, 0]),
            border,
        );
        assert_eq!(&image.get_pixel(0, 0).0[..3], &[0x11, 0x11, 0x11]);
        let edge = image.get_pixel(2, 12).0;
        assert!(edge[1] > 200 && edge[0] < 40, "border {edge:?}");
        let inner = image.get_pixel(20, 12).0;
        assert!(inner[0] > 60 && inner[1] < 40, "inner {inner:?}");
    }

    #[test]
    fn render_songlist_writes_pack_width_when_fonts_exist() {
        let songs = vec![SongListEntry {
            title: "Love Fighter!!".to_owned(),
            artist: "Brandy".to_owned(),
            folder: "Love Fighter".to_owned(),
            meters: vec![1, 8],
            msds: vec![Some(4.25), None],
            msds_ready: true,
            simfile: None,
            banner_path: None,
            cdtitle_path: None,
        }];
        match render_songlist(&songs, &SongListStyle::default(), false) {
            Ok(image) => {
                assert_eq!(image.width(), LIST_WIDTH);
                assert!(image.height() > BANNER_H);
                let dir = tempfile::tempdir().unwrap();
                let path = dir.path().join("songlist.png");
                save_songlist_image(&image, &path).unwrap();
                assert!(path.is_file());
            }
            Err(error) => assert!(error.contains("font"), "unexpected render error: {error}"),
        }
    }

    #[test]
    fn save_songlist_image_uses_jpeg_when_taller_than_4000() {
        let image = RgbaImage::from_pixel(8, 4001, Rgba([16, 24, 32, 255]));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("songlist.png");
        save_songlist_image(&image, &path).unwrap();
        let bytes = fs::read(&path).unwrap();
        assert_eq!(&bytes[..2], &[0xFF, 0xD8]);
    }

    #[test]
    fn html_zip_packs_the_page_stylesheet_and_graphics() {
        use std::io::Read;
        let dir = tempfile::tempdir().unwrap();
        let banner = dir.path().join("bn.png");
        RgbaImage::from_pixel(4, 2, Rgba([10, 20, 30, 255]))
            .save(&banner)
            .unwrap();
        let font = dir.path().join("title.ttf");
        fs::write(&font, b"not-a-real-font").unwrap();
        let mut style = SongListStyle::default();
        style.title.font_path = Some(font);
        let songs = vec![SongListEntry {
            title: "Ageha <Ryu>".to_owned(),
            artist: "Ryu* &".to_owned(),
            folder: "Ageha".to_owned(),
            meters: vec![1, 11],
            msds: vec![Some(12.5), None],
            msds_ready: true,
            simfile: None,
            banner_path: Some(banner),
            cdtitle_path: None,
        }];
        let zip_path = dir.path().join("songlist.zip");
        save_songlist_html(&songs, &style, true, &zip_path).unwrap();
        let file = fs::File::open(&zip_path).unwrap();
        let mut archive = zip::ZipArchive::new(file).unwrap();
        let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
        assert!(names.iter().any(|name| name == "index.html"));
        assert!(names.iter().any(|name| name == "style.css"));
        assert!(names.iter().any(|name| name == "images/banner-000.png"));
        assert!(names.iter().any(|name| name == "fonts/title.ttf"));
        let mut html = String::new();
        archive
            .by_name("index.html")
            .unwrap()
            .read_to_string(&mut html)
            .unwrap();
        assert!(html.contains("Ageha &lt;Ryu&gt;"));
        assert!(html.contains("Ryu* &amp;"));
        assert!(html.contains(">1<"));
        assert!(html.contains(">11<"));
        assert!(html.contains("12.50"));
        assert!(html.contains("class=\"pill msd\"><span>—<"));
        assert!(html.contains("images/banner-000.png"));
        assert!(html.contains("style.css"));
        let mut css = String::new();
        archive
            .by_name("style.css")
            .unwrap()
            .read_to_string(&mut css)
            .unwrap();
        assert!(css.contains("font-size: 14px"));
        assert!(css.contains("fonts/title.ttf"));
        assert!(css.contains("songlist-title"));
    }
}
