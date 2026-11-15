//! The line icons: Lucide, read from the SVGs rather than redrawn.
//!
//! These used to be hand-plotted polylines. They are now the real Lucide
//! files, vendored under `assets/icons/lucide`, flattened by [`crate::svg`]
//! at first use. The drawing stays a set of line segments either way — which
//! is the point, and not a stylistic one: `app.rs` has a test
//! (`every_label_uses_a_character_the_font_has`) that exists because someone
//! reached for `＋` and `▲` and got empty boxes on screen, with nothing in
//! the build or the tests noticing. An icon drawn from points cannot fail
//! that way, and an icon that failed to parse fails a test here instead.
//!
//! Lucide draws on a 24-unit box with a 2-unit stroke, so a 16-pixel icon
//! gets a 1.33-pixel line. That ratio is kept rather than pinned to 1 px:
//! pinning it makes the small icons heavy and the large ones spidery.

use std::sync::OnceLock;

use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};

use crate::theme;

/// The icons the shell uses, named for what they mean here rather than for
/// the Lucide file behind them — `Rig` is the pose page's mark, and would
/// want a different drawing if that page stopped being about joints.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Icon {
    /// BUILD.
    Brick,
    /// POSE.
    Rig,
    /// ANALYZE.
    Balance,
    /// PHOTO.
    Camera,
    /// Preferences.
    Gear,
    /// The search box.
    Search,
    /// Add: a new step, a new document, a new assembly.
    Plus,
    /// Close a document, clear a field.
    Close,
    /// A group that is open.
    ChevronDown,
    /// A group that is folded away.
    ChevronRight,
    /// Visible.
    Eye,
    /// Hidden.
    EyeOff,
    /// A part inside a step — the row marker.
    Piece,
    /// Undo, in the app bar.
    Undo,
    /// Redo, in the app bar.
    Redo,
    /// Show or hide the context panel on the left.
    PanelLeft,
    /// Show or hide the inspector on the right.
    PanelRight,
    /// More: the rest of a menu.
    More,
    /// The command palette.
    Command,
    /// The window's own mark, in the title bar.
    ///
    /// **Not Lucide.** Every other icon here names a common action, and
    /// Lucide has the better drawing of each. A product's mark is the one
    /// picture that must not be a stock icon.
    Logo,
}

impl Icon {
    const ALL: [Self; 20] = [
        Self::Brick,
        Self::Rig,
        Self::Balance,
        Self::Camera,
        Self::Gear,
        Self::Search,
        Self::Plus,
        Self::Close,
        Self::ChevronDown,
        Self::ChevronRight,
        Self::Eye,
        Self::EyeOff,
        Self::Piece,
        Self::Undo,
        Self::Redo,
        Self::PanelLeft,
        Self::PanelRight,
        Self::More,
        Self::Command,
        Self::Logo,
    ];

