//! LEFA's screens and pieces, drawn: the Connect dialog (LF-01), the account
//! card (LF-02), the Share button and its menu (LF-05), the status bar's
//! indicator and popover (LF-16), the list of projects on Home (LF-03) and
//! Download & open (LF-04).
//!
//! Drawn here, decided elsewhere: each function takes what it shows and
//! returns what was pressed, and `app/lefa/` carries it out — so a test can
//! draw any state without a network or a GPU.
//!
//! The calm rules hold: grey chrome; orange only for the current step of a
//! checklist and a dialog's one primary button; amber and red only as a dot
//! or an icon next to words.

use egui::{Align, Color32, Layout, Rect, RichText, Sense, Stroke, StrokeKind, Ui, vec2};
use ultima_egui::icons as lucide;

use crate::app::lefa::indicator::{Indicator, Shown};
use crate::app::lefa::remote::{RemoteRow, RemoteStatus};
use crate::app::lefa::{AccountState, Activity, LefaAction, Step, StepState, connect::Mode};
use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::dialogs::{self, Tint};
use crate::ui::home::Action;
use crate::ui::kit::Tip;
use litor_lefa::LinkState;

/// The account, as a screen shows it: [`AccountState`] without the details.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AccountShown {
    #[default]
    SignedOut,
    Checking,
    Connected,
    Reconnect,
    Offline,
}

impl AccountShown {
    pub fn of(state: &AccountState) -> Self {
        match state {
            AccountState::SignedOut => Self::SignedOut,
            AccountState::Checking => Self::Checking,
            AccountState::Connected(_) => Self::Connected,
            AccountState::ReconnectNeeded => Self::Reconnect,
            AccountState::Offline => Self::Offline,
        }
    }

    /// The word after the dot.
    pub fn label(self) -> &'static str {
        match self {
            Self::SignedOut => t("Not connected"),
            Self::Checking => t("Checking the account…"),
            Self::Connected => t("Signed in"),
            Self::Reconnect => t("Reconnect needed"),
            Self::Offline => t("Offline"),
        }
    }

    /// Whether there is an account to show at all.
    pub fn has_account(self) -> bool {
        matches!(self, Self::Connected | Self::Offline | Self::Reconnect)
    }
}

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
    RichText::new(text).font(egui::FontId::new(theme::text::BODY, ultima_egui::family(500))).color(theme::ink())
}

fn title(text: &str) -> RichText {
    RichText::new(text).font(egui::FontId::new(theme::text::TITLE, ultima_egui::family(600))).color(theme::ink())
}

/// A glyph in a box of `size`, centred on the line.
fn glyph(ui: &mut Ui, icon: char, size: f32, ink: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(size, size.max(16.0)), Sense::hover());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(size), ink);
    response
}

/// A small dot in front of words.
fn dot(ui: &mut Ui, ink: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(6.0, 16.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.0, ink);
}

/// A line that says what went wrong: a red dot, then words.
pub fn error_line(ui: &mut Ui, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        dot(ui, theme::bad());
        ui.add(egui::Label::new(body(text)).wrap());
    });
}

/// Words with an icon after them that read as a link: underlined on hover.
fn link(ui: &mut Ui, lead: Option<char>, text: &str, trail: Option<char>) -> egui::Response {
    // Painted rather than laid out as a label, so the link is one control
    // with one name, not a label with a button over it.
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(theme::text::BODY), theme::ink());
    let icon = theme::metric::ICON_SM;
    let gap = theme::space::SM;
    let lead_w = if lead.is_some() { icon + gap } else { 0.0 };
    let trail_w = if trail.is_some() { gap + icon } else { 0.0 };
    let size = vec2(lead_w + galley.size().x + trail_w, galley.size().y.max(20.0));
    let (rect, response) = ui.allocate_exact_size(size, Sense::click());
    let painter = ui.painter();
    if let Some(glyph) = lead {
        painter.text(egui::pos2(rect.left() + icon / 2.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, ultima_egui::icon_font(icon), theme::ink_muted());
    }
    let text_pos = egui::pos2(rect.left() + lead_w, rect.center().y - galley.size().y / 2.0);
    let underline = egui::Rect::from_min_size(text_pos, galley.size());
    let ink = if response.hovered() { theme::ink() } else { theme::ink_bright() };
    painter.galley(text_pos, galley, ink);
    painter.hline(underline.x_range(), underline.bottom(), Stroke::new(1.0, ink));
    if let Some(glyph) = trail {
        painter.text(egui::pos2(rect.right() - icon / 2.0, rect.center().y), egui::Align2::CENTER_CENTER, glyph, ultima_egui::icon_font(icon), theme::ink());
    }
    let name = text.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &name));
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The avatar: the handle's first letter on a grey disc.
fn avatar(ui: &mut Ui, handle: &str, size: f32) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(size), Sense::hover());
    ui.painter().circle(rect.center(), size / 2.0, theme::canvas(), Stroke::new(1.0, theme::hairline_colour()));
    let letter: String = handle.chars().next().map(|c| c.to_uppercase().collect()).unwrap_or_else(|| "?".into());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, letter, egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
}

fn primary(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm))
}

fn secondary(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm))
}

fn ghost(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm))
}

// ---------------------------------------------------------------------------
// Connect (LF-01, 01b, 01c)
// ---------------------------------------------------------------------------

/// What the Connect dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct ConnectView<'a> {
    pub mode: Mode,
    /// What went wrong, in words.
    pub error: Option<&'a str>,
    /// A token is being checked.
    pub busy: bool,
    /// The browser took too long.
    pub expired: bool,
    /// Where the token is kept: "the macOS Keychain".
    pub keychain: &'a str,
}

/// What the Connect dialog asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectAction {
    Close,
    /// Continue in browser.
    Browser,
    /// The link expired: start the browser again.
    TryAgain,
    UseToken,
    /// Leave the browser and go back to the first face.
    Back,
    /// Check the token typed.
    Submit,
    /// LEFA > Settings > Connections, where tokens are made.
    OpenTokenPage,
    /// The connect page, opened again.
    OpenAgain,
}

const CONNECT_ID: &str = "litor.lefa.connect";
const CONNECT_WIDTH: f32 = 480.0;

/// The Connect dialog, on whichever face `view.mode` says. `token` is the
/// field's text and `show` whether its characters are shown.
pub fn connect_dialog(ctx: &egui::Context, view: &ConnectView<'_>, token: &mut String, show: &mut bool) -> Option<ConnectAction> {
    match view.mode {
        Mode::Choose => connect_choose(ctx, view),
        Mode::Token => connect_token(ctx, view, token, show),
        Mode::Waiting => connect_waiting(ctx, view),
    }
}

