//! INSTRUCTIONS: the documents page, the document bar, the step outline, the
//! step's properties, the page list, the page itself and a block's
//! properties.
//!
//! Drawn to INS-04 (documents), INS-05 (step editor), INS-06 (page
//! designer) and INS-07 (page objects). The chrome is grey and the accent
//! marks only what is selected or current; a page is white paper and dark ink
//! (`theme::paper`), because a page is content, not chrome. Preview, the
//! checks, Page setup and export are in `instructions_print.rs`.
//!
//! This file draws; `app/instructions.rs` reads the model and the document
//! and acts on what comes back. Nothing here reads either, so a test can
//! drive every piece with plain data: see `tests/instructions_ui.rs`.

use egui::{Align2, Color32, FontId, Pos2, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use litor_build::instructions::objects::{SnapLines, drag_rect, drag_rect_keeping, snap_point};
use litor_build::instructions::{
    ArrowCurve, ArrowEnds, BlockId, BlockStyle, CalloutAt, DocStyles, DocumentId, Grip, Guide, NoteTint, Order,
    PageGrid, PagePreset, PageId, Piece, RectMm, SectionId, Severity, Template,
};
use litor_model::StepId;
use ultima_egui::icons as lucide;

use crate::i18n::{Lang, plural, t, t_in, tf, tf_in};
use crate::theme::{self, paper};
use crate::ui::kit::Tip;

/// The most part tiles the step's properties show.
const TILES: usize = 18;
/// The document bar's height.
pub const BAR: f32 = 52.0;
/// The footer of the step outline.
const OUTLINE_FOOTER: f32 = 48.0;
/// A page thumbnail in the page list.
const THUMB_WIDTH: f32 = 84.0;
/// The space round a page on the canvas.
const CANVAS_MARGIN: f32 = 48.0;
/// Millimetres per point at 100%: 96 points to the inch.
const MM_AT_100: f32 = 96.0 / 25.4;

// ---------------------------------------------------------------------------
// words
// ---------------------------------------------------------------------------

/// "1 page", "64 pages".
pub fn pages(n: usize) -> String {
    plural(n, "{n} page", "{n} pages")
}

/// Where a document came from: "from rev 16", or "from an unsaved model"
/// before the model was ever saved.
pub fn from_rev(revision: u64) -> String {
    if revision == 0 { t("from an unsaved model").into() } else { tf("from rev {revision}", &[("revision", &revision)]) }
}

/// A document's meta line: "English · 64 pages · from rev 16", and
/// " · saved" or " · unsaved" in the document bar.
pub fn meta(language: &str, page_count: usize, revision: u64, saved: Option<bool>) -> String {
    // The language is the document's own, saved by its English name.
    let language = match manual_lang(language) {
        Lang::En => t("English"),
        Lang::Ko => t("Korean"),
    };
    let mut out = format!("{language} · {} · {}", pages(page_count), from_rev(revision));
    match saved {
        Some(true) => out.push_str(&tf(" · {state}", &[("state", &t("saved"))])),
        Some(false) => out.push_str(&tf(" · {state}", &[("state", &t("unsaved"))])),
        None => {}
    }
    out
}

/// The language a manual is printed in. The field holds the language's
/// English name, as it always has ("English"); a code or the native name
/// is read too.
pub fn manual_lang(language: &str) -> Lang {
    let language = language.trim();
    if language == "Korean" || language == Lang::Ko.native_name() || Lang::from_code(language) == Some(Lang::Ko) && language.len() <= 5 {
        Lang::Ko
    } else {
        Lang::En
    }
}

/// What the document's language field holds for a language.
pub fn manual_language_name(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "English",
        Lang::Ko => "Korean",
    }
}

/// A word in a manual's language. Where one English word means something
/// else in the interface (the BUILD workspace is "Build"), the manual asks
/// for it under its own key, and English reads the plain word.
fn manual_word(lang: Lang, key: &'static str, english: &'static str) -> &'static str {
    let word = t_in(lang, key);
    if word == key { english } else { word }
}

/// The words a manual writes for itself, in a language: the title it is
/// made with, the parts page's heading, the name of a one-section build.
fn manual_words(lang: Lang) -> [&'static str; 3] {
    [
        manual_word(lang, "Full build", "Full build"),
        manual_word(lang, "Parts · a manual's parts heading", "Parts"),
        manual_word(lang, "Build · a manual's only section", "Build"),
    ]
}

/// The swaps that move a manual's own words from one language to another,
/// for `InstructionDocument::relabel`.
pub fn relabel_pairs(from: Lang, to: Lang) -> Vec<(&'static str, &'static str)> {
    manual_words(from).into_iter().zip(manual_words(to)).collect()
}

/// The title a manual is made with, in its language.
pub fn made_title(lang: Lang) -> &'static str {
    manual_words(lang)[0]
}

/// The amber line on a card whose model has moved on.
pub fn stale_line(now: u64, from: u64, changed_parts: usize) -> String {
    let head = if now > from { tf("The model is now rev {now}", &[("now", &now)]) } else { t("The steps have changed").into() };
    if changed_parts == 0 {
        head
    } else {
        tf("{head} · {parts} changed", &[("head", &head), ("parts", &crate::ui::steps::parts(changed_parts))])
    }
}

/// What an exported page says it was made from, in the manual's language:
/// "Made from model rev 16", "… after rev 16" while edits are not saved, or
/// an unsaved model's.
pub fn made_from(lang: Lang, revision: u64, unsaved_edits: bool) -> String {
    match (revision, unsaved_edits) {
        (0, _) => t_in(lang, "Made from an unsaved model").to_owned(),
        (n, false) => tf_in(lang, "Made from model rev {n}", &[("n", &n)]),
        (n, true) => tf_in(lang, "Made from the model after rev {n}", &[("n", &n)]),
    }
}

/// The foot of an exported page: the credit, then what it was made from.
pub fn footer_line(credit: &str, made_from: &str) -> String {
    match credit.trim() {
        "" => made_from.to_owned(),
        credit => format!("{credit} · {made_from}"),
    }
}

/// "1-7", "8".
pub fn range(first: usize, last: usize) -> String {
    if first == last { first.to_string() } else { format!("{first}-{last}") }
}

/// "Step 8 · Upper body", without the name a step was made with.
pub fn step_title(number: usize, name: &str) -> String {
    crate::ui::steps::step_title(number, name)
}

/// "A4 landscape", in the words of the interface.
pub fn preset_label(preset: &PagePreset) -> String {
    use litor_build::instructions::{PageSize, shown_side};
    match preset.size {
        // A square is the same either way up.
        PageSize::Square => t("Square").to_owned(),
        // "Custom 8.5 × 11 in portrait": the sides in the unit they were typed in.
        PageSize::Custom => {
            let (w, h) = preset.dimensions_mm();
            let unit = preset.custom.unit;
            tf(
                "Custom {w} × {h} {unit} {orientation}",
                &[
                    ("w", &shown_side(w, unit)),
                    ("h", &shown_side(h, unit)),
                    ("unit", &t(unit.label())),
                    ("orientation", &t(preset.orientation.label())),
                ],
            )
        }
        _ => tf("{size} {orientation}", &[("size", &t(preset.size.label())), ("orientation", &t(preset.orientation.label()))]),
    }
}

/// "2 steps per page", "Auto · by step size", "2 × 3 grid", in the words
/// of the interface.
pub fn template_label(template: Template) -> String {
    match template {
        Template::Grid(g) => grid_label(g),
        other => t(other.label()).to_owned(),
    }
}

/// "2 × 3 grid": rows, then columns.
pub fn grid_label(grid: PageGrid) -> String {
    tf("{rows} × {columns} grid", &[("rows", &grid.rows), ("columns", &grid.columns)])
}

/// "75%".
pub fn zoom_label(points_per_mm: f32) -> String {
    format!("{:.0}%", points_per_mm / MM_AT_100 * 100.0)
}

// ---------------------------------------------------------------------------
// small pieces
// ---------------------------------------------------------------------------

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::BODY).color(theme::ink())
}

fn title(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::TITLE).color(theme::ink())
}

fn sm() -> ultima_egui::Size {
    ultima_egui::Size::Sm
}

/// Name a drawn control for a screen reader and a test.
fn name(response: &Response, role: egui::Role, label: &str, on: bool) {
    if role == egui::Role::Tab {
        crate::ui::tab(response, label, on);
        return;
    }
    let label = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::selected(role, response.enabled(), on, label.clone()));
}

fn glyph(ui: &Ui, glyph: char, rect: Rect, colour: Color32) {
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, ultima_egui::icon_font(rect.height()), colour);
}

/// A picture in a box, kept to its own shape: the box is filled from the
/// middle, the picture's sides cropped rather than stretched.
fn paint_fitted(painter: &egui::Painter, texture: egui::TextureId, size: egui::Vec2, rect: Rect) {
    painter.image(texture, fitted_rect(size, rect), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
}

/// Where a picture of `size` is drawn in `rect`: as large as fits, centred.
fn fitted_rect(size: egui::Vec2, rect: Rect) -> Rect {
    let (tw, th) = (size.x.max(1.0), size.y.max(1.0));
    let scale = (rect.width() / tw).min(rect.height() / th);
    Rect::from_center_size(rect.center(), vec2(tw * scale, th * scale))
}

/// A lifted step's arrows over its picture drawn in `shown`: in the
/// page's ink and arrow weight, a head at the place each part goes, on a
/// white edge so they read over the model.
pub fn paint_lift_arrows(painter: &egui::Painter, shown: Rect, arrows: &[[[f32; 2]; 2]], width: f32) {
    let at = |p: [f32; 2]| pos2(shown.left() + p[0] * shown.width(), shown.top() + p[1] * shown.height());
    for [from, to] in arrows {
        let (from, to) = (at(*from), at(*to));
        let halo = width + (width * 0.8).max(1.5);
        paint_arrow(painter, from, to, ArrowCurve::Straight, halo, ArrowEnds::End, paper::SHEET);
        paint_arrow(painter, from, to, ArrowCurve::Straight, width, ArrowEnds::End, paper::LIFT);
    }
}


/// A button that opens a list: its value and a chevron.
fn select_button(ui: &mut Ui, lead: Option<char>, text: &str, label: &str) -> Response {
    let mut button = ultima_egui::Button::new(text).secondary().size(sm()).trailing_icon(lucide::CHEVRON_DOWN);
    if let Some(lead) = lead {
        button = button.leading_icon(lead);
    }
    let response = ui.add(button);
    crate::ui::name(&response, label);
    response
}

// ---------------------------------------------------------------------------
// the documents page (INS-04)
// ---------------------------------------------------------------------------

/// One document, as its card shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct DocCard {
    pub id: DocumentId,
    pub title: String,
    /// "Draft", or when it was exported.
    pub tag: String,
    /// "English · 64 pages · from rev 14".
    pub meta: String,
    /// The amber line, when the model has moved on.
    pub stale: Option<String>,
    /// The cover picture, when drawn.
    pub cover: Option<(egui::TextureId, egui::Vec2)>,
    /// The model's name, written on the cover.
    pub model: String,
}

/// What the documents page shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Documents<'a> {
    /// The model's name: "Instructions for Voltron".
    pub model: &'a str,
    pub cards: &'a [DocCard],
    /// The model is one step of this many parts: there is nothing to lay out
    /// yet.
    pub needs_steps: Option<usize>,
}

/// What the documents page asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DocsAction {
    /// Create from steps, under a template.
    Create(Template),
    Blank,
    Open(DocumentId),
    Review(DocumentId),
    Duplicate(DocumentId),
    Delete(DocumentId),
    /// "Open Steps": BUILD's steps panel, to split the build.
    OpenSteps,
}

/// Why Create from steps is greyed out while there is one step.
pub const NEEDS_STEPS: &str = "Split the build into steps first · BUILD > Steps";

/// The bar over the documents page: "Instructions" and how many there are.
pub fn documents_bar(ui: &mut Ui, count: usize) {
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR), Sense::hover());
    let left = rect.left() + theme::space::XL;
    let head = ui.painter().layout_no_wrap(t("Instructions").into(), FontId::proportional(theme::text::BODY), theme::ink());
    let under = match count {
        0 => t("No documents for this project yet").to_owned(),
        n => plural(n, "{n} document for this project", "{n} documents for this project"),
    };
    let u = ui.painter().layout_no_wrap(under, FontId::proportional(theme::text::LABEL), theme::ink_muted());
    let top = rect.center().y - (head.size().y + u.size().y + theme::space::XXS) / 2.0;
    let below = top + head.size().y + theme::space::XXS;
    ui.painter().galley(pos2(left, top), head, theme::ink());
    ui.painter().galley(pos2(left, below), u, theme::ink_muted());
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::hairline_colour()));
}

/// INS-04: the model's documents as cards, and the ways to make one.
pub fn documents(ui: &mut Ui, page: &Documents<'_>) -> Option<DocsAction> {
    let mut action = None;
    let blocked = page.needs_steps.is_some().then_some(t(NEEDS_STEPS));
    ui.painter().rect_filled(ui.available_rect_before_wrap(), 0, theme::canvas());
    egui::ScrollArea::vertical().id_salt("litor.manual.documents").auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE
            .inner_margin(egui::Margin { left: 40, right: 40, top: 40, bottom: 24 })
            .show(ui, |ui| {
                // The heading, and the three ways to start.
                egui::Sides::new().shrink_left().show(
                    ui,
                    |ui| {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = theme::space::XS;
                            ui.label(
                                RichText::new(tf("Instructions for {model}", &[("model", &page.model)]))
                                    .font(FontId::new(theme::text::TITLE, ultima_egui::family(600)))
                                    .color(theme::ink()),
                            );
                            ui.add(
                                egui::Label::new(muted(t(
                                    "Each document lays out the build steps as pages. Changing steps in BUILD never rewrites a document by itself.",
                                )))
                                .wrap(),
                            );
                        });
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        let create = ui
                            .add_enabled(
                                blocked.is_none(),
                                ultima_egui::Button::new(t("Create from steps")).primary().leading_icon(lucide::PLUS),
                            )
                            .tip(t("A cover, a parts list, then the steps, two to a page"))
                            .disabled_tip(blocked.unwrap_or_default());
                        if create.clicked() {
                            action = Some(DocsAction::Create(Template::TwoPerPage));
                        }
                        if ui
                            .add(ultima_egui::Button::new(t("New blank")).secondary())
                            .tip(t("One empty page to lay out by hand"))
                            .clicked()
                        {
                            action = Some(DocsAction::Blank);
                        }
                        let templates = ui
                            .add_enabled(blocked.is_none(), ultima_egui::Button::new(t("Templates")).ghost())
                            .tip(t("Create from steps with another layout"))
                            .disabled_tip(blocked.unwrap_or_default());
                        ultima_egui::dropdown_menu(&templates, 220.0, |ui| {
                            if let Some(template) = template_choices(ui, None) {
                                action = Some(DocsAction::Create(template));
                            }
                        });
                    },
                );
                ui.add_space(theme::space::XXL + theme::space::MD);

                if let Some(parts) = page.needs_steps
                    && let Some(asked) = needs_steps(ui, parts)
                {
                    action = Some(asked);
                    ui.add_space(theme::space::XXL);
                }

                // The cards, as many to a row as fit.
                let width = 400.0;
                let gap = theme::space::XL + theme::space::XS;
                let per_row = (((ui.available_width() + gap) / (width + gap)).floor() as usize).max(1);
                for row in page.cards.chunks(per_row) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for card in row {
                            if let Some(asked) = doc_card(ui, card, width) {
                                action = Some(asked);
                            }
                        }
                    });
                    ui.add_space(gap);
                }
            });
    });
    action
}

/// "Instructions need steps first": the model is one step.
fn needs_steps(ui: &mut Ui, parts: usize) -> Option<DocsAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(theme::raised())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin::same(theme::space::XXL as i8))
        .show(ui, |ui| {
            ui.set_width(440.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::XL;
                let (tile, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(tile, theme::radius::CARD, theme::slot());
                glyph(ui, lucide::BOOK_OPEN, Rect::from_center_size(tile.center(), vec2(16.0, 16.0)), theme::ink());
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XS;
                    ui.label(title(t("Instructions need steps first")));
                    let why = match parts {
                        0 => t("This project has no parts yet. Build it in BUILD, split it into steps, then come back.").to_owned(),
                        1 => t("This project has one step with its only part in it. Split the build in BUILD > Steps, then come back.").to_owned(),
                        n => tf(
                            "This project has one step with all {parts} in it. Split the build in BUILD > Steps, then come back.",
                            &[("parts", &crate::ui::steps::parts(n))],
                        ),
                    };
                    ui.add(egui::Label::new(muted(why)).wrap());
                    ui.add_space(theme::space::MD);
                    if ui
                        .add(ultima_egui::Button::new(t("Open Steps")).secondary().size(sm()))
                        .tip(t("BUILD, with the Steps panel open"))
                        .clicked()
                    {
                        action = Some(DocsAction::OpenSteps);
                    }
                });
            });
        });
    action
}

