//! ANALYZE — the app side of `ui::analyze`.
//!
//! What the docks, the Findings tab and the viewport overlay show is read here
//! from the analysis `litor_build` keeps current (`analyze`, `stability`,
//! `posed`), the rig, the inspection and the catalog's weight data. What they
//! ask for comes back as plain values and is acted on here.
//!
//! **Only what the engine works out.** Weight, centre of mass, ground contact
//! and balance are measured on the posed model; connections and collisions are
//! the engine's own; the weight data says which weights are listed, which are
//! estimated and which are missing. Joint load is measured against how hard
//! each kind of joint is **estimated** to hold (`litor_build::load`), and says
//! so wherever it is shown: it puts joints in order, it does not rate them.
//! Joints made to turn freely are not in that order: they are listed apart,
//! by their moment, as held by something the rig does not see.

use std::collections::HashSet;

use glam::{Mat4, Vec3, Vec4};
use litor_build::Balance;
use litor_build::load::{Carried, JointLoad};
use litor_build::rig::{JointId, LinkVerdict};
use litor_model::PartInstanceId;
use litor_parts::DataGrade;
use litor_render::LineVertex;

use super::p1build::CollisionState;
use super::shell::{Finding, Look};
use super::{LitorApp, Tab};
use crate::i18n::{lower, plural, t, tf};
use crate::theme;
use crate::ui::analyze::{
    self as view, Basis, BasisKind, Body, Choice, Context, ContextPick, FindingRow, Header, Kind, ListRow, Measure,
    Meter, NavRow, PartList, PoseLine, Ready, ResultAction, Tone, Value,
};
use crate::ui::thousands;

/// The share of parts that must have a weight before the centre of mass,
/// and the balance that rests on it, are shown.
const KNOWN_ENOUGH: f32 = 0.95;
/// How many saved revisions the Model select lists.
const REVISIONS_LISTED: usize = 12;
/// How many parts or pairs a result lists, each with Go to.
const LISTED: usize = 30;
/// How many joints POSE's review lists by their load.
const LOADS_REVIEWED: usize = 5;

/// Where the model's weights come from, counted once per revision.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Weights {
    /// Parts in the model.
    pub parts: usize,
    /// Weighed against a physical part, or listed.
    pub measured: usize,
    /// Worked out from size and density.
    pub estimated: usize,
    /// In the model with no weight at all: a part the library could not
    /// resolve, weighed as nothing.
    pub missing: usize,
    /// How many different parts the missing ones are.
    pub missing_kinds: usize,
    /// Parts the file names and the library here does not have, left out of
    /// the model altogether.
    pub absent: usize,
    /// Weighed at a figure the builder set, whatever the catalog says.
    pub set: usize,
    /// How many different parts those are: how many weights were set.
    pub set_kinds: usize,
}

impl Weights {
    /// The share of parts with a weight, of every part the file names.
    pub fn known_share(&self) -> f32 {
        let all = self.parts + self.absent;
        if all == 0 { 1.0 } else { (self.measured + self.estimated + self.set) as f32 / all as f32 }
    }

    /// Left out of weight and centre of mass, for whichever reason.
    pub fn left_out(&self) -> usize {
        self.missing + self.absent
    }

    /// How far the weights can be trusted, in a builder's words.
    pub fn confidence(&self) -> &'static str {
        let all = (self.parts + self.absent).max(1) as f32;
        if self.left_out() == 0 && self.estimated == 0 {
            t("High confidence")
        } else if self.left_out() == 0 && (self.estimated as f32) / all <= 0.5 {
            t("Medium confidence")
        } else {
            t("Low confidence")
        }
    }

    /// The Based on lines for a result that rests on the weights.
    pub fn basis(&self) -> Vec<Basis> {
        let mut out = Vec::new();
        if let Some(line) = self.set_line() {
            out.push(Basis::new(BasisKind::Measured, line));
        }
        if self.measured > 0 {
            out.push(Basis::new(
                BasisKind::Measured,
                tf("{n} parts with a measured or listed weight", &[("n", &thousands(self.measured as u64))]),
            ));
        }
        if self.estimated > 0 {
            out.push(Basis::new(
                BasisKind::Estimated,
                tf("{n} parts weighed by estimate from size", &[("n", &thousands(self.estimated as u64))]),
            ));
        }
        if self.left_out() > 0 {
            out.push(Basis::new(BasisKind::Missing, self.missing_line()));
        }
        out
    }

    /// "3 part weights set by you", when the builder set any.
    pub fn set_line(&self) -> Option<String> {
        (self.set_kinds > 0)
            .then(|| plural(self.set_kinds, "{n} part weight set by you", "{n} part weights set by you"))
    }

    fn missing_line(&self) -> String {
        let n = thousands(self.left_out() as u64);
        if self.missing_kinds > 0 {
            tf("{n} parts with no weight data ({kinds} kinds) · left out", &[("n", &n), ("kinds", &self.missing_kinds)])
        } else {
            tf("{n} parts with no weight data · left out", &[("n", &n)])
        }
    }
}

/// What ANALYZE remembers between frames.
#[derive(Debug, Clone)]
pub struct AnalyzeView {
    /// The result the right dock shows.
    pub selected: Kind,
    /// The balance overlay over the model, while in ANALYZE.
    pub overlay: bool,
    /// The live numbers as last seen, and when (Unix seconds) they changed.
    live: Option<([u32; 6], u64)>,
    /// The revision the collision test last ran at, and when.
    collided: Option<(u64, u64)>,
    /// When the poses were last compared.
    compared: u64,
    /// The weights, by (revision, catalog size, absent parts).
    weights: Option<((u64, usize, usize), Weights)>,
    /// The pose's name and saved index, by what it was worked out from.
    pose: std::cell::RefCell<Option<(PoseKey, String, Option<usize>)>>,
    /// Which parts have connectors to read, by (revision, catalog).
    coverage: Option<((u64, usize), litor_build::coverage::Coverage)>,
}

/// What the current pose's name depends on: the revision, how many joints
/// are turned and by how much in all, and the saved poses.
type PoseKey = (u64, usize, u32, usize);

impl Default for AnalyzeView {
    fn default() -> Self {
        Self {
            selected: Kind::default(),
            overlay: true,
            live: None,
            collided: None,
            compared: 0,
            weights: None,
            pose: std::cell::RefCell::new(None),
            coverage: None,
        }
    }
}

fn unix_now() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The tone a balance verdict carries.
fn balance_tone(balance: Balance) -> Tone {
    match balance {
        Balance::Marginal | Balance::Unknown => Tone::Warn,
        Balance::Unstable => Tone::Bad,
        Balance::Stable | Balance::Indeterminate => Tone::Neutral,
    }
}

impl LitorApp {
    /// What the rig measured, for the connection graph. Clips, bars, balls
    /// and sockets are connectors only where a part draws them with the
    /// library's round primitives; this is how ANALYZE knows about the rest.
    pub(super) fn joined_links(&self) -> Vec<litor_build::analyze::Joined> {
        self.rig
            .links
            .iter()
            .filter(|l| matches!(l.verdict, LinkVerdict::Rigid | LinkVerdict::Joint | LinkVerdict::Locked))
            .map(|l| {
                let freedom = match l.verdict {
                    LinkVerdict::Joint => litor_snap::Freedom::Rotate,
                    _ => litor_snap::Freedom::Fixed,
                };
                (l.parts.0, l.parts.1, freedom)
            })
            .collect()
    }

    /// Weigh the model as built and in every saved pose (PRD §24), on a
    /// worker; the reports land in [`Self::land_pose_reports`]. See
    /// `background.rs`.
    pub(super) fn compare_poses(&mut self) {
        self.compare_in_background();
    }

    /// The pose comparison, worked out for the revision the model is at.
    pub(super) fn land_pose_reports(&mut self, reports: Vec<litor_build::stability::PoseReport>) {
        self.status = plural(reports.len().saturating_sub(1), "Weighed {n} pose.", "Weighed {n} poses.");
        self.pose_reports = Some((self.workspace.revision(), reports));
        self.analyze.compared = unix_now();
    }

