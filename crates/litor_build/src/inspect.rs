//! Connections and collisions, kept up to date edit by edit.
//!
//! [`crate::Workspace::relations`] and [`crate::Workspace::collisions`] work
//! the whole model out from scratch, and the editor used to ask for both after
//! every edit: 44 ms on the 2,646-part sample and 194 ms at ten thousand
//! parts, to learn that moving one brick changed one brick's connections.
//!
//! An [`Inspector`] keeps the answer and redoes only what an edit can have
//! changed. It is handed the model as it now stands, finds which parts moved,
//! appeared, changed or went away since it last looked, and then:
//!
//! * **candidates** — two connectors close enough to be one join — are
//!   dropped and found again only where one of their two parts changed. A
//!   candidate depends on nothing but its two parts.
//! * **verdicts** are not that local. Each connector goes to the best
//!   candidate that wants it ([`connect::assign`]), so a stud that moves away
//!   from a tube can hand that tube to another stud, which frees *its* old
//!   tube, and so on. But that chain only ever runs through candidates that
//!   share a connector, so the candidates are handed out again within the
//!   groups an edit touched — in the same order the full pass uses — and
//!   every other group keeps the answer it had.
//! * **overlaps** between boxes are worked out again for the changed parts,
//!   and the bodies of a pair are compared once, when the pair is first
//!   asked about, and kept until one of the two moves.
//!
//! The answer is the full recompute's, exactly: the same candidates,
//! decided by the same functions in the same order. The tests here hold it to
//! that after random edits.
//!
//! It keeps its own connector and box indexes rather than borrowing the
//! workspace's, and finds what changed by comparison rather than by being
//! told. That is what lets it travel to a worker thread with a copy of the
//! model (the app's `background.rs`) and back, and it costs a pass over the
//! model's placements — well under a millisecond at ten thousand parts.

use std::collections::{BTreeMap, HashMap, HashSet};

use glam::IVec3;
use litor_model::{Model, PartId, PartInstance, PartInstanceId, Placement, StepId};
use litor_parts::Catalog;
use litor_snap::Index;

use crate::connect::{self, Candidate, Mate, Relation, RelationState, Rod, Verdict};
use crate::occupancy::Occupancy;
use crate::{Collision, surface};

type Pair = (PartInstanceId, PartInstanceId);

fn pair(a: PartInstanceId, b: PartInstanceId) -> Pair {
    if a < b { (a, b) } else { (b, a) }
}

/// One candidate, and what it was before connectors were handed out.
#[derive(Debug, Clone, Copy)]
struct Slot {
    candidate: Candidate,
    /// [`Verdict::Confirmed`] when it passed every check of its own;
    /// whether it then got its connectors is `candidate.mate.verdict`.
    passed: bool,
}

/// Two parts whose boxes overlap.
#[derive(Debug, Clone, Copy)]
struct Overlap {
    depth: f32,
    /// Whether the bodies meet, once somebody has asked.
    bodies: Option<bool>,
}

/// A connector as one end of a candidate: the male's key, or the receiver.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Node {
    Male(u32),
    Female(u32),
}

/// See the module documentation.
#[derive(Debug, Default)]
pub struct Inspector {
    /// The catalog it was built with, by address: a different catalog can
    /// mean different shapes for the same ids, so it starts again.
    catalog: Option<usize>,
    /// Every part as last seen: what it is and where.
    seen: HashMap<PartInstanceId, (PartId, Placement)>,
    sockets: Index,
    /// Connectors dropped from `sockets` since it was built. The index keeps
    /// their slots, so a long session is rebuilt once they outnumber the
    /// live ones.
    dead: usize,
    live: usize,
    occ: Occupancy,

    slots: Vec<Option<Slot>>,
    free: Vec<usize>,
    /// Slots by either of their parts.
    of_part: HashMap<PartInstanceId, Vec<usize>>,
    /// Slots that passed, by the connectors they want.
    of_node: HashMap<Node, Vec<usize>>,
    rods: HashMap<PartInstanceId, Vec<Rod>>,
    /// Which rods reach into each stud-sized cell, for finding the rods a
    /// changed part's holes lie on.
    rod_cells: HashMap<IVec3, Vec<(PartInstanceId, usize)>>,
    relations: BTreeMap<Pair, Relation>,

