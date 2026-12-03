//! The whole app in a kittest harness, for the tests that need the shell
//! rather than one panel: `small_window.rs` and `accessibility_ui.rs`.
//!
//! The app is built over a wgpu device with no surface, as
//! `examples/screens.rs` builds it, so these tests skip themselves where
//! there is no adapter. They do not need the LDraw library: without one the
//! app runs on its procedural parts and the sample is the tower, and the
//! shell around it is the same.

#![allow(dead_code)]

use std::sync::Once;
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::NodeT;
use litor_desktop::app::LitorApp;

/// The smallest window, `with_min_inner_size` in `main.rs`.
pub const SMALLEST: egui::Vec2 = egui::vec2(900.0, 600.0);

/// Point the app's preferences, recents and recovery files at an empty
/// folder, and its language at English, before any app exists.
///
/// The app reads and writes them under the home folder, and a test must
/// touch neither the real ones nor see them: the first launch is the one
/// tested. Every test in a binary calls this first, through [`app`].
pub fn isolate() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let name = std::env::current_exe()
            .ok()
            .and_then(|p| p.file_stem().map(|s| s.to_string_lossy().into_owned()))
            .unwrap_or_default();
        let home = std::env::temp_dir().join(format!("litor-ui-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home).expect("a temporary home");
        // SAFETY: inside `call_once`, which every test of this binary goes
        // through before it builds an app, so no thread of ours is reading
        // the environment yet.
        unsafe {
            std::env::set_var("HOME", &home);
            std::env::set_var("USERPROFILE", &home);
            std::env::set_var("APPDATA", &home);
            std::env::set_var("LOCALAPPDATA", &home);
            std::env::set_var("XDG_CONFIG_HOME", &home);
            std::env::set_var("XDG_DATA_HOME", &home);
            std::env::remove_var("LITOR_LANG");
            // No test asks a real BrickLink proxy which colours a part has.
            std::env::set_var("LITOR_BRICKLINK_URL", "off");
        }
        litor_desktop::i18n::pin_system(litor_desktop::i18n::Lang::En);
        litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    });
}

fn render_state() -> Option<egui_wgpu::RenderState> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
    let format = wgpu::TextureFormat::Rgba8UnormSrgb;
    let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
    Some(egui_wgpu::RenderState {
        available_adapters: vec![adapter.clone()],
        adapter,
        instance,
        device,
        queue,
        target_format: format,
        renderer: std::sync::Arc::new(egui::mutex::RwLock::new(renderer)),
    })
}

/// The app in a `size` window, its part library read and its welcome tour
/// put away, on Home as a first launch opens — or `None` without a GPU.
pub fn app(size: egui::Vec2) -> Option<Harness<'static, LitorApp>> {
    app_stepping(size, 1.0 / 4.0)
}

/// The same, each frame `step_dt` seconds after the last: short enough,
/// and two clicks a frame apart are a double click.
#[allow(dead_code)]
pub fn app_stepping(size: egui::Vec2, step_dt: f32) -> Option<Harness<'static, LitorApp>> {
    app_prepared(size, step_dt, |_| {})
}

/// The same, with `prepare` given the app before its first frame: to swap in
/// a token store that counts, say.
#[allow(dead_code)]
pub fn app_prepared(
    size: egui::Vec2,
    step_dt: f32,
    prepare: impl FnOnce(&mut LitorApp) + 'static,
) -> Option<Harness<'static, LitorApp>> {
    isolate();
    let Some(state) = render_state() else {
        eprintln!("no wgpu adapter here — skipping");
        return None;
    };
    let mut harness = Harness::builder()
        .with_size(size)
        .with_step_dt(step_dt)
        .with_context_setup(litor_desktop::theme::apply)
        .build_eframe(move |_| {
            let mut app = LitorApp::with_render_state(&state);
            prepare(&mut app);
            app
        });
    let start = Instant::now();
    while !harness.state().headless_catalog_ready() {
        assert!(start.elapsed() < Duration::from_secs(180), "the part library did not load");
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    harness.state_mut().headless_skip_tips();
    settle(&mut harness);
    Some(harness)
}

/// Frames enough for the layout to settle. Not `run()`: the viewport asks
/// for the next frame while thumbnails are drawn, so it never goes idle.
/// Then the harness's own check that every control has a name.
pub fn settle(harness: &mut Harness<'_, LitorApp>) {
    harness.run_steps(8);
    harness.check_accessibility();
}

/// One widget a person or a screen reader can find: its role, name and box.
#[derive(Debug, Clone)]
pub struct Widget {
    pub role: egui::accesskit::Role,
    pub label: String,
    pub rect: egui::Rect,
    pub description: Option<String>,
    pub selected: Option<bool>,
    pub focused: bool,
}

/// Every visible widget with a name, or that takes input.
pub fn widgets(harness: &Harness<'_, LitorApp>) -> Vec<Widget> {
    harness
        .root()
        .children_recursive()
        .filter_map(|node| {
            let n = node.accesskit_node();
            let b = n.bounding_box()?;
            if n.is_hidden() {
                return None;
            }
            let label = n.label().unwrap_or_default();
            if label.trim().is_empty() && !egui::accessibility::is_input(n.role()) {
                return None;
            }
            Some(Widget {
                role: n.role(),
                label,
                rect: egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32)),
                description: n.description(),
                selected: n.is_selected(),
                focused: n.is_focused(),
            })
        })
        .collect()
}

/// The widget named `label`, failing the test with what there is instead.
#[track_caller]
pub fn find<'a>(all: &'a [Widget], label: &str, place: &str) -> &'a Widget {
    all.iter().find(|w| w.label == label).unwrap_or_else(|| {
        let names: Vec<&str> = all.iter().map(|w| w.label.as_str()).collect();
        panic!("{place}: no {label:?} — there is {names:?}")
    })
}
