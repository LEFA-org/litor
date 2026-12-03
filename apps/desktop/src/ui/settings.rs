//! Preferences (the U08 board).
//!
//! One centred window: the pages down the left, and on the right each value
//! as a setting row — what it is, what it does, and the control at the
//! right edge, with a hairline under it. Every stored preference has a row
//! here; a page that cannot do something yet says so rather than drawing a
//! control that does nothing.
//!
//! Drawn here, decided elsewhere: what the window needs from the app comes
//! in as a [`View`] and what it asks the app to do goes out as [`Action`]s,
//! so a test can open any page without a window or a GPU.

use egui::{Align, Align2, CornerRadius, FontId, Id, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use ultima_egui::icons as lucide;
use ultima_egui::tokens::foundation as fd;

use super::kit::{self, Tip};
use crate::app::command::Command;
use crate::app::keymap;
use crate::i18n::{plural, t, tf};
use super::shortcuts::{self, Scope, ShortcutRow};
use crate::settings::{AddTo, Appearance, Build, Collision, ColorGrouping, DisplayStyle, Files, FutureSteps, General, Language, Length, Settings, UnknownColors, Weight};
use crate::theme;

/// The window's width, from the board.
pub const WIDTH: f32 = 1040.0;
const RADIUS: CornerRadius = CornerRadius::same(fd::RADIUS_XL as u8);
const HEADER: f32 = 60.0;
const LIST: f32 = 210.0;
const PAD: i8 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Section {
    #[default]
    General,
    Build,
    Parts,
    Viewport,
    /// What the mouse does to the camera.
    Controls,
    Pose,
    Steps,
    Photo,
    Input,
    Files,
    /// The LEFA account, sync and the server (LF-02).
    Account,
    /// Online AI: the switch, what is allowed, the key, the limit, the log.
    Ai,
    Advanced,
}

impl Section {
    pub const ALL: [Self; 13] = [
        Self::General,
        Self::Build,
        Self::Parts,
        Self::Viewport,
        Self::Controls,
        Self::Pose,
        Self::Steps,
        Self::Photo,
        Self::Input,
        Self::Files,
        Self::Account,
        Self::Ai,
        Self::Advanced,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => t("General"),
            Self::Build => t("Build"),
            Self::Parts => t("Parts & Colors"),
            Self::Viewport => t("Viewport"),
            Self::Controls => t("Controls"),
            Self::Pose => t("Pose"),
            Self::Steps => t("Steps"),
            Self::Photo => t("Photo"),
            Self::Input => t("Input"),
            Self::Files => t("Files"),
            Self::Account => t("Account & LEFA"),
            Self::Ai => t("AI"),
            Self::Advanced => t("Advanced"),
        }
    }
}

/// The window between frames.
#[derive(Debug, Clone, Default)]
pub struct Window {
    pub open: bool,
    pub section: Section,
    /// Input's search box.
    pub query: String,
    /// Input's workspace filter; `None` is All.
    pub scope: Option<Scope>,
    /// Input's key recorder: the row waiting for a key, and what it heard.
    pub keys: crate::app::keymap::Recorder,
    /// AI's key field: what is being typed. Prints as nothing; the app
    /// takes it when Save is pressed.
    pub ai_key: KeyEntry,
}

/// A key as it is typed. Its `Debug` says nothing of it.
#[derive(Default, Clone, PartialEq, Eq)]
pub struct KeyEntry(pub String);

impl std::fmt::Debug for KeyEntry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("KeyEntry(…)")
    }
}

/// One cell of the diagnostics card.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    pub label: &'static str,
    pub value: String,
    /// Wants a look: drawn in amber, and always in words.
    pub warn: bool,
}

/// The diagnostics card on the Advanced page.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Diagnostics {
    /// What the numbers are of: the open model's name.
    pub title: String,
    pub cells: Vec<Cell>,
}

impl Diagnostics {
    /// The card as text, for Copy.
    pub fn to_text(&self) -> String {
        let mut out = format!("Litor diagnostics · {}\n", self.title);
        for cell in &self.cells {
            out.push_str(&format!("{}: {}\n", cell.label, cell.value));
        }
        out
    }
}

/// What the window shows that is not a preference.
#[derive(Debug, Clone, Default)]
pub struct View {
    /// Every command with a key; see `ui::shortcuts::rows`.
    pub shortcuts: Vec<ShortcutRow>,
    /// Only worked out while Advanced is showing.
    pub diagnostics: Option<Diagnostics>,
    /// The library being read, as a person reads a path: `~/ldraw`.
    pub ldraw: Option<String>,
    /// What is in it: `20,435 parts · Studio unofficial parts also read`.
    pub library: String,
    /// Which release it is, where it came from, and its update.
    pub release: LibraryView,
    /// Colour data and the other tables, for Advanced.
    pub tables: String,
    /// What the caches hold: `1.2 GB · rebuilt when needed`.
    pub cache: String,
    /// The LEFA account, for Account & LEFA.
    pub account: AccountView,
    /// Online AI's page.
    pub ai: AiView,
}

/// What the AI page shows of the key, the day's use and the log. Never any
/// part of the key.
#[derive(Debug, Clone, Default)]
pub struct AiView {
    /// "Found in .env", "Not found", "Saved in the keychain".
    pub key: String,
    /// A key is saved in the keychain, so it can be removed.
    pub key_saved: bool,
    pub used: u32,
    /// Newest last: time, what, size, outcome.
    pub log: Vec<[String; 4]>,
    pub logged: usize,
    /// Check connection: waiting, or how it went.
    pub checking: bool,
    pub check: Option<(bool, String)>,
    /// What saving or removing the key said.
    pub note: Option<String>,
}

/// What Account & LEFA shows of the account. Never the token.
#[derive(Debug, Clone, Default)]
pub struct AccountView {
    pub shown: crate::ui::lefa::AccountShown,
    pub handle: String,
    /// How many projects the account has, once listed.
    pub projects: Option<usize>,
    /// Where the token is kept: "the macOS Keychain".
    pub keychain: String,
    /// When anything was last synced from this machine: "2 min ago".
    pub last_synced: Option<String>,
    /// The server, when `LEFA_URL` sets it rather than this page.
    pub server_from_env: Option<String>,
    /// Why the server written is not used: plain http to another machine.
    pub server_warning: Option<String>,
    /// The last word after a disconnect.
    pub note: Option<String>,
}

/// Files › Library version: which release the library is and where it
/// came from, and an update from LDraw.org as far as it has got.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct LibraryView {
    /// `LDraw.org update 2026-10 · released 2026-10-26`.
    pub version: String,
    /// `Bundled with BrickLink Studio`.
    pub origin: String,
    pub update: UpdateShown,
    /// The library one step back, to go back to:
    /// `2026-10 · Downloaded by Litor from LDraw.org`.
    pub previous: Option<String>,
    /// A library is being read: nothing can be swapped in until it is.
    pub busy: bool,
    /// What the last check, download or swap came to, in a sentence.
    pub note: Option<String>,
}

/// How far an update has got.
#[derive(Debug, Clone, Default, PartialEq)]
pub enum UpdateShown {
    /// Not asked, or done with.
    #[default]
    Idle,
    /// Asking, downloading, unpacking or reading: the title, the stage in
    /// words, and how far when it can say.
    Working { title: String, stage: String, fraction: Option<f32> },
    /// LDraw.org has nothing newer than this.
    UpToDate { latest: String },
    /// LDraw.org has a newer release. `own_copy`: the library in use is not
    /// one Litor downloaded, so the download is a copy of Litor's own and
    /// the folder in use is left alone.
    Available { update: String, size: String, date: String, own_copy: bool },
    /// Downloaded, checked and read; used once the builder says so.
    Ready { update: String, summary: String },
}

