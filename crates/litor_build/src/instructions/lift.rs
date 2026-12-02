//! New parts lifted out: a step's picture draws what the step adds a little
//! off the model, along the way it goes on, with an arrow into its place.
//!
//! Printed instructions do this wherever a part could be put on more than
//! one way: a tile hangs above the studs it goes on, a pin stands out of
//! the hole it goes into, and the arrow says "push". Studio calls it
//! offsetting parts, or buffer exchange.
//!
//! **The way a part goes on is read off what holds it.** Every confirmed
//! connector pair between a new part and one already built says it
//! ([`Joins`]): a stud's axis for a part on studs (or under them), the
//! hole's line for a pin, an axle or a bar, the sign picked by which side
//! of the built part the new one is on. A part nothing built holds by a
//! connector is lifted straight up.
//!
//! **What holds itself together goes on together.** New parts joined to
//! each other are one piece with one way on — the one most of their joins
//! to the model agree on — so a wall of bricks is not torn into bricks.
//! Pieces lifted the same way and sitting side by side share one arrow.
//!
//! **How far** is enough to clear: the piece's own depth along the way it
//! goes, and a brick more, between a brick and a half and five bricks. A
//! builder can turn a part the other way, set its distance or keep it
//! where it is ([`PartLift`]); the document keeps those by part id, so they
//! survive a re-layout and an Update document.
//!
//! Nothing here draws. The picture moves the parts by
//! [`StepLift::offsets`], and the app projects each group's arrow through
//! the picture's camera.

use std::collections::{BTreeMap, HashMap};

use glam::Vec3;
use litor_ldraw::ConnectorKind;
use litor_model::{Aabb, Model, PartInstance, PartInstanceId, StepId};
use serde::{Deserialize, Serialize};

use crate::connect;

/// A brick's height in LDU.
const BRICK: f32 = 24.0;
/// The least a part is lifted by: a brick and a half.
pub const MIN_LIFT: f32 = 1.5 * BRICK;
/// The most an automatic lift goes: five bricks, so a long axle pulled out
/// along itself does not shrink the picture to nothing.
pub const MAX_LIFT: f32 = 5.0 * BRICK;
/// The range a builder's own distance is held to.
pub const LIFT_RANGE: std::ops::RangeInclusive<f32> = 8.0..=240.0;
/// Two ways on within about 11° are one way.
const SAME_WAY: f32 = 0.98;
/// Pieces lifted alike this close together, in LDU, share an arrow.
const NEAR: f32 = 20.0;

/// Bumped whenever the rules above change what a picture looks like, so a
/// kept picture drawn under the old ones is not taken for a new one.
pub const LIFT_RULES: u64 = 1;

fn is_false(b: &bool) -> bool {
    !*b
}

/// A builder's word on one part's lift. Kept by the document, by part id.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct PartLift {
    pub part: PartInstanceId,
    /// Lifted the other way along its axis.
    #[serde(default, skip_serializing_if = "is_false")]
    pub flip: bool,
    /// How far, in LDU, when not worked out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub distance: Option<f32>,
    /// Kept where it goes: not lifted at all.
    #[serde(default, skip_serializing_if = "is_false")]
    pub stay: bool,
}

impl PartLift {
    /// No word on it: the automatic lift.
    pub fn auto(part: PartInstanceId) -> Self {
        Self { part, flip: false, distance: None, stay: false }
    }

    /// Whether it says nothing the automatic lift does not.
    pub fn is_auto(&self) -> bool {
        !self.flip && self.distance.is_none() && !self.stay
    }
}

/// One connection, as far as lifting cares: two parts and the line the
/// one goes onto the other along.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Join {
    pub a: PartInstanceId,
    pub b: PartInstanceId,
    /// Unit. For a point join (a stud) it points out of `a` towards `b`:
    /// `b` goes on along it, `a` against it. For a line (a pin, an axle, a
    /// bar in its hole) either way.
    pub axis: Vec3,
    pub line: bool,
    /// World LDU: where the two meet.
    pub at: Vec3,
}

/// Every connection in a model, by part.
#[derive(Debug, Clone, Default)]
pub struct Joins {
    list: Vec<Join>,
    of: HashMap<PartInstanceId, Vec<usize>>,
}

impl Joins {
    pub fn new(list: Vec<Join>) -> Self {
        let mut of: HashMap<PartInstanceId, Vec<usize>> = HashMap::new();
        for (i, j) in list.iter().enumerate() {
            if j.a == j.b {
                continue;
            }
            of.entry(j.a).or_default().push(i);
            of.entry(j.b).or_default().push(i);
        }
        Self { list, of }
    }

