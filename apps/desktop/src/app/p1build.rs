//! BUILD productivity: advanced selection, the viewport's context menu,
//! mirror and replace — the app side of `litor_build::{select, mirror,
//! replace}`.

use crate::ui::kit::{self, Tip};
use litor_build::{mirror, replace};
use litor_build::select::{self, SelectBy};
use litor_model::PartInstanceId;

use super::command::{Axis, Command};
use super::{LitorApp, Shown, Tab};

/// Where a mirror's plane sits.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MirrorPlane {
    /// The middle of everything that is not selected: the body an arm hangs
    /// off, which is what "mirror this arm to the other side" means.
    RestOfModel,
    /// The middle of the selection itself.
    Selection,
    /// The world's own plane through the origin.
    World,
}

impl MirrorPlane {
    pub const ALL: [Self; 3] = [Self::RestOfModel, Self::Selection, Self::World];

    pub fn label(self) -> &'static str {
        match self {
            Self::RestOfModel => "model centre",
            Self::Selection => "selection centre",
            Self::World => "origin",
        }
    }
}

/// An edit worked out and shown, waiting for Apply.
///
/// Mirror and Replace both change many parts at once in ways that are easy
/// to get wrong by a plane or a part number, so both show their result as
/// ghosts first (PRD §6, §7: "Preview before commit").
#[derive(Debug, Clone)]
pub struct Preview {
    pub title: String,
    /// Lines under the title; `true` marks a warning.
    pub notes: Vec<(String, bool)>,
    pub ghosts: Vec<litor_model::PartInstance>,
    pub apply: PreviewApply,
    /// How to work it out again with a different option.
    pub redo: Option<Redo>,
    /// The workspace revision it was worked out at. A preview of a model
    /// that has since changed is a preview of nothing.
    pub at: u64,
    /// What it would run into, worked out before Apply rather than by it.
    pub clashes: litor_build::Clashes,
}

#[derive(Debug, Clone)]
pub enum PreviewApply {
    /// New parts, made from `sources`.
    Add { parts: Vec<litor_model::PartInstance>, sources: Vec<PartInstanceId> },
    /// The same ids, changed.
    Replace(Vec<litor_model::PartInstance>),
}

#[derive(Debug, Clone, Copy)]
pub enum Redo {
    Mirror { axis: Axis, copy: bool, plane: MirrorPlane },
}

/// What the connection engine and the collision test say about the model,
/// worked out once per edit.
#[derive(Debug, Default)]
pub struct Inspection {
    pub relations: Vec<litor_build::connect::Relation>,
    pub collisions: Vec<litor_build::Collision>,
}

impl LitorApp {
    /// Bring the inspection up to date, unless a drag is under way — it is
    /// O(model) and a drag changes the model every frame.
    pub(super) fn refresh_inspection(&mut self) {
        let revision = self.workspace.revision();
        if self.inspection.as_ref().is_some_and(|(at, _)| *at == revision) || self.gizmo_drag.is_some() {
            return;
        }
        let exempt: std::collections::HashSet<_> = self
            .rig
            .links
            .iter()
            .filter(|l| select::is_confirmed(l.verdict))
            .map(|l| litor_build::rig::pair(l.parts.0, l.parts.1))
            .collect();
        let started = std::time::Instant::now();
        let inspection = Inspection {
            relations: self.workspace.relations(),
            collisions: self.workspace.collisions(&self.catalog, &exempt),
        };
        self.diag.timings.record("connections and collisions", started.elapsed());
        self.inspection = Some((revision, inspection));
    }

