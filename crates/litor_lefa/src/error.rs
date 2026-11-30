//! What can go wrong talking to LEFA, sorted by what the app does about it.

use crate::types::Revision;

/// An API call that did not do what was asked.
///
/// Every variant that came from the server carries its `error` sentence,
/// which is written for a person (LEFA says it in the account's language)
/// and may be shown as it is: [`LefaError::said`]. When the answer had no
/// sentence, the message is this crate's `HTTP <status>`, and everything
/// else (an unreachable server, an answer out of contract) is this crate's
/// English too. The `Display` texts here are for logs; a screen says
/// something of its own through `t()`.
#[derive(Debug, Clone, PartialEq)]
pub enum LefaError {
    /// 401: no token, or one that was revoked. Sign in again.
    Unauthorized { message: String },
    /// 404: no such project, revision or comment, or not this account's (the
    /// API never says 403, so a project's existence does not leak).
    NotFound { message: String },
    /// 409 from an upload with a `base`: a newer revision arrived since the
    /// one this document was synced from. Nothing was stored. Offer to open
    /// `latest`, or to upload anyway with `force`.
    Conflict { latest: Box<Revision>, message: String },
    /// 409 from publish: the revision has not finished converting.
    NotReady { message: String },
    /// The server could not be reached: refused, no such host, timed out, or
    /// the connection dropped. Try again later; nothing to sign in about.
    Offline { message: String },
    /// Any other answer that was not a success: 400, 413, 500, … .
    Server { status: u16, message: String },
    /// An answer that is not what the contract says: not JSON, or missing
    /// what it should hold. A server and client out of step.
    Invalid { message: String },
    /// The server is plain `http` on another machine. Nothing was sent: a
    /// token (or the code that becomes one) is never sent where anyone on
    /// the way can read it. Only `https`, or `http` to this computer
    /// (`localhost`, `127.0.0.1`, `[::1]`), is talked to.
    Insecure { server: String },
    /// Something on this machine failed around the call: a file that could
    /// not be read or written. Made by the app, never by this crate; the
    /// message is already in the person's language.
    Local { message: String },
    /// The app asked the call to stop ([`crate::Progress::cancel`]).
    Cancelled,
}

impl LefaError {
    /// The server's own sentence, or what went wrong on the way.
    pub fn message(&self) -> &str {
        match self {
            Self::Unauthorized { message }
            | Self::NotFound { message }
            | Self::Conflict { message, .. }
            | Self::NotReady { message }
            | Self::Offline { message }
            | Self::Server { message, .. }
            | Self::Invalid { message }
            | Self::Local { message } => message,
            Self::Insecure { server } => server,
            Self::Cancelled => "cancelled",
        }
    }

    /// The sentence LEFA itself wrote, when it wrote one: an answer's
    /// `error`. `None` for everything this crate or the app put into words.
    pub fn said(&self) -> Option<&str> {
        let status = self.status()?;
        let message = self.message();
        let ours = message
            .strip_prefix("HTTP ")
            .and_then(|rest| rest.strip_prefix(&status.to_string()))
            .is_some_and(|rest| rest.is_empty() || rest.starts_with(": "));
        (!ours && !message.trim().is_empty()).then_some(message)
    }

    /// The HTTP status the server answered with, when it answered.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Unauthorized { .. } => Some(401),
            Self::NotFound { .. } => Some(404),
            Self::Conflict { .. } | Self::NotReady { .. } => Some(409),
            Self::Server { status, .. } => Some(*status),
            Self::Offline { .. } | Self::Invalid { .. } | Self::Insecure { .. } | Self::Local { .. } | Self::Cancelled => None,
        }
    }

    /// The token is no good: the app should forget it and ask to sign in.
    pub fn is_unauthorized(&self) -> bool {
        matches!(self, Self::Unauthorized { .. })
    }

    /// Worth trying again unchanged, later.
    pub fn is_offline(&self) -> bool {
        matches!(self, Self::Offline { .. })
    }

    /// No answer said what became of the request: the connection dropped or
    /// timed out while waiting, or LEFA (or a proxy in front of it) failed
    /// with a 5xx. If the whole request went out, the server may have done
    /// it, so a create or an upload is looked for before it is sent again.
    pub fn outcome_unknown(&self) -> bool {
        self.is_offline() || self.status().is_some_and(|s| s >= 500)
    }

    /// The server has no such route: a LEFA older than this build (404 with
    /// no sentence of LEFA's own, or 405). The app then hides what needed it
    /// or does what it did before. A 404 LEFA explains ("Project not
    /// found.") is not this.
    pub fn is_unsupported(&self) -> bool {
        match self {
            Self::NotFound { .. } => self.said().is_none(),
            Self::Server { status, .. } => matches!(status, 405 | 501),
            _ => false,
        }
    }

    pub(crate) fn invalid(message: impl Into<String>) -> Self {
        Self::Invalid { message: message.into() }
    }
}

