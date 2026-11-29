//! Signing in through the browser, over a loopback redirect (RFC 8252 §7.3).
//!
//! 1. [`SignIn::start`] listens on `http://127.0.0.1:<port>/callback` and
//!    makes the connect page's URL with a random `state` and a PKCE
//!    `code_challenge` (RFC 7636): the SHA-256 of a verifier that never
//!    leaves this process until the exchange.
//! 2. The caller opens [`SignIn::url`] in the browser (the desktop app has
//!    `reveal::open`). The person signs in if they must, and says Connect or
//!    Cancel.
//! 3. The browser comes back to the callback. A background thread checks the
//!    `state`, trades the code and the verifier for a token
//!    ([`crate::Client::exchange`]) — a code caught on the way is useless
//!    without the verifier — and
//!    tells the browser it can go back to Litor.
//! 4. The UI polls [`SignIn::poll`] each frame and gets the token, or why
//!    there is none. Save it with [`crate::TokenStore::save`].
//!
//! Dropping a `SignIn` cancels it and frees the port.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use crate::{Client, LefaError};

/// How long a sign-in waits for the browser by default. The server's code
/// is good for five minutes; the person may have to sign in first.
pub const DEFAULT_TIMEOUT: Duration = Duration::from_secs(10 * 60);

/// Why a sign-in ended without a token.
#[derive(Debug, Clone, PartialEq)]
pub enum SignInError {
    /// The person pressed Cancel on the connect page (`error=cancelled`).
    Declined,
    /// The app called [`SignIn::cancel`], or dropped the `SignIn`.
    Cancelled,
    /// No answer from the browser in time.
    TimedOut,
    /// The browser came back with a `state` that is not this sign-in's: a
    /// stale tab, or someone else's link. Nothing was exchanged.
    StateMismatch,
    /// The page sent back an error other than Cancel.
    Refused(String),
    /// The code came back, but trading it for a token failed: a 400 for a
    /// wrong, used or expired code, or the server out of reach.
    Exchange(LefaError),
    /// The loopback port could not be opened or listened on.
    Listen(String),
}

impl std::fmt::Display for SignInError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Declined => f.write_str("the connection was declined in the browser"),
            Self::Cancelled => f.write_str("sign-in cancelled"),
            Self::TimedOut => f.write_str("sign-in timed out"),
            Self::StateMismatch => f.write_str("the browser answered for a different sign-in"),
            Self::Refused(e) => write!(f, "the connect page answered: {e}"),
            Self::Exchange(e) => write!(f, "could not finish signing in: {e}"),
            Self::Listen(e) => write!(f, "could not listen for the browser: {e}"),
        }
    }
}

impl std::error::Error for SignInError {}

/// A browser sign-in under way.
#[derive(Debug)]
pub struct SignIn {
    url: String,
    redirect_uri: String,
    state: String,
    stop: Arc<AtomicBool>,
    receive: mpsc::Receiver<Result<String, SignInError>>,
    finished: bool,
}

impl SignIn {
    /// Start listening, for at most `timeout` (see [`DEFAULT_TIMEOUT`]).
    /// `device` names this computer on the connect page and in the token's
    /// name ("Litor on <device>"); [`device_name`] guesses one.
    pub fn start(client: &Client, device: &str, timeout: Duration) -> Result<Self, SignInError> {
        Self::start_with_waker(client, device, timeout, None)
    }

