//! Litor and LEFA's web, both ways, against a real LEFA (LEFA's checklist
//! E2E-04, 07, 08 and 09). Where `lefa_e2e.rs` drives Litor's own machines
//! from a token someone made, this starts where a person starts:
//!
//! - **E2E-04** signs in the way the app does (`SignIn`: a loopback listener,
//!   the connect page in a browser, the PKCE code exchanged), makes a private
//!   project, syncs a `.litor`, publishes it, and has the web show it in 3D.
//! - **E2E-07** downloads the source back and opens it: every
//!   `PartInstanceId` (including ones past 2^53 and 2^63), every step and the
//!   allocator come back as they went, and LEFA's converted `parts.json`
//!   carries the same ids, so a pin on the web and a part in Litor are one.
//! - **E2E-08** pins three parts on the web, reads them in Litor by part,
//!   replies and resolves (the web shows it), then moves one part, deletes
//!   another and republishes: the pin impact said so beforehand, the pins on
//!   those parts need review afterwards, and one is re-attached from Litor.
//! - **E2E-09** a photo-only project (photos and a comment already on it)
//!   gets a Litor model: the photos and the comment stay, and a render goes
//!   up as a draft post and the manual as a PDF.
//!
//! The browser half is LEFA's: `pnpm litor:roundtrip` in the LEFA repository
//! boots an isolated LEFA, runs this, and answers its `@` lines in a real
//! browser (`e2e/litor-roundtrip.mjs`). By hand:
//!
//! ```sh
//! LEFA_RT_URL=http://localhost:3000 LEFA_RT_OWNER=mira@lefa.local:lefa-demo-1 \
//! LEFA_RT_COMMENTER=samples@lefa.local:lefa-demo-1 \
//!   cargo test -p litor-desktop --test lefa_roundtrip -- --ignored --nocapture
//! ```
//!
//! then open the URL it prints after `@open` while signed in as the owner,
//! and press Connect. Without `LEFA_RT_ACK_DIR` it does not wait for the web
//! checks; it prints them for a person to look at.

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use litor_build::project::{content_hash, from_json, to_json};
use litor_desktop::app::lefa::sync::{self, Created, PublishEnd, PublishPlan, PublishRun, SyncEnd, SyncPlan, SyncRun};
use litor_lefa::{Client, FeedbackStatus, Jobs, LefaLink, LocalPart, MediaFile, MediaTarget, PinOutcome, ProjectStatus, SignIn, Visibility};
use litor_model::{GridSize, Model, Orientation, PartId, PartInstance, PartInstanceId, Pos, Rotation, StepId};

const CONVERT: Duration = Duration::from_secs(240);
const BRICK: GridSize = GridSize::new(4, 3, 2);

fn var(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|v| v.trim().to_owned()).filter(|v| !v.is_empty())
}

fn step(what: &str) {
    eprintln!("roundtrip · {what}");
}

/// Ask the browser half for something and wait until it says it is done
/// (`<ack dir>/<id>.ok`, or `.fail` with the reason). Printed on stdout.
fn web(id: &str, what: &str) {
    println!("@web {id} {what}");
    let Some(dir) = var("LEFA_RT_ACK_DIR") else {
        step(&format!("check on the web yourself: {what}"));
        return;
    };
    let start = Instant::now();
    loop {
        let ok = Path::new(&dir).join(format!("{id}.ok"));
        let fail = Path::new(&dir).join(format!("{id}.fail"));
        if ok.exists() {
            return;
        }
        if fail.exists() {
            panic!("the web check {id} failed: {}", std::fs::read_to_string(fail).unwrap_or_default());
        }
        assert!(start.elapsed() < Duration::from_secs(120), "no answer from the browser for {id}");
        std::thread::sleep(Duration::from_millis(200));
    }
}

