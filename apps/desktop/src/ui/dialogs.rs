//! The dialogs that stop the work.
//!
//! An imported model read back before it becomes a project, the parts it
//! could not draw, the report of what happened, and the questions the system
//! has to ask: unsaved changes, a file about to be replaced, a file that
//! changed on disk.
//!
//! Drawn here, decided elsewhere: each function takes what it shows and
//! returns what was pressed. `app/import_flow.rs` works out what that means,
//! which is what lets a test press every button without a window or a GPU.
//!
//! One frame for all of them (the D02 board): radius 16, a header that has an
//! icon tile only when the dialog is about something that needs a look, a
//! footer under a hairline, and one primary button.

use egui::{Align, Color32, CornerRadius, FontId, Layout, Margin, RichText, Sense, Stroke, Ui, vec2};
use serde::{Deserialize, Serialize};
use ultima_egui::icons as lucide;
use ultima_egui::tokens::foundation as fd;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::kit;

/// The D02 dialog radius.
const RADIUS: CornerRadius = CornerRadius::same(fd::RADIUS_XL as u8);
/// Inset of a header, a body section and a footer, across and down.
const PAD_X: i8 = 24;
const PAD_Y: i8 = 20;
/// The header's icon tile.
const TILE: f32 = 32.0;

// ---------------------------------------------------------------------------
// tone
// ---------------------------------------------------------------------------

/// How much a line wants a look. Amber and red only ever come with an icon
/// and words; on their own they would be colour carrying meaning.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tone {
    /// Worth knowing; nothing to do.
    Info,
    /// Went as it should.
    Done,
    /// Needs a look.
    Warn,
    /// Refused or lost.
    Bad,
}

impl Tone {
    pub fn icon(self) -> char {
        match self {
            Self::Info => lucide::INFO,
            Self::Done => lucide::CIRCLE_CHECK,
            Self::Warn => lucide::TRIANGLE_ALERT,
            Self::Bad => lucide::CIRCLE_X,
        }
    }

    fn ink(self) -> Color32 {
        match self {
            Self::Info | Self::Done => theme::ink_muted(),
            Self::Warn => theme::warn(),
            Self::Bad => theme::bad(),
        }
    }

    /// Whether a line in this tone makes an import partial.
    pub fn needs_a_look(self) -> bool {
        matches!(self, Self::Warn | Self::Bad)
    }
}

/// The header tile's tint. Plain unless the dialog is a warning or an error.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tint {
    Plain,
    Warn,
    Bad,
}

impl Tint {
    fn colours(self) -> (Color32, Color32) {
        match self {
            Self::Plain => (theme::slot(), theme::ink()),
            Self::Warn => (theme::warn().gamma_multiply(0.18), theme::warn()),
            Self::Bad => (theme::bad().gamma_multiply(0.18), theme::bad()),
        }
    }
}

// ---------------------------------------------------------------------------
// the frame every dialog shares
// ---------------------------------------------------------------------------

/// What goes around a dialog's body.
pub struct Frame<'a> {
    pub id: &'a str,
    /// The body's width; the dialog adds nothing to it.
    pub width: f32,
    pub icon: Option<(char, Tint)>,
    pub title: &'a str,
    pub under: Option<&'a str>,
    /// Muted words at the left of the footer.
    pub note: Option<&'a str>,
    /// A close mark at the right of the header.
    pub close: bool,
}

/// A dialog's body, and whether it was put away without an answer — Escape,
/// or the close mark.
pub struct Shown<R> {
    pub inner: R,
    pub dismissed: bool,
}

