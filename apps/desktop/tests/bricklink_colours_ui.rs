//! The colour picker offers a part the colours BrickLink sells it in: the
//! app asks a BrickLink proxy once, in BrickLink's colour numbers, and offers
//! them as LDraw's. With the proxy gone it offers what it always did.
//!
//! The proxy here is a socket this test opens; no test reaches a real one.
//! Skips itself without a GPU or the LDraw library.

mod support;

use std::io::{Read, Write};
use std::net::TcpListener;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

fn proxy(reply: &'static str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/api/store/v1", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buf = [0u8; 2048];
        let n = stream.read(&mut buf).unwrap();
        let first = String::from_utf8_lossy(&buf[..n]).lines().next().unwrap_or("").to_owned();
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
            reply.len()
        );
        first
    });
    (base, handle)
}

#[test]
fn a_part_is_offered_the_colours_bricklink_sells_it_in_as_ldraw_numbers() {
    let Some(mut harness) = support::app(SIZE) else { return };
    if !harness.state().headless_has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    // BrickLink's 11 is Black, 5 is Red, 86 is Light Bluish Gray: LDraw's 0, 4, 71.
    let (base, server) = proxy(r#"{"meta":{"code":200},"data":[{"color_id":5,"quantity":9},{"color_id":86,"quantity":8},{"color_id":11,"quantity":7}]}"#);
    harness.state_mut().headless_bricklink_proxy(&base);

    let (first, asking) = harness.state_mut().headless_picker_colours("3001");
    assert!(first.is_none() && asking, "nothing yet, and it says it is asking");
    let mut got = None;
    for _ in 0..200 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        harness.run_steps(1);
        if let (Some(codes), _) = harness.state_mut().headless_picker_colours("3001") {
            got = Some(codes);
            break;
        }
    }
    assert_eq!(got, Some(vec![0, 4, 71]), "BrickLink's numbers, as LDraw's");
    assert_eq!(server.join().unwrap(), "GET /api/store/v1/items/PART/3001/colors HTTP/1.1");
}

#[test]
fn with_no_proxy_there_the_picker_is_not_narrowed() {
    let Some(mut harness) = support::app(SIZE) else { return };
    if !harness.state().headless_has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let free = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}/api/store/v1", free.local_addr().unwrap());
    drop(free);
    harness.state_mut().headless_bricklink_proxy(&base);
    let _ = harness.state_mut().headless_picker_colours("3001");
    for _ in 0..200 {
        std::thread::sleep(std::time::Duration::from_millis(10));
        harness.run_steps(1);
        if !harness.state_mut().headless_picker_colours("3001").1 {
            break;
        }
    }
    let (colours, asking) = harness.state_mut().headless_picker_colours("3001");
    assert!(!asking, "it gave up asking");
    // Without Rebrickable's list either, nothing is known, which narrows nothing.
    assert!(colours.is_none() || harness.state().headless_catalog_has_availability());
}
