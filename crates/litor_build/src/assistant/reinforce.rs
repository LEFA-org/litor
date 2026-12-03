//! Reinforcements for a weak spot: parts that would hold it better, found
//! with the connection engine and checked like any other proposal.
//!
//! Four ways, each a closed list of designations tried against **free
//! connectors the engine finds**, never a position invented here:
//!
//! * **Bridge** — a plate or tile over free studs (or under free tubes) on
//!   both sides of a join: the engine seats it ([`super::seat`]) and it is
//!   kept only if it is joined to a part on each side.
//! * **Second pin** — a pin in a pin hole of each side that is free and lies
//!   on one line, next to the pin that holds them now: two pins in two holes
//!   stop the swing.
//! * **Friction pin** — a pin with friction ridges for a plain one.
//! * **Longer** — a part of the same kind with more connectors, in the same
//!   place, that keeps every connector the old one used and seats more.
//!
//! Each candidate is a [`Proposal`], validated; only the applicable ones are
//! returned. The gain is the estimated rise in what the join holds
//! ([`super::graph::holds_nmm`]), the cost the parts it adds. Both are
//! estimates and are shown as such.

use std::collections::HashSet;
use std::time::Instant;

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::{PartId, PartInstanceId, Placement};
use litor_parts::Catalog;
use litor_snap::{Allowed, Socket};

use super::graph;
use super::proposal::{Change, Estimate, Fix, Proposal, Topic};
use super::seat::{self, Seat};
use super::weakness::{WeakKind, WeakSpot, name_of};
use crate::{Workspace, connect, replace};

/// How far from a join its free connectors are looked for, LDU.
const REACH: f32 = 70.0;
/// Plates and tiles tried over a pair of free studs, shortest first.
const BRIDGES: &[&str] = &["3023b", "3623", "3710", "3666", "3460", "3022", "3021", "3020", "3795", "3069b", "63864", "2431", "6636"];
/// Pins tried in a pair of free holes: with friction ridges first.
const PINS: &[&str] = &["2780", "6558", "3673"];
/// The most seats asked of the engine for one spot: each is a search.
const SEAT_BUDGET: usize = 12;

/// A way to strengthen a spot, checked.
#[derive(Debug, Clone, PartialEq)]
pub struct Candidate {
    pub proposal: Proposal,
    /// The estimated rise in what the join holds, N·mm.
    pub gain_nmm: f32,
    /// Parts added, with a replacement counting a quarter.
    pub cost: f32,
}

impl Candidate {
    /// Gain per part: how candidates are ordered.
    pub fn rank(&self) -> f32 {
        self.gain_nmm / (self.cost + 0.5)
    }
}

/// Whether the engine has nothing joined to this connector.
fn is_free(workspace: &Workspace, socket: &Socket) -> bool {
    connect::joins(workspace.sockets(), std::slice::from_ref(socket)).iter().all(|m| m.male.0 == m.female.0)
}

/// What a candidate seat would add across the join: the connectors it seats
/// on the two sides, and what they hold, as the weaker side of the two (a
/// bridge holds as little as its worse end).
fn across(workspace: &Workspace, catalog: &Catalog, part: PartId, seat: &Seat, anchor: &HashSet<PartInstanceId>, hanging: &HashSet<PartInstanceId>) -> (usize, f32) {
    let model = workspace.model();
    let (mut on_anchor, mut on_hanging) = (0.0, 0.0);
    let mut connectors = 0;
    for m in &seat.mates {
        let mine = |id: PartInstanceId| id == PartInstanceId(u64::MAX);
        let other = if mine(m.male.0) { m.female.0 } else { m.male.0 };
        let male_part = if mine(m.male.0) { Some(part) } else { model.get(m.male.0).map(|i| i.part) };
        let holds = graph::holds_nmm(m.male.1, male_part.is_some_and(|p| graph::is_friction_pin(catalog, p)));
        if anchor.contains(&other) {
            on_anchor += holds;
            connectors += 1;
        } else if hanging.contains(&other) {
            on_hanging += holds;
            connectors += 1;
        }
    }
    (connectors, on_anchor.min(on_hanging))
}

