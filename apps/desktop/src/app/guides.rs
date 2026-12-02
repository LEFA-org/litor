//! What Move and Rotate show while they work, and the keys they answer to.
//!
//! * **The dial**, while a turn is under way — a drag of the ring, R, a typed
//!   angle: ticks round the ring at the step, the arc from where the turn
//!   started to where it is, and a chip with the angle ("+45°"), what it is
//!   about ("about the pin") and, for one part about a world axis, how it
//!   stands to the grid.
//! * **The axis line**, while a move is under way — an arrow of the gizmo,
//!   an Opt-drag copy, the arrow keys, Shift with Up and Down: the line it
//!   moves along through where it started, ticks at the step, and a chip
//!   with how far ("+2 studs", "+1 plate", "+4 LDU", and the length unit
//!   Preferences reads lengths in).
//!
//! A drag's guide is read off the drag every frame; a key's lingers for
//! [`LINGER`] after the last press, and presses in a row add up.
//!
//! * **The key card**, in the viewport's bottom-left corner while Move or
//!   Rotate is in hand: the keys that do something now, read from the command
//!   table so a key changed in Preferences is the key it shows. It takes no
//!   click but its ×, which turns it off; Preferences › Build turns it on.

use egui::{Align2, Pos2, Rect, RichText, Sense, Stroke, pos2, vec2};
use glam::{Mat4, Vec3, Vec4};
use litor_model::PartInstanceId;

use super::command::Command;
use super::viewport_chrome::{ConnectorTurn, TurnStep, axis_word, degrees, grid_label, ring_basis, vertical_label};
use super::{Handle, LitorApp, Tab, Tool};
use crate::i18n::{t, tf};
use crate::settings::Length;
use crate::theme;

/// How long a key's guide stays after the last press, in seconds.
pub(super) const LINGER: f64 = 1.0;

/// The guides showing, if any.
#[derive(Debug, Default)]
pub(super) struct Guides {
    turn: Option<TurnShown>,
    moved: Option<MoveShown>,
    /// Keep what shows past [`LINGER`]: for a still picture of it.
    pub hold: bool,
}

impl Guides {
    /// Take everything down: a drag put back, a tool put down.
    pub fn clear(&mut self) {
        self.turn = None;
        self.moved = None;
    }
}

/// A turn, as the dial draws it.
#[derive(Debug, Clone, PartialEq)]
struct TurnShown {
    at: Vec3,
    axis: Vec3,
    radius: f32,
    /// The ring reading the turn started at, radians ([`ring_basis`]).
    start: f32,
    /// How far, radians, as the turn was asked for: R's sign.
    angle: f32,
    /// The step, radians: where the ticks go.
    step: f32,
    /// "about the pin", "about Y".
    about: String,
    /// The part whose angle to the grid the chip reads.
    part: Option<PartInstanceId>,
    /// When it last changed, in the context's seconds; stamped on the next
    /// frame when it is not known yet.
    stamp: Option<f64>,
}

/// A move, as the axis line draws it.
#[derive(Debug, Clone, PartialEq)]
struct MoveShown {
    /// Where it started: the selection's centre.
    origin: Vec3,
    /// Unit.
    axis: Vec3,
    /// How far along `axis`, LDU, signed.
    distance: f32,
    /// The step, LDU: where the ticks go.
    step: f32,
    /// Up or down, which reads in plates.
    vertical: bool,
    /// How far either side of `origin` the line runs.
    reach: f32,
    /// Slid along the axle it is on, which the chip says.
    along_axle: bool,
    stamp: Option<f64>,
}

/// An angle as the dial's chip says it: "+45°", "-22.5°".
pub(super) fn turn_text(radians: f32) -> String {
    let sign = if radians < -1e-6 { "-" } else { "+" };
    format!("{sign}{}", degrees(radians.abs()))
}

