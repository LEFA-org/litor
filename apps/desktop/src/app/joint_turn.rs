//! Rotate about the Technic joint a selection hangs on.
//!
//! A beam on a pin turns about the pin; an arm keyed onto an axle turns
//! with the axle in the round hole it runs through. Nothing has to be
//! picked: with the selection hanging on exactly one such line
//! ([`litor_build::pivot::joint_line`]) the ring sits on it, R, a typed
//! angle and a drag of the ring turn about it, and what is held rigidly to
//! the selection turns with it. Pivot = Part centre turns about the part
//! instead; a connector picked under Pivot = Connector wins over the joint.

use std::cell::RefCell;

use litor_build::pivot::{JointLine, PivotKind};
use litor_model::PartInstanceId;

use super::{LitorApp, Tab, Tool};
use super::viewport_chrome::Pivot;
use crate::i18n::t;

/// The line last read, and what it was read for: the workspace revision
/// and the selection. Read once per change rather than once per call — the
/// gizmo, the ring and the chips all ask several times a frame.
#[derive(Debug, Default)]
pub(super) struct JointCache {
    key: Option<(u64, Vec<PartInstanceId>)>,
    line: Option<JointLine>,
}

pub(super) type JointCell = RefCell<JointCache>;

/// What a joint is called inside a sentence: "the pin", "the axle".
pub(super) fn joint_name(kind: PivotKind) -> &'static str {
    match kind {
        PivotKind::Bearing | PivotKind::Axle | PivotKind::AxleHole => t("the axle"),
        _ => t("the pin"),
    }
}

impl LitorApp {
    /// The joint line the selection hangs on, when Rotate turns about it:
    /// BUILD, Rotate in hand, Pivot not Part centre, no connector picked.
    pub(super) fn joint(&self) -> Option<JointLine> {
        if self.tab != Tab::Build || self.tool != Tool::Rotate || self.playback.is_some() {
            return None;
        }
        if self.tool_options.pivot == Pivot::PartCentre || self.selection.is_empty() {
            return None;
        }
        if self.picked_pivot().is_some() {
            return None;
        }
        self.joint_line_now()
    }

    /// The line itself, cached against the revision and the selection.
    pub(super) fn joint_line_now(&self) -> Option<JointLine> {
        let mut ids: Vec<PartInstanceId> = self.selection.iter().collect();
        ids.sort();
        let key = (self.workspace.revision(), ids);
        let mut cache = self.joint_cache.borrow_mut();
        if cache.key.as_ref() != Some(&key) {
            cache.line = self.workspace.joint_line(&key.1);
            cache.key = Some(key);
        }
        cache.line.clone()
    }

