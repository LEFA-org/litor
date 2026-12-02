//! Home: the start screen.
//!
//! Drawn in front of the workspace, below the top bar, whenever there is no
//! model to work on — at launch, after the last model is closed, or when
//! File, Home asks for it. Everything here is a way into a model: start one,
//! open one, import one, pick one up again, or try the sample.
//!
//! The screen is a function of a [`View`] and hands back at most one
//! [`Action`]; it reads nothing from the app and changes nothing in it, so a
//! test can draw it with any list of recent files without a GPU behind it.
//! `app/home.rs` builds the view and carries the actions out.
//!
//! Design: G01 Home (Figma 289:62027), first launch (289:62399) and the
//! states board (287:42121). Grey chrome; the accent marks only where you are.

use egui::{Color32, CornerRadius, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use ultima_egui::icons as lucide;

use crate::app::command::Command;
use crate::i18n::{t, tf};
use crate::storage::{Reach, RecentFile, Touch};
use crate::theme;
use crate::ui::kit::Tip;

/// The navigation down the left.
pub const SIDEBAR: f32 = 264.0;
/// The column beside Recent: the LEFA card and the sample.
pub const RIGHT_COLUMN: f32 = 380.0;
/// Inside a card.
const CARD_PAD: f32 = 20.0;
/// Between cards.
const GAP: f32 = 16.0;
/// Around the main area: 32 above and below, 40 at the sides.
const PAGE_X: f32 = 40.0;
const PAGE_Y: f32 = 32.0;
/// A card's corners, Ultima's large radius.
const CARD_RADIUS: CornerRadius = theme::radius::TRACK;
/// How many recent files show before Show all.
pub const RECENT_SHOWN: usize = 5;
/// The three action cards.
const ACTION_HEIGHT: f32 = 132.0;
/// A recent file's row and its picture.
const ROW_HEIGHT: f32 = 58.0;
const THUMB: egui::Vec2 = egui::vec2(56.0, 42.0);
/// An icon on a tile: the action cards, the recovery card, the sample.
const TILE: f32 = 36.0;

/// What Home is drawn from.
pub struct View<'a> {
    /// Nothing has been opened on this Mac yet: Home says hello, and shows
    /// the sample and the three keys.
    pub first_launch: bool,
    /// Every recent file, newest first, with whether it can be opened.
    pub recent: Vec<(&'a RecentFile, Reach)>,
    /// Seconds since the epoch, for "2h ago".
    pub now: u64,
    /// The home folder, to print as `~`.
    pub home_dir: Option<String>,
    /// Unsaved work from a session that did not end cleanly.
    pub recovery: Option<Recovery>,
    /// Why the sample cannot open yet, when it cannot.
    pub sample_blocked: Option<&'static str>,
    /// The model still open behind Home, when there is one to go back to.
    pub back_to: Option<String>,
    /// The LEFA account, and the LEFA page's projects.
    pub lefa: crate::ui::lefa::LefaHome,
}

/// The recovery card's two lines.
#[derive(Debug, Clone, PartialEq)]
pub struct Recovery {
    pub title: String,
    pub detail: String,
}

/// What Home keeps between frames.
#[derive(Debug, Clone, Default)]
pub struct Draft {
    pub filter: String,
    pub show_all: bool,
    /// Which page of Home shows.
    pub page: Page,
    /// The LEFA page's filter and search.
    pub lefa_filter: crate::ui::lefa::Filter,
    pub lefa_search: String,
}

/// Home's pages, down the sidebar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Page {
    #[default]
    Home,
    /// The account's projects on LEFA (LF-03).
    Lefa,
}

/// What was asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    New,
    Open,
    Import,
    Sample,
    Shortcuts,
    /// The user guide, in the browser.
    Docs,
    Preferences,
    /// Back to the model open behind Home.
    Back,
    /// Open this recent file.
    OpenRecent(String),
    /// Find a recent file that moved, or read one this user could not.
    Locate(String),
    /// Look at the disk again: a drive may have come back.
    Retry,
    ShowInFinder(String),
    CopyPath(String),
    Forget(String),
    /// Recovery: throw the autosave away.
    Discard,
    /// Recovery: open the autosave as an unsaved document.
    Restore,
    /// Something of LEFA's: connect, open a project, a page on the web.
    Lefa(crate::app::lefa::LefaAction),
}

/// Draw Home over `ui`'s whole rectangle.
pub fn show(ui: &mut Ui, view: &View<'_>, draft: &mut Draft) -> Option<Action> {
    let mut action = None;
    let full = ui.max_rect();
    ui.painter().rect_filled(full, 0, theme::canvas());
    // Text on Home is to read, not to select: a label that takes the drag
    // would also take the click meant for the card under it.
    ui.style_mut().interaction.selectable_labels = false;

    let side = Rect::from_min_size(full.min, vec2(SIDEBAR.min(full.width()), full.height()));
    let main = Rect::from_min_max(egui::pos2(side.right(), full.top()), full.max);

    let mut side_ui = ui.new_child(
        egui::UiBuilder::new().id_salt("litor.home.side").max_rect(side).layout(egui::Layout::top_down(egui::Align::Min)),
    );
    sidebar(&mut side_ui, view, draft, &mut action);

    let mut main_ui = ui.new_child(
        egui::UiBuilder::new().id_salt("litor.home.main").max_rect(main).layout(egui::Layout::top_down(egui::Align::Min)),
    );
    egui::ScrollArea::vertical()
        .id_salt("litor.home.scroll")
        .auto_shrink([false, false])
        .show(&mut main_ui, |ui| {
            egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(PAGE_X as i8, PAGE_Y as i8))
                .show(ui, |ui| match draft.page {
                    Page::Home => page(ui, view, draft, &mut action),
                    Page::Lefa => {
                        if let Some(picked) =
                            crate::ui::lefa::lefa_page(ui, &view.lefa, &mut draft.lefa_filter, &mut draft.lefa_search)
                        {
                            action = Some(picked);
                        }
                    }
                });
        });
    ui.advance_cursor_after_rect(full);
    action
}

