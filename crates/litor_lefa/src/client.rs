//! One method per route of LEFA's Litor API v1.
//!
//! Every method blocks until the server answers; run them through
//! [`crate::Jobs`] from UI code.

use std::io::Read;
use std::sync::Arc;
use std::time::Duration;

use serde::de::DeserializeOwned;

use crate::error::{Route, from_status, from_transport};
use crate::jobs::Progress;
use crate::multipart::Multipart;
use crate::part_checks::PartChecks;
use crate::types::*;
use crate::util::encode;
use crate::LefaError;

/// Where every route lives, under the server's base URL.
pub const API_PREFIX: &str = "/api/litor/v1";

/// The most a response may hold: the largest upload the API takes (64 MB) is
/// also the largest source file it hands back, with room to spare.
const MAX_ANSWER: u64 = 96 * 1024 * 1024;

/// Whether `server` is a LEFA a token may be sent to: `https`, or plain
/// `http` to this computer only (`localhost`, `127.0.0.1` and the rest of
/// `127.0.0.0/8`, `[::1]`), where nothing crosses a network. A development
/// LEFA runs on `http://localhost:3000`; anything else in plain `http` is
/// a token in the clear for every network on the way.
pub fn is_secure_server(server: &str) -> bool {
    let s = server.trim();
    let Some((scheme, rest)) = s.split_once("://") else { return false };
    match scheme.to_ascii_lowercase().as_str() {
        "https" => true,
        "http" => {
            let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
            // Userinfo would let `http://localhost@evil.example` pass.
            if authority.contains('@') {
                return false;
            }
            let host = if let Some(v6) = authority.strip_prefix('[') {
                v6.split(']').next().unwrap_or("")
            } else {
                authority.rsplit_once(':').map_or(authority, |(h, _)| h)
            };
            let host = host.to_ascii_lowercase();
            host == "localhost" || host == "::1" || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback())
        }
        _ => false,
    }
}

/// Talks to one LEFA, as one account (or none, for the sign-in exchange).
///
/// Cheap to clone: clones share one connection pool. Its `Debug` leaves the
/// token out.
///
/// The token goes only where [`is_secure_server`] allows: any other server
/// is [`LefaError::Insecure`] before a byte is sent. A redirect is followed
/// without the `Authorization` header, wherever it points (ureq's
/// `RedirectAuthHeaders::Never`, set here rather than left to its default),
/// so a LEFA that answers 3xx can never hand the token to another origin;
/// LEFA's API does not redirect, so such a call fails as signed out.
#[derive(Clone)]
pub struct Client {
    base_url: String,
    token: Option<String>,
    agent: ureq::Agent,
    /// What this build tells LEFA it can do: [`crate::deep_link::advertised_features`]
    /// unless a test says otherwise. Sent in the sign-in exchange's body and
    /// as the [`crate::deep_link::FEATURES_HEADER`] of every request that
    /// carries the token.
    features: Vec<&'static str>,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.base_url)
            .field("token", &self.token.as_ref().map(|_| "…"))
            .finish()
    }
}

/// What a request is sent with.
enum Body<'a> {
    Empty,
    Json(Vec<u8>),
    Form { content_type: String, bytes: Vec<u8>, progress: &'a Progress },
}

#[derive(Clone, Copy)]
enum Method {
    Get,
    Post,
    Put,
    Patch,
    Delete,
}

/// A 2xx answer (or a 304 to a conditional GET), read whole.
struct Answer {
    status: u16,
    disposition: Option<String>,
    etag: Option<String>,
    bytes: Vec<u8>,
}

impl Client {
    /// A client for the LEFA at `base_url` (`http://localhost:3000`; a
    /// trailing slash is fine), signed in with `token` if there is one.
    pub fn new(base_url: impl Into<String>, token: Option<String>) -> Self {
        let config = ureq::Agent::config_builder()
            // Statuses are read here, with the server's sentence; not turned
            // into ureq's bare `StatusCode`.
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_recv_response(Some(Duration::from_secs(60)))
            .timeout_recv_body(Some(Duration::from_secs(300)))
            .user_agent(format!("Litor/{}", env!("CARGO_PKG_VERSION")))
            .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
            .build();
        Self {
            base_url: base_url.into().trim().trim_end_matches('/').to_owned(),
            token: token.filter(|t| !t.is_empty()),
            agent: ureq::Agent::new_with_config(config),
            features: crate::deep_link::advertised_features(),
        }
    }

    /// The same, saying it can do `features` rather than what this build
    /// can: for a test of what goes on the wire.
    pub fn with_features(&self, features: Vec<&'static str>) -> Self {
        Self { features, ..self.clone() }
    }

