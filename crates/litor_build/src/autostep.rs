//! Steps worked out from the model: "Generate steps…".
//!
//! A builder who made a model without thinking about build order has one
//! step with everything in it, and cutting it up by hand is hours. This
//! cuts it the way printed instructions do, from what the model already
//! knows about itself:
//!
//! * **Every part a step adds is held by something already there** — a part
//!   built in an earlier step, or the floor. "Held" is the rig's word for it
//!   ([`crate::rig::Rig::links`]): studs and axles, pins, clips, balls, and
//!   the contact the rig fell back on where no connector says anything. A
//!   part that two parts of the same step hold between them is fine as long
//!   as the chain reaches something built; a step is never a part floating
//!   above the model waiting for the next one.
//! * **Bottom up, a layer at a time**, or **along the connections** from
//!   where the build stands on the floor. Either way the parts that sit
//!   together go together: a step keeps adding to what it has started
//!   before it jumps across the model.
//! * **No more than so many parts a step**, with a layer too big for one
//!   step shared evenly (eleven plates are six and five, not ten and one).
//! * **A submodel is a sub-assembly**: built in hand from its own lowest
//!   layer, in steps of its own, just before the step that puts it on —
//!   the shape `instructions::subbuild` reads as a framed sub-build. Copies
//!   of one assembly that come out alike share their steps, so a wing built
//!   twice prints once with "×2".
//! * **What moves as one, goes on as one**: a small rigid piece of the rig
//!   (a hinge half and what is fixed to it) is not split across steps, and
//!   a hose ([`litor_model::flexible`]) goes on whole, one part toward the
//!   limit however many segments it is cut into.
//!
//! The answer is a [`Plan`] — the whole build as it would stand, kept steps
//! and new ones — which the caller can show before anything changes, and
//! [`Workspace::apply_steps`] makes it one edit, so one undo puts the old
//! steps back. Nothing here is random and nothing iterates a hash map into
//! the answer: the same model gives the same steps.

use std::collections::{BTreeMap, HashMap, HashSet};

use litor_model::{Aabb, LDU_PER_PLATE, Model, PartInstanceId, Step, StepId, SubmodelId};

use crate::Workspace;
use crate::analyze::PartMetrics;
use crate::edit::Edit;

/// How many parts a step adds, unless the builder says otherwise.
///
/// Six, from the shipped sample. The set designers' own 761 steps there add
/// a median of 2 parts, and nine in ten add 5 or fewer: printed steps are
/// small. Bottom up at most six a step, the sample comes out in 506 steps,
/// three in four of them adding 4 to 6; at eight it is 423, a third
/// of them at the full eight, already more than nearly any of the
/// designers'; at four, 666, most of them four. A finished sub-assembly
/// counts as one.
pub const DEFAULT_MAX_PARTS: usize = 6;

/// The range the dialog offers.
pub const MAX_PARTS: std::ops::RangeInclusive<usize> = 1..=30;

/// How far above its lowest part a bottom-up step reaches, in plates: less
/// than a brick. A plate and the tile on it are one step; a wall's first
/// and second course are two.
const SPAN: i32 = 2;

/// A step this small is topped up from higher up rather than left alone.
const SMALL: usize = 2;

/// Which parts get new steps.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    /// The whole model.
    Model,
    /// One assembly and everything inside it, built as a sub-assembly.
    Submodel(SubmodelId),
    /// These parts, wherever they are.
    Parts(Vec<PartInstanceId>),
}

/// What order the parts go in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Order {
    /// The lowest layer first, a brick's height at a time.
    #[default]
    BottomUp,
    /// From where the model stands, along what joins what.
    Connections,
}

/// What happens to the steps the model has.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Keep {
    /// The parts in scope leave their steps for new ones; a step left with
    /// nothing goes.
    #[default]
    Replace,
    /// Only the parts in the last step get new steps, in its place. Every
    /// part is in some step, and the ones placed since the builder last
    /// made a step are waiting in the last one.
    LastStep,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Options {
    pub scope: Scope,
    pub order: Order,
    /// At most this many parts a step; a finished sub-assembly counts one.
    pub max_parts: usize,
    pub keep: Keep,
}

impl Default for Options {
    fn default() -> Self {
        Self { scope: Scope::Model, order: Order::default(), max_parts: DEFAULT_MAX_PARTS, keep: Keep::default() }
    }
}

/// What holds what, and what moves as one.
#[derive(Debug, Clone, Default)]
pub struct Graph {
    near: HashMap<PartInstanceId, Vec<PartInstanceId>>,
    rigid: Vec<Vec<PartInstanceId>>,
}

impl Graph {
    /// From pairs of parts that hold each other, and the pieces that move
    /// as one.
    pub fn new(pairs: impl IntoIterator<Item = (PartInstanceId, PartInstanceId)>, rigid: Vec<Vec<PartInstanceId>>) -> Self {
        let mut near: HashMap<PartInstanceId, Vec<PartInstanceId>> = HashMap::new();
        for (a, b) in pairs {
            if a != b {
                near.entry(a).or_default().push(b);
                near.entry(b).or_default().push(a);
            }
        }
        for list in near.values_mut() {
            list.sort_unstable();
            list.dedup();
        }
        Self { near, rigid }
    }

    /// Every relation the rig found between two parts — connectors, pins,
    /// joints, and the contact it fell back on — and its rigid pieces.
    pub fn of_rig(rig: &crate::rig::Rig) -> Self {
        Self::new(rig.links.iter().map(|l| l.parts), rig.segments.iter().map(|s| s.parts.clone()).collect())
    }

    pub fn neighbours(&self, id: PartInstanceId) -> &[PartInstanceId] {
        self.near.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// The pieces that move as one.
    pub fn rigid(&self) -> &[Vec<PartInstanceId>] {
        &self.rigid
    }

    /// Every pair of parts that hold each other, once, smaller id first,
    /// sorted: what two graphs are compared by.
    pub fn pairs(&self) -> Vec<(PartInstanceId, PartInstanceId)> {
        let mut out: Vec<(PartInstanceId, PartInstanceId)> =
            self.near.iter().flat_map(|(a, list)| list.iter().filter(move |b| a < *b).map(move |b| (*a, *b))).collect();
        out.sort_unstable();
        out
    }
}

/// One step of the build as a plan would leave it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Planned {
    /// A step the model has, kept; `None` for a new one.
    pub keep: Option<StepId>,
    /// What it adds, in the order they were chosen.
    pub parts: Vec<PartInstanceId>,
    /// The assembly a new step builds.
    pub assembly: Option<SubmodelId>,
}

