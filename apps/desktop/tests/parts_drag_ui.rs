//! BUILD's Parts tab, in the whole app: a part dragged off the grid follows
//! the pointer over the model as an armed part does and is placed where it
//! is let go, one undo taking it away; let go over the dock, it is put back
//! and nothing is placed. A click still arms the part, as it always has.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose brick it drags.

mod support;

use egui::{Modifiers, PointerButton};
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::Model;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

type App = egui_kittest::Harness<'static, LitorApp>;

/// An empty model in BUILD, Select in hand, the Parts tab searching 3001.
fn ready() -> Option<App> {
    let mut harness = support::app(SIZE)?;
    if harness.state().headless_find_part("3001").is_none() {
        litor_parts::skip::no_library();
        return None;
    }
    harness.state_mut().headless_use_model(Model::new());
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_tool(0);
    harness.state_mut().headless_search_parts("3001");
    support::settle(&mut harness);
    Some(harness)
}

/// The 3001 tile: the top one named so, in the dock at the left.
fn tile(harness: &App) -> egui::Rect {
    let all = support::widgets(harness);
    all.iter()
        .filter(|w| w.label.contains(" 3001") && w.rect.right() < 420.0)
        .min_by(|a, b| a.rect.top().total_cmp(&b.rect.top()))
        .unwrap_or_else(|| panic!("no 3001 tile: {:?}", all.iter().map(|w| &w.label).collect::<Vec<_>>()))
        .rect
}

/// Press at `from`, move to `to` a frame at a time, let go.
fn drag(harness: &mut App, from: egui::Pos2, to: egui::Pos2) {
    harness.hover_at(from);
    harness.run_steps(2);
    harness.event(egui::Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    for k in 1..=16 {
        harness.hover_at(from + (to - from) * (k as f32 / 16.0));
    }
    harness.step();
    // Held over where it is going: the ghost there is the armed part's.
    assert!(harness.state().headless_placing(), "a part is in hand while dragged");
    harness.event(egui::Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    harness.run_steps(3);
}

#[test]
fn a_tile_dragged_onto_the_viewport_places_one_part_in_one_undo() {
    let Some(mut harness) = ready() else { return };
    let from = tile(&harness).center();
    let to = harness.state().headless_screen_of(glam::Vec3::ZERO).expect("the ground's middle is on screen");
    drag(&mut harness, from, to);

    let ids = harness.state().headless_part_ids();
    assert_eq!(ids.len(), 1, "one part placed: {}", harness.state().headless_status());
    assert_eq!(harness.state().headless_selection(), ids, "the part placed is selected");
    assert_eq!(harness.state().headless_in_hand().0, "3001".to_owned());
    assert!(!harness.state().headless_placing(), "Select is back in hand, as it was before the drag");

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert!(harness.state().headless_part_ids().is_empty(), "one undo takes it away");
}

#[test]
fn a_tile_let_go_over_the_dock_places_nothing() {
    let Some(mut harness) = ready() else { return };
    let rect = tile(&harness);
    // Far enough to be a drag, and still over the dock.
    drag(&mut harness, rect.center(), rect.center() + egui::vec2(0.0, 120.0));
    assert!(harness.state().headless_part_ids().is_empty(), "nothing placed");
    assert!(!harness.state().headless_placing(), "and nothing left in hand");
    assert!(harness.state().headless_status().contains("put back"), "{}", harness.state().headless_status());
}

#[test]
fn esc_during_a_drag_puts_the_part_back() {
    let Some(mut harness) = ready() else { return };
    let from = tile(&harness).center();
    let to = harness.state().headless_screen_of(glam::Vec3::ZERO).expect("on screen");
    harness.hover_at(from);
    harness.run_steps(2);
    harness.event(egui::Event::PointerButton { pos: from, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    for k in 1..=16 {
        harness.hover_at(from + (to - from) * (k as f32 / 16.0));
    }
    harness.step();
    assert!(harness.state().headless_placing());
    harness.key_press(egui::Key::Escape);
    harness.run_steps(2);
    harness.event(egui::Event::PointerButton { pos: to, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    harness.run_steps(3);
    assert!(harness.state().headless_part_ids().is_empty(), "Esc, then let go over the model: nothing placed");
    assert!(!harness.state().headless_placing());
}

#[test]
fn a_click_on_a_tile_still_arms_it() {
    let Some(mut harness) = ready() else { return };
    let at = tile(&harness).center();
    harness.hover_at(at);
    harness.run_steps(2);
    harness.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE });
    harness.event(egui::Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE });
    harness.run_steps(3);
    assert!(harness.state().headless_placing(), "armed to place");
    assert_eq!(harness.state().headless_in_hand().0, "3001".to_owned());
    assert!(harness.state().headless_part_ids().is_empty(), "and nothing placed by the click itself");
}
