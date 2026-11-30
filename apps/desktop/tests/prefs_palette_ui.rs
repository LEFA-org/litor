//! Preferences (U08) and the command palette (U09), drawn at the size of a
//! window and pressed by name.

use egui::{Key, Role};
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::app::keymap;
use litor_desktop::settings::Settings;
use litor_desktop::ui::command_palette::{self, Entry, Kind, Reply};
use litor_desktop::ui::settings::{self, Action, Cell, Diagnostics, LibraryView, Section, UpdateShown, View, Window};
use litor_desktop::ui::shortcuts::{self, Scope, ShortcutRow};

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

/// The app's table, written the Mac way, as the labels below are.
fn mac_rows() -> Vec<ShortcutRow> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    shortcuts::rows()
}

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

// -- preferences ---------------------------------------------------------------

struct Prefs {
    window: Window,
    settings: Settings,
    view: View,
    actions: Vec<Action>,
}

fn diagnostics() -> Diagnostics {
    let cell = |label, value: &str, warn| Cell { label, value: value.into(), warn };
    Diagnostics {
        title: "Voltron".into(),
        cells: vec![
            cell("Renderer", "361 draw calls · 874,562 triangles", false),
            cell("Instances", "2,317 on the GPU · LOD auto", false),
            cell("Library", "LDraw · 178 of 20,435 parts loaded", false),
            cell("Part IDs", "2,317 instances · 0 duplicates", false),
            cell("Connectors", "25 parts without connector data", true),
            cell("Rig", "41 bodies · 38 joints", false),
            cell("Revision", "rev 16 · 12 unsaved changes", false),
            cell("Autosave", "last 17:58 · next in 3 min", false),
        ],
    }
}

fn prefs(section: Section, rows: Vec<ShortcutRow>) -> Harness<'static, Prefs> {
    let state = Prefs {
        window: Window { open: true, section, ..Window::default() },
        settings: Settings::default(),
        view: View {
            shortcuts: rows,
            diagnostics: Some(diagnostics()),
            ldraw: Some("~/ldraw".into()),
            library: "20,435 parts".into(),
            tables: "8,000 with colour data".into(),
            cache: "1.2 GB · rebuilt when needed".into(),
            ..View::default()
        },
        actions: Vec::new(),
    };
    harness(state, |ui, state: &mut Prefs| {
        let actions = settings::show(ui.ctx(), &mut state.window, &mut state.settings, &state.view);
        state.actions.extend(actions);
    })
}

#[test]
fn preferences_list_every_section_and_open_on_the_one_asked_for() {
    let mut harness = prefs(Section::General, mac_rows());
    assert!(has(&harness, "Preferences"));
    for section in Section::ALL {
        assert!(
            harness.query_by_role_and_label(Role::Tab, section.label()).is_some(),
            "{} is not in the list",
            section.label()
        );
    }
    assert!(has(&harness, "Interface size"));
    harness.get_by_role_and_label(Role::Tab, "Advanced").click();
    harness.run();
    assert_eq!(harness.state().window.section, Section::Advanced);
    assert!(has(&harness, "Show diagnostics in the status bar"));
}

#[test]
fn escape_and_the_close_mark_put_preferences_away() {
    let mut harness = prefs(Section::Build, mac_rows());
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().window.open);

    let mut harness = prefs(Section::Build, mac_rows());
    harness.get_by_label("Close").click();
    harness.run();
    assert!(!harness.state().window.open);
}

#[test]
fn every_page_draws() {
    for section in Section::ALL {
        let harness = prefs(section, mac_rows());
        assert!(harness.query_all_by_label(section.label()).count() >= 2, "{} has no title", section.label());
    }
}

