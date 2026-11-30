//! Share, Sync and Publish's dialogs, drawn and pressed: Link to LEFA (new
//! or existing), Sync changes, Publish (Unlisted not yet), the conflict and
//! the project's connection.

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::app::lefa::sync::Changes;
use litor_desktop::ui::lefa_share::{
    self as share, ChangesShown, ConflictAction, ConflictChoice, ConflictView, ConnectionAction, ConnectionView, LinkAction, LinkChoice,
    LinkDraft, LinkMode, LinkView, Pick, PinsShown, PublishAction, PublishDraft, PublishView, Side, SyncAction, SyncView, Visibility,
};
use litor_lefa::SyncPolicy;
use ultima_egui::icons as lucide;

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn harness<S: 'static>(state: S, draw: impl FnMut(&egui::Context, &mut S) + 'static) -> Harness<'static, S> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut draw = draw;
    let mut h = Harness::<S>::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(move |ui, state: &mut S| draw(ui.ctx(), state), state);
    h.run();
    h
}

// ---------------------------------------------------------------------------
// Link to LEFA (LF-06)
// ---------------------------------------------------------------------------

struct Linking {
    choices: Vec<LinkChoice>,
    draft: LinkDraft,
    actions: Vec<LinkAction>,
}

fn link_harness() -> Harness<'static, Linking> {
    let choices = vec![
        LinkChoice { id: "voltron".into(), title: "Voltron".into(), meta: "Online only · v5 private".into(), photo: false },
        LinkChoice { id: "beetle".into(), title: "Brass Beetle".into(), meta: "Photo project · 12 photos".into(), photo: true },
    ];
    let state = Linking { choices, draft: LinkDraft { title: "Voltron".into(), ..LinkDraft::default() }, actions: Vec::new() };
    harness(state, |ctx, s: &mut Linking| {
        let view = LinkView {
            name: "Voltron",
            summary: "2,317 parts · 761 steps · on this Mac",
            choices: &s.choices,
            listing: false,
            count: "Projects you can link · 2 of 3 · Clockwork Dragon is already linked to another file",
            unsaved: false,
            busy: false,
            error: None,
        };
        if let Some(a) = share::link_dialog(ctx, &view, &mut s.draft) {
            s.actions.push(a);
        }
    })
}

#[test]
fn link_makes_a_new_project_by_default() {
    let mut h = link_harness();
    assert!(has(&h, "Link to LEFA"));
    assert!(has(&h, "Linking doesn't publish anything."));
    assert_eq!(h.state().draft.mode, LinkMode::New);
    assert!(has(&h, "Project title"), "the new project's title, the document's name");
    h.get_by_label("Link project").click();
    h.run();
    assert_eq!(h.state().actions, vec![LinkAction::Confirm]);
    assert_eq!(h.state().draft.title, "Voltron");
}

#[test]
fn link_an_existing_project_lists_them_and_says_what_a_photo_project_keeps() {
    let mut h = link_harness();
    h.get_by_label("Link an existing project").click();
    h.run();
    assert_eq!(h.state().draft.mode, LinkMode::Existing);
    assert!(has(&h, "Voltron") && has(&h, "Brass Beetle"));
    assert!(has(&h, "Projects you can link · 2 of 3 · Clockwork Dragon is already linked to another file"));
    // Nothing picked: nothing to link to.
    assert!(h.get_by_label("Link project").accesskit_node().is_disabled());
    h.get_by_role_and_label(Role::RadioButton, "Brass Beetle").click();
    h.run();
    assert_eq!(h.state().draft.picked.as_deref(), Some("beetle"));
    assert!(has(&h, "A photo project: its photos, description and comments stay. This model becomes its first revision."));
    h.get_by_label("Link project").click();
    h.run();
    assert_eq!(h.state().actions, vec![LinkAction::Confirm]);
}

// ---------------------------------------------------------------------------
// Sync changes (LF-07)
// ---------------------------------------------------------------------------

struct Syncing {
    changes: ChangesShown,
    note: String,
    actions: Vec<SyncAction>,
}

fn sync_harness(changes: ChangesShown) -> Harness<'static, Syncing> {
    harness(Syncing { changes, note: String::new(), actions: Vec::new() }, |ctx, s: &mut Syncing| {
        let view = SyncView {
            name: "Voltron",
            here: Side { icon: lucide::LAPTOP, caption: "On this Mac", title: "Revision 16", meta: "saved · 2,333 parts" },
            there: Side { icon: lucide::CLOUD, caption: "On LEFA", title: "v5", meta: "yesterday · 2,317 parts" },
            changes: s.changes,
            public: "The public version (v4) won't change.",
            footer: "Uploads as v6 · only you can see it",
            running: false,
        };
        if let Some(a) = share::sync_dialog(ctx, &view, &mut s.note) {
            s.actions.push(a);
        }
    })
}