    overlaps: BTreeMap<Pair, Overlap>,
    overlaps_of: HashMap<PartInstanceId, Vec<PartInstanceId>>,
    shapes: Shapes,
    /// The flexible parts of the model last updated with: a hose's segments
    /// running into each other, or its end into what it is plugged into, is
    /// what a hose is, not a collision.
    flex: litor_model::FlexIndex,
}

/// What [`Inspector::update`] did, for the benchmarks and the tests.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Update {
    /// Parts that changed since the last update.
    pub changed: usize,
    /// Whether it started again from nothing.
    pub rebuilt: bool,
    /// Candidates whose connectors were handed out again.
    pub reassigned: usize,
}

impl Inspector {
    pub fn new() -> Self {
        Self::default()
    }

    /// Lock a shared one, starting it again if a thread panicked holding it:
    /// a half-finished update is not something to build on.
    pub fn lock(shared: &std::sync::Mutex<Self>) -> std::sync::MutexGuard<'_, Self> {
        match shared.lock() {
            Ok(guard) => guard,
            Err(poisoned) => {
                let mut guard = poisoned.into_inner();
                *guard = Self::new();
                guard
            }
        }
    }

    /// Catch up with `model`.
    pub fn update(&mut self, catalog: &Catalog, model: &Model) -> Update {
        let key = catalog as *const Catalog as usize;
        if self.catalog != Some(key) {
            *self = Self { catalog: Some(key), ..Self::new() };
        }
        self.flex = model.flex_index();

        let mut changed: Vec<PartInstanceId> = Vec::new();
        let mut kept = 0usize;
        for inst in model.iter() {
            match self.seen.get(&inst.id) {
                Some((part, placement)) if *part == inst.part && *placement == inst.placement => kept += 1,
                Some(_) => {
                    kept += 1;
                    changed.push(inst.id);
                }
                None => changed.push(inst.id),
            }
        }
        if kept < self.seen.len() {
            let present: HashSet<PartInstanceId> = model.iter().map(|i| i.id).collect();
            changed.extend(self.seen.keys().filter(|id| !present.contains(id)).copied());
        }
        if changed.is_empty() {
            return Update::default();
        }

        // Past a quarter of the model, the bookkeeping of taking it apart
        // costs more than building it again — and so does an index that is
        // mostly the ghosts of parts that moved.
        let rebuild = self.seen.is_empty() || changed.len() * 4 > model.len() || self.dead > self.live.max(4096);
        let n = changed.len();
        let reassigned = if rebuild {
            let shapes = std::mem::take(&mut self.shapes);
            *self = Self { catalog: Some(key), shapes, ..Self::new() };
            self.rebuild(catalog, model)
        } else {
            self.apply(catalog, model, &changed)
        };
        Update { changed: n, rebuilt: rebuild, reassigned }
    }

    /// Every pair of parts with connectors between them. The same as
    /// [`crate::Workspace::relations`] for the model last updated with.
    pub fn relations(&self) -> Vec<Relation> {
        self.relations.values().cloned().collect()
    }

    /// Whether two parts are held together by a connection that passed.
    pub fn connected(&self, a: PartInstanceId, b: PartInstanceId) -> bool {
        self.relations.get(&pair(a, b)).is_some_and(|r| r.state == RelationState::Confirmed)
    }

    /// Every pair of parts that run into each other. The same as
    /// [`crate::Workspace::collisions`] for the model last updated with.
    pub fn collisions(&mut self, catalog: &Catalog, exempt: &HashSet<Pair>) -> Vec<Collision> {
        let mut out = Vec::new();
        let keys: Vec<Pair> = self
            .overlaps
            .keys()
            .filter(|(a, b)| !exempt.contains(&(*a, *b)) && !self.connected(*a, *b) && !self.flex.exempts(*a, *b))
            .copied()
            .collect();
        for (a, b) in keys {
            let known = self.overlaps[&(a, b)];
            let meet = match known.bodies {
                Some(meet) => meet,
                None => {
                    let (Some(ia), Some(ib)) = (self.instance(a), self.instance(b)) else { continue };
                    let sa = shape(&mut self.shapes, catalog, ia.part);
                    let sb = shape(&mut self.shapes, catalog, ib.part);
                    let meet = bodies_meet(&sa, &ia, &sb, &ib);
                    if let Some(o) = self.overlaps.get_mut(&(a, b)) {
                        o.bodies = Some(meet);
                    }
                    meet
                }
            };
            if meet {
                out.push(collision((a, b), known.depth));
            }
        }
        out
    }

    /// A part as last seen, rebuilt from what was kept of it.
    fn instance(&self, id: PartInstanceId) -> Option<PartInstance> {
        let (part, placement) = self.seen.get(&id)?;
        let mut inst = PartInstance::on_grid(id, *part, 0, litor_model::Pos::new(0, 0, 0), litor_model::Orientation::IDENTITY, StepId::FIRST);
        inst.placement = *placement;
        Some(inst)
    }

    fn rebuild(&mut self, catalog: &Catalog, model: &Model) -> usize {
        for inst in model.iter() {
            self.add_part(catalog, inst);
        }
        for inst in model.iter() {
            self.find_rods(inst.id);
        }
        let mut added = Vec::new();
        for inst in model.iter() {
            self.candidates_as_male(inst.id, &mut added);
        }
        for c in added {
            self.insert_slot(c);
        }
        let all: Vec<usize> = (0..self.slots.len()).collect();
        let reassigned = self.reassign(all);
        let pairs: HashSet<Pair> = self.slots.iter().flatten().map(|s| pair(s.candidate.mate.male.0, s.candidate.mate.female.0)).collect();
        self.retally(pairs);
        for (a, b, depth) in self.occ.overlapping_pairs() {
            self.insert_overlap((a, b), depth);
        }
        reassigned
    }

    fn apply(&mut self, catalog: &Catalog, model: &Model, changed: &[PartInstanceId]) -> usize {
        let changed_set: HashSet<PartInstanceId> = changed.iter().copied().collect();
        let mut touched: HashSet<Node> = HashSet::new();
        let mut pairs: HashSet<Pair> = HashSet::new();

        // Out with the old: every part that changed, everything it was in.
        for id in changed {
            if let Some(old) = self.instance(*id) {
                self.occ.remove(&old, catalog.size(old.part).extent());
            }
            let gone = self.sockets.of_owner(*id).count();
            self.sockets.remove_owner(*id);
            self.dead += gone;
            self.live = self.live.saturating_sub(gone);
            self.seen.remove(id);
            for slot in self.of_part.remove(id).unwrap_or_default() {
                if let Some(s) = self.remove_slot(slot) {
                    pairs.insert(pair(s.candidate.mate.male.0, s.candidate.mate.female.0));
                    if s.passed {
                        touched.insert(Node::Male(s.candidate.male));
                        touched.insert(Node::Female(s.candidate.female));
                    }
                }
            }
            self.drop_rods(*id);
            for other in self.overlaps_of.remove(id).unwrap_or_default() {
                self.overlaps.remove(&pair(*id, other));
                if let Some(list) = self.overlaps_of.get_mut(&other) {
                    list.retain(|x| x != id);
                }
            }
        }

        // In with the new, all of it before any candidate is looked for, so
        // two changed parts find each other.
        let present: Vec<&PartInstance> = model.iter().filter(|i| changed_set.contains(&i.id)).collect();
        for inst in &present {
            self.add_part(catalog, inst);
        }
        for inst in &present {
            self.find_rods(inst.id);
        }
        let mut added = Vec::new();
        for inst in &present {
            self.candidates_as_male(inst.id, &mut added);
            self.candidates_as_female(inst.id, &changed_set, &mut added);
        }
        for c in added {
            let passed = c.mate.verdict == Verdict::Confirmed;
            pairs.insert(pair(c.mate.male.0, c.mate.female.0));
            if passed {
                touched.insert(Node::Male(c.male));
                touched.insert(Node::Female(c.female));
            }
            self.insert_slot(c);
        }

        // Hand the connectors out again in every group an edit reached.
        let group = self.group_of(touched);
        for slot in &group {
            if let Some(s) = &self.slots[*slot] {
                pairs.insert(pair(s.candidate.mate.male.0, s.candidate.mate.female.0));
            }
        }
        let reassigned = self.reassign(group);
        self.retally(pairs);

        for inst in &present {
            for (other, depth) in self.occ.overlapping(inst, catalog.size(inst.part).extent()) {
                self.insert_overlap(pair(inst.id, other), depth);
            }
        }
        reassigned
    }

    fn add_part(&mut self, catalog: &Catalog, inst: &PartInstance) {
        self.occ.insert(inst, catalog.size(inst.part).extent());
        let before = self.sockets.of_owner(inst.id).count();
        connect::insert(&mut self.sockets, inst, catalog);
        self.live += self.sockets.of_owner(inst.id).count() - before;
        self.seen.insert(inst.id, (inst.part, inst.placement));
    }

    fn find_rods(&mut self, id: PartInstanceId) {
        let rods = connect::rods(self.sockets.of_owner(id));
        for (i, rod) in rods.iter().enumerate() {
            for cell in rod_cells(rod) {
                self.rod_cells.entry(cell).or_default().push((id, i));
            }
        }
        if !rods.is_empty() {
            self.rods.insert(id, rods);
        }
    }

    fn drop_rods(&mut self, id: PartInstanceId) {
        let Some(rods) = self.rods.remove(&id) else { return };
        for rod in &rods {
            for cell in rod_cells(rod) {
                if let Some(list) = self.rod_cells.get_mut(&cell) {
                    list.retain(|(owner, _)| *owner != id);
                    if list.is_empty() {
                        self.rod_cells.remove(&cell);
                    }
                }
            }
        }
    }

    /// Candidates whose male half is one of `id`'s connectors: what the full
    /// pass finds for this part.
    fn candidates_as_male(&self, id: PartInstanceId, out: &mut Vec<Candidate>) {
        for (sid, socket) in self.sockets.of_owner(id) {
            if !connect::is_point(socket.kind) {
                continue;
            }
            for (other_id, other) in self.sockets.near(socket.pos, connect::TOLERANCE_LDU) {
                if let Some(mate) = connect::point_mate(socket, other) {
                    out.push(Candidate { male: sid, female: other_id, mate });
                }
            }
        }
        for rod in self.rods.get(&id).into_iter().flatten() {
            for (other_id, other) in rod.near(&self.sockets) {
                if let Some(mate) = rod.mate(other) {
                    out.push(Candidate { male: rod.first, female: other_id, mate });
                }
            }
        }
    }

    /// Candidates whose receiving half is one of `id`'s connectors and whose
    /// male half belongs to a part that did not change — those that did
    /// found theirs in [`Inspector::candidates_as_male`].
    fn candidates_as_female(&self, id: PartInstanceId, changed: &HashSet<PartInstanceId>, out: &mut Vec<Candidate>) {
        for (oid, other) in self.sockets.of_owner(id) {
            // A stud reaches a connector exactly when the connector reaches
            // it: distance does not care which end it is measured from.
            for (sid, stud) in self.sockets.near(other.pos, connect::TOLERANCE_LDU) {
                if !connect::is_point(stud.kind) || changed.contains(&stud.owner) {
                    continue;
                }
                if let Some(mate) = connect::point_mate(stud, other) {
                    out.push(Candidate { male: sid, female: oid, mate });
                }
            }
            let mut asked: HashSet<(PartInstanceId, usize)> = HashSet::new();
            for &(owner, i) in self.rod_cells.get(&cell_of(other.pos)).into_iter().flatten() {
                if changed.contains(&owner) || !asked.insert((owner, i)) {
                    continue;
                }
                let rod = &self.rods[&owner][i];
                if let Some(mate) = rod.mate(other) {
                    out.push(Candidate { male: rod.first, female: oid, mate });
                }
            }
        }
    }

    fn insert_slot(&mut self, candidate: Candidate) {
        let passed = candidate.mate.verdict == Verdict::Confirmed;
        let slot = Slot { candidate, passed };
        let at = match self.free.pop() {
            Some(at) => {
                self.slots[at] = Some(slot);
                at
            }
            None => {
                self.slots.push(Some(slot));
                self.slots.len() - 1
            }
        };
        let (male, female) = (candidate.mate.male.0, candidate.mate.female.0);
        self.of_part.entry(male).or_default().push(at);
        self.of_part.entry(female).or_default().push(at);
        if passed {
            self.of_node.entry(Node::Male(candidate.male)).or_default().push(at);
            self.of_node.entry(Node::Female(candidate.female)).or_default().push(at);
        }
    }

    fn remove_slot(&mut self, at: usize) -> Option<Slot> {
        let slot = self.slots.get_mut(at)?.take()?;
        self.free.push(at);
        let (male, female) = (slot.candidate.mate.male.0, slot.candidate.mate.female.0);
        for owner in [male, female] {
            if let Some(list) = self.of_part.get_mut(&owner) {
                list.retain(|s| *s != at);
            }
        }
        if slot.passed {
            for node in [Node::Male(slot.candidate.male), Node::Female(slot.candidate.female)] {
                if let Some(list) = self.of_node.get_mut(&node) {
                    list.retain(|s| *s != at);
                    if list.is_empty() {
                        self.of_node.remove(&node);
                    }
                }
            }
        }
        Some(slot)
    }

    /// Every passing candidate that shares a connector, however indirectly,
    /// with one of `from`.
    fn group_of(&self, from: HashSet<Node>) -> Vec<usize> {
        let mut seen_nodes = from;
        let mut queue: Vec<Node> = seen_nodes.iter().copied().collect();
        let mut slots: HashSet<usize> = HashSet::new();
        while let Some(node) = queue.pop() {
            for &at in self.of_node.get(&node).into_iter().flatten() {
                if !slots.insert(at) {
                    continue;
                }
                let Some(s) = &self.slots[at] else { continue };
                for next in [Node::Male(s.candidate.male), Node::Female(s.candidate.female)] {
                    if seen_nodes.insert(next) {
                        queue.push(next);
                    }
                }
            }
        }
        slots.into_iter().collect()
    }

    /// Hand out the connectors among these slots again, as the full pass
    /// would. Returns how many passing candidates that was.
    fn reassign(&mut self, slots: Vec<usize>) -> usize {
        let mut ranked: Vec<(usize, Candidate)> = slots
            .into_iter()
            .filter_map(|at| {
                let s = self.slots[at].as_ref()?;
                let mut c = s.candidate;
                if s.passed {
                    c.mate.verdict = Verdict::Confirmed;
                }
                Some((at, c))
            })
            .collect();
        ranked.sort_by(|a, b| connect::rank(&a.1, &b.1));
        let mut candidates: Vec<Candidate> = ranked.iter().map(|(_, c)| *c).collect();
        let capacity: HashMap<u32, usize> = candidates
            .iter()
            .filter_map(|c| {
                let rod = self.rods.get(&c.mate.male.0)?.iter().find(|r| r.first == c.male)?;
                Some((c.male, rod.capacity()))
            })
            .collect();
        connect::assign(&mut candidates, |male| capacity.get(&male).copied().unwrap_or(1));
        for ((at, _), c) in ranked.iter().zip(&candidates) {
            if let Some(s) = self.slots[*at].as_mut() {
                s.candidate.mate.verdict = c.mate.verdict;
            }
        }
        candidates.iter().filter(|c| c.mate.verdict != Verdict::Misaligned).count()
    }

    /// Add up the candidates of each pair again, by the same function the
    /// full pass uses.
    fn retally(&mut self, pairs: HashSet<Pair>) {
        for (a, b) in pairs {
            let mates: Vec<Mate> = self
                .of_part
                .get(&a)
                .into_iter()
                .flatten()
                .filter_map(|at| self.slots[*at].as_ref())
                .map(|s| s.candidate.mate)
                .filter(|m| pair(m.male.0, m.female.0) == (a, b))
                .collect();
            match connect::relations(&mates).pop() {
                Some(relation) => {
                    self.relations.insert((a, b), relation);
                }
                None => {
                    self.relations.remove(&(a, b));
                }
            }
        }
    }

    fn insert_overlap(&mut self, key: Pair, depth: f32) {
        if self.overlaps.insert(key, Overlap { depth, bodies: None }).is_none() {
            self.overlaps_of.entry(key.0).or_default().push(key.1);
            self.overlaps_of.entry(key.1).or_default().push(key.0);
        }
    }
}

