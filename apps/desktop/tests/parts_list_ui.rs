//! The parts list (LITOR-12-13): a line per part and colour, searchable,
//! groupable and sortable; prices only on a button press, from a BrickLink
//! proxy that here is a socket this test opens; how much of the list is
//! priced said every time a sum is.
//!
//! No test reaches a real proxy. Skips itself without a GPU.

mod support;

use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::{Duration, Instant};

use egui_kittest::kittest::Queryable;
use litor_desktop::app::LitorApp;
use litor_desktop::app::command::Command;
use litor_desktop::ui::parts_list::{Action, Group, PriceShown};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

/// A proxy that answers `n` requests with what `reply` says for each request
/// line, then hands the request lines back.
fn proxy(n: usize, reply: fn(&str) -> (&'static str, String)) -> (String, std::thread::JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/api/store/v1", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let mut paths = Vec::new();
        for _ in 0..n {
            let (mut stream, _) = listener.accept().unwrap();
            let mut buf = [0u8; 2048];
            let read = stream.read(&mut buf).unwrap();
            let first = String::from_utf8_lossy(&buf[..read]).lines().next().unwrap_or("").to_owned();
            let (status, body) = reply(&first);
            let _ = write!(
                stream,
                "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            paths.push(first);
        }
        paths
    });
    (base, handle)
}

fn price_body(avg: &str) -> String {
    format!(r#"{{"meta":{{"code":200}},"data":{{"avg_price":"{avg}","qty_avg_price":"{avg}","min_price":"1.0000","max_price":"999.0000","unit_quantity":10,"total_quantity":100}}}}"#)
}

/// Three red 2x4 bricks, one blue brick and a yellow plate, apart.
fn model(app: &LitorApp) -> Option<(Model, Vec<PartInstanceId>)> {
    let (brick, plate) = (app.headless_find_part("3001")?, app.headless_find_part("3020")?);
    let mut model = Model::new();
    let mut ids = Vec::new();
    for (i, (part, colour)) in [(brick, 4), (brick, 4), (brick, 4), (brick, 1), (plate, 14)].into_iter().enumerate() {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, part, colour, Pos::from_cells(i as i32 * 8, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        ids.push(id);
    }
    Some((model, ids))
}

fn open_list(harness: &mut egui_kittest::Harness<'static, LitorApp>) -> Option<Vec<PartInstanceId>> {
    let (model, ids) = model(harness.state())?;
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(litor_desktop::app::Tab::Build));
    harness.state_mut().headless_parts_list_open();
    harness.run_steps(3);
    Some(ids)
}

fn wait_for_prices(harness: &mut egui_kittest::Harness<'static, LitorApp>) {
    let start = Instant::now();
    loop {
        std::thread::sleep(Duration::from_millis(10));
        harness.run_steps(1);
        let (_, _, running) = harness.state().headless_price_progress();
        if !running {
            return;
        }
        assert!(start.elapsed() < Duration::from_secs(20), "no answer");
    }
}

#[test]
fn every_part_and_colour_is_a_line_and_nothing_is_priced_or_asked_until_a_button_is_pressed() {
    let Some(mut harness) = support::app(SIZE) else { return };
    // A proxy that must never be called.
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}/api/store/v1", listener.local_addr().unwrap());
    harness.state_mut().headless_bricklink_proxy(&base);
    let Some(_) = open_list(&mut harness) else { return };
    harness.run_steps(10);

    let (rows, footer) = harness.state_mut().headless_parts_list();
    assert_eq!(rows.len(), 3, "3001 red, 3001 blue, 3020 yellow: {:?}", rows.iter().map(|r| (&r.part, &r.colour, r.qty)).collect::<Vec<_>>());
    assert_eq!(rows.iter().map(|r| r.qty).sum::<u32>(), 5);
    assert!(rows.iter().all(|r| r.price == PriceShown::NotAsked), "no price until asked");
    assert_eq!(footer.coverage, "0 of 3 lines priced");
    assert_eq!(footer.sum, "No prices yet");
    assert!(!footer.partial, "no sum at all, so no partial sum");
    assert!(footer.limits.contains("not a quote") && footer.limits.contains("shipping and fees"), "{}", footer.limits);
    assert!(footer.source.contains("BrickLink, stock average, new") && footer.source.contains("KRW"), "{}", footer.source);
    let buttons = harness.state_mut().headless_parts_list_buttons();
    assert_eq!(buttons.missing, 3, "the button says how many requests it makes");
    assert!(listener.accept().is_err(), "the proxy was not asked: looking at a list asks for nothing");
}

