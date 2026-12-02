//! The model as a graph of parts: who is joined to whom, by what, and what
//! hangs off a join.
//!
//! The joins are the connection engine's own ([`crate::connect::mates`],
//! confirmed ones only). What this adds is a way to ask, of one join, **what
//! would come away if it let go** — the side of the model that is not
//! standing on the floor — and **how much it is estimated to hold**, from
//! the same table the joint-load estimate uses ([`crate::load::TABLE`]).
//! The holding numbers are estimates; they order spots and say nothing
//! about what a real model survives.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::{PartId, PartInstanceId};
use litor_parts::Catalog;
use litor_snap::mating::Freedom;

use crate::Workspace;
use crate::connect::{self, Verdict};
use crate::load::Grip;

/// One confirmed join between two parts, as the engine judged it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MateInfo {
    pub male: (PartInstanceId, ConnectorKind),
    pub female: (PartInstanceId, ConnectorKind),
    pub freedom: Freedom,
    /// World LDU, between the two connectors.
    pub pos: Vec3,
    pub axis: Vec3,
}

/// Every join between two parts.
#[derive(Debug, Clone, PartialEq)]
pub struct Edge {
    /// The lower id, then the higher.
    pub parts: (PartInstanceId, PartInstanceId),
    pub mates: Vec<MateInfo>,
    /// Pins and axles that join the two, when they are parts of their own: a
    /// pin through two beams is one join between the beams, not two joins
    /// to a third part. Each is one entry of `mates`, male half the pin.
    pub via: Vec<PartInstanceId>,
}

impl Edge {
    /// How many connectors are seated.
    pub fn connectors(&self) -> usize {
        self.mates.len()
    }

    /// Where the join is: the middle of its connectors, world LDU.
    pub fn at(&self) -> Vec3 {
        let n = self.mates.len().max(1) as f32;
        self.mates.iter().map(|m| m.pos).sum::<Vec3>() / n
    }

    /// Every connector is a stud.
    pub fn studs_only(&self) -> bool {
        !self.mates.is_empty() && self.mates.iter().all(|m| m.male.1 == ConnectorKind::Stud)
    }

    /// Every connector is a pin in a hole.
    pub fn pins_only(&self) -> bool {
        !self.mates.is_empty() && self.mates.iter().all(|m| m.male.1 == ConnectorKind::Pin)
    }
}

/// What a join is estimated to hold, N·mm, and whether it holds at all.
///
/// Studs, friction pins, clips on bars, balls, hinges are rows of
/// [`crate::load::TABLE`]; an axle in a round hole, which does not turn, is
/// taken as a friction pin. A plain pin and a turntable turn freely: they
/// hold nothing against a swing, and say so by being `0.0`.
pub fn holds_nmm(kind: ConnectorKind, friction_pin: bool) -> f32 {
    let grip = match kind {
        ConnectorKind::Stud => Grip::Studs(1),
        ConnectorKind::Pin if friction_pin => Grip::FrictionPin,
        ConnectorKind::Axle => Grip::FrictionPin,
        ConnectorKind::Bar => Grip::ClipOnBar,
        ConnectorKind::Ball => Grip::BallSocket,
        ConnectorKind::HingeFinger => Grip::ClickHinge,
        _ => return 0.0,
    };
    grip.holds_nmm()
}

/// What `catalog` says about a part's name: a pin with friction ridges.
pub fn is_friction_pin(catalog: &Catalog, part: PartId) -> bool {
    catalog.description(part).to_lowercase().contains("friction")
}

/// The parts of a model and the joins between them.
#[derive(Debug, Default)]
pub struct Graph {
    ids: Vec<PartInstanceId>,
    index: HashMap<PartInstanceId, usize>,
    adj: Vec<Vec<usize>>,
    edges: BTreeMap<(PartInstanceId, PartInstanceId), Edge>,
    /// The parts each pin or axle (a part that is nothing but one) joins.
    pins: HashMap<PartInstanceId, Vec<PartInstanceId>>,
}

/// What lies on each side of one join.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cut {
    /// Another path joins the two: nothing comes away.
    Redundant,
    /// Cut, the model falls in two. Sorted ids, `a`'s side then `b`'s.
    Bridge { a: Vec<PartInstanceId>, b: Vec<PartInstanceId> },
}

impl Graph {
    /// The joins the engine confirms among the workspace's connectors, with a
    /// pin or an axle that is a part of its own taken as the join it makes.
    pub fn of(workspace: &Workspace) -> Self {
        Self::from_mates(workspace, &connect::mates(workspace.sockets()), true)
    }

