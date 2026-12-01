//! POSE's docks and its Poses tab, drawn from plain values and read back by
//! name.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use glam::Vec3;
use litor_build::rig::JointId;
use litor_desktop::ui::pose::joint::{self, Control, HandEdit, JointDock, JointView, LoadReview, NoWorkings, ReviewItem, Standing, Suggestion};
use litor_desktop::ui::pose::library::{self, Bar, Comparison, LibraryAction, PoseCard};
use litor_desktop::ui::pose::rig::{self, RigMenu, RigRow, RigSummary, RowKind};
use litor_desktop::ui::pose::{Draft, JointTab, PoseAction, RigFilter};
use litor_parts::joints::Port;

fn builder<State>(size: egui::Vec2) -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_size(size).with_context_setup(litor_desktop::theme::apply)
}

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

// ---------------------------------------------------------------------------
// the Rig dock
// ---------------------------------------------------------------------------

fn row(kind: RowKind, name: &str, depth: usize, trail: &str, joint: Option<u32>, review: bool, locked: bool) -> RigRow {
    RigRow { kind, name: name.into(), depth, trail: trail.into(), joint: joint.map(JointId), review, locked }
}

fn summary() -> RigSummary {
    RigSummary {
        bodies: 4,
        joints: 3,
        review: 1,
        locked: 1,
        built: "built just now from model rev 16".into(),
        stale: false,
        posed: false,
        rows: vec![
            row(RowKind::Body, "Torso", 0, "root · 412", None, false, false),
            row(RowKind::Joint, "Head joint", 1, "Hinge", Some(1), false, false),
            row(RowKind::Body, "Head", 2, "96", Some(1), false, false),
            row(RowKind::Joint, "Right wing joint", 1, "Ball", Some(2), false, false),
            row(RowKind::Body, "Right wing", 2, "214", Some(2), false, false),
            row(RowKind::Joint, "Wing fold joint", 3, "Click hinge", Some(3), false, true),
            row(RowKind::Body, "Wing fold", 4, "120", Some(3), false, false),
            row(RowKind::Joint, "Tail joint", 1, "Hinge", Some(4), true, false),
            row(RowKind::Body, "Tail", 2, "18", Some(4), false, false),
        ],
    }
}

struct RigState {
    draft: Draft,
    summary: RigSummary,
    action: Option<PoseAction>,
}

fn rig_harness(summary: RigSummary) -> Harness<'static, RigState> {
    let mut harness = builder(egui::vec2(240.0, 720.0)).build_ui_state(
        |ui, state: &mut RigState| {
            if let Some(action) = rig::rig_dock(ui, &mut state.draft, &state.summary, &RigMenu::default()) {
                state.action = Some(action);
            }
        },
        RigState { draft: Draft::default(), summary, action: None },
    );
    harness.run();
    harness
}

