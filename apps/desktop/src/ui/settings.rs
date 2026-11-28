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
use super::shortcuts::{self, Scope, ShortcutRow};
use crate::settings::{AddTo, Collision, ColorGrouping, Files, FutureSteps, General, Language, Length, Settings, UnknownColors, Weight};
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
    Pose,
    Steps,
    Photo,
    Input,
    Files,
    Integrations,
    Advanced,
}

impl Section {
    pub const ALL: [Self; 11] = [
        Self::General,
        Self::Build,
        Self::Parts,
        Self::Viewport,
        Self::Pose,
        Self::Steps,
        Self::Photo,
        Self::Input,
        Self::Files,
        Self::Integrations,
        Self::Advanced,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::General => "General",
            Self::Build => "Build",
            Self::Parts => "Parts & Colors",
            Self::Viewport => "Viewport",
            Self::Pose => "Pose",
            Self::Steps => "Steps",
            Self::Photo => "Photo",
            Self::Input => "Input",
            Self::Files => "Files",
            Self::Integrations => "Integrations",
            Self::Advanced => "Advanced",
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
    /// Colour data and the other tables, for Advanced.
    pub tables: String,
    /// What the caches hold: `1.2 GB · rebuilt when needed`.
    pub cache: String,
}

/// Something the window asks the app to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    ChooseProjectsFolder,
    ChoosePhotoFolder,
    ChooseLdraw,
    /// Go back to the library found by itself.
    DefaultLdraw,
    ClearCache,
    CopyDiagnostics,
}

/// Draw the window when it is open. Returns what was asked for.
pub fn show(ctx: &egui::Context, window: &mut Window, settings: &mut Settings, view: &View) -> Vec<Action> {
    let mut actions = Vec::new();
    if !window.open {
        return actions;
    }
    let height = (ctx.content_rect().height() - 100.0).clamp(420.0, 800.0);
    let frame = egui::Frame::NONE
        .fill(theme::RAISED)
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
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
                ui.painter().rect_filled(rule, 0, theme::HAIRLINE);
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
            ui.label(RichText::new("Preferences").font(FontId::new(theme::text::TITLE, ultima_egui::family(600))).color(theme::INK));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                close = ui.add(ultima_egui::IconButton::new(lucide::X, "Close").size(ultima_egui::Size::Sm)).clicked();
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
                response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Tab, true, on, section.label()));
                let fill = if on {
                    Some(theme::SELECTED)
                } else if response.hovered() {
                    Some(theme::HOVER)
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
                    if on || response.hovered() { theme::INK } else { theme::INK_MUTED },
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
        Section::Pose => pose(ui, settings),
        Section::Steps => steps(ui, settings),
        Section::Photo => photo(ui, settings, actions),
        Section::Input => input(ui, window, &view.shortcuts),
        Section::Files => files(ui, settings, view, actions),
        Section::Integrations => integrations(ui),
        Section::Advanced => advanced(ui, settings, view, actions),
    }
}

// ---------------------------------------------------------------------------
// the pieces every page is made of
// ---------------------------------------------------------------------------

fn title(ui: &mut Ui, text: &str) {
    ui.label(RichText::new(text).font(FontId::new(theme::text::TITLE, ultima_egui::family(600))).color(theme::INK));
    ui.add_space(theme::space::MD);
}

/// A heading inside a page, above a group of rows.
fn group(ui: &mut Ui, text: &str) {
    ui.add_space(theme::space::XXL + theme::space::MD);
    ui.label(RichText::new(text).font(FontId::new(theme::text::BODY, ultima_egui::family(600))).color(theme::INK));
}

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::INK_MUTED)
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
                    ui.add(egui::Label::new(RichText::new(title).size(theme::text::BODY).color(theme::INK)).wrap());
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
    ui.label(RichText::new(text).size(theme::text::BODY).color(theme::INK_MUTED));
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
    setting(ui, "Interface size", "Everything larger or smaller: text, controls and panels", |ui| {
        let mut percent = (g.ui_scale() * 100.0).round() as u32;
        segments(ui, &mut percent, General::UI_SCALES.map(|p| (p, format!("{p}%"))));
        if percent != (g.ui_scale() * 100.0).round() as u32 {
            g.ui_scale_percent = percent;
        }
    });
    let a = &mut settings.analyze;
    setting(ui, "Length", "How ANALYZE writes sizes. Balance margin is always in millimetres.", |ui| {
        segments(ui, &mut a.length, Length::ALL.map(|u| (u, u.label().to_owned())));
    });
    setting(ui, "Weight", "How ANALYZE writes weights", |ui| {
        segments(ui, &mut a.weight, Weight::ALL.map(|u| (u, u.label().to_owned())));
    });
    setting(ui, "Tips", "The welcome tour and each concept card, as on the first day. Help > Concepts keeps the words.", |ui| {
        if super::onboarding::show_tips_again_button(ui).clicked() {
            settings.general.tips = crate::settings::Tips::default();
        }
    });
}

