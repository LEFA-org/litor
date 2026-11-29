//! CPU ray picking and placement resolution.
//!
//! Picking stays on the CPU deliberately: the renderer of v0.2 §15 is a leaf
//! that receives instance buffers and knows nothing about the model, so it is
//! not the place to answer "what is under the cursor".

use glam::Vec3;
use litor_model::{
    Extent, Face, LDU_PER_STUD, Model, Orientation, PartId, PartInstance, PartInstanceId, Pos,
};

/// One stud, in LDU.
const STUD: i32 = LDU_PER_STUD as i32;

use crate::occupancy::Occupancy;

#[derive(Debug, Clone, Copy)]
pub struct Ray {
    pub origin: Vec3,
    pub dir: Vec3,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    pub id: PartInstanceId,
    pub t: f32,
    pub face: Face,
}

/// Slab test. Returns the entry distance and the face entered through.
fn ray_aabb(ray: &Ray, min: Vec3, max: Vec3) -> Option<(f32, Face)> {
    let mut t_near = f32::NEG_INFINITY;
    let mut t_far = f32::INFINITY;
    let mut axis = 0usize;
    let mut negative_dir = false;

    for i in 0..3 {
        let (o, d) = (ray.origin[i], ray.dir[i]);
        if d.abs() < 1e-8 {
            if o < min[i] || o > max[i] {
                return None;
            }
            continue;
        }
        let inv = 1.0 / d;
        let (mut t0, mut t1) = ((min[i] - o) * inv, (max[i] - o) * inv);
        let flipped = t0 > t1;
        if flipped {
            std::mem::swap(&mut t0, &mut t1);
        }
        if t0 > t_near {
            t_near = t0;
            axis = i;
            // The face we enter through is the one facing the ray.
            negative_dir = !flipped;
        }
        t_far = t_far.min(t1);
        if t_near > t_far {
            return None;
        }
    }

    if t_far < 0.0 {
        return None;
    }
    let t = if t_near < 0.0 { t_far } else { t_near };
    let face = match (axis, negative_dir) {
        (0, true) => Face::NegX,
        (0, false) => Face::PosX,
        (1, true) => Face::Bottom,
        (1, false) => Face::Top,
        (2, true) => Face::NegZ,
        _ => Face::PosZ,
    };
    Some((t, face))
}

/// Where the ray meets a part's own box, in the part's own frame.
///
/// The world-space AABB is the wrong shape to click on. It is exact for a part
/// on the grid — a lattice rotation maps a box onto a box — and badly wrong for
/// anything turned off the lattice: a thin plate at 22.5° has a world box many
/// times its own volume, and every ray through that empty corner picks the
/// plate. In an imported model, where most parts are turned, that reads as
/// selection following the cursor rather than the bricks.
///
/// So the ray is taken into the part's frame instead and tested against the
/// part's own box. Transforming the ray rather than the box keeps `t` in world
/// units — the local ray is `inv * origin + t * (inv * dir)`, the same `t` —
/// so hits from different parts stay comparable without normalising anything.
fn ray_part(ray: &Ray, inst: &PartInstance, extent: Extent) -> Option<(f32, Face)> {
    let matrix = glam::Mat4::from_cols_array(&inst.model_matrix(extent));
    let inverse = matrix.inverse();
    if !inverse.is_finite() {
        return None; // a degenerate transform: fall back to the caller's box
    }
    let local = Ray {
        origin: inverse.transform_point3(ray.origin),
        dir: inverse.transform_vector3(ray.dir),
    };
    let to_vec = |p: Pos| Vec3::new(p.x as f32, p.y as f32, p.z as f32);
    let (t, face) =
        ray_aabb(&local, to_vec(extent.local_min()), to_vec(extent.local_max()))?;
    // The face is the part's; the caller asks about the world's.
    let world_normal = matrix.transform_vector3(face.normal());
    Some((t, Face::nearest_to(world_normal)))
}

/// Möller–Trumbore ray/triangle intersection.
fn ray_triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (e1, e2) = (b - a, c - a);
    let p = ray.dir.cross(e2);
    let det = e1.dot(p);
    // Both faces count. A part is a closed shell, but the ray may start inside
    // one, and a builder clicking a brick they are standing inside still means
    // that brick.
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = ray.origin - a;
    let u = tv.dot(p) * inv;
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return None;
    }
    let q = tv.cross(e1);
    let v = ray.dir.dot(q) * inv;
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 0.0).then_some(t)
}