/// The stud-sized cell a point is in, as the connector index has them.
fn cell_of(pos: glam::Vec3) -> IVec3 {
    (pos / litor_snap::CELL_LDU).floor().as_ivec3()
}

/// Every cell a hole on a rod's line could be in.
fn rod_cells(rod: &Rod) -> Vec<IVec3> {
    let (a, b, line) = rod.span();
    // A little more than the line, for the same rounding `Rod::near` allows.
    let reach = glam::Vec3::splat(line + 1.0);
    let (lo, hi) = (cell_of(a.min(b) - reach), cell_of(a.max(b) + reach));
    let mut out = Vec::new();
    for x in lo.x..=hi.x {
        for y in lo.y..=hi.y {
            for z in lo.z..=hi.z {
                out.push(IVec3::new(x, y, z));
            }
        }
    }
    out
}

/// A part's body as its faces, worked out once per part. See [`surface`].
pub type Shapes = HashMap<PartId, std::sync::Arc<surface::Surface>>;

/// A part's body, from the cache or worked out now.
pub(crate) fn shape(shapes: &mut Shapes, catalog: &Catalog, part: PartId) -> std::sync::Arc<surface::Surface> {
    shapes
        .entry(part)
        .or_insert_with(|| {
            // The body only: studs go into the next part's tubes and an
            // underside's tubes surround the studs below, and neither is a
            // collision.
            let mesh = catalog.mesh(part);
            let body = (mesh.lod_indices[mesh.lod_indices.len() - 1] as usize).min(mesh.indices.len());
            let at = |i: u32| glam::Vec3::from(mesh.vertices[i as usize].position);
            let faces = mesh.indices[..body - body % 3].chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])]);
            std::sync::Arc::new(surface::Surface::new(faces))
        })
        .clone()
}

