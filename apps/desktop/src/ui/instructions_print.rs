//! INSTRUCTIONS, getting ready to print: Preview's two-page spread (INS-08),
//! the checks, Page setup, a picture's own camera, and the export dialog
//! with its progress, done and failed states (INS-09).
//!
//! As in `instructions.rs`, this file only draws: `app/instructions.rs`
//! decides what to show and acts on what comes back.

use egui::{Align2, Color32, FontId, Rect, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use litor_build::instructions::{
    ArrowEnds, CUSTOM_MAX_MM, CUSTOM_MIN_MM, DocStyles, Margins, NoteTint, PageOrientation, PagePreset, PageSize, SectionId,
    Severity, SizeUnit, shown_side,
};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme::{self, paper};
use crate::ui::dialogs;
use crate::ui::instructions::{Check, SheetView, paint_credit, paint_guides, paint_sheet, severity_mark};
use crate::ui::kit::Tip;

/// The glyphs this file draws, for the font test.
pub const GLYPHS: [char; 12] = [
    lucide::CHEVRON_LEFT,
    lucide::CHEVRON_RIGHT,
    lucide::ARROW_RIGHT,
    lucide::CIRCLE_X,
    lucide::CIRCLE_CHECK,
    lucide::DOWNLOAD,
    lucide::FOLDER,
    lucide::FILE_TEXT,
    lucide::TRIANGLE_ALERT,
    lucide::INFO,
    lucide::ROTATE_3D,
    lucide::SETTINGS_2,
];

/// The footer of the checks: what they cannot know.
pub const CHECKS_LIMIT: &str =
    "These checks cover steps and layout. They cannot tell whether the real model goes together in this order.";

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::BODY).color(theme::ink())
}

fn sm() -> ultima_egui::Size {
    ultima_egui::Size::Sm
}

fn glyph(ui: &Ui, glyph: char, rect: Rect, colour: Color32) {
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, ultima_egui::icon_font(rect.height()), colour);
}

fn icon(ui: &mut Ui, g: char, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, theme::metric::ICON_SM), Sense::hover());
    glyph(ui, g, rect, colour);
}

// ---------------------------------------------------------------------------
// the spread (INS-08)
// ---------------------------------------------------------------------------

/// The pages a spread shows, by index: the cover alone on the right, then
/// even page numbers on the left — pages 10 and 11 face each other.
pub fn spread_of(page: usize, count: usize) -> (Option<usize>, Option<usize>) {
    if count == 0 {
        return (None, None);
    }
    let number = page.min(count - 1) + 1;
    let left = (number / 2) * 2;
    let right = left + 1;
    let index = |n: usize| (n >= 1 && n <= count).then(|| n - 1);
    (index(left), index(right))
}

/// "Pages 10-11 of 64", "Page 1 of 64".
pub fn spread_label(page: usize, count: usize) -> String {
    match spread_of(page, count) {
        (Some(a), Some(b)) => tf("Pages {a}-{b} of {count}", &[("a", &(a + 1)), ("b", &(b + 1)), ("count", &count)]),
        (Some(a), None) | (None, Some(a)) => tf("Page {n} of {count}", &[("n", &(a + 1)), ("count", &count)]),
        (None, None) => t("No pages").into(),
    }
}

/// The first page of the spread before or after the one `page` is on.
pub fn flip(page: usize, count: usize, forward: bool) -> usize {
    let (l, r) = spread_of(page, count);
    let first = l.or(r).unwrap_or(0);
    let last = r.or(l).unwrap_or(0);
    if forward {
        (last + 1).min(count.saturating_sub(1)).max(first)
    } else {
        first.saturating_sub(1)
    }
}

/// A flag on a page in Preview: a block near the edge.
#[derive(Debug, Clone, PartialEq)]
pub struct EdgeFlag {
    /// 0 for the left page, 1 for the right.
    pub side: usize,
    pub rect: litor_build::instructions::RectMm,
    pub text: &'static str,
}

/// What Preview shows.
pub struct Spread<'a> {
    pub left: Option<&'a SheetView>,
    pub right: Option<&'a SheetView>,
    pub guides: bool,
    /// 1 fits the spread to the canvas.
    pub zoom: f32,
    pub flags: &'a [EdgeFlag],
    /// The credit line, printed at each page's foot as it will be.
    pub credit: &'a str,
}

/// What Preview asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum SpreadAction {
    Previous,
    Next,
    Zoom(f32),
}

