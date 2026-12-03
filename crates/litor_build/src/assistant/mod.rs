//! The Assistant: proposals the builder approves, and the local machinery
//! that finds them. Nothing here needs a network, a key or a model.
//!
//! ```text
//!   text ──IntentSource──▶ Intent ──plan──▶ [Proposal] ──validate──▶ Verified
//!                                                │                      │
//!                                  (an LLM may also write one)   per-item checks
//!                                                │                      │
//!                                                └────── apply(ticked) ─┘  one undo step
//! ```
//!
//! * [`proposal`] — the closed vocabulary of changes, the per-item checks,
//!   and `apply`, which turns what the builder ticked into **one** undoable
//!   edit. **No item is applicable unless the local engines verified it.**
//! * [`weakness`] — where a model is weak, ranked, with the numbers used.
//! * [`reinforce`] — parts that would strengthen a weak spot, found with the
//!   connection engine and checked as any other proposal is.
//! * [`intents`] — a short request in English or Korean as a closed
//!   [`Intent`], and the seam ([`IntentSource`]) where a language model can
//!   be attached later.
//! * [`savings`] — the most expensive lines of the parts list, each with the
//!   cheaper parts that fit in its place, from prices handed in.
//! * [`brief`] — a proposal as numbers and part numbers only: all a language
//!   model is shown of one, to write a few sentences about why it helps.
//! * [`plan`] — an intent and a scope in, a [`Report`] of proposals out.
//!
//! See `docs/ai-assistant.md`.

pub mod brief;
pub mod graph;
pub mod intents;
pub mod plan;
pub mod proposal;
pub mod reinforce;
pub mod savings;
pub mod seat;
pub mod weakness;

pub use brief::{Brief, BriefChange};
pub use intents::{Intent, IntentSource, RuleIntents, Summary, Target};
pub use plan::{Context, Explanation, Report, Scope, assist};
pub use proposal::{
    Applied, Change, Check, CheckKind, Estimate, Impact, ItemReport, Note, Origin, Proposal, Refused, Status, Verified,
};
pub use weakness::{WeakKind, WeakSpot};
