//! How much of each part can be seen from outside the model.
//!
//! LEFA's parts-buying optimizer buys a part nobody can see in whatever
//! colour is cheapest, so it needs to know which parts those are. This module
//! answers it from the geometry the package ships — the same triangles, placed
//! by the same matrices, that `model.glb` draws — never from bounding boxes:
//! a brick walled in on all six sides by other bricks has to come out hidden,
//! and one that shows through a one-stud gap has to come out seen.
//!
//! ## Method (`rays-v1`)
//!
//! [`DIRECTIONS`] directions are spread evenly over the sphere (a Fibonacci
//! sphere, so the set is the same on every run). From each, a square grid of
//! parallel rays [`spacing_mm`] apart is cast at the model from outside its
//! bounds, covering everything the model's bounding box projects onto. The
//! first opaque triangle a ray meets marks its part as seen from that
//! direction. A transparent part (LDraw alpha below 255) is marked seen too,
//! and the ray goes on through it, so what stands behind a window counts as
//! visible. A part's visibility is the share of directions from which at
//! least one ray reached it.
//!
//! This is a **sampling estimate**, like everything in `analysis.json`: a
//! face smaller than the ray spacing, or seen only edge-on, can be missed
//! from a given direction, and a part showing through a gap narrower than the
//! spacing can come out hidden. The spacing is chosen so that the side of a
//! 1 × 1 plate (8 × 3.2 mm) facing a direction is hit by several rays.
//! A score of 0 therefore means *hidden from every sampled direction*, not a
//! proof of being hidden.
//!
//! The rays are answered by a two-level bounding volume hierarchy: one tree
//! over the triangles of each distinct part, in the part's own space, and one
//! over the placed copies, whose rays are carried into the part's space by the
//! inverse of its matrix. The geometry is shared the way the glb shares it,
//! so memory follows the number of distinct parts, not the number of copies.
//!
//! ## Poses
//!
//! Only the rest pose is measured. "Hidden in every pose" would run the same
//! measurement once per saved pose — each instance placed at its segment's
//! posed transform times its rest matrix, as `rig.json` describes — and keep,
//! per instance, the *largest* share seen in any pose: a part is safe to buy
//! in any colour only when that maximum is 0.

use glam::{Affine3A, Vec3};

use crate::glb;

/// The name `analysis.json` gives this method. Bump it when the method
/// changes in a way that moves the numbers.
pub const METHOD: &str = "rays-v1";

/// How many directions are sampled. A power of two, so every share is an
/// exact binary fraction and prints without noise.
pub const DIRECTIONS: u32 = 64;

/// The ray spacing a model gets unless it is too large for it, millimetres.
/// Half the height of a plate (3.2 mm): the side face of a 1 × 1 plate
/// (8 × 3.2 mm) turned towards a direction is crossed by at least two rows
/// of five rays.
pub const TARGET_SPACING_MM: f32 = 1.6;

/// At most this many rays along the diagonal of the model's bounding box,
/// per direction. Above `TARGET_SPACING_MM × MAX_RAYS_ACROSS` (≈ 820 mm
/// across) the spacing grows with the model instead, so the work stays
/// bounded; a 1 × 1 plate's side is then crossed by fewer rays.
pub const MAX_RAYS_ACROSS: f32 = 512.0;

/// The ray spacing used for a model whose bounding box has this diagonal.
pub fn spacing_mm(diagonal_mm: f32) -> f32 {
    TARGET_SPACING_MM.max(diagonal_mm / MAX_RAYS_ACROSS)
}

/// What [`measure`] found.
#[derive(Debug, Clone)]
pub struct Measured {
    pub directions: u32,
    pub spacing_mm: f32,
    /// One entry per instance handed to [`measure`], in the same order: the
    /// share of directions it was seen from, `0.0..=1.0`. `None` when it
    /// could not be measured — a part with no triangles, or a matrix that
    /// cannot be inverted.
    pub share: Vec<Option<f32>>,
}

