//! LEFA feedback and the exports to LEFA, drawn and pressed: the Feedback
//! drawer over canned threads, resolve against a stand-in server, Get parts'
//! numbers, and Add to LEFA's photos and manual.

#[path = "../../../crates/litor_lefa/tests/common/mod.rs"]
mod mock;

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_desktop::app::lefa::Lefa;
use litor_desktop::app::lefa::feedback::wanted::{self, Scope, Tally};
use litor_desktop::app::lefa::feedback::{Context, Feedback};
use litor_desktop::ui::lefa::AccountShown;
use litor_desktop::ui::lefa_feedback::{
    self as view, DrawerAction, ManualAction, ManualView, PartsAction, PartsView, PhotosAction, PhotosView, Thumb,
};
use litor_lefa::{FeedbackStatus, MediaTarget, TokenStore};
use mock::{Mock, Reply};
use serde_json::json;

const SERVER: &str = "http://lefa.test";

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn row_json(number: u32, status: &str, part: u64, replies: usize) -> serde_json::Value {
    let replies: Vec<serde_json::Value> =
        (0..replies).map(|_| json!({ "author": "creator", "body": "On it", "created_at": "2026-11-29T05:00:00.000Z" })).collect();
    json!({
        "number": number, "status": status, "part": part.to_string(), "other_part": null, "anchor_kind": "part",
        "local_point": [0, 4, 0], "local_normal": null,
        "camera": { "position": [0, 40, 160], "target": [0, 0, 0], "fov": 40 },
        "pose": null, "rebase": null, "revision": 4, "model_hash": null, "comment_id": format!("c{number}"),
        "body": format!("Comment {number}"), "created_at": format!("2026-11-29T0{number}:00:00.000Z"),
        "author": "@brickbuilder", "target_kind": "project", "target_id": "p1", "replies": replies
    })
}

/// Five threads: two open, two that need review (one LEFA's word, one whose
/// part is gone), one resolved. #2 and #5 have been read here.
fn canned() -> Feedback {
    let rows = vec![
        row_json(1, "open", 10, 0),
        row_json(2, "open", 11, 1),
        row_json(3, "needs_review", 10, 0),
        row_json(4, "open", 99, 0),
        row_json(5, "resolved", 11, 0),
    ];
    let mut fb = Feedback::default();
    fb.project = Some("p1".into());
    fb.loaded_at = Some(1);
    fb.rows = rows.into_iter().map(|r| serde_json::from_value(r).unwrap()).collect();
    fb.seen.mark_read(SERVER, "p1", "c2", 1);
    fb.seen.mark_read(SERVER, "p1", "c5", 0);
    fb
}

struct Drawer {
    fb: Feedback,
    lefa: Option<Lefa>,
    /// The link's account, when it is not the one signed in.
    other: Option<String>,
    /// The revision this copy was synced from.
    base: Option<u32>,
    /// The last action the drawer asked of the app.
    asked: Option<DrawerAction>,
}

fn drawer(fb: Feedback, lefa: Option<Lefa>) -> Harness<'static, Drawer> {
    drawer_on(fb, lefa, None, None)
}

fn drawer_on(fb: Feedback, lefa: Option<Lefa>, other: Option<&str>, base: Option<u32>) -> Harness<'static, Drawer> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<Drawer>::builder()
        .with_size(egui::vec2(400.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Drawer| {
                if let Some(lefa) = &mut s.lefa {
                    s.fb.poll(lefa, SERVER, "Voltron");
                }
                let present = |id: u64| id == 10 || id == 11;
                let part = |id: u64| present(id).then(|| ("Bracket 1 x 2 - 1 x 2 Down".to_owned(), Some("Chest".to_owned())));
                let cx = Context {
                    account: AccountShown::Connected,
                    linked: true,
                    name: "Voltron",
                    server: SERVER,
                    project: "p1",
                    handle: "creator",
                    other_account: s.other.as_deref(),
                    base: s.base,
                    now: 1_795_000_000,
                    present: &present,
                    part: &part,
                };
                let shown = s.fb.view(&cx);
                let mut reply = std::mem::take(&mut s.fb.reply);
                let action = view::drawer(ui, &shown, &mut reply);
                s.fb.reply = reply;
                let Some(action) = action else { return };
                s.asked = Some(action.clone());
                if s.fb.apply(&action, SERVER) {
                    return;
                }
                if let (Some(lefa), Some(id)) = (&s.lefa, s.fb.selected.clone()) {
                    let status = match action {
                        DrawerAction::Resolve => FeedbackStatus::Resolved,
                        DrawerAction::Reopen => FeedbackStatus::Open,
                        _ => return,
                    };
                    s.fb.set_status(lefa.client().unwrap(), lefa.jobs(), &id, status);
                }
            },
            Drawer { fb, lefa, other: other.map(str::to_owned), base, asked: None },
        );
    harness.run();
    harness
}