fn build(ui: &mut Ui, settings: &mut Settings) {
    let b = &mut settings.build;
    switch_row(ui, &mut b.snap, "Snap parts to connectors", "Seat a part on the nearest connector rather than the grid");
    switch_row(
        ui,
        &mut b.rotate_to_connector,
        "Turn the part to meet a connector",
        "Off, a part is only placed where the rotation you chose already fits. On, it may turn itself — the only way a pin enters a sideways hole.",
    );
    switch_row(ui, &mut b.fallback_to_grid, "Fall back to the grid", "When no connector is in reach");
    setting(ui, "Horizontal step", "One press of an arrow key moves the selection this far", |ui| {
        let steps = [0.25f32, 0.5, 1.0, 2.0, 4.0, 8.0];
        let mut at = steps.iter().position(|s| (b.grid_studs - s).abs() < 0.001).unwrap_or(2);
        let before = at;
        segments(
            ui,
            &mut at,
            steps.iter().enumerate().map(|(i, s)| (i, if s.fract() == 0.0 { format!("{s:.0} st") } else { format!("{s} st") })),
        );
        if at != before {
            b.grid_studs = steps[at];
        }
    });
    setting(ui, "Vertical step", "Up and down, in plates", |ui| {
        segments(ui, &mut b.grid_plates, [(1, "1 plate".to_owned()), (3, "1 brick".to_owned())]);
    });
    setting(ui, "When parts collide", "What placing a part where another already is does", |ui| {
        segments(ui, &mut b.collision, Collision::ALL.map(|c| (c, c.label().to_owned())));
    });
    setting(
        ui,
        "Rotation step",
        "Quarter turns only: the model stores one of the 24 lattice rotations, which is what keeps placement exact",
        |ui| fixed(ui, "90°"),
    );
    note(
        ui,
        "Drag a gizmo arrow to move the selection one grid step at a time, or the ring to turn it a quarter at a time. Hold Alt for single LDU. Esc puts it back.",
    );
}

fn parts(ui: &mut Ui, settings: &mut Settings) {
    let p = &mut settings.parts;
    switch_row(ui, &mut p.only_part_colors, "Only colours the part was made in", "For the selected part, when the library knows");
    switch_row(ui, &mut p.prioritise_model_colors, "Colours in the model first", "Put the colours already used at the front");
    setting(ui, "Group colours", "How the colour picker arranges what it offers", |ui| {
        segments(ui, &mut p.grouping, ColorGrouping::ALL.map(|g| (g, g.label().to_owned())));
    });
    setting(
        ui,
        "When availability is unknown",
        "About half the plain parts have colour data; printed and sticker parts have none",
        |ui| segments(ui, &mut p.unknown_colors, UnknownColors::ALL.map(|u| (u, u.label().to_owned()))),
    );
    group(ui, "Results");
    switch_row(ui, &mut p.show_thumbnail, "Thumbnail", "A picture of each part in the browser");
    switch_row(ui, &mut p.show_number, "Part number", "");
    switch_row(ui, &mut p.show_name, "Name", "");
    note(ui, "The browser lists every match. There is no cap to raise: only the rows on screen are drawn.");
}