/// Something the window asks the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ChooseProjectsFolder,
    ChoosePhotoFolder,
    ChooseLdraw,
    /// Choose the extra parts folder.
    ChooseParts,
    /// Read no extra parts folder.
    NoParts,
    /// Go back to the library found by itself.
    DefaultLdraw,
    ClearCache,
    CopyDiagnostics,
    /// Account & LEFA: open the Connect dialog.
    LefaConnect,
    /// Revoke the token and forget it here.
    LefaDisconnect,
    /// The account's profile on the web.
    LefaProfile,
    /// What LEFA is, on the web.
    LefaAbout,
    /// Ask the server again.
    LefaRetry,
    /// Files › Library version: ask LDraw.org for its latest release.
    CheckLibrary,
    /// Download the release on offer.
    DownloadLibrary,
    /// Stop the check or the download; nothing changes.
    CancelLibrary,
    /// Use the release downloaded.
    UseLibrary,
    /// Delete the release downloaded, unused.
    DiscardLibrary,
    /// Go back to the library in use before the last change here.
    PreviousLibrary,
    /// AI: keep the typed key in the keychain.
    AiSaveKey,
    /// AI: forget the key in the keychain.
    AiForgetKey,
    /// AI: look for the key again (a `.env` was edited).
    AiLookAgain,
    /// AI: one tiny request, counted in the limit.
    AiCheck,
    AiClearLog,
}

/// Hand this frame's key presses to Input's recorder, when it is listening,
/// and take them out of the input so nothing else answers them. The app
/// calls it before anything else reads the keyboard; [`show`] calls it too,
/// for a window drawn on its own.
pub fn capture(ctx: &egui::Context, window: &mut Window, settings: &mut Settings) {
    if !window.open || window.section != Section::Input {
        window.keys.cancel();
        return;
    }
    if !window.keys.is_recording() {
        return;
    }
    let presses = keymap::take_presses(ctx);
    for (key, modifiers) in &presses {
        window.keys.press(&mut settings.shortcuts, *key, *modifiers, crate::i18n::platform());
    }
    if !presses.is_empty() {
        ctx.request_repaint();
    }
}

/// Draw the window when it is open. Returns what was asked for.
pub fn show(ctx: &egui::Context, window: &mut Window, settings: &mut Settings, view: &View) -> Vec<Action> {
    let mut actions = Vec::new();
    capture(ctx, window, settings);
    if !window.open {
        return actions;
    }
    let height = (ctx.content_rect().height() - 100.0).clamp(420.0, 800.0);
    let frame = egui::Frame::NONE
        .fill(theme::raised())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(RADIUS)
        .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S700));
    let mut close = false;
    let response = egui::Modal::new(Id::unique("litor.preferences"))
        .frame(frame)
        .backdrop_color(theme::SCRIM)
        .show(ctx, |ui| {
            kit::dialog_body(ui);
            ui.set_width(WIDTH);
            ui.spacing_mut().item_spacing = vec2(0.0, 0.0);
            close |= header(ui);
            theme::hairline(ui);
            let body = height - HEADER - 1.0;
            ui.horizontal_top(|ui| {
                ui.set_height(body);
                sections(ui, &mut window.section, body);
                let (rule, _) = ui.allocate_exact_size(vec2(1.0, body), Sense::hover());
                ui.painter().rect_filled(rule, 0, theme::hairline_colour());
                ui.vertical(|ui| {
                    ui.set_width(ui.available_width());
                    egui::ScrollArea::vertical()
                        .id_salt(("litor.preferences.page", window.section))
                        .max_height(body)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Frame::NONE.inner_margin(Margin { left: PAD, right: PAD, top: 20, bottom: PAD }).show(ui, |ui| {
                                ui.set_width(ui.available_width());
                                page(ui, window, settings, view, &mut actions);
                            });
                        });
                });
            });
        });
    if response.backdrop_response.clicked() {
        close = true;
    }
    if response.is_top_modal
        && !response.any_popup_open
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        close = true;
    }
    if close {
        window.open = false;
    }
    actions
}

/// The title and the close mark. Returns whether it was closed.
fn header(ui: &mut Ui) -> bool {
    let mut close = false;
    egui::Frame::NONE.inner_margin(Margin::symmetric(PAD, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_height(HEADER);
            ui.label(RichText::new(t("Preferences")).font(FontId::new(theme::text::TITLE, ultima_egui::family(600))).color(theme::ink()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui.add(ultima_egui::IconButton::new(lucide::X, t("Close")).size(ultima_egui::Size::Sm)).clicked();
            });
        });
    });
    close
}

/// The list of pages down the left.
fn sections(ui: &mut Ui, current: &mut Section, height: f32) {
    egui::Frame::NONE.inner_margin(Margin::same(12)).show(ui, |ui| {
        ui.set_width(LIST - 24.0);
        ui.set_height(height - 24.0);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            for section in Section::ALL {
                let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::click());
                let on = *current == section;
                crate::ui::tab(&response, section.label(), on);
                let fill = if on {
                    Some(theme::selected())
                } else if response.hovered() {
                    Some(theme::hover())
                } else {
                    None
                };
                if let Some(fill) = fill {
                    ui.painter().rect_filled(rect, theme::radius::CARD, fill);
                }
                ui.painter().text(
                    egui::pos2(rect.left() + theme::space::LG, rect.center().y),
                    Align2::LEFT_CENTER,
                    section.label(),
                    FontId::proportional(theme::text::BODY),
                    if on || response.hovered() { theme::ink() } else { theme::ink_muted() },
                );
                if response.clicked() {
                    *current = section;
                }
            }
        });
    });
}

fn page(ui: &mut Ui, window: &mut Window, settings: &mut Settings, view: &View, actions: &mut Vec<Action>) {
    title(ui, window.section.label());
    match window.section {
        Section::General => general(ui, settings),
        Section::Build => build(ui, settings),
        Section::Parts => parts(ui, settings),
        Section::Viewport => viewport(ui, settings),
        Section::Controls => controls(ui, settings),
        Section::Pose => pose(ui, settings),
        Section::Steps => steps(ui, settings),
        Section::Photo => photo(ui, settings, actions),
        Section::Input => input(ui, window, settings, &view.shortcuts),
        Section::Files => files(ui, settings, view, actions),
        Section::Account => account(ui, settings, &view.account, actions),
        Section::Ai => ai(ui, window, settings, &view.ai, actions),
        Section::Advanced => advanced(ui, settings, view, actions),
    }
}

// ---------------------------------------------------------------------------
// the pieces every page is made of
// ---------------------------------------------------------------------------

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(FontId::new(theme::text::TITLE, ultima_egui::family(600))).color(theme::ink()));
    ui.add_space(theme::space::MD);
}

/// A heading inside a page, above a group of rows.
fn group(ui: &mut Ui, text: &str) {
    ui.add_space(theme::space::XXL + theme::space::MD);
    ui.label(RichText::new(text).font(FontId::new(theme::text::BODY, ultima_egui::family(600))).color(theme::ink()));
}

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

