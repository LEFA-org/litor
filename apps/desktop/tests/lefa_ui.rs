//! LEFA's screens, drawn and pressed: Connect with a token against a
//! stand-in server, Preferences › Account & LEFA, Home's list of projects,
//! and the Share button.

#[path = "../../../crates/litor_lefa/tests/common/mod.rs"]
mod mock;

use std::time::{Duration, Instant};

use egui::accesskit::Role;
use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::app::lefa::index::{Entry, LinkIndex};
use litor_desktop::app::lefa::remote::{self, RemoteStatus};
use litor_desktop::app::lefa::{AccountState, Lefa, LefaAction};
use litor_desktop::settings::Settings;
use litor_desktop::ui::home::{self, Action, Draft, Page, View};
use litor_desktop::ui::lefa::{AccountShown, LefaHome, ShareView};
use litor_desktop::ui::settings::{self, AccountView, Section, Window};
use litor_lefa::{LinkState, Project, TokenStore};
use mock::{Mock, Reply};
use serde_json::json;

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

fn me_json() -> serde_json::Value {
    json!({
        "user": { "id": "u1", "handle": "creator", "displayName": "Creator", "avatarUrl": null },
        "token": { "name": "Litor on a Mac", "prefix": "lefa_goo", "createdAt": "2026-11-29T03:00:00.000Z", "lastUsedAt": null }
    })
}

// ---------------------------------------------------------------------------
// Connect, with a token (LF-01b)
// ---------------------------------------------------------------------------

struct Connecting {
    lefa: Lefa,
}

fn connect_harness(base: &str, store: TokenStore) -> Harness<'static, Connecting> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut lefa = Lefa::with_store(base, store);
    lefa.set_opener(|_| Ok(()));
    Harness::<Connecting>::builder()
        .with_size(egui::vec2(1000.0, 700.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, state: &mut Connecting| {
                state.lefa.poll();
                state.lefa.connect_window(ui.ctx());
            },
            Connecting { lefa },
        )
}

/// The token field: the one "Access token" that is not its heading.
fn token_field<'h>(harness: &'h Harness<'_, Connecting>) -> egui_kittest::Node<'h> {
    harness.query_all_by_label("Access token").find(|n| n.accesskit_node().role() != Role::Label).expect("the token field")
}

