//! First-run guidance, on the app's side: where its targets were drawn this
//! frame, what triggers each concept card, and the hook `ui()` calls last.
//!
//! The tour and the cards themselves are `ui/onboarding.rs`; what has been
//! seen is `settings.general.tips`.

use egui::{Rect, vec2};
use litor_build::connect::RelationState;
use litor_model::PartInstanceId;

use super::command::Command;
use super::shell::BottomTab;
use super::{LitorApp, Tab};
use crate::theme;
use crate::ui::build::LeftTab;
use crate::ui::inspector::Tab as DockTab;
use crate::ui::onboarding::{Concept, Guide, Outcome, Side, Targets};

/// How much of the Parts tab the first mark lights: the search, the source
/// and the first row of parts.
const PARTS_HEIGHT: f32 = 250.0;
/// The health line's place when there is nothing in it.
const HEALTH_WIDTH: f32 = 200.0;

/// Where the things the guidance points at were drawn this frame. Cleared at
/// the top of every frame, so a dock that is hidden is `None`, not where it
/// last was.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct Anchors {
    pub left_dock: Option<Rect>,
    pub right_dock: Option<Rect>,
    /// The viewport's tool strip.
    pub tools: Option<Rect>,
    pub status_bar: Option<Rect>,
    /// The status bar's health line, when there is one.
    pub health: Option<Rect>,
    /// Share to LEFA, in the title bar.
    pub share: Option<Rect>,
    /// The bottom panel, open or closed.
    pub bottom: Option<Rect>,
    pub viewport: Option<Rect>,
}

/// The guidance's state on the app.
#[derive(Debug, Default)]
pub(super) struct Onboarding {
    pub guide: Guide,
    pub anchors: Anchors,
    /// The pointer was on Share to LEFA this frame.
    pub share_pointed: bool,
    /// A part just put down on the grid with something under it, and the
    /// model's revision right after. Once the connections at that revision
    /// are worked out, a part with none only touches: the moment for the
    /// Connections card.
    pub placed: Option<(PartInstanceId, u64)>,
}

/// The workspace a concept belongs to: leaving it puts the card away.
fn home_of(concept: Concept) -> Option<Tab> {
    match concept {
        Concept::Connections | Concept::Steps => Some(Tab::Build),
        Concept::Rig => Some(Tab::Pose),
        Concept::Analyze => Some(Tab::Analyze),
        Concept::Sharing => None,
    }
}

impl LitorApp {
    /// The top of the frame: forget where things were.
    pub(super) fn guidance_begin(&mut self) {
        self.onboarding.anchors = Anchors::default();
        self.onboarding.share_pointed = false;
    }

    /// A part was placed. Remembered when it landed on the grid with
    /// something under it, which is when it may only be touching.
    pub(super) fn guidance_placed(&mut self, id: PartInstanceId, snapped: bool, supported: bool) {
        if !snapped && supported && !self.settings.general.tips.connections {
            self.onboarding.placed = Some((id, self.workspace.revision()));
        }
    }

    /// Where the tour's three marks point this frame.
    fn tour_targets(&self) -> Targets {
        let a = &self.onboarding.anchors;
        // The top of the Parts tab: the search, the source and the first
        // row of parts.
        let inset = theme::space::SM;
        let parts = a.left_dock.map(|dock| {
            let top = dock.top() + inset;
            Rect::from_min_max(
                egui::pos2(dock.left() + inset, top),
                egui::pos2(dock.right() - inset, (top + PARTS_HEIGHT).min(dock.bottom() - inset)),
            )
        });
        let tools = a.tools.map(|r| r.expand(theme::space::XS));
        // The health line, or where it would be when nothing wants a look.
        let health = a.health.map(|r| r.expand2(vec2(inset, theme::space::XXS))).or_else(|| {
            a.status_bar.map(|bar| {
                Rect::from_min_max(
                    egui::pos2(bar.right() - HEALTH_WIDTH, bar.top() + theme::space::XXS),
                    egui::pos2(bar.right() - inset, bar.bottom() - theme::space::XXS),
                )
            })
        });
        Targets { marks: [parts, tools, health] }
    }

