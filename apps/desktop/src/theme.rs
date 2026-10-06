//! The design tokens, and the one place that hands them to egui.
//!
//! Everything here was read off the two exported screens — `litor_main_page`
//! and `litor_pose_page` — rather than invented, so a colour or a size that
//! appears in the app and not in this file is a drift, not a decision.
//!
//! Three rules the design holds to, which are easier to keep if they are
//! written down:
//!
//! * **One weight.** Wanted Sans Medium, and nothing else. Hierarchy comes
//!   from size and colour, so `.strong()` has nothing to say and should not
//!   appear in a panel.
//! * **Three sizes.** 10 for a label, 12 for a value, 14 for a panel title.
//!   A fourth size is a decision, not a nudge.
//! * **Four greys, and they stack.** [`CANVAS`] is the ground, [`PANEL`] sits
//!   on it, [`RAISED`] sits on that, and [`HAIRLINE`] draws the joins. Depth
//!   is which grey, never a shadow — the export has no effects at all. State
//!   is the *brand* ramp instead, so a hovered control brightens rather than
//!   rising through the depth stack and changing what it looks like it is.

use egui::{Color32, CornerRadius, Margin, Stroke};

// ---------------------------------------------------------------------------
// colour
// ---------------------------------------------------------------------------

/// The palette, in the designer's own names.
///
/// This is the handed-over spec, copied rather than restated, so that checking
/// the app against the design is a diff of ten numbers and not a reading
/// exercise. Everything below it is an alias onto a field of [`COLORS`] — no
/// second copy of a value, so there is nothing to drift.
pub struct Colors {
    pub background_primary: Color32,
    pub background_secondary: Color32,
    pub background_third: Color32,
    pub background_fourth: Color32,

    pub font_primary: Color32,
    pub font_secondary: Color32,

    pub border_primary: Color32,

    pub brand_primary: Color32,
    pub brand_secondary: Color32,
    pub brand_hover: Color32,
}

pub const COLORS: Colors = Colors {
    background_primary: Color32::from_rgb(14, 12, 11),
    background_secondary: Color32::from_rgb(19, 17, 17),
    background_third: Color32::from_rgb(27, 24, 24),
    background_fourth: Color32::from_rgb(255, 255, 255),

    font_primary: Color32::from_rgb(242, 242, 242),
    // The export's 114, 101, 101 is 3.2:1 on the raised grey: below WCAG AA
    // for the 11 px labels it is used for. Same hue, lighter, 4.7:1 or more
    // on every grey here (`muted_text_passes_aa`).
    font_secondary: Color32::from_rgb(143, 128, 128),

    border_primary: Color32::from_rgb(38, 34, 34),

    brand_primary: Color32::from_rgb(115, 53, 49),
    brand_secondary: Color32::from_rgb(72, 33, 30),
    brand_hover: Color32::from_rgb(172, 80, 73),
};

/// The ground the window sits on: the viewport, and the inset of a control
/// that contains other controls.
pub const CANVAS: Color32 = COLORS.background_primary;
/// Panels, the top bar and the mode rail — everything that frames the model.
pub const PANEL: Color32 = COLORS.background_secondary;
/// A control at rest: a chip, a field, a card, a button with a body.
pub const RAISED: Color32 = COLORS.background_third;
/// The 1 px line between two things at the same depth.
pub const HAIRLINE: Color32 = COLORS.border_primary;

/// Text that carries the meaning: a name, a number, an active label.
pub const INK: Color32 = COLORS.font_primary;
/// The title of the panel you are in, and only that.
///
/// The spec calls this `background_fourth` — the next surface up the stack.
/// Nothing in either export fills anything with it; both use it for exactly
/// one thing, the title of the panel you are in. It is named for where it
/// sits in the ramp and used as ink, and this alias is where those two facts
/// are reconciled.
pub const INK_BRIGHT: Color32 = COLORS.background_fourth;
/// A field label, an inactive tab, an icon at rest.
pub const INK_MUTED: Color32 = COLORS.font_secondary;