    /// The same, calling `wake` when it ends: `ctx.request_repaint()`.
    pub fn start_with_waker(
        client: &Client,
        device: &str,
        timeout: Duration,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
    ) -> Result<Self, SignInError> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).map_err(|e| SignInError::Listen(e.to_string()))?;
        listener.set_nonblocking(true).map_err(|e| SignInError::Listen(e.to_string()))?;
        let port = listener.local_addr().map_err(|e| SignInError::Listen(e.to_string()))?.port();
        let redirect_uri = format!("http://127.0.0.1:{port}/callback");
        let state = crate::util::random_hex(24);
        // 64 hex characters: inside PKCE's 43–128 of [A-Za-z0-9-._~].
        let verifier = crate::util::random_hex(32);
        let url = client.connect_url(&redirect_uri, &state, device, &crate::util::pkce_challenge(&verifier));

        let stop = Arc::new(AtomicBool::new(false));
        let (send, receive) = mpsc::channel();
        let waiting = Waiting { listener, state: state.clone(), verifier, client: client.clone(), stop: stop.clone() };
        std::thread::Builder::new()
            .name("lefa-sign-in".into())
            .spawn(move || {
                let result = waiting.run(Instant::now() + timeout);
                let _ = send.send(result);
                if let Some(wake) = wake {
                    wake();
                }
            })
            .map_err(|e| SignInError::Listen(e.to_string()))?;
        Ok(Self { url, redirect_uri, state, stop, receive, finished: false })
    }

    /// The page to open in the browser.
    pub fn url(&self) -> &str {
        &self.url
    }

    /// Where the browser is sent back to: `http://127.0.0.1:<port>/callback`.
    pub fn redirect_uri(&self) -> &str {
        &self.redirect_uri
    }

    /// The `state` the callback must bring back.
    pub fn state(&self) -> &str {
        &self.state
    }

    /// The token, or why there is none, once; `None` while waiting and after.
    pub fn poll(&mut self) -> Option<Result<String, SignInError>> {
        if self.finished {
            return None;
        }
        match self.receive.try_recv() {
            Ok(result) => {
                self.finished = true;
                Some(result)
            }
            Err(mpsc::TryRecvError::Empty) => None,
            Err(mpsc::TryRecvError::Disconnected) => {
                self.finished = true;
                Some(Err(SignInError::Listen("the sign-in thread stopped".into())))
            }
        }
    }

    /// Block until the sign-in ends. Not on the UI thread.
    pub fn wait(mut self) -> Result<String, SignInError> {
        self.finished = true;
        self.receive.recv().unwrap_or_else(|_| Err(SignInError::Listen("the sign-in thread stopped".into())))
    }

    /// Stop waiting. The sign-in ends in [`SignInError::Cancelled`] within a
    /// moment, unless the browser's answer was already being handled.
    pub fn cancel(&self) {
        self.stop.store(true, Ordering::Relaxed);
    }
}

impl Drop for SignIn {
    fn drop(&mut self) {
        self.cancel();
    }
}

/// The background half.
struct Waiting {
    listener: TcpListener,
    state: String,
    verifier: String,
    client: Client,
    stop: Arc<AtomicBool>,
}

/// What the page in the browser says. Plain, and in English: it is a
/// browser tab, not Litor's own screen, and there is no `t()` here.
const PAGE_DONE: &str = "Litor is connected. You can go back to Litor.";
const PAGE_DECLINED: &str = "Litor was not connected. You can go back to Litor.";
const PAGE_FAILED: &str = "Litor could not finish connecting. Go back to Litor and try again.";
const PAGE_STALE: &str = "This sign-in is not the one Litor is waiting for. Go back to Litor and try again.";

impl Waiting {
    fn run(self, deadline: Instant) -> Result<String, SignInError> {
        loop {
            if self.stop.load(Ordering::Relaxed) {
                return Err(SignInError::Cancelled);
            }
            if Instant::now() >= deadline {
                return Err(SignInError::TimedOut);
            }
            match self.listener.accept() {
                Ok((stream, _)) => {
                    if let Some(result) = self.answer(stream) {
                        return result;
                    }
                }
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    std::thread::sleep(Duration::from_millis(20));
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(SignInError::Listen(e.to_string())),
            }
        }
    }

