// SPDX-License-Identifier: GPL-3.0-or-later

//! DDReam Plus lockup. The layered masters live in `assets/logo/`.
//! The PNGs beside them are what the window icon and the egui textures use.

use std::sync::Arc;

use eframe::egui::{self, ColorImage, TextureHandle, TextureOptions};

const FULL_COLOR_PNG: &[u8] = include_bytes!("../assets/logo/logo-full-color.png");
const SQUARE_COLOR_PNG: &[u8] = include_bytes!("../assets/logo/logo-square-color.png");

/// How long the centered save/open mark stays up, including its fades.
pub const FLASH_FADE_IN: f32 = 0.12;
pub const FLASH_HOLD: f32 = 0.70;
pub const FLASH_FADE_OUT: f32 = 0.38;

pub fn flash_duration() -> f32 {
    FLASH_FADE_IN + FLASH_HOLD + FLASH_FADE_OUT
}

/// 0 at the start, 1 through the hold, 0 again at the end.
pub fn flash_alpha(elapsed: f32) -> f32 {
    if elapsed < 0.0 || elapsed >= flash_duration() {
        0.0
    } else if elapsed < FLASH_FADE_IN {
        elapsed / FLASH_FADE_IN
    } else if elapsed < FLASH_FADE_IN + FLASH_HOLD {
        1.0
    } else {
        ((flash_duration() - elapsed) / FLASH_FADE_OUT).clamp(0.0, 1.0)
    }
}

/// Square program icon, RGBA, unmultiplied alpha.
pub fn window_icon() -> Arc<egui::IconData> {
    let image = decode_png(SQUARE_COLOR_PNG);
    Arc::new(egui::IconData {
        rgba: image.as_raw().to_vec(),
        width: image.width(),
        height: image.height(),
    })
}

#[derive(Clone)]
pub struct LogoImages {
    pub full_color: TextureHandle,
    pub square_color: TextureHandle,
}

impl LogoImages {
    pub fn load(ctx: &egui::Context) -> Self {
        Self {
            full_color: load_texture(ctx, "ddream-logo-full-color", FULL_COLOR_PNG),
            square_color: load_texture(ctx, "ddream-logo-square-color", SQUARE_COLOR_PNG),
        }
    }
}

fn load_texture(ctx: &egui::Context, name: &str, bytes: &[u8]) -> TextureHandle {
    let image = decode_png(bytes);
    let size = [image.width() as usize, image.height() as usize];
    ctx.load_texture(
        name,
        ColorImage::from_rgba_unmultiplied(size, image.as_raw()),
        TextureOptions::LINEAR,
    )
}

fn decode_png(bytes: &[u8]) -> image::RgbaImage {
    image::load_from_memory(bytes)
        .expect("embedded logo png")
        .to_rgba8()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flash_fades_in_holds_and_fades_out() {
        assert_eq!(flash_alpha(-0.1), 0.0);
        assert!(flash_alpha(0.0) < 0.01);
        assert!((flash_alpha(FLASH_FADE_IN * 0.5) - 0.5).abs() < 0.01);
        assert_eq!(flash_alpha(FLASH_FADE_IN + FLASH_HOLD * 0.5), 1.0);
        assert!(flash_alpha(flash_duration() - 0.01) < 0.1);
        assert_eq!(flash_alpha(flash_duration()), 0.0);
    }

    #[test]
    fn window_icon_is_a_square_rgba_image() {
        let icon = window_icon();
        assert!(icon.width >= 256);
        assert_eq!(icon.width, icon.height);
        assert_eq!(icon.rgba.len(), (icon.width * icon.height * 4) as usize);
    }
}
