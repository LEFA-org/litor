//! BUILD's steps — the app side of `ui::steps`.
//!
//! Steps are build order and nothing else (IA V1.1, I00): the bottom panel's
//! Steps tab lays them out as a strip of cards, the right dock edits the
//! current one while nothing is selected, a chip under the model says what
//! the step being looked at adds, and Play runs the build one step at a time
//! with the docks out of the way.
//!
//! Every part is always in a step — the model gives a part with no step, or
//! a step that is gone, to the first one — so the design's "Not in a step"
//! card has nothing to count and is not drawn.

use std::collections::HashMap;

use egui::{Align2, Rect, pos2, vec2};
use litor_build::select::SelectBy;
use litor_model::{PartId, StepId};

use super::shell::{self, BottomTab};
use super::{LitorApp, StepView, Tab, Tool};
use crate::settings::FutureSteps;
use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::steps::{self as view, PlayAction, SheetAction, StripAction};

/// What the Steps tab asked of the model's steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum StepAction {
    /// A step at the end, which becomes the current one.
    Add,
    /// Its parts go to the step before (to the one after, for the first).
    Remove(StepId),
    /// To this place in the build order.
    Move(StepId, usize),
    Rename(StepId, String),
}

impl LitorApp {
    // -- the bottom panel ----------------------------------------------------

    /// The Steps tab: its buttons in the tab row, and the strip of steps.
    pub(super) fn steps_tab(&mut self, ui: &mut egui::Ui) {
        self.steps_tab_actions(ui);

        let model = self.workspace.model();
        if model.steps().len() < 2 {
            match view::one_step(ui, model.len()) {
                Some(StripAction::Add) => self.apply_step_action(StepAction::Add),
                Some(StripAction::Generate) => self.open_generate_steps(),
                _ => {}
            }
            return;
        }

        let cards = self.step_cards();
        let reveal = self.reveal_current_step(ui.ctx());
        match view::strip(ui, &cards, reveal) {
            Some(StripAction::Select(id)) => {
                self.go_to_step(id);
                // With nothing selected, the dock shows the step.
                if self.selection.is_empty() {
                    self.inspector.state.tab = crate::ui::inspector::Tab::Selection;
                }
            }
            Some(StripAction::Move { step, to }) => self.apply_step_action(StepAction::Move(step, to)),
            Some(StripAction::Remove(id)) => self.apply_step_action(StepAction::Remove(id)),
            Some(StripAction::Add) => self.apply_step_action(StepAction::Add),
            Some(StripAction::Generate) => self.open_generate_steps(),
            None => {}
        }
    }

    /// Add step, Move selection here and Play, in the tab row the shell
    /// drew above this tab: right-aligned, ending before the panel's
    /// chevron. The panel clips to its own rectangle, so its top edge is
    /// where the row is.
    fn steps_tab_actions(&mut self, ui: &mut egui::Ui) {
        let clip = ui.clip_rect();
        let row = Rect::from_min_size(clip.min, vec2(clip.width(), shell::TAB_ROW));
        let right = row.right() - theme::space::MD - theme::metric::ROW - theme::space::SM;
        let area = Rect::from_min_max(row.min, pos2(right, row.bottom()));
        let mut row_ui = ui.new_child(
            egui::UiBuilder::new()
                .id_salt("litor.steps.actions")
                .max_rect(area)
                .layout(egui::Layout::right_to_left(egui::Align::Center)),
        );

        let model = self.workspace.model();
        let current = self.current_step;
        let move_blocked = if self.selection.is_empty() {
            Some(t("Select parts in the viewport first"))
        } else if self.selection.iter().all(|id| model.get(id).is_none_or(|i| i.step == current)) {
            Some(t("The selection is in this step already"))
        } else {
            None
        };
        let play_blocked = (model.steps().len() < 2).then_some(t("One step has nothing to play through · add a step first"));
        let asked = view::tab_actions(&mut row_ui, move_blocked, play_blocked);

        if asked.add {
            self.apply_step_action(StepAction::Add);
        }
        if asked.move_here {
            let ids: Vec<_> = self.selection.iter().collect();
            let moved = ids.iter().filter(|id| self.workspace.set_part_step(**id, current)).count();
            let number = self.workspace.model().step_index(current).map_or(0, |i| i + 1);
            if moved > 0 {
                self.status = tf("Moved {parts} to step {number}.", &[("parts", &view::parts(moved)), ("number", &number)]);
            }
        }
        if asked.play {
            self.play();
        }
        if asked.generate {
            self.open_generate_steps();
        }
    }

