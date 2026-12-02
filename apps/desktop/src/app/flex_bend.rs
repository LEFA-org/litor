//! Bending a hose in BUILD: double-click it (or Shape › Bend in the
//! inspector, or "Edit flexible shape" in the palette) and a handle sits on
//! each end, the centre line drawn between them, and a small ball on each
//! control point it passes through between them. A double-click on the hose
//! again puts it all down.
//!
//! Drag a handle: the end goes into a connector it fits when the pointer is
//! over one, and otherwise follows the pointer across a plane facing the
//! camera; the other end stays where it is and the body is worked out again
//! between them, as long as the hose is ([`litor_build::bend`]). The arrow
//! keys turn the end last taken hold of — while dragging, or after, a step
//! at a time — Shift by a finer step.
//!
//! Drag a control point and the hose flexes through it: across a plane
//! facing the camera, or — once it is picked — along one of the arrows that
//! stand on it or across one of the squares between them, as the gizmo
//! moves a part. Opt-click the centre line adds a point there; Delete takes
//! the picked one away; L, or the lock beside a point, locks it, and a
//! locked point, drawn dark grey, stays where it is when an end moves.
//!
//! One drag, one key, one added, deleted or locked point is one undo; Esc
//! during a drag puts the hose back, and Esc after it, a click away from the
//! hose or another tab ends the bending.

use egui::{Pos2, Stroke};
use glam::{Quat, Vec3};
use litor_build::bend::{self, Bent, ControlPoint, End, EndPose, EndSnap, Shape};
use litor_build::pick;
use litor_model::{FlexibleId, PartInstanceId, Placement};
use litor_render::LineVertex;
use ultima_egui::icons as lucide;

use super::{LitorApp, Shown, Tab, Tool, blocked, plane_hit, ray_to_segment};
use crate::i18n::{plural, t, tf};
use crate::theme;

/// How near, in points, the pointer has to be to an end to take hold of it.
const GRAB_PX: f32 = 14.0;
/// How far, in points, from the pointer a connector is still in reach.
const SNAP_PX: f32 = 18.0;
/// A control point's ball, its radius in points, and how near the pointer
/// has to be to take hold of it.
const POINT_PX: f32 = 5.5;
const POINT_GRAB_PX: f32 = 9.0;
/// Where a point's lock sits beside it, and how near is on it.
const LOCK_OFFSET: egui::Vec2 = egui::vec2(11.0, -11.0);
const LOCK_PX: f32 = 7.0;
/// How near the centre line an Opt-click has to be to add a point.
const LINE_PX: f32 = 8.0;
/// How long the picked point's arrows are, in points.
const ARROW_PX: f32 = 54.0;
/// The squares between two arrows: from and to, as parts of an arrow.
const SQUARE: (f32, f32) = (0.26, 0.46);
/// The world's axes, the arrows a point is moved along.
const AXES: [Vec3; 3] = [Vec3::X, Vec3::Y, Vec3::Z];

/// A hose taken in hand: its shape, where its segments were, and what its
/// ends were plugged into.
type Taken = (Shape, Vec<(PartInstanceId, Placement)>, Vec<PartInstanceId>);

/// What on a hose being bent is taken hold of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Grip {
    End(End),
    Point(usize),
}

/// How a control point in hand follows the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum PointMove {
    /// Across a plane facing the camera: the ball itself taken.
    Free,
    /// Along one of the world's axes: an arrow.
    Axis(usize),
    /// Across the plane square to one of them: the square between the
    /// other two arrows.
    Plane(usize),
}

/// What is under the pointer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BendHit {
    End(End),
    Point(usize),
    Lock(usize),
    Handle(PointMove),
}

/// The bending of one hose, while it lasts.
pub(super) struct Bend {
    pub flex: FlexibleId,
    /// The end the arrow keys turn: the last one taken hold of.
    pub active: End,
    /// What is under the pointer.
    pub hover: Option<BendHit>,
    /// The control point picked: Delete, L and its arrows act on it.
    pub point: Option<usize>,
    pub drag: Option<BendDrag>,
}