/// Frames until `done`, or fail. The Connect button spins while a token is
/// checked, so the frames are stepped rather than run to rest.
fn step_until(harness: &mut Harness<'_, Connecting>, done: impl Fn(&Harness<'_, Connecting>) -> bool) {
    let start = Instant::now();
    while !done(harness) {
        if start.elapsed() > Duration::from_secs(10) {
            let labels: Vec<String> = harness.root().children_recursive().filter_map(|n| n.accesskit_node().label()).collect();
            panic!("never got there: {:?} {labels:?} {:?}", harness.state().lefa.account(), harness.state().lefa.connect_error());
        }
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_refused_token_says_so_and_a_good_one_connects() {
    let server = Mock::start(|r| match (r.target.as_str(), r.bearer()) {
        (t, Some("lefa_good")) if t.ends_with("/me") => Reply::json(200, me_json()),
        (t, Some("lefa_good")) if t.ends_with("/projects") => Reply::json(200, json!({ "projects": [] })),
        _ => Reply::error(401, "Invalid token"),
    });
    let store = TokenStore::memory();
    let mut harness = connect_harness(&server.base, store.clone());
    step_until(&mut harness, |h| h.state().lefa.account() == &AccountState::SignedOut);
    harness.state_mut().lefa.open_connect();
    harness.run();

    // LF-01: the browser first, a token second.
    assert!(has(&harness, "Connect to LEFA"));
    assert!(has(&harness, "Continue in browser"));
    assert!(has(&harness, "Litor works without a LEFA account."));
    harness.get_by_label("Use an access token instead").click();
    harness.run();

    // LF-01b, then a token LEFA refuses.
    assert!(has(&harness, "Create a token in LEFA > Settings > Connections"));
    token_field(&harness).focus();
    harness.run();
    token_field(&harness).type_text("lefa_bad");
    harness.run();
    harness.get_by_label("Connect").click();
    step_until(&mut harness, |h| has(h, "That token didn't work. Check it hasn't expired."));
    assert_eq!(harness.state().lefa.connect_error(), Some("That token didn't work. Check it hasn't expired."));
    harness.run();
    assert_eq!(harness.state().lefa.account(), &AccountState::SignedOut);
    assert_eq!(store.load(&server.base).unwrap(), None, "nothing is kept until a token works");

    // The token stays in the field to be fixed; this one works.
    for _ in 0..8 {
        harness.key_press(egui::Key::Backspace);
    }
    token_field(&harness).focus();
    harness.run();
    token_field(&harness).type_text("lefa_good");
    harness.run();
    harness.get_by_label("Connect").click();
    step_until(&mut harness, |h| h.state().lefa.is_connected());
    let AccountState::Connected(me) = harness.state().lefa.account() else { unreachable!() };
    assert_eq!(me.user.handle, "creator");
    assert_eq!(store.load(&server.base).unwrap().as_deref(), Some("lefa_good"), "kept in the keychain");
    harness.run();
    assert!(!has(&harness, "Access token"), "the dialog closes once connected");
}

#[test]
fn the_token_page_opens_on_lefa() {
    let opened = std::sync::Arc::new(std::sync::Mutex::new(Vec::<String>::new()));
    let seen = opened.clone();
    let mut harness = connect_harness("http://lefa.test", TokenStore::memory());
    harness.state_mut().lefa.set_opener(move |url| {
        seen.lock().unwrap().push(url.to_owned());
        Ok(())
    });
    harness.state_mut().lefa.open_connect();
    harness.run();
    harness.get_by_label("Use an access token instead").click();
    harness.run();
    harness.get_by_label("Create a token in LEFA > Settings > Connections").click();
    harness.run();
    assert_eq!(*opened.lock().unwrap(), vec!["http://lefa.test/settings/connections".to_owned()]);
}

// ---------------------------------------------------------------------------
// Preferences › Account & LEFA (LF-02, 02b)
// ---------------------------------------------------------------------------

struct Prefs {
    window: Window,
    settings: Settings,
    view: settings::View,
    actions: Vec<settings::Action>,
}

fn prefs(account: AccountView) -> Harness<'static, Prefs> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let state = Prefs {
        window: Window { open: true, section: Section::Account, ..Window::default() },
        settings: Settings::default(),
        view: settings::View { account, ..settings::View::default() },
        actions: Vec::new(),
    };
    let mut harness = Harness::<Prefs>::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, state: &mut Prefs| {
                let actions = settings::show(ui.ctx(), &mut state.window, &mut state.settings, &state.view);
                state.actions.extend(actions);
            },
            state,
        );
    harness.run();
    harness
}

#[test]
fn account_and_lefa_shows_the_account_and_how_it_syncs() {
    let mut harness = prefs(AccountView {
        shown: AccountShown::Connected,
        handle: "creator".into(),
        projects: Some(7),
        keychain: "the macOS Keychain".into(),
        last_synced: Some("2 min ago".into()),
        ..AccountView::default()
    });
    for label in [
        "Account & LEFA",
        "@creator",
        "Signed in",
        "· 7 projects · token kept in the macOS Keychain",
        "View profile on LEFA",
        "Synchronization",
        "Sync saved revisions automatically",
        "Check for new feedback",
        "Tell me when a sync fails",
        "Server",
        "Last synced",
        "2 min ago",
        "Your projects on this Mac stay. Nothing on LEFA is deleted.",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    assert!(!has(&harness, "Integrations"), "renamed");
    assert!(!harness.state().settings.lefa.sync_after_save, "off until asked for");
    harness.get_by_role_and_label(Role::Switch, "Sync saved revisions automatically").click();
    harness.run();
    assert!(harness.state().settings.lefa.sync_after_save);
    harness.get_by_label("Disconnect account").click();
    harness.run();
    harness.get_by_label("View profile on LEFA").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![settings::Action::LefaDisconnect, settings::Action::LefaProfile]);
}