/// Over the viewport: how many pins have no part here, and the camera chip
/// of one that has none.
#[test]
fn the_viewport_says_which_pins_have_no_part_here() {
    #[derive(Default)]
    struct Chips {
        show: bool,
        back: bool,
    }
    let mut harness = Harness::<Chips>::builder()
        .with_size(egui::vec2(900.0, 600.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Chips| {
                let ctx = ui.ctx();
                let viewport = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 600.0));
                if view::gone_chip(ctx, viewport, 2) {
                    s.show = true;
                }
                let top = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(900.0, 300.0));
                if view::camera_chip(ctx, top, Some(4)) {
                    s.back = true;
                }
            },
            Chips::default(),
        );
    harness.run();
    assert!(has(&harness, "2 pins have no part in this model"));
    assert!(has(&harness, "Where pin 4 was seen from · its part isn't in this model"));
    harness.get_by_label("Show").click();
    harness.run();
    assert!(harness.state().show, "Show lists them in the drawer");
    harness.get_by_label("Back to my view").click();
    harness.run();
    assert!(harness.state().back);
}

#[test]
fn a_thread_written_on_another_revision_says_so() {
    // Every canned thread is on v4; this copy was synced from v6.
    let mut harness = drawer_on(canned(), None, None, Some(6));
    assert!(has(&harness, "Written on v4 · you're on v6"), "in the list");
    harness.get_by_label("Feedback #1").click();
    harness.run();
    assert!(has(&harness, "Written on v4 · you're on v6"), "and in the thread");
    // The same revision says nothing more than it did.
    let harness = drawer_on(canned(), None, None, Some(4));
    assert!(!has(&harness, "Written on v4 · you're on v4"));
    assert!(harness.query_all_by_label_contains("you're on").next().is_none());
}

#[test]
fn a_pin_whose_part_is_gone_offers_where_it_was_seen_from_and_no_other_part() {
    let mut harness = drawer(canned(), None);
    harness.get_by_label("Feedback #4").click();
    harness.run();
    assert!(has(&harness, "This part isn't in this model. Pick the part it should follow, or leave it."));
    assert!(has(&harness, "A part no longer in this model"));
    assert!(!has(&harness, "Show in viewport"), "there is no part to select");
    harness.get_by_label("Show where it was").click();
    harness.run();
    assert_eq!(harness.state().asked, Some(DrawerAction::ShowWhereItWas));
    // LEFA's own review keeps its part here: nothing to look for.
    let mut harness = drawer(canned(), None);
    harness.get_by_label("Feedback #3").click();
    harness.run();
    assert!(!has(&harness, "Show where it was"));
}

#[test]
fn another_accounts_project_says_whose_and_lists_nothing() {
    let harness = drawer_on(canned(), None, Some("mira"), Some(4));
    assert!(has(&harness, "Linked by another account — @mira"));
    assert!(has(&harness, "Connect as @mira to sync it, or unlink it in Project connection settings to link it to a project of yours."));
    assert!(!has(&harness, "Feedback #1"), "not this account's to read");
    assert!(!has(&harness, "Open on LEFA"), "its page is not this account's");
    assert!(has(&harness, "Connect to LEFA…"), "connecting as that account is what reads it");
}

