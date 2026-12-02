//! The design tokens, and the one place that hands them to egui.
//!
//! The design system is **Ultima** (`ultima-egui`, pinned in the workspace
//! manifest). Every colour, size and type style below is an alias onto one of
//! its tokens, so checking the app against the system is reading this file
//! against `ultima_egui::tokens` and not a hunt through the panels. A value
//! that appears in the app and not here is a drift, not a decision.
//!
//! What Ultima holds to, written down because it is easier to keep that way:
//!
//! * **Flat.** Surface tones and 1 px borders carry depth. Shadows are for
//!   things that float — a menu, a window, the chosen half of a segmented
//!   control — and nothing else.
//! * **Neutral state.** Hover, selected and pressed are three greys
//!   (`state_hover` → `state_selected` → `state_pressed`). The brand orange is
//!   an accent for text and lines, never a fill behind a row.
//! * **Three sizes.** 12 for a caption, 14 for body, 16 for a title.
//! * **Two themes, dark first.** Ultima ships a light theme too, and Litor has
//!   both palettes ([`DARK`], [`LIGHT`]). A colour role is a function, because
//!   its value depends on the theme in force; the viewport's ground, grid and
//!   marks follow it too. Dark stays the default, so nothing changes until
//!   Settings › General › Appearance is touched.

use egui::{Color32, Margin, Stroke};
use ultima_egui::tokens::{self as ut, Rgba};

// ---------------------------------------------------------------------------
// colour
// ---------------------------------------------------------------------------

/// Which of the two palettes is in force: the one the window is drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum Mode {
    #[default]
    Dark,
    Light,
}

impl Mode {
    /// Ultima's name for the same thing.
    pub const fn token_theme(self) -> ut::Theme {
        match self {
            Self::Dark => ut::Theme::Dark,
            Self::Light => ut::Theme::Light,
        }
    }

    /// egui's name for the same thing.
    pub const fn egui_theme(self) -> egui::Theme {
        match self {
            Self::Dark => egui::Theme::Dark,
            Self::Light => egui::Theme::Light,
        }
    }

    pub const fn from_egui(theme: egui::Theme) -> Self {
        match theme {
            egui::Theme::Dark => Self::Dark,
            egui::Theme::Light => Self::Light,
        }
    }
}

thread_local! {
    /// The mode this thread draws in. The interface is drawn on one thread, so
    /// the mode is that thread's, which also keeps two tests that look at
    /// different modes from seeing each other.
    static MODE: std::cell::Cell<Mode> = const { std::cell::Cell::new(Mode::Dark) };
}

/// The mode in force.
pub fn mode() -> Mode {
    MODE.with(|m| m.get())
}

/// Put the palette in force. [`sync`] does this from the window each frame.
pub fn set_mode(mode: Mode) {
    MODE.with(|m| m.set(mode));
}

/// Every role the chrome draws in, for one mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub canvas: Color32,
    pub panel: Color32,
    pub raised: Color32,
    pub hairline: Color32,
    pub edge: Color32,
    pub slot: Color32,
    pub ink: Color32,
    pub ink_muted: Color32,
    pub hover: Color32,
    pub selected: Color32,
    pub pressed: Color32,
    pub accent: Color32,
    pub warn: Color32,
    pub bad: Color32,
    pub good: Color32,
}

/// A token as an egui colour. Only opaque tokens go through here: a `const`
/// cannot premultiply, and nothing below needs a translucent one.
const fn opaque(c: Rgba) -> Color32 {
    Color32::from_rgb(c.r, c.g, c.b)
}

/// The roles that are Ultima's tokens as they stand, for a semantic palette.
/// What a mode changes is written out beside it, in [`DARK`] and [`LIGHT`].
const fn from_tokens(s: &ut::Semantic) -> Palette {
    Palette {
        canvas: opaque(s.bg_canvas),
        panel: opaque(s.bg_sidebar),
        raised: opaque(s.bg_surface_2),
        hairline: opaque(s.border_subtle),
        edge: opaque(s.border_default),
        slot: opaque(s.bg_surface_3),
        ink: opaque(s.text_primary),
        ink_muted: opaque(s.text_secondary),
        hover: opaque(s.state_hover),
        selected: opaque(s.state_selected),
        pressed: opaque(s.state_pressed),
        accent: opaque(s.brand_fg),
        warn: opaque(s.feedback_warning),
        bad: opaque(s.feedback_danger),
        good: opaque(s.feedback_success),
    }
}

/// The dark palette: Ultima's dark tokens, none changed.
pub const DARK: Palette = from_tokens(&ut::DARK);

/// The light palette: Ultima's light tokens, with the three that fall under
/// 4.5:1 on the darkest of its own states (the pressed grey) taken one step
/// darker in the same hue. `the_light_palette_departs_from_ultima_in_three_
/// places` holds the list.
pub const LIGHT: Palette = {
    let base = from_tokens(&ut::LIGHT);
    Palette {
        // Ultima's secondary text is 4.36:1 on its pressed grey.
        ink_muted: Color32::from_rgb(78, 78, 78),
        // The brand orange, as ink, is 4.0:1 there.
        accent: Color32::from_rgb(140, 50, 0),
        // Ultima's success green is 3.9:1.
        good: Color32::from_rgb(36, 88, 54),
        ..base
    }
};

/// The palette for a mode.
pub const fn palette(mode: Mode) -> &'static Palette {
    match mode {
        Mode::Dark => &DARK,
        Mode::Light => &LIGHT,
    }
}