    /// A model's connections, read as the rig reads them: every confirmed
    /// connector pair, and every stud found inside another part where no
    /// socket was matched.
    pub fn of(model: &Model, catalog: &litor_parts::Catalog) -> Self {
        let index = connect::index_of(model, catalog);
        let mates = connect::mates(&index);
        let inserted = connect::insertions_given(model, &index, catalog, &mates);
        Self::from_found(&mates, &inserted)
    }

    /// The same, from mates and insertions already found.
    pub fn from_found(mates: &[connect::Mate], inserted: &[connect::Insertion]) -> Self {
        let mut list = Vec::new();
        for m in mates.iter().filter(|m| m.verdict == connect::Verdict::Confirmed) {
            // A stud has a way out of its part; a ball, a hinge finger and
            // anything along a rod is a line.
            let line = m.male.1 != ConnectorKind::Stud;
            list.push(Join { a: m.male.0, b: m.female.0, axis: m.axis.normalize_or(Vec3::Y), line, at: m.pos });
        }
        for i in inserted {
            list.push(Join { a: i.stud, b: i.into, axis: i.axis.normalize_or(Vec3::Y), line: false, at: i.pos });
        }
        Self::new(list)
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    fn of_part(&self, id: PartInstanceId) -> impl Iterator<Item = &Join> + '_ {
        self.of.get(&id).into_iter().flatten().map(|i| &self.list[*i])
    }
}

/// Parts lifted alike, close together: one arrow.
#[derive(Debug, Clone, PartialEq)]
pub struct LiftGroup {
    pub parts: Vec<PartInstanceId>,
    /// Unit: the way the parts are lifted, away from where they go.
    pub way: Vec3,
    /// How far, LDU.
    pub distance: f32,
    /// Their box where they go.
    pub seat: Aabb,
    /// World LDU: the arrow, from the lifted parts to their place.
    pub arrow: (Vec3, Vec3),
}

impl LiftGroup {
    pub fn offset(&self) -> Vec3 {
        self.way * self.distance
    }

    /// Their box lifted.
    pub fn lifted(&self) -> Aabb {
        shifted(self.seat, self.offset())
    }
}

/// What the automatic lift makes of one part, before any word on it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AutoLift {
    pub part: PartInstanceId,
    pub way: Vec3,
    pub distance: f32,
    /// Something already built holds it by a connector; otherwise it is
    /// lifted straight up for want of anything better.
    pub held: bool,
}

/// A step's new parts lifted out.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct StepLift {
    /// Each lifted part's move, world LDU.
    pub offsets: BTreeMap<PartInstanceId, Vec3>,
    pub groups: Vec<LiftGroup>,
    /// Every new part's automatic lift, in id order: what the step's
    /// properties show next to the builder's word on it.
    pub auto: Vec<AutoLift>,
}

impl StepLift {
    pub fn is_empty(&self) -> bool {
        self.offsets.is_empty()
    }

    pub fn offset(&self, id: PartInstanceId) -> Option<Vec3> {
        self.offsets.get(&id).copied()
    }
}

fn shifted(b: Aabb, by: Vec3) -> Aabb {
    Aabb {
        min: [b.min[0] + by.x, b.min[1] + by.y, b.min[2] + by.z],
        max: [b.max[0] + by.x, b.max[1] + by.y, b.max[2] + by.z],
    }
}

fn union(a: Aabb, b: Aabb) -> Aabb {
    Aabb {
        min: [a.min[0].min(b.min[0]), a.min[1].min(b.min[1]), a.min[2].min(b.min[2])],
        max: [a.max[0].max(b.max[0]), a.max[1].max(b.max[1]), a.max[2].max(b.max[2])],
    }
}

fn centre(b: Aabb) -> Vec3 {
    Vec3::from(b.center())
}

/// How deep a box is along a way.
fn depth(b: Aabb, way: Vec3) -> f32 {
    let size = Vec3::from(b.max) - Vec3::from(b.min);
    size.x * way.x.abs() + size.y * way.y.abs() + size.z * way.z.abs()
}

/// Whether two boxes come within `margin` of each other.
fn near(a: Aabb, b: Aabb, margin: f32) -> bool {
    (0..3).all(|k| a.min[k] <= b.max[k] + margin && b.min[k] <= a.max[k] + margin)
}

/// How far a piece this deep along its way is lifted: clear of where it
/// goes, and a brick more.
pub fn auto_distance(depth: f32) -> f32 {
    (depth + BRICK).clamp(MIN_LIFT, MAX_LIFT)
}