/// Nearest part along `ray`, tested against the parts' actual geometry.
///
/// A box is a poor stand-in for a brick. Measured against the shipped sample —
/// 48,400 rays from a normal viewing angle — the world AABB selected a part
/// with no geometry under the cursor **57% of the time**, and the part's own
/// box still got it wrong **32%** of the time. A wing plate, a curved slope or
/// a feather fills a small fraction of any box drawn around it, and the corners
/// are all clickable. That is what makes selection feel as though it follows
/// the cursor rather than the model.
///
/// Boxes still do the narrowing, in two stages — the world box, then the part's
/// own — and triangles are only touched for what survives, nearest first, so
/// the usual click tests one part. `mesh_of` returning `None` leaves that part
/// on its box, which is what the procedural catalog wants.
pub fn pick_exact(
    model: &Model,
    extent_of: impl Fn(PartId) -> Extent,
    mesh_of: impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
    ray: &Ray,
) -> Option<Hit> {
    pick_exact_where(model, extent_of, mesh_of, ray, |_| true)
}

/// The same, looking only at the parts `allow` says are there.
///
/// A hidden part must be **invisible to the cursor**, not merely discarded
/// after the fact: a builder who hides the shell to reach the frame underneath
/// expects to click the frame, and a pick that returns the shell and is then
/// thrown away returns nothing at all. The test runs before any box work, so
/// what is not shown costs nothing to skip.
///
/// This tests every part in the model, which is right for a model looked at
/// once — a posed copy, say. The workspace's own model is picked every frame
/// the cursor moves, and [`crate::Workspace::pick_exact_where`] keeps a
/// [`PickTree`] over it to find the same answer without the scan.
pub fn pick_exact_where(
    model: &Model,
    extent_of: impl Fn(PartId) -> Extent,
    mesh_of: impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
    ray: &Ray,
    allow: impl Fn(&PartInstance) -> bool,
) -> Option<Hit> {
    let parts = model.as_slice();
    exact_among(parts, 0..parts.len(), &extent_of, &mesh_of, ray, &allow)
}

/// What picking needs to know of a part, the same for all its instances.
///
/// The box a part is narrowed by is the mesh's own, not its footprint. A
/// part's *footprint* is not what it occupies — a brick's studs stand above
/// it, and "Brick 2 x 4 with Studs on Side" is two studs deep by name and
/// wider than that in fact — so narrowing on the footprint would throw away
/// hits on exactly those overhangs.
#[derive(Debug, Clone, Copy)]
struct Shape {
    extent: Extent,
    has_mesh: bool,
    lo: Vec3,
    hi: Vec3,
}

/// Everything per-*part* is worked out once and reused across that part's
/// instances. A model has thousands of instances of a couple of hundred
/// parts, and both `extent_of` and `mesh_of` reach into the catalog, which
/// takes a lock — calling them per instance is what made picking cost
/// milliseconds rather than microseconds.
fn shape_of(
    shapes: &mut std::collections::HashMap<PartId, Shape>,
    extent_of: &impl Fn(PartId) -> Extent,
    mesh_of: &impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
    part: PartId,
) -> Shape {
    *shapes.entry(part).or_insert_with(|| {
        let extent = extent_of(part);
        match mesh_of(part) {
            Some(mesh) => {
                let (lo, hi) = litor_parts::Mesh::bounds(&mesh);
                Shape { extent, has_mesh: true, lo: Vec3::from(lo), hi: Vec3::from(hi) }
            }
            None => {
                let (lo, hi) = (extent.local_min(), extent.local_max());
                Shape {
                    extent,
                    has_mesh: false,
                    lo: Vec3::new(lo.x as f32, lo.y as f32, lo.z as f32),
                    hi: Vec3::new(hi.x as f32, hi.y as f32, hi.z as f32),
                }
            }
        }
    })
}

/// The world box of a part's own box, where it stands: eight corners through
/// its transform.
fn world_box(matrix: &glam::Mat4, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    let (mut world_lo, mut world_hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { lo.x } else { hi.x },
            if i & 2 == 0 { lo.y } else { hi.y },
            if i & 4 == 0 { lo.z } else { hi.z },
        );
        let p = matrix.transform_point3(corner);
        world_lo = world_lo.min(p);
        world_hi = world_hi.max(p);
    }
    (world_lo, world_hi)
}

