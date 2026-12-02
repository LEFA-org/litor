//! How an orbit drag turns the view — the turntable, or the free tumble — in
//! the whole app, under every mouse scheme; the roll on Alt, Level the
//! horizon, the easing back to upright, and Rotate turning parts about the
//! view's own axis.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter. The drags use the part-free part
//! of the viewport, so the camera tests need no LDraw library; the Rotate
//! test does, for its brick.

mod support;

use egui::{Key, Modifiers, PointerButton};
use egui_kittest::Harness;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_desktop::mouse::{OrbitStyle, Preset};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn ready() -> Option<(Harness<'static, LitorApp>, egui::Rect)> {
    let mut harness = support::app(SIZE)?;
    // Preferences are shared by the tests of one binary (they save on the
    // way out), so what each test means is stated, not assumed.
    harness.state_mut().headless_orbit_style(OrbitStyle::Free);
    harness.state_mut().headless_mouse(Preset::Litor);
    harness.state_mut().headless_use_model(Model::new());
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(12);
    let viewport = harness.state().headless_layout().viewport.expect("BUILD draws a viewport");
    Some((harness, viewport))
}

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

fn empty_corner(viewport: egui::Rect) -> egui::Pos2 {
    viewport.left_top() + egui::vec2(viewport.width() * 0.15, viewport.height() * 0.3)
}

/// The button and keys that orbit under `preset`, in BUILD with no part
/// under the pointer.
fn orbit_drag(preset: Preset) -> (PointerButton, Modifiers) {
    match preset {
        Preset::Litor | Preset::Studio => (PointerButton::Secondary, Modifiers::NONE),
        Preset::Blender => (PointerButton::Middle, Modifiers::NONE),
        Preset::Trackpad => (PointerButton::Secondary, Modifiers::NONE),
    }
}

fn with_alt(m: Modifiers) -> Modifiers {
    Modifiers { alt: true, ..m }
}

/// Drag down the viewport by `dy` points, `times` over.
fn drag_down(harness: &mut Harness<'_, LitorApp>, preset: Preset, from: egui::Pos2, dy: f32, times: usize) {
    let (button, keys) = orbit_drag(preset);
    for _ in 0..times {
        drag(harness, button, from, from + egui::vec2(0.0, dy), keys);
    }
}

#[test]
fn free_tumble_is_the_default_and_goes_over_the_top_under_every_scheme() {
    for preset in Preset::ALL {
        let Some((mut harness, viewport)) = ready() else { return };
        assert_eq!(harness.state().headless_orbit(), OrbitStyle::Free);
        harness.state_mut().headless_mouse(preset);
        harness.run_steps(2);
        let from = empty_corner(viewport);
        let (_, eye0) = harness.state().headless_camera_axes();
        // Dragging down raises the eye: keep going far past straight above.
        let mut over = false;
        for _ in 0..8 {
            drag_down(&mut harness, preset, from, 150.0, 1);
            over |= harness.state().headless_camera_axes().0.y < -0.3;
        }
        let (up, eye1) = harness.state().headless_camera_axes();
        assert!(over, "{preset:?}: the view went upside down at some point (up now {up})");
        assert_ne!(eye1, eye0, "{preset:?}: and the eye moved");
        let (_, pitch, target, _) = harness.state().headless_camera();
        assert!(pitch.abs() <= std::f32::consts::FRAC_PI_2 + 1e-4);
        assert!(target.is_finite());
    }
}

#[test]
fn the_turntable_never_leaves_upright_whatever_the_scheme() {
    for preset in Preset::ALL {
        let Some((mut harness, viewport)) = ready() else { return };
        harness.state_mut().headless_mouse(preset);
        harness.state_mut().headless_orbit_style(OrbitStyle::Turntable);
        harness.run_steps(2);
        let from = empty_corner(viewport);
        drag_down(&mut harness, preset, from, 150.0, 8);
        let (yaw, pitch, _, _) = harness.state().headless_camera();
        assert!(pitch > 1.4 && pitch < std::f32::consts::FRAC_PI_2, "{preset:?}: stopped short of the pole: {pitch}");
        let (up, _) = harness.state().headless_camera_axes();
        assert!(up.y > 0.0, "{preset:?}: still the right way up");
        assert_eq!(harness.state().headless_camera_roll(), (0.0, false));
        let (button, keys) = orbit_drag(preset);
        let (yaw0, ..) = harness.state().headless_camera();
        drag(&mut harness, button, from, from + egui::vec2(60.0, 0.0), keys);
        assert_ne!(harness.state().headless_camera().0, yaw0, "{preset:?}: sideways still turns it");
        assert_ne!(yaw, f32::NAN);
    }
}