fn connect_choose(ctx: &egui::Context, view: &ConnectView<'_>) -> Option<ConnectAction> {
    let action = std::cell::Cell::new(None);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: CONNECT_ID,
            width: CONNECT_WIDTH,
            icon: Some((lucide::CLOUD, Tint::Plain)),
            title: t("Connect to LEFA"),
            under: Some(t("Keep versions of your models online, and hear what people think of them.")),
            note: Some(t("Litor works without a LEFA account.")),
            close: true,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                egui::Frame::NONE
                    .fill(theme::slot())
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(egui::Margin::same(theme::space::XL as i8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = theme::space::XL;
                        for (icon, what, detail) in [
                            (
                                lucide::CLOUD_UPLOAD,
                                t("Sync versions"),
                                t("Saved revisions upload privately. What others see stays the same."),
                            ),
                            (lucide::GLOBE, t("Publish creations"), t("You pick the version everyone sees, and only when you say so.")),
                            (
                                lucide::MESSAGE_CIRCLE,
                                t("Feedback in Litor"),
                                t("Comments from LEFA show up as pins on the parts they mention."),
                            ),
                        ] {
                            ui.horizontal_top(|ui| {
                                ui.spacing_mut().item_spacing.x = theme::space::LG;
                                glyph(ui, icon, theme::metric::ICON, theme::ink());
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                    ui.label(body(what));
                                    ui.add(egui::Label::new(muted(detail)).wrap());
                                });
                            });
                        }
                    });
                if let Some(error) = view.error {
                    error_line(ui, error);
                }
                if link(ui, Some(lucide::KEY_ROUND), t("Use an access token instead"), None).clicked() {
                    action.set(Some(ConnectAction::UseToken));
                }
            });
        },
        |ui| {
            let go = ui.add(
                ultima_egui::Button::new(t("Continue in browser"))
                    .primary()
                    .size(ultima_egui::Size::Sm)
                    .trailing_icon(lucide::EXTERNAL_LINK),
            );
            if go.tip(t("Opens LEFA in your browser to approve Litor on this computer")).clicked() {
                action.set(Some(ConnectAction::Browser));
            }
            if ghost(ui, t("Not now")).clicked() {
                action.set(Some(ConnectAction::Close));
            }
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(ConnectAction::Close));
    }
    action.get()
}

fn connect_token(ctx: &egui::Context, view: &ConnectView<'_>, token: &mut String, show: &mut bool) -> Option<ConnectAction> {
    let action = std::cell::Cell::new(None);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: CONNECT_ID,
            width: CONNECT_WIDTH,
            icon: Some((lucide::KEY_ROUND, Tint::Plain)),
            title: t("Connect to LEFA"),
            under: Some(t("Paste a personal access token from your LEFA account.")),
            note: Some(t("Litor works without a LEFA account.")),
            close: true,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::MD;
                ui.label(strong(t("Access token")));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::SM;
                    let width = ui.available_width() - theme::metric::BUTTON - theme::space::SM;
                    let field = ui.add(
                        ultima_egui::TextInput::new(token)
                            .hint("lefa_…")
                            .leading_icon(lucide::KEY_ROUND)
                            .password(!*show)
                            .width(width)
                            .id_salt("litor.lefa.token"),
                    );
                    crate::ui::name(&field, t("Access token"));
                    // Ready to paste into as soon as the face shows.
                    if ui.memory(|m| m.focused().is_none()) {
                        field.request_focus();
                    }
                    if field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        action.set(Some(ConnectAction::Submit));
                    }
                    let (icon, label) = if *show { (lucide::EYE_OFF, t("Hide the token")) } else { (lucide::EYE, t("Show the token")) };
                    if ui.add(ultima_egui::IconButton::new(icon, label).size(ultima_egui::Size::Sm)).clicked() {
                        *show = !*show;
                    }
                });
                if let Some(error) = view.error {
                    error_line(ui, error);
                }
                let hint = link(ui, None, t("Create a token in LEFA > Settings > Connections"), Some(lucide::EXTERNAL_LINK));
                if hint.tip(t("Opens LEFA's Connections settings in your browser")).clicked() {
                    action.set(Some(ConnectAction::OpenTokenPage));
                }
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::SM;
                    glyph(ui, lucide::LOCK, theme::metric::ICON_SM, theme::ink_muted());
                    ui.label(muted(&tf("Kept in {where}, never in a project file.", &[("where", &view.keychain)])));
                });
            });
        },
        |ui| {
            let connect = ui.add(ultima_egui::Button::new(t("Connect")).primary().size(ultima_egui::Size::Sm).loading(view.busy));
            if connect.clicked() {
                action.set(Some(ConnectAction::Submit));
            }
            if ghost(ui, t("Cancel")).clicked() {
                action.set(Some(ConnectAction::Close));
            }
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(ConnectAction::Close));
    }
    action.get()
}

fn connect_waiting(ctx: &egui::Context, view: &ConnectView<'_>) -> Option<ConnectAction> {
    let action = std::cell::Cell::new(None);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: CONNECT_ID,
            width: CONNECT_WIDTH,
            icon: None,
            title: "",
            under: None,
            note: Some(t("Litor works without a LEFA account.")),
            close: false,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                ui.vertical_centered(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::MD;
                    ui.add_space(theme::space::XL);
                    if view.expired {
                        glyph(ui, lucide::CLOUD_OFF, theme::metric::ICON_LG, theme::ink_muted());
                        ui.label(title(t("The link expired")));
                        ui.label(muted(t("LEFA's sign-in link lasts five minutes. Start again for a new one.")));
                    } else {
                        if view.busy {
                            ui.label(muted(t("Finishing…")));
                        } else {
                            ui.add(ultima_egui::Spinner::new());
                        }
                        ui.label(title(t("Finish signing in on LEFA in your browser")));
                        ui.label(muted(t("Litor connects as soon as you approve it there.")));
                        if link(ui, None, t("Open the page again"), Some(lucide::EXTERNAL_LINK)).clicked() {
                            action.set(Some(ConnectAction::OpenAgain));
                        }
                    }
                    ui.add_space(theme::space::MD);
                });
            });
        },
        |ui| {
            if view.expired && primary(ui, t("Try again")).clicked() {
                action.set(Some(ConnectAction::TryAgain));
            }
            if secondary(ui, t("Cancel")).clicked() {
                action.set(Some(ConnectAction::Back));
            }
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(ConnectAction::Back));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// the account card (AccountCard)
// ---------------------------------------------------------------------------

/// The signed-in account, on Preferences and Home. Never the token.
#[derive(Debug, Clone)]
pub struct AccountCard<'a> {
    pub shown: AccountShown,
    pub handle: &'a str,
    /// After the state: "7 projects · token kept in the macOS Keychain".
    pub detail: &'a str,
    /// The button at the right, and what it says.
    pub button: CardButton,
}

/// The account card's one button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardButton {
    /// Home: Preferences, on Account & LEFA.
    Manage,
    /// Preferences: the profile on the web.
    ViewProfile,
}

/// What the account card asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CardAction {
    Manage,
    ViewProfile,
    Reconnect,
    Retry,
}

