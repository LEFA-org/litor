//! Against a real LEFA, when one is named:
//!
//! ```sh
//! LEFA_URL=http://localhost:3000 LEFA_TOKEN=lefa_… cargo test -p litor_lefa --test live -- --nocapture
//! ```
//!
//! Skipped (and passing) when either variable is unset, so the suite runs
//! anywhere. Without more, read-only: `GET /me` and `GET /projects`.
//!
//! `LEFA_LIVE_WRITE=1` adds the flows that write: each makes its own
//! projects ("Litor live …") and uploads small LDraw models, so point it at a
//! development LEFA with its worker running (conversions must finish).
//! `LEFA_TOKEN_B`, a second token of the same account (a second Mac), adds
//! the two-Mac test: both sync the same project, meet a conflict and go on
//! top of each other. `LEFA_WEB_EMAIL` and `LEFA_WEB_PASSWORD`, the same
//! account's sign-in on the web, add the pin test: pins are written on the
//! web, so it signs in there to pin three bricks. Each of those needs the
//! newer routes (retry, cancel, pin impact, Wanted without a project, the
//! feedback ETag): against a LEFA without them it fails, as it should.
//!
//! A whole run uploads about fifteen models, and LEFA takes 30 an hour from
//! one person: run it once an hour, or restart a development LEFA between
//! runs (the count is kept in memory).
//!
//! ```sh
//! LEFA_URL=http://localhost:3000 LEFA_TOKEN=lefa_… LEFA_TOKEN_B=lefa_… LEFA_LIVE_WRITE=1 \
//!   LEFA_WEB_EMAIL=samples@lefa.local LEFA_WEB_PASSWORD=lefa-demo-1 \
//!   cargo test -p litor_lefa --test live -- --nocapture --test-threads=1
//! ```

use std::time::{Duration, Instant};

use litor_lefa::{Client, Fresh, LefaError, LocalPart, PinOutcome, Revision, RevisionStatus, WantedLine, WantedRequest};

fn reading() -> Option<Client> {
    let (Ok(url), Ok(token)) = (std::env::var("LEFA_URL"), std::env::var("LEFA_TOKEN")) else {
        eprintln!("skipped: set LEFA_URL and LEFA_TOKEN to talk to a real LEFA");
        return None;
    };
    Some(Client::new(url, Some(token)))
}

fn writing() -> Option<Client> {
    let client = reading()?;
    if std::env::var("LEFA_LIVE_WRITE").as_deref() != Ok("1") {
        eprintln!("skipped: set LEFA_LIVE_WRITE=1 for the flows that write");
        return None;
    }
    Some(client)
}

fn stamp() -> String {
    let t = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
    format!("{}-{}", t.as_secs(), t.subsec_nanos() % 1_000_000)
}

/// A one-brick LDraw model, its brick at `x`: a different file for each `x`.
fn model(x: i32) -> Vec<u8> {
    format!("0 FILE model.ldr\n0 Name: model.ldr\n1 4 {x} 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 1 {x} -24 0 1 0 0 0 1 0 0 0 1 3001.dat\n").into_bytes()
}

/// Until LEFA has finished converting it, one way or the other.
fn settled(client: &Client, project: &str, id: &str) -> Revision {
    let start = Instant::now();
    loop {
        let r = client.revision(project, id).expect("GET revision");
        if !r.status.is_pending() {
            return r;
        }
        assert!(start.elapsed() < Duration::from_secs(120), "v{} still {:?} after two minutes: is the worker running?", r.number, r.status);
        std::thread::sleep(Duration::from_millis(300));
    }
}

#[test]
fn a_real_lefa_says_who_we_are_and_lists_projects() {
    let Some(client) = reading() else { return };
    let me = client.me().expect("GET /me");
    eprintln!("signed in as @{} ({}) with token '{}'", me.user.handle, me.user.display_name, me.token.name);
    let projects = client.projects().expect("GET /projects");
    eprintln!("{} projects", projects.len());
    for p in projects.iter().take(10) {
        eprintln!(
            "  {}  {:?}  {}  latest {:?}",
            p.id,
            p.status,
            p.title,
            p.latest_revision.as_ref().map(|r| r.number)
        );
    }
}

