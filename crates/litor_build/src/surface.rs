//! A part's body as the triangles it is drawn with, and whether two of them
//! really run into each other — or only touch.
//!
//! Collisions used to be the convex hulls of two parts' bodies meeting. On
//! the bundled sample — an official set, which builds — that was 591 pairs,
//! and nearly all of them were a part sitting in the empty corner of a
//! bracket, a corner plate, an arch or a curved slope: inside the hull,
//! nowhere near the material. A concave part's hull fills exactly the room
//! other parts are built into. So the faces themselves are asked:
//!
//! * **Two faces go through each other.** Each crosses the other's plane, the
//!   two crossings share a stretch of line, and the overlap they bound is
//!   deeper than a fit ([`PRESS_FIT`]) every way it can be measured: how far
//!   each face goes past the other, and — where the two end at opposite ends
//!   of their shared stretch, which is two walls overlapping in a corner —
//!   how long that stretch is. A wall through a wall, a corner into a face.
//!   Faces that only meet — a brick on a brick, a plate against a wall — end
//!   on each other, which is touching.
//! * **Two faces lie on each other facing the same way.** Material is behind
//!   a face, so two faces in one plane with their backs to the same side have
//!   material in the same place behind them. That is the overlap crossing
//!   cannot see: two bricks in one place, or one slid a fraction of a wall
//!   into the other, have every face either on another face or ending on one.
//!   Faces in one plane facing *opposite* ways are two parts pressed together
//!   — contact, not collision.
//!
//! A face the library draws without a side to it (a double-sided face, as
//! uncertified parts and `NOCLIP` sections have) cannot say which side its
//! material is on, so it takes part only in the first test.
//!
//! Studs and underside tubes are left out of the collision check: a stud goes
//! into the next part, and that is a connection. [`touches`] counts them,
//! because a stud in somebody's hole is contact.

use glam::{Mat3, Mat4, Vec3};

/// One face, in part space.
#[derive(Debug, Clone, Copy)]
struct Tri {
    v: [Vec3; 3],
    /// Unit, outward.
    n: Vec3,
    /// Whether `n` says which side the material is on.
    oriented: bool,
}