/// Measure how visible every instance is. `parts` and `instances` are what
/// [`glb::write`] takes, so the measurement is of exactly the drawn geometry.
pub fn measure(parts: &[glb::Part], instances: &[glb::Instance]) -> Measured {
    // One triangle tree per part kind that has any triangles.
    let meshes: Vec<Option<Mesh>> = parts.iter().map(Mesh::new).collect();

    let mut opaque = Vec::new();
    let mut clear = Vec::new();
    let mut bounds = Aabb::EMPTY;
    let mut measurable = vec![false; instances.len()];
    for (slot, inst) in instances.iter().enumerate() {
        let Some(mesh) = meshes.get(inst.part as usize).and_then(Option::as_ref) else {
            continue;
        };
        let world = Affine3A::from_mat4(inst.matrix);
        let inverse = world.inverse();
        if !inverse.is_finite() || world.matrix3.determinant().abs() < 1e-12 {
            continue;
        }
        let root = mesh.bvh.nodes[0];
        let mut b = Aabb::EMPTY;
        for c in 0..8 {
            let corner = Vec3::new(
                if c & 1 == 0 { root.min.x } else { root.max.x },
                if c & 2 == 0 { root.min.y } else { root.max.y },
                if c & 4 == 0 { root.min.z } else { root.max.z },
            );
            b.grow_point(world.transform_point3(corner));
        }
        bounds.grow(&b);
        measurable[slot] = true;
        let item = Item {
            inverse,
            mesh: inst.part,
            slot: slot as u32,
        };
        if inst.alpha < 255 {
            clear.push((item, b));
        } else {
            opaque.push((item, b));
        }
    }
    let opaque = Scene::new(opaque);
    let clear = Scene::new(clear);

    let diagonal = if bounds.is_empty() {
        0.0
    } else {
        (bounds.max - bounds.min).length()
    };
    let spacing = spacing_mm(diagonal);
    let mut seen_from = vec![0u32; instances.len()];
    // The last direction each instance was counted for, so one direction
    // counts once however many of its rays hit.
    let mut stamp = vec![u32::MAX; instances.len()];

    if !bounds.is_empty() {
        for k in 0..DIRECTIONS {
            let toward = -fibonacci(k, DIRECTIONS);
            let (u, v) = basis(toward);
            let (mut ulo, mut uhi) = (f32::INFINITY, f32::NEG_INFINITY);
            let (mut vlo, mut vhi) = (f32::INFINITY, f32::NEG_INFINITY);
            let mut dlo = f32::INFINITY;
            for c in 0..8 {
                let p = Vec3::new(
                    if c & 1 == 0 {
                        bounds.min.x
                    } else {
                        bounds.max.x
                    },
                    if c & 2 == 0 {
                        bounds.min.y
                    } else {
                        bounds.max.y
                    },
                    if c & 4 == 0 {
                        bounds.min.z
                    } else {
                        bounds.max.z
                    },
                );
                ulo = ulo.min(p.dot(u));
                uhi = uhi.max(p.dot(u));
                vlo = vlo.min(p.dot(v));
                vhi = vhi.max(p.dot(v));
                dlo = dlo.min(p.dot(toward));
            }
            // Start each ray a millimetre outside the bounds.
            let behind = toward * (dlo - 1.0);
            // A different sub-ray offset per direction, so the grid never
            // lines up with the seams between bricks the same way twice.
            let (ju, jv) = (frac(k as f32 * 0.618_034), frac(k as f32 * 0.754_877_7));
            let nu = ((uhi - ulo) / spacing).ceil() as u32 + 1;
            let nv = ((vhi - vlo) / spacing).ceil() as u32 + 1;
            let ray = Ray::new(Vec3::ZERO, toward);
            for j in 0..nv {
                let b = vlo + (j as f32 + jv - 0.5) * spacing;
                for i in 0..nu {
                    let a = ulo + (i as f32 + ju - 0.5) * spacing;
                    let origin = behind + u * a + v * b;
                    let ray = Ray { origin, ..ray };
                    let mut mark = |slot: u32| {
                        let s = slot as usize;
                        if stamp[s] != k {
                            stamp[s] = k;
                            seen_from[s] += 1;
                        }
                    };
                    let (t, hit) = opaque.closest(&ray, &meshes);
                    if let Some(slot) = hit {
                        mark(slot);
                    }
                    clear.every_before(&ray, t, &meshes, &mut mark);
                }
            }
        }
    }

    Measured {
        directions: DIRECTIONS,
        spacing_mm: spacing,
        share: measurable
            .iter()
            .zip(&seen_from)
            .map(|(&ok, &n)| ok.then(|| n as f32 / DIRECTIONS as f32))
            .collect(),
    }
}

