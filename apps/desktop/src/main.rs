//! Litor desktop — BUILD workspace prototype.

// Keep the console window off on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 600.0])
        .with_title("Litor");
    #[cfg(target_os = "macos")]
    {
        // Keep the native traffic lights while letting the designed app header
        // occupy the titlebar area, instead of stacking two titlebars.
        viewport = viewport
            .with_fullsize_content_view(true)
            .with_titlebar_shown(false)
            .with_title_shown(false)
            .with_titlebar_buttons_shown(true);
    }

    let options = eframe::NativeOptions {
        viewport,
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };

    eframe::run_native(
        "Litor",
        options,
        Box::new(|cc| {
            litor_desktop::theme::apply(&cc.egui_ctx);
            Ok(Box::new(litor_desktop::app::LitorApp::new(cc)))
        }),
    )
}