/// The card: avatar, @handle, a dot and the state, and one button.
pub fn account_card(ui: &mut Ui, card: &AccountCard<'_>, fill: Color32) -> Option<CardAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::TRACK)
        .inner_margin(egui::Margin::symmetric(theme::space::XL as i8, theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::LG;
                avatar(ui, card.handle, 32.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    ui.label(strong(&format!("@{}", card.handle)));
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        let ink = if card.shown == AccountShown::Reconnect { theme::warn() } else { theme::ink_muted() };
                        dot(ui, ink);
                        ui.label(RichText::new(card.shown.label()).size(theme::text::LABEL).color(theme::ink()));
                        if !card.detail.is_empty() {
                            ui.label(muted(&format!("· {}", card.detail)));
                        }
                    });
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let (label, what, icon) = match (card.shown, card.button) {
                        (AccountShown::Reconnect, _) => (t("Reconnect"), CardAction::Reconnect, None),
                        (AccountShown::Offline, _) => (t("Try again"), CardAction::Retry, None),
                        (_, CardButton::Manage) => (t("Manage"), CardAction::Manage, None),
                        (_, CardButton::ViewProfile) => (t("View profile on LEFA"), CardAction::ViewProfile, Some(lucide::EXTERNAL_LINK)),
                    };
                    let button = ultima_egui::Button::new(label).size(ultima_egui::Size::Sm);
                    let button = match (what, icon) {
                        (CardAction::Reconnect, _) => button.secondary(),
                        (_, Some(icon)) => button.ghost().trailing_icon(icon),
                        _ => button.ghost(),
                    };
                    if ui.add(button).clicked() {
                        action = Some(what);
                    }
                });
            });
        });
    action
}

/// What the signed-out card asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SignedOutAction {
    Connect,
    WhatIs,
}

/// No account (LF-02b): one reason, What is LEFA?, and Connect LEFA.
pub fn signed_out_card(ui: &mut Ui, fill: Color32) -> Option<SignedOutAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(fill)
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::TRACK)
        .inner_margin(egui::Margin::symmetric(theme::space::XL as i8, theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::LG;
                let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(32.0), Sense::hover());
                ui.painter().circle_filled(rect.center(), 16.0, theme::slot());
                ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, lucide::UNLINK, ultima_egui::icon_font(theme::metric::ICON), theme::ink_muted());
                let right = 280.0;
                ui.vertical(|ui| {
                    ui.set_width((ui.available_width() - right).max(160.0));
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    ui.label(strong(t("Not connected")));
                    ui.add(egui::Label::new(muted(t("Connect to sync versions, publish when you choose, and read feedback here."))).wrap());
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::MD;
                    let connect = ui.add(ultima_egui::Button::new(t("Connect LEFA")).primary().size(ultima_egui::Size::Sm).leading_icon(lucide::LOG_IN));
                    if connect.clicked() {
                        action = Some(SignedOutAction::Connect);
                    }
                    let what = ui.add(ultima_egui::Button::new(t("What is LEFA?")).ghost().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK));
                    if what.clicked() {
                        action = Some(SignedOutAction::WhatIs);
                    }
                });
            });
        });
    action
}

// ---------------------------------------------------------------------------
// the Share button and its menu (ShareButton, SharePopover)
// ---------------------------------------------------------------------------

/// What the Share button knows.
#[derive(Debug, Clone, Copy)]
pub struct ShareView<'a> {
    pub account: AccountShown,
    /// The open document against its project.
    pub state: LinkState,
    /// The open document's name.
    pub name: &'a str,
    /// With [`LinkState::OtherAccount`]: the handle of the account that
    /// linked it ("mira"; empty when the link did not keep it).
    pub owner: &'a str,
}

/// The button's words: Connect LEFA, Share to LEFA, or Share.
pub fn share_label(view: &ShareView<'_>) -> &'static str {
    match (view.account, view.state) {
        (AccountShown::SignedOut | AccountShown::Reconnect, _) => t("Connect LEFA"),
        (_, LinkState::NotLinked) => t("Share to LEFA"),
        _ => t("Share"),
    }
}

fn share_icon(view: &ShareView<'_>) -> char {
    match (view.account, view.state) {
        (AccountShown::SignedOut | AccountShown::Reconnect, _) => lucide::LOG_IN,
        (_, LinkState::NotLinked) => lucide::UPLOAD,
        _ => lucide::SHARE_2,
    }
}

/// A link state as the menu's header says it.
pub fn link_words(state: LinkState) -> &'static str {
    match state {
        LinkState::NotLinked => t("Not on LEFA yet"),
        LinkState::Synced => t("Synced"),
        LinkState::LocalChanges => t("Local changes"),
        LinkState::UpdateAvailable => t("Update available"),
        LinkState::Conflict => t("Conflict"),
        LinkState::OtherAccount => t("Linked by another account"),
    }
}

/// The top bar's Share button: secondary, never primary (the bar has none).
/// Every state opens the menu. Returns the button, and what was picked.
pub fn share_button(ui: &mut Ui, view: &ShareView<'_>) -> (egui::Response, Option<LefaAction>) {
    let button = ui.add(
        ultima_egui::Button::new(share_label(view))
            .secondary()
            .size(ultima_egui::Size::Sm)
            .leading_icon(share_icon(view))
            .trailing_icon(lucide::CHEVRON_DOWN),
    );
    let mut picked = None;
    ultima_egui::dropdown_menu(&button, 300.0, |ui| share_menu(ui, view, &mut picked));
    (button, picked)
}

/// The menu under the Share button (SharePopover).
pub fn share_menu(ui: &mut Ui, view: &ShareView<'_>, picked: &mut Option<LefaAction>) {
    let caption = |ui: &mut Ui, text: &str| {
        egui::Frame::NONE.inner_margin(egui::Margin { left: 32, right: 8, top: 0, bottom: 8 }).show(ui, |ui| {
            ui.add(egui::Label::new(muted(text)).wrap());
        });
    };
    match view.account {
        AccountShown::SignedOut | AccountShown::Reconnect => {
            let label = if view.account == AccountShown::Reconnect { t("Reconnect to LEFA…") } else { t("Connect to LEFA…") };
            if ui.add(ultima_egui::MenuItem::new(label).icon(lucide::LOG_IN)).clicked() {
                *picked = Some(LefaAction::Connect);
            }
            caption(
                ui,
                if view.account == AccountShown::Reconnect {
                    t("LEFA refused the saved token. Connect again to keep syncing.")
                } else {
                    t("Sync this model to your LEFA account. Nothing is public until you publish.")
                },
            );
            return;
        }
        AccountShown::Checking => {
            caption(ui, t("Checking your LEFA account…"));
            return;
        }
        AccountShown::Connected | AccountShown::Offline => {}
    }
    // The header: the model and where it stands.
    egui::Frame::NONE.inner_margin(egui::Margin::same(8)).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            let (rect, _) = ui.allocate_exact_size(vec2(40.0, 30.0), Sense::hover());
            ui.painter().rect_filled(rect, theme::radius::ITEM, theme::slot());
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, lucide::BOX, ultima_egui::icon_font(theme::metric::ICON), theme::ink_muted());
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.label(body(view.name));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::SM;
                    if view.state == LinkState::NotLinked {
                        ui.label(muted(link_words(view.state)));
                    } else if view.state == LinkState::OtherAccount {
                        dot(ui, theme::warn());
                        ui.label(muted(&crate::app::lefa::other_account_words(view.owner)));
                    } else {
                        let ink = if view.state == LinkState::Conflict { theme::warn() } else { theme::ink_muted() };
                        dot(ui, ink);
                        ui.label(muted(&format!("LEFA · {}", link_words(view.state))));
                    }
                });
            });
        });
    });
    ultima_egui::menu_separator(ui);
    if view.state == LinkState::NotLinked {
        if ui.add(ultima_egui::MenuItem::new(t("Link to LEFA…")).icon(lucide::LINK)).clicked() {
            *picked = Some(LefaAction::Link { project: None });
        }
        caption(ui, t("Creates a private LEFA project for this model. Nothing is public until you publish."));
        return;
    }
    // Another account's project: this one can neither sync nor publish it,
    // and its pages are that account's. Only the link itself is offered.
    if view.state == LinkState::OtherAccount {
        caption(ui, &crate::app::lefa::other_account_hint(view.owner));
        if ui.add(ultima_egui::MenuItem::new(t("Project connection settings…")).icon(lucide::SETTINGS)).clicked() {
            *picked = Some(LefaAction::ProjectSettings);
        }
        return;
    }
    for (label, icon, action) in [
        (t("Sync changes…"), lucide::CLOUD_UPLOAD, LefaAction::Sync),
        (t("Publish version…"), lucide::GLOBE, LefaAction::Publish),
        (t("View on LEFA"), lucide::EYE, LefaAction::ViewOnLefa),
        (t("Copy project link"), lucide::LINK, LefaAction::CopyLink),
    ] {
        if ui.add(ultima_egui::MenuItem::new(label).icon(icon)).clicked() {
            *picked = Some(action);
        }
    }
    ultima_egui::menu_separator(ui);
    if ui.add(ultima_egui::MenuItem::new(t("Project connection settings…")).icon(lucide::SETTINGS)).clicked() {
        *picked = Some(LefaAction::ProjectSettings);
    }
}

