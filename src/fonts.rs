// SPDX-License-Identifier: GPL-3.0-or-later

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use ab_glyph::{Font, FontVec, ScaleFont};
use eframe::egui::{self, FontData, FontDefinitions, FontFamily};

pub const SONGLIST_TITLE_FONT: &str = "songlist-title";
pub const SONGLIST_ARTIST_FONT: &str = "songlist-artist";
pub const SONGLIST_DIFFICULTY_FONT: &str = "songlist-difficulty";
pub const PROGRAM_FONT: &str = "program-ui";
/// Heavier face used for bold text in the manual.
pub const MANUAL_BOLD_FONT: &str = "manual-bold";

#[derive(Clone, Debug)]
pub struct SystemFont {
    pub label: String,
    pub path: PathBuf,
    pub index: u32,
}

pub struct NamedFontSpec<'a> {
    pub name: &'a str,
    pub path: &'a Path,
    pub index: u32,
}

pub fn install_ui_fonts(ctx: &egui::Context) {
    apply_font_definitions(ctx, Vec::new());
}

pub fn install_named_fonts(ctx: &egui::Context, specs: &[NamedFontSpec<'_>]) -> Vec<String> {
    let mut loaded = Vec::new();
    let mut failed = Vec::new();
    for spec in specs {
        match load_font_data(spec.path, spec.index) {
            Some(data) => loaded.push((spec.name.to_owned(), data)),
            None => failed.push(spec.name.to_owned()),
        }
    }
    apply_font_definitions(ctx, loaded);
    failed
}

pub fn named_family_ready(ctx: &egui::Context, name: &str) -> bool {
    let family = FontFamily::Name(name.into());
    ctx.fonts(|fonts| fonts.families().iter().any(|item| item == &family))
}

fn load_font_data(path: &Path, index: u32) -> Option<FontData> {
    font_data_from_bytes(fs::read(path).ok()?, index)
}

fn font_data_from_bytes(bytes: Vec<u8>, index: u32) -> Option<FontData> {
    let font = FontVec::try_from_vec_and_index(bytes.clone(), index).ok()?;
    font.units_per_em()?;
    let mut data = FontData::from_owned(bytes);
    data.index = index;
    Some(data)
}

pub fn font_candidates(bold: bool) -> Vec<(PathBuf, u32)> {
    let mut fonts = cjk_font_candidates(bold);
    fonts.extend(latin_font_candidates(bold));
    fonts
}

pub fn list_system_fonts() -> Vec<SystemFont> {
    let mut fonts = Vec::new();
    let mut seen = BTreeSet::new();
    for dir in font_dirs() {
        let Ok(entries) = fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let ext = path
                .extension()
                .and_then(|ext| ext.to_str())
                .unwrap_or_default();
            if !(ext.eq_ignore_ascii_case("ttf")
                || ext.eq_ignore_ascii_case("otf")
                || ext.eq_ignore_ascii_case("ttc"))
            {
                continue;
            }
            let label = path
                .file_stem()
                .map(|stem| stem.to_string_lossy().into_owned())
                .unwrap_or(name);
            let key = label.to_ascii_lowercase();
            if seen.insert(key) {
                fonts.push(SystemFont {
                    label,
                    path,
                    index: 0,
                });
            }
        }
    }
    fonts.sort_by(|left, right| {
        left.label
            .to_ascii_lowercase()
            .cmp(&right.label.to_ascii_lowercase())
    });
    fonts
}

