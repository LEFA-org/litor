//! Share, Sync and Publish, drawn: Link to LEFA (LF-06) and its replace
//! check (LF-06b), Sync changes (LF-07), the conflict (LF-14), Publish
//! (LF-09) and its answer (LF-10), the project's connection (LF-15), and
//! LEFA's revisions in History (LF-13).
//!
//! Drawn here, decided in `app/lefa/share.rs`: each function takes what it
//! shows and returns what was pressed.
//!
//! The calm rules hold: grey chrome; orange only for the chosen card and a
//! dialog's one primary button; amber and red only as a dot or an icon next
//! to words; no green, no blue.

use egui::{Align, Color32, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::dialogs::{self, Tint};
use crate::ui::kit::Tip;
use litor_lefa::SyncPolicy;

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

/// A muted line with an icon in front.
fn note(ui: &mut Ui, icon: char, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        glyph(ui, icon, theme::metric::ICON_SM, theme::ink_muted());
        ui.add(egui::Label::new(muted(text)).wrap());
    });
}

fn ghost(ui: &mut Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).ghost().size(ultima_egui::Size::Sm))
}

fn secondary_icon(ui: &mut Ui, icon: char, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).secondary().size(ultima_egui::Size::Sm).leading_icon(icon))
}

/// The one primary button: enabled or not, and loading.
fn primary(ui: &mut Ui, label: &str, enabled: bool, busy: bool, why: &str) -> bool {
    ui.add_enabled(enabled, ultima_egui::Button::new(label).primary().size(ultima_egui::Size::Sm).loading(busy))
        .disabled_tip(why)
        .clicked()
}

/// A line that says what went wrong: a red dot, then words.
fn error_line(ui: &mut Ui, text: &str) {
    crate::ui::lefa::error_line(ui, text);
}

/// A model's tile: a box on the slot grey.
fn tile(ui: &mut Ui, icon: char, size: egui::Vec2) {
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, theme::radius::ITEM, theme::slot());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(theme::metric::ICON), theme::ink_muted());
}

/// A radio's mark, painted: filled when on.
fn radio_mark(ui: &Ui, rect: egui::Rect, on: bool) {
    let painter = ui.painter();
    if on {
        painter.circle_filled(rect.center(), 8.0, theme::ink());
        painter.circle_filled(rect.center(), 3.0, theme::raised());
    } else {
        painter.circle(rect.center(), 7.5, theme::canvas(), Stroke::new(1.0, theme::edge()));
    }
}

/// A card that is one of several choices: a radio, words, and whatever it
/// holds when chosen. The chosen one has the orange edge. True when its
/// radio was pressed.
fn choice_card(ui: &mut Ui, selected: bool, enabled: bool, title: &str, detail: &str, inner: impl FnOnce(&mut Ui)) -> bool {
    let edge = if selected { theme::accent() } else { theme::hairline_colour() };
    let mut clicked = false;
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, edge))
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            if ui.add(ultima_egui::Radio::new(selected, title).enabled(enabled)).clicked() {
                clicked = true;
            }
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.add(egui::Label::new(muted(detail)).wrap());
            });
            if selected {
                ui.add_space(theme::space::SM);
                inner(ui);
            }
        });
    clicked
}

/// One side of a comparison: this Mac, or LEFA.
#[derive(Debug, Clone, Copy)]
pub struct Side<'a> {
    pub icon: char,
    /// `On this Mac`, `On LEFA`.
    pub caption: &'a str,
    /// `Revision 16`, `v5`.
    pub title: &'a str,
    /// `just saved · 2,333 parts`.
    pub meta: &'a str,
}

fn side_card(ui: &mut Ui, side: &Side<'_>, width: f32) {
    egui::Frame::NONE
        .fill(theme::slot())
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::symmetric(14, 12))
        .show(ui, |ui| {
            ui.set_width(width - 28.0);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XXS;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::SM;
                    glyph(ui, side.icon, theme::metric::ICON_SM, theme::ink_muted());
                    ui.label(muted(side.caption));
                });
                ui.label(strong(side.title));
                ui.add(egui::Label::new(muted(side.meta)).truncate());
            });
        });
}

/// Two sides, and an arrow between them when the one goes to the other.
fn sides(ui: &mut Ui, here: &Side<'_>, there: &Side<'_>, arrow: bool) {
    ui.horizontal(|ui| {
        let gap = if arrow { 36.0 } else { theme::space::MD };
        ui.spacing_mut().item_spacing.x = if arrow { 0.0 } else { gap };
        let width = (ui.available_width() - gap) / 2.0;
        side_card(ui, here, width);
        if arrow {
            ui.allocate_ui(vec2(gap, 40.0), |ui| {
                ui.centered_and_justified(|ui| {
                    glyph(ui, lucide::ARROW_RIGHT, theme::metric::ICON_SM, theme::ink_muted());
                });
            });
        }
        side_card(ui, there, width);
    });
}

/// `2,317 → 2,333`, the arrow drawn.
fn from_to(ui: &mut Ui, from: &str, to: &str) {
    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        ui.label(muted(to));
        glyph(ui, lucide::ARROW_RIGHT, theme::metric::ICON_SM, theme::ink_muted());
        ui.label(muted(from));
    });
}

/// A segmented choice.
fn segmented<T: PartialEq + Clone>(ui: &mut Ui, value: &mut T, options: Vec<(T, &str)>) -> bool {
    ui.add(ultima_egui::SegmentedControl::new(value, options).size(ultima_egui::Size::Sm)).changed()
}

// ---------------------------------------------------------------------------
// Link to LEFA (LF-06, LF-06b)
// ---------------------------------------------------------------------------

/// A project of the account's, as the Link dialog lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct LinkChoice {
    pub id: String,
    pub title: String,
    /// `Online only · v4 public · v5 private · updated yesterday`.
    pub meta: String,
    /// Photos and no model (imported from Instagram).
    pub photo: bool,
}

/// Which way the document is linked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LinkMode {
    #[default]
    New,
    Existing,
}

/// What the Link dialog's fields hold.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct LinkDraft {
    pub mode: LinkMode,
    /// The new project's title.
    pub title: String,
    /// The existing project picked, by id.
    pub picked: Option<String>,
}

/// What the Link dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct LinkView<'a> {
    pub name: &'a str,
    /// `2,317 parts · 761 steps · on this Mac`.
    pub summary: &'a str,
    /// The projects that can take this model; ones linked to another file
    /// are left out and said in `count`.
    pub choices: &'a [LinkChoice],
    /// Still listing them.
    pub listing: bool,
    /// `Projects you can edit · 3 of 4 · Clockwork Dragon is already linked
    /// to another file`.
    pub count: &'a str,
    /// The model has never been saved: Save As comes first.
    pub unsaved: bool,
    /// Creating, linking or saving.
    pub busy: bool,
    pub error: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkAction {
    Cancel,
    Confirm,
}