/// The whole build, re-stepped. See the module notes.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Plan {
    /// Every step in build order, the kept ones and the new ones. Every
    /// part of the model is in exactly one.
    pub steps: Vec<Planned>,
    /// Steps the model has that the plan leaves with nothing, so drops.
    pub removed: Vec<StepId>,
    /// How many parts get a new step.
    pub moved: usize,
    /// How many new steps.
    pub generated: usize,
    /// Sub-assemblies built in hand, each its own run of steps.
    pub assemblies: usize,
    /// Parts nothing built before holds and that are not on a floor: the
    /// rig found nothing joining them, so each starts its own piece. Listed
    /// so the dialog can say so rather than pretend.
    pub loose: Vec<PartInstanceId>,
}

impl Plan {
    /// Nothing to do: no part in scope.
    pub fn is_empty(&self) -> bool {
        self.moved == 0
    }

    /// Where each part would be built: its step's place in the plan.
    pub fn order(&self) -> HashMap<PartInstanceId, usize> {
        self.steps.iter().enumerate().flat_map(|(i, s)| s.parts.iter().map(move |p| (*p, i))).collect()
    }

    /// The new steps' places in the plan.
    pub fn new_steps(&self) -> impl Iterator<Item = usize> + '_ {
        self.steps.iter().enumerate().filter(|(_, s)| s.keep.is_none()).map(|(i, _)| i)
    }

    /// Whether the plan still describes this model: the same parts, and
    /// every step it keeps or drops still there.
    pub fn fits(&self, model: &Model) -> bool {
        let parts: usize = self.steps.iter().map(|s| s.parts.len()).sum();
        parts == model.len()
            && self.steps.iter().all(|s| s.parts.iter().all(|p| model.get(*p).is_some()))
            && self.steps.iter().filter_map(|s| s.keep).chain(self.removed.iter().copied()).all(|s| model.step(s).is_some())
    }
}

/// Work out new steps. See the module notes.
pub fn plan(model: &Model, graph: &Graph, parts: &impl PartMetrics, options: &Options) -> Plan {
    let mut todo: HashSet<PartInstanceId> = match &options.scope {
        Scope::Model => model.iter().map(|i| i.id).collect(),
        Scope::Submodel(sub) => model.iter().filter(|i| model.submodel_contains(*sub, i.submodel)).map(|i| i.id).collect(),
        Scope::Parts(ids) => ids.iter().copied().filter(|id| model.get(*id).is_some()).collect(),
    };
    if options.keep == Keep::LastStep {
        let last = model.last_step();
        todo.retain(|id| model.get(*id).is_some_and(|i| i.step == last));
    }
    if todo.is_empty() {
        return Plan::default();
    }
    let index: HashMap<StepId, usize> = model.steps().iter().enumerate().map(|(i, s)| (s.id, i)).collect();
    let step_of = |id: &PartInstanceId| model.get(*id).and_then(|i| index.get(&i.step).copied()).unwrap_or(0);
    let at = todo.iter().map(step_of).min().unwrap_or(0);
    // What stands before the new steps, for parts that go onto the model
    // rather than into a sub-assembly built in hand.
    let before: HashSet<PartInstanceId> =
        model.iter().filter(|i| !todo.contains(&i.id) && step_of(&i.id) < at).map(|i| i.id).collect();

    // Replacing an assembly's steps builds it in hand. Adding the last
    // step's parts builds onto what is standing, sub-assemblies too.
    let standing = if options.keep == Keep::LastStep { before.clone() } else { HashSet::new() };
    let mut planner = Planner::new(model, graph, parts, todo, standing, options);
    let drafts = match &options.scope {
        Scope::Model => planner.unit(SubmodelId::ROOT),
        Scope::Submodel(sub) => planner.unit(*sub),
        Scope::Parts(_) => planner.flat(&before),
    };
    planner.layout(drafts, at)
}

/// A run of parts for one new step.
struct Draft {
    parts: Vec<PartInstanceId>,
    assembly: SubmodelId,
}

/// What a step places: a part, a rigid piece, or a whole sub-assembly.
struct Atom {
    /// The parts it brings in.
    parts: Vec<PartInstanceId>,
    /// A sub-assembly, built in hand before it goes on.
    block: Option<SubmodelId>,
    /// Lowest point, LDU, up being larger.
    bottom: f32,
    /// Where it is across, for an order that sweeps the model.
    across: (i32, i32),
    /// Sub-assemblies alike enough to be built together: name and contents.
    alike: Option<(String, Contents)>,
    /// A hose: its segments are one part.
    one: bool,
}

/// What an assembly holds: how many of each part in each colour.
type Contents = BTreeMap<(u16, u16), u32>;

impl Atom {
    fn weight(&self) -> usize {
        if self.block.is_some() || self.one { 1 } else { self.parts.len() }
    }
}

struct Planner<'a> {
    model: &'a Model,
    graph: &'a Graph,
    todo: HashSet<PartInstanceId>,
    /// What every assembly may build onto besides its own parts.
    standing: HashSet<PartInstanceId>,
    order: Order,
    max: usize,
    boxes: HashMap<PartInstanceId, Aabb>,
    /// Each part's rigid piece, by index into the graph's.
    rigid_of: HashMap<PartInstanceId, usize>,
    /// Each hose segment's hose, by index into `hoses`.
    hose_of: HashMap<PartInstanceId, usize>,
    hoses: Vec<Vec<PartInstanceId>>,
    loose: Vec<PartInstanceId>,
    assemblies: usize,
}

impl<'a> Planner<'a> {
    fn new(model: &'a Model, graph: &'a Graph, parts: &impl PartMetrics, todo: HashSet<PartInstanceId>, standing: HashSet<PartInstanceId>, options: &Options) -> Self {
        let boxes = model.iter().map(|i| (i.id, i.aabb(parts.extent(i.part)))).collect();
        let rigid_of = graph.rigid.iter().enumerate().flat_map(|(n, piece)| piece.iter().map(move |p| (*p, n))).collect();
        let hoses: Vec<Vec<PartInstanceId>> =
            model.live_flexibles().map(|f| model.flexible_members(f.id)).filter(|m| m.len() > 1).collect();
        let hose_of = hoses.iter().enumerate().flat_map(|(n, h)| h.iter().map(move |p| (*p, n))).collect();
        Self {
            model,
            graph,
            todo,
            standing,
            order: options.order,
            max: options.max_parts.max(1),
            boxes,
            rigid_of,
            hose_of,
            hoses,
            loose: Vec::new(),
            assemblies: 0,
        }
    }