/// INS-08's centre: the spread as it will print, on the dark canvas. Left
/// and right arrows flip it; Cmd and the wheel zoom.
pub fn spread(ui: &mut Ui, s: &Spread<'_>) -> Option<SpreadAction> {
    let mut action = None;
    let area = ui.available_rect_before_wrap();
    ui.painter().rect_filled(area, 0, theme::canvas());
    let size = s.left.or(s.right).map_or((297.0, 210.0), |p| p.size_mm);
    let gap_mm = 3.0;
    let both = (size.0 * 2.0 + gap_mm, size.1);
    let fit = crate::ui::instructions::sheet_rect(area, both, 48.0);
    let scale = fit.width() / both.0 * s.zoom.max(1.0);
    let content = vec2(both.0 * scale, both.1 * scale);
    let draw = |ui: &mut Ui, origin: egui::Pos2| {
        for (side, sheet) in [s.left, s.right].into_iter().enumerate() {
            let Some(sheet) = sheet else { continue };
            let x = origin.x + side as f32 * (size.0 + gap_mm) * scale;
            let rect = Rect::from_min_size(pos2(x, origin.y), vec2(size.0 * scale, size.1 * scale));
            ui.painter().rect_stroke(rect.expand(1.0), 2.0, Stroke::new(1.0, theme::hairline_colour()), StrokeKind::Outside);
            paint_sheet(ui.painter(), rect, sheet, true);
            paint_credit(ui.painter(), rect, sheet.size_mm, s.credit);
            if s.guides {
                paint_guides(ui.painter(), rect, sheet);
            }
            for flag in s.flags.iter().filter(|f| f.side == side) {
                let r = flag.rect;
                let at = pos2(rect.left() + (r.x + r.w) * scale, rect.top() + (r.y + r.h) * scale);
                edge_badge(ui, at.min(rect.right_bottom() - vec2(2.0, 2.0)), flag.text);
            }
            let (response_rect, label) = (rect, format!("Page {}", sheet.number));
            let response = ui.interact(response_rect, ui.scope_id().with(("litor.manual.spread", side)), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Image, true, label.clone()));
        }
    };
    if s.zoom <= 1.0 {
        let origin = fit.min;
        draw(ui, origin);
        ui.advance_cursor_after_rect(area);
    } else {
        egui::ScrollArea::both().id_salt("litor.manual.spread").auto_shrink([false, false]).show(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(content + vec2(96.0, 96.0), Sense::hover());
            draw(ui, rect.min + vec2(48.0, 48.0));
        });
    }
    let (left, right, zoom) = ui.input(|i| {
        let zoom = if i.modifiers.command && i.smooth_scroll_delta.y != 0.0 { Some(i.smooth_scroll_delta.y) } else { None };
        (i.key_pressed(egui::Key::ArrowLeft), i.key_pressed(egui::Key::ArrowRight), zoom.or((i.zoom_delta() != 1.0).then(|| (i.zoom_delta() - 1.0) * 200.0)))
    });
    let typing = ui.ctx().egui_wants_keyboard_input();
    if left && !typing {
        action = Some(SpreadAction::Previous);
    } else if right && !typing {
        action = Some(SpreadAction::Next);
    }
    if let Some(dz) = zoom
        && ui.rect_contains_pointer(area)
    {
        action = Some(SpreadAction::Zoom((s.zoom * (1.0 + dz * 0.004)).clamp(1.0, 4.0)));
    }
    action
}

/// "Near the edge": a small amber tag with its icon, at a block's corner.
fn edge_badge(ui: &Ui, corner: egui::Pos2, text: &str) {
    let font = FontId::proportional(theme::text::LABEL);
    let galley = ui.painter().layout_no_wrap(format!("{} {text}", lucide::TRIANGLE_ALERT), font, theme::canvas());
    let size = galley.size() + vec2(theme::space::MD, theme::space::XXS * 2.0);
    let rect = Rect::from_min_size(corner - size, size);
    ui.painter().rect_filled(rect, theme::radius::ITEM, theme::warn());
    ui.painter().galley(rect.min + vec2(theme::space::XS, theme::space::XXS), galley, theme::canvas());
}

/// The bottom panel's flip control: previous, "Pages 10-11 of 64", next.
pub fn flip_bar(ui: &mut Ui, label: &str, can_back: bool, can_on: bool) -> Option<SpreadAction> {
    let mut action = None;
    ui.spacing_mut().item_spacing.x = theme::space::XS;
    if ui.add_enabled(can_on, ultima_egui::IconButton::new(lucide::CHEVRON_RIGHT, t("Next pages")).size(sm())).clicked() {
        action = Some(SpreadAction::Next);
    }
    ui.label(muted(label));
    if ui.add_enabled(can_back, ultima_egui::IconButton::new(lucide::CHEVRON_LEFT, t("Previous pages")).size(sm())).clicked() {
        action = Some(SpreadAction::Previous);
    }
    action
}

// ---------------------------------------------------------------------------
// the checks (INS-08, right)
// ---------------------------------------------------------------------------

/// "1 blocking", "3 to look at", "2 notes".
fn count_words(severity: Severity, n: usize) -> String {
    match severity {
        Severity::Blocking => tf("{n} blocking", &[("n", &n)]),
        Severity::LookAt => tf("{n} to look at", &[("n", &n)]),
        Severity::Note => plural(n, "{n} note", "{n} notes"),
    }
}