#[test]
fn the_rig_dock_has_its_header_actions_filter_and_tree() {
    let harness = rig_harness(summary());
    for label in [
        "Rig",
        "Review 1",
        "More rig actions",
        "Run auto rig",
        "Reset pose",
        "All",
        "Review · 1",
        "Locked · 1",
        "Torso · root · 412",
        "Right wing joint · Ball",
        "Wing fold joint · Click hinge · locked",
        "Tail joint · Hinge · needs review",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    assert!(
        harness.query_all_by_label_contains("4 bodies · 3 joints · built just now from model rev 16").next().is_some(),
        "the meta line says what was found and when"
    );
}

#[test]
fn reset_pose_waits_for_a_pose() {
    let harness = rig_harness(summary());
    assert!(harness.get_by_label("Reset pose").accesskit_node().is_disabled(), "nothing is turned yet");
    let mut posed = summary();
    posed.posed = true;
    let harness = rig_harness(posed);
    assert!(!harness.get_by_label("Reset pose").accesskit_node().is_disabled());
}

#[test]
fn the_review_filter_leaves_only_the_joints_in_doubt() {
    let mut harness = rig_harness(summary());
    harness.get_by_label("Review · 1").click();
    harness.run();
    assert_eq!(harness.state().draft.rig_filter, RigFilter::Review);
    assert!(has(&harness, "Tail joint · Hinge · needs review"));
    assert!(!has(&harness, "Torso · root · 412"), "bodies are not in a filtered list");
    assert!(!has(&harness, "Right wing joint · Ball"));
}

#[test]
fn clicking_a_joint_selects_it_and_opens_the_joint_tab() {
    let mut harness = rig_harness(summary());
    harness.state_mut().draft.joint_tab = JointTab::Review;
    harness.get_by_label("Right wing joint · Ball").click();
    harness.run();
    assert_eq!(harness.state().draft.selected, Some(JointId(2)));
    assert_eq!(harness.state().draft.joint_tab, JointTab::Joint);
    assert_eq!(harness.state().action, Some(PoseAction::Select(JointId(2))));
}

#[test]
fn a_rig_built_before_the_model_changed_says_so() {
    let mut stale = summary();
    stale.stale = true;
    let harness = rig_harness(stale);
    assert!(has(&harness, "The model changed after this rig was built."));
}

#[test]
fn a_model_with_nothing_that_turns_says_why() {
    let harness = rig_harness(RigSummary { bodies: 1, ..RigSummary::default() });
    assert!(harness.query_all_by_label_contains("Nothing in this model turns").next().is_some());
    assert!(!has(&harness, "Review · 0"), "no filter with nothing to filter");
}

// ---------------------------------------------------------------------------
// the Joint dock
// ---------------------------------------------------------------------------

fn shoulder() -> JointView {
    let control = |label, degrees| Control { label, degrees, min: -45.0, max: 45.0, step: None, held: false };
    JointView {
        id: JointId(2),
        name: "Right wing joint".into(),
        meta: "Ball joint · Torso · Right wing (214 parts)".into(),
        confident: true,
        why: "a seated ball".into(),
        port: Port::Ball,
        fixed: "Torso".into(),
        moves: "Right wing".into(),
        pivot: Vec3::new(-212.0, -148.0, 36.0),
        axis: None,
        controls: vec![control("Tilt", 24.0), control("Swing", -45.0), control("Twist", 0.0)],
        locked: false,
        standing: Standing::AtLimit,
        check: "At its limit on Swing · it stops there instead of passing it".into(),
        mirror: Some("Mirror to left".into()),
        turned: true,
        tuned: false,
    }
}

fn review() -> Vec<ReviewItem> {
    vec![ReviewItem {
        joint: JointId(4),
        name: "Tail joint".into(),
        kind: "Hinge?".into(),
        reason: "The ball is not seated in its socket.".into(),
        suggestion: Some(Suggestion { text: "Seat the 2 loose parts, then run auto rig".into(), action: Some(PoseAction::SeatLoose) }),
    }]
}

struct JointState {
    draft: Draft,
    joint: Option<JointView>,
    review: Vec<ReviewItem>,
    load: Option<LoadReview>,
    action: Option<PoseAction>,
}

fn joint_harness(joint: Option<JointView>, review: Vec<ReviewItem>) -> Harness<'static, JointState> {
    let mut harness = builder(egui::vec2(240.0, 900.0)).build_ui_state(
        |ui, state: &mut JointState| {
            let confident = vec![(JointId(1), "Head joint".to_owned(), "Hinge".to_owned())];
            let data = JointDock {
                joint: state.joint.as_ref(),
                review: &state.review,
                confident: &confident,
                hand: HandEdit::default(),
                check: &[],
                load: state.load.as_ref(),
                selection_revision: 0,
                has_selection: false,
            };
            if let Some(action) = joint::joint_dock(ui, &mut state.draft, &data, &mut NoWorkings) {
                state.action = Some(action);
            }
        },
        JointState { draft: Draft::default(), joint, review, load: None, action: None },
    );
    harness.run();
    harness
}