    fn bottom(&self, id: PartInstanceId) -> f32 {
        self.boxes.get(&id).map_or(0.0, |b| b.min[1])
    }

    /// Every part in an assembly and the ones inside it, by id.
    fn subtree(&self, sub: SubmodelId) -> Vec<PartInstanceId> {
        let mut out: Vec<PartInstanceId> =
            self.model.iter().filter(|i| self.model.submodel_contains(sub, i.submodel)).map(|i| i.id).collect();
        out.sort_unstable();
        out
    }

    /// The parts of `ids` as atoms: one a part, but a small rigid piece of
    /// the rig whole.
    fn part_atoms(&self, ids: &[PartInstanceId]) -> Vec<Atom> {
        let set: HashSet<PartInstanceId> = ids.iter().copied().collect();
        let mut pieces: BTreeMap<usize, Vec<PartInstanceId>> = BTreeMap::new();
        let mut out = Vec::new();
        let mut hoses: BTreeMap<usize, Vec<PartInstanceId>> = BTreeMap::new();
        for &id in ids {
            // A hose whole, whatever its length: only when all of it is here.
            if let Some(&n) = self.hose_of.get(&id)
                && self.hoses[n].iter().all(|p| set.contains(p))
            {
                hoses.entry(n).or_insert_with(|| self.hoses[n].clone());
                continue;
            }
            // Only a piece that is all here: one cut by an assembly's edge
            // may be held together by parts this step does not have.
            if let Some(&n) = self.rigid_of.get(&id) {
                let piece = &self.graph.rigid[n];
                if piece.len() > 1 && piece.len() <= self.max && piece.iter().all(|p| set.contains(p)) {
                    pieces.entry(n).or_insert_with(|| piece.clone());
                    continue;
                }
            }
            out.push(self.atom(vec![id], None));
        }
        // In the order their first part came, which is id order.
        let mut grouped: Vec<Vec<PartInstanceId>> = pieces.into_values().collect();
        grouped.sort_by_key(|p| p.iter().min().copied());
        out.extend(grouped.into_iter().map(|p| self.atom(p, None)));
        out.extend(hoses.into_values().map(|p| Atom { one: true, ..self.atom(p, None) }));
        out
    }

    fn atom(&self, mut parts: Vec<PartInstanceId>, block: Option<SubmodelId>) -> Atom {
        parts.sort_unstable();
        let bottom = parts.iter().map(|p| self.bottom(*p)).fold(f32::INFINITY, f32::min);
        let (mut lo, mut hi) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
        for p in &parts {
            if let Some(b) = self.boxes.get(p) {
                for k in 0..3 {
                    lo[k] = lo[k].min(b.min[k]);
                    hi[k] = hi[k].max(b.max[k]);
                }
            }
        }
        let mid = |k: usize| ((lo[k] + hi[k]) * 0.5 / litor_model::LDU_PER_STUD).round() as i32;
        let alike = block.and_then(|sub| {
            let name = self.model.submodel(sub)?.name.clone();
            let mut contents = BTreeMap::new();
            for p in &parts {
                if let Some(i) = self.model.get(*p) {
                    *contents.entry((i.part.0, i.color)).or_default() += 1;
                }
            }
            Some((name, contents))
        });
        Atom { parts, block, bottom, across: (mid(0), mid(2)), alike, one: false }
    }

    /// An assembly's steps: its own parts a layer or a connection at a
    /// time, each assembly inside it built in hand just before the step
    /// that puts it on.
    fn unit(&mut self, sub: SubmodelId) -> Vec<Draft> {
        let all = self.subtree(sub);
        if !all.iter().any(|p| self.todo.contains(p)) {
            return Vec::new();
        }
        let mut built: HashSet<PartInstanceId> = self.standing.clone();
        built.extend(all.iter().copied().filter(|p| !self.todo.contains(p)));
        let floor = all.iter().map(|p| self.bottom(*p)).fold(f32::INFINITY, f32::min);

        let direct: Vec<PartInstanceId> = all
            .iter()
            .copied()
            .filter(|p| self.todo.contains(p) && self.model.get(*p).is_some_and(|i| i.submodel == sub))
            .collect();
        let mut atoms = self.part_atoms(&direct);
        let mut children: Vec<SubmodelId> = self.model.children_of(sub).map(|s| s.id).collect();
        children.sort_unstable();
        for child in children {
            let inside: Vec<PartInstanceId> = self.subtree(child).into_iter().filter(|p| self.todo.contains(p)).collect();
            if !inside.is_empty() {
                atoms.push(self.atom(inside, Some(child)));
            }
        }

        let steps = self.sequence(&atoms, &built, floor);
        let mut out = Vec::new();
        for step in steps {
            // The sub-assemblies first, alike ones together.
            let mut groups: Vec<Vec<usize>> = Vec::new();
            for &a in step.iter().filter(|a| atoms[**a].block.is_some()) {
                match groups.iter_mut().find(|g| atoms[g[0]].alike == atoms[a].alike) {
                    Some(g) => g.push(a),
                    None => groups.push(vec![a]),
                }
            }
            for group in groups {
                let copies: Vec<Vec<Draft>> = group
                    .iter()
                    .filter_map(|a| atoms[*a].block)
                    .map(|child| {
                        self.assemblies += 1;
                        self.unit(child)
                    })
                    .collect();
                out.extend(merge_copies(self.model, copies));
            }
            let parts: Vec<PartInstanceId> =
                step.iter().filter(|a| atoms[**a].block.is_none()).flat_map(|a| atoms[*a].parts.iter().copied()).collect();
            if !parts.is_empty() {
                out.push(Draft { parts, assembly: sub });
            }
        }
        out
    }

    /// The parts in scope as they are, whatever assembly each is in, onto
    /// what stands before them.
    fn flat(&mut self, before: &HashSet<PartInstanceId>) -> Vec<Draft> {
        let mut ids: Vec<PartInstanceId> = self.todo.iter().copied().collect();
        ids.sort_unstable();
        let floor = self.model.iter().map(|i| self.bottom(i.id)).fold(f32::INFINITY, f32::min);
        let atoms = self.part_atoms(&ids);
        let steps = self.sequence(&atoms, before, floor);
        steps
            .into_iter()
            .map(|step| {
                let parts: Vec<PartInstanceId> = step.iter().flat_map(|a| atoms[*a].parts.iter().copied()).collect();
                let assembly = self.model.get(parts[0]).map_or(SubmodelId::ROOT, |i| i.submodel);
                Draft { parts, assembly }
            })
            .collect()
    }