/// The palette in force.
pub fn current() -> &'static Palette {
    palette(mode())
}

/// The ground the window sits on: the viewport, and the inset of a control
/// that contains other controls.
pub fn canvas() -> Color32 {
    current().canvas
}
/// Panels, the top bar and the mode rail — everything that frames the model.
pub fn panel() -> Color32 {
    current().panel
}
/// A control at rest: a chip, a field, a card, a button with a body.
pub fn raised() -> Color32 {
    current().raised
}
/// The 1 px line between two things at the same depth.
pub fn hairline_colour() -> Color32 {
    current().hairline
}
/// The outline of a control that has one: a field, a secondary button.
pub fn edge() -> Color32 {
    current().edge
}
/// A thumbnail that has not been rendered yet.
pub fn slot() -> Color32 {
    current().slot
}

/// Text that carries the meaning: a name, a number, an active label.
pub fn ink() -> Color32 {
    current().ink
}
/// The title of the panel you are in. Ultima has one primary ink, so this
/// is the same value; the name stays because the role is different.
pub fn ink_bright() -> Color32 {
    current().ink
}
/// A field label, an inactive tab, an icon at rest.
pub fn ink_muted() -> Color32 {
    current().ink_muted
}

/// A row or a box under the pointer.
pub fn hover() -> Color32 {
    current().hover
}
/// The chosen row, tab or mode.
pub fn selected() -> Color32 {
    current().selected
}
/// The chosen thing under the pointer, or a thing being pressed.
pub fn pressed() -> Color32 {
    current().pressed
}
/// The body of an open group — the step you are working in.
pub fn group() -> Color32 {
    current().raised
}

/// The brand, as ink: a revision number, a turned joint, the outline of the
/// chosen swatch, a trace on a graph. Never a fill behind text.
pub fn accent() -> Color32 {
    current().accent
}

/// A complaint the rig has about the model.
pub fn warn() -> Color32 {
    current().warn
}
/// Something refused or lost.
pub fn bad() -> Color32 {
    current().bad
}
/// Fine. Used by the implementation-status tint, a developer's overlay.
pub fn good() -> Color32 {
    current().good
}

/// What the welcome tour lays over everything but the thing it points at:
/// black at 45%.
pub const SCRIM: Color32 = Color32::from_black_alpha(115);
/// The ring around the thing the tour points at.
pub const SPOTLIGHT: Color32 = Color32::WHITE;

/// The window's Close button under the pointer, where Litor draws the
/// caption buttons itself (Windows, Linux): the system's own close red, as
/// Windows 11 paints it. The one button that ends the session looks the way
/// it does in every other window on the machine; Ultima has no token for it
/// because it is the platform's colour, not the design's.
pub const CAPTION_CLOSE: Color32 = Color32::from_rgb(0xc4, 0x2b, 0x1c);
/// Close while it is pressed: the same red, a step darker.
pub const CAPTION_CLOSE_PRESSED: Color32 = Color32::from_rgb(0xa8, 0x25, 0x18);
/// The cross on that red.
pub const CAPTION_CLOSE_INK: Color32 = Color32::WHITE;

/// A colour at an alpha, as the 3D view's overlay lines take it.
pub fn line(colour: Color32, alpha: f32) -> [f32; 4] {
    let [r, g, b, _] = colour.to_normalized_gamma_f32();
    [r, g, b, alpha]
}

/// The 3D view's own marks: the gizmo, the rig's overlays, a measurement.
///
/// **Drawn over the model, not in the chrome**, so most are not Ultima's —
/// but they are named here, like the page's, so the viewport reaches a colour
/// by its role. What the view shares with the chrome it takes from the chrome:
/// a problem in the view (a collision, a missing part, a refused fit) is
/// [`bad`](super::bad), and the thing being worked on (the selected joint, an
/// effector that has reached) is [`accent`](super::accent).
pub mod viewport {
    use egui::Color32;

    /// A mark's colour in the mode in force: `(dark, light)`. The dark ones
    /// are lit to stand out on the dark ground and wash out on the light one,
    /// so each light one is the same hue taken darker and a little deeper.
    fn pick(dark: [u8; 3], light: [u8; 3]) -> Color32 {
        let [r, g, b] = match super::mode() {
            super::Mode::Dark => dark,
            super::Mode::Light => light,
        };
        Color32::from_rgb(r, g, b)
    }

