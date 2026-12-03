//! BUILD's left dock, Parts tab: the search field, the one select that says
//! where parts come from, the grid of parts, and the colour section.
//!
//! Drawn from plain data so a test can drive it. The app fills the data in
//! from the catalogue and the preferences (`app/left_dock.rs`).

use egui::{Color32, Rect, Ui, Vec2, pos2, vec2};
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::kit::Tip;

/// Where the grid's parts come from. Categories are not here: a category
/// narrows the whole library, so it is a filter on [`Source::Library`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Source {
    /// Every part in the library, optionally in one category.
    #[default]
    Library,
    /// Parts pinned to favourites.
    Favourites,
    /// Parts picked up lately, then the ones this model uses.
    Recent,
    /// The parts the builder owns.
    Collection,
    /// One of the named palettes, by index.
    Palette(usize),
}

impl Source {
    /// The fixed sources, in the order the menu lists them.
    pub const FIXED: [Self; 4] = [Self::Library, Self::Favourites, Self::Recent, Self::Collection];

    /// Its name in the select. A palette is named by the caller.
    pub fn label(self) -> &'static str {
        match self {
            Self::Library => t("All parts"),
            Self::Favourites => t("Favorites"),
            Self::Recent => t("Recent"),
            Self::Collection => t("Collection"),
            Self::Palette(_) => t("Palette"),
        }
    }
}

/// One line of the source menu.
#[derive(Debug, Clone, PartialEq)]
pub enum MenuEntry<T> {
    /// Something to pick: what it picks, its name, a count at the right, and
    /// whether it is the one in use.
    Item { value: T, label: String, count: Option<String>, on: bool },
    /// A quiet heading over the entries after it.
    Heading(String),
    Separator,
}

/// Ultima's search field, with the hint for the shortcut at its right end.
pub fn search_field(ui: &mut Ui, text: &mut String, hint: &str, keys: &str) -> egui::Response {
    let keys = &*crate::i18n::native(keys);
    let response = ui.add(
        ultima_egui::TextInput::new(text)
            .leading_icon(lucide::SEARCH)
            .hint(hint),
    );
    // The hint goes when something is typed; the name stays.
    crate::ui::name(&response, hint);
    if text.is_empty() && !keys.is_empty() {
        // The keycap sits inside the field's right edge. The field's own
        // response is the text inside it, which ends 11 short of the edge.
        let font = egui::FontId::proportional(theme::text::LABEL);
        let galley = ui.painter().layout_no_wrap(keys.to_owned(), font, theme::ink_muted());
        let size = galley.size() + vec2(theme::space::MD, theme::space::XXS * 2.0);
        let right = response.rect.right() + 11.0 - theme::space::SM;
        let cap = Rect::from_min_size(
            pos2(right - size.x, response.rect.center().y - size.y / 2.0),
            size,
        );
        ui.painter().rect(
            cap,
            theme::radius::SWATCH,
            theme::raised(),
            egui::Stroke::new(1.0, theme::hairline_colour()),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(cap.center() - galley.size() / 2.0, galley, theme::ink_muted());
    }
    response
}

/// The category tree under the select's sources: LDraw's categories in
/// `litor_parts::taxonomy`'s groups. Which node is chosen and which groups
/// are folded open are the caller's, so they last.
pub struct CategoryTree<'a> {
    pub heading: &'a str,
    pub nodes: &'a [ultima_egui::TreeNode],
    /// The chosen node's id, if the library is shown in one.
    pub selected: &'a mut Option<String>,
    /// The groups folded open, by id.
    pub expanded: &'a mut Vec<String>,
}

/// What the select picked.
#[derive(Debug, Clone, PartialEq)]
pub enum Picked<T> {
    /// One of the entries.
    Entry(T),
    /// A place in the tree, by id.
    Node(String),
}

/// The one filter control the Parts tab shows: a field naming the source,
/// and a menu of every source under it. Returns what was picked.
pub fn source_select<T: Clone>(
    ui: &mut Ui,
    id_salt: &str,
    current: &str,
    entries: &[MenuEntry<T>],
) -> Option<T> {
    match source_select_with(ui, id_salt, current, entries, None) {
        Some(Picked::Entry(value)) => Some(value),
        _ => None,
    }
}