/// INS-08's right dock: what the checks found, grouped Blocks export, Look
/// at and Notes, each with its link; under them, what checks cannot know.
/// Returns the index of the finding whose link was pressed.
pub fn checks_dock(ui: &mut Ui, found: &[Check]) -> Option<usize> {
    let mut picked = None;
    let full = ui.available_rect_before_wrap();
    let footer_h = 76.0;
    let list = Rect::from_min_max(full.min, pos2(full.right(), (full.bottom() - footer_h).max(full.top())));
    let mut top = ui.new_child(egui::UiBuilder::new().id_salt("litor.manual.checks.dock").max_rect(list));
    crate::ui::instructions::dock_title(&mut top, t("Checks"), |_| {});
    crate::ui::parts::padded(&mut top, |ui| {
        ui.add_space(-theme::space::SM);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            for severity in Severity::ALL {
                let n = found.iter().filter(|c| c.severity == severity).count();
                let (g, ink) = severity_mark(severity);
                icon(ui, g, if n == 0 { theme::ink_muted() } else { ink });
                ui.label(muted(count_words(severity, n)));
                ui.add_space(theme::space::MD);
            }
        });
    });
    top.add_space(theme::space::MD);
    egui::ScrollArea::vertical().id_salt("litor.manual.checks.list").auto_shrink([false, false]).show(&mut top, |ui| {
        crate::ui::parts::padded(ui, |ui| {
            if found.is_empty() {
                crate::ui::empty_note(ui, t("Nothing to fix: every step has parts and a page."));
            }
            for severity in Severity::ALL {
                let group: Vec<(usize, &Check)> = found.iter().enumerate().filter(|(_, c)| c.severity == severity).collect();
                if group.is_empty() {
                    continue;
                }
                ui.add_space(theme::space::SM);
                ui.label(muted(t(severity.heading())));
                ui.add_space(theme::space::XS);
                for (i, check) in group {
                    if check_card(ui, check) {
                        picked = Some(i);
                    }
                    ui.add_space(theme::space::SM);
                }
            }
        });
    });
    let foot = Rect::from_min_max(pos2(full.left(), list.bottom()), full.max);
    let mut f = ui.new_child(egui::UiBuilder::new().id_salt("litor.manual.checks.foot").max_rect(foot));
    f.painter().hline(foot.x_range(), foot.top() + 0.5, Stroke::new(1.0, theme::hairline_colour()));
    f.add_space(theme::space::XL);
    crate::ui::parts::padded(&mut f, |ui| {
        ui.add(egui::Label::new(muted(t(CHECKS_LIMIT))).wrap());
    });
    ui.advance_cursor_after_rect(full);
    picked
}

/// One finding: its mark and title, its detail, its link.
fn check_card(ui: &mut Ui, check: &Check) -> bool {
    let mut pressed = false;
    egui::Frame::NONE
        .fill(theme::raised())
        .corner_radius(theme::radius::CARD)
        .inner_margin(egui::Margin::same(theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                let (g, ink) = severity_mark(check.severity);
                let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, 18.0), Sense::hover());
                glyph(ui, g, Rect::from_center_size(rect.center(), vec2(14.0, 14.0)), ink);
                ui.add(egui::Label::new(body(&check.title)).wrap());
            });
            ui.add(egui::Label::new(muted(&check.detail)).wrap());
            if let Some(link) = check.link {
                let response = ui.add(ultima_egui::Button::new(link).ghost().size(sm()).trailing_icon(lucide::ARROW_RIGHT));
                crate::ui::name(&response, link);
                pressed = response.clicked();
            }
        });
    pressed
}

// ---------------------------------------------------------------------------
// Page setup
// ---------------------------------------------------------------------------

/// What Page setup edits: the paper and the document styles.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageSetup {
    pub preset: PagePreset,
    pub styles: DocStyles,
    /// The language the pages are printed in.
    pub lang: crate::i18n::Lang,
}

/// What Page setup asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SetupAction {
    Apply,
    Cancel,
}

fn size_label(s: PageSize) -> &'static str {
    t(s.label())
}

fn orientation_label(o: PageOrientation) -> &'static str {
    match o {
        PageOrientation::Portrait => t("Portrait"),
        PageOrientation::Landscape => t("Landscape"),
    }
}

/// A row in a dialog: its label in a column, then the control.
fn row<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(96.0, theme::metric::ROW), Sense::hover());
        ui.painter().text(pos2(rect.left(), rect.center().y), Align2::LEFT_CENTER, label, FontId::proportional(theme::text::LABEL), theme::ink_muted());
        // Each row its own scope: two segmented controls side by side
        // would otherwise share their segments' ids.
        ui.push_id(label, add).inner
    })
    .inner
}

