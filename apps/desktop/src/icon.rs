//! The line icons: Lucide, from Ultima's icon font.
//!
//! These used to be the Lucide SVGs, vendored and flattened to polylines at
//! first use, because a glyph that a font does not have is an empty box on
//! screen and nothing in the build noticed. Both halves of that have moved:
//! Ultima bundles Lucide as a font and ships the code points as constants, and
//! kittest now panics on a missing glyph — and [`tests`] asks the font for
//! every icon here directly.
//!
//! The one picture that is not Lucide is the product's own mark, which is
//! still drawn from points: a product's mark must not be a stock icon.

use egui::{Color32, Pos2, Rect, Stroke, Ui, Vec2};
use ultima_egui::icons as lucide;

/// The icons the shell uses, named for what they mean here rather than for
/// the Lucide glyph behind them — `Rig` is the pose page's mark, and would
/// want a different picture if that page stopped being about joints.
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
    /// INSTRUCTIONS: the manual.
    Book,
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
    /// Minimise the window: a caption button, where Litor draws them.
    Minimise,
    /// Maximise the window.
    Maximise,
    /// Restore a maximised window to its size: two squares, one behind.
    Restore,
    /// The window's own mark, in the title bar. **Not Lucide.**
    Logo,
}

impl Icon {
    #[cfg(test)]
    const ALL: [Self; 24] = [
        Self::Brick,
        Self::Rig,
        Self::Balance,
        Self::Camera,
        Self::Book,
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
        Self::Minimise,
        Self::Maximise,
        Self::Restore,
        Self::Logo,
    ];

    /// The Lucide code point in Ultima's icon font; `None` for the mark.
    pub fn glyph(self) -> Option<char> {
        Some(match self {
            Self::Brick => lucide::BLOCKS,
            Self::Rig => lucide::PERSON_STANDING,
            Self::Balance => lucide::SCALE,
            Self::Camera => lucide::CAMERA,
            Self::Book => lucide::BOOK_OPEN,
            Self::Gear => lucide::SETTINGS,
            Self::Search => lucide::SEARCH,
            Self::Plus => lucide::PLUS,
            Self::Close => lucide::X,
            Self::ChevronDown => lucide::CHEVRON_DOWN,
            Self::ChevronRight => lucide::CHEVRON_RIGHT,
            Self::Eye => lucide::EYE,
            Self::EyeOff => lucide::EYE_OFF,
            Self::Piece => lucide::BOX,
            Self::Undo => lucide::UNDO_2,
            Self::Redo => lucide::REDO_2,
            Self::PanelLeft => lucide::PANEL_LEFT,
            Self::PanelRight => lucide::PANEL_RIGHT,
            Self::More => lucide::ELLIPSIS,
            Self::Command => lucide::COMMAND,
            Self::Minimise => lucide::MINUS,
            Self::Maximise => lucide::SQUARE,
            Self::Restore => lucide::COPY,
            Self::Logo => return None,
        })
    }

    /// The product mark, LEFA's: a standing bar with a slanted top and a
    /// dot at its foot, on the 20-unit box of `Logo.tsx`. The bar's path is
    /// that file's, with its four rounded corners sampled as cubic curves.
    fn mark_bar() -> Vec<[f32; 2]> {
        fn cubic(out: &mut Vec<[f32; 2]>, p0: [f32; 2], c1: [f32; 2], c2: [f32; 2], p1: [f32; 2]) {
            for i in 1..=6 {
                let t = i as f32 / 6.0;
                let u = 1.0 - t;
                let at = |k: usize| u * u * u * p0[k] + 3.0 * u * u * t * c1[k] + 3.0 * u * t * t * c2[k] + t * t * t * p1[k];
                out.push([at(0), at(1)]);
            }
        }
        let mut p = vec![[3.1, 1.6]];
        cubic(&mut p, [3.1, 1.6], [3.1, 0.7], [4.0, 0.1], [4.8, 0.5]);
        p.push([8.4, 2.3]);
        cubic(&mut p, [8.4, 2.3], [8.8, 2.5], [9.1, 2.9], [9.1, 3.4]);
        p.push([9.1, 18.9]);
        cubic(&mut p, [9.1, 18.9], [9.1, 19.5], [8.6, 20.0], [8.0, 20.0]);
        p.push([4.2, 20.0]);
        cubic(&mut p, [4.2, 20.0], [3.6, 20.0], [3.1, 19.5], [3.1, 18.9]);
        p
    }