    /// What this client tells LEFA it can do.
    pub fn features(&self) -> &[&'static str] {
        &self.features
    }

    /// The same server, another account.
    pub fn with_token(&self, token: Option<String>) -> Self {
        Self { token: token.filter(|t| !t.is_empty()), ..self.clone() }
    }

    pub fn base_url(&self) -> &str {
        &self.base_url
    }

    pub fn has_token(&self) -> bool {
        self.token.is_some()
    }

    /// Whether this client's server may be talked to: see
    /// [`is_secure_server`].
    pub fn is_secure(&self) -> bool {
        is_secure_server(&self.base_url)
    }

    /// A URL the server wrote, made whole: it writes pages and status URLs as
    /// paths (`/projects/<id>`). One already absolute is returned as it is.
    pub fn absolute(&self, url: &str) -> String {
        if url.starts_with("http://") || url.starts_with("https://") {
            url.to_owned()
        } else if url.starts_with('/') {
            format!("{}{url}", self.base_url)
        } else {
            format!("{}/{url}", self.base_url)
        }
    }

    /// The browser page that asks to connect this device:
    /// `<LEFA>/connect/litor?redirect_uri=…&state=…&device=…&code_challenge=…&code_challenge_method=S256`.
    /// See [`crate::SignIn`], which builds it with its own `redirect_uri` and
    /// PKCE pair.
    pub fn connect_url(&self, redirect_uri: &str, state: &str, device: &str, code_challenge: &str) -> String {
        format!(
            "{}/connect/litor?redirect_uri={}&state={}&device={}&code_challenge={}&code_challenge_method=S256",
            self.base_url,
            encode(redirect_uri),
            encode(state),
            encode(device),
            encode(code_challenge)
        )
    }

    // -----------------------------------------------------------------------
    // Account
    // -----------------------------------------------------------------------

    /// `GET /me`: whose token this is.
    pub fn me(&self) -> Result<Me, LefaError> {
        self.get_json("/me")
    }

    /// `DELETE /token`: revoke the token this client holds. "Disconnect
    /// account"; forget it in the [`crate::TokenStore`] too.
    pub fn revoke_token(&self) -> Result<(), LefaError> {
        self.send(Method::Delete, "/token", Body::Empty, Route::Plain).map(drop)
    }

    /// `POST /connect/exchange`: trade the browser's one-time code, and the
    /// PKCE verifier whose challenge went to the connect page, for a token.
    /// Sent without a Bearer, whatever this client holds. A wrong, used or
    /// expired code, or a verifier that doesn't match, is a
    /// [`LefaError::Server`] with status 400.
    pub fn exchange(&self, code: &str, code_verifier: &str) -> Result<String, LefaError> {
        // Who is asking and what it can do, so LEFA can offer "Open in
        // Litor" only to an account whose Litor can receive it.
        let body = serde_json::json!({
            "code": code,
            "code_verifier": code_verifier,
            "client": { "name": "litor", "version": env!("CARGO_PKG_VERSION"), "features": self.features },
        });
        let answer = self.anonymous().send(Method::Post, "/connect/exchange", json(&body), Route::Plain)?;
        field(&answer.bytes, "token")
    }

    // -----------------------------------------------------------------------
    // Projects
    // -----------------------------------------------------------------------

    /// `GET /projects`: this account's projects, newest first.
    pub fn projects(&self) -> Result<Vec<Project>, LefaError> {
        let answer = self.send(Method::Get, "/projects", Body::Empty, Route::Plain)?;
        field(&answer.bytes, "projects")
    }

    /// `POST /projects`: a new private draft.
    pub fn create_project(&self, title: &str) -> Result<Project, LefaError> {
        let body = serde_json::json!({ "title": title });
        let answer = self.send(Method::Post, "/projects", json(&body), Route::Plain)?;
        field(&answer.bytes, "project")
    }

    /// `GET /projects/:id`.
    pub fn project(&self, project: &str) -> Result<Project, LefaError> {
        let answer = self.send(Method::Get, &format!("/projects/{}", encode(project)), Body::Empty, Route::Plain)?;
        field(&answer.bytes, "project")
    }

    /// `PATCH /projects/:id`: rename, publish, or both. A publish of a
    /// revision that is not `ready` is [`LefaError::NotReady`].
    pub fn update_project(&self, project: &str, patch: &ProjectPatch) -> Result<Project, LefaError> {
        let route = if patch.publish.is_some() { Route::Publish } else { Route::Plain };
        let path = format!("/projects/{}", encode(project));
        let answer = self.send(Method::Patch, &path, json(patch), route)?;
        field(&answer.bytes, "project")
    }

