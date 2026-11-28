//! INSTRUCTIONS: the documents page, the document bar, the step outline, the
//! step's properties, the page list, the page itself and a block's
//! properties.
//!
//! Drawn to INS-04 (documents), INS-05 (step editor) and INS-06 (page
//! designer). The chrome is grey and the accent marks only what is selected
//! or current; a page is white paper and dark ink (`theme::paper`), because a
//! page is content, not chrome.
//!
//! This file draws; `app/instructions.rs` reads the model and the document
//! and acts on what comes back. Nothing here reads either, so a test can
//! drive every piece with plain data: see `tests/instructions_ui.rs`.

use egui::{Align2, Color32, FontId, Rect, Response, RichText, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use litor_build::instructions::{BlockId, BlockStyle, CalloutAt, DocumentId, PagePreset, PageId, RectMm, SectionId, Template};
use litor_model::StepId;
use ultima_egui::icons as lucide;

use crate::theme::{self, paper};
use crate::ui::kit::Tip;

/// Why Export… is greyed out in this part.
pub const EXPORT_LATER: &str = "PDF and PNG export arrive with the next part of Instructions";
/// Why Preview is greyed out in this part.
pub const PREVIEW_LATER: &str = "Preview arrives with export · Pages shows the layout meanwhile";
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
    if n == 1 { "1 page".into() } else { format!("{} pages", crate::ui::thousands(n as u64)) }
}

/// Where a document came from: "from rev 16", or "from an unsaved model"
/// before the model was ever saved.
pub fn from_rev(revision: u64) -> String {
    if revision == 0 { "from an unsaved model".into() } else { format!("from rev {revision}") }
}

/// A document's meta line: "English · 64 pages · from rev 16", and
/// " · saved" or " · unsaved" in the document bar.
pub fn meta(language: &str, page_count: usize, revision: u64, saved: Option<bool>) -> String {
    let mut out = format!("{language} · {} · {}", pages(page_count), from_rev(revision));
    match saved {
        Some(true) => out.push_str(" · saved"),
        Some(false) => out.push_str(" · unsaved"),
        None => {}
    }
    out
}

/// The amber line on a card whose model has moved on.
pub fn stale_line(now: u64, from: u64, changed_parts: usize) -> String {
    let head = if now > from { format!("The model is now rev {now}") } else { "The steps have changed".into() };
    if changed_parts == 0 {
        head
    } else {
        format!("{head} · {} changed", crate::ui::steps::parts(changed_parts))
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

/// "75%".
pub fn zoom_label(points_per_mm: f32) -> String {
    format!("{:.0}%", points_per_mm / MM_AT_100 * 100.0)
}

// ---------------------------------------------------------------------------
// small pieces
// ---------------------------------------------------------------------------

fn muted(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::LABEL).color(theme::INK_MUTED)
}

fn body(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::BODY).color(theme::INK)
}

fn title(text: impl Into<String>) -> RichText {
    RichText::new(text.into()).size(theme::text::TITLE).color(theme::INK)
}

fn sm() -> ultima_egui::Size {
    ultima_egui::Size::Sm
}

/// Name a drawn control for a screen reader and a test.
fn name(response: &Response, role: egui::Role, label: &str, on: bool) {
    let label = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::selected(role, response.enabled(), on, label.clone()));
}

fn glyph(ui: &Ui, glyph: char, rect: Rect, colour: Color32) {
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, glyph, ultima_egui::icon_font(rect.height()), colour);
}

/// A picture in a box, kept to its own shape: the box is filled from the
/// middle, the picture's sides cropped rather than stretched.
fn paint_fitted(painter: &egui::Painter, texture: egui::TextureId, size: egui::Vec2, rect: Rect) {
    let (tw, th) = (size.x.max(1.0), size.y.max(1.0));
    let scale = (rect.width() / tw).min(rect.height() / th);
    let shown = Rect::from_center_size(rect.center(), vec2(tw * scale, th * scale));
    painter.image(texture, shown, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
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
    /// The model's name: "Instructions for Gao Icarus".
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
    let t = ui.painter().layout_no_wrap("Instructions".into(), FontId::proportional(theme::text::BODY), theme::INK);
    let under = match count {
        0 => "No documents for this project yet".to_owned(),
        1 => "1 document for this project".to_owned(),
        n => format!("{n} documents for this project"),
    };
    let u = ui.painter().layout_no_wrap(under, FontId::proportional(theme::text::LABEL), theme::INK_MUTED);
    let top = rect.center().y - (t.size().y + u.size().y + theme::space::XXS) / 2.0;
    let below = top + t.size().y + theme::space::XXS;
    ui.painter().galley(pos2(left, top), t, theme::INK);
    ui.painter().galley(pos2(left, below), u, theme::INK_MUTED);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::HAIRLINE));
}

