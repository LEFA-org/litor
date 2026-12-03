//! The Gemini `generateContent` call, and nothing else.
//!
//! `POST {base}/v1beta/models/{model}:generateContent`, the key in the
//! `x-goog-api-key` header (never in the address), a JSON body of text and
//! inline-image parts, and a response schema so the answer is JSON in a
//! shape Litor chose. Checked against Google's documentation on 2026-12-02;
//! see `docs/ai-part-search.md`.
//!
//! Every failure comes back as one [`AiError`] whose message says nothing of
//! the key, the address or what was asked. Only 429 and 503 are retried, at
//! most twice, after a wait, and a request that timed out is sent once more
//! (a call that hangs is usually a call that would have worked: see
//! `docs/ai-part-search.md`).

use std::time::Duration;

use serde_json::{Value, json};

use crate::{AiError, Secret};

/// Where Gemini lives.
pub const ENDPOINT: &str = "https://generativelanguage.googleapis.com";

/// A piece of what is asked.
#[derive(Clone)]
pub enum Part {
    Text(String),
    /// An image, already prepared (see [`crate::image`]).
    Image { mime: &'static str, bytes: Vec<u8> },
}

impl std::fmt::Debug for Part {
    /// Sizes, never contents.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Text(t) => write!(f, "Text({} bytes)", t.len()),
            Self::Image { mime, bytes } => write!(f, "Image({mime}, {} bytes)", bytes.len()),
        }
    }
}

/// One request: an instruction, the parts, and the shape of the answer.
#[derive(Clone)]
pub struct Prompt {
    pub system: Option<String>,
    pub parts: Vec<Part>,
    /// A JSON Schema (lower-case types) the answer must follow.
    pub schema: Value,
    pub max_output_tokens: u32,
    /// `None`: the model's own default.
    pub temperature: Option<f32>,
    /// How much the model may think first (`minimal`, `low`, `medium`,
    /// `high`), for the models that take it. `None`: the model's default.
    pub thinking: Option<String>,
}

impl std::fmt::Debug for Prompt {
    /// How big, never what: a prompt holds what the person asked.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Prompt").field("parts", &self.parts).field("system", &self.system.is_some()).finish_non_exhaustive()
    }
}

impl Prompt {
    pub fn new(parts: Vec<Part>, schema: Value) -> Self {
        Self { system: None, parts, schema, max_output_tokens: 2048, temperature: None, thinking: None }
    }

    pub fn system(mut self, text: impl Into<String>) -> Self {
        self.system = Some(text.into());
        self
    }

    /// The body, as Google takes it.
    pub(crate) fn body(&self) -> Value {
        let parts: Vec<Value> = self
            .parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => json!({ "text": t }),
                Part::Image { mime, bytes } => {
                    json!({ "inline_data": { "mime_type": mime, "data": crate::image::base64(bytes) } })
                }
            })
            .collect();
        let mut body = json!({
            "contents": [{ "role": "user", "parts": parts }],
            "generationConfig": {
                "responseMimeType": "application/json",
                "responseJsonSchema": self.schema,
                "maxOutputTokens": self.max_output_tokens,
            },
        });
        if let Some(t) = self.temperature {
            body["generationConfig"]["temperature"] = json!(t);
        }
        if let Some(level) = &self.thinking {
            body["generationConfig"]["thinkingConfig"] = json!({ "thinkingLevel": level });
        }
        if let Some(system) = &self.system {
            body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
        }
        body
    }

    /// How many bytes of the user's own material the request carries: the
    /// text parts and the image bytes, not the instruction.
    pub fn payload_bytes(&self) -> usize {
        self.parts
            .iter()
            .map(|p| match p {
                Part::Text(t) => t.len(),
                Part::Image { bytes, .. } => bytes.len(),
            })
            .sum()
    }
}

/// A client for one model, holding the key for the length of its life.
#[derive(Clone)]
pub struct Gemini {
    key: Secret,
    model: String,
    base: String,
    agent: ureq::Agent,
    backoff: Vec<Duration>,
}

impl std::fmt::Debug for Gemini {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Gemini").field("model", &self.model).field("base", &self.base).finish_non_exhaustive()
    }
}

impl Gemini {
    pub fn new(key: Secret, model: impl Into<String>) -> Self {
        Self::with_endpoint(key, model, ENDPOINT, Duration::from_secs(30), vec![Duration::from_secs(2), Duration::from_secs(6)])
    }

    /// A client for another address and other waits: the tests' mock server.
    pub fn with_endpoint(key: Secret, model: impl Into<String>, base: &str, timeout: Duration, backoff: Vec<Duration>) -> Self {
        let config = ureq::Agent::config_builder()
            // Statuses are read here and mapped, not turned into ureq's.
            .http_status_as_error(false)
            // The key rides in a header: never follow a redirect with it.
            .max_redirects(0)
            .timeout_connect(Some(Duration::from_secs(8).min(timeout)))
            .timeout_global(Some(timeout))
            .user_agent(format!("Litor/{}", env!("CARGO_PKG_VERSION")))
            .build();
        Self {
            key,
            model: model.into(),
            base: base.trim().trim_end_matches('/').to_owned(),
            agent: ureq::Agent::new_with_config(config),
            backoff: backoff.into_iter().take(2).collect(),
        }
    }