/// The body of the group you are working in, and the filled part of a slider.
pub const ACCENT_DEEP: Color32 = COLORS.brand_secondary;
/// The selected row inside that group, and the slider's knob.
pub const ACCENT: Color32 = COLORS.brand_primary;
/// The same row with the pointer on it. The brand ramp runs
/// `brand_secondary` → `brand_primary` → `brand_hover`, dark to light, so
/// hovering a brand-filled thing brightens it and pressing it does not.
pub const ACCENT_BRIGHT: Color32 = COLORS.brand_hover;

/// A complaint the rig has about the model.
///
/// **Deliberately the same value as [`ACCENT_BRIGHT`].** The spec names
/// `brand_hover` for a state; the pose export paints every complaint in the
/// check list with it. One value, two jobs, and they never meet — a sentence
/// is not a control, so nothing hovers a complaint.
pub const WARN: Color32 = COLORS.brand_hover;

// The three below are not in the spec. They are measured off the exports or,
// where the exports have nothing to say, chosen — and marked so, because the
// difference matters when the next screen arrives.

/// The outline of a button with no body — the "add step" kind.
/// Measured: `rgb(81, 72, 72)` on `frame-211` in both exports.
pub const EDGE: Color32 = Color32::from_rgb(81, 72, 72);
/// A thumbnail that has not been rendered yet.
/// Measured: `rgb(64, 64, 64)` on `rectangle-26` in the main page.
pub const SLOT: Color32 = Color32::from_rgb(64, 64, 64);
/// Something refused or lost. Not in the spec, which has no error colour —
/// the `rgb(237, 62, 62)` in the main export is the inspector's colour chip,
/// which is the *brick's* red and not chrome at all.
pub const BAD: Color32 = Color32::from_rgb(237, 62, 62);
/// Not in the design, because the design has nothing to say about "fine".
/// It exists for the implementation-status tint, which is a developer's
/// overlay and not part of the product surface.
pub const GOOD: Color32 = Color32::from_rgb(106, 150, 108);

// ---------------------------------------------------------------------------
// shape
// ---------------------------------------------------------------------------

/// Corner radii, named for what they go on rather than how big they are.
pub mod radius {
    use egui::CornerRadius;

    /// A colour swatch.
    pub const SWATCH: CornerRadius = CornerRadius::same(2);
    /// A numeric field, and the inner half of a segmented control.
    pub const FIELD: CornerRadius = CornerRadius::same(4);
    /// A card, a list row, a chip, a panel-wide group.
    pub const CARD: CornerRadius = CornerRadius::same(6);
    /// A full-width button.
    pub const BUTTON: CornerRadius = CornerRadius::same(8);
    /// A slider rail, its knob, and the round button in the title bar.
    pub const PILL: CornerRadius = CornerRadius::same(255);
}

/// The spacing scale. Every gap and pad in the export is one of these.
pub mod space {
    pub const XXS: f32 = 2.0;
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 8.0;
    pub const LG: f32 = 10.0;
    pub const XL: f32 = 12.0;
    pub const XXL: f32 = 16.0;
}

/// Type sizes. Three, and the design means it.
pub mod text {
    /// A field label, a part number, a section heading, a complaint.
    /// 11 rather than the export's 10: the smallest size that stays legible
    /// on these greys at 1x.
    pub const LABEL: f32 = 11.0;
    /// Everything you read as content.
    pub const BODY: f32 = 12.0;
    /// The name of the panel, and the name of the selected part.
    pub const TITLE: f32 = 14.0;
}

/// Fixed sizes that the layout is built on.
pub mod metric {
    /// The mode rail down the left edge. Wide enough for each mode's name
    /// under its mark: the design's 36 px rail left the marks to be guessed.
    pub const RAIL: f32 = 56.0;
    /// One mode in the rail: its mark and its name.
    pub const RAIL_TAB: f32 = 44.0;
    /// An icon button in the rail.
    pub const RAIL_BUTTON: f32 = 24.0;
    /// Either dock.
    pub const DOCK: f32 = 200.0;
    /// The title bar.
    pub const TOP_BAR: f32 = 41.0;
    /// The heading strip at the top of a dock.
    pub const PANEL_HEADER: f32 = 36.0;
    /// A row in a list: a step, a part inside a step, a joint field.
    pub const ROW: f32 = 26.0;
    /// A part in the browser, which has a thumbnail and two lines.
    pub const CARD: f32 = 44.0;
    /// That thumbnail.
    pub const THUMBNAIL: f32 = 32.0;
    /// A search box or a document chip.
    pub const FIELD: f32 = 30.0;
    /// A full-width button.
    pub const BUTTON: f32 = 31.0;
    /// The inline icons: in a row, in a chip, in the title bar.
    pub const ICON_SM: f32 = 12.0;
    pub const ICON: f32 = 16.0;
    pub const ICON_LG: f32 = 20.0;
    /// A slider's rail.
    pub const RAIL_HEIGHT: f32 = 4.0;
    pub const KNOB: f32 = 8.0;
}

