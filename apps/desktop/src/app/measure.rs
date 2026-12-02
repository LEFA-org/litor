//! BUILD's Measure tool: click two points on parts and read the distance.
//!
//! A click takes the part's nearest connector, then the nearest corner of
//! its mesh, then the surface point ([`litor_build::measure`]), and the chip
//! by the pointer says which before the click. The second click draws the
//! dimension line, labelled with the length in the builder's unit (Settings
//! ▸ General ▸ Length) and in studs or plates; the option bar reads the same
//! with how far along X, Y and Z. Shift-click goes on from the last point, a
//! chain whose legs are labelled and whose total the bar reads. Alt-click
//! takes the surface point exactly.
//!
//! Nothing is saved. Esc clears the measurement, and leaving the tool does;
//! Keep pins it for the sitting, drawn fainter until Clear. With nothing
//! picked, the bar reads the selection's size instead.

use egui::{Pos2, Rect, RichText, Stroke, Ui, pos2, vec2};
use glam::{Vec3, Vec4};
use litor_build::measure::{MeasurePoint, Snap, chain_length, snap_point};
use litor_build::pick;

use super::{LitorApp, Tab, Tool};
use crate::i18n::{t, tf};
use crate::ui::kit::Tip;
use crate::settings::Length;
use crate::theme;

/// How near, in points, a connector or a corner has to be to the pointer
/// for a click to take it.
const SNAP_PX: f32 = 12.0;

/// The tool's state, for the sitting.
#[derive(Debug, Default)]
pub(super) struct Measure {
    /// The points picked, in order: two for one measurement, more for a
    /// chain.
    pub points: Vec<MeasurePoint>,
    /// What a click would take now.
    pub hover: Option<MeasurePoint>,
    /// Measurements pinned with Keep, world LDU.
    pub kept: Vec<Vec<Vec3>>,
}

impl Measure {
    fn path(&self) -> Vec<Vec3> {
        self.points.iter().map(|p| p.at).collect()
    }
}

/// What the bar asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MeasureAction {
    Copy,
    Keep,
    Clear,
}

/// What the bar shows.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct MeasureBar {
    /// The length, or the selection's size, or how to start.
    pub reading: String,
    /// How far along each axis, when there is a length.
    pub along: Option<String>,
    /// Whether there is a measurement to copy and keep.
    pub measured: bool,
    /// How many are kept.
    pub kept: usize,
}

// ---------------------------------------------------------------------------
// the words
// ---------------------------------------------------------------------------

/// A number to `places` decimals at most, with no trailing zeros.
fn number(v: f32, places: usize) -> String {
    let s = format!("{v:.places$}");
    let s = if s.contains('.') { s.trim_end_matches('0').trim_end_matches('.').to_owned() } else { s };
    if s == "-0" { "0".into() } else { s }
}

/// A length in `unit`, with its suffix: "16 mm", "2.5 st".
fn in_unit(ldu: f32, unit: Length) -> String {
    let (value, suffix) = unit.from_ldu(ldu);
    let places = match unit {
        Length::Millimetre => 1,
        Length::Centimetre | Length::Inch | Length::Stud => 2,
    };
    format!("{}{suffix}", number(value, places))
}

/// Studs, or plates for a length that is mostly up and down.
fn in_bricks(ldu: f32, vertical: bool, unit: Length) -> String {
    if vertical {
        let n = ldu / 8.0;
        let n_text = number(n, 2);
        if (n - 1.0).abs() < 1e-3 { tf("{n} plate", &[("n", &n_text)]) } else { tf("{n} plates", &[("n", &n_text)]) }
    } else if unit == Length::Stud {
        tf("{n} LDU", &[("n", &number(ldu, 1))])
    } else {
        let n = ldu / 20.0;
        let n_text = number(n, 2);
        if (n - 1.0).abs() < 1e-3 { tf("{n} stud", &[("n", &n_text)]) } else { tf("{n} studs", &[("n", &n_text)]) }
    }
}