/// A new part joins in the colour of what it joins, so a bridge reads as
/// part of the build; one that joins nothing coloured comes in the colour
/// it is most often made in.
fn colour_near(workspace: &Workspace, catalog: &Catalog, part: PartId, seat: &Seat, prefer: &HashSet<PartInstanceId>) -> u16 {
    let model = workspace.model();
    seat.joined
        .iter()
        .filter(|j| prefer.contains(j))
        .chain(seat.joined.iter())
        .filter_map(|j| model.get(*j))
        .map(|i| i.color)
        .next()
        .unwrap_or_else(|| catalog.usual_colour(part))
}

fn make(
    spot: &WeakSpot,
    catalog: &Catalog,
    fix: Fix,
    n: usize,
    title: String,
    reason: String,
    changes: Vec<Change>,
    gain: f32,
    seated: usize,
    cost: f32,
    focus: Vec3,
) -> Candidate {
    let join = spot.join.map_or((0, 0), |(a, b)| (a.0, b.0));
    let _ = catalog;
    let mut p = Proposal::local(format!("reinforce-{:?}-{}-{}-{:?}-{n}", spot.kind, join.0, join.1, fix).to_lowercase(), title, reason, changes);
    p.topic = Some(Topic::Reinforce { weak: spot.kind, how: fix });
    p.focus = Some(focus.to_array());
    p.estimate = Some(Estimate {
        connectors: (spot.connectors as u32, (spot.connectors + seated) as u32),
        holds_nmm: (spot.holds_nmm, spot.holds_nmm + gain),
        moment_nmm: spot.moment_nmm,
        lever_mm: spot.lever_mm,
        hanging_g: spot.hanging_g,
        hanging_parts: spot.hanging_parts as u32,
    });
    Candidate { proposal: p, gain_nmm: gain, cost }
}

/// Plates and tiles across free studs (or tubes) on both sides of the join.
fn bridges(workspace: &Workspace, catalog: &Catalog, spot: &WeakSpot, budget: &mut usize, floor: i32, until: Instant) -> Vec<Candidate> {
    if spot.join.is_none() {
        return Vec::new();
    }
    let anchor: HashSet<PartInstanceId> = spot.anchor.iter().copied().collect();
    let hanging: HashSet<PartInstanceId> = spot.hanging.iter().copied().collect();
    let at = Vec3::from(spot.at);
    let index = workspace.sockets();
    // Free studs and tubes within reach, by side.
    let free: Vec<Socket> = index
        .near(at, REACH)
        .into_iter()
        .map(|(_, s)| *s)
        .filter(|s| matches!(s.kind, ConnectorKind::Stud | ConnectorKind::StudTube))
        .filter(|s| anchor.contains(&s.owner) || hanging.contains(&s.owner))
        .filter(|s| is_free(workspace, s))
        .collect();
    let mut pairs: Vec<(Socket, Socket)> = Vec::new();
    for (i, s) in free.iter().enumerate() {
        for t in &free[i + 1..] {
            let opposite = anchor.contains(&s.owner) != anchor.contains(&t.owner);
            let same_face = s.kind == t.kind && s.axis.dot(t.axis) > 0.99 && (t.pos - s.pos).dot(s.axis).abs() < 1.5;
            let gap = s.pos.distance(t.pos);
            if opposite && same_face && (15.0..=110.0).contains(&gap) {
                pairs.push((*s, *t));
            }
        }
    }
    // Nearest the join first.
    pairs.sort_by(|p, q| ((p.0.pos + p.1.pos) * 0.5).distance(at).total_cmp(&((q.0.pos + q.1.pos) * 0.5).distance(at)));
    let mut out: Vec<Candidate> = Vec::new();
    let mut seen: Vec<Placement> = Vec::new();
    for (s, t) in pairs.iter().take(6) {
        let mid = (s.pos + t.pos) * 0.5;
        let reach = s.pos.distance(t.pos) / 20.0 + 1.0;
        for designation in BRIDGES {
            if *budget == 0 || Instant::now() >= until {
                return out;
            }
            let Some(part) = catalog.find(designation) else { continue };
            // Long enough to span the pair, and not much more.
            let len = catalog.size(part).extent();
            let studs = (len.x.max(len.z) as f32 / 20.0).round();
            if studs + 0.5 < reach || studs > reach + 2.5 {
                continue;
            }
            *budget -= 1;
            let both = |s: &Seat| s.joined.iter().any(|j| anchor.contains(j)) && s.joined.iter().any(|j| hanging.contains(j));
            // Studs and tubes that face up or down: the plate keeps its way up.
            let allow = if s.axis.y.abs() > 0.99 { Allowed::Upright } else { Allowed::Any };
            // Where the engine looks is near a connector: the middle of a
            // pair a long way apart has none, so each end is asked.
            let cursors: Vec<Vec3> = if s.pos.distance(t.pos) > 40.0 { vec![s.pos, t.pos] } else { vec![mid] };
            let seats: Vec<Seat> =
                cursors.into_iter().flat_map(|at| seat::seats_near(workspace, catalog, part, at, 24.0, allow, 3, floor, 1, &both)).collect();
            for seat in seats {
                if seen.contains(&seat.placement) {
                    continue;
                }
                let (n, holds) = across(workspace, catalog, part, &seat, &anchor, &hanging);
                if n < 2 || holds <= 0.0 {
                    continue;
                }
                seen.push(seat.placement);
                let name = name_of(catalog, part);
                let colour = colour_near(workspace, catalog, part, &seat, &hanging);
                out.push(make(
                    spot,
                    catalog,
                    Fix::Bridge,
                    out.len(),
                    format!("Add {name} across the join"),
                    format!(
                        "It sits on {n} free connectors, some on each side of the weak join, so a second path holds the two sides together (estimated +{holds:.0} N·mm)."
                    ),
                    vec![Change::Add { part: catalog.designation(part).to_owned(), colour, at: seat.placement, step: None, joins: seat.joined.clone() }],
                    holds,
                    n,
                    1.0 + studs * 0.02,
                    mid,
                ));
                break;
            }
        }
        if out.len() >= 4 {
            break;
        }
    }
    out
}

