//! The Assistant's online part: a language model reads the sentence, and
//! writes a few sentences about a suggestion. Nothing else.
//!
//! * [`GeminiIntents`] is an [`IntentSource`], the seam `litor_build` leaves
//!   for it. It asks Google Gemini which **one of the closed intents** a
//!   sentence is, and falls back to the local rules ([`RuleIntents`]) for
//!   anything else: an answer outside the list, JSON that is not the shape
//!   asked for, "unknown", or any reason the call could not be made.
//! * [`explain`] asks for one to three plain sentences about a proposal the
//!   local engine already made and checked.
//!
//! **Neither can change a model.** The model never writes a part, a colour
//! or an edit: what comes back is a choice from a list, or prose that is
//! shown beside the local reason and never in place of it. Every proposal is
//! still the local engine's, validated and applied locally, one Undo.
//!
//! **Nothing leaves without a click.** Both go through [`AiGate::run`], and
//! each is built from an [`Approved`] — the exact text the person was shown
//! in the preview and agreed to send with Send. The gate refuses without
//! the master switch, the Assistant's consent, a key and room under the
//! daily cap, and then nothing is sent and the local rules are used.

use std::cell::RefCell;

use litor_ai::assistant::{self as ask, Choice, ScopeHint};
use litor_ai::{AiError, AiGate, Feature, Payload};
use litor_build::assistant::{Intent, IntentSource, RuleIntents, Summary, Target};
use serde_json::json;

/// What the person saw, and agreed to send by pressing Send. Only the
/// preview's Send makes one; it carries the exact text that will go.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Approved {
    /// The request it was made for: the sentence, for an intent; empty for
    /// an explanation.
    request: String,
    /// The text, as shown.
    text: String,
}

impl Approved {
    /// The text of an intent request: the sentence and the summary of what
    /// it is about, as JSON. This is what the preview shows.
    pub fn intent_text(request: &str, summary: &Summary) -> String {
        serde_json::to_string_pretty(&json!({ "request": request.trim(), "summary": summary })).unwrap_or_default()
    }

    /// The person pressed Send on the preview of `text`, made for `request`.
    pub fn for_intent(request: &str, text: String) -> Self {
        Self { request: request.trim().to_owned(), text }
    }

    /// The person pressed Send on the preview of an explanation's `text`.
    pub fn for_explanation(text: String) -> Self {
        Self { request: String::new(), text }
    }

    /// What goes.
    pub fn text(&self) -> &str {
        &self.text
    }

    fn payload(&self) -> Payload {
        Payload::new(self.text.clone(), self.text.len()).confirmed()
    }
}

/// How the AI took part in an answer, or why it did not.
#[derive(Debug, Clone, PartialEq)]
pub enum AiRead {
    /// Not asked, and no word about it (the person has not meant to use it:
    /// not used by tests of the local path).
    Quiet,
    /// The AI picked the intent.
    Used,
    /// The person chose not to send.
    Declined,
    /// Not asked, or asked and it did not work: why. `sent` says whether
    /// anything left this computer.
    Failed { error: AiError, sent: bool },
    /// It answered with something that is not one of the choices (or said
    /// it was none of them), so the local rules read the sentence.
    NotUsable,
}

impl AiRead {
    pub fn failed(error: AiError) -> Self {
        let sent = !error.nothing_was_sent();
        Self::Failed { error, sent }
    }
}

/// Reads a sentence with Gemini, and with the local rules wherever it
/// cannot. [`GeminiIntents::outcome`] says which happened.
pub struct GeminiIntents {
    gate: AiGate,
    approved: Approved,
    outcome: RefCell<AiRead>,
}

impl GeminiIntents {
    pub fn new(gate: AiGate, approved: Approved) -> Self {
        Self { gate, approved, outcome: RefCell::new(AiRead::Quiet) }
    }

    /// What happened in the last [`IntentSource::read`].
    pub fn outcome(&self) -> AiRead {
        self.outcome.borrow().clone()
    }

    fn set(&self, outcome: AiRead) {
        *self.outcome.borrow_mut() = outcome;
    }
}

