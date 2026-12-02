//! The controls, as Ultima draws them.
//!
//! Every panel used to reach for egui's stock widgets — `ui.button`,
//! `ui.checkbox`, `egui::ComboBox` and the rest. This module is where those
//! calls land now, and each one is drawn by `ultima-egui`:
//!
//! | here | Ultima |
//! |---|---|
//! | [`button`], [`small_button`], [`Button`] | `Button` (secondary), or `MenuItem` inside a menu |
//! | [`selectable_label`], [`selectable_value`], [`Button::selectable`] | `Chip` in a row, `ListItem` in a column, `MenuItem` in a menu |
//! | [`checkbox`] | `Checkbox` |
//! | [`radio_value`] | `Radio` |
//! | [`Slider`] | `Slider` |
//! | [`TextEdit`] | `TextInput`, `TextArea` |
//! | [`ComboBox`] | `Select`'s field and menu |
//! | [`menu_button`] | `Button` (ghost) + `dropdown_menu` |
//! | [`separator`] | `Separator`, or `menu_separator` inside a menu |
//! | [`Tip::tip`] | `tooltip` |
//! | [`progress`] | `Progress` |
//! | [`collapsing`] | `Collapsible` |
//!
//! The signatures stay close to egui's on purpose: a call site changes its
//! path, not its shape, so the move from one to the other is a reading
//! exercise and not a rewrite.
//!
//! Two things Ultima does not have, and how they are covered:
//!
//! * **A value you drag.** Ultima's `NumberStepper` is a quantity box with
//!   plus and minus — the right thing for "how many", the wrong thing for a
//!   camera's yaw or a part's X. [`DragValue`] keeps egui's scrub-to-change
//!   and gives it Ultima's field: the same fill, border, hover and focus.
//! * **A field that must be focused from elsewhere.** `TextInput` names its
//!   inner editor by a salt under its own `Ui`, so nothing outside can ask
//!   for focus on it. [`TextEdit::id`] keeps the editor's id fixed and draws
//!   the same field around it.

use egui::{Response, Stroke, Ui, Widget, WidgetText};
use ultima_egui::tokens::foundation as fd;

use crate::theme;

// ---------------------------------------------------------------------------
// where a control is
// ---------------------------------------------------------------------------

/// Is this `ui` inside a menu, a popup or a combo list?
///
/// The same call means a different control there: "Open…" in a panel is a
/// button, and in the File menu it is a menu item. egui puts menus and
/// popups on the foreground layer and windows on the middle one; a modal
/// dialog is foreground too, so its body marks itself with [`dialog_body`].
fn in_menu(ui: &Ui) -> bool {
    ui.layer_id().order == egui::Order::Foreground && !in_dialog(ui)
}

fn in_dialog(ui: &Ui) -> bool {
    ui.data(|d| d.get_temp::<bool>(dialog_key(ui.layer_id()))).unwrap_or(false)
}

fn dialog_key(layer: egui::LayerId) -> egui::Id {
    egui::Id::unique(("litor.kit.dialog", layer))
}

/// Mark a modal dialog's body as a panel, for [`in_menu`].
pub fn dialog_body(ui: &mut Ui) {
    let key = dialog_key(ui.layer_id());
    ui.data_mut(|d| d.insert_temp(key, true));
}

fn text_of(text: impl Into<WidgetText>) -> String {
    text.into().text().to_owned()
}

// ---------------------------------------------------------------------------
// buttons
// ---------------------------------------------------------------------------

/// A button with words on it.
#[must_use = "add it with ui.add(…)"]
pub struct Button {
    text: String,
    selected: Option<bool>,
    shortcut: Option<String>,
    full_width: bool,
    primary: bool,
    danger: bool,
    list: bool,
}

impl Button {
    pub fn new(text: impl Into<WidgetText>) -> Self {
        Self {
            text: text_of(text),
            selected: None,
            shortcut: None,
            full_width: false,
            primary: false,
            danger: false,
            list: false,
        }
    }