#[test]
fn signed_out_the_page_offers_connect_and_no_switches() {
    let mut harness = prefs(AccountView::default());
    assert!(has(&harness, "Not connected"));
    assert!(has(&harness, "Sync, feedback and connection settings appear here once you connect."));
    for absent in ["Sync saved revisions automatically", "Disconnect account", "Server"] {
        assert!(!has(&harness, absent), "{absent} without an account");
    }
    harness.get_by_label("Connect LEFA").click();
    harness.run();
    harness.get_by_label("What is LEFA?").click();
    harness.run();
    assert_eq!(harness.state().actions, vec![settings::Action::LefaConnect, settings::Action::LefaAbout]);
}

// ---------------------------------------------------------------------------
// Home › LEFA (LF-03, 03b)
// ---------------------------------------------------------------------------

fn project(id: &str, title: &str, latest: Option<u32>, has_model: bool) -> Project {
    serde_json::from_value(json!({
        "id": id, "title": title, "url": format!("/projects/{id}"), "hasModel": has_model,
        "photoCount": if has_model { 0 } else { 12 },
        "latestRevision": latest.map(|n| json!({ "number": n, "status": "ready" })),
        "updatedAt": "2026-11-28T03:00:00.000Z"
    }))
    .unwrap()
}

fn entry(id: &str, base: u32, saved: &str) -> Entry {
    Entry {
        server: "http://lefa.test".into(),
        project_id: id.into(),
        path: format!("/Users/someone/Models/{id}.litor"),
        base_revision: Some(base),
        last_synced_hash: Some("h1".into()),
        last_synced_at: None,
        saved_hash: Some(saved.into()),
        user_id: None,
        user_handle: None,
    }
}

/// Seven projects, one in each state the designs draw.
pub fn canned_rows() -> Vec<remote::RemoteRow> {
    let projects = vec![
        project("voltron", "Voltron", Some(5), true),
        project("turtle", "Boiler Turtle", Some(3), true),
        project("elephant", "Steampunk Elephant", Some(3), true),
        project("dragon", "Clockwork Dragon", Some(5), true),
        project("airship", "Steam Airship", Some(2), true),
        project("beetle", "Brass Beetle", None, false),
    ];
    let mut index = LinkIndex::default();
    index.insert(entry("voltron", 5, "h2"));
    index.insert(entry("turtle", 2, "h2"));
    index.insert(entry("elephant", 2, "h1"));
    index.insert(entry("dragon", 5, "h1"));
    index.insert(entry("spider", 1, "h1"));
    let now = remote::iso_seconds("2026-11-29T05:00:00Z").unwrap();
    remote::rows(&projects, &Default::default(), &index, "http://lefa.test", None, None, now, &|_| true)
}

struct HomePage {
    lefa: LefaHome,
    draft: Draft,
    action: Option<Action>,
}

fn home_page(lefa: LefaHome) -> Harness<'static, HomePage> {
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let draft = Draft { page: Page::Lefa, ..Draft::default() };
    let mut harness = Harness::<HomePage>::builder()
        .with_size(egui::vec2(1440.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, state: &mut HomePage| {
                let view = View {
                    first_launch: false,
                    recent: Vec::new(),
                    now: 0,
                    home_dir: None,
                    recovery: None,
                    sample_blocked: None,
                    back_to: None,
                    lefa: state.lefa.clone(),
                };
                if let Some(action) = home::show(ui, &view, &mut state.draft) {
                    state.action = Some(action);
                }
            },
            HomePage { lefa, draft, action: None },
        );
    harness.run();
    harness
}