/// The `k`-th of `n` points of a Fibonacci sphere: unit vectors spread
/// evenly, the same set every run.
fn fibonacci(k: u32, n: u32) -> Vec3 {
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let y = 1.0 - (k as f32 + 0.5) * 2.0 / n as f32;
    let r = (1.0 - y * y).max(0.0).sqrt();
    let phi = k as f32 * golden;
    Vec3::new(phi.cos() * r, y, phi.sin() * r)
}

/// Two unit vectors across `d`.
fn basis(d: Vec3) -> (Vec3, Vec3) {
    let up = if d.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let u = up.cross(d).normalize();
    (u, d.cross(u))
}

fn frac(x: f32) -> f32 {
    x - x.floor()
}

// ---------------------------------------------------------------------------
// Rays and boxes
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy)]
struct Ray {
    origin: Vec3,
    dir: Vec3,
    inv: Vec3,
}

impl Ray {
    fn new(origin: Vec3, dir: Vec3) -> Self {
        // A zero component would make 0 × ∞ in the slab test.
        let safe = |c: f32| {
            if c.abs() < 1e-12 {
                1e12f32.copysign(c)
            } else {
                1.0 / c
            }
        };
        Self {
            origin,
            dir,
            inv: Vec3::new(safe(dir.x), safe(dir.y), safe(dir.z)),
        }
    }

    /// The same ray in a part's own space. The direction is not normalised,
    /// so a distance along it is the same distance along the world ray.
    fn into(&self, inverse: &Affine3A) -> Self {
        Self::new(
            inverse.transform_point3(self.origin),
            inverse.transform_vector3(self.dir),
        )
    }
}

#[derive(Debug, Clone, Copy)]
struct Aabb {
    min: Vec3,
    max: Vec3,
}

impl Aabb {
    const EMPTY: Self = Self {
        min: Vec3::splat(f32::INFINITY),
        max: Vec3::splat(f32::NEG_INFINITY),
    };

    fn is_empty(&self) -> bool {
        self.min.x > self.max.x
    }

    fn grow_point(&mut self, p: Vec3) {
        self.min = self.min.min(p);
        self.max = self.max.max(p);
    }

    fn grow(&mut self, b: &Aabb) {
        self.min = self.min.min(b.min);
        self.max = self.max.max(b.max);
    }

    fn centre(&self) -> Vec3 {
        (self.min + self.max) * 0.5
    }

    /// Half the surface area, which is all the SAH needs.
    fn half_area(&self) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        let e = self.max - self.min;
        e.x * e.y + e.y * e.z + e.z * e.x
    }
}

// ---------------------------------------------------------------------------
// The bounding volume hierarchy
// ---------------------------------------------------------------------------

/// A leaf when `count > 0` (primitives `start..start + count`); otherwise its
/// two children are the nodes `start` and `start + 1`.
#[derive(Debug, Clone, Copy)]
struct Node {
    min: Vec3,
    max: Vec3,
    start: u32,
    count: u32,
}

impl Node {
    /// Where the ray enters the box, or `None` when it misses it or enters
    /// beyond `tmax`.
    #[inline]
    fn enter(&self, ray: &Ray, tmax: f32) -> Option<f32> {
        let t1 = (self.min - ray.origin) * ray.inv;
        let t2 = (self.max - ray.origin) * ray.inv;
        let near = t1.min(t2).max_element().max(0.0);
        let far = t1.max(t2).min_element().min(tmax);
        (near <= far).then_some(near)
    }
}

struct Bvh {
    nodes: Vec<Node>,
    /// Primitive indices in leaf order.
    order: Vec<u32>,
}

/// SAH bins per axis.
const BINS: usize = 12;
/// A node with more primitives than this is split even when the SAH would
/// keep it whole.
const MAX_LEAF: usize = 8;

