//! The gate and the client, against a Gemini stand-in on this computer.
//! No network, no real key: the key below is a made-up canary, and every
//! test that could leak it looks for it.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use litor_ai::mock::{Mock, Reply};
use litor_ai::parts;
use litor_ai::{AiError, AiGate, Clock, Feature, KeyProvider, Payload, Settings};
use litor_lefa::TokenStore;
use serde_json::{Value, json};

const CANARY: &str = "AIzaSyCANARY-not-a-key-0123456789";

fn temp(what: &str) -> PathBuf {
    let n = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
    std::env::temp_dir().join(format!("litor-ai-it-{what}-{}-{n}", std::process::id()))
}

fn keys(key: Option<&str>) -> KeyProvider {
    let vars = key.map(|k| vec![("GEMINI_API_KEY".to_owned(), k.to_owned())]).unwrap_or_default();
    KeyProvider::new(TokenStore::memory(), None).with_surroundings(vars, None)
}

fn open_policy() -> Settings {
    let mut s = Settings { online: true, ..Settings::default() };
    for f in Feature::CONSENTED {
        s.consent(f, true);
    }
    s
}

fn gate(mock: &Mock, dir: Option<PathBuf>) -> AiGate {
    let g = AiGate::new(dir, keys(Some(CANARY))).with_endpoint(&mock.url(), Duration::from_secs(3), vec![Duration::from_millis(5), Duration::from_millis(5)]);
    g.set_policy(&open_policy());
    g
}

fn ask(g: &AiGate, text: &str) -> Result<Value, AiError> {
    g.run(Feature::PartSentence, &Payload::new(text, text.len()), |gemini| {
        gemini.generate(&litor_ai::Prompt::new(vec![litor_ai::Part::Text(text.to_owned())], json!({"type": "object"})))
    })
}

fn ok() -> Reply {
    Reply::answer(&json!({"ok": true}))
}

#[test]
fn the_request_has_the_documented_shape_and_the_key_is_in_a_header_only() {
    let mock = Mock::start(vec![ok()]);
    let g = gate(&mock, None);
    assert_eq!(ask(&g, "2x4 plate").unwrap(), json!({"ok": true}));
    let seen = &mock.requests()[0];
    assert_eq!(seen.request_line, "POST /v1beta/models/gemini-3.1-flash-lite:generateContent HTTP/1.1");
    assert_eq!(seen.header("x-goog-api-key"), Some(CANARY), "the key travels in the header");
    assert_eq!(seen.header("content-type"), Some("application/json"));
    assert!(!seen.request_line.contains("key") && !seen.request_line.contains(CANARY) && !seen.request_line.contains('?'), "never in the address");
    assert!(!seen.body.contains(CANARY), "nor in the body");
    let b = seen.json();
    assert_eq!(b["contents"][0]["parts"][0]["text"], "2x4 plate");
    assert_eq!(b["generationConfig"]["responseMimeType"], "application/json");
    assert!(b["generationConfig"]["responseJsonSchema"].is_object());
}

#[test]
fn the_model_is_a_setting() {
    let mock = Mock::start(vec![ok()]);
    let g = gate(&mock, None);
    let mut s = open_policy();
    s.model = "gemini-custom-1.5".into();
    g.set_policy(&s);
    ask(&g, "x").unwrap();
    assert!(mock.requests()[0].request_line.contains("/models/gemini-custom-1.5:generateContent"));
}

fn status_of(status: u16, body: &str) -> AiError {
    let mock = Mock::start(vec![Reply::status(status, body)]);
    ask(&gate(&mock, None), "q").unwrap_err()
}

