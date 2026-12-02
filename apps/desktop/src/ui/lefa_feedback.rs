//! LEFA feedback and the exports to LEFA, drawn: the Feedback drawer (LF-11,
//! 11b) with its threads, filter and detail (LF-12, 12b), the pins over the
//! viewport and the new-feedback toast (LF-11c), Add to LEFA for photos
//! (LF-17) and the manual (LF-17b), and Get parts on LEFA (LF-18).
//!
//! Drawn here, decided in `app/lefa/feedback.rs`: each function takes what
//! it shows and returns what was pressed.
//!
//! The calm rules hold: grey chrome; the selected pin and a dialog's primary
//! button are the only orange; amber only as the needs-review dot beside
//! words; unread is weight and a white dot, never a colour.

use egui::{Align, Color32, Layout, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use ultima_egui::icons as lucide;

use crate::app::lefa::feedback::threads::{Counts, Filter};
use crate::app::lefa::feedback::wanted::{Scope, Tally};
use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::dialogs;
use crate::ui::kit::Tip;
use litor_lefa::MediaTarget;

// ---------------------------------------------------------------------------
// small pieces
// ---------------------------------------------------------------------------

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body(text: &str) -> RichText {
    RichText::new(text).size(theme::text::BODY).color(theme::ink())
}

fn strong(text: &str) -> RichText {
    RichText::new(text).font(egui::FontId::new(theme::text::BODY, ultima_egui::family(600))).color(theme::ink())
}

fn heading(text: &str) -> RichText {
    RichText::new(text).font(egui::FontId::new(theme::text::TITLE, ultima_egui::family(600))).color(theme::ink())
}

/// A glyph in a box of `size`, centred on the line.
fn glyph(ui: &mut Ui, icon: char, size: f32, ink: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(size, size.max(16.0)), Sense::hover());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(size), ink);
}

/// A small dot in front of words.
fn dot(ui: &mut Ui, ink: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(6.0, 16.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.0, ink);
}

/// A line that says what went wrong: a red dot, then words.
fn error_line(ui: &mut Ui, text: &str) {
    crate::ui::lefa::error_line(ui, text);
}

/// An icon and muted words, wrapped.
fn note(ui: &mut Ui, icon: char, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        glyph(ui, icon, theme::metric::ICON_SM, theme::ink_muted());
        ui.add(egui::Label::new(muted(text)).wrap());
    });
}

/// "Open on LEFA" and its arrow: words that read as a link.
fn web_link(ui: &mut Ui, text: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(text).ghost().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK))
}

fn icon_button(ui: &mut Ui, icon: char, label: &str) -> egui::Response {
    ui.add(ultima_egui::IconButton::new(icon, label).size(ultima_egui::Size::Sm)).tip(label)
}

/// The avatar: a name's first letter on a grey disc.
fn avatar(ui: &mut Ui, name: &str) {
    let size = 20.0;
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), Sense::hover());
    ui.painter().circle(rect.center(), size / 2.0, theme::raised(), Stroke::new(1.0, theme::hairline_colour()));
    let letter: String = name.trim_start_matches('@').chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
}

// ---------------------------------------------------------------------------
// pins (FeedbackPin)
// ---------------------------------------------------------------------------

/// How a pin is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PinLook {
    /// White with a dark number.
    Open,
    /// The thread in focus: the one orange pin.
    Selected,
    /// Grey; shown only while Show resolved is on.
    Resolved,
    /// White, with the amber dot: the part changed or went.
    NeedsReview,
    /// Dashed: LEFA carried it to a newer revision; the spot is approximate.
    Moved,
}

/// A pin's box, its bottom-left corner on the point.
pub fn pin_rect(at: Pos2, number: u32) -> Rect {
    let w = if number >= 100 { 26.0 } else if number >= 10 { 20.0 } else { 18.0 };
    Rect::from_min_max(egui::pos2(at.x, at.y - 18.0), egui::pos2(at.x + w, at.y))
}

/// Paint one pin. The point it marks is its bottom-left corner.
pub fn paint_pin(painter: &egui::Painter, at: Pos2, number: u32, look: PinLook, hovered: bool) {
    let rect = pin_rect(at, number);
    let radius = egui::CornerRadius { nw: 6, ne: 6, se: 6, sw: 1 };
    let (fill, ink) = match look {
        PinLook::Selected => (theme::accent(), theme::canvas()),
        PinLook::Resolved => (theme::raised(), theme::ink_muted()),
        PinLook::Moved => (theme::canvas(), theme::ink()),
        PinLook::Open | PinLook::NeedsReview => (theme::ink(), theme::canvas()),
    };
    let fill = if hovered && look != PinLook::Selected { fill.gamma_multiply(0.85) } else { fill };
    painter.rect_filled(rect.translate(vec2(0.0, 1.0)), radius, Color32::from_black_alpha(90));
    painter.rect_filled(rect, radius, fill);
    match look {
        PinLook::Moved => {
            // Dashed: the spot is LEFA's best guess.
            let r = rect.shrink(0.5);
            let corners = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
            for pair in corners.windows(2) {
                painter.extend(egui::Shape::dashed_line(pair, Stroke::new(1.0, theme::ink()), 3.0, 2.0));
            }
        }
        PinLook::Resolved => {
            painter.rect_stroke(rect, radius, Stroke::new(1.0, theme::edge()), StrokeKind::Inside);
        }
        _ => {}
    }
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        number.to_string(),
        egui::FontId::new(theme::text::LABEL, ultima_egui::family(600)),
        ink,
    );
    if look == PinLook::NeedsReview {
        let c = rect.right_top() + vec2(-1.0, 1.0);
        painter.circle(c, 4.0, theme::warn(), Stroke::new(1.5, theme::canvas()));
    }
}