/// One document: its cover, its name and tag, where it came from, a line
/// when the model has moved on, Open and more.
fn doc_card(ui: &mut Ui, card: &DocCard, width: f32) -> Option<DocsAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin::same(theme::space::XL as i8))
        .show(ui, |ui| ui.vertical(|ui| {
            ui.set_width(width - 2.0 * theme::space::XL);
            ui.spacing_mut().item_spacing.y = theme::space::MD;
            // The cover, as paper: the model's name over its picture.
            let (cover, response) = ui.allocate_exact_size(vec2(ui.available_width(), 212.0), Sense::click());
            ui.painter().rect_filled(cover, theme::radius::CARD, paper::SHEET);
            let inner = cover.shrink(theme::space::XL);
            let name_galley = ui.painter().layout_no_wrap(card.model.clone(), FontId::proportional(theme::text::BODY), paper::INK);
            let picture = Rect::from_min_max(pos2(inner.left() + 22.0, inner.top() + name_galley.size().y + theme::space::XS), pos2(inner.right() - 22.0, inner.bottom()));
            match card.cover {
                Some((texture, size)) => paint_fitted(ui.painter(), texture, size, picture),
                None => {
                    ui.painter().rect_filled(picture, theme::radius::SWATCH, paper::PENDING);
                }
            }
            ui.painter().galley(inner.min, name_galley, paper::INK);
            name(&response, egui::Role::Button, &tf("Open {title}", &[("title", &card.title)]), false);
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).double_clicked() {
                action = Some(DocsAction::Open(card.id));
            }

            egui::Sides::new().shrink_left().truncate().show(
                ui,
                |ui| {
                    ui.add(egui::Label::new(title(&card.title)).truncate());
                },
                |ui| {
                    egui::Frame::NONE
                        .fill(theme::raised())
                        .corner_radius(theme::radius::ITEM)
                        .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, 2))
                        .show(ui, |ui| ui.label(muted(&card.tag)));
                },
            );
            ui.add_space(-theme::space::XS);
            ui.label(muted(&card.meta));
            if let Some(stale) = &card.stale {
                egui::Sides::new().shrink_left().show(
                    ui,
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, theme::metric::ICON_SM), Sense::hover());
                        glyph(ui, lucide::TRIANGLE_ALERT, rect, theme::warn());
                        ui.add(egui::Label::new(muted(stale)).wrap());
                    },
                    |ui| {
                        if ui
                            .add(ultima_egui::Button::new(t("Review changes")).ghost().size(sm()))
                            .tip(t("See what changed in the steps, then keep this revision or update the document"))
                            .clicked()
                        {
                            action = Some(DocsAction::Review(card.id));
                        }
                    },
                );
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if ui.add(ultima_egui::Button::new(t("Open")).secondary().size(sm())).clicked() {
                    action = Some(DocsAction::Open(card.id));
                }
                let more = ui.add(ultima_egui::IconButton::new(lucide::ELLIPSIS, t("More")).size(sm()));
                ultima_egui::dropdown_menu(&more, 180.0, |ui| {
                    if ui.add(ultima_egui::Button::new(t("Duplicate")).ghost().full_width(true)).clicked() {
                        action = Some(DocsAction::Duplicate(card.id));
                        ui.close();
                    }
                    if ui.add(ultima_egui::Button::new(t("Delete")).ghost().full_width(true)).clicked() {
                        action = Some(DocsAction::Delete(card.id));
                        ui.close();
                    }
                });
            });
        }));
    action
}

// ---------------------------------------------------------------------------
// the document bar
// ---------------------------------------------------------------------------

/// What the document is being looked at as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// The build steps, on the model.
    #[default]
    Steps,
    /// The pages, laid out.
    Pages,
    /// The pages as they will print, two at a time, with the checks.
    Preview,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Steps, Self::Pages, Self::Preview];

    pub fn label(self) -> &'static str {
        match self {
            Self::Steps => t("Steps"),
            Self::Pages => t("Pages"),
            Self::Preview => t("Preview"),
        }
    }
}

/// What the document bar shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar<'a> {
    /// "Voltron · Full build".
    pub title: &'a str,
    /// "English · 64 pages · from rev 16 · saved".
    pub meta: &'a str,
    pub mode: Mode,
    pub template: Template,
    pub preset: PagePreset,
    /// Pages: how large the page is drawn.
    pub zoom: Option<f32>,
    /// Preview: whether the trim and the safe area are drawn.
    pub guides: bool,
    /// A note the pictures need: "Pictures show the current model".
    pub note: Option<&'a str>,
}

/// What the document bar asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarAction {
    /// Back to the documents.
    Back,
    Mode(Mode),
    Template(Template),
    Preset(PagePreset),
    /// Export… was pressed.
    Export,
    /// Print guides on or off.
    Guides(bool),
}

/// Why the pictures do not keep to the revision a document was made from.
pub const CURRENT_MODEL_NOTE: &str = "Pictures show the current model";

/// The ways to cut step pages, as a menu: the three templates, Auto, and
/// rows × columns from 1 × 1 to 4 × 4 as a little grid of buttons. Closes
/// the menu on a pick.
fn template_choices(ui: &mut Ui, current: Option<Template>) -> Option<Template> {
    let mut picked = None;
    for template in Template::ALL.into_iter().chain([Template::Auto]) {
        let words = template_label(template);
        let button = ultima_egui::Button::new(&words).full_width(true);
        let button = if current == Some(template) { button.secondary() } else { button.ghost() };
        let response = ui.add(button);
        let response = if template == Template::Auto {
            response.tip(t("A grid chosen page by page: small steps share a sheet, a big one gets room"))
        } else {
            response
        };
        if response.clicked() {
            picked = Some(template);
            ui.close();
        }
    }
    ui.add_space(theme::space::XS);
    ui.label(muted(t("Rows × columns")));
    for rows in 1..=litor_build::instructions::grid::GRID_MAX {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XXS;
            for columns in 1..=litor_build::instructions::grid::GRID_MAX {
                let grid = PageGrid::new(rows, columns);
                let button = ultima_egui::Button::new(format!("{rows}×{columns}")).size(sm());
                let on = current == Some(Template::Grid(grid));
                let response = ui.add(if on { button.secondary() } else { button.ghost() });
                crate::ui::name(&response, &grid_label(grid));
                if response.clicked() {
                    picked = Some(Template::Grid(grid));
                    ui.close();
                }
            }
        });
    }
    picked
}

/// The bar over the centre: back, the document and where it came from, the
/// mode, the layout and paper while on Pages, the print guides while on
/// Preview, and Export….
pub fn doc_bar(ui: &mut Ui, bar: &Bar<'_>) -> Option<BarAction> {
    let mut action = None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::hairline_colour()));
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(theme::space::MD, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut row;
    ui.spacing_mut().item_spacing.x = theme::space::SM;
    if ui
        .add(ultima_egui::IconButton::new(lucide::ARROW_LEFT, t("All documents")).size(sm()))
        .tip(t("All documents for this project"))
        .clicked()
    {
        action = Some(BarAction::Back);
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XXS;
        ui.set_max_width(if bar.mode == Mode::Pages { 150.0 } else { 240.0 });
        ui.add(egui::Label::new(body(bar.title)).truncate());
        ui.add(egui::Label::new(muted(bar.meta)).truncate());
    });
    ui.add_space(theme::space::XL);
    let mut mode = bar.mode;
    ui.scope(|ui| {
        ui.set_width(220.0);
        theme::segmented(ui, &mut mode, &Mode::ALL, Mode::label);
    });
    if mode != bar.mode {
        action = Some(BarAction::Mode(mode));
    }
    if bar.mode == Mode::Pages {
        ui.add_space(theme::space::XS);
        let layout = select_button(ui, None, &template_label(bar.template), t("Layout template"));
        let layout = layout.tip(t("How many steps share a page, and how they sit on it"));
        ultima_egui::dropdown_menu(&layout, 220.0, |ui| {
            if let Some(template) = template_choices(ui, Some(bar.template)) {
                action = Some(BarAction::Template(template));
            }
        });
        let paper_size = select_button(ui, None, &preset_label(&bar.preset), t("Page size"));
        let paper_size = paper_size.tip(t("The paper the pages are laid out on"));
        ultima_egui::dropdown_menu(&paper_size, 200.0, |ui| {
            egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                for preset in PagePreset::menu() {
                    let preset = PagePreset { margin_mm: bar.preset.margin_mm, margins: bar.preset.margins, ..preset };
                    if ui.add(ultima_egui::Button::new(preset_label(&preset)).ghost().full_width(true)).clicked() {
                        action = Some(BarAction::Preset(preset));
                        ui.close();
                    }
                }
            });
            ui.separator();
            ui.add(egui::Label::new(muted(t("Custom sizes and margins: Page setup"))).wrap());
        });
        if let Some(zoom) = bar.zoom {
            ui.label(muted(zoom_label(zoom)));
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        if ui
            .add(ultima_egui::Button::new(t("Export…")).secondary().leading_icon(lucide::DOWNLOAD).size(sm()))
            .tip(t("PDF or PNG pages, on this Mac"))
            .clicked()
        {
            action = Some(BarAction::Export);
        }
        if bar.mode == Mode::Preview {
            let mut guides = bar.guides;
            if ui
                .add(ultima_egui::Switch::new(&mut guides, t("Print guides")))
                .tip(t("Show the trim and the safe area as dashed lines"))
                .changed()
            {
                action = Some(BarAction::Guides(guides));
            }
        }
        if let Some(note) = bar.note {
            let response = ui.label(muted(note));
            let _ = response.tip(t("The revision these pages were made from could not be rebuilt, so the pictures are of the model as it is now"));
            let (r, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, theme::metric::ICON_SM), Sense::hover());
            glyph(ui, lucide::INFO, r, theme::ink_muted());
        }
    });
    action
}

/// The quiet line over the model in Steps: what the step adds, and how the
/// steps before it are drawn.
pub fn chip(ui: &mut Ui, text: &str) {
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin::symmetric(theme::space::XL as i8, theme::space::XS as i8))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink()));
        });
}

// ---------------------------------------------------------------------------
// the step outline (INS-05, left)
// ---------------------------------------------------------------------------

/// A step in the outline.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineStep {
    pub id: StepId,
    /// Its place in the build, from 1.
    pub number: usize,
    pub name: String,
    /// How many parts it adds.
    pub adds: usize,
    /// The step open in the viewport.
    pub current: bool,
    /// Something about it wants a look: no parts, say.
    pub warn: bool,
}

/// A section in the outline.
#[derive(Debug, Clone, PartialEq)]
pub struct OutlineSection {
    pub id: SectionId,
    pub name: String,
    /// Made from a submodel.
    pub submodel: bool,
    /// The step numbers it runs over.
    pub first: usize,
    pub last: usize,
    pub open: bool,
    pub steps: Vec<OutlineStep>,
}

/// Split, Merge and New section, each with why it cannot, when it cannot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct OutlineFooter {
    pub split: Option<&'static str>,
    pub merge: Option<&'static str>,
    pub new_section: Option<&'static str>,
}

/// What the outline asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutlineAction {
    Select(StepId),
    /// Fold a section away, or open it.
    Toggle(SectionId),
    /// A step dragged to another place in the build order (an index).
    Move { step: StepId, to: usize },
    Split,
    Merge,
    NewSection,
}

/// What a dragged outline row carries.
#[derive(Debug, Clone, Copy)]
struct DraggedRow {
    id: StepId,
    from: usize,
}

/// A dock's title row: the title at the left, icon actions at the right.
pub fn dock_title(ui: &mut Ui, text: &str, actions: impl FnOnce(&mut Ui)) {
    ui.add_space(theme::space::XL);
    crate::ui::parts::padded(ui, |ui| {
        egui::Sides::new().shrink_left().truncate().show(
            ui,
            |ui| {
                ui.add(egui::Label::new(title(text)).truncate());
            },
            |ui| {
                ui.spacing_mut().item_spacing.x = theme::space::XXS;
                actions(ui);
            },
        );
    });
    ui.add_space(theme::space::MD);
}

/// INS-05's left dock: sections, each with its steps; a footer of Split,
/// Merge and New section. A step is dragged by its grip to reorder.
pub fn outline(ui: &mut Ui, sections: &[OutlineSection], footer: &OutlineFooter) -> Option<OutlineAction> {
    let mut action = None;
    dock_title(ui, t("Step outline"), |ui| {
        if ui
            .add_enabled(
                footer.new_section.is_none(),
                ultima_egui::IconButton::new(lucide::PLUS, t("New section at this step")).size(sm()),
            )
            .tip(t("Start a new section at the current step"))
            .disabled_tip(footer.new_section.unwrap_or_default())
            .clicked()
        {
            action = Some(OutlineAction::NewSection);
        }
    });

    let full = ui.available_rect_before_wrap();
    let footer_rect = Rect::from_min_max(pos2(full.left(), (full.bottom() - OUTLINE_FOOTER).max(full.top())), full.max);
    let list_rect = Rect::from_min_max(full.min, pos2(full.right(), footer_rect.top()));

    let mut list = ui.new_child(egui::UiBuilder::new().id_salt("litor.manual.outline").max_rect(list_rect));
    let dragging = egui::DragAndDrop::payload::<DraggedRow>(list.ctx());
    egui::ScrollArea::vertical().id_salt("litor.manual.outline.list").auto_shrink([false, false]).show(&mut list, |ui| {
        crate::ui::parts::padded(ui, |ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            for section in sections {
                if section_row(ui, section).clicked() {
                    action = Some(OutlineAction::Toggle(section.id));
                }
                if !section.open {
                    continue;
                }
                for step in &section.steps {
                    let row = step_row(ui, step);
                    if row.clicked() {
                        action = Some(OutlineAction::Select(step.id));
                    }
                    row.dnd_set_drag_payload(DraggedRow { id: step.id, from: step.number - 1 });
                    if let Some(held) = &dragging
                        && held.id != step.id
                        && let Some(pointer) = ui.ctx().pointer_interact_pos()
                        && row.contains_pointer()
                    {
                        let after = pointer.y > row.rect.center().y;
                        let y = if after { row.rect.bottom() + 1.0 } else { row.rect.top() - 1.0 };
                        ui.painter().hline(row.rect.x_range(), y, Stroke::new(2.0, theme::accent()));
                        if let Some(dropped) = row.dnd_release_payload::<DraggedRow>() {
                            let to = crate::ui::steps::drop_index(dropped.from, step.number - 1, after);
                            if to != dropped.from {
                                action = Some(OutlineAction::Move { step: dropped.id, to });
                            }
                        }
                    }
                }
            }
        });
    });

    let mut foot = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("litor.manual.outline.footer")
            .max_rect(footer_rect)
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    foot.painter().hline(footer_rect.x_range(), footer_rect.top() + 0.5, Stroke::new(1.0, theme::hairline_colour()));
    foot.add_space(theme::space::XL);
    foot.spacing_mut().item_spacing.x = theme::space::XS;
    for (label, blocked, tip, asked) in [
        (t("Split"), footer.split, t("Move the upper half of this step's parts to a new step after it"), OutlineAction::Split),
        (t("Merge"), footer.merge, t("Bring the next step's parts into this one"), OutlineAction::Merge),
        (t("New section"), footer.new_section, t("Start a new section at this step"), OutlineAction::NewSection),
    ] {
        if foot
            .add_enabled(blocked.is_none(), ultima_egui::Button::new(label).ghost().size(sm()))
            .tip(tip)
            .disabled_tip(blocked.unwrap_or_default())
            .clicked()
        {
            action = Some(asked);
        }
    }
    ui.advance_cursor_after_rect(full);
    action
}

/// A section's row: chevron, mark, name, and the steps it runs over.
fn section_row(ui: &mut Ui, section: &OutlineSection) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::ROW), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, theme::radius::ITEM, theme::hover());
    }
    let ink = theme::ink();
    let icon = theme::metric::ICON_SM;
    let mut x = rect.left() + theme::space::XS;
    let chevron = Rect::from_min_size(pos2(x, rect.center().y - icon / 2.0), vec2(icon, icon));
    glyph(ui, if section.open { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT }, chevron, theme::ink_muted());
    x = chevron.right() + theme::space::SM;
    let mark = Rect::from_min_size(pos2(x, rect.center().y - icon / 2.0), vec2(icon, icon));
    glyph(ui, if section.submodel { lucide::COMPONENT } else { lucide::LAYERS }, mark, ink);
    x = mark.right() + theme::space::SM;
    let steps = range(section.first, section.last);
    let right = ui.painter().layout_no_wrap(steps.clone(), FontId::proportional(theme::text::LABEL), theme::ink_muted());
    let right_x = rect.right() - theme::space::SM - right.size().x;
    ui.painter().galley(pos2(right_x, rect.center().y - right.size().y / 2.0), right, theme::ink_muted());
    let label = if section.submodel { tf("{name} · submodel", &[("name", &section.name)]) } else { section.name.clone() };
    let galley = theme::fitted(ui, &label, (right_x - theme::space::SM - x).max(0.0), ink);
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    name(&response, egui::Role::Button, &tf("{label} · steps {steps}", &[("label", &label), ("steps", &steps)]), section.open);
    response
}