    /// Rename a project.
    pub fn rename_project(&self, project: &str, title: &str) -> Result<Project, LefaError> {
        self.update_project(project, &ProjectPatch { title: Some(title.to_owned()), publish: None })
    }

    /// Make `revision` the one others see, publicly or privately. The only
    /// act that changes what others see.
    pub fn publish(&self, project: &str, publish: Publish) -> Result<Project, LefaError> {
        self.update_project(project, &ProjectPatch { title: None, publish: Some(publish) })
    }

    // -----------------------------------------------------------------------
    // Revisions
    // -----------------------------------------------------------------------

    /// `GET /projects/:id/revisions`: newest first.
    pub fn revisions(&self, project: &str) -> Result<Vec<Revision>, LefaError> {
        let path = format!("/projects/{}/revisions", encode(project));
        let answer = self.send(Method::Get, &path, Body::Empty, Route::Plain)?;
        field(&answer.bytes, "revisions")
    }

    /// `GET /projects/:id/revisions?id=<id>`: one revision by **id**, for
    /// polling a conversion.
    pub fn revision(&self, project: &str, revision_id: &str) -> Result<Revision, LefaError> {
        let path = format!("/projects/{}/revisions?id={}", encode(project), encode(revision_id));
        let answer = self.send(Method::Get, &path, Body::Empty, Route::Plain)?;
        let value: serde_json::Value = parse(&answer.bytes)?;
        // Today's server answers an unknown id with 200 and an `error`.
        if let Some(message) = value.get("error").and_then(|e| e.as_str()) {
            return Err(LefaError::NotFound { message: message.to_owned() });
        }
        let value = match value.get("revision") {
            Some(inner) if inner.is_object() => inner.clone(),
            _ => value,
        };
        serde_json::from_value(value).map_err(|e| LefaError::invalid(e.to_string()))
    }

    /// `POST /projects/:id/revisions`: upload a model as a new revision.
    ///
    /// `current: false` is Sync (others see no change); `true` makes it
    /// current once converted. With `base`, a newer revision on the server
    /// is [`LefaError::Conflict`] and nothing is stored, unless `force`.
    #[allow(clippy::too_many_arguments)]
    pub fn upload_revision(
        &self,
        project: &str,
        file_bytes: &[u8],
        file_name: &str,
        label: Option<&str>,
        current: bool,
        base: Option<u32>,
        force: bool,
    ) -> Result<Uploaded, LefaError> {
        let upload = RevisionUpload { file: file_bytes, file_name, label, current, base, force };
        self.upload_revision_tracked(project, &upload, &Progress::new())
    }

    /// The same, counting bytes sent into `progress`, and stopping if it is
    /// cancelled.
    pub fn upload_revision_tracked(
        &self,
        project: &str,
        upload: &RevisionUpload<'_>,
        progress: &Progress,
    ) -> Result<Uploaded, LefaError> {
        let mut form = Multipart::new().file("file", upload.file_name, model_type(upload.file_name), upload.file);
        if let Some(label) = upload.label {
            form = form.text("label", label);
        }
        form = form.text("current", if upload.current { "true" } else { "false" });
        if let Some(base) = upload.base {
            form = form.text("base", &base.to_string());
        }
        if upload.force {
            form = form.text("force", "true");
        }
        let path = format!("/projects/{}/revisions", encode(project));
        let answer = self.send(Method::Post, &path, multipart(form, progress), Route::Upload)?;
        parse(&answer.bytes)
    }

    /// `POST /projects/:id/revisions/:number/retry`: convert a failed (or
    /// cancelled) revision again, from the file as uploaded. The answer is
    /// `uploaded` (or still converting, when it already was): poll it with
    /// [`Client::revision`]. A LEFA without the route is
    /// [`LefaError::is_unsupported`]: upload again instead.
    pub fn retry_conversion(&self, project: &str, number: u32) -> Result<Revision, LefaError> {
        let path = format!("/projects/{}/revisions/{number}/retry", encode(project));
        let answer = self.send(Method::Post, &path, Body::Empty, Route::Plain)?;
        field(&answer.bytes, "revision")
    }

    /// `POST /projects/:id/revisions/:number/cancel`: stop a conversion that
    /// waits or runs. The revision stays, `failed` with the step
    /// `cancelled` ([`Revision::is_cancelled`]), and can be retried. One
    /// already converted is a 409.
    pub fn cancel_conversion(&self, project: &str, number: u32) -> Result<Revision, LefaError> {
        let path = format!("/projects/{}/revisions/{number}/cancel", encode(project));
        let answer = self.send(Method::Post, &path, Body::Empty, Route::Plain)?;
        field(&answer.bytes, "revision")
    }