/// Link to LEFA (LF-06): a new project, or one of the account's.
pub fn link_dialog(ctx: &egui::Context, view: &LinkView<'_>, draft: &mut LinkDraft) -> Option<LinkAction> {
    let action = std::cell::Cell::new(None);
    let cell = std::cell::RefCell::new(std::mem::take(draft));
    let under = tf("{name} · {summary}", &[("name", &view.name), ("summary", &view.summary)]);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.link",
            width: 640.0,
            icon: None,
            title: t("Link to LEFA"),
            under: Some(&under),
            note: Some(t("Linking doesn't publish anything.")),
            close: true,
        },
        |ui| {
            let mut guard = cell.borrow_mut();
            let draft = &mut *guard;
            dialogs::section(ui, true, None, |ui| {
                let new_detail = tf(
                    "Uploads {name} as a new private draft. Only you can see it until you publish.",
                    &[("name", &view.name)],
                );
                let mode = draft.mode;
                if choice_card(ui, mode == LinkMode::New, !view.busy, t("Create a new project"), &new_detail, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = theme::space::SM;
                            ui.label(muted(t("Project title")));
                            let field = ui.add(
                                ultima_egui::TextInput::new(&mut draft.title)
                                    .hint(view.name)
                                    .enabled(!view.busy)
                                    .width(ui.available_width())
                                    .id_salt("litor.lefa.link.title"),
                            );
                            crate::ui::name(&field, t("Project title"));
                        });
                    });
                }) {
                    draft.mode = LinkMode::New;
                }
                let existing_detail =
                    tf("{name} becomes the next private revision of the project you pick.", &[("name", &view.name)]);
                let mut picked = draft.picked.clone();
                if choice_card(ui, mode == LinkMode::Existing, !view.busy, t("Link an existing project"), &existing_detail, |ui| {
                    ui.horizontal(|ui| {
                        ui.add_space(24.0);
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = theme::space::MD;
                            if view.choices.is_empty() {
                                if view.listing {
                                    ui.horizontal(|ui| {
                                        ui.add(ultima_egui::Spinner::new());
                                        ui.label(muted(t("Listing your projects…")));
                                    });
                                } else {
                                    ui.label(muted(t("No projects on LEFA can take this model.")));
                                }
                            }
                            let rows = |ui: &mut Ui| {
                                ui.spacing_mut().item_spacing.y = theme::space::MD;
                                for choice in view.choices {
                                    let on = picked.as_deref() == Some(choice.id.as_str());
                                    let row = ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                                        let (dot_rect, _) = ui.allocate_exact_size(vec2(16.0, 16.0), Sense::hover());
                                        radio_mark(ui, dot_rect, on);
                                        tile(ui, if choice.photo { lucide::IMAGE } else { lucide::BOX }, vec2(56.0, 40.0));
                                        ui.vertical(|ui| {
                                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                            ui.label(body(&choice.title));
                                            ui.horizontal(|ui| {
                                                ui.spacing_mut().item_spacing.x = theme::space::SM;
                                                glyph(ui, if choice.photo { lucide::IMAGE } else { lucide::CLOUD }, theme::metric::ICON_SM, theme::ink_muted());
                                                ui.label(muted(&choice.meta));
                                            });
                                        });
                                    });
                                    // The whole row is the one control: a radio named for the project.
                                    let sense = if view.busy { Sense::hover() } else { Sense::click() };
                                    let pick = ui.interact(row.response.rect, ui.make_persistent_id(("litor.lefa.pick", &choice.id)), sense);
                                    pick.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, !view.busy, on, &choice.title));
                                    if pick.clicked() {
                                        picked = Some(choice.id.clone());
                                    }
                                }
                            };
                            // A long list scrolls; a short one is just there.
                            if view.choices.len() > 5 {
                                egui::ScrollArea::vertical().id_salt("litor.lefa.link.list").max_height(260.0).show(ui, rows);
                            } else {
                                ui.vertical(rows);
                            }
                            if !view.count.is_empty() {
                                ui.label(muted(view.count));
                            }
                            let photo = view.choices.iter().find(|c| picked.as_deref() == Some(c.id.as_str())).is_some_and(|c| c.photo);
                            if photo {
                                note(ui, lucide::IMAGE, t("A photo project: its photos, description and comments stay. This model becomes its first revision."));
                            }
                        });
                    });
                }) {
                    draft.mode = LinkMode::Existing;
                }
                if picked != draft.picked {
                    draft.picked = picked;
                    draft.mode = LinkMode::Existing;
                }
                if view.unsaved {
                    note(ui, lucide::SAVE, t("This model is not saved to a file yet. Litor asks where to save it first; the link is kept in the file."));
                }
                if let Some(error) = view.error {
                    error_line(ui, error);
                }
            });
        },
        |ui| {
            let draft = cell.borrow();
            let ready = match draft.mode {
                LinkMode::New => !draft.title.trim().is_empty(),
                LinkMode::Existing => draft.picked.is_some(),
            };
            let why = match draft.mode {
                LinkMode::New => t("Give the project a title"),
                LinkMode::Existing => t("Pick a project"),
            };
            if primary(ui, t("Link project"), ready && !view.busy, view.busy, why) {
                action.set(Some(LinkAction::Confirm));
            }
            if ghost(ui, t("Cancel")).clicked() {
                action.set(Some(LinkAction::Cancel));
            }
        },
    );
    *draft = cell.into_inner();
    if shown.dismissed && action.get().is_none() {
        action.set(Some(LinkAction::Cancel));
    }
    action.get()
}

/// What the replace check shows (LF-06b).
#[derive(Debug, Clone, Copy)]
pub struct ReplaceView<'a> {
    pub name: &'a str,
    pub project: &'a str,
    /// `Online only · v5 · updated yesterday`.
    pub meta: &'a str,
    pub busy: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceAction {
    Back,
    Replace,
}