/// [`source_select`] with the category tree after the entries. A group
/// picked folds open and leaves the menu open, to go on into it; a leaf
/// picked closes it.
pub fn source_select_with<T: Clone>(
    ui: &mut Ui,
    id_salt: &str,
    current: &str,
    entries: &[MenuEntry<T>],
    tree: Option<CategoryTree<'_>>,
) -> Option<Picked<T>> {
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, theme::metric::FIELD), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let name = current.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &name));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let fill = if response.hovered() { theme::hover() } else { theme::canvas() };
    let edge = if open || response.hovered() { theme::edge() } else { theme::hairline_colour() };
    let painter = ui.painter();
    painter.rect(rect, theme::radius::FIELD, fill, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let icon = Rect::from_center_size(
        pos2(rect.left() + theme::space::LG + theme::metric::ICON_SM / 2.0, rect.center().y),
        Vec2::splat(theme::metric::ICON_SM),
    );
    glyph(painter, icon, lucide::LAYOUT_GRID, theme::ink_muted());
    let chevron = Rect::from_center_size(
        pos2(rect.right() - theme::space::LG - theme::metric::ICON_SM / 2.0, rect.center().y),
        Vec2::splat(theme::metric::ICON_SM),
    );
    glyph(
        painter,
        chevron,
        if open { lucide::CHEVRON_UP } else { lucide::CHEVRON_DOWN },
        theme::ink_muted(),
    );
    let left = icon.right() + theme::space::MD;
    let galley = theme::fitted(ui, current, (chevron.left() - theme::space::SM - left).max(0.0), theme::ink());
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, theme::ink());

    let mut picked = None;
    let mut tree = tree;
    // A group folded open or shut changes the menu's height, and a popup
    // keeps last frame's: one sizing pass lets it fit again.
    let resize_id = egui::Id::unique((id_salt, "litor.parts.tree_resize"));
    let resize = ui.ctx().data_mut(|d| d.remove_temp::<bool>(resize_id)).unwrap_or(false);
    // Ultima's dropdown menu, kept open by a click inside it: a group of the
    // tree folds open in place. The items close it themselves.
    egui::Popup::menu(&response)
        .sizing_pass(resize)
        .frame(ultima_egui::popup_frame(ui.ctx()))
        .style(|s: &mut egui::Style| {
            s.spacing.item_spacing = vec2(0.0, 2.0);
            s.spacing.menu_margin = egui::Margin::same(4);
        })
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .gap(4.0)
        .width(width - 8.0)
        .align(egui::RectAlign::BOTTOM_START)
        .show(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            egui::ScrollArea::vertical()
                .id_salt((id_salt, "menu"))
                .max_height(420.0)
                .show(ui, |ui| {
                    for entry in entries {
                        match entry {
                            MenuEntry::Item { value, label, count, on } => {
                                let mut item = ultima_egui::MenuItem::new(label).selected(*on);
                                if let Some(count) = count {
                                    item = item.hint(count);
                                }
                                if ui.add(item).clicked() {
                                    picked = Some(Picked::Entry(value.clone()));
                                    ui.close();
                                }
                            }
                            MenuEntry::Heading(text) => {
                                ui.add_space(theme::space::XS);
                                theme::label(ui, text);
                            }
                            MenuEntry::Separator => ultima_egui::menu_separator(ui),
                        }
                    }
                    if let Some(tree) = tree.as_mut() {
                        ultima_egui::menu_separator(ui);
                        ui.add_space(theme::space::XS);
                        theme::label(ui, tree.heading);
                        let before = tree.selected.clone();
                        let folded = tree.expanded.clone();
                        let _ = ultima_egui::TreeView::new((id_salt, "tree"), tree.nodes, tree.selected, tree.expanded).show(ui);
                        if *tree.expanded != folded {
                            ui.ctx().data_mut(|d| d.insert_temp(resize_id, true));
                            ui.ctx().request_repaint();
                        }
                        if *tree.selected != before
                            && let Some(id) = tree.selected.clone()
                        {
                            // A leaf is where the builder was going; a group
                            // is open now, to look inside.
                            let leaf = tree.nodes.iter().any(|n| n.id == id && n.children.is_empty())
                                || tree.nodes.iter().any(|n| n.children.iter().any(|c| c.id == id));
                            if leaf {
                                ui.close();
                            }
                            picked = Some(Picked::Node(id));
                        }
                    }
                });
        });
    picked
}

