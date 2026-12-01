//! Generate steps and Replace colour, driven rather than eyeballed: the
//! windows' insides over plain data (`ui/generate_steps.rs`,
//! `ui/recolour.rs`), then both in the whole app — previewed, applied, and
//! one undo back. The app tests skip themselves without a GPU adapter.

mod support;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_build::autostep::{Keep, Order};
use litor_desktop::app::command::Command;
use litor_desktop::ui::generate_steps::{self as gen_view, Choices, Outcome, Preview, Reach};
use litor_desktop::ui::parts::Swatch;
use litor_desktop::ui::recolour::{self as colour_view, Action as ColourAction};
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}

// ---------------------------------------------------------------------------
// Generate steps, the panel
// ---------------------------------------------------------------------------

struct Bench {
    choices: Choices,
    selected: usize,
    submodel: Option<&'static str>,
    own_steps: usize,
    outcome: Option<Outcome>,
    preview: Option<Preview>,
    documents: usize,
    pressed: Option<gen_view::Action>,
}

impl Bench {
    fn new() -> Self {
        Self {
            choices: Choices::default(),
            selected: 0,
            submodel: None,
            own_steps: 0,
            outcome: Some(Outcome { steps: 42, parts: 240, assemblies: 3, loose: 0, removed: 1, millis: 12 }),
            preview: Some(Preview { number: 1, total: 42, adds: 6, new: true }),
            documents: 0,
            pressed: None,
        }
    }
}

fn panel(bench: Bench) -> Harness<'static, Bench> {
    let mut harness = themed().with_size(egui::vec2(420.0, 640.0)).build_ui_state(
        |ui, b: &mut Bench| {
            let action = gen_view::panel(
                ui,
                gen_view::View {
                    choices: &mut b.choices,
                    submodel: b.submodel,
                    selected: b.selected,
                    own_steps: b.own_steps,
                    in_last_step: 17,
                    outcome: b.outcome,
                    preview: b.preview,
                    documents: b.documents,
                },
            );
            if action.is_some() {
                b.pressed = action;
            }
        },
        bench,
    );
    harness.run();
    harness
}

#[test]
fn the_choices_are_scope_order_and_how_many_a_step() {
    let mut harness = panel(Bench::new());
    for label in ["Whole model", "Current submodel", "Selected (0)", "Bottom up", "Along connections", "Parts per step, at most"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert!(harness.get_by_label("Current submodel").accesskit_node().is_disabled(), "no submodel being built into");
    assert!(harness.get_by_label("Selected (0)").accesskit_node().is_disabled(), "nothing selected");
    assert_eq!(harness.state().choices.max_parts, litor_build::autostep::DEFAULT_MAX_PARTS);

    harness.get_by_label("Along connections").click();
    harness.run();
    assert_eq!(harness.state().choices.order, Order::Connections);

    harness.state_mut().selected = 5;
    harness.state_mut().submodel = Some("Wing");
    harness.run();
    harness.get_by_label("Selected (5)").click();
    harness.run();
    assert_eq!(harness.state().choices.reach, Reach::Selection);
    harness.get_by_label("Submodel Wing").click();
    harness.run();
    assert_eq!(harness.state().choices.reach, Reach::Submodel);
}

#[test]
fn it_says_what_the_plan_comes_to_and_steps_through_it() {
    let mut harness = panel(Bench::new());
    assert!(harness.query_by_label("42 new steps for 240 parts").is_some());
    assert!(harness.query_by_label("3 submodels built in hand, in steps of their own").is_some());
    assert!(harness.query_by_label("Step 1 of 42 · +6 parts").is_some());
    assert!(harness.get_by_label("Previous").accesskit_node().is_disabled(), "already the first");
    harness.get_by_label("Next").click();
    harness.run();
    assert_eq!(harness.state().pressed, Some(gen_view::Action::Next));

    harness.state_mut().outcome = Some(Outcome { steps: 5, parts: 30, assemblies: 0, loose: 2, removed: 0, millis: 1 });
    harness.state_mut().preview = Some(Preview { number: 9, total: 9, adds: 2, new: false });
    harness.run();
    assert!(
        harness.query_by_label("2 parts are held by nothing built before them and each starts a piece of its own").is_some(),
        "a part nothing holds is said, not hidden"
    );
    assert!(harness.query_by_label("Step 9 of 9 · +2 parts · kept").is_some());
    assert!(harness.get_by_label("Next").accesskit_node().is_disabled());

    harness.get_by_label("Apply").click();
    harness.run();
    assert_eq!(harness.state().pressed, Some(gen_view::Action::Apply));
}

#[test]
fn steps_of_its_own_are_kept_unless_replacing_is_chosen() {
    let mut bench = Bench::new();
    bench.own_steps = 12;
    bench.choices.keep = Keep::LastStep;
    bench.documents = 2;
    let mut harness = panel(bench);
    assert!(harness.query_by_label("This build has 12 steps of its own.").is_some());
    assert!(harness.query_by_label("Keep them · step only the 17 parts in the last step").is_some());
    assert!(
        harness.query_by_label("The 2 instruction documents keep their pages until you review the change in Instructions.").is_some(),
        "documents follow through Review changes, and the window says so"
    );
    harness.get_by_label("Replace them").click();
    harness.run();
    assert_eq!(harness.state().choices.keep, Keep::Replace);
}

#[test]
fn nothing_in_scope_cannot_be_applied() {
    let mut bench = Bench::new();
    bench.outcome = Some(Outcome { steps: 0, parts: 0, assemblies: 0, loose: 0, removed: 0, millis: 0 });
    bench.preview = None;
    let mut harness = panel(bench);
    assert!(harness.query_by_label("Nothing to step: no parts in scope.").is_some());
    assert!(harness.get_by_label("Apply").accesskit_node().is_disabled());
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(harness.state().pressed, Some(gen_view::Action::Cancel));
}

// ---------------------------------------------------------------------------
// Replace colour, the panel
// ---------------------------------------------------------------------------

fn swatch(code: u16, name: &str) -> Swatch {
    Swatch { code, rgb: [100, 100, 100], alpha: 255, name: name.into() }
}

struct Colours {
    reach: Reach,
    from: Option<Swatch>,
    to: Option<Swatch>,
    picking: bool,
    outcome: colour_view::Outcome,
    pressed: Vec<ColourAction>,
}

fn colour_panel(state: Colours) -> Harness<'static, Colours> {
    let in_scope = vec![(swatch(0, "Black"), 312), (swatch(4, "Red"), 20)];
    let palette = vec![swatch(0, "Black"), swatch(1, "Blue"), swatch(4, "Red"), swatch(14, "Yellow")];
    let mut harness = themed().with_size(egui::vec2(400.0, 520.0)).build_ui_state(
        move |ui, s: &mut Colours| {
            let action = colour_view::panel(
                ui,
                colour_view::View {
                    reach: &mut s.reach,
                    submodel: None,
                    selected: 3,
                    from: s.from.as_ref(),
                    to: s.to.as_ref(),
                    in_scope: &in_scope,
                    palette: &palette,
                    picking: s.picking,
                    outcome: &s.outcome,
                },
            );
            if let Some(a) = action {
                s.pressed.push(a);
            }
        },
        state,
    );
    harness.run();
    harness
}