/// LITOR-11-11: a failed conversion converts again, a waiting one is
/// cancelled and stays cancelled (the worker does not finish it anyway),
/// and a cancelled one converts again.
#[test]
fn a_real_lefa_converts_again_and_cancels_conversions() {
    let Some(client) = writing() else { return };
    let project = client.create_project(&format!("Litor live conversions {}", stamp())).expect("POST /projects");
    let p = project.id.as_str();

    // v1 cannot be converted; Retry converts the same upload again.
    let bad = client.upload_revision(p, b"not a model", "broken.ldr", None, false, None, false).expect("upload v1");
    let failed = settled(&client, p, &bad.revision.id);
    assert_eq!(failed.status, RevisionStatus::Failed);
    assert!(!failed.is_cancelled());
    let again = client.retry_conversion(p, 1).expect("retry v1");
    assert_eq!((again.number, again.status.is_pending()), (1, true), "{again:?}");
    let failed = settled(&client, p, &bad.revision.id);
    assert_eq!(failed.status, RevisionStatus::Failed, "still a bad file");
    assert_eq!(client.revisions(p).unwrap().len(), 1, "converted again, not uploaded again");

    // v2 and v3 go up together; the worker takes one job at a time, so v3
    // waits while v2 converts. Cancel v3.
    let v2 = client.upload_revision(p, &model(0), "model.ldr", None, false, Some(1), false).expect("upload v2");
    let v3 = client.upload_revision(p, &model(20), "model.ldr", None, false, Some(2), false).expect("upload v3");
    match client.cancel_conversion(p, 3) {
        Ok(r) => {
            assert!(r.is_cancelled(), "{r:?}");
            std::thread::sleep(Duration::from_secs(3));
            let later = client.revision(p, &v3.revision.id).unwrap();
            assert!(later.is_cancelled(), "the worker left it cancelled: {later:?}");
            eprintln!("v3 cancelled while it waited, and stayed cancelled");
        }
        // The worker was quicker: then there is nothing to cancel.
        Err(LefaError::Server { status: 409, message }) => eprintln!("v3 converted before the cancel: {message}"),
        Err(e) => panic!("cancel v3: {e}"),
    }
    assert_eq!(settled(&client, p, &v2.revision.id).status, RevisionStatus::Ready);
    let v3_now = settled(&client, p, &v3.revision.id);
    if v3_now.is_cancelled() {
        client.retry_conversion(p, 3).expect("retry the cancelled v3");
        assert_eq!(settled(&client, p, &v3.revision.id).status, RevisionStatus::Ready, "a cancelled conversion converts again");
    }
    // Nothing left to cancel on a converted revision; LEFA says so, it is
    // not an old server.
    let e = client.cancel_conversion(p, 2).unwrap_err();
    assert_eq!(e.status(), Some(409), "{e:?}");
    assert!(!e.is_unsupported());
    assert!(client.cancel_conversion(p, 99).unwrap_err().said().is_some(), "an unknown version is LEFA's 404, with its sentence");
}

// -- the web, for what the Litor API does not do: pins are written on LEFA --