/// The orders the grid can be in, as the sort menu names them.
pub fn sort_label(sort: litor_parts::browse::Sort) -> &'static str {
    use litor_parts::browse::Sort;
    match sort {
        Sort::Relevance => t("Relevance"),
        Sort::Number => t("Number"),
        Sort::Name => t("Name"),
        Sort::Size => t("Size"),
    }
}

/// What each order does, for its tooltip.
fn sort_tip(sort: litor_parts::browse::Sort) -> &'static str {
    use litor_parts::browse::Sort;
    match sort {
        Sort::Relevance => t("Best match first. With no search, the plainest parts first, or a list's own order"),
        Sort::Number => t("By part number, counting as a person does: 3001 before 3010"),
        Sort::Name => t("By name, numbers in it counted: 1 x 2 before 1 x 10"),
        Sort::Size => t("By the stud footprint the name gives, smallest first; parts with no size in their name last"),
    }
}

/// "20 parts" and, when asked, the order they are in and a small menu at
/// the right of it. Returns whether the order changed.
pub fn caption(
    ui: &mut Ui,
    text: &str,
    sort: Option<&mut litor_parts::browse::Sort>,
    menu: Option<&mut dyn FnMut(&mut Ui)>,
) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::ROW);
        theme::label(ui, text);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(menu) = menu {
                let trigger = icon_button(ui, lucide::ELLIPSIS, t("Palette actions"), true);
                ultima_egui::dropdown_menu(&trigger, 240.0, |ui| menu(ui));
            }
            if let Some(sort) = sort {
                changed = sort_menu(ui, sort);
            }
        });
    });
    changed
}

/// A quiet "Sort: Name" with the four orders under it.
fn sort_menu(ui: &mut Ui, sort: &mut litor_parts::browse::Sort) -> bool {
    let label = tf("Sort: {order}", &[("order", &sort_label(*sort))]);
    let trigger = ui.add(
        ultima_egui::Button::new(label.as_str())
            .ghost()
            .size(ultima_egui::Size::Sm)
            .trailing_icon(lucide::CHEVRON_DOWN),
    );
    let trigger = trigger.tip(t("The order the parts are listed in"));
    let mut changed = false;
    ultima_egui::dropdown_menu(&trigger, 200.0, |ui| {
        for option in litor_parts::browse::Sort::ALL {
            let item = ultima_egui::MenuItem::new(sort_label(option)).selected(*sort == option);
            if ui.add(item).tip(sort_tip(option)).clicked() {
                changed = *sort != option;
                *sort = option;
                ui.close();
            }
        }
    });
    changed
}

/// What a tile shows.
#[derive(Debug, Clone, Default)]
pub struct Tile {
    pub name: String,
    pub number: String,
    pub texture: Option<egui::TextureId>,
    /// Being placed, or the part of the selection: the orange outline.
    pub chosen: bool,
    /// Pinned to favourites: a star in the corner.
    pub favourite: bool,
    /// Not in the official library — the number is marked.
    pub unofficial: bool,
    /// Why a search found it: "2 × 4 · Brick". A third line, and part of
    /// its name for a screen reader.
    pub reason: Option<String>,
    /// A quiet mark in the corner, and why: a part shown under "only made
    /// in" that the colour list says nothing about.
    pub marker: Option<String>,
}

/// What happened in the grid this frame.
#[derive(Debug, Default)]
pub struct GridOutput {
    /// The tile clicked.
    pub picked: Option<usize>,
    /// The tile a drag started on, this frame.
    pub dragged: Option<usize>,
    /// Every tile laid out, so the caller can ask for their thumbnails.
    pub visible: Vec<usize>,
}

/// How a grid is laid out at a width.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridMetrics {
    pub columns: usize,
    pub tile: Vec2,
    pub picture: f32,
    pub row: f32,
}

impl GridMetrics {
    pub const COLUMNS: usize = 3;
    /// The space between tiles, across and down.
    pub const GAP: f32 = theme::space::MD;
    /// One line of text under the picture.
    pub const LINE: f32 = 18.0;