    /// Each step as its card shows it: what it adds, and pictures of the
    /// parts it adds most of.
    fn step_cards(&mut self) -> Vec<view::StepCard> {
        let model = self.workspace.model();
        let mut by_step: HashMap<StepId, (usize, HashMap<PartId, usize>)> = HashMap::new();
        for inst in model.iter() {
            let entry = by_step.entry(inst.step).or_default();
            entry.0 += 1;
            *entry.1.entry(inst.part).or_default() += 1;
        }
        let steps: Vec<(StepId, String, usize, Vec<PartId>)> = model
            .steps()
            .iter()
            .map(|step| {
                let (adds, kinds) = by_step.remove(&step.id).unwrap_or_default();
                let mut kinds: Vec<(PartId, usize)> = kinds.into_iter().collect();
                kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.0.cmp(&b.0.0)));
                let top = kinds.into_iter().take(view::THUMBS).map(|(part, _)| part).collect();
                (step.id, step.name.clone(), adds, top)
            })
            .collect();
        steps
            .into_iter()
            .map(|(id, name, adds, top)| {
                let thumbs = top
                    .into_iter()
                    .map(|part| {
                        let texture = self.thumbnails.get(part);
                        if texture.is_none() {
                            self.thumbnails.request(part);
                        }
                        texture
                    })
                    .collect();
                view::StepCard { id, name, adds, thumbs, current: id == self.current_step }
            })
            .collect()
    }

    /// Whether the strip should scroll to the current card: once each time
    /// the current step changes, so it follows Prev, Next and playback
    /// without fighting someone scrolling it.
    fn reveal_current_step(&self, ctx: &egui::Context) -> bool {
        let id = egui::Id::unique("litor.steps.revealed");
        let current = self.current_step;
        if ctx.data(|d| d.get_temp::<StepId>(id)) == Some(current) {
            return false;
        }
        ctx.data_mut(|d| d.insert_temp(id, current));
        true
    }

    pub(super) fn apply_step_action(&mut self, action: StepAction) {
        match action {
            StepAction::Add => {
                let count = self.workspace.model().steps().len();
                let id = self.workspace.add_step(tf("Step {n}", &[("n", &(count + 1))]));
                self.current_step = id;
                self.step_name_for = None;
                self.step_note_for = None;
                self.status = t("Step added.").into();
            }
            StepAction::Remove(id) => {
                let Some(index) = self.workspace.model().step_index(id) else { return };
                if self.workspace.remove_step(id) {
                    // Follow the parts: they went to the step before, or to
                    // the one after when the first step went.
                    if self.current_step == id {
                        let steps = self.workspace.model().steps();
                        self.current_step = steps[index.saturating_sub(1).min(steps.len() - 1)].id;
                    }
                    self.step_name_for = None;
                    self.step_note_for = None;
                    self.status = if index == 0 {
                        t("Step removed · its parts moved to the step after.").into()
                    } else {
                        t("Step removed · its parts moved to the step before.").into()
                    };
                }
            }
            StepAction::Move(id, to) => {
                if self.workspace.move_step(id, to) {
                    self.status = t("Step reordered.").into();
                }
            }
            StepAction::Rename(id, name) => self.workspace.rename_step(id, name),
        }
    }

    // -- the right dock --------------------------------------------------------

    /// Whether the dock's Selection tab shows the current step: the Steps
    /// tab is open, and there is no selection or part in hand to show.
    pub(super) fn step_inspector_shown(&self) -> bool {
        self.tab == Tab::Build
            && self.shell.is_open(Tab::Build)
            && self.shell.chosen(Tab::Build) == BottomTab::Steps
            && self.selection.is_empty()
            && self.tool != Tool::Place
    }

    /// The current step in the right dock: its name, its saved view, how
    /// the viewport shows it, and its note.
    pub(super) fn step_inspector(&mut self, ui: &mut egui::Ui) {
        let current = self.current_step;
        let model = self.workspace.model();
        let Some(index) = model.step_index(current) else { return };
        let step = &model.steps()[index];
        let camera = step.camera;
        if self.step_name_for != Some(current) {
            self.step_name_for = Some(current);
            self.step_name = step.name.clone();
        }
        if self.step_note_for != Some(current) {
            self.step_note_for = Some(current);
            self.step_note = step.note.clone();
        }
        let adds = model.parts_in_step(current).count();
        let can_remove = model.steps().len() > 1;
        let (so_far, _) = self.totals_through(current);
        let picture = camera.map(|c| self.step_view_thumb(ui.ctx(), current, c));
        let mut ghosted = self.settings.steps.future == FutureSteps::Ghost;
        let mut highlight = self.settings.steps.highlight_new;

        let action = view::sheet(
            ui,
            view::Sheet {
                number: index + 1,
                name: &mut self.step_name,
                adds,
                so_far,
                view: picture,
                later_ghosted: &mut ghosted,
                highlight_new: &mut highlight,
                note: &mut self.step_note,
                can_remove,
            },
        );
        match action {
            Some(SheetAction::Rename) => self.apply_step_action(StepAction::Rename(current, self.step_name.clone())),
            Some(SheetAction::UpdateView) => {
                let c = &self.camera;
                let saved = [c.target.x, c.target.y, c.target.z, c.yaw, c.pitch, c.distance];
                if self.workspace.set_step_camera(current, Some(saved)) {
                    self.status = t("This step now opens on this view.").into();
                }
            }
            Some(SheetAction::ClearView) => {
                self.workspace.set_step_camera(current, None);
            }
            Some(SheetAction::Note) => {
                let note = self.step_note.clone();
                if self.workspace.set_step_note(current, &note) {
                    self.status = t("Step note saved.").into();
                }
            }
            Some(SheetAction::Show) => {
                self.settings.steps.future = if ghosted { FutureSteps::Ghost } else { FutureSteps::Hidden };
                self.settings.steps.highlight_new = highlight;
                // Neither is in the key the drawn model is cached under.
                self.uploaded = None;
            }
            Some(SheetAction::SelectParts) => self.grow_selection(SelectBy::StepRange { from: index, to: index }),
            Some(SheetAction::Remove) => self.apply_step_action(StepAction::Remove(current)),
            None => {}
        }
    }

    // -- over the viewport -----------------------------------------------------

    /// The chip under the model while a step is open: what it adds, and
    /// what became of the steps after it. Its × goes back to the whole model.
    pub(super) fn step_chip(&mut self, ctx: &egui::Context, viewport: Rect) {
        if self.tab != Tab::Build || self.playback.is_some() || self.step_view == StepView::Whole {
            return;
        }
        let model = self.workspace.model();
        let total = model.steps().len();
        let Some(index) = model.step_index(self.current_step) else { return };
        if total < 2 {
            return;
        }
        let adds = model.parts_in_step(self.current_step).count();
        let later = (index + 1 < total).then_some(self.settings.steps.future == FutureSteps::Ghost);
        let text = view::chip_text(index + 1, adds, later);
        let mut close = false;
        egui::Area::new(egui::Id::unique("litor.viewport.step"))
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(viewport.center_bottom() - vec2(0.0, theme::space::XL))
            .show(ctx, |ui| close = view::step_chip(ui, &text));
        if close {
            self.step_view = StepView::Whole;
        }
    }

    /// While the build plays, all there is over the model: the line at the
    /// top and the bar at the bottom.
    pub(super) fn playback_chrome(&mut self, ctx: &egui::Context, viewport: Rect) {
        let Some(play) = self.playback else { return };
        let inset = theme::space::XL;
        let model = self.workspace.model();
        let steps = model.steps();
        let index = model.step_index(self.current_step).unwrap_or(0);
        let name = steps.get(index).map(|s| s.name.clone()).unwrap_or_default();
        let adds = model.parts_in_step(self.current_step).count();
        let shown = view::PlaybackView {
            number: index + 1,
            total: steps.len(),
            name: &name,
            adds,
            paused: play.paused,
            finished: play.finished.then_some(model.len()),
        };

        if !play.finished {
            egui::Area::new(egui::Id::unique("litor.viewport.playing"))
                .pivot(Align2::CENTER_TOP)
                .fixed_pos(viewport.center_top() + vec2(0.0, inset))
                .interactable(false)
                .show(ctx, |ui| view::playing_chip(ui, play.paused));
        }
        let mut action = None;
        let steps_settings = &mut self.settings.steps;
        egui::Area::new(egui::Id::unique("litor.viewport.playback"))
            .pivot(Align2::CENTER_BOTTOM)
            .fixed_pos(viewport.center_bottom() - vec2(0.0, inset))
            .show(ctx, |ui| {
                action = view::playback_bar(
                    ui,
                    &shown,
                    &mut steps_settings.playback_seconds,
                    &mut steps_settings.playback_loop,
                );
            });
        match action {
            Some(PlayAction::Previous) => self.playback_step(-1),
            Some(PlayAction::Next) => self.playback_step(1),
            Some(PlayAction::Pause) => self.set_paused(true),
            Some(PlayAction::Resume) => self.set_paused(false),
            Some(PlayAction::Jump(index)) => {
                if let Some(id) = self.workspace.model().steps().get(index).map(|s| s.id) {
                    self.go_to_step(id);
                    self.restart_step_clock();
                }
            }
            Some(PlayAction::PlayAgain) => {
                let first = self.workspace.model().first_step();
                self.go_to_step(first);
                self.play();
            }
            Some(PlayAction::Exit) => self.stop_playback(),
            None => {}
        }
    }
}
