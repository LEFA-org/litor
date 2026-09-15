//! Working out where a model bends.
//!
//! A rig is two things: **segments**, which are groups of parts that move as
//! one, and **joints**, which are the places two segments turn against each
//! other. Auto-rigging is the job of reading both off a model nobody annotated.
//!
//! The joints come from [`litor_parts::joints`] — ball and socket, clip and
//! bar, click hinge, hinge, turntable — paired up where the two parts' geometry
//! actually meets. Two parts of complementary families on opposite sides of the
//! model are not a joint.
//!
//! The segments come from the **connections that cannot move** — a stud in a
//! tube, an axle in an axle hole. That is the principled answer, and the first
//! attempt got it wrong in an instructive way: welding everything whose
//! *boxes* touched produced one segment and zero joints for a 2,664-part
//! model. Boxes touch constantly in a dense build, so the greebling packed
//! around a ball joint always bridged it. A joint is only a joint when it is
//! the one thing holding two groups together, and only the real connectors
//! know that.

use std::collections::{HashMap, HashSet, VecDeque};

use glam::Vec3;
use litor_model::{Aabb, Model, PartId, PartInstanceId};
use litor_parts::joints::{PartJoint, Port, Sex};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SegmentId(pub u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JointId(pub u32);

/// Parts that move as one.
#[derive(Debug, Clone, PartialEq)]
pub struct Segment {
    pub id: SegmentId,
    pub parts: Vec<PartInstanceId>,
}

/// How far a joint may turn, and in what increments.
///
/// The defaults below are **conventions, not measurements.** Nothing in the
/// LDraw library records how far a ball joint swings, and this project has no
/// way to measure it; what it can do is start from what the part family is
/// known for and let a builder correct it. A click hinge really does have
/// sixteen detents in a turn — that is what "click" means — and 22.5° is that
/// number, not a guess.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Limits {
    /// Radians. Applies to every axis a ball turns in.
    pub min: f32,
    pub max: f32,
    /// Radians between the positions a joint will hold, if it ratchets.
    pub step: Option<f32>,
}

impl Limits {
    /// Anything, in either direction.
    pub const FREE: Self = Self { min: -std::f32::consts::PI, max: std::f32::consts::PI, step: None };

    /// What a port turns like before anybody says otherwise.
    pub fn of(port: Port) -> Self {
        let deg = std::f32::consts::PI / 180.0;
        match port {
            // A Joint-8 ball swings in a cone; it does not spin to any angle.
            // Forty-five degrees is the working figure, and a builder who
            // knows better can change it.
            Port::Ball | Port::Socket => Self { min: -45.0 * deg, max: 45.0 * deg, step: None },
            // Sixteen detents in a turn is what a click hinge is.
            Port::Click => Self { min: -std::f32::consts::PI, max: std::f32::consts::PI, step: Some(22.5 * deg) },
            // A clip turns all the way round its bar, and so does a turntable.
            Port::Clip | Port::Bar | Port::Turntable => Self::FREE,
            // Hinges vary too much by part to claim a number for.
            Port::Hinge => Self::FREE,
        }
    }

    /// Hold an angle to what the joint allows.
    pub fn apply(&self, angle: f32) -> f32 {
        let stepped = match self.step {
            Some(step) if step > 0.0 => (angle / step).round() * step,
            _ => angle,
        };
        stepped.clamp(self.min, self.max)
    }

    pub fn is_free(&self) -> bool {
        *self == Self::FREE
    }
}

/// Where two segments turn against each other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Joint {
    pub id: JointId,
    /// The segment nearer the root once the tree is built.
    pub parent: SegmentId,
    /// The segment that moves when this joint turns.
    pub child: SegmentId,
    pub port: Port,
    /// World LDU.
    pub pivot: Vec3,
    /// The axis it turns about. A ball turns about all three, and this is the
    /// one offered first — the line between the two parts' centres, which is
    /// the stalk the ball sits on.
    pub axis: Vec3,
    pub parts: (PartInstanceId, PartInstanceId),
    /// How far it turns. Starts from [`Limits::of`] and can be overridden.
    pub limits: Limits,
    /// `true` when nothing said which half of this joint is the socket, so the
    /// larger side was anchored instead. Worth surfacing: it is the case most
    /// likely to hold the wrong end still.
    pub anchored_by_size: bool,
}

impl Joint {
    /// Whether this joint turns freely in three axes rather than about one.
    pub fn is_ball(self) -> bool {
        self.port.is_ball()
    }
}

/// A model's segments and the joints between them.
#[derive(Debug, Clone, Default)]
pub struct Rig {
    pub segments: Vec<Segment>,
    pub joints: Vec<Joint>,
    /// The segments nothing hangs from — what stays put when a joint turns.
    ///
    /// A list, not one: a model is a forest until every part is joined to
    /// every other by something this understands, and it never is. Each
    /// disconnected piece gets its own root rather than being dropped.
    pub roots: Vec<SegmentId>,
    children: HashMap<SegmentId, Vec<JointId>>,
    of_part: HashMap<PartInstanceId, SegmentId>,
}

impl Rig {
    pub fn segment(&self, id: SegmentId) -> Option<&Segment> {
        self.segments.iter().find(|s| s.id == id)
    }

    pub fn joint(&self, id: JointId) -> Option<&Joint> {
        self.joints.iter().find(|j| j.id == id)
    }

    /// Which segment a part moves with.
    pub fn segment_of(&self, part: PartInstanceId) -> Option<SegmentId> {
        self.of_part.get(&part).copied()
    }