    /// The atoms in steps: each step's atoms by index.
    fn sequence(&mut self, atoms: &[Atom], built: &HashSet<PartInstanceId>, floor: f32) -> Vec<Vec<usize>> {
        let n = atoms.len();
        let owner: HashMap<PartInstanceId, usize> =
            atoms.iter().enumerate().flat_map(|(a, atom)| atom.parts.iter().map(move |p| (*p, a))).collect();
        let layer: Vec<i32> =
            atoms.iter().map(|a| ((a.bottom - floor) / LDU_PER_PLATE).round().max(0.0) as i32).collect();
        // A sweep of the model: low first, then across.
        let mut rank: Vec<usize> = (0..n).collect();
        rank.sort_by(|a, b| {
            let (x, y) = (&atoms[*a], &atoms[*b]);
            layer[*a].cmp(&layer[*b]).then(x.across.cmp(&y.across)).then(x.parts[0].cmp(&y.parts[0]))
        });
        let mut place = vec![0; n];
        for (r, a) in rank.iter().enumerate() {
            place[*a] = r;
        }

        // `held`: something built in a closed step, or the floor, holds it.
        // `touching`: something in the open step does.
        let mut held = vec![false; n];
        let mut touching = vec![false; n];
        let mut placed = vec![false; n];
        let mut in_step = vec![false; n];
        // When each was first reached, for Connections. The floor is
        // reached at the end of time, so a model grows from one place
        // rather than from everywhere it touches the floor at once.
        const FLOOR: usize = usize::MAX / 2;
        let mut found = vec![usize::MAX; n];
        let mut clock = 0usize;
        let neighbours_of = |a: usize| {
            let mut out: Vec<usize> = atoms[a]
                .parts
                .iter()
                .flat_map(|p| self.graph.neighbours(*p).iter())
                .filter_map(|q| owner.get(q).copied())
                .filter(|b| *b != a)
                .collect();
            out.sort_unstable();
            out.dedup();
            out
        };
        let neighbours: Vec<Vec<usize>> = (0..n).map(neighbours_of).collect();
        for a in 0..n {
            let on_built = atoms[a].parts.iter().any(|p| self.graph.neighbours(*p).iter().any(|q| built.contains(q)));
            if on_built {
                held[a] = true;
                found[a] = place[a];
            } else if layer[a] == 0 {
                held[a] = true;
                found[a] = FLOOR + place[a];
            }
        }
        clock += n;

        let mut left = n;
        let mut steps = Vec::new();
        while left > 0 {
            let free = |a: usize, held: &[bool], touching: &[bool], placed: &[bool], in_step: &[bool]| {
                !placed[a] && !in_step[a] && (held[a] || (touching[a] && atoms[a].block.is_none()))
            };
            if !(0..n).any(|a| free(a, &held, &touching, &placed, &in_step)) {
                // Nothing reaches what is left: the lowest of it starts a
                // piece of its own.
                let seed = (0..n).filter(|a| !placed[*a]).min_by_key(|a| place[*a]).expect("something is left");
                held[seed] = true;
                found[seed] = clock;
                clock += 1;
                self.loose.extend(atoms[seed].parts.iter().copied());
            }

            // A layer too big for one step is shared evenly.
            let lowest = (0..n).filter(|a| free(*a, &held, &touching, &placed, &in_step)).map(|a| layer[a]).min().unwrap_or(0);
            let room = match self.order {
                Order::BottomUp => {
                    let w: usize = (0..n)
                        .filter(|a| layer[*a] == lowest && free(*a, &held, &touching, &placed, &in_step))
                        .map(|a| atoms[a].weight())
                        .sum();
                    if w > self.max { w.div_ceil(w.div_ceil(self.max)) } else { self.max }
                }
                Order::Connections => self.max,
            };

            let mut step: Vec<usize> = Vec::new();
            let mut used = 0;
            let mut base: Option<i32> = None;
            let mut lit: Vec<usize> = Vec::new();
            // A step of a part or two because the layer ran out reaches
            // higher rather than stand on its own.
            let mut reach = SPAN;
            loop {
                let pick = (0..n)
                    .filter(|a| free(*a, &held, &touching, &placed, &in_step))
                    .filter(|a| step.is_empty() || used + atoms[*a].weight() <= room)
                    .filter(|a| self.order == Order::Connections || base.is_none_or(|b| layer[*a] <= b + reach))
                    .min_by_key(|a| match self.order {
                        Order::BottomUp => (layer[*a] as usize, usize::from(!touching[*a]), place[*a]),
                        Order::Connections => (found[*a], layer[*a] as usize, place[*a]),
                    });
                let Some(a) = pick else {
                    if reach == SPAN && used <= SMALL && room > used {
                        reach = i32::MAX / 2;
                        continue;
                    }
                    break;
                };
                let mut take = vec![a];
                // Copies of one sub-assembly go on together.
                if atoms[a].alike.is_some() {
                    take.extend((0..n).filter(|b| {
                        *b != a && atoms[*b].alike == atoms[a].alike && free(*b, &held, &touching, &placed, &in_step)
                    }));
                }
                for t in take {
                    in_step[t] = true;
                    used += atoms[t].weight();
                    base.get_or_insert(layer[t]);
                    step.push(t);
                    for &b in &neighbours[t] {
                        if !placed[b] && !in_step[b] {
                            touching[b] = true;
                            lit.push(b);
                            if found[b] > clock {
                                found[b] = clock;
                                clock += 1;
                            }
                        }
                    }
                }
                if used >= room {
                    break;
                }
            }
            for &a in &step {
                placed[a] = true;
                in_step[a] = false;
                left -= 1;
                for &b in &neighbours[a] {
                    held[b] = true;
                }
            }
            for b in lit {
                touching[b] = false;
            }
            steps.push(step);
        }
        steps
    }