// ---------------------------------------------------------------------------
// the sidebar
// ---------------------------------------------------------------------------

fn sidebar(ui: &mut Ui, view: &View<'_>, draft: &mut Draft, action: &mut Option<Action>) {
    let rect = ui.max_rect();
    ui.painter().rect_filled(rect, 0, theme::panel());
    ui.painter().vline(rect.right() - 0.5, rect.y_range(), Stroke::new(1.0, theme::hairline_colour()));

    let inner = rect.shrink2(vec2(theme::space::MD, theme::space::MD));
    let account_h = 64.0;
    let body = Rect::from_min_max(inner.min, egui::pos2(inner.right(), rect.bottom() - account_h));
    let mut ui_top = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(egui::Layout::top_down(egui::Align::Min)));
    ui_top.spacing_mut().item_spacing.y = theme::space::XXS;
    if nav_row(&mut ui_top, lucide::HOUSE, t("Home"), None, draft.page == Page::Home).clicked() {
        draft.page = Page::Home;
    }
    ui_top
        .add_enabled_ui(false, |ui| nav_row(ui, lucide::FOLDER, t("Projects"), None, false))
        .response
        .disabled_tip(t("Coming soon — for now, Recent lists everything opened on this Mac"));
    // There with or without an account, so LEFA can be found without being
    // pushed: signed out, the page says what connecting would do.
    if nav_row(&mut ui_top, lucide::LAYOUT_GRID, "LEFA", None, draft.page == Page::Lefa).clicked() {
        draft.page = Page::Lefa;
    }

    // Help sits at the bottom of the navigation, above the account.
    let help_h = theme::metric::FIELD * 3.0 + theme::space::XXS * 2.0 + 28.0;
    let help = Rect::from_min_max(egui::pos2(body.left(), body.bottom() - help_h), body.max);
    let mut ui_help = ui.new_child(egui::UiBuilder::new().max_rect(help).layout(egui::Layout::top_down(egui::Align::Min)));
    ui_help.spacing_mut().item_spacing.y = theme::space::XXS;
    ui_help.horizontal(|ui| {
        ui.add_space(theme::space::MD);
        theme::label(ui, t("Help"));
    });
    ui_help.add_space(theme::space::XS);
    let sample = ui_help
        .add_enabled_ui(view.sample_blocked.is_none(), |ui| nav_row(ui, lucide::BOX, t("Open sample model"), None, false))
        .inner
        .disabled_tip(view.sample_blocked.unwrap_or_default());
    if sample.clicked() {
        *action = Some(Action::Sample);
    }
    if nav_row(&mut ui_help, lucide::KEYBOARD, t("Keyboard shortcuts"), Some(Trail::Keys("F1")), false).clicked() {
        *action = Some(Action::Shortcuts);
    }
    if nav_row(&mut ui_help, lucide::BOOK_OPEN, t("Docs"), Some(Trail::Icon(lucide::EXTERNAL_LINK)), false)
        .tip(t("Opens the user guide on GitHub in your browser"))
        .clicked()
    {
        *action = Some(Action::Docs);
    }

    // The account, which there is not one of yet.
    let account = Rect::from_min_max(egui::pos2(rect.left(), rect.bottom() - account_h), rect.max);
    ui.painter().hline(account.x_range(), account.top() + 0.5, Stroke::new(1.0, theme::hairline_colour()));
    let mut ui_account = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(account.shrink2(vec2(theme::space::XXL, 0.0)))
            .layout(egui::Layout::left_to_right(egui::Align::Center)),
    );
    let signed_in = view.lefa.account.has_account() && !view.lefa.handle.is_empty();
    let (avatar, _) = ui_account.allocate_exact_size(egui::Vec2::splat(32.0), Sense::hover());
    ui_account.painter().circle_filled(avatar.center(), 16.0, theme::slot());
    let letter: String = match view.lefa.handle.chars().next() {
        Some(c) if signed_in => c.to_uppercase().collect(),
        _ => "?".into(),
    };
    ui_account.painter().text(
        avatar.center(),
        egui::Align2::CENTER_CENTER,
        letter,
        egui::FontId::proportional(theme::text::BODY),
        theme::ink_muted(),
    );
    ui_account.add_space(theme::space::SM);
    ui_account.vertical(|ui| {
        ui.add_space(theme::space::MD + theme::space::XS);
        ui.spacing_mut().item_spacing.y = 0.0;
        if signed_in {
            ui.label(RichText::new(format!("@{}", view.lefa.handle)).size(theme::text::BODY).color(theme::ink()));
            let state = match view.lefa.account {
                crate::ui::lefa::AccountShown::Connected => t("Connected to LEFA"),
                other => other.label(),
            };
            ui.label(RichText::new(state).size(theme::text::LABEL).color(theme::ink_muted()));
        } else {
            ui.label(RichText::new(t("Not signed in")).size(theme::text::BODY).color(theme::ink()));
            ui.label(RichText::new(t("Litor works fully offline")).size(theme::text::LABEL).color(theme::ink_muted()));
        }
    });
    ui_account.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
        if crate::icon::button(ui, crate::icon::Icon::Gear, &Command::Preferences.with_key(t("Preferences")), false).clicked() {
            // Signed in, the account's own page: it is what the row is.
            *action = Some(if signed_in { Action::Lefa(crate::app::lefa::LefaAction::OpenPreferences) } else { Action::Preferences });
        }
    });
}