/// A step's row: grip, number and name, and what it adds.
fn step_row(ui: &mut Ui, step: &OutlineStep) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::ROW), Sense::click_and_drag());
    let fill = match (step.current, response.hovered()) {
        (true, true) => Some(theme::pressed()),
        (true, false) => Some(theme::selected()),
        (false, true) => Some(theme::hover()),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::ITEM, fill);
    }
    let icon = theme::metric::ICON_SM;
    let grip = Rect::from_min_size(pos2(rect.left() + theme::space::XL + theme::space::XS, rect.center().y - icon / 2.0), vec2(icon, icon));
    glyph(ui, lucide::GRIP_VERTICAL, grip, theme::ink_muted());
    let x = grip.right() + theme::space::SM;
    let ink = if step.current || response.hovered() { theme::ink() } else { theme::ink_muted() };

    let adds = format!("+{}", step.adds);
    let adds_galley = ui.painter().layout_no_wrap(adds.clone(), FontId::proportional(theme::text::LABEL), theme::ink_muted());
    let mut right = rect.right() - theme::space::SM - adds_galley.size().x;
    ui.painter().galley(pos2(right, rect.center().y - adds_galley.size().y / 2.0), adds_galley, theme::ink_muted());
    if step.warn {
        let warn = Rect::from_min_size(pos2(right - theme::space::XS - icon, rect.center().y - icon / 2.0), vec2(icon, icon));
        glyph(ui, lucide::TRIANGLE_ALERT, warn, theme::warn());
        right = warn.left();
    }
    let label = match crate::ui::steps::own_name(step.number, &step.name) {
        Some(name) => format!("{} {name}", step.number),
        None => format!("{}", step.number),
    };
    let galley = theme::fitted(ui, &label, (right - theme::space::SM - x).max(0.0), ink);
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::ITEM);
    }
    name(&response, egui::Role::Tab, &format!("{} · {adds}", step_title(step.number, &step.name)), step.current);
    if response.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    }
    response
}

// ---------------------------------------------------------------------------
// the step's properties (INS-05, right)
// ---------------------------------------------------------------------------

/// A part a step adds, as a tile: its picture and how many.
#[derive(Debug, Clone, PartialEq)]
pub struct PartTile {
    pub picture: Option<egui::TextureId>,
    pub count: usize,
    /// Its name, for the tooltip.
    pub name: String,
}

/// The current step, as the right dock shows it in Steps.
pub struct StepProps<'a> {
    pub number: usize,
    pub name: &'a str,
    /// The section it is in.
    pub section: &'a str,
    pub adds: usize,
    pub parts: &'a [PartTile],
    /// The step has a saved view.
    pub view_saved: bool,
    pub dim_earlier: bool,
    pub highlight_new: bool,
    /// Its new parts lifted out, when the step has a block on a page.
    pub lift: Option<LiftProps>,
    /// The note box's own text.
    pub note: &'a mut String,
}

/// A step's new parts lifted out, as the properties show it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LiftProps {
    /// The step's picture lifts them.
    pub on: bool,
    /// Every part the step adds, in id order, while it does.
    pub parts: Vec<LiftRow>,
}

/// One new part's lift: what the automatic lift made of it and the
/// builder's word on it.
#[derive(Debug, Clone, PartialEq)]
pub struct LiftRow {
    /// "Plate 1 x 3".
    pub name: String,
    /// Lifted at all; off, it is drawn where it goes.
    pub lifted: bool,
    /// Lifted the other way along its axis.
    pub flipped: bool,
    /// How far, in LDU: the builder's or the automatic one.
    pub distance: f32,
    pub own_distance: bool,
    /// Which way it is lifted, in words.
    pub way: &'static str,
    /// No connector holds it to what is built: lifted straight up for want
    /// of anything better.
    pub loose: bool,
}

/// What the lift controls asked for. A part is named by its row.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LiftAction {
    /// The step's picture lifts its new parts, or not.
    Lift(bool),
    PartLifted(usize, bool),
    PartFlipped(usize, bool),
    /// Its own distance, or with `None` the automatic one again.
    PartDistance(usize, Option<f32>),
}

/// The most parts listed one by one; a step adding more is still lifted,
/// and the rest are said in a line.
const LIFT_ROWS: usize = 24;

/// A way, in the words a part list uses: up, down or sideways.
pub fn lift_way(way: [f32; 3]) -> &'static str {
    if way[1] > 0.7 {
        t("Up")
    } else if way[1] < -0.7 {
        t("Down")
    } else {
        t("Sideways")
    }
}

/// The lift switch and, while it is on, each new part's own controls.
fn lift_section(ui: &mut Ui, props: &LiftProps) -> Option<LiftAction> {
    use crate::ui::inspector::group_label;
    let mut action = None;
    group_label(ui, t("Lift out"));
    let mut on = props.on;
    if ui
        .add(ultima_egui::Switch::new(&mut on, t("Show new parts lifted out")))
        .tip(t("Draw what this step adds a little off the model, the way it goes on, with an arrow into its place"))
        .changed()
    {
        action = Some(LiftAction::Lift(on));
    }
    if !props.on || props.parts.is_empty() {
        return action;
    }
    ui.add(egui::Label::new(muted(t("The way and distance come from each part's connections. Change a part only where it reads wrong."))).wrap());
    for (i, row) in props.parts.iter().take(LIFT_ROWS).enumerate() {
        ui.push_id(("litor.manual.lift", i), |ui| {
            ui.add_space(theme::space::XS);
            ui.add(egui::Label::new(body(&row.name)).truncate());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                let mut lifted = row.lifted;
                if crate::ui::kit::checkbox(ui, &mut lifted, t("Lift")).changed() {
                    action = Some(LiftAction::PartLifted(i, lifted));
                }
                if !row.lifted {
                    ui.label(muted(t("Drawn in place")));
                    return;
                }
                let mut flipped = row.flipped;
                if crate::ui::kit::checkbox(ui, &mut flipped, t("Flip")).tip(t("Lift it the other way along its axis")).changed() {
                    action = Some(LiftAction::PartFlipped(i, flipped));
                }
                let mut d = row.distance;
                if ui
                    .add(crate::ui::kit::DragValue::new(&mut d).range(8.0..=240.0).suffix(" LDU").max_decimals(0))
                    .tip(t("How far it is lifted; 24 LDU is a brick's height"))
                    .changed()
                {
                    action = Some(LiftAction::PartDistance(i, Some(d)));
                }
                if row.own_distance {
                    if ui.add(ultima_egui::Button::new(t("Auto")).ghost().size(sm())).tip(t("Back to the distance worked out from its size")).clicked() {
                        action = Some(LiftAction::PartDistance(i, None));
                    }
                } else {
                    let way = if row.loose { tf("{way} · not held", &[("way", &row.way)]) } else { row.way.to_owned() };
                    let label = ui.label(muted(way));
                    if row.loose {
                        label.tip(t("No connector joins it to what is built, so it is lifted straight up"));
                    }
                }
            });
        });
    }
    if props.parts.len() > LIFT_ROWS {
        ui.label(muted(tf("and {n} more parts", &[("n", &(props.parts.len() - LIFT_ROWS))])));
    }
    action
}

/// What the step's properties asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StepPropsAction {
    /// Go to this step in BUILD.
    EditInBuild,
    /// The camera as it is now becomes the step's view.
    SaveView,
    /// Forget the step's view: pictures frame the model themselves.
    ClearView,
    DimEarlier(bool),
    HighlightNew(bool),
    Lift(LiftAction),
    /// The note box was left.
    Note,
}

/// INS-05's right dock: the step, the parts it adds, how it is looked at,
/// and its note.
pub fn step_props(ui: &mut Ui, props: StepProps<'_>) -> Option<StepPropsAction> {
    use crate::ui::inspector::group_label;
    let mut action = None;
    ui.add_space(theme::space::XL);
    crate::ui::parts::padded(ui, |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XS;
        ui.add(egui::Label::new(title(step_title(props.number, props.name))).truncate());
        ui.label(muted(tf("{section} section · +{parts}", &[("section", &props.section), ("parts", &crate::ui::steps::parts(props.adds))])));

        group_label(ui, "");
        egui::Sides::new().show(
            ui,
            |ui| {
                ui.label(muted(tf("New parts · {n}", &[("n", &props.adds)])));
            },
            |ui| {
                if ui
                    .add(ultima_egui::Button::new(t("Edit in BUILD")).ghost().size(sm()))
                    .tip(t("Change which parts this step adds, in BUILD"))
                    .clicked()
                {
                    action = Some(StepPropsAction::EditInBuild);
                }
            },
        );
        if props.parts.is_empty() {
            crate::ui::empty_note(ui, t("This step adds nothing yet."));
        } else {
            part_tiles(ui, &props.parts[..props.parts.len().min(TILES)]);
            if props.parts.len() > TILES {
                ui.label(muted(tf("and {n} more kinds", &[("n", &(props.parts.len() - TILES))])));
            }
        }

        group_label(ui, t("View"));
        labelled(ui, t("Camera"), |ui| {
            let text = if props.view_saved { t("Step view · saved") } else { t("Framed to fit") };
            let camera = select_button(ui, Some(lucide::VIDEO), text, t("Camera"));
            ultima_egui::dropdown_menu(&camera, 220.0, |ui| {
                let label = if props.view_saved { t("Save this view again") } else { t("Save this view") };
                if ui
                    .add(ultima_egui::Button::new(label).ghost().full_width(true))
                    .tip(t("The step's picture is taken from where the viewport looks now"))
                    .clicked()
                {
                    action = Some(StepPropsAction::SaveView);
                    ui.close();
                }
                if ui
                    .add_enabled(props.view_saved, ultima_egui::Button::new(t("Frame to fit")).ghost().full_width(true))
                    .tip(t("Forget the saved view; the picture frames the model by itself"))
                    .disabled_tip(t("Already framed to fit"))
                    .clicked()
                {
                    action = Some(StepPropsAction::ClearView);
                    ui.close();
                }
            });
        });
        labelled(ui, t("Background"), |ui| {
            let text = if props.dim_earlier { t("Earlier steps dimmed") } else { t("Earlier steps as built") };
            let background = select_button(ui, None, text, t("Background"));
            let background = background.tip(t("Dimmed here, lightened in the pictures on every page"));
            ultima_egui::dropdown_menu(&background, 220.0, |ui| {
                for (label, dim) in [(t("Earlier steps dimmed"), true), (t("Earlier steps as built"), false)] {
                    if ui.add(ultima_egui::Button::new(label).ghost().full_width(true)).clicked() {
                        action = Some(StepPropsAction::DimEarlier(dim));
                        ui.close();
                    }
                }
            });
        });

        group_label(ui, t("Show"));
        let mut highlight = props.highlight_new;
        if ui
            .add(ultima_egui::Switch::new(&mut highlight, t("Highlight new parts")))
            .tip(t("Mark what this step adds, here and with an edge in the pictures on every page"))
            .changed()
        {
            action = Some(StepPropsAction::HighlightNew(highlight));
        }

        if let Some(lift) = &props.lift
            && let Some(a) = lift_section(ui, lift)
        {
            action = Some(StepPropsAction::Lift(a));
        }

        group_label(ui, t("Note"));
        if ui
            .add(ultima_egui::TextArea::new(props.note).hint(t("What the builder should know at this step")).rows(3))
            .lost_focus()
        {
            action = Some(StepPropsAction::Note);
        }
    });
    action
}

/// A row with its label in a column at the left, wide enough for
/// "Background".
fn labelled<R>(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui) -> R) -> R {
    ui.horizontal(|ui| {
        let (rect, _) = ui.allocate_exact_size(vec2(76.0, theme::metric::ROW), Sense::hover());
        ui.painter().text(
            pos2(rect.left(), rect.center().y),
            Align2::LEFT_CENTER,
            label,
            FontId::proportional(theme::text::LABEL),
            theme::ink_muted(),
        );
        add(ui)
    })
    .inner
}

/// Parts as tiles, as many to a row as fit: the picture on a dark tile and
/// "Nx" under it.
fn part_tiles(ui: &mut Ui, parts: &[PartTile]) {
    let tile = 36.0;
    let gap = theme::space::SM;
    let per_row = (((ui.available_width() + gap) / (tile + gap)).floor() as usize).max(1);
    for row in parts.chunks(per_row) {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = gap;
            for part in row {
                let (rect, response) = ui.allocate_exact_size(vec2(tile, tile + 16.0), Sense::hover());
                let square = Rect::from_min_size(rect.min, vec2(tile, tile));
                ui.painter().rect_filled(square, theme::radius::ITEM, theme::raised());
                if let Some(texture) = part.picture {
                    paint_fitted(ui.painter(), texture, vec2(1.0, 1.0), square.shrink(2.0));
                }
                ui.painter().text(
                    pos2(square.center().x, square.bottom() + 2.0),
                    Align2::CENTER_TOP,
                    format!("{}x", part.count),
                    FontId::proportional(theme::text::LABEL),
                    theme::ink_muted(),
                );
                name(&response, egui::Role::Image, &format!("{} × {}", part.count, part.name), false);
                let _ = response.tip(format!("{} × {}", part.count, part.name));
            }
        });
    }
}

// ---------------------------------------------------------------------------
// a page, drawn
// ---------------------------------------------------------------------------

/// A step block's parts box, or a parts list: a tile a part.
pub type Callout = Vec<Tile>;

/// One part in a parts box or a parts list: its picture, how many, and the
/// length circled by it when it is an axle, a beam, a bar or a hose
/// (`litor_parts::length`) and the document prints lengths.
#[derive(Debug, Clone, PartialEq)]
pub struct Tile {
    pub picture: Option<egui::TextureId>,
    pub count: usize,
    /// "5", "5.5".
    pub length: Option<String>,
}

impl Tile {
    /// A tile with no length.
    pub fn new(picture: Option<egui::TextureId>, count: usize) -> Self {
        Self { picture, count, length: None }
    }

    pub fn with_length(self, length: impl Into<String>) -> Self {
        Self { length: Some(length.into()), ..self }
    }
}

/// One step inside a sub-build's frame.
#[derive(Debug, Clone, PartialEq)]
pub struct SubStep {
    /// Its number in the frame, from 1.
    pub number: usize,
    pub parts: Callout,
    pub picture: Picture,
}

/// A picture on a page: drawn, or still to come.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Picture {
    Ready(egui::TextureId, egui::Vec2),
    Pending,
}

/// What a block shows, resolved against the model.
#[derive(Debug, Clone, PartialEq)]
pub enum BlockWhat {
    Step {
        /// Its place in the build.
        number: usize,
        style: BlockStyle,
        parts: Callout,
        picture: Picture,
        /// Its new parts lifted out: an arrow from each group to its place,
        /// in the picture's own 0..1, x right and y down.
        arrows: Vec<[[f32; 2]; 2]>,
    },
    Text { text: String, pt: f32 },
    /// Words in a tinted box.
    Callout { text: String, pt: f32 },
    PartsList { parts: Callout },
    /// An assembly built once and placed `times` times: its steps in a
    /// frame, each with one copy's parts and picture.
    SubBuild { times: usize, steps: Vec<SubStep> },
    Image { picture: Picture },
    Arrow { from: [f32; 2], to: [f32; 2], curve: ArrowCurve, weight_pt: f32, ends: ArrowEnds },
    /// A plain box.
    Shape,
    /// A ruler at actual size, `studs` long.
    Ruler { studs: u8 },
    /// "Turn the model": a round arrow, `weight_pt` thick.
    Turn { clockwise: bool, weight_pt: f32 },
    /// A picture from a file; `aspect` (width over height) while it keeps
    /// its shape, which a resize on the page then keeps too.
    ImageFile { picture: Picture, aspect: Option<f32> },
    /// A step the model no longer has.
    Missing,
    /// An image whose file the project did not carry.
    NoImage,
}

impl BlockWhat {
    /// What a screen reader and a test call it: "Step 8 block", "Text · Hello".
    pub fn name(&self, index: usize) -> String {
        match self {
            Self::Step { number, .. } => tf("Step {number} block", &[("number", number)]),
            Self::Text { text, .. } => tf("Text · {text}", &[("text", text)]),
            Self::Callout { text, .. } => tf("Callout · {text}", &[("text", text)]),
            Self::PartsList { .. } => t("Parts list").into(),
            Self::SubBuild { times, .. } => tf("Sub-build ×{n}", &[("n", times)]),
            Self::Image { .. } => t("Picture").into(),
            Self::Arrow { .. } => tf("Arrow {n}", &[("n", &(index + 1))]),
            Self::Shape => tf("Box {n}", &[("n", &(index + 1))]),
            Self::Ruler { studs } => tf("Ruler {n} · {studs} studs", &[("n", &(index + 1)), ("studs", studs)]),
            Self::Turn { clockwise: true, .. } => tf("Turn sign {n} · clockwise", &[("n", &(index + 1))]),
            Self::Turn { clockwise: false, .. } => tf("Turn sign {n} · anticlockwise", &[("n", &(index + 1))]),
            Self::ImageFile { .. } => tf("Image file {n}", &[("n", &(index + 1))]),
            Self::Missing => tf("Block {n} · step gone", &[("n", &(index + 1))]),
            Self::NoImage => tf("Block {n} · image missing", &[("n", &(index + 1))]),
        }
    }