/// Draw a modal dialog: header, `body`, hairline, footer.
///
/// `body` draws its own [`section`]s, so a section with a fill can run the
/// full width. `footer` is laid out right to left: the first button added
/// is the one at the right edge, which is where the primary one goes.
pub fn modal<R>(
    ctx: &egui::Context,
    frame: Frame<'_>,
    body: impl FnOnce(&mut Ui) -> R,
    footer: impl FnOnce(&mut Ui),
) -> Shown<R> {
    let outer = egui::Frame::NONE
        .fill(theme::raised())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(RADIUS)
        .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S700));
    let mut closed = false;
    let response = egui::Modal::new(egui::Id::unique(frame.id))
        .frame(outer)
        .backdrop_color(theme::canvas().gamma_multiply(0.6))
        .show(ctx, |ui| {
            kit::dialog_body(ui);
            ui.set_width(frame.width);
            ui.spacing_mut().item_spacing = vec2(theme::space::MD, 0.0);

            // Header; none when the dialog has no title (a body that is all
            // one message, as signing in through the browser is).
            if !frame.title.is_empty() {
                egui::Frame::NONE.inner_margin(Margin::symmetric(PAD_X, PAD_Y)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_top(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::XL;
                        if let Some((icon, tint)) = frame.icon {
                            icon_tile(ui, icon, tint);
                        }
                        let close_w = if frame.close { 28.0 + theme::space::XL } else { 0.0 };
                        let text_w = (ui.available_width() - close_w).max(120.0);
                        ui.vertical(|ui| {
                            ui.set_width(text_w);
                            ui.spacing_mut().item_spacing.y = theme::space::XS;
                            ui.add(
                                egui::Label::new(
                                    RichText::new(frame.title)
                                        .font(FontId::new(theme::text::TITLE, ultima_egui::family(600)))
                                        .color(theme::ink()),
                                )
                                .wrap(),
                            );
                            if let Some(under) = frame.under {
                                ui.add(egui::Label::new(muted(under)).wrap());
                            }
                        });
                        if frame.close
                            && ui
                                .add(ultima_egui::IconButton::new(lucide::X, t("Close")).size(ultima_egui::Size::Sm))
                                .clicked()
                        {
                            closed = true;
                        }
                    });
                });
            }

            let inner = body(ui);

            // Footer.
            theme::hairline(ui);
            egui::Frame::NONE.inner_margin(Margin::symmetric(PAD_X, 16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal(|ui| {
                    ui.set_min_height(theme::metric::BUTTON);
                    if let Some(note) = frame.note {
                        ui.label(muted(note));
                    }
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::MD;
                        footer(ui);
                    });
                });
            });
            inner
        });
    // Escape puts the top dialog away, unless a list inside it is open —
    // then Escape is the list's.
    if response.is_top_modal
        && !response.any_popup_open
        && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
    {
        closed = true;
    }
    Shown { inner: response.inner, dismissed: closed }
}

/// A band of a dialog's body: the dialog's inset, optionally a hairline
/// above it and a fill behind it.
pub fn section<R>(ui: &mut Ui, rule_above: bool, fill: Option<Color32>, add: impl FnOnce(&mut Ui) -> R) -> R {
    if rule_above {
        theme::hairline(ui);
    }
    egui::Frame::NONE
        .fill(fill.unwrap_or(Color32::TRANSPARENT))
        .inner_margin(Margin::symmetric(PAD_X, PAD_Y))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(theme::space::MD, theme::space::MD);
            add(ui)
        })
        .inner
}

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

fn body_text(text: &str) -> RichText {
    RichText::new(text).size(theme::text::BODY).color(theme::ink())
}

fn icon_tile(ui: &mut Ui, icon: char, tint: Tint) {
    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(TILE), Sense::hover());
    let (fill, ink) = tint.colours();
    ui.painter().rect_filled(rect, theme::radius::CARD, fill);
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(theme::metric::ICON), ink);
}

/// An icon at the start of a line, the height of the line's first row.
fn lead_icon(ui: &mut Ui, icon: char, ink: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON, 20.0), Sense::hover());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(theme::metric::ICON_SM), ink);
}

/// A line with an icon: a title in ink and, under it, a detail in muted.
fn note_row(ui: &mut Ui, tone: Tone, title: &str, detail: Option<&str>) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::LG;
        lead_icon(ui, tone.icon(), tone.ink());
        ui.vertical(|ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            ui.add(egui::Label::new(body_text(title)).wrap());
            if let Some(detail) = detail {
                ui.add(egui::Label::new(muted(detail)).wrap());
            }
        });
    });
}

/// A one-line note: icon and muted words.
fn small_note(ui: &mut Ui, icon: char, ink: Color32, text: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        lead_icon(ui, icon, ink);
        ui.add(egui::Label::new(muted(text)).wrap());
    });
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
// import preview (U01, D01 import result)
// ---------------------------------------------------------------------------

/// Something Litor noticed while reading a model file.
#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub tone: Tone,
    pub title: String,
    pub detail: String,
}

/// The import dialog, for one file.
pub struct ImportView<'a> {
    /// The file's name: `voltron-21311.mpd`.
    pub file: &'a str,
    pub outcome: Outcome<'a>,
}

/// What reading the file came to.
pub enum Outcome<'a> {
    Read(ReadView<'a>),
    /// Nothing came out of it: why, and what to try.
    Failed { reason: &'a str, detail: &'a str },
}

/// A file that was read, valid or partial.
pub struct ReadView<'a> {
    /// Part references in the file, placed or not.
    pub parts: usize,
    pub submodels: usize,
    pub steps: usize,
    pub notes: &'a [Note],
    /// A picture of the model, when one could be rendered.
    pub thumbnail: Option<egui::TextureId>,
    /// The file's extension without the dot, for the tile and the "not
    /// changed" line.
    pub kind: &'a str,
    /// Where the project will be written, as the builder reads it.
    pub target: &'a str,
    /// Whether something is already at `target`.
    pub target_exists: bool,
    /// Whether there are parts to resolve.
    pub can_resolve: bool,
}

