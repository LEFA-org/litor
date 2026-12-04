//! Every route of the Litor API, against a stand-in server that checks what
//! is sent and answers as the contract says.

mod common;

use common::{Mock, Reply, field};
use litor_lefa::*;
use serde_json::json;

const P: &str = "8a3c7d2e-1111-4000-8000-000000000001";
const TOKEN: &str = "lefa_abc123";

fn project_json(title: &str) -> serde_json::Value {
    json!({
        "id": P, "title": title, "slug": "my-car", "url": format!("/projects/{P}"),
        "status": "draft", "kind": "buildable", "coverUrl": null, "hasModel": true, "photoCount": 2,
        "currentRevision": null,
        "latestRevision": { "number": 4, "status": "ready", "partCount": 120, "createdAt": "2026-11-29T03:00:00.000Z", "label": "Wheels" },
        "updatedAt": "2026-11-29T03:00:00.000Z", "createdAt": "2026-11-01T03:00:00.000Z"
    })
}

fn revision_json(number: u32, status: &str) -> serde_json::Value {
    json!({
        "id": format!("r{number}"), "number": number, "label": "", "status": status, "failure": null,
        "progress": null, "partCount": 120, "modelHash": "sha256:00", "isCurrent": false,
        "createdAt": "2026-11-29T03:00:00.000Z"
    })
}

fn feedback_row(part: serde_json::Value, status: &str) -> serde_json::Value {
    json!({
        "number": 1, "status": status, "part": part, "other_part": null, "anchor_kind": "part",
        "local_point": [10, 24, -10], "local_normal": [0, 1, 0],
        "camera": { "position": [0, 0, 100], "target": [0, 0, 0], "fov": 40 },
        "pose": { "poseId": "walk" }, "rebase": null, "revision": 2, "model_hash": "sha256:00",
        "comment_id": "c1", "body": "This axle is loose", "created_at": "2026-11-29T03:00:00.000Z",
        "author": "Ana", "target_kind": "project", "target_id": P,
        "replies": [{ "author": "Ben", "body": "Agreed", "created_at": "2026-11-29T04:00:00+00:00" }]
    })
}

fn assert_authed(r: &common::Request, method: &str, target: &str) {
    assert_eq!(r.method, method, "{r:?}");
    assert_eq!(r.target, target);
    assert_eq!(r.bearer(), Some(TOKEN), "every route but the exchange carries the Bearer");
}

// ---------------------------------------------------------------------------
// Account
// ---------------------------------------------------------------------------

#[test]
fn me_says_whose_token_it_is() {
    let mock = Mock::start(|_| {
        Reply::json(200, json!({
            "user": { "id": "u1", "handle": "ana", "displayName": "Ana", "avatarUrl": null },
            "token": { "name": "Litor on Ana's Mac", "prefix": "lefa_abc", "createdAt": "2026-11-29T03:00:00.000Z", "lastUsedAt": null }
        }))
    });
    let me = mock.client(Some(TOKEN)).me().unwrap();
    assert_eq!(me.user.handle, "ana");
    assert_eq!(me.user.display_name, "Ana");
    assert_eq!(me.token.name, "Litor on Ana's Mac");
    assert_eq!(me.token.last_used_at, None);
    assert_authed(&mock.only(), "GET", "/api/litor/v1/me");
}

#[test]
fn revoking_the_token_is_a_delete_with_no_answer() {
    let mock = Mock::start(|_| Reply::empty(204));
    mock.client(Some(TOKEN)).revoke_token().unwrap();
    assert_authed(&mock.only(), "DELETE", "/api/litor/v1/token");
}

#[test]
fn the_exchange_sends_the_code_and_no_bearer() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "token": "lefa_new" })));
    // Even a client holding a token leaves it off this one.
    let token = mock.client(Some(TOKEN)).exchange("one-time-code", "the-verifier").unwrap();
    assert_eq!(token, "lefa_new");
    let r = mock.only();
    assert_eq!((r.method.as_str(), r.target.as_str()), ("POST", "/api/litor/v1/connect/exchange"));
    assert_eq!(r.header("authorization"), None);
    assert_eq!(r.header("content-type"), Some("application/json"));
    let body = r.json();
    assert_eq!(body["code"], "one-time-code");
    assert_eq!(body["code_verifier"], "the-verifier");
    // Who is asking and what it can do: here, whatever this build advertises.
    assert_eq!(body["client"]["name"], "litor");
    assert_eq!(body["client"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(body["client"]["features"], json!(deep_link::advertised_features()));
    assert_eq!(r.header("idempotency-key"), None, "no token, no key");
}

#[test]
fn the_exchange_says_open_from_web_where_this_build_can_receive_links() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "token": "lefa_new" })));
    let client = mock.client(None);
    client.with_features(vec![deep_link::FEATURE_OPEN_FROM_WEB]).exchange("c", "v").unwrap();
    client.with_features(Vec::new()).exchange("c", "v").unwrap();
    let all = mock.requests();
    assert_eq!(all[0].json()["client"]["features"], json!(["open_from_web"]));
    assert_eq!(all[1].json()["client"]["features"], json!([]), "a build that cannot receive links says so with an empty list");
}

