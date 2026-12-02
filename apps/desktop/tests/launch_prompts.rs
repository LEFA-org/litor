//! Opening Litor must not make macOS ask anything.
//!
//! Two prompts used to appear on every launch: "Litor wants to access files
//! in your Documents folder" and "Litor wants to use your confidential
//! information stored in your keychain". Neither is Litor's to ask until the
//! person does something that needs it, so this launches the whole app, headless,
//! over a home folder that has a `Documents` with a recent project in it and
//! a LEFA account saved, runs half a minute of frames on Home, and checks:
//!
//! - **the keychain** was asked nothing: the app's token store is one that
//!   counts every call, and panics at the first (so a read on a worker
//!   thread would show too);
//! - **Documents** was looked at by nothing Litor does on its own: every path
//!   a recent file's `open`, a document's modified time or a link index's
//!   `exists` would touch is written down, and none is under Documents
//!   (macOS only: elsewhere nothing asks, and Home still checks recents);
//! - the folder is made **unreadable**, as a refused permission is, so a
//!   look inside would turn the row to "Grant access…" at once;
//! - **nothing was created**: no `Desktop`, `Downloads`, `Pictures/Litor` or
//!   `Models` folder appeared in the home;
//! - **Online AI did nothing**: the gate the app was built with has a counting
//!   keychain and a key provider that counts its searches, a Gemini key sits
//!   in the environment it would look in, and a marker beside the other files
//!   says one is saved in the keychain — and neither the keychain, nor the
//!   environment, nor a `.env` was asked for the key; no usage count or log
//!   was written; nothing was sent (the stand-in server was asked nothing).
//!
//! What it does not prove: that no code path anywhere reaches Documents. It
//! proves launch, Home, recents and the frame loop do not. A file the person
//! then chooses is opened, and that is when the OS may ask — once, because
//! they did it.
//!
//! Skips itself where there is no GPU adapter.

mod support;

use std::path::{Path, PathBuf};

use litor_desktop::storage::{self, RecentFiles, Touch};
use litor_lefa::TokenStore;

fn home() -> PathBuf {
    PathBuf::from(std::env::var_os("HOME").expect("isolated home"))
}

#[test]
fn launching_and_idling_on_home_asks_neither_the_keychain_nor_documents() {
    support::isolate();
    // SAFETY: nothing of ours has started a thread yet (the app is built
    // below), the same assumption `isolate` makes.
    unsafe { std::env::remove_var("LEFA_URL") };
    let home = home();

    // A project in Documents, listed under Recent.
    let documents = home.join("Documents");
    let project = documents.join("Models").join("old.litor");
    std::fs::create_dir_all(project.parent().unwrap()).unwrap();
    std::fs::write(&project, "{}").unwrap();
    let mut recent = RecentFiles::default();
    recent.touch(&project, Touch::Opened, 1_700_000_000);
    recent.save().expect("recents are written under the support folder");

    // A LEFA account saved, as the marker says.
    let support = storage::support_dir().expect("a support folder");
    std::fs::create_dir_all(&support).unwrap();
    std::fs::write(
        support.join("lefa-account.json"),
        r#"{"servers":{"http://localhost:3000":{"user_id":"u1","handle":"mira","display_name":"Mira","token_name":"Litor on a Mac","token_prefix":"lefa_ab"}}}"#,
    )
    .unwrap();

    let (store, seen) = TokenStore::forbidden();

    // Online AI: a key in the environment, a marker that says one is saved
    // in the keychain, and a key search that counts. All of it must sit
    // untouched until something asks.
    let (ai_store, ai_seen) = TokenStore::forbidden();
    let mock = litor_ai::mock::Mock::start(vec![litor_ai::mock::Reply::status(500, "{}")]);
    std::fs::write(support.join("ai-key.json"), r#"{"stored":true}"#).unwrap();
    let keys = litor_ai::KeyProvider::new(ai_store, Some(&support))
        .with_surroundings(vec![("GEMINI_API_KEY".into(), "AIzaSyCANARY-launch".into())], Some(documents.clone()));
    let gate = litor_ai::AiGate::new(Some(support.clone()), keys.clone()).with_endpoint(&mock.url(), std::time::Duration::from_secs(2), vec![]);

    storage::record_probes(true);
    let Some(mut harness) = support::app_prepared(support::SMALLEST, 1.0, move |app| {
        app.headless_token_store(store);
        app.headless_ai_gate(gate);
    }) else {
        return;
    };

    // Documents refuses everyone, as it does until permission is given: a
    // look inside would be told so.
    set_mode(&documents, 0o000);
    harness.run_steps(40);
    let widgets = support::widgets(&harness);
    set_mode(&documents, 0o755);

    assert_eq!(seen.calls(), 0, "the keychain was asked something at launch or while idle");
    assert_eq!(ai_seen.calls(), 0, "Online AI asked the keychain for the key at launch or while idle");
    assert_eq!(keys.lookups(), 0, "Online AI looked for a key (environment, .env, keychain) at launch or while idle");
    assert_eq!(mock.count(), 0, "Online AI sent something at launch or while idle");
    for written in ["ai-usage.json", "ai-log.json"] {
        assert!(!support.join(written).exists(), "launch wrote {written}");
    }
    assert!(
        !widgets.iter().any(|w| w.label.contains("Grant access")),
        "Home looked inside Documents and was refused: {:?}",
        widgets.iter().map(|w| w.label.as_str()).collect::<Vec<_>>()
    );
    if cfg!(target_os = "macos") {
        let looked: Vec<PathBuf> = storage::probed().into_iter().filter(|p| guarded(&home, p)).collect();
        assert!(looked.is_empty(), "Litor looked at {looked:?} on its own");
    }
    for made in ["Desktop", "Downloads", "Pictures", "Models"] {
        assert!(!home.join(made).exists(), "launch created ~/{made}");
    }
    assert_eq!(std::fs::read_dir(&documents).unwrap().count(), 1, "nothing was added to Documents");
    storage::record_probes(false);
}

/// Under Documents, Desktop or Downloads of `home`.
fn guarded(home: &Path, path: &Path) -> bool {
    // `HOME` as set, and as the disk spells it (`/private/var/...`): the
    // recents hold the second.
    let resolved = std::fs::canonicalize(home).unwrap_or_else(|_| home.to_path_buf());
    [home, resolved.as_path()].iter().any(|h| ["Documents", "Desktop", "Downloads"].iter().any(|d| path.starts_with(h.join(d))))
}

#[cfg(unix)]
fn set_mode(path: &Path, mode: u32) {
    use std::os::unix::fs::PermissionsExt;
    let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode));
}

#[cfg(not(unix))]
fn set_mode(_: &Path, _: u32) {}