// ---------------------------------------------------------------------------
// handing them to egui
// ---------------------------------------------------------------------------

/// Wanted Sans, bundled rather than looked up on the machine.
///
/// A design that only holds on the computer it was drawn on is not a design,
/// and egui draws a missing glyph as an empty box rather than complaining —
/// so a font resolved at runtime fails silently and invisibly.
///
/// The variable face, one axis: `wght`, 400 to 1000, defaulting to 400. The
/// design asks for 500, which is not the default, so [`WEIGHT`] has to be set
/// explicitly — taking the file as it comes gives Regular, a step light, and
/// nothing says so.
const WANTED_SANS: &[u8] = include_bytes!("../../../assets/fonts/WantedSansVariable.ttf");

/// The one weight, on the `wght` axis.
const WEIGHT: f32 = 500.0;

/// Install the tokens on a context. Called once, at startup.
pub fn apply(ctx: &egui::Context) {
    install_font(ctx);

    // One theme, not two. egui keeps a light style and a dark style and picks
    // between them by what the machine says; there is no light design to pick,
    // so both are set to the same thing and the preference is pinned — a user
    // who switches macOS to light would otherwise get egui's stock light
    // widgets on this palette's dark panels.
    ctx.set_theme(egui::ThemePreference::Dark);
    ctx.all_styles_mut(|style| {
        style.visuals = visuals();
        spacing(&mut style.spacing);
        text_styles(style);
    });
}

fn install_font(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    let face = egui::FontData::from_static(WANTED_SANS).tweak(egui::FontTweak {
        coords: egui::epaint::text::VariationCoords::new([(b"wght", WEIGHT)]),
        ..Default::default()
    });
    fonts.font_data.insert("wanted-sans".to_owned(), std::sync::Arc::new(face));
    // First in the list, so it wins for every character it has — which
    // includes Hangul, and is why the search box can be typed into in Korean.
    // egui's own faces stay behind it to cover what it does not, rather than
    // being dropped: losing the emoji subset would take the fallback away
    // from anything that does reach for it.
    fonts
        .families
        .entry(egui::FontFamily::Proportional)
        .or_default()
        .insert(0, "wanted-sans".to_owned());
    ctx.set_fonts(fonts);
}

fn text_styles(style: &mut egui::Style) {
    use egui::{FontFamily::Proportional, FontId, TextStyle};
    style.text_styles = [
        (TextStyle::Small, FontId::new(text::LABEL, Proportional)),
        (TextStyle::Body, FontId::new(text::BODY, Proportional)),
        (TextStyle::Button, FontId::new(text::BODY, Proportional)),
        (TextStyle::Heading, FontId::new(text::TITLE, Proportional)),
        (TextStyle::Monospace, FontId::new(11.0, egui::FontFamily::Monospace)),
    ]
    .into();
}

