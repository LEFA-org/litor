//! BUILD's Measure tool, in the whole app: M takes it up; a click on a
//! stud measures from the stud, not from where the pointer happened to
//! meet the surface; the second click reads the distance in the builder's
//! unit and in studs; Shift-click goes on from the last point; Keep pins a
//! measurement for the sitting; Esc clears what is in hand and then puts
//! the tool down. With nothing picked the bar reads the selection's size.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose bricks it measures.

mod support;

use egui::{Key, Modifiers, PointerButton};
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

type Harness = egui_kittest::Harness<'static, LitorApp>;

/// Two 2 x 4 bricks, the second six studs behind the first, framed in
/// BUILD.
fn ready() -> Option<(Harness, [PartInstanceId; 2])> {
    let mut harness = support::app_stepping(SIZE, 1.0 / 20.0)?;
    let Some(brick) = harness.state().headless_find_part("3001") else {
        litor_parts::skip::no_library();
        return None;
    };
    let mut model = Model::new();
    let mut ids = [PartInstanceId(0); 2];
    for (k, z) in [0, 120].into_iter().enumerate() {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(0, 0, z), Orientation::IDENTITY, StepId::FIRST));
        ids[k] = id;
    }
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(20);
    Some((harness, ids))
}

/// A click at the world point `at`, a little off it so the snap has work
/// to do, with `modifiers` held.
fn click(harness: &mut Harness, at: glam::Vec3, modifiers: Modifiers) {
    let pos = harness.state().headless_screen_of(at + glam::Vec3::new(1.5, 2.0, -1.0)).expect("on screen");
    harness.hover_at(pos);
    harness.run_steps(2);
    // Held across the frames the click is read in, as a real key is.
    harness.event(egui::Event::ModifiersChanged(modifiers));
    harness.event(egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers });
    harness.event(egui::Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers });
    harness.run_steps(3);
    harness.event(egui::Event::ModifiersChanged(Modifiers::NONE));
    harness.run_steps(1);
}

#[test]
fn m_measures_stud_to_stud_in_the_builders_unit_and_in_studs() {
    let Some((mut harness, [a, b])) = ready() else { return };
    harness.key_press(Key::M);
    harness.run_steps(2);
    assert!(harness.state().headless_measuring(), "M takes up Measure: {}", harness.state().headless_status());
    let (points, reading) = harness.state().headless_measure();
    assert!(points.is_empty());
    assert!(reading.starts_with("Click two points"), "{reading}");

    let (sa, sb) = (harness.state().headless_studs(a), harness.state().headless_studs(b));
    assert_eq!(sa.len(), 8);
    click(&mut harness, sa[0], Modifiers::NONE);
    let (points, _) = harness.state().headless_measure();
    assert_eq!(points.len(), 1, "{}", harness.state().headless_status());
    assert_eq!(points[0].1, "Stud", "the snap says what it took");
    assert!(points[0].0.distance(sa[0]) < 1e-3, "the stud itself, not the surface beside it");

    // The same stud of the other brick: six studs straight back.
    let target = sb.iter().copied().find(|s| s.distance(sa[0] + glam::Vec3::Z * 120.0) < 1e-3).expect("the matching stud");
    click(&mut harness, target, Modifiers::NONE);
    let (points, reading) = harness.state().headless_measure();
    assert_eq!(points.len(), 2);
    assert_eq!(points[1].1, "Stud");
    assert_eq!(reading, "48 mm · 6 studs", "millimetres by default, and studs");
    assert!(harness.state().headless_status().contains("48 mm"), "{}", harness.state().headless_status());

    // Copy puts the reading and the axes on the clipboard.
    let ctx = harness.ctx.clone();
    let copied = harness.state_mut().headless_measure_bar(&ctx, 0).expect("something to copy");
    assert_eq!(copied, "48 mm · 6 studs (X 0 · Y 0 · Z 48 mm)");

    // Shift-click goes on from the last point.
    let next = sb.iter().copied().find(|s| (s.x - target.x).abs() > 39.0 && (s.z - target.z).abs() < 1e-3).expect("a stud two over");
    click(&mut harness, next, Modifiers::SHIFT);
    let (points, reading) = harness.state().headless_measure();
    assert_eq!(points.len(), 3, "a chain");
    assert!(reading.contains("over 2 legs"), "{reading}");
    assert!(reading.starts_with("64 mm"), "48 and 16: {reading}");

    // A plain click starts again.
    click(&mut harness, sa[1], Modifiers::NONE);
    assert_eq!(harness.state().headless_measure().0.len(), 1);

    // Esc clears what is in hand, then puts the tool down.
    harness.key_press(Key::Escape);
    harness.run_steps(2);
    assert!(harness.state().headless_measure().0.is_empty());
    assert!(harness.state().headless_measuring(), "the first Esc only clears");
    harness.key_press(Key::Escape);
    harness.run_steps(2);
    assert!(!harness.state().headless_measuring(), "the second puts Measure down");
}

#[test]
fn keep_pins_a_measurement_past_the_tool_and_clear_takes_it_away() {
    let Some((mut harness, [a, b])) = ready() else { return };
    harness.state_mut().headless_command(Command::Measure);
    harness.run_steps(2);
    let (sa, sb) = (harness.state().headless_studs(a), harness.state().headless_studs(b));
    click(&mut harness, sa[0], Modifiers::NONE);
    click(&mut harness, sb[0], Modifiers::NONE);
    assert_eq!(harness.state().headless_measure().0.len(), 2);
    let ctx = harness.ctx.clone();
    harness.state_mut().headless_measure_bar(&ctx, 1);
    assert_eq!(harness.state().headless_measure_kept(), 1);
    assert!(harness.state().headless_measure().0.is_empty(), "kept, and the tool is ready for the next");

    // Leaving the tool keeps it; nothing about it is saved in the model.
    let before = harness.state().headless_workspace().model().len();
    harness.state_mut().headless_command(Command::Measure);
    harness.run_steps(2);
    assert!(!harness.state().headless_measuring());
    assert_eq!(harness.state().headless_measure_kept(), 1);
    assert_eq!(harness.state().headless_workspace().model().len(), before);

    harness.state_mut().headless_command(Command::Measure);
    harness.run_steps(2);
    harness.state_mut().headless_measure_bar(&ctx, 2);
    assert_eq!(harness.state().headless_measure_kept(), 0, "Clear takes the kept ones too");
}

#[test]
fn with_nothing_picked_the_bar_reads_the_selection_size() {
    let Some((mut harness, [a, _])) = ready() else { return };
    harness.state_mut().headless_select(&[a]);
    harness.state_mut().headless_command(Command::Measure);
    harness.run_steps(2);
    let (_, reading) = harness.state().headless_measure();
    assert_eq!(reading, "Selection 32 × 16 × 9.6 mm · 4 × 2 studs × 3 plates");
}

#[test]
fn measure_is_only_in_build() {
    let Some((mut harness, _)) = ready() else { return };
    harness.state_mut().headless_command(Command::Mode(Tab::Analyze));
    harness.run_steps(2);
    harness.state_mut().headless_command(Command::Measure);
    harness.run_steps(2);
    assert!(!harness.state().headless_measuring());
}