/// What sits at the right end of a navigation row.
enum Trail {
    Keys(&'static str),
    Icon(char),
}

/// One row of the navigation: an icon and a word, the full width.
///
/// The row you are on is the one place the accent appears — a short bar at
/// its left edge, as the mode rail marks the mode.
fn nav_row(ui: &mut Ui, icon: char, label: &str, trail: Option<Trail>, current: bool) -> egui::Response {
    let enabled = ui.is_enabled();
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), theme::metric::FIELD),
        if enabled { Sense::click() } else { Sense::hover() },
    );
    let name = label.to_owned();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, enabled, current, &name));
    let hovered = enabled && response.hovered();
    let painter = ui.painter();
    if current {
        painter.rect_filled(rect, theme::radius::CARD, theme::selected());
        let bar = Rect::from_center_size(egui::pos2(rect.left() + 1.5, rect.center().y), vec2(2.0, 16.0));
        painter.rect_filled(bar, 1, theme::accent());
    } else if hovered {
        painter.rect_filled(rect, theme::radius::CARD, theme::hover());
    }
    let fade = if enabled { 1.0 } else { 0.6 };
    let ink = if current || hovered { theme::ink() } else { theme::ink_muted() }.gamma_multiply(fade);
    let ink_label = if enabled { theme::ink() } else { theme::ink_muted().gamma_multiply(fade) };
    let x = rect.left() + theme::space::MD;
    painter.text(
        egui::pos2(x + theme::metric::ICON / 2.0, rect.center().y),
        egui::Align2::CENTER_CENTER,
        icon,
        ultima_egui::icon_font(theme::metric::ICON),
        ink,
    );
    painter.text(
        egui::pos2(x + theme::metric::ICON + theme::space::MD, rect.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(theme::text::BODY),
        ink_label,
    );
    let right = egui::pos2(rect.right() - theme::space::MD, rect.center().y);
    match trail {
        Some(Trail::Keys(keys)) => {
            painter.text(right, egui::Align2::RIGHT_CENTER, keys, egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
        }
        Some(Trail::Icon(icon)) => {
            painter.text(right, egui::Align2::RIGHT_CENTER, icon, ultima_egui::icon_font(theme::metric::ICON_SM), ink);
        }
        None => {}
    }
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
    }
    if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response }
}

// ---------------------------------------------------------------------------
// the page
// ---------------------------------------------------------------------------

fn page(ui: &mut Ui, view: &View<'_>, draft: &mut Draft, action: &mut Option<Action>) {
    ui.spacing_mut().item_spacing = vec2(GAP, theme::space::XS);
    let width = ui.available_width();
    ui.set_width(width);

    // The title, and the way back to a model still open behind Home.
    ui.horizontal(|ui| {
        ui.vertical(|ui| {
            let (title, under) = if view.first_launch {
                (t("Welcome to Litor"), t("Build, pose, check and photograph brick models on your Mac"))
            } else {
                (t("Home"), t("Start a model, or pick up where you left off"))
            };
            ui.label(RichText::new(title).font(ultima_egui::font(ultima_egui::tokens::typography::H5)).color(theme::ink()));
            ui.label(RichText::new(under).size(theme::text::BODY).color(theme::ink_muted()));
        });
        if let Some(name) = &view.back_to {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let back = ui.add(
                    ultima_egui::Button::new(tf("Back to {name}", &[("name", name)]))
                        .secondary()
                        .trailing_icon(lucide::ARROW_RIGHT),
                );
                if back.tip(t("Return to the model that is still open · Esc")).clicked() {
                    *action = Some(Action::Back);
                }
            });
        }
    });
    ui.add_space(theme::space::XXL + theme::space::MD);

    // Three ways in.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = GAP;
        let each = (width - GAP * 2.0) / 3.0;
        let cards = [
            (lucide::PLUS, t("New project"), t("Empty model in BUILD"), Command::NewDocument.shortcut_label(), Action::New),
            (lucide::FOLDER_OPEN, t("Open project"), t("A .litor file on this Mac"), Command::Open.shortcut_label(), Action::Open),
            (
                lucide::FILE_INPUT,
                t("Import model"),
                t(".io · .ldr · .mpd — the original stays untouched"),
                Command::Import.shortcut_label(),
                Action::Import,
            ),
        ];
        for (icon, title, under, keys, what) in cards {
            if action_card(ui, each, icon, title, under, &keys).clicked() {
                *action = Some(what);
            }
        }
    });
    ui.add_space(theme::space::XL);

    // Where a dropped file goes, said quietly.
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(theme::metric::ICON_SM), Sense::hover());
        ui.painter().text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            lucide::INFO,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            theme::ink_muted(),
        );
        ui.label(
            RichText::new(t("Drop a .litor, .io, .ldr or .mpd file anywhere in this window to open it"))
                .size(theme::text::LABEL)
                .color(theme::ink_muted()),
        );
    });
    ui.add_space(theme::space::XXL + theme::space::MD);

    if let Some(recovery) = &view.recovery {
        recovery_card(ui, recovery, action);
        ui.add_space(theme::space::XXL + theme::space::MD);
    }

    // Two columns: Recent fills, the right column is fixed. The right one is
    // laid out first so Recent can be at least as tall as it.
    let top = ui.cursor().min;
    let right_w = RIGHT_COLUMN.min(width * 0.45);
    let left_w = (width - right_w - GAP).max(0.0);
    let mut right = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("litor.home.right")
            .max_rect(Rect::from_min_size(egui::pos2(top.x + left_w + GAP, top.y), vec2(right_w, f32::INFINITY)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    right.spacing_mut().item_spacing.y = GAP;
    lefa_card(&mut right, view, draft, action);
    if view.first_launch || view.recent.is_empty() {
        sample_card(&mut right, view, action);
    }
    if view.first_launch {
        keys_card(&mut right);
    }
    let right_rect = right.min_rect();

    let mut left = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("litor.home.left")
            .max_rect(Rect::from_min_size(top, vec2(left_w, f32::INFINITY)))
            .layout(egui::Layout::top_down(egui::Align::Min)),
    );
    recent_card(&mut left, view, draft, action, right_rect.height());
    let left_rect = left.min_rect();
    ui.advance_cursor_after_rect(left_rect.union(right_rect));
}