fn spacing(spacing: &mut egui::style::Spacing) {
    spacing.item_spacing = egui::vec2(space::SM, space::XS);
    spacing.button_padding = egui::vec2(space::SM, space::XS);
    spacing.window_margin = Margin::same(space::MD as i8);
    spacing.menu_margin = Margin::same(space::SM as i8);
    spacing.indent = space::XL;
    // A row is 26 high, and every clickable thing lines up with a row.
    spacing.interact_size = egui::vec2(28.0, metric::ROW);
    spacing.slider_width = 95.0;
    spacing.slider_rail_height = metric::RAIL_HEIGHT;
    spacing.combo_width = 100.0;
    spacing.icon_width = metric::ICON_SM;
    spacing.icon_width_inner = 7.0;
    spacing.icon_spacing = space::XS;
    spacing.tooltip_width = 260.0;
    spacing.menu_width = 200.0;

    // Thin and floating: a dock is 200 wide, and a solid scroll bar spends
    // twelve of them saying how far down a list you are.
    spacing.scroll = egui::style::ScrollStyle::floating();
    spacing.scroll.bar_width = 6.0;
    spacing.scroll.floating_width = 3.0;
    // The bar floats, but content keeps clear of where it is drawn: values
    // right-aligned at a dock's edge sat under it and read as cut off.
    spacing.scroll.floating_allocated_width = 8.0;
}

fn visuals() -> egui::Visuals {
    let mut v = egui::Visuals::dark();

    v.panel_fill = PANEL;
    v.window_fill = PANEL;
    v.extreme_bg_color = CANVAS;
    v.text_edit_bg_color = Some(RAISED);
    v.faint_bg_color = RAISED;
    v.code_bg_color = RAISED;
    v.window_stroke = Stroke::new(1.0, HAIRLINE);
    v.window_corner_radius = CornerRadius::same(12);
    v.menu_corner_radius = radius::CARD;
    v.override_text_color = None;
    v.warn_fg_color = WARN;
    v.error_fg_color = BAD;
    v.hyperlink_color = ACCENT;

    // No shadows anywhere. The export has an empty `effects` map, and depth
    // is carried by which grey a surface is.
    v.window_shadow = egui::epaint::Shadow::NONE;
    v.popup_shadow = egui::epaint::Shadow::NONE;

    v.selection.bg_fill = ACCENT;
    v.selection.stroke = Stroke::new(1.0, INK);

    // Resting: a control reads as muted until you point at it.
    v.widgets.noninteractive = egui::style::WidgetVisuals {
        bg_fill: PANEL,
        weak_bg_fill: PANEL,
        bg_stroke: Stroke::new(1.0, HAIRLINE),
        corner_radius: radius::CARD,
        fg_stroke: Stroke::new(1.0, INK_MUTED),
        expansion: 0.0,
    };
    v.widgets.inactive = egui::style::WidgetVisuals {
        bg_fill: RAISED,
        weak_bg_fill: RAISED,
        bg_stroke: Stroke::NONE,
        corner_radius: radius::CARD,
        fg_stroke: Stroke::new(1.0, INK),
        expansion: 0.0,
    };
    // Hover is brand, not a lighter grey. The greys are a depth stack, so
    // lightening one moves a control a step up it and reads as a different
    // kind of thing rather than as the same thing under the pointer.
    v.widgets.hovered = egui::style::WidgetVisuals {
        bg_fill: ACCENT_BRIGHT,
        weak_bg_fill: ACCENT_BRIGHT,
        bg_stroke: Stroke::NONE,
        corner_radius: radius::CARD,
        fg_stroke: Stroke::new(1.0, INK_BRIGHT),
        expansion: 0.0,
    };
    v.widgets.active = egui::style::WidgetVisuals {
        bg_fill: ACCENT,
        weak_bg_fill: ACCENT,
        bg_stroke: Stroke::NONE,
        corner_radius: radius::CARD,
        fg_stroke: Stroke::new(1.0, INK_BRIGHT),
        expansion: 0.0,
    };
    v.widgets.open = egui::style::WidgetVisuals {
        bg_fill: RAISED,
        weak_bg_fill: RAISED,
        bg_stroke: Stroke::new(1.0, HAIRLINE),
        corner_radius: radius::CARD,
        fg_stroke: Stroke::new(1.0, INK),
        expansion: 0.0,
    };

    v.slider_trailing_fill = true;
    v.striped = false;
    v.indent_has_left_vline = false;
    v.collapsing_header_frame = false;
    v
}

/// A panel's frame: the panel grey, no border, and the 8 px inset every
/// section in the export sits inside.
pub fn panel_frame() -> egui::Frame {
    egui::Frame::NONE.fill(PANEL).inner_margin(Margin::same(space::MD as i8))
}