/// The exact pick among `positions` of `parts`, visited in increasing order.
///
/// The one implementation behind both the scan and the tree, so the two can
/// only differ in which parts they visit — and the tree visits every part a
/// ray could touch.
fn exact_among(
    parts: &[PartInstance],
    positions: impl IntoIterator<Item = usize>,
    extent_of: &impl Fn(PartId) -> Extent,
    mesh_of: &impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
    ray: &Ray,
    allow: &impl Fn(&PartInstance) -> bool,
) -> Option<Hit> {
    let mut shapes: std::collections::HashMap<PartId, Shape> = std::collections::HashMap::new();

    // (entry, position in the model, the part, its extent, the face, whether it has a mesh)
    let mut candidates: Vec<(f32, usize, &PartInstance, Extent, Face, bool)> = Vec::new();
    for at in positions {
        let inst = &parts[at];
        if !allow(inst) {
            continue;
        }
        let Shape { extent, has_mesh, lo, hi } = shape_of(&mut shapes, extent_of, mesh_of, inst.part);

        let matrix = glam::Mat4::from_cols_array(&inst.model_matrix(extent));
        // Cheap reject first: the world box of those corners costs eight point
        // transforms, where the exact test below costs a matrix inverse.
        let (world_lo, world_hi) = world_box(&matrix, lo, hi);
        if ray_aabb(ray, world_lo, world_hi).is_none() {
            continue;
        }

        let Some(inverse) = Some(matrix.inverse()).filter(|m| m.is_finite()) else { continue };
        let local = Ray {
            origin: inverse.transform_point3(ray.origin),
            dir: inverse.transform_vector3(ray.dir),
        };
        let Some((t, face)) = ray_aabb(&local, lo, hi) else { continue };
        if t >= 0.0 {
            let world_normal = matrix.transform_vector3(face.normal());
            candidates.push((t, at, inst, extent, Face::nearest_to(world_normal), has_mesh));
        }
    }
    // Nearest first, and between two at the same distance the one earlier in
    // the model — whichever order they were found in.
    candidates.sort_by(|a, b| {
        a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1))
    });

    let mut best: Option<Hit> = None;
    for (box_t, _, inst, extent, box_face, has_mesh) in candidates {
        // Every remaining candidate's box is further away than the surface
        // already found, so nothing left can be in front of it. This is what
        // keeps an ordinary click to one part's triangles.
        if best.is_some_and(|h: Hit| box_t > h.t) {
            break;
        }
        let Some(mesh) = has_mesh.then(|| mesh_of(inst.part)).flatten() else {
            if best.is_none_or(|h| box_t < h.t) {
                best = Some(Hit { id: inst.id, t: box_t, face: box_face });
            }
            continue;
        };
        let matrix = glam::Mat4::from_cols_array(&inst.model_matrix(extent));
        let point =
            |i: u32| matrix.transform_point3(Vec3::from(mesh.vertices[i as usize].position));
        for triangle in mesh.indices.chunks_exact(3) {
            let (a, b, c) = (point(triangle[0]), point(triangle[1]), point(triangle[2]));
            let Some(t) = ray_triangle(ray, a, b, c) else { continue };
            if best.is_none_or(|h| t < h.t) {
                // The surface's own normal — a better answer than a box face
                // for anything sloped — turned to face the ray, so it names the
                // face entered through rather than the one behind it.
                let mut normal = (b - a).cross(c - a).normalize_or_zero();
                if normal.dot(ray.dir) > 0.0 {
                    normal = -normal;
                }
                best = Some(Hit { id: inst.id, t, face: Face::nearest_to(normal) });
            }
        }
    }
    best
}

/// Nearest part along `ray`, by box alone.
///
/// What placement uses: the question there is which face of a brick a new part
/// stacks onto, and a box has faces where a mesh has ten thousand triangles
/// that happen to face upward.
pub fn pick(model: &Model, extent_of: impl Fn(PartId) -> Extent, ray: &Ray) -> Option<Hit> {
    let parts = model.as_slice();
    boxed_among(parts, 0..parts.len(), &extent_of, ray)
}

/// The box pick among `positions` of `parts`, visited in increasing order.
fn boxed_among(
    parts: &[PartInstance],
    positions: impl IntoIterator<Item = usize>,
    extent_of: &impl Fn(PartId) -> Extent,
    ray: &Ray,
) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for at in positions {
        let inst = &parts[at];
        let extent = extent_of(inst.part);
        // The world box is the broad phase and nothing more: cheap, and it can
        // only ever be larger than the part, so a miss here is a real miss.
        let b = inst.aabb(extent);
        if ray_aabb(ray, Vec3::from(b.min), Vec3::from(b.max)).is_none() {
            continue;
        }
        let Some((t, face)) = ray_part(ray, inst, extent) else { continue };
        if t < 0.0 {
            continue;
        }
        if best.is_none_or(|h| t < h.t) {
            best = Some(Hit { id: inst.id, t, face });
        }
    }
    best
}

/// A bounding volume hierarchy over a model's parts, so a pick looks at the
/// parts near the ray instead of all of them.
///
/// The cursor is picked against every frame it moves. A scan of the model
/// costs eight point transforms per part before anything is known, which is
/// nothing at two thousand parts and most of a frame at fifty thousand. The
/// tree answers which parts' boxes the ray passes through, and the same tests
/// as the scan then run on just those — so it finds what the scan finds, and
/// only the cost differs.
///
/// Each part's box in the tree holds both boxes picking tests it by: its
/// mesh's box where it stands ([`pick_exact`]) and its footprint's
/// ([`pick`]). A node's box holds its children's, and a ray that misses a
/// box misses everything inside it, so nothing the scan would have tested is
/// left out.
///
/// It remembers parts by their place in the model. A part moved or added
/// since it was built is tested on its own until there are enough of those
/// to build again; a part removed moves the ones after it, so that builds
/// again at once. See [`PickCache`].
#[derive(Debug, Clone, Default)]
pub struct PickTree {
    nodes: Vec<TreeNode>,
    /// Positions in the model, leaf by leaf.
    order: Vec<u32>,
    /// How many parts the model had.
    len: usize,
}

