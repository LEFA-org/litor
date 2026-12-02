//! BUILD's steps: the strip of cards in the bottom panel, the step's sheet in
//! the right dock, the chip under the model and the playback bar.
//!
//! A step is build order — "which parts have appeared by now" — and nothing
//! else. Moving a part between steps never moves the part.
//!
//! Drawn to the INS frames: grey chrome, the accent only on the step that is
//! current, words at 12 or more. This file draws; `app/steps_panel.rs` reads
//! the model and acts on what comes back. Nothing here reads the model, so a
//! test can drive every piece with plain data: see `tests/steps_ui.rs`.

use egui::{Align2, Rect, Response, RichText, Sense, Shape, Stroke, StrokeKind, Ui, pos2, vec2};
use litor_model::StepId;
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::kit::Tip;

/// A card in the strip.
pub const CARD_WIDTH: f32 = 112.0;
/// The shortest a card gets; the panel's default height gives it a little more.
const CARD_HEIGHT: f32 = 104.0;
const CARD_TALLEST: f32 = 128.0;
/// A part's picture on a card.
pub const THUMB: f32 = 28.0;
/// How many of those a card shows.
pub const THUMBS: usize = 3;
/// The playback bar's row of ticks, one per step.
const TICKS_WIDTH: f32 = 320.0;
const TICK_HEIGHT: f32 = 4.0;

/// The line over the viewport while the build plays.
pub const PLAYING: &str = "Playing · new parts appear one step at a time · Esc to stop";
/// The same line while it is paused.
pub const PAUSED: &str = "Paused · Esc to stop";

// ---------------------------------------------------------------------------
// words
// ---------------------------------------------------------------------------

/// "1 part", "31 parts".
pub fn parts(n: usize) -> String {
    plural(n, "{n} part", "{n} parts")
}

/// The name a builder gave a step, or nothing when it still has the one it
/// was made with ("Step 4" on the fourth step says nothing twice).
pub fn own_name(number: usize, name: &str) -> Option<&str> {
    let name = name.trim();
    // The default is "Step 4" in English and its translation otherwise; a
    // step made in either language still has the name it was made with.
    let default = name == format!("Step {number}") || name == tf("Step {n}", &[("n", &number)]);
    (!name.is_empty() && !default).then_some(name)
}

/// "Step 8 · Upper body", or "Step 8" for a step without a name of its own.
pub fn step_title(number: usize, name: &str) -> String {
    match own_name(number, name) {
        Some(name) => tf("Step {n} · {name}", &[("n", &number), ("name", &name)]),
        None => tf("Step {n}", &[("n", &number)]),
    }
}

/// The chip under the model while a step is open: what it adds, and what
/// happens to the steps after it. `later` is `None` on the last step, and
/// otherwise whether those are ghosted (rather than hidden).
pub fn chip_text(number: usize, adds: usize, later: Option<bool>) -> String {
    let head = tf("+{parts} in step {number}", &[("parts", &parts(adds)), ("number", &number)]);
    match later {
        Some(true) => tf("{head} · later steps ghosted", &[("head", &head)]),
        Some(false) => tf("{head} · later steps hidden", &[("head", &head)]),
        None => head,
    }
}

/// Where a dragged card lands, as an index into the list once the card has
/// left its own place. `over` is the card it was dropped on, `after` whether
/// on that card's right half.
pub fn drop_index(from: usize, over: usize, after: bool) -> usize {
    let slot = over + usize::from(after);
    if slot > from { slot - 1 } else { slot }
}

// ---------------------------------------------------------------------------
// the tab row
// ---------------------------------------------------------------------------

/// What the Steps tab's buttons in the tab row asked for.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct TabActions {
    pub add: bool,
    pub move_here: bool,
    pub play: bool,
    pub generate: bool,
}