#[test]
fn sync_says_what_changed_and_that_the_public_version_stays() {
    let changes = Changes { added: 24, removed: 8, modified: 16, poses: true, parts_then: 2317, parts_now: 2333 };
    let mut h = sync_harness(ChangesShown::Counted { since: 5, changes });
    for label in [
        "Sync changes",
        "Revision 16",
        "v5",
        "Changes since v5",
        "Parts added",
        "+24",
        "Parts removed",
        "-8",
        "Parts modified",
        "16",
        "Poses",
        "The public version (v4) won't change.",
        "Uploads as v6 · only you can see it",
    ] {
        assert!(has(&h, label), "{label}");
    }
    h.get_by_label("Sync revision").click();
    h.run();
    assert_eq!(h.state().actions, vec![SyncAction::Sync]);
}

#[test]
fn sync_with_nothing_new_has_nothing_to_send() {
    let h = sync_harness(ChangesShown::Nothing);
    assert!(has(&h, "Nothing has changed since the last sync."));
    assert!(h.get_by_label("Sync revision").accesskit_node().is_disabled());
}

// ---------------------------------------------------------------------------
// Publish (LF-09)
// ---------------------------------------------------------------------------

struct Publishing {
    draft: PublishDraft,
    actions: Vec<PublishAction>,
}

#[test]
fn publish_offers_the_latest_synced_or_a_sync_first_and_unlisted_is_not_yet() {
    let draft = PublishDraft {
        pick: Pick::Revision(5),
        title: "Voltron".into(),
        note: String::new(),
        visibility: Visibility::Public,
        photos: false,
        manual: false,
    };
    let pins = PinsShown {
        summary: "Feedback pins on v4: 2 carry over, 1 loses its part.".into(),
        lines: vec!["#3 Loose axle — the part is gone".into()],
        busy: false,
        warn: true,
    };
    let mut h = harness(Publishing { draft, actions: Vec::new() }, move |ctx, s: &mut Publishing| {
        let view = PublishView {
            name: "Voltron",
            header: "v5 · 2,317 parts",
            header_meta: "Synced · private · yesterday",
            public: Some(4),
            offer: Some((5, "latest synced", "Wings rebuilt · yesterday")),
            sync_first: Some(("Sync Revision 16 first", "Revision 16 has changes that are only on this Mac. Syncs it as v6, then publishes v6.")),
            shots: 2,
            manual: Some("1 document"),
            busy: false,
            converting: false,
            error: None,
            pins: Some(&pins),
        };
        if let Some(a) = share::publish_dialog(ctx, &view, &mut s.draft) {
            s.actions.push(a);
        }
    });
    for label in [
        "Publish to LEFA",
        "v5 · latest synced",
        "Sync Revision 16 first",
        "Public",
        "Private draft",
        "3D model",
        "Parts list",
        "Photos",
        "Instructions PDF",
        "More settings in LEFA Studio",
        "Feedback pins on v4: 2 carry over, 1 loses its part.",
        "#3 Loose axle — the part is gone",
    ] {
        assert!(has(&h, label), "{label}");
    }
    assert!(h.get_by_label("Unlisted").accesskit_node().is_disabled(), "not available yet");
    assert!(h.get_by_label("3D model").accesskit_node().is_disabled(), "always included");
    h.get_by_label("Sync Revision 16 first").click();
    h.run();
    h.get_by_label("Private draft").click();
    h.run();
    h.get_by_label("Photos").click();
    h.run();
    assert_eq!(h.state().draft.pick, Pick::SyncFirst);
    assert_eq!(h.state().draft.visibility, Visibility::Private);
    assert!(h.state().draft.photos);
    h.get_by_label("More settings in LEFA Studio").click();
    h.run();
    h.query_all_by_label("Publish to LEFA").last().expect("the button").click();
    h.run();
    assert_eq!(h.state().actions, vec![PublishAction::Studio, PublishAction::Publish]);
}

// ---------------------------------------------------------------------------
// the conflict (LF-14)
// ---------------------------------------------------------------------------