#[test]
fn the_lefa_page_lists_each_project_with_where_it_is() {
    let rows = canned_rows();
    let statuses: Vec<RemoteStatus> = rows.iter().map(|r| r.status).collect();
    assert_eq!(
        statuses,
        vec![
            RemoteStatus::LocalChanges,
            RemoteStatus::Conflict,
            RemoteStatus::UpdateAvailable,
            RemoteStatus::Synced,
            RemoteStatus::OnlineOnly,
            RemoteStatus::PhotoProject,
            RemoteStatus::Unavailable,
        ]
    );
    let mut harness = home_page(LefaHome {
        account: AccountShown::Connected,
        handle: "creator".into(),
        rows: rows.clone(),
        checked: Some("checked 2 min ago".into()),
        ..LefaHome::default()
    });
    for label in [
        "Projects on LEFA",
        "Voltron",
        "Boiler Turtle",
        "Steampunk Elephant",
        "Clockwork Dragon",
        "Steam Airship",
        "Brass Beetle",
        "spider",
        "Local changes",
        "Conflict",
        "Update available",
        "Online only",
        "Photo project",
        "Unavailable",
        "Resolve",
        "Review update",
        "Download & open",
        "Attach local model",
        "View details",
        "On LEFA web",
        "Your public page",
        "@creator",
        "Manage",
    ] {
        assert!(has(&harness, label), "{label} is missing");
    }
    // Synced is the filter's word too: the row and the segment.
    assert!(harness.query_all_by_label("Synced").count() >= 2);

    harness.get_by_label("Download & open").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::Lefa(LefaAction::OpenRemote(rows[4].project.clone()))));
    harness.get_by_label("Attach local model").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::Lefa(LefaAction::Link { project: Some(rows[5].project.clone()) })));
    harness.get_by_label("Your public page").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::Lefa(LefaAction::OpenWeb("/u/creator".into()))));

    // Online only leaves the rest out.
    harness.get_by_role_and_label(Role::RadioButton, "Online only").click();
    harness.run();
    assert!(!has(&harness, "Voltron"));
    assert!(has(&harness, "Steam Airship"));
}

#[test]
fn signed_out_the_lefa_page_is_a_reason_and_connect() {
    let mut harness = home_page(LefaHome::default());
    assert!(has(&harness, "Connect LEFA to see your projects here"));
    assert!(!has(&harness, "Projects on LEFA"), "no list without an account");
    let connects: Vec<_> = harness.query_all_by_label("Connect LEFA").collect();
    assert!(!connects.is_empty());
    harness.get_by_label("Connect LEFA").click();
    harness.run();
    assert_eq!(harness.state().action, Some(Action::Lefa(LefaAction::Connect)));
}

// ---------------------------------------------------------------------------
// the Share button (LF-05)
// ---------------------------------------------------------------------------

struct Share {
    account: AccountShown,
    state: LinkState,
    owner: &'static str,
    picked: Option<LefaAction>,
}

fn share(account: AccountShown, state: LinkState) -> Harness<'static, Share> {
    share_owned(account, state, "")
}

fn share_owned(account: AccountShown, state: LinkState, owner: &'static str) -> Harness<'static, Share> {
    let mut harness = Harness::<Share>::builder()
        .with_size(egui::vec2(600.0, 500.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut Share| {
                let view = ShareView { account: s.account, state: s.state, name: "Voltron", owner: s.owner };
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    let (_, picked) = litor_desktop::ui::lefa::share_button(ui, &view);
                    if picked.is_some() {
                        s.picked = picked;
                    }
                });
            },
            Share { account, state, owner, picked: None },
        );
    harness.run();
    harness
}

#[test]
fn the_share_button_says_connect_share_to_lefa_or_share() {
    for (account, state, label) in [
        (AccountShown::SignedOut, LinkState::NotLinked, "Connect LEFA"),
        (AccountShown::Reconnect, LinkState::Synced, "Connect LEFA"),
        (AccountShown::Connected, LinkState::NotLinked, "Share to LEFA"),
        (AccountShown::Connected, LinkState::LocalChanges, "Share"),
        (AccountShown::Offline, LinkState::Synced, "Share"),
    ] {
        let harness = share(account, state);
        let button = harness.get_by_label(label);
        assert!(!button.accesskit_node().is_disabled(), "{label} can always be pressed");
    }
}