/// A setting row: the title and what it does on the left, the control at the
/// right, a hairline under it.
fn setting<R>(ui: &mut Ui, title: &str, description: &str, control: impl FnOnce(&mut Ui) -> R) -> R {
    let width = ui.available_width();
    let inner = egui::Frame::NONE.inner_margin(Margin::symmetric(0, 14)).show(ui, |ui| {
        ui.set_width(width);
        // A horizontal first, so the row is as tall as what is in it: a
        // layout centred across the whole page would float to its middle.
        ui.horizontal(|ui| {
            ui.set_width(width);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                let out = control(ui);
                ui.add_space(theme::space::XXL);
                let room = ui.available_width();
                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                    ui.set_width(room);
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    ui.add(egui::Label::new(RichText::new(title).size(theme::text::BODY).color(theme::ink())).wrap());
                    if !description.is_empty() {
                        ui.add(egui::Label::new(muted(description)).wrap());
                    }
                });
                out
            })
            .inner
        })
        .inner
    });
    theme::hairline(ui);
    inner.inner
}

fn switch(ui: &mut Ui, on: &mut bool, name: &str) -> bool {
    ui.add(ultima_egui::Switch::without_label(on, name)).changed()
}

fn switch_row(ui: &mut Ui, on: &mut bool, title: &str, description: &str) {
    setting(ui, title, description, |ui| switch(ui, on, title));
}

fn segments<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, options: impl IntoIterator<Item = (T, String)>) {
    ui.add(ultima_egui::SegmentedControl::new(value, options).size(ultima_egui::Size::Sm));
}

fn button(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm))
}

/// A slider of a fixed width, so a row does not stretch it across the page.
fn slider(ui: &mut Ui, value: &mut f32, range: std::ops::RangeInclusive<f32>, suffix: &str) {
    ui.allocate_ui_with_layout(vec2(220.0, 32.0), Layout::top_down(Align::Max), |ui| {
        ui.set_width(220.0);
        ui.add(kit::Slider::new(value, range).suffix(suffix));
    });
}

/// A path written in a field, with a button to choose one.
fn path_field(ui: &mut Ui, text: &mut String, hint: &str, choose: &str) -> bool {
    let chosen = button(ui, choose).clicked();
    ui.add(kit::TextEdit::singleline(text).hint_text(hint).desired_width(260.0));
    chosen
}

/// A value that cannot be changed here, written where the control would be.
fn fixed(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).size(theme::text::BODY).color(theme::ink_muted()));
}

fn note(ui: &mut Ui, text: &str) {
    ui.add_space(theme::space::MD);
    ui.add(egui::Label::new(muted(text)).wrap());
}

// ---------------------------------------------------------------------------
// pages
// ---------------------------------------------------------------------------

fn general(ui: &mut Ui, settings: &mut Settings) {
    let g = &mut settings.general;
    // Drawn in the language chosen as soon as it is chosen: the next frame
    // reads it (`LitorApp::ui`).
    setting(ui, crate::i18n::t("Language"), crate::i18n::t("System follows the language macOS is set to"), |ui| {
        segments(ui, &mut g.language, Language::ALL.map(|l| (l, l.label().to_owned())));
    });
    setting(
        ui,
        t("Appearance"),
        t("Dark, light, or whichever the machine is set to. The 3D view's ground and grid change with it; photos and instruction pages never do."),
        |ui| {
            segments(ui, &mut g.appearance, Appearance::ALL.map(|a| (a, a.label().to_owned())));
        },
    );
    setting(ui, t("Interface size"), t("Everything larger or smaller: text, controls and panels"), |ui| {
        let mut percent = (g.ui_scale() * 100.0).round() as u32;
        segments(ui, &mut percent, General::UI_SCALES.map(|p| (p, format!("{p}%"))));
        if percent != (g.ui_scale() * 100.0).round() as u32 {
            g.ui_scale_percent = percent;
        }
    });
    let a = &mut settings.analyze;
    setting(ui, t("Length"), t("How ANALYZE and Measure write sizes. Balance margin is always in millimetres."), |ui| {
        segments(ui, &mut a.length, Length::ALL.map(|u| (u, u.label().to_owned())));
    });
    setting(ui, t("Weight"), t("How ANALYZE writes weights"), |ui| {
        segments(ui, &mut a.weight, Weight::ALL.map(|u| (u, u.label().to_owned())));
    });
    setting(ui, t("Tips"), t("The welcome tour and each concept card, as on the first day. Help > Concepts keeps the words."), |ui| {
        if super::onboarding::show_tips_again_button(ui).clicked() {
            settings.general.tips = crate::settings::Tips::default();
        }
    });
}