impl ReadView<'_> {
    /// Partial: read, but with something that needs a look.
    pub fn partial(&self) -> bool {
        self.notes.iter().any(|n| n.tone.needs_a_look())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ImportAction {
    Cancel,
    Open,
    ChangeTarget,
    Resolve,
    SeeReport,
    ChooseAnother,
    CopyDetails,
}

/// U01: the import, read back before it becomes a project.
pub fn import_preview(ctx: &egui::Context, view: &ImportView<'_>) -> Option<ImportAction> {
    let mut action = None;
    // Asked from the body; the footer writes `action`.
    let mut asked = None;
    let title;
    let (frame, read) = match &view.outcome {
        Outcome::Read(read) => {
            title = tf("Import {file}", &[("file", &view.file)]);
            let icon = read.partial().then_some((lucide::TRIANGLE_ALERT, Tint::Warn));
            (
                Frame {
                    id: "litor.import.preview",
                    width: 720.0,
                    icon,
                    title: &title,
                    under: Some(t("Check what Litor read before it becomes a project")),
                    note: Some(t("Nothing is saved until you open it")),
                    close: true,
                },
                Some(read),
            )
        }
        Outcome::Failed { .. } => {
            title = tf("Could not read {file}", &[("file", &view.file)]);
            (
                Frame {
                    id: "litor.import.preview",
                    width: 480.0,
                    icon: Some((lucide::CIRCLE_X, Tint::Bad)),
                    title: &title,
                    under: Some(t("Nothing was imported and the file was not changed.")),
                    note: None,
                    close: true,
                },
                None,
            )
        }
    };

    let shown = modal(
        ctx,
        frame,
        |ui| match &view.outcome {
            Outcome::Read(read) => read_body(ui, view.file, read, &mut asked),
            Outcome::Failed { reason, detail } => {
                section(ui, true, None, |ui| {
                    egui::Frame::NONE
                        .fill(theme::panel())
                        .corner_radius(theme::radius::CARD)
                        .inner_margin(Margin::same(theme::space::XL as i8))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = theme::space::XS;
                            ui.add(egui::Label::new(body_text(reason)).wrap());
                            ui.add(egui::Label::new(muted(detail)).wrap());
                        });
                });
            }
        },
        |ui| match read {
            Some(read) => {
                if primary(ui, t("Open in BUILD")).clicked() {
                    action = Some(ImportAction::Open);
                }
                if secondary(ui, t("Cancel")).clicked() {
                    action = Some(ImportAction::Cancel);
                }
                if read.partial() && ghost(ui, t("See report")).clicked() {
                    action = Some(ImportAction::SeeReport);
                }
            }
            None => {
                if primary(ui, t("Choose another file")).clicked() {
                    action = Some(ImportAction::ChooseAnother);
                }
                if ghost(ui, t("Copy details")).clicked() {
                    action = Some(ImportAction::CopyDetails);
                }
            }
        },
    );
    let action = action.or(asked);
    if shown.dismissed && action.is_none() {
        return Some(ImportAction::Cancel);
    }
    action
}

fn read_body(ui: &mut Ui, file: &str, read: &ReadView<'_>, action: &mut Option<ImportAction>) {
    section(ui, true, None, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XXL + theme::space::XS;
            preview_tile(ui, read);
            ui.vertical(|ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = theme::space::LG;
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::LG;
                    let each = (ui.available_width() - 2.0 * theme::space::LG) / 3.0;
                    stat(ui, each, read.parts, t("parts"));
                    stat(ui, each, read.submodels, t("submodels"));
                    stat(ui, each, read.steps, t("steps"));
                });
                ui.label(muted(t("Litor noticed")));
                for note in read.notes {
                    note_row(ui, note.tone, &note.title, (!note.detail.is_empty()).then_some(note.detail.as_str()));
                }
                if read.can_resolve && secondary(ui, t("Resolve missing parts…")).clicked() {
                    *action = Some(ImportAction::Resolve);
                }
            });
        });
    });

    section(ui, true, Some(theme::panel()), |ui| {
        ui.label(muted(t("Saves as a new project")));
        ui.horizontal(|ui| {
            let change_w = 96.0;
            let field_w = ui.available_width() - change_w - theme::space::MD;
            path_field(ui, field_w, read.target);
            if secondary(ui, t("Change…")).clicked() {
                *action = Some(ImportAction::ChangeTarget);
            }
        });
        small_note(
            ui,
            lucide::SHIELD_CHECK,
            theme::ink_muted(),
            &tf(
                "{file} is not changed. Writing back to .{kind} is not supported yet.",
                &[("file", &file), ("kind", &read.kind)],
            ),
        );
        if read.target_exists {
            small_note(
                ui,
                lucide::TRIANGLE_ALERT,
                theme::warn(),
                t("A file with this name is already there. Litor asks before replacing it."),
            );
        }
    });
}