    /// `POST /projects/:id/pin-impact` with `{ revision }`: what publishing
    /// revision `number` would do to the open pins on the current one.
    pub fn pin_impact(&self, project: &str, number: u32) -> Result<PinImpact, LefaError> {
        let path = format!("/projects/{}/pin-impact", encode(project));
        let answer = self.send(Method::Post, &path, json(&serde_json::json!({ "revision": number })), Route::Plain)?;
        field(&answer.bytes, "impact")
    }

    /// The same for a model not uploaded yet, by its parts: what syncing it
    /// and publishing that would do.
    pub fn pin_impact_local(&self, project: &str, parts: &[LocalPart]) -> Result<PinImpact, LefaError> {
        let path = format!("/projects/{}/pin-impact", encode(project));
        let answer = self.send(Method::Post, &path, json(&serde_json::json!({ "parts": parts })), Route::Plain)?;
        field(&answer.bytes, "impact")
    }

    /// `GET /projects/:id/revisions/:number/source`: the file as uploaded,
    /// and its name. What "Download & open" reads; the converted package
    /// cannot rebuild a Litor project.
    pub fn download_source(&self, project: &str, number: u32) -> Result<(String, Vec<u8>), LefaError> {
        let path = format!("/projects/{}/revisions/{number}/source", encode(project));
        let answer = self.send(Method::Get, &path, Body::Empty, Route::Plain)?;
        let name = answer
            .disposition
            .as_deref()
            .and_then(attachment_name)
            .unwrap_or_else(|| format!("revision-{number}.litor"));
        Ok((name, answer.bytes))
    }

    // -----------------------------------------------------------------------
    // Feedback
    // -----------------------------------------------------------------------

    /// `GET /projects/:id/feedback[?revision=N]`: part-pinned comments,
    /// newest revision first.
    pub fn feedback(&self, project: &str, revision: Option<u32>) -> Result<Vec<Feedback>, LefaError> {
        let mut path = format!("/projects/{}/feedback", encode(project));
        if let Some(n) = revision {
            path.push_str(&format!("?revision={n}"));
        }
        let answer = self.send(Method::Get, &path, Body::Empty, Route::Plain)?;
        field(&answer.bytes, "feedback")
    }

    /// The same, asked with the `ETag` of the last answer: a LEFA that keeps
    /// them says [`Fresh::Unchanged`] (304, no body) when nothing changed,
    /// which is what makes asking often cheap. With no `etag`, or from a
    /// LEFA that sends none, it is [`Client::feedback`] with the answer's
    /// `ETag` beside it.
    pub fn feedback_fresh(&self, project: &str, revision: Option<u32>, etag: Option<&str>) -> Result<Fresh<Vec<Feedback>>, LefaError> {
        let mut path = format!("/projects/{}/feedback", encode(project));
        if let Some(n) = revision {
            path.push_str(&format!("?revision={n}"));
        }
        if !self.is_secure() {
            return Err(LefaError::Insecure { server: self.base_url.clone() });
        }
        let answer = self.send_once(Method::Get, &path, &Sent::Empty, Route::Plain, None, etag).map_err(|f| f.error)?;
        if answer.status == 304 {
            return Ok(Fresh::Unchanged);
        }
        Ok(Fresh::Changed { rows: field(&answer.bytes, "feedback")?, etag: answer.etag })
    }

    /// `POST /projects/:id/feedback/:commentId/replies`: reply as this
    /// account.
    pub fn reply(&self, project: &str, comment_id: &str, body: &str) -> Result<Reply, LefaError> {
        let path = format!("/projects/{}/feedback/{}/replies", encode(project), encode(comment_id));
        let answer = self.send(Method::Post, &path, json(&serde_json::json!({ "body": body })), Route::Plain)?;
        field(&answer.bytes, "reply")
    }

    /// `PATCH /projects/:id/feedback/:commentId`: resolve, reopen or
    /// re-attach a pin. Returns the row as [`Client::feedback`] lists it.
    pub fn update_feedback(&self, project: &str, comment_id: &str, patch: &FeedbackPatch) -> Result<Feedback, LefaError> {
        let path = format!("/projects/{}/feedback/{}", encode(project), encode(comment_id));
        let answer = self.send(Method::Patch, &path, json(patch), Route::Plain)?;
        let value: serde_json::Value = parse(&answer.bytes)?;
        let value = match value.get("feedback") {
            Some(inner) if inner.is_object() => inner.clone(),
            _ => value,
        };
        serde_json::from_value(value).map_err(|e| LefaError::invalid(e.to_string()))
    }