    /// The new steps among the kept ones: where the first part in scope
    /// was, before what is left of that step.
    fn layout(self, drafts: Vec<Draft>, at: usize) -> Plan {
        let moving: HashSet<PartInstanceId> = drafts.iter().flat_map(|d| d.parts.iter().copied()).collect();
        let mut by_step: HashMap<StepId, Vec<PartInstanceId>> = HashMap::new();
        for inst in self.model.iter() {
            if !moving.contains(&inst.id) {
                by_step.entry(inst.step).or_default().push(inst.id);
            }
        }
        let generated = drafts.len();
        let mut steps = Vec::new();
        let mut removed = Vec::new();
        let mut drafts = Some(drafts);
        for (i, step) in self.model.steps().iter().enumerate() {
            if i == at
                && let Some(drafts) = drafts.take()
            {
                steps.extend(drafts.into_iter().map(|d| Planned { keep: None, parts: d.parts, assembly: Some(d.assembly) }));
            }
            match by_step.remove(&step.id) {
                Some(mut parts) => {
                    parts.sort_unstable();
                    steps.push(Planned { keep: Some(step.id), parts, assembly: None });
                }
                None => removed.push(step.id),
            }
        }
        // A part whose step is gone counts as the first step's (see
        // `litor_model::Model`); a plan does not leave it behind.
        let first = steps.iter().position(|s| s.keep.is_some()).or((!steps.is_empty()).then_some(0));
        if let Some(first) = first.map(|i| &mut steps[i]) {
            for parts in by_step.into_values() {
                first.parts.extend(parts);
            }
            first.parts.sort_unstable();
        }
        let mut loose = self.loose;
        loose.sort_unstable();
        Plan { steps, removed, moved: moving.len(), generated, assemblies: self.assemblies, loose }
    }
}

/// Copies of one assembly built side by side: when every copy comes out in
/// the same steps holding the same parts, the copies share them — step one
/// of every wing, then step two — which is what a sub-build "×2" is.
/// Otherwise one copy after the other.
fn merge_copies(model: &Model, copies: Vec<Vec<Draft>>) -> Vec<Draft> {
    let contents = |d: &Draft| {
        let mut c: Vec<(u16, u16)> = d.parts.iter().filter_map(|p| model.get(*p)).map(|i| (i.part.0, i.color)).collect();
        c.sort_unstable();
        c
    };
    let alike = copies.len() > 1
        && copies.iter().all(|c| c.len() == copies[0].len())
        && (0..copies[0].len()).all(|i| copies.iter().all(|c| contents(&c[i]) == contents(&copies[0][i])));
    if !alike {
        return copies.into_iter().flatten().collect();
    }
    let len = copies[0].len();
    let mut out: Vec<Draft> = (0..len).map(|_| Draft { parts: Vec::new(), assembly: SubmodelId::ROOT }).collect();
    for copy in copies {
        for (i, d) in copy.into_iter().enumerate() {
            if out[i].parts.is_empty() {
                out[i].assembly = d.assembly;
            }
            out[i].parts.extend(d.parts);
        }
    }
    out
}

/// What holds a part: the floors of the model and of every assembly in it,
/// the parts standing on one, and the rig's relations. Worked out once and
/// asked about step by step — by [`unheld`] for a plan, and by the
/// instruction review for the steps a model has.
pub struct Holding<'a> {
    model: &'a Model,
    graph: &'a Graph,
    floor: HashSet<PartInstanceId>,
    loose: HashSet<PartInstanceId>,
}

impl<'a> Holding<'a> {
    /// `loose`: parts nothing joins to a floor, which count as held (they
    /// start a piece of their own).
    pub fn new(model: &'a Model, graph: &'a Graph, parts: &impl PartMetrics, loose: impl IntoIterator<Item = PartInstanceId>) -> Self {
        let bottom: HashMap<PartInstanceId, f32> = model.iter().map(|i| (i.id, i.aabb(parts.extent(i.part)).min[1])).collect();
        let mut floors: HashMap<SubmodelId, f32> = HashMap::new();
        for inst in model.iter() {
            let mut sub = Some(inst.submodel);
            let mut guard = 0;
            while let Some(s) = sub {
                let f = floors.entry(s).or_insert(f32::INFINITY);
                *f = f.min(bottom[&inst.id]);
                sub = model.submodel(s).and_then(|s| s.parent);
                guard += 1;
                if guard > 64 {
                    break;
                }
            }
        }
        let mut floor = HashSet::new();
        for inst in model.iter() {
            let mut sub = Some(inst.submodel);
            let mut guard = 0;
            while let Some(s) = sub {
                if floors.get(&s).is_some_and(|f| bottom[&inst.id] - f < LDU_PER_PLATE * 0.5) {
                    floor.insert(inst.id);
                    break;
                }
                sub = model.submodel(s).and_then(|s| s.parent);
                guard += 1;
                if guard > 64 {
                    break;
                }
            }
        }
        Self { model, graph, floor, loose: loose.into_iter().collect() }
    }

    /// Whether a part stands on the bottom of the model or of an assembly it
    /// is in.
    pub fn on_a_floor(&self, id: PartInstanceId) -> bool {
        self.floor.contains(&id)
    }

    /// Parts nothing joins to a floor, held by definition.
    pub fn loose(&self) -> &HashSet<PartInstanceId> {
        &self.loose
    }

    pub fn graph(&self) -> &Graph {
        self.graph
    }

    /// The same parts, with `loose` held by definition.
    pub fn with_loose(mut self, loose: impl IntoIterator<Item = PartInstanceId>) -> Self {
        self.loose = loose.into_iter().collect();
        self
    }

    /// The parts of one step that nothing holds: not on a floor, not
    /// joined to a part of `before`, and not joined by a chain of the
    /// step's own parts to one that is.
    pub fn unreached(&self, step: &[PartInstanceId], before: &HashSet<PartInstanceId>) -> Vec<PartInstanceId> {
        self.unreached_by(step, &|q| before.contains(&q))
    }

    /// [`Self::unreached`] with "built before" as a question rather than a
    /// set, for a caller that moves parts about and would otherwise copy
    /// the set at every step.
    pub fn unreached_by(&self, step: &[PartInstanceId], before: &dyn Fn(PartInstanceId) -> bool) -> Vec<PartInstanceId> {
        // Grow from what holds: earlier parts and the floor.
        let mut reached: HashSet<PartInstanceId> = step
            .iter()
            .copied()
            .filter(|p| self.loose.contains(p) || self.floor.contains(p) || self.graph.neighbours(*p).iter().any(|q| before(*q)))
            .collect();
        let mut grew = true;
        while grew {
            grew = false;
            for p in step {
                let hose = || self.model.whole(&[*p]).iter().any(|q| q != p && reached.contains(q));
                if !reached.contains(p) && (self.graph.neighbours(*p).iter().any(|q| reached.contains(q)) || hose()) {
                    reached.insert(*p);
                    grew = true;
                }
            }
        }
        step.iter().copied().filter(|p| !reached.contains(p)).collect()
    }
}