#[test]
fn get_prices_asks_once_per_line_shows_each_with_its_source_and_never_calls_a_partial_sum_complete() {
    let Some(mut harness) = support::app(SIZE) else { return };
    // Red 3001 is 200, blue 3001 is 404 (not sold in blue), yellow 3020 is 50.
    let (base, server) = proxy(3, |line| {
        if line.contains("PART/3001/price?color_id=5&") {
            ("200 OK", price_body("200.0000"))
        } else if line.contains("PART/3020/price?color_id=3&") {
            ("200 OK", price_body("50.0000"))
        } else {
            ("404 Not Found", r#"{"meta":{"code":404,"message":"Not Found"}}"#.to_owned())
        }
    });
    harness.state_mut().headless_bricklink_proxy(&base);
    let Some(ids) = open_list(&mut harness) else { return };

    harness.state_mut().headless_parts_list_press(Action::GetMissing);
    wait_for_prices(&mut harness);
    harness.run_steps(3);
    let paths = server.join().unwrap();
    assert_eq!(paths.len(), 3, "one request per line, no more: {paths:?}");
    assert!(paths.iter().all(|p| p.contains("guide_type=stock&new_or_used=N&currency_code=KRW")), "{paths:?}");
    // Nothing but part and colour numbers goes out.
    assert!(paths.iter().all(|p| p.starts_with("GET /api/store/v1/items/PART/")), "{paths:?}");

    let (rows, footer) = harness.state_mut().headless_parts_list();
    let red = rows.iter().find(|r| r.colour.contains("Red")).expect("a red line");
    assert!(matches!(&red.price, PriceShown::Priced { unit, total, old: false } if unit == "200 KRW" && total == "600 KRW"), "{:?}", red.price);
    assert!(red.price_tip.contains("BrickLink, stock average, new") && red.price_tip.contains("fetched"), "source and date: {}", red.price_tip);
    let blue = rows.iter().find(|r| r.colour.contains("Blue")).expect("a blue line");
    assert!(matches!(&blue.price, PriceShown::No(why) if why.contains("does not sell")), "{:?}", blue.price);
    assert_eq!(footer.coverage, "2 of 3 lines priced");
    assert!(footer.partial, "{footer:?}");
    assert!(footer.sum.starts_with("Sum of the priced lines: 650 KRW"), "{}", footer.sum);
    assert!(!footer.sum.starts_with("Total"), "a partial sum is not a total");
    assert!(footer.left_out.contains("1 line has no price"), "{}", footer.left_out);

    // And a second press asks for nothing: it is all known.
    let buttons = harness.state_mut().headless_parts_list_buttons();
    assert_eq!(buttons.missing, 0);

    // A click on a line selects its parts in the model.
    let key = red.key.clone();
    harness.state_mut().headless_parts_list_press(Action::Click { key, many: false });
    let mut selected = harness.state().headless_selection();
    selected.sort();
    assert_eq!(selected, ids[..3].to_vec(), "the three red bricks");

    // The CSV has the same numbers, with sources and dates, and says it is partial.
    let csv = harness.state_mut().headless_parts_list_csv().unwrap();
    assert!(csv.contains("200.0000,600.0000,KRW,\"BrickLink, stock average, new, fetched "), "{csv}");
    assert!(csv.contains("no price: BrickLink does not sell it in this colour"), "{csv}");
    assert!(csv.contains("partial: 2 of 3 lines priced"), "{csv}");
}

#[test]
fn a_list_with_every_line_priced_says_total_and_old_prices_are_shown_as_old() {
    let Some(mut harness) = support::app(SIZE) else { return };
    harness.state_mut().headless_bricklink_proxy("");
    let Some(_) = open_list(&mut harness) else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    harness.state_mut().headless_store_price("3001", 5, "KRW", 200.0, now - 10 * 24 * 3600);
    harness.state_mut().headless_store_price("3001", 7, "KRW", 100.0, now);
    harness.state_mut().headless_store_price("3020", 3, "KRW", 50.0, now);
    harness.run_steps(3);
    let (rows, footer) = harness.state_mut().headless_parts_list();
    assert_eq!(footer.coverage, "3 of 3 lines priced");
    assert!(footer.sum.starts_with("Total: 750 KRW"), "{}", footer.sum);
    assert!(!footer.partial);
    let red = rows.iter().find(|r| r.colour.contains("Red")).unwrap();
    assert!(matches!(red.price, PriceShown::Priced { old: true, .. }), "ten days is old, and still shown");
    assert!(red.price_tip.contains("More than a week old"), "{}", red.price_tip);
    let buttons = harness.state_mut().headless_parts_list_buttons();
    assert_eq!(buttons.old, 1, "the old one can be refreshed, and only on request");
    assert_eq!(buttons.missing, 0);
    // A currency is a price's own: in dollars nothing is priced.
    harness.state_mut().headless_set_price_currency("USD");
    harness.run_steps(3);
    let (_, footer) = harness.state_mut().headless_parts_list();
    assert_eq!(footer.coverage, "0 of 3 lines priced");
}

#[test]
fn search_group_and_sort_work_on_the_lines() {
    let Some(mut harness) = support::app(SIZE) else { return };
    harness.state_mut().headless_bricklink_proxy("");
    let Some(_) = open_list(&mut harness) else { return };
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs();
    harness.state_mut().headless_store_price("3001", 5, "KRW", 200.0, now);
    harness.state_mut().headless_store_price("3020", 3, "KRW", 50.0, now);
    harness.run_steps(3);

    harness.state_mut().headless_parts_list_view("blue", Group::None);
    let (rows, _) = harness.state_mut().headless_parts_list();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].colour.contains("Blue"));
    harness.state_mut().headless_parts_list_view("3020 yellow", Group::None);
    let (rows, _) = harness.state_mut().headless_parts_list();
    assert_eq!(rows.len(), 1);
    harness.state_mut().headless_parts_list_view("nothing like this", Group::None);
    assert!(harness.state_mut().headless_parts_list().0.is_empty());

    harness.state_mut().headless_parts_list_view("", Group::Colour);
    let heads = harness.state_mut().headless_parts_list_headers();
    assert_eq!(heads.len(), 3, "a heading per colour: {heads:?}");
    assert!(heads.iter().any(|(t, d)| t.contains("Red") && d.contains("3 parts") && d.contains("600 KRW")), "{heads:?}");

    harness.state_mut().headless_parts_list_view("", Group::Price);
    let heads = harness.state_mut().headless_parts_list_headers();
    assert_eq!(heads.iter().map(|h| h.0.as_str()).collect::<Vec<_>>(), ["Priced", "Not asked yet"]);

    harness.state_mut().headless_parts_list_view("", Group::Step);
    let heads = harness.state_mut().headless_parts_list_headers();
    assert_eq!(heads.len(), 1, "everything is in the first step: {heads:?}");

    // Sorted by the line total, the dearest first, and the unpriced last.
    harness.state_mut().headless_parts_list_view("", Group::None);
    harness.state_mut().headless_parts_list_press(Action::Sort(litor_desktop::ui::parts_list::Column::Total));
    let (rows, _) = harness.state_mut().headless_parts_list();
    assert!(matches!(&rows[0].price, PriceShown::Priced { total, .. } if total == "600 KRW"), "{:?}", rows[0].price);
    assert!(matches!(rows.last().unwrap().price, PriceShown::NotAsked), "no price goes last");
}