impl Tri {
    fn lo(&self) -> Vec3 {
        self.v[0].min(self.v[1]).min(self.v[2])
    }
    fn hi(&self) -> Vec3 {
        self.v[0].max(self.v[1]).max(self.v[2])
    }
    fn moved(&self, m: &Mat4, normals: &Mat3) -> Self {
        Self {
            v: self.v.map(|p| m.transform_point3(p)),
            n: (*normals * self.n).normalize_or_zero(),
            oriented: self.oriented,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Node {
    lo: Vec3,
    hi: Vec3,
    /// A leaf holds `count` triangles from `first`; an inner node has its two
    /// children at `first` and `first + 1`.
    first: u32,
    count: u32,
}

/// See the module documentation.
#[derive(Debug, Clone, Default)]
pub struct Surface {
    tris: Vec<Tri>,
    nodes: Vec<Node>,
}

const LEAF: usize = 4;

/// Less than this through a plane is ending on it, LDU: float rounding, not
/// geometry.
const GRAZE: f32 = 0.01;

/// Overlap of two boxes, grown by `by`.
fn boxes_meet(alo: Vec3, ahi: Vec3, blo: Vec3, bhi: Vec3, by: f32) -> bool {
    alo.x <= bhi.x + by && blo.x <= ahi.x + by && alo.y <= bhi.y + by && blo.y <= ahi.y + by && alo.z <= bhi.z + by && blo.z <= ahi.z + by
}

impl Surface {
    /// From triangles as corner triples, wound outward.
    ///
    /// A face that appears twice, once each way round, is how the library
    /// draws a face with no side to it; it is kept once, unoriented.
    pub fn new(faces: impl IntoIterator<Item = [Vec3; 3]>) -> Self {
        let key = |p: Vec3| [(p.x * 64.0).round() as i32, (p.y * 64.0).round() as i32, (p.z * 64.0).round() as i32];
        let mut tris: Vec<Tri> = Vec::new();
        let mut keys: Vec<([[i32; 3]; 3], u32)> = Vec::new();
        for v in faces {
            let n = (v[1] - v[0]).cross(v[2] - v[0]);
            if n.length_squared() < 1e-8 {
                continue;
            }
            let mut k = v.map(key);
            k.sort();
            keys.push((k, tris.len() as u32));
            tris.push(Tri { v, n: n.normalize(), oriented: true });
        }
        // The same corners twice: the other way round makes the face two-sided;
        // the same way round is a duplicate. Either way it is kept once, the
        // first time it came.
        keys.sort_unstable();
        let mut keep = vec![true; tris.len()];
        let mut i = 0;
        while i < keys.len() {
            let first = keys[i].1 as usize;
            let mut j = i + 1;
            while j < keys.len() && keys[j].0 == keys[i].0 {
                let other = keys[j].1 as usize;
                keep[other] = false;
                if tris[first].n.dot(tris[other].n) < 0.0 {
                    tris[first].oriented = false;
                }
                j += 1;
            }
            i = j;
        }
        let mut at = 0;
        tris.retain(|_| {
            at += 1;
            keep[at - 1]
        });
        let mut s = Self { tris, nodes: Vec::new() };
        s.build();
        s
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }

    pub fn len(&self) -> usize {
        self.tris.len()
    }

    fn build(&mut self) {
        if self.tris.is_empty() {
            return;
        }
        let n = self.tris.len();
        self.nodes.push(Node { lo: Vec3::ZERO, hi: Vec3::ZERO, first: 0, count: n as u32 });
        let mut stack = vec![0usize];
        while let Some(at) = stack.pop() {
            let (first, count) = (self.nodes[at].first as usize, self.nodes[at].count as usize);
            let range = &mut self.tris[first..first + count];
            let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
            let (mut clo, mut chi) = (lo, hi);
            for t in range.iter() {
                lo = lo.min(t.lo());
                hi = hi.max(t.hi());
                let c = (t.v[0] + t.v[1] + t.v[2]) / 3.0;
                clo = clo.min(c);
                chi = chi.max(c);
            }
            self.nodes[at].lo = lo;
            self.nodes[at].hi = hi;
            if count <= LEAF {
                continue;
            }
            let span = chi - clo;
            let axis = if span.x >= span.y && span.x >= span.z { 0 } else if span.y >= span.z { 1 } else { 2 };
            let mid = count / 2;
            range.select_nth_unstable_by(mid, |a, b| {
                let ca = a.v[0][axis] + a.v[1][axis] + a.v[2][axis];
                let cb = b.v[0][axis] + b.v[1][axis] + b.v[2][axis];
                ca.total_cmp(&cb)
            });
            let left = self.nodes.len();
            self.nodes.push(Node { lo, hi, first: first as u32, count: mid as u32 });
            self.nodes.push(Node { lo, hi, first: (first + mid) as u32, count: (count - mid) as u32 });
            self.nodes[at].first = left as u32;
            self.nodes[at].count = 0;
            stack.push(left);
            stack.push(left + 1);
        }
    }

    /// The box around every face, part space.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        self.nodes.first().map(|n| (n.lo, n.hi))
    }

    /// How far along the ray from `origin` along `dir` (part space) it first
    /// meets a face, either side of it: what a pointer looking at the part
    /// sees first. `None` when it meets none, or only ones behind it.
    ///
    /// Through the tree: a few boxes and the few faces in the boxes the ray
    /// goes through, whatever the part's size.
    pub fn first_hit(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        if self.nodes.is_empty() {
            return None;
        }
        let inv = Vec3::new(1.0 / dir.x, 1.0 / dir.y, 1.0 / dir.z);
        // The ray's entry into a box, short of `best`.
        let enters = |lo: Vec3, hi: Vec3, best: f32| -> bool {
            let (t0, t1) = ((lo - origin) * inv, (hi - origin) * inv);
            let (near, far) = (t0.min(t1), t0.max(t1));
            // A ray along an axis has NaN on the axis it is square to when it
            // starts on a face: `min` and `max` take the number.
            let enter = near.x.max(near.y).max(near.z).max(0.0);
            let leave = far.x.min(far.y).min(far.z);
            enter <= leave && enter <= best
        };
        let mut best = f32::INFINITY;
        let mut stack = [0u32; 48];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = self.nodes[stack[top] as usize];
            if !enters(node.lo, node.hi, best) {
                continue;
            }
            if node.count > 0 {
                for t in &self.tris[node.first as usize..(node.first + node.count) as usize] {
                    if let Some(at) = ray_face(origin, dir, &t.v) {
                        best = best.min(at);
                    }
                }
            } else {
                stack[top] = node.first;
                stack[top + 1] = node.first + 1;
                top += 2;
            }
        }
        best.is_finite().then_some(best)
    }

    /// How far along the ray the pointer sees into the part: [`Surface::first_hit`],
    /// or when the ray meets no face and yet goes through the part's box —
    /// a line that runs through a hollow, out of a hole of its roof — where
    /// it leaves the box: nothing of the part is in the way of what is
    /// along it.
    pub fn sees_to(&self, origin: Vec3, dir: Vec3) -> Option<f32> {
        if let Some(t) = self.first_hit(origin, dir) {
            return Some(t);
        }
        let node = self.nodes.first()?;
        let inv = Vec3::new(1.0 / dir.x, 1.0 / dir.y, 1.0 / dir.z);
        let (t0, t1) = ((node.lo - origin) * inv, (node.hi - origin) * inv);
        let (near, far) = (t0.min(t1), t0.max(t1));
        let (enter, leave) = (near.x.max(near.y).max(near.z), far.x.min(far.y).min(far.z));
        (enter <= leave && leave > 0.0).then_some(leave)
    }

    /// Every face whose box meets `lo..hi` grown by `by`.
    fn within(&self, lo: Vec3, hi: Vec3, by: f32, out: &mut Vec<usize>) {
        if self.nodes.is_empty() {
            return;
        }
        // Depth-first, one more place on the stack for each level of the
        // tree: a tree of 2^40 faces would not fill it. Asked once for each
        // face of a part, where a `Vec` was an allocation each.
        let mut stack = [0u32; 48];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = self.nodes[stack[top] as usize];
            if !boxes_meet(node.lo, node.hi, lo, hi, by) {
                continue;
            }
            if node.count > 0 {
                for i in node.first as usize..(node.first + node.count) as usize {
                    let t = &self.tris[i];
                    if boxes_meet(t.lo(), t.hi(), lo, hi, by) {
                        out.push(i);
                    }
                }
            } else {
                stack[top] = node.first;
                stack[top + 1] = node.first + 1;
                top += 2;
            }
        }
    }
}