    /// A button that is one of a set, and may be the chosen one.
    pub fn selectable(selected: bool, text: impl Into<WidgetText>) -> Self {
        Self { selected: Some(selected), ..Self::new(text) }
    }

    /// The keys that do the same, shown at the right in a menu.
    /// Written the Mac way, "Cmd+,"; shown the way this platform writes it.
    pub fn shortcut_text(mut self, keys: impl Into<String>) -> Self {
        let keys: String = keys.into();
        self.shortcut = Some(crate::i18n::native(&keys).into_owned());
        self
    }

    /// Ultima's smallest button is the one every button here already is, so
    /// a small button is the same control. (Its ghost variant reads as plain
    /// text in a dock, which a row of actions must not.)
    pub fn small(self) -> Self {
        self
    }

    /// egui's way of saying "as wide as the panel" — any width asks for that.
    pub fn min_size(mut self, size: egui::Vec2) -> Self {
        self.full_width = size.x > 0.0;
        self
    }

    /// egui's "cut the label short" is asked for by the rows of a list, so
    /// here it means exactly that: draw this as a list row.
    pub fn truncate(mut self) -> Self {
        self.list = true;
        self
    }

    pub fn primary(mut self) -> Self {
        self.primary = true;
        self
    }

    pub fn danger(mut self) -> Self {
        self.danger = true;
        self
    }

    pub fn full_width(mut self) -> Self {
        self.full_width = true;
        self
    }
}

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        if in_menu(ui) {
            let mut item = ultima_egui::MenuItem::new(&self.text);
            if let Some(keys) = self.shortcut {
                item = item.hint(keys);
            }
            if let Some(on) = self.selected {
                item = item.selected(on);
            }
            if self.danger {
                item = item.danger();
            }
            return ui.add(item);
        }
        if let Some(on) = self.selected {
            return choice(ui, on, &self.text, self.full_width || self.list);
        }
        let mut button = ultima_egui::Button::new(&self.text)
            .size(ultima_egui::Size::Sm)
            .full_width(self.full_width);
        button = if self.primary {
            button.primary()
        } else if self.danger {
            button.danger()
        } else {
            button.secondary()
        };
        ui.add(button)
    }
}

/// `ui.button(…)`.
pub fn button(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
    ui.add(Button::new(text))
}

/// `ui.small_button(…)`.
pub fn small_button(ui: &mut Ui, text: impl Into<WidgetText>) -> Response {
    ui.add(Button::new(text).small())
}

/// One of a set: a chip when the set runs across, a list row when it runs
/// down, a checked menu item in a menu.
fn choice(ui: &mut Ui, on: bool, text: &str, full_width: bool) -> Response {
    if in_menu(ui) {
        return ui.add(ultima_egui::MenuItem::new(text).selected(on));
    }
    if ui.layout().main_dir().is_horizontal() && !full_width {
        return ui.add(ultima_egui::Chip::new(text, on));
    }
    let response = theme::row(ui, text, on.then_some(theme::selected()), None, None);
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::Button, ui.is_enabled(), on, text)
    });
    response
}

/// One row of a list or a tree — a joint, a shot, an instance — that may be
/// the chosen one. Always a row, whatever the layout around it: a tree
/// indents its rows inside a horizontal layout, and they are still rows.
pub fn list_item(ui: &mut Ui, selected: bool, text: impl Into<WidgetText>) -> Response {
    choice(ui, selected, &text_of(text), true)
}

/// `ui.selectable_label(…)`.
pub fn selectable_label(ui: &mut Ui, selected: bool, text: impl Into<WidgetText>) -> Response {
    choice(ui, selected, &text_of(text), false)
}

/// `ui.selectable_value(…)`.
pub fn selectable_value<T: PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    value: T,
    text: impl Into<WidgetText>,
) -> Response {
    let mut response = selectable_label(ui, *current == value, text);
    if response.clicked() && *current != value {
        *current = value;
        response.mark_changed();
    }
    response
}

