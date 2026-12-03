//! The Assistant — the app side of `ui::assistant`.
//!
//! A request is read by the rules in `litor_build::assistant` (no network,
//! no key), looked into on a worker with a copy of the model, and comes back
//! as proposals the engines have already checked. What is on screen is a
//! suggestion: **nothing changes the model before Apply selected**, and
//! Apply selected is one edit, so one Undo.
//!
//! Online AI may take two parts, each only after the person has seen exactly
//! what would be sent and pressed Send, and only with Online AI on, the
//! Assistant allowed, a key and room under the day's cap (`assistant_ai`):
//! reading the sentence as one of the closed intents (the seam is
//! `litor_build::assistant::IntentSource`), and a few sentences about a
//! suggestion, shown beside the local reason and never in place of it. In
//! every other case the rules here read the request, as they always did, and
//! a line says briefly why the AI was not used. Whatever was asked, every
//! proposal is the local engine's and goes through the same checks.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use litor_ai::{AiError, Feature, KeyStatus};
use litor_build::Workspace;
use litor_build::assistant::plan::Remark;
use litor_build::assistant::proposal::{Change, Fix, Look, Note, Refused, Saving, Status, Topic};
use litor_build::assistant::savings;
use litor_build::assistant::{self, Context, Intent, IntentSource, Proposal, Report, RuleIntents, Scope, Summary, Target, Verified, WeakKind, WeakSpot};
use litor_model::{PartId, PartInstance, PartInstanceId};
use litor_render::{FLAG_INVALID, FLAG_NEW, Instance};

use super::assistant_ai::{self, AiRead, Approved, GeminiIntents};
use super::command::Command;
use super::{LitorApp, Tab};
use crate::i18n::{plural, t, tf};
use crate::jobs::{self, Job, Poll};
use crate::ui::assistant::{self as view, Action, AiCard, Busy, CardView, Consent, CostView, ExplainView, ItemView, ResultView, SendAction, SendView, SpotView};

/// How long the Undo toast stays.
const TOAST: Duration = Duration::from_secs(12);

/// What a worker brings back.
struct Outcome {
    report: Report,
    verified: Vec<Verified>,
    /// How the AI took part in reading the request, or why it did not.
    ai: AiRead,
}

/// How a request is read.
enum How {
    /// By the local rules; the AI was not used, for this reason.
    Rules(AiRead),
    /// As it was read before: the answer is worked out again after a change.
    Fixed(Intent, AiRead),
    /// By Gemini, from what the person approved; the rules where it fails.
    Gemini { approved: Approved, summary: Summary },
}

/// What would be sent is being worked out, for the person to see.
struct Preparing {
    text: String,
    scope: Scope,
    job: Job<Summary>,
    started: Instant,
}

/// What a preview is for.
enum SendWhat {
    /// Reading `text` in `scope`.
    Intent { text: String, scope: Scope, summary: Summary },
    /// Writing a few sentences about a proposal, by its id.
    Explain { id: String },
}

/// What the person is looking at before anything leaves: the exact text.
struct SendPreview {
    what: SendWhat,
    payload: String,
}

/// An explanation being written.
struct Explaining {
    id: String,
    payload: String,
    job: Job<Result<String, AiError>>,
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
    /// What a cost search found beside its proposals, when it is one.
    cost: Option<CostFacts>,
}

/// What the cost search brings back.
struct CostScan {
    found: savings::Found,
    verified: Vec<Verified>,
    currency: String,
    parts: usize,
    took: Duration,
}

impl CostScan {
    fn empty() -> Self {
        Self { found: Default::default(), verified: Vec::new(), currency: String::new(), parts: 0, took: Duration::ZERO }
    }
}

/// What the cost search says beside its proposals.
struct CostFacts {
    currency: String,
    lines: usize,
    priced_lines: usize,
    looked_at: usize,
    /// Stand-ins no price could be had for: not offered.
    unpriced: usize,
    colours: bool,
    timed_out: bool,
}

enum CostPhase {
    /// Working out the proposals from the prices there are.
    Scanning(Job<CostScan>),
    /// It would like more prices, and waits to be told it may ask.
    Consent(CostScan),
    /// Asking BrickLink; it goes on when the batch is over.
    Fetching(CostScan),
}

/// A cost search under way.
struct CostRun {
    scope: Scope,
    colours: bool,
    /// The person has said yes or no to asking for more prices: the next
    /// answer is the last.
    decided: bool,
    started: Instant,
    phase: CostPhase,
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
    /// A request to run again once the model has changed under it, as it
    /// was read.
    again: Option<(String, Scope, Intent, AiRead)>,
    preparing: Option<Preparing>,
    /// The AI could be asked to explain the answer on screen: it was allowed
    /// and a key was there when the answer arrived.
    explainable: bool,
    send: Option<SendPreview>,
    explaining: Option<Explaining>,
    /// What the AI wrote about a proposal, by its id, with the text it was
    /// written from: it is shown only while the proposal still reads so.
    explained: HashMap<String, (String, Result<String, AiError>)>,
    /// Looking for cheaper parts, and whether to include other colours.
    cost: Option<CostRun>,
    cost_colours: bool,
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

