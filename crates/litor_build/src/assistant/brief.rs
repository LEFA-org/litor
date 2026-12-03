//! A proposal as it would be told to a language model, so it can write a few
//! plain sentences about why it helps — and nothing else.
//!
//! Like [`super::intents::Summary`] this is what would be sent, so it is
//! built to be shown to the builder first and to hold **nothing that
//! identifies them or the file**: the kind of fix, the numbers it was ranked
//! by, and part numbers and colour codes. Never a title or reason (those are
//! prose, and name parts), a file, a path, a step or a part's name. The type
//! has no field that could hold one, and a test fails if a value looks like
//! one.
//!
//! The model is not asked to check anything: the proposal was already
//! checked here, and its own reason stays on screen whatever the model says.

use litor_parts::Catalog;
use serde::Serialize;

use super::intents::plain_number;
use super::proposal::{Change, Estimate, Proposal, Topic};
use crate::Workspace;

/// At most this many changes are listed; the rest are counted.
pub const BRIEF_CHANGES: usize = 12;

/// One change, by part number and colour code only.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum BriefChange {
    Add { part: String, colour: u16 },
    Replace { from: String, part: String, colour: Option<u16> },
    Recolour { part: String, colour: u16 },
    Remove { part: String },
    Move { part: String },
}

/// What a model is told of one proposal.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Brief {
    /// The language the sentences are asked for.
    pub language: String,
    pub topic: Option<Topic>,
    /// The numbers behind a reinforcement: estimates, said as such.
    pub estimate: Option<Estimate>,
    pub changes_total: usize,
    pub changes: Vec<BriefChange>,
}

fn number(designation: &str) -> String {
    if plain_number(designation) { designation.to_owned() } else { "custom".to_owned() }
}

impl Brief {
    /// `proposal`, told in part numbers. `language` is a language's name in
    /// English ("English", "Korean").
    pub fn of(proposal: &Proposal, workspace: &Workspace, catalog: &Catalog, language: &str) -> Self {
        let model = workspace.model();
        let of_part = |id| model.get(id).map_or_else(|| "custom".to_owned(), |i| number(catalog.designation(i.part)));
        let changes = proposal
            .changes
            .iter()
            .take(BRIEF_CHANGES)
            .map(|c| match c {
                Change::Add { part, colour, .. } => BriefChange::Add { part: number(part), colour: *colour },
                Change::Replace { target, part, colour } => BriefChange::Replace { from: of_part(*target), part: number(part), colour: *colour },
                Change::Recolour { target, colour } => BriefChange::Recolour { part: of_part(*target), colour: *colour },
                Change::Remove { target } => BriefChange::Remove { part: of_part(*target) },
                Change::Move { target, .. } => BriefChange::Move { part: of_part(*target) },
            })
            .collect();
        // The designations a topic names come from the library, but a part
        // a file carried is not one.
        let topic = proposal.topic.clone().map(|t| match t {
            Topic::Simplify { from, to, parts } => Topic::Simplify { from: number(&from), to: number(&to), parts },
            Topic::Common { from, to, parts } => Topic::Common { from: number(&from), to: number(&to), parts },
            Topic::Cheaper(mut s) => {
                s.from = number(&s.from);
                s.to = number(&s.to);
                Topic::Cheaper(s)
            }
            other => other,
        });
        Self { language: language.to_owned(), topic, estimate: proposal.estimate.clone(), changes_total: proposal.changes.len(), changes }
    }

    /// Exactly what would be sent, as the builder would read it.
    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::assistant::proposal::Fix;
    use crate::assistant::weakness::WeakKind;

    #[test]
    fn a_brief_is_numbers_and_kinds_and_nothing_else() {
        let brief = Brief {
            language: "English".into(),
            topic: Some(Topic::Reinforce { weak: WeakKind::Swing, how: Fix::SecondPin }),
            estimate: Some(Estimate { connectors: (1, 2), holds_nmm: (15.0, 30.0), moment_nmm: 12.5, lever_mm: 40.0, hanging_g: 3.0, hanging_parts: 2 }),
            changes_total: 1,
            changes: vec![BriefChange::Add { part: "2780".into(), colour: 0 }],
        };
        let json = brief.to_json();
        assert!(json.contains("\"how\": \"second_pin\""), "{json}");
        assert!(json.contains("\"part\": \"2780\""), "{json}");
        assert!(!json.contains("title") && !json.contains("reason"), "no prose: {json}");
    }

    #[test]
    fn a_part_a_file_named_is_told_as_custom() {
        assert_eq!(number("3001"), "3001");
        assert_eq!(number("my model.ldr"), "custom");
        assert_eq!(number("C:\\x\\y.dat"), "custom");
    }
}