/// A frame with no inset, for a panel that draws its own sections.
pub fn bare_frame(fill: Color32) -> egui::Frame {
    egui::Frame::NONE.fill(fill)
}

/// The 1 px line between sections of a panel.
pub fn hairline(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0, HAIRLINE);
}

/// A section label: 10 px, muted, the thing above a group of fields.
pub fn label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(egui::RichText::new(text).size(self::text::LABEL).color(INK_MUTED))
}

/// A key and its value on one row, pushed to opposite edges — the inspector's
/// whole vocabulary.
pub fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    // The value goes under the key when the two will not share a line.
    let width = |text: &str, size: f32| {
        ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(size), INK).size().x
    };
    if width(key, self::text::LABEL) + width(value, self::text::LABEL) + ui.spacing().item_spacing.x * 2.0
        > ui.available_width()
    {
        label(ui, key);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(value).size(self::text::LABEL).color(INK));
            });
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.set_height(metric::ICON);
        label(ui, key);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(value).size(self::text::LABEL).color(INK));
        });
    });
}

/// Lay out a label so it fits a width: body size if it can, the label size if
/// it must, and truncated with an ellipsis if even that will not do.
///
/// A dock is 200 wide and the words in it are not, so something has to give.
/// Dropping a step down the type scale first keeps the whole word, which is
/// worth more than a size: "Collection" at 10 px reads; "Colle…" at 12 does
/// not say which of two tabs you are looking at.
pub fn fitted(
    ui: &egui::Ui,
    label: &str,
    width: f32,
    colour: Color32,
) -> std::sync::Arc<egui::Galley> {
    for size in [self::text::BODY, self::text::LABEL] {
        let font = egui::FontId::proportional(size);
        let galley = ui.painter().layout_no_wrap(label.to_owned(), font, colour);
        if galley.size().x <= width {
            return galley;
        }
    }
    let mut job = egui::text::LayoutJob::simple_singleline(
        label.to_owned(),
        egui::FontId::proportional(self::text::LABEL),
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

/// A segmented control: one track, N equal halves, the chosen one raised.
///
/// The design uses this wherever a panel has two or three faces to it —
/// steps against submodels, one dock showing one thing at a time. It is not
/// a row of buttons: the track is sunk to [`CANVAS`], so the selected half
/// reads as the surface and the rest as the hole it sits in.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    current: &mut T,
    items: &[T],
    label: impl Fn(T) -> &'static str,
) -> bool {
    let mut changed = false;
    let width = ui.available_width();
    let (track, _) = ui.allocate_exact_size(egui::vec2(width, metric::ROW), egui::Sense::hover());
    ui.painter().rect_filled(track, radius::CARD, CANVAS);

    let inner = track.shrink(space::XXS);
    let each = inner.width() / items.len().max(1) as f32;
    for (index, item) in items.iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            inner.min + egui::vec2(each * index as f32, 0.0),
            egui::vec2(each, inner.height()),
        );
        let on = *current == *item;
        let response = ui.interact(
            rect,
            ui.id().with(("segment", index)),
            egui::Sense::click(),
        );
        // Drawn by hand, so named by hand: a screen reader and a test both
        // find the tab by its word.
        let name = label(*item);
        response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, on, name));
        if on {
            ui.painter().rect_filled(rect, radius::FIELD, RAISED);
        }
        // **Fit the label, do not let it run into its neighbour.** The design
        // draws two segments 89 wide; a dock with four of them gives each 46,
        // and at that width the words overlap into one unreadable band with
        // nothing marking where one control ends and the next begins.
        let colour = if on || response.hovered() { INK } else { INK_MUTED };
        let galley = fitted(ui, label(*item), rect.width() - space::SM, colour);
        ui.painter().galley(
            rect.center() - galley.size() / 2.0,
            galley,
            colour,
        );
        if response.clicked() && !on {
            *current = *item;
            changed = true;
        }
    }
    changed
}

