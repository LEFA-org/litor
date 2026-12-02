//! First-run guidance: the welcome tour, the concept cards and the Concepts
//! window.
//!
//! Drawn to the design's first-run boards. Each concept is explained once,
//! at the moment it first matters, in one short card; never more than one
//! card on screen. Help > Concepts keeps the words, and Show tips again —
//! there and in Preferences › General — brings the cards back.
//!
//! Everything here is state the app hands in: what has been seen lives in
//! the preferences ([`Tips`]), where things are on screen comes in as
//! rectangles. So a test can drive all of it without the app: see
//! `tests/onboarding_ui.rs`. What triggers a card is the app's business, in
//! `app/onboarding.rs`.

use egui::{Align2, Id, Order, Pos2, Rect, RichText, Sense, Stroke, Ui, Vec2, pos2, vec2};
use ultima_egui::icons as lucide;

use crate::i18n::{t, tf};
use crate::settings::Tips;
use crate::theme;

/// A tour mark's card.
const TOUR_WIDTH: f32 = 300.0;
/// A concept card: three rows of a term and a line.
const CARD_WIDTH: f32 = 330.0;
/// Between a card and what it points at.
const GAP: f32 = theme::space::MD;
/// Never closer than this to the window's edge.
const MARGIN: f32 = theme::space::MD;
/// The tile an icon row's glyph sits in.
const TILE: f32 = 24.0;

// ---------------------------------------------------------------------------
// the words
// ---------------------------------------------------------------------------

/// One of the welcome tour's marks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Mark {
    pub title: &'static str,
    pub body: &'static str,
}

/// The welcome tour: the parts, the tool strip, the health line.
pub const TOUR: [Mark; 3] = [
    Mark {
        title: "Find a part, pick a colour, click to place",
        body: "Search by name or number. The colours under the list are the ones this part comes in.",
    },
    Mark {
        title: "Tools on the left of the view",
        body: "V selects, G moves, R rotates. Snap, Connect and Collision sit at the end of the strip.",
    },
    Mark {
        title: "Litor tells you when to look",
        body: "When parts only touch or overlap, the line at the bottom right says so. Click it to see them.",
    },
];

/// The words Litor uses, for Help > Concepts.
pub const GLOSSARY: [(&str, &str); 7] = [
    ("Instance ID", "#P-0142 · one exact brick, even among 100 of the same kind"),
    ("Submodel", "A group of parts built on its own, then attached"),
    ("Step", "One stage of the build order"),
    ("Connection · Contact · Collision", "Joined · touching · overlapping"),
    ("Body · Joint · Rig", "What moves together · where it turns · the whole set"),
    ("Pose · Shot", "Joint angles you saved · a camera you saved"),
    ("Revision · Version", "A saved state on this Mac · a published state on LEFA"),
];

/// A concept card's row: a glyph in a tile, a term, a line under it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Row {
    pub glyph: char,
    pub term: &'static str,
    pub line: &'static str,
}

const fn row(glyph: char, term: &'static str, line: &'static str) -> Row {
    Row { glyph, term, line }
}

/// A concept a card explains, once, when it first matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Concept {
    /// The first part that only touches another, or the Connections tab.
    Connections,
    /// The first time POSE opens.
    Rig,
    /// The first time ANALYZE opens.
    Analyze,
    /// The first time the Steps tab opens.
    Steps,
    /// The first time Share to LEFA is pointed at.
    Sharing,
}

impl Concept {
    pub const ALL: [Self; 5] = [Self::Connections, Self::Rig, Self::Analyze, Self::Steps, Self::Sharing];