    /// Resolve (`Resolved`) or reopen (`Open`) a pin.
    pub fn set_feedback_status(&self, project: &str, comment_id: &str, status: FeedbackStatus) -> Result<Feedback, LefaError> {
        self.update_feedback(project, comment_id, &FeedbackPatch { status: Some(status), ..FeedbackPatch::default() })
    }

    /// Re-attach a `needs_review` pin to `part` on the pin's revision.
    pub fn reattach_feedback(&self, project: &str, comment_id: &str, part: u64) -> Result<Feedback, LefaError> {
        self.update_feedback(project, comment_id, &FeedbackPatch { part_id: Some(part), ..FeedbackPatch::default() })
    }

    /// The same, at a point on the part (and its normal), in the part's own
    /// frame in mm: where the pin now sits.
    pub fn reattach_feedback_at(
        &self,
        project: &str,
        comment_id: &str,
        part: u64,
        local_point: [f32; 3],
        local_normal: Option<[f32; 3]>,
    ) -> Result<Feedback, LefaError> {
        let patch = FeedbackPatch { status: None, part_id: Some(part), local_point: Some(local_point), local_normal };
        self.update_feedback(project, comment_id, &patch)
    }

    // -----------------------------------------------------------------------
    // Media, instructions, parts
    // -----------------------------------------------------------------------

    /// `POST /projects/:id/media`: 1 to 12 photos, to the gallery, as the
    /// cover, or as a draft post.
    pub fn upload_media(&self, project: &str, files: &[MediaFile], to: MediaTarget) -> Result<MediaUploaded, LefaError> {
        self.upload_media_tracked(project, files, to, &Progress::new())
    }

    /// The same, counting bytes sent into `progress`.
    pub fn upload_media_tracked(
        &self,
        project: &str,
        files: &[MediaFile],
        to: MediaTarget,
        progress: &Progress,
    ) -> Result<MediaUploaded, LefaError> {
        let mut form = Multipart::new();
        for f in files {
            form = form.file("files", &f.file_name, f.content_type(), &f.bytes);
        }
        form = form.text("to", to.as_str());
        let path = format!("/projects/{}/media", encode(project));
        let answer = self.send(Method::Post, &path, multipart(form, progress), Route::Plain)?;
        parse(&answer.bytes)
    }

    /// `PUT /projects/:id/instructions`: set the project's instructions PDF,
    /// replacing any earlier one. LEFA keeps one per project, not one per
    /// revision; the PDF itself says which model it was made from.
    pub fn put_instructions(&self, project: &str, pdf: &[u8]) -> Result<Instructions, LefaError> {
        self.put_instructions_tracked(project, pdf, &Progress::new())
    }

    /// The same, counting bytes sent into `progress`.
    pub fn put_instructions_tracked(&self, project: &str, pdf: &[u8], progress: &Progress) -> Result<Instructions, LefaError> {
        let form = Multipart::new().file("file", "instructions.pdf", "application/pdf", pdf);
        let path = format!("/projects/{}/instructions", encode(project));
        let answer = self.send(Method::Put, &path, multipart(form, progress), Route::Plain)?;
        field(&answer.bytes, "instructions")
    }

    /// `POST /projects/:id/wanted`: a Wanted list from the parts list. Open
    /// the answer's `url` in the browser.
    pub fn create_wanted(&self, project: &str, request: &WantedRequest) -> Result<Wanted, LefaError> {
        let path = format!("/projects/{}/wanted", encode(project));
        let answer = self.send(Method::Post, &path, json(request), Route::Plain)?;
        field(&answer.bytes, "wanted")
    }

    /// `POST /wanted`: the same with no project, for a model that is not on
    /// LEFA. `request.revision` is not sent. A LEFA without the route is
    /// [`LefaError::is_unsupported`]: Get parts then needs a linked project.
    pub fn create_wanted_unlinked(&self, request: &WantedRequest) -> Result<Wanted, LefaError> {
        let body = WantedRequest { revision: None, ..request.clone() };
        let answer = self.send(Method::Post, "/wanted", json(&body), Route::Plain)?;
        field(&answer.bytes, "wanted")
    }

    // -----------------------------------------------------------------------
    // Part checks
    // -----------------------------------------------------------------------