#[test]
fn input_lists_every_command_and_its_key() {
    let harness = prefs(Section::Input, mac_rows());
    for label in ["Command palette", "Cmd+K", "Save", "Cmd+S", "Undo", "Cmd+Z", "Global"] {
        assert!(has(&harness, label), "{label} is missing");
    }
    // The shipped table fights over nothing.
    assert!(!has(&harness, "1 shortcut conflict"));
    // Every key is a button that records a new one; a command with none
    // can be given one.
    assert!(has(&harness, "Change the key for Command palette"));
    assert!(has(&harness, "Change the key for Isolate selection"));
    assert!(has(&harness, "Add key"));
    // Nothing changed, so there is nothing to reset.
    assert!(harness.get_by_label("Reset all shortcuts").accesskit_node().is_disabled());
    assert!(!has(&harness, "Reset the key for Command palette") || {
        // Drawn invisible, keeping its place: not a control anyone can reach.
        harness.query_all_by_label("Reset the key for Command palette").all(|n| n.accesskit_node().is_hidden())
    });
}

/// Preferences as the app draws it: the builder's keys installed and the
/// table read again every frame.
fn live_prefs() -> Harness<'static, Prefs> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let state = Prefs {
        window: Window { open: true, section: Section::Input, ..Window::default() },
        settings: Settings::default(),
        view: View::default(),
        actions: Vec::new(),
    };
    let mut harness = Harness::<Prefs>::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, state: &mut Prefs| {
                settings::capture(ui.ctx(), &mut state.window, &mut state.settings);
                keymap::install(&state.settings.shortcuts);
                state.view.shortcuts = shortcuts::rows();
                let actions = settings::show(ui.ctx(), &mut state.window, &mut state.settings, &state.view);
                state.actions.extend(actions);
            },
            state,
        );
    harness.run();
    harness
}

#[test]
fn a_key_is_recorded_a_taken_one_is_asked_about_and_both_reset() {
    let mut harness = live_prefs();
    harness.state_mut().window.query = "frame model".into();
    harness.run();

    // Click the key, press a new one: it is Frame model's.
    harness.get_by_label("Change the key for Frame model").click();
    harness.run();
    assert!(has(&harness, "Press a key…"));
    assert!(harness.state().window.keys.is_recording());
    harness.key_press(Key::J);
    harness.run();
    assert!(!harness.state().window.keys.is_recording());
    assert_eq!(harness.state().settings.shortcuts.get("frame_model").map(String::as_str), Some("J"));
    assert!(has(&harness, "J"));
    assert!(has(&harness, "Reset the key for Frame model"));
    assert!(!harness.get_by_label("Reset all shortcuts").accesskit_node().is_disabled());

    // A key the system keeps is refused, and the row keeps listening.
    harness.get_by_label("Change the key for Frame model").click();
    harness.run();
    harness.key_press_modifiers(egui::Modifiers::MAC_CMD | egui::Modifiers::COMMAND, Key::Q);
    harness.run();
    assert!(has(&harness, "Cmd+Q belongs to macOS, so no command can have it. Press another key, or Esc to stop."));
    assert!(harness.state().window.keys.is_recording());
    // Esc stops, and does not close the window.
    harness.key_press(Key::Escape);
    harness.run();
    assert!(!harness.state().window.keys.is_recording());
    assert!(harness.state().window.open, "Esc went to the recorder");

    // H is Hide selection's: the row says so and waits.
    harness.get_by_label("Change the key for Frame model").click();
    harness.run();
    harness.key_press(Key::H);
    harness.run();
    assert!(has(&harness, "H already runs Hide selection. Replace takes it from there."));
    assert_eq!(harness.state().settings.shortcuts.get("frame_model").map(String::as_str), Some("J"), "nothing changed yet");
    harness.get_by_label("Replace").click();
    harness.run();
    assert_eq!(harness.state().settings.shortcuts.get("frame_model").map(String::as_str), Some("H"));
    assert_eq!(harness.state().settings.shortcuts.get("hide").map(String::as_str), Some("none"), "Hide gave it up");

    // Reset one: Frame model goes back to F.
    harness.get_by_label("Reset the key for Frame model").click();
    harness.run();
    assert_eq!(harness.state().settings.shortcuts.get("frame_model"), None);
    assert!(has(&harness, "F"));

    // Reset all: Hide has H again.
    harness.get_by_label("Reset all shortcuts").click();
    harness.run();
    assert!(harness.state().settings.shortcuts.is_empty());
    keymap::install(&Default::default());
}