/// A pin in a pair of free holes, one in each side, on one line.
fn second_pins(workspace: &Workspace, catalog: &Catalog, spot: &WeakSpot, budget: &mut usize, floor: i32, until: Instant) -> Vec<Candidate> {
    if spot.join.is_none() {
        return Vec::new();
    }
    let anchor: HashSet<PartInstanceId> = spot.anchor.iter().copied().collect();
    let hanging: HashSet<PartInstanceId> = spot.hanging.iter().copied().collect();
    let at = Vec3::from(spot.at);
    let holes: Vec<Socket> = workspace
        .sockets()
        .near(at, REACH)
        .into_iter()
        .map(|(_, s)| *s)
        .filter(|s| s.kind == ConnectorKind::PinHole)
        .filter(|s| anchor.contains(&s.owner) || hanging.contains(&s.owner))
        .collect();
    let mut pairs: Vec<(Socket, Socket)> = Vec::new();
    for (i, s) in holes.iter().enumerate() {
        for t in &holes[i + 1..] {
            if anchor.contains(&s.owner) == anchor.contains(&t.owner) || s.owner == t.owner {
                continue;
            }
            let d = t.pos - s.pos;
            let along = d.dot(s.axis);
            let across = (d - s.axis * along).length();
            if s.axis.dot(t.axis).abs() > 0.99 && across < 1.5 && along.abs() <= 28.0 && s.pos.distance(at) > 3.0 {
                pairs.push((*s, *t));
            }
        }
    }
    pairs.sort_by(|p, q| p.0.pos.distance(at).total_cmp(&q.0.pos.distance(at)));
    let mut out: Vec<Candidate> = Vec::new();
    let mut seen: Vec<Placement> = Vec::new();
    for (s, t) in pairs.iter() {
        if out.len() >= 3 {
            break;
        }
        if !(is_free(workspace, s) && is_free(workspace, t)) {
            continue;
        }
        let mid = (s.pos + t.pos) * 0.5;
        let mut found = false;
        for designation in PINS {
            if found {
                break;
            }
            if *budget == 0 || Instant::now() >= until {
                return out;
            }
            let Some(part) = catalog.find(designation) else { continue };
            *budget -= 1;
            let both = |s: &Seat| s.joined.iter().any(|j| anchor.contains(j)) && s.joined.iter().any(|j| hanging.contains(j));
            for seat in seat::seats_near(workspace, catalog, part, mid, 14.0, Allowed::Any, 4, floor, 2, &both) {
                if seen.contains(&seat.placement) {
                    continue;
                }
                let (n, holds) = across(workspace, catalog, part, &seat, &anchor, &hanging);
                // A pin that turns freely holds nothing by its grip, but two
                // pins side by side stop the swing: counted as one friction
                // pin's worth, as the table has it.
                let holds = if holds > 0.0 { holds } else { graph::holds_nmm(ConnectorKind::Pin, true) };
                if n < 2 {
                    continue;
                }
                seen.push(seat.placement);
                let name = name_of(catalog, part);
                // A pin is not painted to match what it holds: pins come black or blue.
                let colour = catalog.usual_colour(part);
                out.push(make(
                    spot,
                    catalog,
                    Fix::SecondPin,
                    out.len(),
                    format!("Add {name} in the next hole"),
                    "A free hole in each part lines up beside the pin that holds them. A second pin there stops the swing about the first (estimated as one friction pin's grip).".to_owned(),
                    vec![Change::Add { part: catalog.designation(part).to_owned(), colour, at: seat.placement, step: None, joins: seat.joined.clone() }],
                    holds,
                    n,
                    1.0,
                    mid,
                ));
                found = true;
                break;
            }
        }
    }
    out
}

