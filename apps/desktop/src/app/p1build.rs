//! BUILD productivity: advanced selection, the viewport's context menu,
//! mirror and replace — the app side of `litor_build::{select, mirror,
//! replace}`.

use crate::i18n::{t, tf};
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
            Self::RestOfModel => t("model centre"),
            Self::Selection => t("selection centre"),
            Self::World => t("origin"),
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

/// What the collisions in a pose were worked out from: the revision, the
/// revision the collisions as built belong to, and the pose's transforms.
pub type PoseKey = (u64, u64, u64);

/// Which state a collision list describes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CollisionState {
    AsBuilt,
    Posed,
}

impl LitorApp {
    /// Bring the inspection up to date, unless a drag is under way — a drag
    /// changes the model every frame, and what it shows mid-drag is not worth
    /// a check.
    ///
    /// Only what changed since the last check is worked out again
    /// ([`litor_build::inspect::Inspector`]): a part moved on the sample is
    /// half a millisecond, where the whole model was sixty.
    ///
    /// On a large model it is started on a worker and lands on a later frame
    /// (`background.rs`); until then the inspection is the last one, for an
    /// older revision, which every reader already checks for.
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
        if self.workspace.model().len() >= super::background::BACKGROUND_FROM {
            self.inspect_in_background(exempt);
            return;
        }
        let started = std::time::Instant::now();
        let mut inspector = litor_build::inspect::Inspector::lock(&self.inspect_cache);
        inspector.update(&self.catalog, self.workspace.model());
        let inspection = Inspection { relations: inspector.relations(), collisions: inspector.collisions(&self.catalog, &exempt) };
        drop(inspector);
        self.diag.timings.record("connections and collisions", started.elapsed());
        self.inspection = Some((revision, inspection));
    }

    /// The pose's transforms, folded into one number that changes when any
    /// of them does, whatever order they are kept in.
    fn pose_print(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        self.posed.iter().fold(self.posed.len() as u64, |acc, (id, t)| {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            id.hash(&mut h);
            for v in t.cols.iter().flatten() {
                v.to_bits().hash(&mut h);
            }
            acc.wrapping_add(h.finish())
        })
    }

    /// The collisions the docks show: in the pose while one is shown, as
    /// built otherwise — and which of the two it is. `None` until the check
    /// as built has run for this revision.
    ///
    /// The pose's are worked out from the ones as built, checking only the
    /// pairs the pose moved against each other (`litor_build::posed`), and
    /// kept until the pose or the model changes. Not while a part or a
    /// joint is being dragged: the last answer stands until it is let go.
    pub(super) fn collisions_shown(&mut self) -> Option<(CollisionState, Vec<litor_build::Collision>)> {
        let revision = self.workspace.revision();
        let (at, inspection) = self.inspection.as_ref()?;
        if *at != revision {
            return None;
        }
        if self.posed.is_empty() {
            return Some((CollisionState::AsBuilt, inspection.collisions.clone()));
        }
        let key = (revision, *at, self.pose_print());
        let fresh = self.posed_collisions.as_ref().is_some_and(|(k, _)| *k == key);
        let dragging = self.gizmo_drag.is_some() || self.ik_drag.is_some();
        let held = dragging && self.posed_collisions.as_ref().is_some_and(|(k, _)| k.0 == revision);
        if !fresh && !held {
            let started = std::time::Instant::now();
            let exempt: std::collections::HashSet<(PartInstanceId, PartInstanceId)> = self
                .rig
                .links
                .iter()
                .filter(|l| select::is_confirmed(l.verdict))
                .map(|l| litor_build::rig::pair(l.parts.0, l.parts.1))
                .collect();
            let shown = litor_build::posed::posed_model(self.workspace.model(), &self.posed);
            let view = litor_build::posed::View::of_posed(&self.catalog, &shown, self.posed.keys().copied().collect(), None);
            let found = litor_build::posed::collisions(
                &self.catalog,
                self.workspace.model(),
                &view,
                &inspection.collisions,
                &exempt,
                &mut self.posed_shapes,
            );
            self.diag.timings.record("collisions in the pose", started.elapsed());
            self.posed_collisions = Some((key, found));
        }
        self.posed_collisions.as_ref().map(|(_, p)| (CollisionState::Posed, p.collisions.clone()))
    }

    /// A part's box where it is shown: where the pose puts it, if it does.
    pub(super) fn shown_box(&self, id: PartInstanceId) -> Option<(glam::Vec3, glam::Vec3)> {
        let mut inst = self.workspace.model().get(id)?.clone();
        if let Some(t) = self.posed.get(&id) {
            inst.placement = litor_model::Placement::Free(*t);
        }
        let b = inst.aabb(self.catalog.size(inst.part).extent());
        Some((glam::Vec3::from(b.min), glam::Vec3::from(b.max)))
    }

    /// Outlines of every colliding pair, for the overlay: in the pose, where
    /// the pose puts the parts, while one is shown.
    pub(super) fn collision_lines(&mut self) -> Vec<litor_render::LineVertex> {
        let Some((_, collisions)) = self.collisions_shown() else { return Vec::new() };
        let mut lines = Vec::new();
        let color = crate::theme::line(crate::theme::bad(), 1.0);
        for c in &collisions {
            for id in [c.parts.0, c.parts.1] {
                let Some((lo, hi)) = self.shown_box(id) else { continue };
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
        self.status = tf("{by} — {n} parts selected.", &[("by", &t(by.label())), ("n", &self.selection.len())]);
        // In a model held together throughout, "connected" is nearly all of
        // it. Say which selection picks out one piece instead.
        let total = self.workspace.model().len();
        if by == SelectBy::Connected && total > 0 && self.selection.len() * 2 > total {
            self.status.push_str(t(" Most of the model is joined to it — for one limb or piece, use Same rigid body or Same joint branch."));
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
        let hose = self.selected_flexible().is_some_and(|f| litor_build::bend::bends(f.kind));
        let mut pressed: Option<Command> = None;
        let mut item = |app: &Self, ui: &mut egui::Ui, command: Command| {
            if app.command_item(ui, command) {
                pressed = Some(command);
                ui.close();
            }
        };
        kit::menu_button(ui, t("Select"), |ui| {
            for by in SelectBy::SIMPLE {
                item(self, ui, Command::Select(by));
            }
            item(self, ui, Command::SelectThroughStep);
        });
        if self.tab == Tab::Build {
            kit::menu_button(ui, t("Mirror"), |ui| {
                for axis in Axis::ALL {
                    item(self, ui, Command::MirrorCopy(axis));
                }
                kit::separator(ui);
                for axis in Axis::ALL {
                    item(self, ui, Command::MirrorInPlace(axis));
                }
            });
            item(self, ui, Command::Replace);
            item(self, ui, Command::ReplaceColour);
            item(self, ui, Command::Assistant);
            if hose {
                item(self, ui, Command::BendFlexible);
            }
            kit::separator(ui);
            item(self, ui, Command::Duplicate);
            item(self, ui, Command::Copy);
            item(self, ui, Command::PasteHere);
            item(self, ui, Command::Delete);
        }
        kit::separator(ui);
        item(self, ui, Command::Hide);
        item(self, ui, Command::Isolate);
        item(self, ui, Command::ShowAll);
        item(self, ui, Command::FrameSelection);
        item(self, ui, Command::FrameModel);
        match pressed {
            // Where the menu was opened, not where the pointer is now: on
            // the menu.
            Some(Command::PasteHere) if self.can_run(Command::PasteHere) => self.paste_here(self.context_ray),
            Some(command) => self.run(command),
            None => {}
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
            notes.push((tf("{n} swapped for their left/right counterpart", &[("n", &swapped)]), false));
        }
        let wrong = result.count(mirror::How::Asymmetric);
        if wrong > 0 {
            notes.push((tf("{n} have no mirror-image part — placed turned, not mirrored", &[("n", &wrong)]), true));
        }
        let parts = if copy { result.copies(model) } else { result.in_place(model) };
        let at = format!("{:.1}", twice as f32 / 2.0);
        let args: [(&str, &dyn std::fmt::Display); 4] =
            [("axis", &axis.label()), ("n", &parts.len()), ("plane", &plane.label()), ("at", &at)];
        let title = if copy {
            tf("Mirror {axis} {n} part(s) across {plane} — plane at {at} LDU", &args)
        } else {
            tf("Mirror in place {axis} {n} part(s) across {plane} — plane at {at} LDU", &args)
        };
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
        let what = tf(
            "{n} part(s) would sit inside {m} part(s) already there",
            &[("n", &clashes.clashing.len()), ("m", &clashes.blockers.len())],
        );
        notes.push((
            if clashes.blocked {
                tf("{what} — Apply is blocked. Choose another plane or part, or set collisions to Warn.", &[("what", &what)])
            } else {
                tf("{what} — they will overlap.", &[("what", &what)])
            },
            true,
        ));
    }

    /// Carry out what is being previewed.
    pub(super) fn apply_preview(&mut self) {
        if self.preview.as_ref().is_some_and(|p| p.clashes.blocked) {
            self.status = t("Blocked — the preview collides with parts already there; see the note above it.").into();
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
                                Some(s) => (tf("{name} mirror", &[("name", &s.name)]), s.parent),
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
                        self.status = tf("{title} — done.", &[("title", &preview.title)]);
                    }
                    Err(e) => self.status = super::blocked(&e),
                }
            }
            PreviewApply::Replace(parts) => match self.workspace.replace_parts(&self.catalog, &parts) {
                Ok(n) => self.status = tf("Changed {n} part(s).", &[("n", &n)]),
                Err(e) => self.status = super::blocked(&e),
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
                crate::theme::bare_frame(crate::theme::raised())
                    .stroke(egui::Stroke::new(1.0, crate::theme::hairline_colour()))
                    .corner_radius(6.0)
                    .inner_margin(8.0)
                    .show(ui, |ui| {
                        ui.set_width(420.0);
                        ui.label(egui::RichText::new(&preview.title).size(crate::theme::text::BODY));
                        for (note, warn) in &preview.notes {
                            let color = if *warn { crate::theme::warn() } else { crate::theme::ink_muted() };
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
                                    .add_enabled(!blocked, kit::Button::new(t("Apply")))
                                    .tip("Enter")
                                    .disabled_tip(t("It would collide — see the note"))
                                    .clicked()
                                {
                                    apply = true;
                                }
                                if kit::button(ui, t("Cancel")).tip("Esc").clicked() {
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
            self.status = t("Cancelled.").into();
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
        // A typed query is read as the parts browser reads it: "1x2 plate
        // with clip", "경사 2x2".
        let pool = if self.replace.query.trim().is_empty() {
            self.catalog.search("", Some(self.catalog.category(from)), REPLACE_POOL).0
        } else {
            self.catalog.find_parts(&self.replace.query, None, REPLACE_POOL).parts()
        };
        let shapes: Vec<(litor_model::PartId, replace::Shape)> =
            pool.into_iter().map(|p| (p, replace::shape_of(&self.catalog, p))).collect();
        let from_shape = replace::shape_of(&self.catalog, from);
        self.replace.ranked = replace::rank(from, &from_shape, &shapes);
        self.replace.ranked_for = Some(key);
        self.replace.fits = None;
    }

    /// Which ranked stand-ins fit where the primary selection is, worked
    /// out once per ranking and model revision.
    fn refresh_replace_fits(&mut self) {
        let Some(at) = self.selection.primary().filter(|id| self.workspace.model().get(*id).is_some()) else {
            self.replace.fits = None;
            return;
        };
        let revision = self.workspace.revision();
        if self.replace.fits.as_ref().is_some_and(|(a, r, _)| *a == at && *r == revision) {
            return;
        }
        let parts: Vec<litor_model::PartId> = self.replace.ranked.iter().map(|c| c.part).collect();
        let fits = litor_build::recommend::fits(&self.workspace, &self.catalog, at, &parts);
        self.replace.fits = Some((at, revision, fits.into_iter().map(|f| f.fits()).collect()));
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
            notes.push((t("The selection holds more than one kind of part; all become this one").into(), true));
        }
        if to.lost() > 0 {
            notes.push((
                tf(
                    "{lost} of {total} connectors have no match on the new part — connections there may break",
                    &[("lost", &to.lost()), ("total", &to.total)],
                ),
                true,
            ));
        } else if to.total > 0 {
            notes.push((tf("Every connector kept ({kept} of {total})", &[("kept", &to.kept), ("total", &to.total)]), false));
        }
        let clashes = self.workspace.replace_clashes(&self.catalog, &swaps);
        Self::clash_notes(&clashes, &mut notes);
        self.step_notes(&replace::step_impact(&self.workspace, &self.catalog, &swaps), &mut notes);
        Some(Preview {
            clashes,
            title: tf(
                "Replace {n} part(s) with {part} {name}",
                &[
                    ("n", &swaps.len()),
                    ("part", &self.catalog.designation(to.part)),
                    ("name", &self.catalog.description(to.part)),
                ],
            ),
            notes,
            ghosts: swaps.clone(),
            apply: PreviewApply::Replace(swaps),
            redo: None,
            at: self.workspace.revision(),
        })
    }

    /// What a replace does to the steps, as preview notes: which steps change,
    /// and any part the swap leaves with nothing to hold it when its step
    /// comes.
    fn step_notes(&self, impact: &replace::StepImpact, notes: &mut Vec<(String, bool)>) {
        let model = self.workspace.model();
        let number = |step: litor_model::StepId| model.step_index(step).map_or(0, |i| i + 1);
        if impact.steps.is_empty() {
            return;
        }
        let steps: Vec<String> = impact.steps.iter().map(|(step, _)| number(*step).to_string()).collect();
        let shown = if steps.len() > 6 { format!("{}, …", steps[..6].join(", ")) } else { steps.join(", ") };
        notes.push((
            if steps.len() == 1 {
                tf("Changes step {steps}; every part stays in its step", &[("steps", &shown)])
            } else {
                tf("Changes steps {steps}; every part stays in its step", &[("steps", &shown)])
            },
            false,
        ));
        for unheld in impact.unheld.iter().take(3) {
            let name = model.get(unheld.part).map_or(String::new(), |i| self.catalog.designation(i.part).to_owned());
            notes.push((
                match unheld.first_held {
                    Some(later) => tf(
                        "In step {step} nothing built yet would hold the new part; it joins step {later}'s parts — it may belong there",
                        &[("step", &number(unheld.step)), ("later", &number(later))],
                    ),
                    None => tf("In step {step} nothing would hold the new part (it replaces {part})", &[("step", &number(unheld.step)), ("part", &name)]),
                },
                true,
            ));
        }
        if !impact.stranded.is_empty() {
            let first = impact.stranded.iter().map(|(_, step)| number(*step)).min().unwrap_or(0);
            notes.push((
                tf(
                    "{n} part(s) held only by what is replaced would be held by nothing (from step {step})",
                    &[("n", &impact.stranded.len()), ("step", &first)],
                ),
                true,
            ));
        }
    }

    pub(super) fn replace_window(&mut self, ctx: &egui::Context) {
        if !self.replace.open {
            return;
        }
        self.refresh_replace();
        if self.replace.only_fits {
            self.refresh_replace_fits();
        }
        let Some(from) = self.replace.from else { return };
        let mut open = true;
        let mut chosen: Option<usize> = None;
        let from_name = format!("{} {}", self.catalog.designation(from), self.catalog.description(from));
        let targets = self.replace_targets().len();
        egui::Window::new(t("Replace"))
            .id(egui::Id::unique("litor.replace.window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_width(360.0)
            .show(ctx, |ui| {
                ui.label(egui::RichText::new(tf("Replacing {name}", &[("name", &from_name)])).size(crate::theme::text::BODY));
                ui.horizontal(|ui| {
                    kit::selectable_value(ui, &mut self.replace.scope, ReplaceScope::Selection, t("Selected parts"));
                    kit::selectable_value(ui, &mut self.replace.scope, ReplaceScope::SameType, t("Every one in the model"));
                });
                kit::checkbox(ui, &mut self.replace.keep_color, t("Keep each part's colour"))
                    .tip(t("Off: every replacement takes the colour picked in the palette"));
                kit::checkbox(ui, &mut self.replace.only_fits, t("Only parts that fit here"))
                    .tip(t("Collides with nothing where the selected part is, and keeps every connection it has there"));
                ui.label(
                    egui::RichText::new(tf("{n} part(s) will change", &[("n", &targets)]))
                        .size(crate::theme::text::LABEL)
                        .color(crate::theme::ink_muted()),
                );
                ui.add(
                    kit::TextEdit::singleline(&mut self.replace.query)
                        .hint_text(t("Search, or leave empty for the same category"))
                        .desired_width(f32::INFINITY),
                );
                ui.add_space(4.0);
                let fits = self.replace.fits.as_ref().filter(|_| self.replace.only_fits).map(|(.., f)| f);
                egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                    let rows = self.replace.ranked.iter().enumerate().filter(|(row, _)| fits.is_none_or(|f| f.get(*row) == Some(&true)));
                    let mut shown = 0;
                    for (row, c) in rows.take(80) {
                        shown += 1;
                        let connectors = if c.total == 0 {
                            t("no connectors").to_owned()
                        } else {
                            tf("{kept}/{total} connectors", &[("kept", &c.kept), ("total", &c.total)])
                        };
                        let text = format!(
                            "{}  {}\n{}",
                            self.catalog.designation(c.part),
                            self.catalog.description(c.part),
                            tf(
                                "{connectors} · shape {fit}%{same}",
                                &[
                                    ("connectors", &connectors),
                                    ("fit", &format!("{:.0}", c.fit * 100.0)),
                                    ("same", &if c.same_category { t(" · same category") } else { "" }),
                                ],
                            ),
                        );
                        let color = if c.lost() == 0 { crate::theme::ink() } else { crate::theme::ink_muted() };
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
                    if shown == 0 {
                        let words = if fits.is_some() && !self.replace.ranked.is_empty() {
                            t("None of these fits here — clear the filter to see them all")
                        } else {
                            t("Nothing matches")
                        };
                        ui.label(egui::RichText::new(words).color(crate::theme::ink_muted()));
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
    /// Only the stand-ins that fit where the primary selection is.
    pub only_fits: bool,
    ranked: Vec<replace::Candidate>,
    ranked_for: Option<(String, litor_model::PartId)>,
    /// For which part, at which revision, and per ranked row whether it fits.
    fits: Option<(PartInstanceId, u64, Vec<bool>)>,
}

impl Default for ReplaceDialog {
    fn default() -> Self {
        Self {
            open: false,
            from: None,
            query: String::new(),
            scope: ReplaceScope::Selection,
            keep_color: true,
            only_fits: false,
            ranked: Vec::new(),
            ranked_for: None,
            fits: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use litor_model::{Orientation, Pos, StepId};

    use super::*;

    /// A 2 x 4 brick at the origin, a 2 x 2 brick copied from out beside
    /// it, and the line from above onto a stud of the 2 x 4's near end.
    fn copied_beside_a_brick() -> Option<(LitorApp, PartInstanceId, litor_build::Ray)> {
        let mut app = super::super::p1photo::tests::app()?;
        app.home_open = false;
        app.tab = Tab::Build;
        let put = |app: &mut LitorApp, d: &str, pos: Pos| {
            let part = app.catalog.find(d).expect("in the library");
            app.workspace.add_part(&app.catalog, part, 4, pos, Orientation::IDENTITY, StepId::FIRST).expect("room")
        };
        let base = put(&mut app, "3001", Pos::new(0, 0, 0));
        let copied = put(&mut app, "3003", Pos::new(200, 0, 0));
        app.selection.set_one(Some(copied));
        app.run(Command::Copy);
        let at = Vec3::new(-30.0, -4.0, 10.0);
        let eye = at + Vec3::new(40.0, -260.0, 120.0);
        Some((app, base, litor_build::Ray { origin: eye, dir: (at - eye).normalize() }))
    }

    /// Where the copy went, if it went on the brick: on its studs at the
    /// end pointed at, one undo taking it away.
    fn pasted_onto(app: &mut LitorApp, base: PartInstanceId, before: usize) {
        assert_eq!(app.workspace.model().len(), before + 1, "{}", app.status);
        let copy = app.selection.primary().expect("the copy is selected");
        let joined = app.workspace.relations().iter().any(|r| {
            r.state == litor_build::connect::RelationState::Confirmed && (r.parts == (copy, base) || r.parts == (base, copy))
        });
        assert!(joined, "on the brick's studs: {:?}", app.workspace.model().get(copy));
        let inst = app.workspace.model().get(copy).expect("there");
        let (pos, _) = inst.grid().expect("on the grid");
        assert_eq!(pos.y, -24, "on top of the brick, a brick up");
        assert!(pos.x < 0, "at the end pointed at: {pos:?}");
        app.run(Command::Undo);
        assert_eq!(app.workspace.model().len(), before, "one undo");
    }

    /// Paste here on the viewport's menu puts the copy where the menu was
    /// opened, seated on the studs there, not a grid step from where it
    /// was copied.
    #[test]
    fn paste_here_on_the_menu_seats_the_copy_where_the_menu_was_opened() {
        let Some((app, base, ray)) = copied_beside_a_brick() else { return };
        let before = app.workspace.model().len();
        let mut harness = egui_kittest::Harness::builder().with_context_setup(crate::theme::apply).build_ui_state(
            |ui, app: &mut LitorApp| app.context_menu(ui),
            app,
        );
        harness.state_mut().context_ray = Some(ray);
        // Wherever the pointer has gone since, the menu's place is meant.
        harness.state_mut().pointer_ray = None;
        harness.run();
        use egui_kittest::kittest::Queryable;
        harness.get_by_label("Paste here").click();
        harness.run();
        pasted_onto(harness.state_mut(), base, before);
    }

    /// Shift+Cmd+V, which egui-winit sends as a paste with Shift held, is
    /// Paste here at the pointer; Cmd+V is still Paste, a grid step over.
    #[test]
    fn shift_cmd_v_pastes_at_the_pointer() {
        let Some((mut app, base, ray)) = copied_beside_a_brick() else { return };
        let before = app.workspace.model().len();
        app.pointer_ray = Some(ray);
        let ctx = egui::Context::default();
        let paste = |shift: bool| egui::RawInput {
            events: vec![
                egui::Event::ModifiersChanged(egui::Modifiers { shift, command: true, ..Default::default() }),
                egui::Event::Paste(String::new()),
            ],
            ..Default::default()
        };
        ctx.run_ui(paste(true), |ui| app.run_clipboard_keys(ui.ctx(), false)).textures_delta.clear();
        pasted_onto(&mut app, base, before);
        ctx.run_ui(paste(false), |ui| app.run_clipboard_keys(ui.ctx(), false)).textures_delta.clear();
        // A stud over from the 2 x 2 it was copied from, which is in the
        // way: refused, as that paste always was, and not put here.
        assert!(!app.status.contains("here"), "Cmd+V is the paste it was: {}", app.status);
    }
}