#[test]
fn every_request_with_the_token_carries_the_features_header_and_none_without() {
    let mock = Mock::start(|r| match r.method.as_str() {
        "DELETE" => Reply::empty(204),
        _ => Reply::json(200, json!({ "projects": [] })),
    });
    let with = mock.client(Some(TOKEN)).with_features(vec![deep_link::FEATURE_OPEN_FROM_WEB]);
    with.projects().unwrap();
    with.revoke_token().unwrap();
    with.with_token(None).projects().ok();
    mock.client(Some(TOKEN)).with_features(Vec::new()).projects().unwrap();
    let all = mock.requests();
    assert_eq!(all[0].header("x-litor-features"), Some("open_from_web"));
    assert_eq!(all[1].header("x-litor-features"), Some("open_from_web"), "writes too");
    assert_eq!(all[2].header("x-litor-features"), None, "not sent with no token to tie it to");
    assert_eq!(all[3].header("x-litor-features"), None, "a build that cannot receive links sends nothing");
}

#[test]
fn a_default_client_advertises_what_the_build_can_do() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "projects": [] })));
    mock.client(Some(TOKEN)).projects().unwrap();
    let expected = deep_link::advertised_features().join(",");
    assert_eq!(mock.only().header("x-litor-features").unwrap_or(""), expected);
}

#[test]
fn a_used_code_is_a_400_with_the_servers_sentence() {
    let mock = Mock::start(|_| Reply::error(400, "That code has expired."));
    let e = mock.client(None).exchange("old", "the-verifier").unwrap_err();
    assert_eq!(e, LefaError::Server { status: 400, message: "That code has expired.".into() });
}

// ---------------------------------------------------------------------------
// Idempotency-Key
// ---------------------------------------------------------------------------

#[test]
fn writes_carry_an_idempotency_key_and_reads_do_not() {
    let mock = Mock::start(|r| match r.method.as_str() {
        "POST" => Reply::json(201, json!({ "project": project_json("A") })),
        _ => Reply::json(200, json!({ "projects": [] })),
    });
    let client = mock.client(Some(TOKEN));
    client.create_project("A").unwrap();
    client.create_project("A").unwrap();
    client.projects().unwrap();
    let r = mock.requests();
    let (a, b) = (r[0].header("idempotency-key").unwrap(), r[1].header("idempotency-key").unwrap());
    assert!(a.len() >= 16 && a != b, "a fresh key per call: {a} {b}");
    assert_eq!(r[2].header("idempotency-key"), None);
}

#[test]
fn a_lost_answer_is_asked_for_again_under_the_same_key() {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let seen = n.clone();
    let mock = Mock::start(move |_| match seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
        0 => Reply::hang_up(),
        _ => Reply::json(201, json!({ "project": project_json("Once") })).with_header("Idempotent-Replayed", "true"),
    });
    let project = mock.client(Some(TOKEN)).create_project("Once").unwrap();
    assert_eq!(project.title, "Once");
    let r = mock.requests();
    assert_eq!(r.len(), 2);
    assert_eq!(r[0].header("idempotency-key"), r[1].header("idempotency-key"));
}

#[test]
fn a_retry_that_finds_the_first_still_running_keeps_the_outcome_unknown() {
    let n = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let seen = n.clone();
    let mock = Mock::start(move |_| match seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) {
        0 => Reply::hang_up(),
        _ => Reply::error(409, "A request with this Idempotency-Key is still running. Try again in a moment."),
    });
    let e = mock.client(Some(TOKEN)).create_project("Slow").unwrap_err();
    assert!(e.outcome_unknown(), "{e:?}");
    assert_eq!(mock.requests().len(), 2);
}

#[test]
fn a_server_that_cannot_be_reached_is_not_tried_twice() {
    let started = std::time::Instant::now();
    let e = Client::new(format!("http://127.0.0.1:{}", common::closed_port()), Some(TOKEN.into())).create_project("A").unwrap_err();
    assert!(e.is_offline(), "{e:?}");
    // Windows itself takes about 2 s to give up on a closed port, so the clock only says something elsewhere.
    if !cfg!(windows) {
        assert!(started.elapsed() < std::time::Duration::from_millis(900), "no pause for a retry");
    }
}

#[test]
fn an_answer_that_says_what_happened_is_not_sent_again() {
    let mock = Mock::start(|_| Reply::error(400, "Give the project a title."));
    let e = mock.client(Some(TOKEN)).create_project("").unwrap_err();
    assert_eq!(e, LefaError::Server { status: 400, message: "Give the project a title.".into() });
    assert_eq!(mock.requests().len(), 1);
}

// ---------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------

#[test]
fn projects_are_listed_whole() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "projects": [project_json("My car")] })));
    let list = mock.client(Some(TOKEN)).projects().unwrap();
    assert_eq!(list.len(), 1);
    let p = &list[0];
    assert_eq!(p.id, P);
    assert_eq!(p.kind, ProjectKind::Buildable);
    assert_eq!(p.status, ProjectStatus::Draft);
    assert_eq!(p.photo_count, 2);
    assert_eq!(p.latest_revision.as_ref().unwrap().number, 4);
    assert_eq!(p.latest_revision.as_ref().unwrap().status, RevisionStatus::Ready);
    assert_authed(&mock.only(), "GET", "/api/litor/v1/projects");
}

