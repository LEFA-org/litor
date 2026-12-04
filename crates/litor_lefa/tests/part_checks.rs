//! `GET /projects/:id/part-checks`, against a stand-in server: the contract
//! in `docs/part-checks.md`, read as leniently as the crate's other routes,
//! and a LEFA that has no such route is "no checks", never a failure.

mod common;

use common::{Mock, Reply};
use litor_lefa::*;
use serde_json::json;

const P: &str = "8a3c7d2e-1111-4000-8000-000000000001";
const TOKEN: &str = "lefa_abc123";

fn answer() -> serde_json::Value {
    json!({
        "revision": 12, "checked_at": "2026-12-04T03:12:00Z", "source": "bricklink",
        "lines": [
            { "part": "3001", "color": 4, "bl_part": "3001", "bl_color": 5, "quantity": 12, "status": "ok", "note": "", "substitute": null },
            { "part": "3622", "color": 14, "bl_part": "3622", "bl_color": 3, "quantity": 2, "status": "scarce", "note": "Only 3 lots for sale" },
            { "part": "3023", "color": 71, "bl_part": "3023", "bl_color": 86, "quantity": 4, "status": "unavailable", "note": "Nobody sells it in this colour" },
            { "part": "3024", "color": 4, "bl_part": "3024", "bl_color": 5, "quantity": 1, "status": "substitute", "note": "Use 3023",
              "substitute": { "part": "3023", "color": 4 } }
        ]
    })
}

#[test]
fn a_normal_answer_is_asked_for_the_revision_and_read_whole() {
    let lefa = Mock::start(|_| Reply::json(200, answer()));
    let checks = lefa.client(Some(TOKEN)).part_checks(P, Some(12)).unwrap();
    let r = lefa.only();
    assert_eq!(r.method, "GET");
    assert!(r.target.ends_with(&format!("/projects/{P}/part-checks?revision=12")), "{}", r.target);
    assert_eq!(r.bearer(), Some(TOKEN));
    assert_eq!(r.header("idempotency-key"), None, "a read carries none");

    assert_eq!((checks.revision, checks.source.as_str(), checks.checked_at.as_str()), (Some(12), "bricklink", "2026-12-04T03:12:00Z"));
    let status: Vec<_> = checks.lines.iter().map(|l| l.status).collect();
    assert_eq!(status, [CheckStatus::Ok, CheckStatus::Scarce, CheckStatus::Unavailable, CheckStatus::Substitute]);
    assert_eq!((checks.lines[0].part.as_str(), checks.lines[0].color, checks.lines[0].bl_color, checks.lines[0].quantity), ("3001", Some(4), Some(5), Some(12)));
    assert_eq!(checks.lines[2].note, "Nobody sells it in this colour");
    assert_eq!(checks.lines[3].substitute, Some(Substitute { part: "3023".into(), color: Some(4) }));
    assert_eq!(checks.lines[0].substitute, None);
}

#[test]
fn without_a_revision_none_is_asked_for() {
    let lefa = Mock::start(|_| Reply::json(200, answer()));
    lefa.client(Some(TOKEN)).part_checks(P, None).unwrap();
    assert!(lefa.only().target.ends_with(&format!("/projects/{P}/part-checks")), "no query");
}

#[test]
fn missing_fields_default_and_unknown_ones_and_statuses_are_ignored() {
    let lefa = Mock::start(|_| {
        Reply::json(
            200,
            json!({
                "lines": [
                    { "part": "3001", "color": 4 },
                    { "part": "3002", "status": "back_ordered", "future_field": [1, 2], "note": null },
                    { "part": "3003", "status": "ok", "substitute": { "nonsense": true } }
                ],
                "added_later": { "x": 1 }
            }),
        )
    });
    let checks = lefa.client(Some(TOKEN)).part_checks(P, Some(3)).unwrap();
    assert_eq!(checks.revision, None, "the answer did not say which revision");
    assert_eq!(checks.checked_at, "");
    assert_eq!(checks.lines.len(), 3);
    assert_eq!(checks.lines[0].status, CheckStatus::Unknown);
    assert_eq!(checks.lines[0].quantity, None);
    assert_eq!(checks.lines[1].status, CheckStatus::Unknown, "a status this build has not heard of");
    assert_eq!(checks.lines[1].note, "");
    assert_eq!(checks.lines[2].substitute, None, "a stand-in that names nothing is none");
}

#[test]
fn an_answer_with_no_lines_is_an_empty_list_not_an_error() {
    let lefa = Mock::start(|_| Reply::json(200, json!({ "revision": 2, "checked_at": "2026-12-04T00:00:00Z", "source": "bricklink", "lines": [] })));
    let checks = lefa.client(Some(TOKEN)).part_checks(P, Some(2)).unwrap();
    assert!(checks.lines.is_empty());
}

#[test]
fn a_404_a_405_and_a_501_all_mean_no_checks() {
    // Hono's own 404 for a route it does not have.
    let old = Mock::start(|_| Reply::bytes(404, "text/plain", b"404 Not Found".to_vec()));
    let e = old.client(Some(TOKEN)).part_checks(P, Some(1)).unwrap_err();
    assert!(means_no_checks(&e), "{e:?}");
    // The route exists, and the project or revision has nothing.
    let none = Mock::start(|_| Reply::error(404, "No checks for this revision."));
    assert!(means_no_checks(&none.client(Some(TOKEN)).part_checks(P, Some(1)).unwrap_err()));
    let nope = Mock::start(|_| Reply::empty(405));
    assert!(means_no_checks(&nope.client(Some(TOKEN)).part_checks(P, Some(1)).unwrap_err()));
    let later = Mock::start(|_| Reply::error(501, "Not implemented yet."));
    assert!(means_no_checks(&later.client(Some(TOKEN)).part_checks(P, Some(1)).unwrap_err()));
}

#[test]
fn a_refused_token_and_a_server_fault_are_not_no_checks() {
    let refused = Mock::start(|_| Reply::error(401, "Missing or invalid token."));
    let e = refused.client(Some(TOKEN)).part_checks(P, Some(1)).unwrap_err();
    assert!(matches!(e, LefaError::Unauthorized { .. }) && !means_no_checks(&e));
    let broken = Mock::start(|_| Reply::error(500, "Boom"));
    assert!(!means_no_checks(&broken.client(Some(TOKEN)).part_checks(P, Some(1)).unwrap_err()));
    // A page that is not JSON at all is an unreadable answer, not "no checks".
    let html = Mock::start(|_| Reply::bytes(200, "text/html", b"<html>hello</html>".to_vec()));
    let e = html.client(Some(TOKEN)).part_checks(P, Some(1)).unwrap_err();
    assert!(matches!(e, LefaError::Invalid { .. }) && !means_no_checks(&e), "{e:?}");
}
