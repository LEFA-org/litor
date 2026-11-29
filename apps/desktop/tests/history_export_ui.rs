//! The History drawer, its compare bar, and the export center, drawn at the
//! size of a window and pressed by name.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::ui::export::{self, ExportAction, ExportForm, ExportView, Kind, Progress};
use litor_desktop::ui::history::{
    self, CompareView, Detail, DiffSummary, HistoryAction, HistoryView, RevisionRow, WorkingCopy,
};

fn harness<State>(state: State, draw: impl FnMut(&mut egui::Ui, &mut State) + 'static) -> Harness<'static, State> {
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<State>::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(draw, state);
    harness.run();
    harness
}

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

// -- the drawer ----------------------------------------------------------------

struct Drawer {
    has_document: bool,
    selected: Option<u64>,
    writing_note: bool,
    comparing: Option<u64>,
    note: String,
    action: Option<HistoryAction>,
}

fn rows() -> Vec<RevisionRow> {
    vec![
        RevisionRow { revision: 16, name: "Wings rebuilt".into(), meta: "Checkpoint · today 17:52 · 46 changes".into() },
        RevisionRow { revision: 15, name: "Saved".into(), meta: "Save · today 16:40 · 18 changes".into() },
        RevisionRow { revision: 14, name: "Ready for v4".into(), meta: "Checkpoint · Nov 26 · 142 changes".into() },
    ]
}

fn drawer(has_document: bool, selected: Option<u64>) -> Harness<'static, Drawer> {
    let state = Drawer { has_document, selected, writing_note: false, comparing: None, note: String::new(), action: None };
    harness(state, |ui, state: &mut Drawer| {
        let rows = rows();
        let detail = state.selected.map(|revision| Detail {
            revision,
            diff: Ok(DiffSummary { added: 142, removed: 18, moved: 23, painted: 0, steps: 3, carried: 2_640, total: 2_646 }),
            restore_as: 17,
        });
        let view = HistoryView {
            project: "Gao Icarus",
            has_document: state.has_document,
            working: WorkingCopy { changes: 12, since: Some(16), dirty: true },
            rows: &rows,
            selected: state.selected,
            detail: detail.as_ref(),
            writing_note: state.writing_note,
            comparing: state.comparing,
            autosave: "Autosaves a recovery copy every 2 min · only Save writes a revision",
            lefa: None,
        };
        let mut note = std::mem::take(&mut state.note);
        let shown = ui.allocate_ui(egui::vec2(history::WIDTH, 840.0), |ui| history::drawer(ui, &view, &mut note)).inner;
        state.note = note;
        if let Some(action) = shown {
            state.action = Some(action);
            match action {
                HistoryAction::Select(r) => state.selected = if state.selected == Some(r) { None } else { Some(r) },
                HistoryAction::StartCheckpoint => state.writing_note = true,
                HistoryAction::CancelCheckpoint => state.writing_note = false,
                HistoryAction::Compare(r) => state.comparing = Some(r),
                HistoryAction::ExitCompare => state.comparing = None,
                _ => {}
            }
        }
    })
}

#[test]
fn the_drawer_lists_the_working_copy_and_every_revision() {
    let harness = drawer(true, None);
    for label in [
        "History",
        "Gao Icarus · revisions on this Mac",
        "Working copy",
        "12 changes since rev 16 · not saved",
        "Save checkpoint…",
        "Rev 16",
        "Wings rebuilt",
        "Checkpoint · today 17:52 · 46 changes",
        "Rev 14",
        "Ready for v4",
        "Autosaves a recovery copy every 2 min · only Save writes a revision",
        "Settings",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    // Nothing is open, so nothing to compare or restore yet.
    assert!(!has(&harness, "Compare with current"));
    assert!(!has(&harness, "Restore as rev 17"));
    // There is no LEFA data, so no LEFA tag.
    assert!(!has(&harness, "LEFA v4 · public"));
}

#[test]
fn opening_a_revision_shows_what_changed_since_and_what_can_be_done() {
    let mut harness = drawer(true, None);
    harness.get_by_label("Rev 14 · Ready for v4").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::Select(14)));
    harness.run();
    for label in [
        "+142 parts",
        "-18 parts",
        "23 moved",
        "+3 steps",
        "2,640 of 2,646 part IDs carry over · 6 new since rev 14",
        "Compare with current",
        "Restore as rev 17",
        "Restoring adds a new revision. Rev 14 and every revision after it stay exactly as they are.",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }

    harness.get_by_label("Restore as rev 17").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::Restore(14)));

    harness.get_by_label("Compare with current").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::Compare(14)));
    harness.run();
    // While comparing, the same button is the way out.
    harness.get_by_label("Exit compare").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::ExitCompare));
}

#[test]
fn save_checkpoint_asks_for_a_note_first() {
    let mut harness = drawer(true, None);
    harness.get_by_label("Save checkpoint…").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::StartCheckpoint));
    harness.run();
    assert!(!has(&harness, "Save checkpoint…"), "the note field replaces the button");
    harness.get_by_label("Save").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::SaveCheckpoint));
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::CancelCheckpoint));
}