impl Bvh {
    /// A binned-SAH tree over `boxes`. Never empty: no boxes give one empty
    /// leaf that no ray enters.
    fn build(boxes: &[Aabb]) -> Self {
        let mut order: Vec<u32> = (0..boxes.len() as u32).collect();
        let mut nodes = vec![Node {
            min: Aabb::EMPTY.min,
            max: Aabb::EMPTY.max,
            start: 0,
            count: boxes.len() as u32,
        }];
        let centres: Vec<Vec3> = boxes.iter().map(Aabb::centre).collect();
        let mut work = vec![(0usize, 0usize, boxes.len())];
        while let Some((at, start, end)) = work.pop() {
            let mut bounds = Aabb::EMPTY;
            let mut cb = Aabb::EMPTY;
            for &p in &order[start..end] {
                bounds.grow(&boxes[p as usize]);
                cb.grow_point(centres[p as usize]);
            }
            nodes[at] = Node {
                min: bounds.min,
                max: bounds.max,
                start: start as u32,
                count: (end - start) as u32,
            };
            let count = end - start;
            if count <= 2 || cb.is_empty() {
                continue;
            }
            let Some((axis, split, cost)) = best_split(boxes, &centres, &order[start..end], &cb)
            else {
                continue;
            };
            let leaf_cost = count as f32;
            if cost >= leaf_cost && count <= MAX_LEAF {
                continue;
            }
            let lo = cb.min[axis];
            let scale = BINS as f32 / (cb.max[axis] - lo);
            let bin = |p: u32| (((centres[p as usize][axis] - lo) * scale) as usize).min(BINS - 1);
            // Partition in place: bins below `split` to the left.
            let (mut i, mut j) = (start, end);
            while i < j {
                if bin(order[i]) < split {
                    i += 1;
                } else {
                    j -= 1;
                    order.swap(i, j);
                }
            }
            let mid = if i == start || i == end {
                start + count / 2
            } else {
                i
            };
            let left = nodes.len();
            nodes.push(nodes[at]);
            nodes.push(nodes[at]);
            nodes[at].start = left as u32;
            nodes[at].count = 0;
            work.push((left, start, mid));
            work.push((left + 1, mid, end));
        }
        Self { nodes, order }
    }

    /// Visit every leaf primitive whose box the ray enters before `*tmax`,
    /// nearest boxes first. `leaf` may shorten `*tmax`, and returns true to
    /// stop.
    #[inline]
    fn traverse(&self, ray: &Ray, tmax: &mut f32, mut leaf: impl FnMut(u32, &mut f32) -> bool) {
        let Some(t) = self.nodes[0].enter(ray, *tmax) else {
            return;
        };
        let mut stack = [(0u32, 0f32); 64];
        stack[0] = (0, t);
        let mut sp = 1;
        while sp > 0 {
            sp -= 1;
            let (at, near) = stack[sp];
            if near > *tmax {
                continue;
            }
            let n = &self.nodes[at as usize];
            if n.count > 0 {
                for k in n.start..n.start + n.count {
                    if leaf(k, tmax) {
                        return;
                    }
                }
                continue;
            }
            let (a, b) = (n.start, n.start + 1);
            let ta = self.nodes[a as usize].enter(ray, *tmax);
            let tb = self.nodes[b as usize].enter(ray, *tmax);
            // Push the far child first, so the near one is popped next.
            match (ta, tb) {
                (Some(x), Some(y)) => {
                    let (first, second) = if x <= y {
                        ((a, x), (b, y))
                    } else {
                        ((b, y), (a, x))
                    };
                    if sp + 2 > stack.len() {
                        // Deeper than any tree built here; fall back to the
                        // near child alone rather than overrun.
                        stack[sp] = first;
                        sp += 1;
                    } else {
                        stack[sp] = second;
                        stack[sp + 1] = first;
                        sp += 2;
                    }
                }
                (Some(x), None) => {
                    stack[sp] = (a, x);
                    sp += 1;
                }
                (None, Some(y)) => {
                    stack[sp] = (b, y);
                    sp += 1;
                }
                (None, None) => {}
            }
        }
    }
}