/// A number with at most two places and no trailing zeros.
fn short(v: f32) -> String {
    let s = format!("{v:.2}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

/// A distance as the axis line's chip says it: plates up and down, studs
/// across, LDU for what is neither: "+2 studs", "-1 plate", "+4 LDU".
pub(super) fn distance_text(ldu: f32, vertical: bool) -> String {
    let sign = if ldu < -1e-3 { "-" } else { "+" };
    let a = ldu.abs().round();
    let whole = |per: f32| (a / per).fract().abs() < 1e-4;
    if vertical && whole(8.0) {
        let n = a / 8.0;
        let n_text = format!("{sign}{}", short(n));
        return if (n - 1.0).abs() < 1e-4 { tf("{n} plate", &[("n", &n_text)]) } else { tf("{n} plates", &[("n", &n_text)]) };
    }
    if !vertical && whole(5.0) {
        let n = a / 20.0;
        let n_text = format!("{sign}{}", short(n));
        return if (n - 1.0).abs() < 1e-4 { tf("{n} stud", &[("n", &n_text)]) } else { tf("{n} studs", &[("n", &n_text)]) };
    }
    tf("{n} LDU", &[("n", &format!("{sign}{}", short(a)))])
}

/// The same length in the unit Preferences reads lengths in, when that is
/// not studs: "16 mm".
fn length_text(ldu: f32, unit: Length) -> Option<String> {
    if unit == Length::Stud {
        return None;
    }
    let (v, suffix) = unit.from_ldu(ldu.abs());
    let places = if v >= 10.0 { format!("{v:.0}") } else { short((v * 10.0).round() / 10.0) };
    Some(format!("{places}{suffix}"))
}

/// The world axis a direction is, for its colour.
fn axis_colour(axis: Vec3) -> egui::Color32 {
    let a = axis.abs();
    if a.x > 0.999 {
        theme::viewport::axis_x()
    } else if a.y > 0.999 {
        theme::viewport::axis_y()
    } else if a.z > 0.999 {
        theme::viewport::axis_z()
    } else {
        theme::viewport::ring()
    }
}

/// Where a reading round the ring is, in the world.
fn on_ring(at: Vec3, axis: Vec3, radius: f32, reading: f32) -> Vec3 {
    let (u, v) = ring_basis(axis);
    at + (u * reading.cos() + v * reading.sin()) * radius
}

/// The ring reading of a point.
fn reading_of(at: Vec3, axis: Vec3, point: Vec3) -> Option<f32> {
    let (u, v) = ring_basis(axis);
    let d = point - at;
    let flat = d - axis * d.dot(axis);
    (flat.length() > 1e-3).then(|| d.dot(v).atan2(d.dot(u)))
}

/// A chip of lines over the viewport that takes no clicks: what a guide
/// reads. Its labels are what a screen reader, and a test, read.
fn readout(ctx: &egui::Context, id: &str, at: Pos2, lines: &[String]) {
    egui::Area::new(egui::Id::unique(id))
        .pivot(Align2::LEFT_BOTTOM)
        .fixed_pos(at + vec2(theme::space::MD, -theme::space::MD))
        .interactable(false)
        .order(egui::Order::Foreground)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme::panel())
                .stroke(Stroke::new(1.0, theme::hairline_colour()))
                .corner_radius(theme::radius::ITEM)
                .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, theme::space::XS as i8))
                .show(ui, |ui| {
                    for (i, line) in lines.iter().enumerate() {
                        let (size, ink) = if i == 0 { (theme::text::BODY, theme::ink()) } else { (theme::text::LABEL, theme::ink_muted()) };
                        ui.label(RichText::new(line).size(size).color(ink));
                    }
                });
        });
}

impl LitorApp {
    /// A turn by R or a typed angle was made, `angle` about the line through
    /// `at` along `axis`: show the dial, adding to one still showing about
    /// the same line.
    pub(super) fn turn_guide_started(&mut self, at: Vec3, axis: Vec3, angle: f32, about: Option<ConnectorTurn>) {
        let radius = self.gizmo().map_or(40.0, |g| g.radius);
        let step = about.map_or(self.tool_options.step.drag_radians(), |a| a.unit());
        let words = self.about_words(about.is_some(), axis);
        let part = self.selection.primary();
        let sense = litor_build::pivot::sense();
        let same = self.guides.turn.as_ref().is_some_and(|g| g.at.distance(at) < 0.5 && g.axis.dot(axis).abs() > 0.999);
        if same && let Some(g) = self.guides.turn.as_mut() {
            g.angle += angle * g.axis.dot(axis).signum();
            g.stamp = None;
            g.about = words;
            return;
        }
        // From where the part in hand stood: where it is now, back by the turn.
        let now = part.and_then(|id| self.workspace.model().get(id)).map(|i| {
            let b = i.aabb(self.catalog.size(i.part).extent());
            (Vec3::from(b.min) + Vec3::from(b.max)) * 0.5
        });
        let start = now.and_then(|c| reading_of(at, axis, c)).unwrap_or(0.0) - sense * angle;
        self.guides.turn = Some(TurnShown { at, axis, radius, start, angle, step, about: words, part, stamp: None });
    }