    /// Answer one request. `Some` when it ended the sign-in.
    fn answer(&self, mut stream: TcpStream) -> Option<Result<String, SignInError>> {
        let _ = stream.set_nonblocking(false);
        let _ = stream.set_read_timeout(Some(Duration::from_secs(5)));
        let _ = stream.set_write_timeout(Some(Duration::from_secs(5)));
        let Some(target) = read_request_target(&mut stream) else {
            respond(&mut stream, 400, "Bad request.");
            return None;
        };
        let (path, query) = target.split_once('?').unwrap_or((target.as_str(), ""));
        if path != "/callback" {
            // A favicon, a prefetch: not the answer being waited for.
            respond(&mut stream, 404, "Not found.");
            return None;
        }
        let pairs = crate::util::query_pairs(query);
        let get = |key: &str| pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str());
        if get("state") != Some(self.state.as_str()) {
            respond(&mut stream, 400, PAGE_STALE);
            return Some(Err(SignInError::StateMismatch));
        }
        if let Some(error) = get("error") {
            respond(&mut stream, 200, PAGE_DECLINED);
            return Some(Err(if error == "cancelled" {
                SignInError::Declined
            } else {
                SignInError::Refused(error.to_owned())
            }));
        }
        let Some(code) = get("code").filter(|c| !c.is_empty()) else {
            respond(&mut stream, 400, PAGE_FAILED);
            return Some(Err(SignInError::Refused("no code".into())));
        };
        match self.client.exchange(code, &self.verifier) {
            Ok(token) => {
                respond(&mut stream, 200, PAGE_DONE);
                Some(Ok(token))
            }
            Err(e) => {
                respond(&mut stream, 200, PAGE_FAILED);
                Some(Err(SignInError::Exchange(e)))
            }
        }
    }
}

/// The request line's target, `/callback?…`, for a GET. The rest of the
/// head is read and dropped; a callback has no body.
fn read_request_target(stream: &mut TcpStream) -> Option<String> {
    let mut head = Vec::with_capacity(1024);
    let mut buf = [0u8; 1024];
    while !head.windows(4).any(|w| w == b"\r\n\r\n") {
        let n = stream.read(&mut buf).ok()?;
        if n == 0 {
            break;
        }
        head.extend_from_slice(&buf[..n]);
        if head.len() > 16 * 1024 {
            return None;
        }
    }
    let text = String::from_utf8_lossy(&head);
    let line = text.lines().next()?;
    let mut words = line.split_whitespace();
    let method = words.next()?;
    let target = words.next()?;
    (method == "GET").then(|| target.to_owned())
}

fn respond(stream: &mut TcpStream, status: u16, sentence: &str) {
    let reason = match status {
        200 => "OK",
        400 => "Bad Request",
        _ => "Not Found",
    };
    let body = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Litor</title></head>\
         <body style=\"font-family: system-ui, sans-serif; margin: 4em auto; max-width: 32em\">\
         <p>{sentence}</p></body></html>"
    );
    let response = format!(
        "HTTP/1.1 {status} {reason}\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
         Cache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    let _ = stream.write_all(response.as_bytes());
    let _ = stream.flush();
}

/// A name for this computer, for the connect page: "Litor on <device>".
/// The computer's own name where the OS says it, else a plain one.
pub fn device_name() -> String {
    let from_env = ["COMPUTERNAME", "HOSTNAME"]
        .iter()
        .find_map(|k| std::env::var(k).ok().filter(|v| !v.trim().is_empty()));
    if let Some(name) = from_env {
        return name.trim().to_owned();
    }
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("scutil").args(["--get", "ComputerName"]).output()
        && out.status.success()
    {
        let name = String::from_utf8_lossy(&out.stdout).trim().to_owned();
        if !name.is_empty() {
            return name;
        }
    }
    #[cfg(unix)]
    if let Ok(name) = std::fs::read_to_string("/etc/hostname") {
        let name = name.trim();
        if !name.is_empty() {
            return name.to_owned();
        }
    }
    "this computer".to_owned()
}
