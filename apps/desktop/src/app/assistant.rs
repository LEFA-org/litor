//! The Assistant — the app side of `ui::assistant`.
//!
//! A request is read by the rules in `litor_build::assistant` (no network,
//! no key), looked into on a worker with a copy of the model, and comes back
//! as proposals the engines have already checked. What is on screen is a
//! suggestion: **nothing changes the model before Apply selected**, and
//! Apply selected is one edit, so one Undo.
//!
//! A model language can be attached later where the request is read
//! (`litor_build::assistant::IntentSource`); nothing here would change, and
//! whatever it proposed would go through the same checks.

use std::time::{Duration, Instant};

use litor_build::Workspace;
use litor_build::assistant::plan::Remark;
use litor_build::assistant::proposal::{Change, Fix, Note, Refused, Status, Topic};
use litor_build::assistant::{self, Context, Intent, IntentSource, Proposal, Report, RuleIntents, Scope, Summary, Target, Verified, WeakKind, WeakSpot};
use litor_model::{PartId, PartInstance, PartInstanceId};
use litor_render::{FLAG_INVALID, FLAG_NEW, Instance};

use super::command::Command;
use super::{LitorApp, Tab};
use crate::i18n::{plural, t, tf};
use crate::jobs::{self, Job, Poll};
use crate::ui::assistant::{self as view, Action, Busy, CardView, ExplainView, ItemView, ResultView, SpotView};

/// How long the Undo toast stays.
const TOAST: Duration = Duration::from_secs(12);

/// What a worker brings back.
struct Outcome {
    report: Report,
    verified: Vec<Verified>,
}

struct Pending {
    scope: Scope,
    job: Job<Outcome>,
    started: Instant,
    revision: u64,
    text: String,
    selected: usize,
}

/// The answer on screen.
struct Held {
    scope: Scope,
    text: String,
    revision: u64,
    selected: usize,
    outcome: Outcome,
}

struct Toast {
    text: String,
    revision: u64,
    until: Instant,
}

/// The Assistant's state, kept while the window is closed.
#[derive(Default)]
pub struct Assistant {
    pub open: bool,
    pub input: String,
    focus: bool,
    pending: Option<Pending>,
    held: Option<Held>,
    ticks: Vec<Vec<bool>>,
    previewed: Option<usize>,
    applied: Vec<String>,
    toast: Option<Toast>,
    /// A request to run again once the model has changed under it.
    again: Option<(String, Scope)>,
    unknown: bool,
}

impl LitorApp {
    /// Open the window with the keyboard in the field.
    pub(super) fn open_assistant(&mut self) {
        self.tab = Tab::Build;
        self.assistant.open = true;
        self.assistant.focus = true;
    }

    fn assistant_scope(&self) -> Scope {
        let mut ids: Vec<PartInstanceId> = self.selection.iter().collect();
        ids.sort_unstable();
        Scope::of(&ids)
    }

    /// Read `text` and look into it, on a worker. The model is not touched.
    pub(super) fn assistant_ask(&mut self, text: &str) {
        let scope = self.assistant_scope();
        self.assistant_ask_in(text, scope);
    }