/// The way a new part goes on along one join to a built one.
fn way_on(join: &Join, new: PartInstanceId, new_box: Aabb, built_box: Aabb) -> Vec3 {
    let axis = join.axis;
    if !join.line {
        // Out of the stud's part: the part on the studs comes from beyond
        // them, the part whose studs they are from behind.
        return if join.b == new { axis } else { -axis };
    }
    // A line: from the side of the built part the new one is on.
    let off = (centre(new_box) - centre(built_box)).dot(axis);
    let off = if off.abs() > 0.5 { off } else { (centre(new_box) - join.at).dot(axis) };
    if off.abs() > 0.5 {
        return axis * off.signum();
    }
    // Square in the middle: up if the line has any up in it, otherwise
    // the way of its largest part, so the answer never depends on how the
    // connector happened to be written.
    let pick = if axis.y.abs() > 1e-3 {
        axis.y
    } else if axis.x.abs() >= axis.z.abs() {
        axis.x
    } else {
        axis.z
    };
    axis * pick.signum()
}

/// The way most of `ways` agree on: ways within about 11° count as one,
/// the most-agreed wins, a tie goes to the one most up and then to the
/// first. `None` when there are none.
fn consensus(ways: &[Vec3]) -> Option<Vec3> {
    let mut buckets: Vec<(Vec3, usize)> = Vec::new();
    for w in ways {
        match buckets.iter_mut().find(|(b, _)| b.dot(*w) >= SAME_WAY) {
            Some((_, n)) => *n += 1,
            None => buckets.push((*w, 1)),
        }
    }
    let mut best: Option<(Vec3, usize)> = None;
    for (w, n) in buckets {
        let better = match best {
            None => true,
            Some((bw, bn)) => n > bn || (n == bn && w.y > bw.y + 1e-3),
        };
        if better {
            best = Some((w, n));
        }
    }
    best.map(|(w, _)| snap(w))
}

/// A way within a hair of a world axis is that axis, so two pieces on the
/// same studs agree exactly.
fn snap(w: Vec3) -> Vec3 {
    let a = w.abs();
    let (k, v) = if a.x >= a.y && a.x >= a.z {
        (0, w.x)
    } else if a.y >= a.z {
        (1, w.y)
    } else {
        (2, w.z)
    };
    if v.abs() >= 0.9995 {
        let mut out = Vec3::ZERO;
        out[k] = v.signum();
        out
    } else {
        w.normalize_or(Vec3::Y)
    }
}

/// Union-find over indices.
fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

fn join(parent: &mut [usize], a: usize, b: usize) {
    let (ra, rb) = (find(parent, a), find(parent, b));
    if ra != rb {
        let (lo, hi) = if ra < rb { (ra, rb) } else { (rb, ra) };
        parent[hi] = lo;
    }
}

/// A model read once for lifting any of its steps: each part's box and
/// place in the build, the parts of each step, and the box of everything
/// built through each step. Lifting a step with it costs what the step
/// adds, not the whole model, so a document's every step can be asked
/// about at once.
#[derive(Debug, Clone, Default)]
pub struct LiftIndex {
    /// A part's place in [`Model::as_slice`], by id.
    at: HashMap<PartInstanceId, usize>,
    ids: Vec<PartInstanceId>,
    /// Each part's step's place in the build; `None` for a step gone.
    step_of: Vec<Option<usize>>,
    boxes: Vec<Aabb>,
    by_step: Vec<Vec<usize>>,
    /// The box of every part built through each step, and of the parts
    /// whose step is gone, which a picture shows whatever its step.
    through: Vec<Option<Aabb>>,
    stray: Option<Aabb>,
}

impl LiftIndex {
    pub fn new(model: &Model, aabb: &dyn Fn(&PartInstance) -> Aabb) -> Self {
        let order: HashMap<StepId, usize> = model.steps().iter().enumerate().map(|(i, s)| (s.id, i)).collect();
        let parts = model.as_slice();
        let mut out = Self {
            at: HashMap::with_capacity(parts.len()),
            ids: Vec::with_capacity(parts.len()),
            step_of: Vec::with_capacity(parts.len()),
            boxes: Vec::with_capacity(parts.len()),
            by_step: vec![Vec::new(); model.steps().len()],
            through: Vec::new(),
            stray: None,
        };
        let mut each: Vec<Option<Aabb>> = vec![None; model.steps().len()];
        for (k, inst) in parts.iter().enumerate() {
            let b = aabb(inst);
            let step = order.get(&inst.step).copied();
            out.at.insert(inst.id, k);
            out.ids.push(inst.id);
            out.step_of.push(step);
            out.boxes.push(b);
            match step {
                Some(s) => {
                    out.by_step[s].push(k);
                    each[s] = Some(each[s].map_or(b, |e| union(e, b)));
                }
                None => out.stray = Some(out.stray.map_or(b, |e| union(e, b))),
            }
        }
        let mut acc = out.stray;
        for e in each {
            if let Some(e) = e {
                acc = Some(acc.map_or(e, |a| union(a, e)));
            }
            out.through.push(acc);
        }
        out
    }

