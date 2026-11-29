//! The window at its smallest, 900 × 600, in every workspace and on Home.
//!
//! The headless screenshots (`examples/screens.rs`) are taken at 1440 × 900,
//! the design's size, and a person looks at them. This is the other end of
//! the range, checked by machine from the accessibility tree rather than by
//! pixels, which differ from GPU to GPU: that the rail, the top bar and the
//! status bar are there, that the docks leave the viewport room, that no
//! control runs off the side of the window, that the viewport's own controls
//! do not sit on top of one another, and that the tools each workspace is
//! for can be reached. `LITOR_SCREENS_SIZE=900x600` draws the same screens
//! for a person to look at.

mod support;

use egui::accesskit::Role;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_desktop::theme::metric;
use support::{SMALLEST, Widget, find, widgets};

/// Inside `outer`, give or take half a point of rounding.
fn inside(inner: egui::Rect, outer: egui::Rect) -> bool {
    outer.expand(0.5).contains_rect(inner)
}

/// What every screen has, Home included: the top bar's controls, all in it.
fn top_bar(all: &[Widget], place: &str) {
    let bar = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(SMALLEST.x, metric::TOP_BAR));
    for label in ["Home", "File", "Edit", "View", "Project", "Help", "Undo · Cmd+Z", "Redo · Shift+Cmd+Z"] {
        let w = find(all, label, place);
        assert!(inside(w.rect, bar), "{place}: {label:?} is at {:?}, outside the top bar", w.rect);
    }
}

/// Nothing runs off the left or right of the window. (Below the window is
/// a different matter: docks and Home scroll.)
fn nothing_off_the_sides(all: &[Widget], place: &str) {
    for w in all {
        assert!(
            w.rect.left() >= -0.5 && w.rect.right() <= SMALLEST.x + 0.5,
            "{place}: {:?} {:?} runs off the side of the window, at {:?}",
            w.role,
            w.label,
            w.rect
        );
    }
}

/// The shell of a workspace: the rail with every workspace and the two
/// buttons at its foot, and the status bar along the bottom.
fn shell(app: &LitorApp, all: &[Widget], place: &str) {
    let layout = app.headless_layout();
    let status = layout.status_bar.unwrap_or_else(|| panic!("{place}: no status bar"));
    assert!(
        (status.bottom() - SMALLEST.y).abs() < 0.5 && (status.width() - SMALLEST.x).abs() < 0.5,
        "{place}: the status bar is at {status:?}"
    );
    let rail = egui::Rect::from_min_max(egui::pos2(0.0, metric::TOP_BAR), egui::pos2(metric::RAIL, status.top()));
    for label in ["Build", "Pose", "Analyze", "Photo", "Manual", "Settings · Cmd+,", "Feedback"] {
        let w = all
            .iter()
            .find(|w| w.label == label && w.rect.center().x < metric::RAIL)
            .unwrap_or_else(|| panic!("{place}: the rail has no {label:?}"));
        assert!(inside(w.rect, rail), "{place}: the rail's {label:?} is at {:?}, outside {rail:?}", w.rect);
    }
}

/// The docks and the viewport between them: side by side, the right dock at
/// its own width, the left one given way only as far as it may, and the
/// viewport left wide enough to work in.
fn docks(app: &LitorApp, place: &str) -> egui::Rect {
    let layout = app.headless_layout();
    let (Some(left), Some(right), Some(viewport)) = (layout.left_dock, layout.right_dock, layout.viewport) else {
        panic!("{place}: a dock or the viewport is missing: {layout:?}");
    };
    assert!((left.left() - metric::RAIL).abs() < 0.5, "{place}: the left dock starts at {}", left.left());
    assert!(left.width() >= metric::NARROW_DOCK - 0.5, "{place}: the left dock is {} wide", left.width());
    assert!(
        (right.width() - metric::RIGHT_DOCK).abs() < 0.5 && (right.right() - SMALLEST.x).abs() < 0.5,
        "{place}: the right dock is at {right:?}"
    );
    assert!(
        left.right() <= viewport.left() + 0.5 && viewport.right() <= right.left() + 0.5,
        "{place}: the docks overlap the viewport: {left:?} {viewport:?} {right:?}"
    );
    // The design's 288 + 300 left the viewport 256 wide here, narrower than
    // either dock.
    assert!(viewport.width() >= 320.0, "{place}: the viewport is only {} wide", viewport.width());
    viewport
}

/// The controls over the viewport, each clear of the others.
fn viewport_controls_apart(all: &[Widget], viewport: egui::Rect, place: &str) {
    // The viewport itself is a widget too, under all of them.
    let over: Vec<&Widget> = all.iter().filter(|w| inside(w.rect, viewport) && w.role != Role::Canvas).collect();
    for (i, a) in over.iter().enumerate() {
        for b in &over[i + 1..] {
            let overlap = a.rect.intersect(b.rect);
            assert!(
                !overlap.is_positive() || overlap.area() < 1.0,
                "{place}: {:?} {:?} and {:?} {:?} overlap over the viewport",
                a.label,
                a.rect,
                b.label,
                b.rect
            );
        }
    }
}

/// `labels` are all on screen, whole, above the status bar.
fn reachable(app: &LitorApp, all: &[Widget], labels: &[&str], place: &str) {
    let floor = app.headless_layout().status_bar.map_or(SMALLEST.y, |s| s.top());
    let on_screen = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(SMALLEST.x, floor));
    for label in labels {
        let w = find(all, label, place);
        assert!(inside(w.rect, on_screen), "{place}: {label:?} is at {:?}, not all on screen", w.rect);
    }
}