/// Add step, Generate steps, Move selection here and Play, laid out right to left — the
/// caller hands a `ui` whose layout already runs that way, ending at the
/// panel's chevron. Each greyed-out one says why.
pub fn tab_actions(ui: &mut Ui, move_blocked: Option<&str>, play_blocked: Option<&str>) -> TabActions {
    let mut out = TabActions::default();
    ui.spacing_mut().item_spacing.x = theme::space::XS;
    let sm = ultima_egui::Size::Sm;
    out.play = ui
        .add_enabled(
            play_blocked.is_none(),
            ultima_egui::Button::new(t("Play")).ghost().leading_icon(lucide::PLAY).size(sm),
        )
        .tip(t("Play the build one step at a time"))
        .disabled_tip(play_blocked.unwrap_or_default())
        .clicked();
    out.move_here = ui
        .add_enabled(move_blocked.is_none(), ultima_egui::Button::new(t("Move selection here")).ghost().size(sm))
        .tip(t("Put the selected parts in the current step. They stay where they are in the model."))
        .disabled_tip(move_blocked.unwrap_or_default())
        .clicked();
    out.generate = ui
        .add(ultima_egui::Button::new(t("Generate steps…")).ghost().leading_icon(lucide::WAND_SPARKLES).size(sm))
        .tip(t("Work the steps out from how the parts hold each other, and preview them before they change"))
        .clicked();
    out.add = ui
        .add(ultima_egui::Button::new(t("Add step")).secondary().leading_icon(lucide::PLUS).size(sm))
        .tip(t("Add a step at the end of the build"))
        .clicked();
    out
}

// ---------------------------------------------------------------------------
// the strip
// ---------------------------------------------------------------------------

/// One step, as its card shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct StepCard {
    pub id: StepId,
    pub name: String,
    /// How many parts the step brings in.
    pub adds: usize,
    /// Pictures of the parts it brings in most of, at most [`THUMBS`]; `None`
    /// for one not drawn yet.
    pub thumbs: Vec<Option<egui::TextureId>>,
    /// The step being worked in.
    pub current: bool,
}

/// What the strip asked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StripAction {
    /// A card was clicked.
    Select(StepId),
    /// A card was dragged to another place in the build order.
    Move { step: StepId, to: usize },
    /// Remove a step; its parts go to the step before it.
    Remove(StepId),
    /// The dashed card at the end.
    Add,
    /// Generate steps…, from a card's menu.
    Generate,
}

/// What a dragged card carries.
#[derive(Debug, Clone, Copy)]
struct DraggedStep {
    id: StepId,
    from: usize,
}

