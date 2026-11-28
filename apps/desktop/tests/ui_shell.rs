//! The shell's panels, driven rather than eyeballed.
//!
//! The UI is a draft laid out against `litor_studio_parity_checklist.md`, and
//! most of it is not wired up yet. That makes two things worth checking by
//! machine, because neither is visible in a screenshot:
//!
//! 1. The controls the checklist calls for are actually in the frame.
//! 2. Turning the status tint on does not move the layout — the whole point of
//!    marking unfinished controls with a bar underneath rather than by greying
//!    them out is that the layout you design against is the layout you get.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::ui::{self, Chrome, build};

/// A harness dressed as the app is: Ultima's fonts and styles installed
/// before the first frame. The widgets read their fonts from the theme, and
/// egui's stock faces have no Hangul — under kittest a missing glyph panics.
fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}


/// A panel hosted in a harness, with the draft state it edits.
fn panel(
    chrome: Chrome,
    add: fn(&mut egui::Ui, &Chrome, &mut build::Draft),
) -> Harness<'static, build::Draft> {
    let mut harness = themed().build_ui_state(
        move |ui, draft: &mut build::Draft| {
            ui.set_max_width(280.0);
            add(ui, &chrome, draft);
        },
        build::Draft::default(),
    );
    harness.run();
    harness
}

/// Every widget in the frame, by its rectangle.
fn rects(harness: &Harness<'_, build::Draft>) -> Vec<egui::Rect> {
    harness
        .root()
        .children_recursive()
        // The window node itself has no box; every widget under it does.
        .filter_map(|node| {
            let b = node.accesskit_node().bounding_box()?;
            Some(egui::Rect::from_min_max(
                egui::pos2(b.x0 as f32, b.y0 as f32),
                egui::pos2(b.x1 as f32, b.y1 as f32),
            ))
        })
        .collect()
}

/// The reference panel with nothing loaded, as a fresh document has it.
fn reference(ui: &mut egui::Ui, chrome: &Chrome, draft: &mut build::Draft) {
    let mut refs = litor_desktop::reference::References::default();
    let _ = build::reference(ui, chrome, draft, &mut refs, None);
}