    fn assistant_ask_in(&mut self, text: &str, scope: Scope) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        if let Some(mut p) = self.assistant.pending.take() {
            p.job.cancel();
        }
        let selected = if let Scope::Selection(ids) = &scope { ids.len() } else { 0 };
        let summary = Summary { selected: selected > 0, ..Default::default() };
        let intent = RuleIntents.read(&text, &summary);
        self.assistant.unknown = intent == Intent::Unknown;
        if self.assistant.unknown {
            self.assistant.held = None;
            self.assistant.ticks.clear();
            return;
        }
        let (model, catalog, rig) = (self.workspace.model().clone(), self.catalog.clone(), self.rig.clone());
        let revision = self.workspace.revision();
        let for_worker = scope.clone();
        let job = jobs::spawn("assistant", move |ticket| {
            ticket.stage("Indexing the parts");
            let mut workspace = Workspace::new();
            workspace.load_model(&catalog, model);
            ticket.check().ok()?;
            let cancelled = || ticket.cancelled();
            let stage = |what: &'static str| ticket.stage(what);
            let ctx = Context { rig: Some(&rig), cancelled: Some(&cancelled), stage: Some(&stage), ..Default::default() };
            let report = assistant::assist(&workspace, &catalog, intent, &for_worker, &ctx);
            ticket.check().ok()?;
            ticket.stage("Checking every change");
            let verified = report.proposals.iter().map(|p| p.validate(&workspace, &catalog)).collect();
            Some(Outcome { report, verified })
        });
        self.assistant.pending = Some(Pending { scope, job, started: Instant::now(), revision, text, selected });
    }

    /// Take what a worker has brought, every frame.
    pub(super) fn poll_assistant(&mut self, ctx: &egui::Context) {
        if let Some(pending) = self.assistant.pending.as_mut() {
            match pending.job.poll() {
                Poll::Running => ctx.request_repaint_after(Duration::from_millis(30)),
                Poll::Gone => self.assistant.pending = None,
                Poll::Done(outcome) => {
                    let Some(p) = self.assistant.pending.take() else { return };
                    self.assistant.ticks = vec![Vec::new(); outcome.report.proposals.len()];
                    self.assistant.previewed = (!outcome.report.proposals.is_empty()).then_some(0);
                    self.assistant.applied.clear();
                    self.assistant.held = Some(Held { scope: p.scope, text: p.text, revision: p.revision, selected: p.selected, outcome });
                }
            }
        }
        // A request made again after an apply, once the model is as it is.
        if self.assistant.pending.is_none()
            && let Some((text, scope)) = self.assistant.again.take()
        {
            let applied = self.assistant.applied.clone();
            self.assistant_ask_in(&text, scope);
            self.assistant.applied = applied;
        }
        if self.assistant.toast.as_ref().is_some_and(|t| t.revision != self.workspace.revision() || Instant::now() > t.until) {
            self.assistant.toast = None;
        }
    }

    /// The window.
    pub(super) fn assistant_window(&mut self, ctx: &egui::Context) {
        self.poll_assistant(ctx);
        self.assistant_toast(ctx);
        if !self.assistant.open {
            return;
        }
        let looking_at = match self.assistant_scope() {
            Scope::Whole => t("the whole model").to_owned(),
            Scope::Selection(ids) => plural(ids.len(), "{n} selected part", "{n} selected parts"),
        };
        let busy = self.assistant.pending.as_ref().map(|p| Busy { stage: p.job.stage(), seconds: p.started.elapsed().as_secs_f32() });
        let result = self.assistant_result_view();
        let mut input = std::mem::take(&mut self.assistant.input);
        let mut ticks = std::mem::take(&mut self.assistant.ticks);
        let focus = std::mem::take(&mut self.assistant.focus);
        let mut open = true;
        let mut action = None;
        let screen = ctx.content_rect();
        // As tall as what is in it, up to the window; the list scrolls past that.
        let room = (screen.height() - 150.0).max(240.0);
        egui::Window::new(t("Assistant"))
            .id(egui::Id::unique("litor.assistant.window"))
            .open(&mut open)
            .collapsible(false)
            .auto_sized()
            .default_pos(egui::pos2((screen.right() - 420.0).max(screen.left()), screen.top() + 70.0))
            .show(ctx, |ui| {
                ui.set_width(380.0);
                egui::ScrollArea::vertical().max_height(room).auto_shrink([false, true]).show(ui, |ui| {
                    ui.set_width(364.0);
                    action = view::panel(
                        ui,
                        view::View { input: &mut input, looking_at, busy, result: result.as_ref(), ticks: &mut ticks, focus },
                    );
                });
            });
        self.assistant.input = input;
        self.assistant.ticks = ticks;
        match action {
            Some(Action::Ask) => {
                let text = self.assistant.input.clone();
                self.assistant_ask(&text);
            }
            Some(Action::Example(i)) => {
                let text = t(view::EXAMPLES[i]).to_owned();
                self.assistant.input = text.clone();
                self.assistant_ask(&text);
            }
            Some(Action::Cancel) => {
                if let Some(mut p) = self.assistant.pending.take() {
                    p.job.cancel();
                }
            }
            Some(Action::Preview(i)) => self.assistant.previewed = Some(i),
            Some(Action::Show(i)) => self.assistant_show(i),
            Some(Action::Apply(i)) => self.assistant_apply(i),
            Some(Action::Dismiss) => self.assistant_dismiss(),
            None => {}
        }
        if !open {
            self.assistant.open = false;
            self.assistant.previewed = None;
        }
    }

    fn assistant_dismiss(&mut self) {
        self.assistant.held = None;
        self.assistant.ticks.clear();
        self.assistant.previewed = None;
        self.assistant.unknown = false;
    }

    /// Select what a proposal is about, and look at it.
    fn assistant_show(&mut self, card: usize) {
        self.assistant.previewed = Some(card);
        let Some(held) = &self.assistant.held else { return };
        let Some(p) = held.outcome.report.proposals.get(card) else { return };
        let mut ids: Vec<PartInstanceId> = Vec::new();
        for c in &p.changes {
            match c {
                Change::Add { joins, .. } => ids.extend(joins),
                other => ids.extend(other.target()),
            }
        }
        ids.retain(|id| self.workspace.model().get(*id).is_some());
        ids.sort_unstable();
        ids.dedup();
        if ids.is_empty() {
            return;
        }
        self.selection.clear();
        self.selection.extend(ids);
        self.run(Command::FrameSelection);
    }

    /// Apply the ticked items of one proposal: one edit.
    fn assistant_apply(&mut self, card: usize) {
        let Some(held) = &self.assistant.held else { return };
        let Some(proposal) = held.outcome.report.proposals.get(card).cloned() else { return };
        let ticks = self.assistant.ticks.get(card).cloned().unwrap_or_default();
        let (text, scope) = (held.text.clone(), held.scope.clone());
        match proposal.apply(&mut self.workspace, &self.catalog, &ticks) {
            Ok(done) => {
                self.selection.clear();
                self.selection.extend(done.touched.iter().copied());
                let title = self.proposal_title(&proposal);
                self.status = tf("Applied: {title}", &[("title", &title)]);
                self.assistant.applied.push(proposal.id.clone());
                self.assistant.toast = Some(Toast {
                    text: tf("Applied: {title}", &[("title", &title)]),
                    revision: self.workspace.revision(),
                    until: Instant::now() + TOAST,
                });
                // The list was worked out for the model before; look again.
                self.assistant.again = Some((text, scope));
            }
            Err(Refused::Nothing) => self.status = t("Nothing is ticked.").into(),
            Err(Refused::NotVerified { note, .. }) => {
                self.status = tf("Not applied: {why}. Ask again for a fresh list.", &[("why", &self.note_text(&note))]);
            }
            Err(Refused::Conflict { .. }) => {
                self.status = t("Not applied: two of the ticked changes get in each other's way. Untick one.").into();
            }
        }
    }

    // -- the toast ---------------------------------------------------------------

    fn assistant_toast(&mut self, ctx: &egui::Context) {
        let Some(toast) = &self.assistant.toast else { return };
        let mut undo = false;
        let mut close = false;
        let screen = ctx.content_rect();
        egui::Area::new(egui::Id::unique("litor.assistant.toast"))
            .order(egui::Order::Foreground)
            .fixed_pos(egui::pos2(screen.center().x - 190.0, screen.bottom() - 84.0))
            .show(ctx, |ui| {
                crate::theme::bare_frame(crate::theme::raised())
                    .stroke(egui::Stroke::new(1.0, crate::theme::hairline_colour()))
                    .corner_radius(crate::theme::radius::CARD)
                    .inner_margin(crate::theme::space::MD)
                    .show(ui, |ui| {
                        ui.set_width(380.0);
                        ui.horizontal(|ui| {
                            ui.add(egui::Label::new(egui::RichText::new(&toast.text).size(crate::theme::text::BODY).color(crate::theme::ink())).wrap());
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if crate::ui::kit::button(ui, t("Undo")).clicked() {
                                    undo = true;
                                }
                                if crate::ui::kit::button(ui, t("Close")).clicked() {
                                    close = true;
                                }
                            });
                        });
                    });
            });
        ctx.request_repaint_after(Duration::from_millis(500));
        if undo {
            self.assistant.toast = None;
            self.run(Command::Undo);
            // What was applied is as it was: the list reads as it did.
            self.assistant.applied.clear();
            if let Some(h) = &self.assistant.held {
                self.assistant.again = Some((h.text.clone(), h.scope.clone()));
            }
        } else if close {
            self.assistant.toast = None;
        }
    }

    // -- the preview -----------------------------------------------------------

    /// What the proposal being looked at would change, as ghosts: new parts
    /// as they would stand, a part that goes in red, a part that changes
    /// marked. Nothing is in the model.
    pub(super) fn assistant_ghosts(&self) -> Vec<(PartId, Instance)> {
        let mut out = Vec::new();
        if !self.assistant.open || self.tab != Tab::Build {
            return out;
        }
        let (Some(held), Some(card)) = (&self.assistant.held, self.assistant.previewed) else { return out };
        let (Some(proposal), Some(verified)) = (held.outcome.report.proposals.get(card), held.outcome.verified.get(card)) else { return out };
        let ticks = self.assistant.ticks.get(card).cloned().unwrap_or_default();
        let model = self.workspace.model();
        let ghost = |inst: &PartInstance, flags: u32| {
            let mut colour = self.catalog.color(inst.color).linear();
            colour[3] = self.settings.viewport.ghost_opacity.max(0.5);
            (inst.part, Instance::new(inst.model_matrix(self.catalog.size(inst.part).extent()), colour, flags))
        };
        for (i, change) in proposal.changes.iter().enumerate() {
            if !ticks.get(i).copied().unwrap_or(false) || !verified.items.get(i).is_some_and(|r| r.applicable()) {
                continue;
            }
            match change {
                Change::Add { part, colour, at, .. } => {
                    if let Some(p) = self.catalog.find_redirecting(part) {
                        let mut inst = assistant::seat::probe(p, *at);
                        inst.color = *colour;
                        out.push(ghost(&inst, 0));
                    }
                }
                Change::Replace { target, part, colour } => {
                    if let (Some(old), Some(p)) = (model.get(*target), self.catalog.find_redirecting(part)) {
                        out.push(ghost(old, FLAG_INVALID));
                        out.push(ghost(&PartInstance { part: p, color: colour.unwrap_or(old.color), ..old.clone() }, FLAG_NEW));
                    }
                }
                Change::Recolour { target, colour } => {
                    if let Some(old) = model.get(*target) {
                        out.push(ghost(&PartInstance { color: *colour, ..old.clone() }, FLAG_NEW));
                    }
                }
                Change::Remove { target } => {
                    if let Some(old) = model.get(*target) {
                        out.push(ghost(old, FLAG_INVALID));
                    }
                }
                Change::Move { target, to } => {
                    if let Some(old) = model.get(*target) {
                        out.push(ghost(old, FLAG_INVALID));
                        out.push(ghost(&PartInstance { placement: *to, ..old.clone() }, FLAG_NEW));
                    }
                }
            }
        }
        out
    }

    // -- turning what was found into words -------------------------------------------

    fn assistant_part_name(&self, part: PartId) -> String {
        format!("{} {}", self.catalog.designation(part), self.catalog.description(part))
    }

    fn part_named(&self, designation: &str) -> String {
        self.catalog.find_redirecting(designation).map_or_else(|| designation.to_owned(), |p| self.assistant_part_name(p))
    }

    fn instance_name(&self, id: PartInstanceId) -> String {
        self.workspace.model().get(id).map_or_else(|| t("A part").to_owned(), |i| self.assistant_part_name(i.part))
    }

    fn colour_name(&self, code: u16) -> String {
        self.catalog.color_name(code).to_owned()
    }

    fn note_text(&self, note: &Note) -> String {
        match note {
            Note::PartFound => t("The part is in the library").into(),
            Note::UnknownPart(p) => tf("The library has no part {part}", &[("part", p)]),
            Note::ColourFound => t("The colour exists").into(),
            Note::UnknownColour(c) => tf("Colour {code} is not one the library knows", &[("code", c)]),
            Note::NotMadeIn(c) => tf("The part is not made in colour {code}", &[("code", c)]),
            Note::TargetFound => t("The part is there and not locked").into(),
            Note::NoTarget => t("The part is no longer in the model").into(),
            Note::Locked => t("The part is locked").into(),
            Note::Seated { connectors, parts } => tf("Seats {c} connectors on {p} parts", &[("c", connectors), ("p", parts)]),
            Note::NotSeated => t("It would not be joined to anything").into(),
            Note::MissingJoin(id) => tf("It does not seat on {part}, as the proposal says", &[("part", &self.instance_name(*id))]),
            Note::NoStep => t("There is no such step").into(),
            Note::Clear => t("It runs into nothing").into(),
            Note::Collides { parts } => tf("It runs into {n} parts", &[("n", parts)]),
            Note::Kept { kept, used } => tf("It keeps every connector in use ({kept} of {used})", &[("kept", kept), ("used", used)]),
            Note::Loses { kept, used } => tf("It keeps only {kept} of the {used} connectors in use", &[("kept", kept), ("used", used)]),
            Note::Strands { parts } => tf("{n} parts would be left held by nothing", &[("n", parts)]),
            Note::StepsQuiet => t("The build order is unchanged").into(),
            Note::UnheldAtStep { step } => tf("Nothing built by step {step} holds it", &[("step", step)]),
            Note::StrandedFromStep { parts, step } => tf("{n} parts would be held by nothing from step {step}", &[("n", parts), ("step", step)]),
            Note::Conflict => t("It gets in the way of another change").into(),
        }
    }

    fn change_text(&self, change: &Change) -> String {
        match change {
            Change::Add { part, .. } => tf("Add {part}", &[("part", &self.part_named(part))]),
            Change::Replace { target, part, .. } => {
                tf("Replace {old} with {new}", &[("old", &self.instance_name(*target)), ("new", &self.part_named(part))])
            }
            Change::Recolour { target, colour } => {
                tf("Colour {part} {colour}", &[("part", &self.instance_name(*target)), ("colour", &self.colour_name(*colour))])
            }
            Change::Remove { target } => tf("Remove {part}", &[("part", &self.instance_name(*target))]),
            Change::Move { target, .. } => tf("Move {part} to where it seats", &[("part", &self.instance_name(*target))]),
        }
    }

    fn weak_sentence(kind: WeakKind) -> &'static str {
        match kind {
            WeakKind::Contact => t("This part only rests on other parts: no connector is seated, so nothing but gravity holds it."),
            WeakKind::SingleAttachment => t("Parts hang from the rest of the model by one connector."),
            WeakKind::FewConnections => t("Parts hang from the rest of the model by only a few connectors."),
            WeakKind::Cantilever => t("Several parts stick out a long way from a join of one or two connectors."),
            WeakKind::HighJointLoad => t("A joint carries a heavy load for what it is."),
            WeakKind::OffBalance => t("The centre of mass is outside the support."),
            WeakKind::Swing => t("Two parts are joined by a single pin, so they can swing about it."),
            WeakKind::StudsOnly => t("Two groups of parts are joined to each other only by one or two studs."),
        }
    }

    fn proposal_title(&self, p: &Proposal) -> String {
        let first_part = |designation: &str| self.part_named(designation);
        match (&p.topic, p.changes.first()) {
            (Some(Topic::Reinforce { how: Fix::Bridge, .. }), Some(Change::Add { part, .. })) => {
                tf("Add {part} across the join", &[("part", &first_part(part))])
            }
            (Some(Topic::Reinforce { how: Fix::SecondPin, .. }), Some(Change::Add { part, .. })) => {
                tf("Add {part} in the next hole", &[("part", &first_part(part))])
            }
            (Some(Topic::Reinforce { how: Fix::FrictionPin, .. }), Some(Change::Replace { part, .. })) => {
                tf("Use {part} for the pin", &[("part", &first_part(part))])
            }
            (Some(Topic::Reinforce { how: Fix::Longer, .. }), Some(Change::Replace { part, .. })) => {
                tf("Use {part} where it is", &[("part", &first_part(part))])
            }
            (Some(Topic::Simplify { from, to, parts }), _) | (Some(Topic::Common { from, to, parts }), _) => {
                tf("Use {to} for {n} x {from}", &[("to", to), ("n", parts), ("from", from)])
            }
            (Some(Topic::Colours { parts }), _) => plural(*parts, "Give {n} part a colour the library knows", "Give {n} parts a colour the library knows"),
            (Some(Topic::Loose { parts }), _) => plural(*parts, "Seat {n} loose part", "Seat {n} loose parts"),
            (Some(Topic::Duplicates { parts }), _) => plural(*parts, "Remove {n} part placed twice", "Remove {n} parts placed twice"),
            _ => p.title.clone(),
        }
    }

    fn proposal_reason(&self, p: &Proposal) -> String {
        match &p.topic {
            Some(Topic::Reinforce { weak, how }) => {
                let how = match how {
                    Fix::Bridge => t("A part over free connectors on both sides gives the two sides a second path."),
                    Fix::SecondPin => t("A free hole in each part lines up beside the pin. A second pin there stops the swing about the first."),
                    Fix::FrictionPin => t("A pin with friction ridges grips its holes. The joint will no longer turn freely."),
                    Fix::Longer => t("A longer part that keeps every connector reaches more of what it hangs on."),
                };
                format!("{} {how}", Self::weak_sentence(*weak))
            }
            Some(Topic::Simplify { from, to, parts }) => tf(
                "The model has only {n} of {from}. {to} keeps every connector and fills the same space: one kind of part fewer to find.",
                &[("n", parts), ("from", &self.part_named(from)), ("to", &self.part_named(to))],
            ),
            Some(Topic::Common { from, to, .. }) => tf(
                "{to} keeps every connector of {from} and fills the same space. The library lists more variants and colours for it, which stands in for cost: no prices are used.",
                &[("from", &self.part_named(from)), ("to", &self.part_named(to))],
            ),
            Some(Topic::Colours { .. }) => t("These parts are in a colour code the library has no entry for. Each takes the colour most of the parts it is joined to have, or a light grey.").into(),
            Some(Topic::Loose { .. }) => t("These parts sit a small step from the parts they would join. Moving them there seats their connectors.").into(),
            Some(Topic::Duplicates { .. }) => t("These parts sit exactly where an identical part already is. Taking one of each pair away changes nothing you can see.").into(),
            None => p.reason.clone(),
        }
    }

    fn figures_of(&self, p: &Proposal) -> Vec<String> {
        let Some(e) = &p.estimate else { return Vec::new() };
        let mut out = vec![
            tf("Connectors across the join: {a} to {b}", &[("a", &e.connectors.0), ("b", &e.connectors.1)]),
            tf(
                "Estimated to hold: {a} to {b} N·mm",
                &[("a", &format!("{:.0}", e.holds_nmm.0)), ("b", &format!("{:.0}", e.holds_nmm.1))],
            ),
        ];
        if e.moment_nmm > 0.0 {
            out.push(tf(
                "Load on it: {m} N·mm ({g} g, {n} parts, {l} mm out)",
                &[("m", &format!("{:.1}", e.moment_nmm)), ("g", &format!("{:.1}", e.hanging_g)), ("n", &e.hanging_parts), ("l", &format!("{:.0}", e.lever_mm))],
            ));
        }
        out
    }

    fn risk_text(&self, p: &Proposal, ticks: &[bool]) -> String {
        let i = p.impact(&self.workspace, &self.catalog, ticks);
        let mut parts: Vec<String> = Vec::new();
        let mut add = |n: usize, one: &'static str, many: &'static str| {
            if n > 0 {
                parts.push(plural(n, one, many));
            }
        };
        add(i.added, "adds {n} part", "adds {n} parts");
        add(i.removed, "removes {n} part", "removes {n} parts");
        add(i.replaced, "replaces {n} part", "replaces {n} parts");
        add(i.recoloured, "recolours {n} part", "recolours {n} parts");
        add(i.moved, "moves {n} part", "moves {n} parts");
        if i.changes() == 0 {
            return t("Nothing ticked: nothing would change.").into();
        }
        let steps = plural(i.steps.len(), "{n} step touched", "{n} steps touched");
        let kinds = if i.kinds.0 != i.kinds.1 { tf("Part kinds {a} to {b}", &[("a", &i.kinds.0), ("b", &i.kinds.1)]) } else { String::new() };
        let mut line = format!("{} · {steps}", parts.join(" · "));
        if !kinds.is_empty() {
            line = format!("{line} · {kinds}");
        }
        format!("{line} · {}", t("cost unchanged (no prices yet)"))
    }

    fn spot_text(&self, s: &WeakSpot) -> String {
        let model = self.workspace.model();
        let name = |id: PartInstanceId| model.get(id).map_or_else(|| t("A part").to_owned(), |i| self.assistant_part_name(i.part));
        let head = match (s.kind, s.join) {
            (WeakKind::OffBalance, _) => t("The whole model").to_owned(),
            (WeakKind::Contact, _) => s.hanging.first().map_or_else(|| t("A part").to_owned(), |id| name(*id)),
            (_, Some((a, b))) => tf("{a} and {b}", &[("a", &name(a)), ("b", &name(b))]),
            _ => t("A part").to_owned(),
        };
        let says = match s.kind {
            WeakKind::OffBalance => tf("The centre of mass is {mm} mm outside the support.", &[("mm", &format!("{:.0}", -s.margin_mm.unwrap_or(0.0)))]),
            WeakKind::Contact => t("Only rests on other parts: no connector is seated.").into(),
            _ => tf(
                "{n} connectors hold it, estimated at {h} N·mm, against a load of {m} N·mm.",
                &[("n", &s.connectors), ("h", &format!("{:.0}", s.holds_nmm)), ("m", &format!("{:.1}", s.moment_nmm))],
            ),
        };
        format!("{head}: {says}")
    }

    fn remark_text(&self, r: &Remark) -> (String, bool) {
        match r {
            Remark::NothingSelected => (t("Nothing is selected, so the whole model is used.").into(), false),
            Remark::NothingFound => (String::new(), false),
            Remark::Collisions(n) => (tf("{n} pairs of parts overlap. That needs your judgement; nothing here can untangle it.", &[("n", n)]), true),
            Remark::NoRemedy { spots } => (tf("{n} weak spots have no reinforcement that fits.", &[("n", spots)]), false),
            Remark::Stopped => (t("Stopped early: this is what was found so far.").into(), true),
            Remark::TimedOut => (t("I stopped looking after a moment, so there may be more. Ask again, or select fewer parts.").into(), false),
            Remark::OffBalance { margin_mm } => (
                tf("The centre of mass is {mm} mm outside the support. Adding parts will not fix that: widen the base or move weight.", &[("mm", &format!("{:.0}", -margin_mm))]),
                true,
            ),
        }
    }

    fn heard_text(intent: Intent, selected: usize) -> String {
        let what = match intent {
            Intent::Sturdier(Target::Selection) if selected > 0 => t("Looking for weak spots in the selection and what would strengthen them"),
            Intent::Sturdier(_) => t("Looking for weak spots in the whole model and what would strengthen them"),
            Intent::FewerPartTypes => t("Using fewer kinds of part"),
            Intent::UseCommonParts => t("Preferring common parts"),
            Intent::FixProblems => t("Fixing problems"),
            Intent::Explain(_) if selected > 0 => t("Explaining the selection"),
            Intent::Explain(_) => t("Explaining the model"),
            Intent::Unknown => return t("I did not understand that. Try one of the examples.").into(),
        };
        tf("Understood as: {what}", &[("what", &what)])
    }

    fn explain_view(&self, e: &assistant::Explanation) -> ExplainView {
        let mut lines = Vec::new();
        if e.resting {
            lines.push(t("Joined to nothing: it only rests where it is.").into());
        } else {
            lines.push(plural(e.neighbours, "Joined to {n} part.", "Joined to {n} parts."));
        }
        if !e.kinds.is_empty() {
            let kinds: Vec<String> = e.kinds.iter().map(|(k, n)| format!("{n} {k}")).collect();
            lines.push(tf("Connectors seated: {list}", &[("list", &kinds.join(", "))]));
        }
        for w in &e.weak {
            lines.push(Self::weak_sentence(*w).to_owned());
        }
        ExplainView { title: format!("{} {}", e.designation, e.description), lines }
    }

    /// What is on screen, in the interface's language.
    fn assistant_result_view(&self) -> Option<ResultView> {
        if self.assistant.unknown {
            return Some(ResultView { heard: Self::heard_text(Intent::Unknown, 0), ..Default::default() });
        }
        let held = self.assistant.held.as_ref()?;
        let report = &held.outcome.report;
        let mut remarks: Vec<(String, bool)> = Vec::new();
        if held.revision != self.workspace.revision() && self.assistant.again.is_none() && self.assistant.pending.is_none() {
            remarks.push((t("The model has changed since this was worked out. Ask again for a fresh list; nothing is applied unless it still checks out.").into(), true));
        }
        for r in &report.remarks {
            let (text, warn) = self.remark_text(r);
            if !text.is_empty() {
                remarks.push((text, warn));
            }
        }
        let cards: Vec<CardView> = report
            .proposals
            .iter()
            .zip(&held.outcome.verified)
            .enumerate()
            .map(|(n, (p, v))| {
                let items = p
                    .changes
                    .iter()
                    .zip(&v.items)
                    .map(|(c, r)| ItemView {
                        text: self.change_text(c),
                        applicable: r.applicable(),
                        why_not: r.failure().map(|f| self.note_text(&f.note)),
                        warnings: r.warnings().map(|w| self.note_text(&w.note)).collect(),
                        checks: r
                            .checks
                            .iter()
                            .map(|k| {
                                let mark = match k.status {
                                    Status::Pass => "+",
                                    Status::Warn => "!",
                                    Status::Fail => "x",
                                };
                                format!("{mark} {}", self.note_text(&k.note))
                            })
                            .collect(),
                    })
                    .collect();
                let ticks = self.assistant.ticks.get(n).cloned().unwrap_or_else(|| vec![true; p.changes.len()]);
                CardView {
                    key: p.id.clone(),
                    title: self.proposal_title(p),
                    reason: self.proposal_reason(p),
                    figures: self.figures_of(p),
                    items,
                    risk: self.risk_text(p, &ticks),
                    origin: (p.origin == assistant::Origin::External).then(|| t("Suggested by a language model; checked here like any other").into()),
                    previewed: self.assistant.previewed == Some(n),
                    applied: self.assistant.applied.contains(&p.id),
                }
            })
            .collect();
        let empty = if cards.is_empty() && report.explanations.is_empty() {
            Some(match report.intent {
                Intent::Sturdier(_) if report.spots_total == 0 => t("No weak spots found with these checks").to_owned(),
                Intent::Sturdier(_) => plural(
                    report.spots_total,
                    "{n} weak spot found, but no part that would fit and strengthen it. It is listed below.",
                    "{n} weak spots found, but no part that would fit and strengthen them. They are listed below.",
                ),
                _ => t("Nothing to suggest with these checks").to_owned(),
            })
        } else {
            None
        };
        let looked = tf(
            "Looked at {parts} parts in {ms} ms. The checks are connections, estimated holding strength, weight and balance.",
            &[("parts", &report.parts), ("ms", &report.took.as_millis())],
        );
        Some(ResultView {
            heard: Self::heard_text(report.intent, held.selected),
            cards,
            explanations: report.explanations.iter().map(|e| self.explain_view(e)).collect(),
            spots: report.spots.iter().take(8).map(|s| SpotView { text: self.spot_text(s) }).collect(),
            remarks,
            empty,
            looked,
        })
    }
}

#[doc(hidden)]
impl LitorApp {
    /// For the tests: type a request into the field.
    pub fn headless_assistant_type(&mut self, text: &str) {
        self.open_assistant();
        self.assistant.input = text.to_owned();
    }

    /// For the tests: how many proposals are on screen, and whether a
    /// search is running.
    pub fn headless_assistant(&self) -> (usize, bool) {
        let cards = self.assistant.held.as_ref().map_or(0, |h| h.outcome.report.proposals.len());
        (cards, self.assistant.pending.is_some())
    }

    /// For the tests: which proposal is being previewed, and its ghosts.
    pub fn headless_assistant_ghosts(&self) -> usize {
        self.assistant_ghosts().len()
    }

    /// For the tests: every part and its colour code.
    pub fn headless_part_colours(&self) -> Vec<(PartInstanceId, u16)> {
        self.workspace.model().iter().map(|i| (i.id, i.color)).collect()
    }

    /// For the tests: how many undo steps the model has behind it.
    pub fn headless_history_depth(&self) -> usize {
        self.workspace.history().depth()
    }
}
