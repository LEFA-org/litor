//! A link from LEFA's pages (`litor://lefa/open?project=…&revision=…`),
//! carried out by the whole app against a stand-in LEFA on this computer:
//! signed out, then connected and resumed; another account's project;
//! a copy here, at the revision or at another one; no copy; unsaved edits;
//! the parts a link names; garbage; a newer link replacing an older one.
//!
//! What the OS does to hand the address over (the Apple Event) is not here:
//! it takes a person at a Mac (`docs/lefa-deep-link.md`). The address
//! reading itself is tested in `crates/litor_lefa/src/deep_link.rs`.
//!
//! Skips itself without a GPU or the LDraw library.

#[path = "../../../crates/litor_lefa/tests/common/mod.rs"]
mod mock;
mod support;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use egui_kittest::Harness;
use litor_build::project::to_json;
use litor_desktop::app::LitorApp;
use litor_desktop::app::lefa::deep_link::Answer;
use litor_desktop::app::lefa::sync::with_link;
use litor_desktop::links::Inbox;
use litor_lefa::{LefaLink, LinkState, Me, Project};
use litor_model::{Model, Orientation, PartId, PartInstance, Pos, Rotation, StepId};
use mock::{Mock, Reply};
use serde_json::json;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
/// The project the stand-in LEFA has, and the account's.
const P: &str = "0b9d1c3e-5a47-4f0e-9d21-7c1e5a9b3f10";
/// A project that is somebody else's: the stand-in answers 404 for it.
const OTHER: &str = "7f1e2d3c-4b5a-4c6d-8e7f-0a1b2c3d4e5f";
/// The newest revision on the stand-in.
const LATEST: u32 = 5;

fn link(query: &str) -> String {
    format!("litor://lefa/open?{query}")
}

fn me() -> Me {
    serde_json::from_value(me_json("creator")).unwrap()
}

fn me_json(handle: &str) -> serde_json::Value {
    json!({
        "user": { "id": "u1", "handle": handle, "displayName": "Creator", "avatarUrl": null },
        "token": { "name": "Litor on a Mac", "prefix": "lefa_goo", "createdAt": "2026-11-29T03:00:00.000Z", "lastUsedAt": null }
    })
}

fn project_json() -> serde_json::Value {
    json!({
        "id": P, "title": "Rover", "slug": "rover", "url": format!("/projects/{P}"), "status": "draft", "kind": "buildable",
        "hasModel": true, "photoCount": 0, "currentRevision": null,
        "latestRevision": { "number": LATEST, "status": "ready", "partCount": 6, "createdAt": "2026-11-29T03:00:00.000Z", "label": "" },
        "updatedAt": "2026-11-29T03:00:00.000Z", "createdAt": "2026-11-01T03:00:00.000Z"
    })
}

/// The model every revision here holds: three red 3001, one blue 3001 and
/// two red 3003, in a row.
fn model() -> Model {
    let mut m = Model::new();
    for (i, (part, colour)) in [(0, 4), (0, 4), (0, 4), (0, 1), (1, 4), (1, 4)].into_iter().enumerate() {
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(part), colour, Pos::from_cells(i as i32 * 6, 0, 0), Orientation::from_yaw(Rotation::Deg0), StepId::FIRST));
    }
    m
}

fn model_text(name: &str) -> String {
    to_json(&model(), name, |p| if p == PartId(0) { "3001".into() } else { "3003".into() })
}

/// A LEFA that knows one project of the account's, and the token `lefa_good`.
fn lefa() -> Mock {
    Mock::start(|r| {
        let target = r.target.as_str();
        let signed_in = matches!(r.bearer(), Some("lefa_good" | "lefa_canned"));
        if !signed_in {
            return Reply::error(401, "Invalid token");
        }
        if target.ends_with("/me") {
            Reply::json(200, me_json("creator"))
        } else if target.ends_with("/projects") {
            Reply::json(200, json!({ "projects": [project_json()] }))
        } else if target.ends_with(&format!("/projects/{P}")) {
            Reply::json(200, json!({ "project": project_json() }))
        } else if target.contains(&format!("/projects/{P}/revisions/")) && target.ends_with("/source") {
            Reply::bytes(200, "application/json", model_text("Rover").into_bytes())
                .with_header("Content-Disposition", "attachment; filename=\"Rover.litor\"")
        } else {
            Reply::error(404, "Project not found.")
        }
    })
}