#[test]
fn the_reference_panel_offers_what_working_from_a_photo_needs() {
    let mut harness = panel(Chrome::default(), reference);
    // Checklist §17: three planes, and the controls that make an image a
    // guide rather than a picture.
    for label in ["Front", "Side", "Top", "Lock"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert!(harness.query_by_label("Opacity").is_some());

    harness.get_by_label("Side").click();
    harness.run();
    assert_eq!(harness.state().reference_plane, 1, "clicking a plane selects it");
}

#[test]
fn the_selection_menu_covers_the_p1_select_modes() {
    let mut harness = themed().build_ui(|ui| {
        build::selection_menu(ui, &Chrome::default(), true);
    });
    harness.run();
    // PRD P1 §8, every mode that takes no argument.
    for label in [
        "Same colour",
        "Same type",
        "Same type + colour",
        "Connected",
        "Same submodel",
        "Same step",
        "Visible only",
        "Hidden only",
        "Same rigid body",
        "Same joint branch",
    ] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
}

#[test]
fn the_status_tint_does_not_move_anything() {
    // The promise the chrome makes: turning the switch on tells you what is
    // wired up without changing a single position, so the draft you judge is
    // the draft you get.
    let plain = panel(Chrome { show_state: false }, reference);
    let tinted = panel(Chrome { show_state: true }, reference);

    let (a, b) = (rects(&plain), rects(&tinted));
    assert!(!a.is_empty(), "the panel drew nothing");
    assert_eq!(a.len(), b.len(), "the tint added or removed a widget");
    for (i, (x, y)) in a.iter().zip(&b).enumerate() {
        assert!(
            (x.min - y.min).length() < 0.01 && (x.size() - y.size()).length() < 0.01,
            "widget {i} moved: {x:?} vs {y:?}"
        );
    }
}

#[test]
fn a_dock_keeps_its_width_while_its_contents_change_width() {
    // Orbiting in PHOTO rewrites the camera readout every frame, and the row
    // grows and shrinks with the digits. A dock that took its width from its
    // contents took the viewport and the photograph with it, frame by frame.
    let rows = ["dist 420.00 yaw -51.57°", "dist 2121.22 yaw -200.42° tilt -36.07° and some", "x", "dist 980.5 yaw 12.3° tilt -4.0° wider still"];
    let mut harness = themed().build_ui_state(
        |ui, state: &mut (usize, Vec<(egui::Rect, f32)>)| {
            let row = rows[state.0 % rows.len()];
            let dock = egui::Panel::right("dock")
                .resizable(true)
                .size_range(200.0..=260.0)
                .default_size(220.0)
                .show(ui, |ui| ui::dock_body(ui, |ui| ui.label(egui::RichText::new(row).monospace())));
            state.1.push((dock.response.rect, ui.available_width()));
        },
        (0, Vec::new()),
    );
    for frame in 0..8 {
        harness.state_mut().0 = frame;
        harness.run();
    }
    let seen = &harness.state().1;
    let (dock, rest) = seen[0];
    for (i, (d, r)) in seen.iter().enumerate() {
        assert_eq!(*d, dock, "frame {i}: the dock moved");
        assert_eq!(*r, rest, "frame {i}: the space beside the dock changed");
    }
}

#[test]
fn the_left_dock_tabs_are_distinct_and_include_reference() {
    let labels: Vec<&str> = build::LeftTab::ALL.iter().map(|t| t.label()).collect();
    // UI_STRUCTURE §3.2: parts to add, the model's structure and steps, and a
    // guide — steps and submodels moved here from the inspector.
    for wanted in ["Parts", "Favorites", "Recent", "Collection", "Structure", "Steps", "Reference"] {
        assert!(labels.contains(&wanted), "no {wanted}");
    }
    let mut seen = std::collections::HashSet::new();
    for label in labels {
        assert!(seen.insert(label), "duplicate tab label {label}");
    }
}

#[test]
fn a_pending_value_reads_as_pending_rather_than_as_zero() {
    // A "—" is honest; a 0 g weight or a 0-stud dimension is a lie that looks
    // like data.
    let mut harness = themed().build_ui(|ui| {
        ui::kv_pending(ui, "Torque");
    });
    harness.run();
    assert!(harness.query_by_label("Torque").is_some());
    assert!(harness.query_by_label("—").is_some(), "pending shows a dash, not a number");
}

#[test]
fn every_button_in_the_photo_panels_has_a_name() {
    // A screen reader says a button's name; a button drawn without words —
    // an icon, a glyph — says nothing unless it is given one.
    struct State {
        scene: litor_photo::Scene,
        draft: ui::photo::Draft,
        stage: litor_photo::stage::Stage,
        settings: litor_desktop::settings::Photo,
    }
    let mut harness = themed().build_ui_state(
        |ui, s: &mut State| {
            ui.set_max_width(260.0);
            ui::photo::context(ui, &Chrome::default(), &mut s.draft, &[], &mut s.stage, &[], &mut s.settings, None);
            ui::photo::inspector(ui, &Chrome::default(), &mut s.scene, &mut s.draft, "", &mut s.stage, &mut s.settings);
        },
        State { scene: Default::default(), draft: Default::default(), stage: Default::default(), settings: Default::default() },
    );
    harness.run();
    let mut buttons = 0;
    for node in harness.root().children_recursive() {
        let node = node.accesskit_node();
        if node.role() == egui::accesskit::Role::Button {
            buttons += 1;
            let label = node.label().unwrap_or_default();
            assert!(!label.trim().is_empty(), "a button with no name at {:?}", node.bounding_box());
        }
    }
    assert!(buttons > 10, "the dock drew only {buttons} buttons");
}

// ---------------------------------------------------------------------------
// the shell: rail, bottom tab row, save line, health line
// ---------------------------------------------------------------------------

use litor_desktop::app::Tab;
use litor_desktop::app::shell::{self, BottomTab, Finding, Look};
use litor_desktop::status::SaveState;

#[test]
fn the_rail_names_each_workspace_and_marks_the_current_one() {
    let mut harness = themed().build_ui_state(
        |ui, current: &mut usize| {
            for (index, (glyph, label)) in [
                (ultima_egui::icons::BLOCKS, "Build"),
                (ultima_egui::icons::PERSON_STANDING, "Pose"),
                (ultima_egui::icons::SCALE, "Analyze"),
                (ultima_egui::icons::CAMERA, "Photo"),
            ]
            .into_iter()
            .enumerate()
            {
                if shell::rail_item(ui, glyph, label, *current == index).clicked() {
                    *current = index;
                }
            }
        },
        0usize,
    );
    harness.run();
    for label in ["Build", "Pose", "Analyze", "Photo"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert_eq!(harness.get_by_label("Build").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    harness.get_by_label("Analyze").click();
    harness.run();
    assert_eq!(*harness.state(), 2, "clicking a workspace switches to it");
    assert_eq!(harness.get_by_label("Analyze").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    assert_eq!(harness.get_by_label("Build").accesskit_node().toggled(), Some(egui::accesskit::Toggled::False));
}

#[test]
fn the_bottom_tab_row_picks_a_tab_and_folds_the_panel() {
    struct State {
        chosen: BottomTab,
        open: bool,
    }
    let mut harness = themed().build_ui_state(
        |ui, s: &mut State| {
            let row = shell::tab_row(ui, shell::tabs_for(Tab::Build), s.chosen, s.open, "Step 8 of 19 · Upper body");
            if let Some(tab) = row.picked {
                s.chosen = tab;
            }
            if row.toggle {
                s.open = !s.open;
            }
        },
        State { chosen: BottomTab::Steps, open: false },
    );
    harness.run();
    for label in ["Steps", "Revisions", "Logs"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert!(harness.query_by_label("Poses").is_none(), "BUILD has no Poses tab");

    harness.get_by_label("Logs").click();
    harness.run();
    assert_eq!(harness.state().chosen, BottomTab::Logs);

    harness.get_by_label("Open the panel").click();
    harness.run();
    assert!(harness.state().open);
    assert!(harness.query_by_label("Close the panel").is_some(), "the chevron says what it will do next");
}

#[test]
fn the_save_line_is_one_line_and_only_a_failure_is_a_button() {
    for state in [SaveState::Local, SaveState::Unsaved, SaveState::Saving, SaveState::Failed, SaveState::Offline] {
        let mut harness = themed().build_ui_state(
            move |ui, clicks: &mut usize| {
                if shell::save_status(ui, state).clicked() {
                    *clicks += 1;
                }
            },
            0usize,
        );
        harness.run();
        let node = harness.get_by_label(state.label());
        let role = node.accesskit_node().role();
        if state == SaveState::Failed {
            assert_eq!(role, egui::accesskit::Role::Button);
            node.click();
            harness.run();
            assert_eq!(*harness.state(), 1, "Retry retries");
        } else {
            assert_ne!(role, egui::accesskit::Role::Button, "{state:?} is not something to click");
        }
    }
}

#[test]
fn the_health_line_says_nothing_when_nothing_wants_a_look() {
    let mut quiet = themed().build_ui(|ui| {
        let _ = shell::health_line(ui, &[]);
    });
    quiet.run();
    assert!(
        quiet
            .root()
            .children_recursive()
            .all(|n| n.accesskit_node().role() != egui::accesskit::Role::Button)
    );

    let mut loud = themed().build_ui(|ui| {
        let _ = shell::health_line(
            ui,
            &[Finding { look: Look::Review, count: 31 }, Finding { look: Look::Collisions, count: 2 }],
        );
    });
    loud.run();
    assert!(loud.query_by_label("31 to review · 2 collisions").is_some());
}
