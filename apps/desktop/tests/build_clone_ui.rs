//! BUILD's Alt-drag (Option-drag on the Mac), in the whole app: a part
//! dragged with Alt held leaves itself where it was and a copy follows the
//! pointer in grid steps, one undo taking the copy away again; a copy let go
//! where it started is not kept. Shift, not Alt, is the fine drag now.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose brick it builds with.

mod support;

use egui::{Modifiers, PointerButton};
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Placement, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn one_brick(app: &LitorApp) -> Option<(Model, PartInstanceId)> {
    let brick = app.headless_find_part("3001")?;
    let mut model = Model::new();
    let id = model.allocate_id();
    model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    Some((model, id))
}

fn pos(app: &LitorApp, id: PartInstanceId) -> Pos {
    match app.headless_placement(id).expect("in the model") {
        Placement::Grid { pos, .. } => pos,
        other => panic!("off the grid: {other:?}"),
    }
}

/// Press at `from` with `modifiers` held, move to `to` a few frames at a
/// time, let go.
fn drag(harness: &mut egui_kittest::Harness<'_, LitorApp>, from: egui::Pos2, to: egui::Pos2, modifiers: Modifiers) {
    harness.hover_at(from);
    harness.run_steps(2);
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.event(egui::Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers });
    for k in 1..=12 {
        harness.hover_at(from + (to - from) * (k as f32 / 12.0));
    }
    harness.event(egui::Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers });
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run_steps(3);
}

/// The brick, framed in BUILD with Select in hand.
fn ready() -> Option<(egui_kittest::Harness<'static, LitorApp>, PartInstanceId)> {
    let mut harness = support::app(SIZE)?;
    let Some((model, id)) = one_brick(harness.state()) else {
        litor_parts::skip::no_library();
        return None;
    };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_tool(0);
    harness.run_steps(20);
    Some((harness, id))
}

#[test]
fn an_alt_drag_leaves_the_part_and_drags_a_copy_off_it_in_one_undo() {
    let Some((mut harness, id)) = ready() else { return };
    let at = |h: &egui_kittest::Harness<'_, LitorApp>, p: glam::Vec3| h.state().headless_screen_of(p).expect("on screen");
    // The top of the brick, and three studs along Z from it, at its height.
    let top = glam::Vec3::new(0.0, 24.0, 0.0);
    let (from, to) = (at(&harness, top), at(&harness, top + glam::Vec3::new(0.0, 0.0, 60.0)));
    drag(&mut harness, from, to, Modifiers::ALT);

    let ids = harness.state().headless_part_ids();
    assert_eq!(ids.len(), 2, "a copy was made: {}", harness.state().headless_status());
    assert_eq!(pos(harness.state(), id), Pos::new(0, 0, 0), "the original stays where it was");
    let copy = *ids.iter().find(|c| **c != id).unwrap();
    let moved = pos(harness.state(), copy);
    assert_eq!((moved.x, moved.y), (0, 0), "along Z only, on the same level: {moved:?}");
    assert!(moved.z >= 40 && moved.z % 20 == 0, "clear of the original, in whole studs: {moved:?}");
    assert_eq!(harness.state().headless_selection(), [copy], "the copy is in hand");

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(harness.state().headless_part_ids(), [id], "one undo takes the copy away");
    assert_eq!(pos(harness.state(), id), Pos::new(0, 0, 0));
}

#[test]
fn a_copy_let_go_where_it_started_is_not_kept() {
    let Some((mut harness, id)) = ready() else { return };
    let from = harness.state().headless_screen_of(glam::Vec3::new(0.0, 24.0, 0.0)).expect("on screen");
    // Far enough to be a drag, not far enough to leave the brick.
    drag(&mut harness, from, from + egui::vec2(12.0, 0.0), Modifiers::ALT);
    assert_eq!(harness.state().headless_part_ids(), [id]);
    assert_eq!(harness.state().headless_selection(), [id], "the original has the selection back");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(harness.state().headless_part_ids(), [id], "and there was nothing to undo");
}

#[test]
fn a_plain_drag_on_a_part_still_draws_a_box_and_copies_nothing() {
    let Some((mut harness, id)) = ready() else { return };
    let at = |h: &egui_kittest::Harness<'_, LitorApp>, p: glam::Vec3| h.state().headless_screen_of(p).expect("on screen");
    let top = glam::Vec3::new(0.0, 24.0, 0.0);
    let (from, to) = (at(&harness, top), at(&harness, top + glam::Vec3::new(0.0, 0.0, 60.0)));
    drag(&mut harness, from, to, Modifiers::NONE);
    assert_eq!(harness.state().headless_part_ids(), [id]);
    assert_eq!(pos(harness.state(), id), Pos::new(0, 0, 0));
}

#[test]
fn a_plain_drag_on_a_selected_part_carries_it_across_the_ground_in_one_undo() {
    let Some((mut harness, id)) = ready() else { return };
    harness.state_mut().headless_select(&[id]);
    harness.run_steps(2);
    let at = |h: &egui_kittest::Harness<'_, LitorApp>, p: glam::Vec3| h.state().headless_screen_of(p).expect("on screen");
    // A point on the brick's top clear of the gizmo's arrows at its centre.
    let grip = glam::Vec3::new(30.0, 24.0, 10.0);
    let (from, to) = (at(&harness, grip), at(&harness, grip + glam::Vec3::new(0.0, 0.0, 60.0)));
    drag(&mut harness, from, to, Modifiers::NONE);

    assert_eq!(harness.state().headless_part_ids(), [id], "no copy: the part itself moved");
    let moved = pos(harness.state(), id);
    assert_eq!(moved.y, 0, "across the ground, on the same level: {moved:?} {}", harness.state().headless_status());
    assert!(moved.z >= 40, "carried the way the pointer went: {moved:?}");
    assert!(moved.x % 20 == 0 && moved.z % 20 == 0, "in whole studs: {moved:?}");

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(pos(harness.state(), id), Pos::new(0, 0, 0), "one undo puts it back");
}

#[test]
fn a_plain_drag_on_a_part_that_is_not_selected_moves_nothing() {
    let Some((mut harness, id)) = ready() else { return };
    assert!(harness.state().headless_selection().is_empty());
    let at = |h: &egui_kittest::Harness<'_, LitorApp>, p: glam::Vec3| h.state().headless_screen_of(p).expect("on screen");
    let grip = glam::Vec3::new(30.0, 24.0, 10.0);
    let (from, to) = (at(&harness, grip), at(&harness, grip + glam::Vec3::new(0.0, 0.0, 60.0)));
    drag(&mut harness, from, to, Modifiers::NONE);
    assert_eq!(pos(harness.state(), id), Pos::new(0, 0, 0), "focus it first: the drag was a box select");
}