/// A scratch folder, gone when the test is.
struct Dir(PathBuf);

impl Dir {
    fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("litor-deep-link-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Dir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The app talking to `server`, with no keychain and no account yet.
fn app(server: &Mock) -> Option<Harness<'static, LitorApp>> {
    let base = server.base.clone();
    let mut harness = support::app_prepared(SIZE, 0.25, move |app| {
        // Preferences are written when the server changes: where they go
        // must exist, or "not saved" lands on the status line.
        if let Some(dir) = litor_desktop::storage::support_dir() {
            let _ = std::fs::create_dir_all(dir);
        }
        app.headless_without_keychain();
        app.headless_lefa_server(&base);
    })?;
    if !harness.state().headless_has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    harness.run_steps(2);
    Some(harness)
}

/// The same, signed in as `creator`, with a copy here of project `P` at
/// revision `base` in `dir` (written as a real project, linked) when given.
fn app_signed_in(server: &Mock, dir: &Dir, copy: Option<u32>) -> Option<(Harness<'static, LitorApp>, PathBuf)> {
    let mut harness = app(server)?;
    let copies: Vec<(&str, u32, bool)> = copy.map(|base| (P, base, false)).into_iter().collect();
    let project: Project = serde_json::from_value(project_json()).unwrap();
    harness.state_mut().headless_lefa(Some(me()), vec![project], &copies, &dir.0);
    let path = dir.0.join(format!("{P}.litor"));
    if let Some(base) = copy {
        let mut link = LefaLink::new(&server.base, P);
        link.base_revision = Some(base);
        std::fs::write(&path, with_link(&model_text("Rover"), Some(&link)).unwrap()).unwrap();
    }
    harness.run_steps(2);
    Some((harness, path))
}

/// Frames until `done`, or fail with where things stood.
fn until(harness: &mut Harness<'_, LitorApp>, what: &str, done: impl Fn(&LitorApp) -> bool) {
    let start = Instant::now();
    while !done(harness.state()) {
        let app = harness.state();
        assert!(
            start.elapsed() < Duration::from_secs(20),
            "{what}: stuck — stage {:?}, status {:?}, connecting {}",
            app.headless_deep_link_stage(),
            app.headless_status(),
            app.headless_lefa_connecting()
        );
        harness.step();
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn opened(harness: &mut Harness<'_, LitorApp>, path: &Path) {
    let want = path.to_path_buf();
    until(harness, "the file opens", move |app| app.headless_document().as_deref() == Some(want.as_path()));
}

/// Requests the stand-in has had for a project's own page.
fn asked_for_project(server: &Mock) -> usize {
    server.requests().iter().filter(|r| r.target.ends_with(&format!("/projects/{P}")) || r.target.ends_with(&format!("/projects/{OTHER}"))).count()
}

// ---------------------------------------------------------------------------
// reading and the account
// ---------------------------------------------------------------------------

#[test]
fn a_link_that_cannot_be_read_does_nothing_and_says_so_calmly() {
    let server = lefa();
    let dir = Dir::new("garbage");
    let Some((mut h, _)) = app_signed_in(&server, &dir, None) else { return };
    let before = server.requests().len();
    for bad in [
        "litor://lefa/open?project=not-a-uuid&revision=1".to_owned(),
        link(&format!("project={P}&revision=0")),
        link(&format!("project={P}&revision=1&revision=2")),
        link(&format!("project={P}&revision=1&server=https%3A%2F%2Fevil.example&color=99999")),
        "https://example.com/".to_owned(),
        "litor://lefa/open/../../etc?project=x".to_owned(),
    ] {
        h.state_mut().headless_open_deep_link(&bad);
        h.run_steps(2);
        assert_eq!(h.state().headless_deep_link_stage(), "idle", "{bad}");
        assert_eq!(h.state().headless_status(), "Litor could not read that link, so nothing was opened.", "{bad}");
        assert!(!h.state().headless_lefa_connecting(), "{bad}");
        assert!(h.state().headless_remote_open().is_none() && h.state().headless_document().is_none(), "{bad}");
    }
    assert_eq!(server.requests().len(), before, "an unreadable link asks LEFA nothing");
}

#[test]
fn signed_out_the_connect_dialog_opens_and_the_link_carries_on_once_connected() {
    let server = lefa();
    let Some(mut h) = app(&server) else { return };
    let url = link(&format!("project={P}&revision=3"));
    h.state_mut().headless_open_deep_link(&url);
    h.run_steps(2);
    assert!(h.state().headless_lefa_connecting(), "the Connect dialog opens");
    assert_eq!(h.state().headless_deep_link_stage(), "waiting for the account");
    assert_eq!(h.state().headless_deep_link_pending().as_deref(), Some(url.as_str()), "the link is remembered");
    assert_eq!(asked_for_project(&server), 0, "nothing is asked of LEFA before there is an account");

    h.state_mut().headless_lefa_submit_token("lefa_good");
    until(&mut h, "the dialog for the revision", |app| app.headless_remote_open().is_some());
    assert!(!h.state().headless_lefa_connecting());
    assert_eq!(h.state().headless_deep_link_stage(), "idle");
    // No copy here: the download dialog, for the revision the link names.
    let (number, recover, base, _) = h.state().headless_remote_open().unwrap();
    assert_eq!((number, recover, base), (3, false, LATEST));
    assert_eq!(asked_for_project(&server), 1);
    // Nothing downloaded until the person says so.
    assert!(server.requests().iter().all(|r| !r.target.ends_with("/source")));
}

#[test]
fn closing_the_connect_dialog_drops_the_link() {
    let server = lefa();
    let Some(mut h) = app(&server) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3")));
    h.run_steps(2);
    assert!(h.state().headless_lefa_connecting());
    h.state_mut().headless_lefa_close_connect();
    h.run_steps(3);
    assert_eq!(h.state().headless_deep_link_stage(), "idle");
    assert_eq!(h.state().headless_status(), "You are not connected to LEFA, so the link was not opened.");
    assert!(!h.state().headless_lefa_connecting(), "it does not ask again");
    assert_eq!(asked_for_project(&server), 0);
}

#[test]
fn a_newer_link_replaces_the_one_waiting_for_the_account() {
    let server = lefa();
    let Some(mut h) = app(&server) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=1")));
    h.run_steps(2);
    let second = link(&format!("project={P}&revision=2"));
    h.state_mut().headless_open_deep_link(&second);
    h.run_steps(2);
    assert_eq!(h.state().headless_deep_link_pending().as_deref(), Some(second.as_str()), "one is remembered, the newest");
    h.state_mut().headless_lefa_submit_token("lefa_good");
    until(&mut h, "the dialog", |app| app.headless_remote_open().is_some());
    assert_eq!(h.state().headless_remote_open().map(|o| o.0), Some(2));
    assert_eq!(asked_for_project(&server), 1, "only the newest was carried out");
}

#[test]
fn a_link_the_operating_system_handed_over_is_read_at_the_next_frame() {
    let server = lefa();
    let dir = Dir::new("inbox");
    let Some((mut h, _)) = app_signed_in(&server, &dir, None) else { return };
    let inbox = Inbox::new();
    h.state_mut().headless_link_inbox(inbox.clone());
    inbox.push(link(&format!("project={P}&revision=4")));
    until(&mut h, "the dialog", |app| app.headless_remote_open().is_some());
    assert_eq!(h.state().headless_remote_open().map(|o| o.0), Some(4));
}

// ---------------------------------------------------------------------------
// whose project it is
// ---------------------------------------------------------------------------

#[test]
fn another_accounts_project_is_not_opened_and_the_signed_in_handle_is_named() {
    let server = lefa();
    let dir = Dir::new("other");
    let Some((mut h, _)) = app_signed_in(&server, &dir, Some(3)) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={OTHER}&revision=1")));
    until(&mut h, "LEFA's answer", |app| app.headless_status().contains("did not open it"));
    assert_eq!(
        h.state().headless_status(),
        "That project is not on your LEFA account (@creator), so Litor did not open it. Connect as the account it belongs to, then open the link again."
    );
    h.run_steps(3);
    assert!(h.state().headless_document().is_none() && h.state().headless_remote_open().is_none());
    assert_eq!(h.state().headless_deep_link_stage(), "idle");
}

#[test]
fn a_revision_the_project_does_not_have_yet_is_not_opened() {
    let server = lefa();
    let dir = Dir::new("future");
    let Some((mut h, _)) = app_signed_in(&server, &dir, Some(3)) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=9")));
    until(&mut h, "LEFA's answer", |app| app.headless_status().contains("Nothing was opened"));
    assert_eq!(h.state().headless_status(), "Rover has no v9 on LEFA; the newest is v5. Nothing was opened.");
    assert!(h.state().headless_document().is_none() && h.state().headless_remote_open().is_none());
}

// ---------------------------------------------------------------------------
// a copy here
// ---------------------------------------------------------------------------

#[test]
fn a_copy_at_that_revision_is_opened_as_it_is() {
    let server = lefa();
    let dir = Dir::new("here");
    let Some((mut h, path)) = app_signed_in(&server, &dir, Some(3)) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3")));
    opened(&mut h, &path);
    assert!(h.state().headless_remote_open().is_none(), "nothing to download");
    assert!(server.requests().iter().all(|r| !r.target.ends_with("/source")));
    assert_eq!(h.state().headless_selection_len(), 0, "no part was named, nothing is selected");
    assert!(!h.state().headless_dirty());
}

#[test]
fn the_parts_a_link_names_are_selected_and_counted() {
    let server = lefa();
    let dir = Dir::new("select");
    let Some((mut h, path)) = app_signed_in(&server, &dir, Some(3)) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3001&color=4")));
    opened(&mut h, &path);
    assert_eq!(h.state().headless_selection_len(), 3, "the three red 3001, not the blue one");
    let status = h.state().headless_status().to_owned();
    assert!(status.starts_with("3 × 3001 · ") && status.ends_with(" selected"), "{status}");
    // Framed once the viewport has settled; the model stays as it was.
    h.run_steps(8);
    assert_eq!(h.state().headless_selection_len(), 3);
    assert!(!h.state().headless_dirty(), "selecting changes nothing in the model");
    // The camera is on the three, not on the whole row the model is.
    let boxes: Vec<_> = h.state().headless_part_ids().into_iter().filter_map(|id| h.state().headless_shown_box(id)).collect();
    let selected: Vec<_> = h.state().headless_selection().into_iter().filter_map(|id| h.state().headless_shown_box(id)).collect();
    let centre = |of: &[(glam::Vec3, glam::Vec3)]| {
        let min = of.iter().fold(glam::Vec3::splat(f32::MAX), |a, b| a.min(b.0));
        let max = of.iter().fold(glam::Vec3::splat(f32::MIN), |a, b| a.max(b.1));
        (min + max) / 2.0
    };
    let (looking, whole, three) = (h.state().headless_camera_target(), centre(&boxes), centre(&selected));
    assert!(looking.distance(three) < looking.distance(whole), "looking at {looking:?}: the three are at {three:?}, the whole model at {whole:?}");

    // Without a colour: every 3001. By BrickLink's number alone: the same.
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3001")));
    until(&mut h, "all of them selected", |app| app.headless_selection_len() == 4);
    assert!(h.state().headless_status().starts_with("4 × 3001 selected"), "{}", h.state().headless_status());
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&bl_part=3003&color=4")));
    until(&mut h, "the other part selected", |app| app.headless_selection_len() == 2);
    assert!(h.state().headless_status().starts_with("2 × 3003 · "), "{}", h.state().headless_status());
}

#[test]
fn a_part_the_version_does_not_have_is_said_plainly() {
    let server = lefa();
    let dir = Dir::new("none");
    let Some((mut h, path)) = app_signed_in(&server, &dir, Some(3)) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3001&color=4")));
    opened(&mut h, &path);
    assert_eq!(h.state().headless_selection_len(), 3);
    // Asked again with a part that is not in it: the selection is cleared and
    // the line says so.
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=9999")));
    until(&mut h, "the answer", |app| app.headless_status().starts_with("That version has no such part"));
    assert_eq!(h.state().headless_status(), "That version has no such part (9999).");
    assert_eq!(h.state().headless_selection_len(), 0);
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3003&color=14")));
    until(&mut h, "the answer", |app| app.headless_status().contains("(3003 ·"));
    assert!(h.state().headless_status().starts_with("That version has no such part (3003 · "), "{}", h.state().headless_status());
    assert_eq!(h.state().headless_selection_len(), 0);
}

#[test]
fn a_copy_at_another_revision_asks_and_my_file_opens_it_untouched() {
    let server = lefa();
    let dir = Dir::new("mine");
    let Some((mut h, path)) = app_signed_in(&server, &dir, Some(2)) else { return };
    let before = std::fs::read(&path).unwrap();
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3003")));
    until(&mut h, "the question", |app| app.headless_deep_link_stage() == "question");
    assert_eq!(h.state().headless_deep_link_question(), Some(("Rover".into(), 3, Some(2), LATEST)));
    assert!(h.state().headless_document().is_none(), "nothing opens until it is answered");

    h.state_mut().headless_deep_link_answer(Answer::MyFile);
    opened(&mut h, &path);
    assert!(h.state().headless_remote_open().is_none(), "my file is not downloaded over");
    assert_eq!(h.state().headless_selection_len(), 2, "the parts still get selected");
    assert_eq!(std::fs::read(&path).unwrap(), before, "and the file is as it was");
    assert!(server.requests().iter().all(|r| !r.target.ends_with("/source")));
}

#[test]
fn a_restore_is_a_new_file_linked_on_top_of_the_newest_revision() {
    let server = lefa();
    let dir = Dir::new("restore");
    let Some((mut h, path)) = app_signed_in(&server, &dir, Some(2)) else { return };
    let before = std::fs::read(&path).unwrap();
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3001&color=4")));
    until(&mut h, "the question", |app| app.headless_deep_link_stage() == "question");
    h.state_mut().headless_deep_link_answer(Answer::Restore);
    h.run_steps(2);

    // The download dialog for v3, a new file beside the others, on top of v5.
    let (number, recover, base, target) = h.state().headless_remote_open().expect("the dialog");
    assert_eq!((number, recover, base), (3, true, LATEST));
    assert_ne!(target, path, "never the file that is here");
    assert_eq!(target.file_name().and_then(|n| n.to_str()), Some("Rover (v3).litor"));
    assert!(h.state().headless_document().is_none(), "the person presses Download & open");

    h.state_mut().headless_remote_open_start();
    opened(&mut h, &target);
    assert_eq!(std::fs::read(&path).unwrap(), before, "my file is untouched");
    assert!(server.requests().iter().any(|r| r.target.ends_with(&format!("/projects/{P}/revisions/3/source"))), "the revision asked for was downloaded");
    // Linked on v5, with nothing synced: the next Sync uploads a new revision
    // instead of being refused as based on an old one.
    assert_eq!(h.state().headless_lefa_link_of_document(), Some((P.to_owned(), Some(LATEST), false)));
    let state = h.state().lefa_link_state();
    assert!(state.has_local_changes() && state != LinkState::Conflict, "{state:?}");
    assert_eq!(h.state().headless_selection_len(), 3, "the parts get selected in the restored file too");
    assert!(target.exists());
}

#[test]
fn cancelling_the_question_opens_nothing() {
    let server = lefa();
    let dir = Dir::new("cancel");
    let Some((mut h, _)) = app_signed_in(&server, &dir, Some(2)) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3")));
    until(&mut h, "the question", |app| app.headless_deep_link_stage() == "question");
    h.state_mut().headless_deep_link_answer(Answer::Cancel);
    h.run_steps(3);
    assert_eq!(h.state().headless_deep_link_stage(), "idle");
    assert_eq!(h.state().headless_status(), "Nothing was opened.");
    assert!(h.state().headless_document().is_none() && h.state().headless_remote_open().is_none());
}

// ---------------------------------------------------------------------------
// no copy here, and an open document
// ---------------------------------------------------------------------------

#[test]
fn with_no_copy_here_the_download_asks_and_what_is_downloaded_is_linked_and_selected() {
    let server = lefa();
    let dir = Dir::new("download");
    let Some((mut h, _)) = app_signed_in(&server, &dir, None) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=4&part=3003&color=4")));
    until(&mut h, "the dialog", |app| app.headless_remote_open().is_some());
    let (number, recover, base, target) = h.state().headless_remote_open().unwrap();
    assert_eq!((number, recover, base), (4, false, LATEST));
    assert!(h.state().headless_document().is_none(), "it asks first");

    h.state_mut().headless_remote_open_start();
    opened(&mut h, &target);
    // A plain download: linked at the revision that was fetched, and as synced.
    assert_eq!(h.state().headless_lefa_link_of_document(), Some((P.to_owned(), Some(4), true)));
    assert_eq!(h.state().headless_selection_len(), 2);
    assert!(h.state().headless_status().starts_with("2 × 3003 · "), "{}", h.state().headless_status());
}

#[test]
fn unsaved_edits_are_asked_about_before_a_link_opens_anything() {
    let server = lefa();
    let dir = Dir::new("guard");
    let Some((mut h, path)) = app_signed_in(&server, &dir, Some(3)) else { return };
    // A model open, with an edit not saved.
    h.state_mut().headless_load_sample();
    h.run_steps(2);
    h.state_mut().headless_select_part(0);
    h.state_mut().headless_command(litor_desktop::app::command::Command::Delete);
    h.run_steps(2);
    assert!(h.state().headless_dirty(), "the setup is an edit that is not saved");

    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3001")));
    until(&mut h, "the question about the edits", |app| app.headless_confirm().is_some());
    assert_eq!(h.state().headless_confirm().as_deref(), Some("open another project"));
    h.run_steps(4);
    assert!(h.state().headless_document().as_deref() != Some(path.as_path()), "nothing was opened over the edits");
    assert!(h.state().headless_dirty(), "and they are still there");
}

#[test]
fn a_document_already_open_is_not_opened_again_only_its_parts_are_selected() {
    let server = lefa();
    let dir = Dir::new("same");
    let Some((mut h, path)) = app_signed_in(&server, &dir, Some(3)) else { return };
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3")));
    opened(&mut h, &path);
    assert_eq!(h.state().headless_selection_len(), 0);
    h.state_mut().headless_open_deep_link(&link(&format!("project={P}&revision=3&part=3003")));
    until(&mut h, "selected", |app| app.headless_selection_len() == 2);
    assert!(h.state().headless_confirm().is_none() && !h.state().headless_dirty());
    assert_eq!(h.state().headless_document().as_deref(), Some(path.as_path()));
}