/// `ui.radio_value(…)`.
pub fn radio_value<T: PartialEq>(
    ui: &mut Ui,
    current: &mut T,
    value: T,
    text: impl Into<WidgetText>,
) -> Response {
    let mut response = ui.add(ultima_egui::Radio::new(*current == value, text_of(text)));
    if response.clicked() && *current != value {
        *current = value;
        response.mark_changed();
    }
    response
}

/// `ui.checkbox(…)`.
pub fn checkbox(ui: &mut Ui, checked: &mut bool, text: impl Into<WidgetText>) -> Response {
    let text = text_of(text);
    if in_menu(ui) {
        let mut response = ui.add(ultima_egui::MenuItem::new(&text).selected(*checked));
        if response.clicked() {
            *checked = !*checked;
            response.mark_changed();
        }
        return response;
    }
    ui.add(ultima_egui::Checkbox::new(checked, text))
}

/// A checkbox with no words beside it — a column of ticks in a list. `name`
/// is what a screen reader says, and the tooltip.
pub fn tick(ui: &mut Ui, checked: &mut bool, name: &str) -> Response {
    ui.add(ultima_egui::Checkbox::without_label(checked, name)).tip(name)
}

/// `ui.separator()`.
/// A short field a number is typed into, its name before it and its unit
/// after. What is typed applies on Enter or on leaving the box; Esc leaves
/// things as they were. While nobody is typing in it, it shows `seed`, the
/// value as it stands, so it can never show a stale number. Returns the text
/// when it was applied.
pub fn typed_field(ui: &mut Ui, id: egui::Id, name: &str, unit: &str, hint: &str, seed: String) -> Option<String> {
    let typing = ui.memory(|m| m.has_focus(id));
    let mut text = if typing { ui.data_mut(|d| d.get_temp::<String>(id)).unwrap_or(seed) } else { seed };
    let mut applied = None;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        let label = ui.label(egui::RichText::new(name).size(theme::text::BODY).color(theme::ink_muted()));
        let field = ui.add(TextEdit::singleline(&mut text).id(id).hint_text(hint).desired_width(64.0));
        let field = field.labelled_by(label.id);
        ui.label(egui::RichText::new(unit).size(theme::text::BODY).color(theme::ink()));
        let (enter, esc) = ui.input(|i| (i.key_pressed(egui::Key::Enter), i.key_pressed(egui::Key::Escape)));
        if field.has_focus() {
            ui.data_mut(|d| d.insert_temp(id, text.clone()));
            if enter {
                applied = Some(text.clone());
            }
        } else if field.lost_focus() && !esc {
            applied = Some(text.clone());
        }
        if !field.has_focus() {
            ui.data_mut(|d| d.remove::<String>(id));
        }
    });
    applied
}

pub fn separator(ui: &mut Ui) -> Response {
    if in_menu(ui) {
        ultima_egui::menu_separator(ui);
        return ui.response();
    }
    if ui.layout().main_dir().is_horizontal() {
        return ui.add(ultima_egui::Separator::new().vertical().length(theme::metric::ROW - 8.0));
    }
    ui.add(ultima_egui::Separator::new())
}

/// A progress bar, 0 to 1.
pub fn progress(ui: &mut Ui, fraction: f32) -> Response {
    ui.add(ultima_egui::Progress::new(fraction))
}

// ---------------------------------------------------------------------------
// menus
// ---------------------------------------------------------------------------

/// `ui.menu_button(…)`: a ghost button that opens Ultima's dropdown menu.
///
/// Inside a menu it is a submenu instead — Ultima has none, so egui's
/// submenu opens it, framed as Ultima's menus are.
pub fn menu_button<R>(
    ui: &mut Ui,
    text: impl Into<WidgetText>,
    add: impl FnOnce(&mut Ui) -> R,
) -> egui::InnerResponse<Option<R>> {
    let text = text_of(text);
    if in_menu(ui) {
        return ui.menu_button(text, add);
    }
    let trigger = ui.add(
        ultima_egui::Button::new(&text)
            .ghost()
            .size(ultima_egui::Size::Sm),
    );
    let inner = ultima_egui::dropdown_menu(&trigger, 240.0, add).map(|inner| inner.inner);
    egui::InnerResponse::new(inner, trigger)
}

