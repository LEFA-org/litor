//! The contract with LEFA, read from LEFA itself: every file in LEFA's
//! `contracts/litor/` is a request its test suite made to the real server and
//! the answer it got (ids and times made stable). Each is played back to the
//! real client here, which must send that request (method and path) and read
//! that answer, success or error, as the right type or `LefaError`.
//!
//! LEFA's CI runs this against its own snapshots (job `litor-contract`), so a
//! server change that this client could not read fails there before it is
//! merged. Locally it looks for a LEFA checkout next to this one, or at
//! `LEFA_CONTRACT_DIR`; without one it is skipped, unless
//! `LITOR_REQUIRE_CONTRACT=1`. A snapshot this file does not know is a
//! failure: a new route or answer is taught here first.

mod common;

use common::{Mock, Reply};
use litor_lefa::*;
use serde_json::Value;
use std::collections::BTreeMap;
use std::path::PathBuf;

const TOKEN: &str = "lefa_contract_token_000000000";

struct Exchange {
    method: String,
    target: String,
    request_headers: BTreeMap<String, String>,
    status: u16,
    headers: Vec<(String, String)>,
    content_type: &'static str,
    body: Vec<u8>,
    json: Value,
}

impl Exchange {
    /// The project id the request named (`/api/litor/v1/projects/<id>/…`).
    fn project(&self) -> String {
        self.target.split('/').nth(5).unwrap_or_default().split('?').next().unwrap().to_owned()
    }

    /// The path segment after `projects/<id>/<what>/`, e.g. a revision number or comment id.
    fn segment(&self, n: usize) -> String {
        self.target.split('?').next().unwrap().split('/').nth(n).unwrap_or_default().to_owned()
    }

    fn query(&self, key: &str) -> Option<String> {
        let (_, q) = self.target.split_once('?')?;
        q.split('&').find_map(|kv| kv.split_once('=').filter(|(k, _)| *k == key).map(|(_, v)| v.to_owned()))
    }

    fn reply(&self) -> Reply {
        let mut r = Reply::bytes(self.status, self.content_type, self.body.clone());
        for (k, v) in &self.headers {
            r = r.with_header(k, v);
        }
        r
    }
}

fn dir() -> Option<PathBuf> {
    if let Ok(d) = std::env::var("LEFA_CONTRACT_DIR") {
        return Some(PathBuf::from(d));
    }
    let sibling = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../lefa/contracts/litor");
    sibling.is_dir().then_some(sibling)
}

fn load() -> Option<BTreeMap<String, Exchange>> {
    let Some(dir) = dir().filter(|d| d.is_dir()) else {
        assert!(std::env::var("LITOR_REQUIRE_CONTRACT").as_deref() != Ok("1"), "LITOR_REQUIRE_CONTRACT=1 but no LEFA contracts were found (set LEFA_CONTRACT_DIR)");
        eprintln!("skipped: no LEFA checkout with contracts/litor (set LEFA_CONTRACT_DIR)");
        return None;
    };
    let mut out = BTreeMap::new();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().and_then(|e| e.to_str()) != Some("json") {
            continue;
        }
        let v: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        let res = &v["response"];
        let mut headers = Vec::new();
        let mut content_type: &'static str = "text/plain";
        for (k, h) in res["headers"].as_object().unwrap() {
            let h = h.as_str().unwrap();
            match k.as_str() {
                "content-type" => {
                    content_type = match h {
                        "application/json" => "application/json",
                        "application/octet-stream" => "application/octet-stream",
                        "application/xml" => "application/xml",
                        other => panic!("{}: content type {other} not known here", path.display()),
                    }
                }
                _ => headers.push((k.clone(), h.to_owned())),
            }
        }
        let body = if let Some(t) = res["bodyText"].as_str() {
            t.as_bytes().to_vec()
        } else if res["bodyBase64"].is_string() {
            panic!("{}: binary bodies are not read here yet", path.display());
        } else if res["body"].is_null() {
            Vec::new()
        } else {
            res["body"].to_string().into_bytes()
        };
        let request_headers = v["request"]["headers"].as_object().map(|o| o.iter().map(|(k, v)| (k.clone(), v.as_str().unwrap().to_owned())).collect()).unwrap_or_default();
        out.insert(v["name"].as_str().unwrap().to_owned(), Exchange {
            method: v["request"]["method"].as_str().unwrap().to_owned(),
            target: v["request"]["target"].as_str().unwrap().to_owned(),
            request_headers,
            status: res["status"].as_u64().unwrap() as u16,
            headers,
            content_type,
            body,
            json: res["body"].clone(),
        });
    }
    assert!(!out.is_empty(), "no snapshots in {}", dir.display());
    Some(out)
}