#[test]
fn projects_from_todays_server_still_read() {
    // What the deployed route sends before the contract's fields land.
    let mock = Mock::start(|_| {
        Reply::json(200, json!({ "projects": [{ "id": P, "title": "Old", "status": "published", "currentRevisionId": "r1",
            "updatedAt": "2026-11-29T03:00:00.000Z", "url": format!("/projects/{P}") }] }))
    });
    let list = mock.client(Some(TOKEN)).projects().unwrap();
    assert_eq!(list[0].status, ProjectStatus::Published);
    assert!(list[0].has_model, "assumed until the server says");
    assert_eq!(list[0].latest_revision, None);
}

#[test]
fn creating_a_project_sends_its_title() {
    let mock = Mock::start(|_| Reply::json(201, json!({ "project": project_json("New") })));
    let p = mock.client(Some(TOKEN)).create_project("New").unwrap();
    assert_eq!(p.title, "New");
    let r = mock.only();
    assert_authed(&r, "POST", "/api/litor/v1/projects");
    assert_eq!(r.json(), json!({ "title": "New" }));
}

#[test]
fn one_project_by_id() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "project": project_json("Mine") })));
    let p = mock.client(Some(TOKEN)).project(P).unwrap();
    assert_eq!(p.slug, "my-car");
    assert_authed(&mock.only(), "GET", &format!("/api/litor/v1/projects/{P}"));
}

#[test]
fn renaming_patches_only_the_title() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "project": project_json("Renamed") })));
    let p = mock.client(Some(TOKEN)).rename_project(P, "Renamed").unwrap();
    assert_eq!(p.title, "Renamed");
    let r = mock.only();
    assert_authed(&r, "PATCH", &format!("/api/litor/v1/projects/{P}"));
    assert_eq!(r.json(), json!({ "title": "Renamed" }));
}

#[test]
fn publishing_names_the_revision_and_who_sees_it() {
    let mock = Mock::start(|_| {
        let mut p = project_json("Mine");
        p["status"] = json!("published");
        p["currentRevision"] = json!(4);
        Reply::json(200, json!({ "project": p }))
    });
    let publish = Publish { revision: 4, visibility: Visibility::Public, note: Some("First drive".into()) };
    let p = mock.client(Some(TOKEN)).publish(P, publish).unwrap();
    assert_eq!(p.status, ProjectStatus::Published);
    assert_eq!(p.current_revision, Some(4));
    let r = mock.only();
    assert_authed(&r, "PATCH", &format!("/api/litor/v1/projects/{P}"));
    assert_eq!(r.json(), json!({ "publish": { "revision": 4, "visibility": "public", "note": "First drive" } }));
}

#[test]
fn publishing_a_revision_still_converting_is_not_ready() {
    let mock = Mock::start(|_| Reply::error(409, "Revision 4 is still converting."));
    let e = mock
        .client(Some(TOKEN))
        .publish(P, Publish { revision: 4, visibility: Visibility::Private, note: None })
        .unwrap_err();
    assert_eq!(e, LefaError::NotReady { message: "Revision 4 is still converting.".into() });
    assert_eq!(mock.only().json(), json!({ "publish": { "revision": 4, "visibility": "private" } }));
}

// ---------------------------------------------------------------------------
// Revisions
// ---------------------------------------------------------------------------

#[test]
fn revisions_are_listed() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "revisions": [revision_json(2, "ready"), revision_json(1, "failed")] })));
    let list = mock.client(Some(TOKEN)).revisions(P).unwrap();
    assert_eq!(list.iter().map(|r| r.number).collect::<Vec<_>>(), vec![2, 1]);
    assert_eq!(list[1].status, RevisionStatus::Failed);
    assert_authed(&mock.only(), "GET", &format!("/api/litor/v1/projects/{P}/revisions"));
}

#[test]
fn one_revision_by_id_for_polling() {
    let mock = Mock::start(|r| {
        if r.target.ends_with("id=r2") {
            let mut rev = revision_json(2, "converting");
            rev["progress"] = json!({ "stage": "convert", "pct": 60, "at": "2026-11-29T03:00:01.000Z" });
            Reply::json(200, rev)
        } else {
            // Today's server: an unknown id is a 200 with an error in it.
            Reply::json(200, json!({ "error": "Not found" }))
        }
    });
    let client = mock.client(Some(TOKEN));
    let r = client.revision(P, "r2").unwrap();
    assert_eq!(r.status, RevisionStatus::Converting);
    assert!(r.status.is_pending());
    assert_eq!(r.progress.unwrap().pct, 60.0);
    assert_eq!(client.revision(P, "nope").unwrap_err(), LefaError::NotFound { message: "Not found".into() });
    assert_authed(&mock.requests()[0], "GET", &format!("/api/litor/v1/projects/{P}/revisions?id=r2"));
}