/// A model with ids that are not 0..n (some past 2^53 and 2^63) and two steps.
fn model() -> (Model, [PartInstanceId; 5]) {
    let mut m = Model::new();
    let roof = m.add_step("Roof");
    let ids = [3, 40, (1u64 << 53) + 1, (1u64 << 63) + 7, 9].map(PartInstanceId);
    for (i, id) in ids.iter().enumerate() {
        let color = [4u16, 14, 1, 2, 15][i];
        let step = if i < 3 { StepId::FIRST } else { roof };
        m.insert(PartInstance::on_grid(*id, PartId(0), color, Pos::from_cells(i as i32 * 5, 0, 0), Orientation::from_yaw(Rotation::Deg0), step));
    }
    m.set_next_instance_id((1u64 << 63) + 8);
    (m, ids)
}

fn save(path: &Path, model: &Model, name: &str, link: &LefaLink) -> String {
    let text = sync::with_link(&to_json(model, name, |_| "3001".into()), Some(link)).expect("a project is JSON");
    std::fs::write(path, &text).unwrap();
    text
}

fn sync_to_end(link: &LefaLink, path: &Path, base: Option<u32>, client: &Client, jobs: &Jobs) -> u32 {
    let plan = SyncPlan {
        project_id: link.project_id.clone(),
        path: path.to_path_buf(),
        name: "Round trip".into(),
        label: None,
        base,
        force: false,
        local: None,
        expect: None,
        auto: false,
        unsure: Vec::new(),
    };
    let mut run = SyncRun::start(plan, client, jobs);
    let start = Instant::now();
    loop {
        if let Some(end) = run.poll(client, jobs) {
            match end {
                SyncEnd::Ready { number, .. } => return number,
                other => panic!("sync: {other:?}"),
            }
        }
        assert!(start.elapsed() < CONVERT, "the sync did not end: {:?}", run.steps());
        std::thread::sleep(Duration::from_millis(50));
    }
}

fn publish_to_end(project: &str, revision: u32, client: &Client, jobs: &Jobs) -> litor_lefa::Project {
    let plan = PublishPlan { project_id: project.to_owned(), revision: Some(revision), visibility: Visibility::Public, note: None, title: None, photos: false, manual: false };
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

// -- the web, for what the Litor API does not do -----------------------------

struct Web {
    base: String,
    agent: ureq::Agent,
    cookie: String,
}

impl Web {
    fn sign_in(base: &str, who: &str) -> Self {
        let (email, password) = who.split_once(':').expect("email:password");
        let agent = ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).build());
        let (content_type, body) = litor_lefa::multipart::Multipart::new()
            .text("__args", r#"{"json":[null,{"__form":0}]}"#)
            .text("__0:email", email)
            .text("__0:password", password)
            .finish();
        let response = agent.post(&format!("{base}/api/rpc/auth/login")).header("x-lefa-rpc", "1").header("Content-Type", &content_type).send(&body[..]).unwrap();
        let cookie = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .find(|v| v.starts_with("lefa_session="))
            .and_then(|v| v.split(';').next())
            .unwrap_or_else(|| panic!("signed in as {email}"))
            .to_owned();
        Self { base: base.to_owned(), agent, cookie }
    }

    fn rpc(&self, action: &str, args: serde_json::Value) -> serde_json::Value {
        let mut r = self
            .agent
            .post(&format!("{}/api/rpc/{action}", self.base))
            .header("x-lefa-rpc", "1")
            .header("Cookie", &self.cookie)
            .header("Content-Type", "application/json")
            .send(serde_json::json!({ "json": args }).to_string().as_bytes())
            .unwrap();
        let answer: serde_json::Value = serde_json::from_slice(&r.body_mut().read_to_vec().unwrap()).unwrap();
        answer.pointer("/json/data").cloned().unwrap_or(answer)
    }

    /// A comment pinned to `part`, as a visitor to the project's page writes one.
    fn pin(&self, project: &str, revision_id: &str, part: u64, body: &str) -> u32 {
        let data = self.rpc("annotations/addAnnotation", serde_json::json!([{
            "target": { "kind": "project", "id": project }, "revisionId": revision_id, "body": body,
            "partId": part.to_string(), "localPoint": [0.0, 9.6, 0.0], "localNormal": [0.0, 1.0, 0.0],
            "camera": { "position": [0.0, 60.0, 200.0], "target": [0.0, 0.0, 0.0], "fov": 40.0 }, "pose": null
        }]));
        assert_eq!(data.get("ok").and_then(|v| v.as_bool()), Some(true), "addAnnotation: {data}");
        data["number"].as_u64().expect("a pin number") as u32
    }

    /// The converted `parts.json` of a revision, as the web's viewer reads it.
    fn parts_json(&self, revision_id: &str) -> serde_json::Value {
        let mut r = self.agent.get(&format!("{}/api/revisions/{revision_id}/parts.json", self.base)).header("Cookie", &self.cookie).call().unwrap();
        assert_eq!(r.status().as_u16(), 200, "parts.json of {revision_id}");
        serde_json::from_slice(&r.body_mut().read_to_vec().unwrap()).unwrap()
    }
}

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn png(shade: u8) -> Vec<u8> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, 4, 4);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().unwrap();
        writer.write_image_data(&[shade; 64]).unwrap();
    }
    out
}

