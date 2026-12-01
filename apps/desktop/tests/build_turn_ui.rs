//! BUILD's typed angle, in the whole app: with Rotate in hand a box beside
//! the ring takes degrees; Enter turns the selection by them about the pivot
//! the option bar names, as one undo step and held to the collision
//! setting; Esc leaves everything as it was.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose brick it builds with.

mod support;

use egui::Key;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Placement, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Bricks at these X, Z, in LDU.
fn bricks(app: &LitorApp, at: &[(i32, i32)]) -> Option<(Model, Vec<PartInstanceId>)> {
    let brick = app.headless_find_part("3001")?;
    let mut model = Model::new();
    let mut ids = Vec::new();
    for (x, z) in at {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(*x, 0, *z), Orientation::IDENTITY, StepId::FIRST));
        ids.push(id);
    }
    Some((model, ids))
}

fn ready(at: &[(i32, i32)]) -> Option<(egui_kittest::Harness<'static, LitorApp>, Vec<PartInstanceId>)> {
    let mut harness = support::app(SIZE)?;
    let Some((model, ids)) = bricks(harness.state(), at) else {
        litor_parts::skip::no_library();
        return None;
    };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(10);
    Some((harness, ids))
}

/// Run Turn by an angle…, type `text` into the box and press `key`.
fn type_angle(harness: &mut egui_kittest::Harness<'_, LitorApp>, text: &str, key: Key) {
    harness.state_mut().headless_command(Command::TurnByAngle);
    harness.run_steps(3);
    harness.event(egui::Event::Text(text.into()));
    harness.run_steps(1);
    harness.key_press(key);
    harness.run_steps(3);
}

fn yaw(app: &LitorApp, id: PartInstanceId) -> f64 {
    litor_build::turn::angles(&app.headless_placement(id).expect("in the model"))[1]
}

fn origin(app: &LitorApp, id: PartInstanceId) -> glam::Vec3 {
    let p = app.headless_placement(id).expect("in the model");
    glam::Vec3::from(p.transform().cols[3])
}

#[test]
fn a_typed_angle_turns_the_selection_and_one_undo_puts_it_back() {
    let Some((mut harness, ids)) = ready(&[(0, 0)]) else { return };
    harness.state_mut().headless_select(&ids);
    type_angle(&mut harness, "90", Key::Enter);
    let turned = yaw(harness.state(), ids[0]);
    assert!((turned.abs() - 90.0).abs() < 0.01, "a quarter turn about Y: {turned} · {}", harness.state().headless_status());
    assert!(
        matches!(harness.state().headless_placement(ids[0]), Some(Placement::Grid { .. })),
        "a quarter turn about a whole-LDU pivot stays on the grid"
    );
    // Any angle, not only the drag's steps.
    type_angle(&mut harness, "30", Key::Enter);
    let more = yaw(harness.state(), ids[0]);
    assert!(((more - turned).abs() - 30.0).abs() < 0.01, "thirty more: {turned} then {more}");

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert!((yaw(harness.state(), ids[0]) - turned).abs() < 0.01, "one undo, one typed turn");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert!(yaw(harness.state(), ids[0]).abs() < 0.01);
}

#[test]
fn esc_in_the_box_turns_nothing() {
    let Some((mut harness, ids)) = ready(&[(0, 0)]) else { return };
    harness.state_mut().headless_select(&ids);
    type_angle(&mut harness, "45", Key::Escape);
    assert!(yaw(harness.state(), ids[0]).abs() < 0.01);
    assert_eq!(harness.state().headless_selection(), ids, "Esc left the box, not the selection");
}

#[test]
fn the_pivot_decides_what_a_typed_turn_is_about() {
    // Two bricks 200 LDU apart: about the selection's centre a half turn
    // swaps them; about the part centre the one picked last stays put.
    let Some((mut harness, ids)) = ready(&[(0, 0), (200, 0)]) else { return };
    harness.state_mut().headless_select(&ids);
    harness.state_mut().headless_tool(2);
    harness.state_mut().headless_turn_pivot(2);
    let (a, b) = (origin(harness.state(), ids[0]), origin(harness.state(), ids[1]));
    type_angle(&mut harness, "180", Key::Enter);
    assert!(origin(harness.state(), ids[0]).distance(b) < 0.5, "{}", harness.state().headless_status());
    assert!(origin(harness.state(), ids[1]).distance(a) < 0.5);
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);

    harness.state_mut().headless_turn_pivot(1);
    type_angle(&mut harness, "180", Key::Enter);
    assert!(origin(harness.state(), ids[1]).distance(b) < 0.5, "the part picked last turns in place");
    assert!(origin(harness.state(), ids[0]).distance(b + (b - a)) < 0.5, "the other goes round it");
}

#[test]
fn a_typed_turn_into_another_part_is_refused_under_prevent() {
    // Side by side along Z: a quarter turn makes the first four studs deep,
    // into the second.
    let Some((mut harness, ids)) = ready(&[(0, 0), (0, 40)]) else { return };
    assert_eq!(harness.state().headless_collision(), litor_desktop::settings::Collision::Prevent);
    harness.state_mut().headless_select(&ids[..1]);
    type_angle(&mut harness, "90", Key::Enter);
    assert!(yaw(harness.state(), ids[0]).abs() < 0.01, "not turned: {}", harness.state().headless_status());
}

#[test]
fn tab_in_the_box_moves_the_turn_to_the_next_axis() {
    let Some((mut harness, ids)) = ready(&[(0, 0)]) else { return };
    harness.state_mut().headless_select(&ids);
    harness.state_mut().headless_command(Command::TurnByAngle);
    harness.run_steps(3);
    // Y, the ring's default, then Z.
    harness.key_press(Key::Tab);
    harness.run_steps(2);
    harness.event(egui::Event::Text("90".into()));
    harness.run_steps(1);
    harness.key_press(Key::Enter);
    harness.run_steps(3);
    let [x, y, z] = litor_build::turn::angles(&harness.state().headless_placement(ids[0]).unwrap());
    assert!(x.abs() < 0.01 && y.abs() < 0.01 && (z.abs() - 90.0).abs() < 0.01, "about Z: {x} {y} {z}");
}

#[test]
fn r_turns_by_a_custom_step_and_it_is_kept_in_the_settings() {
    let Some((mut harness, ids)) = ready(&[(0, 0)]) else { return };
    harness.state_mut().headless_select(&ids);
    harness.state_mut().headless_tool(2);
    harness.state_mut().headless_custom_turn(7.5);
    harness.run_steps(2);
    harness.key_press(Key::R);
    harness.run_steps(3);
    let once = yaw(harness.state(), ids[0]);
    assert!((once.abs() - 7.5).abs() < 0.01, "one press, one custom step: {once} · {}", harness.state().headless_status());
    assert!(harness.state().headless_status().contains("7.5°"), "{}", harness.state().headless_status());
    harness.key_press(Key::R);
    harness.run_steps(3);
    assert!((yaw(harness.state(), ids[0]).abs() - 15.0).abs() < 0.01);
    assert_eq!(harness.state().headless_build_settings().custom_turn_degrees, Some(7.5));
}