#[test]
fn the_joint_tab_has_every_control_the_design_asks_for() {
    let harness = joint_harness(Some(shoulder()), review());
    for label in [
        "Right wing joint",
        "Ball joint · Torso · Right wing (214 parts)",
        "Confident",
        "Joint",
        "Review 1",
        "Type",
        "Torso · fixed",
        "Right wing · moves",
        "Pick on model",
        "Pivot X",
        "Pivot Y",
        "Pivot Z",
        "Edit limits",
        "Tilt",
        "Swing",
        "Twist",
        "Lock this joint",
        "At its limit on Swing · it stops there instead of passing it",
        "Reset joint",
        "Mirror to left",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
}

#[test]
fn only_a_control_at_its_limit_says_so() {
    let harness = joint_harness(Some(shoulder()), Vec::new());
    assert_eq!(harness.query_all_by_label("Limit reached").count(), 1, "Swing is at -45, the others are inside");
    let mut free = shoulder();
    free.controls[1].degrees = 10.0;
    let harness = joint_harness(Some(free), Vec::new());
    assert!(!has(&harness, "Limit reached"));
}

#[test]
fn a_joint_in_doubt_says_so_quietly_in_its_header() {
    let mut doubtful = shoulder();
    doubtful.confident = false;
    let harness = joint_harness(Some(doubtful), Vec::new());
    assert!(has(&harness, "Needs review"));
    assert!(!has(&harness, "Confident"));
}

#[test]
fn locking_a_joint_asks_for_the_lock() {
    let mut harness = joint_harness(Some(shoulder()), Vec::new());
    harness.get_by_label("Lock this joint").click();
    harness.run();
    assert_eq!(harness.state().action, Some(PoseAction::SetLocked(JointId(2), true)));
}

#[test]
fn the_footer_resets_and_mirrors() {
    let mut harness = joint_harness(Some(shoulder()), Vec::new());
    harness.get_by_label("Mirror to left").click();
    harness.run();
    assert_eq!(harness.state().action, Some(PoseAction::MirrorJoint(JointId(2))));
    harness.get_by_label("Reset joint").click();
    harness.run();
    assert_eq!(harness.state().action, Some(PoseAction::ResetJoint(JointId(2))));

    let mut alone = shoulder();
    alone.mirror = None;
    alone.turned = false;
    let harness = joint_harness(Some(alone), Vec::new());
    assert!(harness.get_by_label("Mirror").accesskit_node().is_disabled(), "nothing stands at its mirror image");
    assert!(harness.get_by_label("Reset joint").accesskit_node().is_disabled(), "already as built");
}

#[test]
fn with_no_joint_the_dock_says_how_to_pick_one() {
    let harness = joint_harness(None, Vec::new());
    assert!(has(&harness, "No joint"));
    assert!(!has(&harness, "Reset joint"), "no footer without a joint");
}

#[test]
fn the_review_tab_lists_each_joint_with_a_reason_and_a_way_out() {
    let mut harness = joint_harness(Some(shoulder()), review());
    harness.get_by_label("Review 1").click();
    harness.run();
    assert_eq!(harness.state().draft.joint_tab, JointTab::Review);
    for label in [
        "Needs review · 1",
        "Tail joint",
        "Hinge?",
        "The ball is not seated in its socket.",
        "Seat the 2 loose parts, then run auto rig",
        "Accept",
        "Edit",
        "Merge bodies…",
        "Split body…",
        "Confident · 1",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }

    harness.get_by_label("Accept").click();
    harness.run();
    assert_eq!(harness.state().action, Some(PoseAction::MarkChecked(JointId(4), true)));

    harness.get_by_label("Edit").click();
    harness.run();
    assert_eq!(harness.state().draft.selected, Some(JointId(4)));
    assert_eq!(harness.state().draft.joint_tab, JointTab::Joint, "Edit opens it in the Joint tab");
}

#[test]
fn the_review_tab_ranks_joints_by_estimated_load_and_goes_to_each() {
    use litor_desktop::ui::analyze::{ListRow, Meter, PartList};
    let mut harness = joint_harness(None, Vec::new());
    let row = |title: &str, ratio: f32| ListRow { title: title.into(), detail: "carries 12 parts, 9.0 g".into(), meter: Some(Meter { ratio }) };
    harness.state_mut().load = Some(LoadReview {
        list: PartList { title: String::new(), rows: vec![row("Left arm joint", 1.4), row("Tail joint", 0.2)], more: 0 },
        joints: vec![JointId(7), JointId(3)],
        free: 2,
    });
    harness.get_by_label("Review").click();
    harness.run();
    for label in ["Joint load", "Estimated", "Left arm joint", "Tail joint", "140%", "20%"] {
        assert!(has(&harness, label), "{label} is missing");
    }
    assert!(harness.query_all_by_label_contains("Estimates for comparing joints").next().is_some());
    assert!(harness.query_all_by_label_contains("2 joints made to turn freely").next().is_some(), "the free ones are counted, not ranked");
    harness.query_all_by_label("Go to").nth(1).expect("a Go to per joint").click();
    harness.run();
    assert_eq!(harness.state().action, Some(PoseAction::ShowJointLoad(JointId(3))));
}

#[test]
fn with_nothing_in_doubt_the_review_tab_says_so() {
    let mut harness = joint_harness(None, Vec::new());
    harness.get_by_label("Review").click();
    harness.run();
    assert!(harness.query_all_by_label_contains("Every joint is confident").next().is_some());
}

// ---------------------------------------------------------------------------
// the Poses tab
// ---------------------------------------------------------------------------

fn cards() -> Vec<PoseCard> {
    vec![
        PoseCard { name: "Rest".into(), meta: "As built".into(), index: None, ..PoseCard::default() },
        PoseCard { name: "Takeoff".into(), meta: "Edited · 6 joints".into(), index: Some(0), current: true, dirty: true, ..PoseCard::default() },
        PoseCard { name: "Glide".into(), meta: "Saved Nov 26".into(), index: Some(1), ..PoseCard::default() },
    ]
}

struct CardState {
    cards: Vec<PoseCard>,
    hovered: Option<usize>,
    rename: String,
    action: Option<LibraryAction>,
}

fn card_harness() -> Harness<'static, CardState> {
    let mut harness = builder(egui::vec2(900.0, 120.0)).build_ui_state(
        |ui, state: &mut CardState| {
            if let Some(action) = library::cards(ui, &state.cards, &mut state.hovered, &mut state.rename) {
                state.action = Some(action);
            }
        },
        CardState { cards: cards(), hovered: None, rename: String::new(), action: None },
    );
    harness.run();
    harness
}

