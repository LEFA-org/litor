//! The import flow's dialogs and the system dialogs, drawn at the size of a
//! window and pressed by name.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_desktop::ui::dialogs::{
    self, DiskChoice, DiskView, ImportAction, ImportView, MissingAction, MissingRow, MissingView, Note, Outcome,
    ReadView, ReplaceChoice, ReplaceView, ReportAction, ReportLine, ReportView, SaveChangesView, SaveChoice, Tone,
    Use, Why,
};

fn harness<State>(state: State, draw: impl FnMut(&mut egui::Ui, &mut State) + 'static) -> Harness<'static, State> {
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

// -- import preview ------------------------------------------------------------

fn notes(partial: bool) -> Vec<Note> {
    let mut notes = vec![
        Note { tone: Tone::Info, title: "The model sat below the ground".into(), detail: "Raised by 40 studs onto the base plate · nothing else moved".into() },
        Note { tone: Tone::Done, title: "Steps and submodels came through".into(), detail: "Names and order kept from the file".into() },
    ];
    if partial {
        notes.insert(0, Note {
            tone: Tone::Warn,
            title: "25 parts (7 kinds) are not in the library".into(),
            detail: "Marked where they stand with their numbers kept, listed in BUILD > In model".into(),
        });
    }
    notes
}

struct Preview {
    notes: Vec<Note>,
    failed: bool,
    action: Option<ImportAction>,
}

fn preview(partial: bool, failed: bool) -> Harness<'static, Preview> {
    harness(Preview { notes: notes(partial), failed, action: None }, |ui, state: &mut Preview| {
        let outcome = if state.failed {
            Outcome::Failed {
                reason: "The file is not a Studio .io archive",
                detail: "It could not be opened as one. Open it in Studio and save it again, or export .ldr from there.",
            }
        } else {
            Outcome::Read(ReadView {
                parts: 2_317,
                submodels: 40,
                steps: 19,
                notes: &state.notes,
                thumbnail: None,
                kind: "io",
                target: "~/Models/steam-airship.litor",
                target_exists: false,
                can_resolve: state.notes.iter().any(|n| n.tone == Tone::Warn),
            })
        };
        let file = if state.failed { "clockwork_spider.io" } else { "steam-airship.io" };
        if let Some(action) = dialogs::import_preview(ui.ctx(), &ImportView { file, outcome }) {
            state.action = Some(action);
        }
    })
}

#[test]
fn the_preview_shows_what_was_read_before_it_becomes_a_project() {
    let harness = preview(false, false);
    for label in [
        "Import steam-airship.io",
        "Check what Litor read before it becomes a project",
        "2,317",
        "parts",
        "40",
        "submodels",
        "19",
        "steps",
        "Litor noticed",
        "The model sat below the ground",
        "Steps and submodels came through",
        "Saves as a new project",
        "~/Models/steam-airship.litor",
        "Change…",
        "steam-airship.io is not changed. Writing back to .io is not supported yet.",
        "Nothing is saved until you open it",
        "Cancel",
        "Open in BUILD",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    // Valid: nothing to resolve, no report to point at.
    assert!(!has(&harness, "Resolve missing parts…"));
    assert!(!has(&harness, "See report"));
}

#[test]
fn open_and_cancel_say_so() {
    let mut harness = preview(false, false);
    harness.get_by_label("Open in BUILD").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ImportAction::Open));
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ImportAction::Cancel));
    harness.get_by_label("Change…").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ImportAction::ChangeTarget));
}

#[test]
fn a_partial_import_offers_to_resolve_and_to_see_the_report() {
    let mut harness = preview(true, false);
    assert!(has(&harness, "25 parts (7 kinds) are not in the library"));
    harness.get_by_label("Resolve missing parts…").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ImportAction::Resolve));
    harness.get_by_label("See report").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ImportAction::SeeReport));
}