#[test]
fn a_lockout_stops_the_batch_and_is_said_not_hidden() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let (base, server) = proxy(1, |_| ("503 Service Unavailable", r#"{"meta":{"code":503,"message":"BrickLink quota lockout (429)"}}"#.to_owned()));
    harness.state_mut().headless_bricklink_proxy(&base);
    let Some(_) = open_list(&mut harness) else { return };
    harness.state_mut().headless_parts_list_press(Action::GetMissing);
    wait_for_prices(&mut harness);
    assert_eq!(server.join().unwrap().len(), 1, "stopped at the first refusal");
    harness.run_steps(3);
    let buttons = harness.state_mut().headless_parts_list_buttons();
    assert!(buttons.blocked.as_deref().is_some_and(|b| b.contains("nothing more is asked")), "{:?}", buttons.blocked);
    let (rows, footer) = harness.state_mut().headless_parts_list();
    assert!(rows.iter().all(|r| r.price == PriceShown::NotAsked), "a lockout is not a price");
    assert_eq!(footer.coverage, "0 of 3 lines priced");
}

#[test]
fn the_buttons_say_how_many_requests_they_make_and_a_click_on_a_row_selects_its_parts() {
    let Some(mut harness) = support::app(SIZE) else { return };
    let (base, server) = proxy(3, |_| ("200 OK", price_body("80.0000")));
    harness.state_mut().headless_bricklink_proxy(&base);
    let Some(ids) = open_list(&mut harness) else { return };
    harness.run_steps(3);

    // The window is on screen with its rows named for a screen reader.
    assert!(harness.query_by_label_contains("3020 ").is_some(), "a row for the plate");
    assert!(harness.query_by_label("0 of 3 lines priced").is_some());
    // Clicking a row picks it and selects its parts in the model.
    harness.get_by_label_contains("3020 ").click();
    harness.run_steps(3);
    assert_eq!(harness.state().headless_selection(), vec![ids[4]]);
    assert!(harness.query_by_label("Get prices for the 1 picked (1)").is_some(), "the picked line has a button of its own");

    // The button names how many requests it makes, and pressing it asks.
    harness.get_by_label("Get prices (3)").click();
    harness.run_steps(2);
    wait_for_prices(&mut harness);
    harness.run_steps(3);
    assert_eq!(server.join().unwrap().len(), 3);
    assert!(harness.query_by_label("3 of 3 lines priced").is_some());
    assert!(harness.query_by_label_contains("Total: ").is_some(), "every line is priced, so it is a total");
}