    /// The joints hanging directly off a segment.
    pub fn children_of(&self, id: SegmentId) -> &[JointId] {
        self.children.get(&id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// Every part that moves when a joint turns: the child segment and
    /// everything hanging off it.
    ///
    /// Bounded by the number of segments, so a rig that somehow contained a
    /// cycle cannot spin here.
    pub fn moved_by(&self, joint: JointId) -> Vec<PartInstanceId> {
        let Some(joint) = self.joint(joint) else { return Vec::new() };
        let mut out = Vec::new();
        let mut seen: HashSet<SegmentId> = HashSet::new();
        let mut queue = VecDeque::from([joint.child]);
        while let Some(id) = queue.pop_front() {
            if !seen.insert(id) {
                continue;
            }
            if let Some(segment) = self.segment(id) {
                out.extend(segment.parts.iter().copied());
            }
            for child in self.children_of(id) {
                if let Some(j) = self.joint(*child) {
                    queue.push_back(j.child);
                }
            }
        }
        out.sort_unstable();
        out
    }

    /// Segments in tree order, with their depth, each under its parent.
    pub fn tree(&self) -> Vec<(SegmentId, usize, Option<JointId>)> {
        let mut out = Vec::new();
        let mut seen: HashSet<SegmentId> = HashSet::new();
        let mut stack: Vec<(SegmentId, usize, Option<JointId>)> =
            self.roots.iter().rev().map(|r| (*r, 0usize, None)).collect();
        while let Some((id, depth, via)) = stack.pop() {
            if !seen.insert(id) {
                continue;
            }
            out.push((id, depth, via));
            let mut kids: Vec<JointId> = self.children_of(id).to_vec();
            kids.reverse();
            for joint in kids {
                if let Some(j) = self.joint(joint) {
                    stack.push((j.child, depth + 1, Some(joint)));
                }
            }
        }
        out
    }

    /// Segments holding more than one part, largest first — the ones worth
    /// showing in a list of thousands.
    pub fn significant(&self) -> Vec<&Segment> {
        let mut out: Vec<&Segment> = self.segments.iter().filter(|s| s.parts.len() > 1).collect();
        out.sort_by_key(|s| std::cmp::Reverse(s.parts.len()));
        out
    }
}

/// What rigging needs to know about a part.
pub trait PartShapes {
    fn extent(&self, part: PartId) -> litor_model::Extent;
    fn joint(&self, part: PartId) -> Option<PartJoint>;

    /// The box the part's **geometry** occupies, in part space.
    ///
    /// Not its footprint. A ball joint's whole point is the stalk sticking out
    /// of the plate, and the footprint of "Plate 1 x 2 with Ball Joint-8 on
    /// End" is one plate by two — the ball is not in it. Working out where two
    /// parts meet from boxes that do not contain the features they meet by is
    /// how the pivot ended up somewhere other than the joint.
    fn mesh_box(&self, part: PartId) -> (Vec3, Vec3) {
        let extent = self.extent(part);
        let (lo, hi) = (extent.local_min(), extent.local_max());
        (
            Vec3::new(lo.x as f32, lo.y as f32, lo.z as f32),
            Vec3::new(hi.x as f32, hi.y as f32, hi.z as f32),
        )
    }
}

impl PartShapes for litor_parts::Catalog {
    fn extent(&self, part: PartId) -> litor_model::Extent {
        self.size(part).extent()
    }
    fn joint(&self, part: PartId) -> Option<PartJoint> {
        litor_parts::Catalog::joint(self, part)
    }
    fn mesh_box(&self, part: PartId) -> (Vec3, Vec3) {
        let (lo, hi) = self.mesh(part).bounds();
        (Vec3::from(lo), Vec3::from(hi))
    }
}

/// A part's geometry box, where it is in the world.
#[derive(Debug, Clone, Copy)]
struct Oriented {
    /// Part space → world.
    matrix: glam::Mat4,
    /// World → part space.
    inverse: glam::Mat4,
    lo: Vec3,
    hi: Vec3,
}

impl Oriented {
    /// A point of `other`'s box pulled into this one, as near as it can get.
    fn clamp_into(&self, world: Vec3) -> Vec3 {
        let local = self.inverse.transform_point3(world);
        self.matrix.transform_point3(local.clamp(self.lo, self.hi))
    }

    fn corners(&self) -> [Vec3; 8] {
        let mut out = [Vec3::ZERO; 8];
        for (i, slot) in out.iter_mut().enumerate() {
            *slot = self.matrix.transform_point3(Vec3::new(
                if i & 1 == 0 { self.lo.x } else { self.hi.x },
                if i & 2 == 0 { self.lo.y } else { self.hi.y },
                if i & 4 == 0 { self.lo.z } else { self.hi.z },
            ));
        }
        out
    }

    fn world_aabb(&self) -> Aabb {
        let (mut min, mut max) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for corner in self.corners() {
            min = min.min(corner);
            max = max.max(corner);
        }
        Aabb { min: min.to_array(), max: max.to_array() }
    }
}

/// Whether two parts' geometry actually meets.
///
/// A separating-axis test on the two oriented boxes: if any of the six face
/// directions separates them, they do not touch. It is not the full test —
/// the nine edge-cross axes are left out — so it errs towards saying yes,
/// which for welding is the safe direction: a segment welded that should have
/// bent refuses to bend, where one left apart falls off the model.
fn touching(a: &Oriented, b: &Oriented) -> bool {
    let separated = |frame: &Oriented, other: &Oriented| {
        let corners = other.corners().map(|c| frame.inverse.transform_point3(c));
        (0..3).any(|k| {
            let (lo, hi) = (frame.lo[k], frame.hi[k]);
            corners.iter().all(|c| c[k] < lo) || corners.iter().all(|c| c[k] > hi)
        })
    };
    !separated(a, b) && !separated(b, a)
}

/// Where two parts meet, as nearly as two boxes can say.
///
/// Each part's corners are pulled into the other's box and the results
/// averaged. It is an approximation of the shared region's centre, and a much
/// better one than the middle of two world-aligned boxes: those are drawn
/// around a *rotated* part and are far larger than it, so their overlap is a
/// region neither part is actually in.
fn meeting_point(a: &Oriented, b: &Oriented) -> Vec3 {
    let mut sum = Vec3::ZERO;
    let mut n = 0.0f32;
    for corner in b.corners() {
        sum += a.clamp_into(corner);
        n += 1.0;
    }
    for corner in a.corners() {
        sum += b.clamp_into(corner);
        n += 1.0;
    }
    sum / n
}

fn overlaps(a: &Aabb, b: &Aabb) -> bool {
    (0..3).all(|k| a.min[k] <= b.max[k] && b.min[k] <= a.max[k])
}

/// Which way a joint turns.
///
/// The first version used the line between the two parts' centres, which is
/// not a hinge line and was measured against the real thing: for the clips in
/// the shipped sample it came out all but perpendicular to the bar they grip
/// — a dot product of 0.17 where 1.0 would be right. Turning a clip about
/// that axis swings it through the model instead of around the rod.
///
/// Each family has something measurable instead:
///
/// * **A clip turns about the bar**, and a bar's axis is its own length.
/// * **A hinge and a click** interleave along the hinge line, so the region
///   the two parts share is longest in exactly that direction.
/// * **A turntable** stacks, so the shared region is *thinnest* along the axis
///   it spins about — the opposite rule, for the opposite shape.
/// * **A ball** has no one axis. The stalk it sits on is offered as the roll
///   axis and the panel turns it in three.
fn joint_axis(a: &impl AsPlaced, b: &impl AsPlaced, port_a: Port, port_b: Port) -> Vec3 {
    let overlap_span = |k: usize| {
        (a.box_of().max[k].min(b.box_of().max[k]) - a.box_of().min[k].max(b.box_of().min[k])).abs()
    };
    let extreme = |longest: bool| {
        let spans = [overlap_span(0), overlap_span(1), overlap_span(2)];
        let mut best = 0usize;
        for k in 1..3 {
            let better = if longest { spans[k] > spans[best] } else { spans[k] < spans[best] };
            if better {
                best = k;
            }
        }
        [Vec3::X, Vec3::Y, Vec3::Z][best]
    };

    match (port_a, port_b) {
        (Port::Bar, _) => a.long_axis_of(),
        (_, Port::Bar) => b.long_axis_of(),
        (Port::Turntable, _) => extreme(false),
        (Port::Hinge | Port::Click, _) => extreme(true),
        _ => (Vec3::from(b.box_of().center()) - Vec3::from(a.box_of().center()))
            .normalize_or(Vec3::Y),
    }
}

/// What [`joint_axis`] needs, so the helper can live outside the function that
/// builds the list.
trait AsPlaced {
    fn box_of(&self) -> &Aabb;
    fn long_axis_of(&self) -> Vec3;
}

/// Read a model's segments and joints.
///
/// `welded` is the part pairs held by a connection that cannot move — see
/// [`crate::connect::welded_pairs`]. A part joined to nothing is its own
/// segment, which is the honest answer: this cannot see clips, bars or hinges
/// as connectors, so a part held only by one of those looks loose.
pub fn auto_rig(
    model: &Model,
    parts: &impl PartShapes,
    welded: &[(PartInstanceId, PartInstanceId)],
) -> Rig {
    struct Placed {
        id: PartInstanceId,
        /// The footprint box, which is what collision and welding compare.
        box_: Aabb,
        joint: Option<PartJoint>,
        /// The geometry box, where it is — used for everything about the
        /// joint itself.
        shape: Oriented,
        /// The world box of that, for cheap rejection.
        shape_box: Aabb,
        /// The part's longest dimension, pointing where it points in the
        /// world. A bar's own length is the line a clip turns about, and it
        /// is the one thing about a joint's axis that can be measured rather
        /// than guessed.
        long_axis: Vec3,
    }

    impl AsPlaced for Placed {
        fn box_of(&self) -> &Aabb {
            &self.shape_box
        }
        fn long_axis_of(&self) -> Vec3 {
            self.long_axis
        }
    }

    let placed: Vec<Placed> = model
        .iter()
        .map(|i| {
            let extent = parts.extent(i.part);
            let (lo, hi) = parts.mesh_box(i.part);
            let matrix = glam::Mat4::from_cols_array(&i.transform().to_mat4());
            let shape = Oriented {
                matrix,
                inverse: matrix.inverse(),
                lo: lo.min(hi),
                hi: lo.max(hi),
            };
            // Longest side of the *geometry*, not of the footprint: a bar is
            // a rod and its footprint is a single stud.
            let span = shape.hi - shape.lo;
            let local = if span.x >= span.y && span.x >= span.z {
                Vec3::X
            } else if span.y >= span.z {
                Vec3::Y
            } else {
                Vec3::Z
            };
            Placed {
                id: i.id,
                box_: i.aabb(extent),
                joint: parts.joint(i.part),
                shape_box: shape.world_aabb(),
                shape,
                long_axis: i.transform().transform_vector(local).normalize_or(Vec3::Y),
            }
        })
        .collect();
    if placed.is_empty() {
        return Rig::default();
    }

    // --- joints ------------------------------------------------------------
    // Complementary families whose geometry meets. A ball in Norway and a
    // socket in Spain are not a joint, which is the whole reason the boxes
    // are consulted at all.
    struct RawJoint {
        parts: (PartInstanceId, PartInstanceId),
        port: Port,
        pivot: Vec3,
        axis: Vec3,
        /// Which of `parts` moves: `Some(true)` the first, `Some(false)` the
        /// second, `None` when the description does not say.
        anchor: Option<bool>,
    }
    let mut raw: Vec<RawJoint> = Vec::new();
    for (i, a) in placed.iter().enumerate() {
        let Some(ja) = a.joint else { continue };
        for b in &placed[i + 1..] {
            let Some(jb) = b.joint else { continue };
            if !ja.port.mates_with().contains(&jb.port)
                || !overlaps(&a.shape_box, &b.shape_box)
            {
                continue;
            }
            raw.push(RawJoint {
                parts: (a.id, b.id),
                port: ja.port,
                pivot: meeting_point(&a.shape, &b.shape),
                axis: joint_axis(a, b, ja.port, jb.port),
                // Which side holds still. Only when the two disagree: two
                // sockets touching, or two halves neither of which names
                // itself, settle it by size further down.
                anchor: match (ja.sex, jb.sex) {
                    (Some(Sex::Female), Some(Sex::Male)) => Some(false),
                    (Some(Sex::Male), Some(Sex::Female)) => Some(true),
                    _ => None,
                },
            });
        }
    }

    // --- segments ----------------------------------------------------------
    // Everything touching is welded, except across a joint.
    let index: HashMap<PartInstanceId, usize> =
        placed.iter().enumerate().map(|(i, p)| (p.id, i)).collect();
    let across: HashSet<(usize, usize)> = raw
        .iter()
        .map(|j| {
            let (a, b) = (index[&j.parts.0], index[&j.parts.1]);
            (a.min(b), a.max(b))
        })
        .collect();

    let mut parent: Vec<usize> = (0..placed.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }

    for (a, b) in welded {
        let (Some(&a), Some(&b)) = (index.get(a), index.get(b)) else { continue };
        // A pair that is also a joint stays split: the parts may well have a
        // stud in common as well as a ball, and the ball is what moves.
        if across.contains(&(a.min(b), a.max(b))) {
            continue;
        }
        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
        if ra != rb {
            parent[ra] = rb;
        }
    }

    // A part joined to nothing this understands is not loose in the model —
    // it is held by a clip, a bar or a hinge, none of which is a connector
    // here. Left alone it becomes a one-part segment, and a rig of hundreds of
    // those is no use to anybody: turning a ball joint moved the ball and
    // nothing else, because the ball *was* the segment.
    //
    // So parts that touch are joined, under one rule: **nothing may put both
    // sides of a joint in one segment.** That is the precise statement of what
    // has to be protected, and it is checked against the whole segment on
    // every merge, so no chain of contacts can route around a joint.
    //
    // Two blunter versions came before it and both were wrong in a way the
    // model showed:
    //
    // * *"Everything touching is one segment"* — one segment, no joints. The
    //   greebling round a ball joint bridged it.
    // * *"Only a loose part may join an assembly, never two assemblies"* —
    //   safe, and it left the model in **234 rigid pieces**. A foot came apart
    //   into several, so bending an ankle moved a third of it; and with no
    //   segment big enough to be obviously the body, a wing could end up the
    //   root and the body the thing that swung.
    {
        const CELL: f32 = 40.0;
        let mut buckets: HashMap<[i32; 3], Vec<usize>> = HashMap::new();
        for (i, p) in placed.iter().enumerate() {
            let (lo, hi) = (
                [0, 1, 2].map(|k| (p.box_.min[k] / CELL).floor() as i32),
                [0, 1, 2].map(|k| (p.box_.max[k] / CELL).floor() as i32),
            );
            for x in lo[0]..=hi[0] {
                for y in lo[1]..=hi[1] {
                    for z in lo[2]..=hi[2] {
                        buckets.entry([x, y, z]).or_default().push(i);
                    }
                }
            }
        }
        // Which side of which joint each part sits on, so a merge can be
        // checked against rule 2 above.
        let mut side_of: HashMap<usize, Vec<(usize, bool)>> = HashMap::new();
        for (j, joint) in raw.iter().enumerate() {
            if let Some(&a) = index.get(&joint.parts.0) {
                side_of.entry(a).or_default().push((j, false));
            }
            if let Some(&b) = index.get(&joint.parts.1) {
                side_of.entry(b).or_default().push((j, true));
            }
        }

        // Two passes: a loose part may only find its home once a neighbour has
        // found one. More than that chases diminishing returns.
        for _ in 0..2 {
            let mut sides: HashMap<usize, HashMap<usize, bool>> = HashMap::new();
            for i in 0..placed.len() {
                let root = find(&mut parent, i);
                if let Some(mine) = side_of.get(&i) {
                    let held = sides.entry(root).or_default();
                    for (j, side) in mine {
                        held.insert(*j, *side);
                    }
                }
            }

            // Sorted, because a HashMap hands its buckets back in a different
            // order every run and union-find is order-sensitive: the same
            // model gave 228 segments one run and 232 the next.
            let mut cells: Vec<&[i32; 3]> = buckets.keys().collect();
            cells.sort_unstable();

            let mut merged_any = false;
            for cell in cells {
                let ids = &buckets[cell];
                for (n, &a) in ids.iter().enumerate() {
                    for &b in &ids[n + 1..] {
                        if across.contains(&(a.min(b), a.max(b))) {
                            continue;
                        }
                        let (ra, rb) = (find(&mut parent, a), find(&mut parent, b));
                        if ra == rb {
                            continue;
                        }
                        // Geometry, not footprints: a footprint box drawn
                        // round a part turned 22° reaches well past it, and
                        // welding on that joins things that never touch.
                        if !overlaps(&placed[a].shape_box, &placed[b].shape_box)
                            || !touching(&placed[a].shape, &placed[b].shape)
                        {
                            continue;
                        }
                        // Would this put both ends of some joint together?
                        let empty = HashMap::new();
                        let (ha, hb) =
                            (sides.get(&ra).unwrap_or(&empty), sides.get(&rb).unwrap_or(&empty));
                        if ha.iter().any(|(j, side)| hb.get(j).is_some_and(|o| o != side)) {
                            continue;
                        }

                        parent[ra] = rb;
                        merged_any = true;
                        // Carry the joint sides across, or a chain of merges
                        // can slip past the check one step at a time.
                        let taken = sides.remove(&ra).unwrap_or_default();
                        sides.entry(rb).or_default().extend(taken);
                    }
                }
            }
            if !merged_any {
                break;
            }
        }
    }

    let mut segment_of: HashMap<usize, SegmentId> = HashMap::new();
    let mut segments: Vec<Segment> = Vec::new();
    for (i, placement) in placed.iter().enumerate() {
        let root = find(&mut parent, i);
        let id = *segment_of.entry(root).or_insert_with(|| {
            let id = SegmentId(segments.len() as u32);
            segments.push(Segment { id, parts: Vec::new() });
            id
        });
        segments[id.0 as usize].parts.push(placement.id);
    }
    for segment in &mut segments {
        segment.parts.sort_unstable();
    }

    let of_part: HashMap<PartInstanceId, SegmentId> = segments
        .iter()
        .flat_map(|s| s.parts.iter().map(move |p| (*p, s.id)))
        .collect();

    // --- tree --------------------------------------------------------------
    // A joint whose two ends landed in the same segment cannot move: both
    // sides are welded to the same thing, usually through a third part
    // bridging them. Reporting it as a joint would be offering a control that
    // does nothing.
    // Which side of each joint holds still.
    //
    // **The socket stays and the ball moves** — the rule a builder uses without
    // thinking about it, and the one thing that makes a rig behave the way the
    // model does. Anchoring the larger side instead picks the wrong half the
    // moment the moving half is the bigger one, which on a winged model is
    // most of the time.
    //
    // Where the two halves share a name and neither says which it is, size
    // decides, and [`Joint::anchored_by_size`] admits it.
    let sizes: HashMap<SegmentId, usize> =
        segments.iter().map(|s| (s.id, s.parts.len())).collect();

    let mut edges: HashMap<SegmentId, Vec<(usize, SegmentId)>> = HashMap::new();
    let mut usable: Vec<(&RawJoint, SegmentId, SegmentId, bool)> = Vec::new();
    for j in &raw {
        let (a, b) = (of_part[&j.parts.0], of_part[&j.parts.1]);
        if a == b {
            continue;
        }
        // `held` is the segment that stays put.
        let (held, moves, by_size) = match j.anchor {
            Some(true) => (b, a, false),
            Some(false) => (a, b, false),
            None => {
                if (sizes[&a], a) >= (sizes[&b], b) {
                    (a, b, true)
                } else {
                    (b, a, true)
                }
            }
        };
        let slot = usable.len();
        usable.push((j, held, moves, by_size));
        // Both directions. Orienting each joint on its own looked right and
        // broke chains: a leg is hip, knee and ankle in a row, and if the
        // knee's socket happens to sit on the shin rather than the thigh, its
        // one-way edge points back up the leg. The thigh then has no way down,
        // the shin becomes a root of its own, and turning the hip carries the
        // thigh and leaves the rest of the leg behind.
        //
        // **Which side holds still is a property of the tree, not of the
        // joint.** It follows from where the root is, and that is what the
        // ordering below is for.
        edges.entry(held).or_default().push((slot, moves));
        edges.entry(moves).or_default().push((slot, held));
    }

    // Where to start walking. Everything below a root hangs off it, so the
    // root is what stays put — and the whole male/female rule comes down to
    // choosing it well rather than to orienting each joint separately.
    //
    // The root is **the biggest segment that holds a socket** — that is, the
    // largest piece which is the anchoring side of at least one joint.
    //
    // Both halves of that matter, and each was learnt from getting it wrong:
    //
    // * *Biggest, full stop* moves the body. A four-part arm on a two-part
    //   shoulder roots on the arm, and raising it swings the shoulder.
    // * *Pure anchors first* — a segment that anchors something and is
    //   anchored by nothing — rooted a 2,664-part model on an 81-part bracket
    //   and hung 2,005 parts off one joint. The body is the ball side of
    //   something somewhere, and that disqualified it.
    //
    // Requiring only that the root anchor *something* keeps the socket rule
    // meaningful without letting one joint fitted the other way round decide
    // where the model is held. Ties go to whatever anchors more joints, then
    // to the id so that two runs agree.
    let mut anchors: HashMap<SegmentId, usize> = HashMap::new();
    for (_, held, _, _) in &usable {
        *anchors.entry(*held).or_default() += 1;
    }
    let mut order: Vec<SegmentId> = segments.iter().map(|s| s.id).collect();
    order.sort_by_key(|id| {
        let holds = anchors.get(id).copied().unwrap_or(0);
        (
            u8::from(holds == 0),
            std::cmp::Reverse(sizes[id]),
            std::cmp::Reverse(holds),
            *id,
        )
    });

    let mut children: HashMap<SegmentId, Vec<JointId>> = HashMap::new();
    let mut joints: Vec<Joint> = Vec::new();
    let mut roots: Vec<SegmentId> = Vec::new();
    let mut seen: HashSet<SegmentId> = HashSet::new();
    let mut used: HashSet<usize> = HashSet::new();
    for root in order {
        if !seen.insert(root) {
            continue;
        }
        roots.push(root);
        let mut queue = VecDeque::from([root]);
        while let Some(parent_segment) = queue.pop_front() {
            let mut outgoing = edges.get(&parent_segment).cloned().unwrap_or_default();
            // Walk the joints this segment *anchors* before the ones that
            // anchor it. Both directions are in the graph so that chains stay
            // connected, but where there is a choice the socket should still
            // be the side that holds still.
            outgoing.sort_by_key(|(slot, _)| (u8::from(usable[*slot].1 != parent_segment), *slot));
            for (slot, other) in outgoing {
                if used.contains(&slot) || !seen.insert(other) {
                    continue;
                }
                used.insert(slot);
                let (j, _, _, by_size) = usable[slot];
                let id = JointId(joints.len() as u32);
                joints.push(Joint {
                    id,
                    parent: parent_segment,
                    child: other,
                    port: j.port,
                    pivot: j.pivot,
                    axis: j.axis,
                    parts: j.parts,
                    limits: Limits::of(j.port),
                    anchored_by_size: by_size,
                });
                children.entry(parent_segment).or_default().push(id);
                queue.push_back(other);
            }
        }
    }

    Rig { segments, joints, roots, children, of_part }
}

/// How far each joint has been turned, in radians.
///
/// Kept apart from the model on purpose. A pose is a way of *looking* at a
/// build, not a change to it: the parts keep the placements their author gave
/// them, every pose can be undone by clearing one number, and a model posed
/// for a photograph still exports as the model that was built.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pose {
    angles: HashMap<JointId, [f32; 3]>,
}

impl Pose {
    pub fn is_empty(&self) -> bool {
        self.angles.values().all(|a| a.iter().all(|v| *v == 0.0))
    }

