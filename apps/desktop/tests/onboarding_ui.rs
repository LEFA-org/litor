//! First-run guidance, driven by name: the welcome tour, the concept cards,
//! and Help > Concepts.

use egui::{Rect, pos2, vec2};
use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_desktop::settings::{Settings, Tips};
use litor_desktop::ui::onboarding::{Concept, GLOSSARY, Guide, Outcome, Side, TOUR, Targets};

#[derive(Default)]
struct State {
    guide: Guide,
    tips: Tips,
    targets: Targets,
    outcome: Option<Outcome>,
}

/// The guidance over a window the size of the design's frame.
fn harness(state: State) -> Harness<'static, State> {
    // The labels looked for are the Mac's: the glossary says "this Mac".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<State>::builder()
        .with_size(vec2(1440.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, state: &mut State| {
                if let Some(outcome) = state.guide.show(ui.ctx(), &mut state.tips, &state.targets) {
                    state.outcome = Some(outcome);
                }
                state.guide.concepts_window(ui.ctx(), &mut state.tips);
            },
            state,
        );
    harness.run();
    harness
}

/// Where the Parts tab, the tool strip and the health line sit in O01.
fn targets() -> Targets {
    Targets {
        marks: [
            Some(Rect::from_min_max(pos2(64.0, 64.0), pos2(338.0, 312.0))),
            Some(Rect::from_min_max(pos2(354.0, 66.0), pos2(400.0, 352.0))),
            Some(Rect::from_min_max(pos2(1270.0, 876.0), pos2(1434.0, 896.0))),
        ],
    }
}

fn touring() -> State {
    let mut state = State { targets: targets(), ..State::default() };
    assert!(state.guide.start_tour(&state.tips));
    state
}

#[test]
fn the_tour_advances_mark_by_mark() {
    let mut harness = harness(touring());
    assert!(harness.query_by_label("1 of 3").is_some());
    assert!(harness.query_by_label(TOUR[0].title).is_some());
    assert!(harness.query_by_label("Skip tour").is_some());

    harness.get_by_label("Next").click();
    harness.run();
    assert!(harness.query_by_label("2 of 3").is_some());
    assert!(harness.query_by_label(TOUR[1].title).is_some());
    assert!(harness.query_by_label(TOUR[0].title).is_none(), "one mark at a time");

    harness.get_by_label("Next").click();
    harness.run();
    assert!(harness.query_by_label("3 of 3").is_some());
    assert!(harness.query_by_label("Next").is_none(), "the last mark is Done, not Next");

    harness.get_by_label("Done").click();
    harness.run();
    assert!(harness.query_by_label("Skip tour").is_none());
    assert_eq!(harness.state().guide.tour_step(), None);
    assert!(harness.state().tips.tour_done, "finishing ends it for good too");
}

#[test]
fn skip_ends_the_tour_for_good_and_the_preferences_keep_it() {
    let mut harness = harness(touring());
    harness.get_by_label("Next").click();
    harness.run();
    harness.get_by_label("Skip tour").click();
    harness.run();
    assert!(harness.query_by_label("2 of 3").is_none());
    assert!(harness.state().tips.tour_done);

    // Through the preferences file and back, as the next launch reads it.
    let mut settings = Settings::default();
    settings.general.tips = harness.state().tips;
    let json = serde_json::to_string(&settings).unwrap();
    let read: Settings = serde_json::from_str(&json).unwrap();
    assert!(read.general.tips.tour_done);
    assert!(!Guide::default().start_tour(&read.general.tips), "a skipped tour does not come back");
}

/// A node's box on screen.
fn rect_of(harness: &Harness<'_, State>, label: &str) -> Rect {
    use egui_kittest::kittest::NodeT;
    let b = harness.get_by_label(label).accesskit_node().bounding_box().expect("a box");
    Rect::from_min_max(pos2(b.x0 as f32, b.y0 as f32), pos2(b.x1 as f32, b.y1 as f32))
}

#[test]
fn each_mark_sits_beside_what_it_points_at() {
    let marks = targets().marks.map(Option::unwrap);
    let mut harness = harness(touring());
    // Right of the Parts tab, level with its top.
    let title = rect_of(&harness, TOUR[0].title);
    assert!(title.left() > marks[0].right(), "{title:?}");
    assert!(title.top() >= marks[0].top() && title.top() < marks[0].top() + 60.0, "{title:?}");
    let skip = rect_of(&harness, "Skip tour");
    let next = rect_of(&harness, "Next");
    assert!(next.right() - skip.left() <= 300.0, "the card is 300 wide");

    harness.get_by_label("Next").click();
    harness.run();
    let title = rect_of(&harness, TOUR[1].title);
    assert!(title.left() > marks[1].right(), "{title:?}");

    // Above the health line, its right edge on the line's.
    harness.get_by_label("Next").click();
    harness.run();
    let done = rect_of(&harness, "Done");
    assert!(done.bottom() < marks[2].top(), "{done:?}");
    assert!(done.right() <= marks[2].right() && done.right() > marks[2].right() - 40.0, "{done:?}");
}