/// The paper's rows in Page setup: its size, the sides of a custom one and
/// the unit they are typed in, which way up, and the margins — one for all
/// four sides, or each side its own.
fn paper_rows(ui: &mut Ui, preset: &mut PagePreset) {
    row(ui, t("Size"), |ui| {
        let button = ui.add(
            ultima_egui::Button::new(size_label(preset.size)).secondary().size(sm()).leading_icon(lucide::FILE).trailing_icon(lucide::CHEVRON_DOWN),
        );
        ultima_egui::dropdown_menu(&button, 180.0, |ui| {
            for size in PageSize::ALL {
                let item = ultima_egui::Button::new(size_label(size)).full_width(true);
                if ui.add(if preset.size == size { item.secondary() } else { item.ghost() }).clicked() {
                    preset.size = size;
                    ui.close();
                }
            }
        });
        if preset.size != PageSize::Custom {
            let (w, h) = preset.dimensions_mm();
            ui.label(muted(tf("{w} × {h} mm", &[("w", &shown_side(w, SizeUnit::Mm)), ("h", &shown_side(h, SizeUnit::Mm))])));
        }
    });
    if preset.size == PageSize::Custom {
        let unit = preset.custom.unit;
        row(ui, t("Width × height"), |ui| {
            let (lo, hi) = (CUSTOM_MIN_MM / unit.mm(), CUSTOM_MAX_MM / unit.mm());
            let decimals = if unit == SizeUnit::Mm { 1 } else { 2 };
            let speed = if unit == SizeUnit::Mm { 1.0 } else { 0.05 };
            let mut w = preset.custom.width_mm / unit.mm();
            let mut h = preset.custom.height_mm / unit.mm();
            let by = ui.add(crate::ui::kit::DragValue::new(&mut w).range(lo..=hi).speed(speed).max_decimals(decimals).prefix("W "));
            let bh = ui.add(crate::ui::kit::DragValue::new(&mut h).range(lo..=hi).speed(speed).max_decimals(decimals).prefix("H "));
            crate::ui::name(&by, t("Sheet width"));
            crate::ui::name(&bh, t("Sheet height"));
            if by.changed() {
                preset.custom.width_mm = w * unit.mm();
            }
            if bh.changed() {
                preset.custom.height_mm = h * unit.mm();
            }
            let mut picked = unit;
            ui.scope(|ui| {
                ui.set_width(90.0);
                theme::segmented(ui, &mut picked, &SizeUnit::ALL, |u| u.label());
            });
            preset.custom.unit = picked;
        });
        ui.label(muted(t("Between 50 mm and 1000 mm a side. The longer side is the height when the page is portrait.")));
    }
    row(ui, t("Orientation"), |ui| {
        ui.set_width(200.0);
        theme::segmented(ui, &mut preset.orientation, &PageOrientation::ALL, orientation_label);
    });
    let mut same = preset.margins.is_none();
    row(ui, t("Margins"), |ui| {
        if ui
            .add(ultima_egui::Switch::new(&mut same, t("Same on all sides")))
            .tip(t("Off, each side has its own margin; the safe area is inside them"))
            .changed()
        {
            preset.margins = if same { None } else { Some(Margins::all(preset.margin_mm)) };
        }
    });
    match preset.margins {
        None => {
            row(ui, t("All sides"), |ui| {
                ui.add(crate::ui::kit::DragValue::new(&mut preset.margin_mm).range(0.0..=60.0).suffix(" mm").max_decimals(1));
            });
        }
        Some(mut m) => {
            let before = m;
            row(ui, t("Top · bottom"), |ui| {
                ui.add(crate::ui::kit::DragValue::new(&mut m.top).range(0.0..=60.0).prefix(format!("{} ", t("Top"))).suffix(" mm").max_decimals(1));
                ui.add(crate::ui::kit::DragValue::new(&mut m.bottom).range(0.0..=60.0).prefix(format!("{} ", t("Bottom"))).suffix(" mm").max_decimals(1));
            });
            row(ui, t("Left · right"), |ui| {
                ui.add(crate::ui::kit::DragValue::new(&mut m.left).range(0.0..=60.0).prefix(format!("{} ", t("Left"))).suffix(" mm").max_decimals(1));
                ui.add(crate::ui::kit::DragValue::new(&mut m.right).range(0.0..=60.0).prefix(format!("{} ", t("Right"))).suffix(" mm").max_decimals(1));
            });
            if m != before {
                preset.margins = Some(m);
                preset.margin_mm = m.widest();
            }
        }
    }
}

/// "Page setup": the paper, its margins, and how text, arrows and boxes
/// look on every page.
pub fn page_setup(ctx: &egui::Context, setup: &mut PageSetup) -> Option<SetupAction> {
    let mut action = None;
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.manual.setup",
            width: 420.0,
            icon: Some((lucide::SETTINGS_2, dialogs::Tint::Plain)),
            title: t("Page setup"),
            under: Some(t("The paper, and the styles every page shares")),
            note: None,
            close: true,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::MD;
                ui.label(muted(t("Paper")));
                row(ui, t("Language"), |ui| {
                    ui.set_width(200.0);
                    theme::segmented(ui, &mut setup.lang, &[crate::i18n::Lang::En, crate::i18n::Lang::Ko], |l| l.native_name());
                });
                ui.label(muted(t("The words printed on the pages: headings and notes Litor writes")));
                paper_rows(ui, &mut setup.preset);
            });
            dialogs::section(ui, true, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::MD;
                ui.label(muted(t("Document styles")));
                row(ui, t("Text"), |ui| {
                    ui.add(crate::ui::kit::DragValue::new(&mut setup.styles.text_pt).range(6.0..=48.0).suffix(" pt").max_decimals(0));
                });
                row(ui, t("Arrow weight"), |ui| {
                    ui.add(crate::ui::kit::DragValue::new(&mut setup.styles.arrow_pt).range(0.25..=8.0).speed(0.05).suffix(" pt").max_decimals(2));
                });
                row(ui, t("Arrow ends"), |ui| {
                    let mut ends = setup.styles.arrow_ends;
                    let button = ui.add(ultima_egui::Button::new(t(ends.label())).secondary().size(sm()).trailing_icon(lucide::CHEVRON_DOWN));
                    crate::ui::name(&button, t("Arrow ends"));
                    ultima_egui::dropdown_menu(&button, 200.0, |ui| {
                        for e in ArrowEnds::ALL {
                            if ui.add(ultima_egui::Button::new(t(e.label())).ghost().full_width(true)).clicked() {
                                ends = e;
                                ui.close();
                            }
                        }
                    });
                    setup.styles.arrow_ends = ends;
                });
                row(ui, t("Box edge"), |ui| {
                    ui.add(crate::ui::kit::DragValue::new(&mut setup.styles.box_pt).range(0.25..=6.0).speed(0.05).suffix(" pt").max_decimals(2));
                });
                row(ui, t("Callouts"), |ui| {
                    ui.set_width(200.0);
                    theme::segmented(ui, &mut setup.styles.note, &NoteTint::ALL, |n| t(n.label()));
                });
                row(ui, t("New parts"), |ui| {
                    ui.add(ultima_egui::Switch::new(&mut setup.styles.lift_new, t("Lifted out, with an arrow")))
                        .tip(t("Every step's picture draws what it adds a little off the model, the way it goes on; a step block can say otherwise"));
                });
                row(ui, t("Part lengths"), |ui| {
                    ui.add(ultima_egui::Switch::new(&mut setup.styles.show_lengths, t("Show part lengths")))
                        .tip(t("A circled number by every axle, beam, bar and hose in the parts boxes and the parts list, as official manuals print it"));
                });
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Apply")).primary()).clicked() {
                action = Some(SetupAction::Apply);
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost()).clicked() {
                action = Some(SetupAction::Cancel);
            }
        },
    );
    if shown.dismissed {
        action = Some(SetupAction::Cancel);
    }
    action
}