fn apply_font_definitions(ctx: &egui::Context, named: Vec<(String, FontData)>) {
    let mut fonts = FontDefinitions::default();
    // After the built-in emoji faces, before CJK, so a missing emoji is not
    // drawn as the CJK replacement box.
    if let Some((name, data)) = load_emoji_font_data() {
        fonts.font_data.insert(name.clone(), Arc::new(data));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            if let Some(list) = fonts.families.get_mut(&family) {
                list.push(name.clone());
            }
        }
    }
    if let Some((name, data)) = load_cjk_font_data() {
        fonts.font_data.insert(name.clone(), Arc::new(data));
        if let Some(family) = fonts.families.get_mut(&FontFamily::Proportional) {
            family.push(name.clone());
        }
        if let Some(family) = fonts.families.get_mut(&FontFamily::Monospace) {
            family.push(name);
        }
    }
    for (name, data) in named {
        fonts.font_data.insert(name.clone(), Arc::new(data));
        let family = named_family_with_system_fallback(&name, &fonts);
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    if let Some((name, data)) = load_manual_bold_font() {
        fonts.font_data.insert(name.clone(), Arc::new(data));
        let family = named_family_with_system_fallback(&name, &fonts);
        fonts.families.insert(FontFamily::Name(name.into()), family);
    }
    ctx.set_fonts(fonts);
}

fn load_manual_bold_font() -> Option<(String, FontData)> {
    for (path, index) in latin_font_candidates(true) {
        if let Some(data) = load_font_data(&path, index) {
            return Some((MANUAL_BOLD_FONT.to_owned(), data));
        }
    }
    None
}

/// The chosen face first, then the system proportional stack. A missing glyph
/// such as the menu submenu arrow (`⏵`) is drawn from the system font instead
/// of a replacement box.
fn named_family_with_system_fallback(name: &str, fonts: &FontDefinitions) -> Vec<String> {
    let mut family = vec![name.to_owned()];
    if let Some(proportional) = fonts.families.get(&FontFamily::Proportional) {
        for fallback in proportional {
            if !family.iter().any(|existing| existing == fallback) {
                family.push(fallback.clone());
            }
        }
    }
    family
}

fn load_emoji_font_data() -> Option<(String, FontData)> {
    for (path, index) in emoji_font_candidates() {
        let Some(mut data) = load_font_data(&path, index) else {
            continue;
        };
        if !font_has_emoji_outline(&data) {
            continue;
        }
        // Segoe UI Emoji is drawn larger than the UI face. Match the built-in
        // Noto Emoji shrink so a comment line stays one row.
        data.tweak.scale = 0.81;
        return Some(("emoji".to_owned(), data));
    }
    None
}

fn font_has_emoji_outline(data: &FontData) -> bool {
    let Ok(font) = FontVec::try_from_vec_and_index(data.font.as_ref().to_vec(), data.index) else {
        return false;
    };
    let id = font.glyph_id('😀');
    if id.0 == 0 {
        return false;
    }
    font.outline_glyph(id.with_scale(64.0)).is_some()
}

fn emoji_font_candidates() -> Vec<(PathBuf, u32)> {
    // Outline emoji first. Color-only faces (CBDT/COLR without glyf) are skipped
    // later because egui draws glyph outlines.
    let files = [
        "seguiemj.ttf",
        "seguisym.ttf",
        "NotoEmoji-Regular.ttf",
        "NotoEmoji-VariableFont_wght.ttf",
        "NotoColorEmoji.ttf",
        "NotoSansSymbols2-Regular.ttf",
    ];
    font_dirs()
        .into_iter()
        .flat_map(|dir| files.iter().map(move |file| (dir.join(file), 0)))
        .collect()
}

fn load_cjk_font_data() -> Option<(String, FontData)> {
    for (path, index) in cjk_font_candidates(false) {
        if let Some(mut data) = load_font_data(&path, index) {
            align_cjk_baseline(&mut data);
            return Some(("cjk".to_owned(), data));
        }
    }
    None
}

/// Shift the CJK fallback so its baseline matches the primary UI font.
///
/// egui centers the extra line box of a fallback font inside the primary
/// font's line. CJK faces are taller than Ubuntu, so that centering lifts
/// Japanese glyphs above Latin ones in the same field.
fn align_cjk_baseline(cjk: &mut FontData) {
    let Some(factor) = cjk_baseline_offset_factor(cjk) else {
        return;
    };
    cjk.tweak.baseline_offset_factor = factor;
}