/// A pin as a control over the viewport: drawn, named, clickable.
pub fn pin(ui: &mut Ui, at: Pos2, number: u32, look: PinLook) -> egui::Response {
    let rect = pin_rect(at, number);
    let response = ui.interact(rect, ui.scope_id().with(("litor.feedback.pin", number)), Sense::click());
    paint_pin(ui.painter(), at, number, look, response.hovered());
    let label = tf("Feedback #{n}", &[("n", &number)]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------------------------------------------------------------------------
// the drawer (LF-11, 11b, 11c, 12, 12b)
// ---------------------------------------------------------------------------

/// What the drawer shows.
#[derive(Debug, Clone, Default)]
pub struct DrawerView {
    /// "Voltron".
    pub project: String,
    /// The line under the title: "Voltron · from LEFA".
    pub under: String,
    pub body: Body,
    /// The line pinned to the bottom.
    pub footer: String,
    /// Refresh and Open on LEFA are offered.
    pub linked: bool,
    /// Feedback is being read.
    pub loading: bool,
}

/// The drawer's body.
#[derive(Debug, Clone, Default)]
pub enum Body {
    /// No LEFA account on this machine.
    #[default]
    SignedOut,
    /// Signed in; this model has no project.
    NotLinked,
    /// Linked by another LEFA account: its handle (empty when not kept).
    OtherAccount(String),
    /// Linked, and nobody has commented.
    Empty,
    List(ListView),
    Detail(Box<DetailView>),
}

/// The list of threads.
#[derive(Debug, Clone, Default)]
pub struct ListView {
    pub counts: Counts,
    pub filter: Filter,
    /// "Updated 2 min ago".
    pub updated: String,
    pub rows: Vec<ThreadRow>,
    /// The last read failed.
    pub error: Option<String>,
    pub show_resolved: bool,
}

/// One thread in the list (FeedbackThread).
#[derive(Debug, Clone, Default)]
pub struct ThreadRow {
    pub id: String,
    pub number: u32,
    pub author: String,
    /// "on v4 · 20 min ago".
    pub meta: String,
    pub body: String,
    /// "Hinge Plate 1 x 2 · Right wing".
    pub part: Option<String>,
    /// "Needs review · part not in this model".
    pub review: Option<String>,
    /// "Written on v3 · you're on v5", when the thread was written on
    /// another revision than this copy's.
    pub elsewhere: Option<String>,
    pub replies: usize,
    pub unread: bool,
    pub resolved: bool,
    pub selected: bool,
}

/// One thread, open (LF-12).
#[derive(Debug, Clone, Default)]
pub struct DetailView {
    pub number: u32,
    /// The part: its name, and "Chest · written on v4".
    pub part: Option<(String, String)>,
    /// LF-12b's sentence, when the thread needs a look.
    pub review: Option<String>,
    /// Waiting for the part it should follow to be clicked.
    pub picking: bool,
    /// The part is in this model: Show in viewport works.
    pub can_show: bool,
    /// The part is gone, and the comment's camera stands somewhere: Show
    /// where it was looks through it. No pin is drawn, because LEFA keeps
    /// no position for a part this model does not have.
    pub show_where: bool,
    /// "Written on v3 · you're on v5".
    pub elsewhere: Option<String>,
    pub author: String,
    pub meta: String,
    pub body: String,
    /// `(author, "you · 1h ago", body)`.
    pub replies: Vec<(String, String, String)>,
    pub resolved: bool,
    /// A reply or a resolve is on its way.
    pub busy: bool,
    pub error: Option<String>,
}

/// What the drawer asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawerAction {
    Close,
    Refresh,
    OpenOnLefa,
    Filter(Filter),
    ShowResolved(bool),
    /// A thread, by comment id.
    Select(String),
    Back,
    ShowInViewport,
    /// Look through the comment's camera, for a pin whose part is gone.
    ShowWhereItWas,
    PickPart,
    CancelPick,
    KeepGeneral,
    SendReply,
    Resolve,
    Reopen,
    Connect,
    Link,
}

const PAD: f32 = 16.0;

/// The Feedback drawer, filling the dock it is given.
pub fn drawer(ui: &mut Ui, view: &DrawerView, reply: &mut String) -> Option<DrawerAction> {
    let mut action = None;
    let detail = matches!(view.body, Body::Detail(_));
    let pad = PAD as i8;

    // The header: title, Refresh, close; the project and Open on LEFA.
    egui::Frame::NONE.inner_margin(egui::Margin { left: pad, right: pad - 4, top: pad, bottom: 8 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_min_height(28.0);
            ui.spacing_mut().item_spacing.x = theme::space::SM;
            if let Body::Detail(d) = &view.body {
                if icon_button(ui, lucide::ARROW_LEFT, t("Back to all feedback")).clicked() {
                    action = Some(DrawerAction::Back);
                }
                ui.label(heading(&tf("Feedback #{n}", &[("n", &d.number)])));
            } else {
                ui.label(heading(t("Feedback")));
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::space::XS;
                if icon_button(ui, lucide::X, t("Close feedback")).clicked() {
                    action = Some(DrawerAction::Close);
                }
                if view.linked && !detail {
                    let refresh = ui
                        .add_enabled(!view.loading, ultima_egui::IconButton::new(lucide::REFRESH_CW, t("Refresh")).size(ultima_egui::Size::Sm))
                        .disabled_tip(t("Reading feedback from LEFA…"));
                    if refresh.clicked() {
                        action = Some(DrawerAction::Refresh);
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            ui.label(muted(&view.under));
            if view.linked && !matches!(view.body, Body::Empty) {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if web_link(ui, t("Open on LEFA")).clicked() {
                        action = Some(DrawerAction::OpenOnLefa);
                    }
                });
            }
        });
    });

    // The footer is pinned to the bottom; the body takes what is left.
    let footer_h = 40.0;
    let body_h = (ui.available_height() - footer_h).max(0.0);
    ui.allocate_ui_with_layout(vec2(ui.available_width(), body_h), Layout::top_down(Align::Min), |ui| {
        ui.set_min_height(body_h);
        ui.set_max_height(body_h);
        match &view.body {
            Body::SignedOut => empty_state(
                ui,
                lucide::LOG_IN,
                t("Feedback lives on LEFA"),
                t("Connect a LEFA account to read comments on your models here."),
                Some((lucide::LOG_IN, t("Connect to LEFA…"), DrawerAction::Connect)),
                &mut action,
            ),
            Body::NotLinked => empty_state(
                ui,
                lucide::LINK,
                &tf("{name} isn't on LEFA yet", &[("name", &view.project)]),
                t("Link it to a LEFA project to read comments here. Nothing is public until you publish."),
                Some((lucide::LINK, t("Link to LEFA…"), DrawerAction::Link)),
                &mut action,
            ),
            Body::OtherAccount(handle) => empty_state(
                ui,
                lucide::LOCK,
                &crate::app::lefa::other_account_words(handle),
                &crate::app::lefa::other_account_hint(handle),
                Some((lucide::LOG_IN, t("Connect to LEFA…"), DrawerAction::Connect)),
                &mut action,
            ),
            Body::Empty => {
                empty_state(
                    ui,
                    lucide::MESSAGE_CIRCLE,
                    t("No feedback yet"),
                    &tf("Comments people write on {name} on LEFA show up here.", &[("name", &view.project)]),
                    None,
                    &mut action,
                );
            }
            Body::List(list) => list_body(ui, list, view.loading, &mut action),
            Body::Detail(d) => detail_body(ui, d, reply, &mut action),
        }
    });

    theme::hairline(ui);
    egui::Frame::NONE.inner_margin(egui::Margin::symmetric(pad, 12)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        note(ui, lucide::INFO, &view.footer);
    });
    action
}

