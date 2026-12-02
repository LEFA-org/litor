//! A Gemini stand-in on this computer, for tests: a listener on a loopback
//! port that answers from a script and writes down what it was asked.
//!
//! Every automated test of online code runs against this. No network, no
//! key. (Public so the desktop's tests can use it; not for anything else.)

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

/// One scripted answer.
#[derive(Debug, Clone)]
pub struct Reply {
    pub status: u16,
    pub body: String,
    pub headers: Vec<(String, String)>,
    /// How long to keep the caller waiting before answering.
    pub delay: Duration,
}

impl Reply {
    pub fn status(status: u16, body: impl Into<String>) -> Self {
        Self { status, body: body.into(), headers: Vec::new(), delay: Duration::ZERO }
    }

    /// A 200 whose one candidate holds `answer` as JSON text, as Gemini
    /// answers a request with a response schema.
    pub fn answer(answer: &Value) -> Self {
        Self::text(&answer.to_string())
    }

    /// A 200 whose candidate holds `text` as it is.
    pub fn text(text: &str) -> Self {
        let body = json!({
            "candidates": [{ "content": { "role": "model", "parts": [{ "text": text }] }, "finishReason": "STOP" }],
            "usageMetadata": { "promptTokenCount": 10, "candidatesTokenCount": 10, "totalTokenCount": 20 },
        });
        Self::status(200, body.to_string())
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.headers.push((name.to_owned(), value.to_owned()));
        self
    }

    pub fn after(mut self, delay: Duration) -> Self {
        self.delay = delay;
        self
    }
}

/// What the stand-in was asked.
#[derive(Debug, Clone)]
pub struct Seen {
    /// `POST /v1beta/models/x:generateContent HTTP/1.1`
    pub request_line: String,
    /// Lower-case names.
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl Seen {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(n, _)| n == name).map(|(_, v)| v.as_str())
    }

    pub fn json(&self) -> Value {
        serde_json::from_str(&self.body).unwrap_or(Value::Null)
    }
}

type Handler = Box<dyn Fn(&Seen) -> Reply + Send + Sync>;

#[derive(Default)]
struct State {
    /// Answers from the request itself, when there is one.
    handler: Mutex<Option<Handler>>,
    script: Mutex<Vec<Reply>>,
    next: Mutex<usize>,
    seen: Mutex<Vec<Seen>>,
    stop: AtomicBool,
}

/// The listener. Dropping it stops it.
pub struct Mock {
    state: Arc<State>,
    port: u16,
}

impl Mock {
    /// Answer with `script` in turn, and with its last entry once it runs
    /// out.
    pub fn start(script: Vec<Reply>) -> Self {
        Self::start_inner(script, None)
    }

    /// Answer each request by asking `handler`, which sees what was sent.
    pub fn start_with(handler: impl Fn(&Seen) -> Reply + Send + Sync + 'static) -> Self {
        Self::start_inner(Vec::new(), Some(Box::new(handler)))
    }

    fn start_inner(script: Vec<Reply>, handler: Option<Handler>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").expect("a loopback port");
        let port = listener.local_addr().expect("an address").port();
        listener.set_nonblocking(true).expect("non-blocking");
        let state = Arc::new(State { script: Mutex::new(script), handler: Mutex::new(handler), ..State::default() });
        let theirs = state.clone();
        std::thread::spawn(move || {
            while !theirs.stop.load(Ordering::SeqCst) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        let _ = stream.set_nonblocking(false);
                        serve(stream, &theirs);
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(3)),
                }
            }
        });
        Self { state, port }
    }

    /// Where to point a client: `http://127.0.0.1:PORT`.
    pub fn url(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Everything asked so far.
    pub fn requests(&self) -> Vec<Seen> {
        self.state.seen.lock().map(|s| s.clone()).unwrap_or_default()
    }

    pub fn count(&self) -> usize {
        self.requests().len()
    }

    /// Change what it answers from now on.
    pub fn script(&self, script: Vec<Reply>) {
        if let (Ok(mut s), Ok(mut n)) = (self.state.script.lock(), self.state.next.lock()) {
            *s = script;
            *n = 0;
        }
    }
}

impl Drop for Mock {
    fn drop(&mut self) {
        self.state.stop.store(true, Ordering::SeqCst);
    }
}

fn serve(mut stream: TcpStream, state: &State) {
    let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
    let mut buf = Vec::new();
    let mut chunk = [0u8; 8192];
    let (head_end, length) = loop {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => return,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
        if let Some(at) = buf.windows(4).position(|w| w == b"\r\n\r\n") {
            let head = String::from_utf8_lossy(&buf[..at]).to_ascii_lowercase();
            let length = head
                .lines()
                .find_map(|l| l.strip_prefix("content-length:").and_then(|v| v.trim().parse::<usize>().ok()))
                .unwrap_or(0);
            break (at + 4, length);
        }
    };
    while buf.len() < head_end + length {
        match stream.read(&mut chunk) {
            Ok(0) | Err(_) => break,
            Ok(n) => buf.extend_from_slice(&chunk[..n]),
        }
    }
    let head = String::from_utf8_lossy(&buf[..head_end]).into_owned();
    let mut lines = head.lines();
    let request_line = lines.next().unwrap_or("").to_owned();
    let headers = lines
        .filter_map(|l| l.split_once(':'))
        .map(|(n, v)| (n.trim().to_ascii_lowercase(), v.trim().to_owned()))
        .collect();
    let body = String::from_utf8_lossy(&buf[head_end..(head_end + length).min(buf.len())]).into_owned();
    let seen = Seen { request_line, headers, body };
    let answered = state.handler.lock().ok().and_then(|h| h.as_ref().map(|h| h(&seen)));
    if let Ok(mut log) = state.seen.lock() {
        log.push(seen);
    }
    let reply = answered.unwrap_or_else(|| {
        let script = state.script.lock().map(|s| s.clone()).unwrap_or_default();
        let mut next = state.next.lock().expect("script position");
        let reply = script.get(*next).or(script.last()).cloned().unwrap_or_else(|| Reply::status(500, "no script"));
        *next += 1;
        reply
    });
    std::thread::sleep(reply.delay);
    let mut out = format!("HTTP/1.1 {} X\r\nContent-Type: application/json\r\nConnection: close\r\nContent-Length: {}\r\n", reply.status, reply.body.len());
    for (n, v) in &reply.headers {
        out.push_str(&format!("{n}: {v}\r\n"));
    }
    out.push_str("\r\n");
    let _ = stream.write_all(out.as_bytes());
    let _ = stream.write_all(reply.body.as_bytes());
    let _ = stream.flush();
}