    /// Whether its words can be edited on the page.
    pub fn has_words(&self) -> bool {
        matches!(self, Self::Text { .. } | Self::Callout { .. })
    }
}

/// One block on a page.
#[derive(Debug, Clone, PartialEq)]
pub struct BlockView {
    pub id: BlockId,
    pub rect: RectMm,
    pub what: BlockWhat,
}

/// A page, resolved: its paper, its number and its blocks.
#[derive(Debug, Clone, PartialEq)]
pub struct SheetView {
    pub size_mm: (f32, f32),
    pub number: usize,
    pub blocks: Vec<BlockView>,
    /// The paper inside the margins.
    pub safe: RectMm,
    /// How text, arrows and boxes are drawn.
    pub styles: DocStyles,
    /// The language words printed on the page are in: the document's, not
    /// the interface's.
    pub lang: Lang,
    /// The colour of the paper, when it is not white.
    pub background: Option<[u8; 3]>,
    /// The grid, in millimetres, blocks snap to as well as to the margins.
    pub grid_mm: Option<f32>,
}

impl SheetView {
    /// A sheet of this size with the default margins and styles, nothing on it.
    pub fn blank(size_mm: (f32, f32), number: usize) -> Self {
        let m = 12.0;
        Self {
            size_mm,
            number,
            blocks: Vec::new(),
            safe: RectMm::new(m, m, size_mm.0 - 2.0 * m, size_mm.1 - 2.0 * m),
            styles: DocStyles::default(),
            lang: crate::i18n::current(),
            background: None,
            grid_mm: None,
        }
    }
}

// The geometry is `litor_build`'s, so the checks measure what is painted.
pub use litor_build::instructions::layout::{PT_MM, StepLayout, step_layout};
use litor_build::instructions::layout::{self as geometry, COUNT_MM, NOTE_PAD_MM, PAD_MM, PART_MM, SUB_NUMBER_MM};

/// Where a sheet of this size sits in an area: as large as fits with a
/// margin round it, centred.
pub fn sheet_rect(area: Rect, size_mm: (f32, f32), margin: f32) -> Rect {
    let (w, h) = (size_mm.0.max(1.0), size_mm.1.max(1.0));
    let scale = ((area.width() - 2.0 * margin) / w).min((area.height() - 2.0 * margin) / h).max(0.01);
    Rect::from_center_size(area.center(), vec2(w * scale, h * scale))
}

/// Words laid out in a box, wrapping at its width.
fn paint_words(painter: &egui::Painter, area: Rect, text: &str, size: f32, colour: Color32, detail: bool) {
    if detail {
        let galley = painter.layout(text.to_owned(), FontId::proportional(size.max(1.0)), colour, area.width().max(size));
        painter.galley(area.left_top(), galley, colour);
    } else {
        let w = (text.len() as f32 * size * 0.5).min(area.width());
        painter.rect_filled(Rect::from_min_size(area.min, vec2(w, size * 0.7)), 1.0, paper::INK_MUTED);
    }
}

/// The points of an arrow's line, from tail to head: two for a straight
/// one, a bow sampled finely for a curved one.
pub fn arrow_points(from: Pos2, to: Pos2, curve: ArrowCurve) -> Vec<Pos2> {
    match curve {
        ArrowCurve::Straight => vec![from, to],
        ArrowCurve::Curved => {
            let c = litor_build::instructions::objects::arrow_bend([from.x, from.y], [to.x, to.y]);
            let c = pos2(c[0], c[1]);
            (0..=24)
                .map(|i| {
                    let t = i as f32 / 24.0;
                    let u = 1.0 - t;
                    pos2(u * u * from.x + 2.0 * u * t * c.x + t * t * to.x, u * u * from.y + 2.0 * u * t * c.y + t * t * to.y)
                })
                .collect()
        }
    }
}

/// An arrow: its line and its heads, `width` pixels wide.
pub fn paint_arrow(painter: &egui::Painter, from: Pos2, to: Pos2, curve: ArrowCurve, width: f32, ends: ArrowEnds, colour: Color32) {
    let points = arrow_points(from, to, curve);
    let head = (width * 4.5).max(width + 5.0);
    let mut line = points.clone();
    // The line stops under each head, so its end does not poke through the tip.
    let pull = |tip: Pos2, before: Pos2| tip + (before - tip).normalized() * head * 0.7;
    let heads: Vec<(Pos2, Pos2)> = match ends {
        ArrowEnds::Plain => Vec::new(),
        ArrowEnds::End => vec![(points[points.len() - 1], points[points.len() - 2])],
        ArrowEnds::Both => vec![(points[points.len() - 1], points[points.len() - 2]), (points[0], points[1])],
    };
    if (to - from).length() > head * 1.5 {
        for (tip, before) in &heads {
            if *tip == points[points.len() - 1] {
                let n = line.len();
                line[n - 1] = pull(*tip, *before);
            } else {
                line[0] = pull(*tip, *before);
            }
        }
    }
    painter.add(egui::Shape::line(line, Stroke::new(width, colour)));
    for (tip, before) in heads {
        let dir = (tip - before).normalized();
        if !dir.x.is_finite() {
            continue;
        }
        let side = vec2(-dir.y, dir.x) * head * 0.42;
        let base = tip - dir * head;
        painter.add(egui::Shape::convex_polygon(vec![tip, base + side, base - side], colour, Stroke::NONE));
    }
}

/// The line of a turn sign's round arrow in a square: most of a flat ring,
/// as a turntable is seen from a little above, running round the back and
/// ending at the front where its head goes. Clockwise as seen from above,
/// the front of the model goes to the left, and so does the head.
pub fn turn_points(rect: Rect, clockwise: bool) -> Vec<Pos2> {
    let side = rect.width().min(rect.height());
    let c = rect.center();
    let (rx, ry) = (side * 0.36, side * 0.19);
    // Screen angles, y down: the front of the ring is 0..180 degrees.
    let end = 150f32.to_radians();
    let sweep = 290f32.to_radians();
    (0..=40)
        .map(|i| {
            let a = end - sweep * (1.0 - i as f32 / 40.0);
            let x = rx * a.cos();
            pos2(if clockwise { c.x + x } else { c.x - x }, c.y + ry * a.sin())
        })
        .collect()
}

/// A turn sign: a white disc with a light edge, so it reads over a
/// picture, and the round arrow on it in vector strokes `width` thick.
pub fn paint_turn(painter: &egui::Painter, rect: Rect, clockwise: bool, width: f32, ink: Color32) {
    let side = rect.width().min(rect.height());
    painter.circle(rect.center(), side / 2.0, paper::SHEET, Stroke::new((width * 0.5).max(1.0), paper::CALLOUT_EDGE));
    let mut line = turn_points(rect, clockwise);
    let n = line.len();
    let tip = line[n - 1];
    let dir = (tip - line[n - 4]).normalized();
    if !dir.x.is_finite() {
        return;
    }
    let head = (width * 3.5).max(side * 0.2);
    line[n - 1] = tip - dir * head * 0.6;
    painter.add(egui::Shape::line(line, Stroke::new(width, ink)));
    let base = tip - dir * head;
    let wing = vec2(-dir.y, dir.x) * head * 0.45;
    painter.add(egui::Shape::convex_polygon(vec![tip, base + wing, base - wing], ink, Stroke::NONE));
    // The axis it turns about, short, through the middle of the ring.
    let axis = vec2(0.0, side * 0.16);
    painter.line_segment([rect.center() - axis, rect.center() + axis], Stroke::new((width * 0.6).max(1.0), ink));
}

/// A sheet painted into `rect`. `detail` off draws only the shapes — for a
/// thumbnail, where words would be specks.
pub fn paint_sheet(painter: &egui::Painter, rect: Rect, sheet: &SheetView, detail: bool) {
    let scale = rect.width() / sheet.size_mm.0.max(1.0);
    let at = |x: f32, y: f32| pos2(rect.left() + x * scale, rect.top() + y * scale);
    let to_screen = |r: RectMm| Rect::from_min_size(at(r.x, r.y), vec2(r.w * scale, r.h * scale));
    let box_px = (sheet.styles.box_pt * PT_MM * scale).max(1.0);
    painter.rect_filled(rect, 2.0, sheet.background.map_or(paper::SHEET, paper::tint));
    for block in &sheet.blocks {
        let area = to_screen(block.rect);
        match &block.what {
            BlockWhat::Step { number, style, parts, picture, arrows } => {
                let layout = step_layout(block.rect, style, *number, parts.len());
                paint_step(painter, &to_screen, &layout, *number, parts, *picture, scale, detail);
                if let Picture::Ready(_, size) = picture {
                    let shown = fitted_rect(*size, to_screen(layout.picture));
                    let width = (sheet.styles.arrow_pt * PT_MM * scale).max(1.0);
                    paint_lift_arrows(painter, shown, arrows, width);
                }
            }
            BlockWhat::SubBuild { times, steps } => {
                let frame = geometry::sub_build_layout(block.rect, steps.len());
                painter.rect(area, 2.0 * scale.min(2.0), paper::SUB_BUILD, Stroke::new(box_px, paper::SUB_BUILD_EDGE), StrokeKind::Inside);
                for (step, panel) in steps.iter().zip(&frame.panels) {
                    let style = BlockStyle::default();
                    let layout = geometry::step_layout_sized(*panel, &style, step.number, step.parts.len(), SUB_NUMBER_MM);
                    paint_step(painter, &to_screen, &layout, step.number, &step.parts, step.picture, scale, detail);
                }
                let r = to_screen(frame.times);
                if detail {
                    let label = geometry::times_label(*times);
                    painter.text(r.right_bottom(), Align2::RIGHT_BOTTOM, label, FontId::proportional(r.height() * 1.1), paper::INK);
                } else {
                    painter.rect_filled(Rect::from_min_max(pos2(r.right() - r.height() * 1.6, r.top()), r.right_bottom()).shrink(r.height() * 0.15), 1.0, paper::INK);
                }
            }
            BlockWhat::Text { text, pt } => paint_words(painter, area, text, pt * PT_MM * scale, paper::INK, detail),
            BlockWhat::Callout { text, pt } => {
                let (fill, edge) = match sheet.styles.note {
                    NoteTint::Note => (paper::NOTE, paper::NOTE_EDGE),
                    NoteTint::Grey => (paper::CALLOUT, paper::CALLOUT_EDGE),
                };
                painter.rect(area, 1.5 * scale.min(2.0), fill, Stroke::new(box_px, edge), StrokeKind::Inside);
                paint_words(painter, area.shrink(NOTE_PAD_MM * scale), text, pt * PT_MM * scale, paper::INK, detail);
            }
            BlockWhat::PartsList { parts } => {
                let (columns, rows) = geometry::parts_grid(block.rect);
                let shown = &parts[..parts.len().min(columns * rows)];
                paint_parts_grid(painter, area, shown, columns, scale, PAD_MM * 2.0, detail);
            }
            BlockWhat::Image { picture } => paint_picture(painter, area, *picture),
            BlockWhat::Arrow { from, to, curve, weight_pt, ends } => {
                let width = (weight_pt * PT_MM * scale).max(1.0);
                paint_arrow(painter, at(from[0], from[1]), at(to[0], to[1]), *curve, width, *ends, paper::INK);
            }
            BlockWhat::Shape => {
                painter.rect_stroke(area, 1.0, Stroke::new(box_px, paper::INK), StrokeKind::Inside);
            }
            BlockWhat::Ruler { studs } => paint_ruler(painter, &at, &geometry::ruler(block.rect, *studs), scale, detail),
            BlockWhat::Turn { clockwise, weight_pt } => {
                paint_turn(painter, area, *clockwise, (weight_pt * PT_MM * scale).max(1.0), paper::TURN);
            }
            BlockWhat::ImageFile { picture, aspect } => match (picture, aspect) {
                (Picture::Ready(texture, size), Some(_)) => paint_fitted(painter, *texture, *size, area),
                (Picture::Ready(texture, _), None) => {
                    painter.image(*texture, area, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
                }
                (Picture::Pending, _) => {
                    painter.rect_filled(area, 2.0, paper::PENDING);
                }
            },
            BlockWhat::Missing => {
                painter.rect_stroke(area, 2.0, Stroke::new(1.0, paper::CALLOUT_EDGE), StrokeKind::Inside);
                if detail {
                    painter.text(area.center(), Align2::CENTER_CENTER, t_in(sheet.lang, "This step is no longer in the model"), FontId::proportional(theme::text::LABEL), paper::INK_MUTED);
                }
            }
            BlockWhat::NoImage => {
                painter.rect(area, 2.0, paper::PENDING, Stroke::new(1.0, paper::CALLOUT_EDGE), StrokeKind::Inside);
                if detail {
                    painter.text(area.center(), Align2::CENTER_CENTER, t_in(sheet.lang, "Image missing"), FontId::proportional(theme::text::LABEL), paper::INK_MUTED);
                }
            }
        }
    }
    if detail {
        painter.text(
            at(sheet.size_mm.0 - 10.0, sheet.size_mm.1 - 6.0),
            Align2::RIGHT_CENTER,
            sheet.number.to_string(),
            FontId::proportional((3.2 * scale).max(8.0)),
            paper::INK_MUTED,
        );
    }
}

/// The credit line at the foot of a page, opposite the page number.
pub fn paint_credit(painter: &egui::Painter, rect: Rect, size_mm: (f32, f32), text: &str) {
    if text.trim().is_empty() {
        return;
    }
    let scale = rect.width() / size_mm.0.max(1.0);
    painter.text(
        pos2(rect.left() + 10.0 * scale, rect.top() + (size_mm.1 - 6.0) * scale),
        Align2::LEFT_CENTER,
        text.trim(),
        FontId::proportional((2.6 * scale).max(7.0)),
        paper::INK_MUTED,
    );
}

/// The grid blocks snap to, as faint lines from the margins' corner; nothing
/// when there is none, or when it would be a mist.
pub fn paint_grid(painter: &egui::Painter, rect: Rect, sheet: &SheetView, scale: f32) {
    let Some(step) = sheet.grid_mm.filter(|s| s.is_finite() && *s > 0.0) else { return };
    if step * scale < 5.0 {
        return;
    }
    let stroke = Stroke::new(0.5, paper::GUIDE.gamma_multiply(0.35));
    let mut x = sheet.safe.x;
    while x <= sheet.size_mm.0 {
        painter.vline(rect.left() + x * scale, rect.y_range(), stroke);
        x += step;
    }
    let mut y = sheet.safe.y;
    while y <= sheet.size_mm.1 {
        painter.hline(rect.x_range(), rect.top() + y * scale, stroke);
        y += step;
    }
}

/// Print guides: the trim and the safe area as dashed outlines.
pub fn paint_guides(painter: &egui::Painter, rect: Rect, sheet: &SheetView) {
    let scale = rect.width() / sheet.size_mm.0.max(1.0);
    let s = sheet.safe;
    let safe = Rect::from_min_size(rect.min + vec2(s.x * scale, s.y * scale), vec2(s.w * scale, s.h * scale));
    for (r, dash) in [(rect.shrink(3.0), 3.0), (safe, 4.0)] {
        let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
        painter.extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, paper::GUIDE), dash, dash * 0.75));
    }
}

fn paint_picture(painter: &egui::Painter, rect: Rect, picture: Picture) {
    match picture {
        Picture::Ready(texture, size) => paint_fitted(painter, texture, size, rect),
        Picture::Pending => {
            painter.rect_filled(rect, 2.0, paper::PENDING);
        }
    }
}

/// A step laid out: its picture, its number and its parts box.
#[allow(clippy::too_many_arguments)]
fn paint_step(
    painter: &egui::Painter,
    to_screen: &dyn Fn(RectMm) -> Rect,
    layout: &StepLayout,
    number: usize,
    parts: &Callout,
    picture: Picture,
    scale: f32,
    detail: bool,
) {
    if layout.picture_shown {
        paint_picture(painter, to_screen(layout.picture), picture);
    }
    if let Some(n) = layout.number {
        let r = to_screen(n);
        if detail {
            painter.text(r.left_top(), Align2::LEFT_TOP, number.to_string(), FontId::proportional(geometry::number_text_mm(r.height())), paper::INK);
        } else {
            painter.rect_filled(r.shrink(r.height() * 0.15), 1.0, paper::INK);
        }
    }
    if let Some(c) = layout.callout {
        paint_callout(painter, to_screen(c), &parts[..layout.shown.min(parts.len())], layout.columns, scale, detail);
    }
}