// ---------------------------------------------------------------------------
// the status bar's indicator (ConnectionIndicator, LF-16)
// ---------------------------------------------------------------------------

/// The indicator's words.
pub fn indicator_words(indicator: Indicator) -> String {
    match indicator {
        Indicator::SyncFailed => t("Sync failed · Retry").to_owned(),
        Indicator::Conflict => t("Conflict · Review").to_owned(),
        Indicator::Syncing(Some(f)) => tf("Syncing · {pct}%", &[("pct", &format!("{:.0}", f * 100.0))]),
        Indicator::Syncing(None) => t("Syncing").to_owned(),
        Indicator::UpdateAvailable => t("Update available").to_owned(),
        Indicator::LocalChanges => t("Local changes").to_owned(),
        Indicator::Offline => t("Offline").to_owned(),
        Indicator::Reconnect => t("Reconnect LEFA").to_owned(),
        Indicator::OtherAccount => t("Linked by another account").to_owned(),
        Indicator::Synced => t("All changes synced").to_owned(),
        Indicator::NotLinked => t("Not linked to LEFA").to_owned(),
    }
}

/// The indicator's icon and its ink; `None` for a dot.
fn indicator_mark(indicator: Indicator) -> (Option<char>, Color32) {
    match indicator {
        Indicator::SyncFailed => (Some(lucide::CIRCLE_X), theme::bad()),
        Indicator::Conflict => (Some(lucide::TRIANGLE_ALERT), theme::warn()),
        Indicator::Syncing(_) => (Some(lucide::LOADER_CIRCLE), theme::ink_muted()),
        Indicator::UpdateAvailable => (Some(lucide::CLOUD_DOWNLOAD), theme::ink_muted()),
        Indicator::LocalChanges => (None, theme::ink_muted()),
        Indicator::Offline => (Some(lucide::CLOUD_OFF), theme::ink_muted()),
        Indicator::Reconnect | Indicator::OtherAccount => (None, theme::warn()),
        Indicator::Synced => (Some(lucide::CLOUD_CHECK), theme::ink_muted()),
        Indicator::NotLinked => (Some(lucide::UNLINK), theme::ink_muted()),
    }
}

/// What the popover says of a state, and the one thing it offers.
fn indicator_sentence(indicator: Indicator) -> (&'static str, Option<(&'static str, LefaAction)>) {
    match indicator {
        Indicator::Synced => (t("Everything saved here is on LEFA."), Some((t("View on LEFA"), LefaAction::ViewOnLefa))),
        Indicator::LocalChanges => (
            t("Saved here, not synced yet. A sync uploads a private revision; what others see stays the same."),
            Some((t("Sync changes…"), LefaAction::Sync)),
        ),
        Indicator::UpdateAvailable => (t("LEFA has a newer revision than this Mac."), Some((t("Review update…"), LefaAction::Sync))),
        Indicator::Conflict => (
            t("LEFA and this Mac both changed since the last sync. Litor asks before it keeps either."),
            Some((t("Review…"), LefaAction::Sync)),
        ),
        Indicator::Offline => (t("LEFA cannot be reached. Saving works as always; sync waits."), Some((t("Try again"), LefaAction::Retry))),
        Indicator::Reconnect => (t("LEFA refused the saved token. Connect again to keep syncing."), Some((t("Reconnect…"), LefaAction::Connect))),
        Indicator::OtherAccount => (
            t("This model is linked to a project of another LEFA account, so nothing is synced from here. Connect as that account, or unlink it."),
            Some((t("Project connection settings…"), LefaAction::ProjectSettings)),
        ),
        Indicator::NotLinked => (t("Signed in, but this model has no LEFA project."), Some((t("Link to LEFA…"), LefaAction::Link { project: None }))),
        Indicator::SyncFailed | Indicator::Syncing(_) => ("", None),
    }
}

/// What the indicator asks for.
#[derive(Debug, Clone, PartialEq)]
pub enum IndicatorAction {
    Lefa(LefaAction),
    /// Details: the Logs tab.
    Logs,
}