/// A part's whole mesh — studs, tubes and the rings of its holes too — from
/// the cache or worked out now. What a part not joined to another runs
/// into: a stud or a hole's ring of a part it is not joined to is as much
/// in its way as any wall.
pub(crate) fn whole_shape(shapes: &mut Shapes, catalog: &Catalog, part: PartId) -> std::sync::Arc<surface::Surface> {
    shapes
        .entry(part)
        .or_insert_with(|| {
            let mesh = catalog.mesh(part);
            let at = |i: u32| glam::Vec3::from(mesh.vertices[i as usize].position);
            std::sync::Arc::new(surface::Surface::new(mesh.indices.chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])])))
        })
        .clone()
}

fn placed(inst: &PartInstance) -> glam::Mat4 {
    glam::Mat4::from_cols_array(&inst.transform().to_mat4())
}

/// Whether two parts' bodies, where they stand, run into each other: their
/// faces through each other, or lying on each other with material behind
/// both. See [`surface`].
pub(crate) fn bodies_meet(sa: &surface::Surface, ia: &PartInstance, sb: &surface::Surface, ib: &PartInstance) -> bool {
    surface::collide(sa, placed(ia), sb, placed(ib), surface::Tolerance::PARTS)
}

/// Which of `ids` touch some other part of `model` within
/// [`crate::occupancy::NEAR_TOUCH`]. See [`surface::touches`].
///
/// All of each part, studs and tubes too, unlike the collision check: a stud
/// in somebody's hole is exactly the kind of contact this is for.
///
/// For the few parts nothing is joined to, not the whole model: every part's
/// box is worked out once, and only the parts near one of these are looked
/// at face by face.
///
/// `whole` keeps each part's faces between calls; it belongs to `catalog`.
pub fn touching(catalog: &Catalog, model: &litor_model::Model, ids: &[PartInstanceId], whole: &mut Shapes) -> HashSet<PartInstanceId> {
    let mut out = HashSet::new();
    if ids.is_empty() {
        return out;
    }
    let grow = crate::occupancy::NEAR_TOUCH;
    let boxes: Vec<(&PartInstance, glam::Vec3, glam::Vec3)> = model
        .iter()
        .map(|inst| {
            let (lo, hi) = catalog.mesh(inst.part).bounds();
            let m = placed(inst);
            let (mut a, mut b) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
            for k in 0..8 {
                let c = glam::Vec3::new(
                    if k & 1 == 0 { lo[0] } else { hi[0] },
                    if k & 2 == 0 { lo[1] } else { hi[1] },
                    if k & 4 == 0 { lo[2] } else { hi[2] },
                );
                let p = m.transform_point3(c);
                a = a.min(p);
                b = b.max(p);
            }
            (inst, a, b)
        })
        .collect();
    let mut whole = |part: PartId| {
        whole
            .entry(part)
            .or_insert_with(|| {
                let mesh = catalog.mesh(part);
                let at = |i: u32| glam::Vec3::from(mesh.vertices[i as usize].position);
                std::sync::Arc::new(surface::Surface::new(mesh.indices.chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])])))
            })
            .clone()
    };
    for id in ids {
        let Some(&(ia, alo, ahi)) = boxes.iter().find(|(i, ..)| i.id == *id) else { continue };
        let sa = whole(ia.part);
        let near = boxes.iter().filter(|(ib, blo, bhi)| {
            ib.id != *id && alo.cmple(*bhi + grow).all() && blo.cmple(ahi + grow).all()
        });
        for (ib, ..) in near {
            let sb = whole(ib.part);
            if surface::touches(&sa, placed(ia), &sb, placed(ib), grow) {
                out.insert(*id);
                break;
            }
        }
    }
    out
}