    /// Whether the AI may be asked about this request at all: the checks
    /// that need no preview and send nothing. The key is only looked for,
    /// not read from the keychain.
    fn assistant_ai_route(&self) -> Result<(), AiError> {
        self.ai.gate.allowed(Feature::Assistant)?;
        if matches!(self.ai.gate.keys().status(), KeyStatus::Missing) {
            return Err(AiError::NoKey);
        }
        Ok(())
    }

    fn assistant_cancel_all(&mut self) {
        if let Some(mut p) = self.assistant.pending.take() {
            p.job.cancel();
        }
        if let Some(mut p) = self.assistant.preparing.take() {
            p.job.cancel();
        }
        if let Some(run) = self.assistant.cost.take() {
            match run.phase {
                CostPhase::Scanning(mut job) => job.cancel(),
                CostPhase::Fetching(_) => self.bricklink.cancel_prices(),
                CostPhase::Consent(_) => {}
            }
        }
        self.assistant.send = None;
    }

    fn assistant_ask_in(&mut self, text: &str, scope: Scope) {
        let text = text.trim().to_owned();
        if text.is_empty() {
            return;
        }
        self.assistant_cancel_all();
        match self.assistant_ai_route() {
            // The AI is not used; the rules read it, and a line says why.
            Err(error) => self.assistant_run(text, scope, How::Rules(AiRead::failed(error))),
            // The AI may be asked: first, what would be sent is worked out
            // and shown. Nothing leaves before the person presses Send.
            Ok(()) => {
                let (model, catalog) = (self.workspace.model().clone(), self.catalog.clone());
                let for_worker = scope.clone();
                let job = jobs::spawn("assistant-summary", move |ticket| {
                    ticket.stage("Getting what would be sent ready");
                    let mut workspace = Workspace::new();
                    workspace.load_model(&catalog, model);
                    ticket.check().ok()?;
                    Some(Summary::of(&workspace, &catalog, &for_worker))
                });
                self.assistant.preparing = Some(Preparing { text, scope, job, started: Instant::now() });
            }
        }
    }

    /// Read `text` as `how` and look into it, on a worker. The model is not
    /// touched.
    fn assistant_run(&mut self, text: String, scope: Scope, how: How) {
        self.assistant_cancel_all();
        let selected = if let Scope::Selection(ids) = &scope { ids.len() } else { 0 };
        let (model, catalog, rig) = (self.workspace.model().clone(), self.catalog.clone(), self.rig.clone());
        let revision = self.workspace.revision();
        let for_worker = scope.clone();
        let (for_text, gate) = (text.clone(), self.ai.gate.clone());
        let job = jobs::spawn("assistant", move |ticket| {
            // Who reads the request: the rules at once, or Gemini from what
            // the person approved (which falls back to the rules).
            let (intent, ai) = match how {
                How::Rules(ai) => (RuleIntents.read(&for_text, &Summary { selected: selected > 0, ..Default::default() }), ai),
                How::Fixed(intent, ai) => (intent, ai),
                How::Gemini { approved, summary } => {
                    ticket.stage("Asking the AI what you meant");
                    let source = GeminiIntents::new(gate, approved);
                    let intent = source.read(&for_text, &summary);
                    (intent, source.outcome())
                }
            };
            ticket.check().ok()?;
            ticket.stage("Indexing the parts");
            let mut workspace = Workspace::new();
            if intent != Intent::Unknown {
                workspace.load_model(&catalog, model);
            }
            ticket.check().ok()?;
            let cancelled = || ticket.cancelled();
            let stage = |what: &'static str| ticket.stage(what);
            let ctx = Context { rig: Some(&rig), cancelled: Some(&cancelled), stage: Some(&stage), ..Default::default() };
            let report = assistant::assist(&workspace, &catalog, intent, &for_worker, &ctx);
            ticket.check().ok()?;
            ticket.stage("Checking every change");
            let verified = report.proposals.iter().map(|p| p.validate(&workspace, &catalog)).collect();
            Some(Outcome { report, verified, ai })
        });
        self.assistant.pending = Some(Pending { scope, job, started: Instant::now(), revision, text, selected });
    }