/// An end or a control point in hand.
pub(super) struct BendDrag {
    grip: Grip,
    /// How a point follows the pointer; `Free` for an end.
    how: PointMove,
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

impl BendDrag {
    /// Where the pointer's ray puts what is in hand on its plane — for a
    /// point on an arrow, the place along the arrow nearest it — before the
    /// grab's offset.
    fn reading(&self, ray: &pick::Ray) -> Option<Vec3> {
        let (origin, normal) = self.plane;
        let hit = plane_hit(ray, origin, normal)?;
        Some(match self.how {
            PointMove::Axis(k) => origin + AXES[k] * (hit - origin).dot(AXES[k]),
            PointMove::Free | PointMove::Plane(_) => hit,
        })
    }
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
        self.bend = Some(Bend { flex: id, active: End::Finish, hover: None, point: None, drag: None });
        self.status = t("Bending · drag an end or a point · Opt-click the line adds a point · Esc when done").into();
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

    /// The control point picked on the hose being bent, while there is one.
    pub(super) fn bend_point(&self) -> Option<usize> {
        let bend = self.bend.as_ref()?;
        let i = bend.point?;
        (i < self.bend_points().len()).then_some(i)
    }

    /// The hose being bent as the model has it now.
    fn bend_shape(&self) -> Option<Shape> {
        let bend = self.bend.as_ref()?;
        Shape::capture(self.workspace.model(), &self.catalog, bend.flex).ok()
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
        let shape = self.bend_shape()?;
        Some([shape.start, shape.finish])
    }

    /// The control points shown, where they are now or where the drag has
    /// them: the ones the hose keeps, or the ones it is offered.
    pub(super) fn bend_points(&self) -> Vec<ControlPoint> {
        let Some(bend) = &self.bend else { return Vec::new() };
        match &bend.drag {
            Some(drag) => match &drag.bent {
                Some(bent) if bent.inner.is_empty() => bend::suggested_along(&bent.points),
                Some(bent) => bent.inner.clone(),
                None => drag.shape.shown_points(),
            },
            None => self.bend_shape().map(|s| s.shown_points()).unwrap_or_default(),
        }
    }

    /// The centre line as it is drawn, finely where a bend worked it out.
    fn bend_path(&self) -> Vec<Vec3> {
        let Some(bend) = &self.bend else { return Vec::new() };
        let drag = bend.drag.as_ref();
        match drag.and_then(|d| d.bent.as_ref()) {
            Some(bent) => bent.path.clone(),
            None => match drag {
                Some(d) => d.shape.points().to_vec(),
                None => self.bend_shape().map(|s| s.points().to_vec()).unwrap_or_default(),
            },
        }
    }

    /// Where a world point is on screen, in points.
    fn on_screen(&self, world: Vec3, rect: egui::Rect, aspect: f32) -> Option<Pos2> {
        let clip = self.camera.view_projection(aspect) * world.extend(1.0);
        if clip.w <= 0.0 {
            return None;
        }
        let ndc = clip.truncate() / clip.w;
        Some(egui::pos2(rect.left() + (ndc.x * 0.5 + 0.5) * rect.width(), rect.top() + (0.5 - ndc.y * 0.5) * rect.height()))
    }

    /// How many LDU a point on screen is, at the model.
    fn ldu_per_point(&self, height: f32) -> f32 {
        1.0 / self.camera.pixels_per_ldu(height).max(1e-6)
    }

    /// The picked point's arrows: where they stand and how long they are.
    fn point_arrows(&self, height: f32) -> Option<(Vec3, f32)> {
        let i = self.bend_point()?;
        let at = self.bend_points().get(i)?.at;
        Some((at, ARROW_PX * self.ldu_per_point(height)))
    }

