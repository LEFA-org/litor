//! INSTRUCTIONS' Review — the app side of `ui::instructions_review`.
//!
//! The dock runs `litor_build::instructions::review` on the model's steps
//! and the open document, turns each suggestion into a card, and acts on
//! what comes back. **Nothing changes without a click.** Apply is
//! [`litor_build::instructions::review::apply_suggestion`]: one edit of the
//! model's steps and, with it, the document's pages brought in line — one
//! undo for both (`UndoLog::join_last`), told in a toast with Undo.
//! Applying the safe ones together is one undo as well.

use std::collections::{BTreeMap, HashSet};

use litor_build::autostep::Graph;
use litor_build::instructions::lint::Approx;
use litor_build::instructions::review::{self, Applied, Fix, Inputs, LayoutFix, Reason, Settings, Suggestion, Where};
use litor_build::instructions::{InstructionDocument, Joins};
use litor_model::PartInstanceId;

use super::{LitorApp, Mode, Tab};
use crate::i18n::{plural, t, tf};
use crate::ui::instructions_review::{self as view, Action, Card, Summary, ToastAction, View};

/// What the last review found, and what it was made from.
struct Ran {
    revision: u64,
    review: review::Review,
    graph: Graph,
}

/// The dock's state: kept between frames, never saved.
#[derive(Default)]
pub struct ReviewState {
    /// The dock shows Review rather than the step's or block's properties.
    pub on: bool,
    ran: Option<Ran>,
    /// Keys of suggestions set aside this session.
    ignored: HashSet<String>,
    /// The card whose parts are selected in the viewport.
    shown: Option<usize>,
    /// What was just applied, told once with an Undo.
    toast: Option<String>,
}

impl ReviewState {
    /// The suggestions on show, best first. Empty before a review.
    pub fn suggestions(&self) -> &[Suggestion] {
        self.ran.as_ref().map_or(&[], |r| r.review.suggestions.as_slice())
    }
}

/// The part a reason names, when it names one.
fn example_of(reason: &Reason) -> Option<PartInstanceId> {
    match reason {
        Reason::BeforeSupport { example, .. } | Reason::Blocked { example, .. } | Reason::BaseLate { example, .. } => Some(*example),
        _ => None,
    }
}

impl LitorApp {
    // -- the dock ---------------------------------------------------------------

    /// Opened from the command palette: the dock, on Review, reviewed.
    pub(in crate::app) fn open_instruction_review(&mut self) {
        if !self.manual_is_open() {
            self.status = t("Open an instruction document first.").into();
            return;
        }
        self.tab = Tab::Instructions;
        if self.manual.mode == Mode::Preview {
            self.manual.mode = Mode::Steps;
        }
        self.review.on = true;
        if self.review.ran.is_none() {
            self.review_run();
        }
    }

    /// The right dock in Steps and Pages: the switch, then whichever it
    /// is on. True when the dock was drawn here.
    pub(in crate::app) fn review_dock(&mut self, ui: &mut egui::Ui) -> bool {
        if !matches!(self.manual.mode, Mode::Steps | Mode::Pages) || !self.manual_is_open() {
            return false;
        }
        ui.add_space(crate::theme::space::LG);
        crate::ui::parts::padded(ui, |ui| {
            let mut on = self.review.on;
            if crate::theme::segmented(ui, &mut on, &[false, true], |on| if on { t("Review") } else { t("Properties") }) {
                self.review.on = on;
                if on && self.review.ran.is_none() {
                    self.review_run();
                }
            }
        });
        if !self.review.on {
            return false;
        }
        let cards = self.review_cards();
        let summary = self.review_summary();
        let safe = self.review.suggestions().iter().filter(|s| s.is_safe()).count();
        let document_current = self.manual_doc().is_some_and(|d| d.is_current(self.workspace.model()));
        let shown = view::dock(ui, &View { summary: summary.as_ref(), cards: &cards, safe, document_current });
        match shown {
            Some(Action::Run) => self.review_run(),
            Some(Action::Apply(i)) => self.review_apply(&[i]),
            Some(Action::Ignore(i)) => {
                if let Some(s) = self.review.suggestions().get(i) {
                    let key = s.key.clone();
                    self.review.ignored.insert(key);
                    self.review_run();
                }
            }
            Some(Action::Show(i)) => self.review_show(i),
            Some(Action::ApplyAllSafe) => {
                let all: Vec<usize> = self.review.suggestions().iter().enumerate().filter(|(_, s)| s.is_safe()).map(|(i, _)| i).collect();
                self.review_apply(&all);
            }
            Some(Action::ShowIgnored) => {
                self.review.ignored.clear();
                self.review_run();
            }
            None => {}
        }
        true
    }