/// The project already has a model from another file: what replacing it
/// means, before it happens.
pub fn replace_dialog(ctx: &egui::Context, view: &ReplaceView<'_>) -> Option<ReplaceAction> {
    let action = std::cell::Cell::new(None);
    let title = tf("Replace the model on '{project}'?", &[("project", &view.project)]);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.replace",
            width: 520.0,
            icon: Some((lucide::IMAGE, Tint::Plain)),
            title: &title,
            under: Some(t("Its photos, description and comments stay.")),
            note: None,
            close: false,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                egui::Frame::NONE.fill(theme::slot()).corner_radius(theme::radius::CARD).inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                        tile(ui, lucide::BOX, vec2(56.0, 40.0));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = theme::space::XXS;
                            ui.label(body(view.project));
                            ui.label(muted(view.meta));
                        });
                    });
                });
                note(ui, lucide::ARROW_RIGHT, &tf("{name} becomes its next revision, as a private draft.", &[("name", &view.name)]));
                note(ui, lucide::HISTORY, t("The model it has now stays in the project history."));
                note(ui, lucide::GLOBE, t("Nothing changes for visitors until you publish."));
            });
        },
        |ui| {
            if primary(ui, t("Replace model"), !view.busy, view.busy, t("Linking…")) {
                action.set(Some(ReplaceAction::Replace));
            }
            if ghost(ui, t("Back")).clicked() {
                action.set(Some(ReplaceAction::Back));
            }
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(ReplaceAction::Back));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// Sync changes (LF-07)
// ---------------------------------------------------------------------------

/// What changed since the revision last synced, as far as Litor can tell.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChangesShown {
    /// The same as what was synced.
    Nothing,
    /// Never synced: everything goes up.
    First { parts: usize },
    /// Counted against the copy saved when it was synced.
    Counted { since: u32, changes: crate::app::lefa::sync::Changes },
    /// Only the part count is known: no copy of that revision here.
    PartsOnly { since: u32, then: Option<usize>, now: usize },
}

/// What the Sync dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct SyncView<'a> {
    pub name: &'a str,
    pub here: Side<'a>,
    pub there: Side<'a>,
    pub changes: ChangesShown,
    /// `The public version (v4) won't change.`
    pub public: &'a str,
    /// `Uploads as v6 · only you can see it`.
    pub footer: &'a str,
    /// A sync is already going.
    pub running: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyncAction {
    Cancel,
    Sync,
}

fn count_row(ui: &mut Ui, icon: char, label: &str, value: &str) {
    ui.horizontal(|ui| {
        ui.set_min_height(24.0);
        ui.spacing_mut().item_spacing.x = theme::space::LG;
        glyph(ui, icon, theme::metric::ICON_SM, theme::ink_muted());
        ui.label(body(label));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(strong(value)));
    });
}

fn thousands(n: usize) -> String {
    crate::ui::thousands(n as u64)
}

/// Sync changes (LF-07): this Mac against LEFA, what changed, a note.
pub fn sync_dialog(ctx: &egui::Context, view: &SyncView<'_>, note_text: &mut String) -> Option<SyncAction> {
    let action = std::cell::Cell::new(None);
    let under = tf("{name} to LEFA · uploads a private revision", &[("name", &view.name)]);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.sync",
            width: 520.0,
            icon: Some((lucide::CLOUD_UPLOAD, Tint::Plain)),
            title: t("Sync changes"),
            under: Some(&under),
            note: Some(view.footer),
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::LG;
                sides(ui, &view.here, &view.there, true);
                egui::Frame::NONE
                    .fill(theme::slot())
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(Margin::symmetric(16, 14))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = theme::space::SM;
                        match view.changes {
                            ChangesShown::Nothing => {
                                ui.label(body(t("Nothing has changed since the last sync.")));
                            }
                            ChangesShown::First { parts } => {
                                ui.label(body(t("The first sync uploads the whole model.")));
                                ui.horizontal(|ui| {
                                    ui.label(muted(t("Parts")));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(muted(&thousands(parts))));
                                });
                            }
                            ChangesShown::Counted { since, changes } => {
                                ui.label(body(&tf("Changes since v{n}", &[("n", &since)])));
                                count_row(ui, lucide::PLUS, t("Parts added"), &format!("+{}", thousands(changes.added)));
                                count_row(ui, lucide::MINUS, t("Parts removed"), &format!("-{}", thousands(changes.removed)));
                                count_row(ui, lucide::PENCIL, t("Parts modified"), &thousands(changes.modified));
                                if changes.poses {
                                    count_row(ui, lucide::PERSON_STANDING, t("Poses"), t("changed"));
                                }
                                theme::hairline(ui);
                                ui.horizontal(|ui| {
                                    ui.label(muted(t("Parts")));
                                    from_to(ui, &thousands(changes.parts_then), &thousands(changes.parts_now));
                                });
                            }
                            ChangesShown::PartsOnly { since, then, now } => {
                                ui.label(body(&tf("Changes since v{n}", &[("n", &since)])));
                                ui.horizontal(|ui| {
                                    ui.label(muted(t("Parts")));
                                    match then {
                                        Some(then) => from_to(ui, &thousands(then), &thousands(now)),
                                        None => {
                                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(muted(&thousands(now))));
                                        }
                                    }
                                });
                                ui.add(
                                    egui::Label::new(muted(&tf(
                                        "Litor has no copy of v{n} on this Mac to compare part by part.",
                                        &[("n", &since)],
                                    )))
                                    .wrap(),
                                );
                            }
                        }
                    });
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::SM;
                    ui.label(muted(t("Revision note")));
                    let field = ui.add(
                        ultima_egui::TextArea::new(note_text)
                            .hint(t("What changed, in a few words"))
                            .rows(2)
                            .width(ui.available_width()),
                    );
                    crate::ui::name(&field, t("Revision note"));
                });
                note(ui, lucide::GLOBE, view.public);
                if view.running {
                    note(ui, lucide::LOADER_CIRCLE, t("A sync is already on its way. This one can go once it is done."));
                }
            });
        },
        |ui| {
            let nothing = view.changes == ChangesShown::Nothing;
            let why = if view.running { t("A sync is already on its way") } else { t("Nothing to sync") };
            if primary(ui, t("Sync revision"), !nothing && !view.running, false, why) {
                action.set(Some(SyncAction::Sync));
            }
            if ghost(ui, t("Cancel")).clicked() {
                action.set(Some(SyncAction::Cancel));
            }
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(SyncAction::Cancel));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// the conflict (LF-14)
// ---------------------------------------------------------------------------

/// What can be done about two copies that both changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ConflictChoice {
    /// LEFA's revision saved beside this one; nothing else changes.
    #[default]
    KeepBoth,
    /// This copy backed up, then LEFA's written over it.
    UseLefa,
    /// This copy uploaded over LEFA's, as a newer revision.
    UploadLocal,
}

/// What the conflict dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct ConflictView<'a> {
    pub name: &'a str,
    pub here: Side<'a>,
    pub there: Side<'a>,
    /// The revision both started from.
    pub base: Option<u32>,
    /// LEFA's newer revision.
    pub latest: u32,
    /// What this copy is called: `Revision 16`, `This Mac's copy`.
    pub local: &'a str,
    /// The revision the upload would become.
    pub next: u32,
    /// The public version, when there is one.
    pub public: Option<u32>,
    /// Only LEFA changed: nothing here to upload (Update available).
    pub update_only: bool,
    pub busy: bool,
    pub error: Option<&'a str>,
    /// Keep both is done: where LEFA's copy went.
    pub kept: Option<&'a str>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConflictAction {
    /// Decide later: close, and the status bar keeps saying Conflict.
    Later,
    Compare,
    Go,
    /// Open the copy Keep both saved.
    OpenCopy,
}