/// Where along the ray a face is met, either side of it: Möller–Trumbore.
fn ray_face(origin: Vec3, dir: Vec3, v: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (v[1] - v[0], v[2] - v[0]);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let from = origin - v[0];
    let u = from.dot(p) * inv;
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return None;
    }
    let q = from.cross(e1);
    let w = dir.dot(q) * inv;
    if w < -1e-6 || u + w > 1.0 + 1e-6 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 0.0).then_some(t)
}

/// The box of `lo..hi` carried through `m`.
fn moved_box(m: &Mat4, lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    let (mut a, mut b) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    for k in 0..8 {
        let c = Vec3::new(if k & 1 == 0 { lo.x } else { hi.x }, if k & 2 == 0 { lo.y } else { hi.y }, if k & 4 == 0 { lo.z } else { hi.z });
        let p = m.transform_point3(c);
        a = a.min(p);
        b = b.max(p);
    }
    (a, b)
}

/// Where two faces of two parts run into each other.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Meeting {
    /// Two faces in one plane with material behind both, rather than two
    /// faces through each other.
    pub flush: bool,
    /// World LDU: where the two faces cross, or a corner of the first
    /// part's face where they lie flat on each other.
    pub at: Vec3,
    /// The two faces' outward normals, world space.
    pub normals: (Vec3, Vec3),
    /// How far the two faces go through each other's planes, the lesser of
    /// the two; for flush faces, how far apart their planes are.
    pub depth: f32,
}

/// How far two parts may go into each other and still only be touching, LDU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tolerance {
    /// Faces this close to one plane lie in it, and two faces lying on each
    /// other share more than a sliver only past this much.
    pub touch: f32,
    /// Faces through each other by no more than this are a fit, not a
    /// collision. See [`PRESS_FIT`].
    pub press: f32,
}

/// How far two faces may go through each other and still be a fit, LDU.
///
/// LDraw draws the parts that grip with the grip in them: friction ridges
/// stand proud of a pin, a tyre's bore is smaller than its rim, a clip closes
/// a little inside its bar, gear teeth mesh into each other. On the bundled
/// sample the deepest of the 1,029 pairs the connectors or the rig join is a
/// stopped axle 1.65 LDU into its round plate (`examples/join_depths`), and
/// pairs that grip the same way through a hole the library does not mark —
/// a pin through a round brick's cross hole — cannot be told apart by
/// anything but that depth. A part put in the wrong place is a plate (8 LDU)
/// or a stud (20) out, or at least a few LDU; 0.7 mm is not a building
/// mistake anybody can make.
pub const PRESS_FIT: f32 = 1.75;

impl Tolerance {
    /// What the collision check uses.
    pub const PARTS: Self = Self { touch: crate::occupancy::NEAR_TOUCH, press: PRESS_FIT };
}

/// Whether two placed surfaces run into each other by more than `tolerance`
/// allows. `ta` and `tb` take each from part space to the world.
pub fn collide(a: &Surface, ta: Mat4, b: &Surface, tb: Mat4, tolerance: Tolerance) -> bool {
    !meetings(a, ta, b, tb, tolerance, 1).is_empty()
}

/// Up to `limit` of the places two placed surfaces run into each other —
/// what [`collide`] stops at the first of.
pub fn meetings(a: &Surface, ta: Mat4, b: &Surface, tb: Mat4, tolerance: Tolerance, limit: usize) -> Vec<Meeting> {
    let mut out = Vec::new();
    let turn = Mat3::from_mat4(tb).inverse().transpose();
    near_faces(a, ta, b, tb, tolerance.touch, |t, u| {
        if let Some((flush, depth, at)) = faces_meet(t, u, tolerance) {
            let normals = ((turn * t.n).normalize_or_zero(), (turn * u.n).normalize_or_zero());
            out.push(Meeting { flush, at: tb.transform_point3(at), normals, depth });
        }
        out.len() >= limit
    });
    out
}