/// The steps side by side, a dashed "Add" card at the end. A card is dragged
/// to reorder, clicked to open, and right-clicked to move or remove.
///
/// `reveal` scrolls the strip to the current card: the caller asks once each
/// time the current step changes, so the strip follows Prev and Next and the
/// playback without fighting a builder who scrolls it.
pub fn strip(ui: &mut Ui, cards: &[StepCard], reveal: bool) -> Option<StripAction> {
    let mut action = None;
    let height = ui.available_height().clamp(CARD_HEIGHT, CARD_TALLEST);
    let dragging = egui::DragAndDrop::payload::<DraggedStep>(ui.ctx());
    let last = cards.len().saturating_sub(1);
    egui::ScrollArea::horizontal()
        .id_salt("litor.steps.strip")
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                for (index, card) in cards.iter().enumerate() {
                    let response = step_card(ui, index + 1, card, height);
                    if reveal && card.current {
                        response.scroll_to_me(Some(egui::Align::Center));
                    }
                    response.dnd_set_drag_payload(DraggedStep { id: card.id, from: index });
                    if let Some(held) = &dragging
                        && held.id != card.id
                        && let Some(pointer) = ui.ctx().pointer_interact_pos()
                        && response.contains_pointer()
                    {
                        let after = pointer.x > response.rect.center().x;
                        let x = if after {
                            response.rect.right() + theme::space::MD / 2.0
                        } else {
                            response.rect.left() - theme::space::MD / 2.0
                        };
                        ui.painter().vline(x, response.rect.y_range(), Stroke::new(2.0, theme::accent()));
                        if let Some(dropped) = response.dnd_release_payload::<DraggedStep>() {
                            let to = drop_index(dropped.from, index, after);
                            if to != dropped.from {
                                action = Some(StripAction::Move { step: dropped.id, to });
                            }
                        }
                    }
                    ultima_egui::context_menu(&response, 220.0, |ui| {
                        if ui
                            .add_enabled(index > 0, ultima_egui::MenuItem::new(t("Move earlier")))
                            .disabled_tip(t("Already the first step"))
                            .clicked()
                        {
                            action = Some(StripAction::Move { step: card.id, to: index - 1 });
                            ui.close();
                        }
                        if ui
                            .add_enabled(index < last, ultima_egui::MenuItem::new(t("Move later")))
                            .disabled_tip(t("Already the last step"))
                            .clicked()
                        {
                            action = Some(StripAction::Move { step: card.id, to: index + 1 });
                            ui.close();
                        }
                        ultima_egui::menu_separator(ui);
                        if ui.add(ultima_egui::MenuItem::new(t("Generate steps…")).icon(lucide::WAND_SPARKLES)).clicked() {
                            action = Some(StripAction::Generate);
                            ui.close();
                        }
                        if ui
                            .add_enabled(cards.len() > 1, ultima_egui::MenuItem::new(t("Remove step")).icon(lucide::TRASH_2))
                            .tip(t("Its parts go to the step before it. No part is deleted."))
                            .disabled_tip(t("A build keeps at least one step"))
                            .clicked()
                        {
                            action = Some(StripAction::Remove(card.id));
                            ui.close();
                        }
                    });
                    if response.clicked() {
                        action = Some(StripAction::Select(card.id));
                    }
                }
                if add_card(ui, height).clicked() {
                    action = Some(StripAction::Add);
                }
            });
        });
    if let Some(held) = dragging {
        drag_label(ui, &tf("Step {n}", &[("n", &(held.from + 1))]));
    }
    action
}

/// One step's card: its number and name, pictures of what it adds, and how
/// many parts that is. The current one has the selected fill and the accent
/// edge, and its number in the accent.
fn step_card(ui: &mut Ui, number: usize, card: &StepCard, height: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(CARD_WIDTH, height), Sense::click_and_drag());
    let title = step_title(number, &card.name);
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, card.current, &title));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let painter = ui.painter();
    let fill = if card.current {
        theme::selected()
    } else if response.hovered() {
        theme::hover()
    } else {
        theme::raised()
    };
    let edge = if card.current { Stroke::new(1.0, theme::accent()) } else { Stroke::NONE };
    painter.rect(rect, theme::radius::CARD, fill, edge, StrokeKind::Inside);
    let inner = rect.shrink(theme::space::XL);

    // The number, then the name. A step still called "Step 4" reads as
    // "Step 4", not "4 Step 4".
    let label = egui::FontId::proportional(theme::text::LABEL);
    let number_ink = if card.current { theme::accent() } else { theme::ink_muted() };
    let mut job = egui::text::LayoutJob::default();
    let text_format = |colour| egui::TextFormat { font_id: label.clone(), color: colour, ..Default::default() };
    match own_name(number, &card.name) {
        Some(name) => {
            job.append(&number.to_string(), 0.0, text_format(number_ink));
            job.append(name, theme::space::SM, text_format(theme::ink()));
        }
        None => {
            // "Step 4" in English, "4단계" in Korean: the words around the
            // number in the ink, the number in its own.
            let template = t("Step {n}");
            let (before, after) = template.split_once("{n}").unwrap_or((template, ""));
            let (before, after) = (before.trim_end(), after.trim_start());
            if !before.is_empty() {
                job.append(before, 0.0, text_format(theme::ink()));
            }
            let gap = if before.is_empty() { 0.0 } else { theme::space::XS };
            job.append(&number.to_string(), gap, text_format(number_ink));
            if !after.is_empty() {
                let gap = if template.contains("} ") { theme::space::XS } else { 0.0 };
                job.append(after, gap, text_format(theme::ink()));
            }
        }
    }
    job.wrap = egui::text::TextWrapping { max_width: inner.width(), max_rows: 1, break_anywhere: true, ..Default::default() };
    let galley = painter.layout_job(job);
    let name_h = galley.size().y;
    painter.galley(inner.min, galley, theme::ink());

    // What it adds: a few pictures, then the count.
    let mut x = inner.left();
    let top = inner.top() + name_h + theme::space::MD;
    for thumb in card.thumbs.iter().take(THUMBS) {
        let at = Rect::from_min_size(pos2(x, top), egui::Vec2::splat(THUMB));
        match thumb {
            Some(texture) => {
                painter.rect_filled(at, theme::radius::SWATCH, theme::canvas());
                painter.image(*texture, at, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), egui::Color32::WHITE);
            }
            None => {
                painter.rect_filled(at, theme::radius::SWATCH, theme::slot());
            }
        }
        x += THUMB + theme::space::XS;
    }
    let count = if card.adds == 0 { t("nothing yet").to_owned() } else { tf("+{parts}", &[("parts", &parts(card.adds))]) };
    let count = painter.layout_no_wrap(count, label.clone(), theme::ink_muted());
    let count_top = if card.thumbs.is_empty() { top } else { top + THUMB + theme::space::MD };
    painter.galley(pos2(inner.left(), count_top.min(inner.bottom() - count.size().y)), count, theme::ink_muted());

    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
    }
    response.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// The dashed card at the end of the strip.
