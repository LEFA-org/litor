//! Bending a hose in BUILD, in the whole app: a double-click on a hose
//! puts a handle on each end; dragging one end bends the hose while the
//! other end stays where it is, and one undo takes the bend back; Esc during
//! the drag puts the hose back with nothing to undo. Then the control points
//! between: one dragged bends the hose through it in one undo, Esc puts it
//! back, L locks the one picked and Delete takes it away.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose hose segments it bends.

mod support;

use egui::{Modifiers, PointerButton};
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{PartInstanceId, Placement};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const RUN: &str = include_str!("../../../crates/litor_io/tests/fixtures/segment_run.ldr");

type Harness = egui_kittest::Harness<'static, LitorApp>;

/// The fixture's hose and its two bricks, framed in BUILD with Select.
fn ready() -> Option<Harness> {
    let mut harness = support::app_stepping(SIZE, 1.0 / 20.0)?;
    if harness.state().headless_find_part("756").is_none() {
        litor_parts::skip::no_library();
        return None;
    }
    harness.state_mut().headless_use_ldraw(RUN);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_tool(0);
    harness.run_steps(20);
    Some(harness)
}

fn hose(harness: &Harness) -> Vec<PartInstanceId> {
    let model = harness.state().headless_workspace().model();
    assert_eq!(model.flexibles().len(), 1, "the run is one hose");
    model.flexibles()[0].members.clone()
}

fn placements(harness: &Harness, ids: &[PartInstanceId]) -> Vec<Placement> {
    ids.iter().map(|id| harness.state().headless_placement(*id).expect("in the model")).collect()
}

fn screen(harness: &Harness, world: glam::Vec3) -> egui::Pos2 {
    harness.state().headless_screen_of(world).expect("on screen")
}

/// Two clicks a frame apart on `at`: a double click, frames being short.
fn double_click(harness: &mut Harness, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run_steps(2);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    harness.event(press(true));
    harness.event(press(false));
    harness.step();
    harness.event(press(true));
    harness.event(press(false));
    harness.run_steps(3);
}