/// The indicator in the status bar, as `shown` says, and its popover.
pub fn indicator(ui: &mut Ui, shown: Shown, activity: Option<&Activity>) -> (Option<egui::Response>, Option<IndicatorAction>) {
    let (which, words) = match shown {
        Shown::Nothing => return (None, None),
        Shown::Icon(i) => (i, false),
        Shown::Words(i) => (i, true),
    };
    let text = indicator_words(which);
    let (icon, ink) = indicator_mark(which);
    let galley = words.then(|| ui.painter().layout_no_wrap(text.clone(), egui::FontId::proportional(theme::text::LABEL), theme::ink_muted()));
    let mark = theme::metric::ICON_SM;
    let gap = if words { theme::space::SM } else { 0.0 };
    let width = mark + gap + galley.as_ref().map_or(0.0, |g| g.size().x) + theme::space::MD * 2.0;
    let (rect, response) = ui.allocate_exact_size(vec2(width, theme::metric::ROW), Sense::click());
    if response.hovered() {
        ui.painter().rect_filled(rect, theme::radius::ITEM, theme::hover());
    }
    let lead = Rect::from_center_size(egui::pos2(rect.left() + theme::space::MD + mark / 2.0, rect.center().y), egui::Vec2::splat(mark));
    match icon {
        Some(icon) => {
            ui.painter().text(lead.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(mark), ink);
        }
        None => {
            ui.painter().circle_filled(lead.center(), 3.0, ink);
        }
    }
    if let Some(galley) = galley {
        let text_ink = if response.hovered() { theme::ink() } else { theme::ink_muted() };
        ui.painter().galley(egui::pos2(lead.right() + gap, rect.center().y - galley.size().y / 2.0), galley, text_ink);
    }
    let name = format!("LEFA · {text}");
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &name));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand).tip(&text);
    let mut picked = None;
    egui::Popup::from_toggle_button_response(&response)
        .frame(ultima_egui::popup_frame(ui.ctx()).inner_margin(egui::Margin::same(16)))
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .align(egui::RectAlign::TOP_END)
        .gap(theme::space::SM)
        .width(320.0)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::MD;
            match activity {
                Some(activity) => activity_popover(ui, activity, &mut picked),
                None => {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        match icon {
                            Some(icon) => {
                                glyph(ui, icon, theme::metric::ICON_SM, ink);
                            }
                            None => dot(ui, ink),
                        }
                        ui.label(strong(&text));
                    });
                    let (sentence, offer) = indicator_sentence(which);
                    ui.add(egui::Label::new(muted(sentence)).wrap());
                    if let Some((label, action)) = offer {
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if secondary(ui, label).clicked() {
                                picked = Some(IndicatorAction::Lefa(action));
                                ui.close();
                            }
                        });
                    }
                }
            }
        });
    (Some(response), picked)
}

/// A sync under way, or one that failed: what, how far, and the steps.
fn activity_popover(ui: &mut Ui, activity: &Activity, picked: &mut Option<IndicatorAction>) {
    let failed = activity.error.is_some();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        if failed {
            glyph(ui, lucide::CIRCLE_X, theme::metric::ICON, theme::bad());
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            let heading = match (failed, activity.progress) {
                (false, Some(f)) => format!("{} · {:.0}%", activity.label, f * 100.0),
                _ => activity.label.clone(),
            };
            ui.label(strong(&heading));
            let detail = activity.error.as_deref().filter(|_| activity.detail.is_empty()).unwrap_or(&activity.detail);
            if !detail.is_empty() {
                ui.add(egui::Label::new(muted(detail)).wrap());
            }
        });
    });
    if !activity.steps.is_empty() {
        crate::theme::hairline(ui);
        sync_steps(ui, &activity.steps);
    }
    ui.horizontal(|ui| {
        if failed {
            if let Some(error) = &activity.error
                && !activity.detail.is_empty()
            {
                ui.label(muted(error));
            }
        } else {
            ui.label(muted(t("Keep working; saving is not blocked.")));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            if failed {
                if let Some(retry) = &activity.retry
                    && primary(ui, t("Retry")).clicked()
                {
                    *picked = Some(IndicatorAction::Lefa(retry.clone()));
                    ui.close();
                }
                if ghost(ui, t("Details")).clicked() {
                    *picked = Some(IndicatorAction::Logs);
                    ui.close();
                }
            } else {
                if ghost(ui, t("Hide")).clicked() {
                    ui.close();
                }
                if let Some(cancel) = &activity.cancel
                    && ghost(ui, t("Cancel conversion")).clicked()
                {
                    *picked = Some(IndicatorAction::Lefa(cancel.clone()));
                }
            }
        });
    });
}

/// A checklist of steps (SyncStep): done, the current one in orange,
/// waiting, or failed with what failed.
pub fn sync_steps(ui: &mut Ui, steps: &[Step]) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = theme::space::SM;
        for step in steps {
            ui.horizontal(|ui| {
                ui.set_min_height(24.0);
                ui.spacing_mut().item_spacing.x = theme::space::LG;
                let (icon, ink, text) = match step.state {
                    StepState::Done => (lucide::CIRCLE_CHECK, theme::ink_muted(), theme::ink_muted()),
                    StepState::Current => (lucide::LOADER_CIRCLE, theme::accent(), theme::ink()),
                    StepState::Waiting => (lucide::CIRCLE_DASHED, theme::ink_muted(), theme::ink_muted()),
                    StepState::Failed => (lucide::CIRCLE_X, theme::bad(), theme::ink()),
                };
                glyph(ui, icon, theme::metric::ICON, ink);
                ui.label(RichText::new(&step.label).size(theme::text::BODY).color(text));
                if !step.note.is_empty() {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(muted(&step.note));
                    });
                }
            });
        }
    });
}

// ---------------------------------------------------------------------------
// Home > LEFA (LF-03, 03b)
// ---------------------------------------------------------------------------

/// What Home's LEFA page is drawn from.
#[derive(Debug, Clone, Default)]
pub struct LefaHome {
    pub account: AccountShown,
    pub handle: String,
    pub rows: Vec<RemoteRow>,
    /// The list is being asked for.
    pub listing: bool,
    /// Why the last list failed.
    pub error: Option<String>,
    /// "checked 2 min ago".
    pub checked: Option<String>,
}

/// The list's filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filter {
    #[default]
    All,
    /// With a copy on this machine.
    Here,
    OnlineOnly,
}

impl Filter {
    fn keeps(self, status: RemoteStatus) -> bool {
        match self {
            Self::All => true,
            Self::Here => status.is_here(),
            Self::OnlineOnly => status == RemoteStatus::OnlineOnly,
        }
    }
}

/// LEFA pages the right column opens.
pub const WEB_LINKS: [(&str, &str); 3] =
    [("Your public page", "profile"), ("Comments and followers", "/studio/feedback"), ("Sales and payouts", "/studio")];

/// Home's LEFA page. The words around it are Home's (`ui/home.rs`).
pub fn lefa_page(ui: &mut Ui, view: &LefaHome, filter: &mut Filter, search: &mut String) -> Option<Action> {
    let mut action = None;
    let width = ui.available_width();
    ui.set_width(width);
    let under = if view.account.has_account() {
        t("Your projects on LEFA. Open one on this Mac, or keep working on one you have.")
    } else {
        t("Your projects on LEFA, on this Mac")
    };
    ui.label(RichText::new("LEFA").font(ultima_egui::font(ultima_egui::tokens::typography::H5)).color(theme::ink()));
    ui.label(RichText::new(under).size(theme::text::BODY).color(theme::ink_muted()));
    ui.add_space(theme::space::XXL + theme::space::MD);

    if !view.account.has_account() {
        signed_out_page(ui, view.account, &mut action);
        return action;
    }

    let gap = 16.0;
    let right_w = crate::ui::home::RIGHT_COLUMN.min(width * 0.45);
    let left_w = (width - right_w - gap).max(0.0);
    let top = ui.cursor().min;
    let mut right = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("litor.home.lefa.right")
            .max_rect(Rect::from_min_size(egui::pos2(top.x + left_w + gap, top.y), vec2(right_w, f32::INFINITY)))
            .layout(Layout::top_down(Align::Min)),
    );
    right.spacing_mut().item_spacing.y = gap;
    right_column(&mut right, view, &mut action);
    let right_rect = right.min_rect();

    let mut left = ui.new_child(
        egui::UiBuilder::new()
            .id_salt("litor.home.lefa.left")
            .max_rect(Rect::from_min_size(top, vec2(left_w, f32::INFINITY)))
            .layout(Layout::top_down(Align::Min)),
    );
    projects_card(&mut left, view, filter, search, &mut action);
    let left_rect = left.min_rect();
    ui.advance_cursor_after_rect(left_rect.union(right_rect));
    action
}