/// Both copies changed (LF-14): never merged; the builder picks.
pub fn conflict_dialog(ctx: &egui::Context, view: &ConflictView<'_>, choice: &mut ConflictChoice) -> Option<ConflictAction> {
    let action = std::cell::Cell::new(None);
    let picked = std::cell::Cell::new(*choice);
    let (title, under) = if view.update_only {
        (
            t("LEFA has a newer revision"),
            tf("v{n} of {name} is on LEFA. This Mac has v{base}. Nothing changes until you choose.", &[
                ("n", &view.latest),
                ("name", &view.name),
                ("base", &view.base.map_or_else(|| "-".to_owned(), |b| b.to_string())),
            ]),
        )
    } else {
        (
            t("Both copies changed"),
            match view.base {
                Some(base) => tf("{name} changed on this Mac and on LEFA since v{base}. Litor never merges them on its own.", &[
                    ("name", &view.name),
                    ("base", &base),
                ]),
                None => tf("{name} changed on this Mac, and LEFA already has v{n}. Litor never merges them on its own.", &[
                    ("name", &view.name),
                    ("n", &view.latest),
                ]),
            },
        )
    };
    let footer = match view.public {
        Some(p) => tf("Nothing merges automatically. The public version (v{n}) doesn't change.", &[("n", &p)]),
        None => t("Nothing merges automatically, and nothing is public.").to_owned(),
    };
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.conflict",
            width: 600.0,
            icon: Some((lucide::TRIANGLE_ALERT, if view.update_only { Tint::Plain } else { Tint::Warn })),
            title,
            under: Some(&under),
            note: Some(&footer),
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::LG;
                sides(ui, &view.here, &view.there, false);
                ui.horizontal(|ui| {
                    if let Some(base) = view.base {
                        ui.label(muted(&tf("Both start from v{n}.", &[("n", &base)])));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let compare = secondary_icon(ui, lucide::LAYERS, t("Compare revisions"));
                        if compare.tip(t("Opens the project's versions on LEFA in your browser")).clicked() {
                            action.set(Some(ConflictAction::Compare));
                        }
                    });
                });
                if let Some(kept) = view.kept {
                    egui::Frame::NONE.fill(theme::slot()).corner_radius(theme::radius::CARD).inner_margin(Margin::same(14)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = theme::space::SM;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::MD;
                            glyph(ui, lucide::CIRCLE_CHECK, theme::metric::ICON_SM, theme::ink_muted());
                            ui.label(body(&tf("v{n} is saved beside this model.", &[("n", &view.latest)])));
                        });
                        ui.add(egui::Label::new(muted(kept)).wrap());
                        ui.add(
                            egui::Label::new(muted(&tf(
                                "{local} stays here as it is, still linked. Open the copy to look at it side by side.",
                                &[("local", &view.local)],
                            )))
                            .wrap(),
                        );
                    });
                    return;
                }
                ui.label(muted(t("Choose what happens")));
                let copy_name = tf("{name} (LEFA v{n})", &[("name", &view.name), ("n", &view.latest)]);
                let options = [
                    (
                        ConflictChoice::KeepBoth,
                        t("Keep both"),
                        tf("Save LEFA v{n} as a separate local copy, \"{copy}\". {local} stays here as it is.", &[
                            ("n", &view.latest),
                            ("copy", &copy_name),
                            ("local", &view.local),
                        ]),
                    ),
                    (
                        ConflictChoice::UseLefa,
                        t("Use the LEFA version"),
                        tf("This copy becomes v{n}. What is here now is backed up first, beside it.", &[("n", &view.latest)]),
                    ),
                    (
                        ConflictChoice::UploadLocal,
                        t("Upload local as a new revision"),
                        tf("{local} goes up as v{next}, private. v{n} stays on LEFA.", &[
                            ("local", &view.local),
                            ("next", &view.next),
                            ("n", &view.latest),
                        ]),
                    ),
                ];
                for (which, label, detail) in options {
                    if which == ConflictChoice::UploadLocal && view.update_only {
                        continue;
                    }
                    if choice_card(ui, picked.get() == which, !view.busy, label, &detail, |_| {}) {
                        picked.set(which);
                    }
                }
                if let Some(error) = view.error {
                    error_line(ui, error);
                }
            });
        },
        |ui| {
            if view.kept.is_some() {
                if primary(ui, t("Open copy"), true, false, "") {
                    action.set(Some(ConflictAction::OpenCopy));
                }
                if ghost(ui, t("Close")).clicked() {
                    action.set(Some(ConflictAction::Later));
                }
                return;
            }
            let label = match picked.get() {
                ConflictChoice::KeepBoth => t("Keep both"),
                ConflictChoice::UseLefa => t("Use the LEFA version"),
                ConflictChoice::UploadLocal => t("Upload as new revision"),
            };
            if primary(ui, label, !view.busy, view.busy, t("Working…")) {
                action.set(Some(ConflictAction::Go));
            }
            if ghost(ui, t("Decide later")).clicked() {
                action.set(Some(ConflictAction::Later));
            }
        },
    );
    *choice = picked.get();
    if shown.dismissed && action.get().is_none() {
        action.set(Some(ConflictAction::Later));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// Publish (LF-09, LF-10)
// ---------------------------------------------------------------------------

/// Who sees what is published.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Visibility {
    #[default]
    Public,
    Private,
}

/// Which revision becomes the public one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pick {
    /// A revision on LEFA: the latest synced, or one chosen in History.
    Revision(u32),
    /// Sync what is here first, then publish that.
    SyncFirst,
}

/// What the Publish dialog's fields hold.
#[derive(Debug, Clone, PartialEq)]
pub struct PublishDraft {
    pub pick: Pick,
    pub title: String,
    pub note: String,
    pub visibility: Visibility,
    pub photos: bool,
    pub manual: bool,
}

/// What the Publish dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct PublishView<'a> {
    pub name: &'a str,
    /// `v5 · 2,317 parts · 761 steps`.
    pub header: &'a str,
    /// `Synced · private · yesterday`.
    pub header_meta: &'a str,
    /// The version everyone sees now.
    pub public: Option<u32>,
    /// A revision on LEFA to offer: number, and `latest synced` /
    /// `chosen in History`, and the line under it.
    pub offer: Option<(u32, &'a str, &'a str)>,
    /// Changes only here: `Sync Revision 16 first`, and the line under it.
    pub sync_first: Option<(&'a str, &'a str)>,
    /// Photos the model has: `2 shots`.
    pub shots: usize,
    /// An instructions document exists.
    pub manual: Option<&'a str>,
    /// Publishing, or syncing first.
    pub busy: bool,
    /// LEFA is still converting the revision.
    pub converting: bool,
    pub error: Option<&'a str>,
    /// What publishing does to the feedback pins, when LEFA can say.
    pub pins: Option<&'a PinsShown>,
}