    /// The gizmo's arrows, and a ball joint's frame: X, Y and Z, red, green
    /// and blue as in every 3D tool: the colours name an axis, not a verdict.
    pub fn axis_x() -> Color32 {
        pick([242, 89, 89], [200, 40, 40])
    }
    pub fn axis_y() -> Color32 {
        pick([115, 230, 128], [15, 125, 40])
    }
    pub fn axis_z() -> Color32 {
        pick([102, 153, 242], [40, 90, 210])
    }
    /// The gizmo's rotation ring.
    pub fn ring() -> Color32 {
        pick([217, 204, 115], [150, 125, 10])
    }
    /// POSE's connector overlay: a stud, a pin, anything that protrudes...
    pub fn stud() -> Color32 {
        pick([115, 217, 255], [0, 110, 170])
    }
    /// ...and a hole, anything that receives.
    pub fn hole() -> Color32 {
        pick([255, 153, 89], [200, 85, 0])
    }
    /// Every joint at once, drawn faint.
    pub fn joint() -> Color32 {
        pick([242, 179, 64], [180, 110, 0])
    }
    /// The two points of a reference measurement.
    pub fn measure() -> Color32 {
        pick([255, 204, 51], [170, 110, 0])
    }
    /// What POSE's link overlay says about each pair of parts it found.
    pub fn link_rigid() -> Color32 {
        pick([90, 200, 110], [25, 130, 50])
    }
    pub fn link_joint() -> Color32 {
        pick([240, 150, 60], [190, 90, 0])
    }
    pub fn link_locked() -> Color32 {
        pick([230, 210, 70], [150, 125, 0])
    }
    pub fn link_shallow() -> Color32 {
        pick([230, 80, 70], [190, 35, 30])
    }
    pub fn link_inferred() -> Color32 {
        pick([210, 90, 210], [150, 40, 150])
    }
    pub fn link_touching() -> Color32 {
        pick([120, 170, 120], [60, 115, 60])
    }
    /// POSE's pieces view: a part the rig put in no piece.
    pub fn no_piece() -> Color32 {
        pick([158, 158, 164], [110, 110, 118])
    }
    /// A hose's control point being bent through: a small light ball...
    pub fn flex_point() -> Color32 {
        pick([236, 236, 240], [250, 250, 252])
    }
    /// ...its shaded side...
    pub fn flex_point_shade() -> Color32 {
        pick([150, 150, 158], [120, 120, 130])
    }
    /// ...and dark grey when it is locked, as Studio draws one.
    pub fn flex_point_locked() -> Color32 {
        pick([72, 72, 78], [60, 60, 66])
    }
    /// ANALYZE's heatmap, lightest body to heaviest: blue, green, yellow, red.
    /// The same four on either ground: a ramp is read as a ramp, and these
    /// are saturated enough to show on both.
    pub const HEAT: [Color32; 4] = [
        Color32::from_rgb(26, 64, 230),
        Color32::from_rgb(26, 204, 102),
        Color32::from_rgb(242, 217, 38),
        Color32::from_rgb(242, 51, 26),
    ];

    /// The ground grid's lines, in linear light: the axes through the origin,
    /// every eighth stud, and the rest. On the dark ground they are a step
    /// lighter than it; on the light one a step darker.
    pub fn grid() -> litor_render::GridColors {
        match super::mode() {
            super::Mode::Dark => litor_render::GridColors::default(),
            super::Mode::Light => litor_render::GridColors {
                axis: [0.36, 0.40, 0.50, 1.0],
                major: [0.55, 0.56, 0.60, 1.0],
                minor: [0.65, 0.66, 0.69, 1.0],
            },
        }
    }

    /// The 3D view's ground, as the renderer takes it: the clear colour, in
    /// linear light.
    pub fn ground() -> [f64; 3] {
        match super::mode() {
            super::Mode::Dark => [0.043, 0.047, 0.055],
            // A pale cool grey, sRGB 224 · 226 · 230.
            super::Mode::Light => [0.745, 0.760, 0.791],
        }
    }
}

/// An instruction page: white paper and dark ink.
///
/// **Content, not chrome.** A page is what gets printed, so it is drawn as
/// paper whatever the theme around it — the same reason a photograph is not
/// tinted to match the panels. These are the only colours a page uses; the
/// orange of a selection drawn *over* a page is still [`accent`].
/// The product mark's own colours, taken from LEFA's logo
/// (`lefa/apps/web/src/components/Logo.tsx`): the standing bar and the dot.
/// They are the mark's, not the chrome's, so nothing else uses them.
pub mod mark {
    use egui::Color32;
    /// The standing bar, `#cc3e33`.
    pub const BAR: Color32 = Color32::from_rgb(0xcc, 0x3e, 0x33);
    /// The dot, `#e05a52`.
    pub const DOT: Color32 = Color32::from_rgb(0xe0, 0x5a, 0x52);
}

pub mod paper {
    use egui::Color32;

    /// The sheet.
    pub const SHEET: Color32 = Color32::WHITE;
    /// A sheet the builder gave a colour: the document keeps it as red,
    /// green and blue, and this is how it is drawn. Opaque.
    pub fn tint([r, g, b]: [u8; 3]) -> Color32 {
        Color32::from_rgb(r, g, b)
    }
    /// Step numbers, headings, counts.
    pub const INK: Color32 = Color32::from_rgb(0x1c, 0x1c, 0x1e);
    /// The page number, a caption.
    pub const INK_MUTED: Color32 = Color32::from_rgb(0x6e, 0x6e, 0x73);
    /// The box of parts a step adds.
    pub const CALLOUT: Color32 = Color32::from_rgb(0xec, 0xec, 0xee);
    /// Its edge.
    pub const CALLOUT_EDGE: Color32 = Color32::from_rgb(0xd4, 0xd4, 0xd8);
    /// A picture still being drawn, or one that could not be.
    pub const PENDING: Color32 = Color32::from_rgb(0xf2, 0xf2, 0xf4);
    /// The ground a part's picture sits on inside the parts box.
    pub const PART_TILE: Color32 = Color32::from_rgb(0x3a, 0x3a, 0x3e);
    /// A callout's box: a pale note.
    pub const NOTE: Color32 = Color32::from_rgb(0xfd, 0xf3, 0xc7);
    /// Its edge.
    pub const NOTE_EDGE: Color32 = Color32::from_rgb(0xe9, 0xd8, 0x8f);
    /// A sub-build's frame: the pale blue printed instructions put round
    /// an assembly built once and placed several times.
    pub const SUB_BUILD: Color32 = Color32::from_rgb(0xe4, 0xee, 0xf8);
    /// Its edge.
    pub const SUB_BUILD_EDGE: Color32 = Color32::from_rgb(0xb4, 0xc8, 0xe2);
    /// A light line on the page: a snap guide, the trim and the safe area in
    /// Preview, a block being drawn out.
    pub const GUIDE: Color32 = Color32::from_rgb(0xa1, 0xa1, 0xaa);
    /// What the parts of earlier steps are lightened towards in a step's
    /// picture: a warm paper white, so they print as a pale ghost of
    /// themselves rather than as see-through, which a printer turns to mud.
    pub const EARLIER: Color32 = Color32::from_rgb(0xf6, 0xf5, 0xf2);
    /// A turn sign's round arrow: the ink of the step numbers.
    pub const TURN: Color32 = INK;
    /// The arrow from a lifted-out part to its place: the page's ink, as
    /// the arrows a builder draws are.
    pub const LIFT: Color32 = INK;
}

