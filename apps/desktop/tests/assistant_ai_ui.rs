//! The Assistant with Google Gemini attached: a sentence the local rules do
//! not understand read as one of the closed intents, and a few sentences of
//! explanation about a suggestion — each only after the person has seen
//! exactly what would be sent and pressed Send.
//!
//! Every test talks to a Gemini stand-in on this computer (`litor_ai::mock`)
//! with a made-up key: no network, no real key. They skip themselves where
//! there is no GPU adapter or no LDraw library.

mod support;

use std::time::{Duration, Instant};

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_ai::mock::{Mock, Reply, Seen};
use litor_ai::{AiGate, Feature, KeyProvider, Settings};
use litor_desktop::app::LitorApp;
use litor_desktop::app::Tab;
use litor_desktop::app::command::Command;
use litor_lefa::TokenStore;
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};
use serde_json::{Value, json};

const CANARY: &str = "AIzaSyCANARY-assistant-ui-test-not-a-key";
const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);
/// A request the local rules do not understand, so only the AI can read it.
const SENTENCE: &str = "tidy this model up";

fn gate(mock: &Mock, key: Option<&str>) -> AiGate {
    let vars = key.map(|k| vec![("GEMINI_API_KEY".to_owned(), k.to_owned())]).unwrap_or_default();
    let keys = KeyProvider::new(TokenStore::memory(), None).with_surroundings(vars, None);
    AiGate::new(None, keys).with_endpoint(&mock.url(), Duration::from_secs(5), vec![Duration::from_millis(5), Duration::from_millis(5)])
}

/// Two bricks side by side, joined to nothing, in a colour code no library
/// has: "fix problems" finds two changes.
fn odd_colours(app: &LitorApp) -> Option<Model> {
    let (a, b) = (app.headless_find_part("3001")?, app.headless_find_part("3003")?);
    let mut model = Model::new();
    for (part, x) in [(a, 0), (b, 200)] {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, part, 9999, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    }
    Some(model)
}

fn app_with(gate: AiGate) -> Option<Harness<'static, LitorApp>> {
    let mut harness = support::app_prepared(SIZE, 0.25, move |app| app.headless_ai_gate(gate))?;
    let Some(model) = odd_colours(harness.state()) else {
        litor_parts::skip::no_library();
        return None;
    };
    // The tests of a binary share one preferences file: start from the
    // defaults (Online AI off, nothing allowed), whatever another test saved.
    harness.state_mut().headless_ai_settings(|s: &mut Settings| *s = Settings::default());
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(10);
    Some(harness)
}

fn allow(harness: &mut Harness<'_, LitorApp>) {
    harness.state_mut().headless_ai_settings(|s: &mut Settings| {
        s.online = true;
        for f in Feature::CONSENTED {
            s.consent(f, true);
        }
    });
    harness.run_steps(2);
}

#[track_caller]
fn wait(harness: &mut Harness<'_, LitorApp>, what: &str, done: impl Fn(&Harness<'_, LitorApp>) -> bool) {
    let start = Instant::now();
    while !done(harness) {
        assert!(start.elapsed() < Duration::from_secs(30), "timed out waiting for {what}");
        harness.run_steps(2);
        std::thread::sleep(Duration::from_millis(15));
    }
    harness.run_steps(3);
}

fn has(harness: &Harness<'_, LitorApp>, text: &str) -> bool {
    harness.query_all_by_label_contains(text).next().is_some()
}

/// What is said about the AI or the local rules, for a failure to print.
fn said(harness: &Harness<'_, LitorApp>) -> Vec<String> {
    support::widgets(harness).into_iter().map(|w| w.label).filter(|l| l.contains("rules") || l.contains("AI")).collect()
}

/// Ask `sentence` in the Assistant.
fn ask(harness: &mut Harness<'_, LitorApp>, sentence: &str) {
    harness.state_mut().headless_command(Command::Assistant);
    harness.state_mut().headless_assistant_type(sentence);
    harness.run_steps(4);
    harness.get_by_label("Ask").click();
    harness.run_steps(2);
}