/// The picture of the model, or a tile saying what kind of file it is.
fn preview_tile(ui: &mut Ui, read: &ReadView<'_>) {
    let size = vec2(280.0, 232.0);
    if let Some(texture) = read.thumbnail {
        ui.add(egui::Image::new((texture, size)).corner_radius(theme::radius::CARD));
        return;
    }
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, theme::radius::CARD, theme::canvas());
    ui.painter().text(
        rect.center() - vec2(0.0, 10.0),
        egui::Align2::CENTER_CENTER,
        lucide::FILE_BOX,
        ultima_egui::icon_font(theme::metric::ICON_LG),
        theme::ink_muted(),
    );
    ui.painter().text(
        rect.center() + vec2(0.0, 18.0),
        egui::Align2::CENTER_CENTER,
        format!(".{}", read.kind),
        FontId::proportional(theme::text::LABEL),
        theme::ink_muted(),
    );
}

/// A number and what it counts, on a tile.
fn stat(ui: &mut Ui, width: f32, value: usize, label: &str) {
    egui::Frame::NONE
        .fill(theme::panel())
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::same(theme::space::XL as i8))
        .show(ui, |ui| {
            ui.set_width((width - 2.0 * theme::space::XL).max(0.0));
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            ui.label(
                RichText::new(super::thousands(value as u64))
                    .font(FontId::new(theme::text::TITLE, ultima_egui::family(600)))
                    .color(theme::ink()),
            );
            ui.label(muted(label));
        });
}

/// A path shown in a field's frame, read-only.
fn path_field(ui: &mut Ui, width: f32, path: &str) {
    let (rect, response) = ui.allocate_exact_size(vec2(width.max(80.0), theme::metric::FIELD), Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, path));
    ui.painter().rect(rect, theme::radius::FIELD, theme::canvas(), Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
    let icon_at = egui::pos2(rect.left() + theme::space::XL + theme::metric::ICON_SM / 2.0, rect.center().y);
    ui.painter().text(icon_at, egui::Align2::CENTER_CENTER, lucide::FILE, ultima_egui::icon_font(theme::metric::ICON_SM), theme::ink_muted());
    let left = icon_at.x + theme::metric::ICON_SM / 2.0 + theme::space::MD;
    let galley = theme::fitted(ui, path, (rect.right() - theme::space::XL - left).max(0.0), theme::ink());
    ui.painter().galley(egui::pos2(left, rect.center().y - galley.size().y / 2.0), galley, theme::ink());
}

// ---------------------------------------------------------------------------
// missing parts (D01)
// ---------------------------------------------------------------------------

/// Why a part cannot be drawn as itself. One row per part kind and reason;
/// two reasons are never merged into one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Why {
    /// No library here has the part number.
    Unknown,
    /// The library renamed it; it is shown as the part it points to.
    Substituted,
    /// The library has it, but its shape could not be built.
    NoGeometry,
    /// A colour code LDraw does not define.
    OddColour,
}

impl Why {
    pub fn label(self) -> &'static str {
        match self {
            Self::Unknown => t("Unknown part"),
            Self::Substituted => t("Substituted preview"),
            Self::NoGeometry => t("Missing geometry"),
            Self::OddColour => t("Unsupported colour"),
        }
    }

    fn tint(self) -> Option<Color32> {
        match self {
            Self::Unknown => Some(theme::bad()),
            Self::Substituted => None,
            Self::NoGeometry | Self::OddColour => Some(theme::warn()),
        }
    }
}

/// What to do about one row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Use {
    /// Leave it as it is drawn now — the row says how.
    #[default]
    Keep,
    /// Take it out of this project. The model file keeps it.
    Remove,
}

/// One row of the table.
#[derive(Debug, Clone, PartialEq)]
pub struct MissingRow {
    /// The part number as the file wrote it, with the colour code when the
    /// colour is the trouble: `3069b · 511`.
    pub part: String,
    pub name: String,
    pub qty: usize,
    pub why: Why,
    /// What [`Use::Keep`] is called on this row: "Keep placeholder",
    /// "Show as 3001", "Keep colour 511".
    pub keep: String,
}

pub struct MissingView<'a> {
    pub file: &'a str,
    pub rows: &'a [MissingRow],
    /// Footer, left: when the choices take effect.
    pub note: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MissingAction {
    Cancel,
    Apply,
}

/// Column widths: part, name, qty, why. Use takes the rest.
const COLUMNS: [f32; 4] = [128.0, 236.0, 44.0, 168.0];

