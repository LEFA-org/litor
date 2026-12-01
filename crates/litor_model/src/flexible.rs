//! Flexible parts: a hose, a cable, a string, a band — read as one.
//!
//! A model file has no flexible part in it. It has the pieces some tool cut
//! one into: an LSynth block (`0 SYNTH BEGIN` … `0 SYNTH END`) with the
//! segments it generated between its control points, or a plain run of
//! segment parts — LDraw's `~` numbers, which are no part on their own. Read
//! as they are, those are dozens of parts: one click takes one segment, a
//! move tears the hose, and the parts list counts every slice.
//!
//! A [`Flexible`] puts them back together **without changing them**. The
//! segments stay ordinary parts, where the file put them, drawn, weighed and
//! collided like any other; the flexible names them as one thing, and keeps
//! the lines they came from so the file they go back out as says what it
//! said. Their shape is not edited here (§18: shape kept, not simulated);
//! the control points and the ends are kept for when it is.
//!
//! **A flexible is never pruned.** Deleting its segments leaves it with no
//! member in the model, which is what an undo needs to find it again; every
//! reader asks about the members that are there.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::{Model, PartInstanceId, Transform};

/// Stable flexible-part id. Never reused, like the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct FlexibleId(pub u32);

/// What a flexible part is, as far as a label goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum FlexKind {
    #[default]
    Hose,
    Cable,
    Axle,
    String,
    Band,
    Chain,
    Tread,
}

impl FlexKind {
    /// "Flexible hose", as the inspector names it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Hose => "Flexible hose",
            Self::Cable => "Flexible cable",
            Self::Axle => "Flexible axle",
            Self::String => "String",
            Self::Band => "Rubber band",
            Self::Chain => "Chain",
            Self::Tread => "Tread",
        }
    }
}

/// One line of the file a flexible part was read from, in the model's frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum SourceLine {
    /// Written as it is: a meta line, a control point, a segment no library
    /// here has. Moved with the flexible when it has been moved.
    Text(String),
    /// The line a part in the model came from. Written as it was while the
    /// part is where and what that line says; otherwise from the part.
    Part { id: PartInstanceId, line: String },
}

/// A flexible part. See the module comment.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Flexible {
    pub id: FlexibleId,
    /// What the file calls it: an LSynth type (`TECHNIC_RIBBED_HOSE`), or
    /// the kind of segment a plain run is made of (`Ribbed hose`).
    pub name: String,
    pub kind: FlexKind,
    /// The colour it was written in.
    pub color: u16,
    /// The segments, in the order the file has them: one end to the other.
    pub members: Vec<PartInstanceId>,
    /// Parts inside its block that are not of it — the pulleys a band is
    /// wrapped round. They stay parts of their own; kept so the block goes
    /// back out around them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub holds: Vec<PartInstanceId>,
    /// Its control points — where the tool that made it was told it goes —
    /// relative to the first member, so they move with it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub controls: Vec<Transform>,
    /// Which of `controls` are locked, by index: a locked point stays where
    /// it is when an end is moved. Never in a model file;
    /// a project keeps it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<usize>,
    /// How long it is, in LDU, along its segments as read.
    pub length_ldu: f32,
    /// The part it is sold as, when the file it came from says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub element: Option<String>,
    /// Segments the file has that no library here does: in `source`, not in
    /// the model.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub absent: u32,
    /// The lines it was read from, for writing it back.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub source: Vec<SourceLine>,
}

fn is_zero(n: &u32) -> bool {
    *n == 0
}

/// How long a run of segments is, in LDU, from where each one stands.
///
/// The gaps between their origins, and one more of the average gap for the
/// last segment's own length: `n` segments spaced `L` apart are `n × L` long.
/// One segment is as long as nothing here can say.
pub fn run_length(origins: &[glam::Vec3]) -> f32 {
    if origins.len() < 2 {
        return 0.0;
    }
    let gaps: f32 = origins.windows(2).map(|w| w[0].distance(w[1])).sum();
    gaps * origins.len() as f32 / (origins.len() - 1) as f32
}

impl Flexible {
    /// Its length in whole studs, as a part number gives one: "11L".
    pub fn studs(&self) -> u32 {
        (self.length_ldu / crate::LDU_PER_STUD).round().max(0.0) as u32
    }

    /// The segments it is made of, counting those no library here has.
    pub fn segments(&self) -> usize {
        self.members.len() + self.absent as usize
    }

    /// Its first and last member: the ends a hose is plugged in by.
    pub fn ends(&self) -> Vec<PartInstanceId> {
        match self.members.as_slice() {
            [] => Vec::new(),
            [one] => vec![*one],
            [first, .., last] => vec![*first, *last],
        }
    }
}