/// The cheapest binned split of `order` on any axis: `(axis, first bin of
/// the right side, SAH cost)`, the cost in units of one primitive test.
fn best_split(
    boxes: &[Aabb],
    centres: &[Vec3],
    order: &[u32],
    cb: &Aabb,
) -> Option<(usize, usize, f32)> {
    let mut best: Option<(usize, usize, f32)> = None;
    let parent = {
        let mut b = Aabb::EMPTY;
        for &p in order {
            b.grow(&boxes[p as usize]);
        }
        b.half_area()
    };
    if parent <= 0.0 {
        return None;
    }
    for axis in 0..3 {
        let lo = cb.min[axis];
        let extent = cb.max[axis] - lo;
        if extent <= 1e-9 {
            continue;
        }
        let scale = BINS as f32 / extent;
        let mut bins = [(Aabb::EMPTY, 0u32); BINS];
        for &p in order {
            let i = (((centres[p as usize][axis] - lo) * scale) as usize).min(BINS - 1);
            bins[i].0.grow(&boxes[p as usize]);
            bins[i].1 += 1;
        }
        // Sweep from the right, then from the left.
        let mut right = [(0f32, 0u32); BINS];
        let (mut acc, mut n) = (Aabb::EMPTY, 0);
        for i in (1..BINS).rev() {
            acc.grow(&bins[i].0);
            n += bins[i].1;
            right[i] = (acc.half_area(), n);
        }
        let (mut acc, mut n) = (Aabb::EMPTY, 0);
        for split in 1..BINS {
            acc.grow(&bins[split - 1].0);
            n += bins[split - 1].1;
            let (ra, rn) = right[split];
            if n == 0 || rn == 0 {
                continue;
            }
            let cost = 1.0 + (acc.half_area() * n as f32 + ra * rn as f32) / parent;
            if best.is_none_or(|(_, _, c)| cost < c) {
                best = Some((axis, split, cost));
            }
        }
    }
    best
}

// ---------------------------------------------------------------------------
// Triangles of one part, and the placed copies
// ---------------------------------------------------------------------------

/// A triangle as Möller–Trumbore wants it: a corner and the two edges from it.
#[derive(Debug, Clone, Copy)]
struct Tri {
    v0: Vec3,
    e1: Vec3,
    e2: Vec3,
}

/// How far outside its edges a ray may pass and still hit a triangle, in
/// barycentric units. Bricks meet edge to edge; without a little overlap a
/// ray down the seam between two faces could slip through both.
const EDGE_SLACK: f32 = 1e-4;

impl Tri {
    #[inline]
    fn hit(&self, ray: &Ray, tmax: f32) -> Option<f32> {
        let p = ray.dir.cross(self.e2);
        let det = self.e1.dot(p);
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let s = ray.origin - self.v0;
        let u = s.dot(p) * inv;
        if !(-EDGE_SLACK..=1.0 + EDGE_SLACK).contains(&u) {
            return None;
        }
        let q = s.cross(self.e1);
        let v = ray.dir.dot(q) * inv;
        if v < -EDGE_SLACK || u + v > 1.0 + EDGE_SLACK {
            return None;
        }
        let t = self.e2.dot(q) * inv;
        (t > 0.0 && t < tmax).then_some(t)
    }
}

/// One part kind's triangles in its own space, in leaf order.
struct Mesh {
    bvh: Bvh,
    tris: Vec<Tri>,
}

impl Mesh {
    fn new(part: &glb::Part) -> Option<Self> {
        let at = |i: u32| part.positions.get(i as usize).copied().map(Vec3::from);
        let mut tris = Vec::with_capacity(part.indices.len() / 3);
        let mut boxes = Vec::with_capacity(part.indices.len() / 3);
        for &[i, j, k] in part.indices.as_chunks::<3>().0 {
            let (Some(a), Some(b), Some(c)) = (at(i), at(j), at(k)) else {
                continue;
            };
            let mut bx = Aabb::EMPTY;
            bx.grow_point(a);
            bx.grow_point(b);
            bx.grow_point(c);
            tris.push(Tri {
                v0: a,
                e1: b - a,
                e2: c - a,
            });
            boxes.push(bx);
        }
        if tris.is_empty() {
            return None;
        }
        let bvh = Bvh::build(&boxes);
        let tris = bvh.order.iter().map(|&i| tris[i as usize]).collect();
        Some(Self { bvh, tris })
    }