    /// The box a step's picture frames: everything built before it, what
    /// it adds where its lift puts it, and any part whose step is gone.
    pub fn bounds_through(&self, step: usize, lift: &StepLift) -> Option<Aabb> {
        let mut acc = if step == 0 { self.stray } else { self.through.get(step - 1).copied().flatten() };
        for k in self.by_step.get(step).into_iter().flatten() {
            let b = self.boxes[*k];
            let b = lift.offset(self.ids[*k]).map_or(b, |o| shifted(b, o));
            acc = Some(acc.map_or(b, |a| union(a, b)));
        }
        acc
    }
}

/// Lift a step's new parts out. See the module notes.
///
/// `aabb` is a part's box in world LDU; `words` are the builder's on any
/// parts (others are ignored). A step whose model has nothing built before
/// it lifts nothing: there is nothing to lift it off.
pub fn lift_step(
    model: &Model,
    step: StepId,
    joins: &Joins,
    words: &[PartLift],
    aabb: &dyn Fn(&PartInstance) -> Aabb,
) -> StepLift {
    lift_step_in(model, &LiftIndex::new(model, aabb), step, joins, words)
}

/// The same, with the model read once already.
pub fn lift_step_in(model: &Model, index: &LiftIndex, step: StepId, joins: &Joins, words: &[PartLift]) -> StepLift {
    let Some(at) = model.step_index(step) else { return StepLift::default() };
    let parts = model.as_slice();
    let Some(mine) = index.by_step.get(at) else { return StepLift::default() };
    if mine.is_empty() || index.by_step[..at].iter().all(Vec::is_empty) || parts.len() != index.ids.len() {
        return StepLift::default();
    }
    let mut new: Vec<&PartInstance> = mine.iter().map(|k| &parts[*k]).collect();
    new.sort_by_key(|i| i.id);
    let boxes: HashMap<PartInstanceId, Aabb> = mine.iter().map(|k| (index.ids[*k], index.boxes[*k])).collect();
    let built = |id: PartInstanceId| -> Option<Aabb> {
        let k = *index.at.get(&id)?;
        index.step_of[k].is_some_and(|s| s < at).then_some(index.boxes[k])
    };
    let index: HashMap<PartInstanceId, usize> = new.iter().enumerate().map(|(i, p)| (p.id, i)).collect();

    // Pieces: new parts joined to each other. And each part's ways on, from
    // its joins to what is built.
    let mut parent: Vec<usize> = (0..new.len()).collect();
    let mut ways: Vec<Vec<Vec3>> = vec![Vec::new(); new.len()];
    for (i, inst) in new.iter().enumerate() {
        for j in joins.of_part(inst.id) {
            let other = if j.a == inst.id { j.b } else { j.a };
            if other == inst.id {
                continue;
            }
            if let Some(k) = index.get(&other) {
                join(&mut parent, i, *k);
                continue;
            }
            if let Some(other_box) = built(other) {
                ways[i].push(way_on(j, inst.id, boxes[&inst.id], other_box));
            }
        }
    }
    let mut pieces: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for i in 0..new.len() {
        let root = find(&mut parent, i);
        pieces.entry(root).or_default().push(i);
    }

    // Each piece's way and distance, then each part's with the builder's
    // word on it.
    let words: HashMap<PartInstanceId, &PartLift> = words.iter().map(|w| (w.part, w)).collect();
    let mut auto = Vec::with_capacity(new.len());
    let mut moves: Vec<Option<(Vec3, f32)>> = vec![None; new.len()];
    for members in pieces.values() {
        let all: Vec<Vec3> = members.iter().flat_map(|i| ways[*i].iter().copied()).collect();
        let held = !all.is_empty();
        let way = consensus(&all).unwrap_or(Vec3::Y);
        let seat = members.iter().map(|i| boxes[&new[*i].id]).reduce(union).expect("a piece has a part");
        let distance = auto_distance(depth(seat, way));
        for i in members {
            let id = new[*i].id;
            auto.push(AutoLift { part: id, way, distance, held });
            let word = words.get(&id);
            if word.is_some_and(|w| w.stay) {
                continue;
            }
            let way = if word.is_some_and(|w| w.flip) { -way } else { way };
            let distance = word
                .and_then(|w| w.distance)
                .map_or(distance, |d| d.clamp(*LIFT_RANGE.start(), *LIFT_RANGE.end()));
            moves[*i] = Some((way, distance));
        }
    }
    auto.sort_by_key(|a| a.part);

    // Groups: parts moved alike, close together.
    let mut parent: Vec<usize> = (0..new.len()).collect();
    for a in 0..new.len() {
        let Some((wa, da)) = moves[a] else { continue };
        for b in a + 1..new.len() {
            let Some((wb, db)) = moves[b] else { continue };
            let alike = wa.dot(wb) >= 0.9999 && (da - db).abs() < 0.01;
            if alike && (find(&mut parent, a) == find(&mut parent, b) || near(boxes[&new[a].id], boxes[&new[b].id], NEAR)) {
                join(&mut parent, a, b);
            }
        }
    }
    let mut grouped: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    for (i, m) in moves.iter().enumerate() {
        if m.is_some() {
            let root = find(&mut parent, i);
            grouped.entry(root).or_default().push(i);
        }
    }

    let mut out = StepLift { auto, ..StepLift::default() };
    for members in grouped.values() {
        let (way, distance) = moves[members[0]].expect("only moved parts are grouped");
        let parts: Vec<PartInstanceId> = members.iter().map(|i| new[*i].id).collect();
        let seat = parts.iter().map(|id| boxes[id]).reduce(union).expect("a group has a part");
        for id in &parts {
            out.offsets.insert(*id, way * distance);
        }
        out.groups.push(LiftGroup { arrow: arrow(seat, way, distance), parts, way, distance, seat });
    }
    out
}