    pub fn at(width: f32, name: bool, number: bool) -> Self {
        Self::with_lines(width, Lines { name, number, reason: false })
    }

    pub fn with_lines(width: f32, lines: Lines) -> Self {
        let columns = Self::COLUMNS;
        let across = ((width - Self::GAP * (columns as f32 - 1.0)) / columns as f32).max(32.0);
        // The design's picture is a little wider than tall.
        let picture = (across * 0.875).round();
        let lines = lines.name as usize + lines.number as usize + lines.reason as usize;
        let text = if lines == 0 { 0.0 } else { theme::space::XS + Self::LINE * lines as f32 };
        let tile = vec2(across, picture + text);
        Self { columns, tile, picture, row: tile.y + Self::GAP }
    }

    /// How many rows `count` tiles take.
    pub fn rows(&self, count: usize) -> usize {
        count.div_ceil(self.columns)
    }
}

/// Which lines a tile shows under its picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Lines {
    pub name: bool,
    pub number: bool,
    /// Why a search found it, while there is a search.
    pub reason: bool,
}

/// The parts, three to a row, each a picture with its name and number under
/// it. **Only the rows on screen are laid out**, so twenty-five thousand
/// tiles cost what twenty do.
///
/// `tile` is asked only for tiles on screen; `menu` is a tile's right-click.
pub fn tile_grid(
    ui: &mut Ui,
    id_salt: &str,
    count: usize,
    lines: (bool, bool),
    tile: impl FnMut(usize) -> Tile,
    menu: impl FnMut(&mut Ui, usize),
) -> GridOutput {
    tile_grid_with(ui, id_salt, count, Lines { name: lines.0, number: lines.1, reason: false }, tile, menu)
}

/// [`tile_grid`] with a line for why each part was found.
pub fn tile_grid_with(
    ui: &mut Ui,
    id_salt: &str,
    count: usize,
    lines: Lines,
    mut tile: impl FnMut(usize) -> Tile,
    mut menu: impl FnMut(&mut Ui, usize),
) -> GridOutput {
    let mut out = GridOutput::default();
    let metrics = GridMetrics::with_lines(ui.available_width(), lines);
    let rows = metrics.rows(count);
    egui::ScrollArea::vertical()
        .id_salt(id_salt)
        .auto_shrink([false, false])
        .show_rows(ui, metrics.tile.y, rows, |ui, range| {
            ui.spacing_mut().item_spacing.y = GridMetrics::GAP;
            for row in range {
                let (line, _) = ui.allocate_exact_size(
                    vec2(ui.available_width(), metrics.tile.y),
                    egui::Sense::hover(),
                );
                for column in 0..metrics.columns {
                    let index = row * metrics.columns + column;
                    if index >= count {
                        break;
                    }
                    let rect = Rect::from_min_size(
                        line.min + vec2((metrics.tile.x + GridMetrics::GAP) * column as f32, 0.0),
                        metrics.tile,
                    );
                    out.visible.push(index);
                    let data = tile(index);
                    // A click arms the part; a drag carries it to the viewport.
                    let response = ui.interact(rect, ui.scope_id().with((id_salt, index)), egui::Sense::click_and_drag());
                    let name = match &data.reason {
                        Some(reason) => format!("{} {} · {reason}", data.name, data.number),
                        None => format!("{} {}", data.name, data.number),
                    };
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, data.chosen, &name));
                    paint_tile(ui, rect, metrics, &data, lines, response.hovered());
                    let response = if data.unofficial {
                        response.tip(t("Not in the official LDraw library — supplied by another parts library on this machine"))
                    } else {
                        let mut text = format!("{} · {}", data.name, data.number);
                        for line in [&data.reason, &data.marker].into_iter().flatten() {
                            text.push('\n');
                            text.push_str(line);
                        }
                        response.tip(text)
                    };
                    if response.clicked() {
                        out.picked = Some(index);
                    }
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        out.dragged = Some(index);
                    }
                    ultima_egui::context_menu(&response, 240.0, |ui| menu(ui, index));
                }
            }
        });
    out
}