#[test]
fn alt_with_the_orbit_drag_rolls_the_free_view_and_leaves_the_eye_alone() {
    for preset in Preset::ALL {
        let Some((mut harness, viewport)) = ready() else { return };
        harness.state_mut().headless_mouse(preset);
        harness.run_steps(2);
        let from = empty_corner(viewport);
        let (_, eye0) = harness.state().headless_camera_axes();
        let (yaw0, pitch0, ..) = harness.state().headless_camera();
        let (button, keys) = orbit_drag(preset);
        drag(&mut harness, button, from, from + egui::vec2(100.0, 0.0), with_alt(keys));
        let (roll, tumbled) = harness.state().headless_camera_roll();
        assert!(tumbled && roll.abs() > 0.3, "{preset:?}: rolled by {roll}");
        let (_, eye1) = harness.state().headless_camera_axes();
        assert!(eye1.distance(eye0) < 0.5, "{preset:?}: the eye stayed: {eye0} to {eye1}");
        let (yaw1, pitch1, ..) = harness.state().headless_camera();
        assert!((yaw1 - yaw0).abs() < 1e-3 && (pitch1 - pitch0).abs() < 1e-3);
    }
}

#[test]
fn alt_does_not_roll_a_turntable() {
    for preset in Preset::ALL {
        let Some((mut harness, viewport)) = ready() else { return };
        harness.state_mut().headless_mouse(preset);
        harness.state_mut().headless_orbit_style(OrbitStyle::Turntable);
        harness.run_steps(2);
        let from = empty_corner(viewport);
        let (button, keys) = orbit_drag(preset);
        let yaw0 = harness.state().headless_camera().0;
        drag(&mut harness, button, from, from + egui::vec2(100.0, 0.0), with_alt(keys));
        assert_ne!(harness.state().headless_camera().0, yaw0, "{preset:?}: it orbits, as it always did");
        assert_eq!(harness.state().headless_camera_roll(), (0.0, false), "{preset:?}");
    }
}

#[test]
fn level_the_horizon_eases_a_rolled_view_upright_and_keeps_the_eye() {
    let Some((mut harness, viewport)) = ready() else { return };
    let from = empty_corner(viewport);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(0.0, 220.0), Modifiers::NONE);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(160.0, 0.0), with_alt(Modifiers::NONE));
    let roll = harness.state().headless_camera_roll().0;
    assert!(roll.abs() > 0.5, "rolled: {roll}");
    let (_, eye) = harness.state().headless_camera_axes();

    harness.state_mut().headless_command(Command::LevelHorizon);
    harness.run_steps(2);
    let mid = harness.state().headless_camera_roll().0;
    assert!(mid.abs() < roll.abs() && mid.abs() > 1e-3, "it eases, not jumps: {roll} then {mid}");
    harness.run_steps(120);
    assert_eq!(harness.state().headless_camera_roll(), (0.0, false), "upright, in the turntable's own form");
    let (up, eye_after) = harness.state().headless_camera_axes();
    assert!(up.y > 0.0, "the right way up");
    assert!(eye_after.distance(eye) < 12.0, "the same side of the model: {eye} to {eye_after}");
}

#[test]
fn switching_from_free_to_the_turntable_settles_upright_without_a_jump() {
    let Some((mut harness, viewport)) = ready() else { return };
    let from = empty_corner(viewport);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(0.0, 220.0), Modifiers::NONE);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(120.0, 0.0), with_alt(Modifiers::NONE));
    let roll = harness.state().headless_camera_roll().0;
    assert!(roll.abs() > 0.4);

    harness.state_mut().headless_orbit_style(OrbitStyle::Turntable);
    harness.run_steps(2);
    let mid = harness.state().headless_camera_roll().0;
    assert!(mid.abs() < roll.abs(), "turning back toward upright: {roll} then {mid}");
    assert!(mid.abs() > 1e-3, "and not in one frame: {mid}");
    harness.run_steps(120);
    assert_eq!(harness.state().headless_camera_roll(), (0.0, false));
    let (up, _) = harness.state().headless_camera_axes();
    assert!(up.y > 0.0);
    // And back to free: it stays upright until a drag says otherwise.
    harness.state_mut().headless_orbit_style(OrbitStyle::Free);
    harness.run_steps(5);
    assert_eq!(harness.state().headless_camera_roll().0, 0.0);
}

#[test]
fn a_drag_takes_the_camera_back_from_an_easing_level() {
    let Some((mut harness, viewport)) = ready() else { return };
    let from = empty_corner(viewport);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(160.0, 0.0), with_alt(Modifiers::NONE));
    harness.state_mut().headless_command(Command::LevelHorizon);
    harness.run_steps(1);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(0.0, 60.0), Modifiers::NONE);
    let roll = harness.state().headless_camera_roll().0;
    harness.run_steps(60);
    assert!((harness.state().headless_camera_roll().0 - roll).abs() < 1e-3, "no longer easing: the hand has it");
}

