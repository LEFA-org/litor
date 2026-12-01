//! Bending a hose in BUILD: double-click it (or Shape › Bend in the
//! inspector, or "Edit flexible shape" in the palette) and a handle sits on
//! each end, the centre line drawn between them.
//!
//! Drag a handle: the end goes into a connector it fits when the pointer is
//! over one, and otherwise follows the pointer across a plane facing the
//! camera; the other end stays where it is and the body is worked out again
//! between them, as long as the hose is ([`litor_build::bend`]). The arrow
//! keys turn the end last taken hold of — while dragging, or after, a step
//! at a time — Shift by a finer step. One drag, or one key, is one undo;
//! Esc during a drag puts the hose back, and Esc after it, a click away
//! from the hose or another tab ends the bending.
//!
//! The control points between the ends are not handles yet: that is the
//! seam [`litor_build::bend::Shape`] leaves for editing them.

use glam::{Quat, Vec3};
use litor_build::bend::{Bent, End, EndPose, EndSnap, Shape};
use litor_build::pick;
use litor_model::{FlexibleId, PartInstanceId, Placement};
use litor_render::LineVertex;

use super::{LitorApp, Shown, Tab, Tool, blocked, plane_hit};
use crate::i18n::{plural, t, tf};
use crate::theme;

/// How near, in points, the pointer has to be to an end to take hold of it.
const GRAB_PX: f32 = 14.0;
/// How far, in points, from the pointer a connector is still in reach.
const SNAP_PX: f32 = 18.0;

/// The bending of one hose, while it lasts.
pub(super) struct Bend {
    pub flex: FlexibleId,
    /// The end the arrow keys turn: the last one taken hold of.
    pub active: End,
    /// The end under the pointer.
    pub hover: Option<End>,
    pub drag: Option<BendDrag>,
}

/// An end in hand.
pub(super) struct BendDrag {
    end: End,
    shape: Shape,
    /// Where the segments were when it was taken hold of.
    from: Vec<(PartInstanceId, Placement)>,
    /// What the ends were plugged into then: never in the body's way.
    attached: Vec<PartInstanceId>,
    /// The end as the pointer and the keys ask for it, before a connector
    /// takes it.
    asked: EndPose,
    /// The plane it moves across, and how far the handle was from where
    /// the pointer met it.
    plane: (Vec3, Vec3),
    grab: Vec3,
    pub snapped: Option<EndSnap>,
    pub bent: Option<Bent>,
    overlaps: usize,
}

impl LitorApp {
    /// Take up the selected hose's ends, if it is one that bends.
    pub(super) fn start_bend(&mut self) {
        if self.tab != Tab::Build {
            return;
        }
        let Some(flex) = self.selected_flexible() else {
            self.status = t("Select a hose first, then bend it").into();
            return;
        };
        let id = flex.id;
        if let Err(why) = Shape::capture(self.workspace.model(), &self.catalog, id) {
            self.status = t(why.reason()).into();
            return;
        }
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        if let Err(e) = self.workspace.guard(&ids, true) {
            self.status = blocked(&e);
            return;
        }
        if !matches!(self.tool, Tool::Select | Tool::Move | Tool::Rotate) {
            self.set_tool(Tool::Select);
        }
        self.gizmo_drag = None;
        self.bend = Some(Bend { flex: id, active: End::Finish, hover: None, drag: None });
        self.status = t("Bending · drag an end onto a connector · arrow keys turn it · Esc when done").into();
    }

    /// Put the ends down: a drag in hand is taken back.
    pub(super) fn stop_bend(&mut self) {
        if self.bend.as_ref().is_some_and(|b| b.drag.is_some()) {
            self.bend_cancel();
        }
        if self.bend.take().is_some() {
            self.status = t("Done bending.").into();
        }
    }

    /// Whether the hose being bent is still the selection, in BUILD.
    pub(super) fn bend_still_wanted(&mut self) {
        let Some(bend) = &self.bend else { return };
        let same = self.selected_flexible().is_some_and(|f| f.id == bend.flex);
        if self.tab != Tab::Build || !same || self.workspace.model().flexible(bend.flex).is_none() {
            if bend.drag.is_some() {
                self.bend_cancel();
            }
            self.bend = None;
        }
    }

