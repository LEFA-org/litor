//! POSE's bottom tab: the saved poses, as cards.
//!
//! The rest pose comes first and is always there; then each saved pose, with
//! its picture, its name and a line under it. The pose in hand has the
//! selected fill and the orange edge, and a small amber dot when it has
//! changed since it was saved.
//!
//! The tab row's right end says which pose is in hand and holds the three
//! things to do with it: Compare, Save as new… and Save pose, the screen's one
//! primary button.

use egui::{Align2, Rect, Sense, Stroke, Ui, vec2};
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::kit::{self, Tip};

/// A card.
const CARD: egui::Vec2 = vec2(216.0, 72.0);

/// One card in the strip.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PoseCard {
    pub name: String,
    /// "Edited · 6 joints", "Saved Nov 26", "As built".
    pub meta: String,
    pub thumb: Option<egui::TextureId>,
    /// The pose in hand.
    pub current: bool,
    /// In hand, and changed since it was saved.
    pub dirty: bool,
    /// The saved pose this is, by index; `None` for the rest pose.
    pub index: Option<usize>,
    pub note: String,
}

/// One saved pose against the pose in hand, for Compare.
#[derive(Debug, Clone, PartialEq)]
pub struct Comparison {
    pub name: String,
    /// "6 joints differ · widest: Right wing joint Tilt 0° vs 24°".
    pub line: String,
}

/// What the tab row's right end shows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Bar {
    /// "Takeoff · unsaved changes".
    pub status: String,
    /// Why Save pose cannot run, if it cannot.
    pub save_blocked: Option<&'static str>,
    /// Why Save as new… cannot run, if it cannot.
    pub save_as_blocked: Option<&'static str>,
    pub compare: Vec<Comparison>,
    /// Every saved pose's name, so Save as new… can refuse one taken.
    pub names: Vec<String>,
}

/// What the tab asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum LibraryAction {
    /// Back to the pose the model was built in.
    Rest,
    Load(usize),
    Rename(usize, String),
    Duplicate(usize),
    Delete(usize),
    Note(usize, String),
    /// Save over the pose in hand.
    Save,
    /// Save under a new name.
    SaveAs(String),
}

/// The strip of cards. `hovered` is set to the saved pose under the pointer,
/// which the viewport shows while it is; `rename` is the name being typed in
/// a card's menu.
pub fn cards(ui: &mut Ui, cards: &[PoseCard], hovered: &mut Option<usize>, rename: &mut String) -> Option<LibraryAction> {
    let mut action = None;
    egui::ScrollArea::horizontal().id_salt("litor.bottom.poses").show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = theme::space::MD;
            for card in cards {
                let response = card_ui(ui, card);
                if response.hovered() {
                    *hovered = card.index;
                }
                if response.clicked() && !(card.current && !card.dirty) {
                    action = Some(match card.index {
                        Some(index) => LibraryAction::Load(index),
                        None => LibraryAction::Rest,
                    });
                }
                if let Some(index) = card.index {
                    let mut note = card.note.clone();
                    ultima_egui::context_menu(&response, 260.0, |ui| {
                        // The menu's width is only where it starts: a field
                        // asking for all the width there is grew it a little
                        // every frame until it spanned the window.
                        ui.set_width(260.0);
                        ui.spacing_mut().item_spacing.y = theme::space::XS;
                        theme::label(ui, t("Name"));
                        if rename.is_empty() {
                            rename.clone_from(&card.name);
                        }
                        let field = ui.add(kit::TextEdit::singleline(rename).desired_width(ui.available_width()));
                        crate::ui::name(&field, t("Pose name"));
                        let can = !rename.trim().is_empty() && rename.trim() != card.name;
                        if ui
                            .add(ultima_egui::MenuItem::new(t("Rename")).icon(lucide::PENCIL).enabled(can))
                            .disabled_tip(t("Type a new name first"))
                            .clicked()
                        {
                            action = Some(LibraryAction::Rename(index, rename.trim().to_owned()));
                            rename.clear();
                            ui.close();
                        }
                        if ui.add(ultima_egui::MenuItem::new(t("Duplicate")).icon(lucide::COPY)).clicked() {
                            action = Some(LibraryAction::Duplicate(index));
                            ui.close();
                        }
                        if ui.add(ultima_egui::MenuItem::new(t("Delete")).icon(lucide::TRASH_2).danger()).clicked() {
                            action = Some(LibraryAction::Delete(index));
                            ui.close();
                        }
                        ultima_egui::menu_separator(ui);
                        theme::label(ui, t("Note"));
                        let edit = ui.add(
                            kit::TextEdit::multiline(&mut note)
                                .hint_text(t("A note about this pose"))
                                .desired_rows(2)
                                .desired_width(ui.available_width()),
                        );
                        crate::ui::name(&edit, t("Pose note"));
                        if edit.lost_focus() && note != card.note {
                            action = Some(LibraryAction::Note(index, note.clone()));
                        }
                    });
                }
            }
            if cards.iter().all(|c| c.index.is_none()) {
                ui.add_space(theme::space::MD);
                crate::ui::hint(ui, t("Turn a joint, then Save pose: saved poses wait here, one click away."));
            }
        });
    });
    action
}

