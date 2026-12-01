//! Static analysis: weight, centre of mass, connections, stability.
//!
//! This is the ANALYZE slice of v0.2 §21, including the §21.1 decision to
//! report a **signed margin in millimetres** rather than a made-up percentage.

use litor_model::{Extent, LDU_PER_STUD, Model, PartId, PartInstanceId, Pos};

use crate::occupancy::Occupancy;

/// One stud, in LDU — the pitch the underside is walked on.
const STUD: i32 = LDU_PER_STUD as i32;

/// One LDraw Unit is 0.4 mm.
pub const MM_PER_LDU: f32 = 0.4;

/// Two parts that are joined, and how firmly.
///
/// **Undirected.** It used to be `below`/`above`, which is a stud-on-stud
/// idea: a pin in a hole has no "below", and neither does a bracket on the
/// side of a wall. *What holds what up* is a question about gravity and *what
/// is joined to what* is a question about topology — conflating them is
/// exactly what kept this counting studs and nothing else.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connection {
    /// The lower id of the two, so a pair has one name.
    pub a: PartInstanceId,
    pub b: PartInstanceId,
    /// How many connectors are engaged between them.
    pub count: u32,
    /// What the join still lets them do.
    pub freedom: litor_snap::Freedom,
}

impl Connection {
    fn of(a: PartInstanceId, b: PartInstanceId, freedom: litor_snap::Freedom) -> Self {
        Self { a: a.min(b), b: a.max(b), count: 1, freedom }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Balance {
    Stable,
    Marginal,
    Unstable,
    /// Nothing is touching the ground.
    Unknown,
    /// The model is mostly freely-placed parts, so there is no honest verdict
    /// to give. See [`Analysis::free_parts`].
    Indeterminate,
}

impl Balance {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stable => "Stable",
            Self::Marginal => "Marginal",
            Self::Unstable => "Unstable",
            Self::Unknown => "No ground contact",
            Self::Indeterminate => "Not computed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct Analysis {
    /// Parts, a flexible part's segments counted as the one thing they are
    /// ([`Model::element_count`]).
    pub part_count: usize,
    pub total_weight_g: f32,
    /// World LDU.
    pub centre_of_mass: [f32; 3],
    pub connections: Vec<Connection>,
    /// Parts that hold together, largest group first.
    ///
    /// One group is a model that is all one piece. Two things standing next
    /// to each other on the plate are two groups, and that is usually worth
    /// knowing before a photograph.
    pub groups: Vec<Vec<PartInstanceId>>,
    /// How many parts rest on the build plate, and how big that footprint is.
    ///
    /// Surfaced because it is *why* a balance verdict is what it is: nothing
    /// touching the ground is the whole reason for `Balance::Unknown`, and a
    /// dead end is easier to act on when it says so.
    pub ground_contacts: usize,
    pub support_area_mm2: f32,
    /// The parts it rests on, by id: those resting on the plate, or once it
    /// has settled ([`crate::settle`]), those whose faces the floor holds.
    /// What the floor pushes up through, for [`crate::load`].
    pub support_parts: Vec<PartInstanceId>,
    /// Parts with neither ground contact nor a stud beneath them.
    ///
    /// Only parts on the grid are ever listed here. Support is found by
    /// looking for studs directly underneath, which is a question about the
    /// lattice; a part carrying a free transform is not unsupported, it is
    /// unexamined, and saying otherwise about two and a half thousand parts
    /// that are plainly holding each other up is worse than saying nothing.
    /// [`Analysis::free_parts`] is how many were left out.
    pub floating: Vec<PartInstanceId>,
    /// Parts joined to nothing this can confirm that touch another part all
    /// the same — taken out of [`Analysis::floating`], because a part
    /// touching the model has something under it or beside it.
    ///
    /// Contact, not a connection: the honest name for a clip on a bar, a pin
    /// in a hole the library does not mark, a part held by a joint this
    /// does not read — and for a tile laid loose on another. Only the
    /// connector path fills it; it needs the parts' faces.
    pub held_by_contact: Vec<PartInstanceId>,
    /// Parts carrying a free transform — imported, off the lattice — whose
    /// connections this cannot yet work out.
    ///
    /// **Parts a pose moved are not counted here.** They are off the lattice
    /// too, but for a reason this does know about, and folding them in would
    /// silence [`Balance`] the moment a builder raised an arm. See
    /// [`analyze_with`].
    pub free_parts: usize,
    /// How many parts the pose moved, of [`Analysis::part_count`].
    pub posed_parts: usize,
    /// Convex hull of the ground-contact footprint, in world LDU (x, z).
    pub support_polygon: Vec<[f32; 2]>,
    /// Signed distance from the centre of mass to the support polygon edge.
    /// Positive is inside. Millimetres, per §21.1.
    pub balance_margin_mm: f32,
    pub balance: Balance,
    /// How far the model leans, degrees, once it has settled onto its
    /// lowest points. See [`crate::settle`]. Zero on the lattice path.
    pub lean_deg: f32,
    /// Distinct (part, colour) pairs — the quantity draw calls scale with
    /// (§11.1), which is why it is surfaced next to the part count.
    pub distinct_batches: usize,
}

impl Analysis {
    pub fn empty() -> Self {
        Self {
            part_count: 0,
            total_weight_g: 0.0,
            centre_of_mass: [0.0; 3],
            connections: Vec::new(),
            groups: Vec::new(),
            ground_contacts: 0,
            support_area_mm2: 0.0,
            support_parts: Vec::new(),
            floating: Vec::new(),
            held_by_contact: Vec::new(),
            free_parts: 0,
            posed_parts: 0,
            support_polygon: Vec::new(),
            balance_margin_mm: 0.0,
            balance: Balance::Unknown,
            lean_deg: 0.0,
            distinct_batches: 0,
        }
    }
}

/// What `analyze` needs to know about a part.
pub trait PartMetrics {
    /// The part's box in LDU, in part space.
    fn extent(&self, part: PartId) -> Extent;
    /// The part library's weight. What a part in a model weighs is
    /// [`effective_weight_g`], which a builder's own figure overrides.
    fn weight_g(&self, part: PartId) -> f32;
    fn has_top_studs(&self, part: PartId) -> bool;
    /// Where the part's geometry is centred, in part space — what its weight
    /// is taken to act through. `None` takes the middle of
    /// [`PartMetrics::extent`], which is the part's footprint on the grid and
    /// not where its plastic is: a tyre, a pin, a minifig tool are all some
    /// way off their footprint's middle.
    fn centre(&self, _part: PartId) -> Option<[f32; 3]> {
        None
    }
    /// What the library calls the part. Joint load reads a friction pin off
    /// it ([`crate::load::grip_of`]); nothing else here needs it.
    fn description(&self, _part: PartId) -> &str {
        ""
    }
}

/// Where one part's weight acts, world LDU. See [`PartMetrics::centre`].
pub fn weight_centre(inst: &litor_model::PartInstance, parts: &impl PartMetrics) -> [f32; 3] {
    match parts.centre(inst.part) {
        Some(c) => inst.transform().transform_point(glam::Vec3::from(c)).to_array(),
        None => inst.aabb(parts.extent(inst.part)).center(),
    }
}

/// What one of a part weighs **in this model**, in grams: the weight the
/// builder set for it, or the library's when they set none.
///
/// The one answer every measurement of a model uses — total, centre of mass,
/// balance, each body's share — so a corrected weight cannot be right in one
/// place and stale in another. [`PartMetrics::weight_g`] alone is the
/// catalog's figure, for where "catalog" is what is meant.
pub fn effective_weight_g(model: &Model, parts: &impl PartMetrics, part: PartId) -> f32 {
    model.weight_override(part).unwrap_or_else(|| parts.weight_g(part))
}

/// Whether a part rests on the build plate.
///
/// At or below, not exactly at. A part placed on the grid lands on whole LDU
/// and sits at exactly zero, but an imported part carries a free transform: its
/// box is rounded *outward* into whole LDU, so a model raised to touch the
/// plate ends a hair under it and floors to -1. Testing for equality found no
/// ground under a 2,644-part model that is plainly standing on it, and reported
/// "No ground contact" for the whole build.
///
/// Counting anything at or below the plate as resting on it is also the right
/// answer for a part pushed into the ground: its footprint is bearing weight
/// either way.
fn on_the_plate(inst: &litor_model::PartInstance, extent: litor_model::Extent) -> bool {
    inst.bounds(extent).0.y <= 0
}

pub fn analyze(model: &Model, occ: &Occupancy, parts: &impl PartMetrics) -> Analysis {
    analyze_with(model, occ, parts, &std::collections::HashSet::new())
}

/// The same, given the model's connectors.
///
/// **This is the one that knows what a connection is.** Without the index,
/// connectivity falls back to walking the stud lattice, which can only see one
/// brick stacked squarely on another: no pins, no axles, no brackets, and
/// nothing at all for a model that arrived off the lattice. With it, the
/// answer comes from [`crate::connect::mates`] — the same matching the rig is
/// built on — and an imported model stops reading as two and a half thousand
/// unexamined parts.
/// A pair of parts something other than the connector index says are joined.
///
/// **Why this exists.** Balls, sockets, clips and bars were not connectors for
/// a long time: the library does not name them as primitives, and deriving
/// their position from a part's box was measured and refused — every
/// candidate rule landed 4 to 27 LDU from where the joint actually is (see
/// `examples/port_geometry`). They are read now from the parts' round shapes
/// ([`litor_ldraw::shapes`]), which are where the joint is, but only where a
/// part draws them with the library's primitives: a socket modelled by hand,
/// a clip drawn flat, a turntable, have none.
///
/// What covers those is the rig, because it asks a different question. A
/// connector is a fact about a **part** — a position in part space, cached
/// once per part number — while the rig measures a **pair of placed parts** in
/// the world, which is why it can find a clip on a bar without knowing where
/// a clip is. So the rig's answer comes in here rather than being reinvented.
pub type Joined = (PartInstanceId, PartInstanceId, litor_snap::Freedom);

pub fn analyze_connected(
    model: &Model,
    occ: &Occupancy,
    sockets: &litor_snap::Index,
    parts: &impl PartMetrics,
    moved: &std::collections::HashSet<PartInstanceId>,
    also: &[Joined],
) -> Analysis {
    let mut out = analyze_with(model, occ, parts, moved);
    let confirmed = crate::connect::mates(sockets);
    let mut engaged: std::collections::HashMap<(PartInstanceId, PartInstanceId), Connection> =
        std::collections::HashMap::new();
    for mate in confirmed.iter().filter(|m| m.verdict == crate::connect::Verdict::Confirmed) {
        let (a, b) = (mate.male.0, mate.female.0);
        let entry = engaged
            .entry((a.min(b), a.max(b)))
            .or_insert_with(|| Connection::of(a, b, mate.freedom));
        entry.count += 1;
        // Several joins between one pair leave the most constrained freedom:
        // a pin through a brick that is also studded down does not turn.
        if freedom_rank(mate.freedom) < freedom_rank(entry.freedom) {
            entry.freedom = mate.freedom;
        }
    }
    for (a, b, freedom) in also {
        let entry = engaged
            .entry(((*a).min(*b), (*a).max(*b)))
            .or_insert_with(|| Connection::of(*a, *b, *freedom));
        entry.count += 1;
        if freedom_rank(*freedom) < freedom_rank(entry.freedom) {
            entry.freedom = *freedom;
        }
    }
    // The stud walk found what it could; the connectors know better, so they
    // replace it rather than being added to it.
    let mut connections: Vec<Connection> = engaged.into_values().collect();
    // The first `count` of each pair was counted twice — once at creation,
    // once on the same mate.
    for c in &mut connections {
        c.count -= 1;
    }
    connections.sort_by_key(|c| (c.a, c.b));

    // Groups, from those connections.
    let index: std::collections::HashMap<PartInstanceId, usize> =
        model.iter().enumerate().map(|(i, inst)| (inst.id, i)).collect();
    let ids: Vec<PartInstanceId> = model.iter().map(|i| i.id).collect();
    let mut sets = crate::unionfind::Sets::new(ids.len());
    for c in &connections {
        if let (Some(a), Some(b)) = (index.get(&c.a), index.get(&c.b)) {
            sets.union(*a, *b);
        }
    }
    // A hose's segments are one thing, whatever their connectors say.
    for flex in model.live_flexibles() {
        let members: Vec<usize> = flex.members.iter().filter_map(|m| index.get(m).copied()).collect();
        for pair in members.windows(2) {
            sets.union(pair[0], pair[1]);
        }
    }
    let flex = model.flex_index();
    out.groups = sets
        .groups()
        .into_iter()
        .map(|g| g.into_iter().map(|i| ids[i]).collect())
        .collect();

    // A part in no confirmed connection and not on the plate is floating —
    // and now that means something for an imported model too.
    let joined: std::collections::HashSet<PartInstanceId> =
        connections.iter().flat_map(|c| [c.a, c.b]).collect();
    // A hose's segment is held by the hose: no connector of its own says so.
    out.floating = model
        .iter()
        .filter(|i| !joined.contains(&i.id) && !on_the_plate(i, parts.extent(i.part)))
        .filter(|i| flex.member_of(i.id).is_none())
        .map(|i| i.id)
        .collect();
    out.floating.sort_unstable();

    // **What is still unexamined, honestly.** Not zero: the connector engine
    // reads studs, pins and axles off the library's own primitives, and a part
    // held only by a clip, a bar or a ball has no connector for it to match —
    // see `litor_snap::mating`. Those parts were looked at and nothing could
    // be said, which is exactly what this number has always meant. What has
    // changed is that it is now "has no connectors at all" rather than "is off
    // the lattice", so an imported model stops being unexamined wholesale.
    let mut looked_at: std::collections::HashSet<PartInstanceId> =
        sockets.iter().map(|(_, s)| s.owner).collect();
    looked_at.extend(also.iter().flat_map(|(a, b, _)| [*a, *b]));
    out.free_parts = elements(model, &flex, model.iter().filter(|i| !looked_at.contains(&i.id)).map(|i| i.id));

    // The verdict has to be worked out again: `analyze_with` reached it while
    // `free_parts` still counted every imported part, and that is the number
    // it refuses on.
    let (margin, balance) = verdict(
        &out.support_polygon,
        out.centre_of_mass,
        out.free_parts,
        model.element_count(),
    );
    out.balance_margin_mm = margin;
    out.balance = balance;
    out.connections = connections;
    out
}

/// How many things these parts are: a flexible part's segments one.
fn elements(model: &Model, flex: &litor_model::FlexIndex, ids: impl Iterator<Item = PartInstanceId>) -> usize {
    if flex.is_empty() {
        return ids.count();
    }
    let mut seen = std::collections::HashSet::new();
    ids.filter(|id| match flex.member_of(*id) {
        Some(f) => seen.insert(f),
        None => true,
    })
    .count()
    .min(model.len())
}

/// Whether the model stands up, and by how much.
///
/// Pulled out so the lattice path and the connector path cannot drift into
/// two different ideas of what "not computed" means.
fn verdict(
    support_polygon: &[[f32; 2]],
    centre_of_mass: [f32; 3],
    free_parts: usize,
    total: usize,
) -> (f32, Balance) {
    // A model that is mostly parts nothing can say anything about is measured
    // by a rule that does not apply to it. A confident "Unstable -67 mm" would
    // be a number, not a fact.
    if free_parts * 2 > total {
        return (0.0, Balance::Indeterminate);
    }
    if support_polygon.len() < 3 {
        return (0.0, Balance::Unknown);
    }
    let d = signed_distance_to_polygon(support_polygon, [centre_of_mass[0], centre_of_mass[2]]);
    let mm = d * MM_PER_LDU;
    (mm, grade(mm))
}

/// The verdict for a centre of mass `mm` inside the support's edge.
pub(crate) fn grade(mm: f32) -> Balance {
    if mm <= 0.0 {
        Balance::Unstable
    } else if mm < 5.0 {
        Balance::Marginal
    } else {
        Balance::Stable
    }
}

/// Least free first, so the most constrained join wins when several hold one
/// pair together.
fn freedom_rank(f: litor_snap::Freedom) -> u8 {
    match f {
        litor_snap::Freedom::Fixed => 0,
        litor_snap::Freedom::Rotate => 1,
        litor_snap::Freedom::Slide => 2,
        litor_snap::Freedom::SlideRotate => 3,
    }
}

/// The same, told which parts are off the lattice **because a joint was
/// turned** rather than because the file was drawn that way.
///
/// Only one number changes, and it is the one that matters:
/// [`Analysis::free_parts`] is the count this refuses to judge balance on, and
/// a posed part is not one of those. The geometry is measured the same way
/// either way — [`litor_model::Placement::Free`] boxes correctly — so the
/// centre of mass and the support polygon follow a pose for free.
pub fn analyze_with(
    model: &Model,
    occ: &Occupancy,
    parts: &impl PartMetrics,
    moved: &std::collections::HashSet<PartInstanceId>,
) -> Analysis {
    if model.is_empty() {
        return Analysis::empty();
    }

    let mut total_weight = 0.0f32;
    let mut moment = [0.0f32; 3];
    let mut batches = std::collections::HashSet::new();

    for inst in model.iter() {
        let w = effective_weight_g(model, parts, inst.part);
        let c = weight_centre(inst, parts);
        total_weight += w;
        for i in 0..3 {
            moment[i] += c[i] * w;
        }
        batches.insert((inst.part, inst.color));
    }

    let centre_of_mass = if total_weight > 0.0 {
        [moment[0] / total_weight, moment[1] / total_weight, moment[2] / total_weight]
    } else {
        [0.0; 3]
    };

    // --- connections -------------------------------------------------------
    // Walk the stud lattice across each part's underside and look just below
    // it. A stud engages when the part underneath reaches exactly that far up.
    //
    // This is still a stud-on-top-of-stud test; sideways connections wait on
    // the connection engine (`litor_snap`), which knows about pins and holes
    // as well and does not assume the parts are upright.
    let mut engaged: std::collections::HashMap<(PartInstanceId, PartInstanceId), u32> =
        std::collections::HashMap::new();

    for inst in model.iter() {
        let (lo, hi) = inst.bounds(parts.extent(inst.part));
        let mut x = lo.x + STUD / 2;
        while x < hi.x {
            let mut z = lo.z + STUD / 2;
            while z < hi.z {
                z += STUD;
                let probe = Pos::new(x, lo.y - 1, z - STUD);
                let Some(other_id) = occ.at_point(probe) else { continue };
                if other_id == inst.id {
                    continue;
                }
                let Some(other) = model.get(other_id) else { continue };
                if !parts.has_top_studs(other.part) {
                    continue;
                }
                let other_top = other.bounds(parts.extent(other.part)).1.y;
                if other_top == lo.y {
                    *engaged.entry((other_id, inst.id)).or_insert(0) += 1;
                }
            }
            x += STUD;
        }
    }

    let mut connections: Vec<Connection> = engaged
        .into_iter()
        .map(|((below, above), studs)| Connection {
            a: below.min(above),
            b: below.max(above),
            count: studs,
            // Studs clutch: a brick on a brick is fixed.
            freedom: litor_snap::Freedom::Fixed,
        })
        .collect();
    connections.sort_by_key(|c| (c.a, c.b));

    // Which parts have something under them. With the stud walk the pair is
    // ordered below-then-above, so the *higher* id of each is not what is
    // wanted — the part that is held is whichever of the two is not on the
    // plate, and that is the test used here.
    let supported: std::collections::HashSet<PartInstanceId> =
        connections.iter().flat_map(|c| [c.a, c.b]).collect();
    let mut floating: Vec<PartInstanceId> = model
        .iter()
        .filter(|i| !i.placement.is_free())
        .filter(|i| !on_the_plate(i, parts.extent(i.part)) && !supported.contains(&i.id))
        .map(|i| i.id)
        .collect();
    floating.sort_unstable();

    // --- support polygon ---------------------------------------------------
    // Ground contact is every bottom-layer cell of every part resting at y = 0.
    let mut contact: Vec<[f32; 2]> = Vec::new();
    for inst in model.iter().filter(|i| on_the_plate(i, parts.extent(i.part))) {
        let b = inst.aabb(parts.extent(inst.part));
        contact.push([b.min[0], b.min[2]]);
        contact.push([b.max[0], b.min[2]]);
        contact.push([b.max[0], b.max[2]]);
        contact.push([b.min[0], b.max[2]]);
    }

    let support_parts: Vec<PartInstanceId> =
        model.iter().filter(|i| on_the_plate(i, parts.extent(i.part))).map(|i| i.id).collect();
    let ground_contacts = support_parts.len();
    let support_polygon = convex_hull(&mut contact);
    let support_area_mm2 = polygon_area(&support_polygon) * MM_PER_LDU * MM_PER_LDU;
    // A model that is mostly imported is measured by a rule that does not
    // apply to it: the support polygon is built from boxes rounded outward to
    // whole LDU, and the studs holding it together are not on the lattice at
    // all. A confident "Unstable -67 mm" would be a number, not a fact.
    let flex = model.flex_index();
    let free_parts =
        elements(model, &flex, model.iter().filter(|i| i.placement.is_free() && !moved.contains(&i.id)).map(|i| i.id));
    let posed_parts = model.iter().filter(|i| moved.contains(&i.id)).count();
    let elements_in = model.element_count();
    let (balance_margin_mm, balance) = verdict(&support_polygon, centre_of_mass, free_parts, elements_in);

    Analysis {
        part_count: elements_in,
        total_weight_g: total_weight,
        centre_of_mass,
        connections,
        floating,
        held_by_contact: Vec::new(),
        groups: Vec::new(),
        ground_contacts,
        support_area_mm2,
        support_parts,
        free_parts,
        posed_parts,
        support_polygon,
        balance_margin_mm,
        balance,
        lean_deg: 0.0,
        distinct_batches: batches.len(),
    }
}

/// Area of a convex polygon, by the shoelace formula.
pub(crate) fn polygon_area(points: &[[f32; 2]]) -> f32 {
    if points.len() < 3 {
        return 0.0;
    }
    let mut twice = 0.0;
    for i in 0..points.len() {
        let a = points[i];
        let b = points[(i + 1) % points.len()];
        twice += a[0] * b[1] - b[0] * a[1];
    }
    twice.abs() * 0.5
}

/// Height of the model in LDU, for framing the camera.
pub fn model_height_ldu(model: &Model, parts: &impl PartMetrics) -> f32 {
    model
        .iter()
        .map(|i| i.bounds(parts.extent(i.part)).1.y as f32)
        .fold(0.0, f32::max)
}

// ---------------------------------------------------------------------------
// 2D geometry
// ---------------------------------------------------------------------------

fn cross(o: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    (a[0] - o[0]) * (b[1] - o[1]) - (a[1] - o[1]) * (b[0] - o[0])
}

/// Monotone-chain convex hull, counter-clockwise.
pub fn convex_hull(points: &mut Vec<[f32; 2]>) -> Vec<[f32; 2]> {
    points.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    points.dedup();
    if points.len() < 3 {
        return points.clone();
    }

    let mut hull: Vec<[f32; 2]> = Vec::with_capacity(points.len() * 2);
    for &p in points.iter() {
        while hull.len() >= 2 && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    let lower = hull.len() + 1;
    for &p in points.iter().rev() {
        while hull.len() >= lower && cross(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.0 {
            hull.pop();
        }
        hull.push(p);
    }
    hull.pop();
    hull
}

/// Distance from `p` to the polygon boundary; positive when inside.
pub fn signed_distance_to_polygon(poly: &[[f32; 2]], p: [f32; 2]) -> f32 {
    let mut min_dist = f32::INFINITY;
    let mut inside = true;

    for i in 0..poly.len() {
        let a = poly[i];
        let b = poly[(i + 1) % poly.len()];
        // Hull is counter-clockwise, so a point inside is left of every edge.
        if cross(a, b, p) < 0.0 {
            inside = false;
        }
        min_dist = min_dist.min(distance_to_segment(a, b, p));
    }

    if inside { min_dist } else { -min_dist }
}

fn distance_to_segment(a: [f32; 2], b: [f32; 2], p: [f32; 2]) -> f32 {
    let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
    let (apx, apy) = (p[0] - a[0], p[1] - a[1]);
    let len_sq = abx * abx + aby * aby;
    let t = if len_sq > 0.0 { ((apx * abx + apy * aby) / len_sq).clamp(0.0, 1.0) } else { 0.0 };
    let (dx, dy) = (apx - abx * t, apy - aby * t);
    (dx * dx + dy * dy).sqrt()
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{GridSize, Orientation, PartInstance};

    const BRICK: GridSize = GridSize::new(4, 3, 2);

    struct Metrics;
    impl PartMetrics for Metrics {
        fn extent(&self, _: PartId) -> Extent {
            BRICK.extent()
        }
        fn weight_g(&self, _: PartId) -> f32 {
            2.3
        }
        fn has_top_studs(&self, _: PartId) -> bool {
            true
        }
    }

    fn scene(cells: &[(i32, i32, i32)]) -> (Model, Occupancy) {
        let mut m = Model::new();
        let mut o = Occupancy::new();
        for &(x, y, z) in cells {
            let id = m.allocate_id();
            let inst = PartInstance::on_grid(
                id,
                PartId(0),
                4,
                Pos::from_cells(x, y, z),
                Orientation::IDENTITY,
                litor_model::StepId::FIRST,
            );
            o.insert(&inst, Metrics.extent(PartId(0)));
            m.insert(inst);
        }
        (m, o)
    }

    #[test]
    fn weight_sums_over_instances() {
        let (m, o) = scene(&[(0, 0, 0), (0, 3, 0)]);
        let a = analyze(&m, &o, &Metrics);
        assert!((a.total_weight_g - 4.6).abs() < 1e-4);
        assert_eq!(a.part_count, 2);
    }

    #[test]
    fn a_weight_the_builder_set_moves_the_total_and_the_centre_of_mass() {
        // Two bricks side by side; the right one is another part, later
        // weighed by hand at ten grams.
        let (mut m, o) = scene(&[(0, 0, 0), (4, 0, 0)]);
        m.get_mut(PartInstanceId(1)).unwrap().part = PartId(1);
        let before = analyze(&m, &o, &Metrics);
        assert!((before.total_weight_g - 4.6).abs() < 1e-4);
        let middle = before.centre_of_mass[0];

        assert!(m.set_weight_override(PartId(1), Some(10.0)));
        assert!((effective_weight_g(&m, &Metrics, PartId(1)) - 10.0).abs() < 1e-6);
        assert!((effective_weight_g(&m, &Metrics, PartId(0)) - 2.3).abs() < 1e-6, "the other part keeps the catalog's");
        let after = analyze(&m, &o, &Metrics);
        assert!((after.total_weight_g - 12.3).abs() < 1e-4, "got {}", after.total_weight_g);
        assert!(after.centre_of_mass[0] > middle + 1.0, "the heavier side pulls the centre: {} vs {middle}", after.centre_of_mass[0]);

        m.set_weight_override(PartId(1), None);
        let back = analyze(&m, &o, &Metrics);
        assert_eq!(back.total_weight_g, before.total_weight_g);
        assert_eq!(back.centre_of_mass, before.centre_of_mass);
    }

    #[test]
    fn stacked_parts_report_a_connection() {
        let (m, o) = scene(&[(0, 0, 0), (0, 3, 0)]);
        let a = analyze(&m, &o, &Metrics);
        assert_eq!(a.connections.len(), 1);
        let c = a.connections[0];
        assert_eq!((c.a, c.b), (PartInstanceId(0), PartInstanceId(1)));
        assert_eq!(c.count, 8, "a 2x4 fully engaged");
        assert!(a.floating.is_empty());
    }

    #[test]
    fn a_part_in_mid_air_is_reported_as_floating() {
        let (m, o) = scene(&[(0, 0, 0), (0, 9, 0)]);
        let a = analyze(&m, &o, &Metrics);
        assert!(a.connections.is_empty());
        assert_eq!(a.floating, vec![PartInstanceId(1)]);
    }

    #[test]
    fn a_centred_stack_is_stable() {
        let (m, o) = scene(&[(0, 0, 0), (0, 3, 0), (0, 6, 0)]);
        let a = analyze(&m, &o, &Metrics);
        assert_eq!(a.balance, Balance::Stable);
        assert!(a.balance_margin_mm > 0.0);
    }

    #[test]
    fn an_overhanging_stack_tips() {
        // One brick on the ground, then a column marching sideways off its edge.
        let (m, o) = scene(&[(0, 0, 0), (3, 3, 0), (5, 6, 0), (7, 9, 0)]);
        let a = analyze(&m, &o, &Metrics);
        assert_eq!(a.balance, Balance::Unstable, "margin {}", a.balance_margin_mm);
        assert!(a.balance_margin_mm < 0.0);
    }

    #[test]
    fn margin_is_reported_in_millimetres() {
        // A single 2x4 on the ground: CoM is at the centre, so the margin is
        // half the short side = 1 stud = 20 LDU = 8 mm.
        let (m, o) = scene(&[(0, 0, 0)]);
        let a = analyze(&m, &o, &Metrics);
        assert!((a.balance_margin_mm - 8.0).abs() < 0.01, "got {}", a.balance_margin_mm);
    }

    #[test]
    fn distinct_batches_counts_part_colour_pairs() {
        let (mut m, o) = scene(&[(0, 0, 0), (4, 0, 0)]);
        m.get_mut(PartInstanceId(1)).unwrap().color = 14;
        assert_eq!(analyze(&m, &o, &Metrics).distinct_batches, 2);
        m.get_mut(PartInstanceId(1)).unwrap().color = 4;
        assert_eq!(analyze(&m, &o, &Metrics).distinct_batches, 1);
    }

    #[test]
    fn hull_of_a_square_keeps_four_corners() {
        let mut pts = vec![
            [0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], [0.5, 0.5],
        ];
        assert_eq!(convex_hull(&mut pts).len(), 4);
    }

    #[test]
    fn signed_distance_flips_outside_the_polygon() {
        let poly = vec![[0.0, 0.0], [10.0, 0.0], [10.0, 10.0], [0.0, 10.0]];
        assert!((signed_distance_to_polygon(&poly, [5.0, 5.0]) - 5.0).abs() < 1e-4);
        assert!(signed_distance_to_polygon(&poly, [15.0, 5.0]) < 0.0);
    }
}
