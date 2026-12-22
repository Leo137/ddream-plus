//! Lays out the settings windows headlessly on a small screen and checks that
//! nothing runs past their right edge. Set `DDREAM_SETTINGS_SHOTS` to a folder
//! to also write a PNG of every page.

use std::collections::HashMap;

use eframe::egui;
use eframe::App as _;

use super::*;

#[derive(Clone, Copy, Debug)]
enum Page {
    Options(OptionsPane),
    Appearance(AppearanceSection),
    Hotkeys(HotkeyGroup),
}

impl Page {
    fn all() -> Vec<Self> {
        let mut pages: Vec<Self> = OptionsPane::ALL.iter().map(|pane| Self::Options(*pane)).collect();
        pages.extend(AppearanceSection::ALL.iter().map(|section| Self::Appearance(*section)));
        pages.extend(HotkeyGroup::ALL.iter().map(|group| Self::Hotkeys(*group)));
        pages
    }

    fn name(self) -> String {
        match self {
            Self::Options(pane) => format!("options-{}", pane.label()),
            Self::Appearance(section) => format!("appearance-{}", section.label()),
            Self::Hotkeys(group) => format!("hotkeys-{}", group.label()),
        }
        .replace(' ', "_")
    }

    fn window_id(self) -> egui::Id {
        match self {
            Self::Options(_) => egui::Id::new("options-window-grouped"),
            Self::Appearance(_) => egui::Id::new("Appearance"),
            Self::Hotkeys(_) => egui::Id::new("hotkeys-window-grouped"),
        }
    }

    fn open(self, app: &mut EditorApp) {
        app.show_options = false;
        app.show_appearance = false;
        app.show_hotkeys = false;
        match self {
            Self::Options(pane) => {
                app.show_options = true;
                app.options_pane = pane;
            }
            Self::Appearance(section) => {
                app.show_appearance = true;
                app.appearance_section = section;
            }
            Self::Hotkeys(group) => {
                app.show_hotkeys = true;
                app.hotkey_group = group;
            }
        }
    }
}

struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    fn new(width: usize, height: usize) -> Self {
        Self { width, height, pixels: vec![[0.0, 0.0, 0.0, 1.0]; width * height] }
    }

    fn sample(texture: &egui::ColorImage, uv: egui::Pos2) -> [f32; 4] {
        let [w, h] = texture.size;
        let x = (uv.x * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
        let y = (uv.y * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let get = |x: usize, y: usize| texture.pixels[y * w + x].to_array().map(|c| c as f32 / 255.0);
        let mut out = [0.0; 4];
        let (a, b, c, d) = (get(x0, y0), get(x1, y0), get(x0, y1), get(x1, y1));
        for i in 0..4 {
            out[i] = (a[i] * (1.0 - fx) + b[i] * fx) * (1.0 - fy) + (c[i] * (1.0 - fx) + d[i] * fx) * fy;
        }
        out
    }

    fn draw(&mut self, clip: egui::Rect, mesh: &egui::Mesh, texture: &egui::ColorImage) {
        for triangle in mesh.indices.chunks_exact(3) {
            let [a, b, c] = [0, 1, 2].map(|i| mesh.vertices[triangle[i] as usize]);
            let area = (b.pos - a.pos).x * (c.pos - a.pos).y - (b.pos - a.pos).y * (c.pos - a.pos).x;
            if area.abs() < 1e-6 {
                continue;
            }
            let left = a.pos.x.min(b.pos.x).min(c.pos.x).max(clip.left()).max(0.0).floor() as usize;
            let right = a.pos.x.max(b.pos.x).max(c.pos.x).min(clip.right()).min(self.width as f32).ceil() as usize;
            let top = a.pos.y.min(b.pos.y).min(c.pos.y).max(clip.top()).max(0.0).floor() as usize;
            let bottom = a.pos.y.max(b.pos.y).max(c.pos.y).min(clip.bottom()).min(self.height as f32).ceil() as usize;
            for y in top..bottom {
                for x in left..right {
                    let p = egui::pos2(x as f32 + 0.5, y as f32 + 0.5);
                    if !clip.contains(p) {
                        continue;
                    }
                    let edge = |u: egui::Pos2, v: egui::Pos2| ((v - u).x * (p - u).y - (v - u).y * (p - u).x) / area;
                    let (wa, wb, wc) = (edge(b.pos, c.pos), edge(c.pos, a.pos), edge(a.pos, b.pos));
                    if wa < -1e-4 || wb < -1e-4 || wc < -1e-4 {
                        continue;
                    }
                    let uv = egui::pos2(
                        a.uv.x * wa + b.uv.x * wb + c.uv.x * wc,
                        a.uv.y * wa + b.uv.y * wb + c.uv.y * wc,
                    );
                    let tex = Self::sample(texture, uv);
                    let color = [a.color, b.color, c.color].map(|color| color.to_array().map(|c| c as f32 / 255.0));
                    let dst = &mut self.pixels[y * self.width + x];
                    let mut src = [0.0; 4];
                    for i in 0..4 {
                        src[i] = (color[0][i] * wa + color[1][i] * wb + color[2][i] * wc) * tex[i];
                    }
                    for i in 0..4 {
                        dst[i] = src[i] + dst[i] * (1.0 - src[3]);
                    }
                }
            }
        }
    }

    fn save(&self, path: &std::path::Path) {
        let mut image = image::RgbaImage::new(self.width as u32, self.height as u32);
        for (index, pixel) in self.pixels.iter().enumerate() {
            let rgba = pixel.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
            image.put_pixel((index % self.width) as u32, (index / self.width) as u32, image::Rgba([rgba[0], rgba[1], rgba[2], 255]));
        }
        image.save(path).expect("write screenshot");
    }
}

fn apply_textures(textures: &mut HashMap<egui::TextureId, egui::ColorImage>, delta: &egui::TexturesDelta) {
    for (id, image_delta) in &delta.set {
        let image = match &image_delta.image {
            egui::ImageData::Color(image) => (**image).clone(),
            egui::ImageData::Font(font) => egui::ColorImage { size: font.size, pixels: font.srgba_pixels(None).collect() },
        };
        match image_delta.pos {
            None => {
                textures.insert(*id, image);
            }
            Some([x0, y0]) => {
                let target = textures.get_mut(id).expect("patched texture exists");
                for y in 0..image.size[1] {
                    for x in 0..image.size[0] {
                        target.pixels[(y0 + y) * target.size[0] + x0 + x] = image.pixels[y * image.size[0] + x];
                    }
                }
            }
        }
    }
}

/// Widgets of the window that end past its content edge, as `(left, top, right)`.
fn overflowing_widgets(ctx: &egui::Context, page: Page) -> (egui::Rect, Vec<egui::Rect>) {
    let window = ctx.memory(|memory| memory.area_rect(page.window_id())).expect("window shown");
    let layer = egui::LayerId::new(egui::Order::Foreground, page.window_id());
    let edge = window.right() - 6.0;
    let widgets = ctx.viewport(|viewport| {
        viewport
            .prev_pass
            .widgets
            .get_layer(layer)
            .filter(|widget| widget.rect.is_positive() && widget.rect.right() > edge + 0.5)
            .filter(|widget| widget.rect.width() < window.width() - 4.0)
            // The window's own resize strips and corner straddle its edge.
            .filter(|widget| widget.rect.left() < window.right() - 12.0)
            .map(|widget| widget.rect)
            .collect()
    });
    (window, widgets)
}

fn run_pages(screen: egui::Vec2) -> Vec<(String, egui::Rect, Vec<egui::Rect>)> {
    let ctx = egui::Context::default();
    let mut app = EditorApp::new(&eframe::CreationContext::_new_kittest(ctx.clone()));
    app.show_style_wizard = false;
    app.style_wizard_completed = true;
    app.editor_options.snap_list = SnapListSettings::default();
    let mut frame = eframe::Frame::_new_kittest();
    let shots = std::env::var_os("DDREAM_SETTINGS_SHOTS").map(std::path::PathBuf::from);
    let mut textures = HashMap::new();
    let mut found = Vec::new();
    for page in Page::all() {
        page.open(&mut app);
        let mut output = None;
        for _ in 0..6 {
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, screen)),
                ..Default::default()
            };
            let full = ctx.run(input, |ctx| app.update(ctx, &mut frame));
            apply_textures(&mut textures, &full.textures_delta);
            output = Some(full);
        }
        if let (Some(dir), Some(output)) = (&shots, output) {
            let mut canvas = Canvas::new(screen.x as usize, screen.y as usize);
            for primitive in ctx.tessellate(output.shapes, output.pixels_per_point) {
                if let egui::epaint::Primitive::Mesh(mesh) = &primitive.primitive {
                    if let Some(texture) = textures.get(&mesh.texture_id) {
                        canvas.draw(primitive.clip_rect, mesh, texture);
                    }
                }
            }
            std::fs::create_dir_all(dir).unwrap();
            canvas.save(&dir.join(format!("{}x{}-{}.png", screen.x, screen.y, page.name())));
        }
        let (window, widgets) = overflowing_widgets(&ctx, page);
        found.push((page.name(), window, widgets));
    }
    found
}

#[test]
fn settings_pages_fit_small_screens_without_overflow() {
    let mut problems = Vec::new();
    for screen in [egui::vec2(864.0, 869.0), egui::vec2(720.0, 480.0)] {
        for (name, window, widgets) in run_pages(screen) {
            if window.right() > screen.x + 0.5 || window.left() < -0.5 {
                problems.push(format!("{screen:?} {name}: window {window:?} is off screen"));
            }
            if !widgets.is_empty() {
                problems.push(format!("{screen:?} {name}: window {window:?}, past the edge: {widgets:?}"));
            }
        }
    }
    assert!(problems.is_empty(), "{}", problems.join("\n"));
}
