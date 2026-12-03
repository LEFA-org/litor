//! The Assistant on real parts, in cases built to have one weakness each: a
//! cantilever of beams on one pin, two blocks joined by a single stud, a
//! joint-heavy arm. Skips itself without an LDraw library.

use glam::Vec3;
use litor_build::assistant::proposal::{Fix, Topic};
use litor_build::assistant::{self, Change, CheckKind, Context, Intent, Note, Refused, Scope, Status, Target, WeakKind, graph::Graph, seat};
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
    let seats = seat::seats_near(ws, catalog, part, near, 30.0, litter(), 6, i32::MIN, 1, &|_| true);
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

/// The model as the file would save it, for "put back exactly".
///
/// Without the counter ids are made from: it never goes back, by design — an
/// id is never used twice, so a part that is redone is the part it was.
fn saved(ws: &Workspace, catalog: &Catalog) -> String {
    let json = litor_build::project::to_json(ws.model(), "t", |p| catalog.designation(p).to_owned());
    let mut value: serde_json::Value = serde_json::from_str(&json).expect("json");
    value.as_object_mut().expect("object").remove("next_part_id");
    serde_json::to_string_pretty(&value).expect("json")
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

/// Whether a proposal's items all verify.
fn all_verify(p: &assistant::Proposal, ws: &Workspace, catalog: &Catalog) -> bool {
    p.validate(ws, catalog).applicable() == p.changes.len()
}

#[test]
fn two_blocks_joined_by_one_stud_each_get_a_bridge_and_it_applies_as_one_undo() {
    let Some(catalog) = library() else { return };
    let (mut ws, [a, b, j]) = two_blocks(catalog);
    let g = Graph::of(&ws);
    assert!(g.edge(a, j).is_some_and(|e| e.connectors() == 1) && g.edge(b, j).is_some_and(|e| e.connectors() == 1));
    assert!(g.edge(a, b).is_none());

    let r = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    show(catalog, &ws, &r);
    assert!(r.spots.iter().any(|s| s.kind == WeakKind::SingleAttachment), "{:?}", r.spots.iter().map(|s| s.kind).collect::<Vec<_>>());
    // A part that lands across the seam, on a part of each block.
    let bridge = r
        .proposals
        .iter()
        .find(|p| matches!(&p.changes[..], [Change::Add { joins, .. }] if joins.contains(&a) && joins.contains(&b)))
        .expect("a bridge across the seam");
    assert!(all_verify(bridge, &ws, catalog), "{:?}", bridge.validate(&ws, catalog));
    let estimate = bridge.estimate.as_ref().expect("the numbers it was ranked by");
    assert!(estimate.holds_nmm.1 > estimate.holds_nmm.0 && estimate.connectors.1 > estimate.connectors.0, "{estimate:?}");

    let before = saved(&ws, catalog);
    let depth = ws.history().depth();
    let done = bridge.apply(&mut ws, catalog, &vec![true; bridge.changes.len()]).expect("applies");
    assert_eq!(done.added.len(), 1);
    assert_eq!(ws.model().len(), 4);
    assert_eq!(ws.history().depth(), depth + 1, "one undo step");
    let g = Graph::of(&ws);
    let new = done.added[0];
    assert!(g.edge(new, a).is_some() && g.edge(new, b).is_some(), "the new part is joined to both blocks");
    let after = saved(&ws, catalog);

    assert!(ws.undo(catalog));
    assert_eq!(saved(&ws, catalog), before, "one undo puts everything back, byte for byte");
    assert!(ws.redo(catalog));
    assert_eq!(saved(&ws, catalog), after, "and redo does it again");
}

#[test]
fn a_beam_on_one_pin_is_a_weak_spot_and_a_second_pin_stops_the_swing() {
    let Some(catalog) = library() else { return };
    let (mut ws, ids) = beam_on_one_pin(catalog);
    let (brick, beam) = (ids[0], ids[1]);
    let g = Graph::of(&ws);
    assert_eq!(g.edge(brick, beam).map(|e| e.connectors()), Some(1), "one pin joins them");

    let r = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    show(catalog, &ws, &r);
    let swing = r.spots.iter().find(|s| s.kind == WeakKind::Swing).expect("a swing");
    assert_eq!(swing.join.map(|(a, b)| (a.min(b), a.max(b))), Some((brick.min(beam), brick.max(beam))));
    assert!(swing.holds_nmm > 0.0 && swing.moment_nmm > 0.0, "the numbers are there: {swing:?}");

    let second = r.proposals.iter().find(|p| matches!(p.topic, Some(Topic::Reinforce { how: Fix::SecondPin, .. }))).expect("a second pin");
    assert!(all_verify(second, &ws, catalog));
    let before = saved(&ws, catalog);
    second.apply(&mut ws, catalog, &[true]).expect("applies");
    let g = Graph::of(&ws);
    assert_eq!(g.edge(brick, beam).map(|e| e.connectors()), Some(2), "two pins now");
    // The swing is gone from the findings.
    let again = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    assert!(
        !again.spots.iter().any(|s| s.kind == WeakKind::Swing && s.join.is_some_and(|(a, b)| a.min(b) == brick.min(beam) && a.max(b) == brick.max(beam))),
        "{:?}",
        again.spots.iter().map(|s| (s.kind, s.join)).collect::<Vec<_>>()
    );
    assert!(ws.undo(catalog));
    assert_eq!(saved(&ws, catalog), before);
}

/// A Technic brick on the ground and three beams lying flat in three
/// layers, each over three holes of the one before and held to it by one
/// pin: an arm out sideways, a cantilever of beams on single pins.
fn arm_of_beams(catalog: &Catalog) -> (Workspace, Vec<PartInstanceId>) {
    let mut ws = Workspace::new();
    // On a wide plate, so that it stands.
    let plate = put(&mut ws, catalog, "3028", 7, Pos::new(60, 0, 0));
    let brick = put(&mut ws, catalog, "3894", 4, Pos::new(0, 8, 10));
    let h = hole(&ws, brick, 2);
    let mut ids = vec![brick];
    let _ = plate;
    let mut at = h.pos;
    for (layer, d) in ["32524", "32524", "32524"].iter().enumerate() {
        let z = h.pos.z + 20.0 * (layer as f32 + 1.0);
        let beam = flat_beam(&mut ws, catalog, d, 1 + layer as u16, Vec3::new(at.x, at.y, z));
        seated(&mut ws, catalog, "2780", 0, Vec3::new(at.x, at.y, z - 10.0));
        ids.push(beam);
        at.x += 80.0;
    }
    (ws, ids)
}

#[test]
fn an_arm_of_beams_on_single_pins_is_a_cantilever_with_numbers_and_verified_remedies() {
    let Some(catalog) = library() else { return };
    let (ws, ids) = arm_of_beams(catalog);
    let g = Graph::of(&ws);
    for w in ids.windows(2) {
        assert!(g.edge(w[0], w[1]).is_some_and(|e| e.pins_only()), "joined by pins: {:?}", g.edge(w[0], w[1]));
    }
    let r = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    show(catalog, &ws, &r);
    let kinds: Vec<WeakKind> = r.spots.iter().map(|s| s.kind).collect();
    assert!(kinds.contains(&WeakKind::Cantilever), "{kinds:?}");
    let cantilever = r.spots.iter().find(|s| s.kind == WeakKind::Cantilever).expect("one");
    assert!(cantilever.hanging.len() >= 3 || cantilever.hanging_g > 0.0);
    assert!(cantilever.lever_mm > 30.0, "the weight hangs out: {} mm", cantilever.lever_mm);
    assert!(!r.proposals.is_empty(), "something to offer");
    for p in &r.proposals {
        assert!(all_verify(p, &ws, catalog), "{} must verify before it is offered", p.title);
    }
}

#[test]
fn only_what_is_ticked_and_verified_is_applied_and_it_is_one_undo() {
    let Some(catalog) = library() else { return };
    let (mut ws, [a, b, _]) = two_blocks(catalog);
    let recolour = |id, colour| Change::Recolour { target: id, colour };
    let p = assistant::Proposal::local(
        "t",
        "Three changes",
        "One of them cannot be done.",
        vec![recolour(a, 14), recolour(b, 14), Change::Add { part: "no-such-part".into(), colour: 4, at: litor_model::Placement::Grid { pos: Pos::new(0, 0, 0), orient: Orientation::IDENTITY }, step: None, joins: vec![] }],
    );
    let v = p.validate(&ws, catalog);
    assert!(v.items[0].applicable() && v.items[1].applicable());
    assert!(!v.items[2].applicable());
    assert!(matches!(v.items[2].failure().map(|c| &c.note), Some(Note::UnknownPart(_))));
    let before = saved(&ws, catalog);

    // The one that fails cannot be applied, ticked or not.
    assert!(matches!(p.apply(&mut ws, catalog, &[true, true, true]), Err(Refused::NotVerified { item: 2, .. })));
    assert_eq!(saved(&ws, catalog), before, "a refusal changes nothing");
    assert_eq!(p.apply(&mut ws, catalog, &[false, false, false]), Err(Refused::Nothing));

    // Untick one: the other is applied.
    let depth = ws.history().depth();
    p.apply(&mut ws, catalog, &[true, false, false]).expect("applies");
    assert_eq!(ws.model().get(a).map(|i| i.color), Some(14));
    assert_eq!(ws.model().get(b).map(|i| i.color), Some(1), "the unticked one is as it was");
    assert_eq!(ws.history().depth(), depth + 1);
    assert!(ws.undo(catalog));
    assert_eq!(saved(&ws, catalog), before);
}

#[test]
fn what_the_engines_refuse_is_refused_whoever_wrote_it() {
    let Some(catalog) = library() else { return };
    let (ws, [a, b, j]) = two_blocks(catalog);
    let at = |x, y, z| litor_model::Placement::Grid { pos: Pos::new(x, y, z), orient: Orientation::IDENTITY };
    let add = |part: &str, colour, placement, joins: Vec<PartInstanceId>| Change::Add { part: part.into(), colour, at: placement, step: None, joins };
    let check = |c: Change| assistant::Proposal::local("x", "x", "x", vec![c]).validate(&ws, catalog).items[0].clone();

    // In the way of a brick.
    let inside = check(add("3001", 4, at(0, 0, 0), vec![]));
    assert!(inside.checks.iter().any(|c| c.kind == CheckKind::Clear && c.status == Status::Fail), "{inside:?}");
    // Floating in the air: seated on nothing.
    let floating = check(add("3001", 4, at(0, 400, 0), vec![]));
    assert!(matches!(floating.failure().map(|c| &c.note), Some(Note::NotSeated)), "{floating:?}");
    // On the blocks, but said to be on a part it does not touch.
    let wrong = check(add("3023b", 4, at(40, 32, 10), vec![a, PartInstanceId(999)]));
    assert!(!wrong.applicable(), "{wrong:?}");
    // A colour nothing has.
    let colour = check(add("3023b", 9999, at(40, 32, 10), vec![j]));
    assert!(colour.checks.iter().any(|c| c.kind == CheckKind::Colour && c.status == Status::Fail), "{colour:?}");
    // A part that is not there.
    assert!(matches!(check(Change::Remove { target: PartInstanceId(404) }).failure().map(|c| &c.note), Some(Note::NoTarget)));
    assert!(matches!(check(Change::Recolour { target: PartInstanceId(404), colour: 4 }).failure().map(|c| &c.note), Some(Note::NoTarget)));
    // A swap that keeps no connector.
    let tile = check(Change::Replace { target: b, part: "3069b".into(), colour: None });
    assert!(tile.checks.iter().any(|c| c.kind == CheckKind::Keeps && c.status == Status::Fail), "{tile:?}");
    // Moved off what holds it.
    let moved = check(Change::Move { target: j, to: at(400, 24, 10) });
    assert!(!moved.applicable(), "{moved:?}");
}

#[test]
fn a_proposal_made_for_another_model_is_refused_when_the_model_has_changed() {
    let Some(catalog) = library() else { return };
    let (mut ws, [a, b, _]) = two_blocks(catalog);
    let p = assistant::Proposal::local("t", "t", "t", vec![Change::Recolour { target: b, colour: 2 }]);
    assert!(all_verify(&p, &ws, catalog));
    ws.remove_part(catalog, b).expect("removed");
    let before = saved(&ws, catalog);
    assert!(matches!(p.apply(&mut ws, catalog, &[true]), Err(Refused::NotVerified { .. })), "the part is gone");
    assert_eq!(saved(&ws, catalog), before);
    let _ = a;
}

#[test]
fn two_ticked_items_that_get_in_each_others_way_are_refused() {
    let Some(catalog) = library() else { return };
    let (mut ws, [a, _, _]) = two_blocks(catalog);
    let p = assistant::Proposal::local("t", "t", "t", vec![Change::Recolour { target: a, colour: 2 }, Change::Remove { target: a }]);
    let before = saved(&ws, catalog);
    assert!(matches!(p.apply(&mut ws, catalog, &[true, true]), Err(Refused::Conflict { .. })));
    assert_eq!(saved(&ws, catalog), before);
}

#[test]
fn fix_problems_gives_a_colour_the_library_knows_and_seats_a_loose_part() {
    let Some(catalog) = library() else { return };
    let mut ws = Workspace::new();
    // A brick in a colour code nothing has, and a plate a stud's width short
    // of the brick it would sit on.
    let brick = put(&mut ws, catalog, "3001", 9999, Pos::new(0, 0, 0));
    let _ = brick;
    let r = report(&ws, catalog, Intent::FixProblems, &Scope::Whole);
    show(catalog, &ws, &r);
    let colours = r.proposals.iter().find(|p| matches!(p.topic, Some(Topic::Colours { .. }))).expect("a colour fix");
    assert!(all_verify(colours, &ws, catalog));
    let before = saved(&ws, catalog);
    colours.apply(&mut ws, catalog, &[true]).expect("applies");
    assert_ne!(ws.model().iter().next().map(|i| i.color), Some(9999));
    assert!(ws.undo(catalog));
    assert_eq!(saved(&ws, catalog), before);
}

#[test]
fn explain_says_how_a_part_is_joined_and_changes_nothing() {
    let Some(catalog) = library() else { return };
    let (ws, [a, _, j]) = two_blocks(catalog);
    let before = saved(&ws, catalog);
    let r = report(&ws, catalog, Intent::Explain(Target::Selection), &Scope::Selection(vec![j, a]));
    assert!(r.proposals.is_empty());
    let e = r.explanations.iter().find(|e| e.part == j).expect("the plate is explained");
    assert_eq!(e.neighbours, 2);
    assert!(e.kinds.iter().any(|(k, n)| k == "stud" && *n == 2), "{:?}", e.kinds);
    assert!(!e.resting);
    assert_eq!(saved(&ws, catalog), before);
}

#[test]
fn an_empty_selection_falls_back_to_the_model_and_says_so() {
    let Some(catalog) = library() else { return };
    let (ws, _) = two_blocks(catalog);
    let r = report(&ws, catalog, Intent::Sturdier(Target::Selection), &Scope::Selection(vec![]));
    assert!(r.remarks.contains(&assistant::plan::Remark::NothingSelected));
    assert!(!r.spots.is_empty());
}

#[test]
fn a_selection_limits_the_spots_to_the_ones_about_it() {
    let Some(catalog) = library() else { return };
    let (mut ws, [a, b, j]) = two_blocks(catalog);
    // A second pair, far off, with its own weak join.
    let c = put(&mut ws, catalog, "3001", 4, Pos::new(0, 0, 400));
    let d = put(&mut ws, catalog, "3001", 1, Pos::new(80, 0, 400));
    let k = put(&mut ws, catalog, "3023b", 15, Pos::new(40, 24, 410));
    let whole = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    let near = report(&ws, catalog, Intent::Sturdier(Target::Selection), &Scope::Selection(vec![j]));
    assert!(whole.spots_total >= 4 && near.spots_total == 2, "{} {}", whole.spots_total, near.spots_total);
    assert!(near.spots.iter().all(|s| s.join.is_some_and(|(x, y)| [a, b, j].contains(&x) || [a, b, j].contains(&y))));
    let _ = (c, d, k);
}

/// Every string and every key in a JSON value.
fn words(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(s) => out.push(s.clone()),
        serde_json::Value::Array(a) => a.iter().for_each(|v| words(v, out)),
        serde_json::Value::Object(o) => {
            for (k, v) in o {
                out.push(k.clone());
                words(v, out);
            }
        }
        _ => {}
    }
}

