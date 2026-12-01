//! BUILD's guides and key card, in the whole app: a drag of Rotate's ring
//! reads its angle as it goes, the arrow keys read how far they moved, and
//! the card in the corner lists the keys Move and Rotate answer to — the
//! ones Preferences gave them — until its × or Preferences hides it.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose brick it builds with.

mod support;

use egui::Key;
use egui_kittest::kittest::Queryable;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn ready() -> Option<(egui_kittest::Harness<'static, LitorApp>, PartInstanceId)> {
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

fn rows(harness: &egui_kittest::Harness<'_, LitorApp>) -> Vec<(String, String)> {
    harness.state().headless_key_hints().unwrap_or_default()
}

fn has_key(harness: &egui_kittest::Harness<'_, LitorApp>, key: &str) -> bool {
    rows(harness).iter().any(|(k, _)| k == key)
}

#[test]
fn the_card_lists_the_keys_of_the_tool_in_hand_and_follows_a_rebind() {
    let Some((mut harness, _)) = ready() else { return };
    // Select: no card.
    harness.state_mut().headless_tool(0);
    harness.run_steps(2);
    assert!(harness.state().headless_key_hints().is_none(), "Select has no card");

    harness.state_mut().headless_tool(1);
    harness.run_steps(2);
    assert!(has_key(&harness, "Arrows") && has_key(&harness, "Shift+Up / Shift+Down"), "{:?}", rows(&harness));
    assert!(has_key(&harness, "Opt-drag") && has_key(&harness, "Shift-drag"));
    assert!(has_key(&harness, "Cmd+D"), "Duplicate's key: {:?}", rows(&harness));
    assert!(harness.query_by_label("Arrows").is_some(), "drawn, where a screen reader finds it");
    assert!(harness.query_by_label("Shift+Up / Shift+Down").is_some());

    harness.state_mut().headless_bind(Command::Duplicate, "cmd+shift+D");
    harness.run_steps(2);
    assert!(has_key(&harness, "Shift+Cmd+D") && !has_key(&harness, "Cmd+D"), "the rebound key: {:?}", rows(&harness));
    assert!(harness.query_by_label("Shift+Cmd+D").is_some());

    harness.state_mut().headless_tool(2);
    harness.run_steps(2);
    assert!(has_key(&harness, "R / Shift+R") && has_key(&harness, "Angle box"), "{:?}", rows(&harness));
    let r = rows(&harness).into_iter().find(|(k, _)| k == "R / Shift+R").unwrap().1;
    assert!(r.contains("90°"), "R turns by the step: {r}");
    harness.state_mut().headless_bind(Command::TurnByAngle, "T");
    harness.run_steps(2);
    assert!(has_key(&harness, "T") && !has_key(&harness, "Angle box"), "Turn by an angle's own key: {:?}", rows(&harness));
    assert!(harness.query_by_label("R / Shift+R").is_some());
}

#[test]
fn the_card_hides_by_its_cross_and_comes_back_from_preferences() {
    let Some((mut harness, _)) = ready() else { return };
    harness.state_mut().headless_tool(1);
    harness.run_steps(2);
    assert!(harness.state().headless_key_hints().is_some());
    assert!(harness.state().headless_build_settings().show_key_hints, "on by default");
    harness.get_by_label("Hide key hints").click();
    harness.run_steps(2);
    assert!(harness.state().headless_key_hints().is_none(), "the × hid it");
    assert!(!harness.state().headless_build_settings().show_key_hints, "and it is remembered");
    assert!(harness.query_by_label("Arrows").is_none());

    harness.state_mut().headless_set_key_hints(true);
    harness.run_steps(2);
    assert!(harness.state().headless_key_hints().is_some(), "Preferences brings it back");
}

#[test]
fn a_drag_of_the_ring_reads_its_angle_as_it_goes() {
    let Some((mut harness, id)) = ready() else { return };
    harness.state_mut().headless_tool(2);
    harness.run_steps(3);
    let from = harness.state().headless_ring_point(0.0).expect("the ring is up");
    let to = harness.state().headless_ring_point(std::f32::consts::FRAC_PI_2).unwrap();
    let was = harness.state().headless_placement(id);

    harness.hover_at(from);
    harness.run_steps(1);
    harness.event(egui::Event::PointerButton {
        pos: from,
        button: egui::PointerButton::Primary,
        pressed: true,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run_steps(1);
    for k in 1..=8 {
        let t = k as f32 / 8.0;
        let reading = t * std::f32::consts::FRAC_PI_2;
        let p = harness.state().headless_ring_point(reading).unwrap_or(to);
        harness.event(egui::Event::PointerMoved(p));
        harness.run_steps(1);
    }
    let lines = harness.state().headless_guide_lines();
    assert_eq!(lines.first().map(|l| l[0].as_str()), Some("+90°"), "{lines:?} · {}", harness.state().headless_status());
    assert!(lines[0][1].contains("about Y"), "{lines:?}");
    assert!(harness.query_by_label("+90°").is_some(), "the chip by the ring says so");

    harness.event(egui::Event::PointerButton {
        pos: to,
        button: egui::PointerButton::Primary,
        pressed: false,
        modifiers: egui::Modifiers::NONE,
    });
    harness.run_steps(1);
    assert_ne!(harness.state().headless_placement(id), was, "it turned");
    harness.run_steps(8);
    assert!(harness.state().headless_guide_lines().is_empty(), "gone a moment after");
}

#[test]
fn the_arrows_read_how_far_they_moved_and_fade() {
    let Some((mut harness, _)) = ready() else { return };
    harness.state_mut().headless_tool(1);
    harness.run_steps(2);
    harness.key_press(Key::ArrowRight);
    harness.run_steps(1);
    let lines = harness.state().headless_guide_lines();
    assert_eq!(lines.first().map(|l| l[0].as_str()), Some("+1 stud · 8 mm"), "{lines:?}");
    harness.key_press(Key::ArrowRight);
    harness.run_steps(1);
    let lines = harness.state().headless_guide_lines();
    assert_eq!(lines.first().map(|l| l[0].as_str()), Some("+2 studs · 16 mm"), "presses in a row add up: {lines:?}");
    assert!(harness.query_by_label("+2 studs · 16 mm").is_some());

    harness.key_press_modifiers(egui::Modifiers::SHIFT, Key::ArrowUp);
    harness.run_steps(1);
    let lines = harness.state().headless_guide_lines();
    assert_eq!(lines.first().map(|l| l[0].as_str()), Some("+1 plate · 3.2 mm"), "Shift+Up: {lines:?}");

    harness.run_steps(8);
    assert!(harness.state().headless_guide_lines().is_empty(), "gone a moment after the last press");
}

#[test]
fn an_axle_selected_slides_along_itself_and_says_so() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let (Some(beam), Some(axle)) = (harness.state().headless_find_part("32523"), harness.state().headless_find_part("3705")) else {
        litor_parts::skip::no_library();
        return;
    };
    // A 3L beam flat on the table, and a 4L axle standing through its
    // middle hole from the table up: tips at y 0 and 80.
    let mut model = Model::new();
    let b = model.allocate_id();
    model.insert(PartInstance::on_grid(b, beam, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    let up = Orientation::ALL
        .into_iter()
        .find(|o| o.apply_f32(glam::Vec3::X) == glam::Vec3::Y && o.apply_f32(glam::Vec3::Y) == glam::Vec3::X)
        .unwrap();
    let a = model.allocate_id();
    model.insert(PartInstance::on_grid(a, axle, 0, Pos::new(-6, 40, 0), up, StepId::FIRST));
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(10);
    harness.state_mut().headless_select(&[a]);
    harness.state_mut().headless_tool(1);
    harness.run_steps(2);
    assert!(has_key(&harness, "Left / Right"), "the card says the arrows slide it: {:?}", rows(&harness));

    // Seen from the front, the axle stands: Left slides it down.
    harness.key_press(Key::ArrowLeft);
    harness.run_steps(1);
    let lines = harness.state().headless_guide_lines();
    let first = lines.first().map(|l| l[0].clone()).unwrap_or_default();
    assert!(first.starts_with("+0.5 studs") && first.ends_with("along the axle"), "{lines:?}");
    harness.key_press(Key::ArrowLeft);
    harness.run_steps(1);
    let lines = harness.state().headless_guide_lines();
    let first = lines.first().map(|l| l[0].clone()).unwrap_or_default();
    assert!(first.starts_with("+1 stud ") && first.ends_with("along the axle"), "presses add up: {lines:?}");
    let at = harness.state().headless_placement(a).and_then(|p| p.grid()).map(|(pos, _)| pos);
    assert_eq!(at, Some(Pos::new(-6, 20, 0)), "a stud down, still through the beam");
}