/// Before there is anything to read: why, and the one next step.
fn empty_state(ui: &mut Ui, icon: char, title: &str, words: &str, button: Option<(char, &str, DrawerAction)>, action: &mut Option<DrawerAction>) {
    theme::hairline(ui);
    ui.add_space(64.0);
    ui.vertical_centered(|ui| {
        ui.spacing_mut().item_spacing.y = theme::space::MD;
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(48.0), Sense::hover());
        ui.painter().circle_filled(rect.center(), 24.0, theme::raised());
        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(theme::metric::ICON), theme::ink_muted());
        ui.add_space(theme::space::XS);
        ui.label(body(title));
        ui.allocate_ui(vec2((ui.available_width() - 48.0).max(160.0), 0.0), |ui| {
            ui.vertical_centered(|ui| ui.add(egui::Label::new(muted(words)).wrap()));
        });
        ui.add_space(theme::space::XS);
        match button {
            Some((icon, label, picked)) => {
                if ui.add(ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm).leading_icon(icon)).clicked() {
                    *action = Some(picked);
                }
            }
            None => {
                if web_link(ui, t("Open on LEFA")).clicked() {
                    *action = Some(DrawerAction::OpenOnLefa);
                }
            }
        }
    });
}

/// "Open 7", a pill; the chosen one carries a check.
fn chip(ui: &mut Ui, label: &str, on: bool) -> egui::Response {
    let font = egui::FontId::proportional(theme::text::BODY);
    let galley = ui.painter().layout_no_wrap(label.to_owned(), font, theme::ink());
    let check = if on { theme::metric::ICON_SM + theme::space::SM } else { 0.0 };
    let size = vec2(galley.size().x + check + 2.0 * theme::space::XL, 28.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let fill = if on {
        theme::selected()
    } else if response.hovered() {
        theme::hover()
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect(rect, theme::radius::CARD, fill, Stroke::new(1.0, theme::edge()), StrokeKind::Inside);
    let mut x = rect.left() + theme::space::XL;
    if on {
        ui.painter().text(egui::pos2(x + theme::metric::ICON_SM / 2.0, rect.center().y), egui::Align2::CENTER_CENTER, lucide::CHECK, ultima_egui::icon_font(theme::metric::ICON_SM), theme::ink());
        x += check;
    }
    ui.painter().galley(egui::pos2(x, rect.center().y - galley.size().y / 2.0), galley, theme::ink());
    let name = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The words on a filter chip.
pub fn filter_label(filter: Filter, counts: Counts) -> String {
    let n = counts.of(filter);
    match filter {
        Filter::Open => tf("Open {n}", &[("n", &n)]),
        Filter::Unread => tf("Unread {n}", &[("n", &n)]),
        Filter::NeedsReview => tf("Needs review {n}", &[("n", &n)]),
        Filter::Resolved => tf("Resolved {n}", &[("n", &n)]),
        Filter::All => tf("All {n}", &[("n", &n)]),
    }
}

/// "7 open · 2 unread".
pub fn summary(counts: Counts) -> String {
    tf("{open} open · {unread} unread", &[("open", &counts.open), ("unread", &counts.unread)])
}

fn list_body(ui: &mut Ui, list: &ListView, loading: bool, action: &mut Option<DrawerAction>) {
    let pad = PAD as i8;
    egui::Frame::NONE.inner_margin(egui::Margin { left: pad, right: pad, top: 4, bottom: 12 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_min_height(24.0);
            ui.label(body(&summary(list.counts)));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let words = if loading { t("Reading…") } else { list.updated.as_str() };
                ui.label(muted(words));
            });
        });
        ui.add_space(theme::space::MD);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(theme::space::MD, theme::space::MD);
            for filter in Filter::ALL {
                if chip(ui, &filter_label(filter, list.counts), list.filter == filter).clicked() {
                    *action = Some(DrawerAction::Filter(filter));
                }
            }
        });
        if list.counts.resolved > 0 {
            ui.add_space(theme::space::MD);
            let mut show = list.show_resolved;
            if ui
                .add(ultima_egui::Switch::new(&mut show, t("Show resolved pins")))
                .tip(t("Resolved pins are hidden in the viewport unless this is on"))
                .changed()
            {
                *action = Some(DrawerAction::ShowResolved(show));
            }
        }
        if let Some(error) = &list.error {
            ui.add_space(theme::space::MD);
            error_line(ui, &tf("Could not read feedback — {e}", &[("e", error)]));
        }
    });
    theme::hairline(ui);
    egui::ScrollArea::vertical().id_salt("litor.feedback.list").auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 8, right: 8, top: 8, bottom: 8 }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if list.rows.is_empty() {
                ui.add_space(theme::space::XL);
                ui.vertical_centered(|ui| ui.label(muted(t("Nothing here with this filter."))));
            }
            for row in &list.rows {
                if thread_row(ui, row).clicked() {
                    *action = Some(DrawerAction::Select(row.id.clone()));
                }
            }
        });
    });
}