#[test]
fn a_sync_uploads_the_file_with_its_base_and_does_not_make_it_current() {
    let mock = Mock::start(|_| {
        Reply::json(202, json!({ "revision": { "id": "r5", "number": 5, "status": "uploaded" },
            "status_url": format!("/api/litor/v1/projects/{P}/revisions?id=r5"), "page": format!("/projects/{P}?tab=3d&v=5") }))
    });
    let file = br#"{"schema_version":13,"name":"car","parts":[]}"#;
    let up = mock.client(Some(TOKEN)).upload_revision(P, file, "car.litor", Some("Wheels on"), false, Some(4), false).unwrap();
    assert_eq!(up.revision.number, 5);
    assert_eq!(up.revision.status, RevisionStatus::Uploaded);
    assert!(up.page.ends_with("v=5"));

    let r = mock.only();
    assert_authed(&r, "POST", &format!("/api/litor/v1/projects/{P}/revisions"));
    assert_eq!(r.header("content-length").unwrap().parse::<usize>().unwrap(), r.body.len(), "sent with a length, not chunked");
    let form = r.form();
    let f = field(&form, "file").expect("the model goes in `file`");
    assert_eq!(f.file_name.as_deref(), Some("car.litor"));
    assert_eq!(f.body, file);
    assert_eq!(field(&form, "label").unwrap().text(), "Wheels on");
    assert_eq!(field(&form, "current").unwrap().text(), "false", "Sync does not change what others see");
    assert_eq!(field(&form, "base").unwrap().text(), "4");
    assert!(field(&form, "force").is_none());
}

#[test]
fn an_upload_over_a_newer_revision_is_a_conflict_naming_it() {
    let mock = Mock::start(|_| {
        Reply::json(409, json!({ "error": "Revision 6 was uploaded since you last synced.", "conflict": { "latest": revision_json(6, "ready") } }))
    });
    let e = mock.client(Some(TOKEN)).upload_revision(P, b"{}", "car.litor", None, false, Some(4), false).unwrap_err();
    match e {
        LefaError::Conflict { latest, message } => {
            assert_eq!(latest.number, 6);
            assert_eq!(latest.status, RevisionStatus::Ready);
            assert_eq!(message, "Revision 6 was uploaded since you last synced.");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_forced_upload_says_so_and_a_published_one_is_current() {
    let mock = Mock::start(|_| Reply::json(202, json!({ "revision": { "id": "r7", "number": 7, "status": "uploaded" }, "status_url": "", "page": "" })));
    mock.client(Some(TOKEN)).upload_revision(P, b"0 FILE x.ldr", "x.ldr", None, true, Some(4), true).unwrap();
    let form = mock.only().form();
    assert_eq!(field(&form, "force").unwrap().text(), "true");
    assert_eq!(field(&form, "current").unwrap().text(), "true");
    assert!(field(&form, "label").is_none());
}

#[test]
fn upload_progress_counts_every_byte_of_the_body() {
    let mock = Mock::start(|_| Reply::json(202, json!({ "revision": { "id": "r1", "number": 1, "status": "uploaded" } })));
    let big = vec![7u8; 3 * 1024 * 1024];
    let progress = Progress::new();
    let upload = RevisionUpload { file: &big, file_name: "big.litor", label: None, current: false, base: None, force: false };
    mock.client(Some(TOKEN)).upload_revision_tracked(P, &upload, &progress).unwrap();
    let r = mock.only();
    assert_eq!(progress.total(), r.body.len() as u64);
    assert_eq!(progress.sent(), progress.total());
    assert_eq!(progress.fraction(), Some(1.0));
    assert_eq!(field(&r.form(), "file").unwrap().body, big);
}

#[test]
fn a_cancelled_upload_sends_nothing() {
    let mock = Mock::start(|_| Reply::json(202, json!({})));
    let progress = Progress::new();
    progress.cancel();
    let upload = RevisionUpload { file: b"{}", file_name: "a.litor", label: None, current: false, base: None, force: false };
    let e = mock.client(Some(TOKEN)).upload_revision_tracked(P, &upload, &progress).unwrap_err();
    assert_eq!(e, LefaError::Cancelled);
    assert!(mock.requests().is_empty());
}

#[test]
fn an_upload_runs_as_a_job_with_progress() {
    let mock = Mock::start(|_| Reply::json(202, json!({ "revision": { "id": "r1", "number": 1, "status": "uploaded" } })));
    let client = mock.client(Some(TOKEN));
    let job = Jobs::new().run(move |progress| {
        let upload = RevisionUpload { file: &[1, 2, 3], file_name: "a.litor", label: None, current: false, base: None, force: false };
        client.upload_revision_tracked(P, &upload, progress)
    });
    let progress = job.progress().clone();
    let up = job.wait().unwrap();
    assert_eq!(up.revision.number, 1);
    assert_eq!(progress.fraction(), Some(1.0));
}

#[test]
fn the_source_comes_back_with_its_name() {
    let bytes: Vec<u8> = (0..=255u8).collect();
    let body = bytes.clone();
    let mock = Mock::start(move |_| {
        Reply::bytes(200, "application/octet-stream", body.clone()).with_header("Content-Disposition", "attachment; filename=my_car.litor")
    });
    let (name, got) = mock.client(Some(TOKEN)).download_source(P, 3).unwrap();
    assert_eq!(name, "my_car.litor");
    assert_eq!(got, bytes, "binary, byte for byte");
    assert_authed(&mock.only(), "GET", &format!("/api/litor/v1/projects/{P}/revisions/3/source"));
}

// ---------------------------------------------------------------------------
// Feedback
// ---------------------------------------------------------------------------

#[test]
fn feedback_reads_the_bigint_part_as_a_number() {
    let mock = Mock::start(|_| {
        Reply::json(200, json!({ "project": P, "feedback": [
            feedback_row(json!("9007199254740993"), "open"),
            feedback_row(json!(null), "needs_review"),
        ] }))
    });
    let rows = mock.client(Some(TOKEN)).feedback(P, Some(2)).unwrap();
    // 2^53 + 1: a JSON number would have rounded it.
    assert_eq!(rows[0].part, Some(9_007_199_254_740_993));
    assert_eq!(rows[0].local_point, [10.0, 24.0, -10.0]);
    assert_eq!(rows[0].local_normal, Some([0.0, 1.0, 0.0]));
    assert_eq!(rows[0].pose.as_ref().unwrap().pose_id.as_deref(), Some("walk"));
    assert_eq!(rows[0].comment_id, "c1");
    assert_eq!(rows[0].replies[0].body, "Agreed");
    assert_eq!(rows[1].part, None);
    assert_eq!(rows[1].status, FeedbackStatus::NeedsReview);
    assert_authed(&mock.only(), "GET", &format!("/api/litor/v1/projects/{P}/feedback?revision=2"));
}

#[test]
fn all_feedback_without_a_revision() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "project": P, "feedback": [] })));
    assert!(mock.client(Some(TOKEN)).feedback(P, None).unwrap().is_empty());
    assert_authed(&mock.only(), "GET", &format!("/api/litor/v1/projects/{P}/feedback"));
}