    /// The inspector's connection and collision rows for one part.
    pub(super) fn inspect_part(&mut self, ui: &mut egui::Ui, id: PartInstanceId) {
        self.refresh_inspection();
        let Some((_, inspection)) = &self.inspection else { return };
        let name = |other: PartInstanceId| {
            self.workspace
                .model()
                .get(other)
                .map(|i| self.catalog.designation(i.part).to_owned())
                .unwrap_or_default()
        };
        let mine: Vec<_> = inspection.relations.iter().filter(|r| r.parts.0 == id || r.parts.1 == id).collect();
        let hits: Vec<_> = inspection.collisions.iter().filter(|c| c.parts.0 == id || c.parts.1 == id).collect();
        let mut pick: Option<PartInstanceId> = None;

        ui.add_space(crate::theme::space::SM);
        crate::theme::label(ui, "connections");
        if mine.is_empty() {
            ui.label(egui::RichText::new("None found").size(crate::theme::text::LABEL).color(crate::theme::INK_MUTED));
        }
        for r in mine.iter().take(12) {
            let other = if r.parts.0 == id { r.parts.1 } else { r.parts.0 };
            let color = match r.state {
                litor_build::connect::RelationState::Confirmed => crate::theme::INK,
                litor_build::connect::RelationState::Rejected => crate::theme::INK_MUTED,
            };
            let text = format!("{} — {}", name(other), r.explain());
            if ui
                .add(egui::Label::new(egui::RichText::new(text).size(crate::theme::text::LABEL).color(color)).sense(egui::Sense::click()))
                .tip("Click to select it")
                .clicked()
            {
                pick = Some(other);
            }
        }
        if !hits.is_empty() {
            ui.add_space(crate::theme::space::XS);
            crate::theme::label(ui, "collisions");
            for c in hits.iter().take(12) {
                let other = if c.parts.0 == id { c.parts.1 } else { c.parts.0 };
                let text = format!("{} — {}", name(other), c.reason);
                if ui
                    .add(
                        egui::Label::new(egui::RichText::new(text).size(crate::theme::text::LABEL).color(crate::theme::BAD))
                            .sense(egui::Sense::click()),
                    )
                    .clicked()
                {
                    pick = Some(other);
                }
            }
        }
        if let Some(other) = pick {
            self.selection.set_one(Some(other));
        }
    }

    /// Outlines of every colliding pair, for the overlay.
    pub(super) fn collision_lines(&self) -> Vec<litor_render::LineVertex> {
        let Some((_, inspection)) = &self.inspection else { return Vec::new() };
        let model = self.workspace.model();
        let mut lines = Vec::new();
        let color = [0.93, 0.24, 0.24, 1.0];
        for c in &inspection.collisions {
            for id in [c.parts.0, c.parts.1] {
                let Some(inst) = model.get(id) else { continue };
                let b = inst.aabb(self.catalog.size(inst.part).extent());
                let (lo, hi) = (glam::Vec3::from(b.min), glam::Vec3::from(b.max));
                let corner = |i: usize| {
                    glam::Vec3::new(
                        if i & 1 == 0 { lo.x } else { hi.x },
                        if i & 2 == 0 { lo.y } else { hi.y },
                        if i & 4 == 0 { lo.z } else { hi.z },
                    )
                };
                for i in 0..8usize {
                    for bit in [1usize, 2, 4] {
                        if i & bit == 0 {
                            lines.push(litor_render::LineVertex::new(corner(i), color));
                            lines.push(litor_render::LineVertex::new(corner(i | bit), color));
                        }
                    }
                }
            }
        }
        lines
    }

