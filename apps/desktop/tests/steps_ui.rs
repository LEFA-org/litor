//! BUILD's steps, driven rather than eyeballed: the strip in the bottom
//! panel, the step's sheet in the right dock, and the playback bar.
//!
//! Every piece is a free function over plain data (`ui/steps.rs`), so none
//! of this needs a model, a catalog or a GPU.

use egui::accesskit::Toggled;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::ui::steps::{self, PlayAction, PlaybackView, Sheet, SheetAction, StepCard, StripAction};
use litor_model::StepId;

/// A harness dressed as the app is: Ultima's fonts and styles installed
/// before the first frame.
fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}

fn card(id: u32, name: &str, adds: usize, current: bool) -> StepCard {
    StepCard { id: StepId(id), name: name.into(), adds, thumbs: vec![None; adds.min(steps::THUMBS)], current }
}

// ---------------------------------------------------------------------------
// the strip
// ---------------------------------------------------------------------------

fn strip_harness(cards: Vec<StepCard>) -> Harness<'static, Option<StripAction>> {
    let mut harness = themed().with_size(egui::vec2(900.0, 160.0)).build_ui_state(
        move |ui, out: &mut Option<StripAction>| {
            if let Some(action) = steps::strip(ui, &cards, false) {
                *out = Some(action);
            }
        },
        None,
    );
    harness.run();
    harness
}

#[test]
fn the_strip_has_a_card_per_step_and_add_at_the_end() {
    let mut harness = strip_harness(vec![
        card(1, "Step 1", 22, false),
        card(2, "Legs", 36, false),
        card(3, "Upper body", 31, true),
        card(4, "", 0, false),
    ]);
    // A step still called what it was made as reads as just its number.
    for label in ["Step 1", "Step 2 · Legs", "Step 3 · Upper body", "Step 4", "Add"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert!(harness.query_by_label("Step 1 · Step 1").is_none());
    assert_eq!(
        harness.get_by_label("Step 3 · Upper body").accesskit_node().toggled(),
        Some(Toggled::True),
        "the current step is the chosen card"
    );
    assert_eq!(harness.get_by_label("Step 2 · Legs").accesskit_node().toggled(), Some(Toggled::False));

    harness.get_by_label("Step 2 · Legs").click();
    harness.run();
    assert_eq!(*harness.state(), Some(StripAction::Select(StepId(2))));

    harness.get_by_label("Add").click();
    harness.run();
    assert_eq!(*harness.state(), Some(StripAction::Add));
}

#[test]
fn a_card_dropped_lands_where_it_was_let_go() {
    // Dragged from the front to before the third card: second, once it has
    // left its own place.
    assert_eq!(steps::drop_index(0, 2, false), 1);
    assert_eq!(steps::drop_index(0, 2, true), 2);
    // From the back to the very front.
    assert_eq!(steps::drop_index(3, 0, false), 0);
    assert_eq!(steps::drop_index(3, 0, true), 1);
    // Onto either half of itself, or its neighbours' near halves: nowhere.
    assert_eq!(steps::drop_index(1, 1, false), 1);
    assert_eq!(steps::drop_index(1, 1, true), 1);
    assert_eq!(steps::drop_index(1, 0, true), 1);
    assert_eq!(steps::drop_index(1, 2, false), 1);
}

#[test]
fn one_step_says_so_and_offers_the_second() {
    let mut harness = themed().build_ui_state(
        |ui, added: &mut bool| {
            if steps::one_step(ui, 2_317) == Some(StripAction::Add) {
                *added = true;
            }
        },
        false,
    );
    harness.run();
    assert!(harness.query_by_label("All 2,317 parts are in one step").is_some());
    harness.get_by_label("Add step").click();
    harness.run();
    assert!(*harness.state());
}

#[test]
fn one_step_offers_to_generate_the_rest() {
    let mut harness = themed().build_ui_state(
        |ui, asked: &mut Option<StripAction>| {
            if let Some(action) = steps::one_step(ui, 2_317) {
                *asked = Some(action);
            }
        },
        None,
    );
    harness.run();
    harness.get_by_label("Generate steps…").click();
    harness.run();
    assert_eq!(*harness.state(), Some(StripAction::Generate));

    // One part is not a build to cut up.
    let harness = themed().build_ui(|ui| {
        let _ = steps::one_step(ui, 1);
    });
    assert!(harness.query_by_label("Generate steps…").is_none());
}

#[test]
fn the_tab_row_buttons_say_why_they_are_greyed() {
    #[derive(Default)]
    struct State {
        selected: bool,
        asked: steps::TabActions,
    }
    let mut harness = themed().with_size(egui::vec2(700.0, 40.0)).build_ui_state(
        |ui, s: &mut State| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let blocked = (!s.selected).then_some("Select parts in the viewport first");
                let asked = steps::tab_actions(ui, blocked, None);
                if asked != steps::TabActions::default() {
                    s.asked = asked;
                }
            });
        },
        State::default(),
    );
    harness.run();
    for label in ["Add step", "Generate steps…", "Move selection here", "Play"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert!(harness.query_by_label("Open in Instructions").is_none(), "Instructions are P2");
    assert!(harness.get_by_label("Move selection here").accesskit_node().is_disabled());

    harness.get_by_label("Play").click();
    harness.run();
    assert!(harness.state().asked.play);

    harness.state_mut().selected = true;
    harness.run();
    assert!(!harness.get_by_label("Move selection here").accesskit_node().is_disabled());
    harness.get_by_label("Move selection here").click();
    harness.run();
    assert!(harness.state().asked.move_here);

    harness.get_by_label("Add step").click();
    harness.run();
    assert!(harness.state().asked.add);

    harness.get_by_label("Generate steps…").click();
    harness.run();
    assert!(harness.state().asked.generate);
}