#[test]
#[ignore = "talks to a real LEFA and a browser; run through `pnpm litor:roundtrip` in LEFA, or see the top of this file"]
fn litor_and_the_web_both_ways() {
    let (Some(url), Some(owner), Some(commenter)) = (var("LEFA_RT_URL"), var("LEFA_RT_OWNER"), var("LEFA_RT_COMMENTER")) else {
        eprintln!("skipped: set LEFA_RT_URL, LEFA_RT_OWNER and LEFA_RT_COMMENTER (email:password)");
        return;
    };
    let url = url.trim_end_matches('/').to_owned();
    let jobs = Jobs::new();
    let dir = Temp(std::env::temp_dir().join(format!("litor-roundtrip-{}", std::process::id())));
    std::fs::create_dir_all(&dir.0).unwrap();

    // -- E2E-04: sign in as the app does ------------------------------------
    let anonymous = Client::new(&url, None);
    let signin = SignIn::start(&anonymous, "Round trip", Duration::from_secs(120)).expect("listen for the sign-in");
    println!("@open {}", signin.url());
    let token = signin.wait().expect("the browser connected Litor");
    let client = Client::new(&url, Some(token));
    let me = client.me().expect("the new token works");
    assert_eq!(me.token.name, "Litor on Round trip");
    step(&format!("signed in through the browser as {} ({})", me.user.display_name, me.user.id));

    let stamp = sync::stamp(sync::now());
    let title = format!("Round trip {stamp}");
    let project = match sync::create_project(&client, &title, None).expect("POST /projects") {
        Created::Made(p) | Created::Found(p) => *p,
        Created::Unsure => panic!("a first try cannot be unsure"),
    };
    assert_eq!(project.status, ProjectStatus::Draft);
    let mut link = LefaLink::new(&url, &project.id).owned_by(&me.user.id, &me.user.handle);
    let doc = dir.0.join(format!("{title}.litor"));
    let (mut m, ids) = model();
    let sent = save(&doc, &m, &title, &link);
    let v1 = sync_to_end(&link, &doc, None, &client, &jobs);
    link = sync::after_sync(&link, v1, content_hash(&sent), 0);
    assert_ne!(client.project(&project.id).unwrap().status, ProjectStatus::Published, "a sync publishes nothing");
    let p = publish_to_end(&project.id, v1, &client, &jobs);
    assert_eq!((p.status, p.current_revision), (ProjectStatus::Published, Some(v1)));
    step("private project, synced v1, published");
    web("view-v1", &format!("view {} 3D model v{v1}", project.url));

    // -- E2E-07: the source comes back, and opens with its ids --------------
    let (name, bytes) = client.download_source(&project.id, v1).unwrap();
    assert!(name.ends_with(".litor"), "{name}");
    let back = String::from_utf8(bytes).unwrap();
    assert_eq!(content_hash(&back), content_hash(&sent), "the source is what was uploaded");
    let (opened, _) = from_json(&back, |_| Some(PartId(0)), |_| BRICK.extent()).expect("it opens");
    let sorted = |m: &Model| {
        let mut v: Vec<(u64, StepId)> = m.iter().map(|i| (i.id.0, i.step)).collect();
        v.sort_unstable();
        v
    };
    assert_eq!(sorted(&opened), sorted(&m), "every id and step came back");
    assert_eq!(opened.steps().len(), m.steps().len());
    assert_eq!(opened.next_instance_id(), m.next_instance_id(), "and the allocator, so no id is handed out twice");
    let owner_web = Web::sign_in(&url, &owner);
    let revisions = client.revisions(&project.id).unwrap();
    let r1 = revisions.iter().find(|r| r.number == v1).unwrap().clone();
    let converted: Vec<u64> = owner_web.parts_json(&r1.id)["instances"].as_array().unwrap().iter().map(|i| i["id"].as_str().unwrap().parse().unwrap()).collect();
    let mut expected: Vec<u64> = ids.iter().map(|i| i.0).collect();
    expected.sort_unstable();
    let mut got = converted.clone();
    got.sort_unstable();
    assert_eq!(got, expected, "LEFA's parts.json carries Litor's ids, past 2^63 too");
    step("downloaded v1: ids, steps and allocator intact; parts.json has the same ids");

    // -- E2E-08: pins on the web, answered in Litor, then a new version ------
    let visitor = Web::sign_in(&url, &commenter);
    let (keep, mover, gone) = (ids[0].0, ids[1].0, ids[3].0);
    let n_keep = visitor.pin(&project.id, &r1.id, keep, "Round trip: is this brick glued?");
    let n_move = visitor.pin(&project.id, &r1.id, mover, "Round trip: this one sticks out");
    let n_gone = visitor.pin(&project.id, &r1.id, gone, "Round trip: roof tile is loose");
    let rows = client.feedback(&project.id, None).unwrap();
    for (n, part) in [(n_keep, keep), (n_move, mover), (n_gone, gone)] {
        let row = rows.iter().find(|f| f.number == n).expect("the pin is read in Litor");
        assert_eq!((row.part, row.revision, row.status), (Some(part), v1, FeedbackStatus::Open), "pinned to the same part id");
    }
    let keep_row = rows.iter().find(|f| f.number == n_keep).unwrap().clone();
    client.reply(&project.id, &keep_row.comment_id, "Round trip: no glue, it clicks").unwrap();
    step("three pins read in Litor by part; replied to one");
    web("reply", "pick /studio/feedback Round trip: is this brick glued? | Round trip: no glue, it clicks");

    // Move one part, delete another: what would publishing do?
    let moved = m.remove(PartInstanceId(mover)).unwrap();
    m.insert(PartInstance::on_grid(moved.id, moved.part, moved.color, Pos::from_cells(5, 0, 6), Orientation::from_yaw(Rotation::Deg0), moved.step));
    m.remove(PartInstanceId(gone));
    let locals: Vec<LocalPart> = litor_lefa::local_parts(&m, |_| "3001".into());
    let impact = client.pin_impact_local(&project.id, &locals).unwrap();
    let outcome = |n: u32| impact.pins.iter().find(|p| p.number == n).map(|p| p.outcome);
    assert_eq!((outcome(n_keep), outcome(n_move), outcome(n_gone)), (Some(PinOutcome::Stay), Some(PinOutcome::Move), Some(PinOutcome::Orphaned)), "{impact:?}");
    let text = save(&doc, &m, &title, &link);
    let v2 = sync_to_end(&link, &doc, Some(v1), &client, &jobs);
    link = sync::after_sync(&link, v2, content_hash(&text), 0);
    let impact = client.pin_impact(&project.id, v2).unwrap();
    assert_eq!((impact.stay, impact.moves, impact.orphaned), (1, 1, 1), "the uploaded v2 says the same: {impact:?}");
    publish_to_end(&project.id, v2, &client, &jobs);
    let rows = client.feedback(&project.id, None).unwrap();
    let status = |n: u32| rows.iter().find(|f| f.number == n).map(|f| (f.status, f.revision));
    assert_eq!(status(n_keep), Some((FeedbackStatus::Open, v2)), "an unchanged part's pin goes along");
    assert_eq!(status(n_move), Some((FeedbackStatus::NeedsReview, v2)));
    assert_eq!(status(n_gone), Some((FeedbackStatus::NeedsReview, v2)));
    step("moved one part and deleted another, published v2: two pins need review, as the impact said");
    web("review", "pick /studio/feedback Needs review | Round trip: this one sticks out");

    // Re-attach the orphaned pin from Litor, and resolve the first.
    let gone_row = rows.iter().find(|f| f.number == n_gone).unwrap().clone();
    let f = client.reattach_feedback_at(&project.id, &gone_row.comment_id, ids[4].0, [0.0, 9.6, 0.0], Some([0.0, 1.0, 0.0])).unwrap();
    assert_eq!((f.status, f.part), (FeedbackStatus::Open, Some(ids[4].0)));
    let f = client.set_feedback_status(&project.id, &keep_row.comment_id, FeedbackStatus::Resolved).unwrap();
    assert_eq!(f.status, FeedbackStatus::Resolved);
    step("re-attached the orphaned pin to another part and resolved the first");
    web("resolved", "pick /studio/feedback Resolved | Round trip: is this brick glued?");
    let _ = link;

    // -- E2E-09: a project with photos and a comment gets a model -----------
    let photos = match sync::create_project(&client, &format!("Photos first {stamp}"), None).unwrap() {
        Created::Made(p) | Created::Found(p) => *p,
        Created::Unsure => panic!("a first try cannot be unsure"),
    };
    client.upload_media(&photos.id, &[MediaFile::new("a.png", png(40)), MediaFile::new("b.png", png(90))], MediaTarget::Gallery).unwrap();
    let before = client.project(&photos.id).unwrap();
    assert_eq!((before.has_model, before.photo_count), (false, 2), "a photo-only project");
    let said = owner_web.rpc("comments/addComment", serde_json::json!(["project", photos.id, "Round trip: started with photos"]));
    assert!(said.get("error").is_none(), "{said}");
    let link2 = LefaLink::new(&url, &photos.id).owned_by(&me.user.id, &me.user.handle);
    let doc2 = dir.0.join("photos.litor");
    let (m2, _) = model();
    save(&doc2, &m2, "Photos first", &link2);
    let v = sync_to_end(&link2, &doc2, None, &client, &jobs);
    let after = client.project(&photos.id).unwrap();
    assert_eq!((after.has_model, after.photo_count, after.latest_revision.map(|r| r.number)), (true, 2, Some(v)), "the model joins, the photos stay");
    let render = client.upload_media(&photos.id, &[MediaFile::new("render.png", png(200))], MediaTarget::PostDraft).unwrap();
    assert!(render.post.is_some(), "a render goes up as a draft post");
    let pdf = b"%PDF-1.4\n1 0 obj << /Type /Catalog >> endobj\ntrailer << /Root 1 0 R >>\n%%EOF\n".to_vec();
    client.put_instructions(&photos.id, &pdf).unwrap();
    assert_eq!(client.project(&photos.id).unwrap().photo_count, 2, "the draft post's render is not in the gallery");
    step("a photo-only project got a model: photos and comment kept, a render as a draft post, the PDF");
    web("photos", &format!("text {} Round trip: started with photos", photos.url));

    // Disconnect, as the app's Disconnect does.
    client.revoke_token().unwrap();
    assert!(client.me().unwrap_err().is_unauthorized(), "the token is gone");
    step("disconnected: the token no longer works");
}
