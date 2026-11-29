//! History's LEFA half (LF-13), drawn and pressed: the All · On this Mac ·
//! On LEFA filter, LEFA's revisions with their badges, and what an open
//! revision offers — Compare, Restore here, Make public — as the drawer
//! hands it to the app.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::ui::history::{self, HistoryAction, HistoryView, RevisionRow, WorkingCopy};
use litor_desktop::ui::lefa_share::{Badge, LefaRevisions, RemoteAction, RemoteRow, Source};

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

struct Drawer {
    source: Source,
    selected: Option<u32>,
    rows: Vec<RemoteRow>,
    error: Option<&'static str>,
    loading: bool,
    actions: Vec<HistoryAction>,
}

fn local() -> Vec<RevisionRow> {
    vec![
        RevisionRow { revision: 17, name: "Tail fixed".into(), meta: "Save · today 18:10 · 4 changes".into() },
        RevisionRow { revision: 16, name: "Wings rebuilt".into(), meta: "Checkpoint · today 17:52 · 46 changes".into() },
    ]
}

/// LEFA's: v6 the newest but private, v5 converting, v4 the public one,
/// v3 failed.
fn remote() -> Vec<RemoteRow> {
    let row = |number, label: &str, badge| RemoteRow { number, label: label.into(), badge, when: "Yesterday".into() };
    vec![
        row(6, "Wings rebuilt", Badge::Synced),
        row(5, "", Badge::Uploading),
        row(4, "Ready for v4", Badge::Published),
        row(3, "Bad upload", Badge::Failed),
    ]
}

fn drawer(source: Source, selected: Option<u32>) -> Harness<'static, Drawer> {
    drawer_with(Drawer { source, selected, rows: remote(), error: None, loading: false, actions: Vec::new() })
}

fn drawer_with(state: Drawer) -> Harness<'static, Drawer> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<Drawer>::builder()
        .with_size(egui::vec2(1440.0, 1100.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Drawer| {
                let rows = local();
                // 17 is only here; 16 is what the last sync sent.
                let badges = [(17, Badge::LocalOnly), (16, Badge::Synced)];
                let lefa = LefaRevisions {
                    source: s.source,
                    rows: &s.rows,
                    selected: s.selected,
                    loading: s.loading,
                    error: s.error,
                    local: &badges,
                    offer_sync: Some(17),
                    base: Some(6),
                };
                let view = HistoryView {
                    project: "Gao Icarus",
                    has_document: true,
                    working: WorkingCopy { changes: 0, since: Some(17), dirty: false },
                    rows: &rows,
                    selected: None,
                    detail: None,
                    writing_note: false,
                    comparing: None,
                    autosave: "Autosaves a recovery copy every 2 min · only Save writes a revision",
                    lefa: Some(&lefa),
                };
                let mut note = String::new();
                let shown = ui.allocate_ui(egui::vec2(history::WIDTH, 1040.0), |ui| history::drawer(ui, &view, &mut note)).inner;
                let Some(action) = shown else { return };
                s.actions.push(action);
                // As the app does: the filter and the open row.
                match action {
                    HistoryAction::Source(source) => s.source = source,
                    HistoryAction::Lefa(RemoteAction::Select(n)) => s.selected = if s.selected == Some(n) { None } else { Some(n) },
                    _ => {}
                }
            },
            state,
        );
    // The spinner of a list on its way never settles.
    let _ = harness.run_ok();
    harness
}

#[test]
fn all_lists_this_macs_revisions_then_lefas_with_their_badges() {
    let harness = drawer(Source::All, None);
    for label in ["All", "On this Mac", "On LEFA", "Tail fixed", "Wings rebuilt"] {
        assert!(has(&harness, label), "{label}");
    }
    for n in [6, 5, 4, 3] {
        assert!(harness.query_all_by_label_contains(&format!("v{n} · ")).next().is_some(), "LEFA's v{n}");
    }
    // One badge each; only v4, the current one of a published project, is
    // Published — not v6, the newest.
    assert_eq!(harness.query_all_by_label("Published").count(), 1);
    assert!(has(&harness, "Uploading") && has(&harness, "Failed"));
    assert!(harness.query_all_by_label("Synced · private").count() >= 2, "v6 there, and rev 16 here");
    assert!(has(&harness, "Local only"), "rev 17 is only on this Mac");
}