    pub fn get(&self, joint: JointId) -> [f32; 3] {
        self.angles.get(&joint).copied().unwrap_or([0.0; 3])
    }

    /// Turn a joint, held to what it allows.
    ///
    /// Clamping here rather than in the panel means a pose loaded from a file,
    /// or one carried onto a rig whose limits have since been tightened,
    /// cannot hold an angle the joint no longer permits.
    pub fn set(&mut self, joint: &Joint, angles: [f32; 3]) {
        let held = angles.map(|a| joint.limits.apply(a));
        if held.iter().all(|v| *v == 0.0) {
            self.angles.remove(&joint.id);
        } else {
            self.angles.insert(joint.id, held);
        }
    }

    /// Every joint turned, as ids.
    pub fn turned_joints(&self) -> impl Iterator<Item = (JointId, [f32; 3])> + '_ {
        self.angles.iter().map(|(id, a)| (*id, *a))
    }

    pub fn clear(&mut self) {
        self.angles.clear();
    }

    /// How many joints are turned away from where the model was built.
    pub fn turned(&self) -> usize {
        self.angles.len()
    }
}

/// A pose under a name, keyed by the parts a joint is made of.
///
/// **Not by joint id.** Joints are numbered afresh every time the rig is read,
/// so a saved pose keyed by number would put somebody else's angles on the
/// wrong joints the moment the model changed. The two parts that form a joint
/// are what a builder would point at, and they are what this remembers.
#[derive(Debug, Clone, PartialEq)]
pub struct NamedPose {
    pub name: String,
    pub angles: Vec<((PartInstanceId, PartInstanceId), [f32; 3])>,
}