    /// `GET /projects/:id/part-checks[?revision=N]`: what the web found out
    /// about each part and colour of a revision (see `part_checks`). A LEFA
    /// that has no such route, or no checks, answers 404, 405 or 501, which
    /// [`crate::means_no_checks`] says is "nothing to show", not a failure.
    pub fn part_checks(&self, project: &str, revision: Option<u32>) -> Result<PartChecks, LefaError> {
        let mut path = format!("/projects/{}/part-checks", encode(project));
        if let Some(n) = revision {
            path.push_str(&format!("?revision={n}"));
        }
        let answer = self.send(Method::Get, &path, Body::Empty, Route::Plain)?;
        PartChecks::parse(&answer.bytes).map_err(|e| LefaError::invalid(e.to_string()))
    }

    // -----------------------------------------------------------------------
    // The wire
    // -----------------------------------------------------------------------

    fn anonymous(&self) -> Self {
        Self { token: None, ..self.clone() }
    }

    fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, LefaError> {
        let answer = self.send(Method::Get, path, Body::Empty, Route::Plain)?;
        parse(&answer.bytes)
    }

    /// One request. A write sent with a token carries an `Idempotency-Key`,
    /// and when no answer said what became of it (see
    /// [`LefaError::outcome_unknown`]) it goes once more with the same key: if
    /// LEFA did it the first time, it answers with that first result instead
    /// of doing it again. If the second try finds the first still running, or
    /// gets no answer either, the first error stands, and the app looks on
    /// LEFA before sending again, as before.
    fn send(&self, method: Method, path: &str, body: Body<'_>, route: Route) -> Result<Answer, LefaError> {
        // Even with no token: the sign-in exchange answers with one.
        if !self.is_secure() {
            return Err(LefaError::Insecure { server: self.base_url.clone() });
        }
        let key = (!matches!(method, Method::Get) && self.token.is_some()).then(|| crate::util::random_hex(16));
        let body = match body {
            Body::Form { content_type, bytes, progress } => Sent::Form { content_type, bytes: Arc::new(bytes), progress },
            Body::Json(bytes) => Sent::Json(bytes),
            Body::Empty => Sent::Empty,
        };
        let (first, never_sent) = match self.send_once(method, path, &body, route, key.as_deref(), None) {
            Ok(answer) => return Ok(answer),
            Err(f) => (f.error, f.never_sent),
        };
        let cancelled = matches!(&body, Sent::Form { progress, .. } if progress.is_cancelled());
        // LEFA could not be reached at all: nothing went out, and trying again
        // at once would only meet the same closed door.
        if key.is_none() || cancelled || never_sent || !first.outcome_unknown() {
            return Err(first);
        }
        std::thread::sleep(RETRY_AFTER);
        match self.send_once(method, path, &body, route, key.as_deref(), None) {
            Ok(answer) => Ok(answer),
            // 409 that isn't the first answer played back: the first is still running.
            Err(f) if f.status == Some(409) && !f.replayed => Err(first),
            Err(f) if f.error.outcome_unknown() => Err(first),
            Err(f) => Err(f.error),
        }
    }

    /// One try. With `if_none_match` (a GET), a 304 is an answer too.
    fn send_once(&self, method: Method, path: &str, body: &Sent<'_>, route: Route, key: Option<&str>, if_none_match: Option<&str>) -> Result<Answer, Failed> {
        let url = format!("{}{API_PREFIX}{path}", self.base_url);
        let bearer = self.token.as_ref().map(|t| format!("Bearer {t}"));
        let features = self.features.join(",");
        let failed = |error: LefaError| Failed { error, status: None, replayed: false, never_sent: false };
        macro_rules! authed {
            ($rb:expr) => {{
                let rb = $rb.header("Accept", "application/json");
                let rb = match &bearer {
                    Some(b) => rb.header("Authorization", b.as_str()),
                    None => rb,
                };
                // Every request with the token says what this Litor can do,
                // so a token pasted in, or a connection made before this
                // existed, is covered too. Nothing to say, nothing sent.
                let rb = match (&bearer, features.is_empty()) {
                    (Some(_), false) => rb.header(crate::deep_link::FEATURES_HEADER, features.as_str()),
                    _ => rb,
                };
                let rb = match if_none_match {
                    Some(etag) => rb.header("If-None-Match", etag),
                    None => rb,
                };
                match key {
                    Some(k) => rb.header("Idempotency-Key", k),
                    None => rb,
                }
            }};
        }
        let mut cancelled_by: Option<Progress> = None;
        let result = match method {
            Method::Get => authed!(self.agent.get(&url)).call(),
            Method::Delete => authed!(self.agent.delete(&url)).call(),
            Method::Post | Method::Put | Method::Patch => {
                let rb = match method {
                    Method::Post => self.agent.post(&url),
                    Method::Put => self.agent.put(&url),
                    _ => self.agent.patch(&url),
                };
                let rb = authed!(rb);
                match body {
                    Sent::Empty => rb.send_empty(),
                    Sent::Json(bytes) => rb.header("Content-Type", "application/json").send(&bytes[..]),
                    Sent::Form { content_type, bytes, progress } => {
                        if progress.is_cancelled() {
                            return Err(failed(LefaError::Cancelled));
                        }
                        let len = bytes.len() as u64;
                        progress.start(len);
                        cancelled_by = Some((*progress).clone());
                        let reader = Counting { bytes: bytes.clone(), at: 0, progress: (*progress).clone() };
                        rb.header("Content-Type", content_type.as_str())
                            .header("Content-Length", len.to_string())
                            .send(ureq::SendBody::from_owned_reader(reader))
                    }
                }
            }
        };
        let mut response = match result {
            Ok(r) => r,
            Err(_) if cancelled_by.as_ref().is_some_and(Progress::is_cancelled) => return Err(failed(LefaError::Cancelled)),
            Err(e) => return Err(Failed { never_sent: never_sent(&e), ..failed(from_transport(e)) }),
        };
        let status = response.status().as_u16();
        let header = |name: &str| response.headers().get(name).and_then(|v| v.to_str().ok()).map(str::to_owned);
        let disposition = header("content-disposition");
        let etag = header("etag");
        let replayed = header("idempotent-replayed").as_deref() == Some("true");
        if status == 304 && if_none_match.is_some() {
            return Ok(Answer { status, disposition, etag, bytes: Vec::new() });
        }
        let bytes = if status == 204 {
            Vec::new()
        } else {
            response.body_mut().with_config().limit(MAX_ANSWER).read_to_vec().map_err(|e| failed(from_transport(e)))?
        };
        if !(200..300).contains(&status) {
            return Err(Failed { error: from_status(status, &bytes, route), status: Some(status), replayed, never_sent: false });
        }
        Ok(Answer { status, disposition, etag, bytes })
    }
}

