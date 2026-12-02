//! The window's own frame, where the system draws none.
//!
//! On macOS the system title bar is hidden and AppKit's traffic lights are
//! set into Litor's top bar (`crate::macos`). Windows and Linux have nothing
//! like that to borrow: a window either has the system's whole title bar,
//! which stacked a second bar over Litor's 56 px one, or none at all. So
//! there the window is undecorated (`main.rs`) and Litor draws what the
//! system would have:
//!
//! * the caption buttons — Minimise, Maximise or Restore, and Close — at the
//!   right end of the top bar, flat, 46 px wide and the bar's full height,
//!   as Windows 11 draws them;
//! * a band a few points wide around the edges that resizes the window, and
//!   a 1 px hairline that is the window's edge.
//!
//! Neither is drawn while the window is maximised or full screen: there is
//! no edge to hold, and a hairline around the screen is not a window's.
//!
//! [`WindowChrome`] says which of the two the top bar draws. It defaults to
//! the host's, and can be set to the other so a test or a screenshot on a
//! Mac can see the Windows bar.

use egui::viewport::ResizeDirection;
use egui::{Context, CursorIcon, Id, LayerId, Order, Rect, Sense, Stroke, ViewportCommand, pos2, vec2};

use crate::i18n::t;
use crate::icon::Icon;
use crate::theme;
use crate::ui::kit::Tip;

/// One caption button: Windows 11's width, the top bar's height.
pub const CAPTION_WIDTH: f32 = 46.0;
/// How far in from the window's edge a press resizes it.
pub const RESIZE_EDGE: f32 = 5.0;
/// How far along each edge from a corner a press resizes both ways.
pub const RESIZE_CORNER: f32 = 10.0;
/// The caption glyphs: Windows draws its own at about 10 px, which is
/// Lucide's box at this size.
const CAPTION_GLYPH: f32 = theme::metric::ICON_SM;

/// Whose window furniture the top bar draws.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowChrome {
    /// macOS: the system's traffic lights at the left, room kept for them,
    /// and nothing drawn at the right.
    Mac,
    /// Windows and Linux: an undecorated window, and Litor's own caption
    /// buttons, resize edges and hairline.
    Windows,
}

impl WindowChrome {
    /// The chrome this machine's windows have.
    pub const fn host() -> Self {
        if cfg!(target_os = "macos") { Self::Mac } else { Self::Windows }
    }

    /// `mac` or `windows` (or `linux`, which has Windows' furniture), as a
    /// screenshot run names it. Anything else is `None`.
    pub fn from_name(name: &str) -> Option<Self> {
        match name.trim().to_ascii_lowercase().as_str() {
            "mac" | "macos" => Some(Self::Mac),
            "windows" | "win" | "linux" => Some(Self::Windows),
            _ => None,
        }
    }

    /// Whether Litor draws the caption buttons, the resize edges and the
    /// hairline itself.
    pub fn draws_its_own_frame(self) -> bool {
        self == Self::Windows
    }
}

impl Default for WindowChrome {
    fn default() -> Self {
        Self::host()
    }
}

/// One of the caption buttons.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Caption {
    Minimise,
    /// Maximise, or Restore while the window is maximised.
    Maximise,
    Close,
}

impl Caption {
    /// Left to right, as the bar draws them.
    pub const ALL: [Self; 3] = [Self::Minimise, Self::Maximise, Self::Close];

    /// Its name and its tooltip.
    pub fn label(self, maximized: bool) -> &'static str {
        match self {
            Self::Minimise => t("Minimise"),
            Self::Maximise if maximized => t("Restore down"),
            Self::Maximise => t("Maximise"),
            Self::Close => t("Close"),
        }
    }

    /// Its glyph: Lucide's minus, square, the two squares of a window that
    /// can be made smaller again, and the cross.
    pub fn icon(self, maximized: bool) -> Icon {
        match self {
            Self::Minimise => Icon::Minimise,
            Self::Maximise if maximized => Icon::Restore,
            Self::Maximise => Icon::Maximise,
            Self::Close => Icon::Close,
        }
    }

    /// What pressing it asks of the window.
    ///
    /// Close asks exactly what the system's close does, so it lands on the
    /// same guard in `LitorApp::ui`: unsaved work is asked about, and the
    /// window stays.
    pub fn command(self, maximized: bool) -> ViewportCommand {
        match self {
            Self::Minimise => ViewportCommand::Minimized(true),
            Self::Maximise => ViewportCommand::Maximized(!maximized),
            Self::Close => ViewportCommand::Close,
        }
    }
}

