//! Litor desktop — BUILD workspace prototype.

// Keep the console window off on Windows release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() -> eframe::Result {
    // The app's log and the crash hook, before anything can panic. Local
    // files only (`logs.rs`); nothing is sent anywhere.
    litor_desktop::logs::init();
    // A `litor://` address the app was launched with, and — on the Mac — the
    // ones the system sends it as Apple Events, while it runs or as it
    // starts. Either way they wait in the inbox for the first frame; none is
    // read here. See `links.rs`.
    let launch = litor_desktop::links::launch_link(std::env::args().skip(1));
    {
        use litor_desktop::links::SingleInstance;
        // No second-process hand-over yet (`links::SingleInstance`): every
        // launch is its own Litor, which is also right on the Mac.
        if litor_desktop::links::EveryLaunchIsPrimary.claim(launch.as_deref()) == litor_desktop::links::Claim::Forwarded {
            return Ok(());
        }
    }
    if let Some(link) = launch {
        litor_desktop::links::Inbox::global().push(link);
    }
    #[cfg(target_os = "macos")]
    litor_desktop::macos::url::install();
    let viewport = egui::ViewportBuilder::default()
        .with_inner_size([1440.0, 900.0])
        .with_min_inner_size([900.0, 600.0])
        .with_resizable(true)
        .with_title("Litor");
    #[cfg(target_os = "macos")]
    // Keep the native traffic lights while letting the designed app header
    // occupy the titlebar area, instead of stacking two titlebars.
    let viewport = viewport
        .with_fullsize_content_view(true)
        .with_titlebar_shown(false)
        .with_title_shown(false)
        .with_titlebar_buttons_shown(true);
    // Elsewhere there are no traffic lights to borrow: the window has no
    // system frame at all, and Litor draws the caption buttons, the resize
    // edges and the hairline itself (`app::window_frame`). On Windows
    // egui-winit asks DWM for the drop shadow of an undecorated window
    // whenever decorations are off and the window is not full screen.
    #[cfg(not(target_os = "macos"))]
    let viewport = viewport.with_decorations(false);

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