fn build(ui: &mut Ui, settings: &mut Settings) {
    let b = &mut settings.build;
    switch_row(ui, &mut b.snap, t("Snap parts to connectors"), t("Seat a part on the nearest connector rather than the grid"));
    switch_row(
        ui,
        &mut b.rotate_to_connector,
        t("Turn the part to meet a connector"),
        t("Off, a part is only placed where the rotation you chose already fits. On, it may turn itself — the only way a pin enters a sideways hole."),
    );
    switch_row(ui, &mut b.fallback_to_grid, t("Fall back to the grid"), t("When no connector is in reach"));
    let short = |v: f32| {
        let s = format!("{v:.2}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    setting(
        ui,
        t("Horizontal step"),
        t("One press of an arrow key moves the selection this far. Custom takes any length from 1 LDU; type st, pl or LDU after the number."),
        |ui| {
            let steps = Build::GRID_PRESETS;
            let custom = b.grid_is_custom();
            let mut at = (!custom).then(|| steps.iter().position(|s| (b.grid_studs - s).abs() < 0.001)).flatten();
            let before = at;
            segments(ui, &mut at, steps.iter().enumerate().map(|(i, s)| (Some(i), format!("{} st", short(*s)))));
            if at != before
                && let Some(i) = at
            {
                b.set_grid_preset(steps[i]);
            }
            let seed = if custom { short(b.grid_studs) } else { b.custom_grid_studs.map(short).unwrap_or_default() };
            let id = Id::unique("litor.prefs.custom_across");
            if let Some(text) = kit::typed_field(ui, id, t("Custom"), "st", "1.5", seed)
                && let Some(ldu) = crate::settings::parse_length(&text, 20.0)
            {
                b.set_custom_grid(ldu.min(crate::settings::MAX_CUSTOM_ACROSS));
            }
        },
    );
    setting(ui, t("Vertical step"), t("Up and down: a plate, a brick, or a custom number of LDU (8 is a plate)"), |ui| {
        let mut at = if b.vertical_ldu.is_some() { None } else { Some(b.grid_plates) };
        let before = at;
        segments(ui, &mut at, [(Some(1), t("1 plate").to_owned()), (Some(3), t("1 brick").to_owned())]);
        if at != before
            && let Some(plates) = at
        {
            b.set_vertical_preset(plates);
        }
        let seed = b.vertical_ldu.or(b.custom_vertical_ldu).map(|l| l.to_string()).unwrap_or_default();
        let id = Id::unique("litor.prefs.custom_up");
        if let Some(text) = kit::typed_field(ui, id, t("Custom"), "LDU", "4", seed)
            && let Some(ldu) = crate::settings::parse_length(&text, 1.0)
        {
            b.set_custom_vertical(ldu.min(crate::settings::MAX_CUSTOM_UP));
        }
    });
    setting(ui, t("When parts collide"), t("What placing a part where another already is does"), |ui| {
        segments(ui, &mut b.collision, Collision::ALL.map(|c| (c, c.label().to_owned())));
    });
    setting(
        ui,
        t("Rotation step"),
        t("Rotate's bar offers 90°, 45°, 22.5°, Free and this step of your own, from 0.1° to 180°. Quarter turns keep a part on the lattice."),
        |ui| {
            let seed = short(b.custom_turn());
            let id = Id::unique("litor.prefs.custom_turn");
            if let Some(text) = kit::typed_field(ui, id, t("Custom"), "°", "7.5", seed)
                && let Ok(d) = text.trim().trim_end_matches('°').trim().replace(',', ".").parse::<f32>()
            {
                b.set_custom_turn(d.abs());
            }
        },
    );
    switch_row(
        ui,
        &mut b.show_key_hints,
        t("Show key hints"),
        t("A card in the viewport's corner lists the keys Move and Rotate answer to"),
    );
    note(
        ui,
        t("Drag a gizmo arrow to move the selection one grid step at a time, or the ring to turn it one rotation step at a time. Hold Shift for single LDU; Opt-drag drags a copy. Esc puts it back."),
    );
}

fn parts(ui: &mut Ui, settings: &mut Settings) {
    let p = &mut settings.parts;
    switch_row(ui, &mut p.usual_colour, t("New parts in their usual colour"), t("Each part comes in the colour it is most often made in, until you choose one"));
    setting(ui, t("BrickLink colours"), t("Address that tells which colours BrickLink sells a part in, and what it costs. Empty: off"), |ui| {
        ui.add(egui::TextEdit::singleline(&mut p.bricklink_server).desired_width(260.0).hint_text("http://127.0.0.1:4150/api/store/v1"));
    });
    setting(ui, t("Price currency"), t("The parts list asks for prices in this currency and shows them in it. The BrickLink address above converts it."), |ui| {
        segments(ui, &mut p.price_currency, litor_build::cost::CURRENCIES.map(|c| (c.to_owned(), c.to_owned())));
    });
    switch_row(ui, &mut p.only_part_colors, t("Only colours the part was made in"), t("For the selected part, when the library knows"));
    switch_row(ui, &mut p.prioritise_model_colors, t("Colours in the model first"), t("Put the colours already used at the front"));
    setting(ui, t("Group colours"), t("How the colour picker arranges what it offers"), |ui| {
        segments(ui, &mut p.grouping, ColorGrouping::ALL.map(|g| (g, g.label().to_owned())));
    });
    setting(
        ui,
        t("When availability is unknown"),
        t("About half the plain parts have colour data; printed and sticker parts have none"),
        |ui| segments(ui, &mut p.unknown_colors, UnknownColors::ALL.map(|u| (u, u.label().to_owned()))),
    );
    group(ui, t("Results"));
    switch_row(ui, &mut p.show_thumbnail, t("Thumbnail"), t("A picture of each part in the browser"));
    switch_row(ui, &mut p.show_number, t("Part number"), "");
    switch_row(ui, &mut p.show_name, t("Name"), "");
    note(ui, t("The browser lists every match. There is no cap to raise: only the rows on screen are drawn."));
}

fn viewport(ui: &mut Ui, settings: &mut Settings) {
    let v = &mut settings.viewport;
    switch_row(ui, &mut v.show_grid, t("Show grid"), t("The View menu toggles these as you work; this is where they start"));
    setting(ui, t("Display style"), t("How parts are drawn · the Display button over the viewport and the View menu change it too"), |ui| {
        segments(ui, &mut v.display, DisplayStyle::ALL.map(|d| (d, d.label().to_owned())));
    });
    switch_row(ui, &mut v.show_edges, t("Show part outlines"), t("Shaded draws them when this is on; Shaded + edges, Wireframe and X-ray always do"));
    switch_row(ui, &mut v.show_centre_of_mass, t("Show centre of mass"), t("And the support polygon under it"));
    switch_row(ui, &mut v.show_collisions, t("Outline colliding parts"), "");
    switch_row(ui, &mut v.show_hints, t("Mouse hints"), t("A line along the bottom of the viewport saying what the mouse does"));
    group(ui, t("Selection"));
    switch_row(ui, &mut v.highlight_hovered, t("Highlight the part under the cursor"), "");
    switch_row(ui, &mut v.highlight_selected, t("Highlight the selected part"), "");
    group(ui, t("Ghosts"));
    setting(ui, t("Placement preview"), t("How solid the part following the cursor is"), |ui| {
        slider(ui, &mut v.ghost_opacity, 0.1..=1.0, "");
    });
    setting(ui, t("Future steps"), t("How solid the steps not built yet are"), |ui| {
        slider(ui, &mut v.future_opacity, 0.05..=0.6, "");
    });
    group(ui, t("Performance"));
    switch_row(
        ui,
        &mut v.smooth_edges,
        t("Smooth edges"),
        t("Anti-aliasing. Photos and instruction pictures are always smooth"),
    );
    switch_row(
        ui,
        &mut v.dynamic_resolution,
        t("Lower the resolution while frames are slow"),
        t("Parts out of view are never drawn, and far ones with less detail"),
    );
}

fn controls(ui: &mut Ui, settings: &mut Settings) {
    use crate::mouse::{OrbitStyle, Preset, cheat_sheet};
    setting(ui, t("Mouse"), t("Which buttons orbit, pan and zoom the 3D view"), |ui| {
        segments(ui, &mut settings.general.mouse, Preset::ALL.map(|p| (p, p.label().to_owned())));
    });
    let preset = settings.general.mouse;
    note(ui, preset.blurb());
    setting(ui, t("Orbit style"), t("What an orbit drag does, whichever button it is on"), |ui| {
        segments(ui, &mut settings.general.orbit, OrbitStyle::ALL.map(|o| (o, o.label().to_owned())));
    });
    let orbit = settings.general.orbit;
    note(ui, &orbit.blurb());
    group(ui, t("What each button does"));
    ui.add_space(theme::space::MD);
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::MD;
            for (input, does) in cheat_sheet(&preset.scheme().with_orbit(orbit)) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::XXL;
                    ui.allocate_ui_with_layout(vec2(180.0, 0.0), Layout::top_down(Align::Min), |ui| {
                        ui.set_width(180.0);
                        ui.label(muted(input));
                    });
                    ui.add(egui::Label::new(RichText::new(does).size(theme::text::BODY).color(theme::ink())).wrap());
                });
            }
        });
    note(
        ui,
        t("A click on a part always selects it. A handle on the gizmo takes the left drag before the camera does, and so does a hose being bent."),
    );
}

fn pose(ui: &mut Ui, settings: &mut Settings) {
    let p = &mut settings.pose;
    switch_row(ui, &mut p.show_bodies, t("Show bodies"), t("Tint each rigid body of the rig. POSE's Rig dock has the same switch."));
    switch_row(ui, &mut p.show_joints, t("Show joints"), t("Mark where the rig bends"));
    switch_row(ui, &mut p.show_links, t("Show links"), t("Draw the line from each joint to the bodies it joins"));
    setting(ui, t("Rig card"), t("What bodies, joints and review are, shown once on the first visit"), |ui| {
        if button(ui, t("Show again")).clicked() {
            settings.general.tips.rig = false;
        }
    });
}

fn steps(ui: &mut Ui, settings: &mut Settings) {
    let s = &mut settings.steps;
    setting(ui, t("Future steps"), t("How the parts after the step being reviewed are drawn"), |ui| {
        segments(ui, &mut s.future, FutureSteps::ALL.map(|f| (f, f.label().to_owned())));
    });
    setting(ui, t("New parts join"), t("The step a placed part goes into"), |ui| {
        segments(ui, &mut s.add_to, AddTo::ALL.map(|a| (a, a.label().to_owned())));
    });
    switch_row(ui, &mut s.highlight_new, t("Highlight what each step adds"), "");
    setting(ui, t("Playback"), t("Seconds each step is shown for"), |ui| {
        slider(ui, &mut s.playback_seconds, 0.2..=5.0, " s");
    });
    switch_row(ui, &mut s.playback_loop, t("Loop playback"), t("Start again from the first step at the end"));
    group(ui, t("Information"));
    switch_row(ui, &mut s.show_part_count, t("Part count per step"), "");
    switch_row(ui, &mut s.show_cumulative, t("Parts and weight so far"), "");
}