/// A measured length as the bar and the line say it: "16 mm · 2 studs".
pub(super) fn length_words(ldu: f32, delta: Vec3, unit: Length) -> String {
    let across = (delta.x * delta.x + delta.z * delta.z).sqrt();
    let vertical = delta.y.abs() > across;
    format!("{} · {}", in_unit(ldu, unit), in_bricks(ldu, vertical, unit))
}

/// How far along each axis: "X 16 · Y 0 · Z 9.6 mm".
pub(super) fn along_words(delta: Vec3, unit: Length) -> String {
    let (x, suffix) = unit.from_ldu(delta.x.abs());
    let (y, _) = unit.from_ldu(delta.y.abs());
    let (z, _) = unit.from_ldu(delta.z.abs());
    let places = if unit == Length::Millimetre { 1 } else { 2 };
    format!("X {} · Y {} · Z {}{suffix}", number(x, places), number(y, places), number(z, places))
}

/// A box's size, width by depth by height: "32 × 16 × 9.6 mm · 4 × 2 studs × 1.2 plates".
pub(super) fn size_words(size: Vec3, unit: Length) -> String {
    let (w, suffix) = unit.from_ldu(size.x);
    let (d, _) = unit.from_ldu(size.z);
    let (h, _) = unit.from_ldu(size.y);
    let places = if unit == Length::Millimetre { 1 } else { 2 };
    let studs = format!("{} × {}", number(size.x / 20.0, 2), number(size.z / 20.0, 2));
    let plates = number(size.y / 8.0, 2);
    tf(
        "{w} × {d} × {h}{unit} · {studs} studs × {plates} plates",
        &[
            ("w", &number(w, places)),
            ("d", &number(d, places)),
            ("h", &number(h, places)),
            ("unit", &suffix),
            ("studs", &studs),
            ("plates", &plates),
        ],
    )
}

/// What a snap is called on the chip.
fn snap_words(snap: Snap) -> &'static str {
    match snap {
        // "Pin" alone is Pose's pin, holding a part in place.
        Snap::Connector(_) if snap.label() == "Pin" => {
            crate::ui::build::in_context(t("Pin (connector)"), "Pin (connector)", "Pin")
        }
        Snap::Connector(_) => t(snap.label()),
        Snap::Vertex => t("Corner"),
        Snap::Surface => t("Surface"),
    }
}

// ---------------------------------------------------------------------------
// the tool
// ---------------------------------------------------------------------------

impl LitorApp {
    /// How far, in LDU at the camera's distance, a snap reaches.
    fn measure_reach(&self, height: f32) -> f32 {
        SNAP_PX / self.camera.pixels_per_ldu(height).max(1e-6)
    }

    /// The point a click along `ray` would take, if it is on a part.
    pub(super) fn measure_point(&self, ray: &pick::Ray, height: f32, exact: bool) -> Option<MeasurePoint> {
        let hit = self.pick_at(ray)?;
        Some(snap_point(self.workspace.model(), &self.catalog, ray, &hit, self.measure_reach(height), exact))
    }

    /// The pointer over the viewport with Measure in hand.
    pub(super) fn measure_hover(&mut self, ray: Option<pick::Ray>, height: f32, exact: bool) {
        self.measure.hover = ray.and_then(|ray| self.measure_point(&ray, height, exact));
    }

    /// A click: the first point, the second, or — `chain` — the next leg on
    /// from the last. A plain click after a measurement starts a new one.
    pub(super) fn measure_click(&mut self, ray: &pick::Ray, height: f32, chain: bool, exact: bool) {
        let Some(point) = self.measure_point(ray, height, exact) else {
            self.status = t("Click a part to measure from it.").into();
            return;
        };
        if self.measure.points.len() >= 2 && !chain {
            self.measure.points.clear();
        }
        self.measure.points.push(point);
        self.status = match self.measure.points.len() {
            1 => tf("From the {what} · now click the second point.", &[("what", &snap_words(point.snap).to_lowercase())]),
            _ => {
                let bar = self.measure_bar();
                tf("Measured {length}.", &[("length", &bar.reading)])
            }
        };
    }