// ---------------------------------------------------------------------------
// the field look, for the two fields Ultima's widgets cannot be
// ---------------------------------------------------------------------------

/// Ultima's field: `bg_field` with `border_default`, `state_hover` and
/// `border_strong` under the pointer, `border_focus` while typing.
fn field_visuals(ui: &mut Ui) {
    let c = ultima_egui::colors(ui.ctx());
    let col = ultima_egui::col;
    let r = theme::radius::FIELD;
    let v = ui.visuals_mut();
    v.extreme_bg_color = col(c.bg_field);
    v.text_edit_bg_color = Some(col(c.bg_field));
    v.selection.stroke = Stroke::new(fd::BORDER_WIDTH_DEFAULT, col(c.border_focus));
    for (state, fill, edge) in [
        (&mut v.widgets.inactive, c.bg_field, c.border_default),
        (&mut v.widgets.hovered, c.state_hover, c.border_strong),
        (&mut v.widgets.active, c.bg_field, c.border_focus),
        (&mut v.widgets.open, c.bg_field, c.border_focus),
    ] {
        state.bg_fill = col(fill);
        state.weak_bg_fill = col(fill);
        state.bg_stroke = Stroke::new(fd::BORDER_WIDTH_DEFAULT, col(edge));
        state.corner_radius = r;
        state.fg_stroke.color = col(c.text_primary);
        state.expansion = 0.0;
    }
    ui.spacing_mut().interact_size.y = theme::metric::ROW;
    ui.spacing_mut().button_padding = egui::vec2(theme::space::MD, theme::space::XS);
}

// ---------------------------------------------------------------------------
// text
// ---------------------------------------------------------------------------

/// `egui::TextEdit`, drawn as Ultima's `TextInput` or `TextArea`.
#[must_use = "add it with ui.add(…)"]
pub struct TextEdit<'t> {
    text: &'t mut String,
    multiline: bool,
    hint: Option<String>,
    width: Option<f32>,
    rows: usize,
    id: Option<egui::Id>,
}

impl<'t> TextEdit<'t> {
    pub fn singleline(text: &'t mut String) -> Self {
        Self { text, multiline: false, hint: None, width: None, rows: 1, id: None }
    }

    pub fn multiline(text: &'t mut String) -> Self {
        Self { multiline: true, rows: 4, ..Self::singleline(text) }
    }

    pub fn hint_text(mut self, hint: impl Into<WidgetText>) -> Self {
        self.hint = Some(text_of(hint));
        self
    }

    /// `f32::INFINITY` is egui's "the rest of the row", as it is here.
    pub fn desired_width(mut self, width: f32) -> Self {
        self.width = width.is_finite().then_some(width);
        self
    }

    pub fn desired_rows(mut self, rows: usize) -> Self {
        self.rows = rows;
        self
    }

    /// A fixed id, so the field can be focused from outside it.
    pub fn id(mut self, id: egui::Id) -> Self {
        self.id = Some(id);
        self
    }

}

impl Widget for TextEdit<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        if self.multiline {
            let mut area = ultima_egui::TextArea::new(self.text).rows(self.rows);
            if let Some(hint) = self.hint {
                area = area.hint(hint);
            }
            if let Some(width) = self.width {
                area = area.width(width);
            }
            return ui.add(area);
        }
        let Some(id) = self.id else {
            let mut input = ultima_egui::TextInput::new(self.text);
            if let Some(hint) = self.hint {
                input = input.hint(hint);
            }
            if let Some(width) = self.width {
                input = input.width(width);
            }
            return ui.add(input);
        };
        // A fixed id: egui's editor in Ultima's field.
        let width = self.width.unwrap_or_else(|| ui.available_width());
        ui.scope(|ui| {
            field_visuals(ui);
            let c = ultima_egui::colors(ui.ctx());
            let mut edit = egui::TextEdit::singleline(self.text)
                .id(id)
                .font(ultima_egui::font(ultima_egui::tokens::typography::B3))
                .margin(egui::Margin::symmetric(10, 0))
                .min_size(egui::vec2(width, fd::SIZE_CONTROL_MD))
                .align(egui::Align2::LEFT_CENTER)
                .desired_width(width);
            if let Some(hint) = self.hint {
                edit = edit.hint_text(
                    egui::RichText::new(hint).color(ultima_egui::col(c.text_tertiary)),
                );
            }
            ui.add(edit)
        })
        .inner
    }
}