fn photo(ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
    let p = &mut settings.photo;
    let shown = p.resolved_directory().display().to_string();
    setting(ui, t("Save photos to"), &tf("Now {path}", &[("path", &shown)]), |ui| {
        if path_field(ui, &mut p.directory, "~/Pictures/Litor", t("Choose…")) {
            actions.push(Action::ChoosePhotoFolder);
        }
    });
    switch_row(ui, &mut p.ask_where, t("Ask where to save every photo"), t("Off, the generated name goes into the folder above"));
    note(
        ui,
        t("The format belongs to the photograph, not to the preferences: it is in PHOTO's Output panel, so a saved shot remembers it."),
    );
}

fn input(ui: &mut Ui, window: &mut Window, settings: &mut Settings, rows: &[ShortcutRow]) {
    ui.horizontal(|ui| {
        ui.add(kit::TextEdit::singleline(&mut window.query).hint_text(t("Search actions or keys")).desired_width(260.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut options = vec![(None, t("All").to_owned())];
            options.extend(Scope::ALL.map(|s| (Some(s), s.label().to_owned())));
            segments(ui, &mut window.scope, options);
        });
    });
    ui.add_space(theme::space::XL);

    let conflicts = shortcuts::conflicts(rows);
    let tinted: std::collections::HashSet<usize> = conflicts.iter().flat_map(|c| [c.first, c.second]).collect();
    if let Some(first) = conflicts.first() {
        conflict_banner(ui, conflicts.len(), first, rows);
        ui.add_space(theme::space::XL);
    }

    let shown: Vec<usize> = (0..rows.len())
        .filter(|i| rows[*i].matches(&window.query) && window.scope.is_none_or(|s| rows[*i].scope == s))
        .collect();
    egui::Frame::NONE.stroke(Stroke::new(1.0, theme::hairline_colour())).corner_radius(theme::radius::BAR).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if shown.is_empty() {
            egui::Frame::NONE.inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.label(muted(t("No shortcut matches")));
            });
        }
        for (n, index) in shown.iter().enumerate() {
            if n > 0 {
                theme::hairline(ui);
            }
            if shortcut_row(ui, &rows[*index], tinted.contains(index), &mut window.keys, &mut settings.shortcuts) {
                ui.ctx().request_repaint();
            }
        }
    });

    ui.add_space(theme::space::XL);
    ui.horizontal(|ui| {
        let any = !settings.shortcuts.is_empty();
        let reset = ui
            .add_enabled(any, ultima_egui::Button::new(t("Reset all shortcuts")).ghost().size(ultima_egui::Size::Sm))
            .disabled_tip(t("Every key is the one Litor ships with"));
        if reset.clicked() {
            keymap::reset_all(&mut settings.shortcuts);
            window.keys.cancel();
            ui.ctx().request_repaint();
        }
        ui.add_space(theme::space::MD);
        ui.label(muted(t("Click a key to change it, or Add key to give a command one.")));
    });
}

/// One command's row: what it is, where it works, its keys as a button
/// that records new ones, and a way back to the default. Under it, while
/// it is being changed, what the recorder has to say. Returns whether a key
/// changed.
fn shortcut_row(ui: &mut Ui, row: &ShortcutRow, conflict: bool, keys: &mut keymap::Recorder, overrides: &mut keymap::Overrides) -> bool {
    let command = Command::from_id(row.id);
    let listening = command.is_some() && keys.listening == command;
    let clash = keys.clash.filter(|c| Some(c.command) == command);
    let refused = keys.refused.filter(|(c, ..)| Some(*c) == command && listening);
    let mut changed = false;
    let fill = if conflict { theme::warn().gamma_multiply(0.18) } else { egui::Color32::TRANSPARENT };
    egui::Frame::NONE.fill(fill).inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_height(38.0);
            let action_w = 260.0;
            ui.allocate_ui_with_layout(vec2(action_w, 38.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(action_w);
                ui.label(RichText::new(&row.action).size(theme::text::BODY).color(theme::ink()));
            });
            ui.label(muted(row.scope.label()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                // The reset keeps its place on every row, so the keys line up.
                let reset = ui.add_visible(
                    row.changed && command.is_some(),
                    ultima_egui::IconButton::new(lucide::UNDO_2, tf("Reset the key for {action}", &[("action", &row.action)]))
                        .size(ultima_egui::Size::Sm),
                );
                if reset.tip(t("Back to the key Litor ships with")).clicked()
                    && let Some(command) = command
                {
                    keymap::reset(overrides, command);
                    keys.cancel();
                    changed = true;
                }
                if let Some(command) = command {
                    if binding(ui, row, listening || clash.is_some()).clicked() {
                        if listening {
                            keys.cancel();
                        } else {
                            keys.start(command);
                        }
                    }
                } else {
                    for key in row.keys.iter().rev() {
                        shortcuts::keycap(ui, key);
                    }
                }
                if conflict {
                    ui.label(RichText::new(lucide::TRIANGLE_ALERT.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::warn()))
                        .tip(t("Another command answers to this key here too"));
                }
            });
        });
        if let Some(clash) = clash {
            match clash_note(ui, clash) {
                Some(true) => {
                    keys.replace(overrides);
                    changed = true;
                }
                Some(false) => {
                    keys.cancel();
                    changed = true;
                }
                None => {}
            }
        } else if listening {
            let text = match refused {
                Some((_, shortcut, why)) => {
                    let key = shortcut.map(|s| s.label()).unwrap_or_default();
                    format!("{} {}", why.note(&key), t("Press another key, or Esc to stop."))
                }
                None => t("Press the new key · Esc cancels · Delete leaves it without one").to_owned(),
            };
            let ink = if refused.is_some() { theme::warn() } else { theme::ink_muted() };
            ui.add(egui::Label::new(RichText::new(text).size(theme::text::LABEL).color(ink)).wrap());
            ui.add_space(theme::space::MD);
        }
    });
    changed
}

/// The keys a row answers to, drawn as keycaps on a button that records new
/// ones: "Press a key…" while it listens, "Add key" when there are none.
fn binding(ui: &mut Ui, row: &ShortcutRow, listening: bool) -> egui::Response {
    let pad = theme::space::XS;
    let gap = theme::space::SM;
    let chip = |ui: &Ui, text: &str| {
        let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(theme::text::LABEL), theme::ink());
        vec2(galley.size().x + 2.0 * theme::space::MD, 20.0)
    };
    let inner = if listening {
        chip(ui, t("Press a key…"))
    } else if row.keys.is_empty() {
        chip(ui, t("Add key"))
    } else {
        let sizes: Vec<egui::Vec2> = row.keys.iter().map(|k| shortcuts::keycap_size(ui, k)).collect();
        vec2(sizes.iter().map(|s| s.x).sum::<f32>() + gap * (sizes.len() - 1) as f32, 20.0)
    };
    let (rect, response) = ui.allocate_exact_size(inner + vec2(2.0 * pad, 2.0 * pad), Sense::click());
    let label = tf("Change the key for {action}", &[("action", &row.action)]);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, &label));
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if response.hovered() && !listening {
        ui.painter().rect_filled(rect, theme::radius::ITEM, theme::hover());
    }
    let body = rect.shrink(pad);
    let pill = |ui: &Ui, text: &str, ink: egui::Color32, fill: egui::Color32, edge: egui::Color32| {
        ui.painter().rect(body, theme::radius::ITEM, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
        ui.painter().text(body.center(), Align2::CENTER_CENTER, text, FontId::proportional(theme::text::LABEL), ink);
        // Said as well as drawn, for a reader looking for it.
        ui.interact(body, response.id.with("pill"), Sense::hover())
            .widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    };
    if listening {
        pill(ui, t("Press a key…"), theme::accent(), theme::accent().gamma_multiply(0.12), theme::accent());
    } else if row.keys.is_empty() {
        pill(ui, t("Add key"), theme::ink_muted(), egui::Color32::TRANSPARENT, theme::hairline_colour());
    } else {
        // Real keycaps, so each key is still something a reader can find.
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(body).layout(Layout::left_to_right(Align::Center)));
        child.spacing_mut().item_spacing.x = gap;
        for key in &row.keys {
            shortcuts::keycap(&mut child, key);
        }
    }
    response
}