/// A step's parts box: light grey, the parts on dark tiles, "Nx" under each.
fn paint_callout(painter: &egui::Painter, rect: Rect, parts: &[Tile], columns: usize, scale: f32, detail: bool) {
    painter.rect(rect, 2.0 * scale.min(2.0), paper::CALLOUT, Stroke::new(1.0, paper::CALLOUT_EDGE), StrokeKind::Inside);
    paint_parts_grid(painter, rect, parts, columns.max(1), scale, PAD_MM, detail);
}

fn paint_parts_grid(painter: &egui::Painter, rect: Rect, parts: &[Tile], columns: usize, scale: f32, pad: f32, detail: bool) {
    let tile = PART_MM * scale;
    for (i, Tile { picture: texture, count, length }) in parts.iter().enumerate() {
        let (col, row) = (i % columns, i / columns);
        let x = rect.left() + (pad + col as f32 * (PART_MM + pad)) * scale;
        let y = rect.top() + (pad + row as f32 * (PART_MM + COUNT_MM + pad)) * scale;
        let square = Rect::from_min_size(pos2(x, y), vec2(tile, tile));
        painter.rect_filled(square, 1.5 * scale.min(2.0), paper::PART_TILE);
        if let Some(texture) = texture {
            paint_fitted(painter, *texture, vec2(1.0, 1.0), square.shrink(tile * 0.06));
        }
        if detail {
            painter.text(
                pos2(square.center().x, square.bottom() + 0.6 * scale),
                Align2::CENTER_TOP,
                format!("{count}x"),
                FontId::proportional((geometry::count_text_mm() * scale).max(6.0)),
                paper::INK,
            );
        }
        if let Some(length) = length {
            paint_length(painter, square, length, scale, detail);
        }
    }
}

/// A part's length circled in its tile's top right corner, as official
/// manuals print it: ink on paper, a ring round it, so it reads on the dark
/// tile and over the part. A label too wide for the circle ("12.5") gets a
/// pill, its text never smaller than the page's least.
fn paint_length(painter: &egui::Painter, square: Rect, label: &str, scale: f32, detail: bool) {
    let mm = |r: Rect| RectMm::new(r.left() / scale, r.top() / scale, r.width() / scale, r.height() / scale);
    let (centre, diameter) = geometry::length_circle(mm(square));
    let (centre, d) = (pos2(centre[0] * scale, centre[1] * scale), diameter * scale);
    if !detail {
        painter.circle_filled(centre, d * 0.3, paper::SHEET);
        return;
    }
    let ring = Stroke::new((0.25 * scale).max(1.0), paper::INK);
    let galley = painter.layout_no_wrap(label.to_owned(), FontId::proportional((geometry::length_text_mm() * scale).max(6.0)), paper::INK);
    let w = (galley.size().x + d * 0.45).max(d);
    let pill = Rect::from_center_size(pos2(centre.x + (d - w) / 2.0, centre.y), vec2(w, d));
    painter.rect(pill, d / 2.0, paper::SHEET, ring, StrokeKind::Inside);
    painter.galley(pill.center() - galley.size() / 2.0, galley, paper::INK);
}

/// A ruler at actual size: its base line, a mark at every stud and a short
/// one at every half, and each stud's number over its mark. Lines are a
/// third of a millimetre, as a printed rule's are; never under a pixel.
fn paint_ruler(painter: &egui::Painter, at: &dyn Fn(f32, f32) -> Pos2, ruler: &geometry::Ruler, scale: f32, detail: bool) {
    let thick = Stroke::new((0.3 * scale).max(1.0), paper::INK);
    let thin = Stroke::new((0.2 * scale).max(1.0), paper::INK);
    let [x0, y] = ruler.start;
    painter.line_segment([at(x0, y), at(x0 + ruler.length_mm, y)], thick);
    for i in 0..=ruler.studs {
        let [x, _] = ruler.mark(f32::from(i));
        painter.line_segment([at(x, y), at(x, y - ruler.tick_mm)], thick);
        if i < ruler.studs {
            let [h, _] = ruler.mark(f32::from(i) + 0.5);
            painter.line_segment([at(h, y), at(h, y - ruler.tick_mm / 2.0)], thin);
        }
        if detail && i > 0 {
            painter.text(
                at(x, y - ruler.tick_mm - ruler.gap_mm),
                Align2::CENTER_BOTTOM,
                i.to_string(),
                FontId::proportional((ruler.number_mm * scale).max(6.0)),
                paper::INK,
            );
        }
    }
}

// ---------------------------------------------------------------------------
// the object toolbar and the canvas (INS-06, INS-07)
// ---------------------------------------------------------------------------

/// What a click or a drag on the page does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageTool {
    /// Pick, move and resize what is there.
    #[default]
    Select,
    Text,
    Arrow,
    Callout,
    /// A picture of the model.
    Image,
    /// A plain box.
    Shape,
    /// "Turn the model": a round arrow by a step.
    Turn,
    /// A picture from a PNG or JPEG file.
    File,
    /// A ruler at actual size, to lay a part on the printed page.
    Ruler,
}

impl PageTool {
    pub const ALL: [Self; 9] =
        [Self::Select, Self::Text, Self::Arrow, Self::Callout, Self::Image, Self::File, Self::Shape, Self::Turn, Self::Ruler];

    pub fn label(self) -> &'static str {
        match self {
            Self::Select => t("Select"),
            Self::Text => t("Text"),
            Self::Arrow => t("Arrow"),
            Self::Callout => t("Callout"),
            Self::Image => t("Image"),
            Self::Shape => t("Box"),
            Self::Turn => t("Turn sign"),
            Self::File => t("Image file"),
            Self::Ruler => t("Ruler"),
        }
    }

    fn glyph(self) -> char {
        match self {
            Self::Select => lucide::MOUSE_POINTER_2,
            Self::Text => lucide::TYPE,
            Self::Arrow => lucide::MOVE_UP_RIGHT,
            Self::Callout => lucide::MESSAGE_SQUARE,
            Self::Image => lucide::IMAGE,
            Self::Shape => lucide::SQUARE,
            Self::Turn => lucide::ROTATE_CW,
            Self::File => lucide::IMAGE_UP,
            Self::Ruler => lucide::RULER,
        }
    }

    fn says(self) -> &'static str {
        match self {
            Self::Select => t("Select · move and resize what is on the page"),
            Self::Text => t("Text · click or drag on the page"),
            Self::Arrow => t("Arrow · drag from where it starts to where it points"),
            Self::Callout => t("Callout · a note in a box"),
            Self::Image => t("Image · a picture of the model at this page's step"),
            Self::Shape => t("Box · a plain frame"),
            Self::Turn => t("Turn sign · tell the reader to turn the model"),
            Self::File => t("Image file · a PNG or JPEG, kept in the project"),
            Self::Ruler => t("Ruler · actual size, 8 mm a stud, to lay a part on the printed page"),
        }
    }

    /// The size a click puts down, in millimetres.
    fn default_size(self) -> (f32, f32) {
        match self {
            Self::Text => (60.0, 10.0),
            Self::Callout => (64.0, 12.0),
            Self::Image | Self::File => (80.0, 60.0),
            Self::Shape => (50.0, 35.0),
            Self::Arrow => (25.0, 15.0),
            Self::Turn => (16.0, 16.0),
            Self::Ruler => geometry::ruler_size(RULER_STUDS),
            Self::Select => (0.0, 0.0),
        }
    }
}

/// How long a ruler a click puts down, in studs.
pub const RULER_STUDS: u8 = 10;

/// The height the object toolbar takes over the canvas.
pub const TOOLBAR_SPACE: f32 = 56.0;

/// A square tool button: BUILD's strip button, 32 with radius 6.
fn tool_button(ui: &mut Ui, glyph_char: char, label: &str, tip: &str, on: bool, enabled: bool) -> Response {
    let sense = if enabled { Sense::click() } else { Sense::hover() };
    let (rect, response) = ui.allocate_exact_size(egui::Vec2::splat(theme::metric::TOOL), sense);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, on, label));
    let hot = enabled && response.hovered();
    let fill = match (on, hot) {
        (true, true) => Some(theme::pressed()),
        (true, false) => Some(theme::selected()),
        (false, true) => Some(theme::hover()),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::ITEM, fill);
    }
    let ink = match (enabled, on || hot) {
        (false, _) => theme::ink_muted().gamma_multiply(0.5),
        (true, true) => theme::ink(),
        (true, false) => theme::ink_muted(),
    };
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph_char, ultima_egui::icon_font(theme::metric::ICON), ink);
    ultima_egui::tooltip(&response, tip);
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

/// INS-07's floating object toolbar: BUILD's strip laid on its side. A tool
/// in `blocked` is greyed out and says why.
pub fn object_toolbar(ui: &mut Ui, tool: PageTool, blocked: &[(PageTool, &str)]) -> Option<PageTool> {
    let mut picked = None;
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::STRIP)
        .inner_margin(egui::Margin::same(theme::space::XS as i8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing = vec2(theme::space::XXS, theme::space::XXS);
                for each in PageTool::ALL {
                    let why = blocked.iter().find(|(b, _)| *b == each).map(|(_, why)| *why);
                    let tip = match why {
                        Some(why) => format!("{} · {why}", each.label()),
                        None => each.says().to_owned(),
                    };
                    if tool_button(ui, each.glyph(), each.label(), &tip, tool == each, why.is_none()).clicked() {
                        picked = Some(each);
                    }
                }
            });
        });
    picked
}

/// A block the canvas asked to put down: its tool and where.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NewBlock {
    pub tool: PageTool,
    pub rect: RectMm,
    /// An arrow's tail and head.
    pub from: [f32; 2],
    pub to: [f32; 2],
}

/// What the canvas asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CanvasAction {
    /// A block was clicked, or the paper round the blocks (`None`).
    Select(Option<BlockId>),
    /// A piece of the selected step block was clicked — or, with `None`,
    /// Esc went back to the block as a whole.
    SelectPiece { id: BlockId, piece: Option<Piece> },
    Add(NewBlock),
    /// A block moved or resized, sent each frame of the drag. `drag` tells
    /// one drag from the next, so each is one undo.
    Place { id: BlockId, rect: RectMm, drag: u64 },
    /// One piece of a step block — its number, parts box or picture — moved
    /// or resized the same way.
    Piece { id: BlockId, piece: Piece, rect: RectMm, drag: u64 },
    /// An arrow's ends moved.
    Arrow { id: BlockId, from: [f32; 2], to: [f32; 2], drag: u64 },
    Delete(BlockId),
    /// Words double-clicked: edit them on the page.
    EditText(BlockId),
    /// The words being edited were left.
    TextDone,
}

/// What the canvas draws and what it is doing.
pub struct CanvasIn<'a> {
    pub sheet: &'a SheetView,
    pub selected: Option<BlockId>,
    pub tool: PageTool,
    /// Words being edited in place, and their block.
    pub editing: Option<(BlockId, &'a mut String)>,
    /// Which piece of the selected step block the handles are round, when
    /// not the block as a whole.
    pub piece: Option<Piece>,
}

/// A drag in progress, kept between frames.
#[derive(Debug, Clone, Copy)]
enum Held {
    /// A block, by a grip; or, with `piece`, one piece of it.
    Block {
        id: BlockId,
        grip: Grip,
        rect: RectMm,
        from: [f32; 2],
        to: [f32; 2],
        origin: [f32; 2],
        serial: u64,
        piece: Option<Piece>,
    },
    /// A new block being drawn out.
    Drawing { origin: [f32; 2] },
}

/// How close, in points, the pointer has to be to grab a handle or a line.
const GRAB: f32 = 7.0;

fn distance_to_line(p: Pos2, points: &[Pos2]) -> f32 {
    points
        .windows(2)
        .map(|w| {
            let (a, b) = (w[0], w[1]);
            let ab = b - a;
            let t = ((p - a).dot(ab) / ab.length_sq().max(1e-6)).clamp(0.0, 1.0);
            (a + ab * t - p).length()
        })
        .fold(f32::INFINITY, f32::min)
}