/// A pin with friction ridges for a plain pin that is all that joins two parts.
fn friction_swaps(workspace: &Workspace, catalog: &Catalog, spot: &WeakSpot, graph: &graph::Graph) -> Vec<Candidate> {
    let Some((a, b)) = spot.join else { return Vec::new() };
    let Some(edge) = graph.edge(a, b) else { return Vec::new() };
    let model = workspace.model();
    let mut out = Vec::new();
    let mut tried: HashSet<PartInstanceId> = HashSet::new();
    for m in edge.mates.iter().filter(|m| m.male.1 == ConnectorKind::Pin) {
        let Some(pin) = model.get(m.male.0) else { continue };
        if graph::is_friction_pin(catalog, pin.part) || !tried.insert(pin.id) {
            continue;
        }
        for c in replace::similar(catalog, pin.part, 60) {
            if !catalog.description(c.part).to_lowercase().contains("friction") || c.lost() > 0 {
                continue;
            }
            let fit = crate::recommend::fits(workspace, catalog, pin.id, &[c.part]);
            if !fit.first().is_some_and(|f| f.fits()) {
                continue;
            }
            let gain = graph::holds_nmm(ConnectorKind::Pin, true);
            out.push(make(
                spot,
                catalog,
                Fix::FrictionPin,
                out.len(),
                format!("Use {} for the pin", name_of(catalog, c.part)),
                "The pin has no friction ridges, so nothing holds it against a swing. A pin with ridges grips its holes (estimated 15 N·mm). The joint will no longer turn freely.".to_owned(),
                vec![Change::Replace { target: pin.id, part: catalog.designation(c.part).to_owned(), colour: None }],
                gain,
                0,
                0.25,
                Vec3::from(spot.at),
            ));
            break;
        }
    }
    out
}