fn add_card(ui: &mut Ui, height: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(vec2(CARD_WIDTH, height), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("Add")));
    if ui.is_rect_visible(rect) {
        if response.hovered() {
            ui.painter().rect_filled(rect, theme::radius::CARD, theme::hover());
        }
        dashed_rect(ui, rect, theme::edge());
        let ink = if response.hovered() { theme::ink() } else { theme::ink_muted() };
        let galley =
            ui.painter().layout_no_wrap(t("Add").to_owned(), egui::FontId::proportional(theme::text::BODY), ink);
        let icon = theme::metric::ICON_SM;
        let width = icon + theme::space::XS + galley.size().x;
        let left = rect.center().x - width / 2.0;
        ui.painter().text(
            pos2(left + icon / 2.0, rect.center().y),
            Align2::CENTER_CENTER,
            lucide::PLUS,
            ultima_egui::icon_font(icon),
            ink,
        );
        ui.painter().galley(pos2(left + icon + theme::space::XS, rect.center().y - galley.size().y / 2.0), galley, ink);
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
        }
    }
    response.tip(t("Add a step at the end of the build")).on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// A 1 px dashed outline.
fn dashed_rect(ui: &Ui, rect: Rect, colour: egui::Color32) {
    let r = rect.shrink(0.5);
    let path = [r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom(), r.left_top()];
    ui.painter().extend(Shape::dashed_line(&path, Stroke::new(1.0, colour), 4.0, 3.0));
}

/// The step being dragged, beside the pointer.
fn drag_label(ui: &Ui, text: &str) {
    let Some(pointer) = ui.ctx().pointer_interact_pos() else { return };
    let painter =
        ui.ctx().layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("litor.steps.drag")));
    let galley = painter.layout_no_wrap(text.to_owned(), egui::FontId::proportional(theme::text::LABEL), theme::ink());
    let rect = Rect::from_min_size(
        pointer + vec2(theme::space::XL, theme::space::XS),
        galley.size() + vec2(theme::space::MD * 2.0, theme::space::XS * 2.0),
    );
    painter.rect(rect, theme::radius::CARD, theme::raised(), Stroke::new(1.0, theme::edge()), StrokeKind::Inside);
    painter.galley(rect.min + vec2(theme::space::MD, theme::space::XS), galley, theme::ink());
}

