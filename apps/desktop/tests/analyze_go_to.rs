//! ANALYZE's Go to, in the whole app: a row of the collision list selects
//! both parts of its pair and frames them, and the Findings tab's Go to
//! selects what its finding is about. And the results it shows, exported.
//!
//! The app is built over a wgpu device with no surface (`support`), so these
//! skip themselves where there is no adapter.

mod support;

use std::time::{Duration, Instant};

use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_desktop::ui::analyze::Kind;
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// A tile pushed through the end wall of a brick, and a brick well away
/// from them, so that framing the pair and framing the model look at
/// different points. Not two bricks in one place: the rig reads a stud
/// inside another part as fitted there, and a pair it holds is not checked.
/// `None` without the LDraw library, whose tile this needs.
fn crowded(app: &LitorApp) -> Option<(Model, [PartInstanceId; 3])> {
    let (brick, tile) = (app.headless_find_part("3001")?, app.headless_find_part("3069b")?);
    let mut model = Model::new();
    let mut ids = [PartInstanceId(0); 3];
    for (i, (part, x, by)) in [(brick, 0, None), (tile, 0, Some(glam::Vec3::new(40.0, 8.0, 0.0))), (brick, 40, None)].into_iter().enumerate() {
        let id = model.allocate_id();
        let mut inst = PartInstance::on_grid(id, part, 4, Pos::from_cells(x, 0, 0), Orientation::IDENTITY, StepId::FIRST);
        if let Some(by) = by {
            inst.placement = litor_model::Placement::from_transform(inst.transform().translated(by));
        }
        model.insert(inst);
        ids[i] = id;
    }
    Some((model, ids))
}

/// Frames until `ready` holds, the collision check having had its pause.
fn until(harness: &mut egui_kittest::Harness<'_, LitorApp>, mut ready: impl FnMut(&egui_kittest::Harness<'_, LitorApp>) -> bool) {
    let start = Instant::now();
    while !ready(harness) {
        if start.elapsed() > Duration::from_secs(20) {
            let names: Vec<String> = support::widgets(harness).into_iter().map(|w| format!("{:?}@{:.0},{:.0}", w.label, w.rect.left(), w.rect.top())).collect();
            panic!("it never came: there is {names:?}");
        }
        harness.step();
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.run_steps(2);
}

/// The Go to buttons in one panel, top first.
fn go_tos_in(harness: &egui_kittest::Harness<'_, LitorApp>, panel: Option<egui::Rect>) -> Vec<support::Widget> {
    let Some(panel) = panel else { return Vec::new() };
    let mut found: Vec<_> =
        support::widgets(harness).into_iter().filter(|w| w.label == "Go to" && panel.contains(w.rect.center())).collect();
    found.sort_by(|a, b| a.rect.top().total_cmp(&b.rect.top()));
    found
}

/// Click the widget drawn at `w`'s place.
fn click(harness: &egui_kittest::Harness<'_, LitorApp>, w: &support::Widget) {
    let at = w.rect.center();
    harness
        .query_all_by_label(&w.label)
        .find(|n| {
            n.accesskit_node().bounding_box().is_some_and(|r| {
                ((r.x0 + r.x1) / 2.0 - f64::from(at.x)).abs() < 1.0 && ((r.y0 + r.y1) / 2.0 - f64::from(at.y)).abs() < 1.0
            })
        })
        .expect("the button drawn there")
        .click();
}

#[test]
fn a_collision_s_go_to_selects_both_parts_and_frames_them() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some((model, [a, b, far])) = crowded(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Analyze));
    harness.state_mut().headless_analyze_result(Kind::Collision);
    harness.state_mut().headless_command(Command::SelectAll);
    let dock = |h: &egui_kittest::Harness<'_, LitorApp>| h.state().headless_layout().right_dock;
    until(&mut harness, |h| !go_tos_in(h, dock(h)).is_empty());
    let rows = go_tos_in(&harness, dock(&harness));
    assert_eq!(rows.len(), 1, "one overlapping pair, one row");
    click(&harness, &rows[0]);
    harness.run_steps(3);

    let app = harness.state();
    let mut selected = app.headless_selection();
    selected.sort_unstable();
    assert_eq!(selected, [a, b], "both parts of the pair, and only them");
    let (alo, ahi) = app.headless_shown_box(a).expect("in the model");
    let (blo, bhi) = app.headless_shown_box(b).expect("in the model");
    let pair = (alo.min(blo) + ahi.max(bhi)) * 0.5;
    let target = app.headless_camera_target();
    assert!(target.distance(pair) < 1.0, "framed on the pair: looking at {target}, the pair is at {pair}");
    let (flo, fhi) = app.headless_shown_box(far).unwrap();
    assert!(target.distance((flo + fhi) * 0.5) > 100.0, "not on the whole model");
}

