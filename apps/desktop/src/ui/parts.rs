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
        let galley = ui.painter().layout_no_wrap(keys.to_owned(), font, theme::INK_MUTED);
        let size = galley.size() + vec2(theme::space::MD, theme::space::XXS * 2.0);
        let right = response.rect.right() + 11.0 - theme::space::SM;
        let cap = Rect::from_min_size(
            pos2(right - size.x, response.rect.center().y - size.y / 2.0),
            size,
        );
        ui.painter().rect(
            cap,
            theme::radius::SWATCH,
            theme::RAISED,
            egui::Stroke::new(1.0, theme::HAIRLINE),
            egui::StrokeKind::Inside,
        );
        ui.painter().galley(cap.center() - galley.size() / 2.0, galley, theme::INK_MUTED);
    }
    response
}

/// The one filter control the Parts tab shows: a field naming the source,
/// and a menu of every source under it. Returns what was picked.
pub fn source_select<T: Clone>(
    ui: &mut Ui,
    id_salt: &str,
    current: &str,
    entries: &[MenuEntry<T>],
) -> Option<T> {
    let width = ui.available_width();
    let (rect, response) =
        ui.allocate_exact_size(vec2(width, theme::metric::FIELD), egui::Sense::click());
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    let name = current.to_owned();
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::ComboBox, true, &name));
    let open = egui::Popup::is_id_open(ui.ctx(), egui::Popup::default_response_id(&response));
    let fill = if response.hovered() { theme::HOVER } else { theme::CANVAS };
    let edge = if open || response.hovered() { theme::EDGE } else { theme::HAIRLINE };
    let painter = ui.painter();
    painter.rect(rect, theme::radius::FIELD, fill, egui::Stroke::new(1.0, edge), egui::StrokeKind::Inside);
    let icon = Rect::from_center_size(
        pos2(rect.left() + theme::space::LG + theme::metric::ICON_SM / 2.0, rect.center().y),
        Vec2::splat(theme::metric::ICON_SM),
    );
    glyph(painter, icon, lucide::LAYOUT_GRID, theme::INK_MUTED);
    let chevron = Rect::from_center_size(
        pos2(rect.right() - theme::space::LG - theme::metric::ICON_SM / 2.0, rect.center().y),
        Vec2::splat(theme::metric::ICON_SM),
    );
    glyph(
        painter,
        chevron,
        if open { lucide::CHEVRON_UP } else { lucide::CHEVRON_DOWN },
        theme::INK_MUTED,
    );
    let left = icon.right() + theme::space::MD;
    let galley = theme::fitted(ui, current, (chevron.left() - theme::space::SM - left).max(0.0), theme::INK);
    ui.painter().galley(pos2(left, rect.center().y - galley.size().y / 2.0), galley, theme::INK);

    let mut picked = None;
    ultima_egui::dropdown_menu(&response, width, |ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            egui::ScrollArea::vertical()
                .id_salt((id_salt, "menu"))
                .max_height(360.0)
                .show(ui, |ui| {
                    for entry in entries {
                        match entry {
                            MenuEntry::Item { value, label, count, on } => {
                                let mut item = ultima_egui::MenuItem::new(label).selected(*on);
                                if let Some(count) = count {
                                    item = item.hint(count);
                                }
                                if ui.add(item).clicked() {
                                    picked = Some(value.clone());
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
                });
        });
    picked
}

/// "20 parts" and, when asked, a small menu at the right of it.
pub fn caption(ui: &mut Ui, text: &str, menu: Option<&mut dyn FnMut(&mut Ui)>) {
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::ROW);
        theme::label(ui, text);
        if let Some(menu) = menu {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let trigger = icon_button(ui, lucide::ELLIPSIS, t("Palette actions"), true);
                ultima_egui::dropdown_menu(&trigger, 240.0, |ui| menu(ui));
            });
        }
    });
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
}