    /// Take what a worker has brought, every frame.
    pub(super) fn poll_assistant(&mut self, ctx: &egui::Context) {
        if let Some(prep) = self.assistant.preparing.as_mut() {
            match prep.job.poll() {
                Poll::Running => ctx.request_repaint_after(Duration::from_millis(30)),
                Poll::Gone => self.assistant.preparing = None,
                Poll::Done(summary) => {
                    if let Some(p) = self.assistant.preparing.take() {
                        let payload = Approved::intent_text(&p.text, &summary);
                        self.assistant.send = Some(SendPreview { what: SendWhat::Intent { text: p.text, scope: p.scope, summary }, payload });
                    }
                }
            }
        }
        if let Some(pending) = self.assistant.pending.as_mut() {
            match pending.job.poll() {
                Poll::Running => ctx.request_repaint_after(Duration::from_millis(30)),
                Poll::Gone => self.assistant.pending = None,
                Poll::Done(outcome) => {
                    let Some(p) = self.assistant.pending.take() else { return };
                    self.assistant.ticks = vec![Vec::new(); outcome.report.proposals.len()];
                    self.assistant.previewed = (!outcome.report.proposals.is_empty()).then_some(0);
                    self.assistant.applied.clear();
                    self.assistant.explainable = self.assistant_ai_route().is_ok();
                    self.assistant.held = Some(Held { scope: p.scope, text: p.text, revision: p.revision, selected: p.selected, outcome, cost: None });
                }
            }
        }
        self.poll_cost(ctx);
        if let Some(ex) = self.assistant.explaining.as_mut() {
            match ex.job.poll() {
                Poll::Running => ctx.request_repaint_after(Duration::from_millis(30)),
                Poll::Gone => self.assistant.explaining = None,
                Poll::Done(result) => {
                    if let Some(ex) = self.assistant.explaining.take() {
                        self.ai.page_stale();
                        self.assistant.explained.insert(ex.id, (ex.payload, result));
                    }
                }
            }
        }
        // A request made again after an apply, once the model is as it is.
        if self.assistant.pending.is_none()
            && self.assistant.preparing.is_none()
            && let Some((text, scope, intent, ai)) = self.assistant.again.take()
        {
            let applied = self.assistant.applied.clone();
            self.assistant_run(text, scope, How::Fixed(intent, ai));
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
        self.assistant_send_dialog(ctx);
        if !self.assistant.open {
            return;
        }
        let looking_at = match self.assistant_scope() {
            Scope::Whole => t("the whole model").to_owned(),
            Scope::Selection(ids) => plural(ids.len(), "{n} selected part", "{n} selected parts"),
        };
        let busy = self
            .assistant
            .pending
            .as_ref()
            .map(|p| Busy { stage: p.job.stage(), seconds: p.started.elapsed().as_secs_f32() })
            .or_else(|| self.assistant.preparing.as_ref().map(|p| Busy { stage: p.job.stage(), seconds: p.started.elapsed().as_secs_f32() }))
            .or_else(|| {
                self.assistant.cost.as_ref().and_then(|c| match &c.phase {
                    CostPhase::Scanning(job) => Some(Busy { stage: job.stage(), seconds: c.started.elapsed().as_secs_f32() }),
                    _ => None,
                })
            })
            .or_else(|| {
                // Waiting for Google, with the window to look at meanwhile.
                self.assistant.explaining.as_ref().map(|_| Busy { stage: "Waiting for Google Gemini", seconds: 1.0 })
            });
        let result = self.assistant_result_view();
        let mut cost_view = self.assistant_cost_view();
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
                        view::View { input: &mut input, looking_at, busy, result: result.as_ref(), ticks: &mut ticks, focus, cost: &mut cost_view },
                    );
                });
            });
        self.assistant.input = input;
        self.assistant.ticks = ticks;
        self.assistant.cost_colours = cost_view.colours;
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
                self.assistant_cancel_all();
                if let Some(mut e) = self.assistant.explaining.take() {
                    e.job.cancel();
                }
            }
            Some(Action::Explain(i)) => self.assistant_explain_preview(i),
            Some(Action::Preview(i)) => self.assistant.previewed = Some(i),
            Some(Action::Show(i)) => self.assistant_show(i),
            Some(Action::Apply(i)) => self.assistant_apply(i),
            Some(Action::Dismiss) => self.assistant_dismiss(),
            Some(Action::FindCheaper) => self.assistant_find_cheaper(),
            Some(Action::GetCostPrices) => self.assistant_cost_get_prices(),
            Some(Action::SkipCostPrices) => self.assistant_cost_skip(),
            None => {}
        }
        if !open {
            self.assistant.open = false;
            self.assistant.previewed = None;
        }
    }


    // -- cheaper parts ---------------------------------------------------------------

    /// Look at the priced lines of the parts list for parts that cost less.
    /// Uses the prices already kept; asks for more only when told to.
    pub(super) fn assistant_find_cheaper(&mut self) {
        if self.loading.is_some() || self.workspace.model().is_empty() {
            return;
        }
        self.assistant_cancel_all();
        self.assistant.held = None;
        self.assistant.ticks.clear();
        self.assistant.previewed = None;
        self.assistant.explained.clear();
        let (scope, colours) = (self.assistant_scope(), self.assistant.cost_colours);
        self.cost_scan(scope, colours, false);
    }

    /// Work the proposals out, on a worker, from the prices kept now.
    fn cost_scan(&mut self, scope: Scope, colours: bool, decided: bool) {
        let (model, catalog) = (self.workspace.model().clone(), self.catalog.clone());
        let currency = self.price_currency();
        let table = self.bricklink.price_table(&currency);
        let for_worker = scope.clone();
        let job = jobs::spawn("assistant-cost", move |ticket| {
            let started = Instant::now();
            ticket.stage("Looking at the prices");
            let mut workspace = Workspace::new();
            workspace.load_model(&catalog, model);
            ticket.check().ok()?;
            let cancelled = || ticket.cancelled();
            ticket.stage("Finding parts that fit for less");
            let options = savings::Options { colours, ..Default::default() };
            let found = savings::find(&workspace, &catalog, &for_worker, &table, &options, Some(&cancelled));
            ticket.check().ok()?;
            ticket.stage("Checking every change");
            let verified = found.proposals.iter().map(|p| p.validate(&workspace, &catalog)).collect();
            Some(CostScan { found, verified, currency, parts: workspace.model().len(), took: started.elapsed() })
        });
        self.assistant.cost = Some(CostRun { scope, colours, decided, started: Instant::now(), phase: CostPhase::Scanning(job) });
    }

    fn poll_cost(&mut self, ctx: &egui::Context) {
        let Some(mut run) = self.assistant.cost.take() else { return };
        let phase = std::mem::replace(&mut run.phase, CostPhase::Consent(CostScan::empty()));
        match phase {
            CostPhase::Scanning(mut job) => match job.poll() {
                Poll::Running => {
                    ctx.request_repaint_after(Duration::from_millis(30));
                    run.phase = CostPhase::Scanning(job);
                    self.assistant.cost = Some(run);
                }
                Poll::Gone => {}
                Poll::Done(scan) => {
                    if !scan.found.wanted.is_empty() && !run.decided {
                        run.phase = CostPhase::Consent(scan);
                        self.assistant.cost = Some(run);
                    } else {
                        self.cost_finish(run, scan);
                    }
                }
            },
            CostPhase::Fetching(scan) => {
                if self.bricklink.progress().running() {
                    ctx.request_repaint_after(Duration::from_millis(100));
                    run.phase = CostPhase::Fetching(scan);
                    self.assistant.cost = Some(run);
                } else {
                    // The batch is over, or stopped: look again with what came back.
                    self.cost_scan(run.scope, run.colours, true);
                }
            }
            CostPhase::Consent(scan) => {
                run.phase = CostPhase::Consent(scan);
                self.assistant.cost = Some(run);
            }
        }
    }

    /// The go-ahead: ask BrickLink for the prices the comparison needs.
    fn assistant_cost_get_prices(&mut self) {
        let Some(mut run) = self.assistant.cost.take() else { return };
        let CostPhase::Consent(scan) = std::mem::replace(&mut run.phase, CostPhase::Consent(CostScan::empty())) else {
            self.assistant.cost = Some(run);
            return;
        };
        let currency = self.price_currency();
        run.decided = true;
        match self.bricklink.fetch_prices(&scan.found.wanted, &currency) {
            Ok(_) => {
                run.phase = CostPhase::Fetching(scan);
                self.assistant.cost = Some(run);
            }
            // Not asked: what is known is what there is.
            Err(_) => self.cost_finish(run, scan),
        }
    }

    /// No more prices: suggest from the ones already here.
    fn assistant_cost_skip(&mut self) {
        let Some(mut run) = self.assistant.cost.take() else { return };
        match std::mem::replace(&mut run.phase, CostPhase::Consent(CostScan::empty())) {
            CostPhase::Consent(scan) => self.cost_finish(run, scan),
            other => {
                run.phase = other;
                self.assistant.cost = Some(run);
            }
        }
    }

    /// Put what the cost search found on screen as proposals.
    fn cost_finish(&mut self, run: CostRun, scan: CostScan) {
        let n = scan.found.proposals.len();
        self.assistant.ticks = vec![Vec::new(); n];
        self.assistant.previewed = (n > 0).then_some(0);
        self.assistant.applied.clear();
        self.assistant.explainable = self.assistant_ai_route().is_ok();
        let selected = if let Scope::Selection(ids) = &run.scope { ids.len() } else { 0 };
        let facts = CostFacts {
            currency: scan.currency,
            lines: scan.found.lines,
            priced_lines: scan.found.priced_lines,
            looked_at: scan.found.looked_at,
            unpriced: scan.found.wanted.len(),
            colours: run.colours,
            timed_out: scan.found.timed_out,
        };
        let report = Report {
            intent: Intent::UseCommonParts,
            proposals: scan.found.proposals,
            spots: Vec::new(),
            spots_total: 0,
            explanations: Vec::new(),
            remarks: Vec::new(),
            parts: scan.parts,
            took: scan.took,
            stages: Vec::new(),
        };
        let outcome = Outcome { report, verified: scan.verified, ai: AiRead::Quiet };
        self.assistant.held = Some(Held { scope: run.scope, text: String::new(), revision: self.workspace.revision(), selected, outcome, cost: Some(facts) });
    }

    fn assistant_cost_view(&self) -> CostView {
        let consent = self.assistant.cost.as_ref().and_then(|c| match &c.phase {
            CostPhase::Consent(scan) => Some(Consent {
                needed: scan.found.wanted.len(),
                have: scan.found.proposals.len(),
                blocked: if !self.bricklink.is_on() {
                    Some(t("BrickLink is off: set its address in Preferences > Parts & Colors.").to_owned())
                } else {
                    self.bricklink.quiet_left().map(|left| tf("BrickLink did not answer a moment ago, so nothing more is asked for {m} min.", &[("m", &(left.as_secs() / 60 + 1))]))
                },
            }),
            _ => None,
        });
        let progress = self.bricklink.progress();
        let fetching = self
            .assistant
            .cost
            .as_ref()
            .is_some_and(|c| matches!(c.phase, CostPhase::Fetching(_)))
            .then_some((progress.done, progress.total));
        CostView {
            colours: self.assistant.cost_colours,
            can: self.loading.is_none() && !self.workspace.model().is_empty() && self.assistant.cost.is_none(),
            consent,
            fetching,
        }
    }

    fn saving_figures(&self, s: &Saving, n: usize) -> Vec<String> {
        let money = |x: f64| litor_build::cost::money(x, &s.currency);
        let mut out = vec![
            tf(
                "{before} each now, {after} each after: {save} less each ({pct}%)",
                &[("before", &money(s.before)), ("after", &money(s.after)), ("save", &money(s.per_part())), ("pct", &format!("{:.0}", s.percent()))],
            ),
            tf("Saves {total} on {n} parts", &[("total", &money(s.total(n))), ("n", &n)]),
        ];
        match s.look {
            Look::Same => out.push(t("Looks the same: same shape, same connectors").to_owned()),
            Look::Shape { fit_percent } => out.push(tf("Different shape: it fills {p}% of the old part's space", &[("p", &fit_percent)])),
            Look::Colour => {}
        }
        if s.of > 0 {
            out.push(tf("Keeps every connector ({kept} of {of})", &[("kept", &s.kept), ("of", &s.of)]));
        }
        out.push(tf("BrickLink stock average for a new part, {cur}, prices fetched {date}", &[("cur", &s.currency), ("date", &litor_build::cost::date(s.priced_at))]));
        out
    }

    fn saving_tag(s: &Saving) -> Option<String> {
        match s.look {
            Look::Same => None,
            Look::Shape { .. } => Some(t("Changes the look: another shape").to_owned()),
            Look::Colour => Some(t("Appearance changes: another colour. Off until you tick it.").to_owned()),
        }
    }

    fn assistant_dismiss(&mut self) {
        self.assistant.held = None;
        self.assistant.ticks.clear();
        self.assistant.previewed = None;
        self.assistant.explained.clear();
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
        let (intent, ai) = (held.outcome.report.intent, held.outcome.ai.clone());
        let was_cost = held.cost.is_some();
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
                // The list was worked out for the model before; look again,
                // as it was read: the AI is not asked a second time.
                // A cost search is not a request in words: it is asked again
                // by its own button, and says the model has changed meanwhile.
                if !was_cost {
                    self.assistant.again = Some((text, scope, intent, ai));
                }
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

    // -- what goes to the AI, shown first ------------------------------------------

    /// The preview of what would be sent, until Send or Cancel. Nothing has
    /// left: Send is the only way anything does.
    fn assistant_send_dialog(&mut self, ctx: &egui::Context) {
        let Some(send) = &self.assistant.send else { return };
        let allowed = self.ai.gate.allowed(Feature::Assistant);
        let usage = self.ai.gate.usage();
        let blocked = allowed.as_ref().err().map(super::ai::error_text);
        let (title, under, why) = match &send.what {
            SendWhat::Intent { .. } => (
                t("Send your request to the AI?"),
                t("This is exactly what will be sent. Nothing leaves your computer until you press Send."),
                t("Your sentence, and a summary of the parts it is about: part numbers, colours and how they join. No file name, project name or part name. The AI only picks which kind of help you asked for; it cannot change your model."),
            ),
            SendWhat::Explain { .. } => (
                t("Send this suggestion to the AI?"),
                t("This is exactly what will be sent. Nothing leaves your computer until you press Send."),
                t("The kind of suggestion, its estimated numbers and the part numbers it uses. The AI writes a few sentences about it; they are shown next to the reason found here, never instead of it."),
            ),
        };
        let left = blocked.is_none().then(|| (usage.left(), usage.cap));
        let action = view::send_preview(ctx, SendView { title, under, why, payload: &send.payload, left, blocked: blocked.as_deref() });
        match action {
            None => {}
            Some(SendAction::Cancel) => self.assistant_send_cancel(),
            Some(SendAction::Send) => self.assistant_send_go(),
        }
    }

    /// Not sent. A request is still read, by the local rules.
    fn assistant_send_cancel(&mut self) {
        let Some(send) = self.assistant.send.take() else { return };
        if let SendWhat::Intent { text, scope, .. } = send.what {
            self.assistant_run(text, scope, How::Rules(AiRead::Declined));
        }
    }

    /// Send was pressed on this preview: what it shows is what goes.
    fn assistant_send_go(&mut self) {
        let Some(send) = self.assistant.send.take() else { return };
        match send.what {
            SendWhat::Intent { text, scope, summary } => {
                let approved = Approved::for_intent(&text, send.payload);
                self.assistant_run(text, scope, How::Gemini { approved, summary });
            }
            SendWhat::Explain { id } => {
                let approved = Approved::for_explanation(send.payload.clone());
                let gate = self.ai.gate.clone();
                let job = jobs::spawn("assistant-explain", move |_| Some(assistant_ai::explain(&gate, &approved)));
                self.assistant.explaining = Some(Explaining { id, payload: send.payload, job });
            }
        }
    }

    /// "Explain with the AI" on a card: work out what would be sent, and show it.
    fn assistant_explain_preview(&mut self, card: usize) {
        if self.assistant.explaining.is_some() || self.assistant.send.is_some() {
            return;
        }
        let Some(held) = &self.assistant.held else { return };
        let Some(proposal) = held.outcome.report.proposals.get(card) else { return };
        if let Err(error) = self.assistant_ai_route() {
            self.assistant.explained.insert(proposal.id.clone(), (String::new(), Err(error)));
            return;
        }
        let payload = self.explain_payload(proposal);
        self.assistant.send = Some(SendPreview { what: SendWhat::Explain { id: proposal.id.clone() }, payload });
    }

    /// What would be sent about `proposal`: its numbers and part numbers.
    fn explain_payload(&self, proposal: &Proposal) -> String {
        assistant::Brief::of(proposal, &self.workspace, &self.catalog, assistant_ai::language_name()).to_json()
    }

    /// The line that says how the AI took part, or why it did not.
    fn ai_remark(read: &AiRead) -> Option<(String, bool)> {
        Some(match read {
            AiRead::Quiet => return None,
            AiRead::Used => (t("Read with the AI (Google Gemini). Every suggestion below is still found and checked here.").into(), false),
            AiRead::Declined => (t("Not sent, as you chose. The local rules read your request.").into(), false),
            AiRead::NotUsable => (t("The AI's answer was not one of the things the Assistant can do, so the local rules read your request.").into(), false),
            AiRead::Failed { error: AiError::OnlineAiOff, .. } => (t("The local rules read your request. (Online AI is off; Preferences > AI.)").into(), false),
            AiRead::Failed { error: AiError::ConsentRequired(_), .. } => {
                (t("The local rules read your request. (The Assistant is not yet allowed to use Online AI; Preferences > AI.)").into(), false)
            }
            AiRead::Failed { error, sent: false } => (tf("AI skipped: {why} The local rules read your request.", &[("why", &super::ai::error_text(error))]), false),
            AiRead::Failed { error, sent: true } => (tf("The AI did not answer: {why} The local rules read your request.", &[("why", &super::ai::error_text(error))]), true),
        })
    }

    /// What the AI wrote about a proposal, or why it was not asked.
    fn ai_card(&self, proposal: &Proposal, can_ask: bool) -> AiCard {
        let waiting = self.assistant.explaining.as_ref().is_some_and(|e| e.id == proposal.id);
        let mut card = AiCard { can_ask: can_ask && !waiting, waiting, ..Default::default() };
        if let Some((payload, result)) = self.assistant.explained.get(&proposal.id) {
            // Only while the proposal still reads as it did when it was asked about.
            let current = payload.is_empty() || *payload == self.explain_payload(proposal);
            if current {
                match result {
                    Ok(text) => {
                        card.text = Some(text.clone());
                        card.can_ask = false;
                    }
                    Err(error) => card.failed = Some(tf("No AI explanation: {why}", &[("why", &super::ai::error_text(error))])),
                }
            }
        }
        card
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
                self.assistant.again = Some((h.text.clone(), h.scope.clone(), h.outcome.report.intent, h.outcome.ai.clone()));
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
            (Some(Topic::Cheaper(s)), _) if s.look == Look::Colour => tf(
                "Paint {n} x {part} {to} instead of {from}",
                &[("n", &s.parts), ("part", &s.from), ("to", &self.colour_name(s.colour_to)), ("from", &self.colour_name(s.colour_from))],
            ),
            (Some(Topic::Cheaper(s)), _) => tf("Use {to} for {n} x {from}", &[("to", &s.to), ("n", &s.parts), ("from", &s.from)]),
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
            Some(Topic::Cheaper(s)) if s.look == Look::Colour => tf(
                "The same part costs less in {colour} by BrickLink's stock average. The model will look different, so this is only ticked if you tick it. Prices are averages of what is asked now, not quotes.",
                &[("colour", &self.colour_name(s.colour_to))],
            ),
            Some(Topic::Cheaper(s)) => tf(
                "{to} fits where {from} is: it keeps the connectors and runs into nothing, and costs less by BrickLink's stock average. Prices are averages of what is asked now, not quotes.",
                &[("from", &self.part_named(&s.from)), ("to", &self.part_named(&s.to))],
            ),
            Some(Topic::Colours { .. }) => t("These parts are in a colour code the library has no entry for. Each takes the colour most of the parts it is joined to have, or a light grey.").into(),
            Some(Topic::Loose { .. }) => t("These parts sit a small step from the parts they would join. Moving them there seats their connectors.").into(),
            Some(Topic::Duplicates { .. }) => t("These parts sit exactly where an identical part already is. Taking one of each pair away changes nothing you can see.").into(),
            None => p.reason.clone(),
        }
    }

    fn figures_of(&self, p: &Proposal, ticks: &[bool], v: &Verified) -> Vec<String> {
        if let Some(Topic::Cheaper(s)) = &p.topic {
            let n = ticks.iter().zip(&v.items).filter(|(on, item)| **on && item.applicable()).count();
            return self.saving_figures(s, n);
        }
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
        if let Some(Topic::Cheaper(s)) = &p.topic {
            let n = i.replaced + i.recoloured;
            let saved = tf(
                "saves {x} ({pct}%) by BrickLink's stock average",
                &[("x", &litor_build::cost::money(s.total(n), &s.currency)), ("pct", &format!("{:.0}", s.percent()))],
            );
            return format!("{line} · {saved}");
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

    /// What the cost search says beside its proposals: what it adds up to,
    /// and the limits of a price.
    fn cost_remarks(&self, cost: &CostFacts, report: &Report, held: &Held) -> Vec<(String, bool)> {
        let mut out: Vec<(String, bool)> = Vec::new();
        // What everything ticked saves, from the ticks as they are now.
        let (mut saved, mut was, mut parts) = (0.0, 0.0, 0usize);
        for (n, (p, v)) in report.proposals.iter().zip(&held.outcome.verified).enumerate() {
            let Some(Topic::Cheaper(s)) = &p.topic else { continue };
            let default_on = s.look != Look::Colour;
            let ticks = self.assistant.ticks.get(n).filter(|t| !t.is_empty());
            let count = (0..p.changes.len())
                .filter(|i| v.items.get(*i).is_some_and(|r| r.applicable()) && ticks.map_or(default_on, |t| t.get(*i).copied().unwrap_or(false)))
                .count();
            if self.assistant.applied.contains(&p.id) || count == 0 {
                continue;
            }
            saved += s.total(count);
            was += s.before * count as f64;
            parts += count;
        }
        if parts > 0 {
            out.push((
                tf(
                    "Everything ticked saves {x} on {n} parts ({pct}% of what they cost now), by BrickLink's stock average.",
                    &[("x", &litor_build::cost::money(saved, &cost.currency)), ("n", &parts), ("pct", &format!("{:.0}", if was > 0.0 { 100.0 * saved / was } else { 0.0 }))],
                ),
                false,
            ));
        }
        if cost.unpriced > 0 {
            out.push((
                plural(
                    cost.unpriced,
                    "{n} stand-in could not be priced, so it is not offered.",
                    "{n} stand-ins could not be priced, so they are not offered.",
                ),
                false,
            ));
        }
        if cost.timed_out {
            out.push((t("I stopped looking after a moment, so there may be more. Ask again, or select fewer parts.").to_owned(), false));
        }
        out.push((
            t("A price is BrickLink's stock average for a new part: not a quote. Whether the parts are in stock is not checked beyond what BrickLink lists, and shipping and fees are not included.").to_owned(),
            false,
        ));
        if cost.colours {
            out.push((t("Other colours were looked at too: those suggestions change how the model looks, and start unticked.").to_owned(), false));
        }
        out
    }

    fn cost_empty(&self, cost: Option<&CostFacts>) -> String {
        match cost {
            Some(c) if c.priced_lines == 0 => {
                t("Nothing is priced yet. Open the parts list and press Get prices, then ask again.").to_owned()
            }
            _ => t("No cheaper part that fits was found among the most expensive lines, with the prices known.").to_owned(),
        }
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
        let held = self.assistant.held.as_ref()?;
        let report = &held.outcome.report;
        let mut remarks: Vec<(String, bool)> = Vec::new();
        remarks.extend(Self::ai_remark(&held.outcome.ai));
        if report.intent == Intent::Unknown {
            return Some(ResultView { heard: Self::heard_text(Intent::Unknown, 0), remarks, ..Default::default() });
        }
        // Whether a key was there was looked at once, when this arrived: not every frame.
        let can_ask = self.assistant.explainable && self.ai.gate.allowed(Feature::Assistant).is_ok();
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
                let colour_swap = matches!(&p.topic, Some(Topic::Cheaper(s)) if s.look == Look::Colour);
                let ticks = self.assistant.ticks.get(n).cloned().filter(|t| !t.is_empty()).unwrap_or_else(|| vec![!colour_swap; p.changes.len()]);
                CardView {
                    key: p.id.clone(),
                    title: self.proposal_title(p),
                    reason: self.proposal_reason(p),
                    figures: self.figures_of(p, &ticks, v),
                    items,
                    risk: self.risk_text(p, &ticks),
                    origin: (p.origin == assistant::Origin::External).then(|| t("Suggested by a language model; checked here like any other").into()),
                    previewed: self.assistant.previewed == Some(n),
                    applied: self.assistant.applied.contains(&p.id),
                    default_off: colour_swap,
                    tag: match &p.topic {
                        Some(Topic::Cheaper(s)) => Self::saving_tag(s),
                        _ => None,
                    },
                    ai: self.ai_card(p, can_ask),
                }
            })
            .collect();
        if let Some(cost) = &held.cost {
            remarks.extend(self.cost_remarks(cost, report, held));
        }
        let empty = if cards.is_empty() && report.explanations.is_empty() {
            Some(match report.intent {
                _ if held.cost.is_some() => self.cost_empty(held.cost.as_ref()),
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
        let looked = match &held.cost {
            Some(cost) => tf(
                "Looked at the {top} most expensive of {priced} priced lines ({lines} lines in all) in {ms} ms. The checks are connections, collisions and the build order.",
                &[("top", &cost.looked_at), ("priced", &cost.priced_lines), ("lines", &cost.lines), ("ms", &report.took.as_millis())],
            ),
            None => tf(
                "Looked at {parts} parts in {ms} ms. The checks are connections, estimated holding strength, weight and balance.",
                &[("parts", &report.parts), ("ms", &report.took.as_millis())],
            ),
        };
        Some(ResultView {
            heard: if held.cost.is_some() { t("Looking for cheaper parts, by BrickLink's prices").to_owned() } else { Self::heard_text(report.intent, held.selected) },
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

    /// For the tests: the text the preview before a send is showing, if one
    /// is up. What Send would send, exactly.
    pub fn headless_assistant_send_preview(&self) -> Option<String> {
        self.assistant.send.as_ref().map(|s| s.payload.clone())
    }

    /// For the tests: whether anything is being prepared, read or explained.
    pub fn headless_assistant_busy(&self) -> bool {
        self.assistant.pending.is_some() || self.assistant.preparing.is_some() || self.assistant.explaining.is_some()
    }

    /// For the tests: what the intent of the answer on screen is, as a word.
    pub fn headless_assistant_intent(&self) -> Option<String> {
        self.assistant.held.as_ref().map(|h| format!("{:?}", h.outcome.report.intent))
    }

    /// For the tests: the reason of each proposal on screen, as the cards show it.
    pub fn headless_assistant_reasons(&self) -> Vec<String> {
        let Some(held) = &self.assistant.held else { return Vec::new() };
        held.outcome.report.proposals.iter().map(|p| self.proposal_reason(p)).collect()
    }

    /// For the tests: which proposal is being previewed, and its ghosts.
    pub fn headless_assistant_ghosts(&self) -> usize {
        self.assistant_ghosts().len()
    }

    /// For the tests: every part and its colour code.
    pub fn headless_part_colours(&self) -> Vec<(PartInstanceId, u16)> {
        self.workspace.model().iter().map(|i| (i.id, i.color)).collect()
    }

    /// For the tests: look for cheaper parts, as the button does.
    pub fn headless_find_cheaper(&mut self, colours: bool) {
        self.open_assistant();
        self.assistant.cost_colours = colours;
        self.assistant_find_cheaper();
    }

    /// For the tests: press Get prices on the cost search's question.
    pub fn headless_cost_get_prices(&mut self) {
        self.assistant_cost_get_prices();
    }

    /// For the tests: press Use what is here.
    pub fn headless_cost_skip(&mut self) {
        self.assistant_cost_skip();
    }

    /// For the tests: how many prices the cost search is waiting to be
    /// allowed to ask for, if it is waiting.
    pub fn headless_cost_consent(&self) -> Option<usize> {
        self.assistant_cost_view().consent.map(|c| c.needed)
    }

    /// For the tests: whether the cost search is still working or fetching.
    pub fn headless_cost_busy(&self) -> bool {
        self.assistant.cost.is_some()
    }

    /// For the tests: the titles, figures and tags of the cost proposals on
    /// screen, and whether each starts ticked.
    pub fn headless_cost_cards(&self) -> Vec<(String, Vec<String>, Option<String>, bool)> {
        let Some(view) = self.assistant_result_view() else { return Vec::new() };
        view.cards.into_iter().map(|c| (c.title, c.figures, c.tag, !c.default_off)).collect()
    }

    /// For the tests: the lines the result says beside its cards.
    pub fn headless_assistant_remarks(&self) -> Vec<String> {
        self.assistant_result_view().map(|v| v.remarks.into_iter().map(|(t, _)| t).collect()).unwrap_or_default()
    }

    /// For the tests: apply one proposal with every item it can apply
    /// ticked, as the button does.
    pub fn headless_assistant_apply_all(&mut self, card: usize) {
        let n = self.assistant.held.as_ref().and_then(|h| h.outcome.report.proposals.get(card)).map_or(0, |p| p.changes.len());
        if let Some(t) = self.assistant.ticks.get_mut(card) {
            *t = vec![true; n];
        }
        self.assistant_apply(card);
    }

    /// For the tests: how many undo steps the model has behind it.
    pub fn headless_history_depth(&self) -> usize {
        self.workspace.history().depth()
    }
}