#[test]
fn a_failed_import_says_why_and_offers_another_file() {
    let mut harness = preview(false, true);
    for label in [
        "Could not read clockwork_spider.io",
        "Nothing was imported and the file was not changed.",
        "The file is not a Studio .io archive",
        "Copy details",
        "Choose another file",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    assert!(!has(&harness, "Open in BUILD"), "nothing to open");
    harness.get_by_label("Choose another file").click();
    harness.run();
    assert_eq!(harness.state().action, Some(ImportAction::ChooseAnother));
}

// -- missing parts -------------------------------------------------------------

struct Missing {
    rows: Vec<MissingRow>,
    choices: Vec<Use>,
    action: Option<MissingAction>,
}

fn missing() -> Harness<'static, Missing> {
    let row = |part: &str, name: &str, qty, why, keep: &str| MissingRow {
        part: part.into(),
        name: name.into(),
        qty,
        why,
        keep: keep.into(),
    };
    let rows = vec![
        row("99999", "Not in any library", 6, Why::Unknown, "Keep placeholder"),
        row("30", "Brick 2 x 4", 4, Why::Substituted, "Show as 70644"),
        row("x1960", "Wing Plate 4 x 9", 8, Why::NoGeometry, "Keep placeholder"),
        row("3069b · 511", "Tile 1 x 2 · colour 511", 5, Why::OddColour, "Keep colour 511"),
    ];
    let choices = vec![Use::Keep; rows.len()];
    harness(Missing { rows, choices, action: None }, |ui, state: &mut Missing| {
        let view = MissingView { file: "steam-airship.io", rows: &state.rows, note: "Applied when you open the model" };
        if let Some(action) = dialogs::missing_parts(ui.ctx(), &view, &mut state.choices) {
            state.action = Some(action);
        }
    })
}