/// A closed choice and the hint about where, as an intent.
pub fn intent_of(reading: ask::Reading, selected: bool) -> Option<Intent> {
    let target = match reading.scope {
        ScopeHint::Selection => Target::Selection,
        ScopeHint::WholeModel => Target::WholeModel,
        ScopeHint::Unspecified if selected => Target::Selection,
        ScopeHint::Unspecified => Target::WholeModel,
    };
    Some(match reading.choice {
        Choice::Sturdier => Intent::Sturdier(target),
        Choice::FewerPartTypes => Intent::FewerPartTypes,
        Choice::UseCommonParts => Intent::UseCommonParts,
        Choice::FixProblems => Intent::FixProblems,
        Choice::Explain => Intent::Explain(target),
        Choice::Unknown => return None,
    })
}

impl IntentSource for GeminiIntents {
    fn read(&self, text: &str, summary: &Summary) -> Intent {
        let local = || RuleIntents.read(text, summary);
        // What was approved was approved for this sentence.
        if self.approved.request != text.trim() {
            self.set(AiRead::failed(AiError::NothingToSend));
            return local();
        }
        let sent = self.approved.payload();
        match self.gate.run(Feature::Assistant, &sent, |g| ask::read_intent(g, self.approved.text())) {
            Ok(reading) => match intent_of(reading, summary.selected) {
                Some(intent) => {
                    self.set(AiRead::Used);
                    intent
                }
                None => {
                    self.set(AiRead::NotUsable);
                    local()
                }
            },
            // An answer that is not in the list, or not there.
            Err(AiError::Malformed | AiError::Empty) => {
                self.set(AiRead::NotUsable);
                local()
            }
            Err(e) => {
                self.set(AiRead::failed(e));
                local()
            }
        }
    }
}

/// A few plain sentences about one proposal, from what the person approved.
/// Blocks: run it on a worker.
pub fn explain(gate: &AiGate, approved: &Approved) -> Result<String, AiError> {
    gate.run(Feature::Assistant, &approved.payload(), |g| ask::explain(g, approved.text()))
}

/// The language's name in English, for the request.
pub fn language_name() -> &'static str {
    match crate::i18n::current() {
        crate::i18n::Lang::En => "English",
        crate::i18n::Lang::Ko => "Korean",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_choice_is_an_intent_and_unknown_is_none() {
        let r = |choice, scope| ask::Reading { choice, scope };
        assert_eq!(intent_of(r(Choice::Sturdier, ScopeHint::Unspecified), true), Some(Intent::Sturdier(Target::Selection)));
        assert_eq!(intent_of(r(Choice::Sturdier, ScopeHint::Unspecified), false), Some(Intent::Sturdier(Target::WholeModel)));
        assert_eq!(intent_of(r(Choice::Sturdier, ScopeHint::WholeModel), true), Some(Intent::Sturdier(Target::WholeModel)));
        assert_eq!(intent_of(r(Choice::Explain, ScopeHint::Selection), false), Some(Intent::Explain(Target::Selection)));
        assert_eq!(intent_of(r(Choice::FewerPartTypes, ScopeHint::Selection), true), Some(Intent::FewerPartTypes));
        assert_eq!(intent_of(r(Choice::UseCommonParts, ScopeHint::Unspecified), true), Some(Intent::UseCommonParts));
        assert_eq!(intent_of(r(Choice::FixProblems, ScopeHint::Unspecified), true), Some(Intent::FixProblems));
        assert_eq!(intent_of(r(Choice::Unknown, ScopeHint::Unspecified), true), None);
    }

    #[test]
    fn every_word_the_model_may_use_is_an_intent_here_or_unknown() {
        for (key, choice) in Choice::ALL {
            let got = intent_of(ask::Reading { choice, scope: ScopeHint::Unspecified }, false);
            assert_eq!(got.is_none(), key == "unknown", "{key}");
        }
    }

    #[test]
    fn the_text_of_a_request_is_the_sentence_and_the_summary_and_nothing_more() {
        let summary = Summary { selected: true, model_parts: 2, ..Default::default() };
        let text = Approved::intent_text("  make it sturdier ", &summary);
        let value: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(value["request"], "make it sturdier");
        assert_eq!(value["summary"]["model_parts"], 2);
        assert_eq!(value.as_object().unwrap().len(), 2);
    }
}