/// INS-04: the model's documents as cards, and the ways to make one.
pub fn documents(ui: &mut Ui, page: &Documents<'_>) -> Option<DocsAction> {
    let mut action = None;
    let blocked = page.needs_steps.is_some().then_some(NEEDS_STEPS);
    ui.painter().rect_filled(ui.available_rect_before_wrap(), 0, theme::CANVAS);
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
                                RichText::new(format!("Instructions for {}", page.model))
                                    .font(FontId::new(theme::text::TITLE, ultima_egui::family(600)))
                                    .color(theme::INK),
                            );
                            ui.add(
                                egui::Label::new(muted(
                                    "Each document lays out the build steps as pages. Changing steps in BUILD never rewrites a document by itself.",
                                ))
                                .wrap(),
                            );
                        });
                    },
                    |ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        let create = ui
                            .add_enabled(
                                blocked.is_none(),
                                ultima_egui::Button::new("Create from steps").primary().leading_icon(lucide::PLUS),
                            )
                            .tip("A cover, a parts list, then the steps, two to a page")
                            .disabled_tip(blocked.unwrap_or_default());
                        if create.clicked() {
                            action = Some(DocsAction::Create(Template::TwoPerPage));
                        }
                        if ui
                            .add(ultima_egui::Button::new("New blank").secondary())
                            .tip("One empty page to lay out by hand")
                            .clicked()
                        {
                            action = Some(DocsAction::Blank);
                        }
                        let templates = ui
                            .add_enabled(blocked.is_none(), ultima_egui::Button::new("Templates").ghost())
                            .tip("Create from steps with another layout")
                            .disabled_tip(blocked.unwrap_or_default());
                        ultima_egui::dropdown_menu(&templates, 220.0, |ui| {
                            for template in Template::ALL {
                                if ui.add(ultima_egui::Button::new(template.label()).ghost().full_width(true)).clicked() {
                                    action = Some(DocsAction::Create(template));
                                    ui.close();
                                }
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
        .fill(theme::RAISED)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin::same(theme::space::XXL as i8))
        .show(ui, |ui| {
            ui.set_width(440.0);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::XL;
                let (tile, _) = ui.allocate_exact_size(vec2(32.0, 32.0), Sense::hover());
                ui.painter().rect_filled(tile, theme::radius::CARD, theme::SLOT);
                glyph(ui, lucide::BOOK_OPEN, Rect::from_center_size(tile.center(), vec2(16.0, 16.0)), theme::INK);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XS;
                    ui.label(title("Instructions need steps first"));
                    let why = match parts {
                        0 => "This project has no parts yet. Build it in BUILD, split it into steps, then come back.".to_owned(),
                        1 => "This project has one step with its only part in it. Split the build in BUILD > Steps, then come back.".to_owned(),
                        n => format!(
                            "This project has one step with all {} in it. Split the build in BUILD > Steps, then come back.",
                            crate::ui::steps::parts(n)
                        ),
                    };
                    ui.add(egui::Label::new(muted(why)).wrap());
                    ui.add_space(theme::space::MD);
                    if ui
                        .add(ultima_egui::Button::new("Open Steps").secondary().size(sm()))
                        .tip("BUILD, with the Steps panel open")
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
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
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
            name(&response, egui::Role::Button, &format!("Open {}", card.title), false);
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
                        .fill(theme::RAISED)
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
                        glyph(ui, lucide::TRIANGLE_ALERT, rect, theme::WARN);
                        ui.add(egui::Label::new(muted(stale)).wrap());
                    },
                    |ui| {
                        if ui
                            .add(ultima_egui::Button::new("Review changes").ghost().size(sm()))
                            .tip("See what changed in the steps, then keep this revision or update the document")
                            .clicked()
                        {
                            action = Some(DocsAction::Review(card.id));
                        }
                    },
                );
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if ui.add(ultima_egui::Button::new("Open").secondary().size(sm())).clicked() {
                    action = Some(DocsAction::Open(card.id));
                }
                let more = ui.add(ultima_egui::IconButton::new(lucide::ELLIPSIS, "More").size(sm()));
                ultima_egui::dropdown_menu(&more, 180.0, |ui| {
                    if ui.add(ultima_egui::Button::new("Duplicate").ghost().full_width(true)).clicked() {
                        action = Some(DocsAction::Duplicate(card.id));
                        ui.close();
                    }
                    if ui.add(ultima_egui::Button::new("Delete").ghost().full_width(true)).clicked() {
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
    /// The pages as they will print. Next part.
    Preview,
}

impl Mode {
    pub const ALL: [Self; 3] = [Self::Steps, Self::Pages, Self::Preview];

    pub fn label(self) -> &'static str {
        match self {
            Self::Steps => "Steps",
            Self::Pages => "Pages",
            Self::Preview => "Preview",
        }
    }
}

/// What the document bar shows.
#[derive(Debug, Clone, PartialEq)]
pub struct Bar<'a> {
    /// "Gao Icarus · Full build".
    pub title: &'a str,
    /// "English · 64 pages · from rev 16 · saved".
    pub meta: &'a str,
    pub mode: Mode,
    pub template: Template,
    pub preset: PagePreset,
    /// Pages: how large the page is drawn.
    pub zoom: Option<f32>,
}

/// What the document bar asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BarAction {
    /// Back to the documents.
    Back,
    Mode(Mode),
    Template(Template),
    Preset(PagePreset),
}

/// The bar over the centre: back, the document and where it came from, the
/// mode, the layout and paper while on Pages, and Export….
pub fn doc_bar(ui: &mut Ui, bar: &Bar<'_>) -> Option<BarAction> {
    let mut action = None;
    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), BAR), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, Stroke::new(1.0, theme::HAIRLINE));
    let mut row = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect.shrink2(vec2(theme::space::MD, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let ui = &mut row;
    ui.spacing_mut().item_spacing.x = theme::space::SM;
    if ui
        .add(ultima_egui::IconButton::new(lucide::ARROW_LEFT, "All documents").size(sm()))
        .tip("All documents for this project")
        .clicked()
    {
        action = Some(BarAction::Back);
    }
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XXS;
        ui.set_max_width(if bar.mode == Mode::Pages { 150.0 } else { 260.0 });
        ui.add(egui::Label::new(body(bar.title)).truncate());
        ui.add(egui::Label::new(muted(bar.meta)).truncate());
    });
    ui.add_space(theme::space::XL);
    // Steps | Pages | Preview. Preview comes with export.
    let mut mode = bar.mode;
    ui.scope(|ui| {
        ui.set_width(150.0);
        theme::segmented(ui, &mut mode, &[Mode::Steps, Mode::Pages], Mode::label);
    });
    let _ = ui
        .add_enabled(false, ultima_egui::Button::new("Preview").ghost().size(sm()))
        .disabled_tip(PREVIEW_LATER);
    if mode != bar.mode {
        action = Some(BarAction::Mode(mode));
    }
    if bar.mode == Mode::Pages {
        ui.add_space(theme::space::XS);
        let layout = select_button(ui, None, bar.template.label(), "Layout template");
        let layout = layout.tip("How many steps share a page");
        ultima_egui::dropdown_menu(&layout, 200.0, |ui| {
            for template in Template::ALL {
                if ui.add(ultima_egui::Button::new(template.label()).ghost().full_width(true)).clicked() {
                    action = Some(BarAction::Template(template));
                    ui.close();
                }
            }
        });
        let paper_size = select_button(ui, None, &bar.preset.label(), "Page size");
        let paper_size = paper_size.tip("The paper the pages are laid out on");
        ultima_egui::dropdown_menu(&paper_size, 200.0, |ui| {
            for preset in PagePreset::choices() {
                let preset = PagePreset { margin_mm: bar.preset.margin_mm, ..preset };
                if ui.add(ultima_egui::Button::new(preset.label()).ghost().full_width(true)).clicked() {
                    action = Some(BarAction::Preset(preset));
                    ui.close();
                }
            }
        });
        if let Some(zoom) = bar.zoom {
            ui.label(muted(zoom_label(zoom)));
        }
    }
    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        let _ = ui
            .add_enabled(false, ultima_egui::Button::new("Export…").secondary().leading_icon(lucide::DOWNLOAD).size(sm()))
            .disabled_tip(EXPORT_LATER);
    });
    action
}