#[test]
fn the_missing_parts_table_has_one_row_per_kind_and_reason() {
    let harness = missing();
    for label in [
        "Resolve missing parts",
        "4 kinds · 23 parts in steam-airship.io. Nothing changes until you apply.",
        "Part",
        "Name",
        "Qty",
        "Why",
        "Use",
        "99999",
        "Unknown part",
        "Substituted preview",
        "Missing geometry",
        "Unsupported colour",
        "3069b · 511",
        "Applied when you open the model",
        "Apply",
        "Cancel",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    assert!(harness.query_by_label("Use for 99999").is_some(), "each select is named for its part");
}

#[test]
fn keep_says_what_it_keeps_on_each_row() {
    let mut harness = missing();
    for (select, keep) in [("Use for 30", "Show as 70644"), ("Use for 3069b · 511", "Keep colour 511")] {
        harness.get_by_label(select).click();
        harness.run();
        assert!(has(&harness, keep), "{keep} is missing");
        assert!(has(&harness, "Remove from model"));
        harness.get_by_label(select).click();
        harness.run();
    }
}

#[test]
fn a_row_can_be_removed_and_applied() {
    let mut harness = missing();
    harness.get_by_label("Use for 99999").click();
    harness.run();
    harness.get_by_label("Remove from model").click();
    harness.run();
    assert_eq!(harness.state().choices[0], Use::Remove);
    assert_eq!(harness.state().choices[1], Use::Keep, "only that row");
    harness.get_by_label("Apply").click();
    harness.run();
    assert_eq!(harness.state().action, Some(MissingAction::Apply));
}

// -- report --------------------------------------------------------------------

#[test]
fn the_report_lists_its_lines_and_copies() {
    let lines = vec![
        ReportLine { at: 0, tone: Tone::Info, text: "Read steam-airship.io · Studio archive · model.ldr".into() },
        ReportLine { at: 1, tone: Tone::Warn, text: "99999 × 6 · not in any library · marked where it stands".into() },
    ];
    let mut harness = harness((lines, None), |ui, state: &mut (Vec<ReportLine>, Option<ReportAction>)| {
        let clock = |at: u64| format!("18:02:1{at}");
        let under = "Kept with the project · from steam-airship.io";
        let view = ReportView { title: "Import report", under, lines: &state.0, clock: &clock };
        if let Some(action) = dialogs::import_report(ui.ctx(), &view) {
            state.1 = Some(action);
        }
    });
    for label in [
        "Import report",
        "Kept with the project · from steam-airship.io",
        "18:02:10",
        "Read steam-airship.io · Studio archive · model.ldr",
        "99999 × 6 · not in any library · marked where it stands",
        "Done",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    harness.get_by_label("Copy report").click();
    harness.run();
    assert_eq!(harness.state().1, Some(ReportAction::Copy));
}

// -- system dialogs ----------------------------------------------------------

#[test]
fn unsaved_changes_name_the_model_and_offer_three_answers() {
    let mut harness = harness(None, |ui, state: &mut Option<SaveChoice>| {
        let view = SaveChangesView {
            name: "Voltron",
            changes: "12 changes since 17:52.",
            autosave: "An autosave from 17:58 holds them; Don't save deletes it.",
            then: "Then Litor will quit",
        };
        if let Some(choice) = dialogs::save_changes(ui.ctx(), &view) {
            *state = Some(choice);
        }
    });
    assert!(has(&harness, "Save changes to Voltron?"));
    assert!(has(&harness, "12 changes since 17:52. An autosave from 17:58 holds them; Don't save deletes it."));
    assert!(has(&harness, "Then Litor will quit"));
    for (label, choice) in [("Don't save", SaveChoice::DontSave), ("Cancel", SaveChoice::Cancel), ("Save", SaveChoice::Save)] {
        harness.get_by_label(label).click();
        harness.run();
        assert_eq!(*harness.state(), Some(choice), "{label}");
    }
}

#[test]
fn replacing_a_file_can_keep_both() {
    let mut harness = harness(None, |ui, state: &mut Option<ReplaceChoice>| {
        let view = ReplaceView {
            name: "Voltron.litor",
            folder: "~/Models",
            saved: Some("2h ago"),
            alternative: "Voltron 2.litor",
        };
        if let Some(choice) = dialogs::replace_file(ui.ctx(), &view) {
            *state = Some(choice);
        }
    });
    assert!(has(&harness, "Replace \"Voltron.litor\"?"));
    assert!(has(&harness, "A file with this name is already in ~/Models. It was last saved 2h ago."));
    assert!(has(&harness, "Keep both saves this one as Voltron 2.litor."));
    for (label, choice) in
        [("Cancel", ReplaceChoice::Cancel), ("Keep both", ReplaceChoice::KeepBoth), ("Replace", ReplaceChoice::Replace)]
    {
        harness.get_by_label(label).click();
        harness.run();
        assert_eq!(*harness.state(), Some(choice), "{label}");
    }
}

#[test]
fn a_file_changed_on_disk_keeps_mine_or_loads_theirs() {
    let mut harness = harness(None, |ui, state: &mut Option<DiskChoice>| {
        let view = DiskView { name: "Voltron.litor", when: "at 18:10", dirty: true };
        if let Some(choice) = dialogs::changed_on_disk(ui.ctx(), &view) {
            *state = Some(choice);
        }
    });
    assert!(has(&harness, "Voltron.litor changed on disk"));
    assert!(has(&harness, "Another app or a synced folder wrote to it at 18:10 while you had unsaved changes."));
    harness.get_by_label("Load from disk").click();
    harness.run();
    assert_eq!(*harness.state(), Some(DiskChoice::LoadFromDisk));
    harness.get_by_label("Keep mine").click();
    harness.run();
    assert_eq!(*harness.state(), Some(DiskChoice::KeepMine));
}

#[test]
fn escape_cancels_rather_than_answers() {
    let mut harness = harness(None, |ui, state: &mut Option<SaveChoice>| {
        let view = SaveChangesView { name: "Voltron", changes: "1 change, never saved.", autosave: "", then: "Then Litor will quit" };
        if let Some(choice) = dialogs::save_changes(ui.ctx(), &view) {
            *state = Some(choice);
        }
    });
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(*harness.state(), Some(SaveChoice::Cancel));
}

#[test]
fn a_damaged_project_offers_its_copies_newest_first() {
    use dialogs::{RescueChoice, RescueView};
    let mut harness = harness(None, |ui, state: &mut Option<RescueChoice>| {
        let copies = [
            ("Open the autosave".to_owned(), "saved 5 min ago".to_owned()),
            ("Open the backup".to_owned(), "saved 2h ago".to_owned()),
        ];
        let view = RescueView { name: "Voltron.litor", reason: "It did not read as a project: cut short", copies: &copies };
        if let Some(choice) = dialogs::rescue_open(ui.ctx(), &view) {
            *state = Some(choice);
        }
    });
    assert!(has(&harness, "Voltron.litor could not be opened"));
    assert!(has(&harness, "Open the backup · saved 2h ago"));
    harness.get_by_label("Open the backup").click();
    harness.run();
    assert_eq!(*harness.state(), Some(RescueChoice::Open(1)));
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(*harness.state(), Some(RescueChoice::Cancel));
}
