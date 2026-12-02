//! How the viewport draws the parts — Shaded, Shaded + edges, Wireframe and
//! X-ray — in the whole app: the keys S, E, W and X, the commands behind
//! them, what the renderer is told, that a click still picks a part through
//! each, and that PHOTO is always a photograph.
//!
//! The pictures themselves are checked in `litor_render`'s `display_modes`
//! and in `viewport_image_ui`, which reads a saved picture back.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose bricks it draws.

mod support;

use egui::{Key, PointerButton};
use egui_kittest::kittest::Queryable;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_desktop::settings::DisplayStyle;
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};
use litor_render::DisplayMode;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

type Harness = egui_kittest::Harness<'static, LitorApp>;

/// Two 2 x 4 bricks side by side, framed in BUILD.
fn ready() -> Option<(Harness, [PartInstanceId; 2])> {
    let mut harness = support::app_stepping(SIZE, 1.0 / 20.0)?;
    let Some(brick) = harness.state().headless_find_part("3001") else {
        litor_parts::skip::no_library();
        return None;
    };
    let mut model = Model::new();
    let mut ids = [PartInstanceId(0); 2];
    for (k, x) in [0, 100].into_iter().enumerate() {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        ids[k] = id;
    }
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(20);
    Some((harness, ids))
}

/// What the status line starts with when a style is chosen.
fn command_word(style: DisplayStyle) -> String {
    match style {
        DisplayStyle::Shaded | DisplayStyle::ShadedEdges => "shaded view",
        DisplayStyle::Wireframe => "wireframe view",
        DisplayStyle::XRay => "x-ray view",
    }
    .into()
}

fn press(harness: &mut Harness, key: Key) {
    harness.key_press(key);
    harness.run_steps(3);
}

#[test]
fn s_e_w_and_x_choose_how_the_parts_are_drawn_and_the_renderer_is_told() {
    let Some((mut harness, _)) = ready() else { return };
    // Shaded is how it starts, with the outlines the Edges switch gives.
    assert_eq!(harness.state().headless_display(), (DisplayStyle::Shaded, DisplayMode::Shaded, true));

    press(&mut harness, Key::W);
    assert_eq!(harness.state().headless_display(), (DisplayStyle::Wireframe, DisplayMode::Wireframe, true));

    press(&mut harness, Key::X);
    assert_eq!(harness.state().headless_display(), (DisplayStyle::XRay, DisplayMode::XRay, true));

    // Plain Shaded leaves the outlines to the Edges switch; Shaded + edges
    // does not.
    harness.state_mut().headless_show_edges(false);
    press(&mut harness, Key::S);
    assert_eq!(harness.state().headless_display(), (DisplayStyle::Shaded, DisplayMode::Shaded, false));
    press(&mut harness, Key::E);
    assert_eq!(harness.state().headless_display(), (DisplayStyle::ShadedEdges, DisplayMode::Shaded, true));
    harness.state_mut().headless_show_edges(true);
    press(&mut harness, Key::S);
    assert_eq!(harness.state().headless_display(), (DisplayStyle::Shaded, DisplayMode::Shaded, true));
}

#[test]
fn the_commands_are_the_keys_and_the_palette_s_own() {
    let Some((mut harness, _)) = ready() else { return };
    for (style, mode) in [
        (DisplayStyle::Wireframe, DisplayMode::Wireframe),
        (DisplayStyle::XRay, DisplayMode::XRay),
        (DisplayStyle::Shaded, DisplayMode::Shaded),
    ] {
        harness.state_mut().headless_command(Command::Display(style));
        // Said at once, before the frames that follow have anything else to say.
        let said = harness.state().headless_status().to_owned();
        assert!(said.to_lowercase().starts_with(&command_word(style)), "{said}");
        harness.run_steps(3);
        assert_eq!(harness.state().headless_display().0, style);
        assert_eq!(harness.state().headless_display().1, mode);
    }
    // Every one of them is a command the palette lists, with a name.
    for style in DisplayStyle::ALL {
        let command = Command::Display(style);
        assert!(Command::all().contains(&command));
        assert!(command.label().ends_with("view") || command.label().contains("view"), "{}", command.label());
        assert_eq!(command.shortcuts().len(), 1);
    }
}

#[test]
fn a_click_still_picks_a_part_in_every_style_and_the_selection_is_what_it_was() {
    let Some((mut harness, [a, b])) = ready() else { return };
    for style in DisplayStyle::ALL {
        harness.state_mut().headless_command(Command::Display(style));
        harness.state_mut().headless_select(&[]);
        harness.run_steps(3);
        let (lo, hi) = harness.state().headless_shown_box(b).expect("the brick is shown");
        let pos = harness.state().headless_screen_of((lo + hi) * 0.5).expect("on screen");
        harness.hover_at(pos);
        harness.run_steps(2);
        harness.event(egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Default::default() });
        harness.event(egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
        harness.run_steps(3);
        assert_eq!(harness.state().headless_selection(), [b], "{style:?}: {}", harness.state().headless_status());
        assert_ne!(a, b);
    }
}

#[test]
fn the_style_is_kept_in_the_preferences_and_photo_is_always_shaded() {
    let Some((mut harness, _)) = ready() else { return };
    harness.state_mut().headless_command(Command::Display(DisplayStyle::Wireframe));
    harness.run_steps(3);
    assert_eq!(harness.state().headless_settings().viewport.display, DisplayStyle::Wireframe, "kept with the other view options");

    // PHOTO draws the photograph: the renderer is put back to Shaded there
    // and the choice is greyed with the reason, not changed behind its back.
    harness.state_mut().headless_command(Command::Mode(Tab::Photo));
    harness.run_steps(4);
    assert_eq!(harness.state().headless_display().1, DisplayMode::Shaded, "a photograph is not wires");
    assert_eq!(
        harness.state().headless_blocked(Command::Display(DisplayStyle::XRay)),
        Some("PHOTO always draws the photograph shaded")
    );
    harness.state_mut().headless_command(Command::Display(DisplayStyle::XRay));
    assert_eq!(harness.state().headless_display().0, DisplayStyle::Wireframe, "nothing changed in PHOTO");

    // And back in BUILD it is as it was left.
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(4);
    assert_eq!(harness.state().headless_display().1, DisplayMode::Wireframe);
    assert_eq!(harness.state().headless_blocked(Command::Display(DisplayStyle::XRay)), None);
}

#[test]
fn the_view_controls_have_a_display_choice_and_a_picture_button() {
    let Some((mut harness, _)) = ready() else { return };
    harness.get_by_label("Display").click();
    harness.run_steps(3);
    for style in DisplayStyle::ALL {
        assert!(harness.query_by_label(style.label()).is_some(), "{} is not in the Display popup", style.label());
    }
    harness.get_by_label("X-ray").click();
    harness.run_steps(3);
    assert_eq!(harness.state().headless_display().0, DisplayStyle::XRay);
    assert!(harness.query_by_label("Save viewport image").is_some());
    harness.check_accessibility();
}
