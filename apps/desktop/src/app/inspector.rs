//! BUILD's right dock — the app side of `ui::inspector`.
//!
//! What the dock shows is read here from the model, the catalog and what the
//! connection engine worked out; what it asks for comes back as plain values
//! and is acted on here. The drawing is all in `ui/inspector.rs`.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use litor_build::connect::{RelationState, Seating};
use litor_build::decisions::Decisions;
use litor_build::rig::{LinkKind, LinkVerdict};
use litor_build::select::SelectBy;
use litor_model::{LDU_PER_PLATE, LDU_PER_STUD, PartInstance, PartInstanceId, Placement, StepId, SubmodelId};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::inspector::{self as dock, ConnectionAction, ConnectionRow, ListAction, Relation, RowButton, Tab, Unit};
use crate::ui::kit::{self, Tip};

use super::command::{Axis, Command};
use super::{LitorApp, Tool};

/// What the dock remembers, and what it has worked out and keeps until the
/// model changes.
#[derive(Default)]
pub struct Inspector {
    pub state: dock::State,
    /// The selection revision last seen, so a selection made elsewhere can be
    /// brought into view.
    seen_selection: u64,
    /// The last selection came from a click in the list, which is already
    /// where the part is.
    picked_in_list: bool,
    /// A part to scroll the list to, once.
    reveal: Option<PartInstanceId>,
    /// Touching, and turned-down joint, links from the rig, by revision.
    contacts: Option<(u64, Vec<litor_build::rig::Link>)>,
    /// Parts a small move would connect, by revision and under the
    /// decisions they were worked out with.
    seatings: Option<(u64, Decisions, Vec<Seating>)>,
    /// Parts whose shape the library refused, by designation, by revision.
    placeholders: Option<(u64, Vec<(String, Vec<PartInstanceId>)>)>,
}

