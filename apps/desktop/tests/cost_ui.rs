//! Cost optimisation (LITOR-09-15) in the whole app: the Assistant looks at
//! the most expensive priced lines for parts that fit and cost less, asks
//! BrickLink for the prices it needs **only after being told it may**, shows
//! what each swap saves and what it changes, and applies nothing without an
//! approval — one edit, one undo.
//!
//! The proxy is a socket this test opens; no test reaches a real one. Skips
//! itself without a GPU.

mod support;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use litor_desktop::app::LitorApp;
use litor_desktop::app::command::Command;
use litor_model::{Model, Orientation, PartInstance, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

type Reply = fn(&str) -> (&'static str, String);

/// A proxy that answers whatever it is asked, from `reply`, until told to
/// stop, and hands back the request lines.
struct Proxy {
    base: String,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<Vec<String>>>,
}

impl Proxy {
    fn start(reply: Reply) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let base = format!("http://{}/api/store/v1", listener.local_addr().unwrap());
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let mut paths = Vec::new();
            while !flag.load(Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut stream, _)) => {
                        stream.set_nonblocking(false).unwrap();
                        let mut buf = [0u8; 2048];
                        let read = stream.read(&mut buf).unwrap_or(0);
                        let first = String::from_utf8_lossy(&buf[..read]).lines().next().unwrap_or("").to_owned();
                        let (status, body) = reply(&first);
                        let _ = write!(
                            stream,
                            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        paths.push(first);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(3)),
                }
            }
            paths
        });
        Self { base, stop, thread: Some(thread) }
    }

    fn finish(mut self) -> Vec<String> {
        self.stop.store(true, Ordering::Relaxed);
        self.thread.take().unwrap().join().unwrap()
    }
}

fn price_body(avg: &str) -> String {
    format!(r#"{{"meta":{{"code":200}},"data":{{"avg_price":"{avg}","qty_avg_price":"{avg}","min_price":"1.0000","max_price":"999.0000","unit_quantity":10,"total_quantity":100}}}}"#)
}

fn not_sold() -> (&'static str, String) {
    ("404 Not Found", r#"{"meta":{"code":404,"message":"Not Found"}}"#.to_owned())
}

/// Three red 2x4 bricks, apart, and a priced line for them: 200 won each.
fn start(harness: &mut egui_kittest::Harness<'static, LitorApp>, base: &str) -> bool {
    let Some(brick) = harness.state().headless_find_part("3001") else { return false };
    let mut model = Model::new();
    for i in 0..3 {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::from_cells(i * 8, 0, 0), Orientation::IDENTITY, StepId::FIRST));
    }
    harness.state_mut().headless_bricklink_proxy(base);
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(litor_desktop::app::Tab::Build));
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    harness.state_mut().headless_store_price("3001", 5, "KRW", 200.0, now);
    harness.run_steps(3);
    true
}

fn until(harness: &mut egui_kittest::Harness<'static, LitorApp>, what: &str, done: impl Fn(&LitorApp) -> bool) {
    let begun = Instant::now();
    while !done(harness.state()) {
        std::thread::sleep(Duration::from_millis(10));
        harness.run_steps(1);
        assert!(begun.elapsed() < Duration::from_secs(30), "gave up waiting for {what}");
    }
}

#[test]
fn it_waits_for_the_go_ahead_before_asking_and_asks_for_part_and_colour_numbers_only() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let proxy = Proxy::start(|line| {
        // Any stand-in in red is 100 won; the library decides which ones fit.
        if line.contains("/price?color_id=5&") && !line.contains("PART/3001/") { ("200 OK", price_body("100.0000")) } else { not_sold() }
    });
    if !start(&mut harness, &proxy.base) {
        return;
    }
    harness.state_mut().headless_find_cheaper(false);
    until(&mut harness, "the question", |a| a.headless_cost_consent().is_some());
    let needed = harness.state().headless_cost_consent().unwrap();
    assert!((1..=3).contains(&needed), "at most three stand-ins for the one line: {needed}");
    std::thread::sleep(Duration::from_millis(100));
    assert!(proxy.stop.load(Ordering::Relaxed) == false);
    // Nothing has been asked: it waits.
    assert!(harness.state().headless_cost_cards().is_empty());
    assert!(harness.state().headless_cost_busy(), "waiting for an answer from the person");

    harness.state_mut().headless_cost_get_prices();
    until(&mut harness, "the suggestions", |a| !a.headless_cost_busy());
    harness.run_steps(2);

    let cards = harness.state().headless_cost_cards();
    assert_eq!(cards.len(), 1, "{cards:?}");
    let (title, figures, tag, on) = &cards[0];
    assert!(title.starts_with("Use ") && title.ends_with(" for 3 x 3001"), "{title}");
    let stand_in = title.trim_start_matches("Use ").trim_end_matches(" for 3 x 3001").to_owned();
    assert!(*on, "a swap of the same look starts ticked");
    assert!(figures.iter().any(|f| f == "200 KRW each now, 100 KRW each after: 100 KRW less each (50%)"), "{figures:?}");
    assert!(figures.iter().any(|f| f == "Saves 300 KRW on 3 parts"), "{figures:?}");
    // Another shape says so, in the figures and in a label; the real library
    // also says how many connectors are kept (the procedural parts have none).
    assert!(figures.iter().any(|f| f.starts_with("Keeps every connector (") || f.starts_with("Different shape: it fills ")), "{figures:?}");
    assert!(figures.iter().any(|f| f.contains("BrickLink stock average for a new part, KRW, prices fetched")), "source, currency, date: {figures:?}");
    // A swap to a part of the same shape has no look label; one of another shape does.
    let other_shape = figures.iter().any(|f| f.starts_with("Different shape"));
    assert_eq!(tag.is_some(), other_shape, "{tag:?} {figures:?}");
    assert!(tag.as_deref().is_none_or(|t| t.contains("another shape")), "{tag:?}");
    let remarks = harness.state().headless_assistant_remarks();
    assert!(remarks.iter().any(|r| r.starts_with("Everything ticked saves 300 KRW on 3 parts (50%")), "{remarks:?}");
    assert!(
        remarks.iter().any(|r| r.contains("not a quote") && r.contains("in stock") && r.contains("shipping and fees")),
        "the limits are written where the suggestions are: {remarks:?}"
    );

    let paths = proxy.finish();
    assert_eq!(paths.len(), needed, "exactly what it said it would ask for: {paths:?}");
    assert!(paths.iter().all(|p| p.starts_with("GET /api/store/v1/items/PART/") && p.contains("/price?color_id=5&guide_type=stock&new_or_used=N&currency_code=KRW")), "{paths:?}");

    // Nothing has changed until it is approved; then it is one edit and one undo.
    let before = harness.state().headless_model_parts();
    assert_eq!(before, ["3001", "3001", "3001"]);
    let depth = harness.state().headless_history_depth();
    harness.state_mut().headless_assistant_apply_all(0);
    harness.run_steps(2);
    assert_eq!(harness.state().headless_model_parts(), [stand_in.as_str(); 3]);
    assert_eq!(harness.state().headless_history_depth(), depth + 1, "one undo step");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(harness.state().headless_model_parts(), before);
}

