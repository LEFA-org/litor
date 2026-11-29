//! Home, drawn at the size of a window and read back by name.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::storage::{Reach, RecentFile, Touch};
use litor_desktop::ui::home::{self, Action, Draft, Recovery, View};

const NOW: u64 = 1_800_000_000;

fn file(name: &str, kind: &str, ago: u64) -> RecentFile {
    RecentFile {
        path: format!("/Users/someone/Models/{name}.{kind}"),
        name: name.to_owned(),
        kind: kind.to_owned(),
        at: NOW - ago,
        touch: Touch::Saved,
        imported_from: None,
    }
}

struct State {
    files: Vec<(RecentFile, Reach)>,
    first_launch: bool,
    recovery: Option<Recovery>,
    draft: Draft,
    action: Option<Action>,
}

fn harness(state: State) -> Harness<'static, State> {
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<State>::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, state: &mut State| {
                let view = View {
                    first_launch: state.first_launch,
                    recent: state.files.iter().map(|(f, r)| (f, *r)).collect(),
                    now: NOW,
                    home_dir: Some("/Users/someone".to_owned()),
                    recovery: state.recovery.clone(),
                    sample_blocked: None,
                    back_to: None,
                    lefa: Default::default(),
                };
                if let Some(action) = home::show(ui, &view, &mut state.draft) {
                    state.action = Some(action);
                }
            },
            state,
        );
    harness.run();
    harness
}

fn empty(first_launch: bool) -> State {
    State { files: Vec::new(), first_launch, recovery: None, draft: Draft::default(), action: None }
}

#[test]
fn first_launch_says_hello_and_offers_the_sample() {
    let harness = harness(empty(true));
    for label in [
        "Welcome to Litor",
        "New project · Cmd+N",
        "Open project · Cmd+O",
        "Import model · Cmd+I",
        "Recent",
        "No recent models yet",
        "LEFA",
        "Not connected",
        "Connect LEFA",
        "Try it with a real model",
        "Open the sample",
        "Three keys to start",
        "Not signed in",
        "Home",
        "Open sample model",
        "Keyboard shortcuts",
    ] {
        assert!(harness.query_all_by_label(label).next().is_some(), "{label} is missing");
    }
    // No recent files, so nothing to filter.
    assert!(harness.query_by_label("Filter recent files").is_none());
    // The recovery card is only there when there is something to recover.
    assert!(harness.query_by_label("Restore").is_none());
}

#[test]
fn connect_lefa_asks_to_connect() {
    let mut harness = harness(empty(false));
    assert!(harness.get_by_label("Projects").accesskit_node().is_disabled());
    harness.get_by_label("Connect LEFA").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::Lefa(litor_desktop::app::lefa::LefaAction::Connect)));
}

#[test]
fn the_cards_say_what_they_do() {
    let mut harness = harness(empty(false));
    assert!(harness.query_by_label("Welcome to Litor").is_none(), "only the first time");
    harness.get_by_label("Import model · Cmd+I").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::Import));
    harness.get_by_label("New project · Cmd+N").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::New));
}

fn many() -> State {
    let mut files = vec![
        (file("Steampunk Elephant", "litor", 2 * 3_600), Reach::Ready),
        (file("Clockwork Dragon", "litor", 30 * 3_600), Reach::Ready),
        (file("clockwork_spider", "io", 3 * 86_400), Reach::Missing),
        (file("brass_beetle", "ldr", 4 * 86_400), Reach::NoPermission),
        (file("Steam Airship", "litor", 5 * 86_400), Reach::Ready),
    ];
    for n in 0..9 {
        files.push((file(&format!("Older {n}"), "mpd", 40 * 86_400), Reach::Ready));
    }
    State {
        files,
        first_launch: false,
        recovery: Some(Recovery {
            title: "Unsaved work from your last session".into(),
            detail: "Steampunk Elephant.litor · autosaved 4 min ago · 2,644 parts".into(),
        }),
        draft: Draft::default(),
        action: None,
    }
}

#[test]
fn recent_files_say_what_state_they_are_in() {
    let harness = harness(many());
    for label in [
        "Home",
        "Steampunk Elephant.litor",
        "Clockwork Dragon.litor",
        "clockwork_spider.io",
        "brass_beetle.ldr",
        "File moved or renamed",
        "No permission to read",
        "Locate…",
        "Grant access…",
        "Filter recent files",
        "5 of 14 recent files",
        "Show all",
        "Unsaved work from your last session",
        "Restore",
        "Discard",
        "Compare",
    ] {
        assert!(harness.query_all_by_label(label).next().is_some(), "{label} is missing");
    }
    // Five rows, then Show all.
    assert!(harness.query_by_label("Older 0.mpd").is_none());
    // Comparing is not built yet, and says so by being greyed out.
    assert!(harness.get_by_label("Compare").accesskit_node().is_disabled());
    // With a list to pick from, the sample steps back.
    assert!(harness.query_by_label("Try it with a real model").is_none());
}

#[test]
fn a_row_opens_its_file_and_the_list_can_grow_and_filter() {
    let mut harness = harness(many());
    harness.get_by_label("Steampunk Elephant.litor").click();
    harness.run();
    assert_eq!(
        harness.state().action,
        Some(Action::OpenRecent("/Users/someone/Models/Steampunk Elephant.litor".into()))
    );

    harness.get_by_label("Locate…").click();
    harness.run();
    assert_eq!(
        harness.state().action,
        Some(Action::Locate("/Users/someone/Models/clockwork_spider.io".into()))
    );

    harness.get_by_label("Show all").click();
    harness.run();
    assert!(harness.query_by_label("Older 8.mpd").is_some(), "Show all shows the rest");
    assert!(harness.query_by_label("Show fewer").is_some());

    harness.state_mut().draft.filter = "dragon".into();
    harness.run();
    assert!(harness.query_by_label("Clockwork Dragon.litor").is_some());
    assert!(harness.query_by_label("Steampunk Elephant.litor").is_none());
}

#[test]
fn the_recovery_card_restores() {
    let mut harness = harness(many());
    harness.get_by_label("Restore").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::Restore));
}