#[test]
fn replace_colour_says_how_many_change_before_anything_does() {
    let mut harness = colour_panel(Colours {
        reach: Reach::Model,
        from: Some(swatch(0, "Black")),
        to: None,
        picking: false,
        outcome: colour_view::Outcome::default(),
        pressed: Vec::new(),
    });
    assert!(harness.query_by_label("Black · 312 parts").is_some(), "the colour to replace and how much of it there is");
    assert!(harness.get_by_label("Replace").accesskit_node().is_disabled(), "no colour to replace it with yet");

    // Blue is offered only in the palette row; Black in both.
    harness.get_by_label("Blue").click();
    harness.run();
    assert_eq!(harness.state().pressed.last(), Some(&ColourAction::To(1)));
    harness.query_all_by_label("Red").next().expect("Red among the model's colours").click();
    harness.run();
    assert_eq!(harness.state().pressed.last(), Some(&ColourAction::From(4)));

    harness.state_mut().to = Some(swatch(1, "Blue"));
    harness.state_mut().outcome = colour_view::Outcome {
        parts: 309,
        locked: 3,
        unmade: vec!["3001".into(), "3020".into(), "3023".into(), "3069b".into()],
        unmade_count: 7,
        unknown: 2,
        has_data: true,
    };
    harness.run();
    assert!(harness.query_by_label("309 parts change from Black to Blue").is_some());
    assert!(
        harness
            .query_by_label("7 of them were never made in Blue — fine to build, not to buy: 3001, 3020, 3023, 3069b, …")
            .is_some(),
        "warned, not refused"
    );
    assert!(harness.query_by_label("3 locked parts stay as they are").is_some());
    assert!(harness.query_by_label("No colour data for 2 of them").is_some());
    assert!(!harness.get_by_label("Replace").accesskit_node().is_disabled());
    harness.get_by_label("Replace").click();
    harness.run();
    assert_eq!(harness.state().pressed.last(), Some(&ColourAction::Apply));
}

