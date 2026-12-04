//! The web check on the parts list: what LEFA's web side found out about the
//! parts of the synced revision. Asked for only on a press; shown per line
//! with its source and date; never given to a line it was not made for; and
//! put to the person before a Wanted list is made, with a choice for the lines
//! that cannot be had.
//!
//! LEFA is a stand-in server on a socket this test opens. Skips itself
//! without a GPU or the LDraw library.

#[path = "../../../crates/litor_lefa/tests/common/mod.rs"]
mod mock;
mod support;

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_desktop::app::LitorApp;
use litor_desktop::app::command::Command;
use litor_desktop::ui::parts_list::WebShown;
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};
use mock::{Mock, Reply};
use serde_json::json;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
const PROJECT: &str = "p1";
const REVISION: u32 = 7;

/// LDraw colours: 4 is red, 1 is blue, 14 is yellow, 15 is white.
fn model(app: &LitorApp, extra: bool) -> Option<Model> {
    let (brick, plate, thin) = (app.headless_find_part("3001")?, app.headless_find_part("3020")?, app.headless_find_part("3023")?);
    let mut parts = vec![(brick, 4), (brick, 4), (brick, 4), (brick, 1), (plate, 14), (thin, 15)];
    if extra {
        parts.push((brick, 14));
    }
    let mut model = Model::new();
    for (i, (part, colour)) in parts.into_iter().enumerate() {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, part, colour, Pos::from_cells(i as i32 * 8, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    }
    Some(model)
}

/// What LEFA answers for revision 7: red is fine, blue cannot be had (and 3002
/// in red is suggested), the yellow plate is scarce and said only in
/// BrickLink's numbers, and white 3023 is not in the check at all.
fn answer(revision: serde_json::Value) -> serde_json::Value {
    json!({
        "revision": revision, "checked_at": "2026-12-04T03:12:00Z", "source": "bricklink",
        "lines": [
            { "part": "3001", "color": 4, "bl_part": "3001", "bl_color": 5, "quantity": 3, "status": "ok", "note": "" },
            { "part": "3001", "color": 1, "bl_part": "3001", "bl_color": 7, "quantity": 1, "status": "unavailable", "note": "Not sold in blue",
              "substitute": { "part": "3002", "color": 4 } },
            { "bl_part": "3020", "bl_color": 3, "status": "scarce", "note": "Only 2 lots for sale" }
        ]
    })
}

fn me() -> litor_lefa::Me {
    serde_json::from_value(json!({
        "user": { "id": "u1", "handle": "creator", "displayName": "Creator", "avatarUrl": null },
        "token": { "name": "Litor", "prefix": "lefa_goo", "createdAt": "2026-11-29T03:00:00.000Z", "lastUsedAt": null }
    }))
    .unwrap()
}

fn checks_route(r: &mock::Request) -> bool {
    r.method == "GET" && r.target.contains("/part-checks")
}

/// The app with the list open on `model`, linked to `PROJECT` at `REVISION`
/// and synced, signed in to `lefa`.
fn open(lefa: &Mock) -> Option<Harness<'static, LitorApp>> {
    let mut harness = support::app(SIZE)?;
    let model = model(harness.state(), false)?;
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(litor_desktop::app::Tab::Build));
    harness.state_mut().headless_lefa_at(&lefa.base, me());
    harness.state_mut().headless_synced_at(PROJECT, REVISION);
    harness.state_mut().headless_parts_list_open();
    harness.run_steps(6);
    Some(harness)
}

fn wait_for_checks(harness: &mut Harness<'static, LitorApp>) {
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(10));
        harness.run_steps(1);
        if !harness.state_mut().headless_web_bar().running {
            harness.run_steps(3);
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no answer");
    }
}

fn rows(harness: &mut Harness<'static, LitorApp>) -> Vec<litor_desktop::ui::parts_list::RowView> {
    harness.state_mut().headless_parts_list().0
}