#[test]
fn the_drawer_counts_filters_and_opens_a_thread() {
    let mut harness = drawer(canned(), None);
    assert!(has(&harness, "2 open · 3 unread"));
    for chip in ["Open 2", "Unread 3", "Needs review 2", "Resolved 1", "All 5"] {
        assert!(has(&harness, chip), "{chip} is missing");
    }
    for n in 1..=5 {
        assert!(has(&harness, &format!("Feedback #{n}")), "All shows #{n}");
    }

    harness.get_by_label("Unread 3").click();
    harness.run();
    assert_eq!(harness.state().fb.filter, litor_desktop::app::lefa::feedback::threads::Filter::Unread);
    assert!(!has(&harness, "Feedback #2") && !has(&harness, "Feedback #5"), "read threads leave the Unread list");
    assert!(has(&harness, "Feedback #4"));
    assert!(has(&harness, "Needs review · part not in this model"));

    harness.get_by_label("Needs review 2").click();
    harness.run();
    assert!(has(&harness, "Feedback #3") && has(&harness, "Feedback #4") && !has(&harness, "Feedback #1"));

    // A thread opens on its detail, and is read.
    harness.get_by_label("Feedback #3").click();
    harness.run();
    assert_eq!(harness.state().fb.selected.as_deref(), Some("c3"));
    assert!(has(&harness, "This part changed since the comment was written. Pick the part it should follow, or leave it."));
    assert!(has(&harness, "Pick a part") && has(&harness, "Keep as general comment"));
    assert!(has(&harness, "Resolve thread"));
    assert!(has(&harness, "Replies post to LEFA as @creator."));

    // Keep as general comment: the thread stops asking for a part, here.
    harness.get_by_label("Keep as general comment").click();
    harness.run();
    assert!(harness.state().fb.is_general(SERVER, "c3"));
    assert!(!has(&harness, "Pick a part"));

    harness.get_by_label("Back to all feedback").click();
    harness.run();
    assert!(has(&harness, "Needs review 1"), "kept as general, it counts as open");
    assert!(has(&harness, "Open 3"));
}

#[test]
fn a_thread_whose_part_is_here_offers_show_in_viewport() {
    let mut harness = drawer(canned(), None);
    harness.get_by_label("Feedback #2").click();
    harness.run();
    assert!(has(&harness, "Bracket 1 x 2 - 1 x 2 Down"));
    assert!(has(&harness, "Chest · written on v4"));
    assert!(has(&harness, "Show in viewport"));
    assert!(has(&harness, "On it"), "the reply shows");
}