/// The quiet line over the model in Steps: what the step adds, and how the
/// steps before it are drawn.
pub fn chip(ui: &mut Ui, text: &str) {
    egui::Frame::NONE
        .fill(theme::PANEL)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin::symmetric(theme::space::XL as i8, theme::space::XS as i8))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::INK));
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
    dock_title(ui, "Step outline", |ui| {
        if ui
            .add_enabled(
                footer.new_section.is_none(),
                ultima_egui::IconButton::new(lucide::PLUS, "New section at this step").size(sm()),
            )
            .tip("Start a new section at the current step")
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
                        ui.painter().hline(row.rect.x_range(), y, Stroke::new(2.0, theme::ACCENT));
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
    foot.painter().hline(footer_rect.x_range(), footer_rect.top() + 0.5, Stroke::new(1.0, theme::HAIRLINE));
    foot.add_space(theme::space::XL);
    foot.spacing_mut().item_spacing.x = theme::space::XS;
    for (label, blocked, tip, asked) in [
        ("Split", footer.split, "Move the upper half of this step's parts to a new step after it", OutlineAction::Split),
        ("Merge", footer.merge, "Bring the next step's parts into this one", OutlineAction::Merge),
        ("New section", footer.new_section, "Start a new section at this step", OutlineAction::NewSection),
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
        ui.painter().rect_filled(rect, theme::radius::ITEM, theme::HOVER);
    }
    let ink = theme::INK;
    let icon = theme::metric::ICON_SM;
    let mut x = rect.left() + theme::space::XS;
    let chevron = Rect::from_min_size(pos2(x, rect.center().y - icon / 2.0), vec2(icon, icon));
    glyph(ui, if section.open { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT }, chevron, theme::INK_MUTED);
    x = chevron.right() + theme::space::SM;
    let mark = Rect::from_min_size(pos2(x, rect.center().y - icon / 2.0), vec2(icon, icon));
    glyph(ui, if section.submodel { lucide::COMPONENT } else { lucide::LAYERS }, mark, ink);
    x = mark.right() + theme::space::SM;
    let steps = range(section.first, section.last);
    let right = ui.painter().layout_no_wrap(steps.clone(), FontId::proportional(theme::text::LABEL), theme::INK_MUTED);
    let right_x = rect.right() - theme::space::SM - right.size().x;
    ui.painter().galley(pos2(right_x, rect.center().y - right.size().y / 2.0), right, theme::INK_MUTED);
    let label = if section.submodel { format!("{} · submodel", section.name) } else { section.name.clone() };
    let galley = theme::fitted(ui, &label, (right_x - theme::space::SM - x).max(0.0), ink);
    ui.painter().galley(pos2(x, rect.center().y - galley.size().y / 2.0), galley, ink);
    name(&response, egui::Role::Button, &format!("{label} · steps {steps}"), section.open);
    response
}

/// A step's row: grip, number and name, and what it adds.
fn step_row(ui: &mut Ui, step: &OutlineStep) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::ROW), Sense::click_and_drag());
    let fill = match (step.current, response.hovered()) {
        (true, true) => Some(theme::PRESSED),
        (true, false) => Some(theme::SELECTED),
        (false, true) => Some(theme::HOVER),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, theme::radius::ITEM, fill);
    }
    let icon = theme::metric::ICON_SM;
    let grip = Rect::from_min_size(pos2(rect.left() + theme::space::XL + theme::space::XS, rect.center().y - icon / 2.0), vec2(icon, icon));
    glyph(ui, lucide::GRIP_VERTICAL, grip, theme::INK_MUTED);
    let x = grip.right() + theme::space::SM;
    let ink = if step.current || response.hovered() { theme::INK } else { theme::INK_MUTED };

    let adds = format!("+{}", step.adds);
    let adds_galley = ui.painter().layout_no_wrap(adds.clone(), FontId::proportional(theme::text::LABEL), theme::INK_MUTED);
    let mut right = rect.right() - theme::space::SM - adds_galley.size().x;
    ui.painter().galley(pos2(right, rect.center().y - adds_galley.size().y / 2.0), adds_galley, theme::INK_MUTED);
    if step.warn {
        let warn = Rect::from_min_size(pos2(right - theme::space::XS - icon, rect.center().y - icon / 2.0), vec2(icon, icon));
        glyph(ui, lucide::TRIANGLE_ALERT, warn, theme::WARN);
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
    /// The note box's own text.
    pub note: &'a mut String,
}