    /// Esc, or Clear: the measurement in hand goes; with `kept`, the kept
    /// ones too.
    pub(super) fn measure_clear(&mut self, kept: bool) {
        self.measure.points.clear();
        if kept {
            self.measure.kept.clear();
        }
        self.status = t("Cleared the measurement.").into();
    }

    /// Keep: pin the measurement for the sitting.
    pub(super) fn measure_keep(&mut self) {
        if self.measure.points.len() < 2 {
            return;
        }
        let path = self.measure.path();
        self.measure.kept.push(path);
        self.measure.points.clear();
        self.status = t("Kept · it stays drawn until Clear.").into();
    }

    /// The text Copy puts on the clipboard: the reading and the axes.
    pub(super) fn measure_text(&self) -> Option<String> {
        let bar = self.measure_bar();
        bar.measured.then(|| match bar.along {
            Some(along) => format!("{} ({along})", bar.reading),
            None => bar.reading,
        })
    }

    /// What the bar reads.
    pub(super) fn measure_bar(&self) -> MeasureBar {
        let unit = self.settings.analyze.length;
        let path = self.measure.path();
        let kept = self.measure.kept.len();
        if path.len() >= 2 {
            let delta = path[path.len() - 1] - path[0];
            let total = chain_length(&path);
            let reading = length_words(total, if path.len() == 2 { delta } else { Vec3::X }, unit);
            let reading = if path.len() > 2 {
                tf("{length} over {n} legs", &[("length", &reading), ("n", &(path.len() - 1))])
            } else {
                reading
            };
            let last = path[path.len() - 1] - path[path.len() - 2];
            return MeasureBar { reading, along: Some(along_words(last, unit)), measured: true, kept };
        }
        let reading = if path.len() == 1 {
            t("Click the second point · Shift-click to chain").into()
        } else if let Some(b) = self.selection_bounds() {
            let size = Vec3::from(b.max) - Vec3::from(b.min);
            tf("Selection {size}", &[("size", &size_words(size, unit))])
        } else {
            t("Click two points on parts · Shift-click to chain").into()
        };
        MeasureBar { reading, along: None, measured: false, kept }
    }

    /// Do what the bar asked.
    pub(super) fn measure_action(&mut self, ctx: &egui::Context, action: MeasureAction) {
        match action {
            MeasureAction::Copy => {
                if let Some(text) = self.measure_text() {
                    ctx.copy_text(text.clone());
                    self.status = tf("Copied {text}.", &[("text", &text)]);
                }
            }
            MeasureAction::Keep => self.measure_keep(),
            MeasureAction::Clear => self.measure_clear(true),
        }
    }

    /// The dimension lines, their labels, and the point under the pointer.
    pub(super) fn measure_overlay(&self, painter: &egui::Painter, frame: Rect, view_proj: glam::Mat4) {
        if self.tab != Tab::Build {
            return;
        }
        let in_hand = self.tool == Tool::Measure;
        if !in_hand && self.measure.kept.is_empty() {
            return;
        }
        let to_screen = |p: Vec3| {
            let clip = view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
            (clip.w > 1e-4).then(|| {
                let ndc = clip.truncate() / clip.w;
                pos2(frame.left() + (ndc.x + 1.0) * 0.5 * frame.width(), frame.top() + (1.0 - ndc.y) * 0.5 * frame.height())
            })
        };
        let painter = painter.with_clip_rect(frame);
        let unit = self.settings.analyze.length;
        for path in &self.measure.kept {
            draw_path(&painter, path, &to_screen, unit, 0.55, false);
        }
        if !in_hand {
            return;
        }
        let path = self.measure.path();
        draw_path(&painter, &path, &to_screen, unit, 1.0, true);
        // The leg the next click would make, faint, to the pointer.
        if let (Some(last), Some(hover)) = (self.measure.points.last(), self.measure.hover)
            && self.measure.points.len() == 1
            && let (Some(a), Some(b)) = (to_screen(last.at), to_screen(hover.at))
        {
            painter.line_segment([a, b], Stroke::new(1.0, theme::viewport::measure().gamma_multiply(0.5)));
        }
        if let Some(hover) = self.measure.hover
            && let Some(at) = to_screen(hover.at)
        {
            let ring = if matches!(hover.snap, Snap::Surface) { theme::ink_muted() } else { theme::viewport::measure() };
            painter.circle_stroke(at, 6.0, Stroke::new(2.0, ring));
            painter.circle_filled(at, 2.0, ring);
            chip(&painter, at + vec2(theme::space::MD, -theme::space::MD), snap_words(hover.snap), egui::Align2::LEFT_BOTTOM);
        }
    }
}

