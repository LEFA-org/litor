//! The browser sign-in, end to end: the "browser" here is a GET of the
//! callback URL, the way a real one follows the connect page's redirect.

mod common;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use common::{Mock, Reply};
use litor_lefa::{LefaError, SignIn, SignInError, util};
use serde_json::json;

/// GET a URL on 127.0.0.1 and return the status and the body.
fn browse(url: &str) -> (u16, String) {
    let rest = url.strip_prefix("http://").unwrap();
    let (host, target) = rest.split_once('/').unwrap();
    let mut s = TcpStream::connect(host).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(s, "GET /{target} HTTP/1.1\r\nHost: {host}\r\nAccept: text/html\r\n\r\n").unwrap();
    let mut out = String::new();
    s.read_to_string(&mut out).unwrap();
    let status = out.split_whitespace().nth(1).unwrap().parse().unwrap();
    let body = out.split_once("\r\n\r\n").map(|(_, b)| b.to_owned()).unwrap_or_default();
    (status, body)
}

fn exchanging(token: &'static str) -> Mock {
    Mock::start(move |r| {
        if r.target == "/api/litor/v1/connect/exchange" && r.json()["code"] == "good-code" {
            Reply::json(200, json!({ "token": token }))
        } else {
            Reply::error(400, "That code is not valid.")
        }
    })
}

fn wait(sign_in: &mut SignIn) -> Result<String, SignInError> {
    let start = Instant::now();
    loop {
        if let Some(r) = sign_in.poll() {
            return r;
        }
        assert!(start.elapsed() < Duration::from_secs(10), "the sign-in never ended");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn the_whole_loopback_flow_ends_in_a_token() {
    let lefa = exchanging("lefa_fresh");
    let client = lefa.client(None);
    let mut sign_in = SignIn::start(&client, "Ana's Mac", Duration::from_secs(30)).unwrap();

    // The page to open: on the server, with our redirect, state and name.
    let url = sign_in.url().to_owned();
    let (page, query) = url.split_once('?').unwrap();
    assert_eq!(page, format!("{}/connect/litor", lefa.base));
    let q = util::query_pairs(query);
    let get = |k: &str| q.iter().find(|(n, _)| n == k).map(|(_, v)| v.clone()).unwrap();
    assert_eq!(get("redirect_uri"), sign_in.redirect_uri());
    assert!(sign_in.redirect_uri().starts_with("http://127.0.0.1:") && sign_in.redirect_uri().ends_with("/callback"));
    assert_eq!(get("state"), sign_in.state());
    assert!(sign_in.state().len() >= 32, "unguessable");
    assert_eq!(get("device"), "Ana's Mac");
    assert_eq!(get("code_challenge_method"), "S256");
    let challenge = get("code_challenge");
    assert_eq!(sign_in.poll(), None, "waiting for the browser");

    // A browser asks for its favicon first; that is not the answer.
    let base = sign_in.redirect_uri().trim_end_matches("/callback").to_owned();
    assert_eq!(browse(&format!("{base}/favicon.ico")).0, 404);
    assert_eq!(sign_in.poll(), None);

    // Connect: the browser comes back with a code.
    let (status, body) = browse(&format!("{}?code=good-code&state={}", sign_in.redirect_uri(), sign_in.state()));
    assert_eq!(status, 200);
    assert!(body.contains("You can go back to Litor."), "{body}");
    assert_eq!(wait(&mut sign_in), Ok("lefa_fresh".into()));
    assert_eq!(sign_in.poll(), None, "answered once");

    // The verifier goes only to the exchange, and its SHA-256 is the challenge.
    let r = lefa.only();
    assert_eq!(r.json()["code"], "good-code");
    let verifier = r.json()["code_verifier"].as_str().unwrap().to_owned();
    assert!((43..=128).contains(&verifier.len()) && !url.contains(&verifier), "{verifier}");
    assert_eq!(util::pkce_challenge(&verifier), challenge);
    assert_eq!(r.header("authorization"), None);
}

#[test]
fn a_callback_for_another_sign_in_is_refused_and_nothing_is_exchanged() {
    let lefa = exchanging("lefa_x");
    let mut sign_in = SignIn::start(&lefa.client(None), "dev", Duration::from_secs(30)).unwrap();
    let (status, body) = browse(&format!("{}?code=good-code&state=not-the-state", sign_in.redirect_uri()));
    assert_eq!(status, 400);
    assert!(body.contains("Go back to Litor"), "{body}");
    assert_eq!(wait(&mut sign_in), Err(SignInError::StateMismatch));
    assert!(lefa.requests().is_empty(), "the code was not traded");
}

#[test]
fn cancel_on_the_page_is_declined() {
    let lefa = exchanging("lefa_x");
    let mut sign_in = SignIn::start(&lefa.client(None), "dev", Duration::from_secs(30)).unwrap();
    let (status, body) = browse(&format!("{}?error=cancelled&state={}", sign_in.redirect_uri(), sign_in.state()));
    assert_eq!(status, 200);
    assert!(body.contains("You can go back to Litor."), "{body}");
    assert_eq!(wait(&mut sign_in), Err(SignInError::Declined));
    assert!(lefa.requests().is_empty());
}

#[test]
fn a_code_the_server_refuses_ends_in_the_exchange_error() {
    let lefa = exchanging("lefa_x");
    let mut sign_in = SignIn::start(&lefa.client(None), "dev", Duration::from_secs(30)).unwrap();
    let (status, body) = browse(&format!("{}?code=stale&state={}", sign_in.redirect_uri(), sign_in.state()));
    assert_eq!(status, 200);
    assert!(body.contains("try again"), "{body}");
    assert_eq!(
        wait(&mut sign_in),
        Err(SignInError::Exchange(LefaError::Server { status: 400, message: "That code is not valid.".into() }))
    );
}

#[test]
fn the_app_can_cancel_a_sign_in() {
    let lefa = exchanging("lefa_x");
    let mut sign_in = SignIn::start(&lefa.client(None), "dev", Duration::from_secs(30)).unwrap();
    let redirect = sign_in.redirect_uri().to_owned();
    sign_in.cancel();
    assert_eq!(wait(&mut sign_in), Err(SignInError::Cancelled));
    // And the port is let go.
    let start = Instant::now();
    let addr = redirect.trim_start_matches("http://").trim_end_matches("/callback").to_owned();
    while TcpStream::connect(&addr).is_ok() {
        assert!(start.elapsed() < Duration::from_secs(5), "still listening");
        std::thread::sleep(Duration::from_millis(10));
    }
}

#[test]
fn a_sign_in_nobody_answers_times_out() {
    let lefa = exchanging("lefa_x");
    let started = Instant::now();
    let sign_in = SignIn::start(&lefa.client(None), "dev", Duration::from_millis(150)).unwrap();
    assert_eq!(sign_in.wait(), Err(SignInError::TimedOut));
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_waker_hears_the_end() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let lefa = exchanging("lefa_x");
    let woken = Arc::new(AtomicBool::new(false));
    let w = woken.clone();
    let sign_in = SignIn::start_with_waker(
        &lefa.client(None),
        "dev",
        Duration::from_millis(50),
        Some(Arc::new(move || w.store(true, Ordering::SeqCst))),
    )
    .unwrap();
    assert_eq!(sign_in.wait(), Err(SignInError::TimedOut));
    let start = Instant::now();
    while !woken.load(Ordering::SeqCst) {
        assert!(start.elapsed() < Duration::from_secs(5));
        std::thread::sleep(Duration::from_millis(2));
    }
}