/// How a finished plan holds together, checked on its own terms rather
/// than trusted: for each new step, the parts it adds that nothing before
/// it holds and that do not stand on a floor.
///
/// A part is held when a chain of the step's own parts joins it to a part
/// of an earlier step, to a floor, or to a part the plan owns up to as
/// [`Plan::loose`]. A floor is the bottom of the model or of any assembly
/// the part is in — a sub-assembly is built in hand, standing on its own
/// lowest layer.
pub fn unheld(model: &Model, graph: &Graph, parts: &impl PartMetrics, plan: &Plan) -> Vec<(usize, Vec<PartInstanceId>)> {
    let holding = Holding::new(model, graph, parts, plan.loose.iter().copied());
    let mut before: HashSet<PartInstanceId> = HashSet::new();
    let mut out = Vec::new();
    for (i, step) in plan.steps.iter().enumerate() {
        if step.keep.is_none() {
            let left = holding.unreached(&step.parts, &before);
            if !left.is_empty() {
                out.push((i, left));
            }
        }
        before.extend(step.parts.iter().copied());
    }
    out
}

impl Workspace {
    /// Make the build what a [`Plan`] says, as one edit: new steps added,
    /// parts moved into them, emptied steps dropped. One undo puts every
    /// step back as it was. `name` names a new step from its place in the
    /// build, from 1.
    ///
    /// Refused, with nothing changed, when the plan was made for a model
    /// that has since changed.
    pub fn apply_steps(&mut self, plan: &Plan, name: impl Fn(usize) -> String) -> bool {
        if plan.is_empty() || !plan.fits(&self.model) {
            return false;
        }
        let mut edits = Vec::new();
        let mut ids = Vec::with_capacity(plan.steps.len());
        let mut prev: Option<StepId> = None;
        for (i, planned) in plan.steps.iter().enumerate() {
            let id = match planned.keep {
                Some(id) => id,
                None => {
                    let id = StepId(self.model.next_step_id());
                    let at = prev.and_then(|p| self.model.step_index(p)).map_or(0, |i| i + 1);
                    let edit = Edit::AddStep { step: Step { id, name: name(i + 1), note: String::new(), camera: None }, at };
                    self.apply_structural(edit.clone());
                    edits.push(edit);
                    id
                }
            };
            prev = Some(id);
            ids.push(id);
        }
        for (planned, id) in plan.steps.iter().zip(&ids) {
            for part in &planned.parts {
                let Some(from) = self.model.get(*part).map(|i| i.step) else { continue };
                if from != *id {
                    let edit = Edit::SetPartStep { id: *part, from, to: *id };
                    self.apply_structural(edit.clone());
                    edits.push(edit);
                }
            }
        }
        for old in &plan.removed {
            let Some(at) = self.model.step_index(*old) else { continue };
            // Never a step with parts in it: the plan said it would be empty.
            if self.model.parts_in_step(*old).next().is_some() || self.model.steps().len() < 2 {
                continue;
            }
            let step = self.model.steps()[at].clone();
            let edit = Edit::RemoveStep { step, at, moved: Vec::new() };
            self.apply_structural(edit.clone());
            edits.push(edit);
        }
        match edits.len() {
            0 => false,
            _ => {
                self.history.record(Edit::Batch(edits));
                true
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Extent, GridSize, Orientation, PartId, PartInstance, Pos};

    /// Part 0 is a 2 x 2 brick, part 1 a 2 x 2 plate.
    struct Bricks;
    impl PartMetrics for Bricks {
        fn extent(&self, part: PartId) -> Extent {
            if part.0 == 1 { GridSize::new(2, 1, 2).extent() } else { GridSize::new(2, 3, 2).extent() }
        }
        fn weight_g(&self, _: PartId) -> f32 {
            1.0
        }
        fn has_top_studs(&self, _: PartId) -> bool {
            true
        }
    }

    const BRICK: u16 = 0;
    const PLATE: u16 = 1;

    fn put(m: &mut Model, part: u16, x: i32, y: i32) -> PartInstanceId {
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(part), 4, Pos::from_cells(x, y, 0), Orientation::IDENTITY, StepId::FIRST));
        id
    }

    fn options(order: Order, max: usize) -> Options {
        Options { scope: Scope::Model, order, max_parts: max, keep: Keep::Replace }
    }

    fn steps_of(plan: &Plan) -> Vec<Vec<PartInstanceId>> {
        plan.steps.iter().map(|s| s.parts.clone()).collect()
    }

    fn workspace(model: Model) -> Workspace {
        let mut w = Workspace::new();
        w.model = model;
        w
    }

    /// A wall three courses of four bricks high, each brick on the one
    /// below it.
    fn wall() -> (Model, Graph, Vec<Vec<PartInstanceId>>) {
        let mut m = Model::new();
        let courses: Vec<Vec<PartInstanceId>> =
            (0..3).map(|c| (0..4).map(|i| put(&mut m, BRICK, i * 2, c * 3)).collect()).collect();
        let mut pairs = Vec::new();
        for c in 1..3 {
            for i in 0..4 {
                pairs.push((courses[c][i], courses[c - 1][i]));
            }
        }
        (m, Graph::new(pairs, Vec::new()), courses)
    }

    #[test]
    fn a_wall_goes_up_a_course_at_a_time_and_every_step_is_held() {
        let (m, g, courses) = wall();
        let plan = plan(&m, &g, &Bricks, &options(Order::BottomUp, 6));
        assert_eq!(steps_of(&plan), courses, "a course a step, left to right");
        assert_eq!(plan.generated, 3);
        assert_eq!(plan.moved, 12);
        assert_eq!(plan.removed, vec![StepId::FIRST], "the one step everything was in goes");
        assert!(unheld(&m, &g, &Bricks, &plan).is_empty());
        assert!(plan.loose.is_empty());
        assert_eq!(super::plan(&m, &g, &Bricks, &options(Order::BottomUp, 6)), plan, "the same every time");
    }

