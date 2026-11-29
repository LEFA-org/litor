//! Litor against a real LEFA, end to end: the same machines a real run
//! drives (`SyncRun`, `PublishRun`, `keep_both`), against a server that
//! converts, stores and notifies for real. Not part of the suite: it needs
//! a LEFA, writes to it, and takes a minute.
//!
//! ```sh
//! LEFA_E2E_URL=http://localhost:3000 LEFA_E2E_TOKEN=lefa_… \
//! LEFA_E2E_COMMENTER=samples@lefa.local:lefa-demo-1 \
//!   cargo test -p litor-desktop --test lefa_e2e -- --ignored --nocapture
//! ```
//!
//! How to run a local LEFA and mint the token: `docs/lefa-e2e.md`.
//!
//! What it does, in order, as the token's account: makes a project
//! ("E2E Litor <date>"), first sync, publish, a comment pinned to a part (by
//! the commenter, through LEFA's own web action — the Litor API has no
//! route to write one), read feedback, reply, resolve, a second sync (the
//! public version stays), a conflict on a stale base, keep both, a forced
//! upload, publish it, photos, the instructions PDF, a Wanted list, and the
//! source downloaded back byte for byte. Without `LEFA_E2E_COMMENTER` the
//! comment, reply and resolve are skipped and it says so.
//!
//! LEFA has no route to delete a project, so what it makes stays: one
//! project per run, named "E2E Litor …", owned by the token's account.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use litor_build::project::{content_hash, to_json};
use litor_desktop::app::lefa::feedback::wanted;
use litor_desktop::app::lefa::sync::{self, Created, PublishEnd, PublishPlan, PublishRun, SyncEnd, SyncPlan, SyncRun};
use litor_lefa::{
    Client, FeedbackStatus, Jobs, LefaLink, LinkState, Local, MediaFile, MediaTarget, ProjectStatus, Visibility, WantedRequest,
};
use litor_model::{Model, Orientation, PartId, PartInstance, Pos, Rotation, StepId};

/// How long one conversion may take on a development LEFA.
const CONVERT: Duration = Duration::from_secs(240);

fn env() -> Option<(String, String)> {
    let url = std::env::var("LEFA_E2E_URL").ok().filter(|v| !v.trim().is_empty())?;
    let token = std::env::var("LEFA_E2E_TOKEN").ok().filter(|v| !v.trim().is_empty())?;
    Some((url.trim().trim_end_matches('/').to_owned(), token.trim().to_owned()))
}

/// A model of `n` 2 x 4 bricks in a row, in a colour each.
fn bricks(n: usize) -> Model {
    let mut m = Model::new();
    for i in 0..n {
        let id = m.allocate_id();
        let color = [4u16, 14, 1, 2, 15][i % 5];
        m.insert(PartInstance::on_grid(id, PartId(0), color, Pos::from_cells(i as i32 * 5, 0, 0), Orientation::from_yaw(Rotation::Deg0), StepId::FIRST));
    }
    m
}

/// Save `model` to `path` as a project, linked by `link`, the way a save
/// does: the content first, the link written in beside it.
fn save(path: &Path, model: &Model, name: &str, link: Option<&LefaLink>) -> String {
    let text = to_json(model, name, |_| "3001".into());
    let text = sync::with_link(&text, link).expect("a project is JSON");
    std::fs::write(path, &text).unwrap();
    text
}

fn plan(link: &LefaLink, path: &Path, label: &str, base: Option<u32>, force: bool) -> SyncPlan {
    SyncPlan {
        project_id: link.project_id.clone(),
        path: path.to_path_buf(),
        name: "E2E".into(),
        label: Some(label.into()),
        base,
        force,
        local: None,
        expect: None,
        auto: false,
        unsure: Vec::new(),
    }
}