/// The answer to an intent request, and to an explanation request.
fn gemini(intent: Value, explanation: Value) -> Mock {
    Mock::start_with(move |seen: &Seen| {
        let schema = &seen.json()["generationConfig"]["responseJsonSchema"]["properties"];
        if schema.get("explanation").is_some() { Reply::answer(&explanation) } else { Reply::answer(&intent) }
    })
}

fn intent_answer(intent: &str) -> Value {
    json!({ "intent": intent, "scope": "unspecified" })
}

#[test]
fn a_sentence_the_rules_do_not_understand_is_read_by_the_ai_but_only_after_send_and_everything_is_still_checked_here() {
    let mock = gemini(intent_answer("fix_problems"), json!({ "explanation": "x" }));
    let Some(mut harness) = app_with(gate(&mock, Some(CANARY))) else { return };
    allow(&mut harness);
    let before = harness.state().headless_part_colours();

    ask(&mut harness, SENTENCE);
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    assert_eq!(mock.count(), 0, "a preview sends nothing");
    assert!(has(&harness, "Send your request to the AI?"));
    assert!(has(&harness, "This is exactly what will be sent. Nothing leaves your computer until you press Send."));
    assert!(has(&harness, "To: Google Gemini"));
    assert!(has(&harness, "30 of 30 AI requests left today"));
    // The text is on screen: its first line, and the request.
    assert!(has(&harness, "\"request\": \"tidy this model up\""), "the sentence is in the preview");
    let shown = harness.state().headless_assistant_send_preview().unwrap();
    harness.run_steps(30);
    assert_eq!(mock.count(), 0, "a preview left alone sends nothing, however long");
    assert!(harness.state().headless_assistant_send_preview().is_some());

    // What it holds: the sentence, and numbers, colours and kinds. Nothing that names a file.
    let value: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(value["request"], SENTENCE);
    assert_eq!(value["summary"]["model_parts"], 2);
    assert!(value["summary"]["parts"].as_array().unwrap().iter().all(|p| p["colour"] == 9999));
    assert_eq!(value.as_object().unwrap().len(), 2, "only the request and the summary");
    assert!(!shown.contains('/') && !shown.contains('\\') && !shown.contains(".ldr") && !shown.contains(".litor"), "{shown}");

    harness.get_by_label("Send").click();
    wait(&mut harness, "the proposals", |h| h.state().headless_assistant().0 > 0);
    assert_eq!(mock.count(), 1);
    let seen = &mock.requests()[0];
    assert_eq!(seen.header("x-goog-api-key"), Some(CANARY));
    let body = seen.json();
    // Exactly the text that was shown, as the one thing of the person's.
    let parts = body["contents"][0]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1);
    assert_eq!(parts[0]["text"].as_str().unwrap(), shown, "what was sent is what the preview showed");
    // The model chooses from a list; it cannot say anything else.
    let intent = &body["generationConfig"]["responseJsonSchema"]["properties"]["intent"]["enum"];
    assert_eq!(intent, &json!(["sturdier", "fewer_part_types", "use_common_parts", "fix_problems", "explain", "unknown"]));
    assert!(!body.to_string().contains(CANARY), "the key travels in a header, not in the body");

    // Read as "fix problems", found and checked here; nothing changed yet.
    assert_eq!(harness.state().headless_assistant_intent().as_deref(), Some("FixProblems"));
    assert!(has(&harness, "Read with the AI (Google Gemini)."));
    assert!(has(&harness, "Understood as: Fixing problems"));
    assert_eq!(harness.state().headless_part_colours(), before);

    // Apply is the local engine's, one undo step, and asks nobody.
    let depth = harness.state().headless_history_depth();
    harness.get_by_label("Apply selected (2)").click();
    harness.run_steps(6);
    assert_eq!(harness.state().headless_history_depth(), depth + 1);
    assert!(harness.state().headless_part_colours().iter().all(|(_, c)| *c != 9999));
    harness.run_steps(10);
    assert_eq!(mock.count(), 1, "applying (and looking again) asks the AI nothing more");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(4);
    assert_eq!(harness.state().headless_part_colours(), before);

    // And the log has what, when and how big — not the sentence.
    let log = harness.state().headless_ai_log();
    assert_eq!(log.len(), 1);
    assert!(log[0].starts_with("assistant · "), "{log:?}");
    assert!(!log[0].contains("tidy"), "{log:?}");
}

