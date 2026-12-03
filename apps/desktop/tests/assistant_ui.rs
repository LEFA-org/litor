//! The Assistant in BUILD (LITOR-09-13): a request typed in, proposals that
//! say why and with what numbers, a tick on every change, what cannot be
//! applied greyed with its reason, Apply selected as one edit, and Undo.
//!
//! The panel is drawn from plain data and driven on its own; the last test
//! drives the whole app, and skips itself where there is no GPU or no LDraw
//! library.

mod support;

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::app::Tab;
use litor_desktop::app::command::Command;
use litor_desktop::ui::assistant::{self as panel, Action, AiCard, CardView, ItemView, ResultView};
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}

fn item(text: &str, applicable: bool, why: Option<&str>) -> ItemView {
    ItemView {
        text: text.into(),
        applicable,
        why_not: why.map(str::to_owned),
        warnings: vec![],
        checks: vec!["+ The part is in the library".into()],
    }
}

fn card() -> CardView {
    CardView {
        key: "k".into(),
        title: "Add Plate 1 x 8 across the join".into(),
        reason: "Two blocks hang on one stud each.".into(),
        figures: vec!["Estimated to hold: 8 to 40 N·mm".into()],
        items: vec![
            item("Add 3460 Plate 1 x 8", true, None),
            item("Add 3710 Plate 1 x 4", true, None),
            item("Add 9999 Nothing", false, Some("The library has no part 9999")),
        ],
        risk: "adds 2 parts · 1 step touched · cost unchanged (no prices yet)".into(),
        origin: None,
        previewed: true,
        applied: false,
        default_off: false,
        tag: None,
        ai: AiCard::default(),
    }
}

struct Shown {
    input: String,
    result: Option<ResultView>,
    ticks: Vec<Vec<bool>>,
    pressed: Option<Action>,
    cost: panel::CostView,
}

fn shown(result: Option<ResultView>) -> Harness<'static, Shown> {
    themed().with_size(egui::vec2(420.0, 900.0)).build_ui_state(
        |ui, s: &mut Shown| {
            let action = panel::panel(
                ui,
                panel::View {
                    input: &mut s.input,
                    looking_at: "3 selected parts".into(),
                    busy: None,
                    result: s.result.as_ref(),
                    ticks: &mut s.ticks,
                    focus: false,
                    cost: &mut s.cost,
                },
            );
            if action.is_some() {
                s.pressed = action;
            }
        },
        Shown { input: String::new(), result, ticks: Vec::new(), pressed: None, cost: panel::CostView { colours: false, can: true, consent: None, fetching: None } },
    )
}

#[test]
fn the_panel_offers_examples_and_asks_only_with_something_typed() {
    let mut harness = shown(None);
    harness.run();
    assert!(harness.query_by_label("Looking at: 3 selected parts").is_some());
    for example in panel::EXAMPLES {
        assert!(harness.query_by_label(example).is_some(), "no chip for {example:?}");
    }
    harness.get_by_label("Make this sturdier").click();
    harness.run();
    assert_eq!(harness.state().pressed, Some(Action::Example(0)));
}

#[test]
fn every_applicable_change_starts_ticked_and_an_unticked_one_is_not_applied() {
    let result = ResultView { heard: "Understood as: x".into(), cards: vec![card()], looked: "Looked at 3 parts".into(), ..Default::default() };
    let mut harness = shown(Some(result));
    harness.run();
    // Two of the three can be applied; the third is greyed with its reason.
    assert!(harness.query_by_label("Apply selected (2)").is_some());
    assert!(harness.query_by_label("The library has no part 9999").is_some(), "the reason a change cannot be applied is on screen");
    assert!(harness.query_by_label("Estimated to hold: 8 to 40 N·mm").is_some(), "the numbers are shown");
    assert!(harness.query_by_label("Suggestions only: nothing changes until you press Apply selected, and Undo takes it back. Numbers are estimates from a rough table, not a test of a real build.").is_some(), "the panel says it only suggests");

    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Add 3710 Plate 1 x 4").click();
    harness.run();
    assert!(harness.query_by_label("Apply selected (1)").is_some(), "one is unticked");
    assert_eq!(harness.state().ticks[0], vec![true, false, false]);

    harness.get_by_label("Apply selected (1)").click();
    harness.run();
    assert_eq!(harness.state().pressed, Some(Action::Apply(0)));
}

