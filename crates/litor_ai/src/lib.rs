//! Online AI for Litor: Google Gemini, behind a gate.
//!
//! Everything else in Litor that is called "AI" runs on this computer
//! (`litor_parts::search`). This crate is the one place that talks to a
//! service, and it is built so that it **cannot be reached by accident**:
//!
//! - [`AiGate::run`] is the only way to a [`Gemini`] client. It checks the
//!   master switch, the feature's consent, the per-send confirmation, and
//!   the daily cap — in that order, **before any network request and before
//!   the key is looked for** — and writes the audit log after.
//! - The key ([`Secret`]) prints as nothing. It comes from the environment,
//!   a `.env`, or the keychain; the keychain is read only when a call is
//!   about to be made ([`keys`]).
//! - A photograph is turned upright, shrunk to 1024 px and re-encoded, which
//!   drops every byte of metadata ([`image`]).
//! - The Assistant's two requests are closed too ([`assistant`]): a sentence in,
//!   one of five named choices out; a proposal as numbers in, a few sentences out.
//! - "Find by photo" is two closed steps: the photograph is described in
//!   words ([`parts::identify`]), then, only if the person agrees to a second
//!   preview, compared with a numbered sheet of pictures of library parts
//!   ([`verify`], [`sheet`]); the model answers with numbers on the sheet.
//! - A search sentence goes alone, with fixed closed vocabularies ([`parts`]).
//!
//! No UI lives here. The desktop app owns the screens (`app/ai.rs`,
//! `ui/ai.rs`); the Assistant uses [`AiGate::run`] with its own [`Payload`].
//! `docs/ai-part-search.md` is the plain-language account.

pub mod assistant;
pub mod error;
pub mod gate;
pub mod gemini;
pub mod image;
pub mod keys;
pub mod ledger;
pub mod mock;
pub mod parts;
pub mod policy;
pub mod secret;
pub mod sheet;
pub mod verify;

pub use error::{AiError, ImageProblem};
pub use gate::{AiGate, Clock, Payload};
pub use gemini::{Gemini, Part, Prompt};
pub use keys::{KeyProvider, KeySource, KeyStatus};
pub use ledger::{Entry, Usage};
pub use policy::{DEFAULT_CAP, DEFAULT_MODEL, Feature, Settings};
pub use secret::Secret;

/// What the preferences hold of this crate.
pub type AiSettings = Settings;