/// INS-06 and INS-07's centre: the page as white paper at its real shape on
/// the dark canvas. With Select, a click picks a block — an orange outline
/// with handles — a drag moves it or, by a handle, resizes it, snapping to
/// the margins and to the other blocks with a light guide where it snaps;
/// Del takes it off. With another tool a click or a drag puts a new block
/// down. Returns the zoom too: points per mm.
pub fn canvas(ui: &mut Ui, input: CanvasIn<'_>) -> (Option<CanvasAction>, f32) {
    let CanvasIn { sheet, selected, tool, editing, piece } = input;
    let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    ui.painter().rect_filled(area, 0, theme::canvas());
    let room = Rect::from_min_max(area.min + vec2(0.0, TOOLBAR_SPACE * 0.6), area.max);
    let rect = sheet_rect(room, sheet.size_mm, CANVAS_MARGIN);
    // The sheet lifts off the canvas by a hairline, not a shadow.
    ui.painter().rect_stroke(rect.expand(1.0), 2.0, Stroke::new(1.0, theme::hairline_colour()), StrokeKind::Outside);
    paint_sheet(ui.painter(), rect, sheet, true);
    let scale = rect.width() / sheet.size_mm.0.max(1.0);
    paint_grid(ui.painter(), rect, sheet, scale);
    let at = |p: [f32; 2]| pos2(rect.left() + p[0] * scale, rect.top() + p[1] * scale);
    let to_screen = |r: RectMm| Rect::from_min_size(at([r.x, r.y]), vec2(r.w * scale, r.h * scale));
    let to_mm = |p: Pos2| [(p.x - rect.left()) / scale, (p.y - rect.top()) / scale];
    let tol = GRAB / scale;
    let canvas_id = ui.scope_id().with("litor.manual.canvas");
    let held_id = canvas_id.with("held");

    let arrow_line = |block: &BlockView| match &block.what {
        BlockWhat::Arrow { from, to, curve, .. } => Some(arrow_points(at(*from), at(*to), *curve)),
        _ => None,
    };
    // The topmost block under a point: an arrow by its line, the rest by
    // their boxes.
    let hit = |p: Pos2| -> Option<&BlockView> {
        sheet.blocks.iter().rev().find(|b| match arrow_line(b) {
            Some(line) => distance_to_line(p, &line) <= GRAB,
            None => to_screen(b.rect).contains(p),
        })
    };

    let mut action = None;
    let editing_id = editing.as_ref().map(|(id, _)| *id);

    let piece_now = piece;
    // The blocks, as things a screen reader can name and a test can click.
    for (index, block) in sheet.blocks.iter().enumerate() {
        let r = match &block.what {
            // An arrow is named at its middle; its box would cover whatever
            // it points at.
            BlockWhat::Arrow { from, to, .. } => Rect::from_center_size(at(*from).lerp(at(*to), 0.5), vec2(12.0, 12.0)),
            _ => to_screen(block.rect),
        };
        let hit_block = ui.interact(r, ui.scope_id().with(("litor.manual.block", block.id.0)), Sense::click());
        let on = selected == Some(block.id);
        name(&hit_block, egui::Role::Button, &block.what.name(index), on);
        if hit_block.hovered() && !on && tool == PageTool::Select && arrow_line(block).is_none() {
            ui.painter().rect_stroke(r, 1.0, Stroke::new(1.0, theme::edge()), StrokeKind::Outside);
        }
        // A selected step block's pieces, over the block and under whatever
        // is painted after it: the picture first, the box last, as they are
        // painted, so the click lands on what is on top.
        if on && tool == PageTool::Select {
            for (piece, area) in step_pieces(block) {
                let r = to_screen(area);
                let hit_piece = ui.interact(r, ui.scope_id().with(("litor.manual.piece", block.id.0, piece as u8)), Sense::click());
                name(&hit_piece, egui::Role::Button, t(piece.label()), piece_now == Some(piece));
                if hit_piece.hovered() && piece_now != Some(piece) && editing_id.is_none() {
                    ui.painter().rect_stroke(r, 0.0, Stroke::new(1.0, theme::accent()), StrokeKind::Inside);
                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                }
                if hit_piece.clicked() && action.is_none() {
                    action = Some(CanvasAction::SelectPiece { id: block.id, piece: Some(piece) });
                }
            }
        }
        if hit_block.double_clicked() && block.what.has_words() {
            action = Some(CanvasAction::EditText(block.id));
        } else if hit_block.clicked() {
            action = Some(match (tool, hit_block.interact_pointer_pos()) {
                // The selected block's own bare paper, with a piece chosen:
                // back to the block as a whole.
                (PageTool::Select, _) if on && piece_now.is_some() => CanvasAction::SelectPiece { id: block.id, piece: None },
                (PageTool::Select, _) => CanvasAction::Select(Some(block.id)),
                (_, Some(p)) => CanvasAction::Add(click_block(tool, to_mm(p))),
                (_, None) => CanvasAction::Add(click_block(tool, [block.rect.x, block.rect.y])),
            });
        }
    }

    // The selection: an orange outline with handles, or an arrow's two ends.
    let chosen = selected.and_then(|id| sheet.blocks.iter().find(|b| b.id == id));
    // A step block's pieces, where the layout puts them now, and the one the
    // handles are round.
    let laid: Option<StepLayout> = match chosen {
        Some(BlockView { rect, what: BlockWhat::Step { number, style, parts, .. }, .. }) if tool == PageTool::Select => {
            Some(step_layout(*rect, style, *number, parts.len()))
        }
        _ => None,
    };
    let piece_at: Option<(Piece, RectMm)> = laid.zip(piece).and_then(|(laid, p)| {
        match p {
            Piece::Number => laid.number,
            Piece::Parts => laid.callout,
            Piece::Picture => Some(laid.picture),
        }
        .map(|r| (p, r))
    });
    let handles: Vec<(Grip, Pos2)> = match chosen {
        Some(BlockView { what: BlockWhat::Arrow { from, to, .. }, .. }) => vec![(Grip::Start, at(*from)), (Grip::End, at(*to))],
        Some(b) => {
            let r = to_screen(piece_at.map_or(b.rect, |(_, r)| r));
            Grip::HANDLES.iter().map(|g| (*g, pos2(r.left() + r.width() * g.anchor()[0], r.top() + r.height() * g.anchor()[1]))).collect()
        }
        None => Vec::new(),
    };
    if let Some(b) = chosen {
        if arrow_line(b).is_none() {
            match piece_at {
                Some((_, r)) => {
                    ui.painter().rect_stroke(to_screen(b.rect), 0.0, Stroke::new(1.0, theme::edge()), StrokeKind::Outside);
                    ui.painter().rect_stroke(to_screen(r), 0.0, Stroke::new(1.5, theme::accent()), StrokeKind::Outside);
                }
                None => {
                    ui.painter().rect_stroke(to_screen(b.rect), 0.0, Stroke::new(1.5, theme::accent()), StrokeKind::Outside);
                }
            }
        }
        for (_, p) in &handles {
            let handle = Rect::from_center_size(*p, vec2(7.0, 7.0));
            ui.painter().rect(handle, 1.0, paper::SHEET, Stroke::new(1.5, theme::accent()), StrokeKind::Inside);
        }
    }

    // Drags.
    let others = |except: Option<BlockId>| -> SnapLines {
        let rects: Vec<RectMm> = sheet.blocks.iter().filter(|b| Some(b.id) != except).map(|b| b.rect).collect();
        SnapLines::within(sheet.size_mm, sheet.safe, &rects).with_grid(sheet.size_mm, sheet.safe, sheet.grid_mm)
    };
    // A piece snaps to its block's edges and the other pieces', as well as
    // the margins and the grid.
    let piece_lines = |block: RectMm, held: Piece| -> SnapLines {
        let mut rects = vec![block];
        if let Some(l) = laid {
            for p in Piece::ALL.into_iter().filter(|p| *p != held) {
                rects.extend(match p {
                    Piece::Number => l.number,
                    Piece::Parts => l.callout,
                    Piece::Picture => Some(l.picture),
                });
            }
        }
        SnapLines::within(sheet.size_mm, sheet.safe, &rects).with_grid(sheet.size_mm, sheet.safe, sheet.grid_mm)
    };
    let mut guides: Vec<Guide> = Vec::new();
    if response.drag_started()
        && editing.is_none()
        && let Some(origin) = ui.input(|i| i.pointer.press_origin())
    {
        let serial = ui.ctx().cumulative_pass_nr();
        let held = if tool == PageTool::Select {
            let grabbed = handles
                .iter()
                .find(|(_, p)| (*p - origin).length() <= GRAB)
                .and_then(|(g, _)| chosen.map(|b| (b, *g)))
                .or_else(|| {
                    // Inside the piece that has the handles: move the piece.
                    piece_at.filter(|(_, r)| to_screen(*r).contains(origin)).and_then(|_| chosen.map(|b| (b, Grip::Move)))
                })
                .or_else(|| hit(origin).map(|b| (b, Grip::Move)));
            grabbed.map(|(b, grip)| {
                let (from, to) = match &b.what {
                    BlockWhat::Arrow { from, to, .. } => (*from, *to),
                    _ => ([0.0; 2], [0.0; 2]),
                };
                let own = piece_at.filter(|_| Some(b.id) == selected);
                Held::Block {
                    id: b.id,
                    grip,
                    rect: own.map_or(b.rect, |(_, r)| r),
                    from,
                    to,
                    origin: to_mm(origin),
                    serial,
                    piece: own.map(|(p, _)| p),
                }
            })
        } else {
            Some(Held::Drawing { origin: to_mm(origin) })
        };
        ui.ctx().data_mut(|d| match held {
            Some(h) => {
                d.insert_temp(held_id, h);
            }
            None => {
                d.remove::<Held>(held_id);
            }
        });
    }
    let held: Option<Held> = ui.ctx().data(|d| d.get_temp(held_id));
    let pointer = response.interact_pointer_pos().or_else(|| ui.input(|i| i.pointer.latest_pos()));
    if let (Some(held), Some(pointer)) = (held, pointer)
        && (response.dragged() || response.drag_stopped())
    {
        let now = to_mm(pointer);
        match held {
            Held::Block { id, grip, rect: start, from, to, origin, serial, piece: held_piece } => {
                let delta = [now[0] - origin[0], now[1] - origin[1]];
                let lines = others(Some(id));
                match grip {
                    _ if held_piece.is_some() => {
                        let held_piece = held_piece.unwrap_or(Piece::Picture);
                        let block = sheet.blocks.iter().find(|b| b.id == id).map_or(start, |b| b.rect);
                        let snapped = drag_rect(start, grip, delta, &piece_lines(block, held_piece), tol);
                        guides = snapped.guides;
                        action = Some(CanvasAction::Piece { id, piece: held_piece, rect: snapped.rect, drag: serial });
                    }
                    Grip::Start | Grip::End => {
                        let moved = if grip == Grip::Start { from } else { to };
                        let (p, g) = snap_point([moved[0] + delta[0], moved[1] + delta[1]], &lines, tol);
                        guides = g;
                        let (f, t) = if grip == Grip::Start { (p, to) } else { (from, p) };
                        action = Some(CanvasAction::Arrow { id, from: f, to: t, drag: serial });
                    }
                    _ if matches!(sheet.blocks.iter().find(|b| b.id == id).map(|b| &b.what), Some(BlockWhat::Arrow { .. })) => {
                        let snapped = drag_rect(start, Grip::Move, delta, &lines, tol);
                        guides = snapped.guides;
                        let (dx, dy) = (snapped.rect.x - start.x, snapped.rect.y - start.y);
                        action = Some(CanvasAction::Arrow {
                            id,
                            from: [from[0] + dx, from[1] + dy],
                            to: [to[0] + dx, to[1] + dy],
                            drag: serial,
                        });
                    }
                    _ => {
                        // A sign stays round and an image its own shape.
                        let aspect = match sheet.blocks.iter().find(|b| b.id == id).map(|b| &b.what) {
                            Some(BlockWhat::ImageFile { aspect, .. }) => *aspect,
                            Some(BlockWhat::Turn { .. }) => Some(1.0),
                            _ => None,
                        };
                        let snapped = match aspect {
                            Some(aspect) => drag_rect_keeping(start, grip, delta, &lines, tol, aspect),
                            None => drag_rect(start, grip, delta, &lines, tol),
                        };
                        guides = snapped.guides;
                        action = Some(CanvasAction::Place { id, rect: snapped.rect, drag: serial });
                    }
                }
            }
            Held::Drawing { origin } => {
                let lines = others(None);
                let (a, mut g) = snap_point(origin, &lines, tol);
                let (b, g2) = snap_point(now, &lines, tol);
                g.extend(g2);
                guides = g;
                let r = RectMm::new(a[0].min(b[0]), a[1].min(b[1]), (a[0] - b[0]).abs(), (a[1] - b[1]).abs());
                if tool == PageTool::Arrow {
                    paint_arrow(ui.painter(), at(a), at(b), ArrowCurve::Straight, 1.5, ArrowEnds::End, paper::GUIDE);
                } else {
                    let s = to_screen(r);
                    let corners = [s.left_top(), s.right_top(), s.right_bottom(), s.left_bottom(), s.left_top()];
                    ui.painter().extend(egui::Shape::dashed_line(&corners, Stroke::new(1.0, paper::GUIDE), 4.0, 3.0));
                }
                if response.drag_stopped() {
                    let big = r.w * scale > 6.0 || r.h * scale > 6.0;
                    action = Some(CanvasAction::Add(if big {
                        NewBlock { tool, rect: r, from: a, to: b }
                    } else {
                        click_block(tool, a)
                    }));
                }
            }
        }
    }
    if response.drag_stopped() {
        ui.ctx().data_mut(|d| d.remove::<Held>(held_id));
    }
    // A light line across the sheet wherever something snapped.
    for g in &guides {
        let (a, b) = if g.vertical {
            (pos2(rect.left() + g.at * scale, rect.top()), pos2(rect.left() + g.at * scale, rect.bottom()))
        } else {
            (pos2(rect.left(), rect.top() + g.at * scale), pos2(rect.right(), rect.top() + g.at * scale))
        };
        ui.painter().line_segment([a, b], Stroke::new(1.0, paper::GUIDE));
    }

    // A click off the named blocks: an arrow's line, or the bare paper.
    if response.clicked() && action.is_none() {
        let p = response.interact_pointer_pos();
        action = Some(match (tool, p) {
            (PageTool::Select, p) => CanvasAction::Select(p.and_then(|p| hit(p)).map(|b| b.id)),
            (_, Some(p)) => CanvasAction::Add(click_block(tool, to_mm(p))),
            (_, None) => CanvasAction::Select(None),
        });
    }

    // Words edited where they are.
    if let Some((id, text)) = editing
        && let Some(block) = sheet.blocks.iter().find(|b| b.id == id)
    {
        let (pad, pt) = match &block.what {
            BlockWhat::Callout { pt, .. } => (NOTE_PAD_MM, *pt),
            BlockWhat::Text { pt, .. } => (0.0, *pt),
            _ => (0.0, sheet.styles.text_pt),
        };
        let r = to_screen(block.rect).shrink(pad * scale);
        ui.painter().rect_stroke(to_screen(block.rect), 0.0, Stroke::new(1.5, theme::accent()), StrokeKind::Outside);
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(r).id_salt(("litor.manual.edit", id.0)));
        let size = (pt * PT_MM * scale).max(6.0);
        let edit = child.add(
            egui::TextEdit::multiline(text)
                .frame(egui::Frame::NONE)
                .font(FontId::proportional(size))
                .text_color(paper::INK)
                .desired_width(r.width())
                .desired_rows(1)
                .margin(egui::Margin::ZERO),
        );
        name(&edit, egui::Role::TextInput, t("Words on the page"), true);
        let started = canvas_id.with("editing");
        if ui.ctx().data(|d| d.get_temp::<u32>(started)) != Some(id.0) {
            edit.request_focus();
            ui.ctx().data_mut(|d| d.insert_temp(started, id.0));
        } else if edit.lost_focus() {
            ui.ctx().data_mut(|d| d.remove::<u32>(started));
            action = Some(CanvasAction::TextDone);
        }
    }

    // Keys: Del takes the selected block off, Esc lets go.
    if editing_id.is_none() && action.is_none() && !ui.ctx().egui_wants_keyboard_input() {
        let (delete, escape) = ui.input(|i| {
            (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace), i.key_pressed(egui::Key::Escape))
        });
        if let Some(id) = selected
            && delete
        {
            action = Some(CanvasAction::Delete(id));
        } else if escape && let (Some(id), Some(_)) = (selected, piece) {
            // A piece first goes back to its block; the next Esc lets go.
            action = Some(CanvasAction::SelectPiece { id, piece: None });
        } else if escape && selected.is_some() {
            action = Some(CanvasAction::Select(None));
        }
    }
    if tool != PageTool::Select && response.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Crosshair);
    }
    (action, scale)
}

/// The pieces of a step block as they are painted, bottom first: the
/// picture (when it is drawn), the number and the parts box, each where
/// [`step_layout`] puts it — the one place painting, hovering and clicking
/// all ask. Nothing for a block that is not a step's.
pub fn step_pieces(block: &BlockView) -> Vec<(Piece, RectMm)> {
    let BlockWhat::Step { number, style, parts, .. } = &block.what else { return Vec::new() };
    let laid = step_layout(block.rect, style, *number, parts.len());
    let mut out = Vec::new();
    if laid.picture_shown {
        out.push((Piece::Picture, laid.picture));
    }
    out.extend(laid.number.map(|r| (Piece::Number, r)));
    out.extend(laid.callout.map(|r| (Piece::Parts, r)));
    out
}

/// The block a click with a tool puts down, its corner at the pointer.
fn click_block(tool: PageTool, at: [f32; 2]) -> NewBlock {
    let (w, h) = tool.default_size();
    let rect = RectMm::new(at[0], at[1], w, h);
    NewBlock { tool, rect, from: [at[0], at[1] + h], to: [at[0] + w, at[1]] }
}

// ---------------------------------------------------------------------------
// the page list (INS-06, left)
// ---------------------------------------------------------------------------

/// A page in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct PageThumb {
    pub id: PageId,
    /// "10 · Steps 8-9".
    pub caption: String,
    pub sheet: SheetView,
    pub selected: bool,
}

/// Pages under a heading: "Front matter", "Body · steps 8-12".
#[derive(Debug, Clone, PartialEq)]
pub struct PageGroup {
    pub title: String,
    pub pages: Vec<PageThumb>,
}

/// INS-06's left dock: every page as a small sheet, grouped by section, with
/// its number. Returns the page clicked.
pub fn page_list(ui: &mut Ui, total: usize, groups: &[PageGroup]) -> Option<PageId> {
    let mut picked = None;
    dock_title(ui, &tf("Pages · {n}", &[("n", &total)]), |_| {});
    egui::ScrollArea::vertical().id_salt("litor.manual.pages").auto_shrink([false, false]).show(ui, |ui| {
        crate::ui::parts::padded(ui, |ui| {
            for group in groups {
                ui.label(muted(&group.title));
                ui.add_space(theme::space::XS);
                let gap = theme::space::MD;
                let per_row = (((ui.available_width() + gap) / (THUMB_WIDTH + gap)).floor() as usize).max(1);
                let width = ((ui.available_width() - gap * (per_row as f32 - 1.0)) / per_row as f32).max(40.0);
                for row in group.pages.chunks(per_row) {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = gap;
                        for page in row {
                            if page_thumb(ui, page, width).clicked() {
                                picked = Some(page.id);
                            }
                        }
                    });
                    ui.add_space(theme::space::SM);
                }
                ui.add_space(theme::space::SM);
            }
        });
    });
    picked
}

fn page_thumb(ui: &mut Ui, page: &PageThumb, width: f32) -> Response {
    let (w, h) = page.sheet.size_mm;
    let sheet_h = width * h / w.max(1.0);
    let (rect, response) = ui.allocate_exact_size(vec2(width, sheet_h + 20.0), Sense::click());
    let sheet = Rect::from_min_size(rect.min, vec2(width, sheet_h));
    if ui.is_rect_visible(rect) {
        paint_sheet(ui.painter(), sheet, &page.sheet, false);
        let edge = if page.selected {
            Stroke::new(2.0, theme::accent())
        } else if response.hovered() {
            Stroke::new(1.0, theme::edge())
        } else {
            Stroke::new(1.0, theme::hairline_colour())
        };
        ui.painter().rect_stroke(sheet, 2.0, edge, StrokeKind::Outside);
        let ink = if page.selected { theme::ink() } else { theme::ink_muted() };
        let galley = theme::fitted(ui, &page.caption, width, ink);
        ui.painter().galley(pos2(sheet.left(), sheet.bottom() + theme::space::XS), galley, ink);
    }
    name(&response, egui::Role::Tab, &tf("Page {caption}", &[("caption", &page.caption)]), page.selected);
    response
}

// ---------------------------------------------------------------------------
// a block's properties (INS-06, INS-07, right)
// ---------------------------------------------------------------------------

/// An arrow's look, as its properties show it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArrowProps {
    pub curve: ArrowCurve,
    pub weight_pt: f32,
    pub ends: ArrowEnds,
}