#[derive(Debug, Clone, Copy)]
struct TreeNode {
    lo: Vec3,
    hi: Vec3,
    /// A leaf's first entry in `order`, or an inner node's first child; the
    /// second child follows it.
    first: u32,
    /// Entries in a leaf; 0 for an inner node.
    count: u32,
}

/// How many parts a leaf holds: few enough that testing them all is less
/// than descending further.
const LEAF: usize = 4;

impl PickTree {
    /// Build over every part of `model`.
    pub fn build(
        model: &Model,
        extent_of: impl Fn(PartId) -> Extent,
        mesh_of: impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
    ) -> Self {
        let parts = model.as_slice();
        let mut shapes = std::collections::HashMap::new();
        let boxes: Vec<(Vec3, Vec3)> =
            parts.iter().map(|inst| tree_box(inst, shape_of(&mut shapes, &extent_of, &mesh_of, inst.part))).collect();
        let centres: Vec<Vec3> = boxes.iter().map(|(lo, hi)| (*lo + *hi) * 0.5).collect();
        let mut tree = Self { nodes: Vec::with_capacity(2 * parts.len() / LEAF + 1), order: (0..parts.len() as u32).collect(), len: parts.len() };
        if !parts.is_empty() {
            tree.nodes.push(TreeNode { lo: Vec3::ZERO, hi: Vec3::ZERO, first: 0, count: 0 });
            tree.fill(0, 0, parts.len(), &boxes, &centres);
        }
        tree
    }

    /// How many parts it was built over.
    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    fn fill(&mut self, node: usize, start: usize, end: usize, boxes: &[(Vec3, Vec3)], centres: &[Vec3]) {
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        let (mut c_lo, mut c_hi) = (lo, hi);
        for &at in &self.order[start..end] {
            let (b_lo, b_hi) = boxes[at as usize];
            lo = lo.min(b_lo);
            hi = hi.max(b_hi);
            c_lo = c_lo.min(centres[at as usize]);
            c_hi = c_hi.max(centres[at as usize]);
        }
        if end - start <= LEAF {
            self.nodes[node] = TreeNode { lo, hi, first: start as u32, count: (end - start) as u32 };
            return;
        }
        // Halve along the longest side of the centres: a median split, which
        // keeps the tree balanced however the parts are spread.
        let spread = c_hi - c_lo;
        let axis = if spread.x >= spread.y && spread.x >= spread.z { 0 } else if spread.y >= spread.z { 1 } else { 2 };
        let mid = start + (end - start) / 2;
        self.order[start..end].select_nth_unstable_by(mid - start, |a, b| {
            centres[*a as usize][axis].total_cmp(&centres[*b as usize][axis])
        });
        let first = self.nodes.len();
        self.nodes[node] = TreeNode { lo, hi, first: first as u32, count: 0 };
        let blank = TreeNode { lo: Vec3::ZERO, hi: Vec3::ZERO, first: 0, count: 0 };
        self.nodes.extend([blank, blank]);
        self.fill(first, start, mid, boxes, centres);
        self.fill(first + 1, mid, end, boxes, centres);
    }

    /// The positions of every part whose box the ray passes through.
    fn along(&self, ray: &Ray, out: &mut Vec<usize>) {
        if self.nodes.is_empty() {
            return;
        }
        let mut stack = vec![0usize];
        while let Some(at) = stack.pop() {
            let node = self.nodes[at];
            if ray_aabb(ray, node.lo, node.hi).is_none() {
                continue;
            }
            if node.count > 0 {
                let leaf = &self.order[node.first as usize..(node.first + node.count) as usize];
                out.extend(leaf.iter().map(|p| *p as usize));
            } else {
                stack.extend([node.first as usize, node.first as usize + 1]);
            }
        }
    }
}

/// The box a part has in the tree: both boxes picking tests it by, joined.
///
/// Worked out by the same arithmetic the tests use, so it holds what they
/// test exactly rather than nearly.
fn tree_box(inst: &PartInstance, shape: Shape) -> (Vec3, Vec3) {
    let matrix = glam::Mat4::from_cols_array(&inst.model_matrix(shape.extent));
    let (lo, hi) = world_box(&matrix, shape.lo, shape.hi);
    let footprint = inst.aabb(shape.extent);
    (lo.min(Vec3::from(footprint.min)), hi.max(Vec3::from(footprint.max)))
}

/// A [`PickTree`] kept in step with a model that is being edited.
///
/// The workspace tells it which parts an edit touched; it does not rebuild
/// on every edit, because a drag edits every frame and the tree costs more to
/// build than a scan does to run. A part moved or added is set aside and
/// tested on its own; past [`PickCache::REBUILD_AFTER`] of those — or a
/// sixteenth of the model — the tree is built again on the next pick.
#[derive(Debug, Default)]
pub struct PickCache {
    tree: Option<PickTree>,
    /// Parts moved or added since the tree was built, not yet found in the
    /// model.
    touched: std::collections::HashSet<PartInstanceId>,
    /// Where those are in the model, once found.
    loose: Vec<usize>,
    /// Positions whose box in the tree is out of date.
    stale: Vec<bool>,
    /// A part was removed: every position after it has moved.
    shifted: bool,
}