/// Play one snapshot back: the client must ask for the same method and
/// path, and its result is handed to `check`.
fn play<T>(ex: &Exchange, call: impl FnOnce(&Client) -> T) -> T {
    let mock = Mock::start({
        let reply = ex.reply();
        move |_| reply.clone()
    });
    let out = call(&mock.client(Some(TOKEN)));
    let req = mock.only();
    assert_eq!(req.method, ex.method, "{}", ex.target);
    let path = |t: &str| t.split('?').next().unwrap().to_owned();
    assert_eq!(path(&req.target), path(&ex.target), "the client asked for another route");
    out
}

/// What every error answer must turn into: the server's own sentence, and
/// the variant its status means.
fn error_of(ex: &Exchange, e: LefaError) -> LefaError {
    let sentence = ex.json["error"].as_str().expect("an error answer has a sentence");
    assert_eq!(e.said(), Some(sentence), "{e:?}");
    assert_eq!(e.status(), Some(ex.status), "{e:?}");
    assert!(ex.json["code"].is_string(), "every error has a code");
    match ex.status {
        401 => assert!(e.is_unauthorized(), "{e:?}"),
        404 => assert!(matches!(e, LefaError::NotFound { .. }) && !e.is_unsupported(), "{e:?}"),
        _ => {}
    }
    e
}

