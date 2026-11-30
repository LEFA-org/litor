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
fn the_left_dock_is_parts_or_structure() {
    // The redesign's two faces. Favorites, Recent and Collection are sources
    // in the Parts tab's select; steps live in the bottom panel; reference
    // images behind Structure's More.
    let labels: Vec<&str> = build::LeftTab::ALL.iter().map(|t| t.label()).collect();
    assert_eq!(labels, ["Parts", "Structure"]);
}

#[test]
fn the_parts_select_offers_every_source_and_then_the_categories() {
    use litor_desktop::ui::parts::{self, MenuEntry, Source};
    let item = |value: Source, label: &str, on: bool| MenuEntry::Item { value, label: label.into(), count: None, on };
    let entries = vec![
        item(Source::Library, "All parts", true),
        item(Source::Favourites, "Favorites", false),
        item(Source::Recent, "Recent", false),
        item(Source::Collection, "Collection", false),
        MenuEntry::Separator,
        MenuEntry::Heading("Categories".into()),
        item(Source::Library, "Brick", false),
    ];
    let mut harness = themed().build_ui_state(
        move |ui, picked: &mut Option<Source>| {
            ui.set_max_width(256.0);
            if let Some(source) = parts::source_select(ui, "test.source", "All parts · Brick", &entries) {
                *picked = Some(source);
            }
        },
        None,
    );
    harness.run();
    // One field, naming where the parts come from.
    harness.get_by_label("All parts · Brick").click();
    harness.run();
    for wanted in ["Favorites", "Recent", "Collection", "Categories", "Brick"] {
        assert!(harness.query_by_label(wanted).is_some(), "the menu has no {wanted}");
    }
    harness.get_by_label("Recent").click();
    harness.run();
    assert_eq!(*harness.state(), Some(Source::Recent));
}

#[test]
fn the_parts_grid_lays_out_only_what_is_on_screen() {
    use litor_desktop::ui::parts::{self, Tile};
    // Twenty-five thousand parts, the size of the library: the grid must ask
    // for a screenful of tiles, not for all of them.
    let mut harness = themed().with_size(egui::vec2(256.0, 600.0)).build_ui_state(
        |ui, asked: &mut usize| {
            *asked = 0;
            let out = parts::tile_grid(
                ui,
                "test.grid",
                25_000,
                (true, true),
                |i| {
                    *asked += 1;
                    Tile {
                        name: format!("Brick {i}"),
                        number: format!("{}", 3000 + i),
                        chosen: i == 0,
                        favourite: i == 1,
                        ..Tile::default()
                    }
                },
                |_, _| {},
            );
            assert_eq!(out.visible.len(), *asked);
        },
        0usize,
    );
    harness.run();
    let asked = *harness.state();
    assert!(asked > 0 && asked < 60, "the grid asked for {asked} tiles");
    assert_eq!(asked % 3, 0, "three to a row");
    assert!(harness.query_by_label("Brick 0 3000").is_some(), "a tile is named by its name and number");
}

#[test]
fn the_colour_in_hand_has_the_ring_and_the_rest_do_not() {
    use litor_desktop::ui::parts::{self, Swatch};
    let swatches = vec![
        Swatch { code: 4, rgb: [201, 26, 9], alpha: 255, name: "Red".into() },
        Swatch { code: 14, rgb: [242, 205, 55], alpha: 255, name: "Yellow".into() },
        Swatch { code: 36, rgb: [201, 26, 9], alpha: 128, name: "Trans-Red".into() },
    ];
    let mut harness = themed().build_ui_state(
        move |ui, active: &mut u16| {
            ui.set_max_width(256.0);
            if let Some(code) = parts::swatch_row(ui, &swatches, *active, |_, _| {}) {
                *active = code;
            }
        },
        4u16,
    );
    harness.run();
    use egui::accesskit::Toggled;
    assert_eq!(harness.get_by_label("Red").accesskit_node().toggled(), Some(Toggled::True));
    assert_eq!(harness.get_by_label("Yellow").accesskit_node().toggled(), Some(Toggled::False));
    harness.get_by_label("Yellow").click();
    harness.run();
    assert_eq!(*harness.state(), 14);
}