/// A raised card: the surface, Ultima's large radius, 20 inside.
fn card<R>(ui: &mut Ui, edge: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(theme::raised())
        .corner_radius(CARD_RADIUS)
        .stroke(Stroke::new(1.0, edge.unwrap_or(theme::hairline_colour())))
        .inner_margin(egui::Margin::same(CARD_PAD as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            add(ui)
        })
        .inner
}

/// A card's heading.
fn heading(ui: &mut Ui, text: &str) {
    ui.label(
        RichText::new(text)
            .font(egui::FontId::new(theme::text::TITLE, ultima_egui::family(600)))
            .color(theme::ink()),
    );
}

/// An icon on a square tile, grey: the cards' mark.
fn tile(ui: &Ui, rect: Rect, icon: char, ink: Color32) {
    ui.painter().rect_filled(rect, theme::radius::CARD, theme::slot());
    ui.painter().text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        ultima_egui::icon_font(theme::metric::ICON),
        ink,
    );
}

/// A key hint in a box: `Cmd+N`.
fn keys(ui: &Ui, right_top: egui::Pos2, text: &str) {
    // A command whose key was taken away in Preferences shows none.
    if text.is_empty() {
        return;
    }
    let text = &*crate::i18n::native(text);
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(theme::text::LABEL),
        theme::ink_muted(),
    );
    let size = vec2(galley.size().x + theme::space::MD * 2.0 - 4.0, 20.0);
    let rect = Rect::from_min_size(egui::pos2(right_top.x - size.x, right_top.y), size);
    ui.painter().rect(rect, theme::radius::SWATCH, theme::raised(), Stroke::new(1.0, theme::edge()), StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, theme::ink_muted());
}

/// One line of text, cut short with an ellipsis if it will not fit.
fn line(ui: &Ui, text: &str, size: f32, weight: u16, colour: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        egui::FontId::new(size, ultima_egui::family(weight)),
        colour,
    );
    job.wrap = egui::text::TextWrapping {
        max_width: width.max(1.0),
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

/// New, Open, Import: the whole card is the button.
fn action_card(ui: &mut Ui, width: f32, icon: char, title: &str, under: &str, shortcut: &str) -> egui::Response {
    let shortcut = &*crate::i18n::native(shortcut);
    let (rect, response) = ui.allocate_exact_size(vec2(width, ACTION_HEIGHT), Sense::click());
    let name = if shortcut.is_empty() { title.to_owned() } else { format!("{title} · {shortcut}") };
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let fill = if response.hovered() { theme::hover() } else { theme::raised() };
    ui.painter().rect(rect, CARD_RADIUS, fill, Stroke::new(1.0, theme::hairline_colour()), StrokeKind::Inside);
    let inner = rect.shrink(CARD_PAD);
    tile(ui, Rect::from_min_size(inner.min, egui::Vec2::splat(TILE)), icon, theme::ink());
    keys(ui, inner.right_top(), shortcut);
    let title_g = line(ui, title, theme::text::TITLE, 600, theme::ink(), inner.width());
    let under_g = line(ui, under, theme::text::LABEL, 400, theme::ink_muted(), inner.width());
    let under_y = inner.bottom() - under_g.size().y;
    let title_y = under_y - theme::space::XS - title_g.size().y;
    ui.painter().galley(egui::pos2(inner.left(), title_y), title_g, theme::ink());
    ui.painter().galley(egui::pos2(inner.left(), under_y), under_g, theme::ink_muted());
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, CARD_RADIUS);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

// ---------------------------------------------------------------------------
// recovery
// ---------------------------------------------------------------------------

/// Unsaved work from a session that did not end cleanly. Amber, because it
/// wants a look; one line of buttons, Restore the one to press.
fn recovery_card(ui: &mut Ui, recovery: &Recovery, action: &mut Option<Action>) {
    egui::Frame::NONE
        .fill(theme::raised())
        .corner_radius(CARD_RADIUS)
        .stroke(Stroke::new(1.0, theme::warn().gamma_multiply(0.55)))
        .inner_margin(egui::Margin::symmetric(theme::space::XXL as i8, theme::space::XL as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(32.0), Sense::hover());
                tile(ui, rect, lucide::ARCHIVE_RESTORE, theme::warn());
                ui.add_space(theme::space::XS);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    ui.label(RichText::new(&recovery.title).size(theme::text::BODY).color(theme::ink()));
                    ui.label(RichText::new(&recovery.detail).size(theme::text::LABEL).color(theme::ink_muted()));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::MD;
                    let restore = ui.add(ultima_egui::Button::new(t("Restore")).primary().size(ultima_egui::Size::Sm));
                    if restore
                        .tip(t("Open the autosave as an unsaved model. The saved file is not touched until you save."))
                        .clicked()
                    {
                        *action = Some(Action::Restore);
                    }
                    let _ = ui
                        .add_enabled(false, ultima_egui::Button::new(t("Compare")).secondary().size(ultima_egui::Size::Sm))
                        .disabled_tip(t("Coming soon — Restore opens the autosave unsaved, so nothing is overwritten"));
                    let discard = ui.add(ultima_egui::Button::new(t("Discard")).ghost().size(ultima_egui::Size::Sm));
                    if discard.tip(t("Throw the autosave away")).clicked() {
                        *action = Some(Action::Discard);
                    }
                });
            });
        });
}