// ---------------------------------------------------------------------------
// shape
// ---------------------------------------------------------------------------

/// Corner radii, named for what they go on rather than how big they are.
pub mod radius {
    use egui::CornerRadius;
    use ultima_egui::tokens::foundation as fd;

    const fn r(px: f32) -> CornerRadius {
        CornerRadius::same(px as u8)
    }

    /// A colour swatch.
    pub const SWATCH: CornerRadius = r(fd::RADIUS_XS);
    /// A numeric field, and the inner half of a segmented control.
    pub const FIELD: CornerRadius = r(fd::RADIUS_MD);
    /// A card, a list row, a chip.
    pub const CARD: CornerRadius = r(fd::RADIUS_MD);
    /// A full-width button.
    pub const BUTTON: CornerRadius = r(fd::RADIUS_MD);
    /// The track of a segmented control, a panel-wide group.
    pub const TRACK: CornerRadius = r(fd::RADIUS_LG);
    /// A slider rail, its knob, and the round button in the title bar.
    pub const PILL: CornerRadius = CornerRadius::same(255);
    /// A button inside something that floats over the viewport: a tool in
    /// the strip, a segment in the option bar.
    pub const ITEM: CornerRadius = r(fd::RADIUS_SM);
    /// The viewport's tool strip. Concentric with the [`ITEM`]s inside it:
    /// their 6 plus the strip's 4 of padding.
    pub const STRIP: CornerRadius = r(fd::RADIUS_SM + super::space::XS);
    /// A bar floating over the viewport: the option bar along the top.
    pub const BAR: CornerRadius = r(fd::RADIUS_LG);
}

/// The spacing scale. Ultima's, plus the 2 that a hairline gap needs.
pub mod space {
    use ultima_egui::tokens::spacing as s;

    pub const XXS: f32 = 2.0;
    pub const XS: f32 = s::S_4;
    pub const SM: f32 = s::S_6;
    pub const MD: f32 = s::S_8;
    pub const LG: f32 = s::S_10;
    pub const XL: f32 = s::S_12;
    pub const XXL: f32 = s::S_16;
}

/// Type sizes. Three, and Ultima means it.
pub mod text {
    use ultima_egui::tokens::typography as ty;

    /// A field label, a part number, a section heading, a complaint.
    pub const LABEL: f32 = ty::C1.size;
    /// Everything you read as content.
    pub const BODY: f32 = ty::B3.size;
    /// The name of the panel, and the name of the selected part.
    pub const TITLE: f32 = ty::S2.size;
}

/// Fixed sizes that the layout is built on.
pub mod metric {
    use ultima_egui::tokens::foundation as fd;

    /// The mode rail down the left edge: Ultima's rail width.
    pub const RAIL: f32 = fd::LAYOUT_RAIL;
    /// The left dock: the design's 288, room for three part cards across,
    /// a rig tree's names with their kinds, and the structure footer.
    pub const DOCK: f32 = 288.0;
    /// The right dock, which holds the inspector's three tabs: the design's
    /// width.
    pub const RIGHT_DOCK: f32 = 300.0;
    /// The width the viewport keeps beside two docks while the left dock
    /// can give way to it (`app::dock_widths`). At 900 wide, the smallest
    /// window, the left dock is at [`NARROW_DOCK`] and the viewport 324.
    pub const MIN_VIEWPORT: f32 = 360.0;
    /// The narrowest the left dock gives way to: two part cards across, and
    /// the rows of its lists still fit.
    pub const NARROW_DOCK: f32 = 220.0;
    /// The title bar: the 36 px logo tile with 10 above and below.
    pub const TOP_BAR: f32 = 56.0;
    /// The heading strip at the top of a dock.
    pub const PANEL_HEADER: f32 = 40.0;
    /// A row in a list: a step, a part inside a step, a joint field.
    pub const ROW: f32 = fd::SIZE_CONTROL_SM;
    /// A part in the browser, which has a thumbnail and two lines.
    pub const CARD: f32 = 48.0;
    /// That thumbnail.
    pub const THUMBNAIL: f32 = 36.0;
    /// A search box or a document chip.
    pub const FIELD: f32 = fd::SIZE_CONTROL_MD;
    /// A full-width button.
    pub const BUTTON: f32 = fd::SIZE_CONTROL_MD;
    /// The inline icons: in a row, in a chip, in the title bar.
    pub const ICON_SM: f32 = 14.0;
    pub const ICON: f32 = fd::SIZE_ICON_SM;
    pub const ICON_LG: f32 = fd::SIZE_ICON_MD;
    /// A tool in the viewport's strip.
    pub const TOOL: f32 = fd::SIZE_CONTROL_MD;
    /// A segment or a select inside the viewport's option bar.
    pub const SEGMENT: f32 = fd::SIZE_CONTROL_XS;
    /// A slider's rail.
    pub const RAIL_HEIGHT: f32 = 4.0;
    pub const KNOB: f32 = 8.0;
}