    pub fn title(self) -> &'static str {
        match self {
            Self::Connections => t("Three ways parts can meet"),
            Self::Rig => t("A rig is how the model moves"),
            Self::Analyze => t("Numbers for reference"),
            Self::Steps => t("Steps are the build order"),
            Self::Sharing => t("Three different things"),
        }
    }

    pub fn rows(self) -> &'static [Row] {
        const CONNECTIONS: [Row; 3] = [
            row(lucide::LINK, "Connected", "Joined through studs, pins or hinges. Holds the model together."),
            row(lucide::CIRCLE_DOT, "Contact", "Faces touch but nothing holds them."),
            row(lucide::SHIELD, "Collision", "Shapes overlap. Real parts could not do this."),
        ];
        const RIG: [Row; 3] = [
            row(lucide::BOX, "Bodies", "Parts that always move together."),
            row(lucide::CIRCLE_DOT, "Joints", "Where two bodies can turn, found from hinges, pins and balls."),
            row(lucide::TRIANGLE_ALERT, "Review", "Auto rig marks the joints it is unsure of."),
        ];
        const ANALYZE: [Row; 3] = [
            row(lucide::SCALE, "From part data", "Some weights are estimates; missing ones are listed."),
            row(lucide::LAYERS, "Tied to one version", "Each result belongs to one revision and one pose."),
            row(lucide::INFO, "Not a promise", "A real model can still tip or come apart."),
        ];
        const STEPS: [Row; 2] = [
            row(lucide::LIST, "Order only", "Moving a part to another step never moves the part."),
            row(lucide::PLUS, "New parts", "Each step shows only what it adds."),
        ];
        const SHARING: [Row; 3] = [
            row(lucide::FOLDER, "Save", "Writes to this Mac. Nothing leaves it."),
            row(lucide::REFRESH_CW, "Sync", "A private draft on your LEFA account."),
            row(lucide::UPLOAD, "Publish", "A public version you choose, checked before it goes live."),
        ];
        match self {
            Self::Connections => &CONNECTIONS,
            Self::Rig => &RIG,
            Self::Analyze => &ANALYZE,
            Self::Steps => &STEPS,
            Self::Sharing => &SHARING,
        }
    }

    /// Whether its card has been shown and put away.
    pub fn seen(self, tips: &Tips) -> bool {
        match self {
            Self::Connections => tips.connections,
            Self::Rig => tips.rig,
            Self::Analyze => tips.analyze,
            Self::Steps => tips.steps,
            Self::Sharing => tips.sharing,
        }
    }

    fn mark_seen(self, tips: &mut Tips) {
        let flag = match self {
            Self::Connections => &mut tips.connections,
            Self::Rig => &mut tips.rig,
            Self::Analyze => &mut tips.analyze,
            Self::Steps => &mut tips.steps,
            Self::Sharing => &mut tips.sharing,
        };
        *flag = true;
    }
}

// ---------------------------------------------------------------------------
// the state
// ---------------------------------------------------------------------------

/// Which side of the thing it points at a card sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    /// Above, lined up with whichever edge is nearer the window's.
    Above,
    /// Below, likewise.
    Below,
    /// Over the middle of it: for when what triggered it is not on screen.
    Over,
}

/// Where the tour's three marks point, this frame. `None` when the thing is
/// not on screen; the mark then sits in the middle with nothing lit.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Targets {
    pub marks: [Option<Rect>; 3],
}

/// What a card asked of the app that the guide cannot do itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// The rig card's Run auto rig.
    RunAutoRig,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Card {
    concept: Concept,
    anchor: Rect,
    side: Side,
}

/// The guidance on screen: the tour's mark, or one concept card, and
/// whether the Concepts window is open.
#[derive(Debug, Clone, Default)]
pub struct Guide {
    tour: Option<usize>,
    card: Option<Card>,
    pub concepts_open: bool,
    /// The card's size as last drawn, to place it before it is drawn again.
    size: Option<Vec2>,
}

impl Guide {
    /// The tour's mark on screen, counted from 0.
    pub fn tour_step(&self) -> Option<usize> {
        self.tour
    }

    /// The concept card on screen.
    pub fn card(&self) -> Option<Concept> {
        self.card.map(|c| c.concept)
    }

    /// Start the tour, unless it has been finished or skipped, or something
    /// else is on screen.
    pub fn start_tour(&mut self, tips: &Tips) -> bool {
        if tips.tour_done || self.tour.is_some() || self.card.is_some() {
            return false;
        }
        self.tour = Some(0);
        self.size = None;
        true
    }

    /// The next mark, or the end of the tour after the last.
    pub fn next(&mut self, tips: &mut Tips) {
        match self.tour {
            Some(step) if step + 1 < TOUR.len() => {
                self.tour = Some(step + 1);
                self.size = None;
            }
            Some(_) => self.skip(tips),
            None => {}
        }
    }