    /// The arrows moved the selection by `delta`, LDU, one `step` of it:
    /// show the line, adding to one still showing along the same line.
    pub(super) fn move_guide_nudged(&mut self, delta: Vec3, step: f32, vertical: bool) {
        let len = delta.length();
        if len < 1e-3 {
            return;
        }
        let axis = delta / len;
        if let Some(g) = self.guides.moved.as_mut()
            && g.axis.dot(axis).abs() > 0.999
            && g.vertical == vertical
            && !g.along_axle
        {
            g.distance += len * g.axis.dot(axis).signum();
            g.stamp = None;
            return;
        }
        let Some(b) = self.selection_bounds() else { return };
        let centre = (Vec3::from(b.min) + Vec3::from(b.max)) * 0.5;
        let reach = (Vec3::from(b.max) - Vec3::from(b.min)).max_element() * 0.5 + 26.0;
        self.guides.moved =
            Some(MoveShown { origin: centre - delta, axis, distance: len, step, vertical, reach, along_axle: false, stamp: None });
    }

    /// Left or Right slid the one selected part `delta` along its axle:
    /// the same line as a nudge's, adding up press on press, and the chip
    /// says it is along the axle — "+0.5 studs · along the axle".
    pub(super) fn move_guide_slid(&mut self, delta: Vec3) {
        let len = delta.length();
        if len < 1e-3 {
            return;
        }
        let axis = delta / len;
        if let Some(g) = self.guides.moved.as_mut()
            && g.along_axle
            && g.axis.dot(axis).abs() > 0.999
        {
            g.distance += len * g.axis.dot(axis).signum();
            g.stamp = None;
            return;
        }
        self.guides.moved = None;
        self.move_guide_nudged(delta, len, false);
        if let Some(g) = self.guides.moved.as_mut() {
            g.along_axle = true;
        }
    }

    /// "about the pin", "about stud 3", "about Y".
    fn about_words(&self, connector: bool, axis: Vec3) -> String {
        if connector {
            tf("about {name}", &[("name", &self.pivot_name())])
        } else {
            tf("about {axis}", &[("axis", &axis_word(axis))])
        }
    }

    /// The dial of a ring drag, read off the drag.
    fn live_turn(&self) -> Option<TurnShown> {
        let d = self.gizmo_drag.as_ref()?;
        if d.handle != Handle::Ring {
            return None;
        }
        let pivot = Vec3::new(d.pivot.x as f32, d.pivot.y as f32, d.pivot.z as f32);
        let (at, axis, unit) = match d.about {
            Some(a) => (a.at, a.axis, a.unit()),
            None => (pivot, d.ring_axis, self.tool_options.step.drag_radians()),
        };
        Some(TurnShown {
            at,
            axis,
            radius: self.gizmo().map_or(40.0, |g| g.radius),
            start: d.grab,
            angle: d.applied as f32 * unit,
            step: unit,
            about: self.about_words(d.about.is_some(), axis),
            part: d.from.first().map(|(id, _)| *id),
            stamp: None,
        })
    }

    /// The line of an arrow drag or an Opt-drag copy, read off the drag.
    fn live_move(&self) -> Option<MoveShown> {
        let d = self.gizmo_drag.as_ref()?;
        let (across, up) = self.nudge_step();
        let fine = self.fine_drag;
        let origin = Vec3::new(d.pivot.x as f32, d.pivot.y as f32, d.pivot.z as f32);
        let reach = self.gizmo().map_or(60.0, |g| g.reach);
        match (d.handle, d.floor) {
            (Handle::Axis(i), _) => {
                let step = if fine { 1 } else if i == 1 { up } else { across } as f32;
                let axis = d.axes[i];
                Some(MoveShown {
                    origin,
                    axis,
                    distance: d.applied as f32 * step,
                    step,
                    vertical: axis.y.abs() > 0.999,
                    reach,
                    along_axle: false,
                    stamp: None,
                })
            }
            (Handle::Floor, Some((at, (x, z)))) => {
                let v = Vec3::new(x as f32, 0.0, z as f32);
                let len = v.length();
                let axis = if len > 1e-3 { v / len } else { Vec3::X };
                let step = if fine { 1 } else { across } as f32;
                Some(MoveShown { origin: at, axis, distance: len, step, vertical: false, reach, along_axle: false, stamp: None })
            }
            _ => None,
        }
    }