#[test]
fn a_reply_is_posted_to_its_comment() {
    let mock = Mock::start(|_| {
        Reply::json(201, json!({ "reply": { "id": "c9", "author": "Ana", "body": "Fixed in 5", "created_at": "2026-11-29T05:00:00.000Z" } }))
    });
    let reply = mock.client(Some(TOKEN)).reply(P, "c1", "Fixed in 5").unwrap();
    assert_eq!(reply.id, "c9");
    assert_eq!(reply.author, "Ana");
    let r = mock.only();
    assert_authed(&r, "POST", &format!("/api/litor/v1/projects/{P}/feedback/c1/replies"));
    assert_eq!(r.json(), json!({ "body": "Fixed in 5" }));
}

#[test]
fn resolving_and_reattaching_patch_the_comment() {
    let mock = Mock::start(|r| {
        let body = r.json();
        if body.get("status").is_some() {
            Reply::json(200, json!({ "feedback": feedback_row(json!("7"), "resolved") }))
        } else {
            // The contract says "the row"; a bare one reads the same.
            Reply::json(200, feedback_row(body["partId"].clone(), "open"))
        }
    });
    let client = mock.client(Some(TOKEN));
    let f = client.set_feedback_status(P, "c1", FeedbackStatus::Resolved).unwrap();
    assert_eq!(f.status, FeedbackStatus::Resolved);
    let f = client.reattach_feedback(P, "c1", 18_446_744_073_709_551_000).unwrap();
    assert_eq!(f.part, Some(18_446_744_073_709_551_000));
    assert_eq!(f.status, FeedbackStatus::Open);

    let all = mock.requests();
    assert_authed(&all[0], "PATCH", &format!("/api/litor/v1/projects/{P}/feedback/c1"));
    assert_eq!(all[0].json(), json!({ "status": "resolved" }));
    assert_eq!(all[1].json(), json!({ "partId": "18446744073709551000" }), "a part id goes as text");
}

// ---------------------------------------------------------------------------
// Media, instructions, parts
// ---------------------------------------------------------------------------

#[test]
fn photos_go_up_as_files_with_where_they_go() {
    let mock = Mock::start(|_| {
        Reply::json(201, json!({ "media": [{ "id": "m1", "url": "/files/m1.png" }, { "id": "m2", "url": "/files/m2.jpg" }],
            "post": { "id": "post1", "url": "/posts/post1" } }))
    });
    let files = [MediaFile::new("front.png", vec![0x89, b'P', b'N', b'G']), MediaFile::new("side.JPG", vec![0xff, 0xd8])];
    let up = mock.client(Some(TOKEN)).upload_media(P, &files, MediaTarget::PostDraft).unwrap();
    assert_eq!(up.media.len(), 2);
    assert_eq!(up.post.unwrap().id, "post1");

    let r = mock.only();
    assert_authed(&r, "POST", &format!("/api/litor/v1/projects/{P}/media"));
    let form = r.form();
    let photos: Vec<_> = form.iter().filter(|p| p.name == "files").collect();
    assert_eq!(photos.len(), 2);
    assert_eq!(photos[0].file_name.as_deref(), Some("front.png"));
    assert_eq!(photos[0].content_type.as_deref(), Some("image/png"));
    assert_eq!(photos[0].body, files[0].bytes);
    assert_eq!(photos[1].content_type.as_deref(), Some("image/jpeg"));
    assert_eq!(field(&form, "to").unwrap().text(), "post_draft");
}

