//! Generate steps… — the app side of `ui::generate_steps`.
//!
//! The window sits beside the viewport rather than over it, because the
//! viewport is the preview: while it is open the model is drawn as the plan
//! would build it, through the step being looked at, its new parts marked —
//! Previous and Next walk the plan without a single step of the model having
//! changed. Apply hands the plan to [`litor_build::Workspace::apply_steps`],
//! one edit, so one undo. Instruction documents are not touched: they see
//! the steps change as they see any other change, and Review changes in
//! INSTRUCTIONS is where they follow it.

use std::collections::HashMap;

use litor_build::autostep::{self, Graph, Keep, Options, Plan, Scope};
use litor_model::PartInstanceId;

use super::{LitorApp, Tab};
use crate::i18n::{plural, t, tf};
use crate::ui::generate_steps::{self as view, Action, Choices, Reach};

/// The window's state, kept between openings so the builder's choices are.
#[derive(Default)]
pub struct GenerateSteps {
    pub open: bool,
    pub choices: Choices,
    /// The plan's step the viewport shows, by place in the plan.
    pub at: usize,
    /// What holds what, worked out once per model revision.
    graph: Option<(u64, Graph)>,
    plan: Option<Worked>,
    /// Bumped with each new plan, so the viewport knows to redraw.
    serial: u64,
}

struct Worked {
    revision: u64,
    options: Options,
    plan: Plan,
    order: HashMap<PartInstanceId, usize>,
    millis: u64,
}

impl LitorApp {
    /// Open the window, on BUILD: the viewport is its preview.
    pub(super) fn open_generate_steps(&mut self) {
        let model = self.workspace.model();
        if model.is_empty() {
            self.status = t("The model has no parts yet.").into();
            return;
        }
        let state = &mut self.generate_steps;
        if !state.open {
            // Keeping what someone made is the default; replacing it is
            // something they choose.
            state.choices.keep = if model.steps().len() > 1 { Keep::LastStep } else { Keep::Replace };
            if state.choices.reach == Reach::Selection && self.selection.is_empty()
                || state.choices.reach == Reach::Submodel && self.active_submodel.is_none()
            {
                state.choices.reach = Reach::Model;
            }
            state.plan = None;
        }
        state.open = true;
        self.tab = Tab::Build;
    }

    fn generate_options(&self) -> Options {
        let c = &self.generate_steps.choices;
        let scope = match c.reach {
            Reach::Model => Scope::Model,
            Reach::Submodel => self.active_submodel.map_or(Scope::Model, Scope::Submodel),
            Reach::Selection => {
                let mut ids: Vec<PartInstanceId> = self.selection.iter().collect();
                ids.sort_unstable();
                Scope::Parts(ids)
            }
        };
        // Keep only means something when there are steps to keep.
        let keep = if self.workspace.model().steps().len() > 1 { c.keep } else { Keep::Replace };
        Options { scope, order: c.order, max_parts: c.max_parts, keep }
    }

    /// The plan for the choices and the model as they are, worked out again
    /// only when either has changed.
    fn refresh_generate_plan(&mut self) {
        let revision = self.workspace.revision();
        let options = self.generate_options();
        if self.generate_steps.plan.as_ref().is_some_and(|w| w.revision == revision && w.options == options) {
            return;
        }
        let started = std::time::Instant::now();
        if self.generate_steps.graph.as_ref().is_none_or(|(at, _)| *at != revision) {
            let graph = Graph::of_rig(&self.current_rig());
            self.generate_steps.graph = Some((revision, graph));
        }
        let Some((_, graph)) = &self.generate_steps.graph else { return };
        let plan = autostep::plan(self.workspace.model(), graph, &*self.catalog, &options);
        let order = plan.order();
        let millis = started.elapsed().as_millis() as u64;
        let state = &mut self.generate_steps;
        // Start the preview on the first new step.
        state.at = plan.new_steps().next().unwrap_or(0);
        state.serial += 1;
        state.plan = Some(Worked { revision, options, plan, order, millis });
    }