#[test]
fn cancel_on_the_preview_sends_nothing_and_the_local_rules_read_the_request() {
    let mock = gemini(intent_answer("sturdier"), json!({ "explanation": "x" }));
    let Some(mut harness) = app_with(gate(&mock, Some(CANARY))) else { return };
    allow(&mut harness);
    // The rules understand this one: it is the preview that is being tested.
    ask(&mut harness, "fix the problems");
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    harness.get_by_label("Cancel").click();
    wait(&mut harness, "the local answer", |h| h.state().headless_assistant().0 > 0);
    assert_eq!(mock.count(), 0, "Cancel sent nothing");
    assert!(has(&harness, "Not sent, as you chose. The local rules read your request."));
    assert_eq!(harness.state().headless_assistant_intent().as_deref(), Some("FixProblems"));
    assert!(harness.state().headless_assistant_send_preview().is_none());
}

/// An off state: the sentence is read by the local rules, nothing goes, no
/// preview is shown, and one line says briefly why.
fn refused(setup: impl FnOnce(&mut Harness<'_, LitorApp>), key: Option<&str>, says: &str) {
    let mock = gemini(intent_answer("sturdier"), json!({ "explanation": "x" }));
    let Some(mut harness) = app_with(gate(&mock, key)) else { return };
    setup(&mut harness);
    harness.run_steps(2);
    ask(&mut harness, "fix the problems");
    wait(&mut harness, "the local answer", |h| h.state().headless_assistant().0 > 0);
    assert_eq!(mock.count(), 0, "{says}: nothing was sent");
    assert!(harness.state().headless_assistant_send_preview().is_none(), "{says}: no preview, there is nothing to send");
    assert_eq!(harness.state().headless_assistant_intent().as_deref(), Some("FixProblems"), "{says}: the local rules read it");
    assert!(has(&harness, says), "{says}: said briefly: {:?}", said(&harness));
    // And nothing is offered to explain with.
    assert!(harness.query_by_label("Explain with the AI…").is_none(), "{says}");
    // Apply works exactly as it always did.
    harness.get_by_label("Apply selected (2)").click();
    harness.run_steps(6);
    assert!(harness.state().headless_part_colours().iter().all(|(_, c)| *c != 9999), "{says}");
    assert_eq!(mock.count(), 0, "{says}");
}

#[test]
fn with_online_ai_off_the_assistant_is_exactly_what_it_was() {
    refused(|_| {}, Some(CANARY), "Online AI is off");
}

#[test]
fn without_the_assistants_consent_it_is_exactly_what_it_was() {
    refused(
        |h| {
            h.state_mut().headless_ai_settings(|s| {
                s.online = true;
                s.consent(Feature::PartPhoto, true);
                s.consent(Feature::PartSentence, true);
            })
        },
        Some(CANARY),
        "not yet allowed to use Online AI",
    );
}

#[test]
fn without_a_key_it_is_exactly_what_it_was() {
    refused(allow, None, "There is no Gemini key.");
}

#[test]
fn with_the_daily_limit_used_it_is_exactly_what_it_was() {
    refused(
        |h| {
            allow(h);
            h.state_mut().headless_ai_settings(|s| s.daily_cap = 0);
        },
        Some(CANARY),
        "The daily limit of 0 AI requests is used.",
    );
}

/// The AI is asked `sentence` and the stand-in answers `reply`; the answer
/// on screen is the local rules'.
fn falls_back(reply: Reply, sentence: &str, intent: &str, says: &str) {
    let mock = Mock::start(vec![reply]);
    let Some(mut harness) = app_with(gate(&mock, Some(CANARY))) else { return };
    allow(&mut harness);
    ask(&mut harness, sentence);
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    harness.get_by_label("Send").click();
    wait(&mut harness, "the answer", |h| h.state().headless_assistant_intent().is_some());
    assert!(mock.count() >= 1);
    assert_eq!(harness.state().headless_assistant_intent().as_deref(), Some(intent), "{says}");
    assert!(has(&harness, says), "{says}: {:?}", said(&harness));
    assert!(!has(&harness, "Read with the AI (Google Gemini)."), "{says}");
}

#[test]
fn an_answer_outside_the_list_or_not_json_falls_back_to_the_local_reading() {
    let not_usable = "The AI's answer was not one of the things the Assistant can do";
    // Not in the closed list, whatever it says.
    falls_back(Reply::answer(&json!({ "intent": "paint_it_purple" })), "fix the problems", "FixProblems", not_usable);
    falls_back(Reply::answer(&json!({ "intent": "delete_everything", "scope": "whole_model" })), "make it sturdier", "Sturdier(WholeModel)", not_usable);
    falls_back(Reply::answer(&json!({ "parts": ["3001"] })), "fix the problems", "FixProblems", not_usable);
    // Not JSON at all.
    falls_back(Reply::text("I think you want it sturdier!"), "fix the problems", "FixProblems", not_usable);
    // The model says it is none of them.
    falls_back(Reply::answer(&json!({ "intent": "unknown" })), "fix the problems", "FixProblems", not_usable);
    // The AI could not be reached: the rules, and the reason.
    falls_back(Reply::status(401, "{}"), "fix the problems", "FixProblems", "The AI did not answer: Google did not accept the key.");
}

#[test]
fn the_ai_may_choose_what_the_rules_would_not_but_only_from_the_list() {
    // The rules read "tidy this model up" as nothing; the AI as a sturdier ask on the model.
    let mock = Mock::start(vec![Reply::answer(&json!({ "intent": "sturdier", "scope": "whole_model" }))]);
    let Some(mut harness) = app_with(gate(&mock, Some(CANARY))) else { return };
    allow(&mut harness);
    ask(&mut harness, SENTENCE);
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    harness.get_by_label("Send").click();
    wait(&mut harness, "the answer", |h| h.state().headless_assistant_intent().is_some());
    assert_eq!(harness.state().headless_assistant_intent().as_deref(), Some("Sturdier(WholeModel)"));
    // And without the AI the same sentence is "not understood".
    let mock2 = Mock::start(vec![Reply::answer(&json!({}))]);
    let Some(mut off) = app_with(gate(&mock2, Some(CANARY))) else { return };
    ask(&mut off, SENTENCE);
    wait(&mut off, "the answer", |h| h.state().headless_assistant_intent().is_some());
    assert_eq!(off.state().headless_assistant_intent().as_deref(), Some("Unknown"));
    assert!(has(&off, "I did not understand that. Try one of the examples."));
    assert_eq!(mock2.count(), 0);
}

#[test]
fn an_explanation_is_asked_for_after_a_preview_and_stands_beside_the_local_reason_never_instead() {
    let words = "These two parts hang on one pin, so a second pin should stop the swing. The numbers are estimates.";
    let mock = gemini(intent_answer("fix_problems"), json!({ "explanation": words }));
    let Some(mut harness) = app_with(gate(&mock, Some(CANARY))) else { return };
    allow(&mut harness);
    ask(&mut harness, "fix the problems");
    // Ask: the rules read this one, the AI is offered the preview first, Cancel to go local.
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    harness.get_by_label("Cancel").click();
    wait(&mut harness, "the local answer", |h| h.state().headless_assistant().0 > 0);
    assert_eq!(mock.count(), 0);
    let local_reasons = harness.state().headless_assistant_reasons();
    assert!(!local_reasons.is_empty() && local_reasons.iter().all(|r| !r.is_empty()));
    assert!(has(&harness, &local_reasons[0]), "the local reason is on screen");

    // Explain with the AI: a preview of the numbers, and nothing sent.
    assert!(harness.query_by_label("Explain with the AI…").is_some());
    harness.get_by_label("Explain with the AI…").click();
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    assert_eq!(mock.count(), 0);
    assert!(has(&harness, "Send this suggestion to the AI?"));
    let shown = harness.state().headless_assistant_send_preview().unwrap();
    let brief: Value = serde_json::from_str(&shown).unwrap();
    assert_eq!(brief["language"], "English");
    assert!(brief["changes"].as_array().is_some_and(|c| !c.is_empty()), "{shown}");
    for key in brief.as_object().unwrap().keys() {
        assert!(["language", "topic", "estimate", "changes_total", "changes"].contains(&key.as_str()), "{key}");
    }
    // The person's own sentence and the reason's prose are not in it.
    assert!(!shown.contains("fix the problems") && !shown.contains("library"), "{shown}");
    harness.run_steps(20);
    assert_eq!(mock.count(), 0, "a preview left alone sends nothing");

    harness.get_by_label("Send").click();
    wait(&mut harness, "the explanation", |h| has(h, "Written by the AI (Google Gemini), not checked here:"));
    assert_eq!(mock.count(), 1);
    assert_eq!(mock.requests()[0].json()["contents"][0]["parts"][0]["text"].as_str().unwrap(), shown, "what was sent is what was shown");
    assert!(has(&harness, words), "the AI's sentences are on the card");
    assert!(has(&harness, &local_reasons[0]), "and the local reason is still there, unchanged");
    assert_eq!(harness.state().headless_assistant_reasons(), local_reasons, "the reason is the rules' own");
    assert_eq!(
        harness.query_all_by_label("Explain with the AI…").count(),
        local_reasons.len() - 1,
        "the card that has its explanation is not offered one again"
    );
}

#[test]
fn an_explanation_that_fails_leaves_the_local_card_as_it_was_and_says_why() {
    let mock = Mock::start(vec![Reply::status(503, "{}")]);
    let Some(mut harness) = app_with(gate(&mock, Some(CANARY))) else { return };
    allow(&mut harness);
    // Ask the rules' way (Cancel on the preview), then explain.
    ask(&mut harness, "fix the problems");
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    harness.get_by_label("Cancel").click();
    wait(&mut harness, "the local answer", |h| h.state().headless_assistant().0 > 0);
    let local_reasons = harness.state().headless_assistant_reasons();
    harness.get_by_label("Explain with the AI…").click();
    wait(&mut harness, "the preview", |h| h.state().headless_assistant_send_preview().is_some());
    harness.get_by_label("Send").click();
    wait(&mut harness, "the failure", |h| has(h, "No AI explanation: Google Gemini had a problem"));
    assert!(!has(&harness, "Written by the AI"));
    assert!(has(&harness, &local_reasons[0]));
    harness.run_steps(6);
    let after_retries = mock.count();
    harness.run_steps(30);
    assert_eq!(mock.count(), after_retries, "nothing retries by itself");
    assert!(has(&harness, "Apply selected (2)"), "the suggestion is as usable as before");
}

#[test]
fn preferences_ai_lists_the_assistant_beside_the_other_features() {
    let mock = gemini(intent_answer("fix_problems"), json!({ "explanation": "x" }));
    let Some(mut harness) = app_with(gate(&mock, Some(CANARY))) else { return };
    harness.state_mut().headless_preferences_ai();
    support::settle(&mut harness);
    assert!(has(&harness, "Assistant: understand a request, explain a suggestion"));
    assert!(has(&harness, "Sends your request and a summary of the parts it is about, each time you press Send, to Google Gemini."));
    assert!(has(&harness, "Sent: for the Assistant, your request and a summary of the parts it is about"));
    assert!(has(&harness, "0 of 30 requests used today"));
    assert_eq!(mock.count(), 0);
}