/// The poses saved for a model.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PoseLibrary {
    pub poses: Vec<NamedPose>,
}

impl PoseLibrary {
    pub fn is_empty(&self) -> bool {
        self.poses.is_empty()
    }

    pub fn position(&self, name: &str) -> Option<usize> {
        self.poses.iter().position(|p| p.name == name)
    }

    /// Save the current pose. A name already in use is replaced, because a
    /// library with two "Landing"s is worse than one that overwrites.
    pub fn save(&mut self, name: impl Into<String>, rig: &Rig, pose: &Pose) {
        let name = name.into();
        let angles = pose
            .turned_joints()
            .filter_map(|(id, a)| rig.joint(id).map(|j| (j.parts, a)))
            .collect();
        let entry = NamedPose { name: name.clone(), angles };
        match self.position(&name) {
            Some(index) => self.poses[index] = entry,
            None => self.poses.push(entry),
        }
    }

    /// Read one back onto a rig, matching joints by the parts they join.
    ///
    /// Returns the pose and how many entries had no joint to land on — a part
    /// deleted, or a rig that no longer finds that joint. Dropping them
    /// silently would leave a pose that looks applied and is not.
    pub fn load(&self, index: usize, rig: &Rig) -> Option<(Pose, usize)> {
        let saved = self.poses.get(index)?;
        let by_parts: HashMap<(PartInstanceId, PartInstanceId), &Joint> =
            rig.joints.iter().map(|j| (j.parts, j)).collect();

        let mut pose = Pose::default();
        let mut lost = 0;
        for (parts, angles) in &saved.angles {
            // Either order: which part the rig calls the parent depends on
            // where the root ended up, and that can move between rigs.
            let flipped = (parts.1, parts.0);
            match by_parts.get(parts).or_else(|| by_parts.get(&flipped)) {
                Some(joint) => pose.set(joint, *angles),
                None => lost += 1,
            }
        }
        Some((pose, lost))
    }