fn row<'a>(rows: &'a [litor_desktop::ui::parts_list::RowView], part: &str, colour: &str) -> &'a litor_desktop::ui::parts_list::RowView {
    rows.iter().find(|r| r.part == part && r.colour.contains(colour)).unwrap_or_else(|| panic!("no {part} in {colour}: {:?}", rows.iter().map(|r| (&r.part, &r.colour)).collect::<Vec<_>>()))
}

#[test]
fn nothing_is_asked_until_the_button_is_pressed() {
    let lefa = Mock::start(|_| Reply::json(200, answer(json!(REVISION))));
    let Some(mut harness) = open(&lefa) else { return };
    harness.run_steps(20);
    assert!(lefa.requests().is_empty(), "opening the list asks nothing: {:?}", lefa.requests());
    let bar = harness.state_mut().headless_web_bar();
    assert!(bar.can_get && bar.blocked.is_none(), "connected, linked and synced: {bar:?}");
    assert_eq!(bar.get_label, "Get web checks");
    assert!(!bar.column && bar.header.is_empty(), "no column until there is an answer");
    assert!(rows(&mut harness).iter().all(|r| r.web == WebShown::Off));
    assert!(harness.query_by_label("Get web checks").is_some());
}

#[test]
fn the_button_is_off_until_connected_linked_and_synced() {
    // Not connected.
    let Some(mut harness) = support::app(SIZE) else { return };
    let Some(model) = model(harness.state(), false) else { return };
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(litor_desktop::app::Tab::Build));
    harness.state_mut().headless_parts_list_open();
    harness.run_steps(4);
    let bar = harness.state_mut().headless_web_bar();
    assert!(!bar.can_get && bar.blocked.as_deref().is_some_and(|b| b.contains("Connect to LEFA")), "{bar:?}");
    // Connected, but the model is not on LEFA.
    let lefa = Mock::start(|_| Reply::json(200, answer(json!(REVISION))));
    harness.state_mut().headless_lefa_at(&lefa.base, me());
    harness.run_steps(4);
    let bar = harness.state_mut().headless_web_bar();
    assert!(!bar.can_get && bar.blocked.as_deref().is_some_and(|b| b.contains("Link this project")), "{bar:?}");
    // Pressing anyway asks nothing.
    harness.state_mut().headless_web_checks_press();
    harness.run_steps(5);
    assert!(lefa.requests().is_empty());
}

#[test]
fn a_press_asks_for_the_synced_revision_and_each_line_gets_its_status_with_its_source() {
    let lefa = Mock::start(|r| if checks_route(r) { Reply::json(200, answer(json!(REVISION))) } else { Reply::error(404, "no") });
    let Some(mut harness) = open(&lefa) else { return };
    harness.get_by_label("Get web checks").click();
    harness.run_steps(2);
    wait_for_checks(&mut harness);

    let asked = lefa.only();
    assert!(asked.target.ends_with("/projects/p1/part-checks?revision=7"), "{}", asked.target);
    assert_eq!(asked.bearer(), Some("lefa_canned"));

    let bar = harness.state_mut().headless_web_bar();
    assert!(bar.column, "{bar:?}");
    assert_eq!(bar.header, "Web check as of v7, checked 2026-12-04 \u{b7} bricklink");
    assert!(!bar.header_warn);
    assert_eq!(bar.get_label, "Refresh web checks");

    let rows = rows(&mut harness);
    // By LDraw part and colour.
    let red = row(&rows, "3001", "Red");
    assert!(matches!(&red.web, WebShown::Checked { status: litor_build::part_checks::Status::Ok, .. }), "{:?}", red.web);
    let blue = row(&rows, "3001", "Blue");
    assert!(matches!(&blue.web, WebShown::Checked { status: litor_build::part_checks::Status::Unavailable, note } if note == "Not sold in blue"), "{:?}", blue.web);
    assert!(blue.web_tip.contains("Cannot be bought") && blue.web_tip.contains("Not sold in blue"), "{}", blue.web_tip);
    assert!(blue.web_tip.contains("Suggestion: 3002 in Red instead. Nothing is swapped for you."), "{}", blue.web_tip);
    assert!(blue.web_tip.contains("as of v7, checked 2026-12-04") && blue.web_tip.contains("bricklink"), "source, date and version: {}", blue.web_tip);
    // By BrickLink's numbers, which the web alone gave.
    let plate = row(&rows, "3020", "Yellow");
    assert!(matches!(&plate.web, WebShown::Checked { status: litor_build::part_checks::Status::Scarce, .. }), "{:?}", plate.web);
    assert!(plate.web_tip.contains("Matched by BrickLink's part and colour numbers."), "{}", plate.web_tip);
    // A line the check does not have is not guessed at.
    let white = row(&rows, "3023", "White");
    assert_eq!(white.web, WebShown::NotChecked);
    assert!(white.web_tip.contains("not in the web check as of v7"), "{}", white.web_tip);

    // The price keeps its own words: nothing of the web check in it.
    assert!(rows.iter().all(|r| !r.price_tip.contains("web check") && !r.price_tip.contains("bricklink")), "price and web check are kept apart");
    // And the rows read out to a screen reader with the check.
    assert!(harness.query_by_label_contains("web check: Cannot be bought, Not sold in blue").is_some());
    assert!(harness.query_by_label_contains("web check: not checked").is_some());

    // A second look at the window asks for nothing more.
    harness.run_steps(15);
    assert_eq!(lefa.requests().len(), 1);
}