    /// The angle the part in hand stands at about a world axis, to the
    /// grid: "on the grid", "22.5° off the grid". `None` off a world axis.
    fn grid_words(&self, part: Option<PartInstanceId>, axis: Vec3) -> Option<String> {
        let a = axis.abs();
        if a.max_element() < 0.999 {
            return None;
        }
        let inst = self.workspace.model().get(part?)?;
        let tf_ = inst.transform();
        let (u, v) = ring_basis(axis);
        let column = (0..3)
            .map(|k| Vec3::from(tf_.cols[k]))
            .map(|c| c - axis * c.dot(axis))
            .max_by(|p, q| p.length().total_cmp(&q.length()))?;
        if column.length() < 1e-3 {
            return None;
        }
        let quarter = std::f32::consts::FRAC_PI_2;
        let reading = column.dot(v).atan2(column.dot(u));
        let mut off = reading.rem_euclid(quarter);
        if off > quarter / 2.0 {
            off -= quarter;
        }
        Some(if off.abs().to_degrees() < 0.05 {
            t("on the grid").to_owned()
        } else {
            tf("{deg} off the grid", &[("deg", &degrees(off.abs()))])
        })
    }

    /// What the dial and the axis line read now, for a test: the angle or
    /// the distance first.
    pub(super) fn guide_lines(&self) -> Vec<Vec<String>> {
        let mut out = Vec::new();
        if let Some(g) = &self.guides.turn {
            out.push(self.turn_lines(g));
        }
        if let Some(g) = &self.guides.moved {
            out.push(self.move_lines(g));
        }
        out
    }

    fn turn_lines(&self, g: &TurnShown) -> Vec<String> {
        let mut second = vec![g.about.clone()];
        second.extend(self.grid_words(g.part, g.axis));
        vec![turn_text(g.angle), second.join(" · ")]
    }

    fn move_lines(&self, g: &MoveShown) -> Vec<String> {
        let mut first = distance_text(g.distance, g.vertical);
        if let Some(len) = length_text(g.distance, self.settings.analyze.length) {
            first = format!("{first} · {len}");
        }
        if g.along_axle {
            first = format!("{first} · {}", t("along the axle"));
        }
        vec![first]
    }