    /// What of the hose being bent is under `pos`: a point's lock, a point,
    /// one of the picked point's arrows or squares, an end.
    fn bend_hit(&self, pos: Pos2, rect: egui::Rect, aspect: f32) -> Option<BendHit> {
        let near = |world: Vec3, px: f32| self.on_screen(world, rect, aspect).map(|s| s.distance(pos)).filter(|d| *d <= px);
        let points = self.bend_points();
        let closest = |px: f32, offset: egui::Vec2| {
            points
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    let s = self.on_screen(p.at, rect, aspect)? + offset;
                    let d = s.distance(pos);
                    (d <= px).then_some((i, d))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|(i, _)| i)
        };
        if let Some(i) = closest(LOCK_PX, LOCK_OFFSET) {
            return Some(BendHit::Lock(i));
        }
        if let Some(i) = closest(POINT_GRAB_PX, egui::Vec2::ZERO) {
            return Some(BendHit::Point(i));
        }
        if let Some((at, reach)) = self.point_arrows(rect.height()) {
            let ray = self.ray_at(pos, rect, self.camera.view_projection(aspect));
            let tolerance = 8.0 * self.ldu_per_point(rect.height());
            for (k, axis) in AXES.into_iter().enumerate() {
                if ray_to_segment(&ray, at, at + axis * reach) < tolerance {
                    return Some(BendHit::Handle(PointMove::Axis(k)));
                }
            }
            for (k, normal) in AXES.into_iter().enumerate() {
                let Some(hit) = plane_hit(&ray, at, normal) else { continue };
                let (a, b) = (AXES[(k + 1) % 3], AXES[(k + 2) % 3]);
                let d = hit - at;
                let inside = |v: f32| (SQUARE.0 * reach..=SQUARE.1 * reach).contains(&v);
                if inside(d.dot(a)) && inside(d.dot(b)) {
                    return Some(BendHit::Handle(PointMove::Plane(k)));
                }
            }
        }
        let ends = self.bend_ends()?;
        [End::Start, End::Finish]
            .into_iter()
            .zip(ends)
            .filter_map(|(end, pose)| Some((end, near(pose.at, GRAB_PX)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(end, _)| BendHit::End(end))
    }

    /// The place on the centre line under `pos`, when the pointer is on it.
    fn bend_line_at(&self, pos: Pos2, rect: egui::Rect, aspect: f32) -> Option<Vec3> {
        let path = self.bend_path();
        let mut best: Option<(f32, Vec3)> = None;
        for w in path.windows(2) {
            let (Some(a), Some(b)) = (self.on_screen(w[0], rect, aspect), self.on_screen(w[1], rect, aspect)) else { continue };
            let ab = b - a;
            let u = if ab.length_sq() > 1e-6 { ((pos - a).dot(ab) / ab.length_sq()).clamp(0.0, 1.0) } else { 0.0 };
            let d = (a + ab * u).distance(pos);
            if d <= LINE_PX && best.is_none_or(|(bd, _)| d < bd) {
                best = Some((d, w[0].lerp(w[1], u)));
            }
        }
        best.map(|(_, at)| at)
    }

    /// The pointer on the viewport while a hose is being bent. `true` when
    /// it took the gesture: an end or a point taken hold of, dragged or let
    /// go, a point picked, added or locked.
    pub(super) fn bend_input(&mut self, ui: &egui::Ui, response: &egui::Response, rect: egui::Rect, aspect: f32) -> bool {
        self.bend_still_wanted();
        if self.bend.is_none() {
            return false;
        }
        let ray_at = |app: &Self, p: Pos2| app.ray_at(p, rect, app.camera.view_projection(aspect));
        let dragging = self.bend.as_ref().is_some_and(|b| b.drag.is_some());
        if !dragging {
            let alt = ui.input(|i| i.modifiers.alt);
            let hover = response.hover_pos().and_then(|p| self.bend_hit(p, rect, aspect));
            if let Some(bend) = self.bend.as_mut() {
                bend.hover = hover;
            }
            let press = ui.input(|i| i.pointer.press_origin()).or_else(|| response.interact_pointer_pos());
            if response.drag_started_by(egui::PointerButton::Primary)
                && let Some(p) = press
            {
                // Opt on the line adds a point rather than dragging a copy
                // of the hose off.
                if alt {
                    if let Some(at) = self.bend_line_at(p, rect, aspect) {
                        self.bend_add_point(Some(at));
                    }
                    // Never a copy of the hose dragged off while it is bent.
                    return true;
                }
                let ray = ray_at(self, p);
                match self.bend_hit(p, rect, aspect) {
                    Some(BendHit::End(end)) => self.bend_grab(end, &ray),
                    Some(BendHit::Point(i)) => self.bend_grab_point(i, PointMove::Free, &ray),
                    Some(BendHit::Handle(how)) => {
                        if let Some(i) = self.bend_point() {
                            self.bend_grab_point(i, how, &ray);
                        }
                    }
                    Some(BendHit::Lock(_)) => return true,
                    None => return false,
                }
                return self.bend.as_ref().is_some_and(|b| b.drag.is_some());
            }
            if response.clicked_by(egui::PointerButton::Primary)
                && let Some(p) = response.interact_pointer_pos()
            {
                if alt && let Some(at) = self.bend_line_at(p, rect, aspect) {
                    self.bend_add_point(Some(at));
                    return true;
                }
                match self.bend_hit(p, rect, aspect) {
                    Some(BendHit::Lock(i)) => self.bend_toggle_lock(Some(i)),
                    Some(BendHit::Point(i)) => {
                        if let Some(bend) = self.bend.as_mut() {
                            bend.point = Some(i);
                        }
                        self.status = t("Point picked · drag it or an arrow · L locks it · Delete removes it").into();
                    }
                    Some(BendHit::Handle(_)) => {}
                    Some(BendHit::End(end)) => {
                        if let Some(bend) = self.bend.as_mut() {
                            bend.active = end;
                            bend.point = None;
                        }
                    }
                    None => {
                        if let Some(bend) = self.bend.as_mut() {
                            bend.point = None;
                        }
                        return false;
                    }
                }
                return true;
            }
            return false;
        }
        if ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.bend_cancel();
        } else if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(p) = response.interact_pointer_pos() {
                let ray = ray_at(self, p);
                let px = self.camera.pixels_per_ldu(rect.height()).max(1e-6);
                match self.bend.as_ref().and_then(|b| b.drag.as_ref()).map(|d| d.grip) {
                    Some(Grip::End(_)) => self.bend_drag_to(&ray, SNAP_PX / px),
                    Some(Grip::Point(_)) => self.bend_point_to(&ray),
                    None => {}
                }
            }
        } else {
            self.bend_release();
        }
        true
    }