#[test]
fn resolve_goes_to_lefa_and_the_thread_says_so() {
    let mock = Mock::start(|r| {
        assert_eq!(r.method, "PATCH");
        let mut row = row_json(1, "resolved", 10, 0);
        row["status"] = json!(r.json()["status"].as_str().unwrap_or("open"));
        Reply::json(200, json!({ "feedback": row }))
    });
    let mut lefa = Lefa::with_store(&mock.base, TokenStore::memory());
    let me: litor_lefa::Me = serde_json::from_value(json!({
        "user": { "id": "u1", "handle": "creator", "displayName": "Creator", "avatarUrl": null },
        "token": { "name": "Litor", "prefix": "lefa_goo", "createdAt": "2026-11-29T03:00:00.000Z", "lastUsedAt": null }
    }))
    .unwrap();
    lefa.canned(Some(me), Vec::new());
    let mut harness = drawer(canned(), Some(lefa));
    harness.get_by_label("Feedback #1").click();
    harness.run();
    harness.get_by_label("Resolve thread").click();
    let start = Instant::now();
    while !has(&harness, "Reopen thread") {
        assert!(start.elapsed() < Duration::from_secs(5), "never resolved");
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
    harness.run();
    let r = mock.only();
    assert!(r.target.ends_with("/projects/p1/feedback/c1"), "{}", r.target);
    assert_eq!(r.json(), json!({ "status": "resolved" }));
    assert_eq!(harness.state().fb.row("c1").unwrap().status, FeedbackStatus::Resolved);
}

// ---------------------------------------------------------------------------
// Get parts (LF-18)
// ---------------------------------------------------------------------------

struct Parts {
    view: PartsView,
    picked: Option<PartsAction>,
}

#[test]
fn get_parts_shows_the_parts_and_the_variants() {
    // 1,234 parts in 37 part × colour variants, some written with `.dat`.
    let mut list: Vec<(String, u16)> = Vec::new();
    for i in 0..1234u32 {
        let part = format!("{}{}", 3000 + i % 37, if i % 2 == 0 { ".dat" } else { "" });
        list.push((part, 4));
    }
    let lines = wanted::lines(list.iter().map(|(p, c)| (p.as_str(), *c)));
    let tally = Tally::of(&lines);
    assert_eq!(tally, Tally { parts: 1234, variants: 37 });
    assert!(lines.iter().all(|l| !l.part.ends_with(".dat")));

    let view = PartsView {
        under: "Voltron · this Mac".into(),
        tally,
        scope: Scope::All,
        all: Some("1,234 parts".into()),
        selected: Some("1 part · Brick 2 x 4".into()),
        submodel: None,
        linked: true,
        unlinked_ok: true,
        busy: false,
        error: None,
    };
    let mut harness = Harness::<Parts>::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Parts| {
                let ctx = &ui.ctx().clone();
                if let Some(a) = view::parts_dialog(ctx, &s.view) {
                    if let PartsAction::Scope(scope) = a {
                        s.view.scope = scope;
                    }
                    s.picked = Some(a);
                }
            },
            Parts { view, picked: None },
        );
    harness.run();
    assert!(has(&harness, "Get parts on LEFA"));
    assert!(has(&harness, "1,234") && has(&harness, "37"));
    assert!(has(&harness, "unique part variants · part × colour"));
    assert!(has(&harness, "Check what you own, get a quote and order on LEFA."));
    harness.get_by_label("Selected parts only").click();
    harness.run();
    assert_eq!(harness.state().view.scope, Scope::Selected);
    // No submodel open: that scope cannot be picked.
    harness.get_by_label("Current submodel").click();
    harness.run();
    assert_eq!(harness.state().view.scope, Scope::Selected);
    harness.get_by_label("Continue on LEFA").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(PartsAction::Continue));
}

/// The dialog for a model that is not linked: Continue when LEFA takes a
/// list with no project, Link when it does not (an older LEFA).
fn unlinked_parts(unlinked_ok: bool) -> Harness<'static, Parts> {
    let view = PartsView {
        under: "Moon base · this Mac".into(),
        tally: Tally { parts: 12, variants: 3 },
        scope: Scope::All,
        all: Some("12 parts".into()),
        selected: None,
        submodel: None,
        linked: false,
        unlinked_ok,
        busy: false,
        error: None,
    };
    let mut harness = Harness::<Parts>::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Parts| {
                let ctx = &ui.ctx().clone();
                if let Some(a) = view::parts_dialog(ctx, &s.view) {
                    s.picked = Some(a);
                }
            },
            Parts { view, picked: None },
        );
    harness.run();
    harness
}

#[test]
fn get_parts_goes_on_without_a_project_where_lefa_takes_one() {
    let mut harness = unlinked_parts(true);
    assert!(has(&harness, "This model is not on LEFA. The list goes to your account, on no project."));
    assert!(!has(&harness, "Link to LEFA…"));
    harness.get_by_label("Continue on LEFA").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(PartsAction::Continue));

    // An older LEFA: as before, the model has to be linked first.
    let mut harness = unlinked_parts(false);
    assert!(has(&harness, "Get parts needs this model linked to a LEFA project."));
    assert!(!has(&harness, "Continue on LEFA"));
    harness.get_by_label("Link to LEFA…").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(PartsAction::Link));
}

// ---------------------------------------------------------------------------
// Add to LEFA, photos (LF-17)
// ---------------------------------------------------------------------------

struct Photos {
    view: PhotosView,
    picked: Option<PhotosAction>,
}