#[test]
fn a_model_never_saved_has_no_history_yet() {
    let mut harness = drawer(false, None);
    assert!(has(&harness, "Save the model to a file to start its history. Every save then records a revision here."));
    assert!(!has(&harness, "Working copy"));
    harness.get_by_label("Close history").click();
    harness.run();
    assert_eq!(harness.state().action, Some(HistoryAction::Close));
}

#[test]
fn the_compare_bar_says_what_differs_and_how_to_leave() {
    let mut harness = harness(false, |ui, exited: &mut bool| {
        let view = CompareView { revision: 14, added: 142, removed: 18, moved: 23 };
        if history::compare_bar(ui, view) {
            *exited = true;
        }
    });
    for label in ["Comparing rev 14 with the working copy", "142 added", "18 removed", "23 moved", "Exit compare"] {
        assert!(has(&harness, label), "{label} is missing");
    }
    harness.get_by_label("Exit compare").click();
    harness.run();
    assert!(*harness.state());
}

// -- the export center -----------------------------------------------------------

struct Export {
    form: ExportForm,
    shots: usize,
    placeholders: usize,
    action: Option<ExportAction>,
}

fn export(shots: usize, placeholders: usize) -> Harness<'static, Export> {
    let form = ExportForm { path: "~/Models/Export/Gao Icarus.ldr".into(), ..ExportForm::default() };
    harness(Export { form, shots, placeholders, action: None }, |ui, state: &mut Export| {
        let progress = Progress::NotStarted;
        let view = ExportView {
            under: "Gao Icarus · rev 16",
            placeholders: state.placeholders,
            result_name: "Gao Icarus.ldr",
            result_detail: "about 4.2 MB · 2,646 parts · 19 steps",
            shots: state.shots,
            has_model: true,
            progress: &progress,
        };
        if let Some(action) = export::export_center(ui.ctx(), &mut state.form, &view) {
            state.action = Some(action);
        }
    })
}

#[test]
fn the_export_center_lists_every_kind_and_the_ldr_options() {
    let harness = export(3, 25);
    for label in [
        "Export",
        "Gao Icarus · rev 16",
        "Model",
        ".ldr",
        ".mpd",
        ".litor copy",
        "Media",
        "Shots · PNG / WebP",
        "Lists",
        "Parts list CSV · later",
        "BrickLink XML · later",
        "For the web",
        "Viewer package · later",
        "LDraw model (.ldr)",
        "Save to",
        "~/Models/Export/Gao Icarus.ldr",
        "Submodels",
        "Flatten into one file",
        "Keep as .mpd",
        "Steps",
        "Write STEP lines",
        "Ignore",
        "Coordinates",
        "LDraw (-Y up, LDU) · as the format expects",
        "25 placeholder parts",
        "Leave out",
        "You will get",
        "Gao Icarus.ldr",
        "about 4.2 MB · 2,646 parts · 19 steps",
        "Not started",
        export::NOT_PUBLIC,
        "Cancel",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
}

#[test]
fn the_later_kinds_cannot_be_chosen() {
    let harness = export(3, 0);
    for label in ["Parts list CSV · later", "BrickLink XML · later", "Viewer package · later"] {
        let node = harness.get_by_label(label);
        assert!(node.accesskit_node().is_disabled(), "{label} should be greyed out");
    }
    assert!(!has(&harness, "Leave out"), "no placeholders, no note about them");
}

#[test]
fn keeping_submodels_makes_it_an_mpd() {
    let mut harness = export(3, 0);
    harness.get_by_label("Keep as .mpd").click();
    harness.run();
    assert_eq!(harness.state().form.kind, Kind::Mpd);
    assert_eq!(harness.state().form.path, "~/Models/Export/Gao Icarus.mpd");
    assert_eq!(harness.state().action, Some(ExportAction::Changed));
    harness.run();
    assert!(has(&harness, "Keep as submodels"));
    harness.get_by_label("Flatten into one file").click();
    harness.run();
    assert!(harness.state().form.mpd_flatten);
}

#[test]
fn options_change_the_form() {
    let mut harness = export(3, 25);
    harness.get_by_label("Ignore").click();
    harness.run();
    assert!(!harness.state().form.steps);
    harness.get_by_label("Leave out").click();
    harness.run();
    assert!(harness.state().form.leave_out_placeholders);
    harness.run();
    assert!(has(&harness, "Left out of this file. The project keeps them."));
}

#[test]
fn export_and_cancel_say_so() {
    let mut harness = export(3, 0);
    harness.get_by_role_and_label(egui::accesskit::Role::Button, "Export").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ExportAction::Export));
    harness.get_by_label("Choose…").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ExportAction::Browse));
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ExportAction::Close));
}

#[test]
fn shots_go_to_photos_queue_and_need_a_shot() {
    let mut harness = export(0, 0);
    harness.get_by_label("Shots · PNG / WebP").click();
    harness.run();
    assert_eq!(harness.state().form.kind, Kind::Shots);
    harness.run();
    assert!(has(&harness, "No saved shots yet. Frame a picture in PHOTO and capture it first."));
    assert!(harness.get_by_label("Send to render queue").accesskit_node().is_disabled());
    assert!(!has(&harness, "Save to"), "PHOTO's Output says where");
}