    pub fn remove(&mut self, index: usize) -> Option<NamedPose> {
        (index < self.poses.len()).then(|| self.poses.remove(index))
    }
}

/// Where every moved part ends up, as a world transform.
///
/// Only parts that actually move are returned, so an untouched pose costs
/// nothing and the caller can leave the rest of the model alone.
///
/// A joint's rotation applies to its child segment *and everything hanging off
/// it*, which is what makes a shoulder carry the arm: the transforms compose
/// down the tree, in tree order, so a parent is always resolved before its
/// children.
pub fn pose_transforms(
    model: &Model,
    rig: &Rig,
    pose: &Pose,
) -> HashMap<PartInstanceId, litor_model::Transform> {
    let mut out = HashMap::new();
    if pose.is_empty() {
        return out;
    }

    // Accumulated world rotation for each segment, parent before child.
    let mut accumulated: HashMap<SegmentId, glam::Mat4> = HashMap::new();
    for (segment, _, via) in rig.tree() {
        let parent_matrix = via
            .and_then(|j| rig.joint(j))
            .and_then(|j| accumulated.get(&j.parent).copied())
            .unwrap_or(glam::Mat4::IDENTITY);

        let matrix = match via.and_then(|j| rig.joint(j)) {
            Some(joint) => {
                let angles = pose.get(joint.id);
                if angles.iter().all(|a| *a == 0.0) {
                    parent_matrix
                } else {
                    // The joint's pivot moves with its parent, so the rotation
                    // is built about where the pivot *is now*, not where the
                    // model was built.
                    let pivot = parent_matrix.transform_point3(joint.pivot);
                    let axis = parent_matrix.transform_vector3(joint.axis).normalize_or(glam::Vec3::Y);
                    // A ball turns in three, **about its own stalk**, not
                    // about the world. Euler angles on the world axes made
                    // "tilt" mean something different for every joint in the
                    // model depending on which way it happened to be facing;
                    // a ball fitted sideways tilted forwards.
                    //
                    // A hinge turns about its one axis, and the other two
                    // numbers are ignored rather than quietly applied.
                    let rotation = if joint.is_ball() {
                        let across = axis.any_orthonormal_vector();
                        let up = axis.cross(across).normalize_or(across);
                        glam::Quat::from_axis_angle(across, angles[0])
                            * glam::Quat::from_axis_angle(up, angles[1])
                            * glam::Quat::from_axis_angle(axis, angles[2])
                    } else {
                        glam::Quat::from_axis_angle(axis, angles[0])
                    };
                    glam::Mat4::from_translation(pivot)
                        * glam::Mat4::from_quat(rotation)
                        * glam::Mat4::from_translation(-pivot)
                        * parent_matrix
                }
            }
            None => parent_matrix,
        };
        accumulated.insert(segment, matrix);

        if matrix == glam::Mat4::IDENTITY {
            continue;
        }
        let Some(segment) = rig.segment(segment) else { continue };
        for part in &segment.parts {
            let Some(inst) = model.get(*part) else { continue };
            let placed = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
            let posed = matrix * placed;
            out.insert(
                *part,
                litor_model::Transform {
                    cols: [
                        posed.x_axis.truncate().to_array(),
                        posed.y_axis.truncate().to_array(),
                        posed.z_axis.truncate().to_array(),
                        posed.w_axis.truncate().to_array(),
                    ],
                },
            );
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartInstance, Pos, StepId};

    /// A catalog stand-in: 0 is a plain brick, 1 a ball, 2 a socket, 3 a bar
    /// lying along X, 4 a clip.
    struct Parts;
    impl PartShapes for Parts {
        fn extent(&self, part: PartId) -> litor_model::Extent {
            match part.0 {
                3 => litor_model::GridSize::new(6, 1, 1).extent(),
                _ => litor_model::GridSize::new(2, 3, 2).extent(),
            }
        }
        fn joint(&self, part: PartId) -> Option<PartJoint> {
            let port = match part.0 {
                1 => Port::Ball,
                2 => Port::Socket,
                3 => Port::Bar,
                4 => Port::Clip,
                _ => return None,
            };
            Some(PartJoint { port, sex: port.sex() })
        }
    }

    fn model_of(parts: &[(u16, i32, i32, i32)]) -> Model {
        let mut m = Model::new();
        for (part, x, y, z) in parts {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(
                id,
                PartId(*part),
                4,
                Pos::new(*x, *y, *z),
                Orientation::IDENTITY,
                StepId::FIRST,
            ));
        }
        m
    }

    /// Ids in insertion order.
    fn ids(model: &Model) -> Vec<PartInstanceId> {
        model.iter().map(|i| i.id).collect()
    }

    #[test]
    fn a_model_with_nothing_that_turns_is_one_segment() {
        let m = model_of(&[(0, 0, 0, 0), (0, 0, 24, 0)]);
        let welded = vec![(ids(&m)[0], ids(&m)[1])];
        let rig = auto_rig(&m, &Parts, &welded);
        assert_eq!(rig.segments.len(), 1);
        assert!(rig.joints.is_empty());
        assert_eq!(rig.roots.len(), 1);
    }

    #[test]
    fn a_ball_in_a_socket_splits_the_model_in_two() {
        // brick — ball | socket — brick, welded along each side but not
        // across the joint.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let welded = vec![(p[0], p[1]), (p[2], p[3])];
        let rig = auto_rig(&m, &Parts, &welded);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        assert_eq!(rig.segments.len(), 2);
        let joint = rig.joints[0];
        assert_eq!(joint.port, Port::Ball);
        assert!(joint.is_ball());
        // The pivot is where the two parts meet, not either part's centre.
        // These two boxes touch on the plane y = 48, so that is the pivot; the
        // ball's own centre is at 36 and would be the wrong answer.
        assert!((joint.pivot.y - 48.0).abs() < 0.01, "pivot {:?}", joint.pivot);
        assert!(joint.pivot.x.abs() < 0.01 && joint.pivot.z.abs() < 0.01);

        // The bigger side stays put; both parts of the other side move.
        assert_eq!(rig.moved_by(joint.id).len(), 2);
    }

    #[test]
    fn a_joint_moves_its_child_and_leaves_the_rest_alone() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let joint = rig.joints[0].id;

        let mut pose = Pose::default();
        assert!(pose_transforms(&m, &rig, &pose).is_empty(), "an untouched pose costs nothing");

        pose.set(rig.joint(joint).unwrap(), [std::f32::consts::FRAC_PI_2, 0.0, 0.0]);
        let moved = pose_transforms(&m, &rig, &pose);
        assert_eq!(moved.len(), 2, "only the child side");
        let child: Vec<_> = rig.moved_by(joint).into_iter().collect();
        for part in &child {
            assert!(moved.contains_key(part));
        }
        for part in p.iter().filter(|p| !child.contains(p)) {
            assert!(!moved.contains_key(part), "the parent side must not move");
        }
    }

    #[test]
    fn turning_a_joint_by_nothing_leaves_the_model_where_it_was() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);

        let mut pose = Pose::default();
        pose.set(&rig.joints[0], [0.5, 0.0, 0.0]);
        pose.set(&rig.joints[0], [0.0, 0.0, 0.0]);
        assert!(pose.is_empty(), "setting a joint back to zero forgets it");
        assert_eq!(pose.turned(), 0);
    }

    #[test]
    fn a_clip_turns_about_the_bar_it_grips() {
        // The first version used the line between the two parts' centres,
        // which for a clip on a bar is very nearly perpendicular to the answer
        // — measured at 0.17 against the real thing in the shipped sample.
        // Turning about that swings the clip through the model.
        let m = model_of(&[(4, 0, 0, 0), (3, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);

        let axis = rig.joints[0].axis.normalize();
        // The bar is six studs along X and one everywhere else.
        assert!(axis.x.abs() > 0.99, "axis {axis:?} does not run along the bar");
        // Which is exactly what the centre line is not: the parts are stacked
        // in Y, so that line points up.
        let centres = (Vec3::new(0.0, 24.0, 0.0) - Vec3::ZERO).normalize();
        assert!(axis.dot(centres).abs() < 0.01, "the old answer would have been {centres:?}");
    }

    #[test]
    fn a_joint_carries_what_is_attached_to_its_far_side() {
        // A ball that is welded to nothing used to be its own segment, so
        // turning the joint moved the ball and left the arm behind. A loose
        // part joins what it touches — as long as that does not put both ends
        // of a joint in one piece.
        //
        //   brick — socket | ball — brick — brick
        //                    ^ welded to nothing
        let m = model_of(&[(0, 0, 0, 0), (2, 0, 24, 0), (1, 0, 48, 0), (0, 0, 72, 0), (0, 0, 96, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[3], p[4])]);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);

        // The ball is in one piece with the arm it carries — that is the fix.
        let ball_side = rig.segment_of(p[2]).expect("the ball is in a segment");
        assert_eq!(rig.segment_of(p[3]), Some(ball_side), "the ball left its arm behind");
        assert_eq!(rig.segment_of(p[4]), Some(ball_side));
        assert_ne!(rig.segment_of(p[0]), Some(ball_side), "and it did not weld to the socket");

        // And the ball side is the side that swings — socket anchors — so the
        // arm goes with it.
        let moved = rig.moved_by(rig.joints[0].id);
        assert_eq!(moved, vec![p[2], p[3], p[4]], "the ball and its arm: {moved:?}");
    }

    #[test]
    fn the_socket_stays_and_the_ball_moves() {
        // The rule a builder uses without thinking: a shoulder does not swing
        // when you raise an arm. Anchoring the *larger* side instead picks the
        // wrong half the moment the moving half is the bigger one — which is
        // exactly the case built here.
        //
        //   socket — brick        |  ball — brick — brick — brick
        //   (two parts, anchored) |  (four parts, moves)
        let m = model_of(&[
            (2, 0, 0, 0),
            (0, 0, 24, 0),
            (1, 0, -24, 0),
            (0, 0, -48, 0),
            (0, 0, -72, 0),
            (0, 0, -96, 0),
        ]);
        let p = ids(&m);
        let rig = auto_rig(
            &m,
            &Parts,
            &[(p[0], p[1]), (p[2], p[3]), (p[3], p[4]), (p[4], p[5])],
        );

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let joint = rig.joints[0];
        assert!(!joint.anchored_by_size, "a ball and a socket say which is which");

        let moved = rig.moved_by(joint.id);
        assert!(moved.contains(&p[2]), "the ball side moves: {moved:?}");
        assert!(!moved.contains(&p[0]), "and the socket side does not");
        assert_eq!(moved.len(), 4, "all four parts of the arm: {moved:?}");
    }

    #[test]
    fn turning_the_top_of_a_chain_carries_everything_below_it() {
        // A leg: hip, knee, ankle. Turning the hip has to take the thigh, the
        // shin *and* the foot — the whole leg swings from the pelvis.
        //
        // Orienting each joint on its own broke this. If one socket in the
        // chain happens to sit on the lower part rather than the upper, its
        // edge points back up the leg, the segment below becomes a root of its
        // own, and the hip carries the thigh and leaves the rest behind.
        // The body the leg hangs from: the model's main mass, and what has to
        // stay put when the leg swings.
        let mut parts = vec![(0u16, 0i32, 0i32, 0i32)];
        for k in 1..5 {
            parts.push((0, k * 40, 0, 0));
        }
        for level in 0..3 {
            let base = -24 - level * 72;
            // **The knee is fitted the other way up**, its socket below and
            // its ball above, which is how real models are built and is
            // exactly the case that used to break the chain.
            let (upper, lower) = if level == 1 { (1, 2) } else { (2, 1) };
            parts.push((upper, 0, base, 0));
            parts.push((lower, 0, base - 24, 0));
            parts.push((0, 0, base - 48, 0));
        }
        let m = model_of(&parts);
        let p = ids(&m);
        // The body is one piece; then each socket is welded to the part above
        // it and each ball to the part below, so the joints are the only thing
        // between the pieces of the leg.
        let welded = [
            (p[0], p[1]),
            (p[1], p[2]),
            (p[2], p[3]),
            (p[3], p[4]),
            (p[0], p[5]),
            (p[6], p[7]),
            (p[7], p[8]),
            (p[9], p[10]),
            (p[10], p[11]),
            (p[12], p[13]),
        ];
        let rig = auto_rig(&m, &Parts, &welded);
        assert_eq!(rig.joints.len(), 3, "hip, knee, ankle: {:?}", rig.joints);

        // The hip is the joint nearest the pelvis — the one whose parent is a
        // root.
        let hip = rig
            .joints
            .iter()
            .find(|j| rig.roots.contains(&j.parent))
            .expect("one joint hangs off the root");
        let moved = rig.moved_by(hip.id);
        assert_eq!(moved.len(), 8, "everything from the first ball down: {moved:?}");
        assert!(moved.contains(&p[13]), "the foot came along");
        assert!(!moved.contains(&p[0]), "the body stayed");

        // And the chain really is a chain, not three things side by side.
        let depth = rig.tree().iter().map(|(_, d, _)| *d).max().unwrap_or(0);
        assert_eq!(depth, 3, "hip, knee and ankle in a row");
    }

    #[test]
    fn parts_held_only_by_touching_stay_with_the_piece_they_are_part_of() {
        // A foot is not all studs. Some of it is held by clips, bars and
        // hinges — none of which this reads as a connector — and when only
        // welded parts could be in a segment, a foot came apart into pieces
        // and bending the ankle moved a third of it.
        //
        // Here: a socket, then a ball with two bricks that touch it and are
        // welded to nothing at all.
        let m = model_of(&[
            (0, 0, 0, 0),
            (2, 0, -24, 0),
            (1, 0, -48, 0),
            (0, 0, -72, 0),
            (0, 0, -96, 0),
        ]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1])]);

        assert_eq!(rig.joints.len(), 1, "{:?}", rig.joints);
        let moved = rig.moved_by(rig.joints[0].id);
        assert_eq!(moved, vec![p[2], p[3], p[4]], "the whole foot: {moved:?}");
    }

    #[test]
    fn the_body_is_what_holds_still() {
        // A wing swings from the body, never the body from the wing. The body
        // here is the bigger piece *and* the socket side; the test that
        // matters is the one below it, where those disagree.
        let m = model_of(&[
            (0, 0, 0, 0),
            (0, 40, 0, 0),
            (0, 80, 0, 0),
            (2, 0, -24, 0),
            (1, 0, -48, 0),
            (0, 0, -72, 0),
        ]);
        let p = ids(&m);
        let rig = auto_rig(
            &m,
            &Parts,
            &[(p[0], p[1]), (p[1], p[2]), (p[0], p[3]), (p[4], p[5])],
        );
        let moved = rig.moved_by(rig.joints[0].id);
        assert!(!moved.contains(&p[0]), "the body moved: {moved:?}");
        assert!(moved.contains(&p[5]), "the wing did not: {moved:?}");
    }

    #[test]
    fn one_joint_fitted_backwards_does_not_decide_where_the_model_is_held() {
        // The body anchors two joints and is the ball side of a third. Earlier
        // that one backwards joint disqualified it from being the root, and a
        // 2,664-part model ended up rooted on an 81-part bracket with 2,005
        // parts hanging off a single joint.
        let mut parts = vec![(0u16, 0i32, 0i32, 0i32)];
        for k in 1..6 {
            parts.push((0, k * 40, 0, 0));
        }
        // Two limbs hanging off the body by sockets on the body.
        parts.push((2, 0, -24, 0)); // 6 socket on body
        parts.push((1, 0, -48, 0)); // 7 ball
        parts.push((0, 0, -72, 0)); // 8 limb
        parts.push((2, 40, -24, 0)); // 9 socket on body
        parts.push((1, 40, -48, 0)); // 10 ball
        parts.push((0, 40, -72, 0)); // 11 limb
        // And one fitted the other way round: the ball is on the body.
        parts.push((1, 80, -24, 0)); // 12 ball on body
        parts.push((2, 80, -48, 0)); // 13 socket
        parts.push((0, 80, -72, 0)); // 14 limb

        let m = model_of(&parts);
        let p = ids(&m);
        let mut welded: Vec<_> = (0..5).map(|k| (p[k], p[k + 1])).collect();
        welded.extend([
            (p[0], p[6]),
            (p[7], p[8]),
            (p[1], p[9]),
            (p[10], p[11]),
            (p[2], p[12]),
            (p[13], p[14]),
        ]);
        let rig = auto_rig(&m, &Parts, &welded);

        let root = rig.roots[0];
        let body = rig.segment(root).expect("a root segment");
        assert!(body.parts.contains(&p[0]), "the body is the root: {:?}", body.parts);
        assert!(body.parts.len() >= 6, "and it is the body, not a bracket");
        // Nothing moves the body.
        for joint in &rig.joints {
            assert!(!rig.moved_by(joint.id).contains(&p[0]), "{joint:?} moves the body");
        }
    }

    #[test]
    fn a_ball_tilts_about_its_own_stalk_not_about_the_world() {
        // Turning a ball with Euler angles on the world axes made "tilt" mean
        // something different for every joint depending on which way it
        // happened to face: a ball fitted sideways tilted forwards. Two balls
        // pointing different ways, given the same numbers, must move by the
        // same amount relative to themselves.
        let upright = model_of(&[(2, 0, 0, 0), (1, 0, -24, 0), (0, 0, -48, 0)]);
        let q = ids(&upright);
        let rig_a = auto_rig(&upright, &Parts, &[(q[1], q[2])]);

        let mut pose = Pose::default();
        pose.set(&rig_a.joints[0], [0.4, 0.0, 0.0]);
        let moved = pose_transforms(&upright, &rig_a, &pose);
        let joint = rig_a.joints[0];

        // Tilt is across the stalk, so the part swings *sideways*: its
        // distance along the stalk from the pivot is kept, and it leaves the
        // stalk line. Rotating about the stalk instead would move nothing.
        let before = upright.get(q[2]).unwrap().transform().translation();
        let after = moved.get(&q[2]).expect("the ball side moved").translation();
        assert!((after - before).length() > 1.0, "a tilt has to actually tilt it");

        let along = |v: Vec3| (v - joint.pivot).dot(joint.axis);
        assert!(
            (along(after) - along(before)).abs() < (after - before).length(),
            "a tilt swings across the stalk rather than sliding along it"
        );
    }

    #[test]
    fn a_pivot_sits_on_the_joint_and_not_in_the_air() {
        // The pivot used to come from the parts' *footprint* boxes, and a ball
        // joint's whole point is the stalk sticking out of the plate — which
        // the footprint does not contain. The pivot has to be a point both
        // parts' geometry reaches.
        let m = model_of(&[(2, 0, 0, 0), (1, 0, -24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        let joint = rig.joints[0];

        for part in [joint.parts.0, joint.parts.1] {
            let inst = m.get(part).unwrap();
            let (lo, hi) = Parts.mesh_box(inst.part);
            let matrix = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
            let local = matrix.inverse().transform_point3(joint.pivot);
            let away = (local.clamp(lo, hi) - local).length();
            assert!(away < 0.01, "pivot is {away} LDU outside part {part:?}");
        }
    }

    #[test]
    fn two_halves_that_do_not_say_which_is_which_admit_it() {
        // A clip and a bar do say, so this is the other way round: check the
        // flag is off when the families settle it, since a flag that is always
        // set tells nobody anything.
        let m = model_of(&[(4, 0, 0, 0), (3, 0, 24, 0)]);
        let rig = auto_rig(&m, &Parts, &[]);
        assert!(!rig.joints[0].anchored_by_size);
        // And the bar — the male half — is what swings.
        assert!(rig.moved_by(rig.joints[0].id).contains(&ids(&m)[1]));
    }

    #[test]
    fn rigging_the_same_model_twice_gives_the_same_rig() {
        // Union-find is order-sensitive and a HashMap hands its buckets back
        // in a different order every run; the same model gave 228 segments one
        // run and 232 the next, and a rig that will not sit still cannot be
        // posed.
        let m = model_of(&[
            (0, 0, 0, 0),
            (2, 0, 24, 0),
            (1, 0, 48, 0),
            (0, 0, 72, 0),
            (0, 40, 0, 0),
            (0, 40, 24, 0),
            (4, 80, 0, 0),
            (3, 80, 24, 0),
        ]);
        let p = ids(&m);
        let welded = [(p[0], p[1]), (p[2], p[3]), (p[4], p[5])];

        let first = auto_rig(&m, &Parts, &welded);
        for _ in 0..8 {
            let again = auto_rig(&m, &Parts, &welded);
            assert_eq!(again.segments, first.segments, "segments moved between runs");
            assert_eq!(again.joints.len(), first.joints.len());
            assert_eq!(again.roots, first.roots);
            for (a, b) in again.joints.iter().zip(&first.joints) {
                assert_eq!((a.parent, a.child, a.parts), (b.parent, b.child, b.parts));
            }
        }
    }

    #[test]
    fn contact_never_welds_a_joint_shut() {
        // The part that makes the previous test work is also the part that
        // could ruin this one: a loose part touching both sides of a joint
        // must not become the bridge between them.
        let m = model_of(&[(0, 0, 0, 0), (2, 0, 24, 0), (1, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1])]);
        assert_eq!(rig.joints.len(), 1, "the joint must survive: {:?}", rig.joints);
        assert_eq!(rig.segments.len(), 2);
    }

    #[test]
    fn a_joint_will_not_hold_an_angle_it_does_not_allow() {
        // A ball swings in a cone. Asking for a right angle gets the edge of
        // the cone, not a right angle — and not silently, because the panel
        // reads the angle back from the pose.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let joint = rig.joints[0];
        assert!(!joint.limits.is_free(), "a ball is not free");

        let mut pose = Pose::default();
        pose.set(&joint, [std::f32::consts::FRAC_PI_2, 0.0, 0.0]);
        assert!((pose.get(joint.id)[0] - joint.limits.max).abs() < 1e-6);
    }

    #[test]
    fn a_ratcheted_joint_only_stops_where_it_clicks() {
        let step = 22.5f32.to_radians();
        let limits = Limits::of(Port::Click);
        assert_eq!(limits.step, Some(step));
        // Two thirds of the way to the next detent rounds forward.
        assert!((limits.apply(step * 0.7) - step).abs() < 1e-5);
        assert!(limits.apply(step * 0.4).abs() < 1e-5);
        // And a clip is not ratcheted at all.
        assert!(Limits::of(Port::Clip).is_free());
    }

    #[test]
    fn a_saved_pose_survives_the_rig_being_read_again() {
        // Joint ids are handed out afresh each time, so a library keyed by
        // number would land somebody else's angles on the wrong joints. This
        // is the reason it is keyed by the parts instead.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let welded = [(p[0], p[1]), (p[2], p[3])];
        let rig = auto_rig(&m, &Parts, &welded);

        let mut pose = Pose::default();
        pose.set(&rig.joints[0], [0.3, 0.0, 0.0]);
        let mut library = PoseLibrary::default();
        library.save("Landing", &rig, &pose);

        let again = auto_rig(&m, &Parts, &welded);
        let (loaded, lost) = library.load(0, &again).expect("the pose is there");
        assert_eq!(lost, 0);
        assert_eq!(loaded.get(again.joints[0].id), pose.get(rig.joints[0].id));
    }

    #[test]
    fn a_pose_whose_joint_has_gone_says_how_much_it_lost() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let mut pose = Pose::default();
        pose.set(&rig.joints[0], [0.3, 0.0, 0.0]);
        let mut library = PoseLibrary::default();
        library.save("Landing", &rig, &pose);

        // The same library carried onto a model that has no such joint — the
        // parts were deleted, or the rig no longer finds it.
        let other = model_of(&[(0, 0, 0, 0), (0, 0, 24, 0)]);
        let q = ids(&other);
        let plain = auto_rig(&other, &Parts, &[(q[0], q[1])]);
        assert!(plain.joints.is_empty());
        let (loaded, lost) = library.load(0, &plain).expect("still in the library");
        assert!(loaded.is_empty());
        assert_eq!(lost, 1, "and it says so rather than looking applied");
    }

    #[test]
    fn saving_over_a_name_replaces_it() {
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let mut library = PoseLibrary::default();
        let mut pose = Pose::default();

        pose.set(&rig.joints[0], [0.2, 0.0, 0.0]);
        library.save("Landing", &rig, &pose);
        pose.set(&rig.joints[0], [0.4, 0.0, 0.0]);
        library.save("Landing", &rig, &pose);

        assert_eq!(library.poses.len(), 1, "two Landings is worse than one");
        let (loaded, _) = library.load(0, &rig).unwrap();
        assert!((loaded.get(rig.joints[0].id)[0] - 0.4).abs() < 1e-6);
    }

    #[test]
    fn a_rotation_keeps_the_part_the_same_distance_from_the_pivot() {
        // A pose moves parts; it must not stretch them. The distance from the
        // pivot is what a rotation preserves, and getting the pivot order
        // wrong in the matrix product breaks exactly this.
        let m = model_of(&[(0, 0, 0, 0), (1, 0, 24, 0), (2, 0, 48, 0), (0, 0, 72, 0)]);
        let p = ids(&m);
        let rig = auto_rig(&m, &Parts, &[(p[0], p[1]), (p[2], p[3])]);
        let joint = rig.joints[0];

        let mut pose = Pose::default();
        pose.set(&joint, [0.7, 0.3, 0.0]);
        let moved = pose_transforms(&m, &rig, &pose);

        for (id, transform) in &moved {
            let before = m.get(*id).unwrap().transform().translation();
            let after = transform.translation();
            assert!(
                ((before - joint.pivot).length() - (after - joint.pivot).length()).abs() < 0.01,
                "part {id:?} changed its distance from the pivot"
            );
        }
    }
}