    /// Each body's own centre of mass, for the heatmap.
    pub(super) fn body_lines(&self) -> Vec<LineVertex> {
        if !(self.heatmap && self.tab == Tab::Analyze) {
            return Vec::new();
        }
        let mut out = Vec::new();
        let color = theme::line(theme::INK, 0.9);
        for body in self.bodies.iter().take(24) {
            let c = Vec3::from(body.centre);
            let r = 4.0 + body.mass_g.sqrt() * 2.0;
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                out.push(LineVertex::new(c - axis * r, color));
                out.push(LineVertex::new(c + axis * r, color));
            }
        }
        out
    }

    // -- what the numbers belong to -----------------------------------------

    /// "Rev 16": the model revision every number here belongs to.
    pub(super) fn analyze_rev(&self) -> String {
        tf("Rev {n}", &[("n", &thousands(self.workspace.revision()))])
    }

    /// The pose the numbers belong to, and its index when it is a saved one.
    ///
    /// A saved pose is recognised by loading each and comparing, so the
    /// answer is kept until the pose, the rig or the saved poses change.
    pub(super) fn analyze_pose(&self) -> (String, Option<usize>) {
        if self.pose.is_empty() {
            return (t("As built").to_owned(), None);
        }
        let sum: f32 = self.pose.turned_joints().map(|(_, a)| a[0] + a[1] * 3.0 + a[2] * 7.0).sum();
        let names: usize = self.poses.poses.iter().map(|p| p.name.len() + 1).sum();
        let key = (self.workspace.revision(), self.pose.turned(), sum.to_bits(), names);
        if let Some((at, name, index)) = self.analyze.pose.borrow().as_ref()
            && *at == key
        {
            return (name.clone(), *index);
        }
        let saved = (0..self.poses.poses.len())
            .find(|&i| self.poses.load(i, &self.rig).is_some_and(|(pose, _)| pose == self.pose));
        let (name, index) = match saved {
            Some(i) => (self.poses.poses[i].name.clone(), Some(i)),
            None => (t("Unsaved pose").to_owned(), None),
        };
        *self.analyze.pose.borrow_mut() = Some((key, name.clone(), index));
        (name, index)
    }

    /// The tab row's line: "All results: rev 16 · Takeoff".
    pub(super) fn analyze_summary(&self) -> String {
        tf(
            "All results: rev {n} · {pose}",
            &[("n", &thousands(self.workspace.revision())), ("pose", &self.analyze_pose().0)],
        )
    }

    /// Where the weights come from, counted once per revision.
    pub(super) fn analyze_weights(&mut self) -> Weights {
        let key = (self.workspace.revision(), self.catalog.len(), self.missing_parts.len());
        if let Some((at, weights)) = self.analyze.weights
            && at == key
        {
            return weights;
        }
        let mut weights = Weights { absent: self.missing_parts.len(), ..Weights::default() };
        let mut kinds = HashSet::new();
        let mut set_kinds = HashSet::new();
        let model = self.workspace.model();
        for inst in model.iter() {
            weights.parts += 1;
            let def = self.catalog.part(inst.part);
            if model.weight_override(inst.part).is_some() {
                weights.set += 1;
                set_kinds.insert(inst.part);
            } else if def.weight_g <= 0.0 {
                weights.missing += 1;
                kinds.insert(def.designation.clone());
            } else if def.weight_grade == DataGrade::Curated {
                weights.measured += 1;
            } else {
                weights.estimated += 1;
            }
        }
        for missing in &self.missing_parts {
            kinds.insert(missing.designation.clone());
        }
        weights.missing_kinds = kinds.len();
        weights.set_kinds = set_kinds.len();
        self.analyze.weights = Some((key, weights));
        weights
    }

    /// The share of parts with a weight, as last counted.
    fn known_share(&self) -> f32 {
        self.analyze.weights.map_or(1.0, |(_, w)| w.known_share())
    }

    /// Note when the live numbers change, so the dock can say when they were
    /// computed.
    fn analyze_observe(&mut self) -> u64 {
        let a = &self.analysis;
        let print = [
            a.part_count as u32,
            a.total_weight_g.to_bits(),
            a.centre_of_mass[0].to_bits(),
            a.centre_of_mass[1].to_bits(),
            a.centre_of_mass[2].to_bits(),
            a.balance_margin_mm.to_bits(),
        ];
        match self.analyze.live {
            Some((seen, at)) if seen == print => at,
            _ => {
                let now = unix_now();
                self.analyze.live = Some((print, now));
                now
            }
        }
    }

    /// The collisions worked out for this revision, if they have been.
    pub(super) fn collisions_now(&mut self) -> Option<Vec<litor_build::Collision>> {
        let revision = self.workspace.revision();
        let (at, inspection) = self.inspection.as_ref()?;
        if *at != revision {
            return None;
        }
        if self.analyze.collided.is_none_or(|(seen, _)| seen != revision) {
            self.analyze.collided = Some((revision, unix_now()));
        }
        Some(inspection.collisions.clone())
    }

    /// The collisions the docks show, deepest first, and whether they are
    /// the model's as built or the pose's. See [`LitorApp::collisions_shown`].
    pub(super) fn collision_list(&mut self) -> Option<(CollisionState, Vec<litor_build::Collision>)> {
        self.collisions_now()?;
        let (state, mut found) = self.collisions_shown()?;
        found.sort_by(|x, y| y.depth.total_cmp(&x.depth).then(x.parts.cmp(&y.parts)));
        Some((state, found))
    }

    /// The parts the Connections result lists: those with nothing under
    /// them, then those only touching.
    fn unjoined(&self) -> Vec<(PartInstanceId, bool)> {
        let a = &self.analysis;
        a.floating.iter().map(|id| (*id, true)).chain(a.held_by_contact.iter().map(|id| (*id, false))).collect()
    }

    /// Which of the model's parts have connectors to read, counted once per
    /// revision.
    pub(super) fn analyze_coverage(&mut self) -> litor_build::coverage::Coverage {
        let key = (self.workspace.revision(), std::sync::Arc::as_ptr(&self.catalog) as usize);
        if let Some((at, coverage)) = &self.analyze.coverage
            && *at == key
        {
            return coverage.clone();
        }
        let coverage = litor_build::coverage::of_model(&self.catalog, self.workspace.model());
        self.analyze.coverage = Some((key, coverage.clone()));
        coverage
    }

    /// Select these parts and frame them where they are shown — where the
    /// pose puts them, while one is shown.
    pub(super) fn select_and_frame(&mut self, ids: &[PartInstanceId]) {
        if ids.is_empty() {
            return;
        }
        self.selection.clear();
        self.selection.extend(ids.iter().copied());
        if self.camera_locked() {
            self.status = t("The camera is locked — untick Camera lock in Photo to move it.").into();
            return;
        }
        let boxes: Vec<(Vec3, Vec3)> = ids.iter().filter_map(|id| self.shown_box(*id)).collect();
        let aspect = {
            let (w, h) = self.renderer.size();
            w as f32 / h.max(1) as f32
        };
        self.camera.frame_boxes(&boxes, aspect);
    }

    /// POSE's line on what the pose runs into: how many pairs of parts are
    /// in each other in it, beside how many as built, and the way to them.
    /// Nothing while no pose is shown or the check as built has not run.
    pub(super) fn posed_collision_line(&mut self) -> Option<crate::ui::pose::CheckLine> {
        if self.posed.is_empty() {
            return None;
        }
        let built = self.collisions_now()?.len();
        let (CollisionState::Posed, found) = self.collisions_shown()? else { return None };
        let text = tf(
            "In this pose {n} pairs of parts run into each other · {built} as built",
            &[("n", &thousands(found.len() as u64)), ("built", &thousands(built as u64))],
        );
        Some(crate::ui::pose::CheckLine {
            warn: found.len() > built,
            text,
            action: (!found.is_empty()).then(|| {
                (t("Go to"), t("Select the parts that run into each other and frame them"), crate::ui::pose::PoseAction::ShowCollisions)
            }),
        })
    }

    // -- joint load ----------------------------------------------------------

    /// A joint's load as a row: its name, a bar for how much of what it is
    /// estimated to hold it is holding, and what it holds up.
    fn load_row(&self, load: &JointLoad) -> ListRow {
        let units = self.settings.analyze;
        let title = self.rig.joint(load.joint).map_or_else(String::new, |j| crate::ui::pose::joint_name(&self.rig, j));
        let mut kind = load.grips.first().map_or_else(String::new, |g| t(g.label()).to_owned());
        if load.grips.len() > 1 {
            kind = format!("{kind} ×{}", load.grips.len());
        }
        let n = thousands(load.carried_parts as u64);
        let weight = view::weight(load.carried_g, units.weight);
        let holds = match load.carried {
            Carried::Child => tf("carries {n} parts, {weight}", &[("n", &n), ("weight", &weight)]),
            Carried::Rest => tf("holds up the rest, {n} parts, {weight}", &[("n", &n), ("weight", &weight)]),
            Carried::Shared => tf("shares {n} parts, {weight} with the floor", &[("n", &n), ("weight", &weight)]),
        };
        let moment = format!("{:.1}", load.moment_nmm);
        let mut detail = if load.turns_freely {
            tf("{moment} N·mm · {kind} · {holds}", &[("moment", &moment), ("kind", &kind), ("holds", &holds)])
        } else {
            tf(
                "{moment} of est. {capacity} N·mm · {kind} · {holds}",
                &[
                    ("moment", &moment),
                    ("capacity", &format!("{:.1}", load.capacity_nmm)),
                    ("kind", &kind),
                    ("holds", &holds),
                ],
            )
        };
        if load.unweighed > 0 {
            detail.push_str(" · ");
            detail.push_str(&tf("{n} with no weight", &[("n", &thousands(load.unweighed as u64))]));
        }
        // A joint made to turn has no ratio to draw.
        let meter = (!load.turns_freely).then_some(Meter { ratio: load.ratio });
        ListRow { title, detail, meter }
    }

    /// The joints made to turn freely, largest moment first: not ranked,
    /// since what holds them is not their grip.
    fn free_list(&self) -> Option<PartList> {
        let free = &self.loads.free;
        (!free.is_empty()).then(|| PartList {
            title: t("Turns freely · held by something the rig does not see").to_owned(),
            rows: free.iter().take(LISTED).map(|l| self.load_row(l)).collect(),
            more: free.len().saturating_sub(LISTED),
        })
    }

    /// The joint row `row` of the Joint load result is about: the ranked
    /// rows first, then the ones that turn freely.
    fn load_at(&self, row: usize) -> Option<JointId> {
        let ranked = self.loads.joints.len().min(LISTED);
        if row < ranked {
            self.loads.joints.get(row).map(|l| l.joint)
        } else {
            self.loads.free.get(row - ranked).map(|l| l.joint)
        }
    }

    /// The joints most at risk, as a list with Go to on each.
    pub(super) fn load_list(&self, take: usize) -> PartList {
        PartList {
            title: t("Most at risk first · estimated").to_owned(),
            rows: self.loads.joints.iter().take(take).map(|l| self.load_row(l)).collect(),
            more: self.loads.joints.len().saturating_sub(take),
        }
    }

    /// POSE's review of joint load: the joints most at risk in the pose
    /// shown, or `None` while the rig has no joints.
    pub(super) fn load_review(&self) -> Option<crate::ui::pose::joint::LoadReview> {
        if self.loads.joints.is_empty() {
            return None;
        }
        Some(crate::ui::pose::joint::LoadReview {
            list: self.load_list(LOADS_REVIEWED),
            joints: self.loads.joints.iter().take(LOADS_REVIEWED).map(|l| l.joint).collect(),
            free: self.loads.free.len(),
        })
    }

    /// Select a joint's two parts and frame them, and make it the joint in
    /// hand in POSE.
    pub(super) fn go_to_joint_load(&mut self, joint: JointId) {
        let Some(j) = self.rig.joint(joint).copied() else { return };
        self.pose_draft.selected = Some(joint);
        self.select_and_frame(&[j.parts.0, j.parts.1]);
        self.status = tf("Selected the parts of {joint}.", &[("joint", &crate::ui::pose::joint_name(&self.rig, &j))]);
    }

    /// Go to what a result is about: its parts selected and framed, and the
    /// result drawn over the model.
    pub(super) fn analyze_go(&mut self, kind: Kind) {
        match kind {
            Kind::Collision => {
                self.settings.viewport.show_collisions = true;
                if let Some((_, found)) = self.collision_list() {
                    let mut ids: Vec<PartInstanceId> = found.iter().flat_map(|c| [c.parts.0, c.parts.1]).collect();
                    ids.sort_unstable();
                    ids.dedup();
                    self.select_and_frame(&ids);
                    self.status = plural(
                        found.len(),
                        "Selected the {n} overlapping pair.",
                        "Selected the parts of {n} overlapping pairs.",
                    );
                }
            }
            Kind::Weight => {
                let model = self.workspace.model();
                let ids: Vec<PartInstanceId> = model
                    .iter()
                    .filter(|i| model.weight_override(i.part).is_none() && self.catalog.part(i.part).weight_g <= 0.0)
                    .map(|i| i.id)
                    .collect();
                self.select_and_frame(&ids);
            }
            Kind::Connections => {
                let a = &self.analysis;
                let mut ids: Vec<PartInstanceId> =
                    a.floating.iter().copied().chain(a.groups.iter().skip(1).flatten().copied()).collect();
                if ids.is_empty() {
                    ids = a.held_by_contact.clone();
                }
                self.select_and_frame(&ids);
            }
            Kind::JointLoad => {
                if let Some(first) = self.load_at(0) {
                    self.go_to_joint_load(first);
                }
            }
            _ => {
                self.analyze.overlay = true;
                self.frame_model();
            }
        }
    }

    /// The pose comparison, if it was made for this revision; `Err` with the
    /// revision it was made for when it was not.
    fn reports_now(&self) -> Option<Result<&[litor_build::stability::PoseReport], u64>> {
        let (at, reports) = self.pose_reports.as_ref()?;
        Some(if *at == self.workspace.revision() { Ok(reports.as_slice()) } else { Err(*at) })
    }

    fn part_name(&self, id: PartInstanceId) -> String {
        self.workspace
            .model()
            .get(id)
            .map_or_else(|| crate::ui::inspector::instance_label(id), |i| self.catalog.part(i.part).name.clone())
    }

    // -- left dock ----------------------------------------------------------

    /// ANALYZE's left dock: what the numbers belong to, the results, and the
    /// caveat at the foot.
    pub(super) fn analyze_left(&mut self, ui: &mut egui::Ui) {
        let pad = view::PAD as i8;
        let mut pick = None;
        egui::Frame::NONE
            .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::XL as i8, bottom: 0 })
            .show(ui, |ui| {
                ui.label(egui::RichText::new(t("Analyze")).size(theme::text::TITLE).color(theme::INK));
                ui.add_space(theme::space::MD);
                let context = self.analyze_context();
                pick = view::context_box(ui, &context);
                ui.add_space(theme::space::MD);
            });
        if let Some(pick) = pick {
            self.analyze_pick(pick);
        }

        let rows = self.analyze_rows();
        // Said once, quietly, under the results it changes.
        let set = self.analyze_weights().set_line();
        // The caveat under the list, as tall as it was last frame: it wraps
        // to more lines in a narrower dock, and a guess left it running
        // under the status bar.
        let footer_id = ui.scope_id().with("litor.analyze.caveat");
        let footer = ui.data(|d| d.get_temp::<f32>(footer_id)).unwrap_or(76.0);
        let height = (ui.available_height() - footer).max(0.0);
        let mut picked = None;
        let mut export = false;
        egui::ScrollArea::vertical()
            .id_salt("litor.analyze.nav")
            .max_height(height)
            .min_scrolled_height(height)
            .auto_shrink([false, false])
            .show(ui, |ui| {
                egui::Frame::NONE
                    .inner_margin(egui::Margin { left: theme::space::MD as i8, right: theme::space::MD as i8, top: 0, bottom: pad })
                    .show(ui, |ui| {
                        picked = view::navigator(ui, &rows, self.analyze.selected);
                        if let Some(line) = &set {
                            ui.add_space(theme::space::MD);
                            egui::Frame::NONE
                                .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, 0))
                                .show(ui, |ui| view::quiet(ui, line));
                        }
                        ui.add_space(theme::space::MD);
                        export = ui
                            .add(
                                ultima_egui::Button::new(t("Export results…"))
                                    .ghost()
                                    .size(ultima_egui::Size::Sm)
                                    .leading_icon(ultima_egui::icons::DOWNLOAD),
                            )
                            .on_hover_text(t("Write these results to a JSON, CSV or Markdown file on this Mac"))
                            .clicked();
                    });
            });
        if let Some(kind) = picked {
            self.analyze.selected = kind;
        }
        if export {
            self.open_export_results();
        }
        let top = ui.cursor().top();
        theme::hairline(ui);
        let caveat = egui::Frame::NONE
            .inner_margin(egui::Margin::symmetric(pad, theme::space::XL as i8))
            .show(ui, view::caveat);
        let used = caveat.response.rect.bottom() - top;
        if (used - footer).abs() > 0.5 {
            ui.data_mut(|d| d.insert_temp(footer_id, used));
            ui.ctx().request_repaint();
        }
    }

    fn analyze_context(&self) -> Context {
        let rev = self.analyze_rev();
        let mut models = vec![Choice::new(rev.clone(), true).hint(t("current"))];
        for record in self.build_log.iter().rev().take(REVISIONS_LISTED) {
            models.push(
                Choice::new(tf("Open saved r{n} as a copy", &[("n", &record.revision)]), false)
                    .hint(crate::ui::home::ago(unix_now(), record.at)),
            );
        }
        let (pose, saved) = self.analyze_pose();
        let mut poses = vec![Choice::new(t("As built"), self.pose.is_empty())];
        for (index, named) in self.poses.poses.iter().enumerate() {
            poses.push(Choice::new(named.name.clone(), saved == Some(index)));
        }
        Context { model: rev, models, pose, poses }
    }

    fn analyze_pick(&mut self, pick: ContextPick) {
        use crate::ui::pose::PoseAction;
        match pick {
            ContextPick::Model(0) => {}
            ContextPick::Model(index) => {
                if let Some(record) = self.build_log.iter().rev().nth(index - 1) {
                    let revision = record.revision;
                    self.ask_open_revision(revision);
                }
            }
            ContextPick::Pose(0) => {
                if !self.pose.is_empty() {
                    self.pose_action(PoseAction::ResetAll);
                }
            }
            ContextPick::Pose(index) => {
                self.pose_draft.selected_pose = Some(index - 1);
                self.pose_action(PoseAction::LoadPose(index - 1));
            }
        }
    }

    /// One row per result, with its one-line value.
    fn analyze_rows(&mut self) -> Vec<NavRow> {
        let weights = self.analyze_weights();
        let collisions = self.collision_list();
        let units = self.settings.analyze;
        let a = &self.analysis;
        let empty = a.part_count == 0;
        let known = weights.known_share() >= KNOWN_ENOUGH;
        let review = self.rig.review().review;
        let not = |text: &'static str| t(text).to_owned();
        Kind::ALL
            .iter()
            .map(|&kind| {
                let (value, tone) = match kind {
                    _ if empty => (not("Nothing built yet"), Tone::Neutral),
                    Kind::Connections => {
                        let joined = thousands(a.connections.len() as u64);
                        let value = if review > 0 {
                            tf(
                                "{n} joined · {review} to review",
                                &[("n", &joined), ("review", &thousands(review as u64))],
                            )
                        } else {
                            tf("{n} joined", &[("n", &joined)])
                        };
                        let tone = if review > 0 || !a.floating.is_empty() || a.groups.len() > 1 {
                            Tone::Warn
                        } else {
                            Tone::Neutral
                        };
                        (value, tone)
                    }
                    Kind::Collision => match &collisions {
                        None => (not("Checking…"), Tone::Neutral),
                        Some((CollisionState::Posed, c)) if c.is_empty() => (not("No overlaps in this pose"), Tone::Neutral),
                        Some((_, c)) if c.is_empty() => (not("No overlaps"), Tone::Neutral),
                        Some((CollisionState::Posed, c)) => {
                            (plural(c.len(), "{n} overlap in this pose", "{n} overlaps in this pose"), Tone::Bad)
                        }
                        Some((_, c)) => (plural(c.len(), "{n} overlap", "{n} overlaps"), Tone::Bad),
                    },
                    Kind::Weight => {
                        let mut value = view::weight(a.total_weight_g, units.weight);
                        if weights.estimated > 0 || weights.left_out() > 0 {
                            value = tf("{weight} · est.", &[("weight", &value)]);
                        }
                        (value, Tone::Neutral)
                    }
                    Kind::CentreOfMass if !known => (not("Insufficient data"), Tone::Warn),
                    Kind::CentreOfMass => {
                        (tf("{length} up", &[("length", &view::length(a.centre_of_mass[1], units.length))]), Tone::Neutral)
                    }
                    Kind::GroundContact if a.ground_contacts == 0 => (not("No ground contact"), Tone::Warn),
                    Kind::GroundContact => (plural(a.ground_contacts, "{n} contact", "{n} contacts"), Tone::Neutral),
                    Kind::Stability if a.balance == Balance::Indeterminate || !known => {
                        (not("Insufficient data"), Tone::Warn)
                    }
                    Kind::Stability => (t(a.balance.label()).to_owned(), balance_tone(a.balance)),
                    Kind::JointLoad => match self.loads.joints.first() {
                        None if !self.loads.free.is_empty() => (not("Every joint turns freely"), Tone::Neutral),
                        None => (not("No joints"), Tone::Neutral),
                        Some(top) => {
                            let m = Meter { ratio: top.ratio };
                            (tf("{percent} at most · est.", &[("percent", &m.percent())]), m.tone())
                        }
                    },
                };
                NavRow { kind, value, tone }
            })
            .collect()
    }

    // -- right dock ---------------------------------------------------------

    /// ANALYZE's right dock: the selected result.
    pub(super) fn analyze_result(&mut self, ui: &mut egui::Ui) {
        let kind = self.analyze.selected;
        let (header, body) = self.analyze_body(kind);
        let mut units = self.settings.analyze;
        let action = view::result_dock(ui, &header, &body, &mut units);
        if units != self.settings.analyze {
            self.settings.analyze = units;
        }
        if let Some(action) = action {
            self.analyze_act(kind, action);
        }
    }

    /// The dock's title, its meta line, and what it says.
    fn analyze_body(&mut self, kind: Kind) -> (Header, Body) {
        let computed = self.analyze_observe();
        let weights = self.analyze_weights();
        let collisions = self.collision_list();
        let built = self.collisions_now().unwrap_or_default();
        let coverage = self.analyze_coverage();
        let unjoined = self.unjoined();
        let rev = self.analyze_rev();
        let (pose, _) = self.analyze_pose();
        let now = unix_now();
        let when = |at: u64| tf("computed {ago}", &[("ago", &crate::ui::home::ago(now, at))]);
        let mut meta = format!("{rev} · {pose} · {}", when(computed));
        let units = self.settings.analyze;
        let a = &self.analysis;
        let known = weights.known_share() >= KNOWN_ENOUGH;
        let nothing = Body::NotAnalyzed {
            why: t("Nothing built yet. Add parts in Build and every result here fills in.").to_owned(),
            run: false,
        };
        let insufficient = || Body::Insufficient {
            why: t("Too much of the weight is unknown to place the centre of mass honestly.").to_owned(),
            missing: vec![
                Basis::new(BasisKind::Missing, weights.missing_line()),
                Basis::new(
                    BasisKind::Assumption,
                    tf(
                        "Needs at least {need}% of parts weighed · now {now}%",
                        &[
                            ("need", &format!("{:.0}", KNOWN_ENOUGH * 100.0)),
                            ("now", &format!("{:.0}", (weights.known_share() * 100.0).floor())),
                        ],
                    ),
                ),
            ],
            // A weight is typed in BUILD's inspector, one part at a time, and
            // estimating a missing part from its size does not exist yet, so
            // neither is offered here.
            offers: Vec::new(),
        };
        let reports = match self.reports_now() {
            Some(Ok(r)) => Some(r.to_vec()),
            _ => None,
        };

        let body = match kind {
            _ if a.part_count == 0 => nothing,
            Kind::JointLoad if self.loads.joints.is_empty() && self.loads.free.is_empty() => Body::NotAnalyzed {
                why: t("The rig has no joints, so there is nothing to load. A model in one piece has none; Pose shows what auto rig found.")
                    .to_owned(),
                run: false,
            },
            Kind::JointLoad => {
                let loads = &self.loads;
                let top = loads.joints.first().map(|l| Meter { ratio: l.ratio });
                let heaviest = loads.joints.iter().map(|l| l.moment_nmm).fold(0.0_f32, f32::max);
                let high = loads.joints.iter().filter(|l| l.ratio >= Meter::HIGH).count();
                let mut measured = vec![
                    Measure::text(t("Joints"), thousands((loads.joints.len() + loads.free.len()) as u64)),
                    Measure::text(t("At or over 100%"), thousands(loads.over() as u64)),
                    Measure::text(t("At or over 50%"), thousands(high as u64)),
                    Measure::text(t("Largest moment"), format!("{heaviest:.1} N·mm")),
                ];
                if !loads.free.is_empty() {
                    measured.push(Measure::text(t("Turning freely"), thousands(loads.free.len() as u64)));
                }
                if loads.unweighed > 0 {
                    measured.push(Measure::text(t("Parts with no weight"), thousands(loads.unweighed as u64)));
                }
                measured.push(Measure::text(t("Holding table"), litor_build::load::TABLE_VERSION));
                let mut based_on = vec![Basis::new(
                    BasisKind::Estimated,
                    t("How hard each kind of joint holds is an estimate, not a measurement"),
                )];
                if loads.unweighed > 0 {
                    based_on.push(Basis::new(
                        BasisKind::Missing,
                        tf("{n} parts with no weight data · in no load", &[("n", &thousands(loads.unweighed as u64))]),
                    ));
                }
                based_on.push(Basis::new(BasisKind::Assumption, tf("Gravity only, standing still, in {pose}", &[("pose", &pose)])));
                based_on.push(Basis::new(
                    BasisKind::Assumption,
                    if loads.hung {
                        t("Nothing rests on the floor, so each piece hangs from the body that holds still")
                    } else {
                        t("The floor holds up what rests on it; a joint holds what is beyond it")
                    },
                ));
                based_on.push(Basis::new(
                    BasisKind::Assumption,
                    t("A hinge, pin or clip is pulled round only about its own axis; a ball every way"),
                ));
                if !loads.free.is_empty() {
                    based_on.push(Basis::new(
                        BasisKind::Assumption,
                        t("A plain pin, an axle in a round hole or a turntable is made to turn; it is listed apart, with no ratio"),
                    ));
                }
                based_on.extend(weights.basis());
                Body::Ready(Ready {
                    verdict: Value::Text(match top {
                        Some(m) => tf("{percent} at most", &[("percent", &m.percent())]),
                        None => t("Every joint turns freely").to_owned(),
                    }),
                    tone: top.map_or(Tone::Neutral, Meter::tone),
                    confidence: Some(t("Estimated").to_owned()),
                    measured,
                    based_on,
                    note: Some(
                        t("Estimates for comparing joints with each other, not engineering figures. Over 100% means a joint may not hold, not that it will break.")
                            .to_owned(),
                    ),
                    shown: false,
                    list: Some(self.load_list(LISTED)),
                    also: self.free_list(),
                })
            }
            Kind::Connections => {
                let review = self.rig.review().review;
                let engaged: u32 = a.connections.iter().map(|c| c.count).sum();
                let groups = a.groups.len();
                let mut measured = vec![
                    Measure::text(t("Joined pairs"), thousands(a.connections.len() as u64)),
                    Measure::text(t("Connectors engaged"), thousands(u64::from(engaged))),
                    Measure::text(t("Separate groups"), thousands(groups.max(1) as u64)),
                    Measure::text(t("Unsupported parts"), thousands(a.floating.len() as u64)),
                ];
                if !a.held_by_contact.is_empty() {
                    measured.push(Measure::text(t("Held by contact only"), thousands(a.held_by_contact.len() as u64)));
                }
                if review > 0 {
                    measured.push(Measure::text(t("Joints to review"), thousands(review as u64)));
                }
                let mut based_on = vec![Basis::new(
                    BasisKind::Assumption,
                    t("Joined means through connectors. Touching is contact, not a connection."),
                )];
                if a.free_parts > 0 {
                    based_on.push(Basis::new(
                        BasisKind::Missing,
                        tf("{n} parts not examined · imported, off the lattice", &[("n", &thousands(a.free_parts as u64))]),
                    ));
                }
                if a.posed_parts > 0 {
                    based_on.push(Basis::new(
                        BasisKind::Assumption,
                        tf("{n} parts moved by the pose", &[("n", &thousands(a.posed_parts as u64))]),
                    ));
                }
                measured.push(Measure::text(
                    t("Parts with connectors read"),
                    tf(
                        "{n} of {all}",
                        &[("n", &thousands(coverage.with_any() as u64)), ("all", &thousands(coverage.instances as u64))],
                    ),
                ));
                based_on.push(Basis::new(
                    BasisKind::Assumption,
                    t("Bars, clips, balls and click hinges are read off the parts' round shapes; turntables are not read"),
                ));
                if !coverage.without.is_empty() {
                    let placed: usize = coverage.without.iter().map(|u| u.count).sum();
                    based_on.push(Basis::new(
                        BasisKind::Missing,
                        tf(
                            "{kinds} kinds of part with no connector read · {n} in the model",
                            &[("kinds", &coverage.without.len()), ("n", &thousands(placed as u64))],
                        ),
                    ));
                }
                let list = (!unjoined.is_empty()).then(|| PartList {
                    title: t("Joined by nothing Litor reads").to_owned(),
                    rows: unjoined
                        .iter()
                        .take(LISTED)
                        .map(|(id, floating)| ListRow {
                            title: self.part_name(*id),
                            detail: if *floating { t("Nothing under it") } else { t("Touching the model only") }.to_owned(),
                            meter: None,
                        })
                        .collect(),
                    more: unjoined.len().saturating_sub(LISTED),
                });
                let problem = groups > 1 || !a.floating.is_empty();
                let note = if groups > 1 {
                    Some(tf(
                        "The model is in {groups} separate groups; the largest holds {n} parts.",
                        &[("groups", &groups), ("n", &thousands(a.groups.first().map_or(0, Vec::len) as u64))],
                    ))
                } else if !a.floating.is_empty() {
                    Some(plural(a.floating.len(), "{n} part with nothing under it.", "{n} parts with nothing under them."))
                } else if !a.held_by_contact.is_empty() {
                    Some(plural(
                        a.held_by_contact.len(),
                        "{n} part touches the model but is joined by nothing Litor reads: a clip, a bar, an unmarked hole.",
                        "{n} parts touch the model but are joined by nothing Litor reads: clips, bars, unmarked holes.",
                    ))
                } else if review > 0 {
                    Some(plural(
                        review,
                        "{n} joint the rig is not sure of. Review it before trusting a pose.",
                        "{n} joints the rig is not sure of. Review them before trusting a pose.",
                    ))
                } else {
                    Some(t("Every examined part is joined to the rest.").to_owned())
                };
                Body::Ready(Ready {
                    verdict: Value::Text(tf("{n} joined", &[("n", &thousands(a.connections.len() as u64))])),
                    tone: if problem { Tone::Warn } else { Tone::Neutral },
                    confidence: None,
                    measured,
                    based_on,
                    note,
                    shown: false,
                    list,
                    also: None,
                })
            }
            Kind::Collision => match collisions {
                None if self.background.held == Some(self.workspace.revision()) => Body::NotAnalyzed {
                    why: t("Cancelled. Run it to check this revision for overlaps.").to_owned(),
                    run: true,
                },
                None => match self.inspecting_stage() {
                    Some(stage) => Body::Analyzing { step: t(stage).to_owned(), progress: None, cancel: true },
                    None => Body::Analyzing {
                        step: t("Checking for overlaps once the model sits still.").to_owned(),
                        progress: None,
                        cancel: false,
                    },
                },
                Some((state, found)) => {
                    let at = self.analyze.collided.map_or(now, |(_, at)| at);
                    let posed = state == CollisionState::Posed;
                    meta = format!("{rev} · {} · {}", if posed { pose.as_str() } else { t("As built") }, when(at));
                    let deepest = found.iter().map(|c| c.depth).fold(0.0_f32, f32::max);
                    let mut measured = vec![Measure::text(t("Overlapping pairs"), thousands(found.len() as u64))];
                    if !found.is_empty() {
                        measured.push(Measure::length(t("Deepest overlap"), deepest, ""));
                    }
                    let new = |c: &litor_build::Collision| posed && !built.iter().any(|b| b.parts == c.parts);
                    if posed {
                        measured.push(Measure::text(t("As built"), thousands(built.len() as u64)));
                        let made = found.iter().filter(|c| new(c)).count();
                        measured.push(Measure::text(t("New in this pose"), thousands(made as u64)));
                    }
                    let state_line = if posed {
                        tf(
                            "In {pose}: pairs the pose moves against each other are checked again, the rest as built",
                            &[("pose", &pose)],
                        )
                    } else {
                        t("The model as built, before the pose").to_owned()
                    };
                    let list = (!found.is_empty()).then(|| PartList {
                        title: t("Overlapping pairs").to_owned(),
                        rows: found
                            .iter()
                            .take(LISTED)
                            .map(|c| ListRow {
                                title: format!("{} · {}", self.part_name(c.parts.0), self.part_name(c.parts.1)),
                                detail: if new(c) {
                                    tf("By {depth} · new in this pose", &[("depth", &view::length(c.depth, units.length))])
                                } else {
                                    tf("By {depth}", &[("depth", &view::length(c.depth, units.length))])
                                },
                                meter: None,
                            })
                            .collect(),
                        more: found.len().saturating_sub(LISTED),
                    });
                    Body::Ready(Ready {
                        verdict: Value::Text(match (found.is_empty(), posed) {
                            (true, true) => t("No overlaps in this pose").to_owned(),
                            (true, false) => t("No overlaps").to_owned(),
                            (false, true) => plural(found.len(), "{n} overlap in this pose", "{n} overlaps in this pose"),
                            (false, false) => plural(found.len(), "{n} overlap", "{n} overlaps"),
                        }),
                        tone: if found.is_empty() { Tone::Neutral } else { Tone::Bad },
                        confidence: None,
                        measured,
                        based_on: vec![
                            Basis::new(
                                BasisKind::Assumption,
                                t("Checked on simplified shapes; treat small overlaps as approximate"),
                            ),
                            Basis::new(BasisKind::Assumption, state_line),
                        ],
                        note: (!found.is_empty())
                            .then(|| t("Overlapping parts do not hold each other; they could not be built this way.").to_owned()),
                        shown: self.settings.viewport.show_collisions,
                        list,
                        also: None,
                    })
                }
            },
            Kind::Weight => {
                let mut measured = vec![
                    Measure::text(t("Total weight"), view::weight(a.total_weight_g, units.weight)),
                    Measure::text(t("Parts"), thousands(a.part_count as u64)),
                    Measure::text(t("Part and colour pairs"), thousands(a.distinct_batches as u64)),
                ];
                if let Some((min, max)) = self.model_bounds {
                    let size = max - min;
                    let span = |ldu: f32| view::length(ldu, units.length);
                    measured.push(Measure::text(t("Size"), format!("{} × {} × {}", span(size.x), span(size.z), span(size.y))));
                }
                let total: f32 = self.bodies.iter().map(|b| b.mass_g).sum::<f32>().max(1e-3);
                if self.bodies.len() > 1 {
                    for body in self.bodies.iter().take(3) {
                        measured.push(Measure::text(
                            tf("{name} · {n} parts", &[("name", &body.name), ("n", &body.parts)]),
                            format!("{} · {:.0}%", view::weight(body.mass_g, units.weight), body.mass_g / total * 100.0),
                        ));
                    }
                }
                let note = (weights.estimated > 0)
                    .then(|| t("An estimated weight comes from the part's size and its category's density.").to_owned());
                Body::Ready(Ready {
                    verdict: Value::Text(view::weight(a.total_weight_g, units.weight)),
                    tone: Tone::Neutral,
                    confidence: Some(weights.confidence().to_owned()),
                    measured,
                    based_on: weights.basis(),
                    note,
                    shown: self.heatmap,
                    list: None,
                    also: None,
                })
            }
            Kind::CentreOfMass if !known => insufficient(),
            Kind::CentreOfMass => {
                let com = a.centre_of_mass;
                let mut measured = vec![
                    Measure::length(t("Height above ground"), com[1], ""),
                    Measure::signed(t("Across (x)"), com[0], ""),
                    Measure::signed(t("Depth (z)"), com[2], ""),
                    Measure::text(t("Total weight"), view::weight(a.total_weight_g, units.weight)),
                ];
                if let Some(reports) = &reports
                    && reports.len() > 1
                {
                    let most = reports.iter().map(|r| r.shift_mm).fold(0.0_f32, f32::max);
                    measured.push(Measure::length(t("Moves across poses"), view::ldu_of_mm(most), t(" at most")));
                }
                let mut based_on = weights.basis();
                if a.posed_parts > 0 {
                    based_on.push(Basis::new(
                        BasisKind::Assumption,
                        tf("{n} parts where the pose puts them", &[("n", &thousands(a.posed_parts as u64))]),
                    ));
                }
                Body::Ready(Ready {
                    verdict: Value::Length { ldu: com[1], after: t(" up").to_owned() },
                    tone: Tone::Neutral,
                    confidence: Some(weights.confidence().to_owned()),
                    measured,
                    based_on,
                    note: Some(t("Where the model's weight balances. Shown over the model with its plumb line.").to_owned()),
                    shown: self.analyze.overlay,
                    list: None,
                    also: None,
                })
            }
            Kind::GroundContact => {
                let none = a.ground_contacts == 0;
                Body::Ready(Ready {
                    verdict: Value::Text(if none {
                        t("No ground contact").to_owned()
                    } else {
                        plural(a.ground_contacts, "{n} contact", "{n} contacts")
                    }),
                    tone: if none { Tone::Warn } else { Tone::Neutral },
                    confidence: None,
                    measured: vec![
                        Measure::text(t("Parts on the ground"), thousands(a.ground_contacts as u64)),
                        Measure::text(t("Footprint area"), tf("{n} mm2", &[("n", &format!("{:.0}", a.support_area_mm2))])),
                        Measure::text(t("Support area corners"), a.support_polygon.len().to_string()),
                    ],
                    based_on: vec![Basis::new(
                        BasisKind::Assumption,
                        t("Flat and level ground; a part at or below the plate bears weight"),
                    )],
                    note: Some(if none {
                        t("Nothing rests on the build plate, so the balance cannot be judged.").to_owned()
                    } else {
                        t("The support area is the outline around everything resting on the plate.").to_owned()
                    }),
                    shown: self.analyze.overlay,
                    list: None,
                    also: None,
                })
            }
            Kind::Stability if a.balance == Balance::Indeterminate => Body::Insufficient {
                why: t("Most parts are placed freely, off the lattice, so what holds them up cannot be worked out.")
                    .to_owned(),
                missing: vec![Basis::new(
                    BasisKind::Missing,
                    tf("{n} parts not examined · imported, off the lattice", &[("n", &thousands(a.free_parts as u64))]),
                )],
                offers: Vec::new(),
            },
            Kind::Stability if !known => insufficient(),
            Kind::Stability => {
                let margin = view::ldu_of_mm(a.balance_margin_mm);
                let shown_margin = view::length(margin.abs(), units.length);
                let mut measured = Vec::new();
                if a.balance != Balance::Unknown {
                    measured.push(Measure::signed(t("Margin to the support edge"), margin, ""));
                }
                measured.push(Measure::length(t("Centre of mass height"), a.centre_of_mass[1], ""));
                measured.push(Measure::text(t("Ground contacts"), thousands(a.ground_contacts as u64)));
                measured.push(Measure::text(t("Total weight"), view::weight(a.total_weight_g, units.weight)));
                let mut based_on = weights.basis();
                based_on.push(Basis::new(BasisKind::Assumption, t("Rigid parts, no clutch slip, flat and level ground")));
                if a.lean_deg >= 0.05 {
                    based_on.push(Basis::new(
                        BasisKind::Assumption,
                        tf("Rocks onto its lowest points, leaning {deg}°", &[("deg", &format!("{:.1}", a.lean_deg))]),
                    ));
                }
                let mut note = match a.balance {
                    Balance::Stable => tf(
                        "The centre of mass sits {margin} inside the edge of the support area.",
                        &[("margin", &shown_margin)],
                    ),
                    Balance::Marginal => tf(
                        "The centre of mass is within {margin} of the support edge; a small push tips it.",
                        &[("margin", &shown_margin)],
                    ),
                    Balance::Unstable => tf(
                        "The centre of mass is {margin} outside the support area; it tips over.",
                        &[("margin", &shown_margin)],
                    ),
                    _ => t("Nothing rests on the build plate, so there is nothing to stand on.").to_owned(),
                };
                if !self.pose.is_empty()
                    && let Some(rest) = reports.as_ref().and_then(|r| r.first())
                {
                    note.push(' ');
                    note.push_str(&tf(
                        "As built the margin is {margin}.",
                        &[("margin", &view::signed_length(view::ldu_of_mm(rest.margin_mm), units.length))],
                    ));
                }
                Body::Ready(Ready {
                    verdict: Value::Text(t(a.balance.label()).to_owned()),
                    tone: balance_tone(a.balance),
                    confidence: Some(weights.confidence().to_owned()),
                    measured,
                    based_on,
                    note: Some(note),
                    shown: self.analyze.overlay,
                    list: None,
                    also: None,
                })
            }
        };
        (Header { title: kind.label().to_owned(), meta }, body)
    }

    fn analyze_act(&mut self, kind: Kind, action: ResultAction) {
        match action {
            ResultAction::Recompute | ResultAction::Run => {
                match kind {
                    Kind::Collision => {
                        self.inspection = None;
                        self.background.held = None;
                        self.refresh_inspection();
                    }
                    _ => {
                        // The live numbers are worked out again on the next
                        // frame; the time they carry moves with them.
                        self.uploaded = None;
                        self.analyze.live = None;
                    }
                }
                self.status = tf(
                    "{what} recomputed for rev {n}.",
                    &[("what", &kind.label()), ("n", &thousands(self.workspace.revision()))],
                );
            }
            ResultAction::ShowInViewport => self.analyze_show(kind),
            // The collision check runs on a worker for a large model
            // (`background.rs`); the live numbers are worked out in the frame
            // and have nothing to cancel.
            ResultAction::Cancel => {
                if kind == Kind::Collision {
                    self.cancel_inspection();
                    self.status = t("Stopped checking for overlaps.").into();
                }
            }
            // No way round missing weights exists yet.
            ResultAction::Offer(_) => {}
            ResultAction::GoTo(row) => self.analyze_go_row(kind, row),
        }
    }

    /// Go to one row of a result's list: both parts of an overlapping pair,
    /// or the one part joined by nothing.
    fn analyze_go_row(&mut self, kind: Kind, row: usize) {
        match kind {
            Kind::Collision => {
                let Some((_, found)) = self.collision_list() else { return };
                let Some(c) = found.get(row) else { return };
                let (a, b) = c.parts;
                self.settings.viewport.show_collisions = true;
                self.select_and_frame(&[a, b]);
                self.status = tf("Selected {a} and {b}.", &[("a", &self.part_name(a)), ("b", &self.part_name(b))]);
            }
            Kind::Connections => {
                let Some((id, _)) = self.unjoined().get(row).copied() else { return };
                self.select_and_frame(&[id]);
                self.status = tf("Selected {a}.", &[("a", &self.part_name(id))]);
            }
            Kind::JointLoad => {
                if let Some(joint) = self.load_at(row) {
                    self.go_to_joint_load(joint);
                }
            }
            _ => {}
        }
    }

    /// Draw a result over the model, and frame it.
    fn analyze_show(&mut self, kind: Kind) {
        match kind {
            // The most loaded joint, selected and framed: the whole model
            // framed says nothing about a joint.
            Kind::JointLoad => return self.analyze_go(Kind::JointLoad),
            Kind::Collision => self.settings.viewport.show_collisions = true,
            Kind::Weight => {
                self.heatmap = !self.heatmap;
                self.uploaded = None;
            }
            Kind::Connections => {
                let a = &self.analysis;
                let ids: Vec<PartInstanceId> =
                    a.floating.iter().copied().chain(a.groups.iter().skip(1).flatten().copied()).collect();
                if !ids.is_empty() {
                    self.selection.clear();
                    self.selection.extend(ids.iter().copied());
                    self.status = plural(
                        ids.len(),
                        "Selected {n} part not joined to the main group.",
                        "Selected {n} parts not joined to the main group.",
                    );
                }
            }
            _ => self.analyze.overlay = true,
        }
        self.frame_model();
    }

    // -- bottom panel -------------------------------------------------------

    /// The Findings tab: each thing that wants a look, and the way to it.
    /// Returns a finding the shell should go to itself.
    pub(super) fn analyze_findings(&mut self, ui: &mut egui::Ui, found: &[Finding]) -> Option<Finding> {
        if self.workspace.model().is_empty() {
            crate::ui::empty_note(ui, t("Nothing built yet."));
            return None;
        }
        let weights = self.analyze_weights();
        let (pose, _) = self.analyze_pose();
        let units = self.settings.analyze;
        let collisions = self.collision_list().map(|(_, c)| c).unwrap_or_default();
        let margin = view::length(view::ldu_of_mm(self.analysis.balance_margin_mm).abs(), units.length);
        // What a row's action does: a result to open here, or the shell's.
        enum Go {
            Result(Kind),
            Shell(Finding),
        }
        let mut rows: Vec<(FindingRow, Go)> = Vec::new();
        for finding in found {
            let row = match finding.look {
                Look::Collisions => {
                    let detail = collisions
                        .iter()
                        .take(2)
                        .map(|c| {
                            tf(
                                "{a} overlaps {b} by {depth}",
                                &[
                                    ("a", &self.part_name(c.parts.0)),
                                    ("b", &self.part_name(c.parts.1)),
                                    ("depth", &view::length(c.depth, units.length)),
                                ],
                            )
                        })
                        .collect::<Vec<_>>()
                        .join("; ");
                    (FindingRow { tone: Tone::Bad, title: finding.short(), detail, action: t("Go to") }, Go::Result(Kind::Collision))
                }
                Look::Review => (
                    FindingRow {
                        tone: Tone::Warn,
                        title: finding.long(),
                        detail: t("The rig is not sure of these joints; check them before trusting a pose").to_owned(),
                        action: t("Review"),
                    },
                    Go::Shell(*finding),
                ),
                Look::Placeholders => (
                    FindingRow {
                        tone: Tone::Warn,
                        title: finding.long(),
                        detail: t("Left out of weight and centre of mass").to_owned(),
                        action: t("Go to"),
                    },
                    Go::Result(Kind::Weight),
                ),
                Look::FileNotes => (
                    FindingRow {
                        tone: Tone::Warn,
                        title: finding.long(),
                        detail: t("What the file held that this model cannot use, kept for the next save").to_owned(),
                        action: t("Show list"),
                    },
                    Go::Shell(*finding),
                ),
                Look::Unsupported => (
                    FindingRow {
                        tone: Tone::Warn,
                        title: finding.long(),
                        detail: t("Nothing joins them to the rest of the model").to_owned(),
                        action: t("Go to"),
                    },
                    Go::Result(Kind::Connections),
                ),
                Look::Groups => (
                    FindingRow {
                        tone: Tone::Warn,
                        title: finding.long(),
                        detail: tf(
                            "The largest holds {n} parts",
                            &[("n", &thousands(self.analysis.groups.first().map_or(0, Vec::len) as u64))],
                        ),
                        action: t("Go to"),
                    },
                    Go::Result(Kind::Connections),
                ),
                Look::TipsOver => (
                    FindingRow {
                        tone: Tone::Bad,
                        title: tf("Tips over in {pose}", &[("pose", &pose)]),
                        detail: tf("{margin} outside the support area", &[("margin", &margin)]),
                        action: t("Go to"),
                    },
                    Go::Result(Kind::Stability),
                ),
            };
            rows.push(row);
        }
        if self.analysis.balance == Balance::Marginal {
            rows.push((
                FindingRow {
                    tone: Tone::Warn,
                    title: tf("Marginal balance in {pose}", &[("pose", &pose)]),
                    detail: tf("{margin} from the edge of the support area", &[("margin", &margin)]),
                    action: t("Go to"),
                },
                Go::Result(Kind::Stability),
            ));
        }
        if let Some(top) = self.loads.joints.first().filter(|l| l.ratio >= 1.0) {
            let over = self.loads.over();
            let name = self.load_row(top).title;
            rows.push((
                FindingRow {
                    tone: Tone::Warn,
                    title: plural(over, "{n} joint may not hold · estimated", "{n} joints may not hold · estimated"),
                    detail: tf(
                        "Most at risk: {joint}, at {percent} of what it is estimated to hold",
                        &[("joint", &name), ("percent", &Meter { ratio: top.ratio }.percent())],
                    ),
                    action: t("Go to"),
                },
                Go::Result(Kind::JointLoad),
            ));
        }
        if weights.missing > 0 {
            rows.push((
                FindingRow {
                    tone: Tone::Warn,
                    title: plural(weights.missing, "{n} part has no weight", "{n} parts have no weight"),
                    detail: plural(
                        weights.missing_kinds,
                        "Left out of weight and centre of mass · {n} kind",
                        "Left out of weight and centre of mass · {n} kinds",
                    ),
                    action: t("Go to"),
                },
                Go::Result(Kind::Weight),
            ));
        }
        rows.sort_by_key(|(row, _)| std::cmp::Reverse(row.tone));
        if rows.is_empty() {
            crate::ui::empty_note(ui, t("Nothing wants a look: no collisions, no joints in doubt, nothing unsupported."));
            return None;
        }
        let shown: Vec<FindingRow> = rows.iter().map(|(row, _)| row.clone()).collect();
        let picked = view::findings(ui, &shown)?;
        match rows.swap_remove(picked).1 {
            Go::Result(kind) => {
                self.analyze.selected = kind;
                self.analyze_go(kind);
                None
            }
            Go::Shell(finding) => Some(finding),
        }
    }

    /// The Pose comparison tab: every saved pose beside the model as built.
    pub(super) fn analyze_pose_comparison(&mut self, ui: &mut egui::Ui) {
        let rev = tf("rev {n}", &[("n", &thousands(self.workspace.revision()))]);
        let body = match self.reports_now() {
            _ if self.poses.poses.is_empty() => Body::NotAnalyzed {
                why: t("Save a pose in Pose, then compare it here with the model as built.").to_owned(),
                run: false,
            },
            _ if self.comparing_now() => Body::Analyzing {
                step: t(self.background.comparing.stage().unwrap_or("Weighing each pose")).to_owned(),
                progress: None,
                cancel: true,
            },
            None => Body::NotAnalyzed {
                why: t("Weigh the model as built and in every saved pose, side by side.").to_owned(),
                run: true,
            },
            Some(Err(at)) => Body::OutOfDate { was: tf("rev {n}", &[("n", &thousands(at))]), now: rev },
            Some(Ok(reports)) => {
                let units = self.settings.analyze;
                let (current, _) = self.analyze_pose();
                let lines: Vec<PoseLine> = reports
                    .iter()
                    .enumerate()
                    .map(|(i, r)| {
                        // The first report is the model as built, named in
                        // English by the engine; the rest are saved names.
                        let name = if i == 0 { t("As built").to_owned() } else { r.name.clone() };
                        (name, r)
                    })
                    .map(|(name, r)| PoseLine {
                        current: name == current,
                        name,
                        margin: match r.balance {
                            Balance::Unknown | Balance::Indeterminate => t(r.balance.label()).to_owned(),
                            _ => format!(
                                "{} · {}",
                                view::signed_length(view::ldu_of_mm(r.margin_mm), units.length),
                                lower(r.balance.label())
                            ),
                        },
                        tone: balance_tone(r.balance),
                        centre: tf("{length} up", &[("length", &view::length(r.centre[1], units.length))]),
                        moved: view::length(view::ldu_of_mm(r.shift_mm), units.length),
                        note: if r.lost > 0 {
                            plural(r.lost, "{n} joint no longer in the rig", "{n} joints no longer in the rig")
                        } else {
                            String::new()
                        },
                    })
                    .collect();
                ui.horizontal(|ui| {
                    crate::ui::analyze::quiet(
                        ui,
                        &tf(
                            "{rev} · compared {ago}",
                            &[("rev", &rev), ("ago", &crate::ui::home::ago(unix_now(), self.analyze.compared))],
                        ),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .add(
                                ultima_egui::Button::new(t("Recompute"))
                                    .ghost()
                                    .size(ultima_egui::Size::Sm)
                                    .leading_icon(ultima_egui::icons::REFRESH_CW),
                            )
                            .clicked()
                        {
                            self.compare_poses();
                        }
                    });
                });
                view::pose_table(ui, &lines);
                return;
            }
        };
        match view::state(ui, &body) {
            None => {}
            Some(ResultAction::Cancel) => {
                self.background.comparing.cancel();
                self.status = t("Stopped weighing the poses.").into();
            }
            Some(_) => self.compare_poses(),
        }
    }

    // -- viewport -----------------------------------------------------------

    /// Whether the balance overlay is drawn: always when the preference asks,
    /// and in ANALYZE unless there is no honest centre of mass to show.
    fn balance_shown(&self) -> bool {
        if self.analysis.part_count == 0 {
            return false;
        }
        self.settings.viewport.show_centre_of_mass
            || (self.tab == Tab::Analyze && self.analyze.overlay && self.known_share() >= KNOWN_ENOUGH)
    }

    /// The support area on the ground and the centre of mass over it.
    ///
    /// The support area is white at a low alpha: it is a frame of reference,
    /// not a verdict. The centre of mass is amber or red only while the
    /// balance wants a look.
    pub(super) fn balance_lines(&self) -> Vec<LineVertex> {
        let mut lines = Vec::new();
        if !self.balance_shown() {
            return lines;
        }
        let poly = &self.analysis.support_polygon;
        if poly.len() >= 3 {
            let c = theme::line(theme::INK, 0.35);
            for i in 0..poly.len() {
                let a = poly[i];
                let b = poly[(i + 1) % poly.len()];
                lines.push(LineVertex::new(Vec3::new(a[0], 0.6, a[1]), c));
                lines.push(LineVertex::new(Vec3::new(b[0], 0.6, b[1]), c));
            }
        }
        // A crosshair, and its plumb line to the ground.
        let com = Vec3::from(self.analysis.centre_of_mass);
        let colour = balance_tone(self.analysis.balance).colour(theme::INK);
        let c = theme::line(colour, 1.0);
        let arm = 14.0;
        for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
            lines.push(LineVertex::new(com - axis * arm, c));
            lines.push(LineVertex::new(com + axis * arm, c));
        }
        lines.push(LineVertex::new(com, theme::line(colour, 0.9)));
        lines.push(LineVertex::new(Vec3::new(com.x, 0.6, com.z), theme::line(colour, 0.15)));
        lines
    }

    /// The words over the viewport in ANALYZE: the centre of mass's label,
    /// the distance to the edge while it is a warning, and the legend.
    pub(super) fn analyze_overlay(&self, painter: &egui::Painter, rect: egui::Rect, view_proj: Mat4) {
        if self.tab != Tab::Analyze || !self.balance_shown() {
            return;
        }
        let a = &self.analysis;
        let units = self.settings.analyze;
        let tone = balance_tone(a.balance);
        let to_screen = |p: Vec3| {
            let clip = view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
            if clip.w <= 1e-4 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            let at = egui::pos2(
                rect.left() + (ndc.x + 1.0) * 0.5 * rect.width(),
                rect.top() + (1.0 - ndc.y) * 0.5 * rect.height(),
            );
            rect.contains(at).then_some(at)
        };
        let com = Vec3::from(a.centre_of_mass);
        if let Some(at) = to_screen(com) {
            view::paint_com_label(
                painter,
                at,
                t("Centre of mass"),
                &tf(
                    "{length} up · {weight}",
                    &[
                        ("length", &view::length(com.y, units.length)),
                        ("weight", &view::weight(a.total_weight_g, units.weight)),
                    ],
                ),
                tone,
            );
        }
        if matches!(a.balance, Balance::Marginal | Balance::Unstable)
            && let Some(at) = to_screen(Vec3::new(com.x, 0.6, com.z))
        {
            let margin = view::length(view::ldu_of_mm(a.balance_margin_mm).abs(), units.length);
            let side = if a.balance == Balance::Marginal { "{margin} from the edge" } else { "{margin} outside the edge" };
            view::paint_edge_chip(painter, at, &tf(side, &[("margin", &margin)]), tone);
        }
        let inset = theme::space::XL;
        view::paint_legend(painter, rect.right_bottom() - egui::vec2(inset, inset), tone);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn weights_are_known_enough_only_with_almost_every_part_weighed() {
        let mut w = Weights { parts: 100, measured: 2, estimated: 98, ..Weights::default() };
        assert!(w.known_share() >= KNOWN_ENOUGH);
        assert_eq!(w.confidence(), "Low confidence", "mostly estimated");
        w.missing = 6;
        w.estimated = 92;
        assert!(w.known_share() < KNOWN_ENOUGH);
        let w = Weights { parts: 10, measured: 8, estimated: 2, ..Weights::default() };
        assert_eq!(w.confidence(), "Medium confidence");
        let w = Weights { parts: 10, measured: 10, ..Weights::default() };
        assert_eq!(w.confidence(), "High confidence");
    }

    #[test]
    fn missing_weights_are_amber_and_say_they_are_left_out() {
        let w = Weights { parts: 50, measured: 10, estimated: 30, missing: 10, missing_kinds: 3, absent: 2, ..Weights::default() };
        let basis = w.basis();
        assert_eq!(basis.len(), 3);
        assert_eq!(basis[2].kind, BasisKind::Missing);
        assert_eq!(basis[2].text, "12 parts with no weight data (3 kinds) · left out");
    }

    #[test]
    fn weights_the_builder_set_count_as_known_and_say_so_once() {
        let w = Weights { parts: 10, estimated: 4, missing: 2, set: 4, set_kinds: 1, ..Weights::default() };
        assert!((w.known_share() - 0.8).abs() < 1e-6, "a set weight is a known one: {}", w.known_share());
        assert_eq!(w.set_line().as_deref(), Some("1 part weight set by you"));
        let basis = w.basis();
        assert_eq!(basis[0].kind, BasisKind::Measured);
        assert_eq!(basis[0].text, "1 part weight set by you");
        let w = Weights { set_kinds: 3, set: 7, parts: 7, ..Weights::default() };
        assert_eq!(w.set_line().as_deref(), Some("3 part weights set by you"));
        assert_eq!(Weights::default().set_line(), None, "nothing said when nothing was set");
    }

    #[test]
    fn a_tipping_model_is_red_and_a_marginal_one_amber() {
        assert_eq!(balance_tone(Balance::Stable), Tone::Neutral);
        assert_eq!(balance_tone(Balance::Marginal), Tone::Warn);
        assert_eq!(balance_tone(Balance::Unstable), Tone::Bad);
    }
}
