//! Litor's client for LEFA, the web platform it shares models on.
//!
//! No UI. The desktop app builds its screens on what is here:
//!
//! - [`Client`]: one blocking method per route of LEFA's Litor API v1
//!   (`docs/litor-api.md` in the LEFA repo), each returning
//!   `Result<T, LefaError>`. The typed answers are in [`types`].
//! - [`LefaError`]: sorted by what the app does about it: sign in again
//!   ([`LefaError::Unauthorized`]), offer the newer revision
//!   ([`LefaError::Conflict`]), try later ([`LefaError::Offline`]), or show
//!   the server's sentence.
//! - [`Jobs`] / [`Job`]: run a call on a worker thread and poll it each
//!   frame; [`Progress`] counts an upload's bytes.
//! - [`SignIn`]: the browser sign-in over a loopback redirect; ends in a
//!   token.
//! - [`TokenStore`]: the token in the OS keychain (or the Secret Service on
//!   Linux), by server; [`StoreKind`] says which store is in use.
//! - [`LinkState`]: what a linked document's badge says, from its
//!   [`LefaLink`] (saved in the `.litor` file), its content hash, and the
//!   server's newest revision.
//!
//! The three acts stay separate: **Save** never leaves the machine; **Sync**
//! is [`Client::upload_revision`] with `current: false`; **Publish** is
//! [`Client::publish`], the only call that changes what others see.
//!
//! A sync, end to end:
//!
//! ```no_run
//! use litor_lefa::{Client, LefaError, TokenStore};
//! # fn run(link: &mut litor_lefa::LefaLink, bytes: &[u8], hash: String) -> Result<(), LefaError> {
//! let token = TokenStore::platform(None).load(&link.server).ok().flatten();
//! let client = Client::new(&link.server, token);
//! match client.upload_revision(&link.project_id, bytes, "car.litor", None, false, link.base_revision, false) {
//!     Ok(up) => {
//!         link.base_revision = Some(up.revision.number);
//!         link.last_synced_hash = Some(hash);
//!     }
//!     Err(LefaError::Conflict { latest, .. }) => { /* revision latest.number is newer: ask */ }
//!     Err(e) => return Err(e),
//! }
//! # Ok(()) }
//! ```

pub mod client;
pub mod deep_link;
pub mod error;
pub mod jobs;
pub mod link;
pub mod multipart;
pub mod part_checks;
pub mod signin;
pub mod token;
pub mod types;
pub mod util;

pub use client::{API_PREFIX, Client, is_secure_server};
pub use deep_link::{DeepLink, DeepLinkError};
pub use error::LefaError;
pub use jobs::{Job, Jobs, Progress};
pub use link::{LefaLink, LinkState, Local, SyncPolicy};
pub use part_checks::{CheckLine, CheckStatus, PartChecks, Substitute, means_no_checks};
pub use signin::{DEFAULT_TIMEOUT, SignIn, SignInError, device_name};
pub use token::{StoreKind, TokenError, TokenStore};
pub use types::*;