/// A row: 26 high, rounded, with a label on the left and, when asked, a
/// chevron on the right.
///
/// This is the design's one list primitive. A step, a part inside a step, a
/// rig group, a category, a dropdown — all of them are this row, and the
/// only thing that changes is whether it is filled and what sits at its end.
pub fn row(
    ui: &mut egui::Ui,
    label: &str,
    fill: Option<Color32>,
    lead: Option<crate::icon::Icon>,
    trail: Option<crate::icon::Icon>,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), metric::ROW),
        egui::Sense::click(),
    );
    // **The brand ramp is the hover ramp.** `brand_hover` is the light end of
    // `brand_secondary` -> `brand_primary` -> `brand_hover`, so a row that is
    // already brand-filled brightens under the pointer rather than changing
    // hue. A plain row has no brand to brighten and rises to the raised grey
    // instead, which is the same move one surface lower.
    let fill = match (fill, response.hovered()) {
        (Some(c), true) if c == ACCENT || c == ACCENT_DEEP => Some(ACCENT_BRIGHT),
        (Some(c), _) => Some(c),
        (None, true) => Some(RAISED),
        (None, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, radius::CARD, fill);
    }
    let colour = if fill.is_some() || response.hovered() { INK } else { INK_MUTED };
    let inner = rect.shrink2(egui::vec2(space::SM, space::XS));
    let mut left = inner.left();
    if let Some(icon) = lead {
        let box_ = egui::Rect::from_min_size(
            egui::pos2(left, inner.center().y - metric::ICON_SM / 2.0),
            egui::Vec2::splat(metric::ICON_SM),
        );
        icon.paint(ui.painter(), box_, colour, 1.0);
        left = box_.right() + space::XS;
    }
    let mut right = inner.right();
    if let Some(icon) = trail {
        let box_ = egui::Rect::from_min_size(
            egui::pos2(right - metric::ICON_SM, inner.center().y - metric::ICON_SM / 2.0),
            egui::Vec2::splat(metric::ICON_SM),
        );
        icon.paint(ui.painter(), box_, colour, 1.0);
        right = box_.left() - space::XS;
    }
    let galley = fitted(ui, label, (right - left).max(0.0), colour);
    ui.painter().galley(
        egui::pos2(left, inner.center().y - galley.size().y / 2.0),
        galley,
        colour,
    );
    response
}

/// A button with an outline and no body: the design's "add" action.
///
/// It is drawn as an outline precisely because it adds an empty thing. A
/// filled button at the end of a filled list reads as one more item in it.
pub fn outlined_button(
    ui: &mut egui::Ui,
    icon: crate::icon::Icon,
    label: &str,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(
        egui::vec2(ui.available_width(), metric::BUTTON),
        egui::Sense::click(),
    );
    let colour = if response.hovered() { INK } else { INK_MUTED };
    let edge = if response.hovered() { INK_MUTED } else { EDGE };
    ui.painter().rect_stroke(
        rect,
        radius::BUTTON,
        egui::Stroke::new(1.0, edge),
        egui::StrokeKind::Inside,
    );
    let inner = rect.shrink(space::SM);
    let box_ = egui::Rect::from_min_size(
        egui::pos2(inner.left(), inner.center().y - 7.0),
        egui::Vec2::splat(14.0),
    );
    icon.paint(ui.painter(), box_, colour, 1.0);
    ui.painter().text(
        egui::pos2(box_.right() + space::SM, inner.center().y),
        egui::Align2::LEFT_CENTER,
        label,
        egui::FontId::proportional(self::text::BODY),
        colour,
    );
    response
}