/// How long to wait before sending a write again with the same key.
const RETRY_AFTER: Duration = Duration::from_secs(1);

/// A body as it is sent, once or twice: a form is shared, not copied.
enum Sent<'a> {
    Empty,
    Json(Vec<u8>),
    Form { content_type: String, bytes: Arc<Vec<u8>>, progress: &'a Progress },
}

/// A try that did not end in a 2xx.
struct Failed {
    error: LefaError,
    status: Option<u16>,
    /// LEFA played back the first answer to this `Idempotency-Key`.
    replayed: bool,
    /// No connection was made, so the request never reached LEFA.
    never_sent: bool,
}

/// The transport failed before a connection was made.
fn never_sent(e: &ureq::Error) -> bool {
    use std::io::ErrorKind;
    match e {
        ureq::Error::ConnectionFailed | ureq::Error::HostNotFound => true,
        ureq::Error::Timeout(t) => matches!(t, ureq::Timeout::Resolve | ureq::Timeout::Connect),
        ureq::Error::Io(io) => matches!(io.kind(), ErrorKind::ConnectionRefused | ErrorKind::AddrNotAvailable | ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable),
        _ => false,
    }
}

/// The request body as it is read off to the socket, counted.
struct Counting {
    bytes: Arc<Vec<u8>>,
    at: usize,
    progress: Progress,
}

impl Read for Counting {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.progress.is_cancelled() {
            return Err(std::io::Error::other("cancelled"));
        }
        let n = buf.len().min(self.bytes.len() - self.at);
        buf[..n].copy_from_slice(&self.bytes[self.at..self.at + n]);
        self.at += n;
        self.progress.add(n as u64);
        Ok(n)
    }
}

fn json<T: serde::Serialize + ?Sized>(value: &T) -> Body<'static> {
    Body::Json(serde_json::to_vec(value).expect("a request serialises"))
}

fn multipart(form: Multipart, progress: &Progress) -> Body<'_> {
    let (content_type, bytes) = form.finish();
    Body::Form { content_type, bytes, progress }
}

fn parse<T: DeserializeOwned>(bytes: &[u8]) -> Result<T, LefaError> {
    serde_json::from_slice(bytes).map_err(|e| LefaError::invalid(e.to_string()))
}

/// The answer's `key`, read as a `T`.
fn field<T: DeserializeOwned>(bytes: &[u8], key: &str) -> Result<T, LefaError> {
    let mut value: serde_json::Value = parse(bytes)?;
    let inner = value
        .get_mut(key)
        .map(serde_json::Value::take)
        .ok_or_else(|| LefaError::invalid(format!("no `{key}` in the answer")))?;
    serde_json::from_value(inner).map_err(|e| LefaError::invalid(format!("`{key}`: {e}")))
}

