//! Every way an online call can not happen or go wrong, as one type.
//!
//! The messages are short, plain, and say nothing of the key, the request or
//! the prompt: they are what the status bar shows. The app translates them
//! by [`AiError::kind`].

use crate::Feature;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AiError {
    /// The master switch is off. Nothing was sent.
    OnlineAiOff,
    /// The feature has no consent at the current wording, or a photo was not
    /// confirmed for this send. Nothing was sent.
    ConsentRequired(Feature),
    /// The day's cap of requests is used. Nothing was sent.
    LimitReached { cap: u32 },
    /// No key anywhere. Nothing was sent.
    NoKey,
    /// The keychain would not give the saved key. Nothing was sent.
    Keychain,
    /// There is nothing to send (an empty query, or a payload with no
    /// preview to show). Nothing was sent.
    NothingToSend,
    /// The picture could not be read or prepared. Nothing was sent.
    Image(ImageProblem),
    /// The computer is offline, or Google cannot be reached.
    Offline,
    /// It took too long.
    Timeout,
    /// 401, or a 400 that says the key is not valid.
    KeyRejected,
    /// 403: the key may not use this, or not from here.
    Denied,
    /// 404: the model id is not one Google serves.
    ModelNotFound,
    /// Any other 4xx: Litor's request was refused.
    BadRequest,
    /// 429, after the retries. Seconds to wait, when Google said.
    RateLimited { retry_after: Option<u64> },
    /// 5xx, after the retries.
    Server(u16),
    /// The answer was held back (safety, or another reason it names).
    Blocked,
    /// An answer with nothing in it.
    Empty,
    /// An answer that is not the shape asked for.
    Malformed,
}

/// Why a picture could not be sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImageProblem {
    /// Not a PNG, JPEG or WebP, or not readable as one.
    Unreadable,
    /// Larger than Litor will open (file size, or pixels).
    TooLarge,
}

impl AiError {
    /// A stable word for the audit log and the app's translation table.
    pub fn kind(&self) -> &'static str {
        match self {
            Self::OnlineAiOff => "off",
            Self::ConsentRequired(_) => "consent",
            Self::LimitReached { .. } => "limit",
            Self::NoKey => "no-key",
            Self::Keychain => "keychain",
            Self::NothingToSend => "nothing",
            Self::Image(ImageProblem::Unreadable) => "image-unreadable",
            Self::Image(ImageProblem::TooLarge) => "image-large",
            Self::Offline => "offline",
            Self::Timeout => "timeout",
            Self::KeyRejected => "key-rejected",
            Self::Denied => "denied",
            Self::ModelNotFound => "model",
            Self::BadRequest => "bad-request",
            Self::RateLimited { .. } => "rate-limited",
            Self::Server(_) => "server",
            Self::Blocked => "blocked",
            Self::Empty => "empty",
            Self::Malformed => "malformed",
        }
    }

    /// Whether anything left this computer.
    pub fn nothing_was_sent(&self) -> bool {
        matches!(
            self,
            Self::OnlineAiOff
                | Self::ConsentRequired(_)
                | Self::LimitReached { .. }
                | Self::NoKey
                | Self::Keychain
                | Self::NothingToSend
                | Self::Image(_)
        )
    }

    /// One short sentence, in English.
    pub fn message(&self) -> String {
        match self {
            Self::OnlineAiOff => "Online AI is off. Turn it on in Preferences › AI to use this.".into(),
            Self::ConsentRequired(_) => "This needs your permission first. Nothing was sent.".into(),
            Self::LimitReached { cap } => format!("The daily limit of {cap} AI requests is used. It starts again tomorrow, or raise it in Preferences › AI."),
            Self::NoKey => "There is no Gemini key. Add one in Preferences › AI, or put GEMINI_API_KEY in a .env file.".into(),
            Self::Keychain => "The keychain would not give the saved key.".into(),
            Self::NothingToSend => "There is nothing to send.".into(),
            Self::Image(ImageProblem::Unreadable) => "That file is not a picture Litor can read (PNG, JPEG or WebP).".into(),
            Self::Image(ImageProblem::TooLarge) => "That picture is too large to open.".into(),
            Self::Offline => "Google Gemini cannot be reached. Check the connection; searching by words still works.".into(),
            Self::Timeout => "Google Gemini took too long to answer.".into(),
            Self::KeyRejected => "Google did not accept the key. Check it in Preferences › AI.".into(),
            Self::Denied => "Google refused this key for the request. It may not be allowed here, or the Gemini API may be off for it.".into(),
            Self::ModelNotFound => "Google does not know that model. Change it in Preferences › AI.".into(),
            Self::BadRequest => "Google refused the request.".into(),
            Self::RateLimited { retry_after: Some(s) } => format!("Google says too many requests. Try again in about {s} s."),
            Self::RateLimited { retry_after: None } => "Google says too many requests, or the key's quota is used. Try again later.".into(),
            Self::Server(status) => format!("Google Gemini had a problem (status {status}). Try again later."),
            Self::Blocked => "Google would not answer this one.".into(),
            Self::Empty => "Google sent an empty answer.".into(),
            Self::Malformed => "Google's answer was not in the form Litor asked for.".into(),
        }
    }
}

impl std::fmt::Display for AiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for AiError {}