/// The caption buttons, laid out as one block of three `CAPTION_WIDTH`
/// boxes the top bar's full height, with no gaps. Returns the one clicked.
///
/// Nothing is drawn, and nothing is returned, for [`WindowChrome::Mac`]:
/// the system's traffic lights are the buttons there.
pub fn caption_buttons(ui: &mut egui::Ui, chrome: WindowChrome, maximized: bool) -> Option<Caption> {
    if !chrome.draws_its_own_frame() {
        return None;
    }
    let size = vec2(CAPTION_WIDTH * Caption::ALL.len() as f32, theme::metric::TOP_BAR);
    let (block, _) = ui.allocate_exact_size(size, Sense::hover());
    // A window in the background dims its caption glyphs, as Windows does.
    let focused = ui.input(|i| i.viewport().focused.unwrap_or(true));
    let mut pressed = None;
    for (i, caption) in Caption::ALL.into_iter().enumerate() {
        let rect = Rect::from_min_size(
            pos2(block.left() + i as f32 * CAPTION_WIDTH, block.top()),
            vec2(CAPTION_WIDTH, block.height()),
        );
        let response = ui.interact(rect, Id::unique("litor.caption").with(i), Sense::click());
        let label = caption.label(maximized);
        let down = response.is_pointer_button_down_on();
        let close = caption == Caption::Close;
        let fill = match (close, down, response.hovered()) {
            (true, true, _) => Some(theme::CAPTION_CLOSE_PRESSED),
            (true, false, true) => Some(theme::CAPTION_CLOSE),
            (false, true, _) => Some(theme::pressed()),
            (false, false, true) => Some(theme::hover()),
            _ => None,
        };
        if let Some(fill) = fill {
            ui.painter().rect_filled(rect, 0, fill);
        }
        let ink = if close && (down || response.hovered()) {
            theme::CAPTION_CLOSE_INK
        } else if focused || response.hovered() {
            theme::ink()
        } else {
            theme::ink_muted()
        };
        caption.icon(maximized).paint(
            ui.painter(),
            Rect::from_center_size(rect.center(), egui::Vec2::splat(CAPTION_GLYPH)),
            ink,
            1.0,
        );
        crate::icon::named(&response, label, false);
        if response.tip(label).clicked() {
            pressed = Some(caption);
        }
    }
    pressed
}

/// Whether a press that has just landed in the top bar landed on one of the
/// controls in it — a caption button, a menu, the document tab, Share —
/// rather than on the bar itself.
///
/// The bar senses drags under everything in it, and egui hands a press on a
/// button the click and the bar the drag, so a press on a button that wanders
/// a few points would otherwise move the window. `bar` is the bar's own
/// interaction id; anything else under the pointer that answers a click or a
/// drag is a control. Labels do not count, so the window still moves by its
/// title.
pub fn press_lands_on_control(ctx: &Context, bar: Id) -> bool {
    let hovered: Vec<Id> = ctx.interaction_snapshot(|s| s.hovered.iter().copied().collect());
    hovered
        .into_iter()
        .filter(|id| *id != bar)
        .filter_map(|id| ctx.read_response(id))
        .any(|r| r.sense.senses_click() || r.sense.senses_drag())
}