fn ok<T: std::fmt::Debug>(name: &str, r: Result<T, LefaError>) -> T {
    r.unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn err<T: std::fmt::Debug>(name: &str, ex: &Exchange, r: Result<T, LefaError>) -> LefaError {
    match r {
        Ok(v) => panic!("{name}: expected an error, got {v:?}"),
        Err(e) => error_of(ex, e),
    }
}

fn png() -> MediaFile {
    MediaFile::new("shot.png", vec![0x89, b'P', b'N', b'G'])
}

#[test]
fn every_snapshot_reads_through_the_client() {
    let Some(all) = load() else { return };
    let mut unknown = Vec::new();
    for (name, ex) in &all {
        let n = name.as_str();
        let p = ex.project();
        match n {
            // ── Account
            "me" | "me_no_handle" => {
                let me = ok(n, play(ex, |c| c.me()));
                assert!(!me.token.name.is_empty());
                assert_eq!(me.user.handle.is_empty(), n == "me_no_handle", "a member without a handle reads as an empty one");
            }
            "unauthorized" => drop(err(n, ex, play(ex, |c| c.me()))),
            "unauthorized_projects" => drop(err(n, ex, play(ex, |c| c.projects()))),
            "token_revoke" => ok(n, play(ex, |c| c.revoke_token())),
            "exchange" => assert!(ok(n, play(ex, |c| c.exchange("code", "verifier"))).starts_with("lefa_")),
            "exchange_bad_code" => drop(err(n, ex, play(ex, |c| c.exchange("code", "verifier")))),

            // ── Projects
            "projects" => assert!(!ok(n, play(ex, |c| c.projects())).is_empty()),
            "project" | "project_rename" | "project_create" | "idempotent_first" => {
                let pr = match n {
                    "project" => ok(n, play(ex, |c| c.project(&p))),
                    "project_rename" => ok(n, play(ex, |c| c.rename_project(&p, "Castle on the hill"))),
                    _ => ok(n, play(ex, |c| c.create_project("Castle"))),
                };
                assert_eq!(pr.id, ex.json["project"]["id"].as_str().unwrap());
            }
            "project_not_found" => drop(err(n, ex, play(ex, |c| c.project(&p)))),
            "project_create_untitled" | "too_large" | "idempotency_mismatch" => drop(err(n, ex, play(ex, |c| c.create_project("x")))),
            "publish" => {
                let pr = ok(n, play(ex, |c| c.publish(&p, Publish { revision: 2, visibility: Visibility::Public, note: None })));
                assert_eq!((pr.status, pr.current_revision), (ProjectStatus::Published, Some(2)));
            }
            "publish_not_ready" => {
                let e = err(n, ex, play(ex, |c| c.publish(&p, Publish { revision: 3, visibility: Visibility::Public, note: None })));
                assert!(matches!(e, LefaError::NotReady { .. }), "{e:?}");
            }

            // ── Revisions
            "revisions" => assert!(ok(n, play(ex, |c| c.revisions(&p))).len() >= 2),
            "revision" | "revision_failed" => {
                let id = ex.query("id").unwrap();
                let r = ok(n, play(ex, |c| c.revision(&p, &id)));
                assert_eq!(r.id, id);
                if n == "revision_failed" {
                    assert!(r.is_cancelled(), "{r:?}");
                }
            }
            "revision_upload" | "revision_upload_sync" | "revision_upload_current" => {
                let up = ok(n, play(ex, |c| c.upload_revision(&p, b"0 FILE castle.ldr", "castle.ldr", None, false, None, false)));
                assert_eq!(up.revision.status, RevisionStatus::Uploaded);
                assert!(up.status_url.starts_with("/api/litor/v1/projects/") && up.page.starts_with("/projects/"));
            }
            "revision_conflict" => {
                let e = err(n, ex, play(ex, |c| c.upload_revision(&p, b"0 FILE castle.ldr", "castle.ldr", None, false, Some(1), false)));
                assert!(matches!(&e, LefaError::Conflict { latest, .. } if latest.number == 2), "{e:?}");
            }
            "revision_retry" | "revision_retry_waiting" => {
                let r = ok(n, play(ex, |c| c.retry_conversion(&p, 3)));
                assert!(r.status.is_pending(), "{r:?}");
            }
            "revision_cancel" => assert!(ok(n, play(ex, |c| c.cancel_conversion(&p, 3))).is_cancelled()),
            "revision_cancel_converted" => drop(err(n, ex, play(ex, |c| c.cancel_conversion(&p, 2)))),
            "revision_retry_converted" => drop(err(n, ex, play(ex, |c| c.retry_conversion(&p, 2)))),
            "revision_source" => {
                let (file, bytes) = ok(n, play(ex, |c| c.download_source(&p, 1)));
                assert_eq!((file.as_str(), bytes), ("castle.ldr", ex.body.clone()));
            }
            "revision_source_not_found" => drop(err(n, ex, play(ex, |c| c.download_source(&p, 9)))),

            // ── Pins and feedback
            "pin_impact" => {
                let i = ok(n, play(ex, |c| c.pin_impact(&p, 2)));
                assert_eq!(i.total as usize, i.pins.len());
                assert_eq!(i.stay + i.moves + i.orphaned, i.total);
            }
            "pin_impact_local" => {
                let parts = [LocalPart { id: 1, part: "3001".into(), color: 15, transform: [0.0; 16] }];
                let i = ok(n, play(ex, |c| c.pin_impact_local(&p, &parts)));
                assert_eq!((i.to, i.stay + i.moves + i.orphaned), (None, i.total));
            }
            "pin_impact_bad" => drop(err(n, ex, play(ex, |c| c.pin_impact(&p, 2)))),
            "feedback" | "feedback_before_publish" | "feedback_revision" => {
                let rev = ex.query("revision").map(|r| r.parse().unwrap());
                let rows = ok(n, play(ex, |c| c.feedback(&p, rev)));
                assert_eq!(rows.len(), ex.json["feedback"].as_array().unwrap().len());
                // the u64 part id comes through whole
                if n == "feedback" {
                    assert!(rows.iter().any(|f| f.status == FeedbackStatus::NeedsReview));
                }
            }
            "feedback_unchanged" => {
                let etag = ex.request_headers.get("if-none-match").cloned();
                assert_eq!(ok(n, play(ex, |c| c.feedback_fresh(&p, None, etag.as_deref()))), Fresh::Unchanged);
            }
            "feedback_bad_revision" => drop(err(n, ex, play(ex, |c| c.feedback(&p, Some(1))))),
            "feedback_reply" => {
                let cid = ex.segment(7);
                let r = ok(n, play(ex, |c| c.reply(&p, &cid, "Fixed in the next version")));
                assert_eq!((r.body.as_str(), r.author.as_str()), ("Fixed in the next version", "Ana"));
            }
            "feedback_reply_empty" => drop(err(n, ex, play(ex, |c| c.reply(&p, &ex.segment(7), " ")))),
            "feedback_resolve" => {
                let f = ok(n, play(ex, |c| c.set_feedback_status(&p, &ex.segment(7), FeedbackStatus::Resolved)));
                assert_eq!(f.status, FeedbackStatus::Resolved);
            }
            "feedback_reattach" => {
                let f = ok(n, play(ex, |c| c.reattach_feedback_at(&p, &ex.segment(7), u64::MAX, [0.0, 8.0, 0.0], Some([0.0, 1.0, 0.0]))));
                assert_eq!((f.part, f.status), (Some(u64::MAX), FeedbackStatus::Open), "a u64 part id survives the round trip");
            }
            "feedback_reattach_not_in_review" | "feedback_comment_not_found" => drop(err(n, ex, play(ex, |c| c.reattach_feedback(&p, &ex.segment(7), 1)))),

            // ── Photos, instructions, parts
            "media_gallery" | "media_post_draft" => {
                let to = if n == "media_gallery" { MediaTarget::Gallery } else { MediaTarget::PostDraft };
                let m = ok(n, play(ex, |c| c.upload_media(&p, &[png()], to)));
                assert_eq!(m.post.is_some(), n == "media_post_draft");
                assert!(!m.media.is_empty());
            }
            "media_bad_target" => drop(err(n, ex, play(ex, |c| c.upload_media(&p, &[png()], MediaTarget::Gallery)))),
            "instructions" => assert!(ok(n, play(ex, |c| c.put_instructions(&p, b"%PDF-1.4"))).bytes > 0),
            "instructions_not_pdf" => drop(err(n, ex, play(ex, |c| c.put_instructions(&p, b"hello")))),
            "wanted" => {
                let req = WantedRequest { name: None, revision: Some(2), lines: vec![WantedLine { part: "3001".into(), color: 4, qty: 3 }] };
                assert!(ok(n, play(ex, |c| c.create_wanted(&p, &req))).url.starts_with("/library/wanted/"));
            }
            "wanted_unlinked" | "wanted_bad_line" => {
                let req = WantedRequest { name: None, revision: None, lines: vec![WantedLine { part: "3023".into(), color: 14, qty: 4 }] };
                let r = play(ex, |c| c.create_wanted_unlinked(&req));
                if n == "wanted_unlinked" {
                    assert!(ok(n, r).url.starts_with("/library/wanted/"));
                } else {
                    drop(err(n, ex, r));
                }
            }
            _ => unknown.push(n.to_owned()),
        }
    }
    assert!(unknown.is_empty(), "LEFA answered something this client has not been taught (add it here): {unknown:?}");
}