    /// Paint the icon into a box, square and centred.
    ///
    /// `weight` thickens the mark's line; the font's glyphs have the weight
    /// Lucide gave them.
    pub fn paint(self, painter: &egui::Painter, rect: Rect, color: Color32, weight: f32) {
        let side = rect.width().min(rect.height());
        let box_ = Rect::from_center_size(rect.center(), Vec2::splat(side));
        match self.glyph() {
            Some(glyph) => {
                painter.text(
                    box_.center(),
                    egui::Align2::CENTER_CENTER,
                    glyph,
                    ultima_egui::icon_font(side),
                    color,
                );
            }
            // The mark keeps its own colours whatever it is drawn with: it
            // is the product's, not a control's.
            None => {
                let _ = (color, weight);
                let scale = side / 20.0;
                let at = |p: [f32; 2]| box_.min + Vec2::new(p[0], p[1]) * scale;
                let bar: Vec<Pos2> = Self::mark_bar().into_iter().map(at).collect();
                painter.add(egui::Shape::convex_polygon(bar, crate::theme::mark::BAR, Stroke::NONE));
                painter.circle_filled(at([14.8, 16.0]), 4.0 * scale, crate::theme::mark::DOT);
            }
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

/// A clickable icon: Ultima's `IconButton`, 28 square, ghost.
///
/// `label` is its name and its tooltip — an icon has no words of its own.
/// `on` is the selected state: a panel that is showing, a window that is
/// open.
pub fn button(ui: &mut Ui, icon: Icon, label: &str, on: bool) -> egui::Response {
    let glyph = icon.glyph().unwrap_or(lucide::SQUARE);
    ui.add(
        ultima_egui::IconButton::new(glyph, label)
            .size(ultima_egui::Size::Sm)
            .selected(on),
    )
}

/// One mode in the rail: Ultima's `RailItem` — the mark, 40 square, with its
/// name as the tooltip.
pub fn rail_tab(ui: &mut Ui, icon: Icon, name: &str, on: bool) -> egui::Response {
    let glyph = icon.glyph().unwrap_or(lucide::SQUARE);
    ui.add(ultima_egui::RailItem::new(glyph, name).selected(on))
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
    fn every_icon_is_in_the_font() {
        // The check that keeps an icon from being an empty box: ask the font
        // that will draw it, rather than trusting the constant's name.
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        // One pass loads the fonts; its texture upload is not this test's.
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for icon in Icon::ALL {
            if let Some(glyph) = icon.glyph() {
                assert!(
                    ctx.fonts_mut(|f| f.has_glyph(&font, glyph)),
                    "{icon:?} (U+{:04X}) is not in Ultima's icon font",
                    glyph as u32
                );
            }
        }
    }

    #[test]
    fn every_icon_is_a_different_picture() {
        // Two modes in the rail sharing a glyph is a mode you cannot find.
        let glyphs: Vec<char> = Icon::ALL.iter().filter_map(|i| i.glyph()).collect();
        let unique: std::collections::HashSet<char> = glyphs.iter().copied().collect();
        assert_eq!(unique.len(), glyphs.len());
    }

    #[test]
    fn the_product_mark_is_lefas_bar_and_dot_inside_its_box() {
        // LEFA's logo is a standing bar with a slanted top; the bar is drawn
        // as one convex shape, so every turn along its outline goes the same
        // way, and it stays in the 20-unit box of `Logo.tsx`.
        let bar = Icon::mark_bar();
        assert!(bar.len() > 20, "the rounded corners are sampled, not cut");
        for p in &bar {
            assert!((0.0..=20.0).contains(&p[0]) && (0.0..=20.0).contains(&p[1]));
        }
        let n = bar.len();
        let turns: Vec<f32> = (0..n)
            .map(|i| {
                let (a, b, c) = (bar[i], bar[(i + 1) % n], bar[(i + 2) % n]);
                (b[0] - a[0]) * (c[1] - b[1]) - (b[1] - a[1]) * (c[0] - b[0])
            })
            .filter(|t| t.abs() > 1e-4)
            .collect();
        assert!(turns.iter().all(|t| *t > 0.0) || turns.iter().all(|t| *t < 0.0), "the bar is convex");
        // The top slants down to the right, as LEFA's does.
        assert!(bar.iter().any(|p| p[1] < 1.0 && p[0] < 6.0));
        assert!(bar.iter().all(|p| !(p[0] > 8.5 && p[1] < 2.0)));
    }
}