fn cjk_baseline_offset_factor(cjk: &FontData) -> Option<f32> {
    let fonts = FontDefinitions::default();
    let primary_name = fonts.families.get(&FontFamily::Proportional)?.first()?;
    let primary = fonts.font_data.get(primary_name)?;
    let size = 64.0;
    let (primary_ascent, primary_height) = font_row_metrics(primary, size)?;
    let (cjk_ascent, cjk_height) = font_row_metrics(cjk, size)?;
    let centered_baseline = cjk_ascent + 0.5 * (primary_height - cjk_height);
    Some((primary_ascent - centered_baseline) / size)
}

/// Ascent and row height at `size` points, using epaint's font scaling.
fn font_row_metrics(data: &FontData, size: f32) -> Option<(f32, f32)> {
    let font = FontVec::try_from_vec_and_index(data.font.as_ref().to_vec(), data.index).ok()?;
    let units_per_em = font.units_per_em()?;
    let scale = size * font.height_unscaled() / units_per_em;
    let scaled = font.as_scaled(scale);
    let ascent = scaled.ascent();
    let height = ascent - scaled.descent() + scaled.line_gap();
    Some((ascent, height))
}

fn cjk_font_candidates(bold: bool) -> Vec<(PathBuf, u32)> {
    let files = if bold {
        [
            "YuGothB.ttc",
            "meiryob.ttc",
            "msgothic.ttc",
            "NotoSansCJK-Bold.ttc",
            "NotoSansCJKjp-Bold.otf",
        ]
    } else {
        [
            "YuGothR.ttc",
            "meiryo.ttc",
            "msgothic.ttc",
            "NotoSansCJK-Regular.ttc",
            "NotoSansCJKjp-Regular.otf",
        ]
    };
    font_dirs()
        .into_iter()
        .flat_map(|dir| files.iter().map(move |file| (dir.join(file), 0)))
        .collect()
}

fn latin_font_candidates(bold: bool) -> Vec<(PathBuf, u32)> {
    let files = if bold {
        [
            "arialbd.ttf",
            "segoeuib.ttf",
            "DejaVuSans-Bold.ttf",
            "LiberationSans-Bold.ttf",
            "NotoSans-Bold.ttf",
        ]
    } else {
        [
            "arial.ttf",
            "segoeui.ttf",
            "DejaVuSans.ttf",
            "LiberationSans-Regular.ttf",
            "NotoSans-Regular.ttf",
        ]
    };
    font_dirs()
        .into_iter()
        .flat_map(|dir| files.iter().map(move |file| (dir.join(file), 0)))
        .collect()
}

