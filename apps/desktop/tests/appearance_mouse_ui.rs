//! Preferences, General, Appearance and Preferences, Controls, drawn at the
//! size of a window and pressed by name, and then in the whole app: the
//! theme turns light, and the mouse scheme moves the camera.
//!
//! The first half needs no GPU. The second builds the app over a wgpu device
//! with no surface (`support`), so it skips itself where there is no adapter,
//! and the drags use the part-free part of the viewport, so it needs no
//! LDraw library either.

mod support;

use egui::{Modifiers, PointerButton, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_desktop::mouse::Preset;
use litor_desktop::settings::{Appearance, Settings};
use litor_desktop::theme::{self, Mode};
use litor_desktop::ui::settings::{self, Section, View, Window};

struct Prefs {
    window: Window,
    settings: Settings,
    view: View,
    /// The mode the colour roles answered in on the last frame.
    mode: Mode,
    /// Whether egui drew the last frame in its dark style.
    dark_style: bool,
}

fn prefs(section: Section) -> Harness<'static, Prefs> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let state = Prefs {
        window: Window { open: true, section, ..Window::default() },
        settings: Settings::default(),
        view: View::default(),
        mode: Mode::Dark,
        dark_style: true,
    };
    let mut harness = Harness::<Prefs>::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(theme::apply)
        .build_ui_state(
            |ui, state: &mut Prefs| {
                // What the app does at the top of every frame.
                theme::set_appearance(ui.ctx(), state.settings.general.appearance.preference());
                theme::sync_ui(ui);
                state.mode = theme::mode();
                state.dark_style = ui.visuals().dark_mode;
                settings::show(ui.ctx(), &mut state.window, &mut state.settings, &state.view);
            },
            state,
        );
    harness.run();
    harness
}

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

// -- Appearance ----------------------------------------------------------------

#[test]
fn appearance_is_a_row_on_general_with_three_choices_and_starts_dark() {
    let harness = prefs(Section::General);
    assert!(has(&harness, "Appearance"));
    for choice in ["Dark theme", "Light theme"] {
        assert!(harness.query_by_role_and_label(Role::RadioButton, choice).is_some(), "{choice} is not offered");
    }
    // System sits beside them, and beside Language's own.
    assert_eq!(harness.query_all_by_role_and_label(Role::RadioButton, "System").count(), 2);
    assert_eq!(harness.state().settings.general.appearance, Appearance::Dark);
    assert_eq!(harness.state().mode, Mode::Dark, "nothing changes until someone asks");
    assert!(harness.state().dark_style);
}

#[test]
fn choosing_light_turns_the_window_light_and_dark_turns_it_back() {
    let mut harness = prefs(Section::General);
    harness.get_by_role_and_label(Role::RadioButton, "Light theme").click();
    harness.run();
    assert_eq!(harness.state().settings.general.appearance, Appearance::Light);
    assert_eq!(harness.state().mode, Mode::Light, "the colour roles answer in the light palette");
    assert!(!harness.state().dark_style, "and egui is drawing its light style");
    assert_eq!(theme::ink(), theme::LIGHT.ink);
    assert_ne!(theme::panel(), theme::DARK.panel);

    harness.get_by_role_and_label(Role::RadioButton, "Dark theme").click();
    harness.run();
    assert_eq!(harness.state().settings.general.appearance, Appearance::Dark);
    assert_eq!(harness.state().mode, Mode::Dark);
    assert!(harness.state().dark_style);
    // The thread's mode is left as the test found it.
    theme::set_mode(Mode::Dark);
}

#[test]
fn every_page_still_draws_in_the_light_theme() {
    for section in Section::ALL {
        let mut harness = prefs(section);
        harness.state_mut().settings.general.appearance = Appearance::Light;
        harness.run();
        assert_eq!(harness.state().mode, Mode::Light, "{}", section.label());
        assert!(harness.query_all_by_label(section.label()).count() >= 2, "{} has no title", section.label());
        theme::set_mode(Mode::Dark);
    }
}

// -- Controls ------------------------------------------------------------------

#[test]
fn controls_offer_the_four_schemes_and_a_cheat_sheet_that_follows_the_choice() {
    let mut harness = prefs(Section::Controls);
    assert!(has(&harness, "Mouse"));
    for preset in Preset::ALL {
        assert!(
            harness.query_by_role_and_label(Role::RadioButton, preset.label()).is_some(),
            "{} is not offered",
            preset.label()
        );
    }
    assert_eq!(harness.state().settings.general.mouse, Preset::Litor);

    // The cheat sheet: a line for each button, the wheel and the pinch.
    for input in ["Left button", "Right button", "Middle button", "Wheel or two-finger scroll", "Pinch"] {
        assert!(has(&harness, input), "no {input} line");
    }
    assert!(has(&harness, "Orbit · Shift: Pan"), "Litor's right button");
    assert!(!has(&harness, "Not used"));

    harness.get_by_role_and_label(Role::RadioButton, "Blender-like").click();
    harness.run();
    assert_eq!(harness.state().settings.general.mouse, Preset::Blender);
    assert!(has(&harness, "Orbit · Shift: Pan · Cmd: Zoom"), "Blender's middle button");
    assert!(has(&harness, "Not used"), "Blender leaves the right button free");
    assert!(!has(&harness, "Orbit · Shift: Pan"));

    harness.get_by_role_and_label(Role::RadioButton, "Trackpad").click();
    harness.run();
    assert_eq!(harness.state().settings.general.mouse, Preset::Trackpad);
    assert!(has(&harness, "Pan"), "a scroll pans");
}