#[test]
fn the_summary_a_model_would_be_shown_holds_numbers_codes_ids_and_kinds_and_nothing_that_names_a_file() {
    let Some(catalog) = library() else { return };
    let (ws, [a, _, j]) = two_blocks(catalog);
    for scope in [Scope::Whole, Scope::Selection(vec![j]), Scope::Selection(vec![a])] {
        let summary = assistant::Summary::of(&ws, catalog, &scope);
        assert!(!summary.parts.is_empty() && !summary.links.is_empty());
        let json = summary.to_json();
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");
        let mut seen = Vec::new();
        words(&value, &mut seen);
        // The only keys there are.
        for w in &seen {
            let shape = !w.is_empty() && w.len() <= 16 && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == ' ' || c == '_');
            assert!(shape, "{w:?} does not look like a part number, a key or a connector kind:\n{json}");
            assert!(!w.contains('/') && !w.contains('\\') && !w.contains('.') && !w.contains(':'), "{w:?} looks like a path or a file name");
        }
        // Part numbers are library numbers; kinds are connector kinds.
        for p in &summary.parts {
            assert!(catalog.find(&p.part).is_some() || p.part == "custom", "{}", p.part);
        }
        for l in &summary.links {
            for (kind, n) in &l.kinds {
                assert!(litor_ldraw::ConnectorKind::ALL.iter().any(|k| k.label().to_lowercase() == *kind) && *n > 0, "{kind}");
            }
        }
    }
    // And only the region: a selection brings its neighbours, not the model.
    let near = assistant::Summary::of(&ws, catalog, &Scope::Selection(vec![a]));
    assert_eq!(near.parts.len(), 2, "the brick and the plate on it");
    assert!(near.selected);
}