/// A label on a dark chip.
fn chip(painter: &egui::Painter, at: Pos2, text: &str, align: egui::Align2) {
    let font = egui::FontId::proportional(theme::text::LABEL);
    let galley = painter.layout_no_wrap(text.to_owned(), font, theme::ink());
    let pad = vec2(theme::space::SM, theme::space::XXS);
    let rect = align.anchor_size(at, galley.size() + 2.0 * pad);
    painter.rect(rect, theme::radius::ITEM, theme::panel(), Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    painter.galley(rect.min + pad, galley, theme::ink());
}

/// One measurement: the axis legs faint, the line, its ends, and each leg's
/// length at its middle.
fn draw_path(painter: &egui::Painter, path: &[Vec3], to_screen: &impl Fn(Vec3) -> Option<Pos2>, unit: Length, alpha: f32, legs: bool) {
    let colour = theme::viewport::measure().gamma_multiply(alpha);
    for point in path {
        if let Some(at) = to_screen(*point) {
            painter.circle_filled(at, 3.5, colour);
        }
    }
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        // Along X, then Z, then Y: how far each way, in the axes' colours.
        if legs && path.len() == 2 {
            let corners = [a, Vec3::new(b.x, a.y, a.z), Vec3::new(b.x, a.y, b.z), b];
            let colours = [theme::viewport::axis_x(), theme::viewport::axis_z(), theme::viewport::axis_y()];
            for (k, c) in colours.into_iter().enumerate() {
                if corners[k].distance(corners[k + 1]) < 0.5 {
                    continue;
                }
                if let (Some(p), Some(q)) = (to_screen(corners[k]), to_screen(corners[k + 1])) {
                    dashed(painter, p, q, Stroke::new(1.0, c.gamma_multiply(0.7)));
                }
            }
        }
        let (Some(p), Some(q)) = (to_screen(a), to_screen(b)) else { continue };
        painter.line_segment([p, q], Stroke::new(2.0, colour));
        let label = length_words(a.distance(b), b - a, unit);
        chip(painter, p + (q - p) * 0.5 + vec2(0.0, -theme::space::SM), &label, egui::Align2::CENTER_BOTTOM);
    }
}

/// A dashed line, 4 on and 4 off.
fn dashed(painter: &egui::Painter, from: Pos2, to: Pos2, stroke: Stroke) {
    painter.extend(egui::Shape::dashed_line(&[from, to], stroke, 4.0, 4.0));
}