    /// End the tour for good.
    pub fn skip(&mut self, tips: &mut Tips) {
        self.tour = None;
        tips.tour_done = true;
    }

    /// Offer a concept's card beside `anchor`. Shown only if it has not been
    /// seen and nothing else is on screen; offering the card already showing
    /// moves it to the new anchor. Returns whether it is showing.
    pub fn offer(&mut self, concept: Concept, anchor: Rect, side: Side, tips: &Tips) -> bool {
        if concept.seen(tips) || self.tour.is_some() {
            return false;
        }
        match &mut self.card {
            Some(card) if card.concept == concept => {
                card.anchor = anchor;
                card.side = side;
                true
            }
            Some(_) => false,
            None => {
                self.card = Some(Card { concept, anchor, side });
                self.size = None;
                true
            }
        }
    }

    /// Put the card away; it has been seen.
    pub fn dismiss(&mut self, tips: &mut Tips) {
        if let Some(card) = self.card.take() {
            card.concept.mark_seen(tips);
        }
    }

    /// Show tips again: the tour and every card, as on the first day.
    pub fn show_tips_again(&mut self, tips: &mut Tips) {
        *tips = Tips::default();
        self.tour = None;
        self.card = None;
    }

    /// Draw the tour's mark or the concept card, whichever is up, and do
    /// what was clicked.
    pub fn show(&mut self, ctx: &egui::Context, tips: &mut Tips, targets: &Targets) -> Option<Outcome> {
        if let Some(step) = self.tour {
            if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                self.skip(tips);
                return None;
            }
            let target = targets.marks.get(step).copied().flatten();
            let (pick, size) = tour_overlay(ctx, step, target, self.size);
            self.remember(ctx, size);
            match pick {
                Some(TourPick::Next) => self.next(tips),
                Some(TourPick::Skip) => self.skip(tips),
                None => {}
            }
            return None;
        }
        let card = self.card?;
        let (pick, size) = concept_overlay(ctx, card, self.size);
        self.remember(ctx, size);
        match pick? {
            CardPick::GotIt | CardPick::Later => self.dismiss(tips),
            CardPick::LearnMore => {
                self.dismiss(tips);
                self.concepts_open = true;
            }
            CardPick::RunAutoRig => {
                self.dismiss(tips);
                return Some(Outcome::RunAutoRig);
            }
        }
        None
    }

    /// Keep the card's size for placing it next frame, and draw that frame
    /// if the guess was off.
    fn remember(&mut self, ctx: &egui::Context, size: Vec2) {
        if self.size.is_none_or(|s| (s - size).length() > 0.5) {
            self.size = Some(size);
            ctx.request_repaint();
        }
    }

    /// Help > Concepts. Show tips again there resets the tips.
    pub fn concepts_window(&mut self, ctx: &egui::Context, tips: &mut Tips) {
        if !self.concepts_open {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.concepts_open = false;
            return;
        }
        let mut open = true;
        if concepts_window(ctx, &mut open) {
            self.show_tips_again(tips);
        }
        self.concepts_open = open;
    }
}

// ---------------------------------------------------------------------------
// drawing
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TourPick {
    Next,
    Skip,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum CardPick {
    GotIt,
    LearnMore,
    Later,
    RunAutoRig,
}

/// The card: raised, a hairline edge, radius 12, 16 in, a shadow under it.
fn card_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(theme::raised())
        .stroke(Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(egui::Margin::same(theme::space::XXL as i8))
        .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S400))
}

/// Where a card of `size` goes beside `anchor`, kept inside `screen`.
pub fn place(anchor: Rect, side: Side, size: Vec2, screen: Rect) -> Pos2 {
    // Above and below line up with whichever edge is nearer the window's.
    let along = if anchor.center().x > screen.center().x { anchor.right() - size.x } else { anchor.left() };
    let at = match side {
        Side::Right => pos2(anchor.right() + GAP, anchor.top()),
        Side::Left => pos2(anchor.left() - GAP - size.x, anchor.top()),
        Side::Above => pos2(along, anchor.top() - GAP - size.y),
        Side::Below => pos2(along, anchor.bottom() + GAP),
        Side::Over => anchor.center() - size / 2.0,
    };
    let room = screen.shrink(MARGIN);
    pos2(
        at.x.clamp(room.left(), (room.right() - size.x).max(room.left())),
        at.y.clamp(room.top(), (room.bottom() - size.y).max(room.top())),
    )
}