    /// The nearest hit closer than `tmax`.
    fn closest(&self, ray: &Ray, tmax: f32) -> Option<f32> {
        let mut t = tmax;
        let mut hit = None;
        self.bvh.traverse(ray, &mut t, |k, t| {
            if let Some(h) = self.tris[k as usize].hit(ray, *t) {
                *t = h;
                hit = Some(h);
            }
            false
        });
        hit
    }

    /// Whether anything is hit closer than `tmax`.
    fn any(&self, ray: &Ray, tmax: f32) -> bool {
        let mut t = tmax;
        let mut hit = false;
        self.bvh.traverse(ray, &mut t, |k, t| {
            hit = self.tris[k as usize].hit(ray, *t).is_some();
            hit
        });
        hit
    }
}

/// One placed copy.
#[derive(Debug, Clone, Copy)]
struct Item {
    /// World to part space.
    inverse: Affine3A,
    /// Index into the meshes.
    mesh: u32,
    /// Index into the instances handed to [`measure`].
    slot: u32,
}

/// A tree over placed copies.
struct Scene {
    bvh: Bvh,
    items: Vec<Item>,
}

impl Scene {
    fn new(placed: Vec<(Item, Aabb)>) -> Self {
        let boxes: Vec<Aabb> = placed.iter().map(|(_, b)| *b).collect();
        let bvh = Bvh::build(&boxes);
        let items = bvh.order.iter().map(|&i| placed[i as usize].0).collect();
        Self { bvh, items }
    }

    /// The distance to the nearest hit, and whose it is.
    fn closest(&self, ray: &Ray, meshes: &[Option<Mesh>]) -> (f32, Option<u32>) {
        let mut t = f32::INFINITY;
        let mut hit = None;
        if self.items.is_empty() {
            return (t, hit);
        }
        self.bvh.traverse(ray, &mut t, |k, t| {
            let item = &self.items[k as usize];
            if let Some(mesh) = &meshes[item.mesh as usize]
                && let Some(h) = mesh.closest(&ray.into(&item.inverse), *t)
            {
                *t = h;
                hit = Some(item.slot);
            }
            false
        });
        (t, hit)
    }