/// The Publish dialog's feedback pin summary.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PinsShown {
    /// "Feedback pins on v4: 2 carry over, 1 loses its part."
    pub summary: String,
    /// One per pin that needs a look: "#3 Loose axle — the part is gone".
    pub lines: Vec<String>,
    /// Still asking LEFA.
    pub busy: bool,
    /// Some pin loses its part.
    pub warn: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishAction {
    Cancel,
    Publish,
    /// More settings in LEFA Studio.
    Studio,
}

fn check_row(ui: &mut Ui, on: &mut bool, enabled: bool, label: &str, aside: Option<(Option<char>, &str)>) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        changed = ui.add(ultima_egui::Checkbox::new(on, label).enabled(enabled)).changed();
        if let Some((icon, text)) = aside {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            if let Some(icon) = icon {
                glyph(ui, icon, theme::metric::ICON_SM, theme::ink_muted());
            }
            ui.label(muted(text));
        }
    });
    changed
}

/// Publish to LEFA (LF-09): which revision, the title and note, who sees it,
/// what goes with it.
pub fn publish_dialog(ctx: &egui::Context, view: &PublishView<'_>, draft: &mut PublishDraft) -> Option<PublishAction> {
    let action = std::cell::Cell::new(None);
    let under = match view.public {
        Some(p) => tf("Choose the version everyone sees on {name}. Right now that is v{n}.", &[("name", &view.name), ("n", &p)]),
        None => tf("Choose the version everyone sees on {name}. Nothing is public yet.", &[("name", &view.name)]),
    };
    let target = match draft.pick {
        Pick::Revision(n) => format!("v{n}"),
        Pick::SyncFirst => view.sync_first.map_or_else(String::new, |_| t("the new revision").to_owned()),
    };
    let cell = std::cell::RefCell::new(draft.clone());
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.publish",
            width: 860.0,
            icon: Some((lucide::GLOBE, Tint::Plain)),
            title: t("Publish to LEFA"),
            under: Some(&under),
            note: None,
            close: true,
        },
        |ui| {
            let mut guard = cell.borrow_mut();
            let draft = &mut *guard;
            theme::hairline(ui);
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                let half = ui.available_width() / 2.0;
                // Left: the model, the revision, the words.
                ui.allocate_ui_with_layout(vec2(half, 0.0), Layout::top_down(Align::Min), |ui| {
                    dialogs::section(ui, false, None, |ui| {
                        ui.spacing_mut().item_spacing.y = theme::space::MD;
                        egui::Frame::NONE.fill(theme::slot()).corner_radius(theme::radius::CARD).inner_margin(Margin::same(10)).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = theme::space::LG;
                                tile(ui, lucide::BOX, vec2(72.0, 48.0));
                                ui.vertical(|ui| {
                                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                                    ui.label(strong(&format!("{} · {}", view.name, view.header)));
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                                        glyph(ui, lucide::CLOUD, theme::metric::ICON_SM, theme::ink_muted());
                                        ui.label(muted(view.header_meta));
                                    });
                                });
                            });
                        });
                        ui.label(muted(t("Revision to make public")));
                        if let Some((n, what, line)) = view.offer {
                            let label = format!("v{n} · {what}");
                            if ui.add(ultima_egui::Radio::new(draft.pick == Pick::Revision(n), label).enabled(!view.busy)).clicked() {
                                draft.pick = Pick::Revision(n);
                            }
                            if !line.is_empty() {
                                ui.horizontal(|ui| {
                                    ui.add_space(26.0);
                                    ui.add(egui::Label::new(muted(line)).wrap());
                                });
                            }
                        }
                        if let Some((label, line)) = view.sync_first {
                            if ui.add(ultima_egui::Radio::new(draft.pick == Pick::SyncFirst, label).enabled(!view.busy)).clicked() {
                                draft.pick = Pick::SyncFirst;
                            }
                            ui.horizontal(|ui| {
                                ui.add_space(26.0);
                                ui.add(egui::Label::new(muted(line)).wrap());
                            });
                        }
                        ui.add_space(theme::space::XS);
                        ui.label(muted(t("Project title")));
                        let field = ui.add(
                            ultima_egui::TextInput::new(&mut draft.title)
                                .enabled(!view.busy)
                                .width(ui.available_width())
                                .id_salt("litor.lefa.publish.title"),
                        );
                        crate::ui::name(&field, t("Project title"));
                        ui.label(muted(t("Version note")));
                        let area = ui.add(
                            ultima_egui::TextArea::new(&mut draft.note)
                                .hint(t("What is new in this version"))
                                .rows(2)
                                .enabled(!view.busy)
                                .width(ui.available_width()),
                        );
                        crate::ui::name(&area, t("Version note"));
                        if let Some(pins) = view.pins {
                            pins_summary(ui, pins);
                        }
                        if let Some(p) = view.public {
                            note(ui, lucide::HISTORY, &tf("v{n} stays in the history and can be made public again later.", &[("n", &p)]));
                        }
                    });
                });
                // Right: who sees it, and what goes with it.
                let (rect, _) = ui.allocate_exact_size(vec2(1.0, ui.min_rect().height().max(360.0)), Sense::hover());
                ui.painter().vline(rect.center().x, rect.y_range(), Stroke::new(1.0, theme::hairline_colour()));
                ui.allocate_ui_with_layout(vec2(ui.available_width(), 0.0), Layout::top_down(Align::Min), |ui| {
                    dialogs::section(ui, false, None, |ui| {
                        ui.spacing_mut().item_spacing.y = theme::space::SM;
                        ui.label(muted(t("Visibility")));
                        let vis = [
                            (Visibility::Public, t("Public"), tf("Anyone can see {v} on LEFA.", &[("v", &target)])),
                            (Visibility::Private, t("Private draft"), t("Only you can see the project.").to_owned()),
                        ];
                        for (which, label, line) in vis {
                            if ui.add(ultima_egui::Radio::new(draft.visibility == which, label).enabled(!view.busy)).clicked() {
                                draft.visibility = which;
                            }
                            ui.horizontal(|ui| {
                                ui.add_space(26.0);
                                ui.add(egui::Label::new(muted(&line)).wrap());
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::MD;
                            ui.add(ultima_egui::Radio::new(false, t("Unlisted")).enabled(false)).disabled_tip(t("Not available yet"));
                            egui::Frame::NONE.fill(theme::slot()).corner_radius(theme::radius::ITEM).inner_margin(Margin::symmetric(8, 3)).show(ui, |ui| {
                                ui.label(muted(t("Not available yet")));
                            });
                        });
                        ui.horizontal(|ui| {
                            ui.add_space(26.0);
                            ui.label(muted(t("Anyone with the link.")));
                        });
                        ui.add_space(theme::space::MD);
                        ui.label(muted(t("Include")));
                        let mut always = true;
                        check_row(ui, &mut always, false, t("3D model"), Some((Some(lucide::LOCK), t("always included"))));
                        let mut parts = true;
                        check_row(ui, &mut parts, false, t("Parts list"), Some((None, t("part of the model package"))));
                        let shots = tf("{n} in this model", &[("n", &view.shots)]);
                        if view.shots > 0 {
                            check_row(ui, &mut draft.photos, !view.busy, t("Photos"), Some((None, &shots)));
                        } else {
                            let mut none = false;
                            check_row(ui, &mut none, false, t("Photos"), Some((None, t("none taken yet"))));
                        }
                        match view.manual {
                            Some(what) => {
                                check_row(ui, &mut draft.manual, !view.busy, t("Instructions PDF"), Some((None, what)));
                            }
                            None => {
                                let mut none = false;
                                check_row(ui, &mut none, false, t("Instructions PDF"), Some((None, t("no instructions yet"))));
                            }
                        }
                        if draft.photos || draft.manual {
                            note(ui, lucide::INFO, t("Photos and instructions are sent once the version is published."));
                        }
                    });
                });
            });
            if view.converting || view.error.is_some() {
                dialogs::section(ui, true, None, |ui| {
                    if view.converting {
                        ui.horizontal(|ui| {
                            ui.add(ultima_egui::Spinner::new());
                            ui.label(muted(t("Converting on LEFA… it is published as soon as it is ready.")));
                        });
                    }
                    if let Some(error) = view.error {
                        error_line(ui, error);
                    }
                });
            }
        },
        |ui| {
            let draft = cell.borrow();
            let label = if view.converting { t("Converting on LEFA…") } else { t("Publish to LEFA") };
            if primary(ui, label, !view.busy && !draft.title.trim().is_empty(), view.busy, t("Give the project a title")) {
                action.set(Some(PublishAction::Publish));
            }
            if ghost(ui, t("Cancel")).clicked() {
                action.set(Some(PublishAction::Cancel));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let studio = ui.add(
                    ultima_egui::Button::new(t("More settings in LEFA Studio"))
                        .ghost()
                        .size(ultima_egui::Size::Sm)
                        .trailing_icon(lucide::ARROW_UP_RIGHT),
                );
                if studio.tip(t("Opens the project in LEFA Studio in your browser")).clicked() {
                    action.set(Some(PublishAction::Studio));
                }
            });
        },
    );
    *draft = cell.into_inner();
    if shown.dismissed && action.get().is_none() {
        action.set(Some(PublishAction::Cancel));
    }
    action.get()
}

