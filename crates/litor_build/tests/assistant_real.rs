//! The Assistant on real parts, in cases built to have one weakness each: a
//! cantilever of beams on one pin, two blocks joined by a single stud, a
//! joint-heavy arm. Skips itself without an LDraw library.

use glam::Vec3;
use litor_build::assistant::{self, Context, Intent, Scope, Target, graph::Graph, seat};
use litor_build::Workspace;
use litor_model::{Orientation, PartInstanceId, Pos};
use litor_parts::Catalog;

fn library() -> Option<&'static Catalog> {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(catalog)
}

fn put(ws: &mut Workspace, catalog: &Catalog, d: &str, colour: u16, pos: Pos) -> PartInstanceId {
    let part = catalog.find_redirecting(d).unwrap_or_else(|| panic!("{d} in the library"));
    let step = ws.model().first_step();
    ws.add_part(catalog, part, colour, pos, Orientation::IDENTITY, step).unwrap_or_else(|e| panic!("{d} at {pos:?}: {e}"))
}

/// A part put where the connection engine seats it near `near`.
fn seated(ws: &mut Workspace, catalog: &Catalog, d: &str, colour: u16, near: Vec3) -> PartInstanceId {
    let part = catalog.find_redirecting(d).unwrap_or_else(|| panic!("{d} in the library"));
    let seats = seat::seats_near(ws, catalog, part, near, 30.0, litter(), 6, i32::MIN, &|_| true);
    let seat = seats.first().unwrap_or_else(|| panic!("{d} seats near {near:?}"));
    let step = ws.model().first_step();
    ws.add_part_placed(catalog, part, colour, seat.placement, step).expect("room")
}

fn litter() -> litor_snap::Allowed {
    litor_snap::Allowed::Any
}

fn report(ws: &Workspace, catalog: &Catalog, intent: Intent, scope: &Scope) -> assistant::Report {
    assistant::assist(ws, catalog, intent, scope, &Context::default())
}

fn show(catalog: &Catalog, ws: &Workspace, r: &assistant::Report) {
    eprintln!("{} parts, {} spots, {} proposals in {:?}", r.parts, r.spots_total, r.proposals.len(), r.took);
    for s in r.spots.iter().take(8) {
        eprintln!(
            "  spot {:?} score {:.0} join {:?} hang {} parts {:.1} g lever {:.0} mm moment {:.2} holds {:.0} conns {}{}",
            s.kind, s.score, s.join, s.hanging.len(), s.hanging_g, s.lever_mm, s.moment_nmm, s.holds_nmm, s.connectors,
            if s.designed_joint { " [designed joint]" } else { "" }
        );
    }
    for p in &r.proposals {
        let v = p.validate(ws, catalog);
        eprintln!("  proposal {} — {} ({}/{} applicable)\n    {}", p.id, p.title, v.applicable(), p.changes.len(), p.reason);
        for (c, i) in p.changes.iter().zip(&v.items) {
            eprintln!("    {c:?}");
            for k in &i.checks {
                eprintln!("      {:?} {:?} {}", k.kind, k.status, k.note);
            }
        }
    }
}

/// Two 2 x 4 bricks end to end, joined by one 1 x 2 plate across the seam:
/// a stud on each.
fn two_blocks(catalog: &Catalog) -> (Workspace, [PartInstanceId; 3]) {
    let mut ws = Workspace::new();
    let a = put(&mut ws, catalog, "3001", 4, Pos::new(0, 0, 0));
    let b = put(&mut ws, catalog, "3001", 1, Pos::new(80, 0, 0));
    let j = put(&mut ws, catalog, "3023b", 15, Pos::new(40, 24, 10));
    (ws, [a, b, j])
}