/// The selected block, as the right dock shows it.
pub struct BlockProps<'a> {
    pub kind: &'static str,
    /// "Page 10 · right half".
    pub place: String,
    /// A step block's step: its number and title.
    pub step: Option<(StepId, String)>,
    /// Every step, to choose another.
    pub steps: &'a [(StepId, String)],
    /// The picture's view: "Step view", "Own view" or "Framed to fit".
    pub view: &'static str,
    /// The block has a view of its own, which Reset takes back to the step's.
    pub own_view: bool,
    pub show_parts: bool,
    pub show_number: bool,
    /// The step's picture is drawn on the page.
    pub show_picture: bool,
    /// Each line of the step's parts box, hidden or not: what to leave
    /// out of this block's box.
    pub tiles: Vec<TileRow>,
    pub parts_at: CalloutAt,
    pub size_mm: (f32, f32),
    /// A text block's or a callout's words.
    pub text: Option<&'a mut String>,
    /// Their size, in points.
    pub text_pt: Option<f32>,
    pub arrow: Option<ArrowProps>,
    /// A picture's subject: the step it shows, or `None` for the finished
    /// model. `Some` only for a picture block.
    pub image: Option<Option<StepId>>,
    /// A turn sign's way round and line weight.
    pub turn: Option<TurnProps>,
    /// An image file's name, size and whether it keeps its shape.
    pub file: Option<FileProps>,
    /// A step block's new parts lifted out.
    pub lift: Option<LiftProps>,
    /// A ruler's length, in studs.
    pub ruler: Option<u8>,
    /// A step block's arrangement.
    pub pieces: Option<PiecesProps>,
    /// A block that can be stacked over or under others: which of
    /// [`Order::ALL`] it can go now.
    pub order: Option<[bool; 4]>,
}

/// One line of a step's parts box, as the properties list it.
#[derive(Debug, Clone, PartialEq)]
pub struct TileRow {
    pub part: litor_model::PartId,
    pub color: u16,
    /// The part's name and how many of it.
    pub name: String,
    pub count: usize,
    /// The box shows it on this block.
    pub shown: bool,
}

/// A step block's pieces, as its properties show them.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PiecesProps {
    /// The piece the handles are round; `None` for the block as a whole.
    pub current: Option<Piece>,
    /// Any piece has been moved or resized, or a number, a box, a line of
    /// it or a picture left off.
    pub moved: bool,
}

/// A turn sign, as its properties show it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TurnProps {
    pub clockwise: bool,
    pub weight_pt: f32,
}

/// An image from a file, as its properties show it.
#[derive(Debug, Clone, PartialEq)]
pub struct FileProps {
    /// "logo.png".
    pub name: String,
    /// Its pixels, as carried.
    pub pixels: (u32, u32),
    pub keep_aspect: bool,
}

impl<'a> BlockProps<'a> {
    /// A block with nothing but a kind and a place; the rest off.
    pub fn plain(kind: &'static str, place: String, steps: &'a [(StepId, String)]) -> Self {
        Self {
            kind,
            place,
            step: None,
            steps,
            view: t("Framed to fit"),
            own_view: false,
            show_parts: true,
            show_number: true,
            show_picture: true,
            tiles: Vec::new(),
            parts_at: CalloutAt::TopLeft,
            size_mm: (40.0, 20.0),
            text: None,
            text_pt: None,
            arrow: None,
            image: None,
            turn: None,
            file: None,
            lift: None,
            ruler: None,
            pieces: None,
            order: None,
        }
    }
}

/// What a block's properties asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockAction {
    Step(StepId),
    /// Turn the picture's view in a small orbit view.
    AdjustCamera,
    /// Back to the step's own view.
    ResetCamera,
    ShowParts(bool),
    ShowNumber(bool),
    ShowPicture(bool),
    /// A line of the parts box, by its part and colour, shown or left out.
    ShowTile { part: litor_model::PartId, color: u16, shown: bool },
    PartsAt(CalloutAt),
    Size(f32, f32),
    /// The text box was left.
    Text,
    TextSize(f32),
    Curve(ArrowCurve),
    Weight(f32),
    Ends(ArrowEnds),
    /// A picture now shows this step, or the finished model.
    ImageStep(Option<StepId>),
    /// A turn sign turns the other way: clockwise or not.
    TurnWay(bool),
    /// An image keeps its shape, or fills its box.
    KeepAspect(bool),
    /// A ruler is this many studs long.
    RulerStuds(u8),
    Lift(LiftAction),
    /// Put the handles round one piece of a step block, or with `None`
    /// round the block.
    Piece(Option<Piece>),
    /// Every piece of a step block back where the layout puts it.
    ResetPieces,
    /// Move the block up or down the stack of blocks on the page.
    Order(Order),
    Delete,
    PageSetup,
}

/// INS-06 and INS-07's right dock with a block selected.
pub fn block_props(ui: &mut Ui, props: BlockProps<'_>) -> Option<BlockAction> {
    use crate::ui::inspector::group_label;
    let mut action = None;
    ui.add_space(theme::space::XL);
    crate::ui::parts::padded(ui, |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XS;
        egui::Sides::new().shrink_left().show(
            ui,
            |ui| {
                ui.label(title(props.kind));
            },
            |ui| {
                if ui
                    .add(ultima_egui::IconButton::new(lucide::TRASH_2, t("Delete block")).size(sm()))
                    .tip(t("Take it off the page · Del"))
                    .clicked()
                {
                    action = Some(BlockAction::Delete);
                }
            },
        );
        ui.label(muted(&props.place));

        if let Some((current, current_title)) = &props.step {
            group_label(ui, t("Shows"));
            labelled(ui, t("Step"), |ui| {
                let pick = select_button(ui, Some(lucide::LIST_ORDERED), current_title, t("Step"));
                ultima_egui::dropdown_menu(&pick, 240.0, |ui| {
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        for (id, label) in props.steps {
                            let on = id == current;
                            if ui.add(ultima_egui::Button::new(label).ghost().full_width(true)).clicked() && !on {
                                action = Some(BlockAction::Step(*id));
                                ui.close();
                            }
                        }
                    });
                });
            });
        }
        if let Some(subject) = props.image {
            group_label(ui, t("Shows"));
            let shown = match subject.and_then(|s| props.steps.iter().find(|(id, _)| *id == s)) {
                Some((_, step)) => step.clone(),
                None => t("Finished model").to_owned(),
            };
            labelled(ui, t("Model"), |ui| {
                let pick = select_button(ui, Some(lucide::IMAGE), &shown, t("Picture shows"));
                ultima_egui::dropdown_menu(&pick, 240.0, |ui| {
                    egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                        if ui.add(ultima_egui::Button::new(t("Finished model")).ghost().full_width(true)).clicked() {
                            action = Some(BlockAction::ImageStep(None));
                            ui.close();
                        }
                        for (id, label) in props.steps {
                            if ui.add(ultima_egui::Button::new(tf("After {step}", &[("step", label)])).ghost().full_width(true)).clicked() {
                                action = Some(BlockAction::ImageStep(Some(*id)));
                                ui.close();
                            }
                        }
                    });
                });
            });
        }
        if props.step.is_some() || props.image.is_some() {
            group_label(ui, t("Picture"));
            labelled(ui, t("Camera"), |ui| {
                ui.label(body(props.view));
            });
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if ui
                    .add(ultima_egui::Button::new(t("Adjust camera…")).secondary().leading_icon(lucide::ROTATE_3D).size(sm()))
                    .tip(t("Turn the model for this picture only"))
                    .clicked()
                {
                    action = Some(BlockAction::AdjustCamera);
                }
                if ui
                    .add_enabled(props.own_view, ultima_egui::Button::new(t("Reset")).ghost().size(sm()))
                    .tip(t("Back to the step's own view"))
                    .disabled_tip(t("The picture already uses the step's view"))
                    .clicked()
                {
                    action = Some(BlockAction::ResetCamera);
                }
            });
        }
        if props.step.is_some() {
            group_label(ui, t("Shown on the page"));
            ui.spacing_mut().item_spacing.y = theme::space::MD;
            let mut number = props.show_number;
            if crate::ui::kit::checkbox(ui, &mut number, t("Show step number")).changed() {
                action = Some(BlockAction::ShowNumber(number));
            }
            let mut parts = props.show_parts;
            if crate::ui::kit::checkbox(ui, &mut parts, t("Show new parts")).changed() {
                action = Some(BlockAction::ShowParts(parts));
            }
            let mut picture = props.show_picture;
            if crate::ui::kit::checkbox(ui, &mut picture, t("Show step picture")).changed() {
                action = Some(BlockAction::ShowPicture(picture));
            }
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            group_label(ui, t("Parts box"));
            if !props.tiles.is_empty() {
                ui.add(egui::Label::new(muted(t("Untick a part to leave it out of this step's box"))).wrap());
                ui.add_enabled_ui(props.show_parts, |ui| {
                    egui::ScrollArea::vertical().id_salt("litor.manual.tiles").max_height(150.0).auto_shrink([true, true]).show(ui, |ui| {
                        for row in &props.tiles {
                            let mut shown = row.shown;
                            let label = tf("{name} · {n}x", &[("name", &row.name), ("n", &row.count)]);
                            if crate::ui::kit::checkbox(ui, &mut shown, label).changed() {
                                action = Some(BlockAction::ShowTile { part: row.part, color: row.color, shown });
                            }
                        }
                    });
                });
            }
            labelled(ui, t("Position"), |ui| {
                let mut at = props.parts_at;
                ui.set_width(ui.available_width().min(180.0));
                if theme::segmented(ui, &mut at, &CalloutAt::ALL, |c| t(c.label())) {
                    action = Some(BlockAction::PartsAt(at));
                }
            });
        }
        if let Some(pieces) = props.pieces {
            group_label(ui, t("Arrange"));
            labelled(ui, t("Move"), |ui| {
                let shown = pieces.current.map_or(t("Whole block"), |p| t(p.label()));
                let pick = select_button(ui, Some(lucide::MOVE), shown, t("Move"));
                let pick = pick.tip(t("Choose the number, the parts box or the picture to move and resize it on its own"));
                ultima_egui::dropdown_menu(&pick, 200.0, |ui| {
                    for (choice, label) in std::iter::once((None, t("Whole block")))
                        .chain(Piece::ALL.into_iter().map(|p| (Some(p), t(p.label()))))
                    {
                        let button = ultima_egui::Button::new(label).full_width(true);
                        if ui.add(if pieces.current == choice { button.secondary() } else { button.ghost() }).clicked() {
                            action = Some(BlockAction::Piece(choice));
                            ui.close();
                        }
                    }
                });
            });
            ui.add(
                egui::Label::new(muted(t("Drag it on the page, or drag a handle to resize it. It snaps to the margins and the grid."))).wrap(),
            );
            if ui
                .add_enabled(pieces.moved, ultima_egui::Button::new(t("Back to automatic")).ghost().size(sm()))
                .tip(t("Number, parts box and picture back where the layout puts them, and all shown"))
                .disabled_tip(t("Nothing on this block has been moved or left off"))
                .clicked()
            {
                action = Some(BlockAction::ResetPieces);
            }
        }
        if let Some(lift) = &props.lift
            && let Some(a) = lift_section(ui, lift)
        {
            action = Some(BlockAction::Lift(a));
        }

        if let Some(can) = props.order {
            group_label(ui, t("Order"));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                for (order, glyph) in Order::ALL.into_iter().zip([
                    lucide::ARROW_UP_TO_LINE,
                    lucide::ARROW_UP,
                    lucide::ARROW_DOWN,
                    lucide::ARROW_DOWN_TO_LINE,
                ]) {
                    let enabled = can[Order::ALL.iter().position(|o| *o == order).unwrap_or(0)];
                    if ui
                        .add_enabled(enabled, ultima_egui::IconButton::new(glyph, t(order.label())).size(sm()))
                        .tip(t(order.label()))
                        .disabled_tip(t("It is already as far as it goes"))
                        .clicked()
                    {
                        action = Some(BlockAction::Order(order));
                    }
                }
            });
        }


        if let Some(text) = props.text {
            group_label(ui, t("Text"));
            if ui
                .add(ultima_egui::TextArea::new(text).hint(t("Words on the page")).rows(2))
                .lost_focus()
            {
                action = Some(BlockAction::Text);
            }
            if let Some(pt) = props.text_pt {
                labelled(ui, t("Text size"), |ui| {
                    let mut pt = pt;
                    if ui.add(crate::ui::kit::DragValue::new(&mut pt).range(6.0..=72.0).suffix(" pt").max_decimals(0)).changed() {
                        action = Some(BlockAction::TextSize(pt));
                    }
                });
            }
        }

        if let Some(turn) = props.turn {
            group_label(ui, t("Turn"));
            labelled(ui, t("Way round"), |ui| {
                let mut clockwise = turn.clockwise;
                ui.set_width(ui.available_width().min(200.0));
                if theme::segmented(ui, &mut clockwise, &[true, false], |c| if c { t("Clockwise") } else { t("Anticlockwise") }) {
                    action = Some(BlockAction::TurnWay(clockwise));
                }
            });
            labelled(ui, t("Line weight"), |ui| {
                let mut w = turn.weight_pt;
                if ui.add(crate::ui::kit::DragValue::new(&mut w).range(0.25..=8.0).speed(0.05).suffix(" pt").max_decimals(2)).changed() {
                    action = Some(BlockAction::Weight(w));
                }
            });
            ui.add(egui::Label::new(muted(t("Seen from above. Put down by itself where a step's view turns round; move it or delete it like any block."))).wrap());
        }

        if let Some(file) = &props.file {
            group_label(ui, t("Image file"));
            labelled(ui, t("File"), |ui| {
                ui.add(egui::Label::new(body(&file.name)).truncate());
            });
            labelled(ui, t("Pixels"), |ui| {
                ui.label(body(format!("{} × {}", file.pixels.0, file.pixels.1)));
            });
            let mut keep = file.keep_aspect;
            if ui
                .add(ultima_egui::Switch::new(&mut keep, t("Keep its shape")))
                .tip(t("Resizing keeps the picture's own width to height; off, it fills its box"))
                .changed()
            {
                action = Some(BlockAction::KeepAspect(keep));
            }
        }

        if let Some(studs) = props.ruler {
            group_label(ui, t("Ruler"));
            labelled(ui, t("Length"), |ui| {
                let mut n = studs;
                if ui
                    .add(crate::ui::kit::DragValue::new(&mut n).range(1..=geometry::RULER_MAX_STUDS).suffix(t(" studs")))
                    .tip(t("Or drag its side on the page, a stud at a time"))
                    .changed()
                {
                    action = Some(BlockAction::RulerStuds(n));
                }
            });
            ui.add(egui::Label::new(muted(tf("Actual size: {mm} mm long, 8 mm a stud. It measures true when the page is printed at 100%.", &[("mm", &(u32::from(studs) * 8))]))).wrap());
        }

        if let Some(arrow) = props.arrow {
            group_label(ui, t("Line"));
            labelled(ui, t("Shape"), |ui| {
                let mut curve = arrow.curve;
                ui.set_width(ui.available_width().min(180.0));
                if theme::segmented(ui, &mut curve, &ArrowCurve::ALL, |c| t(c.label())) {
                    action = Some(BlockAction::Curve(curve));
                }
            });
            labelled(ui, t("Line weight"), |ui| {
                let mut w = arrow.weight_pt;
                if ui.add(crate::ui::kit::DragValue::new(&mut w).range(0.25..=8.0).speed(0.05).suffix(" pt").max_decimals(2)).changed() {
                    action = Some(BlockAction::Weight(w));
                }
            });
            labelled(ui, t("Ends"), |ui| {
                let ends = select_button(ui, None, t(arrow.ends.label()), t("Ends"));
                ultima_egui::dropdown_menu(&ends, 200.0, |ui| {
                    for e in ArrowEnds::ALL {
                        if ui.add(ultima_egui::Button::new(t(e.label())).ghost().full_width(true)).clicked() {
                            action = Some(BlockAction::Ends(e));
                            ui.close();
                        }
                    }
                });
            });
        } else if props.ruler.is_none() {
            group_label(ui, t("Size"));
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                let (mut w, mut h) = props.size_mm;
                let changed_w = ui
                    .add(crate::ui::kit::DragValue::new(&mut w).range(4.0..=400.0).prefix("W ").suffix(" mm").max_decimals(0))
                    .changed();
                let changed_h = ui
                    .add(crate::ui::kit::DragValue::new(&mut h).range(4.0..=400.0).prefix("H ").suffix(" mm").max_decimals(0))
                    .changed();
                if changed_w || changed_h {
                    action = Some(BlockAction::Size(w, h));
                }
            });
        }

        if let Some(asked) = document_styles(ui) {
            action = Some(asked);
        }
        if props.step.is_some() {
            ui.add_space(theme::space::MD);
            ui.add(egui::Label::new(muted(t("Moving parts between steps happens in Steps or BUILD, not on the page."))).wrap());
        }
    });
    action
}

/// "Document styles": the note that arrows, text and boxes follow them, and
/// the way to Page setup.
fn document_styles(ui: &mut Ui) -> Option<BlockAction> {
    crate::ui::inspector::group_label(ui, t("Document styles"));
    ui.add(
        egui::Label::new(muted(t(
            "Arrows, text and boxes use the document styles so every page matches. Change them once in Page setup.",
        )))
        .wrap(),
    );
    ui.add_space(theme::space::XS);
    ui.add(ultima_egui::Button::new(t("Page setup…")).secondary().size(sm()))
        .tip(t("Paper, margins and the document styles"))
        .clicked()
        .then_some(BlockAction::PageSetup)
}