/// The bar itself as the window's title bar: a drag from its empty part
/// moves the window, a double-click maximises it or puts it back. Returns
/// what to ask of the window.
///
/// Call it before laying out what sits in the bar, so all of that is on top
/// of it. `pressed_on_control` is kept between frames by the caller: it is
/// decided when the press lands ([`press_lands_on_control`]) and read when
/// the drag starts, a few frames later.
pub fn title_bar(ui: &mut egui::Ui, bar: Rect, pressed_on_control: &mut bool) -> Option<ViewportCommand> {
    // Not focusable: the bar is a handle for the pointer, and as a Tab stop
    // it was the first one in the window, with nothing to say or do.
    let drag = ui.interact(bar, ui.scope_id().with("litor.titlebar"), Sense::CLICK | Sense::DRAG);
    if drag.contains_pointer() && ui.input(|i| i.pointer.any_pressed()) {
        *pressed_on_control = press_lands_on_control(ui.ctx(), drag.id);
    }
    if drag.drag_started() && !*pressed_on_control {
        return Some(ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        let maximized = ui.input(|i| i.viewport().maximized.unwrap_or(false));
        return Some(ViewportCommand::Maximized(!maximized));
    }
    None
}

/// The bands around `screen` that resize the window, each with the way it
/// resizes. The edges run between the corners; each corner is an L,
/// `RESIZE_CORNER` along both edges and `RESIZE_EDGE` deep, so a corner is
/// easy to find without eating into what sits just inside it.
///
/// None while the window is maximised: a maximised window has no edge to
/// drag.
pub fn resize_zones(screen: Rect, maximized: bool) -> Vec<(ResizeDirection, Rect)> {
    if maximized {
        return Vec::new();
    }
    let (e, c) = (RESIZE_EDGE, RESIZE_CORNER);
    let (l, r, t, b) = (screen.left(), screen.right(), screen.top(), screen.bottom());
    let rect = |x0: f32, y0: f32, x1: f32, y1: f32| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    use ResizeDirection as D;
    vec![
        (D::North, rect(l + c, t, r - c, t + e)),
        (D::South, rect(l + c, b - e, r - c, b)),
        (D::West, rect(l, t + c, l + e, b - c)),
        (D::East, rect(r - e, t + c, r, b - c)),
        (D::NorthWest, rect(l, t, l + c, t + e)),
        (D::NorthWest, rect(l, t + e, l + e, t + c)),
        (D::NorthEast, rect(r - c, t, r, t + e)),
        (D::NorthEast, rect(r - e, t + e, r, t + c)),
        (D::SouthWest, rect(l, b - e, l + c, b)),
        (D::SouthWest, rect(l, b - c, l + e, b - e)),
        (D::SouthEast, rect(r - c, b - e, r, b)),
        (D::SouthEast, rect(r - e, b - c, r, b - e)),
    ]
}

/// The pointer over a band that resizes `direction`.
pub fn resize_cursor(direction: ResizeDirection) -> CursorIcon {
    use ResizeDirection as D;
    match direction {
        D::North => CursorIcon::ResizeNorth,
        D::South => CursorIcon::ResizeSouth,
        D::East => CursorIcon::ResizeEast,
        D::West => CursorIcon::ResizeWest,
        D::NorthEast => CursorIcon::ResizeNorthEast,
        D::NorthWest => CursorIcon::ResizeNorthWest,
        D::SouthEast => CursorIcon::ResizeSouthEast,
        D::SouthWest => CursorIcon::ResizeSouthWest,
    }
}

/// The window's edge where Litor draws it: the hairline, and the bands
/// that resize the window. Nothing for [`WindowChrome::Mac`], and nothing
/// while maximised or full screen.
///
/// The bands are small areas on the foreground layer, one per band, so they
/// take the pointer only where they are: a widget a few points further in is
/// as reachable as it was.
pub fn window_edges(ctx: &Context, chrome: WindowChrome) {
    if !chrome.draws_its_own_frame() {
        return;
    }
    let (maximized, fullscreen) =
        ctx.input(|i| (i.viewport().maximized.unwrap_or(false), i.viewport().fullscreen.unwrap_or(false)));
    if maximized || fullscreen {
        return;
    }
    let screen = ctx.viewport_rect();
    ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("litor.window.edge"))).rect_stroke(
        screen,
        0,
        Stroke::new(1.0, theme::hairline_colour()),
        egui::StrokeKind::Inside,
    );
    for (i, (direction, rect)) in resize_zones(screen, false).into_iter().enumerate() {
        let response = egui::Area::new(Id::unique("litor.window.resize").with(i))
            .order(Order::Foreground)
            .fixed_pos(rect.min)
            .constrain(false)
            .movable(false)
            // A pointer's handle, not a Tab stop (see `title_bar`).
            .sense(Sense::DRAG)
            .show(ctx, |ui| {
                ui.set_min_size(rect.size());
                ui.set_max_size(rect.size());
            })
            .response
            .on_hover_cursor(resize_cursor(direction));
        // A drag-only band is dragged from the press itself, so the system
        // takes the resize over while the button is still down.
        if response.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::BeginResize(direction));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_host_chrome_is_this_machines() {
        assert_eq!(WindowChrome::default() == WindowChrome::Mac, cfg!(target_os = "macos"));
        assert_eq!(WindowChrome::from_name("Windows"), Some(WindowChrome::Windows));
        assert_eq!(WindowChrome::from_name(" mac "), Some(WindowChrome::Mac));
        assert_eq!(WindowChrome::from_name("linux"), Some(WindowChrome::Windows));
        assert_eq!(WindowChrome::from_name("beos"), None);
    }

    #[test]
    fn each_caption_asks_the_window_for_its_own_thing() {
        assert_eq!(Caption::Minimise.command(false), ViewportCommand::Minimized(true));
        assert_eq!(Caption::Maximise.command(false), ViewportCommand::Maximized(true));
        assert_eq!(Caption::Maximise.command(true), ViewportCommand::Maximized(false));
        assert_eq!(Caption::Close.command(true), ViewportCommand::Close);
        assert_eq!(Caption::Maximise.label(false), "Maximise");
        assert_eq!(Caption::Maximise.label(true), "Restore down");
        assert_eq!(Caption::Maximise.icon(true), Icon::Restore);
    }

    /// A 400 × 56 bar with a button at its right end; press at `at`, drag 40
    /// points to the right, and say what the bar asked of the window.
    fn press_and_drag(at: egui::Pos2) -> Vec<ViewportCommand> {
        let ctx = Context::default();
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(400.0, 56.0));
        let button = Rect::from_min_size(pos2(300.0, 10.0), vec2(60.0, 36.0));
        let pointer = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        let frames = vec![
            vec![],
            vec![egui::Event::PointerMoved(at)],
            vec![pointer(at, true)],
            vec![egui::Event::PointerMoved(at + vec2(20.0, 0.0))],
            vec![egui::Event::PointerMoved(at + vec2(40.0, 0.0))],
            vec![pointer(at + vec2(40.0, 0.0), false)],
        ];
        let mut on_control = false;
        let mut asked = Vec::new();
        for (i, events) in frames.into_iter().enumerate() {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                time: Some(i as f64 * 0.1),
                events,
                ..Default::default()
            };
            let mut output = ctx.run_ui(input, |ui| {
                asked.extend(title_bar(ui, ui.max_rect(), &mut on_control));
                let _ = ui.put(button, egui::Button::new("Share"));
            });
            output.textures_delta.clear();
        }
        asked
    }

    #[test]
    fn the_bar_moves_the_window_but_a_button_in_it_does_not() {
        assert_eq!(press_and_drag(pos2(100.0, 28.0)), vec![ViewportCommand::StartDrag]);
        assert_eq!(press_and_drag(pos2(320.0, 28.0)), Vec::<ViewportCommand>::new());
    }

    #[test]
    fn the_resize_bands_ring_the_window_and_leave_the_inside_alone() {
        let screen = Rect::from_min_size(pos2(0.0, 0.0), vec2(1440.0, 900.0));
        let zones = resize_zones(screen, false);
        // Twelve bands: four edges, and an L of two at each corner.
        assert_eq!(zones.len(), 12);
        for (i, (_, a)) in zones.iter().enumerate() {
            assert!(screen.contains_rect(*a), "{a:?} is outside the window");
            assert!(a.width() > 0.0 && a.height() > 0.0);
            for (_, b) in &zones[i + 1..] {
                let both = a.intersect(*b);
                assert!(both.width() <= 0.0 || both.height() <= 0.0, "{a:?} overlaps {b:?}");
            }
        }
        let at = |p| zones.iter().find(|(_, r)| r.contains(p)).map(|(d, _)| *d);
        assert_eq!(at(pos2(1.0, 1.0)), Some(ResizeDirection::NorthWest));
        assert_eq!(at(pos2(1438.0, 8.0)), Some(ResizeDirection::NorthEast));
        assert_eq!(at(pos2(720.0, 2.0)), Some(ResizeDirection::North));
        assert_eq!(at(pos2(2.0, 450.0)), Some(ResizeDirection::West));
        assert_eq!(at(pos2(1439.0, 899.0)), Some(ResizeDirection::SouthEast));
        // Just inside the band is the window's own.
        assert_eq!(at(pos2(720.0, RESIZE_EDGE + 1.0)), None);
        assert_eq!(at(pos2(RESIZE_EDGE + 1.0, RESIZE_EDGE + 1.0)), None);
        assert!(resize_zones(screen, true).is_empty(), "a maximised window has no edge to hold");
    }
}