#[test]
fn a_mark_with_nothing_to_point_at_still_shows() {
    let mut state = State::default();
    state.guide.start_tour(&state.tips);
    let harness = harness(state);
    assert!(harness.query_by_label(TOUR[0].title).is_some());
}

#[test]
fn one_concept_card_at_a_time() {
    let anchor = Rect::from_min_max(pos2(1140.0, 120.0), pos2(1440.0, 870.0));
    let mut state = State::default();
    assert!(state.guide.offer(Concept::Rig, anchor, Side::Left, &state.tips));
    assert!(!state.guide.offer(Concept::Analyze, anchor, Side::Left, &state.tips), "one is up already");
    let mut harness = harness(state);
    assert!(harness.query_by_label(Concept::Rig.title()).is_some());
    assert!(harness.query_by_label(Concept::Analyze.title()).is_none());
    for row in Concept::Rig.rows() {
        assert!(harness.query_by_label(row.term).is_some(), "{} is missing", row.term);
    }
    assert!(harness.query_by_label("Learn more").is_some());

    harness.get_by_label("Later").click();
    harness.run();
    assert!(harness.query_by_label(Concept::Rig.title()).is_none());
    assert!(harness.state().tips.rig, "put away is seen");

    // Now there is room for the next, and the first does not come back.
    let state = harness.state_mut();
    assert!(!state.guide.offer(Concept::Rig, anchor, Side::Left, &state.tips));
    let tips = state.tips;
    assert!(state.guide.offer(Concept::Analyze, anchor, Side::Left, &tips));
    harness.run();
    assert!(harness.query_by_label(Concept::Analyze.title()).is_some());
    harness.get_by_label("Got it").click();
    harness.run();
    assert!(harness.query_by_label(Concept::Analyze.title()).is_none());
    assert!(harness.state().tips.analyze);
}

#[test]
fn no_card_while_the_tour_is_up() {
    let mut state = touring();
    let anchor = Rect::from_min_size(pos2(600.0, 300.0), vec2(200.0, 200.0));
    assert!(!state.guide.offer(Concept::Steps, anchor, Side::Above, &state.tips));
    let harness = harness(state);
    assert!(harness.query_by_label(Concept::Steps.title()).is_none());
}

#[test]
fn the_rig_card_can_run_auto_rig() {
    let mut state = State::default();
    state.guide.offer(Concept::Rig, Rect::from_min_size(pos2(60.0, 120.0), vec2(240.0, 700.0)), Side::Right, &state.tips);
    let mut harness = harness(state);
    harness.get_by_label("Run auto rig").click();
    harness.run();
    assert_eq!(harness.state().outcome, Some(Outcome::RunAutoRig));
    assert!(harness.state().tips.rig);
}

#[test]
fn learn_more_opens_the_concepts() {
    let mut state = State::default();
    state.guide.offer(Concept::Sharing, Rect::from_min_size(pos2(1300.0, 10.0), vec2(120.0, 28.0)), Side::Below, &state.tips);
    let mut harness = harness(state);
    for row in Concept::Sharing.rows() {
        assert!(harness.query_by_label(row.term).is_some(), "{} is missing", row.term);
    }
    harness.get_by_label("Learn more").click();
    harness.run();
    assert!(harness.query_by_label(Concept::Sharing.title()).is_none());
    assert!(harness.state().guide.concepts_open);
    assert!(harness.query_by_label(GLOSSARY[0].0).is_some());
}

#[test]
fn the_concepts_window_lists_the_terms_and_shows_tips_again() {
    let mut state = State::default();
    state.tips = Tips { tour_done: true, connections: true, rig: true, analyze: true, steps: true, sharing: true };
    state.guide.concepts_open = true;
    let mut harness = harness(state);
    assert!(harness.query_by_label("Concepts").is_some(), "the window says what it is");
    for (term, line) in GLOSSARY {
        assert!(harness.query_by_label(term).is_some(), "{term} is missing");
        assert!(harness.query_by_label(line).is_some(), "{term}'s line is missing");
    }
    for term in ["Instance ID", "Submodel", "Step", "Connection · Contact · Collision", "Revision · Version"] {
        assert!(harness.query_by_label(term).is_some(), "{term} is missing");
    }
    harness.get_by_label("Show tips again").click();
    harness.run();
    assert_eq!(harness.state().tips, Tips::default(), "every tip comes back");
    assert!(harness.state().guide.concepts_open, "and the window stays where it was");
}