    /// The two ends where they are now, or where the drag has them.
    pub(super) fn bend_ends(&self) -> Option<[EndPose; 2]> {
        let bend = self.bend.as_ref()?;
        if let Some(bent) = bend.drag.as_ref().and_then(|d| d.bent.as_ref()) {
            return Some([bent.start, bent.finish]);
        }
        if let Some(drag) = &bend.drag {
            return Some([drag.shape.start, drag.shape.finish]);
        }
        let shape = Shape::capture(self.workspace.model(), &self.catalog, bend.flex).ok()?;
        Some([shape.start, shape.finish])
    }

    /// Where a world point is on screen, in points.
    fn on_screen(&self, world: Vec3, rect: egui::Rect, aspect: f32) -> Option<egui::Pos2> {
        let clip = self.camera.view_projection(aspect) * world.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(egui::pos2(rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(), rect.top() + (0.5 - ndc.y * 0.5) * rect.height()))
    }

    /// The end whose handle is under `pos`, the nearer when both are.
    fn bend_hit(&self, pos: egui::Pos2, rect: egui::Rect, aspect: f32) -> Option<End> {
        let ends = self.bend_ends()?;
        [End::Start, End::Finish]
            .into_iter()
            .zip(ends)
            .filter_map(|(end, pose)| Some((end, self.on_screen(pose.at, rect, aspect)?.distance(pos))))
            .filter(|(_, d)| *d <= GRAB_PX)
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(end, _)| end)
    }

    /// The pointer on the viewport while a hose is being bent. `true` when
    /// it took the gesture: an end taken hold of, dragged or let go.
    pub(super) fn bend_input(&mut self, ui: &egui::Ui, response: &egui::Response, rect: egui::Rect, aspect: f32) -> bool {
        self.bend_still_wanted();
        if self.bend.is_none() {
            return false;
        }
        let ray_at = |app: &Self, p: egui::Pos2| app.ray_at(p, rect, app.camera.view_projection(aspect));
        let dragging = self.bend.as_ref().is_some_and(|b| b.drag.is_some());
        if !dragging {
            let pointer = response.hover_pos();
            let hover = pointer.and_then(|p| self.bend_hit(p, rect, aspect));
            if let Some(bend) = self.bend.as_mut() {
                bend.hover = hover;
            }
            let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = press
                && let Some(end) = self.bend_hit(p, rect, aspect)
            {
                let ray = ray_at(self, p);
                self.bend_grab(end, &ray);
                return self.bend.as_ref().is_some_and(|b| b.drag.is_some());
            }
            return false;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.bend_cancel();
        } else if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(p) = response.interact_pointer_pos() {
                let ray = ray_at(self, p);
                let px = self.camera.pixels_per_ldu(rect.height()).max(1e-6);
                self.bend_drag_to(&ray, SNAP_PX / px);
            }
        } else {
            self.bend_release();
        }
        true
    }

    /// Take hold of an end.
    fn bend_grab(&mut self, end: End, ray: &pick::Ray) {
        let Some(flex) = self.bend.as_ref().map(|b| b.flex) else { return };
        let shape = match Shape::capture(self.workspace.model(), &self.catalog, flex) {
            Ok(shape) => shape,
            Err(why) => {
                self.status = t(why.reason()).into();
                return;
            }
        };
        let model = self.workspace.model();
        let from: Vec<(PartInstanceId, Placement)> =
            shape.members.iter().filter_map(|m| model.get(*m).map(|i| (*m, i.placement))).collect();
        if let Err(e) = self.workspace.guard(&shape.members, true) {
            self.status = blocked(&e);
            return;
        }
        let attached = self.workspace.flex_attachments(&self.catalog, &shape);
        let pose = shape.end(end);
        let normal = (self.camera.eye() - pose.at).normalize_or(Vec3::Y);
        let grab = plane_hit(ray, pose.at, normal).map_or(Vec3::ZERO, |hit| pose.at - hit);
        let drag = BendDrag { end, shape, from, attached, asked: pose, plane: (pose.at, normal), grab, snapped: None, bent: None, overlaps: 0 };
        if let Some(bend) = self.bend.as_mut() {
            bend.active = end;
            bend.hover = Some(end);
            bend.drag = Some(drag);
        }
        self.status = t("Drag the end onto a pin hole, an axle hole or a stud · arrow keys turn it · Esc cancels").into();
    }

    /// The end follows the pointer: into a connector it fits when one is
    /// within `reach` LDU of what the pointer is over, across its plane
    /// otherwise.
    fn bend_drag_to(&mut self, ray: &pick::Ray, reach: f32) {
        let Some(drag) = self.bend.as_ref().and_then(|b| b.drag.as_ref()) else { return };
        let own: std::collections::HashSet<PartInstanceId> = drag.shape.members.iter().copied().collect();
        let hit = self.workspace.pick_exact_where(&self.catalog, ray, |inst| {
            !own.contains(&inst.id) && matches!(self.shown(inst), Shown::Solid)
        });
        let snap = hit.and_then(|h| {
            let at = ray.origin + ray.dir * h.t;
            self.workspace.snap_flex_end(&drag.shape, drag.end, at, ray.dir, reach.max(4.0))
        });
        let free = plane_hit(ray, drag.plane.0, drag.plane.1).map(|p| p + drag.grab);
        let asked = match free {
            Some(p) => drag.asked.moved(p),
            None => drag.asked,
        };
        if let Some(d) = self.bend.as_mut().and_then(|b| b.drag.as_mut()) {
            d.asked = asked;
            d.snapped = snap;
        }
        self.bend_apply();
    }

    /// Work the bend out again from what is asked for and preview it.
    fn bend_apply(&mut self) {
        let Some(drag) = self.bend.as_ref().and_then(|b| b.drag.as_ref()) else { return };
        let pose = match drag.snapped {
            Some(snap) => drag.asked.moved(snap.at).pointed(snap.out),
            None => drag.asked,
        };
        let (start, finish) = match drag.end {
            End::Start => (pose, drag.shape.finish),
            End::Finish => (drag.shape.start, pose),
        };
        let bent = drag.shape.bend(start, finish, drag.end);
        let mut attached = drag.attached.clone();
        attached.extend(drag.snapped.map(|s| s.owner));
        let snapped = drag.snapped;
        let studs = drag.shape.flexible.studs();
        match self.workspace.preview_bend(&self.catalog, &bent.moves, &attached) {
            Ok(overlaps) => {
                self.status = if bent.clamped {
                    tf("The hose is {n}L long: its end stops where it reaches", &[("n", &studs)])
                } else if !overlaps.is_empty() {
                    plural(overlaps.len(), "Bending · overlapping {n} part", "Bending · overlapping {n} parts")
                } else if let Some(snap) = snapped {
                    tf("Into the {kind} · let go to keep it", &[("kind", &crate::i18n::lower(snap.kind.label()))])
                } else {
                    t("Bending · let go to keep it · Esc cancels").into()
                };
                if let Some(d) = self.bend.as_mut().and_then(|b| b.drag.as_mut()) {
                    d.overlaps = overlaps.len();
                    d.bent = Some(bent);
                }
            }
            // Never fight the pointer: the hose stays as it last fitted and
            // the status line says why it stopped.
            Err(e) => self.status = blocked(&e),
        }
    }

    /// Let go: one undo step for the whole drag.
    fn bend_release(&mut self) {
        let Some(drag) = self.bend.as_mut().and_then(|b| b.drag.take()) else { return };
        let Some(bent) = drag.bent else {
            self.status = t("Bending · drag an end onto a connector · arrow keys turn it · Esc when done").into();
            return;
        };
        self.workspace.record_bend(&self.catalog, &drag.from, drag.shape.flexible.clone(), bent.flexible.clone());
        self.status = match (drag.snapped, drag.overlaps) {
            (_, n) if n > 0 => plural(n, "Bent · overlapping {n} part.", "Bent · overlapping {n} parts."),
            (Some(snap), _) => tf("Bent into the {kind}.", &[("kind", &crate::i18n::lower(snap.kind.label()))]),
            (None, _) => t("Bent.").into(),
        };
    }

    /// Esc on a drag: the hose back as it was.
    fn bend_cancel(&mut self) {
        let Some(drag) = self.bend.as_mut().and_then(|b| b.drag.take()) else { return };
        self.workspace.restore_bend(&self.catalog, &drag.from);
        self.status = t("Bend cancelled.").into();
    }

    /// An arrow key while bending: the end last taken hold of turns, about
    /// the camera's up for Left and Right and its right for Up and Down, by
    /// the turn step (R's), or a sixth of it with Shift.
    pub(super) fn bend_turn(&mut self, key: egui::Key, fine: bool) {
        let Some(bend) = &self.bend else { return };
        let step = self.tool_options.step.key_radians();
        let angle = if fine { step / 6.0 } else { step };
        let view = (self.camera.target - self.camera.eye()).normalize_or(Vec3::NEG_Z);
        let right = view.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(view).normalize_or(Vec3::Y);
        let q = match key {
            egui::Key::ArrowLeft => Quat::from_axis_angle(up, angle),
            egui::Key::ArrowRight => Quat::from_axis_angle(up, -angle),
            egui::Key::ArrowUp => Quat::from_axis_angle(right, angle),
            egui::Key::ArrowDown => Quat::from_axis_angle(right, -angle),
            _ => return,
        };
        if bend.drag.is_some() {
            if let Some(d) = self.bend.as_mut().and_then(|b| b.drag.as_mut()) {
                // A connector holds the end it took: turning it lets go.
                let from = match d.snapped.take() {
                    Some(snap) => d.asked.moved(snap.at).pointed(snap.out),
                    None => d.asked,
                };
                d.asked = from.turned(q);
            }
            self.bend_apply();
            return;
        }
        let (flex, end) = (bend.flex, bend.active);
        let shape = match Shape::capture(self.workspace.model(), &self.catalog, flex) {
            Ok(shape) => shape,
            Err(why) => {
                self.status = t(why.reason()).into();
                return;
            }
        };
        let pose = shape.end(end).turned(q);
        let bent = match end {
            End::Start => shape.bend(pose, shape.finish, end),
            End::Finish => shape.bend(shape.start, pose, end),
        };
        let attached = self.workspace.flex_attachments(&self.catalog, &shape);
        match self.workspace.bend_flexible(&self.catalog, &shape, &bent, &attached) {
            Ok(overlaps) if !overlaps.is_empty() => {
                self.status = plural(overlaps.len(), "Turned the end · overlapping {n} part.", "Turned the end · overlapping {n} parts.");
            }
            Ok(_) => self.status = t("Turned the end.").into(),
            Err(e) => self.status = blocked(&e),
        }
    }

    /// The centre line and the two handles, while a hose is being bent.
    pub(super) fn bend_lines(&self) -> Vec<LineVertex> {
        let Some(bend) = &self.bend else { return Vec::new() };
        let Some(ends) = self.bend_ends() else { return Vec::new() };
        let mut lines = Vec::new();
        let drag = bend.drag.as_ref();
        let path: Vec<Vec3> = match drag.and_then(|d| d.bent.as_ref()) {
            Some(bent) => bent.path.clone(),
            None => match drag {
                Some(d) => d.shape.points().to_vec(),
                None => Shape::capture(self.workspace.model(), &self.catalog, bend.flex)
                    .map(|s| s.points().to_vec())
                    .unwrap_or_default(),
            },
        };
        let line = theme::line(theme::ACCENT, 0.55);
        for w in path.windows(2) {
            lines.push(LineVertex::new(w[0], line));
            lines.push(LineVertex::new(w[1], line));
        }
        let height = self.onboarding.anchors.viewport.map_or(600.0, |r| r.height());
        let ldu_per_px = 1.0 / self.camera.pixels_per_ldu(height).max(1e-6);
        let view = (self.camera.target - self.camera.eye()).normalize_or(Vec3::NEG_Z);
        let u = view.any_orthonormal_vector();
        let v = view.cross(u);
        for (end, pose) in [End::Start, End::Finish].into_iter().zip(ends) {
            let in_hand = drag.is_some_and(|d| d.end == end);
            let colour = if in_hand && drag.and_then(|d| d.bent.as_ref()).is_some_and(|b| b.clamped) {
                theme::line(theme::WARN, 1.0)
            } else if in_hand && drag.is_some_and(|d| d.snapped.is_some()) {
                theme::line(theme::GOOD, 1.0)
            } else if in_hand || bend.hover == Some(end) {
                theme::line(theme::ACCENT, 1.0)
            } else if bend.active == end {
                theme::line(theme::ACCENT, 0.85)
            } else {
                theme::line(theme::ACCENT, 0.6)
            };
            let r = 7.0 * ldu_per_px;
            const SIDES: usize = 20;
            for i in 0..SIDES {
                let point = |k: usize| {
                    let (s, c) = (k as f32 / SIDES as f32 * std::f32::consts::TAU).sin_cos();
                    pose.at + (u * c + v * s) * r
                };
                lines.push(LineVertex::new(point(i), colour));
                lines.push(LineVertex::new(point(i + 1), colour));
            }
            // Which way the end points: into what it plugs into.
            lines.push(LineVertex::new(pose.at, colour));
            lines.push(LineVertex::new(pose.at + pose.out * r * 2.4, colour));
        }
        lines
    }
}