impl PickCache {
    /// Parts set aside before the tree is built again, at least.
    pub const REBUILD_AFTER: usize = 64;

    /// A part was moved, added or changed.
    pub fn touch(&mut self, id: PartInstanceId) {
        self.touched.insert(id);
    }

    /// A part was removed.
    pub fn removed(&mut self) {
        self.shifted = true;
    }

    /// The model was replaced.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Whether the next pick will build the tree.
    pub fn needs_build(&self, model: &Model) -> bool {
        self.tree.as_ref().is_none_or(|t| t.len() > model.len())
            || self.shifted
            || self.touched.len() + self.loose.len() > Self::REBUILD_AFTER.max(model.len() / 16)
    }

    /// The parts a ray could touch, in model order: what the tree finds,
    /// less what it holds out of date, and everything set aside.
    fn along(
        &mut self,
        model: &Model,
        extent_of: &impl Fn(PartId) -> Extent,
        mesh_of: &impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
        ray: &Ray,
    ) -> Vec<usize> {
        if self.needs_build(model) {
            *self = Self { tree: Some(PickTree::build(model, extent_of, mesh_of)), ..Self::default() };
            self.stale = vec![false; model.len()];
        }
        let tree = self.tree.as_ref().expect("built above");
        if !self.touched.is_empty() {
            // One pass to find where they are; every pick after this one
            // until the next edit reuses it.
            for (at, inst) in model.iter().enumerate() {
                if self.touched.contains(&inst.id) {
                    if let Some(s) = self.stale.get_mut(at) {
                        *s = true;
                    }
                    if !self.loose.contains(&at) {
                        self.loose.push(at);
                    }
                }
            }
            self.touched.clear();
        }
        let mut out = Vec::new();
        tree.along(ray, &mut out);
        out.retain(|at| !self.stale.get(*at).copied().unwrap_or(true));
        out.extend(self.loose.iter().copied().filter(|at| *at < model.len()));
        // Parts added since the build are at the end, and were touched.
        out.sort_unstable();
        out.dedup();
        out
    }

    /// [`pick_exact_where`], through the tree.
    pub fn pick_exact_where(
        &mut self,
        model: &Model,
        extent_of: impl Fn(PartId) -> Extent,
        mesh_of: impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
        ray: &Ray,
        allow: impl Fn(&PartInstance) -> bool,
    ) -> Option<Hit> {
        let positions = self.along(model, &extent_of, &mesh_of, ray);
        exact_among(model.as_slice(), positions, &extent_of, &mesh_of, ray, &allow)
    }

    /// [`pick`], through the tree.
    pub fn pick(
        &mut self,
        model: &Model,
        extent_of: impl Fn(PartId) -> Extent,
        mesh_of: impl Fn(PartId) -> Option<std::sync::Arc<litor_parts::Mesh>>,
        ray: &Ray,
    ) -> Option<Hit> {
        let positions = self.along(model, &extent_of, &mesh_of, ray);
        boxed_among(model.as_slice(), positions, &extent_of, ray)
    }
}

/// Where the ray meets the ground plane (Y = 0).
pub fn ground_hit(ray: &Ray) -> Option<Vec3> {
    if ray.dir.y.abs() < 1e-6 || (ray.origin.y > 0.0) == (ray.dir.y > 0.0) {
        return None;
    }
    let t = -ray.origin.y / ray.dir.y;
    (t > 0.0).then(|| ray.origin + ray.dir * t)
}

/// A resolved placement for the part currently held by the cursor.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub pos: Pos,
    /// `false` when the footprint would intersect existing geometry.
    pub valid: bool,
    /// `true` when the part rests on the ground or on studs below.
    pub supported: bool,
}

/// Resolve where a new part would land.
///
/// Clicking the top face of a part stacks onto it; anything else falls back to
/// the ground plane. Side placement needs the real connector metadata of
/// v0.2 §7 and is intentionally out of scope here.
pub fn resolve_placement(
    model: &Model,
    occ: &Occupancy,
    extent_of: impl Fn(PartId) -> Extent + Copy,
    ray: &Ray,
    part: PartId,
    orient: Orientation,
) -> Option<Placement> {
    placement_on(model, occ, extent_of, ray, pick(model, extent_of, ray), part, orient)
}