    /// While the window is open: where each part would be built, and the
    /// step being looked at. The viewport draws this instead of the model's
    /// own steps.
    pub(super) fn step_preview(&self) -> Option<(&HashMap<PartInstanceId, usize>, usize)> {
        let state = &self.generate_steps;
        if !state.open || self.tab != Tab::Build {
            return None;
        }
        let worked = state.plan.as_ref().filter(|w| !w.plan.is_empty())?;
        Some((&worked.order, state.at))
    }

    /// What the drawn model depends on of the preview.
    pub(super) fn step_preview_key(&self) -> Option<(u64, usize)> {
        self.step_preview().map(|(_, at)| (self.generate_steps.serial, at))
    }

    pub(super) fn generate_steps_window(&mut self, ctx: &egui::Context) {
        if !self.generate_steps.open {
            return;
        }
        self.refresh_generate_plan();
        let model = self.workspace.model();
        let own_steps = model.steps().len();
        let in_last_step = model.parts_in_step(model.last_step()).count();
        let submodel = self.active_submodel.and_then(|s| model.submodel(s)).map(|s| s.name.clone());
        let selected = self.selection.len();
        let documents = self.manuals.len();
        let worked = self.generate_steps.plan.as_ref();
        let outcome = worked.map(|w| view::Outcome {
            steps: w.plan.generated,
            parts: w.plan.moved,
            assemblies: w.plan.assemblies,
            loose: w.plan.loose.len(),
            removed: w.plan.removed.len(),
            millis: w.millis,
        });
        let preview = worked.filter(|w| !w.plan.is_empty()).and_then(|w| {
            let at = self.generate_steps.at.min(w.plan.steps.len().saturating_sub(1));
            let step = w.plan.steps.get(at)?;
            Some(view::Preview { number: at + 1, total: w.plan.steps.len(), adds: step.parts.len(), new: step.keep.is_none() })
        });

        let mut open = true;
        let mut action = None;
        let mut choices = self.generate_steps.choices;
        egui::Window::new(t("Generate steps"))
            .id(egui::Id::unique("litor.generate_steps"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                action = view::panel(
                    ui,
                    view::View {
                        choices: &mut choices,
                        submodel: submodel.as_deref(),
                        selected,
                        own_steps: if own_steps > 1 { own_steps } else { 0 },
                        in_last_step,
                        outcome,
                        preview,
                        documents,
                    },
                );
            });
        self.generate_steps.choices = choices;
        let total = self.generate_steps.plan.as_ref().map_or(0, |w| w.plan.steps.len());
        match action {
            Some(Action::Previous) => self.generate_steps.at = self.generate_steps.at.saturating_sub(1),
            Some(Action::Next) => self.generate_steps.at = (self.generate_steps.at + 1).min(total.saturating_sub(1)),
            Some(Action::Apply) => {
                self.apply_generated_steps();
                open = false;
            }
            Some(Action::Cancel) => open = false,
            None => {}
        }
        if !open {
            self.close_generate_steps();
        }
    }

    pub(super) fn close_generate_steps(&mut self) {
        self.generate_steps.open = false;
        self.generate_steps.plan = None;
        self.generate_steps.graph = None;
    }

    /// Make the plan the build's steps.
    fn apply_generated_steps(&mut self) {
        // Worked out against the model as it is this frame, so what is
        // applied is what was previewed.
        self.refresh_generate_plan();
        let Some(worked) = self.generate_steps.plan.take() else { return };
        let first = worked.plan.new_steps().next();
        let made = worked.plan.generated;
        if !self.workspace.apply_steps(&worked.plan, |n| tf("Step {n}", &[("n", &n)])) {
            self.status = t("The model changed · nothing was applied.").into();
            return;
        }
        let model = self.workspace.model();
        if let Some(id) = first.and_then(|i| model.steps().get(i)).map(|s| s.id) {
            self.current_step = id;
        } else if model.step(self.current_step).is_none() {
            self.current_step = model.last_step();
        }
        self.step_name_for = None;
        self.step_note_for = None;
        self.status = plural(made, "{n} step generated · Undo puts the old steps back.", "{n} steps generated · Undo puts the old steps back.");
    }

    /// Where a part is built while the preview is up: its place in the plan.
    pub(super) fn previewed_step(&self, id: PartInstanceId) -> Option<(usize, usize)> {
        let (order, at) = self.step_preview()?;
        Some((order.get(&id).copied().unwrap_or(0), at))
    }
}