struct Conflicted {
    choice: ConflictChoice,
    kept: Option<String>,
    actions: Vec<ConflictAction>,
}

#[test]
fn a_conflict_keeps_both_unless_told_otherwise() {
    let mut h = harness(Conflicted { choice: ConflictChoice::default(), kept: None, actions: Vec::new() }, |ctx, s: &mut Conflicted| {
        let view = ConflictView {
            name: "Voltron",
            here: Side { icon: lucide::LAPTOP, caption: "On this Mac", title: "Revision 16", meta: "2,333 parts · modified 10 min ago" },
            there: Side { icon: lucide::CLOUD, caption: "On LEFA", title: "v6", meta: "2,345 parts · 5 min ago" },
            base: Some(5),
            latest: 6,
            local: "Revision 16",
            next: 7,
            public: Some(4),
            update_only: false,
            busy: false,
            error: None,
            kept: s.kept.as_deref(),
        };
        if let Some(a) = share::conflict_dialog(ctx, &view, &mut s.choice) {
            s.actions.push(a);
        }
    });
    for label in ["Both copies changed", "Both start from v5.", "Compare revisions", "Use the LEFA version", "Upload local as a new revision", "Decide later"] {
        assert!(has(&h, label), "{label}");
    }
    assert!(has(&h, "Nothing merges automatically. The public version (v4) doesn't change."));
    assert_eq!(h.state().choice, ConflictChoice::KeepBoth);
    h.get_by_label("Upload local as a new revision").click();
    h.run();
    assert_eq!(h.state().choice, ConflictChoice::UploadLocal);
    assert!(has(&h, "Upload as new revision"), "the button says what happens");
    h.get_by_label("Compare revisions").click();
    h.run();
    h.get_by_label("Upload as new revision").click();
    h.run();
    assert_eq!(h.state().actions, vec![ConflictAction::Compare, ConflictAction::Go]);
    // Keep both done: the copy, and Open copy.
    h.state_mut().kept = Some("~/Documents/Voltron (LEFA v6).litor".into());
    h.run();
    assert!(has(&h, "v6 is saved beside this model."));
    // A click on the same spot this soon would read as a double click.
    for _ in 0..40 {
        h.step();
    }
    h.get_by_label("Open copy").click();
    h.run();
    assert_eq!(h.state().actions.last(), Some(&ConflictAction::OpenCopy), "{:?}", h.state().actions);
}

// ---------------------------------------------------------------------------
// Project connection (LF-15)
// ---------------------------------------------------------------------------

struct Connection {
    policy: SyncPolicy,
    confirm: bool,
    actions: Vec<ConnectionAction>,
}

#[test]
fn project_connection_sets_the_policy_and_asks_before_unlinking() {
    let state = Connection { policy: SyncPolicy::Manual, confirm: false, actions: Vec::new() };
    let mut h = harness(state, |ctx, s: &mut Connection| {
        let view = ConnectionView {
            name: "Voltron",
            project: "Voltron",
            owner: "by @creator on LEFA",
            public: Some(4),
            synced: Some(("v5 · yesterday", "Revision 16 here has local changes since v5")),
            policy: s.policy,
            everywhere: false,
            confirm_unlink: s.confirm,
        };
        match share::connection_dialog(ctx, &view) {
            Some(ConnectionAction::Policy(p)) => {
                s.policy = p;
                s.actions.push(ConnectionAction::Policy(p));
            }
            Some(ConnectionAction::AskUnlink) => {
                s.confirm = true;
                s.actions.push(ConnectionAction::AskUnlink);
            }
            Some(a) => s.actions.push(a),
            None => {}
        }
    });
    for label in ["Project connection", "Linked project", "by @creator on LEFA", "Public version", "v4", "Last synced", "v5 · yesterday", "Sync policy", "Unlink from LEFA"] {
        assert!(has(&h, label), "{label}");
    }
    h.get_by_label("Automatic after save").click();
    h.run();
    assert_eq!(h.state().policy, SyncPolicy::AfterSave);
    h.get_by_label("Unlink from LEFA").click();
    h.run();
    assert!(has(&h, "Unlink Voltron from LEFA?"));
    assert!(has(&h, "The model stays on this Mac and the project stays on LEFA. Litor stops syncing this file."));
    h.get_by_label("Unlink").click();
    h.run();
    assert_eq!(
        h.state().actions,
        vec![ConnectionAction::Policy(SyncPolicy::AfterSave), ConnectionAction::AskUnlink, ConnectionAction::Unlink]
    );
}