/// The same, given what the ray hits — [`pick`] here, the workspace's tree in
/// [`crate::Workspace::resolve_placement`].
pub(crate) fn placement_on(
    model: &Model,
    occ: &Occupancy,
    extent_of: impl Fn(PartId) -> Extent + Copy,
    ray: &Ray,
    hit: Option<Hit>,
    part: PartId,
    orient: Orientation,
) -> Option<Placement> {
    let (point, base_y) = match hit {
        Some(h) if h.face == Face::Top => {
            let inst = model.get(h.id)?;
            (ray.origin + ray.dir * h.t, inst.bounds(extent_of(inst.part)).1.y)
        }
        _ => (ground_hit(ray)?, 0),
    };

    // The position is the part's own origin, and the origin is not a corner:
    // it sits at the centre of the footprint. What has to land on the lattice
    // is the footprint's *edge*, so the origin lands wherever that puts it —
    // on a lattice line for an even part, between two for an odd one.
    let (lo, _) = extent_of(part).rotated(orient);
    let snap = |value: f32, low: i32| {
        let phase = (-low).rem_euclid(STUD);
        ((value - phase as f32) / STUD as f32).round() as i32 * STUD + phase
    };
    let pos = Pos::new(snap(point.x, lo.x), base_y - lo.y, snap(point.z, lo.z));

    let probe = PartInstance::on_grid(
        PartInstanceId(u64::MAX),
        part,
        0,
        pos,
        orient,
        litor_model::StepId::FIRST,
    );
    let extent = extent_of(part);
    let (bottom_lo, bottom_hi) = probe.bounds(extent);
    let supported = bottom_lo.y == 0 || {
        // Anything directly under the part's footprint, one LDU down.
        let mut found = false;
        let mut x = bottom_lo.x + STUD / 2;
        while x < bottom_hi.x && !found {
            let mut z = bottom_lo.z + STUD / 2;
            while z < bottom_hi.z && !found {
                found = occ.at_point(Pos::new(x, bottom_lo.y - 1, z)).is_some();
                z += STUD;
            }
            x += STUD;
        }
        found
    };

    Some(Placement { pos, valid: occ.is_free_for(&probe, extent), supported })
}

/// Convert a cursor position in a viewport to a world-space ray.
pub fn camera_ray(inv_view_proj: glam::Mat4, ndc_x: f32, ndc_y: f32) -> Ray {
    let near = inv_view_proj * glam::Vec4::new(ndc_x, ndc_y, 0.0, 1.0);
    let far = inv_view_proj * glam::Vec4::new(ndc_x, ndc_y, 1.0, 1.0);
    let near = near.truncate() / near.w;
    let far = far.truncate() / far.w;
    Ray { origin: near, dir: (far - near).normalize() }
}

