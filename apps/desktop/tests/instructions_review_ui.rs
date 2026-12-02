//! INSTRUCTIONS' Review, driven rather than eyeballed: the dock's insides
//! over plain data (`ui/instructions_review.rs`), then the whole app —
//! reviewed, applied with one click, and one undo back. The app test skips
//! itself without a GPU adapter.

mod support;

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_build::instructions::review::{Kind, Reason};
use litor_desktop::app::command::Command;
use litor_desktop::ui::instructions::DocsAction;
use litor_desktop::ui::instructions_review::{self as view, Action, Card, Summary, ToastAction, View};
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

fn harness<State>(state: State, draw: impl FnMut(&mut egui::Ui, &mut State) + 'static) -> Harness<'static, State> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<State>::builder()
        .with_size(egui::vec2(380.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(draw, state);
    harness.run();
    harness
}

fn summary() -> Summary {
    Summary { steps: 40, parts: 254, millis: 3, unheld: 0, more: 0, ignored: 0, stale: false }
}

fn card(kind: Kind, title: &str, estimated: bool) -> Card {
    Card {
        kind,
        title: title.into(),
        why: "Because the numbers say so.".into(),
        changes: vec!["1 part: 3024, step 1 to step 4".into()],
        estimated,
        shows: true,
        selected: false,
    }
}

struct Dock {
    summary: Option<Summary>,
    cards: Vec<Card>,
    safe: usize,
    asked: Vec<Action>,
}

fn dock(state: Dock) -> Harness<'static, Dock> {
    harness(state, |ui, s: &mut Dock| {
        let v = View { summary: s.summary.as_ref(), cards: &s.cards, safe: s.safe, document_current: true };
        if let Some(a) = view::dock(ui, &v) {
            s.asked.push(a);
        }
    })
}

#[test]
fn before_a_review_it_says_what_it_looks_for_and_changes_nothing() {
    let mut h = dock(Dock { summary: None, cards: Vec::new(), safe: 0, asked: Vec::new() });
    assert!(h.query_by_label("Review the steps").is_some());
    assert!(h.query_by_label_contains("You approve every change").is_some(), "what it does and does not do");
    h.get_by_label("Review").click();
    h.run();
    assert_eq!(h.state().asked, vec![Action::Run]);
    assert!(h.query_by_label("Apply").is_none(), "no suggestion yet, so nothing to apply");
}

#[test]
fn a_clean_review_says_so_honestly() {
    let h = dock(Dock { summary: Some(summary()), cards: Vec::new(), safe: 0, asked: Vec::new() });
    assert!(h.query_by_label("No problems found with these checks.").is_some());
    assert!(h.query_by_label("40 steps and 254 parts looked at in 3 ms").is_some(), "what was looked at");
    assert!(h.query_by_label_contains("Apply all safe ones").is_none());
    assert!(h.query_by_label("Review again").is_some());
}

#[test]
fn each_suggestion_is_a_card_with_its_reason_what_it_changes_and_its_buttons() {
    let cards = vec![
        card(Kind::Order, "Step 12 builds parts before what holds them", false),
        card(Kind::Blocked, "Step 30: the way on may be blocked", true),
    ];
    let mut h = dock(Dock { summary: Some(summary()), cards, safe: 1, asked: Vec::new() });
    for label in ["Step 12 builds parts before what holds them", "Step 30: the way on may be blocked", "What changes", "Order", "Way on", "Estimated"] {
        assert!(h.query_all_by_label(label).next().is_some(), "{label} is missing");
    }
    assert_eq!(h.query_all_by_label("Apply").count(), 2, "an Apply on each");
    assert_eq!(h.query_all_by_label("Ignore").count(), 2);

    // Nothing is asked until a click, and each click asks for its own card.
    assert!(h.state().asked.is_empty());
    h.get_all_by_label("Apply").nth(1).expect("two").click();
    h.run();
    assert_eq!(h.state().asked.last(), Some(&Action::Apply(1)));
    h.get_all_by_label("Ignore").next().expect("two").click();
    h.run();
    assert_eq!(h.state().asked.last(), Some(&Action::Ignore(0)));
    h.get_all_by_label("Show parts").next().expect("two").click();
    h.run();
    assert_eq!(h.state().asked.last(), Some(&Action::Show(0)));
    h.get_by_label("Apply all safe ones \u{b7} 1").click();
    h.run();
    assert_eq!(h.state().asked.last(), Some(&Action::ApplyAllSafe));
}

#[test]
fn apply_all_is_off_when_every_suggestion_is_a_guess() {
    let h = dock(Dock { summary: Some(summary()), cards: vec![card(Kind::Blocked, "A guess", true)], safe: 0, asked: Vec::new() });
    assert!(h.get_by_label("Apply all safe ones \u{b7} 0").accesskit_node().is_disabled());
}

#[test]
fn what_was_set_aside_can_be_brought_back_and_a_stale_review_says_so() {
    let mut s = summary();
    s.ignored = 2;
    s.stale = true;
    s.unheld = 98;
    let mut h = dock(Dock { summary: Some(s), cards: Vec::new(), safe: 0, asked: Vec::new() });
    assert!(h.query_by_label("The model has changed since \u{b7} review again.").is_some());
    assert!(h.query_by_label_contains("98 parts go on before anything holds them").is_some(), "the honest count of what it left alone");
    h.get_by_label("Show 2 ignored").click();
    h.run();
    assert_eq!(h.state().asked, vec![Action::ShowIgnored]);
}

#[test]
fn the_toast_offers_undo_and_dismiss() {
    let mut h = Harness::<Option<ToastAction>>::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Option<ToastAction>| {
                if let Some(a) = view::toast(ui.ctx(), "1 suggestion applied \u{b7} 1 part moved") {
                    *s = Some(a);
                }
            },
            None,
        );
    h.run();
    assert!(h.query_by_label("1 suggestion applied \u{b7} 1 part moved").is_some());
    h.get_by_label("Undo").click();
    h.run();
    assert_eq!(*h.state(), Some(ToastAction::Undo));
    h.get_by_label("Dismiss").click();
    h.run();
    assert_eq!(*h.state(), Some(ToastAction::Dismiss));
}