/// Press at `from`, move to `to` a few frames at a time; Esc before letting
/// go when `escape`.
fn drag(harness: &mut Harness, from: egui::Pos2, to: egui::Pos2, escape: bool) {
    harness.hover_at(from);
    harness.run_steps(2);
    harness.event(egui::Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    for k in 1..=12 {
        harness.hover_at(from + (to - from) * (k as f32 / 12.0));
    }
    if escape {
        harness.key_press(egui::Key::Escape);
        harness.run_steps(2);
    }
    harness.event(egui::Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    harness.run_steps(3);
}

/// Double-click the middle of the hose: bending, with its ends found.
fn take_up(harness: &mut Harness) -> [glam::Vec3; 2] {
    let members = hose(harness);
    let (lo, hi) = harness.state().headless_shown_box(members[members.len() / 2]).expect("drawn");
    let at = screen(harness, (lo + hi) * 0.5);
    double_click(harness, at);
    let mut picked = harness.state().headless_selection();
    picked.sort();
    let mut all = members.clone();
    all.sort();
    assert_eq!(picked, all, "the whole hose is selected");
    harness.state().headless_bend_ends().unwrap_or_else(|| panic!("bending: {}", harness.state().headless_status()))
}

#[test]
fn a_double_click_takes_up_a_hose_and_dragging_an_end_bends_it_in_one_undo() {
    let Some(mut harness) = ready() else { return };
    let members = hose(&harness);
    let before = placements(&harness, &members);
    let [start, finish] = take_up(&mut harness);

    // The far end lifted up and back towards the start.
    let to = finish + glam::Vec3::new(-12.0, 16.0, 0.0);
    let (from, to) = (screen(&harness, finish), screen(&harness, to));
    drag(&mut harness, from, to, false);
    let after = placements(&harness, &members);
    let status = harness.state().headless_status().to_owned();
    assert_eq!(after[0], before[0], "the other end stays where it is: {status}");
    assert_ne!(after[members.len() - 1], before[members.len() - 1], "the end in hand moved: {status}");
    assert_eq!(after.len(), before.len(), "the same segments, none made or lost");
    let [start_now, finish_now] = harness.state().headless_bend_ends().expect("still bending");
    assert!(start_now.distance(start) < 1e-3);
    assert!(finish_now.y > finish.y + 4.0, "the end went up with the pointer: {finish_now} from {finish}");

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(placements(&harness, &members), before, "one undo takes the whole bend back");
}

#[test]
fn esc_during_the_drag_puts_the_hose_back_and_esc_after_puts_the_ends_down() {
    let Some(mut harness) = ready() else { return };
    let members = hose(&harness);
    let before = placements(&harness, &members);
    let [_, finish] = take_up(&mut harness);
    let to = finish + glam::Vec3::new(-12.0, 16.0, 0.0);
    let (from, to) = (screen(&harness, finish), screen(&harness, to));
    drag(&mut harness, from, to, true);
    assert_eq!(placements(&harness, &members), before, "{}", harness.state().headless_status());
    assert!(harness.state().headless_bend_ends().is_some(), "Esc on the drag keeps the ends in hand");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(placements(&harness, &members), before, "and there was nothing to undo");

    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    assert!(harness.state().headless_bend_ends().is_none(), "Esc again puts them down");
    assert!(!harness.state().headless_selection().is_empty(), "with the hose still selected");
}

fn controls(harness: &Harness) -> usize {
    harness.state().headless_workspace().model().flexibles()[0].controls.len()
}

/// One click on `at`.
fn click(harness: &mut Harness, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run_steps(2);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE };
    harness.event(press(true));
    harness.event(press(false));
    harness.run_steps(2);
}

/// Taken up and given slack: the far end brought a third of the way back
/// towards the start and up a little, so the hose has room to bend through
/// a point. Returns the ends.
fn slackened(harness: &mut Harness) -> [glam::Vec3; 2] {
    let [start, finish] = take_up(harness);
    let to = finish.lerp(start, 0.35) + glam::Vec3::new(0.0, -4.0, 0.0);
    let (from, to) = (screen(harness, finish), screen(harness, to));
    drag(harness, from, to, false);
    harness.state().headless_bend_ends().expect("still bending")
}

#[test]
fn dragging_a_control_point_bends_the_hose_through_it_in_one_undo() {
    let Some(mut harness) = ready() else { return };
    let members = hose(&harness);
    let [start, finish] = slackened(&mut harness);
    let before = placements(&harness, &members);
    assert_eq!(controls(&harness), 0, "a plain run keeps no control point yet");
    let points = harness.state().headless_bend_points();
    assert!(!points.is_empty(), "the hose is offered a point to bend it by");
    let (point, locked) = points[0];
    assert!(!locked);

    // The point drawn in towards the middle between the ends.
    let target = point.lerp((start + finish) * 0.5, 0.4);
    let (from, to) = (screen(&harness, point), screen(&harness, target));
    drag(&mut harness, from, to, false);
    let status = harness.state().headless_status().to_owned();
    let after = placements(&harness, &members);
    assert_eq!(after[0], before[0], "the ends stay where they are: {status}");
    assert_eq!(after[members.len() - 1], before[members.len() - 1], "{status}");
    assert_ne!(after, before, "the body bent through the point: {status}");
    assert_eq!(controls(&harness), points.len() + 2, "kept now, between one at each end");
    let moved = harness.state().headless_bend_points()[0].0;
    assert!(moved.distance(point) > 1.0, "the point went with the pointer: {moved} from {point}");
    assert_eq!(harness.state().headless_bend_picked(), Some(0), "and is picked");

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(placements(&harness, &members), before, "one undo takes the whole drag back");
    assert_eq!(controls(&harness), 0);
}

#[test]
fn esc_puts_a_point_back_l_locks_the_one_picked_and_delete_takes_it_away() {
    let Some(mut harness) = ready() else { return };
    let members = hose(&harness);
    let [start, finish] = slackened(&mut harness);
    let before = placements(&harness, &members);
    let (point, _) = harness.state().headless_bend_points()[0];
    let target = point.lerp((start + finish) * 0.5, 0.4);
    let (from, to) = (screen(&harness, point), screen(&harness, target));
    drag(&mut harness, from, to, true);
    assert_eq!(placements(&harness, &members), before, "{}", harness.state().headless_status());
    assert_eq!(controls(&harness), 0, "nothing kept");

    // A click picks the point; L locks it, one undo unlocks it.
    click(&mut harness, from);
    assert_eq!(harness.state().headless_bend_picked(), Some(0), "{}", harness.state().headless_status());
    harness.key_press(egui::Key::L);
    harness.run_steps(2);
    assert!(harness.state().headless_bend_points()[0].1, "locked: {}", harness.state().headless_status());
    assert_eq!(placements(&harness, &members), before, "locking moves nothing");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert!(!harness.state().headless_bend_points()[0].1, "one undo unlocks it");

    // Delete takes a picked point away, not the hose.
    harness.state_mut().headless_command(Command::AddFlexPoint);
    harness.run_steps(2);
    let n = harness.state().headless_bend_points().len();
    assert!(harness.state().headless_bend_picked().is_some(), "the point added is picked");
    harness.key_press(egui::Key::Delete);
    harness.run_steps(2);
    assert_eq!(harness.state().headless_bend_points().len(), n - 1, "{}", harness.state().headless_status());
    assert_eq!(hose(&harness).len(), members.len(), "the hose is all there");
    assert!(harness.state().headless_bend_ends().is_some(), "and still being bent");
}