#[test]
fn the_cards_name_each_pose_and_mark_the_one_in_hand() {
    let harness = card_harness();
    for label in ["Rest", "Takeoff · unsaved changes", "Glide"] {
        assert!(has(&harness, label), "{label} is missing");
    }
    assert!(harness.get_by_label("Takeoff · unsaved changes").accesskit_node().toggled() == Some(egui::accesskit::Toggled::True));
    assert_ne!(harness.get_by_label("Glide").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
}

#[test]
fn a_card_click_loads_it_and_rest_goes_back_to_the_build() {
    let mut harness = card_harness();
    harness.get_by_label("Glide").click();
    harness.run();
    assert_eq!(harness.state().action, Some(LibraryAction::Load(1)));
    harness.get_by_label("Rest").click();
    harness.run();
    assert_eq!(harness.state().action, Some(LibraryAction::Rest));
}

#[test]
fn a_cards_menu_keeps_its_width_however_long_it_stays_open() {
    // Its name and note fields once asked for all the width there was, and
    // the menu grew a little every frame until it spanned the window.
    let mut harness = builder(egui::vec2(1600.0, 700.0)).build_ui_state(
        |ui, state: &mut CardState| {
            if let Some(action) = library::cards(ui, &state.cards, &mut state.hovered, &mut state.rename) {
                state.action = Some(action);
            }
        },
        CardState { cards: cards(), hovered: None, rename: String::new(), action: None },
    );
    harness.run();
    harness.get_by_label("Glide").click_secondary();
    harness.run_steps(60);
    for label in ["Pose name", "Pose note"] {
        let b = harness.get_by_label(label).accesskit_node().bounding_box().expect("drawn");
        let width = (b.x1 - b.x0) as f32;
        assert!(width < 300.0, "{label} is {width} wide after a second open");
    }
}

struct BarState {
    bar: Bar,
    save_as: String,
    action: Option<LibraryAction>,
}

fn bar_harness(bar: Bar) -> Harness<'static, BarState> {
    let mut harness = builder(egui::vec2(800.0, 36.0)).build_ui_state(
        |ui, state: &mut BarState| {
            let rect = ui.max_rect();
            if let Some(action) = library::bar(ui, rect, &state.bar, &mut state.save_as) {
                state.action = Some(action);
            }
        },
        BarState { bar, save_as: String::new(), action: None },
    );
    harness.run();
    harness
}