// ---------------------------------------------------------------------------
// recent files
// ---------------------------------------------------------------------------

fn recent_card(ui: &mut Ui, view: &View<'_>, draft: &mut Draft, action: &mut Option<Action>, min_height: f32) {
    card(ui, None, |ui| {
        ui.set_min_height((min_height - CARD_PAD * 2.0).max(0.0));
        ui.horizontal(|ui| {
            ui.set_min_height(theme::metric::FIELD);
            heading(ui, t("Recent"));
            if !view.recent.is_empty() {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let field = ui.add(
                        ultima_egui::TextInput::new(&mut draft.filter)
                            .hint(t("Filter recent files"))
                            .leading_icon(lucide::SEARCH)
                            .width(220.0)
                            .id_salt("litor.home.filter"),
                    );
                    crate::ui::name(&field, t("Filter recent files"));
                });
            }
        });
        ui.add_space(theme::space::MD);

        if view.recent.is_empty() {
            empty_recent(ui);
            return;
        }

        let needle = draft.filter.trim().to_lowercase();
        let matching: Vec<&(&RecentFile, Reach)> = view
            .recent
            .iter()
            .filter(|(f, _)| {
                needle.is_empty() || f.name.to_lowercase().contains(&needle) || f.path.to_lowercase().contains(&needle)
            })
            .collect();
        if matching.is_empty() {
            ui.add_space(theme::space::XL);
            ui.label(
                RichText::new(tf("Nothing here matches '{filter}'", &[("filter", &draft.filter.trim())]))
                    .size(theme::text::BODY)
                    .color(theme::ink_muted()),
            );
            return;
        }
        let shown = if draft.show_all { matching.len() } else { matching.len().min(RECENT_SHOWN) };
        ui.spacing_mut().item_spacing.y = theme::space::XS;
        for (file, reach) in matching.iter().take(shown) {
            ui.push_id(&file.path, |ui| recent_row(ui, view, file, *reach, action));
        }

        // How much of the list this is, and the rest of it.
        if matching.len() > RECENT_SHOWN || view.recent.len() > RECENT_SHOWN {
            ui.add_space(theme::space::MD);
            ui.horizontal(|ui| {
                let total = view.recent.len();
                let what = if needle.is_empty() {
                    tf("{shown} of {total} recent files", &[("shown", &shown), ("total", &total)])
                } else {
                    tf(
                        "{shown} of {matching} matching · {total} recent files",
                        &[("shown", &shown), ("matching", &matching.len()), ("total", &total)],
                    )
                };
                ui.label(RichText::new(what).size(theme::text::LABEL).color(theme::ink_muted()));
                if matching.len() > RECENT_SHOWN {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let label = if draft.show_all { t("Show fewer") } else { t("Show all") };
                        let button = ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm);
                        let button = if draft.show_all { button } else { button.trailing_icon(lucide::ARROW_RIGHT) };
                        if ui.add(button).clicked() {
                            draft.show_all = !draft.show_all;
                        }
                    });
                }
            });
        }
    });
}

fn empty_recent(ui: &mut Ui) {
    ui.vertical_centered(|ui| {
        ui.add_space(96.0);
        let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(48.0), Sense::hover());
        tile(ui, rect, lucide::FOLDER_OPEN, theme::ink_muted());
        ui.add_space(theme::space::XL);
        ui.label(
            RichText::new(t("No recent models yet"))
                .font(egui::FontId::new(theme::text::TITLE, ultima_egui::family(600)))
                .color(theme::ink()),
        );
        ui.label(
            RichText::new(t("Models you create, open or import will show up here."))
                .size(theme::text::LABEL)
                .color(theme::ink_muted()),
        );
        ui.add_space(96.0);
    });
}