fn paint_tile(ui: &Ui, rect: Rect, metrics: GridMetrics, data: &Tile, lines: Lines, hovered: bool) {
    let painter = ui.painter();
    let picture = Rect::from_min_size(rect.min, vec2(rect.width(), metrics.picture));
    let fill = if hovered { theme::hover() } else { theme::raised() };
    painter.rect_filled(picture, theme::radius::CARD, fill);
    match data.texture {
        Some(texture) => {
            let side = picture.width().min(picture.height()) - theme::space::SM * 2.0;
            let image = Rect::from_center_size(picture.center(), Vec2::splat(side.max(0.0)));
            painter.image(
                texture,
                image,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE,
            );
        }
        // A placeholder keeps the grid still as pictures fill in behind it.
        None => {
            let side = picture.width().min(picture.height()) * 0.5;
            painter.rect_filled(
                Rect::from_center_size(picture.center(), Vec2::splat(side)),
                theme::radius::FIELD,
                theme::slot(),
            );
        }
    }
    if data.chosen {
        painter.rect_stroke(
            picture,
            theme::radius::CARD,
            egui::Stroke::new(1.5, theme::accent()),
            egui::StrokeKind::Inside,
        );
    }
    if data.marker.is_some() {
        let mark = Rect::from_min_size(
            pos2(picture.left() + theme::space::SM, picture.top() + theme::space::SM),
            Vec2::splat(theme::metric::ICON_SM),
        );
        glyph(painter, mark, lucide::CIRCLE_HELP, theme::ink_muted().gamma_multiply(0.7));
    }
    if data.favourite {
        let star = Rect::from_min_size(
            pos2(picture.right() - theme::space::SM - theme::metric::ICON_SM, picture.top() + theme::space::SM),
            Vec2::splat(theme::metric::ICON_SM),
        );
        glyph(painter, star, lucide::STAR, theme::ink_muted());
    }
    let mut y = picture.bottom() + theme::space::XS;
    if lines.name {
        let galley = theme_text(ui, &data.name, rect.width(), theme::text::LABEL, theme::ink());
        painter.galley(pos2(rect.left(), y + (GridMetrics::LINE - galley.size().y) / 2.0), galley, theme::ink());
        y += GridMetrics::LINE;
    }
    if lines.reason {
        let reason = data.reason.as_deref().unwrap_or("");
        let galley = theme_text(ui, reason, rect.width(), theme::text::LABEL, theme::accent());
        painter.galley(pos2(rect.left(), y + (GridMetrics::LINE - galley.size().y) / 2.0), galley, theme::accent());
        y += GridMetrics::LINE;
    }
    if lines.number {
        let (number, colour) = if data.unofficial {
            (tf("{number} · unofficial", &[("number", &data.number)]), theme::warn())
        } else {
            (data.number.clone(), theme::ink_muted())
        };
        let galley = theme_text(ui, &number, rect.width(), theme::text::LABEL, colour);
        painter.galley(pos2(rect.left(), y + (GridMetrics::LINE - galley.size().y) / 2.0), galley, colour);
    }
}

// ---------------------------------------------------------------------------
// what a search read, and the ways out of one
// ---------------------------------------------------------------------------

/// One thing a search read from the query, shown back under the field:
/// "2 × 4", "Brick", "Trans Dark Blue", "brick (typed brcik)".
#[derive(Debug, Clone, PartialEq)]
pub struct ReadAs {
    pub text: String,
    /// Not understood, or read as something else: worth a look.
    pub warn: bool,
}

/// What the query was read as, one small chip each. Not buttons: the field
/// is where the query changes.
pub fn read_as(ui: &mut Ui, chips: &[ReadAs]) {
    if chips.is_empty() {
        return;
    }
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::XS, theme::space::XS);
        theme::label(ui, t("Read as"));
        for chip in chips {
            let colour = if chip.warn { theme::warn() } else { theme::ink() };
            // The label inside is what a screen reader reads.
            egui::Frame::NONE
                .fill(theme::raised())
                .stroke(egui::Stroke::new(1.0, theme::hairline_colour()))
                .corner_radius(theme::radius::FIELD)
                .inner_margin(egui::Margin::symmetric(theme::space::SM as i8, theme::space::XXS as i8))
                .show(ui, |ui| ui.label(egui::RichText::new(&chip.text).size(theme::text::LABEL).color(colour)));
        }
    });
}