// ---------------------------------------------------------------------------
// a picture's own camera
// ---------------------------------------------------------------------------

/// What the camera dialog shows.
pub struct CameraView<'a> {
    /// "Step 8 · Upper body".
    pub subject: &'a str,
    /// The picture from the camera as it is now, when drawn.
    pub picture: Option<(egui::TextureId, egui::Vec2)>,
    /// The block already has a view of its own.
    pub own: bool,
}

/// What the camera dialog asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CameraAction {
    /// Dragged: turn by this many points.
    Orbit(egui::Vec2),
    /// Scrolled: nearer (above 1) or farther.
    Zoom(f32),
    Save,
    /// Back to the step's camera.
    Reset,
    Cancel,
}

/// The size of the orbit view, in points.
pub const ORBIT_VIEW: egui::Vec2 = vec2(440.0, 300.0);

/// "Adjust camera": a small orbit view of this picture alone. Drag to turn,
/// scroll to come nearer; Save keeps it for this block, Reset goes back to
/// the step's own camera.
pub fn camera_dialog(ctx: &egui::Context, view: &CameraView<'_>) -> Option<CameraAction> {
    let action = std::cell::Cell::new(None);
    let under = tf("{subject} · drag to turn, scroll to come nearer", &[("subject", &view.subject)]);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.manual.camera",
            width: ORBIT_VIEW.x,
            icon: Some((lucide::ROTATE_3D, dialogs::Tint::Plain)),
            title: t("Adjust camera"),
            under: Some(&under),
            note: Some(t("Only this picture changes")),
            close: true,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ORBIT_VIEW.y), Sense::drag());
                ui.painter().rect_filled(rect, theme::radius::CARD, paper::SHEET);
                match view.picture {
                    Some((texture, size)) => {
                        let scale = (rect.width() / size.x.max(1.0)).min(rect.height() / size.y.max(1.0));
                        let shown = Rect::from_center_size(rect.center(), size * scale);
                        ui.painter().image(texture, shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                    }
                    None => {
                        ui.painter().rect_filled(rect.shrink(theme::space::XL), theme::radius::CARD, paper::PENDING);
                    }
                }
                crate::ui::name(&response, t("Orbit view"));
                if response.dragged() {
                    action.set(Some(CameraAction::Orbit(response.drag_delta())));
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if response.hovered() {
                    let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                    if scroll != 0.0 {
                        action.set(Some(CameraAction::Zoom((scroll * 0.002).exp())));
                    }
                }
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Save view")).primary()).clicked() {
                action.set(Some(CameraAction::Save));
            }
            if ui
                .add_enabled(view.own, ultima_egui::Button::new(t("Reset")).ghost())
                .tip(t("Back to the step's own camera"))
                .disabled_tip(t("The picture already uses the step's camera"))
                .clicked()
            {
                action.set(Some(CameraAction::Reset));
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost()).clicked() {
                action.set(Some(CameraAction::Cancel));
            }
        },
    );
    if shown.dismissed {
        action.set(Some(CameraAction::Cancel));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// export (INS-09)
// ---------------------------------------------------------------------------

/// What the pages are written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExportFormat {
    #[default]
    Pdf,
    /// One PNG file a page, in a folder.
    Png,
}

impl ExportFormat {
    pub fn label(self) -> &'static str {
        match self {
            Self::Pdf => "PDF",
            Self::Png => t("PNG pages"),
        }
    }
}

/// Which pages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageRange {
    #[default]
    All,
    Range,
    Section,
}

impl PageRange {
    pub fn label(self) -> &'static str {
        match self {
            Self::All => t("All"),
            Self::Range => t("Range"),
            Self::Section => t("Section"),
        }
    }
}

/// How fine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    #[default]
    Print,
    Screen,
    /// The dots per inch the builder typed ([`ExportSettings::custom_dpi`]).
    Custom,
}

/// The least and most dots per inch a page is drawn at.
pub const DPI_MIN: u32 = 72;
pub const DPI_MAX: u32 = 600;
/// The most pixels one page may have: what a drawn page costs in memory, so
/// a poster at 600 dpi is drawn at the finest it can be.
pub const PAGE_PIXELS_MAX: f64 = 110.0e6;

impl Quality {
    pub fn label(self) -> &'static str {
        match self {
            Self::Print => t("Print · 300 dpi"),
            Self::Screen => t("Screen · 150 dpi"),
            Self::Custom => t("Custom"),
        }
    }

    /// The dots per inch of the two fixed choices; a custom one is the
    /// settings' own ([`ExportSettings::dpi`]).
    pub fn dpi(self) -> f32 {
        match self {
            Self::Print => 300.0,
            Self::Screen => 150.0,
            Self::Custom => 300.0,
        }
    }
}