/// Which side of its target each tour mark sits on.
fn tour_side(step: usize) -> Side {
    match step {
        0 | 1 => Side::Right,
        _ => Side::Above,
    }
}

/// The tour's mark: everything dimmed but the target, a white ring round
/// it, and the card beside it. Clicks off the card go nowhere: the tour is
/// either followed or skipped.
fn tour_overlay(ctx: &egui::Context, step: usize, target: Option<Rect>, size: Option<Vec2>) -> (Option<TourPick>, Vec2) {
    let screen = ctx.content_rect();
    let size = size.unwrap_or(vec2(TOUR_WIDTH, 160.0));
    let mut pick = None;
    let mut drawn = size;
    egui::Area::new(Id::unique("litor.tour"))
        .order(Order::Foreground)
        .fixed_pos(screen.min)
        .constrain(false)
        .show(ctx, |ui| {
            ui.expand_to_include_rect(screen);
            let _ = ui.interact(screen, Id::unique("litor.tour.scrim"), Sense::click());
            let painter = ui.painter().with_clip_rect(screen);
            match target {
                Some(lit) => {
                    let hole = lit.intersect(screen);
                    for shade in [
                        Rect::from_min_max(screen.min, pos2(screen.right(), hole.top())),
                        Rect::from_min_max(pos2(screen.left(), hole.bottom()), screen.max),
                        Rect::from_min_max(pos2(screen.left(), hole.top()), pos2(hole.left(), hole.bottom())),
                        Rect::from_min_max(pos2(hole.right(), hole.top()), pos2(screen.right(), hole.bottom())),
                    ] {
                        if shade.is_positive() {
                            painter.rect_filled(shade, 0, theme::SCRIM);
                        }
                    }
                    painter.rect_stroke(
                        hole,
                        theme::radius::CARD,
                        Stroke::new(2.0, theme::SPOTLIGHT),
                        egui::StrokeKind::Outside,
                    );
                }
                None => {
                    painter.rect_filled(screen, 0, theme::SCRIM);
                }
            }

            let at = match target {
                Some(lit) => place(lit, tour_side(step), size, screen),
                None => place(screen, Side::Over, size, screen),
            };
            let mut card = ui.new_child(
                egui::UiBuilder::new()
                    .id_salt(("litor.tour.card", step))
                    .max_rect(Rect::from_min_size(at, vec2(TOUR_WIDTH, screen.bottom() - at.y))),
            );
            let shown = card_frame().show(&mut card, |ui| {
                ui.set_width(TOUR_WIDTH - 2.0 * theme::space::XXL);
                pick = tour_card(ui, step);
            });
            drawn = shown.response.rect.size();
        });
    (pick, drawn)
}

/// "1 of 3", the title, a line, Skip tour and Next or Done.
fn tour_card(ui: &mut Ui, step: usize) -> Option<TourPick> {
    let mark = TOUR[step];
    let last = step + 1 == TOUR.len();
    ui.spacing_mut().item_spacing.y = theme::space::SM;
    ui.label(
        RichText::new(tf("{n} of {total}", &[("n", &(step + 1)), ("total", &TOUR.len())]))
            .size(theme::text::LABEL)
            .color(theme::ink_muted()),
    );
    title(ui, t(mark.title));
    ui.add(egui::Label::new(RichText::new(t(mark.body)).size(theme::text::LABEL).color(theme::ink_muted())).wrap());
    ui.add_space(theme::space::XS);
    let mut pick = None;
    ui.horizontal(|ui| {
        if ui.add(ultima_egui::Button::new(t("Skip tour")).ghost().size(ultima_egui::Size::Sm)).clicked() {
            pick = Some(TourPick::Skip);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let next = if last { t("Done") } else { t("Next") };
            if ui.add(ultima_egui::Button::new(next).primary().size(ultima_egui::Size::Sm)).clicked() {
                pick = Some(TourPick::Next);
            }
        });
    });
    pick
}