#[test]
fn controls_offer_the_orbit_style_and_the_cheat_sheet_says_how_to_roll() {
    use litor_desktop::mouse::OrbitStyle;
    let mut harness = prefs(Section::Controls);
    assert!(has(&harness, "Orbit style"));
    for style in OrbitStyle::ALL {
        assert!(
            harness.query_by_role_and_label(Role::RadioButton, style.label()).is_some(),
            "{} is not offered",
            style.label()
        );
    }
    assert_eq!(harness.state().settings.general.orbit, OrbitStyle::Free, "a first launch tumbles freely");
    assert!(has(&harness, "Free tumble · any direction, no pole · Opt + orbit drag rolls"), "the cheat sheet's line");

    harness.get_by_role_and_label(Role::RadioButton, "Turntable").click();
    harness.run();
    assert_eq!(harness.state().settings.general.orbit, OrbitStyle::Turntable);
    assert!(has(&harness, "Turntable · about the vertical, stopping short of the poles"));
    assert!(!has(&harness, "Free tumble · any direction, no pole · Opt + orbit drag rolls"));

    // Every mouse scheme keeps its own buttons, whichever style is chosen.
    harness.get_by_role_and_label(Role::RadioButton, "Blender-like").click();
    harness.run();
    assert_eq!(harness.state().settings.general.orbit, OrbitStyle::Turntable);
    assert!(has(&harness, "Orbit · Shift: Pan · Cmd: Zoom"));
}

#[test]
fn controls_is_in_the_list_of_pages() {
    let harness = prefs(Section::General);
    assert!(harness.query_by_role_and_label(Role::Tab, "Controls").is_some());
}

// -- in the whole app ----------------------------------------------------------

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// The app in BUILD with nothing in it, and the viewport's rectangle.
fn ready() -> Option<(Harness<'static, LitorApp>, egui::Rect)> {
    let mut harness = support::app(SIZE)?;
    // An empty model leaves Home, so there is a viewport to drag in.
    harness.state_mut().headless_use_model(litor_model::Model::new());
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(12);
    let viewport = harness.state().headless_layout().viewport.expect("BUILD draws a viewport");
    Some((harness, viewport))
}

/// Press `button` at `from`, move to `to` over a few frames, let go.
fn drag(harness: &mut Harness<'_, LitorApp>, button: PointerButton, from: egui::Pos2, to: egui::Pos2, modifiers: Modifiers) {
    harness.hover_at(from);
    harness.run_steps(2);
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.event(egui::Event::PointerButton { pos: from, button, pressed: true, modifiers });
    for k in 1..=12 {
        harness.hover_at(from + (to - from) * (k as f32 / 12.0));
    }
    harness.event(egui::Event::PointerButton { pos: to, button, pressed: false, modifiers });
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run_steps(3);
}

fn scroll(harness: &mut Harness<'_, LitorApp>, at: egui::Pos2, delta: egui::Vec2, modifiers: Modifiers) {
    harness.hover_at(at);
    harness.run_steps(2);
    harness.event(egui::Event::ModifiersChanged(modifiers));
    // A trackpad's own sequence: fingers down, one move, fingers up, so egui
    // applies it at once and starts the next scroll afresh.
    let wheel = |delta, phase| egui::Event::MouseWheel {
        unit: egui::MouseWheelUnit::Point,
        delta,
        phase,
        modifiers,
        source: egui::MouseWheelSource::Trackpad,
    };
    harness.event(wheel(egui::Vec2::ZERO, egui::TouchPhase::Start));
    harness.event(wheel(delta, egui::TouchPhase::Move));
    harness.run_steps(2);
    harness.event(wheel(egui::Vec2::ZERO, egui::TouchPhase::End));
    harness.run_steps(1);
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run_steps(2);
}

/// Somewhere in the viewport with no part under it, no gizmo and no tool.
fn empty_corner(viewport: egui::Rect) -> egui::Pos2 {
    viewport.left_top() + egui::vec2(viewport.width() * 0.15, viewport.height() * 0.5)
}