#[test]
fn a_shared_key_in_overlapping_scopes_is_a_conflict() {
    let rows = vec![
        ShortcutRow::new("Command palette", Scope::Global, &["Cmd+K"]),
        ShortcutRow::new("Reset view", Scope::Global, &["Shift+R"]),
        ShortcutRow::new("Rotate selection back", Scope::Build, &["Shift+R"]),
        ShortcutRow::new("Rotate joint", Scope::Pose, &["R"]),
        ShortcutRow::new("Rotate selection", Scope::Build, &["R"]),
    ];
    let harness = prefs(Section::Input, rows);
    assert!(has(&harness, "1 shortcut conflict"));
    assert!(has(&harness, "Shift+R is Reset view in Global and Rotate selection back in Build."));
}

#[test]
fn input_filters_by_words_and_by_workspace() {
    let mut harness = prefs(Section::Input, mac_rows());
    harness.state_mut().window.query = "palette".into();
    harness.run();
    assert!(has(&harness, "Command palette"));
    assert!(!has(&harness, "Cmd+S"), "Save does not say palette");

    harness.state_mut().window.query.clear();
    harness.get_by_role_and_label(Role::RadioButton, "Photo").click();
    harness.run();
    assert_eq!(harness.state().window.scope, Some(Scope::Photo));
    assert!(!has(&harness, "Cmd+K"), "the palette is global, not PHOTO's");
}

#[test]
fn advanced_has_the_switch_the_card_and_the_privacy_rows() {
    let mut harness = prefs(Section::Advanced, mac_rows());
    for label in [
        "Diagnostics · Voltron",
        "361 draw calls · 874,562 triangles",
        "25 parts without connector data",
        "rev 16 · 12 unsaved changes",
        "last 17:58 · next in 3 min",
        "Include file paths",
        "Models, renders and LEFA tokens are never attached",
        "Mark unfinished controls",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    // No reporter exists, so nothing offers to send one.
    assert!(!has(&harness, "Send error reports"));

    harness.get_by_role_and_label(Role::Switch, "Show diagnostics in the status bar").click();
    harness.run();
    assert!(harness.state().settings.advanced.diagnostics);

    harness.get_by_label("Copy").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![Action::CopyDiagnostics]);
}

#[test]
fn files_sets_autosave_and_asks_for_the_rest() {
    let mut harness = prefs(Section::Files, mac_rows());
    for label in ["Projects folder", "Autosave", "Keep revisions for", "Scene and thumbnail cache", "1.2 GB · rebuilt when needed", "LDraw library"] {
        assert!(has(&harness, label), "{label} is missing");
    }
    harness.get_by_label("15 min").click();
    harness.run();
    assert!(harness.state().settings.files.autosave);
    assert_eq!(harness.state().settings.files.interval_minutes, 15);
    harness.get_by_label("Off").click();
    harness.run();
    assert!(!harness.state().settings.files.autosave);

    harness.get_by_label("Clear cache").click();
    harness.run();
    harness.get_by_label("Change…").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![Action::ClearCache, Action::ChooseLdraw]);
}

// -- files: the library's version and its update -------------------------------

/// Files, with the library row showing `release`.
fn library(release: LibraryView) -> Harness<'static, Prefs> {
    let mut harness = prefs(Section::Files, mac_rows());
    harness.state_mut().view.release = release;
    // A step at a time: a bar that cannot say how far animates, and never
    // settles.
    harness.run_steps(3);
    harness
}

/// The library as LDraw.org's complete download lays it out, in Studio.
fn studio() -> LibraryView {
    LibraryView {
        version: "LDraw.org update 2026-10 · released 2026-10-26".into(),
        origin: "Bundled with BrickLink Studio".into(),
        ..LibraryView::default()
    }
}

fn enabled(harness: &Harness<'_, Prefs>, label: &str) -> bool {
    !harness.get_by_label(label).accesskit_node().is_disabled()
}