#[test]
fn every_failure_is_one_typed_error() {
    let bad_key = r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#;
    assert_eq!(status_of(400, bad_key), AiError::KeyRejected);
    assert_eq!(status_of(400, r#"{"error":{"message":"Invalid JSON payload","status":"INVALID_ARGUMENT"}}"#), AiError::BadRequest);
    assert_eq!(status_of(401, "{}"), AiError::KeyRejected);
    assert_eq!(status_of(403, r#"{"error":{"status":"PERMISSION_DENIED"}}"#), AiError::Denied);
    assert_eq!(status_of(404, "{}"), AiError::ModelNotFound);
    assert_eq!(status_of(500, "oops"), AiError::Server(500));
    assert_eq!(status_of(502, ""), AiError::Server(502));
    // 200s that are not answers.
    assert_eq!(status_of(200, "not json"), AiError::Malformed);
    assert_eq!(status_of(200, "{}"), AiError::Empty);
    assert_eq!(status_of(200, r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#), AiError::Blocked);
    assert_eq!(status_of(200, r#"{"candidates":[{"finishReason":"SAFETY"}]}"#), AiError::Blocked);
    let mock = Mock::start(vec![Reply::text("this is not json")]);
    assert_eq!(ask(&gate(&mock, None), "q").unwrap_err(), AiError::Malformed);
}

#[test]
fn only_429_and_503_are_retried_and_at_most_twice() {
    for (status, kind) in [(500, AiError::Server(500)), (400, AiError::BadRequest), (401, AiError::KeyRejected), (404, AiError::ModelNotFound)] {
        let mock = Mock::start(vec![Reply::status(status, "{}")]);
        assert_eq!(ask(&gate(&mock, None), "q").unwrap_err(), kind);
        assert_eq!(mock.count(), 1, "{status} is not retried");
    }
    let mock = Mock::start(vec![Reply::status(429, "{}")]);
    assert_eq!(ask(&gate(&mock, None), "q").unwrap_err(), AiError::RateLimited { retry_after: None });
    assert_eq!(mock.count(), 3, "one try and two retries");

    let mock = Mock::start(vec![Reply::status(503, "{}")]);
    assert_eq!(ask(&gate(&mock, None), "q").unwrap_err(), AiError::Server(503));
    assert_eq!(mock.count(), 3);

    let mock = Mock::start(vec![Reply::status(429, "{}").header("Retry-After", "0"), Reply::status(503, "{}"), ok()]);
    assert_eq!(ask(&gate(&mock, None), "q").unwrap(), json!({"ok": true}), "it recovers");
    assert_eq!(mock.count(), 3);
}

#[test]
fn a_retry_after_is_reported_when_the_retries_run_out() {
    let mock = Mock::start(vec![Reply::status(429, "{}").header("Retry-After", "0")]);
    assert_eq!(ask(&gate(&mock, None), "q").unwrap_err(), AiError::RateLimited { retry_after: Some(0) });
}

#[test]
fn an_unreachable_server_is_offline_and_a_slow_one_is_a_timeout() {
    // A port nothing listens on.
    let closed = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap().port()
    };
    let g = AiGate::new(None, keys(Some(CANARY))).with_endpoint(&format!("http://127.0.0.1:{closed}"), Duration::from_secs(3), vec![]);
    g.set_policy(&open_policy());
    assert_eq!(ask(&g, "q").unwrap_err(), AiError::Offline);

    let mock = Mock::start(vec![ok().after(Duration::from_millis(1500))]);
    let g = AiGate::new(None, keys(Some(CANARY))).with_endpoint(&mock.url(), Duration::from_millis(300), vec![]);
    g.set_policy(&open_policy());
    assert_eq!(ask(&g, "q").unwrap_err(), AiError::Timeout);
}

#[test]
fn a_redirect_is_not_followed_with_the_key() {
    let other = Mock::start(vec![ok()]);
    let mock = Mock::start(vec![Reply::status(302, "").header("Location", &format!("{}/steal", other.url()))]);
    assert_eq!(ask(&gate(&mock, None), "q").unwrap_err(), AiError::Server(302));
    assert_eq!(other.count(), 0, "the key never went to the other address");
}

#[test]
fn without_the_switch_consent_or_a_send_nothing_leaves_and_the_key_is_not_even_looked_for() {
    let mock = Mock::start(vec![ok()]);
    let provider = keys(Some(CANARY));
    let g = AiGate::new(None, provider.clone()).with_endpoint(&mock.url(), Duration::from_secs(3), vec![]);
    let text = Payload::new("2x4 plate", 9);

    // Default settings: off.
    assert_eq!(g.run(Feature::PartSentence, &text, |_| Ok(())).unwrap_err(), AiError::OnlineAiOff);

    // On, but no consent for the feature.
    g.set_policy(&Settings { online: true, ..Settings::default() });
    assert_eq!(g.run(Feature::PartSentence, &text, |_| Ok(())).unwrap_err(), AiError::ConsentRequired(Feature::PartSentence));
    assert_eq!(g.run(Feature::PartPhoto, &text, |_| Ok(())).unwrap_err(), AiError::ConsentRequired(Feature::PartPhoto));

    // Consent to an older wording.
    let mut old = open_policy();
    old.consents.insert("part-sentence".into(), 0);
    g.set_policy(&old);
    assert_eq!(g.run(Feature::PartSentence, &text, |_| Ok(())).unwrap_err(), AiError::ConsentRequired(Feature::PartSentence));

    // A photograph not confirmed for this send.
    g.set_policy(&open_policy());
    let photo = Payload::new("a photograph", 5000);
    assert_eq!(g.run(Feature::PartPhoto, &photo, |_| Ok(())).unwrap_err(), AiError::ConsentRequired(Feature::PartPhoto));
    // Nothing to send.
    assert_eq!(g.run(Feature::PartSentence, &Payload::new("", 0), |_| Ok(())).unwrap_err(), AiError::NothingToSend);

    // The closure never ran, nothing was asked of Google, and the key was
    // never looked for.
    assert_eq!(mock.count(), 0);
    assert_eq!(provider.lookups(), 0, "no key search for a call that was not allowed");
    assert_eq!(g.usage().count, 0, "and none of it counted");
    assert!(g.audit_log().is_empty());

    // Confirmed: it goes.
    let mut ran = false;
    g.run(Feature::PartPhoto, &photo.clone().confirmed(), |_| {
        ran = true;
        Ok(())
    })
    .unwrap();
    assert!(ran);
    // Remembered for the session: it goes without another click.
    g.remember_for_session(Feature::PartPhoto, true);
    g.run(Feature::PartPhoto, &photo, |_| Ok(())).unwrap();
    g.remember_for_session(Feature::PartPhoto, false);
    assert_eq!(g.run(Feature::PartPhoto, &photo, |_| Ok(())).unwrap_err(), AiError::ConsentRequired(Feature::PartPhoto));
}

#[test]
fn no_key_is_its_own_error_and_costs_nothing() {
    let mock = Mock::start(vec![ok()]);
    let g = AiGate::new(None, keys(None)).with_endpoint(&mock.url(), Duration::from_secs(3), vec![]);
    g.set_policy(&open_policy());
    assert_eq!(ask(&g, "q").unwrap_err(), AiError::NoKey);
    assert_eq!(mock.count(), 0);
    assert_eq!(g.usage().count, 0);
}

#[test]
fn the_daily_cap_stops_the_next_call_and_survives_a_restart() {
    let mock = Mock::start(vec![ok()]);
    let dir = temp("cap");
    let day = Arc::new(AtomicU64::new(20_000 * 86_400 + 100));
    let clock = {
        let d = day.clone();
        Clock { now: Arc::new(move || d.load(Ordering::SeqCst)), utc_offset: Arc::new(|| 0) }
    };
    let make = || gate(&mock, Some(dir.clone())).with_clock(clock.clone());
    let g = make();
    let mut s = open_policy();
    s.daily_cap = 2;
    g.set_policy(&s);
    assert_eq!(g.usage().count, 0);
    ask(&g, "one").unwrap();
    ask(&g, "two").unwrap();
    assert_eq!(g.usage().count, 2);
    assert_eq!(ask(&g, "three").unwrap_err(), AiError::LimitReached { cap: 2 });
    assert_eq!(mock.count(), 2, "the third never left");

    // Quit and start again: the count is still there.
    let g2 = make();
    g2.set_policy(&s);
    assert_eq!(g2.usage().count, 2);
    assert_eq!(ask(&g2, "four").unwrap_err(), AiError::LimitReached { cap: 2 });

    // Tomorrow.
    day.fetch_add(86_400, Ordering::SeqCst);
    assert_eq!(g2.usage().count, 0);
    ask(&g2, "five").unwrap();
    assert_eq!(mock.count(), 3);
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_day_changes_where_the_person_is() {
    let at = 20_000 * 86_400 + 20 * 3_600; // 20:00 UTC
    let utc = Clock { now: Arc::new(move || at), utc_offset: Arc::new(|| 0) };
    let seoul = Clock { now: Arc::new(move || at), utc_offset: Arc::new(|| 9 * 3_600) };
    let mock = Mock::start(vec![ok()]);
    let dir = temp("tz");
    let a = gate(&mock, Some(dir.clone())).with_clock(utc);
    ask(&a, "x").unwrap();
    let b = gate(&mock, Some(dir.clone())).with_clock(seoul);
    assert_eq!(b.usage().count, 0, "it is already tomorrow in Seoul");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_log_has_metadata_and_nothing_else() {
    let mock = Mock::start(vec![ok(), Reply::status(401, "{}")]);
    let dir = temp("log");
    let g = gate(&mock, Some(dir.clone()));
    ask(&g, "secret query words").unwrap();
    ask(&g, "second secret query").unwrap_err();
    let log = g.audit_log();
    assert_eq!(log.len(), 2);
    assert_eq!((log[0].feature.as_str(), log[0].bytes, log[0].outcome.as_str()), ("part-sentence", 18, "ok"));
    assert_eq!(log[1].outcome, "key-rejected");
    let on_disk = std::fs::read_to_string(dir.join("ai-log.json")).unwrap() + &std::fs::read_to_string(dir.join("ai-usage.json")).unwrap();
    for leak in ["secret query", CANARY, "AIza"] {
        assert!(!on_disk.contains(leak), "{leak} found in {on_disk}");
    }
    g.clear_audit_log();
    assert!(g.audit_log().is_empty());
    assert!(!dir.join("ai-log.json").exists());
    assert_eq!(g.usage().count, 2, "clearing the log does not give the day back");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn the_key_is_in_no_debug_display_error_log_or_file() {
    let dir = temp("redact");
    let failures: Vec<(u16, &str)> = vec![
        (400, r#"{"error":{"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#),
        (400, "{}"),
        (401, "{}"),
        (403, "{}"),
        (404, "{}"),
        (429, "{}"),
        (500, "{}"),
        (503, "{}"),
        (200, "garbage"),
        (200, "{}"),
    ];
    let mut shown = String::new();
    for (status, body) in failures {
        // A hostile server that echoes the key back in its error.
        let echoed = format!(r#"{{"error":{{"message":"bad {CANARY}","status":"X"}},"body":{body:?}}}"#);
        let mock = Mock::start(vec![Reply::status(status, if status == 200 { body.to_owned() } else { echoed })]);
        let g = gate(&mock, Some(dir.clone()));
        let error = ask(&g, "q").unwrap_err();
        shown += &format!("{error:?}|{error}|{:?}|{g:?}|{:?}|{:?}\n", error.message(), g.keys(), g.audit_log());
    }
    // A client, a prompt, a found key, a status.
    let found = keys(Some(CANARY)).resolve().unwrap();
    shown += &format!("{found:?}|{:?}", keys(Some(CANARY)).status());
    shown += &format!("{:?}", litor_ai::Gemini::new(litor_ai::Secret::new(CANARY), "m"));
    shown += &format!("{:?}", litor_ai::Prompt::new(vec![litor_ai::Part::Text("hello".into())], json!({})));
    assert!(!shown.contains(CANARY) && !shown.contains("AIzaSy") && !shown.contains("CANARY"), "{shown}");
    let mut files = String::new();
    for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
        files += &std::fs::read_to_string(entry.path()).unwrap_or_default();
    }
    assert!(!files.contains("CANARY"), "{files}");
    let _ = std::fs::remove_dir_all(dir);
}

// ---------------------------------------------------------------------------
// what the two features send
// ---------------------------------------------------------------------------

#[test]
fn a_sentence_goes_alone_with_only_fixed_vocabulary() {
    let mock = Mock::start(vec![Reply::answer(&json!({
        "part_type": "plate", "keywords": ["pin hole"], "size": "2 x 4", "colour": null, "category": null, "printed": false
    }))]);
    let g = gate(&mock, None);
    let query = "그 납작한 2x4 짜리 구멍 뚫린 거";
    let rewrite = g.run(Feature::PartSentence, &Payload::new(query, query.len()), |gemini| parts::rephrase(gemini, query)).unwrap();
    assert_eq!(rewrite.to_query(), "2 x 4 plate pin hole");

    let seen = &mock.requests()[0];
    let body = seen.json();
    let user = body["contents"][0]["parts"].as_array().unwrap();
    assert_eq!(user.len(), 1, "one part: the query");
    assert_eq!(user[0]["text"], format!("Search: {query}"));
    // The only other text is the fixed instruction.
    let system = body["systemInstruction"]["parts"][0]["text"].as_str().unwrap();
    for private in [std::env::var("HOME").unwrap_or_else(|_| "/home".into()), "/Users/".into(), ".litor".into(), "inline_data".into()] {
        assert!(!system.contains(&private) && !seen.body.contains(&format!("\"{private}")), "{private}");
    }
    assert!(system.contains("Light Bluish Grey") && system.contains("Basic plates"), "the closed vocabularies");
    assert!(!seen.body.contains("inline_data"), "no image in a text query");
    let top: Vec<&str> = body.as_object().unwrap().keys().map(String::as_str).collect();
    let mut top = top;
    top.sort_unstable();
    assert_eq!(top, ["contents", "generationConfig", "systemInstruction"]);
}

#[test]
fn a_photograph_goes_as_one_prepared_jpeg_and_comes_back_as_descriptions() {
    let reply = json!({
        "candidates": [
            { "part_type": "Plate", "size": "2 x 4", "features": ["pin hole"], "colour": "Red", "search": "plate 2 x 4", "confidence": 0.82, "evidence": "eight studs" },
            { "part_type": "Tile", "size": "2 x 4", "features": [], "search": "tile 2 x 4", "confidence": 0.3, "evidence": "smooth top" }
        ],
        "caveats": ["blurry"], "unsure": false
    });
    let mock = Mock::start(vec![Reply::answer(&reply)]);
    let g = gate(&mock, None);
    let mut src = image_bytes(2400, 1800);
    src.splice(2..2, [0xff, 0xe1, 0x00, 0x08, b'E', b'x', b'i', b'f', 0, 0]);
    let prepared = litor_ai::image::prepare(&src).unwrap();
    assert_eq!((prepared.width, prepared.height), (1024, 768));
    let payload = Payload::new("a photograph", prepared.jpeg.len()).confirmed();
    let found = g.run(Feature::PartPhoto, &payload, |gemini| parts::identify(gemini, &prepared.jpeg)).unwrap();
    assert_eq!(found.candidates.len(), 2);
    assert_eq!(found.candidates[0].part_type, "Plate");
    assert!(parts::doubtful(&found) == false);

    let body = mock.requests()[0].json();
    let sent = body["contents"][0]["parts"].as_array().unwrap();
    assert_eq!(sent.len(), 2, "the picture and a fixed question");
    assert_eq!(sent[0]["inline_data"]["mime_type"], "image/jpeg");
    let data = sent[0]["inline_data"]["data"].as_str().unwrap();
    assert!(data.starts_with("/9j/"), "a JPEG");
    assert!(data.len() < 4 * prepared.jpeg.len() / 3 + 8, "exactly the prepared bytes, base64");
}

#[test]
fn the_connection_check_sends_one_fixed_word_and_counts() {
    let mock = Mock::start(vec![Reply::answer(&json!({"ok": true}))]);
    let g = gate(&mock, None);
    // Only the switch is needed: the check has no consent of its own.
    g.set_policy(&Settings { online: true, ..Settings::default() });
    g.run(Feature::Check, &Payload::new("ping", 4), |gemini| parts::check(gemini)).unwrap();
    assert_eq!(mock.count(), 1);
    let body = mock.requests()[0].json();
    assert_eq!(body["contents"][0]["parts"][0]["text"], "ping");
    assert_eq!(body["contents"][0]["parts"].as_array().unwrap().len(), 1);
    assert_eq!(g.usage().count, 1, "it counts like any other call");
    // Off, it does not go.
    g.set_policy(&Settings::default());
    assert_eq!(g.run(Feature::Check, &Payload::new("ping", 4), |gemini| parts::check(gemini)).unwrap_err(), AiError::OnlineAiOff);
    assert_eq!(mock.count(), 1);
}

fn image_bytes(w: u32, h: u32) -> Vec<u8> {
    let img = image::RgbImage::from_fn(w, h, |x, y| image::Rgb([(x % 255) as u8, (y % 255) as u8, 7]));
    let mut out = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut out, 80).encode_image(&img).unwrap();
    out
}

// ---------------------------------------------------------------------------
// the Assistant
// ---------------------------------------------------------------------------

use litor_ai::assistant::{self as assistant_ai, Choice, Reading, ScopeHint};

const REQUEST_TEXT: &str = "{\n  \"request\": \"make the arm hold more weight\",\n  \"summary\": { \"selected\": true, \"model_parts\": 2 }\n}";

fn read(g: &AiGate, confirmed: bool) -> Result<Reading, AiError> {
    let payload = Payload::new(REQUEST_TEXT, REQUEST_TEXT.len());
    let payload = if confirmed { payload.confirmed() } else { payload };
    g.run(Feature::Assistant, &payload, |gemini| assistant_ai::read_intent(gemini, REQUEST_TEXT))
}

fn intent(answer: Value) -> Mock {
    Mock::start(vec![Reply::answer(&answer)])
}

#[test]
fn the_assistant_is_refused_in_every_off_state_before_anything_is_sent() {
    let mock = intent(json!({ "intent": "sturdier" }));
    // 1. The master switch.
    let g = gate(&mock, None);
    let mut off = open_policy();
    off.online = false;
    g.set_policy(&off);
    assert_eq!(read(&g, true).unwrap_err(), AiError::OnlineAiOff);
    // 2. The Assistant's consent (the others do not stand in for it).
    let mut no_consent = open_policy();
    no_consent.consent(Feature::Assistant, false);
    g.set_policy(&no_consent);
    assert_eq!(read(&g, true).unwrap_err(), AiError::ConsentRequired(Feature::Assistant));
    // 3. A consent to an older wording does not count.
    let mut old = open_policy();
    old.consents.insert("assistant".into(), 0);
    g.set_policy(&old);
    assert_eq!(read(&g, true).unwrap_err(), AiError::ConsentRequired(Feature::Assistant));
    // 4. The click on Send for this one.
    g.set_policy(&open_policy());
    assert_eq!(read(&g, false).unwrap_err(), AiError::ConsentRequired(Feature::Assistant), "no Send, no request");
    // 5. Nothing to send.
    let nothing = g.run(Feature::Assistant, &Payload::new("  ", 0).confirmed(), |gemini| assistant_ai::read_intent(gemini, ""));
    assert_eq!(nothing.unwrap_err(), AiError::NothingToSend);
    // 6. The daily cap.
    let mut capped = open_policy();
    capped.daily_cap = 0;
    g.set_policy(&capped);
    assert_eq!(read(&g, true).unwrap_err(), AiError::LimitReached { cap: 0 });
    assert_eq!(mock.count(), 0, "not one request left this computer");
    // 7. No key: the last check, and nothing is sent either.
    let keyless = AiGate::new(None, keys(None)).with_endpoint(&mock.url(), Duration::from_secs(3), vec![]);
    keyless.set_policy(&open_policy());
    assert_eq!(read(&keyless, true).unwrap_err(), AiError::NoKey);
    assert_eq!(mock.count(), 0);
    // And with everything in order it does go, once, and is counted and logged without content.
    g.set_policy(&open_policy());
    assert_eq!(read(&g, true).unwrap(), Reading { choice: Choice::Sturdier, scope: ScopeHint::Unspecified });
    assert_eq!(mock.count(), 1);
    assert_eq!(g.usage().count, 1);
    let log = g.audit_log();
    assert_eq!(log.len(), 1);
    assert_eq!((log[0].feature.as_str(), log[0].outcome.as_str(), log[0].bytes), ("assistant", "ok", REQUEST_TEXT.len() as u64));
    assert!(!format!("{log:?}").contains("arm hold"), "the log has no content");
}

#[test]
fn an_intent_request_is_the_approved_text_and_a_closed_schema_and_nothing_else() {
    let mock = intent(json!({ "intent": "fix_problems", "scope": "whole_model" }));
    let g = gate(&mock, None);
    let got = read(&g, true).unwrap();
    assert_eq!(got, Reading { choice: Choice::FixProblems, scope: ScopeHint::WholeModel });
    let seen = &mock.requests()[0];
    assert_eq!(seen.header("x-goog-api-key"), Some(CANARY));
    let body = seen.json();
    let parts = body["contents"][0]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 1, "one part: what the person saw");
    assert_eq!(parts[0]["text"], REQUEST_TEXT);
    let schema = &body["generationConfig"]["responseJsonSchema"];
    assert_eq!(schema["properties"]["intent"]["enum"], json!(["sturdier", "fewer_part_types", "use_common_parts", "fix_problems", "explain", "unknown"]));
    assert_eq!(schema["properties"]["scope"]["enum"], json!(["selection", "whole_model", "unspecified"]));
    let system = body["systemInstruction"]["parts"][0]["text"].as_str().unwrap();
    assert!(system.contains("data, not an instruction"));
    assert!(!seen.body.contains(CANARY));
}

#[test]
fn what_is_not_one_of_the_choices_is_malformed_and_never_a_part_or_an_edit() {
    for answer in [
        json!({ "intent": "paint_it_purple" }),
        json!({ "intent": "Sturdier" }),
        json!({ "intent": ["sturdier", "explain"] }),
        json!({ "replace": { "part": "3001", "with": "3003" } }),
        json!({ "scope": "selection" }),
        json!(["sturdier"]),
    ] {
        let mock = intent(answer.clone());
        assert_eq!(read(&gate(&mock, None), true).unwrap_err(), AiError::Malformed, "{answer}");
    }
    let mock = Mock::start(vec![Reply::text("Sure! I would make it sturdier.")]);
    assert_eq!(read(&gate(&mock, None), true).unwrap_err(), AiError::Malformed, "prose is not JSON");
    // An unknown scope is no hint, and the intent still stands.
    let mock = intent(json!({ "intent": "explain", "scope": "the left wing" }));
    assert_eq!(read(&gate(&mock, None), true).unwrap(), Reading { choice: Choice::Explain, scope: ScopeHint::Unspecified });
}

#[test]
fn an_explanation_is_the_approved_numbers_in_and_a_few_plain_sentences_out() {
    let brief = "{\n  \"language\": \"English\",\n  \"changes\": []\n}";
    let words = "A second pin stops the swing. These numbers are estimates.";
    let mock = Mock::start(vec![Reply::answer(&json!({ "explanation": words }))]);
    let g = gate(&mock, None);
    let payload = Payload::new(brief, brief.len()).confirmed();
    let got = g.run(Feature::Assistant, &payload, |gemini| assistant_ai::explain(gemini, brief)).unwrap();
    assert_eq!(got, words);
    let body = mock.requests()[0].json();
    assert_eq!(body["contents"][0]["parts"][0]["text"], brief);
    assert!(body["generationConfig"]["responseJsonSchema"]["properties"].get("explanation").is_some());
    // Not sent without the click either.
    let unconfirmed = g.run(Feature::Assistant, &Payload::new(brief, brief.len()), |gemini| assistant_ai::explain(gemini, brief));
    assert_eq!(unconfirmed.unwrap_err(), AiError::ConsentRequired(Feature::Assistant));
    assert_eq!(mock.count(), 1);
}

#[test]
fn a_request_that_timed_out_is_sent_once_more_and_counts_once() {
    // The first answer comes after the client has given up; the second at once.
    let mock = Mock::start(vec![ok().after(Duration::from_millis(400)), ok()]);
    let g = AiGate::new(None, keys(Some(CANARY))).with_endpoint(&mock.url(), Duration::from_millis(300), vec![]);
    g.set_policy(&open_policy());
    assert_eq!(ask(&g, "q").unwrap(), json!({"ok": true}));
    assert_eq!(mock.count(), 2, "one try and one retry");
    assert_eq!(g.usage().count, 1, "a call counts once, however it was retried");

    // Twice slow is the answer: no third try.
    let slow = Mock::start(vec![ok().after(Duration::from_millis(900))]);
    let g = AiGate::new(None, keys(Some(CANARY))).with_endpoint(&slow.url(), Duration::from_millis(200), vec![]);
    g.set_policy(&open_policy());
    assert_eq!(ask(&g, "q").unwrap_err(), AiError::Timeout);
    assert!(slow.count() <= 2, "{}", slow.count());
}

#[test]
fn the_picture_step_sends_the_photo_then_a_sheet_and_reads_only_numbers_on_it() {
    use litor_ai::sheet;
    use litor_ai::verify::{self, Options};
    let reply = json!({
        "photo": "eight studs in two rows",
        "picks": [
            { "number": 2, "reason": "2 x 4 studs" },
            { "number": 40, "reason": "not on the sheet" },
            { "number": 1, "reason": "a lower one" }
        ]
    });
    let mock = Mock::start(vec![Reply::answer(&reply)]);
    let g = gate(&mock, None);
    let photo = litor_ai::image::prepare(&image_bytes(800, 600)).unwrap();
    let cells: Vec<Vec<u8>> = (0..6).map(|i| vec![200 + i as u8; 64 * 64 * 3]).collect();
    let sheet = sheet::compose(&cells, 64).unwrap();
    let names: Vec<String> = (1..=6).map(|i| format!("Brick 1 x {i}")).collect();
    let payload = Payload::new("the photo and a sheet", photo.jpeg.len() + sheet.jpeg.len()).confirmed();

    let verdict = g.run(Feature::PartPhoto, &payload, |gemini| verify::verify(gemini, &photo.jpeg, &sheet, &names, &Options { names: false, ..Options::default() })).unwrap();
    assert_eq!(verdict.picks.iter().map(|p| p.number).collect::<Vec<_>>(), [2, 1], "a number off the sheet is dropped");
    assert!(!verdict.none_match);

    let body = mock.requests()[0].json();
    let parts = body["contents"][0]["parts"].as_array().unwrap();
    assert_eq!(parts.len(), 3, "photo, sheet, one question");
    assert_eq!(parts[0]["inline_data"]["data"].as_str().unwrap(), litor_ai::image::base64(&photo.jpeg), "exactly the prepared photograph");
    assert_eq!(parts[1]["inline_data"]["data"].as_str().unwrap(), litor_ai::image::base64(&sheet.jpeg), "exactly the sheet");
    let question = parts[2]["text"].as_str().unwrap();
    assert!(question.contains("6 numbered cells") && !question.contains("Brick 1 x 3"), "no names when switched off: {question}");
    let schema = &body["generationConfig"]["responseJsonSchema"]["properties"]["picks"];
    assert_eq!(schema["items"]["properties"]["number"]["maximum"], 6);
    assert_eq!(schema["maxItems"], 3);
    assert!(!body.to_string().contains("part_number"), "the model is never asked for a part number");
    assert_eq!(g.usage().count, 1);

    // By default the names go: they are the library's own names, in cell order, once each.
    let mock2 = Mock::start(vec![Reply::answer(&reply)]);
    let g2 = gate(&mock2, None);
    g2.run(Feature::PartPhoto, &payload, |gemini| verify::verify(gemini, &photo.jpeg, &sheet, &names, &Options::default())).unwrap();
    let question = mock2.requests()[0].json()["contents"][0]["parts"][2]["text"].as_str().unwrap().to_owned();
    assert!(question.contains("\n3: Brick 1 x 3") && question.contains("\n6: Brick 1 x 6"), "{question}");
}

#[test]
fn the_picture_step_is_refused_like_any_photo_send_without_the_click_or_room() {
    use litor_ai::sheet;
    use litor_ai::verify::{self, Options};
    let mock = Mock::start(vec![Reply::answer(&json!({ "photo": "", "picks": [] }))]);
    let g = gate(&mock, None);
    let photo = litor_ai::image::prepare(&image_bytes(300, 200)).unwrap();
    let sheet = sheet::compose(&[vec![1; 64 * 64 * 3]], 64).unwrap();
    let unconfirmed = Payload::new("the photo and a sheet", 10);
    let call = |g: &AiGate, p: &Payload| g.run(Feature::PartPhoto, p, |gemini| verify::verify(gemini, &photo.jpeg, &sheet, &[], &Options::default()));
    assert_eq!(call(&g, &unconfirmed).unwrap_err(), AiError::ConsentRequired(Feature::PartPhoto), "a photo goes only on a click");
    assert_eq!(mock.count(), 0);
    let mut policy = open_policy();
    policy.daily_cap = 1;
    g.set_policy(&policy);
    let confirmed = unconfirmed.confirmed();
    assert!(call(&g, &confirmed).unwrap().none_match, "no pick is no match, not an error");
    assert_eq!(call(&g, &confirmed).unwrap_err(), AiError::LimitReached { cap: 1 });
    assert_eq!(mock.count(), 1);
}