/// What a part is to the flexible part it belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Role {
    /// A segment.
    Member,
    /// A segment at one end.
    End,
    /// A part its block is built round, not of it.
    Held,
}

/// Every part a flexible part has, by id, for questions asked per pair.
#[derive(Debug, Clone, Default)]
pub struct FlexIndex {
    of: HashMap<PartInstanceId, (FlexibleId, Role)>,
}

impl FlexIndex {
    pub fn is_empty(&self) -> bool {
        self.of.is_empty()
    }

    /// The flexible part a part is a segment of, if any.
    pub fn member_of(&self, part: PartInstanceId) -> Option<FlexibleId> {
        self.of.get(&part).filter(|(_, r)| *r != Role::Held).map(|(f, _)| *f)
    }

    pub fn role(&self, part: PartInstanceId) -> Option<(FlexibleId, Role)> {
        self.of.get(&part).copied()
    }

    /// Whether two parts are pieces of the same flexible part: two of its
    /// segments, or a segment and a part it is built round.
    pub fn same(&self, a: PartInstanceId, b: PartInstanceId) -> bool {
        match (self.of.get(&a), self.of.get(&b)) {
            (Some((fa, ra)), Some((fb, rb))) => fa == fb && !(*ra == Role::Held && *rb == Role::Held),
            _ => false,
        }
    }

    /// Whether a part is a segment at one end of a flexible part.
    pub fn is_end(&self, part: PartInstanceId) -> bool {
        self.of.get(&part).is_some_and(|(_, r)| *r == Role::End)
    }

    /// Whether two parts touching is what a flexible part is, rather than
    /// a collision: two of its segments, a segment and a part it is built
    /// round, or an end segment and whatever it is plugged into.
    pub fn exempts(&self, a: PartInstanceId, b: PartInstanceId) -> bool {
        self.same(a, b) || self.is_end(a) || self.is_end(b)
    }
}

impl Model {
    /// Every flexible part, in the order they were read.
    pub fn flexibles(&self) -> &[Flexible] {
        &self.flexibles
    }

    pub fn flexible(&self, id: FlexibleId) -> Option<&Flexible> {
        self.flexibles.iter().find(|f| f.id == id)
    }

    /// The flexible part `part` is a segment of.
    pub fn flexible_of(&self, part: PartInstanceId) -> Option<&Flexible> {
        self.flexibles.iter().find(|f| f.members.contains(&part))
    }

    /// The id the next flexible part will get.
    pub fn next_flexible_id(&self) -> FlexibleId {
        FlexibleId(self.next_flexible)
    }

    /// Put a flexible part in under the next id, which it is given.
    pub fn add_flexible(&mut self, mut flexible: Flexible) -> FlexibleId {
        let id = self.next_flexible_id();
        flexible.id = id;
        self.next_flexible += 1;
        self.flexibles.push(flexible);
        id
    }

    /// Put back a flexible part's record — its control points and lines —
    /// as an edit of its shape or the undo of one has it. The one with the
    /// same id is replaced; one that is not here is left out. Returns whether
    /// it was.
    pub fn replace_flexible(&mut self, flexible: Flexible) -> bool {
        match self.flexibles.iter_mut().find(|f| f.id == flexible.id) {
            Some(slot) => {
                *slot = flexible;
                true
            }
            None => false,
        }
    }

    /// Replace the whole set: loading a project. Ids are kept, and the
    /// counter never goes back.
    pub fn set_flexibles(&mut self, flexibles: Vec<Flexible>) {
        self.next_flexible = flexibles.iter().map(|f| f.id.0 + 1).max().unwrap_or(0).max(self.next_flexible);
        self.flexibles = flexibles;
    }

    /// Its segments that are in the model.
    pub fn flexible_members(&self, id: FlexibleId) -> Vec<PartInstanceId> {
        let Some(f) = self.flexible(id) else { return Vec::new() };
        f.members.iter().copied().filter(|p| self.get(*p).is_some()).collect()
    }

    /// The flexible parts with a segment in the model: the ones there are.
    pub fn live_flexibles(&self) -> impl Iterator<Item = &Flexible> {
        // Nothing to look up in a model with no flexible part, which is most.
        let present: HashSet<PartInstanceId> = if self.flexibles.is_empty() {
            HashSet::new()
        } else {
            self.instances.iter().map(|i| i.id).collect()
        };
        self.flexibles.iter().filter(move |f| f.members.iter().any(|m| present.contains(m)))
    }