#[test]
fn the_instructions_pdf_is_put() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "instructions": { "id": "d1", "url": "/files/d1.pdf", "bytes": 9 } })));
    let pdf = b"%PDF-1.7\n";
    let doc = mock.client(Some(TOKEN)).put_instructions(P, pdf).unwrap();
    assert_eq!(doc, Instructions { id: "d1".into(), url: "/files/d1.pdf".into(), bytes: 9 });
    let r = mock.only();
    assert_authed(&r, "PUT", &format!("/api/litor/v1/projects/{P}/instructions"));
    let form = r.form();
    let f = field(&form, "file").unwrap();
    assert_eq!(f.content_type.as_deref(), Some("application/pdf"));
    assert_eq!(f.body, pdf);
    assert_eq!(form.len(), 1, "only the file: LEFA keeps one PDF per project, not one per revision");
}

#[test]
fn a_wanted_list_is_made_from_parts_lines() {
    let mock = Mock::start(|_| Reply::json(201, json!({ "wanted": { "id": "w1", "url": "/wanted/w1" } })));
    let request = WantedRequest {
        name: Some("Car parts".into()),
        revision: Some(4),
        lines: vec![WantedLine { part: "3001".into(), color: 4, qty: 12 }, WantedLine { part: "3020".into(), color: 0, qty: 2 }],
    };
    let client = mock.client(Some(TOKEN));
    let w = client.create_wanted(P, &request).unwrap();
    assert_eq!(client.absolute(&w.url), format!("{}/wanted/w1", mock.base));
    let r = mock.only();
    assert_authed(&r, "POST", &format!("/api/litor/v1/projects/{P}/wanted"));
    assert_eq!(
        r.json(),
        json!({ "name": "Car parts", "revision": 4, "lines": [{ "part": "3001", "color": 4, "qty": 12 }, { "part": "3020", "color": 0, "qty": 2 }] })
    );
}

#[test]
fn a_wanted_list_without_a_project_goes_to_wanted_and_drops_the_revision() {
    let mock = Mock::start(|_| Reply::json(201, json!({ "wanted": { "id": "w2", "url": "/library/wanted/w2" } })));
    let request = WantedRequest { name: Some("Moon base — parts".into()), revision: Some(4), lines: vec![WantedLine { part: "3001".into(), color: 4, qty: 2 }] };
    let w = mock.client(Some(TOKEN)).create_wanted_unlinked(&request).unwrap();
    assert_eq!(w.url, "/library/wanted/w2");
    let r = mock.only();
    assert_authed(&r, "POST", "/api/litor/v1/wanted");
    assert_eq!(r.json(), json!({ "name": "Moon base — parts", "lines": [{ "part": "3001", "color": 4, "qty": 2 }] }));
    assert!(r.header("idempotency-key").is_some());
}

// ---------------------------------------------------------------------------
// Conversion retry and cancel, pin impact, feedback by ETag
// ---------------------------------------------------------------------------

#[test]
fn a_conversion_is_retried_and_cancelled_by_its_number() {
    let mock = Mock::start(|r| {
        if r.target.ends_with("/retry") {
            Reply::json(202, json!({ "revision": revision_json(3, "uploaded") }))
        } else {
            let mut rv = revision_json(4, "failed");
            rv["failure"] = json!({ "step": "cancelled", "message": "The conversion was cancelled." });
            Reply::json(200, json!({ "revision": rv }))
        }
    });
    let client = mock.client(Some(TOKEN));
    let again = client.retry_conversion(P, 3).unwrap();
    assert_eq!((again.number, again.status), (3, RevisionStatus::Uploaded));
    let stopped = client.cancel_conversion(P, 4).unwrap();
    assert!(stopped.is_cancelled());
    let r = mock.requests();
    assert_authed(&r[0], "POST", &format!("/api/litor/v1/projects/{P}/revisions/3/retry"));
    assert_authed(&r[1], "POST", &format!("/api/litor/v1/projects/{P}/revisions/4/cancel"));
    assert!(r.iter().all(|r| r.header("idempotency-key").is_some()), "writes, so a lost answer is asked for again safely");
    assert!(!revision_failed("parse").is_cancelled());
}

fn revision_failed(step: &str) -> Revision {
    let mut rv = revision_json(3, "failed");
    rv["failure"] = json!({ "step": step, "message": "bad" });
    serde_json::from_value(rv).unwrap()
}

#[test]
fn a_lefa_without_the_routes_is_told_apart_from_a_refusal() {
    // Hono's 404 for a route it does not have: no sentence of LEFA's.
    let old = Mock::start(|_| Reply::bytes(404, "text/plain", b"404 Not Found".to_vec()));
    let client = old.client(Some(TOKEN));
    assert!(client.retry_conversion(P, 3).unwrap_err().is_unsupported());
    assert!(client.cancel_conversion(P, 3).unwrap_err().is_unsupported());
    assert!(client.pin_impact(P, 3).unwrap_err().is_unsupported());
    assert!(client.create_wanted_unlinked(&WantedRequest::default()).unwrap_err().is_unsupported());
    // A LEFA that has them and says no.
    let new = Mock::start(|_| Reply::error(409, "Version 3 is already converted."));
    let e = new.client(Some(TOKEN)).retry_conversion(P, 3).unwrap_err();
    assert!(!e.is_unsupported());
    assert_eq!(e.said(), Some("Version 3 is already converted."));
    let gone = Mock::start(|_| Reply::error(404, "Version 9 not found."));
    assert!(!gone.client(Some(TOKEN)).cancel_conversion(P, 9).unwrap_err().is_unsupported());
}