/// A pin number in its badge, as a list or a detail shows it.
fn badge(ui: &mut Ui, number: u32, look: PinLook) {
    let (rect, _) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::hover());
    let at = egui::pos2(rect.left() + 1.0, rect.top() + 19.0);
    paint_pin(ui.painter(), at, number, look, false);
}

fn thread_row(ui: &mut Ui, row: &ThreadRow) -> egui::Response {
    let id = ui.scope_id().with(("litor.feedback.row", &row.id));
    let look = if row.selected {
        PinLook::Selected
    } else if row.resolved {
        PinLook::Resolved
    } else if row.review.is_some() {
        PinLook::NeedsReview
    } else {
        PinLook::Open
    };
    // The row's fill goes under what is drawn in it, once its size is known.
    let background = ui.painter().add(egui::Shape::Noop);
    let inner = egui::Frame::NONE.inner_margin(egui::Margin::symmetric(8, 10)).corner_radius(theme::radius::CARD).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::LG;
            badge(ui, row.number, look);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::SM;
                    ui.label(if row.unread { strong(&row.author) } else { body(&row.author) });
                    ui.label(muted(&row.meta));
                    if row.unread {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.add_space(theme::space::XS);
                            dot(ui, theme::ink());
                        });
                    }
                });
                let text = if row.unread { strong(&row.body) } else { body(&row.body) };
                ui.add(egui::Label::new(text).wrap());
                if let Some(elsewhere) = &row.elsewhere {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        glyph(ui, lucide::HISTORY, theme::metric::ICON_SM, theme::ink_muted());
                        ui.label(muted(elsewhere));
                    });
                }
                if let Some(review) = &row.review {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        dot(ui, theme::warn());
                        ui.label(muted(review));
                    });
                }
                // The count at the right first, so the part's name gives way
                // to it rather than running under it.
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 18.0), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::XS;
                    if row.resolved {
                        ui.label(muted(t("Resolved")));
                        glyph(ui, lucide::CHECK, theme::metric::ICON_SM, theme::ink_muted());
                    } else if row.replies > 0 {
                        ui.label(muted(&row.replies.to_string()));
                        glyph(ui, lucide::MESSAGE_CIRCLE, theme::metric::ICON_SM, theme::ink_muted());
                    }
                    ui.add_space(theme::space::MD);
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        if let Some(part) = &row.part {
                            glyph(ui, lucide::BOX, theme::metric::ICON_SM, theme::ink_muted());
                            ui.add(egui::Label::new(muted(part)).truncate());
                        }
                    });
                });
            });
        });
    });
    let rect = inner.response.rect;
    let response = ui.interact(rect, id, Sense::click());
    let fill = if row.selected {
        theme::selected()
    } else if response.hovered() {
        theme::hover()
    } else {
        Color32::TRANSPARENT
    };
    if fill != Color32::TRANSPARENT {
        ui.painter().set(background, egui::Shape::rect_filled(rect, theme::radius::CARD, fill));
    }
    let label = tf("Feedback #{n}", &[("n", &row.number)]);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, row.selected, &label));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

fn detail_body(ui: &mut Ui, d: &DetailView, reply: &mut String, action: &mut Option<DrawerAction>) {
    let pad = PAD as i8;
    egui::ScrollArea::vertical().id_salt("litor.feedback.detail").auto_shrink([false, false]).show(ui, |ui| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: pad, right: pad, top: 4, bottom: pad }).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::MD;

            // The part, and what can be done about it.
            egui::Frame::NONE
                .fill(theme::raised())
                .corner_radius(theme::radius::CARD)
                .inner_margin(egui::Margin::same(12))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = theme::space::MD;
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                        glyph(ui, lucide::BOX, theme::metric::ICON, theme::ink_muted());
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                            match &d.part {
                                Some((name, under)) => {
                                    ui.label(body(name));
                                    ui.label(muted(under));
                                }
                                None => {
                                    ui.label(body(t("A general comment")));
                                    ui.label(muted(t("Not pinned to a part")));
                                }
                            }
                            if let Some(elsewhere) = &d.elsewhere {
                                ui.label(muted(elsewhere));
                            }
                        });
                    });
                    if let Some(review) = &d.review {
                        ui.horizontal_top(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::MD;
                            dot(ui, theme::warn());
                            ui.add(egui::Label::new(body(review)).wrap());
                        });
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::MD;
                            if d.picking {
                                ui.label(muted(t("Click the part in the viewport…")));
                                if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                                    *action = Some(DrawerAction::CancelPick);
                                }
                            } else {
                                let pick = ui
                                    .add_enabled(!d.busy, ultima_egui::Button::new(t("Pick a part")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::SCAN))
                                    .disabled_tip(t("Waiting for LEFA…"));
                                if pick.clicked() {
                                    *action = Some(DrawerAction::PickPart);
                                }
                                if ui.add(ultima_egui::Button::new(t("Keep as general comment")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                                    *action = Some(DrawerAction::KeepGeneral);
                                }
                            }
                        });
                        if d.show_where && !d.picking {
                            let look = ui.add(ultima_egui::Button::new(t("Show where it was")).ghost().size(ultima_egui::Size::Sm).leading_icon(lucide::CAMERA));
                            if look.tip(t("Look through the comment's camera. No pin is drawn: LEFA keeps no position for a part this model doesn't have.")).clicked() {
                                *action = Some(DrawerAction::ShowWhereItWas);
                            }
                        }
                    } else if d.can_show {
                        let show = ui.add(ultima_egui::Button::new(t("Show in viewport")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::SCAN));
                        if show.tip(t("Select the part and look from where the comment was written")).clicked() {
                            *action = Some(DrawerAction::ShowInViewport);
                        }
                    }
                });

            // The comment, then its replies.
            comment(ui, &d.author, &d.meta, &d.body);
            for (author, meta, text) in &d.replies {
                ui.horizontal_top(|ui| {
                    ui.add_space(28.0);
                    ui.vertical(|ui| comment(ui, author, meta, text));
                });
            }
            if d.review.is_some() {
                note(ui, lucide::INFO, t("The comment stays open. Litor never resolves or deletes it for you."));
            }
            theme::hairline(ui);

            // Reply and resolve.
            ui.add(
                crate::ui::kit::TextEdit::multiline(reply)
                    .hint_text(tf("Reply to {name}…", &[("name", &d.author)]))
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            if let Some(error) = &d.error {
                error_line(ui, error);
            }
            ui.horizontal(|ui| {
                let (label, icon, picked) = if d.resolved {
                    (t("Reopen thread"), lucide::REFRESH_CW, DrawerAction::Reopen)
                } else {
                    (t("Resolve thread"), lucide::CHECK, DrawerAction::Resolve)
                };
                let resolve = ui
                    .add_enabled(!d.busy, ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm).leading_icon(icon))
                    .disabled_tip(t("Waiting for LEFA…"));
                if resolve.clicked() {
                    *action = Some(picked);
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let ready = !d.busy && !reply.trim().is_empty();
                    let send = ui
                        .add_enabled(ready, ultima_egui::Button::new(t("Send reply")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::SEND))
                        .disabled_tip(if d.busy { t("Waiting for LEFA…") } else { t("Write a reply first") });
                    if send.clicked() {
                        *action = Some(DrawerAction::SendReply);
                    }
                });
            });
        });
    });
}