#[test]
fn the_light_theme_reaches_the_whole_app() {
    let Some((mut harness, _)) = ready() else { return };
    assert_eq!(theme::mode(), Mode::Dark, "a first launch is dark");
    harness.state_mut().headless_appearance(Appearance::Light);
    support::settle(&mut harness);
    assert_eq!(theme::mode(), Mode::Light);
    // Every control still has a name (settle checked), and the panels are the light ones.
    assert!(harness.query_by_label("Build").is_some());
    harness.state_mut().headless_appearance(Appearance::Dark);
    support::settle(&mut harness);
    assert_eq!(theme::mode(), Mode::Dark, "and dark comes back");
}

#[test]
fn litors_own_scheme_orbits_on_the_right_button_and_pans_on_the_middle() {
    let Some((mut harness, viewport)) = ready() else { return };
    let from = empty_corner(viewport);
    let (yaw0, _, target0, _) = harness.state().headless_camera();
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(80.0, 30.0), Modifiers::NONE);
    let (yaw1, _, target1, _) = harness.state().headless_camera();
    assert_ne!(yaw1, yaw0, "the right drag turned the camera");
    assert_eq!(target1, target0, "and did not slide it");

    drag(&mut harness, PointerButton::Middle, from, from + egui::vec2(80.0, 30.0), Modifiers::NONE);
    let (yaw2, _, target2, _) = harness.state().headless_camera();
    assert_eq!(yaw2, yaw1, "the middle drag does not turn it");
    assert_ne!(target2, target1, "it slides it");

    let (_, _, _, distance0) = harness.state().headless_camera();
    scroll(&mut harness, from, egui::vec2(0.0, 60.0), Modifiers::NONE);
    let (_, _, target3, distance1) = harness.state().headless_camera();
    assert!(distance1 < distance0, "the wheel up dollies in");
    assert_eq!(target3, target2);
}

#[test]
fn blender_like_orbits_on_the_middle_button_and_leaves_the_right_one_alone() {
    let Some((mut harness, viewport)) = ready() else { return };
    harness.state_mut().headless_mouse(Preset::Blender);
    harness.run_steps(2);
    let from = empty_corner(viewport);
    let to = from + egui::vec2(80.0, 30.0);

    let (yaw0, _, target0, _) = harness.state().headless_camera();
    drag(&mut harness, PointerButton::Secondary, from, to, Modifiers::NONE);
    assert_eq!(harness.state().headless_camera().0, yaw0, "the right drag does nothing");

    drag(&mut harness, PointerButton::Middle, from, to, Modifiers::NONE);
    let (yaw1, _, target1, _) = harness.state().headless_camera();
    assert_ne!(yaw1, yaw0, "the middle drag orbits");
    assert_eq!(target1, target0);

    drag(&mut harness, PointerButton::Middle, from, to, Modifiers::SHIFT);
    let (yaw2, _, target2, _) = harness.state().headless_camera();
    assert_eq!(yaw2, yaw1, "Shift + middle does not orbit");
    assert_ne!(target2, target1, "it pans");

    // Ctrl/Cmd + middle drag up dollies in.
    let (_, _, _, d0) = harness.state().headless_camera();
    drag(&mut harness, PointerButton::Middle, to, to - egui::vec2(0.0, 80.0), Modifiers::COMMAND);
    let (yaw3, _, _, d1) = harness.state().headless_camera();
    assert!(d1 < d0, "a zoom drag up dollies in: {d0} to {d1}");
    assert_eq!(yaw3, yaw2);
}

#[test]
fn trackpad_scroll_pans_and_a_command_drag_orbits() {
    let Some((mut harness, viewport)) = ready() else { return };
    harness.state_mut().headless_mouse(Preset::Trackpad);
    harness.run_steps(2);
    let at = empty_corner(viewport);

    let (yaw0, _, target0, dist0) = harness.state().headless_camera();
    scroll(&mut harness, at, egui::vec2(20.0, 30.0), Modifiers::NONE);
    let (yaw1, _, target1, dist1) = harness.state().headless_camera();
    assert_ne!(target1, target0, "a two-finger scroll pans");
    assert_eq!(yaw1, yaw0);
    assert_eq!(dist1, dist0, "and does not zoom");

    // Alt does not turn the scroll into anything else.
    scroll(&mut harness, at, egui::vec2(20.0, 30.0), Modifiers::ALT);
    let (yaw2, _, target2, _) = harness.state().headless_camera();
    assert_eq!(yaw2, yaw1);

    // The plain left drag is the box, as ever in BUILD; with Cmd it is the camera.
    let to = at + egui::vec2(80.0, 30.0);
    drag(&mut harness, PointerButton::Primary, at, to, Modifiers::NONE);
    assert_eq!(harness.state().headless_camera().0, yaw2, "the plain left drag draws a box");
    drag(&mut harness, PointerButton::Primary, at, to, Modifiers::COMMAND);
    let (yaw3, _, target3, _) = harness.state().headless_camera();
    assert_ne!(yaw3, yaw2, "Cmd + left drag orbits");
    assert_eq!(target3, target2, "and does not slide it");
}