#[test]
fn pin_impact_names_the_revision_or_sends_the_local_parts() {
    let mock = Mock::start(|_| {
        Reply::json(200, json!({ "impact": {
            "from": 2, "to": 3, "ready": true, "total": 3, "stay": 1, "move": 1, "orphaned": 1,
            "pins": [
                { "comment_id": "c1", "number": 1, "part": "7", "reason": "carried", "outcome": "stay", "body": "Nice", "author": "Ana" },
                { "comment_id": "c2", "number": 2, "part": "8", "reason": "moved", "outcome": "move", "body": "Loose", "author": "Ana" },
                { "comment_id": "c3", "number": 3, "part": "9", "reason": "removed", "outcome": "orphaned", "body": "Gone", "author": "Ben" }
            ]
        } }))
    });
    let client = mock.client(Some(TOKEN));
    let i = client.pin_impact(P, 3).unwrap();
    assert_eq!((i.from, i.to, i.stay, i.moves, i.orphaned), (Some(2), Some(3), 1, 1, 1));
    assert_eq!(i.pins[2].outcome, PinOutcome::Orphaned);
    let mut transform = [0.0; 16];
    transform[0] = 1.0;
    transform[12] = 8.0;
    client.pin_impact_local(P, &[LocalPart { id: 7, part: "3001".into(), color: 4, transform }]).unwrap();
    let r = mock.requests();
    assert_authed(&r[0], "POST", &format!("/api/litor/v1/projects/{P}/pin-impact"));
    assert_eq!(r[0].json(), json!({ "revision": 3 }));
    let parts = &r[1].json()["parts"];
    assert_eq!(parts[0]["id"], "7");
    assert_eq!(parts[0]["part"], "3001");
    assert_eq!(parts[0]["transform"][12], 8.0);
}

#[test]
fn feedback_is_asked_with_the_last_etag_and_304_is_nothing_new() {
    let mock = Mock::start(|r| match r.header("if-none-match") {
        Some("\"abc\"") => Reply::empty(304).with_header("ETag", "\"abc\""),
        _ => Reply::json(200, json!({ "project": P, "feedback": [feedback_row(json!("7"), "open")] })).with_header("ETag", "\"abc\""),
    });
    let client = mock.client(Some(TOKEN));
    let Fresh::Changed { rows, etag } = client.feedback_fresh(P, None, None).unwrap() else { panic!("the first ask has rows") };
    assert_eq!(rows.len(), 1);
    assert_eq!(etag.as_deref(), Some("\"abc\""));
    assert_eq!(client.feedback_fresh(P, None, etag.as_deref()).unwrap(), Fresh::Unchanged);
    let r = mock.requests();
    assert_eq!(r[0].header("if-none-match"), None);
    assert_eq!(r[1].header("if-none-match"), Some("\"abc\""));
    assert_authed(&r[1], "GET", &format!("/api/litor/v1/projects/{P}/feedback"));
}

#[test]
fn feedback_from_a_lefa_without_etags_is_read_whole_every_time() {
    let mock = Mock::start(|_| Reply::json(200, json!({ "project": P, "feedback": [] })));
    let client = mock.client(Some(TOKEN));
    let Fresh::Changed { etag, .. } = client.feedback_fresh(P, Some(2), Some("\"stale\"")).unwrap() else { panic!("200 is rows") };
    assert_eq!(etag, None);
    assert_eq!(mock.only().target, format!("/api/litor/v1/projects/{P}/feedback?revision=2"));
}

// ---------------------------------------------------------------------------
// Errors
// ---------------------------------------------------------------------------

#[test]
fn a_missing_token_is_unauthorized_with_the_servers_sentence() {
    let mock = Mock::start(|_| Reply::error(401, "Missing or invalid token. Create one in Lefa → Settings → Connections."));
    let e = mock.client(None).projects().unwrap_err();
    assert!(e.is_unauthorized());
    assert_eq!(e.message(), "Missing or invalid token. Create one in Lefa → Settings → Connections.");
    assert_eq!(mock.only().header("authorization"), None);
}

#[test]
fn someone_elses_project_is_not_found() {
    let mock = Mock::start(|_| Reply::error(404, "Project not found."));
    assert_eq!(mock.client(Some(TOKEN)).project(P).unwrap_err(), LefaError::NotFound { message: "Project not found.".into() });
}