impl std::fmt::Display for LefaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Unauthorized { message } => write!(f, "not signed in: {message}"),
            Self::NotFound { message } => write!(f, "not found: {message}"),
            Self::Conflict { latest, message } => {
                write!(f, "revision {} is newer: {message}", latest.number)
            }
            Self::NotReady { message } => write!(f, "not ready: {message}"),
            Self::Offline { message } => write!(f, "LEFA could not be reached: {message}"),
            Self::Server { status, message } => write!(f, "LEFA answered {status}: {message}"),
            Self::Invalid { message } => write!(f, "unexpected answer from LEFA: {message}"),
            Self::Insecure { server } => write!(f, "not sent: {server} is plain http on another machine"),
            Self::Local { message } => f.write_str(message),
            Self::Cancelled => f.write_str("cancelled"),
        }
    }
}

impl std::error::Error for LefaError {}

/// Where a 409 came from decides what it means.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Route {
    Plain,
    /// `POST …/revisions`: 409 is a base conflict.
    Upload,
    /// `PATCH …` with `publish`: 409 is a revision not yet ready.
    Publish,
}

/// An unsuccessful answer, read. With no `error` sentence in it (a proxy's
/// page, an empty body) the message is `HTTP <status>`, with a short body
/// after a colon for the log: never mistaken for LEFA's own words
/// ([`LefaError::said`]).
pub(crate) fn from_status(status: u16, body: &[u8], route: Route) -> LefaError {
    let json: Option<serde_json::Value> = serde_json::from_slice(body).ok();
    let message = json
        .as_ref()
        .and_then(|v| v.get("error"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let text = String::from_utf8_lossy(body);
            let text = text.trim();
            if text.is_empty() || text.len() > 300 || json.is_some() {
                format!("HTTP {status}")
            } else {
                format!("HTTP {status}: {text}")
            }
        });
    match (status, route) {
        (401, _) => LefaError::Unauthorized { message },
        (404, _) => LefaError::NotFound { message },
        (409, Route::Upload) => {
            let latest = json
                .as_ref()
                .and_then(|v| v.pointer("/conflict/latest"))
                .and_then(|v| serde_json::from_value::<Revision>(v.clone()).ok());
            match latest {
                Some(latest) => LefaError::Conflict { latest: Box::new(latest), message },
                None => LefaError::Server { status, message },
            }
        }
        (409, Route::Publish) => LefaError::NotReady { message },
        _ => LefaError::Server { status, message },
    }
}