fn font_dirs() -> [PathBuf; 8] {
    [
        PathBuf::from(r"C:\Windows\Fonts"),
        PathBuf::from("/mnt/c/Windows/Fonts"),
        PathBuf::from("/usr/share/fonts/truetype/dejavu"),
        PathBuf::from("/usr/share/fonts/truetype/liberation"),
        PathBuf::from("/usr/share/fonts/truetype/noto"),
        PathBuf::from("/usr/share/fonts/opentype/noto"),
        PathBuf::from("/usr/share/fonts/noto-cjk"),
        PathBuf::from("/usr/share/fonts/truetype/droid"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_glyphs_share_the_latin_baseline() {
        let Some((_, data)) = load_cjk_font_data() else {
            return;
        };
        assert!(
            data.tweak.baseline_offset_factor > 0.0,
            "CJK fallback should be shifted down onto the Latin baseline"
        );
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert("cjk".to_owned(), Arc::new(data));
        fonts
            .families
            .get_mut(&FontFamily::Proportional)
            .unwrap()
            .push("cjk".to_owned());
        let fonts = eframe::egui::epaint::text::Fonts::new(1.0, 4096, fonts);
        for size in [13.0, 16.0, 22.0] {
            let galley = fonts.layout(
                "A藤あT".into(),
                eframe::egui::FontId::proportional(size),
                eframe::egui::Color32::WHITE,
                f32::INFINITY,
            );
            let glyphs = &galley.rows[0].glyphs;
            let latin = glyphs.iter().find(|glyph| glyph.chr == 'A').unwrap();
            for glyph in glyphs.iter().filter(|glyph| !glyph.chr.is_ascii()) {
                let delta = (glyph.pos.y - latin.pos.y).abs();
                assert!(
                    delta <= 1.0,
                    "size {size}: {:?} baseline {} vs Latin {}",
                    glyph.chr,
                    glyph.pos.y,
                    latin.pos.y
                );
            }
        }
    }

    #[test]
    fn emoji_fallback_draws_emoji_instead_of_a_box() {
        let Some((name, data)) = load_emoji_font_data() else {
            return;
        };
        let mut fonts = FontDefinitions::default();
        fonts.font_data.insert(name.clone(), Arc::new(data));
        for family in [FontFamily::Proportional, FontFamily::Monospace] {
            fonts.families.get_mut(&family).unwrap().push(name.clone());
        }
        let fonts = eframe::egui::epaint::text::Fonts::new(1.0, 4096, fonts);
        let galley = fonts.layout(
            "Hi 😀 🎉 すごい".into(),
            eframe::egui::FontId::proportional(16.0),
            eframe::egui::Color32::WHITE,
            f32::INFINITY,
        );
        let chars: Vec<char> = galley
            .rows
            .iter()
            .flat_map(|row| row.glyphs.iter().map(|glyph| glyph.chr))
            .collect();
        assert!(chars.contains(&'😀'), "{chars:?}");
        assert!(chars.contains(&'🎉'), "{chars:?}");
        assert!(!chars.contains(&'◻'), "{chars:?}");
    }

    #[test]
    fn cjk_font_candidates_include_yu_gothic() {
        let fonts = cjk_font_candidates(false);
        assert!(fonts.iter().any(|(path, _)| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.eq_ignore_ascii_case("YuGothR.ttc"))
        }));
    }

    #[test]
    fn a_named_face_draws_the_submenu_arrow_from_the_system_font() {
        let mut fonts = FontDefinitions::default();
        let ubuntu = fonts
            .font_data
            .get("Ubuntu-Light")
            .cloned()
            .expect("built-in font");
        fonts.font_data.insert("program-ui".to_owned(), ubuntu);
        let family = named_family_with_system_fallback("program-ui", &fonts);
        assert_eq!(family[0], "program-ui");
        assert!(
            family.iter().any(|name| name == "Ubuntu-Light"),
            "{family:?}"
        );
        assert!(
            family.iter().any(|name| name == "emoji-icon-font"),
            "{family:?}"
        );
        fonts
            .families
            .insert(FontFamily::Name("program-ui".into()), family);
        let fonts = eframe::egui::epaint::text::Fonts::new(1.0, 4096, fonts);
        let galley = fonts.layout(
            "⏵".into(),
            eframe::egui::FontId::new(14.0, eframe::egui::FontFamily::Name("program-ui".into())),
            eframe::egui::Color32::WHITE,
            f32::INFINITY,
        );
        let chars: Vec<char> = galley
            .rows
            .iter()
            .flat_map(|row| row.glyphs.iter().map(|glyph| glyph.chr))
            .collect();
        assert!(chars.contains(&'⏵'), "{chars:?}");
        assert!(!chars.contains(&'◻'), "{chars:?}");
    }

    #[test]
    fn manual_bold_face_is_installed_when_a_bold_file_exists() {
        if load_manual_bold_font().is_none() {
            return;
        }
        let ctx = egui::Context::default();
        install_ui_fonts(&ctx);
        let mut input = egui::RawInput::default();
        input.screen_rect = Some(egui::Rect::from_min_size(
            egui::Pos2::ZERO,
            egui::vec2(320.0, 240.0),
        ));
        let _ = ctx.run(input, |_| {});
        assert!(named_family_ready(&ctx, MANUAL_BOLD_FONT));
    }

    #[test]
    fn font_data_from_bytes_rejects_empty_or_invalid_files() {
        assert!(font_data_from_bytes(Vec::new(), 0).is_none());
        assert!(font_data_from_bytes(b"not a font".to_vec(), 0).is_none());
    }
}