/// The panel when the whole build is one step: what that means, and the way
/// to split it: Add step, or Generate steps once there is something to
/// split.
pub fn one_step(ui: &mut Ui, parts_in_it: usize) -> Option<StripAction> {
    let mut action = None;
    egui::Frame::NONE
        .fill(theme::raised())
        .corner_radius(theme::radius::CARD)
        .inner_margin(egui::Margin::same(theme::space::XL as i8))
        .show(ui, |ui| {
            ui.set_max_width(440.0);
            ui.spacing_mut().item_spacing.y = theme::space::SM;
            let title = if parts_in_it == 0 {
                t("One step, with nothing in it yet").to_owned()
            } else {
                tf("All {parts} are in one step", &[("parts", &parts(parts_in_it))])
            };
            ui.label(RichText::new(title).size(theme::text::BODY).color(theme::ink()));
            ui.add(
                egui::Label::new(
                    RichText::new(t(
                        "Split the build into steps to check it in order, play it back, and make instructions later.",
                    ))
                    .size(theme::text::LABEL)
                    .color(theme::ink_muted()),
                )
                .wrap(),
            );
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if ui
                    .add(
                        ultima_egui::Button::new(t("Add step"))
                            .secondary()
                            .leading_icon(lucide::PLUS)
                            .size(ultima_egui::Size::Sm),
                    )
                    .tip(t("Add a second step. Parts placed from then on go into it."))
                    .clicked()
                {
                    action = Some(StripAction::Add);
                }
                if parts_in_it > 1
                    && ui
                        .add(
                            ultima_egui::Button::new(t("Generate steps…"))
                                .ghost()
                                .leading_icon(lucide::WAND_SPARKLES)
                                .size(ultima_egui::Size::Sm),
                        )
                        .tip(t("Work the steps out from how the parts hold each other, and preview them before they change"))
                        .clicked()
                {
                    action = Some(StripAction::Generate);
                }
            });
        });
    action
}

// ---------------------------------------------------------------------------
// the step's sheet, in the right dock
// ---------------------------------------------------------------------------

/// The current step, as the right dock edits it.
pub struct Sheet<'a> {
    /// Its place in the build, from 1.
    pub number: usize,
    /// The name box's own text.
    pub name: &'a mut String,
    pub adds: usize,
    /// Parts in the model by the end of this step.
    pub so_far: usize,
    /// `None` without a saved view; otherwise the view's picture, when drawn.
    pub view: Option<Option<egui::TextureId>>,
    /// Settings ▸ Steps: later steps ghosted (rather than hidden).
    pub later_ghosted: &'a mut bool,
    /// Settings ▸ Steps: what the step adds is marked.
    pub highlight_new: &'a mut bool,
    /// The note box's own text.
    pub note: &'a mut String,
    /// More than one step, so this one can go.
    pub can_remove: bool,
}

/// What the sheet asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SheetAction {
    /// The name box changed.
    Rename,
    /// Remember where the camera is now as this step's view.
    UpdateView,
    /// Forget the step's view.
    ClearView,
    /// The note box was left.
    Note,
    /// One of the two switches changed.
    Show,
    /// Select every part the step adds.
    SelectParts,
    /// Remove the step; its parts go to the step before.
    Remove,
}