/// The export dialog's choices.
#[derive(Debug, Clone, PartialEq)]
pub struct ExportSettings {
    pub format: ExportFormat,
    pub range: PageRange,
    /// A range's first and last page, from 1.
    pub from: usize,
    pub to: usize,
    pub section: Option<SectionId>,
    pub quality: Quality,
    /// The dots per inch when `quality` is custom.
    pub custom_dpi: u32,
    /// Printed at the foot of every page.
    pub credit: String,
    /// Where it goes: the PDF, or the folder the PNG pages go in.
    pub path: String,
}

impl Default for ExportSettings {
    fn default() -> Self {
        Self {
            format: ExportFormat::default(),
            range: PageRange::default(),
            from: 0,
            to: 0,
            section: None,
            quality: Quality::default(),
            custom_dpi: 300,
            credit: String::new(),
            path: String::new(),
        }
    }
}

impl ExportSettings {
    /// The dots per inch a page of this size is drawn at: the quality's, or
    /// the custom one held between [`DPI_MIN`] and [`DPI_MAX`], and in any
    /// case no finer than a page of [`PAGE_PIXELS_MAX`] pixels allows.
    pub fn dpi(&self, size_mm: (f32, f32)) -> f32 {
        let asked = match self.quality {
            Quality::Custom => self.custom_dpi.clamp(DPI_MIN, DPI_MAX) as f32,
            other => other.dpi(),
        };
        fit_dpi(size_mm, asked)
    }
}

/// `dpi`, or less when a sheet this size would have more than
/// [`PAGE_PIXELS_MAX`] pixels at it.
pub fn fit_dpi(size_mm: (f32, f32), dpi: f32) -> f32 {
    let pixels = f64::from(size_mm.0) / 25.4 * f64::from(dpi) * (f64::from(size_mm.1) / 25.4 * f64::from(dpi));
    if pixels <= PAGE_PIXELS_MAX {
        return dpi;
    }
    (f64::from(dpi) * (PAGE_PIXELS_MAX / pixels).sqrt()).floor() as f32
}

/// What the export dialog shows besides the choices.
pub struct ExportView<'a> {
    /// "Voltron · Full build · 64 pages".
    pub under: &'a str,
    pub pages: usize,
    /// The document's sections, to export one.
    pub sections: &'a [(SectionId, String)],
    /// What stops the export, one line each.
    pub blocking: &'a [String],
    /// The model has moved on since the document last followed it: how
    /// ("The model is now rev 18 · 3 parts changed"). It does not stop the
    /// export; it says so before the PDF goes out.
    pub stale: Option<&'a str>,
    /// What the layout check found on the pages — blocks over blocks, text
    /// out of its box or too small to print — as a title and a detail each.
    /// It does not stop the export either; each has its Go to page.
    pub layout: &'a [(String, String)],
    /// "Voltron - Full build.pdf".
    pub file: &'a str,
    /// "64 pages · about 48 MB".
    pub size: &'a str,
}

/// What the export dialog asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportAction {
    Export,
    Cancel,
    /// Go and fix what blocks it.
    OpenInSteps,
    /// The document is out of date: open Review changes.
    Review,
    /// Show the page a layout finding is on, by its index.
    GoToPage(usize),
    /// Choose where it goes.
    ChoosePath,
}

/// How many layout findings the export dialog lists; the rest are in Checks.
pub const LAYOUT_SHOWN: usize = 4;