#[test]
fn the_filter_shows_one_side_or_both() {
    let mut harness = drawer(Source::All, None);
    // The filter is drawn first; the second "On LEFA" heads LEFA's rows.
    harness.query_all_by_label("On LEFA").next().unwrap().click();
    harness.run();
    assert_eq!(harness.state().actions, vec![HistoryAction::Source(Source::Lefa)]);
    assert!(!has(&harness, "Working copy") && !has(&harness, "Tail fixed"), "this Mac's are hidden");
    assert!(harness.query_all_by_label_contains("v6 · ").next().is_some());

    let harness = drawer(Source::Mac, None);
    assert!(has(&harness, "Working copy") && has(&harness, "Tail fixed"));
    assert!(harness.query_all_by_label_contains("v6 · ").next().is_none(), "LEFA's are hidden");
    assert!(!has(&harness, "Published"));
}

#[test]
fn a_revision_opens_and_offers_compare_restore_and_make_public() {
    let mut harness = drawer(Source::Lefa, None);
    assert!(!has(&harness, "Compare"), "closed rows offer nothing");
    harness.get_by_label("v6 · Wings rebuilt").click();
    harness.run();
    assert_eq!(harness.state().selected, Some(6));
    assert!(has(&harness, "Restoring here never changes the public version."));
    for (label, wanted) in [
        ("Compare", RemoteAction::Compare(6)),
        ("Restore here", RemoteAction::Restore(6)),
        ("Make public…", RemoteAction::MakePublic(6)),
    ] {
        harness.get_by_label(label).click();
        harness.run();
        assert_eq!(harness.state().actions.last(), Some(&HistoryAction::Lefa(wanted)), "{label}");
    }
    // Pressed again, it closes.
    harness.get_by_label("v6 · Wings rebuilt").click();
    harness.run();
    assert_eq!(harness.state().selected, None);
}

#[test]
fn only_a_ready_revision_that_is_not_public_can_be_made_public() {
    for (n, offered) in [(4, false), (5, false), (3, false), (6, true)] {
        let harness = drawer(Source::Lefa, Some(n));
        assert_eq!(has(&harness, "Make public…"), offered, "v{n}");
        assert!(has(&harness, "Compare") && has(&harness, "Restore here"), "v{n} can always be compared and restored");
    }
}

#[test]
fn a_local_revision_not_on_lefa_offers_sync() {
    let mut harness = drawer(Source::All, None);
    let sync = harness.get_by_label("Sync");
    assert!(!sync.accesskit_node().is_disabled());
    sync.click();
    harness.run();
    assert_eq!(harness.state().actions, vec![HistoryAction::Lefa(RemoteAction::Sync)]);
}

#[test]
fn a_failed_list_says_so_and_tries_again_and_an_empty_one_says_how_to_start() {
    let mut harness =
        drawer_with(Drawer { source: Source::Lefa, selected: None, rows: Vec::new(), error: Some("LEFA's revisions could not be listed — LEFA could not be reached."), loading: false, actions: Vec::new() });
    assert!(has(&harness, "LEFA's revisions could not be listed — LEFA could not be reached."));
    harness.get_by_label("Try again").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![HistoryAction::Lefa(RemoteAction::Refresh)]);

    let harness = drawer_with(Drawer { source: Source::Lefa, selected: None, rows: Vec::new(), error: None, loading: false, actions: Vec::new() });
    assert!(has(&harness, "Nothing is on LEFA yet. Sync uploads this model as a private revision."));
    let harness = drawer_with(Drawer { source: Source::Lefa, selected: None, rows: Vec::new(), error: None, loading: true, actions: Vec::new() });
    assert!(has(&harness, "Asking LEFA for its revisions…"));
}