#[test]
fn a_change_that_cannot_be_applied_cannot_be_ticked() {
    let mut harness = shown(Some(ResultView { cards: vec![card()], ..Default::default() }));
    harness.run();
    let third = harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Add 9999 Nothing");
    assert!(third.accesskit_node().is_disabled(), "greyed");
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, "Add 9999 Nothing").click();
    harness.run();
    assert_eq!(harness.state().ticks[0][2], false);
}

#[test]
fn an_honest_empty_state_says_what_was_checked() {
    let result = ResultView {
        empty: Some("No weak spots found with these checks".into()),
        looked: "Looked at 40 parts in 3 ms. The checks are connections, estimated holding strength, weight and balance.".into(),
        ..Default::default()
    };
    let mut harness = shown(Some(result));
    harness.run();
    assert!(harness.query_by_label("No weak spots found with these checks").is_some());
    assert!(harness.query_by_label_contains("The checks are connections").is_some());
    assert!(harness.query_by_label_contains("Apply selected (").is_none(), "nothing to apply");
}

/// A 2 x 4 brick and a 2 x 2 brick side by side, joined to nothing, both
/// in a colour code no library has.
fn odd_colours(app: &litor_desktop::app::LitorApp) -> Option<Model> {
    let (a, b) = (app.headless_find_part("3001")?, app.headless_find_part("3003")?);
    let mut model = Model::new();
    for (part, x) in [(a, 0), (b, 200)] {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, part, 9999, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    }
    Some(model)
}

#[test]
fn type_a_request_see_proposals_untick_one_apply_and_undo_in_the_app() {
    let Some(mut harness) = support::app(egui::vec2(1440.0, 900.0)) else { return };
    let Some(model) = odd_colours(harness.state()) else {
        litor_parts::skip::no_library();
        return;
    };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(10);
    let before = harness.state().headless_part_colours();
    assert!(before.iter().all(|(_, c)| *c == 9999));

    // Open it from the command, and type.
    harness.state_mut().headless_command(Command::Assistant);
    harness.state_mut().headless_assistant_type("fix the problems");
    harness.run_steps(4);
    assert!(harness.query_by_label("Assistant").is_some(), "the window is open");
    harness.get_by_label("Ask").click();
    let started = Instant::now();
    while harness.state().headless_assistant().0 == 0 {
        assert!(started.elapsed() < Duration::from_secs(30), "no proposals came back");
        harness.run_steps(2);
        std::thread::sleep(Duration::from_millis(20));
    }
    harness.run_steps(4);
    assert!(harness.query_by_label_contains("Understood as").is_some());
    // Nothing has changed: it is only a suggestion.
    assert_eq!(harness.state().headless_part_colours(), before);
    assert!(harness.state().headless_assistant_ghosts() > 0, "the viewport shows what it would do");

    // Two changes, both ticked. Untick the second.
    assert!(harness.query_by_label("Apply selected (2)").is_some(), "{:?}", harness.state().headless_status());
    let name = harness
        .query_all_by_role(egui::accesskit::Role::CheckBox)
        .filter_map(|n| n.accesskit_node().label())
        .find(|l| l.contains("3003"))
        .expect("the 2 x 2 brick has a tick");
    harness.get_by_role_and_label(egui::accesskit::Role::CheckBox, &name).click();
    harness.run_steps(3);
    assert!(harness.query_by_label("Apply selected (1)").is_some());

    let depth = harness.state().headless_history_depth();
    harness.get_by_label("Apply selected (1)").click();
    harness.run_steps(4);

    let after = harness.state().headless_part_colours();
    let changed: Vec<_> = after.iter().zip(&before).filter(|(a, b)| a.1 != b.1).collect();
    assert_eq!(changed.len(), 1, "only the ticked one was recoloured: {after:?}");
    assert_ne!(changed[0].0.1, 9999);
    assert_eq!(harness.state().headless_history_depth(), depth + 1, "one undo step");
    assert!(harness.query_all_by_label_contains("Applied:").count() >= 1, "the toast says so");
    assert!(harness.query_all_by_label("Undo").count() >= 1, "and offers Undo");

    // And Undo puts it back.
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(4);
    assert_eq!(harness.state().headless_part_colours(), before);
}