/// What Publish does to the feedback pins: a line, and the pins that need
/// a look under it.
fn pins_summary(ui: &mut Ui, pins: &PinsShown) {
    if pins.busy {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            ui.add(ultima_egui::Spinner::new());
            ui.label(muted(t("Checking what happens to feedback pins…")));
        });
        return;
    }
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        let ink = if pins.warn { theme::warn() } else { theme::ink_muted() };
        glyph(ui, lucide::MESSAGE_SQUARE, theme::metric::ICON_SM, ink);
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            ui.add(egui::Label::new(muted(&pins.summary)).wrap());
            for line in &pins.lines {
                ui.add(egui::Label::new(muted(line)).wrap());
            }
        });
    });
}

/// What the published dialog shows (LF-10).
#[derive(Debug, Clone, Copy)]
pub struct PublishedView<'a> {
    pub name: &'a str,
    pub version: u32,
    pub public: bool,
    /// `Public · 2,317 parts · 761 steps · just now`.
    pub meta: &'a str,
    /// The version that was public before, when there was one.
    pub previous: Option<u32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PublishedAction {
    Close,
    View,
    Copy,
}

/// Your creation is live (LF-10).
pub fn published_dialog(ctx: &egui::Context, view: &PublishedView<'_>) -> Option<PublishedAction> {
    let action = std::cell::Cell::new(None);
    let (title, under) = if view.public {
        (t("Your creation is live."), tf("Everyone on LEFA now sees v{n}.", &[("n", &view.version)]))
    } else {
        (t("Version set, privately."), tf("v{n} is the project's version now. Only you can see it.", &[("n", &view.version)]))
    };
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame { id: "litor.lefa.published", width: 520.0, icon: Some((lucide::CHECK, Tint::Plain)), title, under: Some(&under), note: None, close: true },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::LG;
                tile(ui, lucide::BOX, vec2(ui.available_width(), 160.0));
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = theme::space::XXS;
                        ui.label(strong(&format!("{} · v{}", view.name, view.version)));
                        ui.label(muted(view.meta));
                    });
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        let open = ui.add(
                            ultima_egui::Button::new(t("View on LEFA")).secondary().size(ultima_egui::Size::Sm).trailing_icon(lucide::ARROW_UP_RIGHT),
                        );
                        if open.clicked() {
                            action.set(Some(PublishedAction::View));
                        }
                    });
                });
                if let Some(p) = view.previous.filter(|p| *p != view.version) {
                    note(ui, lucide::INFO, &tf("v{n} stays in the history. Revisions can make it public again.", &[("n", &p)]));
                }
            });
        },
        |ui| {
            if primary(ui, t("Continue editing"), true, false, "") {
                action.set(Some(PublishedAction::Close));
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                let copy = ui.add(ultima_egui::Button::new(t("Copy project link")).ghost().size(ultima_egui::Size::Sm).leading_icon(lucide::LINK));
                if copy.clicked() {
                    action.set(Some(PublishedAction::Copy));
                }
            });
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(PublishedAction::Close));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// Project connection (LF-15)
// ---------------------------------------------------------------------------

/// What the Project connection dialog shows.
#[derive(Debug, Clone, Copy)]
pub struct ConnectionView<'a> {
    pub name: &'a str,
    pub project: &'a str,
    /// `by @creator on LEFA`.
    pub owner: &'a str,
    pub public: Option<u32>,
    /// `v5 · yesterday`, and the line under it.
    pub synced: Option<(&'a str, &'a str)>,
    pub policy: SyncPolicy,
    /// Preferences already sync every linked model after a save.
    pub everywhere: bool,
    /// Asking whether to unlink.
    pub confirm_unlink: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectionAction {
    Done,
    Open,
    Policy(SyncPolicy),
    AskUnlink,
    Unlink,
    KeepLinked,
}