fn comment(ui: &mut Ui, author: &str, meta: &str, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::LG;
        avatar(ui, author);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                ui.label(strong(author));
                ui.label(muted(meta));
            });
            ui.add(egui::Label::new(body(text)).wrap());
        });
    });
}

// ---------------------------------------------------------------------------
// over the viewport: the toast and the camera chip
// ---------------------------------------------------------------------------

/// What the toast asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ToastAction {
    Show,
    Dismiss,
}

/// "2 new comments on Voltron · Show", at the bottom right of the
/// viewport. Quiet: nothing opens by itself.
pub fn toast(ctx: &egui::Context, viewport: Rect, text: &str) -> Option<ToastAction> {
    let mut action = None;
    egui::Area::new(egui::Id::unique("litor.feedback.toast"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(viewport.right_bottom() - vec2(16.0, 16.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme::raised())
                .stroke(Stroke::new(1.0, theme::hairline_colour()))
                .corner_radius(theme::radius::BAR)
                .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S700))
                .inner_margin(egui::Margin { left: 14, right: 8, top: 8, bottom: 8 })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                        glyph(ui, lucide::BELL, theme::metric::ICON_SM, theme::ink_muted());
                        ui.label(body(text));
                        ui.add_space(theme::space::MD);
                        if ui.add(ultima_egui::Button::new(t("Show")).secondary().size(ultima_egui::Size::Sm)).clicked() {
                            action = Some(ToastAction::Show);
                        }
                        if icon_button(ui, lucide::X, t("Dismiss")).clicked() {
                            action = Some(ToastAction::Dismiss);
                        }
                    });
                });
        });
    action
}

/// "Camera from the comment · Back to my view", at the bottom of the
/// viewport; for pin `gone` whose part is not in this model, it says that
/// no pin shows. True when Back to my view was pressed.
pub fn camera_chip(ctx: &egui::Context, viewport: Rect, gone: Option<u32>) -> bool {
    let mut back = false;
    chip_area(ctx, viewport, "litor.feedback.camera", |ui| {
        glyph(ui, lucide::CAMERA, theme::metric::ICON_SM, theme::ink_muted());
        match gone {
            Some(n) => ui.label(body(&tf("Where pin {n} was seen from · its part isn't in this model", &[("n", &n)]))),
            None => ui.label(body(t("Camera from the comment"))),
        };
        if ui.add(ultima_egui::Button::new(t("Back to my view")).ghost().size(ultima_egui::Size::Sm)).clicked() {
            back = true;
        }
    });
    back
}

/// "2 pins have no part in this model · Show", at the bottom of the
/// viewport while the drawer is open: pins listed but drawn nowhere, since
/// they are never put on another part. True when Show was pressed (the
/// drawer then lists them).
pub fn gone_chip(ctx: &egui::Context, viewport: Rect, n: usize) -> bool {
    let mut show = false;
    chip_area(ctx, viewport, "litor.feedback.gone", |ui| {
        dot(ui, theme::warn());
        ui.label(body(&plural(n, "{n} pin has no part in this model", "{n} pins have no part in this model")));
        if ui.add(ultima_egui::Button::new(t("Show")).ghost().size(ultima_egui::Size::Sm)).clicked() {
            show = true;
        }
    });
    show
}

/// While a part is being picked to re-attach a pin. True when Cancel was
/// pressed.
pub fn pick_chip(ctx: &egui::Context, viewport: Rect, number: u32) -> bool {
    let mut cancel = false;
    chip_area(ctx, viewport, "litor.feedback.pick", |ui| {
        glyph(ui, lucide::SCAN, theme::metric::ICON_SM, theme::ink_muted());
        ui.label(body(&tf("Click the part pin {n} should follow", &[("n", &number)])));
        if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
            cancel = true;
        }
    });
    cancel
}

fn chip_area(ctx: &egui::Context, viewport: Rect, id: &str, add: impl FnOnce(&mut Ui)) {
    egui::Area::new(egui::Id::unique(id))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::CENTER_BOTTOM)
        .fixed_pos(egui::pos2(viewport.center().x, viewport.bottom() - 16.0))
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme::panel())
                .stroke(Stroke::new(1.0, theme::hairline_colour()))
                .corner_radius(theme::radius::BAR)
                .inner_margin(egui::Margin { left: 12, right: 6, top: 4, bottom: 4 })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        add(ui);
                    });
                });
        });
}

// ---------------------------------------------------------------------------
// Add to LEFA: photos (LF-17)
// ---------------------------------------------------------------------------