    /// The rig as the model stands now, read afresh only when the model has
    /// changed since `self.rig` was.
    ///
    /// Not stored back: rebuilding `self.rig` forgets the pose, and asking
    /// "what is connected to this" must not unpose the model.
    pub(super) fn current_rig(&self) -> std::borrow::Cow<'_, litor_build::rig::Rig> {
        if self.rig_at == self.workspace.revision() {
            std::borrow::Cow::Borrowed(&self.rig)
        } else {
            std::borrow::Cow::Owned(self.workspace.rig_edited(&self.catalog, self.held_part, &self.rig_edits))
        }
    }

    /// Select everything like what is already selected.
    ///
    /// Modes that ask about the selection add to it, so a seed is never
    /// dropped; modes that do not — visible, hidden, a step range — replace
    /// it, because what was selected has nothing to do with the answer.
    pub(super) fn grow_selection(&mut self, by: SelectBy) {
        let seeds: Vec<PartInstanceId> = self.selection.iter().collect();
        let rig = by.needs_rig().then(|| self.current_rig());
        let found = select::select(self.workspace.model(), rig.as_deref(), &seeds, by);
        drop(rig);
        let model = self.workspace.model();
        // What is not on screen is not selected — except when hidden parts
        // are exactly what was asked for.
        let found: Vec<PartInstanceId> = if by == SelectBy::Hidden {
            found
        } else {
            found
                .into_iter()
                .filter(|id| model.get(*id).is_some_and(|i| matches!(self.shown(i), Shown::Solid)))
                .collect()
        };
        if !by.needs_seed() {
            self.selection.clear();
        }
        self.selection.extend(found.iter().copied());
        self.status = format!("{} — {} parts selected.", by.label(), self.selection.len());
        // In a model held together throughout, "connected" is nearly all of
        // it. Say which selection picks out one piece instead.
        let total = self.workspace.model().len();
        if by == SelectBy::Connected && total > 0 && self.selection.len() * 2 > total {
            self.status.push_str(" Most of the model is joined to it — for one limb or piece, use Same rigid body or Same joint branch.");
        }
    }

    /// Right-click on a part that is not selected selects it, so the menu
    /// that opens is about what was clicked.
    pub(super) fn select_for_context(&mut self, hit: Option<PartInstanceId>) {
        if let Some(id) = hit
            && !self.selection.contains(id)
        {
            self.selection.set_one(Some(id));
        }
    }

    /// The viewport's right-click menu.
    pub(super) fn context_menu(&mut self, ui: &mut egui::Ui) {
        let mut pressed: Option<Command> = None;
        let mut item = |app: &Self, ui: &mut egui::Ui, command: Command| {
            if app.command_item(ui, command) {
                pressed = Some(command);
                ui.close();
            }
        };
        kit::menu_button(ui, "Select", |ui| {
            for by in SelectBy::SIMPLE {
                item(self, ui, Command::Select(by));
            }
            item(self, ui, Command::SelectThroughStep);
        });
        if self.tab == Tab::Build {
            kit::menu_button(ui, "Mirror", |ui| {
                for axis in Axis::ALL {
                    item(self, ui, Command::MirrorCopy(axis));
                }
                kit::separator(ui);
                for axis in Axis::ALL {
                    item(self, ui, Command::MirrorInPlace(axis));
                }
            });
            item(self, ui, Command::Replace);
            kit::separator(ui);
            item(self, ui, Command::Duplicate);
            item(self, ui, Command::Copy);
            item(self, ui, Command::Delete);
        }
        kit::separator(ui);
        item(self, ui, Command::Hide);
        item(self, ui, Command::Isolate);
        item(self, ui, Command::ShowAll);
        item(self, ui, Command::FrameModel);
        if let Some(command) = pressed {
            self.run(command);
        }
    }

    /// The inspector for a selection of more than one part: what it is made
    /// of, as a whole. One part's details for a selection of two thousand
    /// read as if only that one were selected.
    pub(super) fn inspect_many(&mut self, ui: &mut egui::Ui) {
        use std::collections::HashMap;
        let model = self.workspace.model();
        let mut kinds: HashMap<litor_model::PartId, usize> = HashMap::new();
        let mut colors: HashMap<u16, usize> = HashMap::new();
        let mut weight = 0.0f32;
        let mut steps: Option<(usize, usize)> = None;
        let mut bounds: Option<litor_model::Aabb> = None;
        for inst in self.selection.iter().filter_map(|id| model.get(id)) {
            *kinds.entry(inst.part).or_default() += 1;
            *colors.entry(inst.color).or_default() += 1;
            weight += self.catalog.part(inst.part).weight_g;
            if let Some(i) = model.part_step_index(inst) {
                steps = Some(steps.map_or((i, i), |(a, b)| (a.min(i), b.max(i))));
            }
            let b = inst.aabb(self.catalog.size(inst.part).extent());
            bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
        }
        let n = self.selection.len();
        crate::theme::titled(
            ui,
            &format!("{n} parts selected"),
            &format!("{} kinds · {} colours", kinds.len(), colors.len()),
            true,
        );
        ui.add_space(crate::theme::space::SM);
        super::kv(ui, "Weight", &super::format_weight(weight));
        if let Some(b) = bounds {
            let size = glam::Vec3::from(b.max) - glam::Vec3::from(b.min);
            super::kv(ui, "Size", &format!("{:.0} × {:.0} studs, {:.0} plates", size.x / 20.0, size.z / 20.0, size.y / 8.0));
        }
        if let Some((a, b)) = steps {
            let name = |i: usize| model.steps().get(i).map_or_else(|| format!("{}", i + 1), |s| s.name.clone());
            super::kv(ui, "Steps", &if a == b { name(a) } else { format!("{} — {}", name(a), name(b)) });
        }
        // The colours, most used first.
        let mut colors: Vec<(u16, usize)> = colors.into_iter().collect();
        colors.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
            for (code, count) in colors.iter().take(24) {
                let c = self.catalog.color(*code);
                super::swatch(ui, c.rgb, c.alpha, false, 16.0)
                    .tip(format!("{} · {count} part(s)", self.catalog.color_name(*code)));
            }
        });
        // And the kinds of part, most used first.
        let mut kinds: Vec<(litor_model::PartId, usize)> = kinds.into_iter().collect();
        kinds.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.0.cmp(&b.0.0)));
        // One truncated line each: a long part name must not widen the dock.
        for (part, count) in kinds.iter().take(6) {
            let name = &self.catalog.part(*part).name;
            ui.add(
                egui::Label::new(egui::RichText::new(format!("×{count}  {name}")).size(crate::theme::text::BODY))
                    .truncate(),
            )
            .tip(name);
        }
        if kinds.len() > 6 {
            crate::ui::hint(ui, &format!("and {} more kinds", kinds.len() - 6));
        }
        ui.add_space(8.0);
        let mut run = None;
        ui.horizontal(|ui| {
            if kit::button(ui, "Hide").clicked() {
                run = Some(Command::Hide);
            }
            if kit::button(ui, "Delete").clicked() {
                run = Some(Command::Delete);
            }
        });
        if let Some(command) = run {
            self.run(command);
        }
    }

    /// Work out a mirror of the selection and show it, waiting for Apply.
    pub(super) fn mirror_selection(&mut self, axis: Axis, copy: bool) {
        // A copy goes to the other side of the model; a mirror in place turns
        // the selection over where it is.
        let plane = if copy { MirrorPlane::RestOfModel } else { MirrorPlane::Selection };
        self.preview = self.mirror_preview(axis, copy, plane);
    }

    fn mirror_preview(&self, axis: Axis, copy: bool, plane: MirrorPlane) -> Option<Preview> {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let model = self.workspace.model();
        let k = axis.index();
        let bounds = |pick: &dyn Fn(PartInstanceId) -> bool| -> Option<(f32, f32)> {
            model
                .iter()
                .filter(|i| pick(i.id) && !i.hidden)
                .map(|i| i.aabb(self.catalog.size(i.part).extent()))
                .map(|b| (b.min[k], b.max[k]))
                .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
        };
        let selected = |id| self.selection.contains(id);
        let rest = |id| !self.selection.contains(id);
        let (lo, hi) = match plane {
            MirrorPlane::Selection => bounds(&selected)?,
            MirrorPlane::RestOfModel => bounds(&rest).or_else(|| bounds(&selected))?,
            MirrorPlane::World => (0.0, 0.0),
        };
        let twice = mirror::plane_through(lo, hi);
        let parts = mirror::CatalogParts::new(&self.catalog);
        let result = mirror::mirror(model, &parts, &ids, k, twice);

        let mut notes = Vec::new();
        let swapped = result.count(mirror::How::Counterpart);
        if swapped > 0 {
            notes.push((format!("{swapped} swapped for their left/right counterpart"), false));
        }
        let wrong = result.count(mirror::How::Asymmetric);
        if wrong > 0 {
            notes.push((format!("{wrong} have no mirror-image part — placed turned, not mirrored"), true));
        }
        let parts = if copy { result.copies(model) } else { result.in_place(model) };
        let title = format!(
            "{} {} {} part(s) across {} — plane at {:.1} LDU",
            if copy { "Mirror" } else { "Mirror in place" },
            axis.label(),
            parts.len(),
            plane.label(),
            twice as f32 / 2.0
        );
        let clashes = if copy {
            self.workspace.add_clashes(&self.catalog, &parts)
        } else {
            self.workspace.replace_clashes(&self.catalog, &parts)
        };
        Self::clash_notes(&clashes, &mut notes);
        Some(Preview {
            title,
            notes,
            clashes,
            ghosts: parts.clone(),
            apply: if copy {
                PreviewApply::Add { parts, sources: ids }
            } else {
                PreviewApply::Replace(parts)
            },
            redo: Some(Redo::Mirror { axis, copy, plane }),
            at: self.workspace.revision(),
        })
    }

    /// Say what a preview runs into, beside its other notes.
    fn clash_notes(clashes: &litor_build::Clashes, notes: &mut Vec<(String, bool)>) {
        if clashes.clashing.is_empty() {
            return;
        }
        let what = format!(
            "{} part(s) would sit inside {} part(s) already there",
            clashes.clashing.len(),
            clashes.blockers.len()
        );
        notes.push((
            if clashes.blocked {
                format!("{what} — Apply is blocked. Choose another plane or part, or set collisions to Warn.")
            } else {
                format!("{what} — they will overlap.")
            },
            true,
        ));
    }

    /// Carry out what is being previewed.
    pub(super) fn apply_preview(&mut self) {
        if self.preview.as_ref().is_some_and(|p| p.clashes.blocked) {
            self.status = "Blocked — the preview collides with parts already there; see the note above it.".into();
            return;
        }
        let Some(preview) = self.preview.take() else { return };
        match preview.apply {
            PreviewApply::Add { parts, sources } => {
                // Whole assemblies come out as assemblies: a mirrored wing
                // belongs in its own "Wing mirror", not loose in the model.
                let model = self.workspace.model();
                let whole: Vec<litor_model::SubmodelId> = model
                    .submodels()
                    .iter()
                    .map(|s| s.id)
                    .filter(|id| *id != litor_model::SubmodelId::ROOT)
                    .filter(|id| {
                        let members: Vec<_> = model.iter().filter(|i| i.submodel == *id).map(|i| i.id).collect();
                        !members.is_empty() && members.iter().all(|m| sources.contains(m))
                    })
                    .collect();
                match self.workspace.add_parts(&self.catalog, parts.clone()) {
                    Ok(made) => {
                        for sub in whole {
                            let (name, parent) = match self.workspace.model().submodel(sub) {
                                Some(s) => (format!("{} mirror", s.name), s.parent),
                                None => continue,
                            };
                            let mirrored = self.workspace.add_submodel(&name, parent);
                            let ids: Vec<PartInstanceId> = parts
                                .iter()
                                .zip(&made)
                                .filter(|(p, _)| p.submodel == sub)
                                .map(|(_, id)| *id)
                                .collect();
                            self.workspace.set_part_submodel(&ids, mirrored);
                        }
                        self.selection.clear();
                        self.selection.extend(made.iter().copied());
                        self.status = format!("{} — done.", preview.title);
                    }
                    Err(e) => self.status = format!("Blocked — {e}"),
                }
            }
            PreviewApply::Replace(parts) => match self.workspace.replace_parts(&self.catalog, &parts) {
                Ok(n) => self.status = format!("Changed {n} part(s)."),
                Err(e) => self.status = format!("Blocked — {e}"),
            },
        }
    }

    /// The bar over the viewport that says what Apply will do.
    pub(super) fn preview_bar(&mut self, ctx: &egui::Context, viewport: egui::Rect) {
        if self.preview.as_ref().is_some_and(|p| p.at != self.workspace.revision()) {
            self.preview = None;
        }
        let Some(preview) = &self.preview else { return };
        let mut apply = false;
        let mut cancel = false;
        let mut replan: Option<MirrorPlane> = None;
        egui::Area::new(egui::Id::unique("litor.preview"))
            .order(egui::Order::Foreground)
            .fixed_pos(viewport.center_top() + egui::vec2(-210.0, 12.0))
            .show(ctx, |ui| {
                crate::theme::bare_frame(crate::theme::RAISED)
                    .stroke(egui::Stroke::new(1.0, crate::theme::HAIRLINE))
                    .corner_radius(6.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_width(420.0);
                        ui.label(egui::RichText::new(&preview.title).size(crate::theme::text::BODY));
                        for (note, warn) in &preview.notes {
                            let color = if *warn { crate::theme::WARN } else { crate::theme::INK_MUTED };
                            ui.label(egui::RichText::new(note).size(crate::theme::text::LABEL).color(color));
                        }
                        ui.horizontal(|ui| {
                            if let Some(Redo::Mirror { plane, .. }) = preview.redo {
                                for option in MirrorPlane::ALL {
                                    if kit::selectable_label(ui, plane == option, option.label()).clicked() {
                                        replan = Some(option);
                                    }
                                }
                            }
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                let blocked = preview.clashes.blocked;
                                if ui
                                    .add_enabled(!blocked, kit::Button::new("Apply"))
                                    .tip("Enter")
                                    .disabled_tip("It would collide — see the note")
                                    .clicked()
                                {
                                    apply = true;
                                }
                                if kit::button(ui, "Cancel").tip("Esc").clicked() {
                                    cancel = true;
                                }
                            });
                        });
                    });
            });
        if let (Some(plane), Some(Redo::Mirror { axis, copy, .. })) = (replan, preview.redo) {
            self.preview = self.mirror_preview(axis, copy, plane);
        }
        if apply {
            self.apply_preview();
        } else if cancel {
            self.preview = None;
            self.status = "Cancelled.".into();
        }
    }

    /// The previewed parts, drawn as ghosts.
    pub(super) fn preview_ghosts(&self) -> Vec<(litor_model::PartId, litor_render::Instance)> {
        let Some(preview) = &self.preview else { return Vec::new() };
        preview
            .ghosts
            .iter()
            .enumerate()
            .map(|(i, inst)| {
                let extent = self.catalog.size(inst.part).extent();
                let mut color = self.catalog.color(inst.color).linear();
                color[3] = self.settings.viewport.ghost_opacity.max(0.45);
                // The ones that would collide are drawn as invalid: red.
                let flags =
                    if preview.clashes.clashing.contains(&i) { litor_render::FLAG_INVALID } else { 0 };
                (inst.part, litor_render::Instance::new(inst.model_matrix(extent), color, flags))
            })
            .collect()
    }

    pub(super) fn open_replace(&mut self) {
        let Some(from) = self.selection.primary().and_then(|id| self.workspace.model().get(id)) else {
            return;
        };
        self.replace.open = true;
        self.replace.from = Some(from.part);
        self.replace.ranked_for = None;
    }

    /// Rank stand-ins for the part being replaced, once per query.
    fn refresh_replace(&mut self) {
        let Some(from) = self.replace.from else { return };
        let key = (self.replace.query.clone(), from);
        if self.replace.ranked_for.as_ref() == Some(&key) {
            return;
        }
        // The pool is what the builder typed, or the part's own category when
        // they typed nothing. Ranking loads every part in it, so it is kept to
        // what a list can show.
        let (pool, _) = if self.replace.query.trim().is_empty() {
            self.catalog.search("", Some(self.catalog.category(from)), REPLACE_POOL)
        } else {
            self.catalog.search(&self.replace.query, None, REPLACE_POOL)
        };
        let shapes: Vec<(litor_model::PartId, replace::Shape)> =
            pool.into_iter().map(|p| (p, replace::shape_of(&self.catalog, p))).collect();
        let from_shape = replace::shape_of(&self.catalog, from);
        self.replace.ranked = replace::rank(from, &from_shape, &shapes);
        self.replace.ranked_for = Some(key);
    }

    /// The parts a replace would change.
    fn replace_targets(&self) -> Vec<PartInstanceId> {
        let model = self.workspace.model();
        match (self.replace.scope, self.replace.from) {
            (ReplaceScope::SameType, Some(from)) => {
                model.iter().filter(|i| i.part == from).map(|i| i.id).collect()
            }
            _ => self.selection.iter().collect(),
        }
    }

    fn replace_preview(&self, to: &replace::Candidate) -> Option<Preview> {
        let model = self.workspace.model();
        let targets = self.replace_targets();
        let swaps: Vec<litor_model::PartInstance> = targets
            .iter()
            .filter_map(|id| model.get(*id))
            .map(|inst| litor_model::PartInstance {
                part: to.part,
                color: if self.replace.keep_color { inst.color } else { self.active_color },
                ..inst.clone()
            })
            .collect();
        if swaps.is_empty() {
            return None;
        }
        let mut notes = Vec::new();
        // Only meaningful when every target is the part ranked against.
        let mixed = targets.iter().filter_map(|id| model.get(*id)).any(|i| Some(i.part) != self.replace.from);
        if mixed {
            notes.push(("The selection holds more than one kind of part; all become this one".into(), true));
        }
        if to.lost() > 0 {
            notes.push((
                format!(
                    "{} of {} connectors have no match on the new part — connections there may break",
                    to.lost(),
                    to.total
                ),
                true,
            ));
        } else if to.total > 0 {
            notes.push((format!("Every connector kept ({} of {})", to.kept, to.total), false));
        }
        let clashes = self.workspace.replace_clashes(&self.catalog, &swaps);
        Self::clash_notes(&clashes, &mut notes);
        Some(Preview {
            clashes,
            title: format!(
                "Replace {} part(s) with {} {}",
                swaps.len(),
                self.catalog.designation(to.part),
                self.catalog.description(to.part)
            ),
            notes,
            ghosts: swaps.clone(),
            apply: PreviewApply::Replace(swaps),
            redo: None,
            at: self.workspace.revision(),
        })
    }

    pub(super) fn replace_window(&mut self, ctx: &egui::Context) {
        if !self.replace.open {
            return;
        }
        self.refresh_replace();
        let Some(from) = self.replace.from else { return };
        let mut open = true;
        let mut chosen: Option<usize> = None;
        let from_name = format!("{} {}", self.catalog.designation(from), self.catalog.description(from));
        let targets = self.replace_targets().len();
        egui::Window::new("Replace")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(format!("Replacing {from_name}")).size(crate::theme::text::BODY));
                ui.horizontal(|ui| {
                    kit::selectable_value(ui, &mut self.replace.scope, ReplaceScope::Selection, "Selected parts");
                    kit::selectable_value(ui, &mut self.replace.scope, ReplaceScope::SameType, "Every one in the model");
                });
                kit::checkbox(ui, &mut self.replace.keep_color, "Keep each part's colour")
                    .tip("Off: every replacement takes the colour picked in the palette");
                ui.label(
                    egui::RichText::new(format!("{targets} part(s) will change"))
                        .size(crate::theme::text::LABEL)
                        .color(crate::theme::INK_MUTED),
                );
                ui.add(
                    kit::TextEdit::singleline(&mut self.replace.query)
                        .hint_text("Search, or leave empty for the same category")
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    for (row, c) in self.replace.ranked.iter().enumerate().take(80) {
                        let connectors = if c.total == 0 {
                            "no connectors".to_owned()
                        } else {
                            format!("{}/{} connectors", c.kept, c.total)
                        };
                        let text = format!(
                            "{}  {}\n{} · shape {:.0}%{}",
                            self.catalog.designation(c.part),
                            self.catalog.description(c.part),
                            connectors,
                            c.fit * 100.0,
                            if c.same_category { " · same category" } else { "" },
                        );
                        let color = if c.lost() == 0 { crate::theme::INK } else { crate::theme::INK_MUTED };
                        if ui
                            .add(
                                kit::Button::new(egui::RichText::new(text).size(crate::theme::text::BODY).color(color))
                                    .min_size(egui::vec2(ui.available_width(), 0.0)),
                            )
                            .clicked()
                        {
                            chosen = Some(row);
                        }
                    }
                    if self.replace.ranked.is_empty() {
                        ui.label(egui::RichText::new("Nothing matches").color(crate::theme::INK_MUTED));
                    }
                });
            });
        if let Some(row) = chosen
            && let Some(candidate) = self.replace.ranked.get(row).cloned()
        {
            self.preview = self.replace_preview(&candidate);
            open = false;
        }
        self.replace.open = open;
    }
}

/// How many parts a replace search ranks. Each is loaded to be measured.
const REPLACE_POOL: usize = 150;

/// Which parts a replace changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ReplaceScope {
    #[default]
    Selection,
    /// Every part of the primary selection's type, anywhere in the model.
    SameType,
}

#[derive(Debug)]
pub struct ReplaceDialog {
    pub open: bool,
    pub from: Option<litor_model::PartId>,
    pub query: String,
    pub scope: ReplaceScope,
    pub keep_color: bool,
    ranked: Vec<replace::Candidate>,
    ranked_for: Option<(String, litor_model::PartId)>,
}

impl Default for ReplaceDialog {
    fn default() -> Self {
        Self {
            open: false,
            from: None,
            query: String::new(),
            scope: ReplaceScope::Selection,
            keep_color: true,
            ranked: Vec::new(),
            ranked_for: None,
        }
    }
}