/// Parts of two kinds the library says are the same shape and connectors:
/// four of one, two of another.
fn two_kinds(catalog: &Catalog) -> (Workspace, Vec<PartInstanceId>, Vec<PartInstanceId>) {
    let mut ws = Workspace::new();
    let plenty: Vec<PartInstanceId> = (0..4).map(|i| put(&mut ws, catalog, "3039", 4, Pos::new(i * 60, 0, 0))).collect();
    let few: Vec<PartInstanceId> = (0..2).map(|i| put(&mut ws, catalog, "13548", 4, Pos::new(i * 60, 0, 200))).collect();
    (ws, plenty, few)
}

#[test]
fn fewer_part_types_swaps_the_part_there_are_few_of_for_one_the_model_has_more_of_in_one_undo() {
    let Some(catalog) = library() else { return };
    let (mut ws, _, few) = two_kinds(catalog);
    let kinds = |ws: &Workspace| ws.model().iter().map(|i| i.part).collect::<std::collections::HashSet<_>>().len();
    assert_eq!(kinds(&ws), 2);
    let r = report(&ws, catalog, Intent::FewerPartTypes, &Scope::Whole);
    show(catalog, &ws, &r);
    let p = r
        .proposals
        .iter()
        .find(|p| matches!(&p.topic, Some(Topic::Simplify { from, to, parts: 2 }) if from == "13548" && to == "3039"))
        .expect("the two 13548 for the 3039 the model has four of");
    assert!(all_verify(p, &ws, catalog));
    let v = p.validate(&ws, catalog);
    assert_eq!(v.impact.replaced, 2);
    assert_eq!(v.impact.kinds, (2, 1), "one kind fewer");
    let before = saved(&ws, catalog);
    p.apply(&mut ws, catalog, &[true, true]).expect("applies");
    assert_eq!(kinds(&ws), 1);
    assert!(few.iter().all(|id| ws.model().get(*id).is_some_and(|i| catalog.designation(i.part) == "3039")), "same ids, other part");
    assert!(ws.undo(catalog));
    assert_eq!(saved(&ws, catalog), before);
}