/// D01: the parts an import could not draw, and what to do with each.
pub fn missing_parts(ctx: &egui::Context, view: &MissingView<'_>, choices: &mut [Use]) -> Option<MissingAction> {
    let mut action = None;
    let parts: usize = view.rows.iter().map(|r| r.qty).sum();
    let under = tf(
        "{kinds} · {parts} in {file}. Nothing changes until you apply.",
        &[
            ("kinds", &plural(view.rows.len(), "{n} kind", "{n} kinds")),
            ("parts", &plural(parts, "{n} part", "{n} parts")),
            ("file", &view.file),
        ],
    );
    let shown = modal(
        ctx,
        Frame {
            id: "litor.import.missing",
            width: 860.0,
            icon: None,
            title: t("Resolve missing parts"),
            under: Some(&under),
            note: Some(view.note),
            close: false,
        },
        |ui| {
            section(ui, true, None, |ui| {
                egui::Frame::NONE
                    .fill(theme::panel())
                    .corner_radius(theme::radius::CARD)
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.spacing_mut().item_spacing.y = 0.0;
                        table_row(ui, theme::metric::ROW, |ui| {
                            for (text, width) in [t("Part"), t("Name"), t("Qty"), t("Why")].iter().zip(COLUMNS) {
                                cell(ui, width, |ui| {
                                    ui.label(muted(text));
                                });
                            }
                            ui.label(muted(t("Use")));
                        });
                        egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                            for (index, row) in view.rows.iter().enumerate() {
                                theme::hairline(ui);
                                let Some(choice) = choices.get_mut(index) else { continue };
                                missing_row(ui, index, row, choice);
                            }
                        });
                    });
                small_note(
                    ui,
                    lucide::INFO,
                    theme::ink_muted(),
                    &tf(
                        "Placeholders keep their real part number, colour and position. Remove from model takes them out of this project only; {file} keeps them.",
                        &[("file", &view.file)],
                    ),
                );
            });
        },
        |ui| {
            if primary(ui, t("Apply")).clicked() {
                action = Some(MissingAction::Apply);
            }
            if secondary(ui, t("Cancel")).clicked() {
                action = Some(MissingAction::Cancel);
            }
        },
    );
    if shown.dismissed && action.is_none() {
        action = Some(MissingAction::Cancel);
    }
    action
}

fn table_row(ui: &mut Ui, height: f32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::NONE
        .inner_margin(Margin::symmetric(theme::space::XL as i8, theme::space::SM as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.set_min_height(height);
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                add(ui);
            });
        });
}

fn cell(ui: &mut Ui, width: f32, add: impl FnOnce(&mut Ui)) {
    ui.allocate_ui_with_layout(vec2(width, theme::metric::ROW), Layout::left_to_right(Align::Center), |ui| {
        ui.set_width(width);
        add(ui);
    });
}

fn missing_row(ui: &mut Ui, index: usize, row: &MissingRow, choice: &mut Use) {
    table_row(ui, theme::metric::ROW, |ui| {
        cell(ui, COLUMNS[0], |ui| {
            ui.label(body_text(&row.part));
        });
        cell(ui, COLUMNS[1], |ui| {
            let galley = theme::fitted(ui, &row.name, COLUMNS[1], theme::ink_muted());
            let (rect, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &row.name));
            ui.painter().galley(rect.min, galley, theme::ink_muted());
        });
        cell(ui, COLUMNS[2], |ui| {
            ui.label(RichText::new(super::thousands(row.qty as u64)).size(theme::text::LABEL).color(theme::ink_muted()));
        });
        cell(ui, COLUMNS[3], |ui| badge(ui, row.why.label(), row.why.tint()));
        let label = match choice {
            Use::Keep => row.keep.as_str(),
            Use::Remove => t("Remove from model"),
        };
        let combo = kit::ComboBox::from_id_salt(("litor.import.use", index))
            .width(ui.available_width())
            .selected_text(label)
            .show_ui(ui, |ui| {
                kit::selectable_value(ui, choice, Use::Keep, row.keep.as_str());
                kit::selectable_value(ui, choice, Use::Remove, t("Remove from model"));
            });
        super::name(&combo.response, &tf("Use for {part}", &[("part", &row.part)]));
    });
}

/// A reason, as a small tinted label. Never colour alone: the words are the
/// meaning, the tint only says how much it matters.
fn badge(ui: &mut Ui, text: &str, tint: Option<Color32>) {
    let ink = tint.unwrap_or(theme::ink_muted());
    let fill = tint.map_or(theme::slot(), |c| c.gamma_multiply(0.16));
    let galley = ui.painter().layout_no_wrap(text.to_owned(), FontId::proportional(theme::text::LABEL), ink);
    let size = galley.size() + vec2(2.0 * theme::space::MD, theme::space::SM);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    ui.painter().rect_filled(rect, theme::radius::SWATCH, fill);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
}

// ---------------------------------------------------------------------------
// import report (D01)
// ---------------------------------------------------------------------------

/// One line of an import's report. Kept with the project.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReportLine {
    /// Seconds since the epoch.
    pub at: u64,
    pub tone: Tone,
    pub text: String,
}

pub struct ReportView<'a> {
    /// "Import report", or the notes on opening a project.
    pub title: &'a str,
    /// The line under the title: where the lines came from.
    pub under: &'a str,
    pub lines: &'a [ReportLine],
    /// A time of day for a line, in the builder's time zone.
    pub clock: &'a dyn Fn(u64) -> String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReportAction {
    Close,
    Copy,
}