/// Whether two placed surfaces touch: some face of one within `touch` LDU of
/// a face of the other, or through it. Contact, which is what a collision
/// also is but a connection need not be — two parts can touch with nothing
/// holding them, and be held by something this cannot see.
pub fn touches(a: &Surface, ta: Mat4, b: &Surface, tb: Mat4, touch: f32) -> bool {
    let mut found = false;
    near_faces(a, ta, b, tb, touch, |t, u| {
        found = faces_touch(t, u, touch);
        found
    });
    found
}

/// Every pair of faces, one of each, whose boxes come within `grow` LDU,
/// until `visit` says to stop. The first of each pair is carried into B's
/// space; B's faces are looked up in B's own tree, so nothing is built per
/// pair.
fn near_faces(a: &Surface, ta: Mat4, b: &Surface, tb: Mat4, grow: f32, mut visit: impl FnMut(&Tri, &Tri) -> bool) {
    let (Some((alo, ahi)), Some((blo, bhi))) = (a.bounds(), b.bounds()) else { return };
    let a_to_b = tb.inverse() * ta;
    let (alo_b, ahi_b) = moved_box(&a_to_b, alo, ahi);
    if !boxes_meet(blo, bhi, alo_b, ahi_b, grow) {
        return;
    }
    let (blo_a, bhi_a) = moved_box(&a_to_b.inverse(), blo, bhi);
    let mut near_a = Vec::new();
    a.within(alo.max(blo_a), ahi.min(bhi_a), grow, &mut near_a);
    let normals = Mat3::from_mat4(a_to_b).inverse().transpose();
    let mut hits = Vec::new();
    for &i in &near_a {
        let t = a.tris[i].moved(&a_to_b, &normals);
        hits.clear();
        b.within(t.lo(), t.hi(), grow, &mut hits);
        for &j in &hits {
            if visit(&t, &b.tris[j]) {
                return;
            }
        }
    }
}

/// Whether two faces come within `touch` of each other: a corner of either
/// that close to the other, or the two through each other at all.
fn faces_touch(t: &Tri, u: &Tri, touch: f32) -> bool {
    let close = |p: Vec3, f: &Tri| closest_on(f, p).distance_squared(p) <= touch * touch;
    if t.v.iter().any(|p| close(*p, u)) || u.v.iter().any(|p| close(*p, t)) {
        return true;
    }
    let to_u = t.v.map(|p| u.n.dot(p - u.v[0]));
    let to_t = u.v.map(|p| t.n.dot(p - t.v[0]));
    let straddles = |d: &[f32; 3]| d.iter().any(|x| *x > 0.0) && d.iter().any(|x| *x < 0.0);
    if !straddles(&to_u) || !straddles(&to_t) {
        return false;
    }
    let dir = t.n.cross(u.n);
    if dir.length_squared() < 1e-10 {
        return false;
    }
    let dir = dir.normalize();
    match (span(t, &to_u, dir), span(u, &to_t, dir)) {
        (Some(a), Some(b)) => a.0.max(b.0) <= a.1.min(b.1),
        _ => false,
    }
}

