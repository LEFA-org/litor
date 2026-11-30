//! ANALYZE's docks and bottom tabs, driven with plain data.
//!
//! Every result belongs to one model revision and one pose; a result with no
//! honest number says why instead of showing one. These tests hold the docks
//! to that, and to the calm rules: colour only with words, one quiet line
//! instead of a banner, and old numbers never shown beside new ones.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::settings::{Analyze, Length};
use litor_desktop::ui::analyze::{
    self, Basis, BasisKind, Body, Choice, Context, ContextPick, FindingRow, Header, Kind, ListRow, Measure, NavRow,
    Offer, PartList, PoseLine, Ready, ResultAction, Tone, Value,
};

fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}

fn rows() -> Vec<NavRow> {
    vec![
        NavRow { kind: Kind::Connections, value: "2,317 joined · 31 to review".into(), tone: Tone::Warn },
        NavRow { kind: Kind::Collision, value: "2 overlaps".into(), tone: Tone::Bad },
        NavRow { kind: Kind::Weight, value: "1,420.0 g · est.".into(), tone: Tone::Neutral },
        NavRow { kind: Kind::CentreOfMass, value: "142 mm up".into(), tone: Tone::Neutral },
        NavRow { kind: Kind::GroundContact, value: "4 contacts".into(), tone: Tone::Neutral },
        NavRow { kind: Kind::Stability, value: "Marginal".into(), tone: Tone::Warn },
        NavRow { kind: Kind::JointLoad, value: "Not analyzed".into(), tone: Tone::Neutral },
    ]
}

#[test]
fn the_navigator_lists_every_result_and_picks_one() {
    let mut harness = themed().build_ui_state(
        |ui, selected: &mut Kind| {
            ui.set_width(240.0);
            if let Some(kind) = analyze::navigator(ui, &rows(), *selected) {
                *selected = kind;
            }
        },
        Kind::Stability,
    );
    harness.run();
    for kind in Kind::ALL {
        assert!(harness.query_by_label(kind.label()).is_some(), "{} is missing", kind.label());
    }
    let on = |harness: &Harness<'_, Kind>, label: &str| harness.get_by_label(label).accesskit_node().toggled();
    assert_eq!(on(&harness, "Stability"), Some(egui::accesskit::Toggled::True));
    assert_eq!(on(&harness, "Weight"), Some(egui::accesskit::Toggled::False));

    harness.get_by_label("Collision").click();
    harness.run();
    assert_eq!(*harness.state(), Kind::Collision);
    assert_eq!(on(&harness, "Collision"), Some(egui::accesskit::Toggled::True));
}

#[test]
fn the_context_box_names_the_revision_and_the_pose() {
    let context = Context {
        model: "Rev 16".into(),
        models: vec![Choice::new("Rev 16", true), Choice::new("Open saved r3 as a copy", false)],
        pose: "Takeoff".into(),
        poses: vec![Choice::new("As built", false), Choice::new("Takeoff", true), Choice::new("Glide", false)],
    };
    let mut harness = themed().build_ui_state(
        move |ui, picked: &mut Option<ContextPick>| {
            ui.set_width(208.0);
            if let Some(pick) = analyze::context_box(ui, &context) {
                *picked = Some(pick);
            }
        },
        None,
    );
    harness.run();
    assert!(harness.query_by_label("Numbers below belong to").is_some());
    let model = harness.get_by_label("Model");
    assert_eq!(model.accesskit_node().value().as_deref(), Some("Rev 16"));
    let pose = harness.get_by_label("Pose");
    assert_eq!(pose.accesskit_node().value().as_deref(), Some("Takeoff"));

    harness.get_by_label("Pose").click();
    harness.run();
    harness.get_by_label("Glide").click();
    harness.run();
    assert_eq!(*harness.state(), Some(ContextPick::Pose(2)));
}

#[test]
fn the_caveat_is_at_the_foot_of_the_list() {
    let mut harness = themed().build_ui(|ui| {
        ui.set_width(208.0);
        analyze::caveat(ui);
    });
    harness.run();
    assert!(harness.query_by_label(analyze::REFERENCE_ONLY).is_some());
}