/// The report as plain text, for the clipboard.
pub fn report_text(title: &str, file: &str, lines: &[ReportLine], clock: &dyn Fn(u64) -> String) -> String {
    let mut text = format!("{title} · {file}\n");
    for line in lines {
        let mark = match line.tone {
            Tone::Info => "info",
            Tone::Done => "ok",
            Tone::Warn => "warn",
            Tone::Bad => "error",
        };
        text.push_str(&format!("{} {mark:5} {}\n", clock(line.at), line.text));
    }
    text
}

/// Project, Import report: what happened when the model came in. Drawn the
/// same way for what was off about a project file when it was opened.
pub fn import_report(ctx: &egui::Context, view: &ReportView<'_>) -> Option<ReportAction> {
    let mut action = None;
    let shown = modal(
        ctx,
        Frame {
            id: "litor.import.report",
            width: 640.0,
            icon: None,
            title: view.title,
            under: Some(view.under),
            note: None,
            close: true,
        },
        |ui| {
            section(ui, true, None, |ui| {
                egui::Frame::NONE
                    .fill(theme::panel())
                    .corner_radius(theme::radius::CARD)
                    .inner_margin(Margin::same(theme::space::XL as i8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        egui::ScrollArea::vertical().max_height(400.0).show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.spacing_mut().item_spacing.y = theme::space::SM;
                            if view.lines.is_empty() {
                                ui.label(muted(t("Nothing was recorded.")));
                            }
                            for line in view.lines {
                                ui.horizontal_top(|ui| {
                                    ui.spacing_mut().item_spacing.x = theme::space::MD;
                                    ui.label(muted(&(view.clock)(line.at)));
                                    lead_icon(ui, line.tone.icon(), line.tone.ink());
                                    ui.add(egui::Label::new(body_text(&line.text)).wrap());
                                });
                            }
                        });
                    });
            });
        },
        |ui| {
            if primary(ui, t("Done")).clicked() {
                action = Some(ReportAction::Close);
            }
            if ui
                .add(ultima_egui::Button::new(t("Copy report")).secondary().size(ultima_egui::Size::Sm).leading_icon(lucide::COPY))
                .clicked()
            {
                action = Some(ReportAction::Copy);
            }
        },
    );
    if shown.dismissed && action.is_none() {
        action = Some(ReportAction::Close);
    }
    action
}

// ---------------------------------------------------------------------------
// system dialogs (D02)
// ---------------------------------------------------------------------------

/// Unsaved changes, before something would throw them away.
pub struct SaveChangesView<'a> {
    /// The document's name, without its extension.
    pub name: &'a str,
    /// "12 changes since 17:52."
    pub changes: &'a str,
    /// What the autosave holds, and what happens to it.
    pub autosave: &'a str,
    /// What happens after the answer: "Then Litor will quit".
    pub then: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SaveChoice {
    Save,
    DontSave,
    Cancel,
}

/// D02, unsaved changes. Not dismissed by a click outside: losing work is
/// the one answer that must be given on purpose.
pub fn save_changes(ctx: &egui::Context, view: &SaveChangesView<'_>) -> Option<SaveChoice> {
    let mut choice = None;
    let title = tf("Save changes to {name}?", &[("name", &view.name)]);
    let under = format!("{} {}", view.changes, view.autosave);
    let shown = modal(
        ctx,
        Frame {
            id: "litor.confirm",
            width: 400.0,
            icon: Some((lucide::FILE, Tint::Plain)),
            title: &title,
            under: Some(&under),
            note: Some(view.then),
            close: false,
        },
        |_| {},
        |ui| {
            if primary(ui, t("Save")).clicked() {
                choice = Some(SaveChoice::Save);
            }
            if secondary(ui, t("Cancel")).clicked() {
                choice = Some(SaveChoice::Cancel);
            }
            if ghost(ui, t("Don't save")).clicked() {
                choice = Some(SaveChoice::DontSave);
            }
        },
    );
    if shown.dismissed && choice.is_none() {
        choice = Some(SaveChoice::Cancel);
    }
    choice
}

/// A file is already where a project is about to be written.
pub struct ReplaceView<'a> {
    /// `Voltron.litor`
    pub name: &'a str,
    /// `~/Models`
    pub folder: &'a str,
    /// When it was last written, when that is known: "2h ago".
    pub saved: Option<&'a str>,
    /// What Keep both would call this one.
    pub alternative: &'a str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReplaceChoice {
    Cancel,
    KeepBoth,
    Replace,
}