#[test]
fn declining_the_questions_suggests_from_what_is_known_and_asks_nothing() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let proxy = Proxy::start(|_| not_sold());
    if !start(&mut harness, &proxy.base) {
        return;
    }
    harness.state_mut().headless_find_cheaper(false);
    until(&mut harness, "the question", |a| a.headless_cost_consent().is_some());
    harness.state_mut().headless_cost_skip();
    harness.run_steps(2);
    assert!(!harness.state().headless_cost_busy());
    assert!(harness.state().headless_cost_cards().is_empty(), "no stand-in has a price, so none is proposed");
    let remarks = harness.state().headless_assistant_remarks();
    assert!(remarks.iter().any(|r| r.contains("could not be priced, so it is not offered") || r.contains("could not be priced, so they are not offered")), "{remarks:?}");
    assert!(proxy.finish().is_empty(), "declined: nothing was asked");
}

#[test]
fn a_commoner_colour_is_a_separate_labelled_suggestion_that_starts_unticked() {
    let Some(mut harness) = support::app(SIZE) else { return };
    // The part swap is not sold; the same brick in light bluish grey (BrickLink 86) is 120.
    let proxy = Proxy::start(|line| {
        if line.contains("PART/3001/price?color_id=86&") { ("200 OK", price_body("120.0000")) } else { not_sold() }
    });
    if !start(&mut harness, &proxy.base) {
        return;
    }
    harness.state_mut().headless_find_cheaper(true);
    until(&mut harness, "the question", |a| a.headless_cost_consent().is_some());
    harness.state_mut().headless_cost_get_prices();
    until(&mut harness, "the suggestions", |a| !a.headless_cost_busy());
    harness.run_steps(2);
    let cards = harness.state().headless_cost_cards();
    assert_eq!(cards.len(), 1, "{cards:?}");
    let (title, figures, tag, on) = &cards[0];
    assert!(title.starts_with("Paint 3 x 3001 ") && title.contains("instead of"), "{title}");
    assert!(!*on, "a change of look is off until it is ticked");
    assert!(tag.as_deref().is_some_and(|t| t.contains("Appearance changes")), "{tag:?}");
    assert!(figures.iter().any(|f| f.starts_with("200 KRW each now, 120 KRW each after")), "{figures:?}");
    let remarks = harness.state().headless_assistant_remarks();
    assert!(!remarks.iter().any(|r| r.starts_with("Everything ticked saves")), "nothing ticked saves nothing: {remarks:?}");
    assert!(remarks.iter().any(|r| r.contains("those suggestions change how the model looks")), "{remarks:?}");
    let _ = proxy.finish();

    // Ticked and applied, it repaints and one undo takes it back.
    let before = harness.state().headless_part_colours();
    harness.state_mut().headless_assistant_apply_all(0);
    harness.run_steps(2);
    assert!(harness.state().headless_part_colours().iter().all(|(_, c)| *c == 71), "light bluish grey");
    harness.state_mut().headless_command(Command::Undo);
    harness.run_steps(2);
    assert_eq!(harness.state().headless_part_colours(), before);
}

#[test]
fn a_lockout_while_asking_ends_with_what_is_known_and_says_so() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let proxy = Proxy::start(|_| ("503 Service Unavailable", r#"{"meta":{"code":503,"message":"BrickLink quota lockout (429)"}}"#.to_owned()));
    if !start(&mut harness, &proxy.base) {
        return;
    }
    harness.state_mut().headless_find_cheaper(false);
    until(&mut harness, "the question", |a| a.headless_cost_consent().is_some());
    harness.state_mut().headless_cost_get_prices();
    until(&mut harness, "the end of the batch", |a| !a.headless_cost_busy());
    harness.run_steps(2);
    assert!(harness.state().headless_cost_cards().is_empty(), "a lockout is not a price: nothing is proposed");
    let paths = proxy.finish();
    assert_eq!(paths.len(), 1, "it stopped at the first refusal: {paths:?}");
    let remarks = harness.state().headless_assistant_remarks();
    assert!(remarks.iter().any(|r| r.contains("could not be priced")), "{remarks:?}");
}