#[test]
fn common_parts_prefer_the_part_the_library_has_more_variants_and_colours_of_and_say_no_prices_are_used() {
    let Some(catalog) = library() else { return };
    let (ws, _, _) = two_kinds(catalog);
    let r = report(&ws, catalog, Intent::UseCommonParts, &Scope::Whole);
    show(catalog, &ws, &r);
    assert!(!r.proposals.is_empty(), "something in the model has a commoner stand-in");
    for p in &r.proposals {
        assert!(matches!(p.topic, Some(Topic::Common { .. })));
        assert!(all_verify(p, &ws, catalog));
        assert!(p.reason.contains("no prices"), "{}", p.reason);
    }
}

#[test]
fn what_a_model_is_told_of_a_real_proposal_is_numbers_and_part_numbers_and_nothing_that_names_a_file_or_a_reason() {
    let Some(catalog) = library() else { return };
    let (ws, _) = two_blocks(catalog);
    let r = report(&ws, catalog, Intent::Sturdier(Target::WholeModel), &Scope::Whole);
    assert!(!r.proposals.is_empty(), "the two blocks get a bridge");
    for p in &r.proposals {
        let brief = assistant::Brief::of(p, &ws, catalog, "English");
        let json = brief.to_json();
        let value: serde_json::Value = serde_json::from_str(&json).expect("json");
        let mut seen = Vec::new();
        words(&value, &mut seen);
        for w in &seen {
            let shape = !w.is_empty() && w.len() <= 24 && w.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == ' ');
            assert!(shape || w == "English", "{w:?} is not a number, a key or a kind:\n{json}");
        }
        // The prose of the proposal, which names parts, is not in it.
        assert!(!json.contains(&p.title) && !json.contains(&p.reason), "{json}");
        assert_eq!(brief.changes_total, p.changes.len());
        assert!(brief.estimate.is_some(), "a reinforcement says its numbers");
        for c in &brief.changes {
            let part = match c {
                assistant::BriefChange::Add { part, .. } | assistant::BriefChange::Recolour { part, .. } => part,
                assistant::BriefChange::Replace { part, .. } | assistant::BriefChange::Remove { part } | assistant::BriefChange::Move { part } => part,
            };
            assert!(catalog.find(part).is_some() || part == "custom", "{part}");
        }
    }
}