#[test]
fn a_model_edited_since_the_revision_shows_every_line_as_not_checked() {
    let lefa = Mock::start(|_| Reply::json(200, answer(json!(REVISION))));
    let Some(mut harness) = open(&lefa) else { return };
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);
    assert!(matches!(row(&rows(&mut harness), "3001", "Red").web, WebShown::Checked { .. }));

    // Another part is added: the model is no longer revision 7.
    let edited = model(harness.state(), true).unwrap();
    harness.state_mut().headless_use_model(edited);
    harness.run_steps(4);
    let rows = rows(&mut harness);
    assert!(rows.iter().all(|r| r.web == WebShown::NotChecked), "no row is given a check it was not made for: {:?}", rows.iter().map(|r| &r.web).collect::<Vec<_>>());
    assert!(row(&rows, "3001", "Red").web_tip.contains("has changed since the web check as of v7"));
    let bar = harness.state_mut().headless_web_bar();
    assert!(bar.header.contains("as of v7") && bar.header.contains("changed since") && bar.header_warn, "{bar:?}");
    assert!(!bar.can_filter, "nothing to filter by");
    // The button is still there to ask again.
    assert!(bar.can_get);
    assert_eq!(lefa.requests().len(), 1);
}

#[test]
fn an_answer_for_another_revision_is_not_given_to_the_rows() {
    let lefa = Mock::start(|_| Reply::json(200, answer(json!(8))));
    let Some(mut harness) = open(&lefa) else { return };
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);
    assert!(rows(&mut harness).iter().all(|r| r.web == WebShown::NotChecked));
    let bar = harness.state_mut().headless_web_bar();
    assert!(bar.header.contains("as of v8") && bar.header.contains("not the version this model was synced from") && bar.header_warn, "{bar:?}");

    // An answer that does not say which revision it is for is not trusted either.
    let lefa = Mock::start(|_| Reply::json(200, json!({ "lines": [{ "part": "3001", "color": 4, "status": "ok" }] })));
    let Some(mut harness) = open(&lefa) else { return };
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);
    assert!(rows(&mut harness).iter().all(|r| r.web == WebShown::NotChecked));
    assert!(harness.state_mut().headless_web_bar().header.contains("does not say which version"));
}