/// A request that never got an answer.
pub(crate) fn from_transport(e: ureq::Error) -> LefaError {
    match e {
        ureq::Error::StatusCode(status) => LefaError::Server { status, message: format!("HTTP {status}") },
        ureq::Error::BadUri(u) => LefaError::invalid(format!("not a server address: {u}")),
        ureq::Error::Http(e) => LefaError::invalid(e.to_string()),
        ureq::Error::BodyExceedsLimit(n) => LefaError::invalid(format!("answer larger than {n} bytes")),
        other => LefaError::Offline { message: other.to_string() },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_servers_sentence_is_kept() {
        let e = from_status(401, br#"{"error":"Missing or invalid token."}"#, Route::Plain);
        assert_eq!(e, LefaError::Unauthorized { message: "Missing or invalid token.".into() });
        let e = from_status(500, b"", Route::Plain);
        assert_eq!(e.message(), "HTTP 500");
        let e = from_status(502, b"Bad Gateway", Route::Plain);
        assert_eq!(e, LefaError::Server { status: 502, message: "HTTP 502: Bad Gateway".into() });
    }

    #[test]
    fn only_lefas_own_sentence_is_said() {
        let said = |status, body: &[u8]| from_status(status, body, Route::Plain).said().map(str::to_owned);
        assert_eq!(said(404, br#"{"error":"Project not found."}"#).as_deref(), Some("Project not found."));
        assert_eq!(said(401, "{\"error\":\"\u{d1a0}\u{d070}\u{c774} \u{c5c6}\u{c5b4}\u{c694}.\"}".as_bytes()).as_deref(), Some("\u{d1a0}\u{d070}\u{c774} \u{c5c6}\u{c5b4}\u{c694}."));
        // No sentence: these are ours, to be put in the person's words.
        assert_eq!(said(500, b""), None);
        assert_eq!(said(502, b"Bad Gateway"), None);
        assert_eq!(said(429, br#"{"message":"slow down"}"#), None);
        assert_eq!(said(400, br#"{"error":"  "}"#), None);
        assert_eq!(LefaError::Offline { message: "Connection refused (os error 61)".into() }.said(), None);
        assert_eq!(LefaError::Invalid { message: "missing field `id`".into() }.said(), None);
        assert_eq!(LefaError::Insecure { server: "http://lefa.example".into() }.said(), None);
        assert_eq!(LefaError::Local { message: "The disk is full.".into() }.said(), None);
        // A sentence that merely starts like ours is still LEFA's.
        assert_eq!(said(400, br#"{"error":"HTTP uploads must be multipart."}"#).as_deref(), Some("HTTP uploads must be multipart."));
    }

    #[test]
    fn a_lost_or_failed_answer_leaves_the_outcome_unknown() {
        assert!(LefaError::Offline { message: "reset".into() }.outcome_unknown());
        assert!(from_status(502, b"Bad Gateway", Route::Upload).outcome_unknown());
        // Any answer below 500 says what happened.
        assert!(!from_status(400, br#"{"error":"Use a .litor file."}"#, Route::Upload).outcome_unknown());
        assert!(!from_status(401, b"", Route::Plain).outcome_unknown());
        assert!(!LefaError::Cancelled.outcome_unknown());
    }

    #[test]
    fn a_route_the_server_lacks_is_told_from_a_thing_it_lacks() {
        // Hono's own 404, and a proxy's: no sentence of LEFA's.
        assert!(from_status(404, b"404 Not Found", Route::Plain).is_unsupported());
        assert!(from_status(404, b"", Route::Plain).is_unsupported());
        assert!(from_status(405, b"Method Not Allowed", Route::Plain).is_unsupported());
        // LEFA saying what is missing is an answer, not an old server.
        assert!(!from_status(404, br#"{"error":"Project not found."}"#, Route::Plain).is_unsupported());
        assert!(!from_status(409, br#"{"error":"Version 3 is already converted."}"#, Route::Plain).is_unsupported());
        assert!(!LefaError::Offline { message: "refused".into() }.is_unsupported());
    }

    #[test]
    fn a_409_means_what_its_route_says() {
        let body = br#"{"error":"Revision 5 is newer.","conflict":{"latest":{"id":"r5","number":5,"status":"ready"}}}"#;
        match from_status(409, body, Route::Upload) {
            LefaError::Conflict { latest, message } => {
                assert_eq!(latest.number, 5);
                assert_eq!(message, "Revision 5 is newer.");
            }
            other => panic!("{other:?}"),
        }
        assert!(matches!(from_status(409, br#"{"error":"Not ready."}"#, Route::Publish), LefaError::NotReady { .. }));
        assert!(matches!(from_status(409, br#"{"error":"?"}"#, Route::Plain), LefaError::Server { status: 409, .. }));
        // An upload's 409 with no revision in it is not a conflict to offer.
        assert!(matches!(from_status(409, br#"{"error":"?"}"#, Route::Upload), LefaError::Server { status: 409, .. }));
    }
}