/// "Cmd+K already runs Command palette", with Replace and Cancel. Returns
/// `Some(true)` for Replace, `Some(false)` for Cancel.
fn clash_note(ui: &mut Ui, clash: keymap::Clash) -> Option<bool> {
    let mut answer = None;
    egui::Frame::NONE
        .fill(theme::warn().gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, theme::warn().gamma_multiply(0.4)))
        .corner_radius(theme::radius::BAR)
        .inner_margin(Margin::symmetric(12, 8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                ui.label(RichText::new(lucide::TRIANGLE_ALERT.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::warn()));
                let text = tf(
                    "{key} already runs {command}. Replace takes it from there.",
                    &[("key", &clash.shortcut.label()), ("command", &clash.other.label())],
                );
                ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink()));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                        answer = Some(false);
                    }
                    if ui.add(ultima_egui::Button::new(t("Replace")).secondary().size(ultima_egui::Size::Sm)).clicked() {
                        answer = Some(true);
                    }
                });
            });
        });
    ui.add_space(theme::space::MD);
    answer
}

fn conflict_banner(ui: &mut Ui, count: usize, first: &shortcuts::Conflict, rows: &[ShortcutRow]) {
    let a = &rows[first.first];
    let b = &rows[first.second];
    egui::Frame::NONE
        .fill(theme::warn().gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, theme::warn().gamma_multiply(0.4)))
        .corner_radius(theme::radius::BAR)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::LG;
                ui.label(RichText::new(lucide::TRIANGLE_ALERT.to_string()).font(ultima_egui::icon_font(theme::metric::ICON)).color(theme::warn()));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    let title = plural(count, "{n} shortcut conflict", "{n} shortcut conflicts");
                    ui.label(RichText::new(title).size(theme::text::BODY).color(theme::ink()));
                    ui.add(
                        egui::Label::new(muted(&tf(
                            "{key} is {first} in {first_scope} and {second} in {second_scope}.",
                            &[
                                ("key", &first.key),
                                ("first", &a.action),
                                ("first_scope", &a.scope.label()),
                                ("second", &b.action),
                                ("second_scope", &b.scope.label()),
                            ],
                        )))
                        .wrap(),
                    );
                });
            });
        });
}

fn files(ui: &mut Ui, settings: &mut Settings, view: &View, actions: &mut Vec<Action>) {
    let shown = settings.general.resolved_directory().display().to_string();
    setting(ui, t("Projects folder"), &tf("Where Save As starts looking · now {path}", &[("path", &shown)]), |ui| {
        if path_field(ui, &mut settings.general.project_directory, "~/Documents", t("Choose…")) {
            actions.push(Action::ChooseProjectsFolder);
        }
    });
    let f = &mut settings.files;
    setting(ui, t("Autosave"), t("Keeps a recovery copy; never writes over your saved file"), |ui| {
        let mut minutes = if f.autosave { f.interval_minutes } else { 0 };
        let before = minutes;
        segments(
            ui,
            &mut minutes,
            Files::AUTOSAVE_MINUTES.map(|m| (m, if m == 0 { t("Off").to_owned() } else { tf("{m} min", &[("m", &m)]) })),
        );
        if minutes != before {
            f.autosave = minutes > 0;
            if minutes > 0 {
                f.interval_minutes = minutes;
            }
        }
    });
    setting(ui, t("Recovery copies kept"), t("Sessions set aside with Keep for later, the oldest dropped first"), |ui| {
        let field = ui.add(kit::DragValue::new(&mut f.keep_backups).range(1..=100));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, t("Recovery copies kept")));
    });
    setting(ui, t("Keep revisions for"), t("Checkpoints you save by hand are always kept"), |ui| {
        let mut keep = 2usize;
        ui.add_enabled(
            false,
            ultima_egui::SegmentedControl::new(&mut keep, [(0usize, t("7 days")), (1, t("30 days")), (2, t("Forever"))]).size(ultima_egui::Size::Sm),
        )
        .disabled_tip(t("Every revision is kept for now; letting old ones go is not built yet"));
    });
    setting(ui, t("Scene and thumbnail cache"), &view.cache, |ui| {
        if button(ui, t("Clear cache")).clicked() {
            actions.push(Action::ClearCache);
        }
    });
    let library = match &view.ldraw {
        Some(path) => format!("{path} · {}", view.library),
        None => t("No LDraw library found · the built-in stand-in parts are in use").to_owned(),
    };
    let chosen = !f.ldraw_path.trim().is_empty();
    setting(ui, t("LDraw library"), &library, |ui| {
        if button(ui, t("Change…")).clicked() {
            actions.push(Action::ChooseLdraw);
        }
        if chosen && button(ui, t("Use default")).clicked() {
            actions.push(Action::DefaultLdraw);
        }
    });
    library_release(ui, &view.release, actions);
    let extra = f.parts_path.trim();
    let description = if extra.is_empty() {
        t("Unofficial parts you keep, read after the library · none").to_owned()
    } else {
        tf("Unofficial parts you keep, read after the library · {path}", &[("path", &extra)])
    };
    setting(ui, t("Extra parts folder"), &description, |ui| {
        if button(ui, t("Choose…")).clicked() {
            actions.push(Action::ChooseParts);
        }
        if !extra.is_empty() && button(ui, t("Remove")).clicked() {
            actions.push(Action::NoParts);
        }
    });
    // Which Studio files open, and the names in that sentence are not ours.
    let studio = if litor_io::OPENS_OLDER_STUDIO_FILES {
        t("Opens Studio (.io) files you made, including ones saved by older Studio versions.")
    } else {
        t("Opens Studio (.io) files saved by a current version of Studio.")
    };
    let notice = t("BrickLink and Studio are trademarks of their respective owners. Litor is not affiliated with or endorsed by them.");
    setting(ui, t("Studio files"), &format!("{studio} {notice}"), |_| ());
}