    #[test]
    fn a_layer_too_big_for_a_step_is_shared_evenly() {
        let mut m = Model::new();
        let row: Vec<PartInstanceId> = (0..11).map(|i| put(&mut m, PLATE, i * 2, 0)).collect();
        let plan = plan(&m, &Graph::default(), &Bricks, &options(Order::BottomUp, 6));
        assert_eq!(steps_of(&plan), vec![row[..6].to_vec(), row[6..].to_vec()]);
        let plan = super::plan(&m, &Graph::default(), &Bricks, &options(Order::BottomUp, 4));
        let sizes: Vec<usize> = plan.steps.iter().map(|s| s.parts.len()).collect();
        assert_eq!(sizes, vec![4, 4, 3], "eleven in three steps");
    }

    #[test]
    fn a_plate_and_what_is_on_it_go_together_but_not_the_next_course() {
        // Two plates and a brick reach two plates up from the floor; the
        // brick on that starts a step of its own.
        let mut m = Model::new();
        let a = put(&mut m, PLATE, 0, 0);
        let b = put(&mut m, PLATE, 0, 1);
        let c = put(&mut m, BRICK, 0, 2);
        let d = put(&mut m, BRICK, 0, 5);
        let e = put(&mut m, BRICK, 0, 8);
        let g = Graph::new([(a, b), (b, c), (c, d), (d, e)], Vec::new());
        let plan = plan(&m, &g, &Bricks, &options(Order::BottomUp, 6));
        assert_eq!(steps_of(&plan), vec![vec![a, b, c], vec![d, e]], "a step of one tops itself up from higher");
        assert!(unheld(&m, &g, &Bricks, &plan).is_empty());
    }

    #[test]
    fn connection_order_finishes_one_piece_before_the_next() {
        let mut m = Model::new();
        let (pa, pb) = (put(&mut m, PLATE, 0, 0), put(&mut m, PLATE, 10, 0));
        let (ba, bb) = (put(&mut m, BRICK, 0, 1), put(&mut m, BRICK, 10, 1));
        let g = Graph::new([(pa, ba), (pb, bb)], Vec::new());
        let along = plan(&m, &g, &Bricks, &options(Order::Connections, 2));
        assert_eq!(steps_of(&along), vec![vec![pa, ba], vec![pb, bb]]);
        let up = plan(&m, &g, &Bricks, &options(Order::BottomUp, 2));
        assert_eq!(steps_of(&up), vec![vec![pa, pb], vec![ba, bb]]);
        for p in [&along, &up] {
            assert!(unheld(&m, &g, &Bricks, p).is_empty());
        }
    }

    #[test]
    fn a_part_held_from_above_waits_for_what_holds_it() {
        // The right-hand plate hangs under the bridge, off the floor: low
        // as it is, it cannot go before the bridge.
        let mut m = Model::new();
        let left = put(&mut m, BRICK, 0, 0);
        let bridge = put(&mut m, PLATE, 0, 3);
        let hanging = put(&mut m, PLATE, 4, 2);
        let g = Graph::new([(left, bridge), (bridge, hanging)], Vec::new());
        let plan = plan(&m, &g, &Bricks, &options(Order::BottomUp, 1));
        assert_eq!(steps_of(&plan), vec![vec![left], vec![bridge], vec![hanging]]);
        assert!(plan.loose.is_empty());
        assert!(unheld(&m, &g, &Bricks, &plan).is_empty());
    }

    #[test]
    fn a_part_nothing_holds_is_owned_up_to() {
        let mut m = Model::new();
        let base = put(&mut m, PLATE, 0, 0);
        let floating = put(&mut m, PLATE, 0, 10);
        let plan = plan(&m, &Graph::default(), &Bricks, &options(Order::BottomUp, 1));
        assert_eq!(steps_of(&plan), vec![vec![base], vec![floating]]);
        assert_eq!(plan.loose, vec![floating]);
        assert!(unheld(&m, &Graph::default(), &Bricks, &plan).is_empty(), "owned up to is not unheld");
        // And the check is a check: without the plan owning up, it is.
        let hidden = Plan { loose: Vec::new(), ..plan };
        assert_eq!(unheld(&m, &Graph::default(), &Bricks, &hidden), vec![(1, vec![floating])]);
    }

    #[test]
    fn a_hose_goes_on_whole_and_counts_as_one_part() {
        // A brick on the floor, a hose of eight segments lying on it, and
        // four more bricks: at most three parts a step, the hose is one of
        // them and is never cut.
        let mut m = Model::new();
        let base = put(&mut m, PLATE, 0, 0);
        let hose: Vec<PartInstanceId> = (0..8).map(|i| put(&mut m, PLATE, i, 1)).collect();
        let more: Vec<PartInstanceId> = (0..4).map(|i| put(&mut m, BRICK, 20 + i * 2, 0)).collect();
        m.add_flexible(litor_model::Flexible {
            id: litor_model::FlexibleId(0),
            name: "Ribbed hose".into(),
            kind: litor_model::FlexKind::Hose,
            color: 0,
            members: hose.clone(),
            holds: Vec::new(),
            controls: Vec::new(),
            locked: Vec::new(),
            length_ldu: 0.0,
            element: None,
            absent: 0,
            source: Vec::new(),
        });
        let graph = Graph::new([(base, hose[0])], Vec::new());
        let plan = plan(&m, &graph, &Bricks, &options(Order::BottomUp, 3));
        let steps = steps_of(&plan);
        let with_hose: Vec<&Vec<PartInstanceId>> = steps.iter().filter(|s| s.iter().any(|p| hose.contains(p))).collect();
        assert_eq!(with_hose.len(), 1, "the hose in one step: {steps:?}");
        assert!(hose.iter().all(|h| with_hose[0].contains(h)));
        let others = with_hose[0].iter().filter(|p| !hose.contains(p)).count();
        assert!(others <= 2, "the hose is one of three: {steps:?}");
        assert!(unheld(&m, &graph, &Bricks, &plan).iter().all(|(_, left)| left.iter().all(|p| !hose.contains(p))));
        let _ = more;
    }

    #[test]
    fn a_small_rigid_piece_is_not_split() {
        let mut m = Model::new();
        let p1 = put(&mut m, PLATE, 0, 0);
        let p2 = put(&mut m, PLATE, 4, 0);
        let q = put(&mut m, PLATE, 4, 1);
        let p3 = put(&mut m, PLATE, 8, 0);
        let g = Graph::new([(p2, q)], vec![vec![p2, q], vec![p1], vec![p3]]);
        let plan = plan(&m, &g, &Bricks, &options(Order::BottomUp, 2));
        let order = plan.order();
        assert_eq!(order[&p2], order[&q], "{:?}", steps_of(&plan));
        assert!(plan.steps.iter().all(|s| s.parts.len() <= 2));
    }