/// A card's title: the title size, medium weight, wrapped.
fn title(ui: &mut Ui, text: &str) {
    ui.add(
        egui::Label::new(
            RichText::new(text)
                .font(egui::FontId::new(theme::text::TITLE, ultima_egui::family(500)))
                .color(theme::ink()),
        )
        .wrap(),
    );
}

/// The concept card, floating beside what it is about.
fn concept_overlay(ctx: &egui::Context, card: Card, size: Option<Vec2>) -> (Option<CardPick>, Vec2) {
    let screen = ctx.content_rect();
    let size = size.unwrap_or(vec2(CARD_WIDTH, 220.0));
    let at = place(card.anchor, card.side, size, screen);
    let mut pick = None;
    let shown = egui::Area::new(Id::unique("litor.concept"))
        .order(Order::Foreground)
        .fixed_pos(at)
        .pivot(Align2::LEFT_TOP)
        .show(ctx, |ui| {
            card_frame().show(ui, |ui| {
                ui.set_width(CARD_WIDTH - 2.0 * theme::space::XXL);
                pick = concept_card(ui, card.concept);
            });
        });
    (pick, shown.response.rect.size())
}

/// A title, its rows, then Learn more and Got it.
fn concept_card(ui: &mut Ui, concept: Concept) -> Option<CardPick> {
    ui.spacing_mut().item_spacing.y = theme::space::MD;
    title(ui, concept.title());
    for row in concept.rows() {
        icon_row(ui, *row);
    }
    ui.add_space(theme::space::XS);
    let mut pick = None;
    ui.horizontal(|ui| {
        if ui.add(ultima_egui::Button::new(t("Learn more")).ghost().size(ultima_egui::Size::Sm)).clicked() {
            pick = Some(CardPick::LearnMore);
        }
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if concept == Concept::Rig {
                if ui.add(ultima_egui::Button::new(t("Run auto rig")).primary().size(ultima_egui::Size::Sm)).clicked() {
                    pick = Some(CardPick::RunAutoRig);
                }
                if ui.add(ultima_egui::Button::new(t("Later")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                    pick = Some(CardPick::Later);
                }
            } else if ui.add(ultima_egui::Button::new(t("Got it")).primary().size(ultima_egui::Size::Sm)).clicked() {
                pick = Some(CardPick::GotIt);
            }
        });
    });
    pick
}

/// A glyph in its tile, then the term over a line that says what it is.
fn icon_row(ui: &mut Ui, row: Row) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::XL;
        let (tile, _) = ui.allocate_exact_size(Vec2::splat(TILE), Sense::hover());
        ui.painter().rect_filled(tile, theme::radius::ITEM, theme::slot());
        ui.painter().text(
            tile.center(),
            Align2::CENTER_CENTER,
            row.glyph,
            ultima_egui::icon_font(theme::metric::ICON_SM),
            theme::ink_muted(),
        );
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = theme::space::XXS;
            ui.label(
                RichText::new(t(row.term))
                    .font(egui::FontId::new(theme::text::BODY, ultima_egui::family(500)))
                    .color(theme::ink()),
            );
            ui.add(egui::Label::new(RichText::new(t(row.line)).size(theme::text::LABEL).color(theme::ink_muted())).wrap());
        });
    });
}

/// The Concepts window: every word Litor uses, and Show tips again.
/// Returns whether Show tips again was clicked.
pub fn concepts_window(ctx: &egui::Context, open: &mut bool) -> bool {
    let mut again = false;
    egui::Window::new(t("Concepts"))
        .id(Id::unique("litor.concepts"))
        .open(open)
        .collapsible(false)
        .resizable(false)
        .default_width(420.0)
        .show(ctx, |ui| {
            again = concepts(ui);
        });
    again
}