/// One card: a picture or an icon tile, the name with the dirty dot, and the
/// line under it.
fn card_ui(ui: &mut Ui, card: &PoseCard) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(CARD, Sense::click());
    let fill = match (card.current, response.hovered()) {
        (true, true) => theme::pressed(),
        (true, false) => theme::selected(),
        (false, true) => theme::hover(),
        (false, false) => theme::raised(),
    };
    let edge = if card.current { theme::accent() } else { theme::hairline_colour() };
    ui.painter().rect(rect, theme::radius::CARD, fill, Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let inner = rect.shrink(theme::space::MD);
    let picture = Rect::from_min_size(inner.min, vec2(inner.height() * 16.0 / 9.0, inner.height()));
    match card.thumb {
        Some(texture) => {
            egui::Image::new((texture, picture.size())).corner_radius(theme::radius::SWATCH).paint_at(ui, picture);
        }
        None => {
            ui.painter().rect_filled(picture, theme::radius::SWATCH, theme::slot());
            ui.painter().text(
                picture.center(),
                Align2::CENTER_CENTER,
                lucide::PERSON_STANDING,
                ultima_egui::icon_font(theme::metric::ICON_LG),
                theme::ink_muted(),
            );
        }
    }
    let left = picture.right() + theme::space::MD;
    let width = (inner.right() - left).max(0.0);
    let dot = if card.dirty { theme::space::MD + theme::space::XS } else { 0.0 };
    let title = theme::fitted(ui, &card.name, (width - dot).max(0.0), theme::ink());
    let under = theme::fitted(ui, &card.meta, width, theme::ink_muted());
    let top = inner.center().y - (title.size().y + under.size().y + theme::space::XXS) / 2.0;
    let title_size = title.size();
    ui.painter().galley(egui::pos2(left, top), title, theme::ink());
    if card.dirty {
        ui.painter().circle_filled(egui::pos2(left + title_size.x + theme::space::SM + 3.0, top + title_size.y / 2.0), 3.0, theme::warn());
    }
    ui.painter().galley(egui::pos2(left, top + title_size.y + theme::space::XXS), under, theme::ink_muted());
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
    }
    let label = if card.dirty { tf("{name} · unsaved changes", &[("name", &card.name)]) } else { card.name.clone() };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, card.current, &label));
    let tip = match (card.index, card.note.is_empty()) {
        (None, _) => t("The pose the model was built in").to_owned(),
        (Some(_), true) => t("Point to preview it in the viewport · click to use it · right-click for more").to_owned(),
        (Some(_), false) => card.note.clone(),
    };
    response.on_hover_cursor(egui::CursorIcon::PointingHand).tip(tip)
}

/// The tab row's right end, inside `rect`: the status, Compare, Save as new…
/// and Save pose, from the right.
pub fn bar(ui: &mut Ui, rect: Rect, bar: &Bar, save_as: &mut String) -> Option<LibraryAction> {
    let mut action = None;
    let mut child = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(egui::Layout::right_to_left(egui::Align::Center)),
    );
    let ui = &mut child;
    ui.spacing_mut().item_spacing.x = theme::space::SM;

    let save = ui
        .add(
            ultima_egui::Button::new(t("Save pose"))
                .primary()
                .size(ultima_egui::Size::Sm)
                .leading_icon(lucide::CHECK)
                .enabled(bar.save_blocked.is_none()),
        )
        .tip(t("Store the angles over the pose in hand. The model does not change."))
        .disabled_tip(bar.save_blocked.unwrap_or_default());
    if save.clicked() {
        action = Some(LibraryAction::Save);
    }

    let save_new = ui
        .add(ultima_egui::Button::new(t("Save as new…")).secondary().size(ultima_egui::Size::Sm).enabled(bar.save_as_blocked.is_none()))
        .tip(t("Keep the pose in hand under a new name"))
        .disabled_tip(bar.save_as_blocked.unwrap_or_default());
    ultima_egui::popover(&save_new, 260.0, |ui| {
        theme::label(ui, t("Name"));
        if save_as.is_empty() {
            *save_as = tf("Pose {n}", &[("n", &(bar.names.len() + 1))]);
        }
        let field = ui.add(kit::TextEdit::singleline(save_as).desired_width(f32::INFINITY));
        crate::ui::name(&field, t("New pose name"));
        let name = save_as.trim().to_owned();
        let why = if name.is_empty() {
            Some(t("Give the pose a name first"))
        } else if bar.names.contains(&name) {
            Some(t("A pose has that name already"))
        } else {
            None
        };
        let enter = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if ui
            .add(ultima_egui::Button::new(t("Save")).secondary().size(ultima_egui::Size::Sm).enabled(why.is_none()))
            .disabled_tip(why.unwrap_or_default())
            .clicked()
            || (enter && why.is_none())
        {
            action = Some(LibraryAction::SaveAs(name));
            save_as.clear();
            ui.close();
        }
    });

    let compare = ui
        .add(
            ultima_egui::Button::new(t("Compare"))
                .ghost()
                .size(ultima_egui::Size::Sm)
                .leading_icon(lucide::GIT_COMPARE)
                .enabled(!bar.compare.is_empty()),
        )
        .tip(t("How the pose in hand differs from each saved one"))
        .disabled_tip(t("Save a pose first: there is nothing to compare with"));
    ultima_egui::dropdown_menu(&compare, 340.0, |ui| {
        ui.spacing_mut().item_spacing.y = theme::space::SM;
        theme::label(ui, t("The pose in hand against"));
        for row in &bar.compare {
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XXS;
                ui.label(egui::RichText::new(&row.name).size(theme::text::BODY).color(theme::ink()));
                crate::ui::hint(ui, &row.line);
            });
        }
    });

    if !bar.status.is_empty() {
        let room = ui.available_width() - theme::space::MD;
        if room > 48.0 {
            let galley = theme::fitted(ui, &bar.status, room, theme::ink_muted());
            let (spot, response) = ui.allocate_exact_size(galley.size(), Sense::hover());
            ui.painter().galley(spot.min, galley, theme::ink_muted());
            let status = bar.status.clone();
            response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &status));
        }
    }
    action
}