/// What the step's properties asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepPropsAction {
    /// Go to this step in BUILD.
    EditInBuild,
    /// The camera as it is now becomes the step's view.
    SaveView,
    /// Forget the step's view: pictures frame the model themselves.
    ClearView,
    DimEarlier(bool),
    HighlightNew(bool),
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
        ui.label(muted(format!("{} section · +{}", props.section, crate::ui::steps::parts(props.adds))));

        group_label(ui, "");
        egui::Sides::new().show(
            ui,
            |ui| {
                ui.label(muted(format!("New parts · {}", props.adds)));
            },
            |ui| {
                if ui
                    .add(ultima_egui::Button::new("Edit in BUILD").ghost().size(sm()))
                    .tip("Change which parts this step adds, in BUILD")
                    .clicked()
                {
                    action = Some(StepPropsAction::EditInBuild);
                }
            },
        );
        if props.parts.is_empty() {
            crate::ui::empty_note(ui, "This step adds nothing yet.");
        } else {
            part_tiles(ui, &props.parts[..props.parts.len().min(TILES)]);
            if props.parts.len() > TILES {
                ui.label(muted(format!("and {} more kinds", props.parts.len() - TILES)));
            }
        }

        group_label(ui, "View");
        labelled(ui, "Camera", |ui| {
            let text = if props.view_saved { "Step view · saved" } else { "Framed to fit" };
            let camera = select_button(ui, Some(lucide::VIDEO), text, "Camera");
            ultima_egui::dropdown_menu(&camera, 220.0, |ui| {
                let label = if props.view_saved { "Save this view again" } else { "Save this view" };
                if ui
                    .add(ultima_egui::Button::new(label).ghost().full_width(true))
                    .tip("The step's picture is taken from where the viewport looks now")
                    .clicked()
                {
                    action = Some(StepPropsAction::SaveView);
                    ui.close();
                }
                if ui
                    .add_enabled(props.view_saved, ultima_egui::Button::new("Frame to fit").ghost().full_width(true))
                    .tip("Forget the saved view; the picture frames the model by itself")
                    .disabled_tip("Already framed to fit")
                    .clicked()
                {
                    action = Some(StepPropsAction::ClearView);
                    ui.close();
                }
            });
        });
        labelled(ui, "Background", |ui| {
            let text = if props.dim_earlier { "Earlier steps dimmed" } else { "Earlier steps as built" };
            let background = select_button(ui, None, text, "Background");
            ultima_egui::dropdown_menu(&background, 220.0, |ui| {
                for (label, dim) in [("Earlier steps dimmed", true), ("Earlier steps as built", false)] {
                    if ui.add(ultima_egui::Button::new(label).ghost().full_width(true)).clicked() {
                        action = Some(StepPropsAction::DimEarlier(dim));
                        ui.close();
                    }
                }
            });
        });

        group_label(ui, "Show");
        let mut highlight = props.highlight_new;
        if ui
            .add(ultima_egui::Switch::new(&mut highlight, "Highlight new parts"))
            .tip("Mark what this step adds, in the viewport")
            .changed()
        {
            action = Some(StepPropsAction::HighlightNew(highlight));
        }

        group_label(ui, "Note");
        if ui
            .add(ultima_egui::TextArea::new(props.note).hint("What the builder should know at this step").rows(3))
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
            theme::INK_MUTED,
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
                ui.painter().rect_filled(square, theme::radius::ITEM, theme::RAISED);
                if let Some(texture) = part.picture {
                    paint_fitted(ui.painter(), texture, vec2(1.0, 1.0), square.shrink(2.0));
                }
                ui.painter().text(
                    pos2(square.center().x, square.bottom() + 2.0),
                    Align2::CENTER_TOP,
                    format!("{}x", part.count),
                    FontId::proportional(theme::text::LABEL),
                    theme::INK_MUTED,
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

/// A step block's parts box: each part's picture and how many.
pub type Callout = Vec<(Option<egui::TextureId>, usize)>;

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
    },
    Text { text: String, pt: f32 },
    PartsList { parts: Callout },
    Image { picture: Picture },
    Arrow { from: [f32; 2], to: [f32; 2] },
    /// A step the model no longer has.
    Missing,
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
}