fn marginal() -> Body {
    Body::Ready(Ready {
        verdict: Value::Text("Marginal".into()),
        tone: Tone::Warn,
        confidence: Some("Medium confidence".into()),
        measured: vec![
            Measure::signed("Margin to the support edge", 7.75, ""),
            Measure::length("Centre of mass height", 355.0, ""),
            Measure::text("Total weight", "1,420.0 g"),
        ],
        based_on: vec![
            Basis::new(BasisKind::Measured, "2,598 parts with a measured or listed weight"),
            Basis::new(BasisKind::Estimated, "23 parts weighed by estimate from size"),
            Basis::new(BasisKind::Missing, "25 parts with no weight data · left out"),
            Basis::new(BasisKind::Assumption, "Rigid parts, no clutch slip, flat and level ground"),
        ],
        note: Some("The centre of mass is within 3.1 mm of the support edge; a small push tips it.".into()),
        shown: false,
        list: None,
        also: None,
    })
}

/// Two parts in each other in a pose, and one more pair as built.
fn overlaps() -> Body {
    Body::Ready(Ready {
        verdict: Value::Text("2 overlaps in this pose".into()),
        tone: Tone::Bad,
        measured: vec![Measure::text("Overlapping pairs", "2"), Measure::text("As built", "1")],
        based_on: vec![Basis::new(
            BasisKind::Assumption,
            "In Takeoff: pairs the pose moves against each other are checked again, the rest as built",
        )],
        list: Some(PartList {
            title: "Overlapping pairs".into(),
            rows: vec![
                ListRow { title: "Brick 2 x 4 · Plate 1 x 2".into(), detail: "By 3.2 mm · new in this pose".into(), ..Default::default() },
                ListRow { title: "Tile 1 x 1 · Hinge Brick 1 x 4 Top".into(), detail: "By 0.8 mm".into(), ..Default::default() },
            ],
            more: 3,
        }),
        ..Ready::default()
    })
}

fn header() -> Header {
    Header { title: "Stability".into(), meta: "Rev 16 · Takeoff · computed just now".into() }
}

/// The result dock hosted at a dock's width and height.
fn dock(body: Body) -> Harness<'static, (Analyze, Option<ResultAction>)> {
    let mut harness = themed().with_size(egui::vec2(240.0, 720.0)).build_ui_state(
        move |ui, (units, action): &mut (Analyze, Option<ResultAction>)| {
            if let Some(a) = analyze::result_dock(ui, &header(), &body, units) {
                *action = Some(a);
            }
        },
        (Analyze::default(), None),
    );
    // A bar with no end keeps repainting, so a few frames rather than until
    // it settles.
    harness.run_steps(3);
    harness
}

#[test]
fn a_ready_result_is_a_verdict_what_was_measured_and_what_it_rests_on() {
    let mut harness = dock(marginal());
    for label in [
        "Stability",
        "Marginal",
        "Medium confidence",
        "Rev 16 · Takeoff · computed just now",
        "Measured",
        "Based on",
        "Margin to the support edge",
        "+3.1 mm",
        "142 mm",
        "25 parts with no weight data · left out",
        "Show in viewport",
        "Recompute",
    ] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    // A ready result carries no state tag: its verdict says it.
    assert!(harness.query_by_label("Not analyzed").is_none());

    // The unit switch converts, and only the display.
    harness.get_by_label("studs").click();
    harness.run();
    assert_eq!(harness.state().0.length, Length::Stud);
    assert!(harness.query_by_label("17.8 studs").is_some(), "355 LDU is 17.75 studs");
    assert!(harness.query_by_label("142 mm").is_none());

    harness.get_by_label("Recompute").click();
    harness.run();
    assert_eq!(harness.state().1, Some(ResultAction::Recompute));
    harness.get_by_label("Show in viewport").click();
    harness.run();
    assert_eq!(harness.state().1, Some(ResultAction::ShowInViewport));
}

#[test]
fn a_result_lists_its_pairs_and_each_goes_to_its_own() {
    let mut harness = dock(overlaps());
    for label in [
        "2 overlaps in this pose",
        "In Takeoff: pairs the pose moves against each other are checked again, the rest as built",
        "Brick 2 x 4 · Plate 1 x 2",
        "By 3.2 mm · new in this pose",
        "and 3 more",
    ] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert_eq!(harness.query_all_by_label("Overlapping pairs").count(), 2, "the count, and the list's heading");
    let go: Vec<_> = harness.query_all_by_label("Go to").collect();
    assert_eq!(go.len(), 2, "one Go to a row");
    go[1].click();
    harness.run();
    assert_eq!(harness.state().1, Some(ResultAction::GoTo(1)), "the second row's own");
}

#[test]
fn not_analyzed_explains_and_offers_a_run_only_when_there_is_one() {
    let mut harness = dock(Body::NotAnalyzed { why: "Weigh every saved pose.".into(), run: true });
    assert!(harness.query_by_label("Not analyzed").is_some());
    assert!(harness.query_by_label("Weigh every saved pose.").is_some());
    harness.get_by_label("Run analysis").click();
    harness.run();
    assert_eq!(harness.state().1, Some(ResultAction::Run));

    let harness = dock(Body::NotAnalyzed { why: "Nothing to run.".into(), run: false });
    assert!(harness.query_by_label("Run analysis").is_none());
    // No numbers, so no footer to recompute them.
    assert!(harness.query_by_label("Recompute").is_none());
}