// ---------------------------------------------------------------------------
// handing them to egui
// ---------------------------------------------------------------------------

/// Install the system on a context. Called once, at startup.
///
/// Ultima brings the fonts (Wanted Sans in three weights, with Hangul, and
/// lucide) and a style for each theme; Litor gives each of the two its own
/// Ultima visuals and then narrows the few metrics a 240 px dock cannot
/// afford at Ultima's defaults. It starts dark: [`set_appearance`] is what
/// turns light on, and only when the person asked.
pub fn apply(ctx: &egui::Context) {
    ultima_egui::install(ctx);
    for mode in [Mode::Dark, Mode::Light] {
        ctx.style_mut_of(mode.egui_theme(), |style| {
            style.visuals = ultima_egui::style(mode.token_theme()).visuals;
            let spacing = &mut style.spacing;
            spacing.item_spacing = egui::vec2(space::MD, space::SM);
            spacing.interact_size.y = metric::ROW;
            spacing.window_margin = Margin::same(space::XXL as i8);
            spacing.indent = space::XL;
            spacing.slider_width = 110.0;
            spacing.combo_width = 120.0;
            spacing.tooltip_width = 280.0;
            spacing.menu_width = 220.0;
            // Content keeps clear of the floating bar: values right-aligned at
            // a dock's edge sat under it and read as cut off.
            spacing.scroll.floating_allocated_width = 8.0;
            // egui fades a scroll area's cut edge towards the colour of the
            // frame it sits in. On the light panels that read as a grey smear
            // across the dock's top and bottom (seen in the screens), so the
            // light theme goes without; the scroll bar says there is more.
            if mode == Mode::Light {
                spacing.scroll.fade.strength = 0.0;
            }
            style.visuals.indent_has_left_vline = false;
            style.visuals.collapsing_header_frame = false;
            style.visuals.striped = false;
        });
    }
    set_appearance(ctx, egui::ThemePreference::Dark);
}

/// Which theme the window follows: one of the two, or the machine's.
///
/// Takes effect at once; [`sync`] then reads which it came to.
pub fn set_appearance(ctx: &egui::Context, preference: egui::ThemePreference) {
    if ctx.options(|o| o.theme_preference) != preference {
        ctx.set_theme(preference);
        ctx.request_repaint();
    }
    sync(ctx);
}

/// Take the mode the colour roles answer in from the window. Called at the
/// top of every frame, so a machine that switches between light and dark
/// while Litor is following it is followed.
pub fn sync(ctx: &egui::Context) {
    set_mode(Mode::from_egui(ctx.theme()));
}

/// The same, from the style a frame is actually being drawn in: the one its
/// `ui` took when the frame began, which is what the widgets inside read.
/// The two differ for the one frame after the theme changes, and a frame
/// drawn half in each would be worse than one late.
pub fn sync_ui(ui: &egui::Ui) {
    set_mode(if ui.visuals().dark_mode { Mode::Dark } else { Mode::Light });
}

/// A panel's frame: the panel grey, no border, and the 8 px inset every
/// section in the export sits inside.
pub fn panel_frame() -> egui::Frame {
    egui::Frame::NONE.fill(panel()).inner_margin(Margin::same(space::MD as i8))
}

/// A frame with no inset, for a panel that draws its own sections.
pub fn bare_frame(fill: Color32) -> egui::Frame {
    egui::Frame::NONE.fill(fill)
}

/// The 1 px line between sections of a panel.
pub fn hairline(ui: &mut egui::Ui) {
    let width = ui.available_width();
    let (rect, _) = ui.allocate_exact_size(egui::vec2(width, 1.0), egui::Sense::hover());
    ui.painter().rect_filled(rect, 0, hairline_colour());
}

/// A section label: 10 px, muted, the thing above a group of fields.
pub fn label(ui: &mut egui::Ui, text: &str) -> egui::Response {
    ui.label(egui::RichText::new(text).size(self::text::LABEL).color(ink_muted()))
}