/// Polled each "frame" as `share.rs` does, until it ends.
fn sync_to_end(plan: SyncPlan, client: &Client, jobs: &Jobs) -> SyncEnd {
    let mut run = SyncRun::start(plan, client, jobs);
    let start = Instant::now();
    loop {
        if let Some(end) = run.poll(client, jobs) {
            return end;
        }
        assert!(start.elapsed() < CONVERT, "the sync did not end: {:?}", run.steps());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn publish_to_end(project: &str, revision: u32, client: &Client, jobs: &Jobs) -> litor_lefa::Project {
    let plan = PublishPlan {
        project_id: project.to_owned(),
        revision: Some(revision),
        visibility: Visibility::Public,
        note: Some(format!("E2E v{revision}")),
        title: None,
        photos: false,
        manual: false,
    };
    let mut run = PublishRun::start(plan, client, jobs);
    let start = Instant::now();
    loop {
        if let Some(end) = run.poll(client, jobs) {
            match end {
                PublishEnd::Done(project) => return *project,
                PublishEnd::Failed(e) => panic!("publish v{revision}: {e}"),
            }
        }
        assert!(start.elapsed() < CONVERT, "the publish did not end");
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn ready(end: SyncEnd, what: &str) -> (u32, Option<String>, u64) {
    match end {
        SyncEnd::Ready { number, taken, .. } => (number, taken.hash, taken.at),
        other => panic!("{what}: {other:?}"),
    }
}

/// A small PNG, as a shot would be.
fn png() -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 8, 8);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        let pixels: Vec<u8> = (0..64).flat_map(|i| [200, (i * 4) as u8, 40, 255]).collect();
        writer.write_image_data(&pixels).unwrap();
    }
    out
}

/// A comment pinned to `part` on revision `revision_id`, written by the
/// commenter through LEFA's web action, as a visitor to the project's page
/// would. Returns its number.
fn comment_as(base: &str, commenter: &str, project: &str, revision_id: &str, part: u64) -> u32 {
    let (email, password) = commenter.split_once(':').expect("LEFA_E2E_COMMENTER is email:password");
    let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).build());
    // Sign in: `auth.login(state, form)`, its form as part 0.
    let (content_type, body) = litor_lefa::multipart::Multipart::new()
        .text("__args", r#"{"json":[null,{"__form":0}]}"#)
        .text("__0:email", email)
        .text("__0:password", password)
        .finish();
    let response = agent
        .post(&format!("{base}/api/rpc/auth/login"))
        .header("x-lefa-rpc", "1")
        .header("Content-Type", &content_type)
        .send(&body[..])
        .expect("sign in as the commenter");
    let cookie = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find(|v| v.starts_with("lefa_session="))
        .and_then(|v| v.split(';').next())
        .expect("a session: is LEFA_E2E_COMMENTER right?")
        .to_owned();
    let args = serde_json::json!({ "json": [{
        "target": { "kind": "project", "id": project },
        "revisionId": revision_id,
        "body": "E2E: this brick looks loose",
        "partId": part.to_string(),
        "localPoint": [0.0, 9.6, 0.0],
        "localNormal": [0.0, 1.0, 0.0],
        "camera": { "position": [0.0, 60.0, 200.0], "target": [0.0, 0.0, 0.0], "fov": 40.0 },
        "pose": null
    }] });
    let mut response = agent
        .post(&format!("{base}/api/rpc/annotations/addAnnotation"))
        .header("x-lefa-rpc", "1")
        .header("Cookie", &cookie)
        .header("Content-Type", "application/json")
        .send(args.to_string().as_bytes())
        .expect("write the comment");
    let answer: serde_json::Value = serde_json::from_slice(&response.body_mut().read_to_vec().unwrap()).unwrap();
    let data = answer.pointer("/json/data").cloned().unwrap_or(answer.clone());
    // Signed out again: the run leaves no session behind.
    let _ = agent
        .post(&format!("{base}/api/rpc/auth/logout"))
        .header("x-lefa-rpc", "1")
        .header("Cookie", &cookie)
        .send(&br#"{"json":[]}"#[..]);
    assert_eq!(data.get("ok").and_then(|v| v.as_bool()), Some(true), "addAnnotation: {answer}");
    data.get("number").and_then(|n| n.as_u64()).expect("a pin number") as u32
}

struct Temp(PathBuf);

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
#[ignore = "talks to a real LEFA and writes to it; set LEFA_E2E_URL and LEFA_E2E_TOKEN and run with --ignored"]
fn a_project_goes_round_trip_through_a_real_lefa() {
    let Some((url, token)) = env() else {
        eprintln!("skipped: set LEFA_E2E_URL and LEFA_E2E_TOKEN (see docs/lefa-e2e.md)");
        return;
    };
    let commenter = std::env::var("LEFA_E2E_COMMENTER").ok().filter(|v| v.contains(':'));
    let client = Client::new(&url, Some(token));
    let jobs = Jobs::new();
    let step = |what: &str| eprintln!("e2e · {what}");

    let me = client.me().expect("GET /me: is the token right?");
    step(&format!("signed in as @{} ({})", me.user.handle, me.user.id));

    let dir = Temp(std::env::temp_dir().join(format!("litor-e2e-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();
    let stamp = sync::stamp(sync::now());
    let title = format!("E2E Litor {stamp}");
    let doc = dir.0.join(format!("{title}.litor"));

    // -- a new project, linked as this account -----------------------------
    let project = match sync::create_project(&client, &title, None).expect("POST /projects") {
        Created::Made(p) | Created::Found(p) => *p,
        Created::Unsure => panic!("a first try cannot be unsure"),
    };
    assert_eq!(project.status, ProjectStatus::Draft, "a new project is a private draft");
    step(&format!("made {} ({})", project.title, project.id));
    let mut link = LefaLink::new(&url, &project.id).owned_by(&me.user.id, &me.user.handle);
    let one = bricks(2);
    save(&doc, &one, &title, Some(&link));

    // -- the first sync ------------------------------------------------------
    let (v1, hash, at) = ready(sync_to_end(plan(&link, &doc, "First", None, false), &client, &jobs), "first sync");
    assert_eq!(v1, 1);
    link = sync::after_sync(&link, v1, hash.clone(), at);
    sync::write_link(&doc, Some(&link)).unwrap();
    let saved = std::fs::read_to_string(&doc).unwrap();
    assert_eq!(content_hash(&saved), hash, "writing the link is not a change");
    let state = LinkState::derive(Some(&link), Local { hash: hash.as_deref(), unsaved: false }, Some(v1));
    assert_eq!(state.for_account(Some(&link), Some(&me.user.id)), LinkState::Synced);
    assert_eq!(state.for_account(Some(&link), Some("someone-else")), LinkState::OtherAccount);
    let p = client.project(&project.id).unwrap();
    assert_ne!(p.status, ProjectStatus::Published, "a sync publishes nothing");
    step("synced v1, private");

    // -- publish -------------------------------------------------------------
    let p = publish_to_end(&project.id, v1, &client, &jobs);
    assert_eq!((p.status, p.current_revision), (ProjectStatus::Published, Some(v1)));
    step("published v1");

    // -- feedback: a comment, read, replied to, resolved -------------------
    match &commenter {
        Some(commenter) => {
            let revisions = client.revisions(&project.id).unwrap();
            let r1 = revisions.iter().find(|r| r.number == v1).expect("v1 is listed");
            let part = one.iter().next().unwrap().id.0;
            let number = comment_as(&url, commenter, &project.id, &r1.id, part);
            let rows = client.feedback(&project.id, None).unwrap();
            let row = rows.iter().find(|f| f.number == number).expect("the comment is read back");
            assert_eq!(row.part, Some(part), "pinned to the part by its stable id");
            assert_eq!((row.revision, row.status), (v1, FeedbackStatus::Open));
            let reply = client.reply(&project.id, &row.comment_id, "E2E: fixed in the next revision").unwrap();
            assert_eq!(reply.body, "E2E: fixed in the next revision");
            let resolved = client.set_feedback_status(&project.id, &row.comment_id, FeedbackStatus::Resolved).unwrap();
            assert_eq!(resolved.status, FeedbackStatus::Resolved);
            let again = client.feedback(&project.id, None).unwrap();
            let row = again.iter().find(|f| f.number == number).unwrap();
            assert_eq!(row.status, FeedbackStatus::Resolved);
            assert!(row.replies.iter().any(|r| r.body.starts_with("E2E: fixed")), "the reply is on it");
            step(&format!("comment #{number}: read, replied to, resolved"));
        }
        None => step("skipped the comment, reply and resolve: set LEFA_E2E_COMMENTER=email:password"),
    }

    // -- a second sync: the public version stays ---------------------------
    let two = bricks(3);
    save(&doc, &two, &title, Some(&link));
    let (v2, hash, at) = ready(sync_to_end(plan(&link, &doc, "Second", link.base_revision, false), &client, &jobs), "second sync");
    assert_eq!(v2, 2);
    link = sync::after_sync(&link, v2, hash, at);
    let p = client.project(&project.id).unwrap();
    assert_eq!((p.status, p.current_revision), (ProjectStatus::Published, Some(v1)), "Sync never changes what others see");
    assert_eq!(p.latest_revision.map(|r| r.number), Some(v2));
    step("synced v2; v1 is still the public one");

    // -- a conflict: this copy still thinks v1 is the newest ----------------
    let stale = LefaLink { base_revision: Some(v1), ..link.clone() };
    let three = bricks(4);
    save(&doc, &three, &title, Some(&stale));
    let end = sync_to_end(plan(&stale, &doc, "Stale", Some(v1), false), &client, &jobs);
    let SyncEnd::Conflict(latest) = end else { panic!("a stale base is a conflict: {end:?}") };
    assert_eq!(latest.number, v2);
    assert_eq!(client.revisions(&project.id).unwrap().len(), 2, "nothing was stored");
    step("a stale base came back 409 with v2, nothing stored");

    // Keep both: LEFA's v2 beside this one, unlinked.
    let kept = sync::keep_both(&client, &project.id, v2, &doc).unwrap();
    let kept_text = std::fs::read_to_string(&kept).unwrap();
    assert!(!kept_text.contains("\"lefa\""), "the copy is not linked");
    assert_eq!(content_hash(&kept_text), content_hash(&to_json(&two, &title, |_| "3001".into())), "it is v2 as uploaded");
    step(&format!("kept both: {}", kept.file_name().unwrap().to_string_lossy()));

    // Force: this copy goes up anyway, as v3.
    let (v3, hash, at) = ready(sync_to_end(plan(&stale, &doc, "Forced", Some(v1), true), &client, &jobs), "forced sync");
    assert_eq!(v3, 3);
    link = sync::after_sync(&stale, v3, hash, at);
    sync::write_link(&doc, Some(&link)).unwrap();
    let p = publish_to_end(&project.id, v3, &client, &jobs);
    assert_eq!(p.current_revision, Some(v3));
    step("forced v3 over v2 and published it");

    // -- photos, the manual, the parts ---------------------------------------
    let media = client.upload_media(&project.id, &[MediaFile::new("E2E shot.png", png())], MediaTarget::Gallery).unwrap();
    assert_eq!(media.media.len(), 1);
    let pdf = b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n".to_vec();
    let manual = client.put_instructions(&project.id, &pdf).unwrap();
    assert!(manual.bytes == 0 || manual.bytes == pdf.len() as u64, "{manual:?}");
    let lines = wanted::lines(three.iter().map(|p| ("3001.dat", p.color)));
    let request = WantedRequest { name: Some(format!("{title} — parts")), revision: Some(v3), lines };
    let list = client.create_wanted(&project.id, &request).unwrap();
    assert!(list.url.starts_with("/library/wanted/"), "{}", list.url);
    step("a photo, the instructions PDF and a Wanted list");

    // -- the source, back as it went ------------------------------------------
    let (name, bytes) = client.download_source(&project.id, v3).unwrap();
    assert!(name.ends_with(".litor"), "{name}");
    let sent = to_json(&three, &title, |_| "3001".into());
    let back = String::from_utf8(bytes).unwrap();
    assert_eq!(content_hash(&back), content_hash(&sent), "v3's source is what was uploaded");
    step(&format!("downloaded v3's source as {name}"));
    eprintln!("e2e · done: {}", client.absolute(&project.url));
}