    pub fn model(&self) -> &str {
        &self.model
    }

    /// Ask, and get the JSON answer. Blocks: run it on a worker.
    pub fn generate(&self, prompt: &Prompt) -> Result<Value, AiError> {
        let body = serde_json::to_vec(&prompt.body()).map_err(|_| AiError::BadRequest)?;
        let url = format!("{}/v1beta/models/{}:generateContent", self.base, self.model);
        let mut waits = self.backoff.iter();
        let mut timed_out = false;
        loop {
            match self.attempt(&url, &body) {
                Ok(v) => return Ok(v),
                // Once: a second hang is the answer.
                Err((AiError::Timeout, _)) if !timed_out => timed_out = true,
                Err((error, retry_after)) => {
                    let retryable = matches!(error, AiError::RateLimited { .. } | AiError::Server(503));
                    match (retryable, waits.next()) {
                        (true, Some(wait)) => {
                            let wait = retry_after.map_or(*wait, |s| Duration::from_secs(s.min(8)).max(*wait).min(Duration::from_secs(8)));
                            std::thread::sleep(wait);
                        }
                        _ => return Err(error),
                    }
                }
            }
        }
    }

    fn attempt(&self, url: &str, body: &[u8]) -> Result<Value, (AiError, Option<u64>)> {
        let mut response = self
            .agent
            .post(url)
            .header("x-goog-api-key", self.key.expose())
            .header("content-type", "application/json")
            .send(body)
            .map_err(|e| (transport(&e), None))?;
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok());
        let text = response
            .body_mut()
            .with_config()
            .limit(8 * 1024 * 1024)
            .read_to_string()
            .map_err(|e| (if matches!(e, ureq::Error::Timeout(_)) { AiError::Timeout } else { AiError::Malformed }, None))?;
        if (200..300).contains(&status) {
            return read_answer(&text).map_err(|e| (e, None));
        }
        Err((from_status(status, &text, retry_after), retry_after))
    }
}

fn transport(e: &ureq::Error) -> AiError {
    use ureq::Timeout;
    match e {
        ureq::Error::Timeout(Timeout::Resolve | Timeout::Connect) => AiError::Offline,
        ureq::Error::Timeout(_) => AiError::Timeout,
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed => AiError::Offline,
        ureq::Error::Io(io) => match io.kind() {
            std::io::ErrorKind::TimedOut | std::io::ErrorKind::WouldBlock => AiError::Timeout,
            _ => AiError::Offline,
        },
        // Bad address, protocol trouble, TLS: something between us and Google.
        _ => AiError::Offline,
    }
}

/// What a non-2xx answer means. Reads Google's error object only to tell a
/// bad key from a bad request; none of its text is passed on.
pub(crate) fn from_status(status: u16, body: &str, retry_after: Option<u64>) -> AiError {
    let error = serde_json::from_str::<Value>(body).ok().and_then(|v| v.get("error").cloned()).unwrap_or(Value::Null);
    let google_status = error.get("status").and_then(Value::as_str).unwrap_or("");
    let message = error.get("message").and_then(Value::as_str).unwrap_or("").to_ascii_lowercase();
    let key_invalid = message.contains("api key not valid")
        || message.contains("api_key_invalid")
        || error
            .get("details")
            .and_then(Value::as_array)
            .is_some_and(|d| d.iter().any(|x| x.get("reason").and_then(Value::as_str) == Some("API_KEY_INVALID")));
    match status {
        400 if key_invalid => AiError::KeyRejected,
        400 if google_status == "FAILED_PRECONDITION" => AiError::Denied,
        400 | 413 | 422 => AiError::BadRequest,
        401 => AiError::KeyRejected,
        403 => AiError::Denied,
        404 => AiError::ModelNotFound,
        429 => AiError::RateLimited { retry_after },
        s if s >= 500 => AiError::Server(s),
        300..=399 => AiError::Server(status),
        _ => AiError::BadRequest,
    }
}