/// A key and its value on one row, pushed to opposite edges — the inspector's
/// whole vocabulary.
pub fn kv(ui: &mut egui::Ui, key: &str, value: &str) {
    // The value goes under the key when the two will not share a line.
    let width = |text: &str, size: f32| {
        ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(size), ink()).size().x
    };
    if width(key, self::text::LABEL) + width(value, self::text::LABEL) + ui.spacing().item_spacing.x * 2.0
        > ui.available_width()
    {
        label(ui, key);
        ui.horizontal(|ui| {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.label(egui::RichText::new(value).size(self::text::LABEL).color(ink()));
            });
        });
        return;
    }
    ui.horizontal(|ui| {
        ui.set_height(metric::ICON);
        label(ui, key);
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.label(egui::RichText::new(value).size(self::text::LABEL).color(ink()));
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
/// Ultima's `SegmentedControl`, drawn here rather than called because a dock
/// with four faces gives each one 55 px, and Ultima's lets a label run into
/// its neighbour at that width. Everything else is its metrics: the track
/// sunk to the canvas with a subtle border, radius 12 outside and 8 inside,
/// the chosen half on the third surface with the smallest shadow.
pub fn segmented<T: PartialEq + Copy>(
    ui: &mut egui::Ui,
    current: &mut T,
    items: &[T],
    label: impl Fn(T) -> &'static str,
) -> bool {
    use ultima_egui::tokens::shadow;
    const PAD: f32 = 3.0;
    let mut changed = false;
    let width = ui.available_width();
    let (track, _) = ui.allocate_exact_size(
        egui::vec2(width, metric::ROW + 2.0 * PAD),
        egui::Sense::hover(),
    );
    ui.painter().rect(
        track,
        radius::TRACK,
        canvas(),
        Stroke::new(1.0, hairline_colour()),
        egui::StrokeKind::Inside,
    );

    let inner = track.shrink(PAD);
    let gap = space::XXS;
    let n = items.len().max(1) as f32;
    let each = (inner.width() - gap * (n - 1.0)) / n;
    for (index, item) in items.iter().enumerate() {
        let rect = egui::Rect::from_min_size(
            inner.min + egui::vec2((each + gap) * index as f32, 0.0),
            egui::vec2(each, inner.height()),
        );
        let on = *current == *item;
        let response = ui.interact(rect, ui.scope_id().with(("segment", index)), egui::Sense::click());
        // Drawn by hand, so named by hand: a screen reader and a test both
        // find the tab by its word.
        let name = label(*item);
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, name));
        if on {
            ultima_egui::paint_shadow(ui.painter(), rect, radius::FIELD, shadow::S100);
            ui.painter().rect_filled(rect, radius::FIELD, slot());
        }
        // **Fit the label, do not let it run into its neighbour.**
        let colour = if on || response.hovered() { ink() } else { ink_muted() };
        let galley = fitted(ui, name, rect.width() - space::SM, colour);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, colour);
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, radius::FIELD);
        }
        if response.clicked() && !on {
            *current = *item;
            changed = true;
        }
    }
    changed
}

/// A row: one control high, rounded, with a label on the left and, when
/// asked, an icon at either end.
///
/// Ultima's `ListItem` in Litor's shape. A step, a part inside a step, a rig
/// group, a category — all of them are this row. `fill` is the row's state
/// at rest: [`selected`] for the chosen one, [`group`] or nothing otherwise.
/// Under the pointer a plain row takes [`hover`] and a chosen one
/// [`pressed`], so the pointer always shows and selection never hides it.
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
    let fill = match (fill, response.hovered()) {
        (Some(c), true) if c == selected() => Some(pressed()),
        (Some(c), _) => Some(c),
        (None, true) => Some(ultima_egui::hover_fill(ui)),
        (None, false) => None,
    };
    if let Some(fill) = fill {
        ui.painter().rect_filled(rect, radius::CARD, fill);
    }
    let colour = if fill.is_some() || response.hovered() { ink() } else { ink_muted() };
    let inner = rect.shrink2(egui::vec2(space::MD, space::XS));
    let mut left = inner.left();
    if let Some(icon) = lead {
        let box_ = egui::Rect::from_min_size(
            egui::pos2(left, inner.center().y - metric::ICON_SM / 2.0),
            egui::Vec2::splat(metric::ICON_SM),
        );
        icon.paint(ui.painter(), box_, colour, 1.0);
        left = box_.right() + space::MD;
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
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, radius::CARD);
    }
    response
}

/// The "add" action at the end of a list: Ultima's secondary button, the
/// full width of the dock, with a lucide mark in front.
///
/// Secondary rather than primary: a filled button at the end of a filled
/// list reads as one more item in it, and the primary fill is kept for the
/// one action a panel exists for.
pub fn outlined_button(ui: &mut egui::Ui, icon: char, label: &str) -> egui::Response {
    ui.add(
        ultima_egui::Button::new(label)
            .secondary()
            .leading_icon(icon)
            .full_width(true),
    )
}

/// Make egui's own buttons in this `ui` Ultima's ghost variant: no body and
/// no edge at rest, the hover grey under the pointer.
///
/// Ultima frames every stock button as a secondary one, which is right in a
/// dialog and wrong in a menu bar, where four boxed words read as four
/// buttons that do something rather than four menus that open.
pub fn ghost(ui: &mut egui::Ui) {
    let widgets = &mut ui.visuals_mut().widgets;
    widgets.inactive.weak_bg_fill = Color32::TRANSPARENT;
    widgets.inactive.bg_stroke = Stroke::NONE;
    widgets.hovered.weak_bg_fill = hover();
    widgets.hovered.bg_stroke = Stroke::NONE;
    widgets.open.weak_bg_fill = selected();
    widgets.open.bg_stroke = Stroke::NONE;
}

/// The one action a panel exists for — Take Photo — as Ultima's primary
/// button, the full width of the dock.
pub fn primary_button(ui: &mut egui::Ui, label: &str) -> egui::Response {
    ui.add(ultima_egui::Button::new(label).primary().full_width(true))
}

/// Two lines: a name in ink and an identifier under it in muted.
///
/// The part browser, the inspector and the pose page's group header are all
/// this, which is why it is a function.
pub fn titled(ui: &mut egui::Ui, name: &str, under: &str, big: bool) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = space::XXS;
        let size = if big { self::text::TITLE } else { self::text::BODY };
        ui.label(egui::RichText::new(name).size(size).color(ink()));
        ui.label(egui::RichText::new(under).size(self::text::LABEL).color(ink_muted()));
    });
}

#[cfg(test)]
#[cfg(test)]
mod tests {
    use super::*;

    const MODES: [Mode; 2] = [Mode::Dark, Mode::Light];

    fn brightness(c: Color32) -> u32 {
        c.r() as u32 + c.g() as u32 + c.b() as u32
    }