/// Where two parts' bodies run into each other, up to `limit` places — the
/// faces behind a [`Collision`], for a probe or an explanation. With
/// `surface::Tolerance::PARTS` these are what the collision check sees; a
/// smaller `press` shows the fits it lets through as well.
pub fn meetings(catalog: &Catalog, ia: &PartInstance, ib: &PartInstance, tolerance: surface::Tolerance, limit: usize) -> Vec<surface::Meeting> {
    let mut shapes = Shapes::new();
    let (sa, sb) = (shape(&mut shapes, catalog, ia.part), shape(&mut shapes, catalog, ib.part));
    surface::meetings(&sa, placed(ia), &sb, placed(ib), tolerance, limit)
}

pub(crate) fn collision(parts: Pair, depth: f32) -> Collision {
    Collision { parts, depth, reason: format!("bodies intersect; boxes overlap by up to {depth:.1} LDU") }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Workspace;
    use litor_model::{Orientation, Pos, Rotation};

    /// A small deterministic source of edits.
    struct Dice(u64);
    impl Dice {
        fn roll(&mut self, below: usize) -> usize {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            (self.0 % below.max(1) as u64) as usize
        }
    }

    /// One edit of the kind a builder makes: a part or a few moved a stud or
    /// a plate, turned, added on top of something, deleted, or undone.
    fn edit(w: &mut Workspace, catalog: &Catalog, dice: &mut Dice, brick: PartId) {
        let ids: Vec<PartInstanceId> = w.model().iter().map(|i| i.id).collect();
        let id = ids[dice.roll(ids.len())];
        let nudge = [Pos::new(20, 0, 0), Pos::new(0, 8, 0), Pos::new(0, 0, -20), Pos::new(-1, 0, 0)];
        let _ = match dice.roll(6) {
            0 => w.move_part(catalog, id, nudge[dice.roll(nudge.len())]),
            1 => w.turn_part(catalog, id, Orientation::from_yaw(Rotation::Deg90)),
            2 => {
                let at = w.model().get(id).map(|i| i.transform().translation()).unwrap_or_default();
                let step = w.model().first_step();
                let pos = Pos::new((at.x / 20.0).round() as i32 * 20, at.y.round() as i32 + 24, (at.z / 20.0).round() as i32 * 20);
                w.add_part(catalog, brick, 4, pos, Orientation::IDENTITY, step).map(|_| ())
            }
            3 => w.remove_part(catalog, id),
            4 => {
                // A handful at once: what a selection dragged is.
                let at = dice.roll(ids.len());
                let moves: Vec<_> = ids[at..(at + 5).min(ids.len())]
                    .iter()
                    .filter_map(|id| {
                        let inst = w.model().get(*id)?;
                        let to = match inst.placement {
                            Placement::Grid { pos, orient } => Placement::Grid { pos: pos + Pos::new(0, 0, 20), orient },
                            Placement::Free(t) => Placement::Free(t.translated(glam::Vec3::new(0.0, 0.0, 20.0))),
                        };
                        Some((*id, to))
                    })
                    .collect();
                w.transform_many(catalog, &moves)
            }
            _ => {
                w.undo(catalog);
                Ok(())
            }
        };
    }

    /// Edit at random, and after every edit compare the inspector with the
    /// whole model worked out from scratch — in a workspace freshly loaded
    /// with the model, so not even the connector index is shared.
    fn holds_after_edits(mut w: Workspace, catalog: &Catalog, rounds: usize, seed: u64) {
        w.set_allow_overlap(true);
        let brick = catalog.find("3001").unwrap_or(PartId(0));
        let exempt = HashSet::new();
        let mut inspector = Inspector::new();
        let mut dice = Dice(seed);
        let mut incremental = 0;
        for round in 0..rounds {
            if round > 0 {
                // Sometimes two edits land before the next look, as when the
                // check runs on a worker and the builder keeps going.
                for _ in 0..1 + dice.roll(2) {
                    edit(&mut w, catalog, &mut dice, brick);
                }
            }
            let done = inspector.update(catalog, w.model());
            incremental += usize::from(!done.rebuilt && done.changed > 0);
            let mut fresh = Workspace::new();
            fresh.load_model(catalog, w.model().clone());
            assert_eq!(inspector.relations(), fresh.relations(), "relations after round {round}");
            assert_eq!(
                inspector.collisions(catalog, &exempt),
                fresh.collisions(catalog, &exempt),
                "collisions after round {round}"
            );
            // And the workspace that was edited, whose index has been taken
            // apart and put back together all along.
            assert_eq!(inspector.relations(), w.relations(), "the edited workspace, round {round}");
        }
        assert!(incremental * 2 > rounds, "only {incremental} of {rounds} updates were incremental");
    }

    #[test]
    fn edits_on_a_wall_agree_with_the_full_recompute() {
        // The procedural catalog, so this runs without a library — and its
        // parts carry no connectors, so what it holds to account is the
        // overlaps. The connections are the sample's test below, which fails
        // if the receiving half of a candidate is not looked for again.
        let catalog = Catalog::new();
        let brick = catalog.find("3001").unwrap_or(PartId(0));
        let mut w = Workspace::new();
        let step = w.model().first_step();
        for level in 0..6 {
            for column in 0..8 {
                let x = column * 4 + if level % 2 == 0 { 0 } else { 2 };
                let _ = w.add_part(&catalog, brick, 4, Pos::from_cells(x, level * 3, 0), Orientation::IDENTITY, step);
            }
        }
        holds_after_edits(w, &catalog, 60, 0x9e37_79b9_7f4a_7c15);
    }

    #[test]
    fn edits_on_the_sample_agree_with_the_full_recompute() {
        let shared = Catalog::shared();
        if !shared.has_ldraw() {
            litor_parts::skip::no_library();
            return;
        }
        let sample = crate::demo::sample(shared);
        let catalog = sample.catalog.as_ref().unwrap_or(shared);
        holds_after_edits(sample.workspace, catalog, 16, 0x2545_f491_4f6c_dd1d);
    }

    #[test]
    fn the_rod_query_misses_nothing_the_full_scan_finds() {
        // `Rod::near` asks the index for a sphere around the rod rather than
        // testing every connector in the model; on the sample, with its pins
        // and axles, that must find every candidate the scan does.
        let shared = Catalog::shared();
        if !shared.has_ldraw() {
            litor_parts::skip::no_library();
            return;
        }
        let sample = crate::demo::sample(shared);
        let index = sample.workspace.sockets();
        let (mut near, mut scan) = (Vec::new(), Vec::new());
        for rod in connect::rods(index.iter()) {
            near.extend(rod.near(index).into_iter().filter_map(|(id, s)| rod.mate(s).map(|_| (rod.first, id))));
            scan.extend(index.iter().filter_map(|(id, s)| rod.mate(s).map(|_| (rod.first, id))));
        }
        near.sort_unstable();
        scan.sort_unstable();
        assert!(scan.len() > 50, "the sample has pins and axles in holes ({})", scan.len());
        assert_eq!(near, scan);
    }

    #[test]
    fn nothing_changed_is_nothing_done() {
        let catalog = Catalog::new();
        let w = crate::demo::tower(&catalog);
        let mut inspector = Inspector::new();
        assert!(inspector.update(&catalog, w.model()).rebuilt);
        assert_eq!(inspector.update(&catalog, w.model()), Update::default());
    }

    #[test]
    fn a_different_catalog_starts_again() {
        let (a, b) = (Catalog::new(), Catalog::new());
        let w = crate::demo::tower(&a);
        let mut inspector = Inspector::new();
        inspector.update(&a, w.model());
        assert!(inspector.update(&b, w.model()).rebuilt);
    }
}