/// What the page's properties asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PageAction {
    /// Page setup… was pressed.
    Setup,
    /// The page is cut its own way from now on, or with `None` the
    /// document's.
    Template(Option<Template>),
    /// The paper of this page is this colour, or with `None` white.
    Background(Option<[u8; 3]>),
    /// Every page's paper is this colour, or with `None` white.
    BackgroundAll(Option<[u8; 3]>),
    /// Blocks snap to a grid this many millimetres apart, or with `None`
    /// to no grid.
    Grid(Option<f32>),
    /// Put the page back as the layout made it.
    Reset,
    /// A text box on the page.
    AddText,
    /// An image from a file on the page.
    AddImage,
}

/// What the page's properties show of how it is arranged.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PageArrange {
    /// The colour of the paper.
    pub background: Option<[u8; 3]>,
    /// The grid blocks snap to, in millimetres.
    pub grid_mm: Option<f32>,
    /// Something on the page was put there by hand: Reset has work to do.
    pub hand_made: bool,
}

/// The colour a swatch or a menu entry shows, in the words of the interface.
fn tint_name(tint: Option<[u8; 3]>) -> &'static str {
    match tint {
        None => t("Paper white"),
        Some(rgb) => litor_build::instructions::page_edit::PAGE_TINTS
            .into_iter()
            .find(|(_, c)| *c == rgb)
            .map_or(t("Custom colour"), |(name, _)| t(name)),
    }
}

/// A swatch of a page colour: a small square, ringed when it is the page's.
fn swatch(ui: &mut Ui, rgb: [u8; 3], on: bool, label: &str) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, label));
    let ring = if on { Stroke::new(2.0, theme::accent()) } else if response.hovered() { Stroke::new(1.0, theme::edge()) } else { Stroke::new(1.0, theme::hairline_colour()) };
    ui.painter().rect_filled(rect.shrink(2.0), 4.0, paper::tint(rgb));
    ui.painter().rect_stroke(rect.shrink(1.0), 5.0, ring, StrokeKind::Inside);
    ultima_egui::tooltip(&response, label);
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// INS-06's right dock with nothing selected: the page itself. A step page
/// (`cut`: its own template if it has one, and the document's) can be cut
/// its own way.
pub fn page_props(
    ui: &mut Ui,
    page: &str,
    layout: &str,
    blocks: usize,
    cut: Option<(Option<Template>, Template)>,
    arrange: &PageArrange,
) -> Option<PageAction> {
    let mut action = None;
    ui.add_space(theme::space::XL);
    crate::ui::parts::padded(ui, |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XS;
        ui.label(title(page));
        ui.label(muted(layout));
        if let Some((own, document)) = cut {
            crate::ui::inspector::group_label(ui, t("Layout"));
            let shown = match own {
                Some(own) => template_label(own),
                None => tf("As the document · {layout}", &[("layout", &template_label(document))]),
            };
            labelled(ui, t("This page"), |ui| {
                let pick = select_button(ui, Some(lucide::LAYOUT_GRID), &shown, t("This page's layout"));
                let pick = pick.tip(t("Cut this page its own way; the pages after it follow on"));
                ultima_egui::dropdown_menu(&pick, 220.0, |ui| {
                    let words = tf("As the document · {layout}", &[("layout", &template_label(document))]);
                    let button = ultima_egui::Button::new(&words).full_width(true);
                    if ui.add(if own.is_none() { button.secondary() } else { button.ghost() }).clicked() {
                        action = Some(PageAction::Template(None));
                        ui.close();
                    }
                    if let Some(template) = template_choices(ui, own) {
                        action = Some(PageAction::Template(Some(template)));
                    }
                });
            });
        }
        crate::ui::inspector::group_label(ui, t("On this page"));
        ui.label(body(match blocks {
            0 => t("Nothing yet").to_owned(),
            n => plural(n, "{n} block", "{n} blocks"),
        }));
        ui.add_space(theme::space::MD);
        ui.add(egui::Label::new(muted(t("Click a block on the page to change what it shows, or pick a tool above the page to add one."))).wrap());

        crate::ui::inspector::group_label(ui, t("Paper colour"));
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::space::XS, theme::space::XS);
            for (name, rgb) in litor_build::instructions::page_edit::PAGE_TINTS {
                let white = rgb == [255, 255, 255];
                let on = arrange.background == if white { None } else { Some(rgb) } ;
                if swatch(ui, rgb, on, t(name)).clicked() {
                    action = Some(PageAction::Background(if white { None } else { Some(rgb) }));
                }
            }
        });
        ui.label(muted(tint_name(arrange.background)));
        if arrange.background.is_some()
            && ui
                .add(ultima_egui::Button::new(t("Use this colour on every page")).ghost().size(sm()))
                .tip(t("The paper of the whole manual"))
                .clicked()
        {
            action = Some(PageAction::BackgroundAll(arrange.background));
        }

        crate::ui::inspector::group_label(ui, t("Snap to grid"));
        labelled(ui, t("Grid"), |ui| {
            let shown = arrange.grid_mm.map_or_else(|| t("Off").to_owned(), |mm| tf("{mm} mm", &[("mm", &mm)]));
            let pick = select_button(ui, Some(lucide::GRID_3X3), &shown, t("Grid spacing"));
            let pick = pick.tip(t("Blocks snap to a grid counted from the margins, as well as to each other"));
            ultima_egui::dropdown_menu(&pick, 160.0, |ui| {
                let off = ultima_egui::Button::new(t("Off")).full_width(true);
                if ui.add(if arrange.grid_mm.is_none() { off.secondary() } else { off.ghost() }).clicked() {
                    action = Some(PageAction::Grid(None));
                    ui.close();
                }
                for mm in litor_build::instructions::objects::GRID_STEPS_MM {
                    let button = ultima_egui::Button::new(tf("{mm} mm", &[("mm", &mm)])).full_width(true);
                    if ui.add(if arrange.grid_mm == Some(mm) { button.secondary() } else { button.ghost() }).clicked() {
                        action = Some(PageAction::Grid(Some(mm)));
                        ui.close();
                    }
                }
            });
        });

        crate::ui::inspector::group_label(ui, t("Add to this page"));
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            if ui.add(ultima_egui::Button::new(t("Text box")).secondary().leading_icon(lucide::TYPE).size(sm())).clicked() {
                action = Some(PageAction::AddText);
            }
            if ui.add(ultima_egui::Button::new(t("Image…")).secondary().leading_icon(lucide::IMAGE_PLUS).size(sm())).clicked() {
                action = Some(PageAction::AddImage);
            }
        });

        crate::ui::inspector::group_label(ui, t("Layout by hand"));
        if ui
            .add_enabled(arrange.hand_made, ultima_egui::Button::new(t("Reset page to auto layout")).secondary().leading_icon(lucide::UNDO).size(sm()))
            .tip(t("Colour, moved pieces, anything left off and the step blocks' places go back to what the layout makes; what you added stays"))
            .disabled_tip(t("This page is as the layout made it"))
            .clicked()
        {
            action = Some(PageAction::Reset);
        }
        ui.add_space(theme::space::MD);
        if document_styles(ui).is_some() {
            action = Some(PageAction::Setup);
        }
    });
    action
}

// ---------------------------------------------------------------------------
// review, and the checks
// ---------------------------------------------------------------------------

/// What Review changes shows.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviewView<'a> {
    /// The revision the document is from, and the model's now.
    pub from: u64,
    pub now: u64,
    /// One sentence per change.
    pub lines: &'a [String],
}

/// What Review changes asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReviewAction {
    /// Keep the document as it is; ask again later.
    Keep,
    /// Bring the document in line with the model.
    Update,
}

/// "Review changes from rev 14 to rev 16": what changed, Keep and Update.
pub fn review(ctx: &egui::Context, view: &ReviewView<'_>) -> Option<ReviewAction> {
    use crate::ui::dialogs;
    let mut action = None;
    let heading = if view.now > view.from {
        tf("Review changes from rev {from} to rev {now}", &[("from", &view.from), ("now", &view.now)])
    } else {
        t("Review changes to the steps").to_owned()
    };
    let shows = if view.from == 0 { t("the model as it was").to_owned() } else { tf("rev {n}", &[("n", &view.from)]) };
    let under = tf("The document still shows {what}. Nothing updates until you approve it.", &[("what", &shows)]);
    let keep = if view.from == 0 { t("Keep as it is").to_owned() } else { tf("Keep rev {n}", &[("n", &view.from)]) };
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.manual.review",
            width: 440.0,
            icon: Some((lucide::GIT_COMPARE, dialogs::Tint::Warn)),
            title: &heading,
            under: Some(&under),
            note: None,
            close: false,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::SM;
                for line in view.lines {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, 18.0), Sense::hover());
                        glyph(ui, lucide::INFO, Rect::from_center_size(rect.center(), vec2(14.0, 14.0)), theme::ink_muted());
                        ui.add(egui::Label::new(muted(line)).wrap());
                    });
                }
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Update document")).primary()).clicked() {
                action = Some(ReviewAction::Update);
            }
            if ui.add(ultima_egui::Button::new(keep.as_str()).ghost()).clicked() {
                action = Some(ReviewAction::Keep);
            }
        },
    );
    if shown.dismissed {
        action = Some(ReviewAction::Keep);
    }
    action
}

/// One thing the checks found, as a list shows it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub severity: Severity,
    pub title: String,
    pub detail: String,
    /// The words on its link, when it has somewhere to go.
    pub link: Option<&'static str>,
}

impl Check {
    pub fn of(finding: &litor_build::instructions::Finding) -> Self {
        Self {
            severity: finding.severity,
            title: finding.title.clone(),
            detail: finding.detail.clone(),
            link: finding.target.map(|target| t(target.link())),
        }
    }
}

/// A severity's icon and colour: red for what blocks, amber for a look,
/// grey for a note — always with its words.
pub fn severity_mark(severity: Severity) -> (char, Color32) {
    match severity {
        Severity::Blocking => (lucide::CIRCLE_X, theme::bad()),
        Severity::LookAt => (lucide::TRIANGLE_ALERT, theme::warn()),
        Severity::Note => (lucide::INFO, theme::ink_muted()),
    }
}

/// The Validation tab: each thing found, and its link. Returns the index of
/// the one whose link was pressed.
pub fn checks(ui: &mut Ui, found: &[Check]) -> Option<usize> {
    if found.is_empty() {
        crate::ui::empty_note(ui, t("Nothing to fix: every step has parts and a page."));
        return None;
    }
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt("litor.manual.checks").show(ui, |ui| {
        for (i, check) in found.iter().enumerate() {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, theme::metric::ICON_SM), Sense::hover());
                let (icon, ink) = severity_mark(check.severity);
                glyph(ui, icon, rect, ink);
                ui.label(RichText::new(&check.title).size(theme::text::LABEL).color(theme::ink()));
                ui.label(muted(&check.detail));
                if let Some(link) = check.link
                    && ui.add(ultima_egui::Button::new(link).ghost().size(sm())).clicked()
                {
                    picked = Some(i);
                }
            });
        }
    });
    picked
}

#[cfg(test)]
mod tests {

    #[test]
    fn a_manual_reads_its_language_by_english_name_code_or_own_name() {
        assert_eq!(manual_lang("English"), Lang::En);
        assert_eq!(manual_lang("Korean"), Lang::Ko);
        assert_eq!(manual_lang("ko"), Lang::Ko);
        assert_eq!(manual_lang(Lang::Ko.native_name()), Lang::Ko);
        assert_eq!(manual_lang("Klingon"), Lang::En, "anything else prints in English");
        assert_eq!(manual_lang(manual_language_name(Lang::Ko)), Lang::Ko);
    }

    #[test]
    fn the_printed_words_follow_the_manual_not_the_interface() {
        // The interface stays English in tests; a Korean manual still gets
        // Korean words, and the Build workspace's name is not its section's.
        let ko = relabel_pairs(Lang::En, Lang::Ko);
        assert_eq!(ko[1], ("Parts", "\u{bd80}\u{d488}"));
        assert_ne!(ko[2].1, t_in(Lang::Ko, "Build"), "a manual's section is not the workspace");
        assert!(relabel_pairs(Lang::En, Lang::En).iter().all(|(a, b)| a == b));
        let back = relabel_pairs(Lang::Ko, Lang::En);
        assert_eq!(back[1], ("\u{bd80}\u{d488}", "Parts"));
    }

    #[test]
    fn an_exported_page_says_which_revision_it_was_made_from_in_the_manuals_words() {
        assert_eq!(made_from(Lang::En, 16, false), "Made from model rev 16");
        assert_eq!(made_from(Lang::En, 16, true), "Made from the model after rev 16");
        assert_eq!(made_from(Lang::En, 0, true), "Made from an unsaved model");
        // A Korean manual prints it in Korean, whatever the interface is.
        let ko = made_from(Lang::Ko, 16, false);
        assert_ne!(ko, made_from(Lang::En, 16, false));
        assert!(ko.contains("16"), "{ko}");
        assert_ne!(made_from(Lang::Ko, 16, true), ko);
        assert_eq!(footer_line("Voltron", "Made from model rev 16"), "Voltron · Made from model rev 16");
        assert_eq!(footer_line("  ", "Made from model rev 16"), "Made from model rev 16", "said even with no credit");
    }

    use super::*;

    #[test]
    fn the_meta_line_says_where_a_document_came_from() {
        assert_eq!(meta("English", 64, 16, Some(true)), "English · 64 pages · from rev 16 · saved");
        assert_eq!(meta("English", 1, 0, None), "English · 1 page · from an unsaved model");
        assert_eq!(stale_line(16, 14, 12), "The model is now rev 16 · 12 parts changed");
        assert_eq!(stale_line(14, 14, 0), "The steps have changed");
        assert_eq!(range(1, 7), "1-7");
        assert_eq!(range(8, 8), "8");
    }

    #[test]
    fn a_step_block_keeps_its_pieces_inside_it() {
        let rect = RectMm::new(10.0, 10.0, 130.0, 170.0);
        for at in CalloutAt::ALL {
            let style = BlockStyle { parts_at: at, ..BlockStyle::default() };
            let layout = step_layout(rect, &style, 12, 9);
            for r in [layout.number, layout.callout, Some(layout.picture)].into_iter().flatten() {
                assert!(r.x >= rect.x - 1e-3 && r.y >= rect.y - 1e-3, "{at:?} {r:?}");
                assert!(r.x + r.w <= rect.x + rect.w + 1e-3 && r.y + r.h <= rect.y + rect.h + 1e-3, "{at:?} {r:?}");
            }
            assert!(layout.picture.h > rect.h * 0.4, "{at:?}: the picture is most of the block");
        }
        // No number and no parts: the picture is the whole block.
        let bare = BlockStyle { show_number: false, show_parts: false, ..BlockStyle::default() };
        assert_eq!(step_layout(rect, &bare, 3, 9).picture, rect);
    }

    #[test]
    fn the_sheet_keeps_its_shape() {
        let area = Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 800.0));
        let r = sheet_rect(area, (297.0, 210.0), 40.0);
        assert!((r.width() / r.height() - 297.0 / 210.0).abs() < 1e-3);
        assert!(r.width() <= 720.0 + 1e-3);
    }

    #[test]
    fn a_curved_arrow_bows_and_ends_where_it_points() {
        let (a, b) = (pos2(0.0, 0.0), pos2(100.0, 0.0));
        let line = arrow_points(a, b, ArrowCurve::Curved);
        assert_eq!(line.first(), Some(&a));
        assert_eq!(line.last(), Some(&b));
        assert!(line.iter().any(|p| p.y.abs() > 10.0), "it bows");
        assert_eq!(arrow_points(a, b, ArrowCurve::Straight).len(), 2);
    }

    #[test]
    fn a_turn_signs_head_points_the_way_the_front_of_the_model_goes() {
        let square = Rect::from_min_size(pos2(0.0, 0.0), vec2(100.0, 100.0));
        for clockwise in [true, false] {
            let line = turn_points(square, clockwise);
            let (tip, before) = (line[line.len() - 1], line[line.len() - 4]);
            assert!(tip.y > 50.0, "the head is at the front, below the middle: {tip:?}");
            assert!(line.iter().any(|p| p.y < 40.0), "the ring runs round the back");
            // Clockwise seen from above, the front goes left.
            assert_eq!(tip.x < before.x, clockwise, "{tip:?} after {before:?}");
            assert!(line.iter().all(|p| square.contains(*p)));
        }
        // Painted, it draws only shapes: a disc, a line, a head and the axis.
        let ctx = egui::Context::default();
        let painter = egui::Painter::new(ctx, egui::LayerId::background(), square);
        paint_turn(&painter, square, true, 2.0, paper::TURN);
    }

    #[test]
    fn every_glyph_here_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        let mut glyphs: Vec<char> = PageTool::ALL.iter().map(|t| t.glyph()).collect();
        glyphs.extend([lucide::TRASH_2, lucide::CIRCLE_X, lucide::TRIANGLE_ALERT, lucide::INFO, lucide::ROTATE_3D, lucide::IMAGE]);
        glyphs.extend(crate::ui::instructions_print::GLYPHS);
        for g in glyphs {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, g)), "U+{:04X} is not in the icon font", g as u32);
        }
    }
}
