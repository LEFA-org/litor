//! What can go wrong talking to LEFA, sorted by what the app does about it.

use crate::types::Revision;

/// An API call that did not do what was asked.
///
/// Every variant that came from the server carries its `error` sentence,
/// which is written for a person and may be shown as it is. The `Display`
/// texts here are for logs; a screen says something of its own through `t()`.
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
            | Self::Invalid { message } => message,
            Self::Cancelled => "cancelled",
        }
    }

    /// The HTTP status the server answered with, when it answered.
    pub fn status(&self) -> Option<u16> {
        match self {
            Self::Unauthorized { .. } => Some(401),
            Self::NotFound { .. } => Some(404),
            Self::Conflict { .. } | Self::NotReady { .. } => Some(409),
            Self::Server { status, .. } => Some(*status),
            Self::Offline { .. } | Self::Invalid { .. } | Self::Cancelled => None,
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

/// An unsuccessful answer, read.
pub(crate) fn from_status(status: u16, body: &[u8], route: Route) -> LefaError {
    let json: Option<serde_json::Value> = serde_json::from_slice(body).ok();
    let message = json
        .as_ref()
        .and_then(|v| v.get("error"))
        .and_then(|v| v.as_str())
        .map(str::to_owned)
        .unwrap_or_else(|| {
            let text = String::from_utf8_lossy(body);
            let text = text.trim();
            if text.is_empty() || text.len() > 300 { format!("HTTP {status}") } else { text.to_owned() }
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
        assert_eq!(e, LefaError::Server { status: 502, message: "Bad Gateway".into() });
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