#[test]
fn the_tab_row_says_which_pose_and_offers_to_save_it() {
    let bar = Bar {
        status: "Takeoff · unsaved changes".into(),
        save_blocked: None,
        save_as_blocked: None,
        compare: vec![Comparison { name: "Glide".into(), line: "6 joints differ".into() }],
        names: vec!["Takeoff".into(), "Glide".into()],
    };
    let mut harness = bar_harness(bar);
    for label in ["Takeoff · unsaved changes", "Compare", "Save as new…", "Save pose"] {
        assert!(has(&harness, label), "{label} is missing");
    }
    harness.get_by_label("Save pose").click();
    harness.run();
    assert_eq!(harness.state().action, Some(LibraryAction::Save));
}

#[test]
fn a_saved_pose_with_no_changes_has_nothing_to_save() {
    let bar = Bar {
        status: "Takeoff · saved".into(),
        save_blocked: Some("Nothing has changed since it was saved"),
        ..Bar::default()
    };
    let harness = bar_harness(bar);
    assert!(harness.get_by_label("Save pose").accesskit_node().is_disabled());
    assert!(harness.get_by_label("Compare").accesskit_node().is_disabled(), "nothing saved to compare with");
}

#[test]
fn the_pose_glyphs_are_in_the_font() {
    let ctx = egui::Context::default();
    litor_desktop::theme::apply(&ctx);
    let mut output = ctx.run_ui(Default::default(), |_| {});
    output.textures_delta.clear();
    let font = ultima_egui::icon_font(16.0);
    use ultima_egui::icons as lucide;
    for glyph in [
        lucide::BOX,
        lucide::CIRCLE_DOT,
        lucide::TRIANGLE_ALERT,
        lucide::LOCK,
        lucide::ELLIPSIS,
        lucide::REFRESH_CW,
        lucide::ROTATE_CCW,
        lucide::ANCHOR,
        lucide::UNDO_2,
        lucide::MAGNET,
        lucide::ERASER,
        lucide::FLIP_HORIZONTAL,
        lucide::STAMP,
        lucide::CROSSHAIR,
        lucide::CIRCLE_CHECK,
        lucide::CIRCLE_ALERT,
        lucide::COMBINE,
        lucide::SCISSORS,
        lucide::LIGHTBULB,
        lucide::INFO,
        lucide::CHECK,
        lucide::PERSON_STANDING,
        lucide::PENCIL,
        lucide::COPY,
        lucide::TRASH_2,
        lucide::GIT_COMPARE,
    ] {
        assert!(ctx.fonts_mut(|f| f.has_glyph(&font, glyph)), "U+{:04X} is not in the icon font", glyph as u32);
    }
}