/// A Home card: raised, hairline, Ultima's large radius.
fn card<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .fill(theme::raised())
        .corner_radius(theme::radius::TRACK)
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .inner_margin(egui::Margin::same(20))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            add(ui)
        })
        .inner
}

/// Signed out (LF-03b): one reason, and Connect. No list.
fn signed_out_page(ui: &mut Ui, account: AccountShown, action: &mut Option<Action>) {
    card(ui, |ui| {
        ui.set_min_height((ui.available_height() - 40.0).clamp(360.0, 640.0));
        ui.vertical_centered(|ui| {
            ui.add_space(160.0);
            let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(48.0), Sense::hover());
            ui.painter().rect_filled(rect, theme::radius::CARD, theme::slot());
            ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, lucide::CLOUD, ultima_egui::icon_font(theme::metric::ICON), theme::ink_muted());
            ui.add_space(theme::space::XL);
            let (heading, reconnect) = match account {
                AccountShown::Reconnect => (t("LEFA refused the saved token"), true),
                AccountShown::Checking => (t("Checking your LEFA account…"), false),
                _ => (t("Connect LEFA to see your projects here"), false),
            };
            ui.label(title(heading));
            ui.label(muted(t("Open them on this Mac, sync new versions and read feedback next to the parts.")));
            ui.label(muted(t("Litor works fully without an account.")));
            ui.add_space(theme::space::XL);
            if account != AccountShown::Checking {
                let label = if reconnect { t("Reconnect") } else { t("Connect LEFA") };
                // Centred as a pair: lay them out in a row of their width.
                let row_w = 260.0;
                ui.allocate_ui_with_layout(vec2(row_w, theme::metric::BUTTON), Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::MD;
                    let what = ui.add(ultima_egui::Button::new(t("What is LEFA?")).ghost().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK));
                    if what.clicked() {
                        *action = Some(Action::Lefa(LefaAction::OpenWeb("/about".into())));
                    }
                    let connect = ui.add(ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm).leading_icon(lucide::LOG_IN));
                    if connect.clicked() {
                        *action = Some(Action::Lefa(LefaAction::Connect));
                    }
                });
            }
            ui.add_space(160.0);
        });
    });
}

fn right_column(ui: &mut Ui, view: &LefaHome, action: &mut Option<Action>) {
    let detail = plural(view.rows.len(), "{n} project", "{n} projects");
    let card_view = AccountCard { shown: view.account, handle: &view.handle, detail: &detail, button: CardButton::Manage };
    match account_card(ui, &card_view, theme::raised()) {
        Some(CardAction::Manage | CardAction::ViewProfile) => *action = Some(Action::Lefa(LefaAction::OpenPreferences)),
        Some(CardAction::Reconnect) => *action = Some(Action::Lefa(LefaAction::Connect)),
        Some(CardAction::Retry) => *action = Some(Action::Lefa(LefaAction::Retry)),
        None => {}
    }
    card(ui, |ui| {
        ui.label(title(t("On LEFA web")));
        ui.add(
            egui::Label::new(muted(t(
                "Litor lists your own projects. Your public page, followers and sales stay on LEFA and open in the browser.",
            )))
            .wrap(),
        );
        ui.add_space(theme::space::SM);
        for (label, path) in WEB_LINKS {
            let label = t(label);
            let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::FIELD), Sense::click());
            if response.hovered() {
                ui.painter().rect_filled(rect, theme::radius::ITEM, theme::hover());
            }
            ui.painter().text(egui::pos2(rect.left(), rect.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(theme::text::BODY), theme::ink());
            ui.painter().text(
                egui::pos2(rect.right() - theme::space::SM, rect.center().y),
                egui::Align2::RIGHT_CENTER,
                lucide::EXTERNAL_LINK,
                ultima_egui::icon_font(theme::metric::ICON_SM),
                theme::ink_muted(),
            );
            let name = label.to_owned();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Link, true, &name));
            if response.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                let path = if path == "profile" { format!("/u/{}", view.handle) } else { path.to_owned() };
                *action = Some(Action::Lefa(LefaAction::OpenWeb(path)));
            }
        }
    });
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::TRACK)
        .inner_margin(egui::Margin::symmetric(theme::space::XL as i8, theme::space::LG as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                glyph(ui, lucide::INFO, theme::metric::ICON_SM, theme::ink_muted());
                ui.add(egui::Label::new(muted(t("Opening a project downloads it to this Mac. Saving keeps it here; Sync and Publish are separate steps."))).wrap());
            });
        });
}

fn projects_card(ui: &mut Ui, view: &LefaHome, filter: &mut Filter, search: &mut String, action: &mut Option<Action>) {
    card(ui, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(theme::metric::FIELD);
            ui.label(title(t("Projects on LEFA")));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                let field = ui.add(
                    ultima_egui::TextInput::new(search)
                        .hint(t("Search projects"))
                        .leading_icon(lucide::SEARCH)
                        .width(200.0)
                        .id_salt("litor.home.lefa.search"),
                );
                crate::ui::name(&field, t("Search projects"));
                ui.add(
                    ultima_egui::SegmentedControl::new(
                        filter,
                        [(Filter::All, t("All")), (Filter::Here, t("Synced")), (Filter::OnlineOnly, t("Online only"))],
                    )
                    .size(ultima_egui::Size::Sm),
                );
            });
        });
        ui.add_space(theme::space::MD);
        if let Some(error) = &view.error {
            error_line(ui, &tf("Could not list your projects — {e}", &[("e", error)]));
            ui.add_space(theme::space::SM);
        }
        let needle = search.trim().to_lowercase();
        let shown: Vec<&RemoteRow> = view
            .rows
            .iter()
            .filter(|r| filter.keeps(r.status))
            .filter(|r| needle.is_empty() || r.project.title.to_lowercase().contains(&needle))
            .collect();
        if shown.is_empty() {
            ui.add_space(theme::space::XL);
            let text = if view.listing && view.rows.is_empty() {
                t("Listing your projects…").to_owned()
            } else if view.rows.is_empty() {
                t("No projects on LEFA yet. Share a model from the top bar to make one.").to_owned()
            } else {
                t("Nothing here matches.").to_owned()
            };
            ui.label(muted(&text));
            ui.add_space(theme::space::XL);
        }
        ui.spacing_mut().item_spacing.y = theme::space::XS;
        for row in shown {
            ui.push_id(&row.project.id, |ui| remote_row(ui, row, action));
        }
        ui.add_space(theme::space::MD);
        ui.horizontal(|ui| {
            let mut words = plural(view.rows.len(), "{n} project", "{n} projects");
            if let Some(checked) = &view.checked {
                words.push_str(" · ");
                words.push_str(checked);
            }
            ui.label(muted(&words));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let refresh = ui.add(ultima_egui::IconButton::new(lucide::REFRESH_CW, t("List again")).size(ultima_egui::Size::Sm).enabled(!view.listing));
                if refresh.clicked() {
                    *action = Some(Action::Lefa(LefaAction::RefreshProjects));
                }
            });
        });
    });
}

