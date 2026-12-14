// SPDX-License-Identifier: GPL-3.0-or-later
#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

fn main() -> eframe::Result<()> {
    let mut viewport = eframe::egui::ViewportBuilder::default()
        .with_title(ddream_plus::PROGRAM_TITLE)
        .with_inner_size(ddream_plus::app::EditorApp::saved_window_inner_size())
        .with_min_inner_size(ddream_plus::app::MIN_WINDOW_INNER_SIZE)
        .with_icon(ddream_plus::logo::window_icon())
        .with_drag_and_drop(true);
    if let Some(position) = ddream_plus::app::EditorApp::saved_window_outer_position() {
        viewport = viewport.with_position(position);
    }
    if ddream_plus::app::EditorApp::saved_window_maximized() {
        viewport = viewport.with_maximized(true);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    eframe::run_native(
        ddream_plus::PROGRAM_TITLE,
        options,
        Box::new(|cc| Ok(Box::new(ddream_plus::app::EditorApp::new(cc)))),
    )
}