    /// The hose taken in hand for a drag: its shape, where its segments are
    /// and what its ends are in. `None`, said, when it cannot be.
    fn bend_take(&mut self) -> Option<Taken> {
        let flex = self.bend.as_ref()?.flex;
        let shape = match Shape::capture(self.workspace.model(), &self.catalog, flex) {
            Ok(shape) => shape,
            Err(why) => {
                self.status = t(why.reason()).into();
                return None;
            }
        };
        let model = self.workspace.model();
        let from: Vec<(PartInstanceId, Placement)> =
            shape.members.iter().filter_map(|m| model.get(*m).map(|i| (*m, i.placement))).collect();
        if let Err(e) = self.workspace.guard(&shape.members, true) {
            self.status = blocked(&e);
            return None;
        }
        let attached = self.workspace.flex_attachments(&self.catalog, &shape);
        Some((shape, from, attached))
    }

    /// Take hold of an end.
    fn bend_grab(&mut self, end: End, ray: &pick::Ray) {
        let Some((shape, from, attached)) = self.bend_take() else { return };
        let pose = shape.end(end);
        let normal = (self.camera.eye() - pose.at).normalize_or(Vec3::Y);
        let grab = plane_hit(ray, pose.at, normal).map_or(Vec3::ZERO, |hit| pose.at - hit);
        let drag = BendDrag {
            grip: Grip::End(end),
            how: PointMove::Free,
            shape,
            from,
            attached,
            asked: pose,
            plane: (pose.at, normal),
            grab,
            snapped: None,
            bent: None,
            overlaps: 0,
        };
        if let Some(bend) = self.bend.as_mut() {
            bend.active = end;
            bend.hover = Some(BendHit::End(end));
            bend.point = None;
            bend.drag = Some(drag);
        }
        self.status = t("Drag the end onto a pin hole, an axle hole or a stud · arrow keys turn it · Esc cancels").into();
    }