/// "Export instructions": format, pages, quality, credit line and where to,
/// what blocks it, and Export. Exporting writes to this Mac only.
pub fn export_dialog(ctx: &egui::Context, view: &ExportView<'_>, s: &mut ExportSettings) -> Option<ExportAction> {
    let action = std::cell::Cell::new(None);
    let blocked = !view.blocking.is_empty();
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.manual.export",
            width: 552.0,
            icon: None,
            title: t("Export instructions"),
            under: Some(view.under),
            note: Some(t("Exporting never uploads anything.")),
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::MD;
                row(ui, t("Format"), |ui| {
                    ui.set_width(200.0);
                    theme::segmented(ui, &mut s.format, &[ExportFormat::Pdf, ExportFormat::Png], ExportFormat::label);
                });
                row(ui, t("Pages"), |ui| {
                    ui.scope(|ui| {
                        ui.set_width(220.0);
                        theme::segmented(ui, &mut s.range, &[PageRange::All, PageRange::Range, PageRange::Section], PageRange::label);
                    });
                    match s.range {
                        PageRange::All => {}
                        PageRange::Range => {
                            let n = view.pages.max(1);
                            ui.add(crate::ui::kit::DragValue::new(&mut s.from).range(1..=n).prefix(t("From ")));
                            ui.add(crate::ui::kit::DragValue::new(&mut s.to).range(1..=n).prefix(t("to ")));
                            if s.to < s.from {
                                s.to = s.from;
                            }
                        }
                        PageRange::Section => {
                            let current = s
                                .section
                                .and_then(|id| view.sections.iter().find(|(i, _)| *i == id))
                                .map_or(t("Choose a section"), |(_, n)| n.as_str());
                            let button = ui.add(ultima_egui::Button::new(current).secondary().size(sm()).trailing_icon(lucide::CHEVRON_DOWN));
                            crate::ui::name(&button, t("Section"));
                            ultima_egui::dropdown_menu(&button, 220.0, |ui| {
                                for (id, name) in view.sections {
                                    if ui.add(ultima_egui::Button::new(name).ghost().full_width(true)).clicked() {
                                        s.section = Some(*id);
                                        ui.close();
                                    }
                                }
                            });
                        }
                    }
                });
                row(ui, t("Quality"), |ui| {
                    ui.scope(|ui| {
                        ui.set_width(320.0);
                        theme::segmented(ui, &mut s.quality, &[Quality::Print, Quality::Screen, Quality::Custom], Quality::label);
                    });
                });
                if s.quality == Quality::Custom {
                    row(ui, t("Resolution"), |ui| {
                        let r = ui.add(
                            crate::ui::kit::DragValue::new(&mut s.custom_dpi).range(DPI_MIN..=DPI_MAX).speed(5.0).suffix(" dpi"),
                        );
                        crate::ui::name(&r, t("Dots per inch"));
                        ui.label(muted(tf("{min} to {max} dpi, for PNG pages and PDF alike", &[("min", &DPI_MIN), ("max", &DPI_MAX)])));
                    });
                }
                row(ui, t("Credit line"), |ui| {
                    ui.add(ultima_egui::TextInput::new(&mut s.credit).hint(t("Printed at the foot of every page")).id_salt("litor.manual.credit"));
                });
                row(ui, t("Save to"), |ui| {
                    let shown = if s.path.is_empty() { t("Choose where…").to_owned() } else { short_path(&s.path, 52) };
                    let button = ui.add(ultima_egui::Button::new(shown).secondary().size(sm()).leading_icon(lucide::FOLDER).trailing_icon(lucide::CHEVRON_DOWN));
                    crate::ui::name(&button, t("Save to"));
                    if button.clicked() {
                        action.set(Some(ExportAction::ChoosePath));
                    }
                });
                if blocked {
                    egui::Frame::NONE
                        .fill(theme::bad().gamma_multiply(0.22))
                        .corner_radius(theme::radius::CARD)
                        .inner_margin(egui::Margin::same(theme::space::LG as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::Sides::new().shrink_left().show(
                                ui,
                                |ui| {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                                        icon(ui, lucide::CIRCLE_X, theme::bad());
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                            let n = view.blocking.len();
                                            ui.label(body(plural(n, "{n} issue blocks export", "{n} issues block export")));
                                            for line in view.blocking.iter().take(3) {
                                                ui.add(egui::Label::new(muted(line)).wrap());
                                            }
                                            if n > 3 {
                                                ui.label(muted(tf("and {n} more · see Checks", &[("n", &(n - 3))])));
                                            }
                                        });
                                    });
                                },
                                |ui| {
                                    if ui.add(ultima_egui::Button::new(t("Open in Steps")).secondary().size(sm())).clicked() {
                                        action.set(Some(ExportAction::OpenInSteps));
                                    }
                                },
                            );
                        });
                }
                if let Some(how) = view.stale {
                    egui::Frame::NONE
                        .fill(theme::warn().gamma_multiply(0.18))
                        .corner_radius(theme::radius::CARD)
                        .inner_margin(egui::Margin::same(theme::space::LG as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::Sides::new().shrink_left().show(
                                ui,
                                |ui| {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                                        icon(ui, lucide::TRIANGLE_ALERT, theme::warn());
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                            ui.label(body(t("This document is out of date with the model")));
                                            ui.add(egui::Label::new(muted(how)).wrap());
                                            ui.add(egui::Label::new(muted(t("It exports as it is unless you review the changes first."))).wrap());
                                        });
                                    });
                                },
                                |ui| {
                                    if ui.add(ultima_egui::Button::new(t("Review changes")).secondary().size(sm())).clicked() {
                                        action.set(Some(ExportAction::Review));
                                    }
                                },
                            );
                        });
                }
                if !view.layout.is_empty() {
                    egui::Frame::NONE
                        .fill(theme::warn().gamma_multiply(0.18))
                        .corner_radius(theme::radius::CARD)
                        .inner_margin(egui::Margin::same(theme::space::LG as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = theme::space::MD;
                                icon(ui, lucide::TRIANGLE_ALERT, theme::warn());
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                    let n = view.layout.len();
                                    ui.label(body(plural(n, "{n} layout finding on the pages", "{n} layout findings on the pages")));
                                    for (i, (title, detail)) in view.layout.iter().enumerate().take(LAYOUT_SHOWN) {
                                        egui::Sides::new().shrink_left().show(
                                            ui,
                                            |ui| {
                                                ui.vertical(|ui| {
                                                    ui.spacing_mut().item_spacing.y = 0.0;
                                                    ui.add(egui::Label::new(body(title)).wrap());
                                                    ui.add(egui::Label::new(muted(detail)).wrap());
                                                });
                                            },
                                            |ui| {
                                                let go = ui.add(ultima_egui::Button::new(t("Go to page")).ghost().size(sm()));
                                                crate::ui::name(&go, &tf("Go to page · {title}", &[("title", title)]));
                                                if go.clicked() {
                                                    action.set(Some(ExportAction::GoToPage(i)));
                                                }
                                            },
                                        );
                                    }
                                    if n > LAYOUT_SHOWN {
                                        ui.label(muted(tf("and {n} more · see Checks", &[("n", &(n - LAYOUT_SHOWN))])));
                                    }
                                    ui.add(egui::Label::new(muted(t("They do not stop the export."))).wrap());
                                });
                            });
                        });
                }
                egui::Frame::NONE
                    .fill(theme::group())
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(egui::Margin::same(theme::space::LG as i8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::Sides::new().shrink_left().show(
                            ui,
                            |ui| {
                                ui.horizontal(|ui| {
                                    icon(ui, lucide::FILE_TEXT, theme::ink_muted());
                                    ui.label(body(view.file));
                                });
                            },
                            |ui| {
                                ui.label(muted(view.size));
                            },
                        );
                    });
            });
        },
        |ui| {
            let ready = !blocked && !s.path.trim().is_empty();
            let why = if blocked { t("Fix what blocks export first") } else { t("Choose where to save it") };
            if ui
                .add_enabled(ready, ultima_egui::Button::new(t("Export")).primary().leading_icon(lucide::DOWNLOAD))
                .disabled_tip(why)
                .clicked()
            {
                action.set(Some(ExportAction::Export));
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost()).clicked() {
                action.set(Some(ExportAction::Cancel));
            }
        },
    );
    if shown.dismissed {
        action.set(Some(ExportAction::Cancel));
    }
    action.get()
}