/// A shot to pick (MediaThumb).
#[derive(Debug, Clone, Default)]
pub struct Thumb {
    pub name: String,
    /// "3840 × 2160 · PNG".
    pub meta: String,
    pub texture: Option<egui::TextureId>,
    pub selected: bool,
}

/// What Add to LEFA for photos shows.
#[derive(Debug, Clone, Default)]
pub struct PhotosView {
    /// "Voltron · rendered shots from PHOTO".
    pub under: String,
    pub thumbs: Vec<Thumb>,
    /// The account's projects, `(id, title)`; the chosen one's id.
    pub projects: Vec<(String, String)>,
    pub project: String,
    pub target: Option<MediaTarget>,
    /// "Voltron is public. …", when it is.
    pub public: Option<String>,
    /// "Full-size PNG · about 31 MB".
    pub footer: String,
    /// Rendering or uploading.
    pub busy: bool,
    /// 0 to 1 while the upload runs.
    pub progress: Option<f32>,
    pub error: Option<String>,
    /// What went up, when it is done.
    pub done: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum PhotosAction {
    Toggle(usize),
    Project(String),
    Target(MediaTarget),
    Upload,
    /// Close, or Cancel while it runs.
    Cancel,
    /// See what went up, on LEFA.
    View,
}

/// One rendered shot, ticked or not.
fn media_thumb(ui: &mut Ui, thumb: &Thumb, width: f32) -> egui::Response {
    let height = (width * 0.6).round();
    let (rect, response) = ui.allocate_exact_size(vec2(width, height + 36.0), Sense::click());
    let image = Rect::from_min_size(rect.min, vec2(width, height));
    match thumb.texture {
        Some(tex) => {
            ui.painter().rect_filled(image, theme::radius::CARD, theme::slot());
            // Filled to the box's shape, the middle of the picture kept.
            let uv = Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
            ui.painter().image(tex, image.shrink(1.0), uv, Color32::WHITE);
        }
        None => {
            ui.painter().rect_filled(image, theme::radius::CARD, theme::slot());
            ui.painter().text(image.center(), egui::Align2::CENTER_CENTER, lucide::IMAGE, ultima_egui::icon_font(theme::metric::ICON_LG), theme::ink_muted());
        }
    }
    let ring = if thumb.selected {
        Stroke::new(2.0, theme::accent())
    } else if response.hovered() {
        Stroke::new(1.0, theme::edge())
    } else {
        Stroke::new(1.0, theme::hairline_colour())
    };
    ui.painter().rect_stroke(image, theme::radius::CARD, ring, StrokeKind::Inside);
    // The tick in the corner.
    let tick = Rect::from_min_size(image.min + vec2(8.0, 8.0), egui::Vec2::splat(16.0));
    let (fill, edge) = if thumb.selected { (theme::ink(), theme::ink()) } else { (theme::canvas().gamma_multiply(0.8), theme::edge()) };
    ui.painter().rect(tick, theme::radius::SWATCH, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
    if thumb.selected {
        ui.painter().text(tick.center(), egui::Align2::CENTER_CENTER, lucide::CHECK, ultima_egui::icon_font(12.0), theme::canvas());
    }
    let text_top = image.bottom() + theme::space::SM;
    ui.painter().text(egui::pos2(rect.left(), text_top), egui::Align2::LEFT_TOP, &thumb.name, egui::FontId::proportional(theme::text::BODY), theme::ink());
    ui.painter().text(egui::pos2(rect.left(), text_top + 17.0), egui::Align2::LEFT_TOP, &thumb.meta, egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
    let name = thumb.name.clone();
    let selected = thumb.selected;
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::CheckBox, true, selected, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A label at the left of a dialog row, at a fixed width.
fn row_label(ui: &mut Ui, text: &str) {
    ui.allocate_ui_with_layout(vec2(96.0, 24.0), Layout::left_to_right(Align::Center), |ui| {
        ui.set_min_width(96.0);
        ui.label(muted(text));
    });
}

/// The destination: one of the account's projects.
fn destination(ui: &mut Ui, id: &str, projects: &[(String, String)], chosen: &str, busy: bool) -> Option<String> {
    let mut value = chosen.to_owned();
    let options: Vec<(String, String)> =
        projects.iter().map(|(id, title)| (id.clone(), tf("{title} · your LEFA project", &[("title", title)]))).collect();
    ui.add(ultima_egui::Select::new(id, &mut value, options).size(ultima_egui::Size::Sm).enabled(!busy));
    (value != chosen).then_some(value)
}

/// Add to LEFA, from PHOTO.
pub fn photos_dialog(ctx: &egui::Context, view: &PhotosView) -> Option<PhotosAction> {
    let action = std::cell::Cell::new(None);
    let picked = view.thumbs.iter().filter(|t| t.selected).count();
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.photos",
            width: 600.0,
            icon: None,
            title: t("Add to LEFA"),
            under: Some(&view.under),
            note: Some(&view.footer),
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                ui.horizontal(|ui| {
                    ui.label(muted(t("Photos")));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(muted(&tf("{n} of {total} selected", &[("n", &picked), ("total", &view.thumbs.len())])));
                    });
                });
                if view.thumbs.is_empty() {
                    note(ui, lucide::INFO, t("No shots yet. Keep a view as a shot in PHOTO, then add it here."));
                }
                let gap = theme::space::XL;
                let width = ((ui.available_width() - 2.0 * gap) / 3.0).floor();
                egui::ScrollArea::vertical().max_height(330.0).id_salt("litor.lefa.photos.grid").show(ui, |ui| {
                    for (row, chunk) in view.thumbs.chunks(3).enumerate() {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            for (i, thumb) in chunk.iter().enumerate() {
                                if media_thumb(ui, thumb, width).clicked() && !view.busy {
                                    action.set(Some(PhotosAction::Toggle(row * 3 + i)));
                                }
                            }
                        });
                        ui.add_space(theme::space::MD);
                    }
                });
                ui.horizontal(|ui| {
                    row_label(ui, t("Destination"));
                    if let Some(id) = destination(ui, "litor.lefa.photos.dest", &view.projects, &view.project, view.busy) {
                        action.set(Some(PhotosAction::Project(id)));
                    }
                });
                ui.horizontal_top(|ui| {
                    row_label(ui, t("Add to"));
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = theme::space::MD;
                        for (target, label, hint) in [
                            (MediaTarget::Gallery, t("Project gallery"), t("on the project page")),
                            (MediaTarget::Cover, t("Project cover"), t("the hero shot, or else the first photo, becomes the cover")),
                            (MediaTarget::PostDraft, t("New post draft"), t("nothing is posted until you post it on LEFA")),
                        ] {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = theme::space::MD;
                                let on = view.target == Some(target);
                                if ui.add(ultima_egui::Radio::new(on, label).enabled(!view.busy)).clicked() {
                                    action.set(Some(PhotosAction::Target(target)));
                                }
                                ui.label(muted(hint));
                            });
                        }
                    });
                });
                if let Some(public) = &view.public {
                    callout(ui, lucide::GLOBE, public);
                }
                status_lines(ui, view.progress, view.error.as_deref(), view.done.as_deref());
            });
        },
        |ui| {
            if view.done.is_some() {
                if ui.add(ultima_egui::Button::new(t("View on LEFA")).primary().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK)).clicked() {
                    action.set(Some(PhotosAction::View));
                }
                if ui.add(ultima_egui::Button::new(t("Close")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                    action.set(Some(PhotosAction::Cancel));
                }
                return;
            }
            let label = if view.busy {
                t("Uploading…").to_owned()
            } else {
                plural(picked, "Upload {n} photo", "Upload {n} photos")
            };
            let go = ui
                .add_enabled(
                    picked > 0 && !view.busy && view.target.is_some() && !view.project.is_empty(),
                    ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm).leading_icon(lucide::CLOUD_UPLOAD),
                )
                .disabled_tip(if view.busy { t("Uploading…") } else { t("Pick at least one photo, and where it goes") });
            if go.clicked() {
                action.set(Some(PhotosAction::Upload));
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                action.set(Some(PhotosAction::Cancel));
            }
        },
    );
    let mut action = action.take();
    if shown.dismissed && action.is_none() {
        action = Some(PhotosAction::Cancel);
    }
    action
}