/// D02, replace existing file.
pub fn replace_file(ctx: &egui::Context, view: &ReplaceView<'_>) -> Option<ReplaceChoice> {
    let mut choice = None;
    let title = tf("Replace \"{name}\"?", &[("name", &view.name)]);
    let under = match view.saved {
        Some(when) => tf(
            "A file with this name is already in {folder}. It was last saved {when}.",
            &[("folder", &view.folder), ("when", &when)],
        ),
        None => tf("A file with this name is already in {folder}.", &[("folder", &view.folder)]),
    };
    let shown = modal(
        ctx,
        Frame {
            id: "litor.replace",
            width: 420.0,
            icon: Some((lucide::TRIANGLE_ALERT, Tint::Warn)),
            title: &title,
            under: Some(&under),
            note: None,
            close: false,
        },
        |ui| {
            section(ui, false, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::SM;
                small_note(ui, lucide::INFO, theme::ink_muted(), t("Replace writes this model over it; its build log carries on."));
                small_note(
                    ui,
                    lucide::INFO,
                    theme::ink_muted(),
                    &tf("Keep both saves this one as {name}.", &[("name", &view.alternative)]),
                );
            });
        },
        |ui| {
            if ui.add(ultima_egui::Button::new(t("Replace")).danger().size(ultima_egui::Size::Sm)).clicked() {
                choice = Some(ReplaceChoice::Replace);
            }
            if secondary(ui, t("Keep both")).clicked() {
                choice = Some(ReplaceChoice::KeepBoth);
            }
            if ghost(ui, t("Cancel")).clicked() {
                choice = Some(ReplaceChoice::Cancel);
            }
        },
    );
    if shown.dismissed && choice.is_none() {
        choice = Some(ReplaceChoice::Cancel);
    }
    choice
}

/// The open project's file was written by something else.
pub struct DiskView<'a> {
    /// `Voltron.litor`
    pub name: &'a str,
    /// "at 18:10"
    pub when: &'a str,
    /// Whether there are unsaved changes here.
    pub dirty: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiskChoice {
    LoadFromDisk,
    KeepMine,
}

/// D02, file changed on disk.
pub fn changed_on_disk(ctx: &egui::Context, view: &DiskView<'_>) -> Option<DiskChoice> {
    let mut choice = None;
    let title = tf("{name} changed on disk", &[("name", &view.name)]);
    let under = if view.dirty {
        tf(
            "Another app or a synced folder wrote to it {when} while you had unsaved changes.",
            &[("when", &view.when)],
        )
    } else {
        tf("Another app or a synced folder wrote to it {when}.", &[("when", &view.when)])
    };
    let shown = modal(
        ctx,
        Frame {
            id: "litor.disk",
            width: 420.0,
            icon: Some((lucide::GIT_COMPARE, Tint::Warn)),
            title: &title,
            under: Some(&under),
            note: None,
            close: false,
        },
        |ui| {
            section(ui, false, None, |ui| {
                let text = if view.dirty {
                    t("Nothing is lost yet: Keep mine leaves your model open, and your next save writes it over theirs.")
                } else {
                    t("Load from disk opens what is there now. Keep mine leaves this one open as it is.")
                };
                small_note(ui, lucide::INFO, theme::ink_muted(), text);
            });
        },
        |ui| {
            // One primary: the answer that loses nothing.
            if view.dirty {
                if primary(ui, t("Keep mine")).clicked() {
                    choice = Some(DiskChoice::KeepMine);
                }
                if secondary(ui, t("Load from disk")).clicked() {
                    choice = Some(DiskChoice::LoadFromDisk);
                }
            } else {
                if primary(ui, t("Load from disk")).clicked() {
                    choice = Some(DiskChoice::LoadFromDisk);
                }
                if secondary(ui, t("Keep mine")).clicked() {
                    choice = Some(DiskChoice::KeepMine);
                }
            }
        },
    );
    if shown.dismissed && choice.is_none() {
        choice = Some(DiskChoice::KeepMine);
    }
    choice
}

/// A project that would not open, and the copies it can be had from.
pub struct RescueView<'a> {
    /// `Voltron.litor`
    pub name: &'a str,
    /// Why it would not open, in a builder's words.
    pub reason: &'a str,
    /// One button per copy, newest first: "Open the backup", and when it was
    /// written, "saved 2h ago".
    pub copies: &'a [(String, String)],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RescueChoice {
    /// The copy at this index in [`RescueView::copies`].
    Open(usize),
    Cancel,
}

/// A project file that is damaged: open a copy instead, or leave it. Nothing
/// is written until the builder saves, and then the damaged file is the one
/// replaced — never the backup.
pub fn rescue_open(ctx: &egui::Context, view: &RescueView<'_>) -> Option<RescueChoice> {
    let mut choice = None;
    let title = tf("{name} could not be opened", &[("name", &view.name)]);
    let shown = modal(
        ctx,
        Frame {
            id: "litor.rescue",
            width: 420.0,
            icon: Some((lucide::TRIANGLE_ALERT, Tint::Warn)),
            title: &title,
            under: Some(view.reason),
            note: None,
            close: false,
        },
        |ui| {
            section(ui, false, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::SM;
                for (label, when) in view.copies {
                    small_note(ui, lucide::FILE, theme::ink_muted(), &format!("{label} · {when}"));
                }
                small_note(
                    ui,
                    lucide::INFO,
                    theme::ink_muted(),
                    t("The copy opens unsaved. The damaged file stays as it is until you save."),
                );
            });
        },
        |ui| {
            for (index, (label, _)) in view.copies.iter().enumerate() {
                let pressed = if index == 0 { primary(ui, label) } else { secondary(ui, label) };
                if pressed.clicked() {
                    choice = Some(RescueChoice::Open(index));
                }
            }
            if ghost(ui, t("Cancel")).clicked() {
                choice = Some(RescueChoice::Cancel);
            }
        },
    );
    if shown.dismissed && choice.is_none() {
        choice = Some(RescueChoice::Cancel);
    }
    choice
}