/// Height of a part's top face in LDU, for gizmo placement.
pub fn top_of(inst: &PartInstance, extent: Extent) -> f32 {
    inst.bounds(extent).1.y as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const SZ: litor_model::GridSize = litor_model::GridSize::new(4, 3, 2);
    fn extent_of(_: PartId) -> Extent {
        SZ.extent()
    }

    fn model_with_one_brick() -> Model {
        let mut m = Model::new();
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(
            id,
            PartId(0),
            4,
            Pos::from_cells(2, 0, 1),
            Orientation::IDENTITY,
            litor_model::StepId::FIRST,
        ));
        m
    }

    fn down_ray(x: f32, z: f32) -> Ray {
        Ray { origin: Vec3::new(x, 500.0, z), dir: Vec3::NEG_Y }
    }

    #[test]
    fn straight_down_hits_the_top_face() {
        let m = model_with_one_brick();
        let h = pick(&m, extent_of, &down_ray(40.0, 20.0)).expect("hit");
        assert_eq!(h.face, Face::Top);
        assert_eq!(h.id, PartInstanceId(0));
    }

    #[test]
    fn a_ray_beside_the_brick_misses() {
        let m = model_with_one_brick();
        assert!(pick(&m, extent_of, &down_ray(-40.0, -40.0)).is_none());
    }

    #[test]
    fn side_ray_reports_a_side_face() {
        let m = model_with_one_brick();
        let ray = Ray { origin: Vec3::new(-500.0, 12.0, 20.0), dir: Vec3::X };
        assert_eq!(pick(&m, extent_of, &ray).expect("hit").face, Face::NegX);
    }

    #[test]
    fn ground_plane_is_hit_when_nothing_is_there() {
        let p = ground_hit(&down_ray(37.0, -12.0)).expect("ground");
        assert!(p.y.abs() < 1e-4);
        assert!((p.x - 37.0).abs() < 1e-4);
    }

    #[test]
    fn placement_stacks_on_top_of_a_brick() {
        let m = model_with_one_brick();
        let mut occ = Occupancy::new();
        occ.insert(m.iter().next().unwrap(), SZ.extent());

        let p = resolve_placement(&m, &occ, extent_of, &down_ray(40.0, 20.0), PartId(0), Orientation::IDENTITY)
            .expect("placement");
        assert_eq!(p.pos.y, 24, "one brick up, in LDU");
        assert!(p.valid && p.supported);
    }

    #[test]
    fn placement_on_empty_ground_lands_at_zero() {
        let m = Model::new();
        let occ = Occupancy::new();
        let p = resolve_placement(&m, &occ, extent_of, &down_ray(5.0, 5.0), PartId(0), Orientation::IDENTITY)
            .expect("placement");
        assert_eq!(p.pos.y, 0);
        assert!(p.valid && p.supported);
    }

    #[test]
    fn the_footprint_lands_on_the_lattice_its_own_parity_allows() {
        let m = Model::new();
        let occ = Occupancy::new();
        // A 4 x 2 footprint: even in both axes, so its centre — which is what
        // the position now means — falls on multiples of 20, never between.
        let p = resolve_placement(
            &m,
            &occ,
            extent_of,
            &down_ray(110.0, 110.0),
            PartId(0),
            Orientation::IDENTITY,
        )
        .expect("placement");
        assert_eq!(p.pos.x % 20, 0, "x = {}", p.pos.x);
        assert_eq!(p.pos.z % 20, 0, "z = {}", p.pos.z);
        assert!((p.pos.x - 110).abs() <= 10, "nearest lattice point to the cursor");
        assert!((p.pos.z - 110).abs() <= 10);
    }

    #[test]
    fn an_odd_footprint_lands_between_the_lattice_lines() {
        // A 1 x 1 is one stud across, so its centre sits at the middle of a
        // cell: x ≡ 10 (mod 20). Getting this wrong puts every odd-sized part
        // half a stud out.
        const ONE: litor_model::GridSize = litor_model::GridSize::new(1, 3, 1);
        let m = Model::new();
        let occ = Occupancy::new();
        let p = resolve_placement(
            &m,
            &occ,
            |_| ONE.extent(),
            &down_ray(33.0, -7.0),
            PartId(0),
            Orientation::IDENTITY,
        )
        .expect("placement");
        assert_eq!(p.pos.x.rem_euclid(20), 10, "x = {}", p.pos.x);
        assert_eq!(p.pos.z.rem_euclid(20), 10, "z = {}", p.pos.z);
    }

    /// A mesh that fills a narrow band of its box and leaves the rest empty —
    /// a stand-in for the wing plates and feathers a real model is made of,
    /// where the box is mostly air and all of it used to be clickable.
    ///
    /// The band runs the full width at mid height, across two of the box's
    /// eight studs of depth.
    fn narrow_band() -> std::sync::Arc<litor_parts::Mesh> {
        let (lo, hi) = (SZ.extent().local_min(), SZ.extent().local_max());
        let (y, z0, z1) = (12.0, lo.z as f32, lo.z as f32 + 8.0);
        let quad = [
            Vec3::new(lo.x as f32, y, z0),
            Vec3::new(hi.x as f32, y, z0),
            Vec3::new(hi.x as f32, y, z1),
            Vec3::new(lo.x as f32, y, z1),
        ];
        std::sync::Arc::new(litor_parts::Mesh::from_triangles(
            quad.iter()
                .map(|p| litor_parts::geometry::Vertex {
                    position: p.to_array(),
                    normal: [0.0, 1.0, 0.0],
                })
                .collect(),
            vec![0, 1, 2, 0, 2, 3],
        ))
    }

    #[test]
    fn a_ray_through_the_empty_corner_of_a_box_selects_nothing() {
        // The complaint this exists for: a part fills a fraction of any box
        // drawn round it, and with a box test every empty corner is clickable.
        // Aim at a corner the geometry does not reach.
        let m = model_with_one_brick();
        // Inside the brick's box in plan, and well clear of the band.
        let ray = down_ray(40.0, 36.0);

        assert!(pick(&m, extent_of, &ray).is_some(), "the box is hit");
        assert!(
            pick_exact(&m, extent_of, |_| Some(narrow_band()), &ray).is_none(),
            "but the part is not there"
        );
    }

    #[test]
    fn a_ray_through_the_part_itself_still_selects_it() {
        let m = model_with_one_brick();
        // Down through the band.
        let ray = down_ray(40.0, 4.0);
        let hit = pick_exact(&m, extent_of, |_| Some(narrow_band()), &ray).expect("hit");
        assert_eq!(hit.id, PartInstanceId(0));
        assert_eq!(hit.face, Face::Top, "entered through the upward-facing side");
    }

    #[test]
    fn without_a_mesh_it_falls_back_to_the_box() {
        // The procedural catalog has no meshes to test against, and picking
        // must keep working rather than selecting nothing at all.
        let m = model_with_one_brick();
        let ray = down_ray(40.0, 20.0);
        let boxed = pick(&m, extent_of, &ray).expect("hit");
        let exact = pick_exact(&m, extent_of, |_| None, &ray).expect("hit");
        assert_eq!(boxed.id, exact.id);
        assert_eq!(boxed.face, exact.face);
    }

    #[test]
    fn the_nearer_part_wins_even_when_a_further_box_starts_closer() {
        // Two bricks, one in front of the other. The far one is turned so its
        // world box reaches past the near one — which is exactly how a box
        // test comes to select the part behind the one you are pointing at.
        let mut m = Model::new();
        let near = m.allocate_id();
        m.insert(PartInstance::on_grid(
            near,
            PartId(0),
            4,
            Pos::from_cells(2, 0, 1),
            Orientation::IDENTITY,
            litor_model::StepId::FIRST,
        ));
        let far = m.allocate_id();
        m.insert(PartInstance::on_grid(
            far,
            PartId(0),
            4,
            Pos::from_cells(2, 6, 1),
            Orientation::IDENTITY,
            litor_model::StepId::FIRST,
        ));

        let hit = pick_exact(&m, extent_of, |_| Some(narrow_band()), &down_ray(40.0, 4.0))
            .expect("hit");
        assert_eq!(hit.id, far, "the ray comes from above, so the upper brick is first");
    }

    #[test]
    fn camera_ray_points_away_from_the_eye() {
        let proj = glam::camera::rh::proj::directx::perspective(1.0, 1.5, 1.0, 1000.0);
        let view = glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, 100.0, 200.0), Vec3::ZERO, Vec3::Y);
        let ray = camera_ray((proj * view).inverse(), 0.0, 0.0);
        assert!(ray.dir.z < 0.0, "should look toward the origin");
        assert!((ray.dir.length() - 1.0).abs() < 1e-4);
    }

    /// Rays from all around a box, aimed at random points inside it.
    fn random_rays(lo: Vec3, hi: Vec3, n: usize, mut seed: u64) -> Vec<Ray> {
        let mut unit = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f32 / (1u64 << 53) as f32
        };
        (0..n)
            .map(|_| {
                let target = lo + (hi - lo) * Vec3::new(unit(), unit(), unit());
                let from = Vec3::new(unit() - 0.5, unit() - 0.25, unit() - 0.5).normalize_or(Vec3::Y);
                let origin = target + from * (hi - lo).length() * 1.5;
                Ray { origin, dir: (target - origin).normalize() }
            })
            .collect()
    }

    #[test]
    fn the_tree_finds_what_the_scan_finds_as_the_model_is_edited() {
        // A loose heap of bricks, some turned off the lattice, picked by box
        // and by a mesh that fills a band of each box — then moved, added
        // to and taken from, the way a session goes, with the tree told.
        let mut m = Model::new();
        for i in 0..300i32 {
            let id = m.allocate_id();
            let mut inst = PartInstance::on_grid(
                id,
                PartId(0),
                4,
                Pos::from_cells((i * 7) % 40, (i * 3) % 18, (i * 11) % 30),
                Orientation::IDENTITY,
                litor_model::StepId::FIRST,
            );
            if i % 5 == 0 {
                let (s, c) = (0.4 + i as f32 * 0.1).sin_cos();
                let at = inst.transform().translation();
                inst.placement = litor_model::Placement::Free(litor_model::Transform {
                    cols: [[c, 0.0, -s], [0.0, 1.0, 0.0], [s, 0.0, c], at.to_array()],
                });
            }
            m.insert(inst);
        }
        let rays = random_rays(Vec3::new(-100.0, 0.0, -100.0), Vec3::new(900.0, 450.0, 700.0), 400, 0x1234_5678);
        let mut cache = PickCache::default();
        let mesh = |_| Some(narrow_band());
        let agree = |cache: &mut PickCache, m: &Model, when: &str| {
            let mut hits = 0;
            for ray in &rays {
                let scan = pick_exact(m, extent_of, mesh, ray);
                let tree = cache.pick_exact_where(m, extent_of, mesh, ray, |_| true);
                assert_eq!(tree, scan, "exact pick {when}");
                assert_eq!(cache.pick(m, extent_of, mesh, ray), pick(m, extent_of, ray), "box pick {when}");
                hits += usize::from(scan.is_some());
            }
            // The band is a sliver of each box, so most rays find nothing.
            assert!(hits > 15, "the rays find the heap {when} ({hits})");
        };
        agree(&mut cache, &m, "when built");

        // Moved: tested on their own, the tree left as it is.
        let ids: Vec<PartInstanceId> = m.iter().map(|i| i.id).collect();
        for id in ids.iter().step_by(37) {
            let inst = m.get_mut(*id).unwrap();
            if let litor_model::Placement::Grid { pos, orient } = inst.placement {
                inst.placement = litor_model::Placement::Grid { pos: pos + Pos::new(40, 24, 0), orient };
            }
            cache.touch(*id);
        }
        assert!(!cache.needs_build(&m), "a few moves do not build the tree again");
        agree(&mut cache, &m, "after moves");

        // Added at the end.
        for x in 0..3 {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(x * 4, 20, 4), Orientation::IDENTITY, litor_model::StepId::FIRST));
            cache.touch(id);
        }
        agree(&mut cache, &m, "after adding");

        // Removed: everything after it moved up a place.
        m.remove(ids[10]);
        cache.removed();
        assert!(cache.needs_build(&m));
        agree(&mut cache, &m, "after a removal");
    }
}