#[test]
fn the_findings_go_to_for_collisions_selects_the_parts_too() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some((model, [a, b, _])) = crowded(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Analyze));
    harness.state_mut().headless_bottom_tab(litor_desktop::app::shell::BottomTab::Findings);
    until(&mut harness, |h| h.query_by_label("1 collision").is_some());
    // The Findings tab is the bottom panel; the collision's row is first,
    // a collision being worse than the groups it leaves.
    let bottom = |h: &egui_kittest::Harness<'_, LitorApp>| h.state().headless_layout().bottom;
    let rows = go_tos_in(&harness, bottom(&harness));
    let go = rows.first().expect("a finding with Go to");
    click(&harness, go);
    harness.run_steps(3);
    let mut selected = harness.state().headless_selection();
    selected.sort_unstable();
    assert_eq!(selected, [a, b]);
}

#[test]
fn the_results_export_writes_what_analyze_shows_with_its_revision() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some((model, [a, b, _])) = crowded(harness.state()) else { return litor_parts::skip::no_library() };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Analyze));
    until(&mut harness, |h| h.query_by_label("1 collision").is_some());
    let dir = std::env::temp_dir().join(format!("litor-results-{}", std::process::id()));
    let path = dir.join("Crowded.json");
    harness.state_mut().headless_export_center(
        litor_desktop::ui::export::Kind::Analysis,
        litor_build::bom::Scope::All,
        &path,
    );
    let done = harness.state_mut().headless_export_now();
    assert!(matches!(done, litor_desktop::ui::export::Progress::Done { .. }), "{done:?}");
    let json: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&path).expect("written")).expect("JSON");
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(json["schema"], "litor.analysis/1");
    assert_eq!(json["state"], "As built");
    assert_eq!(json["parts"], 3);
    assert_eq!(json["collisions"]["count"], 1);
    let pair = &json["collisions"]["pairs"][0];
    let mut ids = [pair["a"]["id"].as_u64().unwrap(), pair["b"]["id"].as_u64().unwrap()];
    ids.sort_unstable();
    assert_eq!(ids, [a.0, b.0]);
    assert_eq!(pair["b"]["part"], "3069b");
    assert!(json["local_only"].as_str().unwrap().contains("Nothing is sent to LEFA"));
    assert!(json["revision"].as_u64().is_some());
}

#[test]
fn joint_load_says_it_is_estimated_lists_the_joints_and_goes_to_each() {
    let Some(mut harness) = support::app(SIZE) else { return };
    harness.state_mut().headless_load_sample();
    harness.state_mut().headless_command(Command::Mode(Tab::Analyze));
    harness.state_mut().headless_analyze_result(Kind::JointLoad);
    harness.run_steps(4);
    // Without the LDraw library the sample is a tower, and nothing in it turns.
    if harness.state().headless_joint_loads().is_empty() {
        return litor_parts::skip::no_library();
    }
    let dock = |h: &egui_kittest::Harness<'_, LitorApp>| h.state().headless_layout().right_dock;
    until(&mut harness, |h| !h.state().headless_joint_loads().is_empty() && !go_tos_in(h, dock(h)).is_empty());

    let panel = dock(&harness).expect("the result dock");
    assert!(harness.query_by_label("Estimated").is_some(), "the result says it is an estimate");
    assert!(harness.query_all_by_label_contains("Estimates for comparing joints").next().is_some());
    let in_dock = |label: &str| {
        harness.query_all_by_label_contains(label).filter(|n| {
            n.accesskit_node().bounding_box().is_some_and(|r| panel.contains(egui::pos2(r.x0 as f32 + 1.0, r.y0 as f32 + 1.0)))
        }).count()
    };
    assert!(in_dock(" joint") >= 2, "joints are listed by name");
    assert!(in_dock("%") >= 2, "with how loaded each is");
    assert!(
        harness.query_all_by_label_contains("Turns freely · held by something the rig does not see").next().is_some(),
        "the joints made to turn are listed apart"
    );

    let loads = harness.state().headless_joint_loads();
    let rows = go_tos_in(&harness, Some(panel));
    click(&harness, &rows[1]);
    harness.run_steps(3);
    let mut selected = harness.state().headless_selection();
    selected.sort_unstable();
    let mut parts = loads[1].1.to_vec();
    parts.sort_unstable();
    assert_eq!(selected, parts, "the second joint's two parts, and only them");
    let (alo, ahi) = harness.state().headless_shown_box(parts[0]).expect("shown");
    let (blo, bhi) = harness.state().headless_shown_box(parts[1]).expect("shown");
    let target = harness.state().headless_camera_target();
    assert!(target.distance((alo.min(blo) + ahi.max(bhi)) * 0.5) < 1.0, "framed on the joint");
}
