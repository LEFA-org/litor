//! BUILD's snapping, in the whole app: a part with a clip, armed and
//! clicked onto a bar, goes on the bar — joined to it, not stacked on the
//! studs beside it — and one undo takes it off again.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose clips and bars it needs.

mod support;

use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// A Plate 1 x 2 with Handle on End, its handle a bar along Z at the +X end.
fn handle_plate(app: &LitorApp) -> Option<Model> {
    let plate = app.headless_find_part("60478")?;
    let mut model = Model::new();
    let id = model.allocate_id();
    model.insert(PartInstance::on_grid(id, plate, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    Some(model)
}

fn click_at(harness: &mut egui_kittest::Harness<'_, LitorApp>, at: egui::Pos2) {
    harness.hover_at(at);
    harness.run_steps(2);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    harness.event(press(true));
    harness.event(press(false));
    harness.run_steps(3);
}

#[test]
fn a_tile_with_a_clip_clicked_onto_a_handle_grips_it_and_comes_off_in_one_undo() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some(model) = handle_plate(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    // A clip's box takes in the bar it grips, and the boxes are all the
    // collision policy sees; Prevent would refuse it, as it does a pin in a
    // beam's hole.
    harness.state_mut().headless_collision(litor_desktop::settings::Collision::Allow);
    assert!(harness.state_mut().headless_arm_part("15712"), "Tile 1 x 1 with Clip");
    // Until the camera has framed the model in the viewport it has.
    harness.run_steps(20);
    let held = harness.state().headless_part_ids();
    assert_eq!(held.len(), 1);

    // The top of the handle, a stud's width past the plate's nearer stud.
    let at = harness.state().headless_screen_of(glam::Vec3::new(22.0, 10.0, 0.0)).expect("on screen");
    click_at(&mut harness, at);

    let ids = harness.state().headless_part_ids();
    assert_eq!(ids.len(), 2, "the tile was placed");
    let tile = *ids.iter().find(|id| !held.contains(id)).unwrap();
    let pair = (held[0].min(tile), held[0].max(tile));
    let joined = harness
        .state()
        .headless_workspace()
        .relations()
        .into_iter()
        .find(|r| r.parts == pair)
        .expect("the tile and the plate are related");
    let kinds: Vec<_> = joined.confirmed.iter().map(|(kind, n)| (kind.label(), *n)).collect();
    assert_eq!(kinds, [("Bar", 1)], "on the handle: {}", joined.explain());

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(harness.state().headless_part_ids(), held, "one undo, and the tile is gone");
}