/// The step's sheet: a header, the name, the saved view, how the viewport
/// shows it, and a note.
pub fn sheet(ui: &mut Ui, sheet: Sheet<'_>) -> Option<SheetAction> {
    use crate::ui::inspector::group_label;
    let mut action = None;
    let sm = ultima_egui::Size::Sm;

    // Header.
    ui.label(
        RichText::new(step_title(sheet.number, sheet.name))
            .size(theme::text::TITLE)
            .color(theme::ink()),
    );
    ui.label(
        RichText::new(tf(
            "+{parts} · {total} so far",
            &[("parts", &parts(sheet.adds)), ("total", &crate::ui::thousands(sheet.so_far as u64))],
        ))
            .size(theme::text::LABEL)
            .color(theme::ink_muted()),
    );

    group_label(ui, t("Name"));
    if ui
        .add(ultima_egui::TextInput::new(sheet.name).hint(t("Step name")).id_salt("litor.step.name"))
        .changed()
    {
        action = Some(SheetAction::Rename);
    }

    group_label(ui, t("View"));
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        let picture = vec2(96.0, 54.0);
        let (rect, _) = ui.allocate_exact_size(picture, Sense::hover());
        match sheet.view {
            Some(Some(texture)) => {
                egui::Image::new((texture, picture)).corner_radius(theme::radius::SWATCH).paint_at(ui, rect);
            }
            Some(None) => {
                ui.painter().rect_filled(rect, theme::radius::SWATCH, theme::slot());
            }
            None => {
                dashed_rect(ui, rect, theme::edge());
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    lucide::CAMERA,
                    ultima_egui::icon_font(theme::metric::ICON),
                    theme::ink_muted(),
                );
            }
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            let saved = sheet.view.is_some();
            let label = if saved { t("Update from view") } else { t("Save this view") };
            if ui
                .add(ultima_egui::Button::new(label).secondary().size(sm))
                .tip(t("Opening this step looks from where the camera is now"))
                .clicked()
            {
                action = Some(SheetAction::UpdateView);
            }
            if ui
                .add_enabled(saved, ultima_egui::Button::new(t("Clear")).ghost().size(sm))
                .tip(t("Forget this step's view"))
                .disabled_tip(t("No view saved · opening this step leaves the camera where it is"))
                .clicked()
            {
                action = Some(SheetAction::ClearView);
            }
        });
    });

    group_label(ui, t("Show"));
    ui.spacing_mut().item_spacing.y = theme::space::MD;
    if ui
        .add(ultima_egui::Switch::new(sheet.later_ghosted, t("Later steps as ghosts")))
        .tip(t("Off hides them. For every step: Settings · Steps."))
        .changed()
    {
        action = Some(SheetAction::Show);
    }
    if ui
        .add(ultima_egui::Switch::new(sheet.highlight_new, t("Highlight new parts")))
        .tip(t("Mark what this step adds. For every step: Settings · Steps."))
        .changed()
    {
        action = Some(SheetAction::Show);
    }

    group_label(ui, t("Note"));
    if ui
        .add(ultima_egui::TextArea::new(sheet.note).hint(t("What the builder should know at this step")).rows(3))
        .lost_focus()
    {
        action = Some(SheetAction::Note);
    }

    ui.add_space(theme::space::XL);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        if ui
            .add_enabled(sheet.adds > 0, ultima_egui::Button::new(t("Select its parts")).ghost().size(sm))
            .tip(t("Select every part this step adds"))
            .disabled_tip(t("Nothing in this step yet"))
            .clicked()
        {
            action = Some(SheetAction::SelectParts);
        }
        if ui
            .add_enabled(sheet.can_remove, ultima_egui::Button::new(t("Remove step")).ghost().size(sm))
            .tip(t("Its parts go to the step before it. No part is deleted."))
            .disabled_tip(t("A build keeps at least one step"))
            .clicked()
        {
            action = Some(SheetAction::Remove);
        }
    });
    action
}

// ---------------------------------------------------------------------------
// over the viewport
// ---------------------------------------------------------------------------

/// The frame of a quiet chip over the model.
fn chip_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
}

/// The chip under the model while a step is open. Returns whether its ×
/// (back to the whole model) was clicked.
pub fn step_chip(ui: &mut Ui, text: &str) -> bool {
    let mut close = false;
    chip_frame()
        .inner_margin(egui::Margin { left: theme::space::XL as i8, right: theme::space::XS as i8, top: 2, bottom: 2 })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink()));
                close = ui
                    .add(ultima_egui::IconButton::new(lucide::X, t("Show the whole model")).size(ultima_egui::Size::Sm))
                    .clicked();
            });
        });
    close
}

/// The line at the top of the viewport while the build plays.
pub fn playing_chip(ui: &mut Ui, paused: bool) {
    chip_frame()
        .inner_margin(egui::Margin::symmetric(theme::space::XL as i8, theme::space::SM as i8))
        .show(ui, |ui| {
            ui.label(RichText::new(t(if paused { PAUSED } else { PLAYING })).size(theme::text::LABEL).color(theme::ink()));
        });
}

/// Where the playback is, as its bar shows it.
#[derive(Debug, Clone, PartialEq)]
pub struct PlaybackView<'a> {
    /// The step showing, from 1.
    pub number: usize,
    pub total: usize,
    pub name: &'a str,
    pub adds: usize,
    pub paused: bool,
    /// The last step has had its time: the whole build, in parts.
    pub finished: Option<usize>,
}