/// The step number's height on paper.
const NUMBER_MM: f32 = 13.0;
/// A part's tile in a parts box, and the count under it.
const PART_MM: f32 = 12.0;
const COUNT_MM: f32 = 4.0;
const PAD_MM: f32 = 2.5;
/// At most this many rows of parts in a step's box.
const CALLOUT_ROWS: usize = 3;

/// Where a step block's pieces go, in millimetres on the page.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StepLayout {
    pub number: Option<RectMm>,
    pub callout: Option<RectMm>,
    /// Parts per row in the box.
    pub columns: usize,
    pub picture: RectMm,
}

/// Lay out a step block: the number at the top left, the parts box beside
/// it, above or down the side as `style` says, and the picture in the rest.
pub fn step_layout(rect: RectMm, style: &BlockStyle, number: usize, parts: usize) -> StepLayout {
    let number_w = if style.show_number { NUMBER_MM * 0.62 * number.to_string().len() as f32 + 1.0 } else { 0.0 };
    let number_rect = style.show_number.then(|| RectMm::new(rect.x, rect.y, number_w, NUMBER_MM));
    let parts = if style.show_parts { parts } else { 0 };
    let cell = PART_MM + PAD_MM;
    let callout_box = |max_w: f32| -> (RectMm, usize) {
        let columns = (((max_w - PAD_MM) / cell).floor() as usize).clamp(1, parts.max(1));
        let rows = parts.div_ceil(columns).min(CALLOUT_ROWS);
        let w = columns as f32 * cell + PAD_MM;
        let h = rows as f32 * (PART_MM + COUNT_MM + PAD_MM) + PAD_MM;
        (RectMm::new(0.0, 0.0, w, h), columns)
    };
    let gap = 3.0;
    let (callout, columns) = if parts == 0 {
        (None, 0)
    } else {
        match style.parts_at {
            CalloutAt::TopLeft => {
                let x = rect.x + if style.show_number { number_w + gap } else { 0.0 };
                let (b, c) = callout_box(rect.x + rect.w - x);
                (Some(RectMm { x, y: rect.y, ..b }), c)
            }
            CalloutAt::Top => {
                let y = rect.y + if style.show_number { NUMBER_MM + gap } else { 0.0 };
                let (b, c) = callout_box(rect.w);
                (Some(RectMm { x: rect.x + (rect.w - b.w) / 2.0, y, ..b }), c)
            }
            CalloutAt::Left => {
                let y = rect.y + if style.show_number { NUMBER_MM + gap } else { 0.0 };
                let (b, c) = callout_box((rect.w * 0.3).max(cell + PAD_MM));
                (Some(RectMm { x: rect.x, y, ..b }), c)
            }
        }
    };
    let top = [number_rect, callout.filter(|_| style.parts_at != CalloutAt::Left)]
        .iter()
        .flatten()
        .map(|r| r.y + r.h)
        .fold(rect.y, f32::max);
    let picture = match (style.parts_at, callout) {
        (CalloutAt::Left, Some(c)) => {
            let x = c.x + c.w + gap;
            RectMm::new(x, rect.y, rect.x + rect.w - x, rect.h)
        }
        _ => {
            let y = if top > rect.y { top + gap } else { rect.y };
            RectMm::new(rect.x, y, rect.w, rect.y + rect.h - y)
        }
    };
    StepLayout { number: number_rect, callout, columns, picture: RectMm { w: picture.w.max(1.0), h: picture.h.max(1.0), ..picture } }
}

/// Where a sheet of this size sits in an area: as large as fits with a
/// margin round it, centred.
pub fn sheet_rect(area: Rect, size_mm: (f32, f32), margin: f32) -> Rect {
    let (w, h) = (size_mm.0.max(1.0), size_mm.1.max(1.0));
    let scale = ((area.width() - 2.0 * margin) / w).min((area.height() - 2.0 * margin) / h).max(0.01);
    Rect::from_center_size(area.center(), vec2(w * scale, h * scale))
}