    /// Call `mark` for every copy the ray hits before `tmax`.
    fn every_before(
        &self,
        ray: &Ray,
        tmax: f32,
        meshes: &[Option<Mesh>],
        mark: &mut impl FnMut(u32),
    ) {
        if self.items.is_empty() {
            return;
        }
        let mut t = tmax;
        self.bvh.traverse(ray, &mut t, |k, t| {
            let item = &self.items[k as usize];
            if let Some(mesh) = &meshes[item.mesh as usize]
                && mesh.any(&ray.into(&item.inverse), *t)
            {
                mark(item.slot);
            }
            false
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Mat4;

    /// An axis-aligned box from `0` to `size`, twelve triangles, closed.
    fn cube(size: Vec3) -> glb::Part {
        let c = |i: u32| {
            [
                if i & 1 == 0 { 0.0 } else { size.x },
                if i & 2 == 0 { 0.0 } else { size.y },
                if i & 4 == 0 { 0.0 } else { size.z },
            ]
        };
        let positions = (0..8).map(c).collect();
        // Faces as quads of corner indices.
        let quads = [
            [0, 1, 3, 2],
            [4, 6, 7, 5],
            [0, 4, 5, 1],
            [2, 3, 7, 6],
            [0, 2, 6, 4],
            [1, 5, 7, 3],
        ];
        let indices = quads
            .iter()
            .flat_map(|q| [q[0], q[1], q[2], q[0], q[2], q[3]])
            .collect();
        glb::Part {
            designation: "cube".into(),
            positions,
            normals: vec![[0.0, 1.0, 0.0]; 8],
            indices,
            kind: 0,
            prefix_of: None,
        }
    }

    fn at(index: u32, x: f32, y: f32, z: f32, alpha: u8) -> glb::Instance {
        glb::Instance {
            index,
            part: 0,
            matrix: Mat4::from_translation(Vec3::new(x, y, z)),
            color: [1.0, 1.0, 1.0, alpha as f32 / 255.0],
            alpha,
        }
    }

    /// 3 × 3 × 3 cubes of 8 mm; the centre one is slot 13.
    fn shell(clear: Option<usize>) -> Vec<glb::Instance> {
        let mut out = Vec::new();
        for z in 0..3 {
            for y in 0..3 {
                for x in 0..3 {
                    let n = out.len();
                    let alpha = if clear == Some(n) { 128 } else { 255 };
                    out.push(at(
                        n as u32,
                        x as f32 * 8.0,
                        y as f32 * 8.0,
                        z as f32 * 8.0,
                        alpha,
                    ));
                }
            }
        }
        out
    }

    #[test]
    fn directions_cover_the_sphere_evenly() {
        let dirs: Vec<Vec3> = (0..DIRECTIONS).map(|k| fibonacci(k, DIRECTIONS)).collect();
        assert!(dirs.iter().all(|d| (d.length() - 1.0).abs() < 1e-5));
        let mean = dirs.iter().copied().sum::<Vec3>() / DIRECTIONS as f32;
        assert!(mean.length() < 0.05, "balanced: {mean}");
    }

    #[test]
    fn a_lone_box_is_seen_from_everywhere() {
        let m = measure(&[cube(Vec3::splat(8.0))], &[at(0, 0.0, 0.0, 0.0, 255)]);
        assert_eq!(m.share, [Some(1.0)]);
    }

    #[test]
    fn a_box_walled_in_on_every_side_is_hidden_and_its_walls_are_not() {
        let m = measure(&[cube(Vec3::splat(8.0))], &shell(None));
        assert_eq!(m.share[13], Some(0.0));
        for (i, s) in m.share.iter().enumerate() {
            if i != 13 {
                assert!(s.unwrap() > 0.0, "shell box {i} is seen");
            }
        }
        // A corner sees a full octant's worth more than a face centre.
        assert!(m.share[0].unwrap() > m.share[4].unwrap());
    }

    #[test]
    fn a_window_in_the_wall_shows_what_is_behind_it() {
        // Slot 14 is the +x face centre.
        let m = measure(&[cube(Vec3::splat(8.0))], &shell(Some(14)));
        assert!(m.share[13].unwrap() > 0.0, "seen through the window");
        assert!(m.share[14].unwrap() > 0.0, "the window itself is seen");
    }

    #[test]
    fn a_box_behind_a_wall_is_still_seen_from_the_other_sides() {
        let wall = glb::Part {
            designation: "wall".into(),
            ..cube(Vec3::new(40.0, 40.0, 4.0))
        };
        let instances = [
            at(0, 0.0, 0.0, 0.0, 255),
            glb::Instance {
                part: 1,
                ..at(1, -16.0, -16.0, 10.0, 255)
            },
        ];
        let m = measure(&[cube(Vec3::splat(8.0)), wall], &instances);
        let behind = m.share[0].unwrap();
        assert!(behind > 0.3 && behind < 1.0, "{behind}");
        assert_eq!(m.share[1], Some(1.0));
    }

    #[test]
    fn a_rotated_and_mirrored_copy_is_hit_where_it_is_drawn() {
        // Inside a shell, turned and mirrored, it is still hidden; on its own
        // it is still seen.
        let mut inside = shell(None);
        inside[13].matrix = Mat4::from_translation(Vec3::new(16.0, 8.0, 8.0))
            * Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0))
            * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2)
            * Mat4::from_translation(Vec3::new(-8.0, 0.0, 0.0));
        let m = measure(&[cube(Vec3::splat(8.0))], &inside);
        assert_eq!(m.share[13], Some(0.0));
        let alone = measure(&[cube(Vec3::splat(8.0))], &inside[13..14]);
        assert_eq!(alone.share, [Some(1.0)]);
    }

    #[test]
    fn a_part_without_triangles_is_not_measured() {
        let empty = glb::Part {
            designation: "none".into(),
            positions: Vec::new(),
            normals: Vec::new(),
            indices: Vec::new(),
            kind: 0,
            prefix_of: None,
        };
        let m = measure(&[empty], &[at(0, 0.0, 0.0, 0.0, 255)]);
        assert_eq!(m.share, [None]);
    }

    #[test]
    fn the_spacing_holds_until_the_model_is_large() {
        assert_eq!(spacing_mm(100.0), TARGET_SPACING_MM);
        assert_eq!(spacing_mm(2048.0), 4.0);
    }
}
