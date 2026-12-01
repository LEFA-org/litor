//! BUILD's arrow keys, in the whole app: they move every selected part
//! together, one undo a press, along the world axis closest to the screen's
//! up and right from where the camera stands.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose brick it builds with.

mod support;

use egui::{Key, Modifiers};
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Placement, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Two bricks side by side.
fn pair(app: &LitorApp) -> Option<(Model, [PartInstanceId; 2])> {
    let brick = app.headless_find_part("3001")?;
    let mut model = Model::new();
    let mut ids = [PartInstanceId(0); 2];
    for (i, z) in [0, 40].into_iter().enumerate() {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(0, 0, z), Orientation::IDENTITY, StepId::FIRST));
        ids[i] = id;
    }
    Some((model, ids))
}

fn pos(app: &LitorApp, id: PartInstanceId) -> Pos {
    match app.headless_placement(id).expect("in the model") {
        Placement::Grid { pos, .. } => pos,
        other => panic!("off the grid: {other:?}"),
    }
}

#[test]
fn the_arrows_move_the_whole_selection_the_way_the_screen_faces() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some((model, [a, b])) = pair(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(4);
    harness.state_mut().headless_select(&[a, b]);
    let (a0, b0) = (pos(harness.state(), a), pos(harness.state(), b));

    // Seen from behind (from -Z), Up goes away from the viewer: +Z. Both
    // move, a stud.
    harness.state_mut().headless_turn_camera(std::f32::consts::PI);
    harness.key_press(Key::ArrowUp);
    harness.run_steps(2);
    assert_eq!(pos(harness.state(), a), a0 + Pos::new(0, 0, 20));
    assert_eq!(pos(harness.state(), b), b0 + Pos::new(0, 0, 20));

    // From +X, Right is -Z.
    harness.state_mut().headless_turn_camera(std::f32::consts::FRAC_PI_2);
    harness.key_press(Key::ArrowRight);
    harness.run_steps(2);
    assert_eq!(pos(harness.state(), a), a0);
    assert_eq!(pos(harness.state(), b), b0);

    // Shift+Up lifts them a plate, whichever way the camera faces.
    harness.key_press_modifiers(Modifiers::SHIFT, Key::ArrowUp);
    harness.run_steps(2);
    assert_eq!(pos(harness.state(), a), a0 + Pos::new(0, 8, 0));
    assert_eq!(pos(harness.state(), b), b0 + Pos::new(0, 8, 0));

    // One undo a press.
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(pos(harness.state(), a), a0);
    assert_eq!(pos(harness.state(), b), b0);
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(pos(harness.state(), a), a0 + Pos::new(0, 0, 20), "the second undo takes back the second press");
}

#[test]
fn a_nudge_into_another_part_moves_nothing_under_prevent() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some((model, [a, b])) = pair(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(4);
    assert_eq!(harness.state().headless_collision(), litor_desktop::settings::Collision::Prevent);
    // From +Z, Up is -Z... and Down is +Z, into the other brick.
    harness.state_mut().headless_turn_camera(0.0);
    harness.state_mut().headless_select(&[a]);
    let (a0, b0) = (pos(harness.state(), a), pos(harness.state(), b));
    harness.key_press(Key::ArrowDown);
    harness.run_steps(2);
    assert_eq!(pos(harness.state(), a), a0, "refused whole");
    assert_eq!(pos(harness.state(), b), b0);
}