/// What a model file is sent as. The server goes by the extension; this is
/// for anything in between.
fn model_type(file_name: &str) -> &'static str {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".litor") {
        "application/json"
    } else if lower.ends_with(".io") {
        "application/zip"
    } else {
        "text/plain"
    }
}

/// The file name in `Content-Disposition: attachment; filename=…`, plain,
/// quoted, or as RFC 5987's `filename*=UTF-8''…` (which wins when both are
/// there). Only the last path component is kept.
pub(crate) fn attachment_name(header: &str) -> Option<String> {
    let mut plain = None;
    let mut extended = None;
    for param in header.split(';').map(str::trim) {
        let Some((key, value)) = param.split_once('=') else { continue };
        match key.trim().to_ascii_lowercase().as_str() {
            "filename*" => {
                let value = value.trim().trim_matches('"');
                let encoded = value.split_once("''").map_or(value, |(_, v)| v);
                extended = Some(crate::util::decode(&encoded.replace('+', "%2B")));
            }
            "filename" => {
                let value = value.trim();
                let value = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')).unwrap_or(value);
                plain = Some(value.replace("\\\"", "\""));
            }
            _ => {}
        }
    }
    let name = extended.or(plain)?;
    let name = name.rsplit(['/', '\\']).next().unwrap_or("").trim().to_owned();
    (!name.is_empty()).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_attachment_name_reads_every_way_it_is_written() {
        assert_eq!(attachment_name("attachment; filename=car.litor").as_deref(), Some("car.litor"));
        assert_eq!(attachment_name("attachment; filename=\"my car.litor\"").as_deref(), Some("my car.litor"));
        assert_eq!(
            attachment_name("attachment; filename=\"x.litor\"; filename*=UTF-8''%EC%B0%A8+1.litor").as_deref(),
            Some("\u{cc28}+1.litor")
        );
        assert_eq!(attachment_name("attachment; filename=\"../../etc/passwd\"").as_deref(), Some("passwd"));
        assert_eq!(attachment_name("attachment"), None);
        assert_eq!(attachment_name("attachment; filename=\"\""), None);
    }

    #[test]
    fn urls_are_made_whole() {
        let c = Client::new("http://localhost:3000/", None);
        assert_eq!(c.base_url(), "http://localhost:3000");
        assert_eq!(c.absolute("/projects/p1"), "http://localhost:3000/projects/p1");
        assert_eq!(c.absolute("projects/p1"), "http://localhost:3000/projects/p1");
        assert_eq!(c.absolute("https://cdn.example/x.png"), "https://cdn.example/x.png");
        assert_eq!(
            c.connect_url("http://127.0.0.1:5123/callback", "abc", "Ana's Mac", "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"),
            "http://localhost:3000/connect/litor?redirect_uri=http%3A%2F%2F127.0.0.1%3A5123%2Fcallback&state=abc&device=Ana%27s%20Mac\
             &code_challenge=E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM&code_challenge_method=S256"
        );
    }

    #[test]
    fn only_https_or_this_computer_is_talked_to() {
        for ok in [
            "https://lefa.example",
            "HTTPS://Lefa.Example:8443/base",
            "http://localhost:3000",
            "http://LOCALHOST",
            "http://127.0.0.1:3100/",
            "http://127.4.5.6",
            "http://[::1]:3000",
        ] {
            assert!(is_secure_server(ok), "{ok}");
        }
        for refused in [
            "http://lefa.example",
            "http://192.168.0.10:3000",
            "http://localhost.evil.example",
            "http://localhost@evil.example",
            "http://127.0.0.1.evil.example",
            "http://[::2]:3000",
            "ftp://lefa.example",
            "lefa.example",
            "",
        ] {
            assert!(!is_secure_server(refused), "{refused}");
        }
    }

    #[test]
    fn nothing_is_sent_to_plain_http_on_another_machine() {
        // Nothing listens there either; were it tried, it would be Offline.
        let c = Client::new("http://203.0.113.9:9", Some("lefa_secret".into()));
        assert!(!c.is_secure());
        assert_eq!(c.me().unwrap_err(), LefaError::Insecure { server: "http://203.0.113.9:9".into() });
        assert!(matches!(c.exchange("code", "verifier"), Err(LefaError::Insecure { .. })), "not even the code for a token");
    }

    #[test]
    fn the_token_stays_out_of_debug() {
        let c = Client::new("http://x", Some("lefa_secret".into()));
        assert!(!format!("{c:?}").contains("secret"));
        assert!(c.has_token() && !c.with_token(None).has_token());
        assert!(!Client::new("http://x", Some(String::new())).has_token(), "empty is none");
    }
}