fn viewport(ui: &mut Ui, settings: &mut Settings) {
    let v = &mut settings.viewport;
    switch_row(ui, &mut v.show_grid, "Show grid", "The View menu toggles these as you work; this is where they start");
    switch_row(ui, &mut v.show_edges, "Show part outlines", "");
    switch_row(ui, &mut v.show_centre_of_mass, "Show centre of mass", "And the support polygon under it");
    switch_row(ui, &mut v.show_collisions, "Outline colliding parts", "");
    switch_row(ui, &mut v.show_hints, "Mouse hints", "A line along the bottom of the viewport saying what the mouse does");
    group(ui, "Selection");
    switch_row(ui, &mut v.highlight_hovered, "Highlight the part under the cursor", "");
    switch_row(ui, &mut v.highlight_selected, "Highlight the selected part", "");
    group(ui, "Ghosts");
    setting(ui, "Placement preview", "How solid the part following the cursor is", |ui| {
        slider(ui, &mut v.ghost_opacity, 0.1..=1.0, "");
    });
    setting(ui, "Future steps", "How solid the steps not built yet are", |ui| {
        slider(ui, &mut v.future_opacity, 0.05..=0.6, "");
    });
    group(ui, "Performance");
    switch_row(
        ui,
        &mut v.dynamic_resolution,
        "Lower the resolution while frames are slow",
        "Parts out of view are never drawn, and far ones with less detail",
    );
}

fn pose(ui: &mut Ui, settings: &mut Settings) {
    let p = &mut settings.pose;
    switch_row(ui, &mut p.show_bodies, "Show bodies", "Tint each rigid body of the rig. POSE's Rig dock has the same switch.");
    switch_row(ui, &mut p.show_joints, "Show joints", "Mark where the rig bends");
    switch_row(ui, &mut p.show_links, "Show links", "Draw the line from each joint to the bodies it joins");
    setting(ui, "Rig card", "What bodies, joints and review are, shown once on the first visit", |ui| {
        if button(ui, "Show again").clicked() {
            settings.general.tips.rig = false;
        }
    });
}

fn steps(ui: &mut Ui, settings: &mut Settings) {
    let s = &mut settings.steps;
    setting(ui, "Future steps", "How the parts after the step being reviewed are drawn", |ui| {
        segments(ui, &mut s.future, FutureSteps::ALL.map(|f| (f, f.label().to_owned())));
    });
    setting(ui, "New parts join", "The step a placed part goes into", |ui| {
        segments(ui, &mut s.add_to, AddTo::ALL.map(|a| (a, a.label().to_owned())));
    });
    switch_row(ui, &mut s.highlight_new, "Highlight what each step adds", "");
    setting(ui, "Playback", "Seconds each step is shown for", |ui| {
        slider(ui, &mut s.playback_seconds, 0.2..=5.0, " s");
    });
    switch_row(ui, &mut s.playback_loop, "Loop playback", "Start again from the first step at the end");
    group(ui, "Information");
    switch_row(ui, &mut s.show_part_count, "Part count per step", "");
    switch_row(ui, &mut s.show_cumulative, "Parts and weight so far", "");
}

fn photo(ui: &mut Ui, settings: &mut Settings, actions: &mut Vec<Action>) {
    let p = &mut settings.photo;
    let shown = p.resolved_directory().display().to_string();
    setting(ui, "Save photos to", &format!("Now {shown}"), |ui| {
        if path_field(ui, &mut p.directory, "~/Pictures/Litor", "Choose…") {
            actions.push(Action::ChoosePhotoFolder);
        }
    });
    switch_row(ui, &mut p.ask_where, "Ask where to save every photo", "Off, the generated name goes into the folder above");
    note(
        ui,
        "The format belongs to the photograph, not to the preferences: it is in PHOTO's Output panel, so a saved shot remembers it.",
    );
}