/// A short line over the grid: why it shows what it shows.
pub fn notice(ui: &mut Ui, text: &str, warn: bool) {
    let colour = if warn { theme::warn() } else { theme::ink_muted() };
    ui.add(egui::Label::new(egui::RichText::new(text).size(theme::text::LABEL).color(colour)).wrap());
}

/// Searches worth trying instead, one small button each. Returns the one
/// clicked.
pub fn suggestions(ui: &mut Ui, items: &[String]) -> Option<usize> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::XS, theme::space::XS);
        for (i, item) in items.iter().enumerate() {
            if ui.add(crate::ui::kit::Button::new(item.as_str()).small()).clicked() {
                picked = Some(i);
            }
        }
    });
    picked
}

/// The heading of a "similar parts" list: what they are like, and the way
/// back to the search. Returns whether Back was clicked.
pub fn similar_heading(ui: &mut Ui, title: &str) -> bool {
    let mut back = false;
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::ROW);
        if icon_button(ui, lucide::ARROW_LEFT, t("Back to the search"), true).clicked() {
            back = true;
        }
        let galley = theme_text(ui, title, ui.available_width(), theme::text::LABEL, theme::ink());
        let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
        ui.painter().galley(rect.min, galley, theme::ink());
        let title = title.to_owned();
        response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &title));
    });
    back
}

/// One line at one size, cut with an ellipsis when it will not fit.
fn theme_text(ui: &Ui, text: &str, width: f32, size: f32, colour: Color32) -> std::sync::Arc<egui::Galley> {
    let mut job = egui::text::LayoutJob::simple_singleline(
        text.to_owned(),
        egui::FontId::proportional(size),
        colour,
    );
    job.wrap = egui::text::TextWrapping {
        max_width: width,
        max_rows: 1,
        break_anywhere: true,
        overflow_character: Some('…'),
    };
    ui.painter().layout_job(job)
}

/// A Lucide glyph in a box.
pub fn glyph(painter: &egui::Painter, rect: Rect, icon: char, colour: Color32) {
    painter.text(
        rect.center(),
        egui::Align2::CENTER_CENTER,
        icon,
        ultima_egui::icon_font(rect.width().min(rect.height())),
        colour,
    );
}

/// Ultima's small ghost icon button, named for screen readers and tests.
pub fn icon_button(ui: &mut Ui, icon: char, label: &str, enabled: bool) -> egui::Response {
    ui.add_enabled(enabled, ultima_egui::IconButton::new(icon, label).size(ultima_egui::Size::Sm))
        .disabled_tip(label)
}

// ---------------------------------------------------------------------------
// colour
// ---------------------------------------------------------------------------

/// One colour on offer.
#[derive(Debug, Clone, PartialEq)]
pub struct Swatch {
    pub code: u16,
    pub rgb: [u8; 3],
    pub alpha: u8,
    pub name: String,
}

/// "Colour" at the left; the colour in hand, named, with its swatch, at the
/// right.
///
/// `held` says the colour was picked by hand, so it stays while parts change;
/// then a button gives the choice back to the parts. Returns whether it was
/// clicked.
pub fn colour_heading(ui: &mut Ui, active: &Swatch, held: bool) -> bool {
    let mut usual = false;
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::ROW);
        theme::label(ui, t("Colour"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(theme::metric::ICON_SM), egui::Sense::hover());
            paint_swatch(ui.painter(), rect, active, true);
            ui.label(egui::RichText::new(&active.name).size(theme::text::LABEL).color(theme::ink()));
            if held
                && ui
                    .add(crate::ui::kit::Button::new(t("Usual colours")).small())
                    .tip(t("Each part you pick up comes in the colour it is most often made in, until you choose one here"))
                    .clicked()
            {
                usual = true;
            }
        });
    });
    usual
}