#[test]
fn the_photo_dialog_ticks_shots_and_says_what_goes_where() {
    let thumb = |name: &str, selected| Thumb { name: name.into(), meta: "3840 × 2160 · PNG".into(), texture: None, selected };
    let view = PhotosView {
        under: "Voltron · rendered shots from PHOTO".into(),
        thumbs: vec![thumb("Hero", true), thumb("Front", false), thumb("Desk", false)],
        projects: vec![("p1".into(), "Voltron".into())],
        project: "p1".into(),
        target: Some(MediaTarget::Gallery),
        public: Some("Voltron is public. The gallery changes for everyone when you upload.".into()),
        footer: "Full-size PNG · about 8.3 MB".into(),
        ..PhotosView::default()
    };
    let mut harness = Harness::<Photos>::builder()
        .with_size(egui::vec2(1000.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Photos| {
                let ctx = &ui.ctx().clone();
                if let Some(a) = view::photos_dialog(ctx, &s.view) {
                    match &a {
                        PhotosAction::Toggle(i) => s.view.thumbs[*i].selected = !s.view.thumbs[*i].selected,
                        PhotosAction::Target(t) => s.view.target = Some(*t),
                        _ => {}
                    }
                    s.picked = Some(a);
                }
            },
            Photos { view, picked: None },
        );
    harness.run();
    assert!(has(&harness, "Add to LEFA"));
    assert!(has(&harness, "1 of 3 selected"));
    assert!(has(&harness, "Upload 1 photo"));
    assert!(has(&harness, "Voltron is public. The gallery changes for everyone when you upload."));
    harness.get_by_label("Front").click();
    harness.run();
    assert!(has(&harness, "Upload 2 photos"));
    harness.get_by_label("New post draft").click();
    harness.run();
    assert_eq!(harness.state().view.target, Some(MediaTarget::PostDraft));
    harness.get_by_label("Upload 2 photos").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(PhotosAction::Upload));
}

struct Manual {
    view: ManualView,
    picked: Option<ManualAction>,
}

#[test]
fn the_manual_dialog_says_it_replaces_the_projects_one_pdf() {
    let view = ManualView {
        under: "Voltron · exported instructions".into(),
        file: "Voltron - Full build.pdf".into(),
        pages: "10 pages".into(),
        projects: vec![("p1".into(), "Voltron".into())],
        project: "p1".into(),
        footer: "PDF · about 9 MB".into(),
        ..ManualView::default()
    };
    let mut harness = Harness::<Manual>::builder()
        .with_size(egui::vec2(1000.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Manual| {
                let ctx = &ui.ctx().clone();
                if let Some(a) = view::manual_dialog(ctx, &s.view) {
                    s.picked = Some(a);
                }
            },
            Manual { view, picked: None },
        );
    harness.run();
    assert!(has(&harness, "Voltron - Full build.pdf"));
    assert!(has(
        &harness,
        "It becomes the project's instructions PDF on LEFA and replaces any earlier one: LEFA keeps one per project, not one per version. Up to 50 MB."
    ));
    // LEFA keeps no manual per version, so nothing offers one.
    assert!(harness.query_all_by_label_contains("manual for v").next().is_none());
    assert!(harness.query_all_by_label_contains("version's page").next().is_none());
    harness.get_by_label("Upload PDF").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(ManualAction::Upload));
    assert!(!has(&harness, "Export again"), "a PDF of the project's revision has nothing to warn of");
}

#[test]
fn a_manual_of_another_revision_is_said_with_export_again_and_can_still_go() {
    let view = ManualView {
        under: "Voltron · exported instructions".into(),
        file: "Voltron - Full build.pdf".into(),
        pages: "382 pages".into(),
        projects: vec![("p1".into(), "Voltron".into())],
        project: "p1".into(),
        footer: "PDF · about 40 MB".into(),
        mismatch: Some("This PDF was made from v6. The project on LEFA is at v7 now.".into()),
        ..ManualView::default()
    };
    let mut harness = Harness::<Manual>::builder()
        .with_size(egui::vec2(1000.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Manual| {
                let ctx = &ui.ctx().clone();
                if let Some(a) = view::manual_dialog(ctx, &s.view) {
                    s.picked = Some(a);
                }
            },
            Manual { view, picked: None },
        );
    harness.run();
    assert!(has(&harness, "This PDF was made from v6. The project on LEFA is at v7 now."));
    assert!(has(&harness, "Upload it as it is, or export it again from the model now."));
    harness.get_by_label("Export again").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(ManualAction::ExportAgain));
    // A warning, not a refusal.
    harness.get_by_label("Upload PDF").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(ManualAction::Upload));
}