    /// Take hold of control point `i`: by the ball, across a plane facing
    /// the camera; by an arrow, along it; by a square, across it.
    fn bend_grab_point(&mut self, i: usize, how: PointMove, ray: &pick::Ray) {
        let Some((shape, from, attached)) = self.bend_take() else { return };
        // The points it is offered become its own the moment one is used.
        let shape = shape.with_controls(shape.shown_points());
        let Some(at) = shape.control_points().get(i).map(|p| p.at) else { return };
        let view = (self.camera.eye() - at).normalize_or(Vec3::Y);
        let normal = match how {
            PointMove::Free => view,
            PointMove::Plane(k) => AXES[k],
            // The plane that holds the arrow and faces the camera most
            // squarely; looking straight down the arrow there is none.
            PointMove::Axis(k) => match AXES[k].cross(view).cross(AXES[k]).try_normalize() {
                Some(n) => n,
                None => return,
            },
        };
        let mut drag = BendDrag {
            grip: Grip::Point(i),
            how,
            asked: shape.start,
            shape,
            from,
            attached,
            plane: (at, normal),
            grab: Vec3::ZERO,
            snapped: None,
            bent: None,
            overlaps: 0,
        };
        drag.grab = drag.reading(ray).map_or(Vec3::ZERO, |hit| at - hit);
        if let Some(bend) = self.bend.as_mut() {
            bend.point = Some(i);
            bend.hover = Some(BendHit::Point(i));
            bend.drag = Some(drag);
        }
        self.status = t("Drag the point · the hose bends through it · Esc cancels").into();
    }