#[test]
fn other_failures_carry_their_status() {
    let mock = Mock::start(|_| Reply::error(413, "Model files can be up to 64 MB."));
    let e = mock.client(Some(TOKEN)).upload_revision(P, b"{}", "a.litor", None, false, None, false).unwrap_err();
    assert_eq!(e, LefaError::Server { status: 413, message: "Model files can be up to 64 MB.".into() });
    let mock = Mock::start(|_| Reply::bytes(500, "text/html", b"<h1>Internal Server Error</h1>".to_vec()));
    let e = mock.client(Some(TOKEN)).me().unwrap_err();
    assert_eq!(e.status(), Some(500));
}

#[test]
fn an_answer_that_is_not_the_contract_is_invalid() {
    let mock = Mock::start(|_| Reply::bytes(200, "text/html", b"<html>login</html>".to_vec()));
    assert!(matches!(mock.client(Some(TOKEN)).me().unwrap_err(), LefaError::Invalid { .. }));
    let mock = Mock::start(|_| Reply::json(200, json!({ "nothing": [] })));
    assert!(matches!(mock.client(Some(TOKEN)).projects().unwrap_err(), LefaError::Invalid { .. }));
}

#[test]
fn a_server_that_is_not_there_is_offline() {
    let port = common::closed_port();
    let e = litor_lefa::Client::new(format!("http://127.0.0.1:{port}"), None).me().unwrap_err();
    assert!(e.is_offline(), "{e:?}");
    let e = litor_lefa::Client::new("https://no-such-host.invalid", None).me().unwrap_err();
    assert!(e.is_offline(), "{e:?}");
}

#[test]
fn a_job_carries_an_error_to_the_ui() {
    let mock = Mock::start(|_| Reply::error(401, "Missing or invalid token."));
    let client = mock.client(None);
    let mut job = Jobs::new().run(move |_| client.me());
    let start = std::time::Instant::now();
    let result = loop {
        if let Some(r) = job.poll() {
            break r;
        }
        assert!(start.elapsed().as_secs() < 10);
        std::thread::sleep(std::time::Duration::from_millis(5));
    };
    assert!(result.unwrap_err().is_unauthorized());
}

// ---------------------------------------------------------------------------
// the token goes nowhere else
// ---------------------------------------------------------------------------

/// A LEFA that answers every request by sending it to `to`, with `status`.
fn redirecting(status: u16, to: &str) -> Mock {
    let to = to.to_owned();
    Mock::start(move |r| Reply::empty(status).with_header("Location", &format!("{to}{}", r.target)))
}

#[test]
fn a_redirect_to_another_origin_never_carries_the_token() {
    for status in [301, 302, 303, 307, 308] {
        // Another origin: the same host on another port.
        let elsewhere = Mock::start(|_| Reply::error(401, "Missing or invalid token."));
        let lefa = redirecting(status, &elsewhere.base);
        let e = lefa.client(Some(TOKEN)).me().unwrap_err();
        let asked = lefa.only();
        assert_eq!(asked.bearer(), Some(TOKEN), "{status}: LEFA itself is sent the token");
        let followed = elsewhere.requests();
        assert_eq!(followed.len(), 1, "{status}: the redirect was followed");
        assert!(followed[0].target.ends_with("/api/litor/v1/me"));
        assert_eq!(followed[0].header("authorization"), None, "{status}: no Authorization to another origin");
        assert!(followed.iter().all(|r| r.headers.iter().all(|(_, v)| !v.contains(TOKEN))), "{status}: not under any name");
        // So it reads as not signed in there, and nothing more.
        assert!(e.is_unauthorized(), "{status}: {e:?}");
    }
}

#[test]
fn a_write_that_is_redirected_does_not_carry_the_token_either() {
    let elsewhere = Mock::start(|_| Reply::error(401, "Missing or invalid token."));
    let lefa = redirecting(307, &elsewhere.base);
    let _ = lefa.client(Some(TOKEN)).create_project("Car");
    let _ = lefa.client(Some(TOKEN)).upload_revision(P, b"{}", "car.litor", None, false, Some(3), false);
    assert!(elsewhere.requests().iter().all(|r| r.header("authorization").is_none()), "{:#?}", elsewhere.requests());
}

#[test]
fn a_redirect_home_does_not_get_the_token_back_either() {
    // `RedirectAuthHeaders::Never`: not even to the same origin. LEFA's API
    // never redirects, so this costs nothing, and it is one rule to check.
    let calls = std::sync::Arc::new(std::sync::atomic::AtomicU32::new(0));
    let seen = calls.clone();
    let lefa = Mock::start(move |r| {
        if seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst) == 0 {
            Reply::empty(302).with_header("Location", &format!("{}2", r.target))
        } else {
            Reply::error(401, "Missing or invalid token.")
        }
    });
    let _ = lefa.client(Some(TOKEN)).me();
    let all = lefa.requests();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0].bearer(), Some(TOKEN));
    assert_eq!(all[1].header("authorization"), None);
}

#[test]
fn an_insecure_server_is_refused_before_anything_is_sent() {
    let e = litor_lefa::Client::new("http://lefa.example", Some(TOKEN.into())).projects().unwrap_err();
    assert_eq!(e, LefaError::Insecure { server: "http://lefa.example".into() });
    assert!(is_secure_server("http://localhost:3000") && !is_secure_server("http://lefa.example"));
}