// ---------------------------------------------------------------------------
// words
// ---------------------------------------------------------------------------

#[test]
fn the_chip_says_what_the_step_adds_and_what_became_of_the_rest() {
    assert_eq!(steps::chip_text(8, 31, Some(true)), "+31 parts in step 8 · later steps ghosted");
    assert_eq!(steps::chip_text(8, 31, Some(false)), "+31 parts in step 8 · later steps hidden");
    assert_eq!(steps::chip_text(19, 1, None), "+1 part in step 19");
    assert_eq!(steps::step_title(8, " Upper body "), "Step 8 · Upper body");
    assert_eq!(steps::step_title(8, "Step 8"), "Step 8");
    assert_eq!(steps::step_title(8, "Step 3"), "Step 8 · Step 3", "a name that is not its own number is a name");
}

#[test]
fn the_chip_goes_back_to_the_whole_model() {
    let mut harness = themed().build_ui_state(
        |ui, closed: &mut bool| {
            if steps::step_chip(ui, &steps::chip_text(8, 31, Some(true))) {
                *closed = true;
            }
        },
        false,
    );
    harness.run();
    assert!(harness.query_by_label("+31 parts in step 8 · later steps ghosted").is_some());
    harness.get_by_label("Show the whole model").click();
    harness.run();
    assert!(*harness.state());
}

// ---------------------------------------------------------------------------
// the step's sheet
// ---------------------------------------------------------------------------

struct SheetState {
    name: String,
    note: String,
    ghosted: bool,
    highlight: bool,
    saved_view: bool,
    can_remove: bool,
    last: Option<SheetAction>,
}

fn sheet_harness(saved_view: bool, can_remove: bool) -> Harness<'static, SheetState> {
    let mut harness = themed().with_size(egui::vec2(260.0, 720.0)).build_ui_state(
        |ui, s: &mut SheetState| {
            let action = steps::sheet(
                ui,
                Sheet {
                    number: 8,
                    name: &mut s.name,
                    adds: 31,
                    so_far: 412,
                    view: s.saved_view.then_some(None),
                    later_ghosted: &mut s.ghosted,
                    highlight_new: &mut s.highlight,
                    note: &mut s.note,
                    can_remove: s.can_remove,
                },
            );
            if action.is_some() {
                s.last = action;
            }
        },
        SheetState {
            name: "Upper body".into(),
            note: String::new(),
            ghosted: true,
            highlight: true,
            saved_view,
            can_remove,
            last: None,
        },
    );
    harness.run();
    harness
}

#[test]
fn the_sheet_is_the_step_name_view_show_and_note() {
    let mut harness = sheet_harness(false, true);
    for label in [
        "Step 8 · Upper body",
        "+31 parts · 412 so far",
        "Name",
        "View",
        "Show",
        "Note",
        "Later steps as ghosts",
        "Highlight new parts",
        "Save this view",
        "Clear",
    ] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert!(harness.get_by_label("Clear").accesskit_node().is_disabled(), "no view saved, nothing to clear");

    harness.get_by_label("Save this view").click();
    harness.run();
    assert_eq!(harness.state().last, Some(SheetAction::UpdateView));

    harness.get_by_label("Highlight new parts").click();
    harness.run();
    assert_eq!(harness.state().last, Some(SheetAction::Show));
    assert!(!harness.state().highlight);

    harness.get_by_label("Later steps as ghosts").click();
    harness.run();
    assert!(!harness.state().ghosted, "off hides the later steps");

    harness.get_by_label("Select its parts").click();
    harness.run();
    assert_eq!(harness.state().last, Some(SheetAction::SelectParts));
}