/// One recent file. The whole row opens it; when it cannot be opened the row
/// says why, in amber or red with a mark beside the words, and its button is
/// the one thing that fixes it.
fn recent_row(ui: &mut Ui, view: &View<'_>, file: &RecentFile, reach: Reach, action: &mut Option<Action>) {
    let width = ui.available_width();
    let (rect, row) = ui.allocate_exact_size(vec2(width, ROW_HEIGHT), Sense::click());
    let name = format!("{}.{}", file.name, file.kind);
    row.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let ready = reach == Reach::Ready;

    // The buttons first, laid out right to left, so the text knows where to stop.
    let pad = theme::space::MD;
    let buttons = Rect::from_min_max(egui::pos2(rect.left() + width * 0.5, rect.top()), egui::pos2(rect.right() - pad, rect.bottom()));
    let mut button_ui = ui.new_child(
        egui::UiBuilder::new().max_rect(buttons).layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    button_ui.spacing_mut().item_spacing.x = theme::space::MD;
    let more = button_ui.add(ultima_egui::IconButton::new(lucide::ELLIPSIS, tf("More for {name}", &[("name", &name)])).size(ultima_egui::Size::Sm));
    ultima_egui::dropdown_menu(&more, 200.0, |ui| {
        let finder = t("Show in Finder");
        if ui.add(ultima_egui::MenuItem::new(finder).icon(lucide::FOLDER_OPEN).enabled(reach != Reach::DriveMissing)).clicked() {
            *action = Some(Action::ShowInFinder(file.path.clone()));
        }
        if ui.add(ultima_egui::MenuItem::new(t("Copy path")).icon(lucide::COPY)).clicked() {
            *action = Some(Action::CopyPath(file.path.clone()));
        }
        if ui.add(ultima_egui::MenuItem::new(t("Remove from list")).icon(lucide::X)).clicked() {
            *action = Some(Action::Forget(file.path.clone()));
        }
    });
    let (label, fix) = match reach {
        Reach::Ready => (t("Open"), Action::OpenRecent(file.path.clone())),
        Reach::Missing => (t("Locate…"), Action::Locate(file.path.clone())),
        Reach::NoPermission => (t("Grant access…"), Action::Locate(file.path.clone())),
        Reach::DriveMissing => (t("Retry"), Action::Retry),
    };
    let button = button_ui.add(ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm));
    let tip = match reach {
        Reach::Ready => tf("Open {name}", &[("name", &name)]),
        Reach::Missing => t("Find where it went, and this row follows it").to_owned(),
        Reach::NoPermission => t("Pick the file to give Litor permission to read it").to_owned(),
        Reach::DriveMissing => t("Connect the drive, then look again").to_owned(),
    };
    if button.clone().tip(tip).clicked() {
        *action = Some(fix);
    }
    let text_right = button_ui.min_rect().left() - theme::space::XL;

    let hovered = row.hovered() || more.hovered() || button.hovered();
    if hovered {
        ui.painter().rect_filled(rect, theme::radius::CARD, theme::hover());
    }
    if ready && row.clicked() {
        *action = Some(Action::OpenRecent(file.path.clone()));
    }

    // The picture: there is none cheap enough to draw here yet, so a tile
    // marked by kind — a project is a box, a model file is a file.
    let thumb = Rect::from_min_size(egui::pos2(rect.left() + pad, rect.center().y - THUMB.y / 2.0), THUMB);
    let mark = if file.kind == "litor" || file.kind == "json" { lucide::BOX } else { lucide::FILE_BOX };
    let fade: f32 = if ready { 1.0 } else { 0.5 };
    ui.painter().rect_filled(thumb, theme::radius::CARD, theme::slot().gamma_multiply(fade.max(0.8)));
    ui.painter().text(
        thumb.center(),
        egui::Align2::CENTER_CENTER,
        mark,
        ultima_egui::icon_font(theme::metric::ICON),
        theme::ink_muted().gamma_multiply(fade),
    );

    // The name and its kind.
    let x = thumb.right() + theme::space::XL;
    let avail = (text_right - x).max(40.0);
    let name_ink = if ready { theme::ink() } else { theme::ink_muted() };
    let tag = format!(".{}", file.kind);
    let tag_g = line(ui, &tag, theme::text::LABEL, 400, theme::ink_muted(), 80.0);
    let tag_w = tag_g.size().x + theme::space::MD * 2.0;
    let name_g = line(ui, &file.name, theme::text::BODY, 500, name_ink, avail - tag_w - theme::space::MD);
    let top_y = rect.center().y - name_g.size().y - 1.0;
    let name_w = name_g.size().x;
    let name_h = name_g.size().y;
    ui.painter().galley(egui::pos2(x, top_y), name_g, name_ink);
    let tag_rect = Rect::from_min_size(
        egui::pos2(x + name_w + theme::space::MD, top_y + (name_h - 20.0) / 2.0),
        vec2(tag_w, 20.0),
    );
    ui.painter().rect_filled(tag_rect, theme::radius::SWATCH, theme::slot());
    ui.painter().galley(tag_rect.center() - tag_g.size() / 2.0, tag_g, theme::ink_muted());

    // What happened last, or what is wrong; then where it is.
    let meta_y = rect.center().y + 3.0;
    let mut cx = x;
    let (state_icon, state_text, state_ink) = match reach {
        Reach::Ready => match &file.imported_from {
            Some(from) if file.kind == "litor" => (Some(lucide::FILE_INPUT), tf("Imported from {from}", &[("from", from)]), theme::ink_muted()),
            _ => (None, touched(file.touch, &ago(view.now, file.at)), theme::ink_muted()),
        },
        Reach::Missing => (Some(lucide::TRIANGLE_ALERT), t("File moved or renamed").to_owned(), theme::warn()),
        Reach::NoPermission => (Some(lucide::LOCK), t("No permission to read").to_owned(), theme::bad()),
        Reach::DriveMissing => (Some(lucide::UNPLUG), t("Drive not connected").to_owned(), theme::ink_muted()),
    };
    if let Some(icon) = state_icon {
        let size = theme::metric::ICON_SM - 2.0;
        ui.painter().text(
            egui::pos2(cx + size / 2.0, meta_y + 8.0),
            egui::Align2::CENTER_CENTER,
            icon,
            ultima_egui::icon_font(size),
            state_ink,
        );
        cx += size + theme::space::XS;
    }
    let state_g = line(ui, &state_text, theme::text::LABEL, 400, state_ink, (text_right - cx).max(1.0));
    let state_w = state_g.size().x;
    ui.painter().galley(egui::pos2(cx, meta_y), state_g, state_ink);
    cx += state_w;
    // A label the row can be found by, for the states that need saying.
    if !ready {
        let state_rect = Rect::from_min_size(egui::pos2(x, meta_y), vec2(cx - x, 16.0));
        let id = ui.scope_id().with("state");
        let response = ui.interact(state_rect, id, Sense::hover());
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &state_text));
    }
    let sep = " · ";
    let path = short_path(&file.path, view.home_dir.as_deref());
    let rest = (text_right - cx).max(0.0);
    if rest > 24.0 {
        let path_g = line(ui, &format!("{sep}{path}"), theme::text::LABEL, 400, theme::ink_muted(), rest);
        ui.painter().galley(egui::pos2(cx, meta_y), path_g, theme::ink_muted());
    }
    if ready {
        row.on_hover_cursor(egui::CursorIcon::PointingHand).tip(&file.path);
    } else {
        row.tip(&file.path);
    }
}