/// A file being read off the UI thread.
pub struct BusyView<'a> {
    /// "Opening Voltron.litor"
    pub title: &'a str,
    /// What the worker is doing now: "Reading the file".
    pub stage: &'a str,
}

/// While a file is read: what is happening and the way out. True when
/// Cancel (or Escape) was pressed. The window keeps drawing underneath; it
/// is the model that waits, not the app.
pub fn busy(ctx: &egui::Context, view: &BusyView<'_>) -> bool {
    let mut cancel = false;
    let shown = modal(
        ctx,
        Frame {
            id: "litor.busy",
            width: 360.0,
            icon: None,
            title: view.title,
            under: None,
            note: Some(t("What is open now stays as it is until this is done.")),
            close: false,
        },
        |ui| {
            section(ui, false, None, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::SM;
                ui.add(ultima_egui::Progress::indeterminate());
                ui.label(RichText::new(view.stage).size(theme::text::LABEL).color(theme::ink_muted()));
            });
        },
        |ui| {
            if ghost(ui, t("Cancel")).clicked() {
                cancel = true;
            }
        },
    );
    cancel || shown.dismissed
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrashAction {
    Open,
    Dismiss,
}

/// After a session that crashed: one quiet line at the bottom right of the
/// window, and the way to the log. Not a dialog — nothing is wrong now, and
/// the recovery card on Home already has the work.
pub fn crash_notice(ctx: &egui::Context) -> Option<CrashAction> {
    let mut action = None;
    let corner = ctx.content_rect().right_bottom() - vec2(16.0, 40.0);
    egui::Area::new(egui::Id::unique("litor.crash.notice"))
        .order(egui::Order::Foreground)
        .pivot(egui::Align2::RIGHT_BOTTOM)
        .fixed_pos(corner)
        .show(ctx, |ui| {
            egui::Frame::NONE
                .fill(theme::raised())
                .stroke(Stroke::new(1.0, theme::hairline_colour()))
                .corner_radius(theme::radius::BAR)
                .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S700))
                .inner_margin(Margin { left: 14, right: 8, top: 8, bottom: 8 })
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::LG;
                        ui.label(RichText::new(lucide::INFO.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::ink_muted()));
                        ui.label(
                            RichText::new(t("Litor quit unexpectedly last time. A crash log was saved on this computer."))
                                .size(theme::text::BODY)
                                .color(theme::ink()),
                        );
                        if secondary(ui, t("Open crash log")).clicked() {
                            action = Some(CrashAction::Open);
                        }
                        if ghost(ui, t("Dismiss")).clicked() {
                            action = Some(CrashAction::Dismiss);
                        }
                    });
                });
        });
    action
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_count_reads_in_words() {
        use crate::i18n::{Lang, plural_in};
        assert_eq!(plural_in(Lang::En, 1, "{n} part", "{n} parts"), "1 part");
        assert_eq!(plural_in(Lang::En, 0, "{n} part", "{n} parts"), "0 parts");
        assert_eq!(plural_in(Lang::En, 2_317, "{n} part", "{n} parts"), "2,317 parts");
    }

    #[test]
    fn only_warnings_and_errors_make_an_import_partial() {
        assert!(!Tone::Info.needs_a_look());
        assert!(!Tone::Done.needs_a_look());
        assert!(Tone::Warn.needs_a_look());
        assert!(Tone::Bad.needs_a_look());
    }

    #[test]
    fn the_report_copies_as_one_line_per_entry() {
        let lines = [
            ReportLine { at: 0, tone: Tone::Info, text: "Read a.io".into() },
            ReportLine { at: 1, tone: Tone::Warn, text: "99999 × 6 · not in any library".into() },
        ];
        let text = report_text("Import report", "a.io", &lines, &|at| format!("t{at}"));
        assert_eq!(text.lines().count(), 3);
        assert!(text.contains("t1 warn  99999 × 6"), "{text}");
    }

    #[test]
    fn every_dialog_icon_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for glyph in [
            lucide::INFO,
            lucide::CIRCLE_CHECK,
            lucide::TRIANGLE_ALERT,
            lucide::CIRCLE_X,
            lucide::X,
            lucide::FILE,
            lucide::FILE_BOX,
            lucide::SHIELD_CHECK,
            lucide::COPY,
            lucide::GIT_COMPARE,
        ] {
            assert!(ctx.fonts_mut(|f| f.has_glyph(&font, glyph)), "U+{:04X} is not in the icon font", glyph as u32);
        }
    }
}