    /// Every part and every confirmed connector, a pin as a part like any.
    pub fn raw(workspace: &Workspace) -> Self {
        Self::from_mates(workspace, &connect::mates(workspace.sockets()), false)
    }

    /// The same, from mates already worked out. `contract`: a pin or axle
    /// that joins two or more parts is not a node but a join among them.
    pub fn from_mates(workspace: &Workspace, mates: &[connect::Mate], contract: bool) -> Self {
        let mut graph = Graph::default();
        for inst in workspace.model().iter() {
            graph.index.insert(inst.id, graph.ids.len());
            graph.ids.push(inst.id);
        }
        let key_of = |a: PartInstanceId, b: PartInstanceId| if a < b { (a, b) } else { (b, a) };
        for m in mates {
            if m.verdict != Verdict::Confirmed || m.male.0 == m.female.0 {
                continue;
            }
            if !graph.index.contains_key(&m.male.0) || !graph.index.contains_key(&m.female.0) {
                continue;
            }
            let key = key_of(m.male.0, m.female.0);
            let edge = graph.edges.entry(key).or_insert_with(|| Edge { parts: key, mates: Vec::new(), via: Vec::new() });
            edge.mates.push(MateInfo { male: m.male, female: m.female, freedom: m.freedom, pos: m.pos, axis: m.axis });
        }
        if contract {
            graph.contract_pins(workspace);
        }
        graph.adj = vec![Vec::new(); graph.ids.len()];
        for key in graph.edges.keys() {
            let (i, j) = (graph.index[&key.0], graph.index[&key.1]);
            graph.adj[i].push(j);
            graph.adj[j].push(i);
        }
        graph
    }

    /// Replace each pin or axle that is a part with the joins it makes.
    fn contract_pins(&mut self, workspace: &Workspace) {
        let only_rods = |id: PartInstanceId| {
            let mut any = false;
            let all = workspace.sockets().of_owner(id).all(|(_, s)| {
                any = true;
                matches!(s.kind, ConnectorKind::Pin | ConnectorKind::Axle)
            });
            any && all
        };
        let mut by_part: BTreeMap<PartInstanceId, Vec<(PartInstanceId, MateInfo)>> = BTreeMap::new();
        for edge in self.edges.values() {
            for m in &edge.mates {
                for (rod, other) in [(m.male.0, m.female.0), (m.female.0, m.male.0)] {
                    if m.male.0 == rod && matches!(m.male.1, ConnectorKind::Pin | ConnectorKind::Axle) && only_rods(rod) {
                        by_part.entry(rod).or_default().push((other, *m));
                    }
                }
            }
        }
        for (rod, holds) in by_part {
            let mut others: Vec<PartInstanceId> = holds.iter().map(|(o, _)| *o).collect();
            others.sort_unstable();
            others.dedup();
            if others.len() < 2 {
                continue;
            }
            // Out of the graph as a part, into it as the joins it makes.
            self.edges.retain(|(a, b), _| *a != rod && *b != rod);
            self.pins.insert(rod, others.clone());
            let n = holds.len().max(1) as f32;
            let pos = holds.iter().map(|(_, m)| m.pos).sum::<Vec3>() / n;
            let first = holds[0].1;
            for (i, x) in others.iter().enumerate().take(6) {
                for y in others.iter().skip(i + 1).take(6) {
                    let key = (*x.min(y), *x.max(y));
                    let edge = self.edges.entry(key).or_insert_with(|| Edge { parts: key, mates: Vec::new(), via: Vec::new() });
                    edge.mates.push(MateInfo { male: first.male, female: (*x, ConnectorKind::PinHole), freedom: first.freedom, pos, axis: first.axis });
                    edge.via.push(rod);
                }
            }
        }
    }

    /// The parts a pin or axle (a part of its own) joins; empty for any
    /// other part.
    pub fn joined_by(&self, rod: PartInstanceId) -> &[PartInstanceId] {
        self.pins.get(&rod).map_or(&[], Vec::as_slice)
    }

    pub fn edge(&self, a: PartInstanceId, b: PartInstanceId) -> Option<&Edge> {
        self.edges.get(&if a < b { (a, b) } else { (b, a) })
    }

    pub fn edges(&self) -> impl Iterator<Item = &Edge> {
        self.edges.values()
    }