/// A sheet painted into `rect`. `detail` off draws only the shapes — for a
/// thumbnail, where words would be specks.
pub fn paint_sheet(painter: &egui::Painter, rect: Rect, sheet: &SheetView, detail: bool) {
    let scale = rect.width() / sheet.size_mm.0.max(1.0);
    let at = |x: f32, y: f32| pos2(rect.left() + x * scale, rect.top() + y * scale);
    let to_screen = |r: RectMm| Rect::from_min_size(at(r.x, r.y), vec2(r.w * scale, r.h * scale));
    painter.rect_filled(rect, 2.0, paper::SHEET);
    for block in &sheet.blocks {
        let area = to_screen(block.rect);
        match &block.what {
            BlockWhat::Step { number, style, parts, picture } => {
                let layout = step_layout(block.rect, style, *number, parts.len());
                paint_picture(painter, to_screen(layout.picture), *picture);
                if let Some(n) = layout.number {
                    let r = to_screen(n);
                    if detail {
                        painter.text(r.left_top(), Align2::LEFT_TOP, number.to_string(), FontId::proportional(r.height() * 1.15), paper::INK);
                    } else {
                        painter.rect_filled(r.shrink(r.height() * 0.15), 1.0, paper::INK);
                    }
                }
                if let Some(c) = layout.callout {
                    paint_callout(painter, to_screen(c), parts, layout.columns, scale, detail);
                }
            }
            BlockWhat::Text { text, pt } => {
                // A point is 0.3528 mm.
                let size = (pt * 0.3528 * scale).max(1.0);
                if detail {
                    painter.text(area.left_top(), Align2::LEFT_TOP, text, FontId::proportional(size), paper::INK);
                } else {
                    let w = (text.len() as f32 * size * 0.5).min(area.width());
                    painter.rect_filled(Rect::from_min_size(area.min, vec2(w, size * 0.7)), 1.0, paper::INK_MUTED);
                }
            }
            BlockWhat::PartsList { parts } => {
                let columns = ((block.rect.w - PAD_MM) / (PART_MM + PAD_MM * 2.0)).floor().max(1.0) as usize;
                let rows = ((block.rect.h - PAD_MM) / (PART_MM + COUNT_MM + PAD_MM * 2.0)).floor().max(1.0) as usize;
                let shown = &parts[..parts.len().min(columns * rows)];
                paint_parts_grid(painter, area, shown, columns, scale, PAD_MM * 2.0, detail);
            }
            BlockWhat::Image { picture } => paint_picture(painter, area, *picture),
            BlockWhat::Arrow { from, to } => {
                painter.arrow(at(from[0], from[1]), at(to[0], to[1]) - at(from[0], from[1]), Stroke::new((0.6 * scale).max(1.0), paper::INK));
            }
            BlockWhat::Missing => {
                painter.rect_stroke(area, 2.0, Stroke::new(1.0, paper::CALLOUT_EDGE), StrokeKind::Inside);
                if detail {
                    painter.text(area.center(), Align2::CENTER_CENTER, "This step is no longer in the model", FontId::proportional(theme::text::LABEL), paper::INK_MUTED);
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

fn paint_picture(painter: &egui::Painter, rect: Rect, picture: Picture) {
    match picture {
        Picture::Ready(texture, size) => paint_fitted(painter, texture, size, rect),
        Picture::Pending => {
            painter.rect_filled(rect, 2.0, paper::PENDING);
        }
    }
}

/// A step's parts box: light grey, the parts on dark tiles, "Nx" under each.
fn paint_callout(painter: &egui::Painter, rect: Rect, parts: &Callout, columns: usize, scale: f32, detail: bool) {
    painter.rect(rect, 2.0 * scale.min(2.0), paper::CALLOUT, Stroke::new(1.0, paper::CALLOUT_EDGE), StrokeKind::Inside);
    let shown = &parts[..parts.len().min(columns * CALLOUT_ROWS)];
    paint_parts_grid(painter, rect, shown, columns.max(1), scale, PAD_MM, detail);
}

fn paint_parts_grid(painter: &egui::Painter, rect: Rect, parts: &[(Option<egui::TextureId>, usize)], columns: usize, scale: f32, pad: f32, detail: bool) {
    let tile = PART_MM * scale;
    for (i, (texture, count)) in parts.iter().enumerate() {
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
                FontId::proportional((COUNT_MM * 0.8 * scale).max(6.0)),
                paper::INK,
            );
        }
    }
}

/// What a click on the canvas asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CanvasAction {
    /// A block was clicked, or the paper round the blocks (`None`).
    Select(Option<BlockId>),
}

/// INS-06's centre: the page as white paper at its real shape on the dark
/// canvas. A click on a block selects it — an orange outline with handles —
/// and a click anywhere else lets go. Returns the zoom too: points per mm.
pub fn canvas(ui: &mut Ui, sheet: &SheetView, selected: Option<BlockId>) -> (Option<CanvasAction>, f32) {
    let (area, response) = ui.allocate_exact_size(ui.available_size(), Sense::click());
    ui.painter().rect_filled(area, 0, theme::CANVAS);
    let rect = sheet_rect(area, sheet.size_mm, CANVAS_MARGIN);
    // The sheet lifts off the canvas by a hairline, not a shadow.
    ui.painter().rect_stroke(rect.expand(1.0), 2.0, Stroke::new(1.0, theme::HAIRLINE), StrokeKind::Outside);
    paint_sheet(ui.painter(), rect, sheet, true);
    let scale = rect.width() / sheet.size_mm.0.max(1.0);
    let to_screen =
        |r: RectMm| Rect::from_min_size(pos2(rect.left() + r.x * scale, rect.top() + r.y * scale), vec2(r.w * scale, r.h * scale));

    let mut action = None;
    // The blocks, as things a screen reader can name and a test can click.
    for (index, block) in sheet.blocks.iter().enumerate() {
        let r = to_screen(block.rect);
        let hit = ui.interact(r, ui.scope_id().with(("litor.manual.block", block.id.0)), Sense::click());
        let label = match &block.what {
            BlockWhat::Step { number, .. } => format!("Step {number} block"),
            BlockWhat::Text { text, .. } => format!("Text · {text}"),
            BlockWhat::PartsList { .. } => "Parts list".into(),
            BlockWhat::Image { .. } => "Picture".into(),
            BlockWhat::Arrow { .. } => "Arrow".into(),
            BlockWhat::Missing => format!("Block {} · step gone", index + 1),
        };
        let on = selected == Some(block.id);
        name(&hit, egui::Role::Button, &label, on);
        if hit.hovered() && !on {
            ui.painter().rect_stroke(r, 1.0, Stroke::new(1.0, theme::EDGE), StrokeKind::Outside);
        }
        if on {
            ui.painter().rect_stroke(r, 0.0, Stroke::new(1.5, theme::ACCENT), StrokeKind::Outside);
            for corner in [r.left_top(), r.right_top(), r.left_bottom(), r.right_bottom()] {
                let handle = Rect::from_center_size(corner, vec2(7.0, 7.0));
                ui.painter().rect(handle, 1.0, paper::SHEET, Stroke::new(1.5, theme::ACCENT), StrokeKind::Inside);
            }
        }
        if hit.clicked() {
            action = Some(CanvasAction::Select(Some(block.id)));
        }
    }
    if response.clicked() {
        action = Some(CanvasAction::Select(None));
    }
    (action, scale)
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

/// Pages under a heading: "Front", "Body · steps 8-12".
#[derive(Debug, Clone, PartialEq)]
pub struct PageGroup {
    pub title: String,
    pub pages: Vec<PageThumb>,
}

/// INS-06's left dock: every page as a small sheet, grouped by section, with
/// its number. Returns the page clicked.
pub fn page_list(ui: &mut Ui, total: usize, groups: &[PageGroup]) -> Option<PageId> {
    let mut picked = None;
    dock_title(ui, &format!("Pages · {total}"), |_| {});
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
            Stroke::new(2.0, theme::ACCENT)
        } else if response.hovered() {
            Stroke::new(1.0, theme::EDGE)
        } else {
            Stroke::new(1.0, theme::HAIRLINE)
        };
        ui.painter().rect_stroke(sheet, 2.0, edge, StrokeKind::Outside);
        let ink = if page.selected { theme::INK } else { theme::INK_MUTED };
        let galley = theme::fitted(ui, &page.caption, width, ink);
        ui.painter().galley(pos2(sheet.left(), sheet.bottom() + theme::space::XS), galley, ink);
    }
    name(&response, egui::Role::Tab, &format!("Page {}", page.caption), page.selected);
    response
}

// ---------------------------------------------------------------------------
// a block's properties (INS-06, right)
// ---------------------------------------------------------------------------

/// The selected block, as the right dock shows it.
pub struct BlockProps<'a> {
    pub kind: &'static str,
    /// "Page 10 · right half".
    pub place: String,
    /// A step block's step: its number and title.
    pub step: Option<(StepId, String)>,
    /// Every step, to choose another.
    pub steps: &'a [(StepId, String)],
    /// The step has a saved view.
    pub view_saved: bool,
    pub show_parts: bool,
    pub show_number: bool,
    pub parts_at: CalloutAt,
    pub size_mm: (f32, f32),
    /// A text block's words.
    pub text: Option<&'a mut String>,
}