/// Files › Library version, and the rows an update adds under it.
fn library_release(ui: &mut Ui, view: &LibraryView, actions: &mut Vec<Action>) {
    let working = matches!(view.update, UpdateShown::Working { .. });
    // No version for the stand-in parts: only where they come from.
    let description = match (view.version.is_empty(), view.origin.is_empty()) {
        (false, false) => format!("{} · {}", view.version, view.origin),
        (true, _) => view.origin.clone(),
        (false, true) => view.version.clone(),
    };
    setting(ui, t("Library version"), &description, |ui| {
        if !working && button(ui, t("Check for update")).clicked() {
            actions.push(Action::CheckLibrary);
        }
    });
    match &view.update {
        UpdateShown::Idle => {}
        UpdateShown::Working { title, stage, fraction } => {
            setting(ui, title, stage, |ui| {
                if button(ui, t("Cancel")).clicked() {
                    actions.push(Action::CancelLibrary);
                }
                ui.allocate_ui_with_layout(vec2(180.0, 24.0), Layout::top_down(Align::Max), |ui| {
                    ui.set_width(180.0);
                    match fraction {
                        Some(f) => ui.add(ultima_egui::Progress::new(*f).width(180.0)),
                        None => ui.add(ultima_egui::Progress::indeterminate().width(180.0)),
                    };
                });
            });
        }
        UpdateShown::UpToDate { latest } => {
            setting(ui, t("Up to date"), &tf("LDraw.org's latest release is update {update}.", &[("update", latest)]), |_| ());
        }
        UpdateShown::Available { update, size, date, own_copy } => {
            let mut description = tf("{size} · released {date} · nothing changes until you choose to use it", &[("size", size), ("date", date)]);
            if *own_copy {
                description.push_str(" · ");
                description.push_str(t("the library in use is left as it is: Litor downloads a copy of its own"));
            }
            setting(ui, &tf("LDraw.org has update {update}", &[("update", update)]), &description, |ui| {
                let label = if *own_copy { t("Download a Litor copy") } else { t("Download") };
                if ui.add(ultima_egui::Button::new(label).size(ultima_egui::Size::Sm)).clicked() {
                    actions.push(Action::DownloadLibrary);
                }
            });
        }
        UpdateShown::Ready { update, summary } => {
            setting(ui, &tf("Update {update} is ready", &[("update", update)]), summary, |ui| {
                if button(ui, t("Discard")).clicked() {
                    actions.push(Action::DiscardLibrary);
                }
                let using = ui
                    .add_enabled(!view.busy, ultima_egui::Button::new(t("Use it")).size(ultima_egui::Size::Sm))
                    .disabled_tip(t("The part library is still being read"));
                if using.clicked() {
                    actions.push(Action::UseLibrary);
                }
            });
        }
    }
    if let Some(previous) = &view.previous {
        setting(ui, t("Previous library"), previous, |ui| {
            let back = ui
                .add_enabled(!view.busy && !working, ultima_egui::Button::new(t("Use previous library")).secondary().size(ultima_egui::Size::Sm))
                .disabled_tip(t("Not while a library is being read or downloaded"));
            if back.clicked() {
                actions.push(Action::PreviousLibrary);
            }
        });
    }
    if let Some(text) = &view.note {
        note(ui, text);
    }
    note(ui, t("Check for update asks library.ldraw.org for its release list. Litor never asks by itself."));
}

/// Account & LEFA (LF-02, 02b): the account card, how syncing behaves,
/// the server, and disconnecting. Signed out, one card and nothing to
/// switch: settings that do nothing without an account are not drawn.
fn account(ui: &mut Ui, settings: &mut Settings, view: &AccountView, actions: &mut Vec<Action>) {
    use crate::ui::lefa::{self as lefa, AccountShown, CardAction, CardButton, SignedOutAction};
    ui.label(muted(t("Optional. Litor works fully without an account; nothing here changes your files.")));
    ui.add_space(theme::space::XL);
    if !view.shown.has_account() {
        if view.shown == AccountShown::Checking {
            ui.label(muted(t("Checking your LEFA account…")));
            return;
        }
        match lefa::signed_out_card(ui, theme::slot()) {
            Some(SignedOutAction::Connect) => actions.push(Action::LefaConnect),
            Some(SignedOutAction::WhatIs) => actions.push(Action::LefaAbout),
            None => {}
        }
        if let Some(note) = &view.note {
            ui.add_space(theme::space::MD);
            ui.add(egui::Label::new(muted(note)).wrap());
        }
        ui.add_space(theme::space::XL);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            ui.label(RichText::new(lucide::INFO.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::ink_muted()));
            ui.label(muted(t("Sync, feedback and connection settings appear here once you connect.")));
        });
        return;
    }
    let mut detail = Vec::new();
    if let Some(n) = view.projects {
        detail.push(plural(n, "{n} project", "{n} projects"));
    }
    detail.push(tf("token kept in {where}", &[("where", &view.keychain)]));
    let detail = detail.join(" · ");
    let card = lefa::AccountCard { shown: view.shown, handle: &view.handle, detail: &detail, button: CardButton::ViewProfile };
    match lefa::account_card(ui, &card, theme::slot()) {
        Some(CardAction::ViewProfile | CardAction::Manage) => actions.push(Action::LefaProfile),
        Some(CardAction::Reconnect) => actions.push(Action::LefaConnect),
        Some(CardAction::Retry) => actions.push(Action::LefaRetry),
        None => {}
    }

    group(ui, t("Synchronization"));
    let l = &mut settings.lefa;
    switch_row(
        ui,
        &mut l.sync_after_save,
        t("Sync saved revisions automatically"),
        t("Off: you choose when to sync. A sync is private; publishing is always a separate step."),
    );
    switch_row(ui, &mut l.check_feedback, t("Check for new feedback"), t("Looks for new LEFA comments while a linked project is open"));
    switch_row(
        ui,
        &mut l.notify_sync_failure,
        t("Tell me when a sync fails"),
        t("One line in the status bar, and a notification if Litor is in the background"),
    );

    group(ui, t("Connection"));
    match &view.server_from_env {
        Some(server) => setting(ui, t("Server"), t("Set by LEFA_URL in the environment"), |ui| fixed(ui, server)),
        None => setting(ui, t("Server"), t("The LEFA Litor signs in to. Each server keeps its own token."), |ui| {
            ui.add(kit::TextEdit::singleline(&mut l.server).hint_text(crate::settings::Lefa::DEFAULT_SERVER).desired_width(260.0));
        }),
    }
    if let Some(warning) = &view.server_warning {
        note(ui, warning);
    }
    setting(ui, t("Last synced"), "", |ui| fixed(ui, view.last_synced.as_deref().unwrap_or(t("Not yet"))));
    setting(ui, t("Sign out on this Mac"), t("Your projects on this Mac stay. Nothing on LEFA is deleted."), |ui| {
        let out = ui.add(ultima_egui::Button::new(t("Disconnect account")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::LOG_OUT));
        if out.clicked() {
            actions.push(Action::LefaDisconnect);
        }
    });
    if let Some(text) = &view.note {
        note(ui, text);
    }
}