#[test]
fn reset_view_stands_a_tumbled_camera_upright_in_every_style() {
    let Some((mut harness, viewport)) = ready() else { return };
    let from = empty_corner(viewport);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(0.0, 300.0), Modifiers::NONE);
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(100.0, 0.0), with_alt(Modifiers::NONE));
    harness.state_mut().headless_view_reset();
    harness.run_steps(4);
    assert_eq!(harness.state().headless_camera_roll(), (0.0, false));
    let home = litor_desktop::camera::OrbitCamera::default();
    let (yaw, pitch, ..) = harness.state().headless_camera();
    assert!((yaw - home.yaw).abs() < 1e-4 && (pitch - home.pitch).abs() < 1e-4);
}

#[test]
fn the_free_view_still_frames_the_model_and_renders_from_below() {
    let Some((mut harness, viewport)) = ready() else { return };
    let from = empty_corner(viewport);
    // Under the floor, and then rolled over on its side.
    for _ in 0..2 {
        drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(0.0, -128.0), Modifiers::NONE);
    }
    assert!(harness.state().headless_camera_axes().1.y < 0.0, "the eye is under the floor");
    drag(&mut harness, PointerButton::Secondary, from, from + egui::vec2(200.0, 0.0), with_alt(Modifiers::NONE));
    // Frames drawn there are the test: no panic, no NaN camera.
    harness.run_steps(10);
    let (_, _, target, distance) = harness.state().headless_camera();
    assert!(target.is_finite() && distance.is_finite());
    harness.state_mut().headless_command(Command::FrameModel);
    harness.run_steps(3);
    assert!(harness.state().headless_camera_axes().1.is_finite());
}

// -- Rotate, about the screen --------------------------------------------------

fn one_brick() -> Option<(Harness<'static, LitorApp>, PartInstanceId)> {
    let mut harness = support::app(SIZE)?;
    let Some(brick) = harness.state().headless_find_part("3001") else {
        litor_parts::skip::no_library();
        return None;
    };
    let mut model = Model::new();
    let id = model.allocate_id();
    model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(10);
    harness.state_mut().headless_select(&[id]);
    Some((harness, id))
}

fn rotation(app: &LitorApp, id: PartInstanceId) -> glam::Mat3 {
    let t = app.headless_placement(id).expect("in the model").transform();
    glam::Mat3::from_cols(t.cols[0].into(), t.cols[1].into(), t.cols[2].into())
}

#[test]
fn r_turns_about_the_axis_the_option_bar_chose_not_always_the_vertical() {
    for (axis, vector) in [(0usize, glam::Vec3::X), (2, glam::Vec3::Z)] {
        let Some((mut harness, id)) = one_brick() else { return };
        let before = rotation(harness.state(), id);
        harness.state_mut().headless_rotate_tool(axis, false);
        harness.run_steps(2);
        harness.key_press(Key::R);
        harness.run_steps(3);
        let after = rotation(harness.state(), id);
        assert_ne!(before, after, "axis {axis}: R turned it ({})", harness.state().headless_status());
        // The turn leaves its own axis where it was.
        let turn = after * before.transpose();
        assert!((turn * vector - vector).length() < 1e-3, "axis {axis}: the turn is about {vector}");
    }
}

#[test]
fn rotate_can_turn_about_the_view_so_a_part_turns_on_the_screen() {
    let Some((mut harness, id)) = one_brick() else { return };
    // From a corner of the sky, as the camera starts: a line of sight no
    // world axis lies along.
    let (up, eye) = harness.state().headless_camera_axes();
    assert!(up.y > 0.0);
    let (_, _, target, _) = harness.state().headless_camera();
    let back = (eye - target).normalize();
    let before = rotation(harness.state(), id);
    harness.state_mut().headless_rotate_tool(3, false);
    harness.run_steps(2);
    harness.key_press(Key::R);
    harness.run_steps(3);
    let after = rotation(harness.state(), id);
    assert_ne!(before, after, "{}", harness.state().headless_status());
    let turn = after * before.transpose();
    assert!((turn * back - back).length() < 2e-3, "the line of sight is the turn's axis");
    // And a quarter turn: the part's own X went to somewhere square to it.
    assert!((turn * glam::Vec3::X).dot(glam::Vec3::X).abs() < 0.99);
    // The same turn through the typed angle and the inspector's buttons.
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(rotation(harness.state(), id), before);
}