#[test]
fn the_same_colour_twice_is_refused_and_the_eyedropper_is_offered() {
    let mut harness = colour_panel(Colours {
        reach: Reach::Model,
        from: Some(swatch(4, "Red")),
        to: Some(swatch(4, "Red")),
        picking: false,
        outcome: colour_view::Outcome::default(),
        pressed: Vec::new(),
    });
    assert!(harness.query_by_label("That is the same colour").is_some());
    assert!(harness.get_by_label("Replace").accesskit_node().is_disabled());
    harness.get_by_label("Pick from the model").click();
    harness.run();
    assert_eq!(harness.state().pressed.last(), Some(&ColourAction::Eyedropper));
    harness.state_mut().picking = true;
    harness.run();
    assert!(harness.query_by_label("Click a part…").is_some(), "the eyedropper says it is out");
    harness.get_by_label("Selected (3)").click();
    harness.run();
    assert_eq!(harness.state().reach, Reach::Selection);
}

// ---------------------------------------------------------------------------
// In the app
// ---------------------------------------------------------------------------

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Two courses of four bricks, all in the one step a new model has: black
/// on the floor, red on top.
fn wall(app: &litor_desktop::app::LitorApp) -> Option<Model> {
    let brick = app.headless_find_part("3001")?;
    let mut model = Model::new();
    for course in 0..2 {
        for i in 0..4 {
            let id = model.allocate_id();
            let colour = if course == 0 { 0 } else { 4 };
            model.insert(PartInstance::on_grid(id, brick, colour, Pos::from_cells(i * 4, course * 3, 0), Orientation::IDENTITY, StepId::FIRST));
        }
    }
    Some(model)
}

#[test]
fn generate_steps_previews_applies_and_undoes_in_one() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let model = wall(harness.state()).expect("a 2 x 4 brick, procedural or from the library");
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::GenerateSteps);
    harness.run_steps(4);
    assert!(harness.query_by_label("Apply").is_some(), "the window is open");
    let before = harness.state().headless_workspace().model().steps().len();
    assert_eq!(before, 1);
    assert!(
        harness.query_all_by_label_contains("for 8 parts").next().is_some(),
        "it says what the plan comes to before anything changes"
    );
    assert_eq!(harness.state().headless_workspace().model().steps().len(), 1, "previewing changes nothing");

    // The viewport is the preview: the floor course built, the top one not
    // yet, until Next walks the plan on.
    let ids: Vec<_> = harness.state().headless_workspace().model().iter().map(|i| i.id).collect();
    let (floor, top) = (ids[0], ids[4]);
    let app = harness.state();
    assert_eq!(app.headless_step_preview(floor), Some((0, 0)), "the preview opens on the first new step");
    assert!(app.headless_drawn_solid(floor));
    let (top_step, _) = app.headless_step_preview(top).expect("previewed");
    assert!(top_step > 0 && !app.headless_drawn_solid(top), "a course up is a later step, not drawn as built");
    for _ in 0..top_step {
        harness.get_by_label("Next").click();
        harness.run_steps(2);
    }
    assert_eq!(harness.state().headless_step_preview(top), Some((top_step, top_step)));
    assert!(harness.state().headless_drawn_solid(top));
    assert_eq!(harness.state().headless_workspace().model().steps().len(), 1, "walking the preview changes nothing");

    harness.get_by_label("Apply").click();
    harness.run_steps(4);
    let model = harness.state().headless_workspace().model();
    assert!(model.steps().len() >= 2, "the wall comes out in steps: {}", model.steps().len());
    assert!(harness.query_by_label("Apply").is_none(), "the window closes");

    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    let model = harness.state().headless_workspace().model();
    assert_eq!(model.steps().len(), 1, "one undo puts the one step back");
    assert!(model.iter().all(|i| i.step == StepId::FIRST));
}

#[test]
fn replace_colour_paints_every_part_of_it_and_undoes_in_one() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let model = wall(harness.state()).expect("a 2 x 4 brick, procedural or from the library");
    harness.state_mut().headless_use_model(model);
    // The colour of the selection is the one replaced.
    harness.state_mut().headless_select_part(0);
    harness.state_mut().headless_command(Command::ReplaceColour);
    harness.run_steps(4);
    assert!(harness.query_by_label("Pick from the model").is_some(), "the window is open");
    assert!(harness.query_all_by_label_contains("· 4 parts").next().is_some(), "four black bricks");
    // Blue, in the palette row.
    harness.query_all_by_label("Blue").last().expect("Blue on offer").click();
    harness.run_steps(3);
    assert!(harness.query_all_by_label_contains("4 parts change from").next().is_some());
    harness.get_by_label("Replace").click();
    harness.run_steps(3);

    let colours = |h: &Harness<'_, litor_desktop::app::LitorApp>| {
        h.state().headless_workspace().model().iter().map(|i| i.color).collect::<Vec<u16>>()
    };
    assert_eq!(colours(&harness), [1, 1, 1, 1, 4, 4, 4, 4], "the black ones, and only those");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(colours(&harness), [0, 0, 0, 0, 4, 4, 4, 4], "one undo puts every one back");
}