/// A web session as the account's person: `LEFA_WEB_EMAIL` and
/// `LEFA_WEB_PASSWORD` (the seed's `lefa-demo-1`), through the web's own
/// sign-in action.
fn web_session(base: &str) -> Option<String> {
    let (Ok(email), Ok(password)) = (std::env::var("LEFA_WEB_EMAIL"), std::env::var("LEFA_WEB_PASSWORD")) else { return None };
    let (content_type, body) = litor_lefa::multipart::Multipart::new()
        .text("__args", r#"{"json":[null,{"__form":0}]}"#)
        .text("__0:email", &email)
        .text("__0:password", &password)
        .finish();
    let response = web()
        .post(&format!("{base}/api/rpc/auth/login"))
        .header("x-lefa-rpc", "1")
        .header("Content-Type", &content_type)
        .send(&body[..])
        .expect("the web's sign-in");
    let cookie = response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .find_map(|c| c.strip_prefix("lefa_session=").map(|rest| rest.split(';').next().unwrap_or("").to_owned()))
        .expect("signed in on the web: check LEFA_WEB_EMAIL and LEFA_WEB_PASSWORD");
    Some(format!("lefa_session={cookie}"))
}

fn web() -> ureq::Agent {
    ureq::Agent::new_with_config(ureq::Agent::config_builder().http_status_as_error(false).max_redirects(0).build())
}

/// A revision's `parts.json`, as the web's viewer reads it.
fn parts_json(base: &str, cookie: &str, revision_id: &str) -> serde_json::Value {
    let mut r = web().get(&format!("{base}/api/revisions/{revision_id}/parts.json")).header("Cookie", cookie).call().unwrap();
    assert_eq!(r.status().as_u16(), 200, "parts.json of {revision_id}");
    serde_json::from_slice(&r.body_mut().read_to_vec().unwrap()).unwrap()
}

/// A 3D comment on the project, pinned to `part` of the revision, as the
/// web's viewer makes one.
fn pin(base: &str, cookie: &str, project: &str, revision_id: &str, part: &str, body: &str) {
    let input = serde_json::json!({ "json": [{
        "target": { "kind": "project", "id": project }, "revisionId": revision_id, "body": body,
        "partId": part, "localPoint": [0, 0, 0], "localNormal": [0, 1, 0],
        "camera": { "position": [0, 0, 300], "target": [0, 0, 0], "fov": 40 }, "pose": null
    }] });
    let mut r = web()
        .post(&format!("{base}/api/rpc/annotations/addAnnotation"))
        .header("x-lefa-rpc", "1")
        .header("Cookie", cookie)
        .header("Content-Type", "application/json")
        .send(input.to_string().as_bytes())
        .unwrap();
    let answer: serde_json::Value = serde_json::from_slice(&r.body_mut().read_to_vec().unwrap()).unwrap();
    assert_eq!(answer.pointer("/json/data/ok"), Some(&serde_json::Value::Bool(true)), "{answer}");
}

/// LITOR-11-12: what Publish would do to the pins, for a revision and for a
/// model not uploaded yet — and that Publish then does just that.
#[test]
fn a_real_lefa_says_what_publishing_does_to_the_pins_and_publish_does_it() {
    let Some(client) = writing() else { return };
    let Some(cookie) = web_session(client.base_url()) else {
        eprintln!("skipped: set LEFA_WEB_EMAIL and LEFA_WEB_PASSWORD (the account of LEFA_TOKEN) so the test can pin comments on the web");
        return;
    };
    let base = client.base_url().to_owned();
    let project = client.create_project(&format!("Litor live pins {}", stamp())).unwrap();
    let p = project.id.as_str();
    // Nothing current yet: no pins to move.
    assert_eq!(client.pin_impact_local(p, &[]).unwrap().from, None);

    // v1: three bricks, converted and current (the first one is).
    let three = b"0 FILE model.ldr\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 1 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 14 0 -48 0 1 0 0 0 1 0 0 0 1 3001.dat\n";
    let v1 = client.upload_revision(p, three, "model.ldr", None, false, None, false).unwrap();
    assert_eq!(settled(&client, p, &v1.revision.id).status, RevisionStatus::Ready);
    assert_eq!(client.project(p).unwrap().current_revision, Some(1));
    let parts = parts_json(&base, &cookie, &v1.revision.id);
    let designations: Vec<String> = parts["parts"].as_array().unwrap().iter().map(|d| d["designation"].as_str().unwrap().to_owned()).collect();
    let local: Vec<LocalPart> = parts["instances"]
        .as_array()
        .unwrap()
        .iter()
        .map(|i| {
            let mut transform = [0f32; 16];
            for (slot, x) in transform.iter_mut().zip(i["transform"].as_array().unwrap()) {
                *slot = x.as_f64().unwrap() as f32;
            }
            LocalPart {
                id: i["id"].as_str().unwrap().parse().unwrap(),
                part: designations[i["part"].as_u64().unwrap() as usize].clone(),
                color: i["color"].as_u64().unwrap() as u16,
                transform,
            }
        })
        .collect();
    assert_eq!(local.len(), 3);
    for (n, part) in local.iter().enumerate() {
        pin(&base, &cookie, p, &v1.revision.id, &part.id.to_string(), &format!("Pin on brick {}", n + 1));
    }

    // Publishing v1 again moves nothing.
    let same = client.pin_impact(p, 1).unwrap();
    assert_eq!((same.from, same.total, same.stay), (Some(1), 3, 3));
    // This Mac's model: the first brick as it was, the second moved 8 mm,
    // the third gone.
    let mut edited = local.clone();
    edited[1].transform[12] += 8.0;
    edited.truncate(2);
    let here = client.pin_impact_local(p, &edited).unwrap();
    assert_eq!((here.from, here.to, here.stay, here.moves, here.orphaned), (Some(1), None, 1, 1, 1), "{here:?}");
    let outcome = |i: &litor_lefa::PinImpact, part: u64| i.pins.iter().find(|x| x.part == Some(part)).map(|x| (x.outcome, x.reason.clone()));
    assert_eq!(outcome(&here, local[0].id), Some((PinOutcome::Stay, "carried".into())));
    assert_eq!(outcome(&here, local[1].id), Some((PinOutcome::Move, "moved".into())));
    assert_eq!(outcome(&here, local[2].id), Some((PinOutcome::Orphaned, "removed".into())));

    // Sync that model as v2 and ask about v2: then publish it, and the pins
    // end up as the preview said.
    let moved = b"0 FILE model.ldr\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 1 20 -24 0 1 0 0 0 1 0 0 0 1 3001.dat\n";
    let v2 = client.upload_revision(p, moved, "model.ldr", None, false, Some(1), false).unwrap();
    assert_eq!(settled(&client, p, &v2.revision.id).status, RevisionStatus::Ready);
    let preview = client.pin_impact(p, 2).unwrap();
    assert_eq!((preview.from, preview.to, preview.ready, preview.total), (Some(1), Some(2), true, 3));
    client.publish(p, litor_lefa::Publish { revision: 2, visibility: litor_lefa::Visibility::Private, note: None }).unwrap();
    let after = client.feedback(p, Some(2)).unwrap();
    for pin in &preview.pins {
        let row = after.iter().find(|f| f.comment_id == pin.comment_id).expect("the pin went to v2");
        let reason = row.rebase.as_ref().map(|r| r.reason.clone()).unwrap_or_default();
        assert_eq!(reason, pin.reason, "pin #{} was said to be {:?}", pin.number, pin.outcome);
        let needs_review = row.status == litor_lefa::FeedbackStatus::NeedsReview;
        assert_eq!(needs_review, pin.outcome != PinOutcome::Stay, "pin #{}", pin.number);
    }
    eprintln!(
        "pins: this Mac's edit would keep {}, move {}, orphan {}; v2's preview ({} stay, {} move, {} orphaned) is what Publish did",
        here.stay, here.moves, here.orphaned, preview.stay, preview.moves, preview.orphaned
    );
}

/// LITOR-12-07: the feedback list's ETag, and 304 while nothing changed.
#[test]
fn a_real_lefa_answers_unchanged_feedback_with_304() {
    let Some(client) = writing() else { return };
    let project = client.projects().unwrap().into_iter().next().expect("a project");
    let Fresh::Changed { rows, etag } = client.feedback_fresh(&project.id, None, None).expect("GET feedback") else {
        panic!("no ETag sent, so rows")
    };
    let etag = etag.expect("LEFA sends an ETag");
    assert_eq!(client.feedback_fresh(&project.id, None, Some(&etag)).unwrap(), Fresh::Unchanged);
    let Fresh::Changed { rows: again, .. } = client.feedback_fresh(&project.id, None, Some("\"not-it\"")).unwrap() else {
        panic!("another ETag is rows")
    };
    assert_eq!(rows, again);
    eprintln!("{}: {} rows, then 304 for {etag}", project.title, rows.len());
}

/// LITOR-12-11: a Wanted list for a model on no project.
#[test]
fn a_real_lefa_makes_a_wanted_list_without_a_project() {
    let Some(client) = writing() else { return };
    let request = WantedRequest {
        name: Some(format!("Litor live parts {}", stamp())),
        revision: None,
        lines: vec![WantedLine { part: "3001".into(), color: 4, qty: 6 }, WantedLine { part: "3023".into(), color: 0, qty: 2 }],
    };
    let wanted = client.create_wanted_unlinked(&request).expect("POST /wanted");
    assert!(wanted.url.starts_with("/library/wanted/"), "{}", wanted.url);
    eprintln!("Wanted list at {}", client.absolute(&wanted.url));
}

/// LITOR-11-14, as far as a test can: two Macs signed in to one account
/// (two device tokens) sync the same project. The one behind meets a
/// conflict that stores nothing, takes LEFA's copy and goes on top of it;
/// "upload anyway" goes over; and two syncs at the same moment from the
/// same base end in one revision and one conflict, never two revisions
/// with the same base. Syncs never make a revision current once there is
/// one. Real Macs on real networks stay a person's test.
#[test]
fn two_macs_sync_one_project_meet_a_conflict_and_go_on_top() {
    let Some(a) = writing() else { return };
    let Ok(token_b) = std::env::var("LEFA_TOKEN_B") else {
        eprintln!("skipped: set LEFA_TOKEN_B, a second token of the same account, for the two-Mac test");
        return;
    };
    let b = a.with_token(Some(token_b));
    let (me_a, me_b) = (a.me().unwrap(), b.me().unwrap());
    assert_eq!(me_a.user.id, me_b.user.id, "one account");
    assert_ne!(me_a.token.prefix, me_b.token.prefix, "two devices");

    // Mac A makes the project and syncs v1.
    let project = a.create_project(&format!("Litor live two Macs {}", stamp())).unwrap();
    let p = project.id.as_str();
    let v1 = a.upload_revision(p, &model(0), "model.ldr", None, false, None, false).unwrap();
    assert_eq!(v1.revision.number, 1);
    settled(&a, p, &v1.revision.id);

    // Mac B opens it from LEFA (Download & open) and syncs its edit as v2.
    let listed = b.projects().unwrap().into_iter().find(|x| x.id == p).expect("B sees the project");
    assert_eq!(listed.latest_revision.map(|r| r.number), Some(1));
    let (_, bytes) = b.download_source(p, 1).unwrap();
    assert_eq!(bytes, model(0), "B has what A uploaded");
    let v2 = b.upload_revision(p, &model(40), "model.ldr", None, false, Some(1), false).unwrap();
    assert_eq!(v2.revision.number, 2);

    // Mac A, still on v1, syncs its own edit: a conflict, and nothing stored.
    match a.upload_revision(p, &model(80), "model.ldr", None, false, Some(1), false) {
        Err(LefaError::Conflict { latest, .. }) => assert_eq!(latest.number, 2),
        other => panic!("A should meet B's v2: {other:?}"),
    }
    assert_eq!(a.revisions(p).unwrap().len(), 2, "the conflict stored nothing");

    // A takes LEFA's v2 and goes on top of it: v3.
    let (_, theirs) = a.download_source(p, 2).unwrap();
    assert_eq!(theirs, model(40));
    let v3 = a.upload_revision(p, &model(80), "model.ldr", None, false, Some(2), false).unwrap();
    assert_eq!(v3.revision.number, 3);

    // B, on v2, chooses "upload anyway": it goes over as v4.
    assert!(matches!(b.upload_revision(p, &model(120), "model.ldr", None, false, Some(2), false), Err(LefaError::Conflict { .. })));
    let v4 = b.upload_revision(p, &model(120), "model.ldr", None, false, Some(2), true).unwrap();
    assert_eq!(v4.revision.number, 4);

    // Both sync at once from v4: one gets v5, the other is told about it.
    let race = |client: Client, x: i32| {
        let id = project.id.clone();
        std::thread::spawn(move || client.upload_revision(&id, &model(x), "model.ldr", None, false, Some(4), false))
    };
    let (ra, rb) = (race(a.clone(), 160), race(b.clone(), 200));
    let results = [ra.join().unwrap(), rb.join().unwrap()];
    let won: Vec<u32> = results.iter().filter_map(|r| r.as_ref().ok()).map(|u| u.revision.number).collect();
    let lost: Vec<u32> = results.iter().filter_map(|r| if let Err(LefaError::Conflict { latest, .. }) = r { Some(latest.number) } else { None }).collect();
    assert_eq!((won.as_slice(), lost.as_slice()), (&[5][..], &[5][..]), "{results:?}");

    let revisions = a.revisions(p).unwrap();
    assert_eq!(revisions.iter().map(|r| r.number).collect::<Vec<_>>(), [5, 4, 3, 2, 1], "newest first, no gaps, no doubles");
    for r in &revisions {
        settled(&a, p, &r.id);
    }
    // The first converted revision became current (the project had none);
    // no sync after it changed what others see.
    assert_eq!(b.project(p).unwrap().current_revision, Some(1));
    eprintln!("two Macs: v1 A, v2 B, A's conflict at v2 then v3 on top, B forced v4, a race at v4 gave v5 to one and a conflict to the other");
}