/// A status's mark: an icon, or a dot for Local changes.
fn status_mark(status: RemoteStatus) -> (Option<char>, Color32) {
    match status {
        RemoteStatus::Synced => (Some(lucide::CLOUD_CHECK), theme::ink_muted()),
        RemoteStatus::OnlineOnly => (Some(lucide::CLOUD), theme::ink_muted()),
        RemoteStatus::LocalChanges => (None, theme::ink_muted()),
        RemoteStatus::UpdateAvailable => (Some(lucide::CLOUD_DOWNLOAD), theme::ink_muted()),
        RemoteStatus::Conflict => (Some(lucide::TRIANGLE_ALERT), theme::warn()),
        RemoteStatus::PhotoProject => (Some(lucide::IMAGE), theme::ink_muted()),
        RemoteStatus::Unavailable => (Some(lucide::BAN), theme::ink_muted()),
    }
}

/// One project (RemoteProjectCard): picture, title, where it is, and the
/// one button that is the next step.
fn remote_row(ui: &mut Ui, row: &RemoteRow, action: &mut Option<Action>) {
    let width = ui.available_width();
    let (rect, response) = ui.allocate_exact_size(vec2(width, 58.0), Sense::hover());
    let title_text = row.project.title.clone();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Row, true, &title_text));
    let fade = if row.status == RemoteStatus::Unavailable { 0.5 } else { 1.0 };
    let pad = theme::space::MD;

    let buttons = Rect::from_min_max(egui::pos2(rect.left() + width * 0.5, rect.top()), egui::pos2(rect.right() - pad, rect.bottom()));
    let mut button_ui = ui.new_child(egui::UiBuilder::new().max_rect(buttons).layout(Layout::right_to_left(Align::Center)));
    button_ui.spacing_mut().item_spacing.x = theme::space::MD;
    let more = button_ui.add(ultima_egui::IconButton::new(lucide::ELLIPSIS, tf("More for {name}", &[("name", &row.project.title)])).size(ultima_egui::Size::Sm));
    ultima_egui::dropdown_menu(&more, 220.0, |ui| {
        if !row.project.url.is_empty() && ui.add(ultima_egui::MenuItem::new(t("View on LEFA")).icon(lucide::EYE)).clicked() {
            *action = Some(Action::Lefa(LefaAction::OpenWeb(row.project.url.clone())));
        }
        if let Some(path) = &row.local
            && ui.add(ultima_egui::MenuItem::new(t("Show in Finder")).icon(lucide::FOLDER_OPEN)).clicked()
        {
            *action = Some(Action::ShowInFinder(path.clone()));
        }
    });
    let button = button_ui.add(ultima_egui::Button::new(row.status.action_label()).secondary().size(ultima_egui::Size::Sm));
    if button.clicked() {
        *action = Some(Action::Lefa(row.action()));
    }
    let text_right = button_ui.min_rect().left() - theme::space::XL;

    // The picture: a tile marked by kind until covers are fetched.
    let thumb = Rect::from_min_size(egui::pos2(rect.left() + pad, rect.center().y - 21.0), vec2(56.0, 42.0));
    ui.painter().rect_filled(thumb, theme::radius::CARD, theme::slot());
    let kind = if row.status == RemoteStatus::PhotoProject { lucide::IMAGE } else { lucide::BOX };
    ui.painter().text(thumb.center(), egui::Align2::CENTER_CENTER, kind, ultima_egui::icon_font(theme::metric::ICON), theme::ink_muted().gamma_multiply(fade));

    let x = thumb.right() + theme::space::XL;
    let avail = (text_right - x).max(40.0);
    let name = single_line(ui, &row.project.title, theme::text::BODY, 500, theme::ink().gamma_multiply(fade), avail);
    let top_y = rect.center().y - name.size().y - 1.0;
    ui.painter().galley(egui::pos2(x, top_y), name, theme::ink());

    let meta_y = rect.center().y + 3.0;
    let mut cx = x;
    let (icon, ink) = status_mark(row.status);
    let size = theme::metric::ICON_SM - 2.0;
    match icon {
        Some(icon) => {
            ui.painter().text(egui::pos2(cx + size / 2.0, meta_y + 8.0), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(size), ink);
        }
        None => {
            ui.painter().circle_filled(egui::pos2(cx + size / 2.0, meta_y + 8.0), 3.0, ink);
        }
    }
    cx += size + theme::space::SM;
    let label = single_line(ui, row.status.label(), theme::text::LABEL, 400, theme::ink(), (text_right - cx).max(1.0));
    let label_w = label.size().x;
    ui.painter().galley(egui::pos2(cx, meta_y), label, theme::ink());
    let state_rect = Rect::from_min_size(egui::pos2(x, meta_y), vec2(cx + label_w - x, 16.0));
    let state_name = row.status.label().to_owned();
    ui.interact(state_rect, ui.make_persistent_id("state"), Sense::hover())
        .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &state_name));
    cx += label_w;
    if !row.detail.is_empty() && text_right - cx > 24.0 {
        let detail = single_line(ui, &format!(" · {}", row.detail), theme::text::LABEL, 400, theme::ink_muted(), text_right - cx);
        ui.painter().galley(egui::pos2(cx, meta_y), detail, theme::ink_muted());
    }
}

/// One line of text, cut with an ellipsis where it will not fit.
fn single_line(ui: &Ui, text: &str, size: f32, weight: u16, colour: Color32, width: f32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(text.to_owned(), egui::FontId::new(size, ultima_egui::family(weight)), colour);
    job.wrap = egui::text::TextWrapping { max_width: width.max(1.0), max_rows: 1, break_anywhere: true, overflow_character: Some('…') };
    ui.painter().layout_job(job)
}

// ---------------------------------------------------------------------------
// Download & open (LF-04)
// ---------------------------------------------------------------------------

/// What the Download & open dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct OpenRemoteView<'a> {
    pub title: &'a str,
    /// "v2 · by @creator".
    pub version: &'a str,
    /// Where the copy goes, as a person reads a path.
    pub target: &'a str,
    pub steps: &'a [Step],
    /// Downloading or opening: the button waits.
    pub busy: bool,
    /// The last try failed: the button says Try again.
    pub failed: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenRemoteAction {
    Start,
    Change,
    Cancel,
}