#[test]
fn analyzing_shows_progress_and_cancel_when_it_can_be_cancelled() {
    let mut harness =
        dock(Body::Analyzing { step: "Finding ground contacts · 2 of 4 steps".into(), progress: Some(0.5), cancel: true });
    assert!(harness.query_by_label("Analyzing").is_some());
    assert!(harness.query_by_label("Finding ground contacts · 2 of 4 steps").is_some());
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(harness.state().1, Some(ResultAction::Cancel));

    let harness = dock(Body::Analyzing { step: "Checking.".into(), progress: None, cancel: false });
    assert!(harness.query_by_label("Cancel").is_none(), "nothing to cancel, no Cancel");
}

#[test]
fn insufficient_data_says_what_is_missing_and_offers_only_what_exists() {
    let missing = vec![Basis::new(BasisKind::Missing, "25 parts with no weight data (7 kinds) · left out")];
    let harness = dock(Body::Insufficient { why: "Too much weight is unknown.".into(), missing: missing.clone(), offers: vec![] });
    assert!(harness.query_by_label("Insufficient data").is_some());
    assert!(harness.query_by_label("25 parts with no weight data (7 kinds) · left out").is_some());
    assert!(harness.query_by_label("Enter weights…").is_none());
    assert!(harness.query_by_label("Use size estimates").is_none());

    let mut harness = dock(Body::Insufficient {
        why: "Too much weight is unknown.".into(),
        missing,
        offers: vec![Offer::EnterWeights, Offer::UseEstimates],
    });
    harness.get_by_label("Use size estimates").click();
    harness.run();
    assert_eq!(harness.state().1, Some(ResultAction::Offer(Offer::UseEstimates)));
}

#[test]
fn out_of_date_hides_the_old_numbers_and_offers_to_recompute() {
    let mut harness = dock(Body::OutOfDate { was: "rev 14".into(), now: "rev 16".into() });
    assert!(harness.query_by_label("Out of date").is_some());
    assert!(harness.query_by_label("Marginal").is_none(), "no verdict from another revision");
    assert!(harness.query_by_label("Measured").is_none());
    harness.get_by_label("Recompute for rev 16").click();
    harness.run();
    assert_eq!(harness.state().1, Some(ResultAction::Recompute));
}

#[test]
fn findings_are_a_title_a_detail_and_a_way_to_it() {
    let rows = vec![
        FindingRow {
            tone: Tone::Bad,
            title: "2 collisions".into(),
            detail: "Tail feather overlaps Stand by 1.6 mm".into(),
            action: "Go to",
        },
        FindingRow {
            tone: Tone::Warn,
            title: "31 joints to review".into(),
            detail: "The rig is not sure of these joints".into(),
            action: "Review",
        },
    ];
    let mut harness = themed().with_size(egui::vec2(900.0, 200.0)).build_ui_state(
        move |ui, picked: &mut Option<usize>| {
            if let Some(i) = analyze::findings(ui, &rows) {
                *picked = Some(i);
            }
        },
        None,
    );
    harness.run();
    for label in ["2 collisions", "Tail feather overlaps Stand by 1.6 mm", "31 joints to review", "Go to"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    harness.get_by_label("Review").click();
    harness.run();
    assert_eq!(*harness.state(), Some(1));
}

#[test]
fn the_pose_comparison_marks_the_current_pose() {
    let lines = vec![
        PoseLine {
            name: "As built".into(),
            current: false,
            margin: "+18.4 mm · stable".into(),
            tone: Tone::Neutral,
            centre: "128 mm up".into(),
            moved: "0.0 mm".into(),
            note: String::new(),
        },
        PoseLine {
            name: "Takeoff".into(),
            current: true,
            margin: "+3.1 mm · marginal".into(),
            tone: Tone::Warn,
            centre: "142 mm up".into(),
            moved: "21 mm".into(),
            note: String::new(),
        },
    ];
    let mut harness = themed().with_size(egui::vec2(900.0, 200.0)).build_ui(move |ui| analyze::pose_table(ui, &lines));
    harness.run();
    for label in ["Pose", "Stability margin", "Takeoff", "Current", "+3.1 mm · marginal", "21 mm"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    assert_eq!(harness.query_all_by_label("Current").count(), 1, "one pose is current");
}