    /// The end follows the pointer: into a connector it fits when one is
    /// within `reach` LDU of what the pointer is over, across its plane
    /// otherwise.
    fn bend_drag_to(&mut self, ray: &pick::Ray, reach: f32) {
        let Some(drag) = self.bend.as_ref().and_then(|b| b.drag.as_ref()) else { return };
        let Grip::End(end) = drag.grip else { return };
        let own: std::collections::HashSet<PartInstanceId> = drag.shape.members.iter().copied().collect();
        let hit = self.workspace.pick_exact_where(&self.catalog, ray, |inst| {
            !own.contains(&inst.id) && matches!(self.shown(inst), Shown::Solid)
        });
        let snap = hit.and_then(|h| {
            let at = ray.origin + ray.dir * h.t;
            self.workspace.snap_flex_end(&drag.shape, end, at, ray.dir, reach.max(4.0))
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

    /// The point follows the pointer, and the hose through it.
    fn bend_point_to(&mut self, ray: &pick::Ray) {
        let Some(drag) = self.bend.as_ref().and_then(|b| b.drag.as_ref()) else { return };
        let Grip::Point(i) = drag.grip else { return };
        let Some(at) = drag.reading(ray).map(|p| p + drag.grab) else { return };
        let bent = drag.shape.move_point(i, at);
        self.bend_preview(bent);
    }

    /// Work the bend out again from what is asked for and preview it.
    fn bend_apply(&mut self) {
        let Some(drag) = self.bend.as_ref().and_then(|b| b.drag.as_ref()) else { return };
        let Grip::End(end) = drag.grip else { return };
        let pose = match drag.snapped {
            Some(snap) => drag.asked.moved(snap.at).pointed(snap.out),
            None => drag.asked,
        };
        let (start, finish) = match end {
            End::Start => (pose, drag.shape.finish),
            End::Finish => (drag.shape.start, pose),
        };
        let bent = drag.shape.bend(start, finish, end);
        self.bend_preview(bent);
    }

    /// A bend in hand previewed: the segments put where it says, held to
    /// the collision setting, and the status line saying how it is going.
    fn bend_preview(&mut self, bent: Bent) {
        let Some(drag) = self.bend.as_ref().and_then(|b| b.drag.as_ref()) else { return };
        let mut attached = drag.attached.clone();
        attached.extend(drag.snapped.map(|s| s.owner));
        let (snapped, grip) = (drag.snapped, drag.grip);
        let studs = drag.shape.flexible.studs();
        match self.workspace.preview_bend(&self.catalog, &bent.moves, &attached) {
            Ok(overlaps) => {
                self.status = if bent.clamped {
                    match grip {
                        Grip::End(_) => tf("The hose is {n}L long: its end stops where it reaches", &[("n", &studs)]),
                        Grip::Point(_) => tf("The hose is {n}L long: the point stops where it reaches", &[("n", &studs)]),
                    }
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
            self.status = t("Bending · drag an end or a point · Opt-click the line adds a point · Esc when done").into();
            return;
        };
        self.workspace.record_bend(&self.catalog, &drag.from, drag.shape.flexible.clone(), bent.flexible.clone());
        self.status = match (drag.grip, drag.snapped, drag.overlaps) {
            (_, _, n) if n > 0 => plural(n, "Bent · overlapping {n} part.", "Bent · overlapping {n} parts."),
            (Grip::Point(_), ..) => t("Bent through the point.").into(),
            (_, Some(snap), _) => tf("Bent into the {kind}.", &[("kind", &crate::i18n::lower(snap.kind.label()))]),
            (_, None, _) => t("Bent.").into(),
        };
    }

    /// Esc on a drag: the hose back as it was.
    fn bend_cancel(&mut self) {
        let Some(drag) = self.bend.as_mut().and_then(|b| b.drag.take()) else { return };
        self.workspace.restore_bend(&self.catalog, &drag.from);
        self.status = t("Bend cancelled.").into();
    }

    /// A change to the control points that moves no segment — one added on
    /// the line, one locked — written as one undo step.
    fn bend_keep_points(&mut self, shape: &Shape, points: &[ControlPoint]) -> bool {
        if let Err(e) = self.workspace.guard(&shape.members, true) {
            self.status = blocked(&e);
            return false;
        }
        let model = self.workspace.model();
        let from: Vec<(PartInstanceId, Placement)> =
            shape.members.iter().filter_map(|m| model.get(*m).map(|i| (*m, i.placement))).collect();
        self.workspace.record_bend(&self.catalog, &from, shape.flexible.clone(), shape.record_points(points));
        true
    }

    /// A control point added at `at` on the centre line, or with nowhere
    /// said, halfway along the longest stretch between two: picked, and
    /// the hose left as it is.
    pub(super) fn bend_add_point(&mut self, at: Option<Vec3>) {
        if self.bend.as_ref().is_none_or(|b| b.drag.is_some()) {
            return;
        }
        let Some(shape) = self.bend_shape() else { return };
        let mut points = shape.shown_points();
        let at = at.unwrap_or_else(|| shape.midway(&points));
        let index = shape.with_controls(points.clone()).insertion(at);
        points.insert(index, ControlPoint::new(at));
        if self.bend_keep_points(&shape, &points) {
            if let Some(bend) = self.bend.as_mut() {
                bend.point = Some(index);
            }
            self.status = t("Added a control point · drag it to bend the hose through it").into();
        }
    }

    /// The picked control point taken away, and the hose worked out again
    /// through the others.
    pub(super) fn bend_delete_point(&mut self) {
        let Some(i) = self.bend_point() else { return };
        if self.bend.as_ref().is_some_and(|b| b.drag.is_some()) {
            return;
        }
        let Some(shape) = self.bend_shape() else { return };
        let mut points = shape.shown_points();
        points.remove(i);
        let bent = shape.with_controls(points).relaid();
        let attached = self.workspace.flex_attachments(&self.catalog, &shape);
        match self.workspace.bend_flexible(&self.catalog, &shape, &bent, &attached) {
            Ok(overlaps) => {
                if let Some(bend) = self.bend.as_mut() {
                    bend.point = None;
                }
                self.status = if overlaps.is_empty() {
                    t("Deleted the control point.").into()
                } else {
                    plural(overlaps.len(), "Deleted the control point · overlapping {n} part.", "Deleted the control point · overlapping {n} parts.")
                };
            }
            Err(e) => self.status = blocked(&e),
        }
    }

    /// Control point `i`, or the one picked, locked or unlocked.
    pub(super) fn bend_toggle_lock(&mut self, i: Option<usize>) {
        let Some(i) = i.or_else(|| self.bend_point()) else { return };
        if self.bend.as_ref().is_some_and(|b| b.drag.is_some()) {
            return;
        }
        let Some(shape) = self.bend_shape() else { return };
        let mut points = shape.shown_points();
        let Some(p) = points.get_mut(i) else { return };
        p.locked = !p.locked;
        let locked = p.locked;
        if self.bend_keep_points(&shape, &points) {
            if let Some(bend) = self.bend.as_mut() {
                bend.point = Some(i);
            }
            self.status = if locked {
                t("Locked the control point · it stays when an end moves").into()
            } else {
                t("Unlocked the control point.").into()
            };
        }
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
        if let Some(drag) = &bend.drag {
            // A point in hand has no way to point.
            if !matches!(drag.grip, Grip::End(_)) {
                return;
            }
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

    /// The centre line, the two end handles and the picked point's arrows
    /// and squares, while a hose is being bent.
    pub(super) fn bend_lines(&self) -> Vec<LineVertex> {
        let Some(bend) = &self.bend else { return Vec::new() };
        let Some(ends) = self.bend_ends() else { return Vec::new() };
        let mut lines = Vec::new();
        let drag = bend.drag.as_ref();
        let line = theme::line(theme::accent(), 0.55);
        for w in self.bend_path().windows(2) {
            lines.push(LineVertex::new(w[0], line));
            lines.push(LineVertex::new(w[1], line));
        }
        let height = self.onboarding.anchors.viewport.map_or(600.0, |r| r.height());
        let ldu_per_px = self.ldu_per_point(height);
        let view = (self.camera.target - self.camera.eye()).normalize_or(Vec3::NEG_Z);
        let u = view.any_orthonormal_vector();
        let v = view.cross(u);
        for (end, pose) in [End::Start, End::Finish].into_iter().zip(ends) {
            let in_hand = drag.is_some_and(|d| d.grip == Grip::End(end));
            let colour = if in_hand && drag.and_then(|d| d.bent.as_ref()).is_some_and(|b| b.clamped) {
                theme::line(theme::warn(), 1.0)
            } else if in_hand && drag.is_some_and(|d| d.snapped.is_some()) {
                theme::line(theme::good(), 1.0)
            } else if in_hand || bend.hover == Some(BendHit::End(end)) {
                theme::line(theme::accent(), 1.0)
            } else if bend.active == end {
                theme::line(theme::accent(), 0.85)
            } else {
                theme::line(theme::accent(), 0.6)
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
        // The picked point's arrows, X Y Z as the gizmo's, and the squares
        // between them, each in the colour of the axis it is square to.
        if let Some((at, reach)) = self.point_arrows(height) {
            let lit = match drag {
                Some(d) if matches!(d.grip, Grip::Point(_)) => Some(d.how),
                _ => match bend.hover {
                    Some(BendHit::Handle(how)) => Some(how),
                    _ => None,
                },
            };
            let colours = [theme::viewport::axis_x(), theme::viewport::axis_y(), theme::viewport::axis_z()];
            for (k, axis) in AXES.into_iter().enumerate() {
                let colour = theme::line(colours[k], if lit == Some(PointMove::Axis(k)) { 1.0 } else { 0.8 });
                let tip = at + axis * reach;
                lines.push(LineVertex::new(at, colour));
                lines.push(LineVertex::new(tip, colour));
                let side = AXES[(k + 1) % 3];
                for sign in [-1.0, 1.0] {
                    lines.push(LineVertex::new(tip, colour));
                    lines.push(LineVertex::new(tip - axis * reach * 0.13 + side * reach * 0.07 * sign, colour));
                }
            }
            for (k, colour) in colours.into_iter().enumerate() {
                let colour = theme::line(colour, if lit == Some(PointMove::Plane(k)) { 1.0 } else { 0.6 });
                let (a, b) = (AXES[(k + 1) % 3], AXES[(k + 2) % 3]);
                let (lo, hi) = (SQUARE.0 * reach, SQUARE.1 * reach);
                let corners = [at + a * lo + b * lo, at + a * hi + b * lo, at + a * hi + b * hi, at + a * lo + b * hi];
                for i in 0..4 {
                    lines.push(LineVertex::new(corners[i], colour));
                    lines.push(LineVertex::new(corners[(i + 1) % 4], colour));
                }
            }
        }
        lines
    }

    /// The control points, painted over the view: a small ball each — light,
    /// dark grey when locked, the picked one ringed in the accent — and the
    /// lock beside it.
    pub(super) fn bend_overlay(&self, painter: &egui::Painter, frame: egui::Rect, view_proj: glam::Mat4) {
        let Some(bend) = &self.bend else { return };
        let to_screen = |p: Vec3| {
            let clip = view_proj * p.extend(1.0);
            if clip.w <= 1e-4 {
                return None;
            }
            let ndc = clip.truncate() / clip.w;
            let at = egui::pos2(frame.left() + (ndc.x + 1.0) * 0.5 * frame.width(), frame.top() + (1.0 - ndc.y) * 0.5 * frame.height());
            frame.contains(at).then_some(at)
        };
        let picked = self.bend_point();
        let in_hand = bend.drag.as_ref().and_then(|d| match d.grip {
            Grip::Point(i) => Some((i, d.bent.as_ref().is_some_and(|b| b.clamped))),
            Grip::End(_) => None,
        });
        for (i, p) in self.bend_points().iter().enumerate() {
            let Some(at) = to_screen(p.at) else { continue };
            let hot = bend.hover == Some(BendHit::Point(i)) || in_hand.is_some_and(|(j, _)| j == i);
            let r = if hot { POINT_PX + 1.5 } else { POINT_PX };
            let (lit, shade) = if p.locked {
                (theme::viewport::flex_point_locked(), theme::viewport::flex_point_locked())
            } else {
                (theme::viewport::flex_point(), theme::viewport::flex_point_shade())
            };
            // A ball: its shaded side, its lit side up and to the left, and
            // a glint.
            painter.circle_filled(at, r, shade);
            painter.circle_filled(at + egui::vec2(-0.25, -0.25) * r, r * 0.72, lit);
            painter.circle_filled(at + egui::vec2(-0.35, -0.35) * r, r * 0.22, theme::SPOTLIGHT.gamma_multiply(0.85));
            painter.circle_stroke(at, r, Stroke::new(1.0, theme::canvas().gamma_multiply(0.8)));
            if picked == Some(i) {
                let ring = match in_hand {
                    Some((j, true)) if j == i => theme::warn(),
                    _ => theme::accent(),
                };
                painter.circle_stroke(at, r + 3.0, Stroke::new(2.0, ring));
            }
            let lock_hot = bend.hover == Some(BendHit::Lock(i));
            let glyph = if p.locked { lucide::LOCK } else { lucide::LOCK_OPEN };
            let ink = if lock_hot || p.locked { theme::ink() } else { theme::ink_muted() };
            painter.text(at + LOCK_OFFSET, egui::Align2::CENTER_CENTER, glyph, ultima_egui::icon_font(theme::metric::ICON_SM - 2.0), ink);
        }
    }
}