    /// A base brick and, on it, towers of three plates each in an assembly
    /// of its own, all named alike.
    fn base_with_towers(n: usize) -> (Model, Graph, PartInstanceId, Vec<(SubmodelId, Vec<PartInstanceId>)>) {
        let mut m = Model::new();
        let base = put(&mut m, BRICK, 0, 0);
        let mut pairs = Vec::new();
        let mut towers = Vec::new();
        for t in 0..n {
            let sub = m.add_submodel("Tower", Some(SubmodelId::ROOT));
            let x = t as i32 * 2;
            let parts: Vec<PartInstanceId> = (0..3).map(|k| put(&mut m, PLATE, x, 3 + k)).collect();
            m.set_part_submodel(&parts, sub);
            pairs.extend([(base, parts[0]), (parts[0], parts[1]), (parts[1], parts[2])]);
            towers.push((sub, parts));
        }
        (m, Graph::new(pairs, Vec::new()), base, towers)
    }

    #[test]
    fn a_submodel_is_built_in_hand_in_steps_of_its_own() {
        let (m, g, base, towers) = base_with_towers(1);
        let plan = plan(&m, &g, &Bricks, &options(Order::BottomUp, 2));
        let (sub, tower) = &towers[0];
        assert_eq!(steps_of(&plan), vec![vec![base], tower[..2].to_vec(), tower[2..].to_vec()]);
        assert_eq!(plan.steps[1].assembly, Some(*sub));
        assert_eq!(plan.assemblies, 1);
        assert!(unheld(&m, &g, &Bricks, &plan).is_empty());
    }

    #[test]
    fn copies_alike_share_their_steps_and_read_as_one_sub_build() {
        let (m, g, base, towers) = base_with_towers(2);
        let plan = plan(&m, &g, &Bricks, &options(Order::BottomUp, 2));
        let (a, b) = (&towers[0].1, &towers[1].1);
        assert_eq!(
            steps_of(&plan),
            vec![vec![base], vec![a[0], a[1], b[0], b[1]], vec![a[2], b[2]]],
            "step one of both, then step two of both"
        );
        let mut w = workspace(m);
        assert!(w.apply_steps(&plan, |n| format!("Step {n}")));
        let framed = crate::instructions::subbuild::sub_builds(w.model());
        assert_eq!(framed.len(), 1);
        assert_eq!(framed[0].times(), 2);
    }

    #[test]
    fn applying_is_one_edit_and_one_undo_puts_the_steps_back() {
        let (m, g, _) = wall();
        let mut w = workspace(m);
        let catalog = litor_parts::Catalog::new();
        let plan = plan(w.model(), &g, &Bricks, &options(Order::BottomUp, 4));
        let before = w.model().steps().to_vec();
        assert!(w.apply_steps(&plan, |n| format!("Step {n}")));
        let names: Vec<&str> = w.model().steps().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Step 1", "Step 2", "Step 3"]);
        let order = plan.order();
        for inst in w.model().iter() {
            assert_eq!(w.model().step_index(inst.step), Some(order[&inst.id]));
        }
        assert!(w.undo(&catalog));
        assert_eq!(w.model().steps(), &before[..]);
        assert!(w.model().iter().all(|i| i.step == StepId::FIRST));
        assert!(!w.history().can_undo(), "one gesture, one undo");
        assert!(w.redo(&catalog));
        assert_eq!(w.model().steps().len(), 3);
    }

    #[test]
    fn a_plan_for_another_model_is_refused() {
        let (m, g, _) = wall();
        let mut w = workspace(m);
        let plan = plan(w.model(), &g, &Bricks, &options(Order::BottomUp, 4));
        let id = w.model.allocate_id();
        w.model.insert(PartInstance::on_grid(id, PartId(BRICK), 4, Pos::from_cells(0, 20, 0), Orientation::IDENTITY, StepId::FIRST));
        assert!(!plan.fits(w.model()));
        assert!(!w.apply_steps(&plan, |n| format!("Step {n}")));
        assert_eq!(w.model().steps().len(), 1);
    }

    #[test]
    fn keeping_the_steps_moves_only_the_last_steps_parts() {
        let (mut m, g, courses) = wall();
        let second = m.add_step("Mine");
        for id in courses[1].iter().chain(&courses[2]) {
            m.set_part_step(*id, second);
        }
        let plan = plan(&m, &g, &Bricks, &Options { keep: Keep::LastStep, ..options(Order::BottomUp, 4) });
        assert_eq!(plan.steps[0].keep, Some(StepId::FIRST), "the first step is kept");
        assert_eq!(plan.steps[0].parts, courses[0]);
        assert_eq!(steps_of(&plan)[1..], [courses[1].clone(), courses[2].clone()]);
        assert_eq!(plan.removed, vec![second]);
        assert_eq!(plan.moved, 8);
        assert!(unheld(&m, &g, &Bricks, &plan).is_empty());
    }

    #[test]
    fn selected_parts_get_steps_where_the_first_of_them_was() {
        let (mut m, g, courses) = wall();
        let second = m.add_step("Middle");
        let third = m.add_step("Top");
        for id in &courses[1] {
            m.set_part_step(*id, second);
        }
        for id in &courses[2] {
            m.set_part_step(*id, third);
        }
        let picked = vec![courses[1][0], courses[1][1]];
        let plan = plan(&m, &g, &Bricks, &Options { scope: Scope::Parts(picked.clone()), ..options(Order::BottomUp, 1) });
        let keeps: Vec<Option<StepId>> = plan.steps.iter().map(|s| s.keep).collect();
        assert_eq!(keeps, [Some(StepId::FIRST), None, None, Some(second), Some(third)]);
        assert_eq!(steps_of(&plan)[1..3], [vec![picked[0]], vec![picked[1]]]);
        assert_eq!(plan.steps[3].parts, courses[1][2..].to_vec());
        assert!(plan.removed.is_empty());
        assert!(unheld(&m, &g, &Bricks, &plan).is_empty());
    }

    #[test]
    fn nothing_in_scope_is_an_empty_plan() {
        let (m, g, _) = wall();
        let plan = plan(&m, &g, &Bricks, &Options { scope: Scope::Parts(Vec::new()), ..Options::default() });
        assert!(plan.is_empty());
        let mut w = workspace(m);
        assert!(!w.apply_steps(&plan, |n| format!("Step {n}")));
    }
}