/// The JSON an answer holds, or why there is none.
pub(crate) fn read_answer(text: &str) -> Result<Value, AiError> {
    let v: Value = serde_json::from_str(text).map_err(|_| AiError::Malformed)?;
    let blocked_prompt = v.pointer("/promptFeedback/blockReason").and_then(Value::as_str).is_some_and(|r| r != "BLOCK_REASON_UNSPECIFIED");
    let candidate = v.pointer("/candidates/0");
    if blocked_prompt && candidate.is_none() {
        return Err(AiError::Blocked);
    }
    let Some(candidate) = candidate else { return Err(AiError::Empty) };
    let finish = candidate.get("finishReason").and_then(Value::as_str).unwrap_or("");
    if matches!(
        finish,
        "SAFETY" | "PROHIBITED_CONTENT" | "BLOCKLIST" | "SPII" | "RECITATION" | "IMAGE_SAFETY" | "IMAGE_PROHIBITED_CONTENT" | "IMAGE_RECITATION" | "LANGUAGE"
    ) {
        return Err(AiError::Blocked);
    }
    let text: String = candidate
        .pointer("/content/parts")
        .and_then(Value::as_array)
        .map(|parts| {
            parts
                .iter()
                .filter(|p| p.get("thought").and_then(Value::as_bool) != Some(true))
                .filter_map(|p| p.get("text").and_then(Value::as_str))
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();
    if text.trim().is_empty() {
        return Err(if finish == "MAX_TOKENS" { AiError::Malformed } else { AiError::Empty });
    }
    serde_json::from_str(strip_fence(&text)).map_err(|_| AiError::Malformed)
}

/// A model told to answer in JSON sometimes still wraps it in a fence.
fn strip_fence(text: &str) -> &str {
    let t = text.trim();
    let Some(rest) = t.strip_prefix("```") else { return t };
    let rest = rest.strip_prefix("json").unwrap_or(rest);
    rest.trim().strip_suffix("```").unwrap_or(rest).trim()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reply(text: &str) -> String {
        json!({ "candidates": [{ "content": { "parts": [{ "text": text }] }, "finishReason": "STOP" }] }).to_string()
    }

    #[test]
    fn an_answer_is_the_json_in_its_first_candidate() {
        assert_eq!(read_answer(&reply(r#"{"a":1}"#)).unwrap(), json!({"a": 1}));
        assert_eq!(read_answer(&reply("```json\n{\"a\":2}\n```")).unwrap(), json!({"a": 2}), "a fence is tolerated");
        let thought = json!({ "candidates": [{ "content": { "parts": [{ "text": "thinking", "thought": true }, { "text": "{\"a\":3}" }] } }] });
        assert_eq!(read_answer(&thought.to_string()).unwrap(), json!({"a": 3}), "thoughts are skipped");
    }

    #[test]
    fn what_is_not_an_answer_is_one_of_the_errors() {
        assert_eq!(read_answer("not json"), Err(AiError::Malformed));
        assert_eq!(read_answer(&reply("not json either")), Err(AiError::Malformed));
        assert_eq!(read_answer("{}"), Err(AiError::Empty));
        assert_eq!(read_answer(r#"{"candidates":[]}"#), Err(AiError::Empty));
        assert_eq!(read_answer(&reply("  ")), Err(AiError::Empty));
        assert_eq!(read_answer(r#"{"promptFeedback":{"blockReason":"SAFETY"}}"#), Err(AiError::Blocked));
        let safety = json!({ "candidates": [{ "finishReason": "SAFETY" }] });
        assert_eq!(read_answer(&safety.to_string()), Err(AiError::Blocked));
        let cut = json!({ "candidates": [{ "content": { "parts": [{ "text": "{\"a\":" }] }, "finishReason": "MAX_TOKENS" }] });
        assert_eq!(read_answer(&cut.to_string()), Err(AiError::Malformed));
    }

    #[test]
    fn statuses_map_to_one_error_each() {
        let bad_key = r#"{"error":{"code":400,"message":"API key not valid. Please pass a valid API key.","status":"INVALID_ARGUMENT"}}"#;
        assert_eq!(from_status(400, bad_key, None), AiError::KeyRejected);
        assert_eq!(from_status(400, r#"{"error":{"message":"bad field","status":"INVALID_ARGUMENT"}}"#, None), AiError::BadRequest);
        assert_eq!(from_status(400, r#"{"error":{"status":"FAILED_PRECONDITION"}}"#, None), AiError::Denied);
        assert_eq!(from_status(401, "", None), AiError::KeyRejected);
        assert_eq!(from_status(403, "", None), AiError::Denied);
        assert_eq!(from_status(404, "", None), AiError::ModelNotFound);
        assert_eq!(from_status(429, "", Some(7)), AiError::RateLimited { retry_after: Some(7) });
        assert_eq!(from_status(500, "", None), AiError::Server(500));
        assert_eq!(from_status(503, "<html>", None), AiError::Server(503));
        assert_eq!(from_status(302, "", None), AiError::Server(302));
    }

    #[test]
    fn the_body_has_the_documented_shape() {
        let prompt = Prompt::new(vec![Part::Text("hello".into()), Part::Image { mime: "image/jpeg", bytes: vec![1, 2, 3] }], json!({"type": "object"}))
            .system("be brief");
        let b = prompt.body();
        assert_eq!(b["contents"][0]["parts"][0]["text"], "hello");
        assert_eq!(b["contents"][0]["parts"][1]["inline_data"]["mime_type"], "image/jpeg");
        assert_eq!(b["contents"][0]["parts"][1]["inline_data"]["data"], "AQID");
        assert_eq!(b["generationConfig"]["responseMimeType"], "application/json");
        assert_eq!(b["generationConfig"]["responseJsonSchema"]["type"], "object");
        assert_eq!(b["systemInstruction"]["parts"][0]["text"], "be brief");
        assert_eq!(prompt.payload_bytes(), 5 + 3);
        let shown = format!("{prompt:?}");
        assert!(!shown.contains("hello") && !shown.contains("be brief"), "a prompt's Debug shows sizes only: {shown}");
    }
}