/// A longer part in the place of the one that hangs by too few connectors.
fn longer(workspace: &Workspace, catalog: &Catalog, spot: &WeakSpot, graph: &graph::Graph) -> Vec<Candidate> {
    let Some((a, b)) = spot.join else { return Vec::new() };
    let Some(edge) = graph.edge(a, b) else { return Vec::new() };
    let model = workspace.model();
    let Some(old) = model.get(b) else { return Vec::new() };
    let anchor: HashSet<PartInstanceId> = spot.anchor.iter().copied().collect();
    let was: f32 = super::weakness::edge_holds(workspace, catalog, edge);
    let own = catalog.connectors(old.part).len();
    let mut out = Vec::new();
    for c in replace::similar(catalog, old.part, 40).into_iter().take(40) {
        if c.lost() > 0 || catalog.connectors(c.part).len() <= own {
            continue;
        }
        let fit = crate::recommend::fits(workspace, catalog, b, &[c.part]);
        if !fit.first().is_some_and(|f| f.fits()) {
            continue;
        }
        // What it would be joined to where it is, less itself.
        let swapped = litor_model::PartInstance { part: c.part, ..old.clone() };
        let sockets = connect::world_sockets(&swapped, &connect::PartConnectors::connectors(catalog, c.part));
        let mates: Vec<connect::Mate> = connect::joins(workspace.sockets(), &sockets).into_iter().filter(|m| m.male.0 != m.female.0).collect();
        let to_anchor: f32 = mates
            .iter()
            .filter(|m| anchor.contains(&m.male.0) || anchor.contains(&m.female.0))
            .map(|m| {
                let friction = workspace.model().get(m.male.0).is_some_and(|i| graph::is_friction_pin(catalog, i.part));
                graph::holds_nmm(m.male.1, friction)
            })
            .sum();
        if to_anchor <= was + 0.5 {
            continue;
        }
        let n = mates.iter().filter(|m| anchor.contains(&m.male.0) || anchor.contains(&m.female.0)).count();
        out.push(make(
            spot,
            catalog,
            Fix::Longer,
            out.len(),
            format!("Use {} where it is", name_of(catalog, c.part)),
            format!("Keeps every connector the part has now and reaches {n} more of the part it hangs on, so it is held at two places instead of one (estimated +{:.0} N·mm).", to_anchor - was),
            vec![Change::Replace { target: b, part: catalog.designation(c.part).to_owned(), colour: None }],
            to_anchor - was,
            n.saturating_sub(spot.connectors),
            0.25,
            Vec3::from(spot.at),
        ));
        if out.len() >= 2 {
            break;
        }
    }
    out
}

/// The verified reinforcements for `spot`, best first, at most `limit`.
pub fn for_spot(workspace: &Workspace, catalog: &Catalog, spot: &WeakSpot, graph: &graph::Graph, limit: usize, until: Instant, longer_left: &mut usize) -> Vec<Candidate> {
    let mut found: Vec<Candidate> = Vec::new();
    if !spot.kind.has_remedy() || spot.join.is_none() {
        return found;
    }
    let mut budget = SEAT_BUDGET;
    let floor = seat::floor_of(workspace, catalog);
    let studs = spot.join.and_then(|(a, b)| graph.edge(a, b)).is_some_and(|e| e.studs_only());
    let pin = spot.join.and_then(|(a, b)| graph.edge(a, b)).is_some_and(|e| e.mates.iter().any(|m| m.male.1 == ConnectorKind::Pin));
    match spot.kind {
        WeakKind::Swing => {
            found.extend(second_pins(workspace, catalog, spot, &mut budget, floor, until));
            found.extend(friction_swaps(workspace, catalog, spot, graph));
            found.extend(bridges(workspace, catalog, spot, &mut budget, floor, until));
        }
        _ => {
            if pin {
                found.extend(second_pins(workspace, catalog, spot, &mut budget, floor, until));
                found.extend(friction_swaps(workspace, catalog, spot, graph));
            }
            found.extend(bridges(workspace, catalog, spot, &mut budget, floor, until));
            if studs {
                found.extend(second_pins(workspace, catalog, spot, &mut budget, floor, until));
            }
            // A longer part is the last resort: judging stand-ins loads
            // many parts the model does not use.
            if found.is_empty() && *longer_left > 0 && Instant::now() + std::time::Duration::from_millis(250) < until {
                *longer_left -= 1;
                found.extend(longer(workspace, catalog, spot, graph));
            }
        }
    }
    // Only what the engines let through.
    found.retain(|c| {
        let v = c.proposal.validate(workspace, catalog);
        v.applicable() == c.proposal.changes.len()
    });
    found.sort_by(|a, b| b.rank().total_cmp(&a.rank()));
    found.truncate(limit);
    found
}