fn ai(ui: &mut Ui, window: &mut Window, settings: &mut Settings, view: &AiView, actions: &mut Vec<Action>) {
    use litor_ai::Feature;
    ui.add(egui::Label::new(muted(t("Optional. Searching by words, similar parts, checks and analysis all run on this computer and need none of this."))).wrap());
    let a = &mut settings.ai;

    group(ui, t("Online AI"));
    switch_row(ui, &mut a.online, t("Online AI"), t("Off until you turn it on. While it is off, Litor sends nothing anywhere."));
    for (feature, title, what) in [
        (Feature::PartPhoto, t("Find a part by photo"), t("Sends one photo you choose, each time you press Send, to Google Gemini. If you then agree to a second preview, it sends that photo again with a sheet of pictures of library parts.")),
        (Feature::PartSentence, t("Ask the AI to rephrase a search"), t("Sends only the words you typed, to Google Gemini.")),
        (
            Feature::Assistant,
            t("Assistant: understand a request, explain a suggestion"),
            t("Sends your request and a summary of the parts it is about, each time you press Send, to Google Gemini."),
        ),
    ] {
        let mut on = a.consented(feature);
        let before = on;
        switch_row(ui, &mut on, title, what);
        if on != before {
            a.consent(feature, on);
        }
    }
    note(ui, t("Each feature is allowed on its own. Changing what a feature sends asks again."));

    group(ui, t("Gemini key"));
    setting(ui, t("Key"), t("The key is never shown. Litor looks in the environment, then a .env file here or in a folder above, then the keychain."), |ui| {
        fixed(ui, &view.key);
    });
    setting(
        ui,
        t("Enter a key"),
        t("Kept in the system keychain. Litor reads it only when you first use an AI feature, never when it opens."),
        |ui| {
            if button(ui, t("Save to keychain")).clicked() && !window.ai_key.0.trim().is_empty() {
                actions.push(Action::AiSaveKey);
            }
            ui.add(ultima_egui::TextInput::new(&mut window.ai_key.0).password(true).hint(t("Paste a Gemini API key")).width(240.0));
        },
    );
    if view.key_saved || view.note.is_some() {
        setting(ui, t("Saved key"), view.note.as_deref().unwrap_or(""), |ui| {
            if view.key_saved && button(ui, t("Remove from keychain")).clicked() {
                actions.push(Action::AiForgetKey);
            }
        });
    }
    setting(ui, t("Look for the key again"), t("After editing a .env file"), |ui| {
        if button(ui, t("Look again")).clicked() {
            actions.push(Action::AiLookAgain);
        }
    });

    setting(
        ui,
        t("Check connection"),
        t("Sends one tiny request with no content and counts it in the limit."),
        |ui| {
            if view.checking {
                ui.add(egui::Spinner::new());
            } else if button(ui, t("Check connection")).clicked() {
                actions.push(Action::AiCheck);
            }
        },
    );
    if let Some((_, text)) = &view.check {
        note(ui, text);
    }

    group(ui, t("Model and limit"));
    setting(ui, t("Model"), t("The Gemini model id. The default is a small, low-cost one that reads pictures."), |ui| {
        ui.add(kit::TextEdit::singleline(&mut a.model).hint_text(litor_ai::DEFAULT_MODEL).desired_width(240.0));
    });
    setting(ui, t("Daily limit"), &tf("{used} of {cap} requests used today", &[("used", &view.used), ("cap", &a.daily_cap)]), |ui| {
        let mut cap = a.daily_cap as f32;
        slider(ui, &mut cap, 1.0..=200.0, "");
        a.daily_cap = (cap.round() as u32).clamp(1, 200);
    });
    group(ui, t("What is sent"));
    for line in [
        t("Sent: a photo you choose and send, shrunk to 1024 px with its camera, place and time removed. Then, only if you press Send on a second preview that shows it, that photo again with a sheet of pictures of library parts and the library's names for them."),
        t("Sent: the words of a search you ask the AI to rephrase, and a fixed list of part, size and colour names."),
        t("Sent: for the Assistant, your request and a summary of the parts it is about (part numbers, colours, how they join), or the numbers of one suggestion. You see it first and press Send each time."),
        t("Never sent: your models, project names, file names or paths, your screen, or anything from LEFA."),
        t("Sent to: Google Gemini, with your key. See Google's terms for how Google handles it."),
    ] {
        ui.add(egui::Label::new(RichText::new(line).size(theme::text::BODY).color(theme::ink())).wrap());
        ui.add_space(theme::space::XS);
    }

    group(ui, t("Sent log"));
    ui.add(egui::Label::new(muted(t("Time, what, size and outcome only. Never what was sent or the key."))).wrap());
    ui.add_space(theme::space::MD);
    if view.log.is_empty() {
        fixed(ui, t("Nothing sent yet"));
    } else {
        egui::Grid::new("litor.ai.log").num_columns(4).spacing([theme::space::XL, theme::space::XS]).show(ui, |ui| {
            for row in view.log.iter().rev() {
                for cell in row {
                    ui.label(muted(cell));
                }
                ui.end_row();
            }
        });
        if view.logged > view.log.len() {
            note(ui, &tf("{n} entries in all; the newest are shown", &[("n", &view.logged)]));
        }
        ui.add_space(theme::space::MD);
        if button(ui, t("Clear log")).clicked() {
            actions.push(Action::AiClearLog);
        }
    }
}

fn advanced(ui: &mut Ui, settings: &mut Settings, view: &View, actions: &mut Vec<Action>) {
    let a = &mut settings.advanced;
    switch_row(ui, &mut a.diagnostics, t("Show diagnostics in the status bar"), t("Draw calls, triangles and loading after the work info"));
    ui.add_space(theme::space::XXL);
    if let Some(diagnostics) = &view.diagnostics
        && diagnostics_card(ui, diagnostics)
    {
        actions.push(Action::CopyDiagnostics);
    }

    group(ui, t("Error reports"));
    switch_row(ui, &mut a.include_paths, t("Include file paths"), t("Paths are replaced with ~/…/name.litor when off"));
    setting(ui, t("Include model files"), t("Models, renders and LEFA tokens are never attached"), |ui| fixed(ui, t("Never")));

    group(ui, t("Developer"));
    switch_row(
        ui,
        &mut a.implementation_status,
        t("Mark unfinished controls"),
        t("Underline each control by whether it is wired up: green working; red, amber and grey are P0, P1 and P2"),
    );
    setting(ui, t("Libraries"), &view.tables, |_| ());
    note(ui, t("Set LITOR_LDRAW_EXTRA to change or disable the extra libraries."));
}

/// The card. Returns whether Copy was pressed.
fn diagnostics_card(ui: &mut Ui, card: &Diagnostics) -> bool {
    let mut copy = false;
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(muted(&tf("Diagnostics · {title}", &[("title", &card.title)])));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy = ui
                        .add(ultima_egui::Button::new(t("Copy")).ghost().leading_icon(lucide::COPY).size(ultima_egui::Size::Sm))
                        .tip(t("As text, to paste into an issue"))
                        .clicked();
                });
            });
            ui.add_space(theme::space::XL);
            let column = (ui.available_width() - theme::space::XXL) / 2.0;
            for pair in card.cells.chunks(2) {
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::XXL;
                    for cell in pair {
                        ui.allocate_ui_with_layout(vec2(column, 40.0), Layout::top_down(Align::Min), |ui| {
                            ui.set_width(column);
                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                            ui.label(muted(cell.label));
                            let ink = if cell.warn { theme::warn() } else { theme::ink() };
                            ui.add(egui::Label::new(RichText::new(&cell.value).size(theme::text::LABEL).color(ink)).truncate());
                        });
                    }
                });
                ui.add_space(theme::space::LG);
            }
        });
    copy
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_section_has_a_distinct_name() {
        let mut seen = std::collections::HashSet::new();
        for section in Section::ALL {
            assert!(seen.insert(section.label()), "duplicate {}", section.label());
        }
        assert_eq!(seen.len(), 13);
    }

    #[test]
    fn the_window_opens_on_general() {
        let window = Window::default();
        assert!(!window.open, "settings are not in the way until asked for");
        assert_eq!(window.section, Section::General);
    }

    #[test]
    fn the_diagnostics_copy_names_every_cell() {
        let card = Diagnostics {
            title: "Voltron".into(),
            cells: vec![Cell { label: "Renderer", value: "361 draw calls".into(), warn: false }],
        };
        let text = card.to_text();
        assert!(text.contains("Voltron"));
        assert!(text.contains("Renderer: 361 draw calls"));
    }
}