    /// The parts joined to `id`, as ids.
    pub fn neighbours(&self, id: PartInstanceId) -> Vec<PartInstanceId> {
        let Some(&i) = self.index.get(&id) else { return Vec::new() };
        let mut out: Vec<PartInstanceId> = self.adj[i].iter().map(|&j| self.ids[j]).collect();
        out.sort_unstable();
        out
    }

    /// How many connectors `id` has seated, all its joins together.
    pub fn connectors_of(&self, id: PartInstanceId) -> usize {
        self.neighbours(id).iter().filter_map(|n| self.edge(id, *n)).map(Edge::connectors).sum()
    }

    pub fn part_count(&self) -> usize {
        self.ids.len()
    }

    /// What lies on each side of the join between `a` and `b`, were it to
    /// let go. Stops early when another path is found.
    pub fn cut(&self, a: PartInstanceId, b: PartInstanceId) -> Cut {
        let (Some(&ia), Some(&ib)) = (self.index.get(&a), self.index.get(&b)) else { return Cut::Redundant };
        // Alternate the two searches a step at a time: when the edge is not
        // the only way, one of them meets the other's start soon.
        let mut seen_a: HashSet<usize> = HashSet::from([ia]);
        let mut seen_b: HashSet<usize> = HashSet::from([ib]);
        let mut queue_a = vec![ia];
        let mut queue_b = vec![ib];
        let (mut head_a, mut head_b) = (0, 0);
        let skip = |from: usize, to: usize| (from == ia && to == ib) || (from == ib && to == ia);
        while head_a < queue_a.len() || head_b < queue_b.len() {
            if head_a < queue_a.len() {
                let u = queue_a[head_a];
                head_a += 1;
                for &v in &self.adj[u] {
                    if skip(u, v) {
                        continue;
                    }
                    if v == ib || seen_b.contains(&v) {
                        return Cut::Redundant;
                    }
                    if seen_a.insert(v) {
                        queue_a.push(v);
                    }
                }
            }
            if head_b < queue_b.len() {
                let u = queue_b[head_b];
                head_b += 1;
                for &v in &self.adj[u] {
                    if skip(u, v) {
                        continue;
                    }
                    if v == ia || seen_a.contains(&v) {
                        return Cut::Redundant;
                    }
                    if seen_b.insert(v) {
                        queue_b.push(v);
                    }
                }
            }
        }
        let sorted = |set: HashSet<usize>| {
            let mut ids: Vec<PartInstanceId> = set.into_iter().map(|i| self.ids[i]).collect();
            ids.sort_unstable();
            ids
        };
        Cut::Bridge { a: sorted(seen_a), b: sorted(seen_b) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn graph(n: u64, joins: &[(u64, u64)]) -> Graph {
        let mut g = Graph::default();
        for i in 0..n {
            g.index.insert(PartInstanceId(i), g.ids.len());
            g.ids.push(PartInstanceId(i));
        }
        g.adj = vec![Vec::new(); n as usize];
        for &(a, b) in joins {
            g.adj[a as usize].push(b as usize);
            g.adj[b as usize].push(a as usize);
            let key = (PartInstanceId(a.min(b)), PartInstanceId(a.max(b)));
            g.edges.insert(key, Edge { parts: key, mates: Vec::new(), via: Vec::new() });
        }
        g
    }

    #[test]
    fn a_join_that_is_the_only_way_cuts_the_model_in_two() {
        // 0-1-2-3, a chain.
        let g = graph(4, &[(0, 1), (1, 2), (2, 3)]);
        let Cut::Bridge { a, b } = g.cut(PartInstanceId(1), PartInstanceId(2)) else { panic!("a bridge") };
        assert_eq!(a, vec![PartInstanceId(0), PartInstanceId(1)]);
        assert_eq!(b, vec![PartInstanceId(2), PartInstanceId(3)]);
    }

    #[test]
    fn a_join_in_a_loop_is_not_the_only_way() {
        let g = graph(4, &[(0, 1), (1, 2), (2, 0), (2, 3)]);
        assert_eq!(g.cut(PartInstanceId(0), PartInstanceId(1)), Cut::Redundant);
        assert!(matches!(g.cut(PartInstanceId(2), PartInstanceId(3)), Cut::Bridge { .. }));
    }

    #[test]
    fn a_plain_pin_and_a_turntable_hold_nothing_against_a_swing() {
        assert_eq!(holds_nmm(ConnectorKind::Pin, false), 0.0);
        assert_eq!(holds_nmm(ConnectorKind::TurntableTop, false), 0.0);
        assert!(holds_nmm(ConnectorKind::Pin, true) > holds_nmm(ConnectorKind::Stud, false));
    }
}