impl LitorApp {
    /// Build's right dock.
    pub(super) fn inspector_dock(&mut self, ui: &mut egui::Ui) {
        self.inspector_follow_selection();
        let pad = dock::PAD as i8;

        egui::Frame::NONE
            .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::XL as i8, bottom: 0 })
            .show(ui, |ui| {
                self.inspector_header(ui);
                ui.add_space(theme::space::SM);
                let badge = self.selection.single().map(|id| self.connection_rows(id).len());
                let mut tab = self.inspector.state.tab;
                dock::tabs(ui, &mut tab, badge);
                self.inspector.state.tab = tab;
            });

        let tab = self.inspector.state.tab;
        let footer = match tab {
            Tab::Selection if self.selection.is_empty() => 0.0,
            Tab::Selection => theme::metric::FIELD + theme::space::XL * 2.0,
            _ => theme::metric::ROW + theme::space::MD * 2.0,
        };
        let body = (ui.available_height() - footer).max(0.0);
        egui::ScrollArea::vertical()
            .id_salt(("litor.inspector.scroll", tab as u8))
            .max_height(body)
            .min_scrolled_height(body)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::MD as i8, bottom: pad })
                    .show(ui, |ui| match tab {
                        Tab::InModel => self.in_model_tab(ui),
                        Tab::Selection => self.selection_tab(ui),
                        Tab::Connections => self.connections_tab(ui),
                    });
            });

        if footer > 0.0 {
            theme::hairline(ui);
            let margin = if tab == Tab::Selection { theme::space::XL } else { theme::space::MD };
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(pad, margin as i8))
                .show(ui, |ui| self.inspector_footer(ui));
        }
    }

    /// A part selected somewhere else — the viewport, the structure tree —
    /// opens its step in the list and scrolls to it.
    fn inspector_follow_selection(&mut self) {
        let revision = self.selection.revision();
        if revision == self.inspector.seen_selection {
            return;
        }
        self.inspector.seen_selection = revision;
        let from_list = std::mem::take(&mut self.inspector.picked_in_list);
        let Some(id) = self.selection.single() else { return };
        if from_list {
            return;
        }
        let model = self.workspace.model();
        let Some(inst) = model.get(id) else { return };
        let step = inst.step;
        let index = model.parts_in_step(step).position(|i| i.id == id).unwrap_or(0);
        self.inspector.state.open.insert(step, true);
        if index >= dock::FIRST_ROWS {
            self.inspector.state.full.insert(step);
        }
        self.inspector.reveal = Some(id);
    }

    // -- header -------------------------------------------------------------

    fn inspector_header(&mut self, ui: &mut egui::Ui) {
        let model = self.workspace.model();
        let (title, meta) = match self.selection.len() {
            0 if self.tool == Tool::Place => {
                let def = self.catalog.part(self.active_part);
                (def.name.clone(), tf("{part} · placing · Esc to stop", &[("part", &def.designation)]))
            }
            0 => (
                self.model_name(),
                tf(
                    "{parts} parts · {steps} steps",
                    &[("parts", &crate::ui::thousands(model.len() as u64)), ("steps", &model.steps().len())],
                ),
            ),
            1 => {
                let id = self.selection.primary().unwrap_or(PartInstanceId(0));
                match model.get(id) {
                    Some(inst) => {
                        let def = self.catalog.part(inst.part);
                        let mut meta = format!("{} · {}", def.designation, dock::instance_label(id));
                        if inst.submodel != SubmodelId::ROOT
                            && let Some(sub) = model.submodel(inst.submodel)
                        {
                            meta.push_str(&tf(" · in {name}", &[("name", &sub.name)]));
                        }
                        if inst.hidden {
                            meta.push_str(t(" · hidden"));
                        }
                        (def.name.clone(), meta)
                    }
                    None => (t("Nothing selected").to_owned(), String::new()),
                }
            }
            n => self.flexible_header().unwrap_or_else(|| (tf("{n} parts selected", &[("n", &n)]), self.kinds_line())),
        };

        let mut pressed: Option<Command> = None;
        let mut show = false;
        let selected = !self.selection.is_empty();
        let all_hidden = selected
            && self.selection.iter().all(|id| model.get(id).is_some_and(|i| i.hidden));
        dock::header(ui, &title, &meta, |ui| {
            let more = dock::icon_action(ui, lucide::ELLIPSIS, t("More"), true);
            ultima_egui::dropdown_menu(&more, 232.0, |ui| {
                let mut item = |app: &Self, ui: &mut egui::Ui, command: Command| {
                    if app.command_item(ui, command) {
                        pressed = Some(command);
                        ui.close();
                    }
                };
                if selected {
                    item(self, ui, Command::Copy);
                    item(self, ui, Command::Cut);
                    item(self, ui, Command::Replace);
                    kit::menu_button(ui, t("Mirror"), |ui| {
                        for axis in Axis::ALL {
                            item(self, ui, Command::MirrorCopy(axis));
                        }
                        kit::separator(ui);
                        for axis in Axis::ALL {
                            item(self, ui, Command::MirrorInPlace(axis));
                        }
                    });
                    kit::menu_button(ui, t("Select"), |ui| {
                        for by in SelectBy::SIMPLE {
                            item(self, ui, Command::Select(by));
                        }
                        item(self, ui, Command::SelectThroughStep);
                    });
                    kit::separator(ui);
                } else {
                    item(self, ui, Command::SelectAll);
                }
                item(self, ui, Command::ShowAll);
                if selected {
                    item(self, ui, Command::FrameSelection);
                }
                item(self, ui, Command::FrameModel);
            });
            if selected {
                // Locked shows as the closed lock, and pressing it unlocks.
                let ids: Vec<PartInstanceId> = self.selection.iter().collect();
                let all_locked = self.workspace.model().locked_among(ids.iter().copied()).len() == ids.len();
                let (icon, tip) = if all_locked { (lucide::LOCK, t("Unlock")) } else { (lucide::LOCK_OPEN, t("Lock")) };
                if dock::icon_action(ui, icon, tip, self.blocked(Command::Lock).is_none()).clicked() {
                    pressed = Some(Command::Lock);
                }
                let isolate = dock::icon_action(ui, lucide::FOCUS, t("Isolate"), self.blocked(Command::Isolate).is_none());
                if isolate.clicked() {
                    pressed = Some(Command::Isolate);
                }
                if all_hidden {
                    show = dock::icon_action(ui, lucide::EYE, t("Show"), true).clicked();
                } else if dock::icon_action(ui, lucide::EYE_OFF, t("Hide"), self.blocked(Command::Hide).is_none()).clicked() {
                    pressed = Some(Command::Hide);
                }
            }
        });
        if show {
            let ids: Vec<PartInstanceId> = self.selection.iter().collect();
            let n = self.workspace.set_hidden(&ids, false);
            self.status = plural(n, "Showing {n} part.", "Showing {n} parts.");
        }
        if let Some(command) = pressed {
            self.run(command);
        }
    }

    /// What the model is called, as the document tab says it.
    pub(super) fn model_name(&self) -> String {
        self.document_name().unwrap_or_else(|| t("Untitled model").to_owned())
    }

    /// "2 × Brick 2 x 4 · 1 × Plate 2 x 2", most used first.
    fn kinds_line(&self) -> String {
        let model = self.workspace.model();
        let mut kinds: HashMap<litor_model::PartId, usize> = HashMap::new();
        for inst in self.selection.iter().filter_map(|id| model.get(id)) {
            *kinds.entry(inst.part).or_default() += 1;
        }
        let mut kinds: Vec<_> = kinds.into_iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.0.cmp(&b.0.0)));
        let mut line: Vec<String> = kinds
            .iter()
            .take(2)
            .map(|(part, n)| format!("{n} × {}", self.catalog.part(*part).name))
            .collect();
        if kinds.len() > 2 {
            line.push(tf("{n} more kinds", &[("n", &(kinds.len() - 2))]));
        }
        line.join(" · ")
    }

    // -- footer -------------------------------------------------------------

    fn inspector_footer(&mut self, ui: &mut egui::Ui) {
        match self.inspector.state.tab {
            Tab::InModel => dock::quiet(ui, t("Drag a part onto another step to move it")),
            Tab::Selection => {
                // The Assistant, where the selection is: it looks at these
                // parts first.
                let why = self.blocked(Command::Assistant);
                let ask = ui
                    .add_enabled(
                        why.is_none() && !self.selection.is_empty(),
                        crate::ui::kit::Button::new(t("Ask the Assistant about this")).full_width(),
                    )
                    .tip(Command::Assistant.with_key(t("Say what should be better; it suggests, you approve")))
                    .disabled_tip(why.unwrap_or(t("Select one or more parts first")));
                if ask.clicked() {
                    self.run(Command::Assistant);
                }
                let action = dock::footer(ui, self.blocked(Command::Duplicate), self.blocked(Command::Delete));
                match action {
                    Some(dock::FooterAction::Duplicate) => self.run(Command::Duplicate),
                    Some(dock::FooterAction::Delete) => self.run(Command::Delete),
                    None => {}
                }
            }
            Tab::Connections => {
                let review = self.seatings_now().len();
                let collisions = self.inspection.as_ref().map_or(0, |(_, i)| i.collisions.len());
                dock::quiet(
                    ui,
                    &tf("{review} to review · {collisions} collisions in the model", &[("review", &review), ("collisions", &collisions)]),
                );
            }
        }
    }

    // -- In model -----------------------------------------------------------

    fn in_model_tab(&mut self, ui: &mut egui::Ui) {
        // The filter, and the order.
        let state = &mut self.inspector.state;
        dock::filter_row(ui, &mut state.filter, &mut state.sort);

        // Parts drawn as stand-ins: one line, not a banner.
        let placeholders = self.placeholder_parts();
        let drawn: usize = placeholders.iter().map(|(_, ids)| ids.len()).sum();
        let total = drawn + self.missing_parts.len();
        if total > 0 {
            ui.add_space(theme::space::SM);
            let text = tf("{n} placeholder parts ·", &[("n", &crate::ui::thousands(total as u64))]);
            let link = dock::warning_line(ui, &text, t("Review"));
            let mut pick: Option<Vec<PartInstanceId>> = None;
            ultima_egui::dropdown_menu(&link, 240.0, |ui| {
                for (designation, ids) in &placeholders {
                    let label = tf("{part} · {n} · no usable shape", &[("part", designation), ("n", &ids.len())]);
                    if kit::button(ui, label).tip(t("Select them")).clicked() {
                        pick = Some(ids.clone());
                        ui.close();
                    }
                }
                if !self.missing_parts.is_empty() {
                    let mut missing: BTreeMap<&str, usize> = BTreeMap::new();
                    for m in &self.missing_parts {
                        *missing.entry(m.designation.as_str()).or_default() += 1;
                    }
                    for (designation, n) in missing {
                        let _ = kit::button(ui, tf("{part} · {n} · not in the library", &[("part", &designation), ("n", &n)]))
                            .tip(t("Not placed: marked where it stood in the viewport"));
                    }
                }
            });
            if let Some(ids) = pick {
                self.selection.clear();
                self.selection.extend(ids);
            }
        }
        ui.add_space(theme::space::SM);

        let reveal = self.inspector.reveal.take();
        let action = match self.inspector.state.sort {
            dock::Sort::ByStep => {
                let groups = self.step_groups();
                for group in &groups {
                    for row in &group.parts {
                        if row.thumb.is_none() {
                            self.thumbnails.request(row.part);
                        }
                    }
                }
                dock::step_list(ui, &groups, reveal)
            }
            dock::Sort::ByName => {
                let (rows, more) = self.flat_rows();
                for row in &rows {
                    if row.thumb.is_none() {
                        self.thumbnails.request(row.part);
                    }
                }
                dock::flat_list(ui, &rows, more, reveal)
            }
        };
        if let Some(action) = action {
            self.list_action(ui, action);
        }
    }

    /// The instances the filter lets through, in model order.
    fn filtered(&self) -> Vec<&PartInstance> {
        let model = self.workspace.model();
        let needle = self.inspector.state.filter.trim().to_lowercase();
        if needle.is_empty() {
            return model.iter().collect();
        }
        let mut matches: HashMap<litor_model::PartId, bool> = HashMap::new();
        model
            .iter()
            .filter(|inst| {
                *matches.entry(inst.part).or_insert_with(|| {
                    let def = self.catalog.part(inst.part);
                    def.name.to_lowercase().contains(&needle)
                        || def.designation.to_lowercase().contains(&needle)
                })
            })
            .collect()
    }

    fn list_row(&self, inst: &PartInstance) -> dock::PartRow {
        dock::PartRow {
            id: inst.id,
            part: inst.part,
            name: self.catalog.part(inst.part).name.clone(),
            thumb: self.thumbnails.get(inst.part),
            selected: self.selection.contains(inst.id),
            hidden: inst.hidden,
        }
    }

    fn step_groups(&self) -> Vec<dock::StepGroup> {
        let model = self.workspace.model();
        let filtering = !self.inspector.state.filter.trim().is_empty();
        let mut by_step: HashMap<StepId, Vec<&PartInstance>> = HashMap::new();
        for inst in self.filtered() {
            by_step.entry(inst.step).or_default().push(inst);
        }
        let state = &self.inspector.state;
        let mut groups = Vec::new();
        for (index, step) in model.steps().iter().enumerate() {
            let parts = by_step.remove(&step.id).unwrap_or_default();
            if filtering && parts.is_empty() {
                continue;
            }
            let current = step.id == self.current_step;
            let open = state.is_open(step.id, current || filtering);
            let take = if state.full.contains(&step.id) { usize::MAX } else { dock::FIRST_ROWS };
            let rows = if open { parts.iter().take(take).map(|i| self.list_row(i)).collect() } else { Vec::new() };
            groups.push(dock::StepGroup {
                id: step.id,
                number: index + 1,
                name: step.name.clone(),
                current,
                open,
                parts: rows,
                total: parts.len(),
            });
        }
        groups
    }

    fn flat_rows(&self) -> (Vec<dock::PartRow>, usize) {
        let mut all: Vec<&PartInstance> = self.filtered();
        let mut names: HashMap<litor_model::PartId, String> = HashMap::new();
        for inst in &all {
            names.entry(inst.part).or_insert_with(|| self.catalog.part(inst.part).name.clone());
        }
        all.sort_by(|a, b| names[&a.part].cmp(&names[&b.part]).then(a.id.cmp(&b.id)));
        let more = all.len().saturating_sub(dock::FLAT_ROWS);
        let rows = all.into_iter().take(dock::FLAT_ROWS).map(|i| self.list_row(i)).collect();
        (rows, more)
    }

    fn list_action(&mut self, ui: &egui::Ui, action: ListAction) {
        match action {
            ListAction::Toggle(step) => {
                let current = step == self.current_step;
                let state = &mut self.inspector.state;
                let open = state.is_open(step, current);
                state.open.insert(step, !open);
            }
            ListAction::ShowAll(step) => {
                self.inspector.state.full.insert(step);
            }
            ListAction::Select(id) => {
                self.inspector.picked_in_list = true;
                let modifiers = ui.input(|i| i.modifiers);
                if modifiers.command || modifiers.shift {
                    self.selection.toggle(id);
                } else {
                    self.selection.set_one(Some(id));
                }
            }
            ListAction::MoveToStep(id, step) => {
                // A selected part carries the rest of the selection with it.
                let ids: Vec<PartInstanceId> =
                    if self.selection.contains(id) { self.selection.iter().collect() } else { vec![id] };
                let moved = ids.iter().filter(|p| self.workspace.set_part_step(**p, step)).count();
                let model = self.workspace.model();
                let name = model.step(step).map(|s| s.name.clone()).unwrap_or_default();
                let number = model.step_index(step).map_or(0, |i| i + 1);
                self.inspector.state.open.insert(step, true);
                let args: [(&str, &dyn std::fmt::Display); 3] = [("n", &moved), ("number", &number), ("name", &name)];
                self.status = if moved == 1 {
                    tf("Moved {n} part to step {number} · {name}.", &args)
                } else {
                    tf("Moved {n} parts to step {number} · {name}.", &args)
                };
            }
        }
    }

    /// Instances drawn as stand-ins because the library refused their shape,
    /// grouped by part number. Worked out once per edit.
    fn placeholder_parts(&mut self) -> Vec<(String, Vec<PartInstanceId>)> {
        let revision = self.workspace.revision();
        if let Some((at, found)) = &self.inspector.placeholders
            && *at == revision
        {
            return found.clone();
        }
        let mut refused: HashMap<litor_model::PartId, bool> = HashMap::new();
        let mut found: BTreeMap<String, Vec<PartInstanceId>> = BTreeMap::new();
        for inst in self.workspace.model().iter() {
            let bad = *refused.entry(inst.part).or_insert_with(|| {
                matches!(self.catalog.source(inst.part), litor_parts::ldraw_source::Source::Rejected { .. })
            });
            if bad {
                found.entry(self.catalog.designation(inst.part).to_owned()).or_default().push(inst.id);
            }
        }
        let found: Vec<_> = found.into_iter().collect();
        self.inspector.placeholders = Some((revision, found.clone()));
        found
    }

    // -- Selection ----------------------------------------------------------

    fn selection_tab(&mut self, ui: &mut egui::Ui) {
        // The Steps tab open and nothing selected: the step is what to edit.
        if self.step_inspector_shown() {
            self.step_inspector(ui);
            return;
        }
        let model = self.workspace.model();
        let insts: Vec<PartInstance> = self.selection.iter().filter_map(|id| model.get(id)).cloned().collect();
        if insts.is_empty() {
            if self.tool == Tool::Place {
                self.placing_view(ui);
            } else {
                self.model_view(ui);
            }
            return;
        }
        let n = insts.len();
        let first = insts[0].color;
        let same_colour = insts.iter().all(|i| i.color == first);

        // Locked: said first, and what it locks greyed below. Selecting it
        // to look at is what a lock still allows.
        let locked = model.locked_among(insts.iter().map(|i| i.id)).len();
        if locked > 0 {
            let line = if locked == n && n == 1 {
                t("Locked · select and inspect only").to_owned()
            } else if locked == n {
                tf("All {n} locked · select and inspect only", &[("n", &n)])
            } else {
                tf("{locked} of {n} locked · those are left alone", &[("locked", &locked), ("n", &n)])
            };
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                crate::ui::inspector::glyph(ui, lucide::LOCK, theme::ink_muted());
                ui.label(egui::RichText::new(line).size(theme::text::BODY).color(theme::ink_muted()));
            });
            ui.add_space(theme::space::SM);
        }

        ui.add_enabled_ui(locked < n, |ui| {
            // Colour.
            dock::group_label(ui, t("Colour"));
            let (colour, text) = if same_colour {
                let c = self.catalog.color(first);
                let in_model = self.workspace.model().iter().filter(|i| i.color == first).count();
                (Some((c.rgb, c.alpha)), format!("{} · {}", self.catalog.color_name(first), crate::ui::thousands(in_model as u64)))
            } else {
                (None, tf("Mixed — pick one to paint all {n}", &[("n", &n)]))
            };
            let field = dock::colour_field(ui, colour, &text);
            let field = if same_colour {
                field.tip(t("The colour, and how many parts in the model are in it"))
            } else {
                field
            };
            let shown = if same_colour { first } else { self.active_color };
            self.colour_popup(&field, shown, insts[0].part, same_colour.then_some(first));

            // Transform.
            let mut unit = self.inspector.state.unit;
            dock::transform_heading(ui, &mut unit);
            self.inspector.state.unit = unit;
            self.position_fields(ui, &insts);
            self.rotation_fields(ui, &insts);
            let can_reset = insts.iter().any(|i| litor_build::turn::angles(&i.placement) != [0.0; 3]);
            let mut about = self.turn_about();
            if dock::turn_about(ui, &mut about) {
                self.tool_options.turn_axis = super::viewport_chrome::TurnAxis::ALL[about.axis.min(3)];
                self.tool_options.space = about.space;
            }
            match dock::turn_buttons(ui, true, can_reset, about) {
                Some(dock::Turn::Back) => self.turn_quarters(-1),
                Some(dock::Turn::Forward) => self.turn_quarters(1),
                Some(dock::Turn::Reset) => self.reset_rotation(),
                None => {}
            }
        });
        // What Rotate turns about, while it is in hand.
        if let Some(pivot) = self.pivot_line() {
            super::kv(ui, t("Pivot"), &pivot);
        }

        // A hose: its shape, bent by its ends.
        if self.selected_flexible().is_some_and(|f| litor_build::bend::bends(f.kind)) {
            self.shape_rows(ui, locked < n);
        }

        // Placement.
        dock::group_label(ui, t("Placement"));
        self.parent_select(ui, &insts);
        ui.add_space(theme::space::XS);
        self.step_select(ui, &insts);

        // In this model.
        let same_part = insts.iter().all(|i| i.part == insts[0].part);
        if n == 1 || same_part {
            let part = insts[0].part;
            let model = self.workspace.model();
            let of_part = model.iter().filter(|i| i.part == part).count();
            dock::group_label(ui, t("In this model"));
            let line = if same_colour {
                let in_colour = model.iter().filter(|i| i.part == part && i.color == first).count();
                tf(
                    "{n} of this part · {in_colour} in {colour}",
                    &[("n", &of_part), ("in_colour", &in_colour), ("colour", &self.catalog.color_name(first))],
                )
            } else {
                tf("{n} of this part", &[("n", &of_part)])
            };
            ui.label(egui::RichText::new(line).size(theme::text::BODY).color(theme::ink()));
            ui.add_space(theme::space::XS);
            let mut grow = None;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if kit::button(ui, tf("Select all {n}", &[("n", &of_part)])).tip(t("Select every one of this part")).clicked() {
                    grow = Some(SelectBy::Type);
                }
                if same_colour
                    && ui
                        .add(ultima_egui::Button::new(t("Same colour")).ghost().size(ultima_egui::Size::Sm))
                        .tip(t("Select every one of this part in this colour"))
                        .clicked()
                {
                    grow = Some(SelectBy::TypeAndColour);
                }
            });
            if let Some(by) = grow {
                self.grow_selection(by);
            }
            // What one of it weighs: one part number, so one figure to type.
            ui.add_space(theme::space::SM);
            let row = self.weight_row(part);
            if let Some(action) = dock::weight_row(ui, &mut self.inspector.state.weight, part, &row) {
                self.weight_action(part, action);
            }
        } else {
            // Mixed parts have no one weight to type; Details has the total.
            self.inspector.state.weight.cancel();
        }
        if n > 1 {
            dock::group_label(ui, t("Together"));
            let mut group = false;
            let mut submodel = false;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                group = kit::button(ui, t("Group"))
                    .tip(t("Name these parts as a group · Cmd+G"))
                    .clicked();
                submodel = kit::button(ui, t("Make submodel"))
                    .tip(t("Put these parts in a new submodel of their own"))
                    .clicked();
            });
            if group {
                self.group_selection();
            }
            if submodel {
                self.make_submodel();
            }
        }

        // The rest, folded away.
        ui.add_space(theme::space::XL);
        kit::collapsing(ui, "litor.inspector.details", t("Details"), false, |ui| {
            if n == 1 {
                self.part_details(ui, &insts[0]);
            } else {
                self.many_details(ui, &insts);
            }
        });
    }

    /// Shape, for a selected hose: Bend takes its ends in hand, Done puts
    /// them down, and the line under it says how.
    fn shape_rows(&mut self, ui: &mut egui::Ui, editable: bool) {
        dock::group_label(ui, t("Shape"));
        let bending = self.bend.is_some();
        let mut pressed = false;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            let label = if bending { t("Done") } else { t("Bend") };
            pressed = ui
                .add_enabled_ui(editable, |ui| kit::button(ui, label))
                .inner
                .tip(t("Take the hose by its ends and drag one onto a connector"))
                .disabled_tip(t("Unlock it to bend it"))
                .clicked();
        });
        ui.add_space(theme::space::XS);
        dock::quiet(ui, if bending { t("Drag an end or a point · arrow keys turn an end · Esc when done") } else { t("Double-click to bend") });
        if pressed {
            self.run(Command::BendFlexible);
        }
        if bending {
            self.point_rows(ui);
        }
    }

    /// While bending: how many control points, the picked one, and Add,
    /// Lock and Delete for them.
    fn point_rows(&mut self, ui: &mut egui::Ui) {
        let points = self.bend_points();
        let picked = self.bend_point();
        ui.add_space(theme::space::SM);
        let count = plural(points.len(), "{n} control point", "{n} control points");
        let label = match picked {
            Some(i) => tf("Point {i} of {n}", &[("i", &(i + 1)), ("n", &points.len())]),
            None => count,
        };
        super::kv(ui, t("Points"), &label);
        let mut run: Option<Command> = None;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            if kit::button(ui, t("Add")).tip(t("Add a control point midway along the longest stretch · or Opt-click the line")).clicked() {
                run = Some(Command::AddFlexPoint);
            }
            let locked = picked.and_then(|i| points.get(i)).is_some_and(|p| p.locked);
            let lock = if locked { t("Unlock") } else { t("Lock") };
            if ui
                .add_enabled_ui(picked.is_some(), |ui| kit::button(ui, lock))
                .inner
                .tip(t("A locked point stays where it is when an end moves (L)"))
                .disabled_tip(t("Pick a control point on the hose first"))
                .clicked()
            {
                run = Some(Command::LockFlexPoint);
            }
            if ui
                .add_enabled_ui(picked.is_some(), |ui| kit::button(ui, t("Delete")))
                .inner
                .tip(t("Take the picked point away; the hose is worked out again through the rest"))
                .disabled_tip(t("Pick a control point on the hose first"))
                .clicked()
            {
                run = Some(Command::Delete);
            }
        });
        if let Some(command) = run {
            self.run(command);
        }
    }

    /// The chooser under a colour field, open while the field is.
    /// `everywhere` is the selection's one colour, which the foot of the
    /// chooser offers to replace across the model.
    fn colour_popup(&mut self, field: &egui::Response, shown: u16, part: litor_model::PartId, everywhere: Option<u16>) {
        let mut replace = false;
        let width = field.rect.width().max(232.0);
        egui::Popup::from_toggle_button_response(field)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .align(egui::RectAlign::BOTTOM_START)
            .gap(theme::space::XS)
            .width(width)
            .frame(ultima_egui::popup_frame(&field.ctx))
            .show(|ui| {
                // The popup's width is only where it starts: the group chooser
                // inside asks for all the width there is, and without a cap
                // the chooser grew to the window's and laid every swatch in
                // one row.
                ui.set_width(width);
                egui::ScrollArea::vertical()
                    .id_salt("litor.inspector.colours")
                    .max_height(380.0)
                    .show(ui, |ui| self.colour_picker(ui, shown, part));
                if let Some(colour) = everywhere {
                    kit::separator(ui);
                    let words = tf("Replace {colour} everywhere…", &[("colour", &self.catalog.color_name(colour))]);
                    if ui
                        .add(ultima_egui::Button::new(words).ghost().leading_icon(lucide::REPLACE_ALL).size(ultima_egui::Size::Sm))
                        .tip(t("Every part of this colour, made another in one go"))
                        .clicked()
                    {
                        replace = true;
                        ui.close();
                    }
                }
            });
        if replace {
            self.open_replace_colour(everywhere);
        }
    }

    /// Position, in the unit chosen. A field the selection disagrees on shows
    /// a dash and keeps each part where it is on that axis.
    fn position_fields(&mut self, ui: &mut egui::Ui, insts: &[PartInstance]) {
        let unit = self.inspector.state.unit;
        let origins: Vec<Vec3> = insts.iter().map(|i| i.origin()).collect();
        let scale = match unit {
            Unit::Studs => [LDU_PER_STUD, LDU_PER_PLATE, LDU_PER_STUD],
            Unit::Ldu => [1.0; 3],
        };
        let common = |axis: usize| {
            let v = origins[0][axis];
            origins.iter().all(|o| (o[axis] - v).abs() < 0.01).then_some(v / scale[axis])
        };
        let grid = self.settings.build.grid_studs as f64;
        let field = |name, axis: usize, suffix, speed, tip| dock::Axis {
            name,
            value: common(axis),
            suffix,
            speed,
            decimals: 2,
            editable: true,
            tip,
            why_not: "",
        };
        let fields = match unit {
            Unit::Studs => [
                field("X", 0, " st", grid, t("Across, in studs")),
                field("Y", 1, " pl", 1.0, t("Height, in plates (3 plates = 1 brick)")),
                field("Z", 2, " st", grid, t("Across, in studs")),
            ],
            Unit::Ldu => [
                field("X", 0, "", 1.0, t("Across, in LDU (20 to a stud)")),
                field("Y", 1, "", 1.0, t("Height, in LDU (8 to a plate)")),
                field("Z", 2, "", 1.0, t("Across, in LDU (20 to a stud)")),
            ],
        };
        let mixed: Vec<bool> = fields.iter().map(|f| f.value.is_none()).collect();
        if let Some(values) = dock::axes(ui, t("Position"), fields) {
            // Back to studs and plates, which is what the move speaks; an
            // axis the selection disagrees on stays where the first part is.
            let primary = self.selection.primary().and_then(|id| self.workspace.model().get(id)).map(|i| i.origin());
            let Some(anchor) = primary else { return };
            let studs = [0, 1, 2].map(|axis| {
                let ldu = if mixed[axis] { anchor[axis] } else { values[axis] * scale[axis] };
                ldu / [LDU_PER_STUD, LDU_PER_PLATE, LDU_PER_STUD][axis]
            });
            self.apply_transform(crate::ui::build::TransformAction::SetPosition(studs));
        }
    }

    /// Rotation: the part's turn about each world axis, in degrees, any of
    /// them typed or dragged to any angle. A value the selection disagrees
    /// on shows a dash and leaves each part's own alone.
    fn rotation_fields(&mut self, ui: &mut egui::Ui, insts: &[PartInstance]) {
        let angles: Vec<[f64; 3]> = insts.iter().map(|i| litor_build::turn::angles(&i.placement)).collect();
        let common = |axis: usize| {
            let v = angles[0][axis];
            // To a hundredth of a degree, which is all the field shows.
            angles.iter().all(|a| (a[axis] - v).abs() < 0.01).then_some(((v * 100.0).round() / 100.0 + 0.0) as f32)
        };
        let field = |name, axis: usize| dock::Axis {
            name,
            value: common(axis),
            suffix: "°",
            speed: 1.0,
            decimals: 2,
            editable: true,
            tip: t("The turn about this world axis, in degrees · type any angle"),
            why_not: "",
        };
        let fields = [field("X", 0), field("Y", 1), field("Z", 2)];
        let shown = fields.map(|f| f.value);
        let Some(values) = dock::axes(ui, t("Rotation"), fields) else { return };
        // Only the axes that were changed; each part keeps its own value on
        // the others, so a selection that disagrees is not flattened.
        let changed: Vec<Option<f64>> = (0..3)
            .map(|k| shown[k].filter(|was| (values[k] - was).abs() > 1e-4).map(|_| f64::from(values[k])))
            .collect();
        if changed.iter().all(Option::is_none) {
            return;
        }
        let model = self.workspace.model();
        let moves: Vec<(PartInstanceId, Placement)> = self
            .selection
            .iter()
            .filter_map(|id| {
                let inst = model.get(id)?;
                let mut to = litor_build::turn::angles(&inst.placement);
                for k in 0..3 {
                    if let Some(v) = changed[k] {
                        to[k] = v;
                    }
                }
                Some((id, litor_build::turn::with_angles(inst.placement, to)))
            })
            .collect();
        let r = self.workspace.transform_many(&self.catalog, &moves);
        self.report(r, t("Rotation set."));
    }

    /// Turn every selected part about its own origin by quarter turns, about
    /// the axis the Turn about row chose, as one gesture.
    fn turn_quarters(&mut self, quarters: i32) {
        let about = self.turn_about();
        let view = self.view_axis();
        let degrees = 90.0 * f64::from(quarters);
        let model = self.workspace.model();
        let moves: Vec<(PartInstanceId, Placement)> = self
            .selection
            .iter()
            .filter_map(|id| {
                let inst = model.get(id)?;
                let to = if about.axis == 3 {
                    // About the line of sight, through the part's own origin.
                    let at = Vec3::from(inst.placement.transform().translation());
                    litor_build::pivot::turned_about(inst.placement, at, view, degrees.to_radians() as f32)
                } else {
                    litor_build::turn::turned(inst.placement, about.axis, degrees, about.space)
                };
                Some((id, to))
            })
            .collect();
        // The next part placed turns with the last one turned about Y, as R
        // and Shift+R always did.
        if about.is_yaw() {
            self.active_orient = if quarters < 0 { self.active_orient.yaw_ccw() } else { self.active_orient.yaw_cw() };
        }
        let r = self.workspace.transform_many(&self.catalog, &moves);
        let ok = if quarters < 0 {
            tf("Turned -90° about {axis}.", &[("axis", &about.axis_name())])
        } else {
            tf("Turned +90° about {axis}.", &[("axis", &about.axis_name())])
        };
        self.report(r, &ok);
    }

    /// What the turn buttons turn about, which is what Rotate's ring does.
    fn turn_about(&self) -> dock::TurnAbout {
        dock::TurnAbout { axis: self.tool_options.turn_axis.index(), space: self.tool_options.space }
    }

    /// Back to no rotation, where each part stands: on the grid or off it.
    fn reset_rotation(&mut self) {
        let model = self.workspace.model();
        let moves: Vec<(PartInstanceId, Placement)> = self
            .selection
            .iter()
            .filter_map(|id| {
                let inst = model.get(id)?;
                Some((id, litor_build::turn::with_angles(inst.placement, [0.0; 3])))
            })
            .collect();
        let r = self.workspace.transform_many(&self.catalog, &moves);
        self.report(r, t("Rotation reset."));
    }

    fn parent_select(&mut self, ui: &mut egui::Ui, insts: &[PartInstance]) {
        let model = self.workspace.model();
        let first = insts[0].submodel;
        let common = insts.iter().all(|i| i.submodel == first).then_some(first);
        let name_of = |id: SubmodelId| {
            model.submodel(id).map_or_else(|| "?".to_owned(), |s| {
                if id == SubmodelId::ROOT { t("Model").to_owned() } else { tf("{name} (submodel)", &[("name", &s.name)]) }
            })
        };
        let selected = common.map_or_else(|| t("Mixed").to_owned(), name_of);
        let tree: Vec<(SubmodelId, String)> = model
            .submodel_tree()
            .into_iter()
            .map(|(id, depth)| {
                let name = model.submodel(id).map_or("?", |s| s.name.as_str());
                let name = if id == SubmodelId::ROOT { t("Model") } else { name };
                (id, format!("{}{name}", "  ".repeat(depth)))
            })
            .collect();
        let mut chosen = None;
        dock::labelled(ui, t("Parent"), |ui| {
            kit::ComboBox::from_id_salt("litor.inspector.parent")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (id, label) in &tree {
                        if kit::selectable_label(ui, common == Some(*id), label.as_str()).clicked() {
                            chosen = Some(*id);
                        }
                    }
                })
                .response
                .tip(t("The submodel it belongs to"));
        });
        if let Some(to) = chosen
            && common != Some(to)
        {
            let ids: Vec<PartInstanceId> = self.selection.iter().collect();
            let moved = self.workspace.set_part_submodel(&ids, to);
            self.rebuild_rig_quietly();
            let into = name_of_owned(self.workspace.model(), to);
            let args: [(&str, &dyn std::fmt::Display); 2] = [("n", &moved), ("name", &into)];
            self.status = if moved == 1 {
                tf("Moved {n} part into {name}.", &args)
            } else {
                tf("Moved {n} parts into {name}.", &args)
            };
        }
    }

    fn step_select(&mut self, ui: &mut egui::Ui, insts: &[PartInstance]) {
        let model = self.workspace.model();
        let first = insts[0].step;
        let common = insts.iter().all(|i| i.step == first).then_some(first);
        let steps: Vec<(StepId, String)> = model
            .steps()
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, format!("{} · {}", i + 1, s.name)))
            .collect();
        let selected = common
            .and_then(|id| steps.iter().find(|(s, _)| *s == id))
            .map_or_else(|| t("Mixed").to_owned(), |(_, label)| label.clone());
        let mut chosen = None;
        dock::labelled(ui, t("Step"), |ui| {
            kit::ComboBox::from_id_salt("litor.inspector.step")
                .selected_text(selected)
                .show_ui(ui, |ui| {
                    for (id, label) in &steps {
                        if kit::selectable_label(ui, common == Some(*id), label.as_str()).clicked() {
                            chosen = Some(*id);
                        }
                    }
                })
                .response
                .tip(t("The step that brings it in"));
        });
        if let Some(to) = chosen {
            let ids: Vec<PartInstanceId> = self.selection.iter().collect();
            let moved = ids.iter().filter(|id| self.workspace.set_part_step(**id, to)).count();
            if moved > 0 {
                self.status = plural(moved, "Moved {n} part to another step.", "Moved {n} parts to another step.");
            }
        }
    }

    /// A new submodel holding the selection, inside the one they share.
    fn make_submodel(&mut self) {
        let model = self.workspace.model();
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let first = ids.first().and_then(|id| model.get(*id)).map(|i| i.submodel);
        let parent = first.filter(|p| ids.iter().all(|id| model.get(*id).is_some_and(|i| i.submodel == *p)));
        let name = tf("Submodel {n}", &[("n", &model.submodels().len())]);
        let id = self.workspace.add_submodel(name.clone(), parent);
        let moved = self.workspace.set_part_submodel(&ids, id);
        self.rebuild_rig_quietly();
        let args: [(&str, &dyn std::fmt::Display); 2] = [("name", &name), ("n", &moved)];
        self.status = if moved == 1 {
            tf("Made '{name}' from {n} part.", &args)
        } else {
            tf("Made '{name}' from {n} parts.", &args)
        };
    }

    fn part_details(&self, ui: &mut egui::Ui, inst: &PartInstance) {
        let def = self.catalog.part(inst.part);
        match inst.grid() {
            Some((pos, orient)) => {
                super::kv(ui, t("Position"), &super::grid_label(pos));
                super::kv_explained(
                    ui,
                    t("· in LDU"),
                    &format!("{}, {}, {}", pos.x, pos.y, pos.z),
                    t("LDraw units: 20 LDU = 1 stud across, 8 LDU = 1 plate high"),
                );
                super::kv(ui, t("Rotation"), &orient.label());
            }
            None => {
                let o = inst.origin();
                super::kv(ui, t("Position"), &format!("{:.1}, {:.1}, {:.1} LDU", o.x, o.y, o.z));
                super::kv(ui, t("Rotation"), t("free"));
            }
        }
        super::kv_explained(ui, t("Top studs"), &def.top_stud_count().to_string(), t("Studs on top, for other parts to press onto"));
        super::kv(ui, t("Category"), self.catalog.category_of(inst.part));
        if self.catalog.has_availability() {
            let made = match self.catalog.colors_for(inst.part) {
                Some((codes, litor_parts::availability::Source::Exact | litor_parts::availability::Source::BrickLink)) => tf("{n} colours", &[("n", &codes.len())]),
                Some((codes, litor_parts::availability::Source::Variant)) => {
                    tf("{n} colours (base part)", &[("n", &codes.len())])
                }
                None => t("not in the catalogue").to_owned(),
            };
            super::kv(ui, t("Made in"), &made);
        }
        super::kv(ui, t("Geometry"), t(self.catalog.source(inst.part).label()));
    }

    fn many_details(&self, ui: &mut egui::Ui, insts: &[PartInstance]) {
        let model = self.workspace.model();
        let weight: f32 =
            insts.iter().map(|i| litor_build::analyze::effective_weight_g(model, &*self.catalog, i.part)).sum();
        super::kv(ui, t("Weight"), &super::format_weight(weight));
        let bounds = insts
            .iter()
            .map(|i| i.aabb(self.catalog.size(i.part).extent()))
            .reduce(|a, b| a.union(b));
        if let Some(b) = bounds {
            let size = Vec3::from(b.max) - Vec3::from(b.min);
            super::kv(
                ui,
                t("Size"),
                &tf(
                    "{w} × {d} studs, {h} plates",
                    &[
                        ("w", &format!("{:.0}", size.x / 20.0)),
                        ("d", &format!("{:.0}", size.z / 20.0)),
                        ("h", &format!("{:.0}", size.y / 8.0)),
                    ],
                ),
            );
        }
        let steps: Vec<usize> = insts.iter().filter_map(|i| model.part_step_index(i)).collect();
        if let (Some(a), Some(b)) = (steps.iter().min(), steps.iter().max()) {
            let value = if a == b { format!("{}", a + 1) } else { tf("{a} to {b}", &[("a", &(a + 1)), ("b", &(b + 1))]) };
            super::kv(ui, t("Steps"), &value);
        }
    }

    /// One part definition's weight, as the Weight row shows it.
    fn weight_row(&self, part: litor_model::PartId) -> dock::WeightRow {
        let def = self.catalog.part(part);
        let set = self.workspace.model().weight_override(part);
        dock::WeightRow {
            grams: set.unwrap_or(def.weight_g),
            catalog_g: def.weight_g,
            grade: t(def.weight_grade.label()).to_owned(),
            set: set.is_some(),
            unit: self.settings.analyze.weight,
        }
    }

    /// Set a part definition's weight, or put the catalog's back. One undo.
    pub(super) fn weight_action(&mut self, part: litor_model::PartId, action: dock::WeightAction) {
        let grams = match action {
            dock::WeightAction::Set(g) => Some(g),
            dock::WeightAction::Reset => None,
        };
        let designation = self.catalog.designation(part).to_owned();
        match self.workspace.set_part_weight(part, grams) {
            Ok(true) => {
                self.status = match grams {
                    Some(g) => tf(
                        "{part} now weighs {weight} in this model.",
                        &[("part", &designation), ("weight", &dock::weight_text(g, self.settings.analyze.weight))],
                    ),
                    None => tf("{part} weighs what the catalog says again.", &[("part", &designation)]),
                };
            }
            Ok(false) => {}
            Err(_) => self.status = dock::WeightProblem::NotPositive.note().to_owned(),
        }
    }

    /// Nothing selected: the model as a whole.
    fn model_view(&self, ui: &mut egui::Ui) {
        let a = &self.analysis;
        let model = self.workspace.model();
        dock::group_label(ui, t("Model"));
        super::kv(ui, t("Parts"), &crate::ui::thousands(a.part_count as u64));
        super::kv(ui, t("Steps"), &model.steps().len().to_string());
        super::kv(ui, t("Submodels"), &model.submodels().len().saturating_sub(1).to_string());
        super::kv(ui, t("Weight"), &super::format_weight(a.total_weight_g));
        super::kv(ui, t("Balance"), t(a.balance.label()));
        ui.add_space(theme::space::XL);
        dock::quiet(ui, t("Select a part to edit it, or pick one in Parts to place it."));
    }

    /// Nothing selected, a part armed: the colour it goes down in.
    fn placing_view(&mut self, ui: &mut egui::Ui) {
        dock::group_label(ui, t("Colour"));
        let c = self.catalog.color(self.active_color);
        let field = dock::colour_field(ui, Some((c.rgb, c.alpha)), self.catalog.color_name(self.active_color))
            .tip(t("The colour it is placed in"));
        self.colour_popup(&field, self.active_color, self.active_part, None);
        ui.add_space(theme::space::XL);
        dock::quiet(ui, super::Tool::Place.hint());
    }

    // -- Connections --------------------------------------------------------

    fn connections_tab(&mut self, ui: &mut egui::Ui) {
        let Some(id) = self.selection.single() else {
            dock::quiet(ui, t(dock::CONNECTIONS_NOTE));
            ui.add_space(theme::space::XL);
            let text = if self.selection.is_empty() {
                t("Select a part to see what it is joined to, touching and overlapping.")
            } else {
                t("Select one part to see what it is joined to.")
            };
            dock::quiet(ui, text);
            return;
        };
        self.refresh_contacts();
        let rows = self.connection_rows(id);
        if let Some(action) = dock::connections(ui, &rows) {
            self.connection_action(action);
        }
    }

    /// Act on a connection row's button. Every decision is one undo step.
    fn connection_action(&mut self, action: ConnectionAction) {
        let name = |app: &Self, id: PartInstanceId| {
            app.workspace.model().get(id).map_or_else(
                || dock::instance_label(id),
                |i| format!("{} {}", app.catalog.part(i.part).name, dock::instance_label(id)),
            )
        };
        match action {
            ConnectionAction::Select(other) => self.selection.set_one(Some(other)),
            ConnectionAction::Seat(part, by) => self.seat(part, Vec3::from(by)),
            ConnectionAction::Reject(a, b) => {
                self.side_edit("reject", 0);
                let now = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                self.rig_edits.connections.reject(a, b, now);
                self.touched();
                self.status = tf("Rejected — {name} will not be suggested with this part again.", &[("name", &name(self, b))]);
            }
            ConnectionAction::Restore(a, b) => {
                self.side_edit("restore", 0);
                self.rig_edits.connections.restore(a, b);
                self.touched();
                self.status = tf("Restored — {name} can be suggested again.", &[("name", &name(self, b))]);
            }
            ConnectionAction::Lock(a, b, locked) => {
                self.side_edit(if locked { "lock" } else { "unlock" }, 0);
                self.rig_edits.connections.set_locked(a, b, locked);
                self.touched();
                self.status = if locked { t("Connection locked.") } else { t("Connection unlocked.") }.to_owned();
            }
            ConnectionAction::Disconnect(a, b) => {
                if self.rig_edits.connections.is_locked(a, b) {
                    self.status = t("That connection is locked — unlock it first.").to_owned();
                    return;
                }
                // Lifting the part takes it off everything it sits on, so a
                // lock it has with a third part counts too.
                if self.rig_edits.connections.locked.iter().any(|&(x, y)| x == a || y == a) {
                    self.status = t("This part has a locked connection — unlock it first.").to_owned();
                    return;
                }
                match self.workspace.disconnect_move(a, b) {
                    Some(by) => {
                        let Some(inst) = self.workspace.model().get(a) else { return };
                        let to = Placement::from_transform(inst.transform().translated(by));
                        let r = self.workspace.transform_many(&self.catalog, &[(a, to)]);
                        self.report(r, t("Disconnected: lifted clear of its studs."));
                    }
                    None => self.status = t("Only a stud joint can be pulled apart here.").to_owned(),
                }
            }
            ConnectionAction::MoveApart(a, b) => match self.workspace.apart_move(&self.catalog, a, b) {
                Some(by) => {
                    let Some(inst) = self.workspace.model().get(a) else { return };
                    let to = Placement::from_transform(inst.transform().translated(by));
                    let r = self.workspace.transform_many(&self.catalog, &[(a, to)]);
                    let ok = tf("Moved apart: {ldu} LDU, clear of {name}.", &[("ldu", &by.length().round()), ("name", &name(self, b))]);
                    self.report(r, &ok);
                }
                None => self.status = t("No move of a few steps takes it clear. Move it by hand.").to_owned(),
            },
        }
    }

    /// Work out the rig's contact links, once per edit and only while the
    /// Connections tab is open: the rig is the one place contact is found.
    fn refresh_contacts(&mut self) {
        let revision = self.workspace.revision();
        if self.inspector.contacts.as_ref().is_some_and(|(at, _)| *at == revision) || self.gizmo_drag.is_some() {
            return;
        }
        let keep = |l: &&litor_build::rig::Link| {
            l.kind == LinkKind::Contact
                || matches!(l.verdict, LinkVerdict::Inferred | LinkVerdict::Touching | LinkVerdict::Shallow)
        };
        let links: Vec<litor_build::rig::Link> = if self.rig_at == revision {
            self.rig.links.iter().filter(keep).copied().collect()
        } else {
            let started = std::time::Instant::now();
            let rig = self.workspace.rig_edited(&self.catalog, self.held_part, &self.rig_edits);
            self.diag.timings.record("contacts", started.elapsed());
            rig.links.iter().filter(keep).copied().collect()
        };
        self.inspector.contacts = Some((revision, links));
    }

    /// Parts a small move would join, once per edit or decision. Pairs the
    /// builder rejected are not among them.
    fn seatings_now(&mut self) -> Vec<Seating> {
        let revision = self.workspace.revision();
        let decisions = &self.rig_edits.connections;
        let stale = self.inspector.seatings.as_ref().is_none_or(|(at, d, _)| *at != revision || d != decisions);
        if stale && self.gizmo_drag.is_none() {
            self.inspector.seatings = Some((revision, decisions.clone(), self.workspace.seatings_with(decisions)));
        }
        self.inspector.seatings.as_ref().map(|(_, _, s)| s.clone()).unwrap_or_default()
    }

    /// Everything the engine says about one part and its neighbours.
    fn connection_rows(&mut self, id: PartInstanceId) -> Vec<ConnectionRow> {
        self.refresh_inspection();
        let seatings = self.seatings_now();
        let model = self.workspace.model();
        let title = |other: PartInstanceId| {
            model.get(other).map_or_else(
                || dock::instance_label(other),
                |i| format!("{}  {}", self.catalog.part(i.part).name, dock::instance_label(other)),
            )
        };
        let decisions = &self.rig_edits.connections;
        let mut rows = Vec::new();
        let row = |relation, other: PartInstanceId, meta: String, actions: Vec<RowButton>| ConnectionRow {
            relation,
            title: title(other),
            meta,
            other: Some(other),
            actions,
            locked: false,
        };

        // Candidates: this part's own seating, one row per part it would
        // meet, and any loose part that would be seated onto this one.
        for s in seatings.iter().filter(|s| s.part == id || s.with.contains(&id)) {
            let d = s.by.length();
            let others: Vec<PartInstanceId> = if s.part == id { s.with.clone() } else { vec![s.part] };
            for other in others {
                let d = format!("{d:.1}");
                let move_tip = if s.part == id {
                    tf("Move it {d} LDU so the connectors meet", &[("d", &d)])
                } else {
                    tf("Move that part {d} LDU so the connectors meet", &[("d", &d)])
                };
                rows.push(row(
                    Relation::ToReview,
                    other,
                    tf("Candidate · connectors stop {d} LDU short · {n} agree on the move", &[("d", &d), ("n", &s.agreeing)]),
                    vec![
                        RowButton::new(
                            "Connect",
                            move_tip,
                            ConnectionAction::Seat(s.part, s.by.to_array()),
                        ),
                        RowButton::new(
                            "Reject",
                            t("These two do not go together: stop suggesting it"),
                            ConnectionAction::Reject(id, other),
                        ),
                    ],
                ));
            }
        }

        let mut joined = std::collections::HashSet::new();
        let mut touching = std::collections::HashSet::new();
        if let Some((_, inspection)) = &self.inspection {
            for r in inspection.relations.iter().filter(|r| r.parts.0 == id || r.parts.1 == id) {
                let other = if r.parts.0 == id { r.parts.1 } else { r.parts.0 };
                match r.state {
                    RelationState::Confirmed => {
                        joined.insert(other);
                        let locked = decisions.is_locked(id, other);
                        let lock = if locked {
                            RowButton::new("Unlock", t("Let this connection be taken apart again"), ConnectionAction::Lock(id, other, false))
                        } else {
                            RowButton::new("Lock", t("Keep this connection: neither Disconnect nor moving one part alone takes it apart"), ConnectionAction::Lock(id, other, true))
                        };
                        let disconnect = if locked {
                            RowButton::unavailable("Disconnect", t("Locked — unlock it first"), ConnectionAction::Disconnect(id, other))
                        } else if r.studs_only() {
                            RowButton::new("Disconnect", t("Lift this part clear of the studs that join them"), ConnectionAction::Disconnect(id, other))
                        } else {
                            RowButton::unavailable(
                                "Disconnect",
                                t("Only a stud joint can be pulled apart here — slide a pin or axle out by hand"),
                                ConnectionAction::Disconnect(id, other),
                            )
                        };
                        rows.push(ConnectionRow { locked, ..row(Relation::Connected, other, r.explain(), vec![lock, disconnect]) });
                    }
                    // Connectors near each other that the engine turned
                    // down hold nothing: contact, with the reason.
                    RelationState::Rejected => {
                        touching.insert(other);
                        rows.push(row(Relation::Contact, other, near_but_not_seated(r), Vec::new()));
                    }
                }
            }
            for c in inspection.collisions.iter().filter(|c| c.parts.0 == id || c.parts.1 == id) {
                let other = if c.parts.0 == id { c.parts.1 } else { c.parts.0 };
                rows.push(row(
                    Relation::Collision,
                    other,
                    tf("Overlaps by up to {d} LDU · the bodies intersect", &[("d", &format!("{:.1}", c.depth))]),
                    vec![RowButton::new(
                        "Move apart",
                        t("Nudge this part out of it, a stud or a plate at a time, the shortest way"),
                        ConnectionAction::MoveApart(id, other),
                    )],
                ));
            }
        }

        if let Some((at, links)) = &self.inspector.contacts
            && *at == self.workspace.revision()
        {
            for l in links.iter().filter(|l| l.parts.0 == id || l.parts.1 == id) {
                let other = if l.parts.0 == id { l.parts.1 } else { l.parts.0 };
                if joined.contains(&other) || !touching.insert(other) {
                    continue;
                }
                let meta = match l.verdict {
                    LinkVerdict::Shallow => t("Joint parts meet, but neither goes into the other"),
                    LinkVerdict::Inferred => t("Touching · no connector between them; nothing else holds it"),
                    _ => t("Touching · no connector between them; built together in one assembly"),
                };
                rows.push(row(Relation::Contact, other, meta.to_owned(), Vec::new()));
            }
        }

        // What the builder said no to.
        for (other, when) in decisions.rejected_with(id) {
            rows.push(row(
                Relation::Rejected,
                other,
                dock::rejected_on(when),
                vec![RowButton::new("Restore", t("Let these two be suggested together again"), ConnectionAction::Restore(id, other))],
            ));
        }
        rows
    }

    /// Move a part by a little, so its connectors meet. One undoable edit.
    fn seat(&mut self, id: PartInstanceId, by: Vec3) {
        let Some(inst) = self.workspace.model().get(id) else { return };
        let to = Placement::from_transform(inst.transform().translated(by));
        let r = self.workspace.transform_many(&self.catalog, &[(id, to)]);
        self.report(r, t("Seated: its connectors meet."));
    }
}