#[test]
fn only_lines_with_a_problem_filters_the_list() {
    let lefa = Mock::start(|_| Reply::json(200, answer(json!(REVISION))));
    let Some(mut harness) = open(&lefa) else { return };
    // Before an answer there is nothing to filter by.
    assert!(!harness.state_mut().headless_web_bar().can_filter);
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);
    assert_eq!(rows(&mut harness).len(), 4);
    let bar = harness.state_mut().headless_web_bar();
    assert!(bar.can_filter && bar.problems == 2, "blue is unavailable and the plate is scarce: {bar:?}");

    harness.get_by_label("Only lines with a problem (2)").click();
    harness.run_steps(3);
    let shown = rows(&mut harness);
    let mut parts: Vec<_> = shown.iter().map(|r| (r.part.as_str(), r.colour.as_str())).collect();
    parts.sort();
    assert_eq!(parts.len(), 2, "{parts:?}");
    assert!(shown.iter().all(|r| matches!(&r.web, WebShown::Checked { status, .. } if status.is_problem())));
    assert!(!shown.iter().any(|r| r.web == WebShown::NotChecked), "a line that is not checked is not a known problem");

    harness.state_mut().headless_web_only_problems(false);
    assert_eq!(rows(&mut harness).len(), 4);
}

#[test]
fn a_404_or_a_501_is_a_calm_no_checks_yet_and_nothing_else_changes() {
    for status in [404u16, 501] {
        let lefa = Mock::start(move |_| if status == 404 { Reply::bytes(404, "text/plain", b"404 Not Found".to_vec()) } else { Reply::error(501, "Not implemented yet.") });
        let Some(mut harness) = open(&lefa) else { return };
        harness.state_mut().headless_web_checks_press();
        wait_for_checks(&mut harness);
        let bar = harness.state_mut().headless_web_bar();
        assert_eq!(bar.header, "LEFA has no part checks for v7 yet.", "{status}");
        assert!(!bar.header_warn && !bar.column, "{bar:?}");
        assert!(rows(&mut harness).iter().all(|r| r.web == WebShown::Off));
        // Still signed in: a missing route is not a refused token.
        assert!(bar.can_get, "it can be asked again, say after LEFA is updated");
        assert_eq!(harness.state_mut().headless_web_bar().get_label, "Refresh web checks");
    }
}

#[test]
fn a_refused_token_is_said_not_hidden_as_no_checks() {
    let lefa = Mock::start(|_| Reply::error(500, "Boom"));
    let Some(mut harness) = open(&lefa) else { return };
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);
    let bar = harness.state_mut().headless_web_bar();
    assert!(bar.header.starts_with("The web check could not be read") && bar.header_warn, "{bar:?}");
}

// ---------------------------------------------------------------------------
// Wanted lists
// ---------------------------------------------------------------------------

fn items(xml: &str) -> usize {
    xml.matches("<ITEM>").count()
}