#[test]
fn each_menu_offers_what_its_state_allows() {
    let mut harness = share(AccountShown::SignedOut, LinkState::NotLinked);
    harness.get_by_label("Connect LEFA").click();
    harness.run();
    harness.get_by_label("Connect to LEFA…").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(LefaAction::Connect));

    let mut harness = share(AccountShown::Connected, LinkState::NotLinked);
    harness.get_by_label("Share to LEFA").click();
    harness.run();
    assert!(has(&harness, "Not on LEFA yet"));
    harness.get_by_label("Link to LEFA…").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(LefaAction::Link { project: None }));

    let mut harness = share(AccountShown::Connected, LinkState::LocalChanges);
    harness.get_by_label("Share").click();
    harness.run();
    for label in ["LEFA · Local changes", "Sync changes…", "Publish version…", "View on LEFA", "Copy project link", "Project connection settings…"] {
        assert!(has(&harness, label), "{label} is missing");
    }
    harness.get_by_label("Publish version…").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(LefaAction::Publish));
}

#[test]
fn another_accounts_link_says_whose_and_offers_no_sync() {
    let mut harness = share_owned(AccountShown::Connected, LinkState::OtherAccount, "mira");
    harness.get_by_label("Share").click();
    harness.run();
    assert!(has(&harness, "Linked by another account — @mira"), "whose it is, not a 404");
    assert!(has(&harness, "Connect as @mira to sync it, or unlink it in Project connection settings to link it to a project of yours."));
    for absent in ["Sync changes…", "Publish version…", "View on LEFA", "Copy project link"] {
        assert!(!has(&harness, absent), "{absent} is offered for someone else's project");
    }
    harness.get_by_label("Project connection settings…").click();
    harness.run();
    assert_eq!(harness.state().picked, Some(LefaAction::ProjectSettings));

    // A link that did not keep the handle still says so.
    let mut harness = share_owned(AccountShown::Connected, LinkState::OtherAccount, "");
    harness.get_by_label("Share").click();
    harness.run();
    assert!(has(&harness, "Linked by another LEFA account"));
}

// ---------------------------------------------------------------------------
// against a real LEFA, when one is named
// ---------------------------------------------------------------------------

/// `LEFA_URL=http://localhost:3000 LEFA_TOKEN=lefa_… cargo test -p
/// litor-desktop --test lefa_ui real -- --nocapture`. Skipped (and
/// passing) when either is unset. Read-only: `GET /me` and `GET /projects`.
#[test]
fn a_real_lefa_connects_with_a_kept_token_and_lists_projects() {
    let (Ok(url), Ok(token)) = (std::env::var("LEFA_URL"), std::env::var("LEFA_TOKEN")) else {
        eprintln!("skipped: set LEFA_URL and LEFA_TOKEN to talk to a real LEFA");
        return;
    };
    let store = TokenStore::memory();
    store.save(&url, &token).unwrap();
    let mut lefa = Lefa::with_store(&url, store);
    // Launch reads no keychain; Check connection does.
    lefa.retry();
    let start = Instant::now();
    while !(lefa.is_connected() && lefa.projects().is_some()) {
        assert!(start.elapsed() < Duration::from_secs(20), "stuck at {:?}", lefa.account());
        let refused = matches!(lefa.account(), AccountState::ReconnectNeeded | AccountState::SignedOut);
        assert!(!refused, "{:?}", lefa.account());
        lefa.poll();
        std::thread::sleep(Duration::from_millis(20));
    }
    let me = lefa.me().unwrap();
    eprintln!("connected as @{} with {} projects", me.user.handle, lefa.projects().unwrap().len());
}
