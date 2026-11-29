//! What a screen reader and a keyboard get from the shell.
//!
//! eframe hands the accessibility tree to the OS (accesskit), and kittest
//! reads the same tree, so these tests see what VoiceOver or Narrator would
//! be told: every control has a name (kittest checks that after every
//! `settle`), tabs say which one is current, Tab walks the window in reading
//! order and Space presses what it lands on, Escape closes what was opened,
//! and a problem is said in words, never by a colour alone.
//!
//! The dialogs' own keys (Escape cancels rather than answers) are in
//! `dialogs_ui.rs`.

mod support;

use egui::accesskit::Role;
use egui::{Key, Modifiers};
use egui_kittest::Harness;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use support::{Widget, find, widgets};

/// The design's window: the docks at their own widths.
const DESIGN: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// The sample open in BUILD.
fn sample() -> Option<Harness<'static, LitorApp>> {
    let mut harness = support::app(DESIGN)?;
    harness.state_mut().headless_load_sample();
    support::settle(&mut harness);
    Some(harness)
}

fn focused(harness: &Harness<'_, LitorApp>) -> Option<Widget> {
    widgets(harness).into_iter().find(|w| w.focused)
}

/// Press Tab until `label` has the keyboard, at most `limit` times; the
/// labels passed on the way, in order.
fn tab_to(harness: &mut Harness<'_, LitorApp>, label: &str, limit: usize) -> Vec<String> {
    let mut seen = Vec::new();
    for _ in 0..limit {
        harness.key_press(Key::Tab);
        harness.run_steps(2);
        let now = focused(harness).map(|w| w.label).unwrap_or_default();
        seen.push(now.clone());
        if now == label {
            return seen;
        }
    }
    panic!("Tab never reached {label:?}; it went {seen:?}");
}

#[test]
fn every_control_everywhere_has_a_name() {
    // `settle` fails the test on any control without one; this goes
    // everywhere a first session goes, and names the icon-only controls a
    // screen reader would otherwise call "button".
    let Some(mut harness) = support::app(DESIGN) else { return };
    let home = widgets(&harness);
    for label in ["Home", "Undo · Cmd+Z", "Redo · Shift+Cmd+Z", "Preferences · Cmd+,"] {
        find(&home, label, "Home");
    }
    harness.state_mut().headless_load_sample();
    support::settle(&mut harness);
    let icon_only: [(Tab, &[&str]); 5] = [
        (Tab::Build, &["Select", "Move", "Rotate", "Colour", "Delete", "Snap", "Connect", "Collision", "Reset view", "Frame", "Close this model", "Start a new model"]),
        (Tab::Pose, &["More rig actions", "Reset view", "Frame"]),
        (Tab::Analyze, &["Reset view", "Frame"]),
        (Tab::Photo, &["Add to the stage", "Shot actions", "Lock camera", "Camera", "Light", "Arrange"]),
        (Tab::Instructions, &["Settings · Cmd+,", "Feedback"]),
    ];
    for (tab, labels) in icon_only {
        harness.state_mut().headless_command(Command::Mode(tab));
        support::settle(&mut harness);
        let all = widgets(&harness);
        for label in labels {
            find(&all, label, &format!("{tab:?}"));
        }
    }
    // And over the workspace: Preferences and the command palette.
    harness.state_mut().headless_command(Command::Preferences);
    support::settle(&mut harness);
    harness.state_mut().headless_command(Command::Preferences);
    harness.state_mut().headless_command(Command::Palette);
    support::settle(&mut harness);
}

#[test]
fn the_rail_says_which_workspace_is_current() {
    let Some(mut harness) = sample() else { return };
    let rail = ["Build", "Pose", "Analyze", "Photo", "Manual"];
    for (tab, current) in [Tab::Pose, Tab::Analyze, Tab::Photo, Tab::Instructions, Tab::Build].into_iter().zip([1, 2, 3, 4, 0]) {
        harness.state_mut().headless_command(Command::Mode(tab));
        support::settle(&mut harness);
        let all = widgets(&harness);
        for (i, label) in rail.iter().enumerate() {
            let w = all
                .iter()
                .find(|w| w.role == Role::Tab && w.label == *label && w.rect.center().x < 60.0)
                .unwrap_or_else(|| panic!("no rail tab {label:?}"));
            assert_eq!(w.selected, Some(i == current), "in {tab:?}, the rail's {label:?} says selected = {:?}", w.selected);
        }
    }
}