/// A model with an assembly inside an assembly, and a hidden part.
fn sample_model() -> litor_model::Model {
    use litor_model::{Model, Orientation, PartId, PartInstance, PartInstanceId, Placement, Pos, StepId, SubmodelId};
    let mut model = Model::new();
    let body = model.add_submodel("Body", Some(SubmodelId::ROOT));
    let chest = model.add_submodel("Chest", Some(body));
    for (id, sub, hidden) in [(1, SubmodelId::ROOT, false), (2, body, false), (3, chest, true)] {
        model.insert(PartInstance {
            id: PartInstanceId(id),
            part: PartId(id as u16),
            color: 4,
            placement: Placement::Grid { pos: Pos::new(id as i32 * 20, 0, 0), orient: Orientation::IDENTITY },
            step: StepId::FIRST,
            submodel: sub,
            hidden,
            slot: None,
        });
    }
    model
}

#[test]
fn the_structure_tab_is_a_tree_with_its_actions_and_a_footer() {
    use litor_desktop::ui::structure::{self, StructureAction, TreeInput, TreeState};
    struct State {
        model: litor_model::Model,
        tree: TreeState,
        asked: Vec<StructureAction>,
    }
    let mut harness = themed().with_size(egui::vec2(280.0, 600.0)).build_ui_state(
        |ui, s: &mut State| {
            ui.set_max_width(280.0);
            let input = TreeInput {
                model: &s.model,
                name: &|p| format!("Brick {}", p.0),
                selected: &|_| false,
                active: None,
                isolate: false,
                has_selection: false,
            };
            if let Some(a) = structure::structure(ui, &mut s.tree, &input) {
                s.asked.push(a);
            }
            if let Some(a) = structure::footer(ui, &s.model) {
                s.asked.push(a);
            }
        },
        State { model: sample_model(), tree: TreeState::default(), asked: Vec::new() },
    );
    harness.run();
    // The Model row's actions, each named.
    for wanted in ["New submodel", "Make submodel", "More"] {
        assert!(harness.query_by_label(wanted).is_some(), "no {wanted}");
    }
    // The tree: the model open, its submodel folded, its own part under it.
    assert_eq!(harness.query_all_by_label("Model").count(), 2, "the Model row, and the model at the root of the tree");
    for wanted in ["Body", "Brick 1"] {
        assert!(harness.query_by_label(wanted).is_some(), "the tree has no {wanted}");
    }
    assert!(harness.query_by_label("Chest").is_none(), "a folded submodel hides what is inside it");
    // Nothing hidden is lost: the footer counts it and offers the way back.
    assert!(harness.query_by_label("2 submodels · 1 hidden").is_some(), "zero counts are left out");
    // The Model row's eye, and the footer's button: something is hidden.
    assert_eq!(harness.query_all_by_label("Show all").count(), 2, "something is hidden, so the footer offers Show all");

    harness.get_by_label("Body").click();
    harness.run();
    assert!(harness.state().asked.iter().any(|a| matches!(a, StructureAction::Focus(_))), "clicking a submodel focuses it");
    let body = harness.state().model.submodels().iter().find(|s| s.name == "Body").map(|s| s.id).unwrap();
    harness.state_mut().tree.expanded.insert(body);
    harness.run();
    assert!(harness.query_by_label("Chest").is_some(), "an open submodel shows what is inside it");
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
            let mut docks = ui::photo::Docks {
                scene: &mut s.scene,
                stage: &mut s.stage,
                draft: &mut s.draft,
                settings: &mut s.settings,
                shots: &[],
                poses: &[],
                status: "",
                rendering: None,
            };
            ui::photo::context(ui, &mut docks);
            ui::photo::inspector(ui, &mut docks);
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

// ---------------------------------------------------------------------------
// BUILD's right dock
// ---------------------------------------------------------------------------

use litor_desktop::ui::inspector as dock;
use litor_model::{PartId, PartInstanceId, StepId};

/// The dock's content width: 300 less 16 either side.
const DOCK_CONTENT: f32 = 268.0;

#[test]
fn the_right_dock_has_three_tabs_and_they_fit_the_dock() {
    let mut harness = themed().build_ui_state(
        |ui, tab: &mut dock::Tab| {
            ui.set_max_width(DOCK_CONTENT);
            // The widest badge there is.
            dock::tabs(ui, tab, Some(100));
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
            actions: vec![dock::RowButton::new(
                "Move apart",
                "Nudge it out",
                dock::ConnectionAction::MoveApart(PartInstanceId(142), PartInstanceId(150)),
            )],
            locked: false,
        },
        dock::ConnectionRow {
            relation: dock::Relation::Connected,
            title: "Brick 2 x 4  #P-0131".into(),
            meta: "4 stud".into(),
            other: Some(PartInstanceId(131)),
            actions: vec![
                dock::RowButton::new(
                    "Unlock",
                    "Unlock it",
                    dock::ConnectionAction::Lock(PartInstanceId(142), PartInstanceId(131), false),
                ),
                dock::RowButton::unavailable(
                    "Disconnect",
                    "Locked — unlock it first",
                    dock::ConnectionAction::Disconnect(PartInstanceId(142), PartInstanceId(131)),
                ),
            ],
            locked: true,
        },
        dock::ConnectionRow {
            relation: dock::Relation::ToReview,
            title: "Plate 2 x 2  #P-0151".into(),
            meta: "Candidate · connectors stop 0.8 LDU short".into(),
            other: Some(PartInstanceId(151)),
            actions: vec![
                dock::RowButton::new(
                    "Connect",
                    "Move it",
                    dock::ConnectionAction::Seat(PartInstanceId(142), [0.0, 0.8, 0.0]),
                ),
                dock::RowButton::new(
                    "Reject",
                    "Stop suggesting it",
                    dock::ConnectionAction::Reject(PartInstanceId(142), PartInstanceId(151)),
                ),
            ],
            locked: false,
        },
        dock::ConnectionRow {
            relation: dock::Relation::Rejected,
            title: "Tile 1 x 2  #P-0160".into(),
            meta: dock::rejected_on(1_795_867_200),
            other: Some(PartInstanceId(160)),
            actions: vec![dock::RowButton::new(
                "Restore",
                "Suggest it again",
                dock::ConnectionAction::Restore(PartInstanceId(142), PartInstanceId(160)),
            )],
            locked: false,
        },
    ];
    let mut harness = themed().with_size(egui::vec2(400.0, 1100.0)).build_ui_state(
        move |ui, out: &mut Vec<dock::ConnectionAction>| {
            ui.set_max_width(DOCK_CONTENT);
            if let Some(a) = dock::connections(ui, &rows) {
                out.push(a);
            }
        },
        Vec::new(),
    );
    harness.run();
    for heading in ["To review", "Connected", "Collision", "Rejected"] {
        assert!(harness.query_by_label(heading).is_some(), "no {heading} group");
    }
    for absent in ["Contact only", "Near, not connected"] {
        assert!(harness.query_by_label(absent).is_none(), "an empty group, {absent}, is drawn");
    }
    assert!(harness.query_by_label_contains("neither holds parts together").is_some());
    assert!(harness.query_by_label("You rejected this on 28 Nov 2026").is_some());

    harness.get_by_label("Connect").click();
    harness.run();
    assert!(matches!(harness.state().last(), Some(dock::ConnectionAction::Seat(PartInstanceId(142), _))));
    harness.get_by_label("Reject").click();
    harness.run();
    assert_eq!(
        harness.state().last(),
        Some(&dock::ConnectionAction::Reject(PartInstanceId(142), PartInstanceId(151)))
    );
    harness.get_by_label("Restore").click();
    harness.run();
    assert_eq!(
        harness.state().last(),
        Some(&dock::ConnectionAction::Restore(PartInstanceId(142), PartInstanceId(160)))
    );
    harness.get_by_label("Unlock").click();
    harness.run();
    assert_eq!(
        harness.state().last(),
        Some(&dock::ConnectionAction::Lock(PartInstanceId(142), PartInstanceId(131), false))
    );
    // A locked connection cannot be taken apart: the button is there, and
    // says why it does nothing.
    let clicks = harness.state().len();
    harness.get_by_label("Disconnect").click();
    harness.run();
    assert_eq!(harness.state().len(), clicks, "a locked connection was disconnected");
    harness.get_by_label("Move apart").click();
    harness.run();
    assert_eq!(
        harness.state().last(),
        Some(&dock::ConnectionAction::MoveApart(PartInstanceId(142), PartInstanceId(150)))
    );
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

#[test]
fn the_logo_is_a_button_that_answers_a_click() {
    let mut harness = themed().build_ui_state(
        |ui, clicks: &mut u32| {
            let logo = shell::logo_tile(ui);
            logo.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Home"));
            if logo.clicked() {
                *clicks += 1;
            }
        },
        0,
    );
    harness.run();
    harness.get_by_label("Home").click();
    harness.run();
    assert_eq!(*harness.state(), 1, "a click on the logo is a click, so the shell can go Home");
}

// ---------------------------------------------------------------------------
// the window's own frame: the caption buttons, where Litor draws them
// ---------------------------------------------------------------------------

use litor_desktop::app::window_frame::{self, Caption, WindowChrome};

/// The right end of the top bar as `LitorApp::top_bar` lays it out: a bar
/// the window's width and 56 high, filled right to left from the caption
/// buttons. The state is whether the window is maximised and what the
/// buttons have asked of it.
struct Bar {
    chrome: WindowChrome,
    maximized: bool,
    asked: Vec<egui::ViewportCommand>,
}

const BAR_WIDTH: f32 = 1440.0;
/// kittest hosts the ui inside an 8 point margin.
const HARNESS_MARGIN: f32 = 8.0;

fn top_bar(chrome: WindowChrome) -> Harness<'static, Bar> {
    let mut harness = themed()
        .with_size(egui::vec2(BAR_WIDTH, litor_desktop::theme::metric::TOP_BAR) + egui::Vec2::splat(2.0 * HARNESS_MARGIN))
        .build_ui_state(
            |ui, bar: &mut Bar| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if let Some(caption) = window_frame::caption_buttons(ui, bar.chrome, bar.maximized) {
                        let command = caption.command(bar.maximized);
                        // What the window would do with it.
                        if let egui::ViewportCommand::Maximized(m) = command {
                            bar.maximized = m;
                        }
                        bar.asked.push(command);
                    }
                    ui.add_space(12.0);
                    let _ = ui.button("Share to LEFA");
                });
            },
            Bar { chrome, maximized: false, asked: Vec::new() },
        );
    harness.run();
    harness
}