#[test]
fn a_bricklink_list_asks_about_the_lines_that_cannot_be_had_and_leaves_them_out_only_when_told() {
    let lefa = Mock::start(|_| Reply::json(200, answer(json!(REVISION))));
    let Some(mut harness) = open(&lefa) else { return };
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);
    let dir = std::env::temp_dir().join(format!("litor-web-wanted-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    // Export asks first and writes nothing yet.
    let keep = dir.join("keep.xml").display().to_string();
    harness.state_mut().headless_export_wanted(&keep);
    let (asked, unavailable) = harness.state().web_question().expect("the question is up");
    assert_eq!(unavailable, 1);
    assert_eq!(asked.len(), 1, "the blue brick: the scarce plate is not a choice, only a note");
    assert_eq!((asked[0].part.as_str(), asked[0].qty), ("3001", 1));
    assert_eq!(asked[0].suggestion.as_deref(), Some("3002 in Red instead"), "a suggestion, said in words");
    assert!(!std::path::Path::new(&keep).exists(), "nothing is written before the answer");
    harness.run_steps(3);
    assert!(harness.query_by_label("The web check flags some lines").is_some(), "the question is on screen");
    assert!(harness.query_by_label("Keep them in the list").is_some());
    assert!(harness.query_by_label("Leave the 1 line that is not available out").is_some());

    // Keep: all four lines go out, and the stand-in is not applied.
    harness.state_mut().web_answer(true, false);
    let xml = std::fs::read_to_string(&keep).unwrap();
    assert_eq!(items(&xml), 4, "{xml}");
    assert!(xml.contains("Blue") && !xml.contains("3002"), "kept as it was, never swapped: {xml}");

    // Leave out: the blue brick is not in the file.
    let left = dir.join("left.xml").display().to_string();
    harness.state_mut().headless_export_wanted(&left);
    assert!(harness.state().web_question().is_some());
    harness.state_mut().web_answer(true, true);
    let xml = std::fs::read_to_string(&left).unwrap();
    assert_eq!(items(&xml), 3, "{xml}");
    assert!(!xml.contains("Blue") && xml.contains("Red"), "{xml}");

    // Cancel: nothing is written.
    let none = dir.join("none.xml").display().to_string();
    harness.state_mut().headless_export_wanted(&none);
    harness.state_mut().web_answer(false, true);
    assert!(!std::path::Path::new(&none).exists());
    assert!(harness.state().web_question().is_none());

    // The next export asks again: an answer is for one export.
    harness.state_mut().headless_export_wanted(&none);
    assert!(harness.state().web_question().is_some());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_bricklink_list_is_not_asked_about_when_the_check_does_not_apply() {
    let lefa = Mock::start(|_| Reply::json(200, answer(json!(REVISION))));
    let Some(mut harness) = open(&lefa) else { return };
    let dir = std::env::temp_dir().join(format!("litor-web-wanted-none-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    // No check asked for: the list is written as before.
    let before = dir.join("before.xml").display().to_string();
    harness.state_mut().headless_export_wanted(&before);
    assert!(harness.state().web_question().is_none());
    assert_eq!(items(&std::fs::read_to_string(&before).unwrap()), 4);
    // A check asked for, then the model edited: it no longer applies.
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);
    let edited = model(harness.state(), true).unwrap();
    harness.state_mut().headless_use_model(edited);
    harness.run_steps(4);
    let after = dir.join("after.xml").display().to_string();
    harness.state_mut().headless_export_wanted(&after);
    assert!(harness.state().web_question().is_none(), "no question about lines the check was not made for");
    assert_eq!(items(&std::fs::read_to_string(&after).unwrap()), 5);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn get_parts_on_lefa_asks_too_and_sends_without_the_lines_left_out() {
    let lefa = Mock::start(|r| {
        if checks_route(r) {
            Reply::json(200, answer(json!(REVISION)))
        } else if r.method == "POST" && r.target.ends_with("/projects/p1/wanted") {
            Reply::json(200, json!({ "wanted": { "id": "w1", "url": "/library/wanted/w1" } }))
        } else {
            Reply::error(404, "no")
        }
    });
    let Some(mut harness) = open(&lefa) else { return };
    harness.state_mut().headless_web_checks_press();
    wait_for_checks(&mut harness);

    harness.state_mut().headless_get_parts();
    harness.run_steps(4);
    harness.get_by_label("Continue on LEFA").click();
    harness.run_steps(4);
    assert!(harness.query_by_label("The web check flags some lines").is_some(), "asked before anything is sent");
    assert!(!lefa.requests().iter().any(|r| r.method == "POST"), "nothing sent yet");
    harness.get_by_label("Leave the 1 line that is not available out").click();
    harness.run_steps(2);
    harness.get_by_label("Continue").click();
    let start = Instant::now();
    while !lefa.requests().iter().any(|r| r.method == "POST") {
        assert!(start.elapsed() < Duration::from_secs(10), "never sent");
        harness.run_steps(1);
        std::thread::sleep(Duration::from_millis(10));
    }
    let sent = lefa.requests().into_iter().find(|r| r.method == "POST").unwrap().json();
    let lines = sent["lines"].as_array().unwrap();
    let has = |part: &str, color: u64| lines.iter().any(|l| l["part"] == part && l["color"] == color);
    assert!(has("3001", 4) && has("3020", 14) && has("3023", 15), "{lines:?}");
    assert!(!has("3001", 1), "the line that cannot be had was left out: {lines:?}");
    assert_eq!(lines.len(), 3);
    assert!(!lines.iter().any(|l| l["part"] == "3002"), "a stand-in is never put in by itself");
}