fn input(ui: &mut Ui, window: &mut Window, rows: &[ShortcutRow]) {
    ui.horizontal(|ui| {
        ui.add(kit::TextEdit::singleline(&mut window.query).hint_text("Search actions or keys").desired_width(260.0));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let mut options = vec![(None, "All".to_owned())];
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
    egui::Frame::NONE.stroke(Stroke::new(1.0, theme::HAIRLINE)).corner_radius(theme::radius::BAR).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if shown.is_empty() {
            egui::Frame::NONE.inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.label(muted("No shortcut matches"));
            });
        }
        for (n, index) in shown.iter().enumerate() {
            if n > 0 {
                theme::hairline(ui);
            }
            shortcut_row(ui, &rows[*index], tinted.contains(index));
        }
    });

    ui.add_space(theme::space::XL);
    ui.horizontal(|ui| {
        ui.add_enabled(false, ultima_egui::Button::new("Reset all to defaults").ghost().size(ultima_egui::Size::Sm))
            .disabled_tip("Shortcuts cannot be changed yet, so they are all the defaults");
        ui.add_space(theme::space::MD);
        ui.label(muted("Shortcuts cannot be changed yet. Every key Litor answers to is listed here."));
    });
}

fn conflict_banner(ui: &mut Ui, count: usize, first: &shortcuts::Conflict, rows: &[ShortcutRow]) {
    let a = &rows[first.first];
    let b = &rows[first.second];
    egui::Frame::NONE
        .fill(theme::WARN.gamma_multiply(0.12))
        .stroke(Stroke::new(1.0, theme::WARN.gamma_multiply(0.4)))
        .corner_radius(theme::radius::BAR)
        .inner_margin(Margin::symmetric(16, 12))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::LG;
                ui.label(RichText::new(lucide::TRIANGLE_ALERT.to_string()).font(ultima_egui::icon_font(theme::metric::ICON)).color(theme::WARN));
                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XXS;
                    let title = if count == 1 { "1 shortcut conflict".to_owned() } else { format!("{count} shortcut conflicts") };
                    ui.label(RichText::new(title).size(theme::text::BODY).color(theme::INK));
                    ui.add(
                        egui::Label::new(muted(&format!(
                            "{} is {} in {} and {} in {}.",
                            first.key,
                            a.action,
                            a.scope.label(),
                            b.action,
                            b.scope.label()
                        )))
                        .wrap(),
                    );
                });
            });
        });
}

fn shortcut_row(ui: &mut Ui, row: &ShortcutRow, conflict: bool) {
    let fill = if conflict { theme::WARN.gamma_multiply(0.18) } else { egui::Color32::TRANSPARENT };
    egui::Frame::NONE.fill(fill).inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.set_height(38.0);
            let action_w = 260.0;
            ui.allocate_ui_with_layout(vec2(action_w, 38.0), Layout::left_to_right(Align::Center), |ui| {
                ui.set_width(action_w);
                ui.label(RichText::new(&row.action).size(theme::text::BODY).color(theme::INK));
            });
            ui.label(muted(row.scope.label()));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                for key in row.keys.iter().rev() {
                    shortcuts::keycap(ui, key);
                }
                if conflict {
                    ui.label(RichText::new(lucide::TRIANGLE_ALERT.to_string()).font(ultima_egui::icon_font(theme::metric::ICON_SM)).color(theme::WARN))
                        .tip("Another command answers to this key here too");
                }
            });
        });
    });
}