fn rect_of(harness: &Harness<'_, Bar>, label: &str) -> egui::Rect {
    let b = harness.get_by_label(label).accesskit_node().bounding_box().expect("a control has a box");
    egui::Rect::from_min_max(egui::pos2(b.x0 as f32, b.y0 as f32), egui::pos2(b.x1 as f32, b.y1 as f32))
}

#[test]
fn the_windows_bar_ends_in_three_caption_buttons_that_ask_the_window() {
    let mut harness = top_bar(WindowChrome::Windows);
    for label in ["Minimise", "Maximise", "Close"] {
        assert_eq!(harness.get_by_label(label).accesskit_node().role(), egui::accesskit::Role::Button, "{label}");
    }
    // 46 wide, the bar's full height, side by side with no gaps, and Close
    // in the window's corner.
    let (min, max, close) = (rect_of(&harness, "Minimise"), rect_of(&harness, "Maximise"), rect_of(&harness, "Close"));
    for r in [min, max, close] {
        assert_eq!(r.width(), window_frame::CAPTION_WIDTH);
        assert_eq!(r.height(), litor_desktop::theme::metric::TOP_BAR);
        assert_eq!(r.top(), HARNESS_MARGIN);
    }
    assert_eq!(min.right(), max.left());
    assert_eq!(max.right(), close.left());
    assert_eq!(close.right(), HARNESS_MARGIN + BAR_WIDTH);
    // Share to LEFA comes before them, never under them.
    assert!(rect_of(&harness, "Share to LEFA").right() < min.left());

    harness.get_by_label("Maximise").click();
    harness.run();
    assert_eq!(harness.state().asked, vec![egui::ViewportCommand::Maximized(true)]);
    assert!(harness.query_by_label("Maximise").is_none(), "a maximised window offers Restore");
    harness.get_by_label("Restore down").click();
    harness.run();
    assert_eq!(harness.state().asked.last(), Some(&egui::ViewportCommand::Maximized(false)));
    assert!(harness.query_by_label("Maximise").is_some());

    harness.get_by_label("Minimise").click();
    harness.run();
    assert_eq!(harness.state().asked.last(), Some(&egui::ViewportCommand::Minimized(true)));
    // Close asks what the system's close asks, so the app's unsaved-work
    // guard sees it the same way.
    harness.get_by_label("Close").click();
    harness.run();
    assert_eq!(harness.state().asked.last(), Some(&egui::ViewportCommand::Close));
    assert_eq!(Caption::Close.command(false), egui::ViewportCommand::Close);
}

#[test]
fn the_mac_bar_has_no_caption_buttons() {
    let harness = top_bar(WindowChrome::Mac);
    for label in ["Minimise", "Maximise", "Restore down", "Close"] {
        assert!(harness.query_by_label(label).is_none(), "{label} is the traffic lights' job on a Mac");
    }
    assert!(harness.query_by_label("Share to LEFA").is_some());
}