/// What the playback bar asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlayAction {
    Previous,
    Pause,
    Resume,
    Next,
    /// A tick was clicked: go to that step, from 0.
    Jump(usize),
    PlayAgain,
    Exit,
}

/// The seconds a step is shown for, as the bar offers them.
pub const SPEEDS: [(f32, &str); 3] = [(0.5, "0.5 s"), (1.0, "1 s"), (2.0, "2 s")];

/// The bar along the bottom of the viewport while the build plays:
/// previous, pause and next; where it is, with a tick per step; how fast;
/// whether it loops; and the way out.
pub fn playback_bar(ui: &mut Ui, view: &PlaybackView<'_>, seconds: &mut f32, looping: &mut bool) -> Option<PlayAction> {
    let mut action = None;
    let sm = ultima_egui::Size::Sm;
    let left = if view.finished.is_some() { theme::space::XL } else { theme::space::XS };
    egui::Frame::NONE
        .fill(theme::panel())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin {
            left: left as i8,
            right: theme::space::XS as i8,
            top: theme::space::XS as i8,
            bottom: theme::space::XS as i8,
        })
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                ui.set_min_height(theme::metric::FIELD + theme::space::XS);
                if let Some(parts_built) = view.finished {
                    let (rect, _) = ui.allocate_exact_size(egui::Vec2::splat(theme::metric::ICON), Sense::hover());
                    ui.painter().text(
                        rect.center(),
                        Align2::CENTER_CENTER,
                        lucide::CIRCLE_CHECK,
                        ultima_egui::icon_font(theme::metric::ICON),
                        theme::ink_muted(),
                    );
                    ui.label(
                        RichText::new(tf(
                            "Built · {steps} steps · {parts}",
                            &[("steps", &view.total), ("parts", &parts(parts_built))],
                        ))
                        .size(theme::text::BODY)
                        .color(theme::ink()),
                    );
                    if ui
                        .add(ultima_egui::Button::new(t("Play again")).secondary().leading_icon(lucide::PLAY).size(sm))
                        .clicked()
                    {
                        action = Some(PlayAction::PlayAgain);
                    }
                    if ui.add(ultima_egui::Button::new(t("Exit")).ghost().size(sm)).tip("Esc").clicked() {
                        action = Some(PlayAction::Exit);
                    }
                    return;
                }

                ui.spacing_mut().item_spacing.x = theme::space::XS;
                if ui
                    .add_enabled(view.number > 1, ultima_egui::IconButton::new(lucide::CHEVRON_LEFT, t("Previous step")).size(sm))
                    .disabled_tip(t("Already the first step"))
                    .clicked()
                {
                    action = Some(PlayAction::Previous);
                }
                let (glyph, name, what) = if view.paused {
                    (lucide::PLAY, t("Resume"), PlayAction::Resume)
                } else {
                    (lucide::PAUSE, t("Pause"), PlayAction::Pause)
                };
                if ui.add(ultima_egui::IconButton::new(glyph, name).secondary().size(sm)).clicked() {
                    action = Some(what);
                }
                if ui
                    .add_enabled(
                        view.number < view.total,
                        ultima_egui::IconButton::new(lucide::CHEVRON_RIGHT, t("Next step")).size(sm),
                    )
                    .disabled_tip(t("Already the last step"))
                    .clicked()
                {
                    action = Some(PlayAction::Next);
                }
                ui.add_space(theme::space::MD);

                ui.vertical(|ui| {
                    ui.spacing_mut().item_spacing.y = theme::space::XS;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        ui.label(
                            RichText::new(tf("Step {n} of {total}", &[("n", &view.number), ("total", &view.total)]))
                                .size(theme::text::BODY)
                                .color(theme::ink()),
                        );
                        let under = match own_name(view.number, view.name) {
                            Some(name) => tf("{name} · +{parts}", &[("name", &name), ("parts", &parts(view.adds))]),
                            None => tf("+{parts}", &[("parts", &parts(view.adds))]),
                        };
                        ui.label(RichText::new(under).size(theme::text::LABEL).color(theme::ink_muted()));
                    });
                    if let Some(index) = ticks(ui, view.number, view.total) {
                        action = Some(PlayAction::Jump(index));
                    }
                });
                ui.add_space(theme::space::XL);

                speed_track(ui, seconds);
                ui.add_space(theme::space::XS);
                ui.add(ultima_egui::Switch::new(looping, t("Loop")));
                ui.add_space(theme::space::XS);
                if ui.add(ultima_egui::Button::new(t("Exit")).ghost().size(sm)).tip("Esc").clicked() {
                    action = Some(PlayAction::Exit);
                }
            });
        });
    action
}