/// What happened to a recent file last, and when: "Saved 2h ago".
fn touched(touch: Touch, when: &str) -> String {
    match touch {
        Touch::Opened => tf("Opened {when}", &[("when", &when)]),
        Touch::Saved => tf("Saved {when}", &[("when", &when)]),
        Touch::Imported => tf("Imported {when}", &[("when", &when)]),
    }
}

/// A path as a person reads it: the home folder as `~`.
///
/// Either separator ends the home folder, so `C:\Users\a\Models\x.litor`
/// reads `~\Models\x.litor`; on Windows the drive and folder names match
/// in any case, as the file system does.
pub fn short_path(path: &str, home: Option<&str>) -> String {
    let home = home.map(|h| h.trim_end_matches(['/', '\\'])).filter(|h| !h.is_empty());
    let Some(home) = home else { return path.to_owned() };
    let Some(head) = path.get(..home.len()) else { return path.to_owned() };
    let same = if cfg!(windows) { head.eq_ignore_ascii_case(home) } else { head == home };
    let rest = &path[home.len()..];
    if same && rest.starts_with(['/', '\\']) { format!("~{rest}") } else { path.to_owned() }
}

/// How long ago, the way the row says it: "just now", "5 min ago", "2h ago",
/// "yesterday", "3 days ago", "on 18 Oct".
pub fn ago(now: u64, then: u64) -> String {
    let secs = now.saturating_sub(then);
    match secs {
        0..60 => t("just now").to_owned(),
        60..3_600 => tf("{n} min ago", &[("n", &(secs / 60))]),
        3_600..86_400 => tf("{n}h ago", &[("n", &(secs / 3_600))]),
        86_400..172_800 => t("yesterday").to_owned(),
        172_800..604_800 => tf("{n} days ago", &[("n", &(secs / 86_400))]),
        _ => {
            let (_, month, day) = civil(then / 86_400);
            const MONTHS: [&str; 12] =
                ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
            tf("on {day} {month}", &[("day", &day), ("month", &t(MONTHS[(month as usize - 1).min(11)]))])
        }
    }
}

/// Days since the epoch as a calendar date (UTC), after Howard Hinnant's
/// `civil_from_days`.
pub(crate) fn civil(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    let year = yoe + era * 400 + i64::from(month <= 2);
    (year, month, day)
}

// ---------------------------------------------------------------------------
// the right column
// ---------------------------------------------------------------------------

/// LEFA: what connecting would do and what it never does, or the account
/// and the way to its projects.
fn lefa_card(ui: &mut Ui, view: &View<'_>, draft: &mut Draft, action: &mut Option<Action>) {
    use crate::app::lefa::LefaAction;
    use crate::ui::lefa::AccountShown;
    let account = view.lefa.account;
    card(ui, None, |ui| {
        ui.horizontal(|ui| {
            heading(ui, "LEFA");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                status_badge(ui, account.label());
            });
        });
        let text = if account.has_account() {
            tf(
                "@{handle} · {projects}. Open your projects on this Mac, or keep working on one you have.",
                &[("handle", &view.lefa.handle), ("projects", &crate::i18n::plural(view.lefa.rows.len(), "{n} project", "{n} projects"))],
            )
        } else {
            t("Connect your LEFA account to sync models between Macs and read 3D feedback here. Litor never publishes anything on its own.")
                .to_owned()
        };
        ui.add(egui::Label::new(RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())).wrap());
        ui.add_space(theme::space::XS);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XL;
            match account {
                AccountShown::Connected | AccountShown::Offline => {
                    let open = ultima_egui::Button::new(t("Open LEFA")).secondary().size(ultima_egui::Size::Sm).trailing_icon(lucide::ARROW_RIGHT);
                    if ui.add(open).clicked() {
                        draft.page = Page::Lefa;
                    }
                }
                AccountShown::Checking => {}
                AccountShown::SignedOut | AccountShown::Reconnect => {
                    let label = if account == AccountShown::Reconnect { t("Reconnect") } else { t("Connect LEFA") };
                    let connect = ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::LOG_IN);
                    if ui.add(connect).clicked() {
                        *action = Some(Action::Lefa(LefaAction::Connect));
                    }
                    let what = ultima_egui::Button::new(t("What is LEFA?")).ghost().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK);
                    if ui.add(what).clicked() {
                        *action = Some(Action::Lefa(LefaAction::OpenWeb("/about".into())));
                    }
                }
            }
        });
    });
}