/// A filled line with an icon: what is worth knowing before the button.
fn callout(ui: &mut Ui, icon: char, text: &str) {
    egui::Frame::NONE
        .fill(theme::panel())
        .corner_radius(theme::radius::CARD)
        .inner_margin(egui::Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::LG;
                glyph(ui, icon, theme::metric::ICON_SM, theme::ink_muted());
                ui.add(egui::Label::new(body(text)).wrap());
            });
        });
}

/// Progress, a failure or what was done, under a dialog's body.
fn status_lines(ui: &mut Ui, progress: Option<f32>, error: Option<&str>, done: Option<&str>) {
    if let Some(p) = progress {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width() - 48.0, 4.0), Sense::hover());
            ui.painter().rect_filled(rect, theme::radius::PILL, theme::slot());
            let mut done = rect;
            done.set_width(rect.width() * p.clamp(0.0, 1.0));
            ui.painter().rect_filled(done, theme::radius::PILL, theme::accent());
            ui.label(muted(&format!("{:.0}%", p * 100.0)));
        });
    }
    if let Some(error) = error {
        error_line(ui, error);
    }
    if let Some(done) = done {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            glyph(ui, lucide::CHECK, theme::metric::ICON_SM, theme::ink_muted());
            ui.label(body(done));
        });
    }
}

// ---------------------------------------------------------------------------
// Add to LEFA: the manual (LF-17b)
// ---------------------------------------------------------------------------

/// What Add to LEFA for the manual shows.
#[derive(Debug, Clone, Default)]
pub struct ManualView {
    /// "Voltron · exported instructions".
    pub under: String,
    /// "Voltron - Full build.pdf".
    pub file: String,
    /// "10 pages".
    pub pages: String,
    pub projects: Vec<(String, String)>,
    pub project: String,
    /// "PDF · about 9 MB".
    pub footer: String,
    /// Over LEFA's limit: why it cannot go.
    pub too_big: Option<String>,
    /// The PDF is not of the model the project is at: how. Said before the
    /// upload, with Export again beside Upload.
    pub mismatch: Option<String>,
    pub busy: bool,
    pub progress: Option<f32>,
    pub error: Option<String>,
    pub done: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum ManualAction {
    Project(String),
    Upload,
    Cancel,
    View,
    /// Make the PDF again from the model as it is, in INSTRUCTIONS.
    ExportAgain,
}

/// Add to LEFA, from the instructions export.
pub fn manual_dialog(ctx: &egui::Context, view: &ManualView) -> Option<ManualAction> {
    let action = std::cell::Cell::new(None);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.manual",
            width: 552.0,
            icon: None,
            title: t("Add to LEFA"),
            under: Some(&view.under),
            note: Some(&view.footer),
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                egui::Frame::NONE
                    .fill(theme::panel())
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(egui::Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::LG;
                            glyph(ui, lucide::FILE_TEXT, theme::metric::ICON, theme::ink_muted());
                            ui.label(body(&view.file));
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(muted(&view.pages)));
                        });
                    });
                ui.horizontal(|ui| {
                    row_label(ui, t("Destination"));
                    if let Some(id) = destination(ui, "litor.lefa.manual.dest", &view.projects, &view.project, view.busy) {
                        action.set(Some(ManualAction::Project(id)));
                    }
                });
                // LEFA keeps one PDF per project (`PUT …/instructions`), so
                // nothing here ties it to a version.
                callout(
                    ui,
                    lucide::INFO,
                    t("It becomes the project's instructions PDF on LEFA and replaces any earlier one: LEFA keeps one per project, not one per version. Up to 50 MB."),
                );
                if let Some(why) = &view.too_big {
                    error_line(ui, why);
                }
                if let Some(how) = view.mismatch.as_deref().filter(|_| view.done.is_none()) {
                    egui::Frame::NONE
                        .fill(theme::warn().gamma_multiply(0.18))
                        .corner_radius(theme::radius::CARD)
                        .inner_margin(egui::Margin::symmetric(12, 10))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            egui::Sides::new().shrink_left().show(
                                ui,
                                |ui| {
                                    ui.horizontal_top(|ui| {
                                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                                        glyph(ui, lucide::TRIANGLE_ALERT, theme::metric::ICON_SM, theme::warn());
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                            ui.add(egui::Label::new(body(how)).wrap());
                                            ui.add(egui::Label::new(muted(t("Upload it as it is, or export it again from the model now."))).wrap());
                                        });
                                    });
                                },
                                |ui| {
                                    let again = ui
                                        .add_enabled(
                                            !view.busy,
                                            ultima_egui::Button::new(t("Export again")).secondary().size(ultima_egui::Size::Sm),
                                        )
                                        .disabled_tip(t("Uploading…"));
                                    if again.clicked() {
                                        action.set(Some(ManualAction::ExportAgain));
                                    }
                                },
                            );
                        });
                }
                status_lines(ui, view.progress, view.error.as_deref(), view.done.as_deref());
            });
        },
        |ui| {
            if view.done.is_some() {
                if ui.add(ultima_egui::Button::new(t("View on LEFA")).primary().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK)).clicked() {
                    action.set(Some(ManualAction::View));
                }
                if ui.add(ultima_egui::Button::new(t("Close")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                    action.set(Some(ManualAction::Cancel));
                }
                return;
            }
            let label = if view.busy { t("Uploading…") } else { t("Upload PDF") };
            let go = ui
                .add_enabled(
                    !view.busy && view.too_big.is_none() && !view.project.is_empty(),
                    ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm).leading_icon(lucide::CLOUD_UPLOAD),
                )
                .disabled_tip(if view.busy { t("Uploading…") } else { t("LEFA takes a PDF of up to 50 MB") });
            if go.clicked() {
                action.set(Some(ManualAction::Upload));
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                action.set(Some(ManualAction::Cancel));
            }
        },
    );
    let mut action = action.take();
    if shown.dismissed && action.is_none() {
        action = Some(ManualAction::Cancel);
    }
    action
}