    /// Draw the dial and the axis line, and keep them up to date.
    pub(super) fn guides_overlay(&mut self, ctx: &egui::Context, painter: &egui::Painter, frame: Rect, view_proj: Mat4) {
        if self.tab != Tab::Build || self.playback.is_some() {
            self.guides.clear();
            return;
        }
        let now = ctx.input(|i| i.time);
        if let Some(live) = self.live_turn() {
            self.guides.turn = Some(TurnShown { stamp: Some(now), ..live });
        }
        if let Some(live) = self.live_move() {
            self.guides.moved = Some(MoveShown { stamp: Some(now), ..live });
        }
        let mut soonest: Option<f64> = None;
        let hold = self.guides.hold;
        let mut keep = |stamp: &mut Option<f64>| -> bool {
            let at = *stamp.get_or_insert(now);
            if hold {
                return true;
            }
            let left = LINGER - (now - at);
            if left > 0.0 {
                soonest = Some(soonest.map_or(left, |s| s.min(left)));
            }
            left > 0.0
        };
        if self.guides.turn.as_mut().is_some_and(|g| !keep(&mut g.stamp)) {
            self.guides.turn = None;
        }
        if self.guides.moved.as_mut().is_some_and(|g| !keep(&mut g.stamp)) {
            self.guides.moved = None;
        }
        if let Some(left) = soonest {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64(left + 0.02));
        }
        let to_screen = |p: Vec3| {
            let clip = view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
            (clip.w > 1e-4).then(|| {
                let ndc = clip.truncate() / clip.w;
                pos2(frame.left() + (ndc.x + 1.0) * 0.5 * frame.width(), frame.top() + (1.0 - ndc.y) * 0.5 * frame.height())
            })
        };
        let painter = painter.with_clip_rect(frame);
        if let Some(g) = self.guides.turn.clone() {
            self.paint_dial(ctx, &painter, &g, &to_screen);
        }
        if let Some(g) = self.guides.moved.clone() {
            self.paint_axis_line(ctx, &painter, &g, &to_screen);
        }
    }

    fn paint_dial(&self, ctx: &egui::Context, painter: &egui::Painter, g: &TurnShown, to_screen: &impl Fn(Vec3) -> Option<Pos2>) {
        let ring = theme::viewport::ring();
        let point = |reading: f32, scale: f32| to_screen(on_ring(g.at, g.axis, g.radius * scale, reading));
        // Ticks at the step, from where the turn started; whole quarters
        // longer. A free step ticks every 15°.
        let mut tick = if g.step < 5f32.to_radians() { 15f32.to_radians() } else { g.step };
        while std::f32::consts::TAU / tick > 96.0 {
            tick *= 2.0;
        }
        let count = (std::f32::consts::TAU / tick).round() as i32;
        for k in 0..count {
            let along = k as f32 * tick;
            let major = (along.to_degrees() / 90.0).fract().abs() < 1e-3 || (along.to_degrees() / 90.0).fract() > 0.999;
            let (inner, alpha) = if major { (0.84, 0.9) } else { (0.92, 0.55) };
            if let (Some(a), Some(b)) = (point(g.start + along, inner), point(g.start + along, 1.0)) {
                painter.line_segment([a, b], Stroke::new(if major { 2.0 } else { 1.0 }, ring.gamma_multiply(alpha)));
            }
        }
        // The arc from the start to now, the way the parts went.
        let sweep = litor_build::pivot::sense() * g.angle;
        let pieces = ((sweep.abs().to_degrees() / 3.0).ceil() as usize).max(1);
        let arc: Vec<Pos2> = (0..=pieces).filter_map(|i| point(g.start + sweep * i as f32 / pieces as f32, 1.0)).collect();
        if arc.len() > 1 && sweep.abs() > 1e-4 {
            painter.add(egui::Shape::line(arc, Stroke::new(3.5, ring)));
        }
        let centre = to_screen(g.at);
        if let (Some(c), Some(s)) = (centre, point(g.start, 1.0)) {
            painter.line_segment([c, s], Stroke::new(1.0, ring.gamma_multiply(0.5)));
        }
        let end = point(g.start + sweep, 1.0);
        if let (Some(c), Some(e)) = (centre, end) {
            painter.line_segment([c, e], Stroke::new(1.5, ring));
            painter.circle_filled(e, 4.0, ring);
        }
        // The joint's own line, through the pivot.
        if let (Some(a), Some(b)) = (to_screen(g.at - g.axis * g.radius * 0.6), to_screen(g.at + g.axis * g.radius * 0.6)) {
            painter.line_segment([a, b], Stroke::new(2.0, theme::viewport::joint().gamma_multiply(0.9)));
        }
        // Above the angle box, where the eye already is; at the arc's end
        // when the box has no room.
        let at = self.turn_entry_anchor(painter.clip_rect()).map(|a| a - vec2(theme::space::MD, theme::space::XXL)).or(end).or(centre);
        if let Some(at) = at {
            readout(ctx, "litor.viewport.guide.turn", at, &self.turn_lines(g));
        }
    }

    fn paint_axis_line(&self, ctx: &egui::Context, painter: &egui::Painter, g: &MoveShown, to_screen: &impl Fn(Vec3) -> Option<Pos2>) {
        let colour = axis_colour(g.axis);
        let length = g.reach.max(g.distance.abs() + 2.0 * g.step);
        let (Some(a), Some(b)) = (to_screen(g.origin - g.axis * length), to_screen(g.origin + g.axis * length)) else { return };
        painter.line_segment([a, b], Stroke::new(1.0, colour.gamma_multiply(0.55)));
        // Ticks at the step, square to the line on the screen.
        let across = {
            let d = (b - a).normalized();
            vec2(-d.y, d.x) * 4.0
        };
        let mut spacing = g.step.max(1.0);
        while length / spacing > 40.0 {
            spacing *= 2.0;
        }
        let n = (length / spacing).floor() as i32;
        for k in -n..=n {
            if let Some(p) = to_screen(g.origin + g.axis * (k as f32 * spacing)) {
                let size = if k == 0 { 2.0 } else { 1.0 };
                painter.line_segment([p - across * size, p + across * size], Stroke::new(1.0, colour.gamma_multiply(0.8)));
            }
        }
        let (Some(from), Some(to)) = (to_screen(g.origin), to_screen(g.origin + g.axis * g.distance)) else { return };
        painter.line_segment([from, to], Stroke::new(3.0, colour));
        painter.circle_filled(to, 4.0, colour);
        readout(ctx, "litor.viewport.guide.move", to, &self.move_lines(g));
    }

    // -- the key card ---------------------------------------------------------

    /// The keys that do something now, as the card lists them: what to
    /// press, and what it does. Read from the command table, so a key
    /// changed in Preferences is the one listed.
    pub(super) fn hint_rows(&self) -> Vec<(String, String)> {
        let native = |s: &str| crate::i18n::native(s).into_owned();
        let mut rows: Vec<(String, String)> = Vec::new();
        match self.tool {
            Tool::Move => {
                let (across, up) = self.nudge_step();
                rows.push((t("Arrows").into(), t("nudge a step, the way the camera faces").into()));
                if self.selection_slides() {
                    rows.push((t("Left / Right").into(), t("slide half a stud along the axle").into()));
                }
                rows.push((t("Shift+Up / Shift+Down").into(), tf("up or down {step}", &[("step", &vertical_label(up))])));
                rows.push((native(t("Opt-drag")), t("drag a copy").into()));
                rows.push((t("Shift-drag").into(), t("1 LDU at a time").into()));
                let duplicate = Command::Duplicate.shortcut_label();
                if !duplicate.is_empty() {
                    rows.push((duplicate, t("copy in place").into()));
                }
                let step = format!("{} · {}", grid_label(across as f32 / 20.0), vertical_label(up));
                rows.push((super::viewport_chrome::increment_word().into(), step));
            }
            Tool::Rotate => {
                let turn = self.connector_turn();
                let key = turn.map_or(self.tool_options.step.key_radians(), |c| c.key());
                rows.push(("R / Shift+R".into(), tf("turn {deg}, or back", &[("deg", &degrees(key))])));
                let typed = Command::TurnByAngle.shortcut_label();
                let typed_key = if typed.is_empty() { t("Angle box").to_owned() } else { typed };
                rows.push((typed_key, t("type an angle, Enter turns").into()));
                if self.tool_options.step == TurnStep::Free {
                    rows.push((t("Shift on the ring").into(), t("snap to 15°").into()));
                }
                if turn.is_none() {
                    rows.push((t("Tab in the box").into(), t("the next axis").into()));
                }
                let step = turn.map_or_else(|| self.tool_options.step.label(), |c| c.step_label());
                rows.push((super::viewport_chrome::increment_word().into(), step));
                if turn.is_some() {
                    rows.push((t("Pivot").into(), self.pivot_name()));
                }
            }
            _ => {}
        }
        rows
    }

    /// Whether the card shows: Move or Rotate in hand in BUILD, and the
    /// setting on.
    pub(super) fn hint_card_shown(&self) -> bool {
        self.tab == Tab::Build
            && matches!(self.tool, Tool::Move | Tool::Rotate)
            && self.settings.build.show_key_hints
            && self.playback.is_none()
            && self.preview.is_none()
    }

    /// The card in the corner. Its body takes no clicks; only its × does.
    pub(super) fn key_hint_card(&mut self, ctx: &egui::Context, viewport: Rect) {
        if !self.hint_card_shown() {
            return;
        }
        let rows = self.hint_rows();
        let title = match self.tool {
            Tool::Move => t("Move"),
            _ => t("Rotate"),
        };
        let inset = theme::space::XL;
        // Above the mouse-hint strip when that is on.
        let lift = if self.settings.viewport.show_hints { theme::text::LABEL + 2.0 * theme::space::XS + theme::space::MD } else { 0.0 };
        // Out of the gizmo's way: to the other corner when the ring or the
        // arrows reach down into this one.
        let gizmo = self.gizmo_screen_rect(viewport);
        let size_guess = vec2(300.0, 24.0 + rows.len() as f32 * 18.0);
        let left = Rect::from_min_size(viewport.left_bottom() + vec2(inset, -inset - lift - size_guess.y), size_guess);
        let right_side = gizmo.is_some_and(|g| g.intersects(left));
        let (pivot, at) = if right_side {
            (Align2::RIGHT_BOTTOM, viewport.right_bottom() + vec2(-inset, -inset - lift))
        } else {
            (Align2::LEFT_BOTTOM, viewport.left_bottom() + vec2(inset, -inset - lift))
        };
        let card = egui::Area::new(egui::Id::unique("litor.viewport.key_hints"))
            .pivot(pivot)
            .fixed_pos(at)
            .interactable(false)
            .show(ctx, |ui| {
                egui::Frame::NONE
                    .fill(theme::panel().gamma_multiply(0.88))
                    .stroke(Stroke::new(1.0, theme::hairline_colour()))
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(egui::Margin { left: 10, right: 28, top: 6, bottom: 8 })
                    .show(ui, |ui| {
                        ui.label(RichText::new(title).size(theme::text::LABEL).color(theme::ink_muted()));
                        egui::Grid::new("litor.viewport.key_hints.grid")
                            .num_columns(2)
                            .spacing([theme::space::LG, theme::space::XXS])
                            .show(ui, |ui| {
                                for (key, what) in &rows {
                                    ui.label(RichText::new(key).size(theme::text::LABEL).color(theme::ink()));
                                    ui.label(RichText::new(what).size(theme::text::LABEL).color(theme::ink_muted()));
                                    ui.end_row();
                                }
                            });
                    });
            })
            .response
            .rect;
        let mut close = false;
        egui::Area::new(egui::Id::unique("litor.viewport.key_hints.close"))
            .pivot(Align2::RIGHT_TOP)
            .fixed_pos(card.right_top() + vec2(-theme::space::XS, theme::space::XS))
            .order(egui::Order::Foreground)
            .show(ctx, |ui| {
                let side = 18.0;
                let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(side), Sense::click());
                let name = t("Hide key hints");
                response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, name));
                if response.hovered() {
                    ui.painter().rect_filled(rect, theme::radius::ITEM, theme::hover());
                }
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    "\u{d7}",
                    egui::FontId::proportional(theme::text::BODY),
                    if response.hovered() { theme::ink() } else { theme::ink_muted() },
                );
                ultima_egui::tooltip(&response, t("Hide key hints · Show key hints in Preferences, Build brings them back"));
                close = response.clicked();
            });
        if close {
            self.settings.build.show_key_hints = false;
            self.status = t("Key hints hidden · Show key hints in Preferences, Build brings them back").into();
        }
    }

    /// Where the gizmo is on the screen, roughly: the square round its ring
    /// and arrows.
    fn gizmo_screen_rect(&self, viewport: Rect) -> Option<Rect> {
        let g = self.gizmo()?;
        let view_proj = self.camera.view_projection(viewport.width() / viewport.height().max(1.0));
        let to_screen = |p: Vec3| {
            let clip = view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
            (clip.w > 1e-4).then(|| {
                let ndc = clip.truncate() / clip.w;
                pos2(viewport.left() + (ndc.x + 1.0) * 0.5 * viewport.width(), viewport.top() + (1.0 - ndc.y) * 0.5 * viewport.height())
            })
        };
        let centre = to_screen(g.centre)?;
        let reach = [Vec3::X, Vec3::Y, Vec3::Z]
            .into_iter()
            .filter_map(|d| to_screen(g.centre + d * g.reach))
            .map(|p| p.distance(centre))
            .fold(0.0f32, f32::max);
        Some(Rect::from_center_size(centre, egui::Vec2::splat(2.0 * reach + 16.0)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_distance_reads_in_studs_plates_or_ldu() {
        assert_eq!(distance_text(40.0, false), "+2 studs");
        assert_eq!(distance_text(-20.0, false), "-1 stud");
        assert_eq!(distance_text(30.0, false), "+1.5 studs");
        assert_eq!(distance_text(8.0, true), "+1 plate");
        assert_eq!(distance_text(-24.0, true), "-3 plates");
        assert_eq!(distance_text(4.0, true), "+4 LDU");
        assert_eq!(distance_text(3.0, false), "+3 LDU");
        assert_eq!(length_text(40.0, Length::Millimetre).as_deref(), Some("16 mm"));
        assert_eq!(length_text(40.0, Length::Stud), None);
    }

    #[test]
    fn an_angle_reads_with_its_sign() {
        assert_eq!(turn_text(45f32.to_radians()), "+45°");
        assert_eq!(turn_text(-22.5f32.to_radians()), "-22.5°");
        assert_eq!(turn_text(0.0), "+0°");
    }

    #[test]
    fn the_guides_keep_to_the_glyph_set() {
        let allowed = |s: &str| s.chars().all(|c| c.is_ascii() || "·×°—…".contains(c));
        for s in [turn_text(-1.0), distance_text(-12.0, true), "Shift+Up / Shift+Down".into()] {
            assert!(allowed(&s), "{s}");
        }
    }
}