/// What a block's properties asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum BlockAction {
    Step(StepId),
    /// Go to the step in Steps, to look at it from somewhere else.
    AdjustCamera,
    ShowParts(bool),
    ShowNumber(bool),
    PartsAt(CalloutAt),
    Size(f32, f32),
    /// The text box was left.
    Text,
}

/// INS-06's right dock with a block selected.
pub fn block_props(ui: &mut Ui, props: BlockProps<'_>) -> Option<BlockAction> {
    use crate::ui::inspector::group_label;
    let mut action = None;
    ui.add_space(theme::space::XL);
    crate::ui::parts::padded(ui, |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XS;
        ui.label(title(props.kind));
        ui.label(muted(&props.place));

        if let Some((current, current_title)) = &props.step {
            group_label(ui, "Shows");
            labelled(ui, "Step", |ui| {
                let pick = select_button(ui, Some(lucide::LIST_ORDERED), current_title, "Step");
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

            group_label(ui, "Picture");
            labelled(ui, "Camera", |ui| {
                ui.label(body(if props.view_saved { "Step view" } else { "Framed to fit" }));
            });
            if ui
                .add(ultima_egui::Button::new("Adjust camera…").secondary().leading_icon(lucide::ROTATE_3D).size(sm()))
                .tip("Open this step in Steps, turn the model and save the view")
                .clicked()
            {
                action = Some(BlockAction::AdjustCamera);
            }

            group_label(ui, "Parts box");
            ui.spacing_mut().item_spacing.y = theme::space::MD;
            let mut parts = props.show_parts;
            if ui.add(ultima_egui::Switch::new(&mut parts, "Show new parts")).changed() {
                action = Some(BlockAction::ShowParts(parts));
            }
            let mut number = props.show_number;
            if ui.add(ultima_egui::Switch::new(&mut number, "Show step number")).changed() {
                action = Some(BlockAction::ShowNumber(number));
            }
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            labelled(ui, "Position", |ui| {
                let mut at = props.parts_at;
                ui.set_width(ui.available_width().min(180.0));
                if theme::segmented(ui, &mut at, &CalloutAt::ALL, CalloutAt::label) {
                    action = Some(BlockAction::PartsAt(at));
                }
            });
        }

        if let Some(text) = props.text {
            group_label(ui, "Text");
            if ui.add(ultima_egui::TextInput::new(text).hint("Words on the page").id_salt("litor.manual.text")).lost_focus() {
                action = Some(BlockAction::Text);
            }
        }

        group_label(ui, "Size");
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            let (mut w, mut h) = props.size_mm;
            let changed_w = ui
                .add(crate::ui::kit::DragValue::new(&mut w).range(10.0..=400.0).prefix("W ").suffix(" mm").max_decimals(0))
                .changed();
            let changed_h = ui
                .add(crate::ui::kit::DragValue::new(&mut h).range(10.0..=400.0).prefix("H ").suffix(" mm").max_decimals(0))
                .changed();
            if changed_w || changed_h {
                action = Some(BlockAction::Size(w, h));
            }
        });

        ui.add_space(theme::space::XL);
        ui.add(egui::Label::new(muted("Moving parts between steps happens in Steps or BUILD, not on the page.")).wrap());
    });
    action
}