fn setting_row(ui: &mut Ui, label: &str, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        ui.set_min_height(36.0);
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.allocate_ui_with_layout(vec2(132.0, 20.0), Layout::left_to_right(Align::Center), |ui| {
            ui.set_min_width(132.0);
            ui.label(muted(label));
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            add(ui);
        });
    });
}

/// Project connection (LF-15): which project, its versions, how it syncs,
/// and unlinking.
pub fn connection_dialog(ctx: &egui::Context, view: &ConnectionView<'_>) -> Option<ConnectionAction> {
    let action = std::cell::Cell::new(None);
    if view.confirm_unlink {
        let title = tf("Unlink {name} from LEFA?", &[("name", &view.name)]);
        let shown = dialogs::modal(
            ctx,
            dialogs::Frame {
                id: "litor.lefa.unlink",
                width: 460.0,
                icon: Some((lucide::UNLINK, Tint::Plain)),
                title: &title,
                under: Some(t("The model stays on this Mac and the project stays on LEFA. Litor stops syncing this file.")),
                note: None,
                close: false,
            },
            |ui| {
                dialogs::section(ui, true, None, |ui| {
                    note(ui, lucide::LINK, t("Link it again any time from Share."));
                });
            },
            |ui| {
                if ui.add(ultima_egui::Button::new(t("Unlink")).primary().size(ultima_egui::Size::Sm)).clicked() {
                    action.set(Some(ConnectionAction::Unlink));
                }
                if ghost(ui, t("Cancel")).clicked() {
                    action.set(Some(ConnectionAction::KeepLinked));
                }
            },
        );
        if shown.dismissed && action.get().is_none() {
            action.set(Some(ConnectionAction::KeepLinked));
        }
        return action.get();
    }
    let under = tf("How {name} on this Mac connects to its project on LEFA.", &[("name", &view.name)]);
    let shown = dialogs::modal(
        ctx,
        dialogs::Frame {
            id: "litor.lefa.connection",
            width: 500.0,
            icon: Some((lucide::LINK, Tint::Plain)),
            title: t("Project connection"),
            under: Some(&under),
            note: None,
            close: true,
        },
        |ui| {
            dialogs::section(ui, true, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::MD;
                setting_row(ui, t("Linked project"), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                        tile(ui, lucide::BOX, vec2(40.0, 30.0));
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(body(view.project));
                            ui.label(muted(view.owner));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            let open = ui.add(ultima_egui::Button::new(t("Open")).ghost().size(ultima_egui::Size::Sm).trailing_icon(lucide::EXTERNAL_LINK));
                            if open.tip(t("Opens the project on LEFA in your browser")).clicked() {
                                action.set(Some(ConnectionAction::Open));
                            }
                        });
                    });
                });
                theme::hairline(ui);
                setting_row(ui, t("Public version"), |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        glyph(ui, lucide::GLOBE, theme::metric::ICON_SM, theme::ink_muted());
                        match view.public {
                            Some(n) => {
                                ui.label(strong(&format!("v{n}")));
                                ui.label(muted(t("· what everyone sees")));
                            }
                            None => {
                                ui.label(muted(t("Not published yet")));
                            }
                        }
                    });
                });
                theme::hairline(ui);
                setting_row(ui, t("Last synced"), |ui| match view.synced {
                    Some((when, line)) => {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = theme::space::SM;
                            glyph(ui, lucide::LOCK, theme::metric::ICON_SM, theme::ink_muted());
                            ui.label(strong(when));
                            ui.label(muted(t("· private")));
                        });
                        ui.add(egui::Label::new(muted(line)).wrap());
                    }
                    None => {
                        ui.label(muted(t("Not synced yet")));
                    }
                });
                theme::hairline(ui);
                setting_row(ui, t("Sync policy"), |ui| {
                    let mut policy = view.policy;
                    if segmented(ui, &mut policy, vec![(SyncPolicy::Manual, t("Manual")), (SyncPolicy::AfterSave, t("Automatic after save"))]) {
                        action.set(Some(ConnectionAction::Policy(policy)));
                    }
                    ui.add(egui::Label::new(muted(t("Either way a sync is private. Only Publish changes what others see."))).wrap());
                    if view.everywhere && view.policy == SyncPolicy::Manual {
                        ui.add(egui::Label::new(muted(t("Preferences sync every linked model after a save, this one too."))).wrap());
                    }
                });
                theme::hairline(ui);
                setting_row(ui, t("Unlink"), |ui| {
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if secondary_icon(ui, lucide::UNLINK, t("Unlink from LEFA")).clicked() {
                                action.set(Some(ConnectionAction::AskUnlink));
                            }
                            ui.add_space(theme::space::LG);
                            ui.add(egui::Label::new(muted(t("Keeps both the model here and the project on LEFA."))).wrap());
                        });
                    });
                });
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Done")).primary().size(ultima_egui::Size::Sm)).clicked() {
                action.set(Some(ConnectionAction::Done));
            }
        },
    );
    if shown.dismissed && action.get().is_none() {
        action.set(Some(ConnectionAction::Done));
    }
    action.get()
}

// ---------------------------------------------------------------------------
// LEFA's revisions in History (LF-13)
// ---------------------------------------------------------------------------

/// Which revisions History lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    #[default]
    All,
    Mac,
    Lefa,
}

/// Where a revision stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Badge {
    LocalOnly,
    Synced,
    Published,
    Uploading,
    Failed,
}

impl Badge {
    pub fn words(self) -> &'static str {
        match self {
            Self::LocalOnly => t("Local only"),
            Self::Synced => t("Synced · private"),
            Self::Published => t("Published"),
            Self::Uploading => t("Uploading"),
            Self::Failed => t("Failed"),
        }
    }
}

/// A revision on LEFA, as History lists it.
#[derive(Debug, Clone, PartialEq)]
pub struct RemoteRow {
    pub number: u32,
    pub label: String,
    pub badge: Badge,
    /// `Yesterday`, `Nov 20`.
    pub when: String,
}

/// LEFA's half of History.
#[derive(Debug, Clone, Copy)]
pub struct LefaRevisions<'a> {
    pub source: Source,
    /// Newest first.
    pub rows: &'a [RemoteRow],
    pub selected: Option<u32>,
    pub loading: bool,
    pub error: Option<&'a str>,
    /// Local revisions with a word about LEFA: `(revision, badge)`.
    pub local: &'a [(u64, Badge)],
    /// The local revision that offers Sync: the newest, when it is not
    /// synced.
    pub offer_sync: Option<u64>,
    /// The revision the working copy was synced from.
    pub base: Option<u32>,
}