/// A grey pill with a dot: a state, said in words.
fn status_badge(ui: &mut Ui, text: &str) {
    let galley = ui.painter().layout_no_wrap(
        text.to_owned(),
        egui::FontId::proportional(theme::text::LABEL),
        theme::ink_muted(),
    );
    let size = vec2(galley.size().x + 22.0, 22.0);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect_filled(rect, theme::radius::SWATCH, theme::slot());
    ui.painter().circle_filled(egui::pos2(rect.left() + 9.0, rect.center().y), 2.5, theme::ink_muted());
    ui.painter().galley(egui::pos2(rect.left() + 15.0, rect.center().y - galley.size().y / 2.0), galley, theme::ink_muted());
}

/// The sample, offered while there is nothing of your own to open.
fn sample_card(ui: &mut Ui, view: &View<'_>, action: &mut Option<Action>) {
    card(ui, None, |ui| {
        heading(ui, t("Try it with a real model"));
        ui.add(
            egui::Label::new(
                RichText::new(t("Rigged and split into steps, so every workspace has something to show"))
                    .size(theme::text::LABEL)
                    .color(theme::ink_muted()),
            )
            .wrap(),
        );
        ui.add_space(theme::space::XS);
        egui::Frame::NONE
            .fill(theme::canvas())
            .corner_radius(theme::radius::CARD)
            .inner_margin(egui::Margin::same(theme::space::MD as i8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(40.0), Sense::hover());
                    tile(ui, rect, lucide::BOXES, theme::ink_muted());
                    ui.add_space(theme::space::XS);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = theme::space::XXS;
                        ui.add_space(theme::space::XXS);
                        ui.label(RichText::new(litor_build::demo::SAMPLE_NAME).size(theme::text::BODY).color(theme::ink()));
                        ui.label(
                            RichText::new(t("2,317 parts · 761 steps"))
                                .size(theme::text::LABEL)
                                .color(theme::ink_muted()),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let open = ui
                            .add_enabled(
                                view.sample_blocked.is_none(),
                                ultima_egui::Button::new(t("Open")).secondary().size(ultima_egui::Size::Sm),
                            )
                            .disabled_tip(view.sample_blocked.unwrap_or_default());
                        crate::ui::name(&open, t("Open the sample"));
                        if open.clicked() {
                            *action = Some(Action::Sample);
                        }
                    });
                });
            });
    });
}

/// The three keys worth knowing on day one.
fn keys_card(ui: &mut Ui) {
    card(ui, None, |ui| {
        heading(ui, t("Three keys to start"));
        for (what, key) in [
            (t("Every shortcut, any time"), Command::KeyboardHelp.shortcut_label()),
            (t("Command palette"), Command::Palette.shortcut_label()),
            (t("Frame the selection, or the whole model"), Command::FrameSelection.shortcut_label()),
        ] {
            ui.horizontal(|ui| {
                ui.set_min_height(theme::metric::ROW);
                ui.label(RichText::new(what).size(theme::text::LABEL).color(theme::ink_muted()));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let (rect, _) = ui.allocate_exact_size(vec2(1.0, 20.0), Sense::hover());
                    keys(ui, rect.right_top(), &key);
                });
            });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_reads_the_way_a_person_says_it() {
        let now = 1_800_000_000;
        assert_eq!(ago(now, now), "just now");
        assert_eq!(ago(now, now - 5 * 60), "5 min ago");
        assert_eq!(ago(now, now - 2 * 3_600), "2h ago");
        assert_eq!(ago(now, now - 30 * 3_600), "yesterday");
        assert_eq!(ago(now, now - 3 * 86_400), "3 days ago");
        // 2026-10-18 00:00 UTC.
        assert_eq!(ago(now, 1_792_281_600), "on 18 Oct");
        assert_eq!(ago(now, now + 10), "just now", "a clock that went back is not the future");
    }

    #[test]
    fn the_calendar_is_right_at_its_edges() {
        assert_eq!(civil(0), (1970, 1, 1));
        assert_eq!(civil(19_782), (2024, 2, 29));
        assert_eq!(civil(20_454), (2026, 1, 1));
    }

    #[test]
    fn the_home_folder_reads_as_a_tilde() {
        assert_eq!(short_path("/Users/a/Models/x.litor", Some("/Users/a")), "~/Models/x.litor");
        assert_eq!(short_path("/Users/ab/x.litor", Some("/Users/a")), "/Users/ab/x.litor");
        assert_eq!(short_path("/Volumes/S/x.ldr", Some("/Users/a")), "/Volumes/S/x.ldr");
        assert_eq!(short_path("/Volumes/S/x.ldr", None), "/Volumes/S/x.ldr");
    }

    #[test]
    fn every_home_icon_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for glyph in [
            lucide::HOUSE,
            lucide::FOLDER,
            lucide::LAYOUT_GRID,
            lucide::BOX,
            lucide::KEYBOARD,
            lucide::BOOK_OPEN,
            lucide::EXTERNAL_LINK,
            lucide::PLUS,
            lucide::FOLDER_OPEN,
            lucide::FILE_INPUT,
            lucide::INFO,
            lucide::ARCHIVE_RESTORE,
            lucide::SEARCH,
            lucide::ELLIPSIS,
            lucide::COPY,
            lucide::X,
            lucide::FILE_BOX,
            lucide::TRIANGLE_ALERT,
            lucide::LOCK,
            lucide::UNPLUG,
            lucide::LOG_IN,
            lucide::BOXES,
            lucide::ARROW_RIGHT,
        ] {
            assert!(
                ctx.fonts_mut(|f| f.has_glyph(&font, glyph)),
                "U+{:04X} is not in Ultima's icon font",
                glyph as u32
            );
        }
    }
}