    /// `ids`, and every segment of every flexible part one of them is a
    /// segment of: what an edit of one segment means. In the order given,
    /// each flexible's other segments after the first of it.
    pub fn whole(&self, ids: &[PartInstanceId]) -> Vec<PartInstanceId> {
        if self.flexibles.is_empty() {
            return ids.to_vec();
        }
        let mut seen: HashSet<PartInstanceId> = HashSet::new();
        let mut out = Vec::with_capacity(ids.len());
        for id in ids {
            match self.flexible_of(*id) {
                Some(f) => {
                    for m in std::iter::once(id).chain(&f.members) {
                        if self.get(*m).is_some() && seen.insert(*m) {
                            out.push(*m);
                        }
                    }
                }
                None => {
                    if seen.insert(*id) {
                        out.push(*id);
                    }
                }
            }
        }
        out
    }

    /// Who is what to which flexible part.
    pub fn flex_index(&self) -> FlexIndex {
        let mut of = HashMap::new();
        if self.flexibles.is_empty() {
            return FlexIndex { of };
        }
        let present: HashSet<PartInstanceId> = self.instances.iter().map(|i| i.id).collect();
        for f in &self.flexibles {
            for h in &f.holds {
                of.insert(*h, (f.id, Role::Held));
            }
            let live: Vec<PartInstanceId> = f.members.iter().copied().filter(|m| present.contains(m)).collect();
            for m in &live {
                of.insert(*m, (f.id, Role::Member));
            }
            for end in [live.first(), live.last()].into_iter().flatten() {
                of.insert(*end, (f.id, Role::End));
            }
        }
        FlexIndex { of }
    }

    /// How many things a builder would count: every part, a flexible
    /// part's segments as the one thing they are.
    pub fn element_count(&self) -> usize {
        let index = self.flex_index();
        let mut flexes: HashSet<FlexibleId> = HashSet::new();
        let mut loose = 0;
        for inst in &self.instances {
            match index.member_of(inst.id) {
                Some(f) => {
                    flexes.insert(f);
                }
                None => loose += 1,
            }
        }
        loose + flexes.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Orientation, PartId, PartInstance, Pos, StepId};

    fn model_with(n: usize) -> (Model, Vec<PartInstanceId>) {
        let mut m = Model::new();
        let ids = (0..n)
            .map(|i| {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(id, PartId(0), 0, Pos::new(i as i32 * 10, 0, 0), Orientation::IDENTITY, StepId::FIRST));
                id
            })
            .collect();
        (m, ids)
    }

    fn hose(members: &[PartInstanceId]) -> Flexible {
        Flexible {
            id: FlexibleId(0),
            name: "Ribbed hose".into(),
            kind: FlexKind::Hose,
            color: 0,
            members: members.to_vec(),
            holds: Vec::new(),
            controls: Vec::new(),
            locked: Vec::new(),
            length_ldu: 0.0,
            element: None,
            absent: 0,
            source: Vec::new(),
        }
    }

    #[test]
    fn one_segment_stands_for_the_whole() {
        let (mut m, ids) = model_with(5);
        m.add_flexible(hose(&ids[1..4]));
        assert_eq!(m.whole(&[ids[2]]), vec![ids[2], ids[1], ids[3]]);
        assert_eq!(m.whole(&[ids[0], ids[3]]), vec![ids[0], ids[3], ids[1], ids[2]]);
        assert_eq!(m.whole(&[ids[4]]), vec![ids[4]], "a part of no flexible is itself");
        assert_eq!(m.element_count(), 3, "two loose parts and one hose");
    }

    #[test]
    fn a_deleted_hose_waits_for_its_undo() {
        let (mut m, ids) = model_with(3);
        let f = m.add_flexible(hose(&ids));
        let gone: Vec<PartInstance> = ids.iter().map(|id| m.remove(*id).unwrap()).collect();
        assert_eq!(m.live_flexibles().count(), 0);
        assert!(m.flexible_members(f).is_empty());
        for inst in gone {
            m.insert(inst);
        }
        assert_eq!(m.whole(&[ids[0]]).len(), 3, "back as one");
    }

    #[test]
    fn segments_and_their_ends_do_not_collide() {
        let (mut m, ids) = model_with(6);
        m.add_flexible(hose(&ids[0..4]));
        let index = m.flex_index();
        assert!(index.exempts(ids[1], ids[2]), "two segments");
        assert!(index.exempts(ids[3], ids[5]), "an end and what it is plugged into");
        assert!(!index.exempts(ids[1], ids[5]), "the middle of a hose through a brick still counts");
        assert!(!index.exempts(ids[4], ids[5]));
    }

    #[test]
    fn length_counts_the_last_segment_too() {
        let o = |x: f32| glam::Vec3::new(x, 0.0, 0.0);
        assert_eq!(run_length(&[o(0.0), o(10.0), o(20.0)]), 30.0);
        assert_eq!(run_length(&[o(0.0)]), 0.0);
    }
}