impl LefaRevisions<'_> {
    pub fn badge_of(&self, revision: u64) -> Option<Badge> {
        self.local.iter().find(|(r, _)| *r == revision).map(|(_, b)| *b)
    }
}

/// What LEFA's half of History asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RemoteAction {
    Select(u32),
    /// The project's versions on LEFA, in the browser.
    Compare(u32),
    /// Download it and open it beside this model.
    Restore(u32),
    /// Publish, preset to it.
    MakePublic(u32),
    Sync,
    Refresh,
}

/// All · On this Mac · On LEFA.
pub fn source_filter(ui: &mut Ui, source: Source) -> Option<Source> {
    let mut value = source;
    segmented(ui, &mut value, vec![(Source::All, t("All")), (Source::Mac, t("On this Mac")), (Source::Lefa, t("On LEFA"))]);
    (value != source).then_some(value)
}

/// A badge: a grey pill, with a dot or an icon where it means something.
pub fn badge(ui: &mut Ui, badge: Badge) {
    egui::Frame::NONE
        .fill(theme::slot())
        .corner_radius(theme::radius::ITEM)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::XS;
                match badge {
                    Badge::Published => dot(ui, theme::ink()),
                    Badge::Failed => dot(ui, theme::bad()),
                    Badge::Uploading => {
                        glyph(ui, lucide::LOADER_CIRCLE, theme::metric::ICON_SM, theme::ink_muted());
                    }
                    Badge::LocalOnly | Badge::Synced => {}
                }
                ui.label(muted(badge.words()));
            });
        });
}

/// The Sync button a local-only revision offers.
pub fn sync_offer(ui: &mut Ui) -> egui::Response {
    secondary_icon(ui, lucide::CLOUD_UPLOAD, t("Sync")).tip(t("Upload it to LEFA as a private revision"))
}

/// LEFA's revisions: a row each, the open one with what can be done.
pub fn remote_rows(ui: &mut Ui, view: &LefaRevisions<'_>) -> Option<RemoteAction> {
    let mut action = None;
    if view.loading && view.rows.is_empty() {
        ui.horizontal(|ui| {
            ui.add(ultima_egui::Spinner::new());
            ui.label(muted(t("Asking LEFA for its revisions…")));
        });
    }
    if let Some(error) = view.error {
        ui.horizontal(|ui| {
            error_line(ui, error);
            if ghost(ui, t("Try again")).clicked() {
                action = Some(RemoteAction::Refresh);
            }
        });
    }
    if !view.loading && view.error.is_none() && view.rows.is_empty() {
        ui.add(egui::Label::new(muted(t("Nothing is on LEFA yet. Sync uploads this model as a private revision."))).wrap());
    }
    for row in view.rows {
        let open = view.selected == Some(row.number);
        if let Some(a) = remote_row(ui, row, open) {
            action = Some(a);
        }
    }
    action
}

fn remote_row(ui: &mut Ui, row: &RemoteRow, open: bool) -> Option<RemoteAction> {
    let mut action = None;
    let fill = if open { theme::group() } else { Color32::TRANSPARENT };
    let hover_bg = ui.painter().add(egui::Shape::Noop);
    let mut head_bottom = 0.0;
    let framed = egui::Frame::NONE.fill(fill).corner_radius(theme::radius::CARD).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = theme::space::SM;
        let row_height = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 0.0);
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            let (rect, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
            ui.painter().circle_filled(rect.center(), 3.5, if open { theme::accent() } else { theme::ink_muted() });
            ui.label(muted(&format!("v{}", row.number)));
            let label = if row.label.trim().is_empty() { t("Untitled revision") } else { row.label.as_str() };
            ui.add(egui::Label::new(RichText::new(label).size(theme::text::BODY).color(theme::ink())).truncate());
        });
        ui.horizontal(|ui| {
            ui.add_space(theme::space::MD + 8.0);
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            badge(ui, row.badge);
            ui.label(muted(&row.when));
        });
        head_bottom = ui.min_rect().bottom();
        ui.spacing_mut().interact_size.y = row_height;
        if open {
            ui.horizontal(|ui| {
                ui.add_space(theme::space::MD + 8.0);
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::MD;
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(theme::space::MD, theme::space::MD);
                        if secondary_icon(ui, lucide::LAYERS, t("Compare")).tip(t("Opens the project's versions on LEFA in your browser")).clicked() {
                            action = Some(RemoteAction::Compare(row.number));
                        }
                        if secondary_icon(ui, lucide::ROTATE_CCW, t("Restore here")).tip(t("Downloads it and opens it beside this model")).clicked() {
                            action = Some(RemoteAction::Restore(row.number));
                        }
                        if row.badge != Badge::Published
                            && row.badge != Badge::Failed
                            && row.badge != Badge::Uploading
                            && secondary_icon(ui, lucide::GLOBE, t("Make public…")).clicked()
                        {
                            action = Some(RemoteAction::MakePublic(row.number));
                        }
                    });
                    note(ui, lucide::INFO, t("Restoring here never changes the public version."));
                });
            });
        }
    });
    let whole = framed.response.rect;
    let head = if open { egui::Rect::from_min_max(whole.min, egui::pos2(whole.right(), head_bottom + 4.0)) } else { whole };
    let response = ui.interact(head, ui.make_persistent_id(("litor.history.lefa", row.number)), Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, true, open, tf("v{n} · {label}", &[("n", &row.number), ("label", &row.label)]))
    });
    if response.hovered() && !open {
        ui.painter().set(hover_bg, egui::epaint::RectShape::filled(whole, theme::radius::CARD, theme::hover()));
    }
    if response.clicked() && action.is_none() {
        action = Some(RemoteAction::Select(row.number));
    }
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_share_icon_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for glyph in [
            lucide::ARROW_RIGHT,
            lucide::ARROW_UP_RIGHT,
            lucide::HISTORY,
            lucide::GLOBE,
            lucide::LAPTOP,
            lucide::CLOUD,
            lucide::PLUS,
            lucide::MINUS,
            lucide::PENCIL,
            lucide::PERSON_STANDING,
            lucide::LAYERS,
            lucide::LOCK,
            lucide::CHECK,
            lucide::LINK,
            lucide::UNLINK,
            lucide::EXTERNAL_LINK,
            lucide::ROTATE_CCW,
            lucide::TRIANGLE_ALERT,
            lucide::IMAGE,
            lucide::BOX,
            lucide::SAVE,
            lucide::CLOUD_UPLOAD,
            lucide::LOADER_CIRCLE,
            lucide::INFO,
            lucide::CIRCLE_CHECK,
        ] {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, glyph)), "U+{:04X} is not in Ultima's icon font", glyph as u32);
        }
    }
}