// ---------------------------------------------------------------------------
// numbers
// ---------------------------------------------------------------------------

/// `egui::Slider`, drawn as Ultima's slider.
///
/// Ultima's runs on `f32`; anything numeric goes in and comes back out. The
/// words egui put after the rail (`.text`) go before it here, as a caption,
/// and the value with its unit sits after it.
#[must_use = "add it with ui.add(…)"]
pub struct Slider<'v, N: egui::emath::Numeric> {
    value: &'v mut N,
    range: std::ops::RangeInclusive<N>,
    text: String,
    prefix: String,
    suffix: String,
    show_value: bool,
    step: Option<f64>,
}

impl<'v, N: egui::emath::Numeric> Slider<'v, N> {
    pub fn new(value: &'v mut N, range: std::ops::RangeInclusive<N>) -> Self {
        Self {
            value,
            range,
            text: String::new(),
            prefix: String::new(),
            suffix: String::new(),
            show_value: true,
            step: None,
        }
    }

    pub fn text(mut self, text: impl Into<WidgetText>) -> Self {
        self.text = text_of(text);
        self
    }

    pub fn suffix(mut self, suffix: impl ToString) -> Self {
        self.suffix = suffix.to_string();
        self
    }

    pub fn prefix(mut self, prefix: impl ToString) -> Self {
        self.prefix = prefix.to_string();
        self
    }

    pub fn show_value(mut self, show: bool) -> Self {
        self.show_value = show;
        self
    }

    pub fn step_by(mut self, step: f64) -> Self {
        self.step = Some(step);
        self
    }

    /// The rail is linear; a wide range still reaches both ends.
    pub fn logarithmic(self, _on: bool) -> Self {
        self
    }
}

impl<N: egui::emath::Numeric> Widget for Slider<'_, N> {
    fn ui(self, ui: &mut Ui) -> Response {
        let (lo, hi) = (self.range.start().to_f64(), self.range.end().to_f64());
        let step = self.step.unwrap_or(if N::INTEGRAL {
            1.0
        } else {
            // Fine enough to land anywhere a person can see on the rail.
            ((hi - lo) / 1000.0).max(f64::EPSILON)
        });
        let decimals = if N::INTEGRAL || step >= 1.0 {
            0
        } else if step >= 0.1 {
            1
        } else {
            2
        };
        let (prefix, suffix) = (self.prefix.clone(), self.suffix.clone());
        let mut value = self.value.to_f64() as f32;
        let name = if self.text.is_empty() { "value".to_owned() } else { self.text.clone() };
        let mut response = ui
            .vertical(|ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                if !self.text.is_empty() {
                    // Painted, not a label: the slider itself carries the
                    // name, and a second node saying it would be a duplicate.
                    let galley = ui.painter().layout_no_wrap(
                        self.text.clone(),
                        egui::FontId::proportional(theme::text::LABEL),
                        theme::ink_muted(),
                    );
                    let (rect, _) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                    ui.painter().galley(rect.min, galley, theme::ink_muted());
                }
                ui.add(
                    ultima_egui::Slider::new(&mut value, lo as f32..=hi as f32)
                        .step(step as f32)
                        .show_value(self.show_value)
                        .format(move |v| format!("{prefix}{v:.decimals$}{suffix}"))
                        .label(name),
                )
            })
            .inner;
        let next = N::from_f64(value as f64);
        if next.to_f64() != self.value.to_f64() {
            *self.value = next;
            response.mark_changed();
        }
        response
    }
}