#[test]
fn files_says_which_release_the_library_is_and_checks_only_when_asked() {
    let mut harness = library(studio());
    assert!(has(&harness, "Library version"));
    assert!(has(&harness, "LDraw.org update 2026-10 · released 2026-10-26 · Bundled with BrickLink Studio"));
    assert!(has(&harness, "Check for update asks library.ldraw.org for its release list. Litor never asks by itself."));
    assert!(harness.state().actions.is_empty(), "drawing the page asks nothing");
    assert!(!has(&harness, "Previous library"), "nothing to go back to yet");
    harness.get_by_label("Check for update").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![Action::CheckLibrary]);
}

#[test]
fn a_check_and_a_download_show_how_far_they_are_and_can_be_cancelled() {
    let checking = LibraryView {
        update: UpdateShown::Working { title: "Asking LDraw.org for its latest release…".into(), stage: String::new(), fraction: None },
        ..studio()
    };
    let mut harness = library(checking);
    assert!(has(&harness, "Asking LDraw.org for its latest release…"));
    assert!(!has(&harness, "Check for update"), "one check at a time");
    harness.get_by_label("Cancel").click();
    harness.run_steps(2);
    assert_eq!(harness.state().actions, vec![Action::CancelLibrary]);

    let downloading = LibraryView {
        update: UpdateShown::Working {
            title: "Downloading update 2026-11".into(),
            stage: "Downloading · 45.0 MB of 130.7 MB".into(),
            fraction: Some(0.34),
        },
        ..studio()
    };
    let harness = library(downloading);
    assert!(has(&harness, "Downloading update 2026-11"));
    assert!(has(&harness, "Downloading · 45.0 MB of 130.7 MB"));
    assert!(harness.query_by_role(Role::ProgressIndicator).is_some(), "a bar shows how far");
}

#[test]
fn up_to_date_says_so_and_offers_nothing_to_download() {
    let harness = library(LibraryView { update: UpdateShown::UpToDate { latest: "2026-10".into() }, ..studio() });
    assert!(has(&harness, "Up to date"));
    assert!(has(&harness, "LDraw.org's latest release is update 2026-10."));
    assert!(!has(&harness, "Download") && !has(&harness, "Download a Litor copy"));
}

#[test]
fn an_update_for_a_folder_litor_did_not_download_is_a_copy_of_its_own() {
    let offer = |own_copy| UpdateShown::Available { update: "2026-11".into(), size: "130.7 MB".into(), date: "2026-11-29".into(), own_copy };
    let mut harness = library(LibraryView { update: offer(true), ..studio() });
    assert!(has(&harness, "LDraw.org has update 2026-11"));
    assert!(has(
        &harness,
        "130.7 MB · released 2026-11-29 · nothing changes until you choose to use it · the library in use is left as it is: Litor downloads a copy of its own"
    ));
    harness.get_by_label("Download a Litor copy").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![Action::DownloadLibrary]);

    // Litor's own copy: the download replaces it, once used.
    let mut harness = library(LibraryView { origin: "Downloaded by Litor from LDraw.org".into(), update: offer(false), ..studio() });
    assert!(!has(&harness, "Download a Litor copy"));
    harness.get_by_label("Download").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![Action::DownloadLibrary]);
}

#[test]
fn a_downloaded_update_waits_to_be_used_or_discarded() {
    let ready = |busy| LibraryView {
        update: UpdateShown::Ready {
            update: "2026-11".into(),
            summary: "20,642 parts · of the parts the open model uses, 3 changed, 1 renumbered and 0 not in it".into(),
        },
        busy,
        ..studio()
    };
    let mut harness = library(ready(false));
    assert!(has(&harness, "Update 2026-11 is ready"));
    assert!(has(&harness, "20,642 parts · of the parts the open model uses, 3 changed, 1 renumbered and 0 not in it"));
    harness.get_by_label("Use it").click();
    harness.run();
    harness.get_by_label("Discard").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![Action::UseLibrary, Action::DiscardLibrary]);

    // While a library is being read nothing can be swapped in.
    let mut harness = library(ready(true));
    assert!(!enabled(&harness, "Use it"));
    harness.get_by_label("Use it").click();
    harness.run();
    assert!(harness.state().actions.is_empty());
}

