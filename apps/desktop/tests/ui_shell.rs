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
// BUILD's right dock
// ---------------------------------------------------------------------------

use litor_desktop::ui::inspector as dock;
use litor_model::{PartId, PartInstanceId, StepId};

/// The dock's content width: 240 less 16 either side.
const DOCK_CONTENT: f32 = 208.0;

#[test]
fn the_right_dock_has_three_tabs_and_they_fit_the_dock() {
    let mut harness = themed().build_ui_state(
        |ui, tab: &mut dock::Tab| {
            ui.set_max_width(DOCK_CONTENT);
            dock::tabs(ui, tab, Some(7));
        },
        dock::Tab::default(),
    );
    harness.run();
    // Steps left the dock for the bottom panel; these three are what is left.
    let mut rects = Vec::new();
    for label in ["In model", "Selection", "Connections"] {
        let node = harness.get_by_label(label);
        let b = node.accesskit_node().bounding_box().expect("a tab has a box");
        rects.push((b.x0 as f32, b.x1 as f32));
    }
    assert!(harness.query_by_label("Steps").is_none(), "Steps belongs to the bottom panel now");
    // The row may reach half the dock's 16 px inset out on either side.
    let right = rects[0].0 + DOCK_CONTENT + 16.0;
    for (i, (x0, x1)) in rects.iter().enumerate() {
        assert!(*x1 <= right + 0.5, "tab {i} runs past the dock: {x1} > {right}");
        if i > 0 {
            assert!(*x0 >= rects[i - 1].1, "tab {i} overlaps the one before it");
        }
    }
    assert_eq!(*harness.state(), dock::Tab::InModel, "In model is where the dock opens");
    harness.get_by_label("Connections").click();
    harness.run();
    assert_eq!(*harness.state(), dock::Tab::Connections);
}

fn group(id: u32, number: usize, current: bool, parts: usize, total: usize) -> dock::StepGroup {
    dock::StepGroup {
        id: StepId(id),
        number,
        name: format!("Step name {number}"),
        current,
        open: parts > 0,
        parts: (0..parts)
            .map(|i| dock::PartRow {
                id: PartInstanceId((id as u64) * 100 + i as u64),
                part: PartId(0),
                name: format!("Brick {id}.{i}"),
                thumb: None,
                selected: id == 8 && i == 0,
                hidden: false,
            })
            .collect(),
        total,
    }
}

#[test]
fn in_model_lists_parts_by_step_and_says_how_many_more() {
    let groups = vec![group(7, 7, false, 0, 12), group(8, 8, true, dock::FIRST_ROWS, dock::FIRST_ROWS + 24)];
    let mut harness = themed().build_ui_state(
        move |ui, out: &mut Vec<dock::ListAction>| {
            ui.set_max_width(DOCK_CONTENT);
            if let Some(a) = dock::step_list(ui, &groups, None) {
                out.push(a);
            }
        },
        Vec::new(),
    );
    harness.run();
    assert!(harness.query_by_label("7 Step name 7").is_some(), "a closed step is still listed");
    assert!(harness.query_by_label("Brick 8.0").is_some(), "the current step's parts are listed");
    assert!(harness.query_by_label("Brick 7.0").is_none(), "a closed step's parts are not");
    assert!(harness.query_by_label("24 more in this step").is_some());

    harness.get_by_label("Brick 8.3").click();
    harness.run();
    assert_eq!(harness.state().last(), Some(&dock::ListAction::Select(PartInstanceId(803))));
    harness.get_by_label("7 Step name 7").click();
    harness.run();
    assert_eq!(harness.state().last(), Some(&dock::ListAction::Toggle(StepId(7))));
    harness.get_by_label("24 more in this step").click();
    harness.run();
    assert_eq!(harness.state().last(), Some(&dock::ListAction::ShowAll(StepId(8))));
}

#[test]
fn connections_are_grouped_and_never_merged() {
    let rows = vec![
        dock::ConnectionRow {
            relation: dock::Relation::Collision,
            title: "Plate 2 x 2  #P-0150".into(),
            meta: "Overlaps by up to 1.6 LDU".into(),
            other: Some(PartInstanceId(150)),
            action: None,
        },
        dock::ConnectionRow {
            relation: dock::Relation::Connected,
            title: "Brick 2 x 4  #P-0131".into(),
            meta: "4 stud".into(),
            other: Some(PartInstanceId(131)),
            action: None,
        },
        dock::ConnectionRow {
            relation: dock::Relation::ToReview,
            title: "Not joined yet".into(),
            meta: "Its connectors stop 0.8 LDU short of a mate".into(),
            other: None,
            action: Some((
                "Connect",
                "Move it".into(),
                dock::ConnectionAction::Seat(PartInstanceId(142), [0.0, 0.8, 0.0]),
            )),
        },
    ];
    let mut harness = themed().build_ui_state(
        move |ui, out: &mut Vec<dock::ConnectionAction>| {
            ui.set_max_width(DOCK_CONTENT);
            if let Some(a) = dock::connections(ui, &rows) {
                out.push(a);
            }
        },
        Vec::new(),
    );
    harness.run();
    for heading in ["To review", "Connected", "Collision"] {
        assert!(harness.query_by_label(heading).is_some(), "no {heading} group");
    }
    for absent in ["Contact only", "Near, not connected"] {
        assert!(harness.query_by_label(absent).is_none(), "an empty group, {absent}, is drawn");
    }
    assert!(harness.query_by_label_contains("neither holds parts together").is_some());

    harness.get_by_label("Connect").click();
    harness.run();
    assert!(matches!(harness.state().last(), Some(dock::ConnectionAction::Seat(PartInstanceId(142), _))));
    harness.get_by_label("Select Brick 2 x 4  #P-0131").click();
    harness.run();
    assert_eq!(harness.state().last(), Some(&dock::ConnectionAction::Select(PartInstanceId(131))));
}

#[test]
fn a_value_the_selection_disagrees_on_reads_as_a_dash() {
    let mut harness = themed().build_ui(|ui| {
        ui.set_max_width(DOCK_CONTENT);
        let axis = |name, value| dock::Axis {
            name,
            value,
            suffix: " st",
            speed: 1.0,
            decimals: 2,
            editable: true,
            tip: "",
            why_not: "",
        };
        let _ = dock::axes(ui, "Position", [axis("X", None), axis("Y", Some(12.0)), axis("Z", None)]);
    });
    harness.run();
    assert!(harness.query_by_label("X —").is_some(), "mixed X is a dash");
    assert!(harness.query_by_label("Position Y").is_some(), "a shared Y can be typed");
}

#[test]
fn the_selection_footer_says_why_it_cannot_delete() {
    let mut harness = themed().build_ui(|ui| {
        ui.set_max_width(DOCK_CONTENT);
        let _ = dock::footer(ui, None, Some("Nothing to delete"));
    });
    harness.run();
    assert!(!harness.get_by_label("Duplicate").accesskit_node().is_disabled());
    assert!(harness.get_by_label("Delete").accesskit_node().is_disabled());
}