    /// Work the review out from the model and the open document as they are.
    fn review_run(&mut self) {
        let result = {
            let model = self.workspace.model();
            let graph = Graph::of_rig(&self.current_rig());
            let joins = Joins::of(model, &self.catalog);
            let inputs = Inputs { model, graph: &graph, parts: &*self.catalog, joins: Some(&joins), doc: self.manual_doc(), measure: &Approx };
            let review = review::review(&inputs, &self.review.ignored, &Settings::default());
            Ran { revision: self.workspace.revision(), review, graph }
        };
        self.review.shown = None;
        self.review.ran = Some(result);
    }

    // -- what the cards say -------------------------------------------------------

    fn review_summary(&self) -> Option<Summary> {
        let ran = self.review.ran.as_ref()?;
        let shown = ran.review.suggestions.len();
        let found: usize = ran.review.found.values().sum();
        Some(Summary {
            steps: ran.review.steps,
            parts: ran.review.parts,
            millis: ran.review.millis,
            unheld: ran.review.unheld,
            more: found.saturating_sub(shown + self.review.ignored.len().min(found)),
            ignored: self.review.ignored.len(),
            stale: ran.revision != self.workspace.revision(),
        })
    }

    fn review_cards(&self) -> Vec<Card> {
        let model = self.workspace.model();
        self.review
            .suggestions()
            .iter()
            .enumerate()
            .map(|(i, s)| {
                let example = example_of(&s.reason).and_then(|id| model.get(id)).map(|p| self.catalog.designation(p.part).to_owned()).unwrap_or_default();
                let (title, why) = view::words(&s.reason, &example);
                Card {
                    kind: s.kind,
                    title,
                    why,
                    changes: self.review_changes(s),
                    estimated: s.estimated,
                    shows: s.parts().next().is_some(),
                    selected: self.review.shown == Some(i),
                }
            })
            .collect()
    }

    /// "3024 ×2, 3023 and 4 more", for a handful of parts.
    fn kinds_of(&self, parts: &[PartInstanceId]) -> String {
        let model = self.workspace.model();
        let mut count: BTreeMap<String, usize> = BTreeMap::new();
        for p in parts {
            if let Some(i) = model.get(*p) {
                *count.entry(self.catalog.designation(i.part).to_owned()).or_default() += 1;
            }
        }
        let mut by: Vec<(String, usize)> = count.into_iter().collect();
        by.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let shown: Vec<String> = by.iter().take(3).map(|(n, c)| if *c > 1 { format!("{n} \u{d7}{c}") } else { n.clone() }).collect();
        let rest: usize = by.iter().skip(3).map(|(_, c)| *c).sum();
        if rest > 0 { tf("{list} and {n} more", &[("list", &shown.join(", ")), ("n", &rest)]) } else { shown.join(", ") }
    }

    /// What applying would change, a line each.
    fn review_changes(&self, s: &Suggestion) -> Vec<String> {
        const LINES: usize = 4;
        let mut out = Vec::new();
        match &s.fix {
            Fix::Layout(LayoutFix::PageTemplate { .. }) => out.push(t("Cut this page with one step on it, as big as the sheet allows").to_owned()),
            Fix::Layout(LayoutFix::TextSize { pt, .. }) => out.push(tf("Set the text to {pt} pt", &[("pt", pt)])),
            Fix::Restep(_) => {
                if s.steps.0 != s.steps.1 {
                    out.push(tf("{from} steps become {to}", &[("from", &s.steps.0), ("to", &s.steps.1)]));
                }
                for shift in s.shifts.iter().take(LINES) {
                    let parts = format!("{}: {}", crate::ui::steps::parts(shift.parts.len()), self.kinds_of(&shift.parts));
                    out.push(match shift.to {
                        Where::Step(n) => tf("{parts}, step {from} to step {to}", &[("parts", &parts), ("from", &shift.from), ("to", &n)]),
                        Where::NewAfter(n) => tf("{parts}, step {from} to a new step after step {after}", &[("parts", &parts), ("from", &shift.from), ("after", &n)]),
                    });
                }
                if s.shifts.len() > LINES {
                    out.push(tf("and {n} more moves", &[("n", &(s.shifts.len() - LINES))]));
                }
            }
        }
        out
    }