/// The glossary, a row a word, and Show tips again under it.
pub fn concepts(ui: &mut Ui) -> bool {
    ui.spacing_mut().item_spacing.y = theme::space::XXS;
    for (index, (term, line)) in GLOSSARY.iter().enumerate() {
        if index > 0 {
            ui.add_space(theme::space::MD);
            theme::hairline(ui);
            ui.add_space(theme::space::MD);
        }
        ui.label(
            RichText::new(t(*term))
                .font(egui::FontId::new(theme::text::BODY, ultima_egui::family(500)))
                .color(theme::ink()),
        );
        ui.add(egui::Label::new(RichText::new(t(*line)).size(theme::text::LABEL).color(theme::ink_muted())).wrap());
    }
    ui.add_space(theme::space::XL);
    let mut again = false;
    ui.horizontal(|ui| {
        again = show_tips_again_button(ui).clicked();
        ui.label(RichText::new(t("Also in Preferences > General")).size(theme::text::LABEL).color(theme::ink_muted()));
    });
    again
}

/// The button that brings the tour and the cards back.
pub fn show_tips_again_button(ui: &mut Ui) -> egui::Response {
    use crate::ui::kit::Tip;
    ui.add(ultima_egui::Button::new(t("Show tips again")).secondary().size(ultima_egui::Size::Sm))
        .tip(t("The welcome tour and every concept card, once more"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scrim_is_black_at_45_percent() {
        assert_eq!(theme::SCRIM, egui::Color32::from_black_alpha(115));
    }

    #[test]
    fn every_glyph_here_is_in_the_font() {
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let font = ultima_egui::icon_font(16.0);
        for concept in Concept::ALL {
            for row in concept.rows() {
                assert!(
                    ctx.fonts_mut(|f| f.has_glyph(&font, row.glyph)),
                    "U+{:04X} in {concept:?} is not in the icon font",
                    row.glyph as u32
                );
            }
        }
    }

    #[test]
    fn a_card_beside_its_anchor_stays_in_the_window() {
        let screen = Rect::from_min_size(Pos2::ZERO, vec2(1440.0, 900.0));
        let size = vec2(300.0, 160.0);
        let parts = Rect::from_min_max(pos2(70.0, 60.0), pos2(340.0, 310.0));
        assert_eq!(place(parts, Side::Right, size, screen), pos2(348.0, 60.0));
        // The health line sits at the bottom right: the card goes above it,
        // lined up with its right edge.
        let health = Rect::from_min_max(pos2(1270.0, 876.0), pos2(1430.0, 896.0));
        let at = place(health, Side::Above, size, screen);
        assert_eq!(at.x + size.x, 1430.0);
        assert!(at.y + size.y <= health.top());
        // Pushed back in rather than off the edge.
        let edge = Rect::from_min_max(pos2(1300.0, 10.0), pos2(1430.0, 40.0));
        let at = place(edge, Side::Right, size, screen);
        assert!(at.x + size.x <= screen.right() - MARGIN);
    }

    #[test]
    fn the_tour_ends_after_its_last_mark_and_skip_ends_it_for_good() {
        let mut tips = Tips::default();
        let mut guide = Guide::default();
        assert!(guide.start_tour(&tips));
        guide.next(&mut tips);
        guide.next(&mut tips);
        assert_eq!(guide.tour_step(), Some(2));
        guide.next(&mut tips);
        assert_eq!(guide.tour_step(), None);
        assert!(tips.tour_done);
        assert!(!guide.start_tour(&tips), "done is done");
        guide.show_tips_again(&mut tips);
        assert!(guide.start_tour(&tips), "until the tips come back");
    }

    #[test]
    fn no_card_while_the_tour_is_up_and_one_at_a_time_after() {
        let mut tips = Tips::default();
        let mut guide = Guide::default();
        let r = Rect::from_min_size(Pos2::ZERO, Vec2::splat(10.0));
        guide.start_tour(&tips);
        assert!(!guide.offer(Concept::Rig, r, Side::Right, &tips));
        guide.skip(&mut tips);
        assert!(guide.offer(Concept::Rig, r, Side::Right, &tips));
        assert!(!guide.offer(Concept::Analyze, r, Side::Left, &tips));
        assert_eq!(guide.card(), Some(Concept::Rig));
        guide.dismiss(&mut tips);
        assert!(tips.rig);
        assert!(!guide.offer(Concept::Rig, r, Side::Right, &tips), "once only");
        assert!(guide.offer(Concept::Analyze, r, Side::Left, &tips));
    }
}