fn files(ui: &mut Ui, settings: &mut Settings, view: &View, actions: &mut Vec<Action>) {
    let shown = settings.general.resolved_directory().display().to_string();
    setting(ui, "Projects folder", &format!("Where Save As starts looking · now {shown}"), |ui| {
        if path_field(ui, &mut settings.general.project_directory, "~/Documents", "Choose…") {
            actions.push(Action::ChooseProjectsFolder);
        }
    });
    let f = &mut settings.files;
    setting(ui, "Autosave", "Keeps a recovery copy; never writes over your saved file", |ui| {
        let mut minutes = if f.autosave { f.interval_minutes } else { 0 };
        let before = minutes;
        segments(
            ui,
            &mut minutes,
            Files::AUTOSAVE_MINUTES.map(|m| (m, if m == 0 { "Off".to_owned() } else { format!("{m} min") })),
        );
        if minutes != before {
            f.autosave = minutes > 0;
            if minutes > 0 {
                f.interval_minutes = minutes;
            }
        }
    });
    setting(ui, "Recovery copies kept", "Sessions set aside with Keep for later, the oldest dropped first", |ui| {
        let field = ui.add(kit::DragValue::new(&mut f.keep_backups).range(1..=100));
        field.widget_info(|| egui::WidgetInfo::labeled(egui::Role::SpinButton, true, "Recovery copies kept"));
    });
    setting(ui, "Keep revisions for", "Checkpoints you save by hand are always kept", |ui| {
        let mut keep = 2usize;
        ui.add_enabled(
            false,
            ultima_egui::SegmentedControl::new(&mut keep, [(0usize, "7 days"), (1, "30 days"), (2, "Forever")]).size(ultima_egui::Size::Sm),
        )
        .disabled_tip("Every revision is kept for now; letting old ones go is not built yet");
    });
    setting(ui, "Scene and thumbnail cache", &view.cache, |ui| {
        if button(ui, "Clear cache").clicked() {
            actions.push(Action::ClearCache);
        }
    });
    let library = match &view.ldraw {
        Some(path) => format!("{path} · {}", view.library),
        None => "No LDraw library found · the built-in stand-in parts are in use".to_owned(),
    };
    let chosen = !f.ldraw_path.trim().is_empty();
    let description = if chosen { format!("{library}\nNext launch reads {}", f.ldraw_path.trim()) } else { library };
    setting(ui, "LDraw library", &description, |ui| {
        if button(ui, "Change…").clicked() {
            actions.push(Action::ChooseLdraw);
        }
        if chosen && button(ui, "Use default").clicked() {
            actions.push(Action::DefaultLdraw);
        }
    });
}

fn integrations(ui: &mut Ui) {
    setting(
        ui,
        "LEFA · Not connected",
        "Coming soon. Saving stays on this Mac; Sync and Publish will be separate steps.",
        |ui| {
            ui.add_enabled(false, ultima_egui::Button::new("Connect").secondary().size(ultima_egui::Size::Sm))
                .disabled_tip("Coming soon");
        },
    );
}

fn advanced(ui: &mut Ui, settings: &mut Settings, view: &View, actions: &mut Vec<Action>) {
    let a = &mut settings.advanced;
    switch_row(ui, &mut a.diagnostics, "Show diagnostics in the status bar", "Draw calls, triangles and loading after the work info");
    ui.add_space(theme::space::XXL);
    if let Some(diagnostics) = &view.diagnostics
        && diagnostics_card(ui, diagnostics)
    {
        actions.push(Action::CopyDiagnostics);
    }

    group(ui, "Error reports");
    switch_row(ui, &mut a.include_paths, "Include file paths", "Paths are replaced with ~/…/name.litor when off");
    setting(ui, "Include model files", "Models, renders and LEFA tokens are never attached", |ui| fixed(ui, "Never"));

    group(ui, "Developer");
    switch_row(
        ui,
        &mut a.implementation_status,
        "Mark unfinished controls",
        "Underline each control by whether it is wired up: green working; red, amber and grey are P0, P1 and P2",
    );
    setting(ui, "Libraries", &view.tables, |_| ());
    note(ui, "Set LITOR_LDRAW_EXTRA to change or disable the extra libraries.");
}

/// The card. Returns whether Copy was pressed.
fn diagnostics_card(ui: &mut Ui, card: &Diagnostics) -> bool {
    let mut copy = false;
    egui::Frame::NONE
        .stroke(Stroke::new(1.0, theme::HAIRLINE))
        .corner_radius(theme::radius::BAR)
        .inner_margin(Margin::symmetric(16, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.horizontal(|ui| {
                ui.label(muted(&format!("Diagnostics · {}", card.title)));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    copy = ui
                        .add(ultima_egui::Button::new("Copy").ghost().leading_icon(lucide::COPY).size(ultima_egui::Size::Sm))
                        .tip("As text, to paste into an issue")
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
                            let ink = if cell.warn { theme::WARN } else { theme::INK };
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
        assert_eq!(seen.len(), 11);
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
            title: "Gao Icarus".into(),
            cells: vec![Cell { label: "Renderer", value: "361 draw calls".into(), warn: false }],
        };
        let text = card.to_text();
        assert!(text.contains("Gao Icarus"));
        assert!(text.contains("Renderer: 361 draw calls"));
    }
}