/// A path as a button shows it: the home folder as `~`, and a long one cut
/// at the front so the file's name stays in view.
pub fn short_path(path: &str, most: usize) -> String {
    let path = tilde(path);
    let n = path.chars().count();
    if n <= most {
        path
    } else {
        let tail: String = path.chars().skip(n - (most - 1)).collect();
        format!("…{tail}")
    }
}

/// A path with the home folder as `~`.
pub fn tilde(path: &str) -> String {
    crate::storage::tilde(path)
}

/// "Exporting PDF": which page, and how long is left. Returns whether Cancel
/// was pressed.
pub fn export_progress(ctx: &egui::Context, title: &str, line: &str, fraction: f32) -> bool {
    let mut cancel = false;
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.manual.exporting",
            width: 400.0,
            icon: Some((lucide::DOWNLOAD, dialogs::Tint::Plain)),
            title,
            under: Some(line),
            note: None,
            close: false,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                crate::ui::kit::progress(ui, fraction);
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost()).clicked() {
                cancel = true;
            }
        },
    );
    cancel || shown.dismissed
}

/// What the done dialog asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DoneAction {
    ShowInFinder,
    Open,
    Close,
    /// Add the PDF to the LEFA project (`app/lefa/feedback`).
    AddToLefa,
}

/// The export is written: its name, its size and where, Show in Finder and
/// Open.
pub fn export_done(ctx: &egui::Context, file: &str, line: &str, offer_lefa: bool) -> Option<DoneAction> {
    let mut action = None;
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.manual.exported",
            width: 400.0,
            icon: Some((lucide::CIRCLE_CHECK, dialogs::Tint::Plain)),
            title: file,
            under: Some(line),
            note: None,
            close: true,
        },
        |_| {},
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Open")).primary()).clicked() {
                action = Some(DoneAction::Open);
            }
            if ui.add(ultima_egui::Button::new(t("Show in Finder")).ghost()).clicked() {
                action = Some(DoneAction::ShowInFinder);
            }
            if offer_lefa && ui.add(ultima_egui::Button::new(t("Add to LEFA…")).ghost().leading_icon(lucide::CLOUD_UPLOAD)).clicked() {
                action = Some(DoneAction::AddToLefa);
            }
        },
    );
    if shown.dismissed {
        action = Some(DoneAction::Close);
    }
    action
}

/// What the failed dialog asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FailedAction {
    TryAgain,
    Close,
}

/// The export stopped: where, and why; Try again.
pub fn export_failed(ctx: &egui::Context, title: &str, reason: &str) -> Option<FailedAction> {
    let mut action = None;
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.manual.export_failed",
            width: 400.0,
            icon: Some((lucide::CIRCLE_X, dialogs::Tint::Bad)),
            title,
            under: Some(reason),
            note: None,
            close: true,
        },
        |_| {},
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Try again")).primary()).clicked() {
                action = Some(FailedAction::TryAgain);
            }
            if ui.add(ultima_egui::Button::new(t("Close")).ghost()).clicked() {
                action = Some(FailedAction::Close);
            }
        },
    );
    if shown.dismissed {
        action = Some(FailedAction::Close);
    }
    action
}

/// "47.6 MB", "820 KB".
pub fn bytes(n: u64) -> String {
    if n >= 1_000_000 {
        format!("{:.1} MB", n as f64 / 1_000_000.0)
    } else {
        format!("{} KB", (n / 1000).max(1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spreads_pair_even_pages_with_the_next_and_the_cover_stands_alone() {
        assert_eq!(spread_of(0, 64), (None, Some(0)), "the cover is a right-hand page");
        assert_eq!(spread_of(9, 64), (Some(9), Some(10)), "pages 10 and 11");
        assert_eq!(spread_of(10, 64), (Some(9), Some(10)));
        assert_eq!(spread_of(63, 64), (Some(63), None), "the last page alone");
        assert_eq!(spread_label(9, 64), "Pages 10-11 of 64");
        assert_eq!(spread_label(0, 64), "Page 1 of 64");
        assert_eq!(flip(9, 64, true), 11);
        assert_eq!(flip(9, 64, false), 8);
        assert_eq!(flip(0, 64, false), 0);
        assert_eq!(flip(63, 64, true), 63);
    }

    #[test]
    fn sizes_read_in_megabytes() {
        assert_eq!(bytes(47_600_000), "47.6 MB");
        assert_eq!(bytes(820_000), "820 KB");
        assert_eq!(short_path("/a/very/long/folder/name/that/goes/on/Voltron - Full build.pdf", 30).chars().count(), 30);
        assert!(short_path("/a/very/long/folder/name/that/goes/on/Voltron - Full build.pdf", 30).ends_with("Full build.pdf"));
    }
}