/// What happened in the grid this frame.
#[derive(Debug, Default)]
pub struct GridOutput {
    /// The tile clicked.
    pub picked: Option<usize>,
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
                    let response = ui.interact(rect, ui.scope_id().with((id_salt, index)), egui::Sense::click());
                    let name = match &data.reason {
                        Some(reason) => format!("{} {} · {reason}", data.name, data.number),
                        None => format!("{} {}", data.name, data.number),
                    };
                    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, true, data.chosen, &name));
                    paint_tile(ui, rect, metrics, &data, lines, response.hovered());
                    let response = if data.unofficial {
                        response.tip(t("Not in the official LDraw library — supplied by another parts library on this machine"))
                    } else {
                        match &data.reason {
                            Some(reason) => response.tip(format!("{} · {}\n{reason}", data.name, data.number)),
                            None => response.tip(format!("{} · {}", data.name, data.number)),
                        }
                    };
                    if response.clicked() {
                        out.picked = Some(index);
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
    let fill = if hovered { theme::HOVER } else { theme::RAISED };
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
                theme::SLOT,
            );
        }
    }
    if data.chosen {
        painter.rect_stroke(
            picture,
            theme::radius::CARD,
            egui::Stroke::new(1.5, theme::ACCENT),
            egui::StrokeKind::Inside,
        );
    }
    if data.favourite {
        let star = Rect::from_min_size(
            pos2(picture.right() - theme::space::SM - theme::metric::ICON_SM, picture.top() + theme::space::SM),
            Vec2::splat(theme::metric::ICON_SM),
        );
        glyph(painter, star, lucide::STAR, theme::INK_MUTED);
    }
    let mut y = picture.bottom() + theme::space::XS;
    if lines.name {
        let galley = theme_text(ui, &data.name, rect.width(), theme::text::LABEL, theme::INK);
        painter.galley(pos2(rect.left(), y + (GridMetrics::LINE - galley.size().y) / 2.0), galley, theme::INK);
        y += GridMetrics::LINE;
    }
    if lines.reason {
        let reason = data.reason.as_deref().unwrap_or("");
        let galley = theme_text(ui, reason, rect.width(), theme::text::LABEL, theme::ACCENT);
        painter.galley(pos2(rect.left(), y + (GridMetrics::LINE - galley.size().y) / 2.0), galley, theme::ACCENT);
        y += GridMetrics::LINE;
    }
    if lines.number {
        let (number, colour) = if data.unofficial {
            (tf("{number} · unofficial", &[("number", &data.number)]), theme::WARN)
        } else {
            (data.number.clone(), theme::INK_MUTED)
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
            let colour = if chip.warn { theme::WARN } else { theme::INK };
            // The label inside is what a screen reader reads.
            egui::Frame::NONE
                .fill(theme::RAISED)
                .stroke(egui::Stroke::new(1.0, theme::HAIRLINE))
                .corner_radius(theme::radius::FIELD)
                .inner_margin(egui::Margin::symmetric(theme::space::SM as i8, theme::space::XXS as i8))
                .show(ui, |ui| ui.label(egui::RichText::new(&chip.text).size(theme::text::LABEL).color(colour)));
        }
    });
}

/// A short line over the grid: why it shows what it shows.
pub fn notice(ui: &mut Ui, text: &str, warn: bool) {
    let colour = if warn { theme::WARN } else { theme::INK_MUTED };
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
        let galley = theme_text(ui, title, ui.available_width(), theme::text::LABEL, theme::INK);
        let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
        ui.painter().galley(rect.min, galley, theme::INK);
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
pub fn colour_heading(ui: &mut Ui, active: &Swatch) {
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::ROW);
        theme::label(ui, t("Colour"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::splat(theme::metric::ICON_SM), egui::Sense::hover());
            paint_swatch(ui.painter(), rect, active, true);
            ui.label(egui::RichText::new(&active.name).size(theme::text::LABEL).color(theme::INK));
        });
    });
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
                        egui::Stroke::new(2.0, theme::INK),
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
        painter.rect_filled(left, theme::radius::SWATCH, theme::CANVAS);
        painter.rect_filled(right, theme::radius::SWATCH, theme::INK);
    }
    painter.rect_filled(rect, theme::radius::SWATCH, Color32::from_rgba_unmultiplied(r, g, b, swatch.alpha));
    if edge {
        painter.rect_stroke(rect, theme::radius::SWATCH, egui::Stroke::new(1.0, theme::EDGE), egui::StrokeKind::Inside);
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