/// Why connectors close together hold nothing, for a contact row.
fn near_but_not_seated(r: &litor_build::connect::Relation) -> String {
    let mut out = t("Connectors near, none seated").to_owned();
    if r.misaligned > 0 {
        out.push_str(&tf(" · {n} misaligned", &[("n", &r.misaligned)]));
    }
    if r.occupied > 0 {
        out.push_str(&tf(" · {n} already taken", &[("n", &r.occupied)]));
    }
    out
}

/// A submodel's name for the status bar.
fn name_of_owned(model: &litor_model::Model, id: SubmodelId) -> String {
    if id == SubmodelId::ROOT {
        return t("the model").to_owned();
    }
    model.submodel(id).map_or_else(|| "?".to_owned(), |s| s.name.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_part_turned_about_y_reads_as_that_turn_alone() {
        let mut inst = PartInstance::on_grid(
            PartInstanceId(1),
            litor_model::PartId(0),
            4,
            litor_model::Pos::new(0, 0, 0),
            litor_model::Orientation::IDENTITY.yaw_cw(),
            StepId::FIRST,
        );
        assert_eq!(litor_build::turn::angles(&inst.placement), [0.0, 90.0, 0.0]);
        inst.placement = Placement::Grid { pos: litor_model::Pos::new(0, 0, 0), orient: litor_model::Orientation::IDENTITY };
        assert_eq!(litor_build::turn::angles(&inst.placement), [0.0, 0.0, 0.0]);
    }
}