#[test]
fn tab_walks_the_window_in_reading_order_and_space_presses() {
    let Some(mut harness) = sample() else { return };
    assert!(focused(&harness).is_none(), "something has the keyboard before anyone pressed a key");
    // The top bar from its left, then the rail top to bottom, then the
    // left dock. (The status bar comes between the top bar and the rail: it
    // is laid out before the rail so that it spans the window.)
    let walked = tab_to(&mut harness, "Parts", 60);
    let at = |label: &str| {
        walked.iter().position(|l| l == label).unwrap_or_else(|| panic!("Tab skipped {label:?}: {walked:?}"))
    };
    assert_eq!(walked[0], "Home", "Tab starts at the top left: {walked:?}");
    let order = ["Home", "File", "Edit", "View", "Project", "Help", "Build", "Pose", "Analyze", "Photo", "Manual", "Parts"];
    for pair in order.windows(2) {
        assert!(at(pair[0]) < at(pair[1]), "{:?} comes after {:?}: {walked:?}", pair[0], pair[1]);
    }

    // Shift+Tab goes back the way it came.
    harness.key_press_modifiers(Modifiers::SHIFT, Key::Tab);
    harness.run_steps(2);
    let back = focused(&harness).map(|w| w.label);
    assert_eq!(back.as_deref(), Some(walked[walked.len() - 2].as_str()), "Shift+Tab did not go back one");

    // A workspace, by keyboard alone: Tab to it and press Space.
    let mut harness = sample().expect("the GPU was there a moment ago");
    tab_to(&mut harness, "Photo", 60);
    harness.key_press(Key::Space);
    support::settle(&mut harness);
    assert_eq!(harness.state().headless_tab(), Tab::Photo, "Space on the rail's Photo did not open PHOTO");
}

#[test]
fn escape_closes_the_command_palette_and_preferences() {
    let Some(mut harness) = sample() else { return };
    let palette = "Search actions, parts and places";

    harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
    support::settle(&mut harness);
    let field = focused(&harness).expect("the palette's field has the keyboard");
    assert_eq!(field.label, palette, "the palette's search field is named");
    harness.key_press(Key::Escape);
    support::settle(&mut harness);
    assert!(widgets(&harness).iter().all(|w| w.label != palette), "Escape left the palette open");

    harness.key_press_modifiers(Modifiers::COMMAND, Key::Comma);
    support::settle(&mut harness);
    let open = |h: &Harness<'_, LitorApp>| widgets(h).iter().any(|w| w.role == Role::Tab && w.label == "General");
    assert!(open(&harness), "Cmd+, did not open Preferences");
    harness.key_press(Key::Escape);
    support::settle(&mut harness);
    assert!(!open(&harness), "Escape left Preferences open");
}

#[test]
fn a_problem_is_said_in_words_not_only_in_colour() {
    let Some(mut harness) = sample() else { return };

    // The status line paints a failure red, and says it: the sentence is the
    // control's name, and it carries the words the line is classified by.
    let failure = "Could not write the file — the disk is full";
    harness.state_mut().headless_say(failure);
    support::settle(&mut harness);
    let all = widgets(&harness);
    let line = find(&all, failure, "the status bar");
    assert_eq!(litor_desktop::status::classify(&line.label), litor_desktop::status::Kind::Error);

    // ANALYZE's results: a coloured dot marks the ones that want a look, and
    // the result itself is in words beside it, which a screen reader hears
    // as the row's description.
    harness.state_mut().headless_command(Command::Mode(Tab::Analyze));
    support::settle(&mut harness);
    let all = widgets(&harness);
    for label in ["Connections", "Collision", "Weight", "Centre of mass", "Ground contact", "Stability"] {
        let row = all
            .iter()
            .find(|w| w.label == label && w.role == Role::Button && w.rect.center().x < 400.0)
            .unwrap_or_else(|| panic!("ANALYZE has no {label:?} row"));
        let said = row.description.as_deref().unwrap_or_default();
        assert!(said.chars().any(char::is_alphanumeric), "the {label:?} row says nothing in words: {said:?}");
    }
}