/// INS-06's right dock with nothing selected: the page itself.
pub fn page_props(ui: &mut Ui, page: &str, layout: &str, blocks: usize) {
    ui.add_space(theme::space::XL);
    crate::ui::parts::padded(ui, |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::XS;
        ui.label(title(page));
        ui.label(muted(layout));
        crate::ui::inspector::group_label(ui, "On this page");
        ui.label(body(match blocks {
            0 => "Nothing yet".to_owned(),
            1 => "1 block".to_owned(),
            n => format!("{n} blocks"),
        }));
        ui.add_space(theme::space::XL);
        ui.add(egui::Label::new(muted("Click a block on the page to change what it shows.")).wrap());
    });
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
        format!("Review changes from rev {} to rev {}", view.from, view.now)
    } else {
        "Review changes to the steps".to_owned()
    };
    let under = format!(
        "The document still shows {}. Nothing updates until you approve it.",
        if view.from == 0 { "the model as it was".to_owned() } else { format!("rev {}", view.from) }
    );
    let keep = if view.from == 0 { "Keep as it is".to_owned() } else { format!("Keep rev {}", view.from) };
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
                        glyph(ui, lucide::INFO, Rect::from_center_size(rect.center(), vec2(14.0, 14.0)), theme::INK_MUTED);
                        ui.add(egui::Label::new(muted(line)).wrap());
                    });
                }
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new("Update document").primary()).clicked() {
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

/// One thing the checks found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub text: String,
    /// The step it is about, to go to.
    pub step: Option<StepId>,
}

/// The Validation tab: each thing found, and Show to go to its step.
pub fn checks(ui: &mut Ui, found: &[Check]) -> Option<StepId> {
    if found.is_empty() {
        crate::ui::empty_note(ui, "Nothing to fix: every step has parts and a page.");
        return None;
    }
    let mut picked = None;
    egui::ScrollArea::vertical().id_salt("litor.manual.checks").show(ui, |ui| {
        for check in found {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, theme::metric::ICON_SM), Sense::hover());
                glyph(ui, lucide::TRIANGLE_ALERT, rect, theme::WARN);
                ui.label(RichText::new(&check.text).size(theme::text::LABEL).color(theme::INK));
                if let Some(step) = check.step
                    && ui.add(ultima_egui::Button::new("Show").ghost().size(sm())).clicked()
                {
                    picked = Some(step);
                }
            });
        }
    });
    picked
}

#[cfg(test)]
mod tests {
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
}