    /// Select what the card would move, and go to the first step it is in.
    fn review_show(&mut self, i: usize) {
        let Some(s) = self.review.suggestions().get(i).cloned() else { return };
        let ids: Vec<PartInstanceId> = s.parts().collect();
        if ids.is_empty() {
            return;
        }
        self.selection.clear();
        self.selection.extend(ids);
        if let Some(step) = s.shifts.first().map(|sh| sh.step) {
            self.manual.mode = Mode::Steps;
            self.manual_go_to_step(step);
        }
        self.review.shown = Some(i);
    }

    // -- applying -------------------------------------------------------------------

    /// Apply these suggestions, by place in the list: as one undo, told in a
    /// toast. Checked against the model as it is now.
    fn review_apply(&mut self, which: &[usize]) {
        let Some(ran) = self.review.ran.as_ref() else { return };
        let todo: Vec<Suggestion> = which.iter().filter_map(|i| ran.review.suggestions.get(*i).cloned()).collect();
        if todo.is_empty() {
            return;
        }
        let graph = if ran.revision == self.workspace.revision() { ran.graph.clone() } else { Graph::of_rig(&self.current_rig()) };
        let index = self.manual_index();
        // The document is changed on a copy, and put in place once the model
        // has changed: the undo entry that takes both back is then made with
        // the model's edits just under it.
        let mut doc: Option<InstructionDocument> = index.map(|i| self.manuals[i].clone());
        let depth = self.workspace.history().depth();
        let mut total = Applied { moved: 0, made: 0, removed: 0, relinked: false };
        let mut refused = 0;
        for s in &todo {
            let named = |n: usize| tf("Step {n}", &[("n", &n)]);
            match review::apply_suggestion(&mut self.workspace, doc.as_mut(), &graph, &*self.catalog, s, named) {
                Ok(done) => {
                    total.moved += done.moved;
                    total.made += done.made;
                    total.removed += done.removed;
                    total.relinked |= done.relinked;
                }
                Err(_) => refused += 1,
            }
        }
        let applied = todo.len() - refused;
        if applied == 0 {
            self.status = t("The model changed since the review · nothing was applied. Review again.").into();
            self.review_run();
            return;
        }
        let models = self.workspace.history().depth() - depth;
        self.side_edit("Apply review suggestion", 0);
        if let (Some(i), Some(doc)) = (index, doc) {
            self.manuals[i] = doc;
        }
        self.undo_log.join_last(models);
        self.touched();
        self.step_name_for = None;
        self.step_note_for = None;
        if self.workspace.model().step(self.current_step).is_none() {
            self.current_step = self.workspace.model().last_step();
        }
        self.review.toast = Some(self.applied_line(applied, &total, refused));
        self.review_run();
    }

    fn applied_line(&self, applied: usize, total: &Applied, refused: usize) -> String {
        let mut bits: Vec<String> = Vec::new();
        bits.push(plural(applied, "{n} suggestion applied", "{n} suggestions applied"));
        if total.moved > 0 {
            bits.push(tf("{parts} moved", &[("parts", &crate::ui::steps::parts(total.moved))]));
        }
        if total.made > 0 {
            bits.push(plural(total.made, "{n} step made", "{n} steps made"));
        }
        if total.removed > 0 {
            bits.push(plural(total.removed, "{n} step gone", "{n} steps gone"));
        }
        if refused > 0 {
            bits.push(tf("{n} left alone: the model had changed", &[("n", &refused)]));
        }
        bits.join(" \u{b7} ")
    }

    /// The toast, over everything, until it is dismissed or undone.
    pub(in crate::app) fn review_toast(&mut self, ctx: &egui::Context) {
        let Some(text) = self.review.toast.clone() else { return };
        match view::toast(ctx, &text) {
            Some(ToastAction::Undo) => {
                self.review.toast = None;
                self.undo(false);
                self.review_run();
            }
            Some(ToastAction::Dismiss) => self.review.toast = None,
            None => {}
        }
    }
}