#[test]
fn the_library_before_is_one_step_back_and_a_failure_says_why() {
    let view = LibraryView {
        origin: "Downloaded by Litor from LDraw.org".into(),
        previous: Some("2026-10 · Bundled with BrickLink Studio".into()),
        note: Some("The update did not finish: the archive is damaged: invalid Zip archive. The library in use is unchanged.".into()),
        ..studio()
    };
    let mut harness = library(view.clone());
    assert!(has(&harness, "Previous library"));
    assert!(has(&harness, "2026-10 · Bundled with BrickLink Studio"));
    assert!(has(&harness, "The update did not finish: the archive is damaged: invalid Zip archive. The library in use is unchanged."));
    harness.get_by_label("Use previous library").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![Action::PreviousLibrary]);

    // Not while a download runs.
    let busy = LibraryView {
        update: UpdateShown::Working { title: "Downloading update 2026-11".into(), stage: String::new(), fraction: None },
        ..view
    };
    let harness = library(busy);
    assert!(!enabled(&harness, "Use previous library"));
}

// -- command palette -----------------------------------------------------------

struct Pal {
    state: command_palette::State,
    entries: Vec<Entry>,
    reply: Option<Reply>,
}

fn entry(kind: Kind, label: &str, detail: &str, key: &str) -> Entry {
    Entry {
        kind,
        icon: ultima_egui::icons::BOX,
        label: label.into(),
        detail: detail.into(),
        key: key.into(),
        blocked: None,
    }
}

fn palette() -> Harness<'static, Pal> {
    let mut state = command_palette::State::default();
    state.reset();
    state.query = "rot".into();
    let entries = vec![
        entry(Kind::Action, "Rotate selection", "BUILD", "R"),
        entry(Kind::Action, "Rotate joint", "POSE", "R"),
        entry(Kind::Model, "Rotor arm  #711", "Select · in Chest", ""),
        entry(Kind::Part, "Technic Rotor 3 Blade", "32125", ""),
        entry(Kind::GoTo, "POSE workspace", "", "Cmd+2"),
    ];
    harness(Pal { state, entries, reply: None }, |ui, pal: &mut Pal| {
        if let Some(reply) = command_palette::show(ui.ctx(), &mut pal.state, &pal.entries) {
            pal.reply = Some(reply);
        }
    })
}

#[test]
fn the_palette_groups_what_it_finds() {
    let harness = palette();
    for label in [
        "Actions",
        "In this model",
        "Parts to add",
        "Go to",
        "Rotate selection",
        "Rotor arm  #711",
        "Technic Rotor 3 Blade",
        "POSE workspace",
        "Esc",
        "Up and Down to move · Enter to run · Tab to filter by kind",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
}

#[test]
fn arrows_move_and_enter_runs() {
    let mut harness = palette();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().reply, Some(Reply::Run(0)));
    harness.key_press(Key::ArrowDown);
    harness.run();
    harness.key_press(Key::ArrowDown);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().reply, Some(Reply::Run(2)), "the model's part, two down");
    harness.key_press(Key::ArrowUp);
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();
    harness.key_press(Key::ArrowUp);
    harness.run();
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().reply, Some(Reply::Run(4)), "up from the top wraps to the bottom");
}

#[test]
fn tab_filters_by_kind() {
    let mut harness = palette();
    harness.key_press(Key::Tab);
    harness.run();
    assert_eq!(harness.state().state.filter, Some(Kind::Action));
    assert!(has(&harness, "Rotate joint"));
    assert!(!has(&harness, "Technic Rotor 3 Blade"));
    harness.key_press(Key::Tab);
    harness.run();
    harness.key_press(Key::Tab);
    harness.run();
    assert_eq!(harness.state().state.filter, Some(Kind::Part));
    harness.key_press(Key::Enter);
    harness.run();
    assert_eq!(harness.state().reply, Some(Reply::Run(3)), "the index is into every entry, not the shown ones");
}

#[test]
fn a_click_runs_and_escape_closes() {
    let mut harness = palette();
    harness.get_by_label("Technic Rotor 3 Blade").click();
    harness.run();
    assert_eq!(harness.state().reply, Some(Reply::Run(3)));
    harness.key_press(Key::Escape);
    harness.run();
    assert_eq!(harness.state().reply, Some(Reply::Close));
}