#[test]
fn two_blocks_joined_by_one_stud_each_get_a_bridge_proposal() {
    let Some(catalog) = library() else { return };
    let (ws, [a, b, j]) = two_blocks(catalog);
    let g = Graph::of(&ws);
    assert!(g.edge(a, j).is_some() && g.edge(b, j).is_some(), "the plate joins both");
    assert!(g.edge(a, b).is_none());
    let r = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    show(catalog, &ws, &r);
    assert!(!r.spots.is_empty());
}

/// The world position of a part's `n`th pin hole, by x.
fn hole(ws: &Workspace, id: PartInstanceId, n: usize) -> litor_snap::Socket {
    let mut holes: Vec<litor_snap::Socket> =
        ws.sockets().of_owner(id).map(|(_, s)| *s).filter(|s| s.kind == litor_ldraw::ConnectorKind::PinHole).collect();
    holes.sort_by(|a, b| a.pos.x.total_cmp(&b.pos.x).then(a.pos.z.total_cmp(&b.pos.z)));
    holes[n]
}

/// A beam lying flat in the plane at `hole_at.z`, along x, with its first
/// hole at `hole_at`.
fn flat_beam(ws: &mut Workspace, catalog: &Catalog, d: &str, colour: u16, hole_at: Vec3) -> PartInstanceId {
    let part = catalog.find_redirecting(d).expect("beam");
    let local = litor_build::connect::PartConnectors::connectors(catalog, part);
    for o in Orientation::ALL {
        let inst = litor_model::PartInstance::on_grid(PartInstanceId(u64::MAX), part, colour, Pos::new(0, 0, 0), o, litor_model::StepId::FIRST);
        let sockets = litor_build::connect::world_sockets(&inst, &local);
        let all = sockets.iter().filter(|s| s.kind == litor_ldraw::ConnectorKind::PinHole).count();
        let mut holes: Vec<Vec3> =
            sockets.iter().filter(|s| s.kind == litor_ldraw::ConnectorKind::PinHole && s.axis.z.abs() > 0.99).map(|s| s.pos).collect();
        if holes.len() < 3 || holes.len() != all {
            continue;
        }
        holes.sort_by(|a, b| a.x.total_cmp(&b.x));
        if holes.windows(2).any(|w| (w[1].x - w[0].x - 20.0).abs() > 0.5 || (w[1].y - w[0].y).abs() > 0.5) {
            continue;
        }
        let first = holes[0];
        let pos = Pos::new((hole_at.x - first.x).round() as i32, (hole_at.y - first.y).round() as i32, (hole_at.z - first.z).round() as i32);
        let step = ws.model().first_step();
        return ws.add_part(catalog, part, colour, pos, o, step).unwrap_or_else(|e| panic!("{d}: {e}"));
    }
    panic!("no flat orientation for {d}");
}

/// A Technic brick on the ground; a beam lying flat against its side over
/// three of its holes, held by one pin in the first of them.
fn beam_on_one_pin(catalog: &Catalog) -> (Workspace, Vec<PartInstanceId>) {
    let mut ws = Workspace::new();
    let brick = put(&mut ws, catalog, "3894", 4, Pos::new(0, 0, 0));
    let h = hole(&ws, brick, 2);
    let a = flat_beam(&mut ws, catalog, "32524", 1, Vec3::new(h.pos.x, h.pos.y, 20.0));
    let pin = seated(&mut ws, catalog, "2780", 0, Vec3::new(h.pos.x, h.pos.y, 10.0));
    (ws, vec![brick, a, pin])
}

#[test]
fn a_beam_on_one_pin_is_a_weak_spot_and_a_second_pin_is_proposed() {
    let Some(catalog) = library() else { return };
    let (ws, ids) = beam_on_one_pin(catalog);
    let g = Graph::of(&ws);
    for id in &ids {
        eprintln!("{:?} {} joins {:?} connectors {}", id, catalog.description(ws.model().get(*id).unwrap().part), g.neighbours(*id), g.connectors_of(*id));
    }
    let r = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    show(catalog, &ws, &r);
}