/// A row of swatches. The one in hand has a white ring. Returns the one
/// clicked; `menu` is a swatch's right-click.
pub fn swatch_row(
    ui: &mut Ui,
    swatches: &[Swatch],
    active: u16,
    mut menu: impl FnMut(&mut Ui, &Swatch),
) -> Option<u16> {
    const SIZE: f32 = 24.0;
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::splat(theme::space::XS);
        for swatch in swatches {
            let (rect, response) = ui.allocate_exact_size(Vec2::splat(SIZE), egui::Sense::click());
            let on = swatch.code == active;
            let name = swatch.name.clone();
            response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, on, name.clone()));
            if ui.is_rect_visible(rect) {
                if on {
                    ui.painter().rect_stroke(
                        rect,
                        theme::radius::FIELD,
                        egui::Stroke::new(2.0, theme::ink()),
                        egui::StrokeKind::Inside,
                    );
                    paint_swatch(ui.painter(), rect.shrink(4.0), swatch, false);
                } else {
                    paint_swatch(ui.painter(), rect.shrink(1.0), swatch, response.hovered());
                }
            }
            let response = response.tip(format!("{} · {}", swatch.name, swatch.code));
            if response.clicked() {
                picked = Some(swatch.code);
            }
            ultima_egui::context_menu(&response, 240.0, |ui| menu(ui, swatch));
        }
    });
    picked
}

/// A colour, with a translucent one shown over black and white halves.
fn paint_swatch(painter: &egui::Painter, rect: Rect, swatch: &Swatch, edge: bool) {
    let [r, g, b] = swatch.rgb;
    if swatch.alpha < 255 {
        let (left, right) = rect.split_left_right_at_fraction(0.5);
        painter.rect_filled(left, theme::radius::SWATCH, theme::canvas());
        painter.rect_filled(right, theme::radius::SWATCH, theme::ink());
    }
    painter.rect_filled(rect, theme::radius::SWATCH, Color32::from_rgba_unmultiplied(r, g, b, swatch.alpha));
    if edge {
        painter.rect_stroke(rect, theme::radius::SWATCH, egui::Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
    }
}

/// "More colours", folding the full picker open under it.
pub fn more_colours(ui: &mut Ui, open: &mut bool) -> egui::Response {
    let chevron = if *open { crate::icon::Icon::ChevronDown } else { crate::icon::Icon::ChevronRight };
    let response = theme::row(ui, t("More colours"), None, None, Some(chevron));
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, t("More colours")));
    let response = response.tip(t("Every colour, by group, and the filters"));
    if response.clicked() {
        *open = !*open;
    }
    response
}

/// The part being dragged off the grid, small, beside the pointer: shown
/// while it is over the dock, before the viewport's ghost takes over.
pub fn drag_ghost(ctx: &egui::Context, at: egui::Pos2, texture: Option<egui::TextureId>) {
    const SIDE: f32 = 56.0;
    let painter = ctx.layer_painter(egui::LayerId::new(egui::Order::Tooltip, egui::Id::unique("litor.parts.drag_ghost")));
    let rect = Rect::from_min_size(at + vec2(theme::space::MD, theme::space::MD), Vec2::splat(SIDE));
    painter.rect(rect, theme::radius::CARD, theme::raised(), egui::Stroke::new(1.5, theme::accent()), egui::StrokeKind::Inside);
    match texture {
        Some(texture) => {
            painter.image(
                texture,
                rect.shrink(theme::space::XS),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                Color32::WHITE.gamma_multiply(0.85),
            );
        }
        None => {
            painter.rect_filled(rect.shrink(SIDE / 4.0), theme::radius::FIELD, theme::slot());
        }
    }
}

/// Run `add` with the dock's 16 px inset on either side.
pub fn padded<R>(ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(theme::space::XXL as i8, 0))
        .show(ui, add)
        .inner
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_grid_is_three_across_and_fills_its_width() {
        let m = GridMetrics::at(256.0, true, true);
        assert_eq!(m.columns, 3);
        let used = m.tile.x * 3.0 + GridMetrics::GAP * 2.0;
        assert!((used - 256.0).abs() < 0.01, "{used}");
        assert_eq!(m.rows(20), 7);
        assert_eq!(m.rows(0), 0);
    }

    #[test]
    fn a_tile_without_words_is_only_its_picture() {
        let m = GridMetrics::at(240.0, false, false);
        assert_eq!(m.tile.y, m.picture);
    }

    #[test]
    fn the_sources_are_named_as_the_menu_names_them() {
        let names: Vec<&str> = Source::FIXED.iter().map(|s| s.label()).collect();
        assert_eq!(names, ["All parts", "Favorites", "Recent", "Collection"]);
    }
}