/// One tick per step: those played grey, the one showing in the accent, the
/// ones to come dark. Returns the index of a tick clicked.
fn ticks(ui: &mut Ui, number: usize, total: usize) -> Option<usize> {
    let total = total.max(1);
    let gap = if total > 60 { 1.0 } else { theme::space::XS };
    let width = ((TICKS_WIDTH - gap * (total - 1) as f32) / total as f32).max(1.0);
    let full = width * total as f32 + gap * (total - 1) as f32;
    let (rect, response) = ui.allocate_exact_size(vec2(full, TICK_HEIGHT + theme::space::XS * 2.0), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Slider, true, t("Go to a step")));
    let response = response.tip(t("Click a step to go to it"));
    for index in 0..total {
        let x = rect.left() + index as f32 * (width + gap);
        let tick = Rect::from_min_size(pos2(x, rect.center().y - TICK_HEIGHT / 2.0), vec2(width, TICK_HEIGHT));
        let colour = match (index + 1).cmp(&number) {
            std::cmp::Ordering::Less => theme::ink_muted(),
            std::cmp::Ordering::Equal => theme::accent(),
            std::cmp::Ordering::Greater => theme::edge(),
        };
        ui.painter().rect_filled(tick, theme::radius::SWATCH, colour);
    }
    let picked = response.clicked().then(|| response.interact_pointer_pos()).flatten()?;
    let at = ((picked.x - rect.left()) / (width + gap)).floor().max(0.0) as usize;
    Some(at.min(total - 1))
}

/// 0.5 s · 1 s · 2 s, as a segment track. A time set in Settings that is
/// none of the three leaves none of them chosen.
fn speed_track(ui: &mut Ui, seconds: &mut f32) {
    const PAD: f32 = theme::space::XXS;
    let font = egui::FontId::proportional(theme::text::LABEL);
    let galleys: Vec<_> = SPEEDS
        .iter()
        .map(|(_, label)| ui.painter().layout_no_wrap((*label).to_owned(), font.clone(), theme::ink()))
        .collect();
    let widths: Vec<f32> = galleys.iter().map(|g| g.size().x + 2.0 * theme::space::MD).collect();
    let size = vec2(widths.iter().sum::<f32>() + 2.0 * PAD, theme::metric::SEGMENT + 2.0 * PAD);
    let (track, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(track, theme::radius::FIELD, theme::canvas());
    let mut x = track.left() + PAD;
    for (index, ((value, label), galley)) in SPEEDS.iter().zip(galleys).enumerate() {
        let rect = Rect::from_min_size(pos2(x, track.top() + PAD), vec2(widths[index], theme::metric::SEGMENT));
        x += widths[index];
        let response = ui.interact(rect, ui.scope_id().with(("litor.playback.speed", index)), Sense::click());
        let on = (*seconds - value).abs() < 1e-3;
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, *label));
        let hot = response.hovered();
        if on {
            ui.painter().rect_filled(rect, theme::radius::ITEM, if hot { theme::pressed() } else { theme::selected() });
        } else if hot {
            ui.painter().rect_filled(rect, theme::radius::ITEM, theme::hover());
        }
        let ink = if on || hot { theme::ink() } else { theme::ink_muted() };
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::ITEM);
        }
        if response.tip(tf("Show each step for {time}", &[("time", label)])).clicked() {
            *seconds = *value;
        }
    }
}