/// Measure's bar: the reading, how far along each axis, and Copy, Keep and
/// Clear.
pub(super) fn measure_bar(ui: &mut Ui, bar: &MeasureBar) -> Option<MeasureAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin {
            left: theme::space::XL as i8,
            right: theme::space::XS as i8,
            top: theme::space::XS as i8,
            bottom: theme::space::XS as i8,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                ui.set_min_height(theme::metric::SEGMENT + 2.0 * theme::space::XXS);
                let ink = if bar.measured { theme::ink() } else { theme::ink_muted() };
                ui.label(RichText::new(&bar.reading).size(theme::text::BODY).color(ink));
                if let Some(along) = &bar.along {
                    ui.label(RichText::new(along).size(theme::text::LABEL).color(theme::ink_muted()));
                }
                let button = |ui: &mut Ui, label: &str, enabled: bool, why: &str| {
                    let b = ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm);
                    ui.add_enabled(enabled, b).disabled_tip(why).clicked()
                };
                let none = t("Measure two points first");
                if button(ui, t("Copy"), bar.measured, none) {
                    action = Some(MeasureAction::Copy);
                }
                if button(ui, t("Keep"), bar.measured, none) {
                    action = Some(MeasureAction::Keep);
                }
                let clear = if bar.kept > 0 { tf("Clear · {n} kept", &[("n", &bar.kept)]) } else { t("Clear").into() };
                if button(ui, &clear, bar.measured || bar.kept > 0, t("Nothing to clear")) {
                    action = Some(MeasureAction::Clear);
                }
            });
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui_kittest::Harness;
    use egui_kittest::kittest::Queryable;

    #[test]
    fn a_length_reads_in_the_builders_unit_and_in_studs_or_plates() {
        let across = Vec3::new(40.0, 0.0, 0.0);
        assert_eq!(length_words(40.0, across, Length::Millimetre), "16 mm · 2 studs");
        assert_eq!(length_words(120.0, Vec3::new(0.0, 0.0, 120.0), Length::Millimetre), "48 mm · 6 studs");
        assert_eq!(length_words(40.0, across, Length::Centimetre), "1.6 cm · 2 studs");
        assert_eq!(length_words(40.0, across, Length::Inch), "0.63 in · 2 studs");
        assert_eq!(length_words(40.0, across, Length::Stud), "2 st · 40 LDU");
        assert_eq!(length_words(20.0, across, Length::Millimetre), "8 mm · 1 stud");
        // Up and down reads in plates.
        let up = Vec3::new(0.0, 24.0, 0.0);
        assert_eq!(length_words(24.0, up, Length::Millimetre), "9.6 mm · 3 plates");
        assert_eq!(length_words(8.0, Vec3::Y * 8.0, Length::Millimetre), "3.2 mm · 1 plate");
        assert_eq!(along_words(Vec3::new(-40.0, 24.0, 0.0), Length::Millimetre), "X 16 · Y 9.6 · Z 0 mm");
        assert_eq!(size_words(Vec3::new(80.0, 24.0, 40.0), Length::Millimetre), "32 × 16 × 9.6 mm · 4 × 2 studs × 3 plates");
    }

    #[test]
    fn the_bar_offers_copy_keep_and_clear_only_with_something_to_act_on() {
        let measured = MeasureBar { reading: "16 mm · 2 studs".into(), along: Some("X 16 · Y 0 · Z 0 mm".into()), measured: true, kept: 0 };
        let mut harness = Harness::builder().with_context_setup(crate::theme::apply).build_ui_state(
            |ui, (bar, got): &mut (MeasureBar, Option<MeasureAction>)| {
                if let Some(a) = measure_bar(ui, bar) {
                    *got = Some(a);
                }
            },
            (measured, None),
        );
        harness.run();
        assert!(harness.query_by_label("16 mm · 2 studs").is_some());
        assert!(harness.query_by_label("X 16 · Y 0 · Z 0 mm").is_some());
        harness.get_by_label("Keep").click();
        harness.run();
        assert_eq!(harness.state().1, Some(MeasureAction::Keep));
        harness.get_by_label("Copy").click();
        harness.run();
        assert_eq!(harness.state().1, Some(MeasureAction::Copy));

        // Nothing measured: the buttons say why they are grey.
        harness.state_mut().0 = MeasureBar { reading: "Click two points on parts · Shift-click to chain".into(), along: None, measured: false, kept: 0 };
        harness.state_mut().1 = None;
        harness.run();
        let disabled = egui_kittest::kittest::NodeT::accesskit_node(&harness.get_by_label("Copy")).is_disabled();
        assert!(disabled);
        harness.get_by_label("Copy").click();
        harness.run();
        assert_eq!(harness.state().1, None);
    }

    #[test]
    fn every_word_keeps_to_the_glyph_set() {
        let allowed = |s: &str| s.chars().all(|c| c.is_ascii() || "·×°—…".contains(c));
        for unit in Length::ALL {
            assert!(allowed(&length_words(33.0, Vec3::ONE, unit)));
            assert!(allowed(&along_words(Vec3::ONE, unit)));
            assert!(allowed(&size_words(Vec3::ONE * 20.0, unit)));
        }
    }
}