/// The point of a face nearest `p`.
fn closest_on(f: &Tri, p: Vec3) -> Vec3 {
    // Ericson, Real-Time Collision Detection, 5.1.5.
    let [a, b, c] = f.v;
    let (ab, ac, ap) = (b - a, c - a, p - a);
    let (d1, d2) = (ab.dot(ap), ac.dot(ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = p - b;
    let (d3, d4) = (ab.dot(bp), ac.dot(bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return a + ab * (d1 / (d1 - d3));
    }
    let cp = p - c;
    let (d5, d6) = (ab.dot(cp), ac.dot(cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return a + ac * (d2 / (d2 - d6));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        return b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)));
    }
    let denom = 1.0 / (va + vb + vc);
    a + ab * (vb * denom) + ac * (vc * denom)
}

/// Whether two faces run into each other, and if so whether flat on each
/// other and how deep. See the module documentation.
fn faces_meet(t: &Tri, u: &Tri, tolerance: Tolerance) -> Option<(bool, f32, Vec3)> {
    let eps = tolerance.touch;
    let to_u = t.v.map(|p| u.n.dot(p - u.v[0]));
    let to_t = u.v.map(|p| t.n.dot(p - t.v[0]));
    let flat = |d: &[f32; 3]| d.iter().all(|x| x.abs() <= eps);
    if flat(&to_u) && flat(&to_t) {
        // In one plane, to within the tolerance. Lying on each other they
        // overlap sideways by however much they share, and that is held to
        // the same fit as going through: each is pulled in by half of it.
        let inset = 0.5 * tolerance.press.max(eps);
        let meet = t.oriented && u.oriented && t.n.dot(u.n) > 0.9 && coplanar_overlap(t, u, inset);
        return meet.then(|| (true, to_u.iter().map(|d| d.abs()).fold(0.0, f32::max), t.v[0]));
    }
    // Each has to go through the other's plane at all: a face that ends on
    // another, from either side, is not through it.
    let through = |d: &[f32; 3]| {
        let hi = d.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let lo = d.iter().copied().fold(f32::INFINITY, f32::min);
        hi.min(-lo)
    };
    if through(&to_u).min(through(&to_t)) <= GRAZE {
        return None;
    }
    let depth = reach(t, u).min(reach(u, t));
    if depth <= tolerance.press {
        return None;
    }
    let dir = t.n.cross(u.n);
    if dir.length_squared() < 1e-10 {
        return None;
    }
    let dir = dir.normalize();
    // And they have to share more than a touch of the line they cross on:
    // a wall that ends where another part's wall begins crosses it only
    // along the seam, however far each reaches across the other.
    let (a, b) = (span(t, &to_u, dir)?, span(u, &to_t, dir)?);
    let (lo, hi) = (a.0.max(b.0), a.1.min(b.1));
    if hi - lo <= tolerance.touch {
        return None;
    }
    // Where one face ends at one end of that stretch and the other face at
    // the other, the two walls overlap in a corner, and the stretch is how
    // deep the corner goes: a brick one LDU down into the next and half a
    // stud across has its end wall through the other's side wall, four LDU
    // each way and one LDU along. Where one face's stretch lies inside the
    // other's it is that face's own width — one facet of a pin through a
    // wall — and says nothing about how deep.
    let staggered = (a.0 >= b.0) != (a.1 <= b.1);
    let depth = if staggered { depth.min(hi - lo) } else { depth };
    if depth <= tolerance.press {
        return None;
    }
    // Halfway along the stretch both share, on the first face.
    let s = if a.1 - a.0 > 1e-6 { ((lo + hi) * 0.5 - a.0) / (a.1 - a.0) } else { 0.0 };
    Some((false, depth, a.2 + (a.3 - a.2) * s))
}

/// Where a face crosses a plane, as an interval along `dir` and the two
/// points at its ends. `d` is the signed distance of each corner from the
/// plane.
fn span(t: &Tri, d: &[f32; 3], dir: Vec3) -> Option<(f32, f32, Vec3, Vec3)> {
    let mut lo = f32::INFINITY;
    let mut hi = f32::NEG_INFINITY;
    let (mut at_lo, mut at_hi) = (Vec3::ZERO, Vec3::ZERO);
    for i in 0..3 {
        let j = (i + 1) % 3;
        let (di, dj) = (d[i], d[j]);
        if (di > 0.0) != (dj > 0.0) && di != dj {
            let s = di / (di - dj);
            let p = t.v[i] + (t.v[j] - t.v[i]) * s;
            let x = p.dot(dir);
            if x < lo {
                lo = x;
                at_lo = p;
            }
            if x > hi {
                hi = x;
                at_hi = p;
            }
        }
    }
    (lo <= hi).then_some((lo, hi, at_lo, at_hi))
}

/// Whether two faces in (nearly) one plane share more than a sliver: each is
/// pulled in by `eps` and the two are clipped against each other, so what is
/// left is wider than twice that.
fn coplanar_overlap(t: &Tri, u: &Tri, eps: f32) -> bool {
    let (ex, ey) = plane_axes(u.n);
    let (mut poly, other) = (flat(t, ex, ey), flat(u, ex, ey));
    for tri in [other, poly.clone()] {
        for i in 0..3 {
            let (a, b) = (tri[i], tri[(i + 1) % 3]);
            poly = clip(&poly, [a[0], a[1]], [b[0], b[1]], eps);
            if poly.len() < 3 {
                return false;
            }
        }
    }
    area(&poly) > 1e-3
}

/// Two axes across a plane with normal `n`.
fn plane_axes(n: Vec3) -> (Vec3, Vec3) {
    let x = if n.x.abs() < 0.9 { Vec3::X } else { Vec3::Y };
    let ex = (x - n * n.dot(x)).normalize();
    (ex, n.cross(ex))
}

/// A face on those axes, counter-clockwise, each corner carrying nothing.
fn flat(tri: &Tri, ex: Vec3, ey: Vec3) -> Vec<[f32; 3]> {
    let mut p: Vec<[f32; 3]> = tri.v.iter().map(|v| [v.dot(ex), v.dot(ey), 0.0]).collect();
    if cross2([p[0][0], p[0][1]], [p[1][0], p[1][1]], [p[2][0], p[2][1]]) < 0.0 {
        p.swap(1, 2);
    }
    p
}

/// How far `t` goes through `u`'s plane, on the side it goes least — counting
/// only the part of `t` that lies over `u`, so that a big face that crosses a
/// small one is measured where they meet, not at its far corner.
///
/// The lesser side, not the side behind `u`: LDraw parts are drawn with
/// inner faces — the sides of a hole, the back of a rib — and what is behind
/// one of those is often a millimetre of plastic or nothing at all. Measured
/// on the sample's joined pairs, the side behind put a seated axle 4.4 LDU
/// into its hole; the lesser side puts every joined pair within 1.65. A part
/// sunk deep into another still crosses that part's inner faces deeply.
fn reach(t: &Tri, u: &Tri) -> f32 {
    let (ex, ey) = plane_axes(u.n);
    let under = flat(u, ex, ey);
    let mut poly: Vec<[f32; 3]> = t.v.iter().map(|v| [v.dot(ex), v.dot(ey), u.n.dot(*v - u.v[0])]).collect();
    for i in 0..3 {
        let (a, b) = (under[i], under[(i + 1) % 3]);
        poly = clip(&poly, [a[0], a[1]], [b[0], b[1]], 0.0);
        if poly.is_empty() {
            return 0.0;
        }
    }
    let hi = poly.iter().map(|p| p[2]).fold(f32::NEG_INFINITY, f32::max);
    let lo = poly.iter().map(|p| p[2]).fold(f32::INFINITY, f32::min);
    hi.min(-lo).max(0.0)
}

fn cross2(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> f32 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

/// Keep the part of `poly` left of `a → b`, that edge moved `inset` inward.
/// The third coordinate of each point is carried along, not clipped on.
fn clip(poly: &[[f32; 3]], a: [f32; 2], b: [f32; 2], inset: f32) -> Vec<[f32; 3]> {
    let (ex, ey) = (b[0] - a[0], b[1] - a[1]);
    let len = (ex * ex + ey * ey).sqrt();
    if len < 1e-6 {
        return Vec::new();
    }
    let side = |p: [f32; 3]| (ex * (p[1] - a[1]) - ey * (p[0] - a[0])) / len - inset;
    let mut out = Vec::with_capacity(poly.len() + 1);
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        let (sp, sq) = (side(p), side(q));
        if sp >= 0.0 {
            out.push(p);
        }
        if (sp >= 0.0) != (sq >= 0.0) {
            let s = sp / (sp - sq);
            out.push([p[0] + (q[0] - p[0]) * s, p[1] + (q[1] - p[1]) * s, p[2] + (q[2] - p[2]) * s]);
        }
    }
    out
}

fn area(poly: &[[f32; 3]]) -> f32 {
    let mut a = 0.0;
    for i in 0..poly.len() {
        let (p, q) = (poly[i], poly[(i + 1) % poly.len()]);
        a += p[0] * q[1] - q[0] * p[1];
    }
    a.abs() * 0.5
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Touching within half an LDU, as the parts are, and no allowance for a
    /// fit: these shapes are measured to the half LDU.
    const T: Tolerance = Tolerance { touch: 0.5, press: 0.5 };

    /// A closed box, faces wound outward.
    fn cuboid(lo: Vec3, hi: Vec3) -> Vec<[Vec3; 3]> {
        let c = |i: usize| Vec3::new(if i & 1 == 0 { lo.x } else { hi.x }, if i & 2 == 0 { lo.y } else { hi.y }, if i & 4 == 0 { lo.z } else { hi.z });
        // Each face as four corners, counter-clockwise seen from outside.
        let quads = [[0, 2, 3, 1], [4, 5, 7, 6], [0, 1, 5, 4], [2, 6, 7, 3], [0, 4, 6, 2], [1, 3, 7, 5]];
        let mut out = Vec::new();
        for q in quads {
            out.push([c(q[0]), c(q[1]), c(q[2])]);
            out.push([c(q[0]), c(q[2]), c(q[3])]);
        }
        out
    }

    /// A brick-like shell: an outer box with a cavity open at the bottom.
    fn shell(w: f32, h: f32, wall: f32) -> Surface {
        let bottom = |f: &[Vec3; 3]| f.iter().all(|p| p.y == 0.0);
        // Five faces outside; five inside, wound to look into the hollow.
        let mut faces: Vec<[Vec3; 3]> = cuboid(Vec3::new(-w, 0.0, -w), Vec3::new(w, h, w)).into_iter().filter(|f| !bottom(f)).collect();
        let i = w - wall;
        for f in cuboid(Vec3::new(-i, 0.0, -i), Vec3::new(i, h - wall, i)) {
            if !bottom(&f) {
                faces.push([f[0], f[2], f[1]]);
            }
        }
        // The rim it stands on, facing down.
        for (lo, hi) in [((-w, -w), (w, -i)), ((-w, i), (w, w)), ((-w, -i), (-i, i)), ((i, -i), (w, i))] {
            let c = |x: f32, z: f32| Vec3::new(x, 0.0, z);
            faces.push([c(lo.0, lo.1), c(hi.0, lo.1), c(hi.0, hi.1)]);
            faces.push([c(lo.0, lo.1), c(hi.0, hi.1), c(lo.0, hi.1)]);
        }
        Surface::new(faces)
    }

    #[test]
    fn a_ray_up_into_a_hollow_meets_its_roof_and_not_its_box() {
        let s = shell(20.0, 24.0, 4.0);
        // Up the middle from 50 below: the inner roof at 20, 70 along.
        let t = s.first_hit(Vec3::new(0.0, -50.0, 0.0), Vec3::Y).expect("the roof");
        assert!((t - 70.0).abs() < 1e-3, "{t}");
        // Slanted, through the open foot: the inner roof, along the slant.
        let dir = Vec3::new(0.1, 1.0, 0.05).normalize();
        let from = Vec3::new(-2.0, 0.0, -1.0) - dir * 50.0;
        let t = s.first_hit(from, dir).expect("the roof");
        let at = from + dir * t;
        assert!((at.y - 20.0).abs() < 1e-2, "{at}");
        // Up through the rim, a wall's thickness from the side: the rim.
        let t = s.first_hit(Vec3::new(18.0, -50.0, 0.0), Vec3::Y).expect("the rim");
        assert!((t - 50.0).abs() < 1e-3, "{t}");
        // Beside it, or the other way, nothing.
        assert!(s.first_hit(Vec3::new(30.0, -50.0, 0.0), Vec3::Y).is_none());
        assert!(s.first_hit(Vec3::new(0.0, -50.0, 0.0), Vec3::NEG_Y).is_none());
        // The tree's answer is the nearest face of all of them.
        let many = Surface::new((0..200).flat_map(|k| {
            let y = k as f32 * 3.0;
            [[Vec3::new(-5.0, y, -5.0), Vec3::new(5.0, y, -5.0), Vec3::new(0.0, y, 5.0)]]
        }));
        let t = many.first_hit(Vec3::new(0.0, -10.0, 0.0), Vec3::Y).expect("the lowest");
        assert!((t - 10.0).abs() < 1e-3, "{t}");
        let t = many.first_hit(Vec3::new(0.0, 700.0, 0.0), Vec3::NEG_Y).expect("the highest");
        assert!((t - (700.0 - 597.0)).abs() < 1e-3, "{t}");
    }

    #[test]
    fn a_ray_that_meets_no_face_in_the_box_sees_to_where_it_leaves() {
        let flat = Surface::new([[Vec3::ZERO, Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 10.0)]]);
        let from = Vec3::new(8.0, -5.0, 8.0);
        assert!(flat.first_hit(from, Vec3::Y).is_none(), "off the triangle");
        assert!((flat.sees_to(from, Vec3::Y).expect("through the box") - 5.0).abs() < 1e-3);
        assert!(flat.sees_to(Vec3::new(30.0, -5.0, 8.0), Vec3::Y).is_none(), "missing the box");
        assert!((flat.sees_to(Vec3::new(2.0, -5.0, 2.0), Vec3::Y).expect("the face") - 5.0).abs() < 1e-3);
    }

    #[test]
    fn the_test_shell_is_wound_outward() {
        let s = shell(20.0, 24.0, 4.0);
        let rim = s.tris.iter().filter(|t| t.v.iter().all(|p| p.y == 0.0));
        assert!(rim.clone().count() == 8 && rim.into_iter().all(|t| t.n.y < -0.99));
    }

    fn at(x: f32, y: f32, z: f32) -> Mat4 {
        Mat4::from_translation(Vec3::new(x, y, z))
    }

    #[test]
    fn closed_cuboids_are_wound_outward() {
        let s = Surface::new(cuboid(Vec3::ZERO, Vec3::ONE));
        for t in &s.tris {
            let c = (t.v[0] + t.v[1] + t.v[2]) / 3.0 - Vec3::splat(0.5);
            assert!(t.n.dot(c) > 0.0);
        }
    }

    #[test]
    fn stacked_and_side_by_side_only_touch() {
        let s = shell(20.0, 24.0, 4.0);
        assert!(!collide(&s, at(0.0, 0.0, 0.0), &s, at(0.0, 24.0, 0.0), T), "stacked");
        assert!(!collide(&s, at(0.0, 0.0, 0.0), &s, at(40.0, 0.0, 0.0), T), "side by side");
        assert!(!collide(&s, at(0.0, 0.0, 0.0), &s, at(40.2, 23.8, 0.3), T), "rounding is not a collision");
    }

    #[test]
    fn a_wall_through_a_wall_collides() {
        let s = shell(20.0, 24.0, 4.0);
        assert!(collide(&s, at(0.0, 0.0, 0.0), &s, at(20.0, 0.0, 0.0), T), "half across");
        assert!(collide(&s, at(0.0, 0.0, 0.0), &s, at(0.0, 20.0, 0.0), T), "sunk in from above");
        assert!(collide(&s, at(0.0, 0.0, 0.0), &s, at(30.0, 8.0, 10.0), T), "corner into corner");
    }

    #[test]
    fn the_overlaps_crossing_cannot_see_still_collide() {
        let s = shell(20.0, 24.0, 4.0);
        assert!(collide(&s, at(0.0, 0.0, 0.0), &s, at(0.0, 0.0, 0.0), T), "the same part twice in one place");
        assert!(collide(&s, at(0.0, 0.0, 0.0), &s, at(1.0, 0.0, 0.0), T), "slid a fraction of a wall");
        let fit = Tolerance::PARTS;
        // Lying on each other is judged by what they share, not by how far
        // one moved: these two tops share all but one LDU of their width.
        assert!(collide(&s, at(0.0, 0.0, 0.0), &s, at(1.0, 0.0, 0.0), fit), "slid a fraction, with the fit allowed");
        let small = shell(10.0, 8.0, 2.0);
        assert!(collide(&s, at(0.0, 0.0, 0.0), &small, at(10.0, 16.0, 10.0), T), "a plate inside a brick's corner, its top flush");
    }

    #[test]
    fn a_part_in_the_empty_corner_of_an_l_does_not_collide() {
        // An L: two boxes, the inside corner empty.
        let mut faces = cuboid(Vec3::new(0.0, 0.0, 0.0), Vec3::new(40.0, 8.0, 20.0));
        faces.extend(cuboid(Vec3::new(0.0, 8.0, 0.0), Vec3::new(8.0, 40.0, 20.0)));
        let l = Surface::new(faces);
        let block = Surface::new(cuboid(Vec3::ZERO, Vec3::new(32.0, 32.0, 20.0)));
        assert!(!collide(&l, Mat4::IDENTITY, &block, at(8.0, 8.0, 0.0), T), "fills the corner, touching both arms");
        assert!(collide(&l, Mat4::IDENTITY, &block, at(6.0, 8.0, 0.0), T), "two in is in");
    }

    #[test]
    fn touching_is_not_colliding_and_apart_is_neither() {
        let s = shell(20.0, 24.0, 4.0);
        let pairs = [(at(0.0, 24.0, 0.0), true, false), (at(40.0, 0.0, 0.0), true, false), (at(40.3, 0.0, 0.0), true, false), (at(41.0, 0.0, 0.0), false, false), (at(20.0, 0.0, 0.0), true, true)];
        for (m, touching, colliding) in pairs {
            assert_eq!(touches(&s, Mat4::IDENTITY, &s, m, 0.5), touching, "{m}");
            assert_eq!(collide(&s, Mat4::IDENTITY, &s, m, T), colliding, "{m}");
        }
        // A corner on a face, which no face of either lies on.
        let turned = at(0.0, 24.0 + 20.0 / 2f32.sqrt(), 0.0) * Mat4::from_rotation_z(std::f32::consts::FRAC_PI_4);
        assert!(touches(&s, Mat4::IDENTITY, &s, turned, 0.5), "a brick balanced on its edge");
    }

    #[test]
    fn faces_without_a_side_cannot_overlap_flat() {
        // A sheet, drawn both ways round: only crossing counts for it.
        let quad = [Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 10.0)];
        let sheet = Surface::new([quad, [quad[0], quad[2], quad[1]]]);
        assert!(!sheet.tris[0].oriented);
        assert!(!collide(&sheet, Mat4::IDENTITY, &sheet, Mat4::IDENTITY, T));
        let through = Surface::new([[Vec3::new(5.0, -5.0, 2.0), Vec3::new(5.0, 5.0, 2.0), Vec3::new(5.0, 0.0, 8.0)]]);
        assert!(collide(&sheet, Mat4::IDENTITY, &through, Mat4::IDENTITY, T));
    }

    #[test]
    fn turned_and_mirrored_placements_are_measured_where_they_are() {
        let s = shell(20.0, 24.0, 4.0);
        let turned = Mat4::from_translation(Vec3::new(40.0, 0.0, 0.0)) * Mat4::from_rotation_y(std::f32::consts::FRAC_PI_2);
        assert!(!collide(&s, Mat4::IDENTITY, &s, turned, T), "turned a quarter, side by side");
        let mirrored = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
        assert!(collide(&s, Mat4::IDENTITY, &s, mirrored, T), "a mirror image in the same place still overlaps");
        assert!(!collide(&s, Mat4::IDENTITY, &s, at(0.0, 24.0, 0.0) * mirrored, T));
    }
}
