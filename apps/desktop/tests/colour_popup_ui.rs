//! The inspector's colour chooser keeps to its own width. Its group chooser
//! asks for all the width there is, and the popup once grew with it to the
//! window's, laying every swatch in one row across the screen.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose brick it builds with.

mod support;

use egui_kittest::kittest::Queryable;
use litor_desktop::app::Tab;
use litor_desktop::app::command::Command;
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

#[test]
fn the_colour_chooser_stays_as_wide_as_its_field() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some(brick) = harness.state().headless_find_part("3001") else { return litor_parts::skip::no_library() };
    let mut model = Model::new();
    let id = model.allocate_id();
    model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_select(&[id]);
    support::settle(&mut harness);

    harness.get_by_label("Selection").click();
    harness.run_steps(4);
    harness.get_by_label_contains("Red · ").click();
    harness.run_steps(4);

    let all = support::widgets(&harness);
    let replace = all
        .iter()
        .find(|w| w.label.starts_with("Replace Red everywhere"))
        .unwrap_or_else(|| panic!("the chooser is open: {:?}", all.iter().map(|w| &w.label).collect::<Vec<_>>()));
    // Everything in the chooser sits within a popup a little wider than the
    // inspector's field, not the window's 1440.
    let left = replace.rect.left();
    let widest = all
        .iter()
        .filter(|w| w.rect.top() >= replace.rect.top() - 600.0 && w.rect.bottom() <= replace.rect.bottom())
        .filter(|w| w.rect.left() >= left - 1.0)
        .map(|w| w.rect.right() - left)
        .fold(0.0_f32, f32::max);
    assert!(widest < 300.0, "the chooser spreads {widest} px wide");
}