/// Download & open (LF-04): where the copy goes, the steps, one button.
pub fn open_remote_dialog(ctx: &egui::Context, view: &OpenRemoteView<'_>) -> Option<OpenRemoteAction> {
    let action = std::cell::Cell::new(None);
    let heading = tf("Open {title}", &[("title", &view.title)]);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.open_remote",
            width: 480.0,
            icon: Some((lucide::CLOUD_DOWNLOAD, Tint::Plain)),
            title: &heading,
            under: Some(t("It is online only. Litor downloads a copy to this Mac, then opens it.")),
            note: None,
            close: false,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                ui.horizontal(|ui| {
                    ui.label(muted(t("On LEFA")));
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(body(view.version)));
                });
                ui.label(strong(t("Save to")));
                ui.allocate_ui_with_layout(vec2(ui.available_width(), theme::metric::FIELD), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::MD;
                    let change = ui
                        .add_enabled(!view.busy, ultima_egui::Button::new(t("Change…")).secondary().size(ultima_egui::Size::Sm))
                        .disabled_tip(t("Already downloading"));
                    if change.clicked() {
                        action.set(Some(OpenRemoteAction::Change));
                    }
                    let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::FIELD), Sense::hover());
                    ui.painter().rect(rect, theme::radius::FIELD, theme::canvas(), Stroke::new(1.0, theme::edge()), StrokeKind::Inside);
                    ui.painter().text(
                        egui::pos2(rect.left() + theme::space::LG, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        lucide::FOLDER,
                        ultima_egui::icon_font(theme::metric::ICON_SM),
                        theme::ink_muted(),
                    );
                    let path = single_line(ui, view.target, theme::text::BODY, 400, theme::ink(), rect.width() - 48.0);
                    ui.painter().galley(egui::pos2(rect.left() + 36.0, rect.center().y - path.size().y / 2.0), path, theme::ink());
                });
                egui::Frame::NONE
                    .fill(theme::slot())
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(egui::Margin::same(theme::space::LG as i8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        sync_steps(ui, view.steps);
                    });
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::MD;
                    glyph(ui, lucide::INFO, theme::metric::ICON_SM, theme::ink_muted());
                    ui.add(egui::Label::new(muted(t("The copy here is yours to edit. Nothing on LEFA changes until you sync."))).wrap());
                });
            });
        },
        |ui| {
            let label = if view.busy {
                t("Opening…")
            } else if view.failed {
                t("Try again")
            } else {
                t("Download & open")
            };
            let go = ui.add(ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm).enabled(!view.busy));
            if go.clicked() {
                action.set(Some(OpenRemoteAction::Start));
            }
            if ghost(ui, t("Cancel")).clicked() {
                action.set(Some(OpenRemoteAction::Cancel));
            }
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(OpenRemoteAction::Cancel));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// A link from LEFA, at another revision than the copy here
// ---------------------------------------------------------------------------

/// What the "my file, or that revision?" dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct OpenLinkView<'a> {
    pub title: &'a str,
    /// The revision the link names.
    pub asked: u32,
    /// The revision the copy here was last synced from.
    pub base: Option<u32>,
    /// The project's newest revision, which a restore is linked on.
    pub latest: u32,
    /// The copy here, as a person reads a path.
    pub file: &'a str,
}

/// A link names a revision the copy here is not at: open the copy as it is,
/// or the revision as a new file. Nothing is chosen for the person; Escape
/// is Cancel.
pub fn open_link_dialog(ctx: &egui::Context, view: &OpenLinkView<'_>) -> Option<crate::app::lefa::deep_link::Answer> {
    use crate::app::lefa::deep_link::Answer;
    let answer = std::cell::Cell::new(None);
    let heading = tf("Open {title}", &[("title", &view.title)]);
    let under = match view.base {
        Some(base) => tf(
            "The link points at v{asked}. The copy on this Mac was last synced from v{base}.",
            &[("asked", &view.asked), ("base", &base)],
        ),
        None => tf("The link points at v{asked}. The copy on this Mac has not been synced yet.", &[("asked", &view.asked)]),
    };
    let restore = tf("Open v{n} as a new file (restore)", &[("n", &view.asked)]);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.open_link",
            width: 480.0,
            icon: Some((lucide::CLOUD_DOWNLOAD, Tint::Plain)),
            title: &heading,
            under: Some(&under),
            note: None,
            close: false,
        },
        |ui| {
            dialogs::section(ui, false, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::MD;
                for line in [
                    tf("Open my file opens {file} as it is.", &[("file", &view.file)]),
                    tf(
                        "Restore saves v{asked} as a separate new file, linked on top of v{latest}, so your next Sync uploads it as v{next}. Your own file is not touched.",
                        &[("asked", &view.asked), ("latest", &view.latest), ("next", &(view.latest + 1))],
                    ),
                ] {
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        glyph(ui, lucide::INFO, theme::metric::ICON_SM, theme::ink_muted());
                        ui.add(egui::Label::new(muted(&line)).wrap());
                    });
                }
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Open my file")).primary().size(ultima_egui::Size::Sm)).clicked() {
                answer.set(Some(Answer::MyFile));
            }
            if secondary(ui, &restore).clicked() {
                answer.set(Some(Answer::Restore));
            }
            if ghost(ui, t("Cancel")).clicked() {
                answer.set(Some(Answer::Cancel));
            }
        },
    );
    if shown.dismissed && answer.get().is_none() {
        answer.set(Some(Answer::Cancel));
    }
    answer.get()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_lefa_icon_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for glyph in [
            lucide::CLOUD,
            lucide::CLOUD_OFF,
            lucide::CLOUD_UPLOAD,
            lucide::CLOUD_DOWNLOAD,
            lucide::CLOUD_CHECK,
            lucide::KEY_ROUND,
            lucide::EYE,
            lucide::EYE_OFF,
            lucide::GLOBE,
            lucide::MESSAGE_CIRCLE,
            lucide::EXTERNAL_LINK,
            lucide::LOCK,
            lucide::LOG_IN,
            lucide::LOG_OUT,
            lucide::UNLINK,
            lucide::UPLOAD,
            lucide::SHARE_2,
            lucide::CHEVRON_DOWN,
            lucide::LINK,
            lucide::SETTINGS,
            lucide::BOX,
            lucide::CIRCLE_X,
            lucide::CIRCLE_CHECK,
            lucide::CIRCLE_DASHED,
            lucide::LOADER_CIRCLE,
            lucide::TRIANGLE_ALERT,
            lucide::IMAGE,
            lucide::BAN,
            lucide::INFO,
            lucide::FOLDER,
            lucide::FOLDER_OPEN,
            lucide::REFRESH_CW,
            lucide::SEARCH,
            lucide::ELLIPSIS,
        ] {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, glyph)), "U+{:04X} is not in Ultima's icon font", glyph as u32);
        }
    }

    #[test]
    fn the_share_button_says_what_a_click_leads_to() {
        let view = |account, state| ShareView { account, state, name: "Voltron", owner: "" };
        assert_eq!(share_label(&view(AccountShown::SignedOut, LinkState::Synced)), "Connect LEFA");
        assert_eq!(share_label(&view(AccountShown::Reconnect, LinkState::NotLinked)), "Connect LEFA");
        assert_eq!(share_label(&view(AccountShown::Connected, LinkState::NotLinked)), "Share to LEFA");
        assert_eq!(share_label(&view(AccountShown::Connected, LinkState::LocalChanges)), "Share");
        assert_eq!(share_label(&view(AccountShown::Offline, LinkState::Synced)), "Share");
    }
}