    /// What a turn moves: the joint's parts when the turn is about a joint,
    /// the selection otherwise.
    pub(super) fn turn_parts(&self) -> Vec<PartInstanceId> {
        match self.joint() {
            Some(j) => j.parts,
            None => self.selection.iter().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use glam::Vec3;
    use litor_model::{Orientation, Placement, Pos, StepId};

    use super::*;

    const ALONG_Y: [i8; 9] = [0, 1, 0, -1, 0, 0, 0, 0, 1];
    const ALONG_Z: [i8; 9] = [0, 0, 1, 0, 1, 0, -1, 0, 0];
    const HOLES_ALONG_Z: [i8; 9] = [1, 0, 0, 0, 0, 1, 0, -1, 0];

    fn put(app: &mut LitorApp, part: &str, pos: Pos, orient: [i8; 9]) -> PartInstanceId {
        let id = app.catalog.find(part).expect(part);
        let o = Orientation::from_matrix(orient).expect("a lattice turn");
        app.workspace.set_allow_overlap(true);
        let made = app.workspace.add_part(&app.catalog, id, 4, pos, o, StepId::FIRST).expect("placed");
        app.workspace.set_allow_overlap(false);
        made
    }

    const FLAT: [i8; 9] = [1, 0, 0, 0, 1, 0, 0, 0, 1];

    /// An app in BUILD with Rotate in hand, collisions prevented.
    fn rotate_app() -> Option<LitorApp> {
        let mut app = super::super::p1photo::tests::app()?;
        app.home_open = false;
        app.tab = Tab::Build;
        app.set_tool(Tool::Rotate);
        app.workspace.set_allow_overlap(false);
        Some(app)
    }

    fn sockets(app: &LitorApp, id: PartInstanceId) -> Vec<Vec3> {
        let inst = app.workspace.model().get(id).unwrap();
        let local = <litor_parts::Catalog as litor_build::connect::PartConnectors>::connectors(&app.catalog, inst.part);
        litor_build::connect::world_sockets(inst, &local).iter().map(|s| s.pos).collect()
    }

    fn unmoved(a: &[Vec3], b: &[Vec3]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(p, q)| p.distance(*q) < 0.01)
    }

    fn joined(app: &LitorApp, a: PartInstanceId, b: PartInstanceId) -> bool {
        let pair = if a < b { (a, b) } else { (b, a) };
        app.workspace
            .relations()
            .iter()
            .any(|r| r.parts == pair && r.state == litor_build::connect::RelationState::Confirmed)
    }

    /// The ring is on `point`'s line along `axis`, and the turn is about it.
    fn ring_on(app: &LitorApp, point: Vec3, axis: Vec3) {
        let g = app.gizmo().expect("the ring is up");
        assert!(g.axis.dot(axis).abs() > 0.999, "the ring turns about {axis:?}, not {:?}", g.axis);
        let d = g.centre - point;
        assert!((d - axis * d.dot(axis)).length() < 1.5, "the ring sits on the joint: {:?} vs {point:?}", g.centre);
    }

    /// The three ways to turn — R, a typed angle, a drag of the ring — each
    /// about the joint, under Prevent, the joint left seated and joined.
    fn every_way_turns_about_it(
        app: &mut LitorApp,
        moving: PartInstanceId,
        seated: PartInstanceId,
        still: (PartInstanceId, PartInstanceId),
        point: Vec3,
        axis: Vec3,
    ) {
        let pins = sockets(app, seated);
        let placement = |app: &LitorApp| app.workspace.model().get(moving).unwrap().placement;

        // R: one press, by the option bar's step (a pin turns freely).
        app.tool_options.step = super::super::viewport_chrome::TurnStep::Eighth;
        let was = placement(app);
        app.rotate_key(false);
        assert_ne!(placement(app), was, "R turned it: {}", app.status);
        assert!(app.status.contains("45°") && app.status.contains("about the"), "{}", app.status);
        assert!(unmoved(&pins, &sockets(app, seated)), "R left the joint seated");
        assert!(joined(app, still.0, still.1), "and joined");
        ring_on(app, point, axis);

        // A typed angle, exactly as typed.
        let was = placement(app);
        app.turn_by(30.0);
        assert_ne!(placement(app), was, "typed 30: {}", app.status);
        assert!(app.status.contains("30°"), "{}", app.status);
        assert!(unmoved(&pins, &sockets(app, seated)));
        assert!(joined(app, still.0, still.1));
        ring_on(app, point, axis);

        // A drag round the ring, a quarter turn of the cursor.
        let g = app.gizmo().unwrap();
        let (u, v) = super::super::viewport_chrome::ring_basis(g.axis);
        let eye = |dir: Vec3| litor_build::pick::Ray { origin: g.centre + g.axis * 400.0 + dir * g.radius, dir: -g.axis };
        let was = placement(app);
        app.gizmo_grab(super::super::Handle::Ring, &eye(u), false);
        assert!(app.gizmo_drag.as_ref().is_some_and(|d| d.about.is_some()), "the drag is about the joint");
        app.gizmo_drag_to(&eye(v));
        app.gizmo_release();
        assert_ne!(placement(app), was, "the drag turned it: {}", app.status);
        assert!(unmoved(&pins, &sockets(app, seated)), "the drag left the joint seated");
        assert!(joined(app, still.0, still.1));
        ring_on(app, point, axis);
    }

    #[test]
    fn a_beam_on_a_pin_turns_about_the_pin_by_default() {
        let Some(mut app) = rotate_app() else { return };
        put(&mut app, "32523", Pos::new(0, 0, 0), FLAT);
        let pin = put(&mut app, "2780", Pos::new(8, 20, 20), ALONG_Y);
        let long = put(&mut app, "32524", Pos::new(0, 20, 80), FLAT);
        app.selection.set_one(Some(long));
        assert_eq!(app.tool_options.pivot, Pivot::Selection, "the default pivot");
        let turn = app.connector_turn().expect("the pin is offered without picking it");
        assert_eq!(turn.kind, PivotKind::Pin);
        assert_eq!(app.pivot_name(), "the pin");
        ring_on(&app, Vec3::new(0.0, 0.0, 20.0), Vec3::Y);
        every_way_turns_about_it(&mut app, long, pin, (long, pin), Vec3::new(0.0, 0.0, 20.0), Vec3::Y);

        // Part centre is still there for whoever wants it.
        app.tool_options.pivot = Pivot::PartCentre;
        assert!(app.connector_turn().is_none());
    }

    #[test]
    fn a_beam_on_an_axle_turns_about_the_axle() {
        let Some(mut app) = rotate_app() else { return };
        let beam = put(&mut app, "32524", Pos::new(0, 0, 0), FLAT);
        let axle = put(&mut app, "3705", Pos::new(6, 10, 0), ALONG_Y);
        app.selection.set_one(Some(beam));
        assert_eq!(app.connector_turn().map(|t| t.kind), Some(PivotKind::Bearing));
        assert_eq!(app.pivot_name(), "the axle");
        every_way_turns_about_it(&mut app, beam, axle, (beam, axle), Vec3::ZERO, Vec3::Y);
    }

    #[test]
    fn an_arm_keyed_onto_an_axle_turns_it_too() {
        let Some(mut app) = rotate_app() else { return };
        let beam = put(&mut app, "32524", Pos::new(0, 0, 0), FLAT);
        let axle = put(&mut app, "3705", Pos::new(6, 10, 0), ALONG_Y);
        let arm = put(&mut app, "41677", Pos::new(0, 24, 10), FLAT);
        app.selection.set_one(Some(arm));
        let axle_was = app.workspace.model().get(axle).unwrap().placement;
        let axle_line = sockets(&app, axle);
        every_way_turns_about_it(&mut app, arm, beam, (axle, beam), Vec3::ZERO, Vec3::Y);
        let axle_now: Placement = app.workspace.model().get(axle).unwrap().placement;
        assert_ne!(axle_now, axle_was, "the axle turned with the arm");
        assert!(unmoved(&axle_line, &sockets(&app, axle)), "about its own line");
        assert!(joined(&app, axle, arm), "still keyed");
    }

    #[test]
    fn a_beam_on_a_pin_in_a_technic_brick_turns_about_the_level_line() {
        let Some(mut app) = rotate_app() else { return };
        put(&mut app, "3700", Pos::new(0, 0, 0), FLAT);
        let pin = put(&mut app, "2780", Pos::new(0, 6, 10), ALONG_Z);
        let beam = put(&mut app, "32523", Pos::new(0, 14, 10), HOLES_ALONG_Z);
        app.selection.set_one(Some(beam));
        every_way_turns_about_it(&mut app, beam, pin, (beam, pin), Vec3::new(0.0, 14.0, 0.0), Vec3::Z);
    }

    #[test]
    fn a_brick_on_studs_still_turns_about_the_selection() {
        let Some(mut app) = rotate_app() else { return };
        let brick = app.catalog.find("3001").unwrap();
        let id = app.workspace.add_part(&app.catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST).unwrap();
        app.selection.set_one(Some(id));
        assert!(app.connector_turn().is_none(), "no joint to turn about");
        assert_eq!(app.turn_parts(), vec![id]);
    }
}