/// `egui::DragValue` in Ultima's field. See the module notes for why this is
/// not `NumberStepper`.
#[must_use = "add it with ui.add(…)"]
pub struct DragValue<'v> {
    inner: egui::DragValue<'v>,
}

impl<'v> DragValue<'v> {
    pub fn new<N: egui::emath::Numeric>(value: &'v mut N) -> Self {
        Self { inner: egui::DragValue::new(value) }
    }

    pub fn speed(self, speed: impl Into<f64>) -> Self {
        Self { inner: self.inner.speed(speed) }
    }

    pub fn range<N: egui::emath::Numeric>(self, range: std::ops::RangeInclusive<N>) -> Self {
        Self { inner: self.inner.range(range) }
    }

    pub fn prefix(self, prefix: impl egui::IntoAtoms<'v>) -> Self {
        Self { inner: self.inner.prefix(prefix) }
    }

    pub fn suffix(self, suffix: impl egui::IntoAtoms<'v>) -> Self {
        Self { inner: self.inner.suffix(suffix) }
    }

    pub fn max_decimals(self, decimals: usize) -> Self {
        Self { inner: self.inner.max_decimals(decimals) }
    }
}

impl Widget for DragValue<'_> {
    fn ui(self, ui: &mut Ui) -> Response {
        ui.scope(|ui| {
            field_visuals(ui);
            ui.style_mut().override_font_id =
                Some(ultima_egui::font(ultima_egui::tokens::typography::B3));
            ui.add(self.inner)
        })
        .inner
    }
}

// ---------------------------------------------------------------------------
// choosing one of a list
// ---------------------------------------------------------------------------

/// `egui::ComboBox`, drawn as Ultima's `Select`: the field with a chevron,
/// and the list in Ultima's menu frame.
///
/// Not `Select` itself, because the lists here are not all a value and its
/// options — some tick several, some act on a click — so the body stays a
/// closure, as egui's was. Inside it, [`selectable_value`],
/// [`selectable_label`], [`checkbox`] and [`button`] draw menu items.
#[must_use = "show it with .show_ui(ui, …)"]
pub struct ComboBox {
    id_salt: egui::Id,
    width: Option<f32>,
    selected: String,
    close_on_click: bool,
}