/// A group's arrow, in world LDU: across the gap between the lifted parts
/// and their place, a little short of both. A gap too small to hold one (a
/// long part held to the most an automatic lift goes, a short lift asked
/// for) gets it from the lifted parts' middle, most of the lift long.
fn arrow(seat: Aabb, way: Vec3, distance: f32) -> (Vec3, Vec3) {
    let c = centre(seat);
    let half = depth(seat, way) / 2.0;
    let gap = distance - 2.0 * half;
    if gap >= 12.0 {
        let inset = gap * 0.15;
        (c + way * (distance - half - inset), c + way * (half + inset))
    } else {
        (c + way * distance, c + way * (distance * 0.3))
    }
}

impl super::InstructionDocument {
    /// Whether a block draws its step's new parts lifted out: a step block
    /// that says so, or that says nothing in a document that does — and
    /// whose picture is on the page.
    pub fn lifts(&self, block: &super::PageBlock) -> bool {
        matches!(block.kind, super::BlockKind::Step { .. })
            && !block.style.hide_picture
            && block.style.lift.unwrap_or(self.styles.lift_new)
    }

    /// The builder's word on a part's lift: the automatic lift if none.
    pub fn part_lift(&self, part: PartInstanceId) -> PartLift {
        self.lifts.iter().find(|l| l.part == part).copied().unwrap_or_else(|| PartLift::auto(part))
    }

    /// Give a part's lift; a word that says nothing the automatic lift does
    /// not is dropped rather than kept.
    pub fn set_part_lift(&mut self, word: PartLift) {
        self.lifts.retain(|l| l.part != word.part);
        if !word.is_auto() {
            let at = self.lifts.partition_point(|l| l.part < word.part);
            self.lifts.insert(at, word);
        }
    }

    /// The builder's words on the parts a step adds.
    pub fn lift_words(&self, model: &Model, step: StepId) -> Vec<PartLift> {
        if self.lifts.is_empty() {
            return Vec::new();
        }
        let ids: std::collections::HashSet<PartInstanceId> = model.parts_in_step(step).map(|p| p.id).collect();
        self.lifts.iter().filter(|l| ids.contains(&l.part)).copied().collect()
    }

    /// What a block's picture is filed under as far as lifting goes: 0
    /// when it lifts nothing, otherwise one number for the rules and the
    /// builder's words on the step's parts, so a picture is drawn again
    /// when either changes and kept when neither does.
    pub fn lift_key(&self, model: &Model, block: &super::PageBlock) -> u64 {
        let super::BlockKind::Step { step } = block.kind else { return 0 };
        if !self.lifts(block) {
            return 0;
        }
        lift_key_of(&self.lift_words(model, step))
    }

    /// The builder's words, by the step of the part each is on: one pass
    /// over the model for a page of steps rather than one a step.
    pub fn lift_words_by_step(&self, model: &Model) -> HashMap<StepId, Vec<PartLift>> {
        let mut out: HashMap<StepId, Vec<PartLift>> = HashMap::new();
        if self.lifts.is_empty() {
            return out;
        }
        let steps: HashMap<PartInstanceId, StepId> = model.iter().map(|p| (p.id, p.step)).collect();
        for word in &self.lifts {
            if let Some(step) = steps.get(&word.part) {
                out.entry(*step).or_default().push(*word);
            }
        }
        out
    }
}