    /// The Lucide file, and the source it was read from.
    fn source(self) -> Option<&'static str> {
        Some(match self {
            Self::Brick => include_str!("../../../assets/icons/lucide/blocks.svg"),
            Self::Rig => include_str!("../../../assets/icons/lucide/person-standing.svg"),
            Self::Balance => include_str!("../../../assets/icons/lucide/scale.svg"),
            Self::Camera => include_str!("../../../assets/icons/lucide/camera.svg"),
            Self::Gear => include_str!("../../../assets/icons/lucide/settings.svg"),
            Self::Search => include_str!("../../../assets/icons/lucide/search.svg"),
            Self::Plus => include_str!("../../../assets/icons/lucide/plus.svg"),
            Self::Close => include_str!("../../../assets/icons/lucide/x.svg"),
            Self::ChevronDown => include_str!("../../../assets/icons/lucide/chevron-down.svg"),
            Self::ChevronRight => include_str!("../../../assets/icons/lucide/chevron-right.svg"),
            Self::Eye => include_str!("../../../assets/icons/lucide/eye.svg"),
            Self::EyeOff => include_str!("../../../assets/icons/lucide/eye-off.svg"),
            Self::Piece => include_str!("../../../assets/icons/lucide/box.svg"),
            Self::Undo => include_str!("../../../assets/icons/lucide/undo-2.svg"),
            Self::Redo => include_str!("../../../assets/icons/lucide/redo-2.svg"),
            Self::PanelLeft => include_str!("../../../assets/icons/lucide/panel-left.svg"),
            Self::PanelRight => include_str!("../../../assets/icons/lucide/panel-right.svg"),
            Self::More => include_str!("../../../assets/icons/lucide/ellipsis.svg"),
            Self::Command => include_str!("../../../assets/icons/lucide/command.svg"),
            Self::Logo => return None,
        })
    }

    /// Litor's own isometric box mark, as drawn in the supplied main-page export.
    fn logo() -> crate::svg::Drawing {
        crate::svg::Drawing {
            box_size: 24.0,
            stroke_width: 2.0,
            paths: vec![
                vec![
                    [12.0, 2.0],
                    [22.0, 8.0],
                    [22.0, 17.0],
                    [12.0, 23.0],
                    [2.0, 17.0],
                    [2.0, 8.0],
                    [12.0, 2.0],
                ],
                vec![[2.0, 8.0], [12.0, 14.0], [22.0, 8.0]],
                vec![[12.0, 14.0], [12.0, 23.0]],
            ],
        }
    }

    /// The flattened drawing, read once.
    ///
    /// Thirteen files of about four hundred bytes; parsing them costs less
    /// than a frame and happens on the first icon drawn, not at startup.
    fn drawing(self) -> &'static crate::svg::Drawing {
        static CACHE: OnceLock<Vec<crate::svg::Drawing>> = OnceLock::new();
        let cache = CACHE.get_or_init(|| {
            Icon::ALL
                .iter()
                .map(|icon| match icon.source() {
                    // An unparseable file would be an invisible icon, so this
                    // is loud rather than empty — and `every_icon_draws_
                    // something` reaches it before a user could.
                    Some(svg) => crate::svg::parse(svg)
                        .unwrap_or_else(|| panic!("{icon:?} is not a readable Lucide SVG")),
                    None => Icon::logo(),
                })
                .collect()
        });
        let index = Self::ALL.iter().position(|i| *i == self).unwrap_or(0);
        &cache[index]
    }

    /// Paint the icon into a box.
    ///
    /// `weight` scales the line: 1.0 is Lucide's own, which at 16 pixels is
    /// 1.33 px. The title-bar mark passes more.
    pub fn paint(self, painter: &egui::Painter, rect: Rect, color: Color32, weight: f32) {
        // Square and centred: a stretched icon is the one thing a line
        // drawing cannot survive.
        let side = rect.width().min(rect.height());
        let box_ = Rect::from_center_size(rect.center(), Vec2::splat(side));
        let drawing = self.drawing();
        let scale = side / drawing.box_size;
        let stroke = Stroke::new(drawing.stroke_width * scale * weight, color);
        for path in &drawing.paths {
            let points: Vec<Pos2> =
                path.iter().map(|p| box_.min + Vec2::new(p[0], p[1]) * scale).collect();
            painter.add(egui::Shape::line(points, stroke));
        }
    }
}

/// An icon with no box around it, drawn inline in a row.
pub fn glyph(ui: &mut Ui, icon: Icon, size: f32, color: Color32) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(size), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        icon.paint(ui.painter(), rect, color, 1.0);
    }
    response
}

/// A clickable icon in a square box — the mode rail, the close on a chip,
/// the round button in the title bar.
///
/// `on` is what the design calls selected: the box gets the raised grey and
/// the icon goes from muted to ink. Nothing moves, because the box is there
/// at rest too, just transparent.
pub fn button(
    ui: &mut Ui,
    icon: Icon,
    box_size: f32,
    icon_size: f32,
    on: bool,
    round: bool,
) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(box_size), egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let radius = if round { theme::radius::PILL } else { theme::radius::CARD };
        let fill = if on && response.hovered() {
            theme::PRESSED
        } else if on {
            theme::SELECTED
        } else if response.hovered() {
            theme::HOVER
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, radius, fill);
        }
        let color = if on || response.hovered() { theme::INK } else { theme::INK_MUTED };
        let inner = Rect::from_center_size(rect.center(), Vec2::splat(icon_size));
        icon.paint(ui.painter(), inner, color, 1.0);
    }
    response
}

