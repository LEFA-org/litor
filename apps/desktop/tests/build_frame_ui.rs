//! BUILD's F, in the whole app: with parts selected it frames them where
//! they are, as ANALYZE's Go to does; with none, the whole model; Shift+F
//! is the whole model always. And View's Perspective and Orthographic.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose brick it builds with.

mod support;

use egui::{Key, Modifiers};
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Two bricks far apart, so that framing one and framing both look at
/// different points.
fn far_apart(app: &LitorApp) -> Option<(Model, [PartInstanceId; 2])> {
    let brick = app.headless_find_part("3001")?;
    let mut model = Model::new();
    let mut ids = [PartInstanceId(0); 2];
    for (i, x) in [0, 400].into_iter().enumerate() {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        ids[i] = id;
    }
    Some((model, ids))
}

fn centre(app: &LitorApp, ids: &[PartInstanceId]) -> glam::Vec3 {
    let (mut lo, mut hi) = (glam::Vec3::splat(f32::MAX), glam::Vec3::splat(f32::MIN));
    for id in ids {
        let (a, b) = app.headless_shown_box(*id).expect("in the model");
        lo = lo.min(a);
        hi = hi.max(b);
    }
    (lo + hi) * 0.5
}

#[test]
fn f_frames_the_selection_or_everything_and_shift_f_everything() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some((model, [a, b])) = far_apart(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(4);
    let both = centre(harness.state(), &[a, b]);
    let one = centre(harness.state(), &[b]);

    // F with one brick selected: the camera looks at that brick.
    harness.state_mut().headless_select(&[b]);
    harness.key_press(Key::F);
    harness.run_steps(2);
    let target = harness.state().headless_camera_target();
    assert!(target.distance(one) < 1.0, "framed on the selection: looking at {target}, it is at {one}");

    // Shift+F: everything, the selection kept.
    harness.key_press_modifiers(Modifiers::SHIFT, Key::F);
    harness.run_steps(2);
    let target = harness.state().headless_camera_target();
    assert!(target.distance(both) < 1.0, "framed on the model: looking at {target}, it is at {both}");
    assert_eq!(harness.state().headless_selection(), [b]);

    // F with nothing selected: everything too.
    harness.state_mut().headless_select(&[b]);
    harness.key_press(Key::F);
    harness.run_steps(2);
    harness.state_mut().headless_select(&[]);
    harness.key_press(Key::F);
    harness.run_steps(2);
    let target = harness.state().headless_camera_target();
    assert!(target.distance(both) < 1.0, "nothing selected, the whole model: looking at {target}");
}

#[test]
fn the_view_menu_s_projection_is_the_camera_s_in_every_workspace() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some((model, _)) = far_apart(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(2);
    assert_eq!(harness.state().headless_projection(), litor_photo::Projection::Perspective);
    harness.state_mut().headless_command(Command::Projection(litor_photo::Projection::Orthographic));
    harness.run_steps(2);
    assert_eq!(harness.state().headless_projection(), litor_photo::Projection::Orthographic);
    // The same camera in PHOTO, whose Projection row is this one.
    harness.state_mut().headless_command(Command::Mode(Tab::Photo));
    harness.run_steps(2);
    assert_eq!(harness.state().headless_projection(), litor_photo::Projection::Orthographic);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_command(Command::Projection(litor_photo::Projection::Perspective));
    harness.run_steps(2);
    assert_eq!(harness.state().headless_projection(), litor_photo::Projection::Perspective);
}