/// The number a lift with these words is filed under. Never 0.
pub fn lift_key_of(words: &[PartLift]) -> u64 {
    let mut ids = vec![LIFT_RULES];
    for w in words {
        ids.extend([
            w.part.0,
            u64::from(w.flip) | u64::from(w.stay) << 1 | u64::from(w.distance.is_some()) << 2,
            u64::from(w.distance.unwrap_or(0.0).to_bits()),
        ]);
    }
    super::digest(&ids).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartId, PartInstanceId as Id, Pos};

    /// A box `w` × `h` × `d` LDU with its least corner at `at`.
    fn boxed(at: [f32; 3], size: [f32; 3]) -> Aabb {
        Aabb { min: at, max: [at[0] + size[0], at[1] + size[1], at[2] + size[2]] }
    }

    /// Parts in steps, each with its box given by hand.
    struct Fixture {
        model: Model,
        boxes: HashMap<Id, Aabb>,
        steps: usize,
    }

    impl Fixture {
        fn new() -> Self {
            Self { model: Model::new(), boxes: HashMap::new(), steps: 0 }
        }

        fn step(&mut self) -> StepId {
            self.steps += 1;
            if self.steps == 1 { self.model.first_step() } else { self.model.add_step("") }
        }

        fn part(&mut self, step: StepId, at: [f32; 3], size: [f32; 3]) -> Id {
            let id = Id(self.model.next_instance_id());
            let inst = PartInstance::on_grid(id, PartId(0), 4, Pos::new(0, 0, 0), Orientation::IDENTITY, step);
            self.model.insert(inst);
            self.boxes.insert(id, boxed(at, size));
            id
        }

        fn lift(&self, step: StepId, joins: &Joins, words: &[PartLift]) -> StepLift {
            let boxes = self.boxes.clone();
            lift_step(&self.model, step, joins, words, &move |i: &PartInstance| boxes[&i.id])
        }
    }

    fn stud(a: Id, b: Id, at: [f32; 3]) -> Join {
        Join { a, b, axis: Vec3::Y, line: false, at: Vec3::from(at) }
    }

    fn close(a: Vec3, b: Vec3) -> bool {
        (a - b).length() < 1e-3
    }

    #[test]
    fn a_part_on_studs_is_lifted_up_and_one_under_them_down() {
        let mut f = Fixture::new();
        let s0 = f.step();
        let base = f.part(s0, [0.0, 0.0, 0.0], [40.0, 8.0, 40.0]);
        let s1 = f.step();
        let top = f.part(s1, [0.0, 8.0, 0.0], [40.0, 8.0, 40.0]);
        let under = f.part(s1, [0.0, -8.0, 0.0], [40.0, 8.0, 40.0]);
        // The base's studs go into `top`; `under`'s studs go into the base.
        let joins = Joins::new(vec![stud(base, top, [10.0, 8.0, 10.0]), stud(under, base, [10.0, 0.0, 10.0])]);
        let lift = f.lift(s1, &joins, &[]);
        assert!(close(lift.offset(top).unwrap().normalize(), Vec3::Y), "{lift:?}");
        assert!(close(lift.offset(under).unwrap().normalize(), -Vec3::Y));
        // A plate's depth and a brick, held to a brick and a half.
        assert_eq!(lift.offset(top).unwrap().length(), MIN_LIFT);
        assert_eq!(lift.groups.len(), 2, "two ways, two arrows");
        assert!(lift.auto.iter().all(|a| a.held));
        // The arrow runs from above the lifted part down to its place.
        let g = lift.groups.iter().find(|g| g.parts == vec![top]).unwrap();
        assert!(g.arrow.0.y > g.arrow.1.y && g.arrow.1.y >= 16.0);
        // The picture frames the base and both lifted plates.
        let boxes = f.boxes.clone();
        let index = LiftIndex::new(&f.model, &move |i: &PartInstance| boxes[&i.id]);
        let framed = index.bounds_through(1, &lift).unwrap();
        assert_eq!((framed.min[1], framed.max[1]), (-8.0 - MIN_LIFT, 16.0 + MIN_LIFT));
        assert_eq!(index.bounds_through(0, &StepLift::default()).unwrap().max[1], 8.0, "the first step is the base alone");
    }

    #[test]
    fn a_pin_in_a_side_hole_comes_out_sideways_from_the_side_it_is_on() {
        let mut f = Fixture::new();
        let s0 = f.step();
        let beam = f.part(s0, [0.0, 0.0, 0.0], [20.0, 24.0, 120.0]);
        let s1 = f.step();
        // The pin stands half out of the beam's +x face.
        let pin = f.part(s1, [10.0, 6.0, 50.0], [40.0, 12.0, 12.0]);
        let line = Join { a: pin, b: beam, axis: -Vec3::X, line: true, at: Vec3::new(10.0, 12.0, 56.0) };
        let lift = f.lift(s1, &Joins::new(vec![line]), &[]);
        let off = lift.offset(pin).unwrap();
        assert!(close(off.normalize(), Vec3::X), "{off:?}");
        // Its length along the way and a brick.
        assert_eq!(off.length(), 64.0);
    }

    #[test]
    fn new_parts_joined_to_each_other_go_on_as_one_piece() {
        let mut f = Fixture::new();
        let s0 = f.step();
        let base = f.part(s0, [0.0, 0.0, 0.0], [80.0, 8.0, 40.0]);
        let s1 = f.step();
        let plate = f.part(s1, [0.0, 8.0, 0.0], [80.0, 8.0, 40.0]);
        // A brick on the new plate, held by nothing built: it goes with it.
        let brick = f.part(s1, [0.0, 16.0, 0.0], [40.0, 24.0, 40.0]);
        let joins = Joins::new(vec![stud(base, plate, [10.0, 8.0, 10.0]), stud(plate, brick, [10.0, 16.0, 10.0])]);
        let lift = f.lift(s1, &joins, &[]);
        assert_eq!(lift.groups.len(), 1, "{lift:?}");
        assert_eq!(lift.offset(plate), lift.offset(brick));
        // Deep enough for both together: 32 and a brick.
        assert_eq!(lift.offset(plate).unwrap(), Vec3::new(0.0, 56.0, 0.0));
        let auto = lift.auto.iter().find(|a| a.part == brick).unwrap();
        assert!(auto.held, "held through the piece it is in");
    }

    #[test]
    fn side_by_side_parts_lifted_alike_share_an_arrow_and_far_ones_do_not() {
        let mut f = Fixture::new();
        let s0 = f.step();
        let base = f.part(s0, [0.0, 0.0, 0.0], [400.0, 8.0, 40.0]);
        let s1 = f.step();
        let a = f.part(s1, [0.0, 8.0, 0.0], [20.0, 8.0, 20.0]);
        let b = f.part(s1, [20.0, 8.0, 0.0], [20.0, 8.0, 20.0]);
        let far = f.part(s1, [360.0, 8.0, 0.0], [20.0, 8.0, 20.0]);
        let joins = Joins::new(vec![stud(base, a, [10.0, 8.0, 10.0]), stud(base, b, [30.0, 8.0, 10.0]), stud(base, far, [370.0, 8.0, 10.0])]);
        let lift = f.lift(s1, &joins, &[]);
        let groups: Vec<Vec<Id>> = lift.groups.iter().map(|g| g.parts.clone()).collect();
        assert_eq!(groups, vec![vec![a, b], vec![far]]);
    }

    #[test]
    fn a_word_on_a_part_flips_it_sets_its_distance_or_keeps_it_in_place() {
        let mut f = Fixture::new();
        let s0 = f.step();
        let base = f.part(s0, [0.0, 0.0, 0.0], [200.0, 8.0, 40.0]);
        let s1 = f.step();
        let a = f.part(s1, [0.0, 8.0, 0.0], [20.0, 8.0, 20.0]);
        let b = f.part(s1, [100.0, 8.0, 0.0], [20.0, 8.0, 20.0]);
        let c = f.part(s1, [180.0, 8.0, 0.0], [20.0, 8.0, 20.0]);
        let joins = Joins::new(vec![stud(base, a, [10.0, 8.0, 10.0]), stud(base, b, [110.0, 8.0, 10.0]), stud(base, c, [190.0, 8.0, 10.0])]);
        let words = [
            PartLift { flip: true, ..PartLift::auto(a) },
            PartLift { distance: Some(80.0), ..PartLift::auto(b) },
            PartLift { stay: true, ..PartLift::auto(c) },
        ];
        let lift = f.lift(s1, &joins, &words);
        assert_eq!(lift.offset(a), Some(Vec3::new(0.0, -MIN_LIFT, 0.0)));
        assert_eq!(lift.offset(b), Some(Vec3::new(0.0, 80.0, 0.0)));
        assert_eq!(lift.offset(c), None);
        assert_eq!(lift.groups.len(), 2);
        // The automatic answer is still there to show beside the word.
        assert_eq!(lift.auto.len(), 3);
        assert!(lift.auto.iter().all(|x| x.way == Vec3::Y));
    }

    #[test]
    fn a_part_nothing_holds_goes_up_and_the_first_step_lifts_nothing() {
        let mut f = Fixture::new();
        let s0 = f.step();
        let first = f.part(s0, [0.0, 0.0, 0.0], [40.0, 8.0, 40.0]);
        let s1 = f.step();
        let loose = f.part(s1, [100.0, 0.0, 0.0], [40.0, 24.0, 40.0]);
        let joins = Joins::new(Vec::new());
        assert!(f.lift(s0, &joins, &[]).is_empty(), "nothing built to lift {first:?} off");
        let lift = f.lift(s1, &joins, &[]);
        assert_eq!(lift.offset(loose), Some(Vec3::new(0.0, 48.0, 0.0)));
        assert!(!lift.auto[0].held);
    }

    #[test]
    fn most_joins_decide_and_a_tie_goes_up() {
        assert_eq!(consensus(&[Vec3::X, Vec3::Y, Vec3::X]), Some(Vec3::X));
        assert_eq!(consensus(&[Vec3::X, Vec3::Y]), Some(Vec3::Y));
        assert_eq!(consensus(&[]), None);
        assert_eq!(snap(Vec3::new(0.0001, 0.99999, 0.0)), Vec3::Y);
    }

    #[test]
    fn words_are_kept_in_id_order_and_dropped_when_they_say_nothing() {
        let model = Model::new();
        let mut doc = crate::instructions::InstructionDocument::blank(&model);
        doc.set_part_lift(PartLift { flip: true, ..PartLift::auto(Id(9)) });
        doc.set_part_lift(PartLift { stay: true, ..PartLift::auto(Id(3)) });
        assert_eq!(doc.lifts.iter().map(|l| l.part.0).collect::<Vec<_>>(), vec![3, 9]);
        doc.set_part_lift(PartLift::auto(Id(9)));
        assert_eq!(doc.lifts.len(), 1);
        assert!(doc.part_lift(Id(3)).stay && doc.part_lift(Id(9)).is_auto());
        // The key moves with a word and never lands on "off".
        let a = lift_key_of(&[]);
        let b = lift_key_of(&[PartLift { distance: Some(40.0), ..PartLift::auto(Id(3)) }]);
        assert!(a != 0 && b != 0 && a != b);
    }

    #[test]
    fn the_switches_and_words_survive_json_a_relayout_and_an_update() {
        use crate::instructions::{create_from_steps, BlockKind, InstructionDocument, Template};
        let mut model = Model::new();
        let mut parts = Vec::new();
        for s in 0..3 {
            let step = if s == 0 { model.first_step() } else { model.add_step(format!("Step {}", s + 1)) };
            for p in 0..2 {
                let id = model.allocate_id();
                model.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(s * 4, p * 3, 0), Orientation::IDENTITY, step));
                parts.push((id, step));
            }
        }
        let second = model.steps()[1].id;
        let (worded, third) = parts[4];
        let mut doc = create_from_steps(&model, Template::TwoPerPage);
        // Nothing lifted until asked: a new document, and one from before.
        assert!(!doc.styles.lift_new && doc.lifts.is_empty());
        let json = serde_json::to_string(&doc).unwrap();
        assert!(!json.contains("lift"), "nothing written while nothing is lifted: {json}");

        doc.styles.lift_new = true;
        let block = doc.pages.iter_mut().flat_map(|p| &mut p.blocks).find(|b| b.kind == BlockKind::Step { step: second }).unwrap();
        block.style.lift = Some(false);
        doc.set_part_lift(PartLift { distance: Some(60.0), flip: true, ..PartLift::auto(worded) });
        let key = |doc: &InstructionDocument, step: StepId| {
            let block = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.kind == BlockKind::Step { step }).unwrap();
            doc.lift_key(&model, block)
        };
        let before = (key(&doc, model.first_step()), key(&doc, second), key(&doc, third));
        assert!(before.0 != 0 && before.1 == 0 && before.2 != 0 && before.0 != before.2, "{before:?}");

        let back: InstructionDocument = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        assert_eq!(back, doc);

        // Cut again: the block that said no still does, and the word stays.
        doc.relayout(&model, Template::OnePerPage);
        assert_eq!((key(&doc, model.first_step()), key(&doc, second), key(&doc, third)), before);
        assert_eq!(doc.part_lift(worded).distance, Some(60.0));

        // The part goes: Update document lets its word go with it.
        model.remove(worded);
        doc.relink(&model, 0);
        assert!(doc.lifts.is_empty());
    }
}