#[test]
fn every_workspace_fits_the_smallest_window() {
    let Some(mut harness) = support::app(SMALLEST) else { return };

    // Home, as a first launch opens.
    let all = widgets(&harness);
    top_bar(&all, "Home");
    nothing_off_the_sides(&all, "Home");
    reachable(
        harness.state(),
        &all,
        &["New project · Cmd+N", "Open project · Cmd+O", "Import model · Cmd+I", "Open sample model", "Preferences · Cmd+,"],
        "Home",
    );

    harness.state_mut().headless_load_sample();
    support::settle(&mut harness);
    // What each workspace is for, within reach without scrolling.
    let key_tools: [(Tab, &[&str]); 4] = [
        (Tab::Build, &["Select", "Move", "Rotate", "Colour", "Delete", "Parts", "Structure", "Reset view", "Frame"]),
        (Tab::Pose, &["Run auto rig", "Reset pose", "Joint", "Review", "Reset view"]),
        (Tab::Analyze, &["Connections", "Collision", "Stability", "Recompute", "Reset view"]),
        (Tab::Photo, &["Camera", "Look", "Output", "Take photo", "Thirds", "Reset view"]),
    ];
    for (tab, tools) in key_tools {
        let place = format!("{tab:?}");
        harness.state_mut().headless_command(Command::Mode(tab));
        support::settle(&mut harness);
        let all = widgets(&harness);
        top_bar(&all, &place);
        shell(harness.state(), &all, &place);
        nothing_off_the_sides(&all, &place);
        let viewport = docks(harness.state(), &place);
        viewport_controls_apart(&all, viewport, &place);
        reachable(harness.state(), &all, tools, &place);
    }

    // The manual's documents page is the whole centre, with no docks.
    harness.state_mut().headless_command(Command::Mode(Tab::Instructions));
    support::settle(&mut harness);
    let all = widgets(&harness);
    top_bar(&all, "Manual");
    shell(harness.state(), &all, "Manual");
    nothing_off_the_sides(&all, "Manual");
    reachable(harness.state(), &all, &["Create from steps", "New blank", "Templates"], "Manual");
}

#[test]
fn the_feedback_drawer_gives_way_too() {
    // The drawer takes the left dock's place at 392 wide, which beside the
    // right dock left the viewport 152 at 900.
    let Some(mut harness) = support::app(SMALLEST) else { return };
    harness.state_mut().headless_load_sample();
    harness.state_mut().headless_feedback_open();
    support::settle(&mut harness);
    let all = widgets(&harness);
    nothing_off_the_sides(&all, "Feedback");
    shell(harness.state(), &all, "Feedback");
    docks(harness.state(), "Feedback");
}

#[test]
fn a_selected_part_keeps_its_lock_and_turn_controls_in_the_dock() {
    // The right dock's Selection tab with a part in it: the lock, and the
    // Turn about row of axis and space, all inside the dock.
    use litor_desktop::ui::build::LeftTab;
    use litor_desktop::ui::inspector::Tab as DockTab;
    let Some(mut harness) = support::app(SMALLEST) else { return };
    harness.state_mut().headless_load_sample();
    harness.state_mut().headless_select_part(0);
    harness.state_mut().headless_build_docks(LeftTab::Parts, DockTab::Selection);
    support::settle(&mut harness);
    let all = widgets(&harness);
    nothing_off_the_sides(&all, "Selection");
    let dock = harness.state().headless_layout().right_dock.expect("the right dock");
    let lock = all
        .iter()
        .find(|w| w.label == "Lock" || w.label == "Unlock")
        .unwrap_or_else(|| panic!("no Lock in the Selection tab"));
    assert!(inside(lock.rect, dock), "Lock is at {:?}, outside the dock {dock:?}", lock.rect);
    for label in ["X", "Y", "Z", "World", "Local"] {
        let w = all
            .iter()
            .find(|w| w.label == label && w.rect.center().x > dock.left())
            .unwrap_or_else(|| panic!("the Turn about row has no {label:?}"));
        assert!(
            w.rect.left() >= dock.left() - 0.5 && w.rect.right() <= dock.right() + 0.5,
            "the Turn about row's {label:?} is at {:?}, past the dock's sides {dock:?}",
            w.rect
        );
    }
}

#[test]
fn the_crash_notice_fits_the_smallest_window() {
    // One line of words and two buttons in the bottom-right corner, over
    // Home and over a workspace.
    let Some(mut harness) = support::app(SMALLEST) else { return };
    let log = std::env::temp_dir().join(format!("litor-small-window-crash-{}.log", std::process::id()));
    harness.state_mut().headless_crash_log(&log);
    let window = egui::Rect::from_min_size(egui::Pos2::ZERO, SMALLEST);
    for place in ["Home", "Build"] {
        if place == "Build" {
            harness.state_mut().headless_load_sample();
        }
        support::settle(&mut harness);
        let all = widgets(&harness);
        nothing_off_the_sides(&all, place);
        for label in ["Open crash log", "Dismiss"] {
            let w = find(&all, label, place);
            assert!(inside(w.rect, window), "{place}: {label:?} is at {:?}", w.rect);
        }
    }
}