#[test]
fn every_reason_reads_as_a_sentence_with_its_numbers() {
    use litor_model::PartInstanceId as P;
    let reasons = [
        Reason::BeforeSupport { step: 12, parts: 3, holder_step: 40, holders: 2, example: P(1) },
        Reason::Blocked { step: 30, parts: 1, blocker_step: 25, blockers: 4, example: P(1) },
        Reason::BaseLate { step: 9, over_step: 2, over: 5, percent: 62, example: P(1) },
        Reason::BigStep { step: 5, parts: 31, limit: 12, pieces: 4 },
        Reason::TinyRun { first: 7, steps: 5, into: 2 },
        Reason::Scattered { parts: 22, steps: 10, span: 163, foreign: 463, into: 4, name: "Arm".into() },
        Reason::PartsBoxCut { step: 3, page: 4, shown: 6, of: 9 },
        Reason::PictureSmall { step: 3, page: 4, mm: 38, need: 110 },
        Reason::TextOverflow { page: 2, pt: 12.0, fit: 9.0 },
    ];
    for r in &reasons {
        let (title, why) = view::words(r, "3024");
        assert!(!title.contains('{') && !why.contains('{'), "an unfilled value in {title:?} / {why:?}");
        assert!(title.chars().any(|c| c.is_ascii_digit()) || why.chars().any(|c| c.is_ascii_digit()), "{title:?} names no number");
    }
    let (title, why) = view::words(&reasons[0], "3024");
    assert_eq!(title, "Step 12 builds parts before what holds them");
    assert!(why.contains("3 parts here, 3024 among them, rest on 2 parts that only go on in step 40"), "{why}");
    let (_, why) = view::words(&reasons[3], "");
    assert!(why.contains("4 steps of about 8 parts each"), "{why}");
}

// ---------------------------------------------------------------------------
// In the app
// ---------------------------------------------------------------------------

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// Three bricks one on another, built top first, then the bottom, then the
/// middle.
fn upside_down(app: &litor_desktop::app::LitorApp) -> Option<Model> {
    let brick = app.headless_find_part("3001")?;
    let mut model = Model::new();
    let second = model.add_step("Step 2");
    let third = model.add_step("Step 3");
    for (level, step) in [(2, StepId::FIRST), (0, second), (1, third)] {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::from_cells(0, level * 3, 0), Orientation::IDENTITY, step));
    }
    Some(model)
}

#[test]
fn review_finds_the_order_applies_it_with_one_click_and_one_undo_takes_it_back() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let model = upside_down(harness.state()).expect("a brick, procedural or from the library");
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_manual(DocsAction::Create(litor_build::instructions::Template::TwoPerPage));
    harness.run_steps(4);
    harness.state_mut().headless_command(Command::ReviewSteps);
    harness.run_steps(6);

    // Reviewed, and nothing changed.
    let found = harness.state().headless_review_suggestions();
    assert!(found.iter().any(|s| s.kind == Kind::Order), "the top brick is built before what it rests on: {found:?}");
    let before: Vec<_> = harness.state().headless_workspace().model().iter().map(|i| (i.id, i.step)).collect();
    assert!(harness.query_by_label("Step 1 builds parts before what holds them").is_some(), "the card says which step");
    assert!(harness.query_by_label("Apply").is_some());
    let after_review: Vec<_> = harness.state().headless_workspace().model().iter().map(|i| (i.id, i.step)).collect();
    assert_eq!(before, after_review, "looking changes nothing");
    let depth = harness.state().headless_workspace().history().depth();

    // One click applies it: the build is in order, and the document follows.
    harness.get_by_label("Apply").click();
    harness.run_steps(6);
    let ws = harness.state().headless_workspace();
    assert_eq!(ws.history().depth(), depth + 1, "one edit of the model");
    assert!(ws.model().steps().len() < 3, "the emptied step went");
    let doc = harness.state().headless_manual_doc().expect("a document is open");
    assert!(doc.is_current(ws.model()), "the document's pages follow the steps");
    assert!(harness.query_by_label_contains("1 suggestion applied").is_some(), "the toast says what was done");
    assert!(harness.query_by_label("Undo").is_some());

    // One click on Undo takes the model and the document back together.
    harness.get_by_label("Undo").click();
    harness.run_steps(6);
    let ws = harness.state().headless_workspace();
    assert_eq!(ws.model().steps().len(), 3, "the steps are back");
    let back: Vec<_> = ws.model().iter().map(|i| (i.id, i.step)).collect();
    assert_eq!(back, before, "every part in the step it was in");
    let doc = harness.state().headless_manual_doc().expect("a document is open");
    assert!(doc.is_current(ws.model()), "and the document is as it was, current with them");

    // And redo makes it so again, both together, in one.
    harness.state_mut().headless_command(Command::Redo);
    harness.run_steps(4);
    let ws = harness.state().headless_workspace();
    assert!(ws.model().steps().len() < 3, "redone");
    let doc = harness.state().headless_manual_doc().expect("a document is open");
    assert!(doc.is_current(ws.model()), "the document with it");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(4);
    assert_eq!(harness.state().headless_workspace().model().steps().len(), 3, "and undone again by one");
}