/// Two lines: a name in ink and an identifier under it in muted.
///
/// The part browser, the inspector and the pose page's group header are all
/// this, which is why it is a function.
pub fn titled(ui: &mut egui::Ui, name: &str, under: &str, big: bool) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::XXS;
        let size = if big { self::text::TITLE } else { self::text::BODY };
        ui.label(egui::RichText::new(name).size(size).color(INK));
        ui.label(egui::RichText::new(under).size(self::text::LABEL).color(INK_MUTED));
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_greys_stack_from_dark_to_light() {
        // Depth is which grey, so the order has to hold: canvas is the floor,
        // and anything on it must be lighter or it reads as a hole.
        let brightness = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(brightness(CANVAS) < brightness(PANEL));
        assert!(brightness(PANEL) < brightness(RAISED));
        assert!(brightness(RAISED) < brightness(HAIRLINE));
        assert!(brightness(HAIRLINE) < brightness(EDGE));
    }

    #[test]
    fn the_brand_ramp_runs_dark_to_light() {
        // A selected row sits inside a group tinted the same hue and is
        // brightened again under the pointer. If any two were the same value
        // one of the three states would be invisible.
        let brightness = |c: Color32| c.r() as u32 + c.g() as u32 + c.b() as u32;
        assert!(brightness(ACCENT_DEEP) < brightness(ACCENT));
        assert!(brightness(ACCENT) < brightness(ACCENT_BRIGHT));
    }

    #[test]
    fn every_role_name_points_at_the_spec() {
        // The aliases are the only way the panels reach a colour, so a role
        // that stopped naming a field of `COLORS` would be a value invented
        // here — which is the one thing this file exists to prevent.
        for (role, spec) in [
            (CANVAS, COLORS.background_primary),
            (PANEL, COLORS.background_secondary),
            (RAISED, COLORS.background_third),
            (INK_BRIGHT, COLORS.background_fourth),
            (INK, COLORS.font_primary),
            (INK_MUTED, COLORS.font_secondary),
            (HAIRLINE, COLORS.border_primary),
            (ACCENT, COLORS.brand_primary),
            (ACCENT_DEEP, COLORS.brand_secondary),
            (ACCENT_BRIGHT, COLORS.brand_hover),
            (WARN, COLORS.brand_hover),
        ] {
            assert_eq!(role, spec);
        }
    }

    /// WCAG contrast ratio of two colours.
    fn contrast(a: Color32, b: Color32) -> f32 {
        let lum = |c: Color32| {
            let lin = |v: u8| {
                let v = v as f32 / 255.0;
                if v <= 0.039_28 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
            };
            0.2126 * lin(c.r()) + 0.7152 * lin(c.g()) + 0.0722 * lin(c.b())
        };
        let (x, y) = (lum(a), lum(b));
        (x.max(y) + 0.05) / (x.min(y) + 0.05)
    }

    #[test]
    fn muted_text_passes_aa() {
        // Labels are 11 px, so they get no large-text allowance: 4.5:1.
        for ground in [CANVAS, PANEL, RAISED] {
            for (name, ink) in [("INK", INK), ("INK_MUTED", INK_MUTED), ("BAD", BAD)] {
                let ratio = contrast(ink, ground);
                assert!(ratio >= 4.5, "{name} on {ground:?} is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn there_are_exactly_three_type_sizes() {
        let sizes = [text::LABEL, text::BODY, text::TITLE];
        let unique: std::collections::HashSet<u32> =
            sizes.iter().map(|s| s.to_bits()).collect();
        assert_eq!(unique.len(), 3, "a fourth size is a decision, not a nudge");
        assert!(sizes.windows(2).all(|w| w[0] < w[1]));
    }

    #[test]
    fn the_bundled_font_is_a_font() {
        // `include_bytes!` will happily bake in an empty or wrong file, and
        // egui answers a broken face with empty boxes rather than an error.
        assert!(WANTED_SANS.len() > 100_000, "{} bytes", WANTED_SANS.len());
        assert_eq!(&WANTED_SANS[..4], &[0x00, 0x01, 0x00, 0x00], "a TrueType face");
    }

    #[test]
    fn the_weight_the_design_asks_for_is_on_the_axis() {
        // Asking for a weight the face does not have is not an error either:
        // skrifa clamps to the axis, and the text comes out at whatever the
        // nearest end happens to be.
        let face = egui::FontData::from_static(WANTED_SANS);
        let axes = face.variation_axes();
        let weight = axes
            .iter()
            .find(|a| a.tag == egui::epaint::text::Tag::new(b"wght"))
            .expect("Wanted Sans varies by weight");
        assert!(
            weight.range.min <= WEIGHT && WEIGHT <= weight.range.max,
            "wght runs {}..={}, and the design wants {WEIGHT}",
            weight.range.min,
            weight.range.max
        );
        assert_ne!(
            weight.default, WEIGHT,
            "if the default were 500 the tweak would be dead code"
        );
    }
}