// ---------------------------------------------------------------------------
// Get parts on LEFA (LF-18)
// ---------------------------------------------------------------------------

/// What Get parts shows.
#[derive(Debug, Clone, Default)]
pub struct PartsView {
    /// "Voltron · this Mac".
    pub under: String,
    pub tally: Tally,
    pub scope: Scope,
    /// Each scope's words after it, or `None` when it has nothing to take:
    /// "2,317 parts", "1 part · Brick 2 x 4", "Chest".
    pub all: Option<String>,
    pub selected: Option<String>,
    pub submodel: Option<String>,
    /// The model is linked to a project.
    pub linked: bool,
    /// LEFA takes a list with no project, so an unlinked model can go too;
    /// without that, Link is offered.
    pub unlinked_ok: bool,
    pub busy: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartsAction {
    Scope(Scope),
    Continue,
    Link,
    Cancel,
}

/// Get parts on LEFA.
pub fn parts_dialog(ctx: &egui::Context, view: &PartsView) -> Option<PartsAction> {
    let action = std::cell::Cell::new(None);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.parts",
            width: 552.0,
            icon: None,
            title: t("Get parts on LEFA"),
            under: Some(&view.under),
            note: Some(t("Check what you own, get a quote and order on LEFA.")),
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::XL;
                    let width = (ui.available_width() - theme::space::XL) / 2.0;
                    let unit = if view.tally.parts == 1 { t("part") } else { t("parts") };
                    big_number(ui, width, &crate::ui::thousands(view.tally.parts as u64), unit);
                    big_number(ui, width, &crate::ui::thousands(view.tally.variants as u64), t("unique part variants · part × colour"));
                });
                ui.horizontal_top(|ui| {
                    row_label(ui, t("Parts to send"));
                    let words = [view.all.clone(), view.selected.clone(), view.submodel.clone()];
                    if let Some(scope) = crate::ui::export::scope_choice(ui, view.scope, &words, !view.busy) {
                        action.set(Some(PartsAction::Scope(scope)));
                    }
                });
                callout(ui, lucide::LIST, t("Litor sends only the list: part, colour and count. Owned parts, quote, shipping and payment are all on LEFA."));
                if !view.linked && view.unlinked_ok {
                    note(ui, lucide::INFO, t("This model is not on LEFA. The list goes to your account, on no project."));
                } else if !view.linked {
                    note(ui, lucide::LINK, t("Get parts needs this model linked to a LEFA project."));
                }
                if let Some(error) = &view.error {
                    error_line(ui, error);
                }
            });
        },
        |ui| {
            if view.linked || view.unlinked_ok {
                let label = if view.busy { t("Making the list…") } else { t("Continue on LEFA") };
                let go = ui
                    .add_enabled(
                        !view.busy && view.tally.parts > 0,
                        ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK),
                    )
                    .disabled_tip(if view.busy { t("Making the list…") } else { t("No parts to send") });
                if go.clicked() {
                    action.set(Some(PartsAction::Continue));
                }
            } else if ui.add(ultima_egui::Button::new(t("Link to LEFA…")).primary().size(ultima_egui::Size::Sm).leading_icon(lucide::LINK)).clicked() {
                action.set(Some(PartsAction::Link));
            }
            if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                action.set(Some(PartsAction::Cancel));
            }
        },
    );
    let mut action = action.take();
    if shown.dismissed && action.is_none() {
        action = Some(PartsAction::Cancel);
    }
    action
}

/// A big number with its words under it, in a filled card.
fn big_number(ui: &mut Ui, width: f32, number: &str, words: &str) {
    egui::Frame::NONE
        .fill(theme::panel())
        .corner_radius(theme::radius::CARD)
        .inner_margin(egui::Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(width - 32.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                let big = egui::FontId::new(theme::text::TITLE * 2.0, ultima_egui::family(600));
                ui.label(RichText::new(number).font(big).color(theme::ink()));
                ui.label(muted(words));
            });
        });
}