    /// Where a concept's card goes: beside what it is about.
    fn card_anchor(&self, ctx: &egui::Context, concept: Concept) -> (Rect, Side) {
        let a = &self.onboarding.anchors;
        let inset = |r: Rect| Rect::from_min_max(r.min + vec2(0.0, 56.0), r.max);
        let found = match concept {
            Concept::Connections | Concept::Analyze => a.right_dock.map(|r| (inset(r), Side::Left)),
            Concept::Rig => a
                .left_dock
                .map(|r| (inset(r), Side::Right))
                .or_else(|| a.right_dock.map(|r| (inset(r), Side::Left))),
            Concept::Steps => a.bottom.map(|r| (r, Side::Above)),
            Concept::Sharing => a.share.map(|r| (r, Side::Below)),
        };
        found.unwrap_or_else(|| (a.viewport.unwrap_or_else(|| ctx.content_rect()), Side::Over))
    }

    /// Which concepts' moments are now.
    fn triggered(&mut self) -> Vec<Concept> {
        let mut now = Vec::new();
        let tips = self.settings.general.tips;
        match self.tab {
            Tab::Build => {
                if !tips.connections && self.inspector.state.tab == DockTab::Connections && self.settings.viewport.show_inspector {
                    now.push(Concept::Connections);
                }
                if let Some((id, at)) = self.onboarding.placed {
                    let revision = self.workspace.revision();
                    if revision != at {
                        // Something else happened first; the moment passed.
                        self.onboarding.placed = None;
                    } else if let Some((seen, inspection)) = &self.inspection
                        && *seen == revision
                    {
                        let connected = inspection.relations.iter().any(|r| {
                            r.state == RelationState::Confirmed && (r.parts.0 == id || r.parts.1 == id)
                        });
                        self.onboarding.placed = None;
                        if !connected {
                            now.push(Concept::Connections);
                        }
                    }
                }
                if self.shell.is_open(Tab::Build) && self.shell.chosen(Tab::Build) == BottomTab::Steps {
                    now.push(Concept::Steps);
                }
            }
            Tab::Pose => now.push(Concept::Rig),
            Tab::Analyze => now.push(Concept::Analyze),
            Tab::Photo | Tab::Instructions => {}
        }
        if self.onboarding.share_pointed {
            now.push(Concept::Sharing);
        }
        now
    }

    /// Whether something else has the user's attention: a window, a
    /// question, the palette.
    fn something_else_up(&self) -> bool {
        self.settings_window.open
            || self.onboarding.guide.concepts_open
            || self.help_open
            || self.confirm.is_some()
            || self.palette.open
    }

    /// The bottom of the frame: the Concepts window, the tour or the one
    /// concept card, over everything else.
    pub(super) fn guidance(&mut self, ctx: &egui::Context) {
        let mut tips = self.settings.general.tips;
        self.onboarding.guide.concepts_window(ctx, &mut tips);
        let mut outcome = None;
        if !self.home_open {
            let guide_idle = self.onboarding.guide.tour_step().is_none();
            // The tour starts the first time a model is open in BUILD.
            if guide_idle && self.tab == Tab::Build && !self.something_else_up() {
                self.onboarding.guide.start_tour(&tips);
            }
            if self.onboarding.guide.tour_step().is_some() {
                // Paused, not lost, while BUILD is not showing. The first
                // mark is about the Parts tab, so that is the tab it shows.
                if self.tab == Tab::Build {
                    if self.onboarding.guide.tour_step() == Some(0) {
                        self.build_draft.left_tab = LeftTab::Parts;
                    }
                    let targets = self.tour_targets();
                    outcome = self.onboarding.guide.show(ctx, &mut tips, &targets);
                }
            } else {
                // The card that is up follows its anchor, and goes when its
                // workspace is left: it has been seen.
                if let Some(concept) = self.onboarding.guide.card() {
                    if home_of(concept).is_some_and(|tab| tab != self.tab) {
                        self.onboarding.guide.dismiss(&mut tips);
                    } else {
                        let (anchor, side) = self.card_anchor(ctx, concept);
                        self.onboarding.guide.offer(concept, anchor, side, &tips);
                    }
                }
                for concept in self.triggered() {
                    let (anchor, side) = self.card_anchor(ctx, concept);
                    self.onboarding.guide.offer(concept, anchor, side, &tips);
                }
                outcome = self.onboarding.guide.show(ctx, &mut tips, &Targets::default());
            }
        }
        self.settings.general.tips = tips;
        if outcome == Some(Outcome::RunAutoRig) {
            self.run(Command::AutoRig);
        }
    }
}