impl ComboBox {
    pub fn from_id_salt(salt: impl std::hash::Hash + std::fmt::Debug) -> Self {
        Self {
            id_salt: egui::Id::unique(("litor.kit.combo", egui::Id::unique(salt))),
            width: None,
            selected: String::new(),
            close_on_click: true,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn selected_text(mut self, text: impl Into<WidgetText>) -> Self {
        self.selected = text_of(text);
        self
    }

    /// Stay open while the list is used — for a list you tick several of.
    pub fn close_behavior(mut self, behavior: egui::PopupCloseBehavior) -> Self {
        self.close_on_click = behavior == egui::PopupCloseBehavior::CloseOnClick;
        self
    }

    pub fn show_ui<R>(self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> egui::InnerResponse<Option<R>> {
        use egui::{Align2, Sense};
        let c = ultima_egui::colors(ui.ctx());
        let col = ultima_egui::col;
        let width = self.width.unwrap_or_else(|| ui.available_width()).min(ui.available_width());
        let height = theme::metric::ROW;
        let id = ui.make_persistent_id(self.id_salt);
        let (_, rect) = ui.allocate_space(egui::vec2(width, height));
        let enabled = ui.is_enabled();
        let response = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
        let selected = self.selected.clone();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, enabled, &selected));
        let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
        let (fill, edge) = if open || response.has_focus() {
            (c.bg_field, c.border_focus)
        } else if enabled && response.hovered() {
            (c.state_hover, c.border_strong)
        } else {
            (c.bg_field, c.border_default)
        };
        let alpha = if enabled { 1.0 } else { fd::STATE_OPACITY_DISABLED };
        let painter = ui.painter();
        painter.rect(
            rect,
            theme::radius::FIELD,
            col(fill).gamma_multiply(alpha),
            Stroke::new(fd::BORDER_WIDTH_DEFAULT, col(edge).gamma_multiply(alpha)),
            egui::StrokeKind::Inside,
        );
        let chevron = if open { ultima_egui::icons::CHEVRON_UP } else { ultima_egui::icons::CHEVRON_DOWN };
        let chevron_x = rect.right() - theme::space::MD - fd::SIZE_ICON_SM / 2.0;
        painter.text(
            egui::pos2(chevron_x, rect.center().y),
            Align2::CENTER_CENTER,
            chevron,
            ultima_egui::icon_font(fd::SIZE_ICON_SM),
            col(c.icon_secondary).gamma_multiply(alpha),
        );
        let text_width = (chevron_x - fd::SIZE_ICON_SM / 2.0 - theme::space::XS) - (rect.left() + theme::space::LG);
        let galley = theme::fitted(ui, &self.selected, text_width.max(0.0), col(c.text_primary));
        ui.painter().galley(
            egui::pos2(rect.left() + theme::space::LG, rect.center().y - galley.size().y / 2.0),
            galley,
            col(c.text_primary).gamma_multiply(alpha),
        );
        let response = if enabled { response.on_hover_cursor(egui::CursorIcon::PointingHand) } else { response };

        let close = if self.close_on_click {
            egui::PopupCloseBehavior::CloseOnClick
        } else {
            egui::PopupCloseBehavior::CloseOnClickOutside
        };
        let inner = egui::Popup::from_toggle_button_response(&response)
            .close_behavior(close)
            .align(egui::RectAlign::BOTTOM_START)
            .gap(4.0)
            .width(width.max(160.0))
            .frame(ultima_egui::popup_frame(ui.ctx()))
            .layout(egui::Layout::top_down_justified(egui::Align::Min))
            .show(|ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                egui::ScrollArea::vertical().max_height(280.0).show(ui, add).inner
            })
            .map(|inner| inner.inner);
        egui::InnerResponse::new(inner, response)
    }
}

// ---------------------------------------------------------------------------
// disclosure
// ---------------------------------------------------------------------------

/// `egui::CollapsingHeader`: a row with a chevron that opens Ultima's
/// `Collapsible` under it.
pub fn collapsing<R>(
    ui: &mut Ui,
    id_salt: impl std::hash::Hash + std::fmt::Debug,
    title: &str,
    default_open: bool,
    add: impl FnOnce(&mut Ui) -> R,
) -> Option<R> {
    let key = egui::Id::unique(("litor.kit.collapsing", &id_salt));
    let mut open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(default_open);
    let chevron = if open { crate::icon::Icon::ChevronDown } else { crate::icon::Icon::ChevronRight };
    let header = theme::row(ui, title, None, Some(chevron), None);
    header.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, open, title));
    if header.clicked() {
        open = !open;
        ui.data_mut(|d| d.insert_temp(key, open));
    }
    ultima_egui::Collapsible::new(("litor.kit.collapsing", id_salt), open)
        .show(ui, add)
        .inner
}

// ---------------------------------------------------------------------------
// tooltips
// ---------------------------------------------------------------------------

/// Ultima's tooltip on a response: [`Tip::tip`] while it can be used,
/// [`Tip::disabled_tip`] while it cannot — egui's `on_hover_text` and
/// `on_disabled_hover_text`.
pub trait Tip: Sized {
    fn tip(self, text: impl Into<WidgetText>) -> Self;
    fn disabled_tip(self, text: impl Into<WidgetText>) -> Self;
}

impl Tip for Response {
    fn tip(self, text: impl Into<WidgetText>) -> Self {
        if self.enabled() {
            ultima_egui::tooltip(&self, text_of(text));
        }
        self
    }

    fn disabled_tip(self, text: impl Into<WidgetText>) -> Self {
        if !self.enabled() {
            ultima_egui::tooltip(&self, text_of(text));
        }
        self
    }
}