#[test]
fn a_saved_view_can_be_updated_or_cleared() {
    let mut harness = sheet_harness(true, true);
    assert!(harness.query_by_label("Update from view").is_some());
    assert!(harness.query_by_label("Save this view").is_none());
    harness.get_by_label("Clear").click();
    harness.run();
    assert_eq!(harness.state().last, Some(SheetAction::ClearView));
}

#[test]
fn the_only_step_cannot_be_removed() {
    let mut harness = sheet_harness(false, false);
    assert!(harness.get_by_label("Remove step").accesskit_node().is_disabled());
    harness.state_mut().can_remove = true;
    harness.run();
    harness.get_by_label("Remove step").click();
    harness.run();
    assert_eq!(harness.state().last, Some(SheetAction::Remove));
}

// ---------------------------------------------------------------------------
// playback
// ---------------------------------------------------------------------------

struct Playing {
    number: usize,
    paused: bool,
    finished: bool,
    seconds: f32,
    looping: bool,
    last: Option<PlayAction>,
}

fn playback_harness(number: usize, finished: bool) -> Harness<'static, Playing> {
    let mut harness = themed().with_size(egui::vec2(1000.0, 80.0)).build_ui_state(
        |ui, p: &mut Playing| {
            let view = PlaybackView {
                number: p.number,
                total: 19,
                name: "Upper body",
                adds: 31,
                paused: p.paused,
                finished: p.finished.then_some(2_317),
            };
            if let Some(action) = steps::playback_bar(ui, &view, &mut p.seconds, &mut p.looping) {
                p.last = Some(action);
            }
        },
        Playing { number, paused: false, finished, seconds: 1.0, looping: false, last: None },
    );
    harness.run();
    harness
}

#[test]
fn the_playback_bar_steps_pauses_and_exits() {
    let mut harness = playback_harness(8, false);
    for label in ["Previous step", "Pause", "Next step", "Step 8 of 19", "Upper body · +31 parts", "Loop", "Exit"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert_eq!(harness.get_by_label("1 s").accesskit_node().toggled(), Some(Toggled::True));

    harness.get_by_label("Pause").click();
    harness.run();
    assert_eq!(harness.state().last, Some(PlayAction::Pause));
    harness.state_mut().paused = true;
    harness.run();
    assert!(harness.query_by_label("Resume").is_some(), "paused, the button resumes");

    harness.get_by_label("Next step").click();
    harness.run();
    assert_eq!(harness.state().last, Some(PlayAction::Next));

    harness.get_by_label("2 s").click();
    harness.run();
    assert_eq!(harness.state().seconds, 2.0);

    harness.get_by_label("Loop").click();
    harness.run();
    assert!(harness.state().looping);

    harness.get_by_label("Exit").click();
    harness.run();
    assert_eq!(harness.state().last, Some(PlayAction::Exit));
}

#[test]
fn the_first_and_last_steps_have_nowhere_further_to_go() {
    let harness = playback_harness(1, false);
    assert!(harness.get_by_label("Previous step").accesskit_node().is_disabled());
    assert!(!harness.get_by_label("Next step").accesskit_node().is_disabled());
    let harness = playback_harness(19, false);
    assert!(harness.get_by_label("Next step").accesskit_node().is_disabled());
}

#[test]
fn a_finished_playback_offers_play_again() {
    let mut harness = playback_harness(19, true);
    assert!(harness.query_by_label("Built · 19 steps · 2,317 parts").is_some());
    assert!(harness.query_by_label("Pause").is_none());
    harness.get_by_label("Play again").click();
    harness.run();
    assert_eq!(harness.state().last, Some(PlayAction::PlayAgain));
    harness.get_by_label("Exit").click();
    harness.run();
    assert_eq!(harness.state().last, Some(PlayAction::Exit));
}

#[test]
fn the_playing_line_says_how_to_stop() {
    assert!(steps::PLAYING.contains("Esc to stop"));
    let harness = themed().build_ui(|ui| steps::playing_chip(ui, false));
    assert!(harness.query_by_label(steps::PLAYING).is_some());
}