/// One mode in the rail: its mark with its name under it.
pub fn rail_tab(ui: &mut Ui, icon: Icon, name: &str, on: bool) -> egui::Response {
    let size = Vec2::new(theme::metric::RAIL - 2.0 * theme::space::XS, theme::metric::RAIL_TAB);
    let (rect, response) = ui.allocate_exact_size(size, egui::Sense::click());
    if ui.is_rect_visible(rect) {
        let fill = if on && response.hovered() {
            theme::PRESSED
        } else if on {
            theme::SELECTED
        } else if response.hovered() {
            theme::HOVER
        } else {
            Color32::TRANSPARENT
        };
        if fill != Color32::TRANSPARENT {
            ui.painter().rect_filled(rect, theme::radius::CARD, fill);
        }
        let color = if on || response.hovered() { theme::INK } else { theme::INK_MUTED };
        let glyph = Rect::from_center_size(
            egui::pos2(rect.center().x, rect.top() + theme::space::SM + theme::metric::ICON / 2.0),
            Vec2::splat(theme::metric::ICON),
        );
        icon.paint(ui.painter(), glyph, color, 1.0);
        ui.painter().text(
            egui::pos2(rect.center().x, rect.bottom() - theme::space::SM),
            egui::Align2::CENTER_BOTTOM,
            name,
            egui::FontId::proportional(theme::text::LABEL),
            color,
        );
    }
    named(&response, name, on);
    response
}

/// Give a drawn control the name a screen reader says and a test finds it
/// by. An icon has no words of its own; a tooltip is not a name.
pub fn named(response: &egui::Response, name: &str, on: bool) {
    let name = name.to_owned();
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::Button, response.enabled(), on, name.clone()));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_icon_draws_something() {
        // The check that makes a bad vendored file loud. A Lucide release
        // that switched an icon to an element `svg.rs` does not read would
        // otherwise show up as a blank square in the rail.
        for icon in Icon::ALL {
            let drawing = icon.drawing();
            assert!(!drawing.paths.is_empty(), "{icon:?} draws nothing");
            for path in &drawing.paths {
                assert!(path.len() >= 2, "{icon:?} has a path that is one point");
            }
        }
    }

    #[test]
    fn every_icon_stays_inside_its_box() {
        // The box is the contract: a point outside it paints over the row
        // next door, and at 12 px that reads as a smudge rather than as a
        // bug, so nobody chases it. Half the stroke may sit outside, which
        // is how Lucide's round caps are drawn.
        for icon in Icon::ALL {
            let drawing = icon.drawing();
            let slack = drawing.stroke_width / 2.0;
            for path in &drawing.paths {
                for p in path {
                    assert!(
                        (-slack..=drawing.box_size + slack).contains(&p[0])
                            && (-slack..=drawing.box_size + slack).contains(&p[1]),
                        "{icon:?} leaves its box at {p:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn product_mark_is_a_closed_isometric_box() {
        let logo = Icon::Logo.drawing();
        assert_eq!(logo.paths[0].first(), logo.paths[0].last());
        assert_eq!(logo.paths[0].len(), 7);
        assert_eq!(logo.paths[2], vec![[12.0, 14.0], [12.0, 23.0]]);
    }

    #[test]
    fn every_icon_is_a_different_picture() {
        // Two modes in the rail sharing a drawing is a mode you cannot find.
        // Comparing the paths catches the mapping mistake that comparing the
        // file names would not: two names, one file.
        for (index, icon) in Icon::ALL.iter().enumerate() {
            for other in &Icon::ALL[index + 1..] {
                assert_ne!(icon.drawing().paths, other.drawing().paths, "{icon:?} and {other:?}");
            }
        }
    }

    #[test]
    fn they_are_all_drawn_on_the_same_box() {
        // Including Litor's own mark, which is not Lucide: an icon on a
        // different box would come out a different size in the same slot.
        for icon in Icon::ALL {
            let drawing = icon.drawing();
            assert_eq!(drawing.box_size, 24.0, "{icon:?}");
            assert_eq!(drawing.stroke_width, 2.0, "{icon:?}");
        }
    }

    #[test]
    fn a_state_pair_is_the_same_drawing_plus_a_stroke() {
        // Eye and EyeOff are one control in two states. Lucide draws the
        // second as the first with a line through it, which is what keeps the
        // toggle reading as a change rather than as a jump.
        let eye = Icon::Eye.drawing().paths.len();
        let off = Icon::EyeOff.drawing().paths.len();
        assert!(off > eye, "eye {eye} paths, eye-off {off}");
    }
}