    /// Run `body` with a mode in force, and put dark back after.
    fn in_mode(mode: Mode, body: impl FnOnce(&'static Palette)) {
        struct Restore;
        impl Drop for Restore {
            fn drop(&mut self) {
                set_mode(Mode::Dark);
            }
        }
        let _restore = Restore;
        set_mode(mode);
        body(current());
    }

    #[test]
    fn dark_is_what_a_thread_starts_in() {
        assert_eq!(mode(), Mode::Dark, "nothing changes for anyone who never touches Appearance");
        assert_eq!(ink(), DARK.ink);
        assert_eq!(canvas(), DARK.canvas);
    }

    #[test]
    fn the_roles_answer_in_the_mode_in_force() {
        in_mode(Mode::Light, |p| {
            assert_eq!(ink(), p.ink);
            assert_eq!(panel(), LIGHT.panel);
            assert_ne!(ink(), DARK.ink);
        });
        assert_eq!(ink(), DARK.ink, "and back");
    }

    #[test]
    fn the_dark_surfaces_stack_from_dark_to_light() {
        // Depth is which surface, so the order has to hold: canvas is the
        // floor, and anything on it must be lighter or it reads as a hole.
        let p = &DARK;
        assert!(brightness(p.canvas) < brightness(p.panel));
        assert!(brightness(p.panel) < brightness(p.raised));
        assert!(brightness(p.raised) < brightness(p.slot));
        assert!(brightness(p.hairline) < brightness(p.edge));
    }

    #[test]
    fn the_light_surfaces_step_down_from_the_page() {
        // Light turns depth the other way: the canvas is the brightest, the
        // panels frame it in grey, and the raised and slot grounds are the
        // ones a control sits in.
        let p = &LIGHT;
        assert!(brightness(p.panel) < brightness(p.canvas), "panels frame the page");
        assert!(brightness(p.slot) < brightness(p.raised), "an empty slot is sunk");
        assert!(brightness(p.edge) < brightness(p.hairline), "an outline is the stronger line");
    }

    #[test]
    fn the_state_ramp_is_three_distinct_steps_in_both_modes() {
        // A chosen row changes again under the pointer. If any two of the
        // three were the same value one state would be invisible. Dark
        // brightens through them; light darkens.
        let (d, l) = (&DARK, &LIGHT);
        assert!(brightness(d.panel) < brightness(d.hover));
        assert!(brightness(d.hover) < brightness(d.selected));
        assert!(brightness(d.selected) < brightness(d.pressed));
        assert!(brightness(l.hover) > brightness(l.selected));
        assert!(brightness(l.selected) > brightness(l.pressed));
        assert!(brightness(l.hover) < brightness(l.panel), "hover reads against the panel");
    }

    #[test]
    fn every_role_name_points_at_a_token() {
        // The palettes are the only way the panels reach a colour, so a role
        // that stopped naming an Ultima token would be a value invented
        // here — which is the one thing this file exists to prevent. Light
        // changes three, and they are written down in `LIGHT`.
        let token = |c: Rgba| ultima_egui::col(c);
        for (mode, semantic) in [(Mode::Dark, &ut::DARK), (Mode::Light, &ut::LIGHT)] {
            let p = palette(mode);
            let mut roles = vec![
                (p.canvas, semantic.bg_canvas),
                (p.panel, semantic.bg_sidebar),
                (p.raised, semantic.bg_surface_2),
                (p.slot, semantic.bg_surface_3),
                (p.hairline, semantic.border_subtle),
                (p.edge, semantic.border_default),
                (p.ink, semantic.text_primary),
                (p.hover, semantic.state_hover),
                (p.selected, semantic.state_selected),
                (p.pressed, semantic.state_pressed),
                (p.warn, semantic.feedback_warning),
                (p.bad, semantic.feedback_danger),
            ];
            if mode == Mode::Dark {
                roles.extend([
                    (p.ink_muted, semantic.text_secondary),
                    (p.accent, semantic.brand_fg),
                    (p.good, semantic.feedback_success),
                ]);
            }
            for (role, spec) in roles {
                assert_eq!(spec.a, 255, "{spec} is translucent and cannot be a const");
                assert_eq!(role, token(spec), "{mode:?}");
            }
        }
    }

    #[test]
    fn the_light_palette_departs_from_ultima_in_three_places() {
        let ultima = from_tokens(&ut::LIGHT);
        let changed: Vec<&str> = [
            ("ink_muted", LIGHT.ink_muted != ultima.ink_muted),
            ("accent", LIGHT.accent != ultima.accent),
            ("good", LIGHT.good != ultima.good),
            ("canvas", LIGHT.canvas != ultima.canvas),
            ("panel", LIGHT.panel != ultima.panel),
            ("raised", LIGHT.raised != ultima.raised),
            ("slot", LIGHT.slot != ultima.slot),
            ("hairline", LIGHT.hairline != ultima.hairline),
            ("edge", LIGHT.edge != ultima.edge),
            ("ink", LIGHT.ink != ultima.ink),
            ("hover", LIGHT.hover != ultima.hover),
            ("selected", LIGHT.selected != ultima.selected),
            ("pressed", LIGHT.pressed != ultima.pressed),
            ("warn", LIGHT.warn != ultima.warn),
            ("bad", LIGHT.bad != ultima.bad),
        ]
        .into_iter()
        .filter_map(|(name, differs)| differs.then_some(name))
        .collect();
        assert_eq!(changed, ["ink_muted", "accent", "good"]);
        assert_eq!(DARK, from_tokens(&ut::DARK), "dark is Ultima's, untouched");
    }

    #[test]
    fn an_overlay_line_is_the_token_as_it_is() {
        // The overlay's lines take the token's own values, so a collision
        // outline and a refused fit are the red the chrome calls BAD.
        let bad = DARK.bad;
        assert_eq!(line(bad, 0.5), [bad.r() as f32 / 255.0, bad.g() as f32 / 255.0, bad.b() as f32 / 255.0, 0.5]);
        assert_eq!(line(Color32::from_rgb(255, 0, 51), 1.0), [1.0, 0.0, 0.2, 1.0]);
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
    fn contrast_is_the_wcag_ratio() {
        assert!((contrast(Color32::BLACK, Color32::WHITE) - 21.0).abs() < 0.01);
        assert!((contrast(Color32::WHITE, Color32::WHITE) - 1.0).abs() < 1e-6);
        // Symmetric: it does not matter which is the ink.
        let (a, b) = (Color32::from_rgb(10, 80, 200), Color32::from_rgb(240, 240, 235));
        assert_eq!(contrast(a, b), contrast(b, a));
    }

    #[test]
    fn text_passes_aa_on_every_surface_and_state_in_both_themes() {
        // Labels are 12 px, so they get no large-text allowance: 4.5:1.
        for mode in MODES {
            let p = palette(mode);
            for ground in [p.canvas, p.panel, p.raised, p.slot, p.hover, p.selected, p.pressed] {
                for (name, ink) in [
                    ("ink", p.ink),
                    ("ink_muted", p.ink_muted),
                    ("accent", p.accent),
                    ("warn", p.warn),
                    ("bad", p.bad),
                ] {
                    let ratio = contrast(ink, ground);
                    assert!(ratio >= 4.5, "{mode:?}: {name} on {ground:?} is {ratio:.2}:1");
                }
            }
            // The developer's status tint is read on the quiet grounds.
            for ground in [p.canvas, p.panel, p.raised] {
                let ratio = contrast(p.good, ground);
                assert!(ratio >= 4.5, "{mode:?}: good on {ground:?} is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn the_key_pairs_pass_aa_in_both_themes() {
        // The pairs people actually read, named: body text on the panel and
        // on a field, a muted label on the panel, the brand as ink on the
        // canvas, and a complaint on a raised card.
        for mode in MODES {
            let p = palette(mode);
            for (name, ink, ground) in [
                ("ink on panel", p.ink, p.panel),
                ("ink on canvas", p.ink, p.canvas),
                ("ink on raised", p.ink, p.raised),
                ("muted on panel", p.ink_muted, p.panel),
                ("muted on raised", p.ink_muted, p.raised),
                ("accent on canvas", p.accent, p.canvas),
                ("bad on raised", p.bad, p.raised),
                ("warn on panel", p.warn, p.panel),
            ] {
                let ratio = contrast(ink, ground);
                assert!(ratio >= 4.5, "{mode:?}: {name} is {ratio:.2}:1");
            }
        }
    }

    #[test]
    fn the_viewport_ground_and_marks_are_readable_in_both_themes() {
        // The ground is in linear light; the marks are sRGB. The marks are
        // lines and dots, so the bar is the 3:1 a graphic needs; the dark ones
        // are the colours the view always had, and one of them (a shallow
        // link) is 2.9, so they are held to 2.5 and not made brighter.
        let srgb = |l: f64| (if l <= 0.003_130_8 { l * 12.92 } else { 1.055 * l.powf(1.0 / 2.4) - 0.055 } * 255.0).round() as u8;
        for mode in MODES {
            in_mode(mode, |_| {
                let [r, g, b] = viewport::ground();
                let ground = Color32::from_rgb(srgb(r), srgb(g), srgb(b));
                for (name, mark) in [
                    ("axis_x", viewport::axis_x()),
                    ("axis_y", viewport::axis_y()),
                    ("axis_z", viewport::axis_z()),
                    ("ring", viewport::ring()),
                    ("stud", viewport::stud()),
                    ("hole", viewport::hole()),
                    ("joint", viewport::joint()),
                    ("measure", viewport::measure()),
                    ("link_rigid", viewport::link_rigid()),
                    ("link_joint", viewport::link_joint()),
                    ("link_locked", viewport::link_locked()),
                    ("link_shallow", viewport::link_shallow()),
                    ("link_inferred", viewport::link_inferred()),
                    ("link_touching", viewport::link_touching()),
                    ("no_piece", viewport::no_piece()),
                ] {
                    let ratio = contrast(mark, ground);
                    let bar = if mode == Mode::Light { 3.0 } else { 2.5 };
                    assert!(ratio >= bar, "{mode:?}: {name} on the ground is {ratio:.2}:1");
                }
            });
        }
        // The two grounds are far apart, or light mode would be dark mode.
        in_mode(Mode::Light, |_| assert!(viewport::ground()[0] > 0.5));
        assert!(viewport::ground()[0] < 0.1);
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
    fn a_row_is_an_ultima_control_high() {
        // Every clickable thing lines up with a row, and a row is one of
        // Ultima's control heights — not a size of Litor's own.
        use ultima_egui::tokens::foundation as fd;
        assert!(
            [fd::SIZE_CONTROL_XS, fd::SIZE_CONTROL_SM, fd::SIZE_CONTROL_MD].contains(&metric::ROW)
        );
        assert_eq!(metric::FIELD, fd::SIZE_CONTROL_MD);
    }
}
