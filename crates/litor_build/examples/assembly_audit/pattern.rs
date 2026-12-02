//! Pattern audit: parts whose pins (or pin holes) form a pattern that
//! another part's holes (pins) coincide with — a hub and a wheel, a
//! steering knuckle and its carrier — seated by the engine as the app seats
//! them, and checked for every pair of the pattern joined.
//!
//! `pattern-audit` sweeps the library: for every part, each group of two or
//! more parallel pins, pin holes, axles or axle holes is matched, up to a
//! rigid motion (the roll about the axis, and the part turned over), against
//! the complementary group of every other part; a partner whose group is
//! exactly the same pattern is "natural". Each natural pair is tried both
//! ways round (the pins held and aimed at the holes, the holes held and
//! aimed at the pins), from three sides at up to three of the fixed part's
//! lines, held and turned as `resolve_snap_turning` is asked.
//! `--parts A --partner B` tries one pair and lists every try.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use glam::Vec3;
use litor_build::{Ray, Workspace};
use litor_ldraw::ConnectorKind;
use litor_model::{Orientation, PartId, PartInstanceId, Pos, StepId};
use litor_parts::Catalog;
use litor_snap::Socket;

use super::place::{aim_point, eyes};
use super::{parallel, parts, table};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Class {
    Pin,
    PinHole,
    Axle,
    AxleHole,
}

impl Class {
    fn of(kind: ConnectorKind) -> Option<Self> {
        Some(match kind {
            ConnectorKind::Pin => Self::Pin,
            ConnectorKind::PinHole => Self::PinHole,
            ConnectorKind::Axle => Self::Axle,
            ConnectorKind::AxleHole => Self::AxleHole,
            _ => return None,
        })
    }
    fn complement(self) -> Self {
        match self {
            Self::Pin => Self::PinHole,
            Self::PinHole => Self::Pin,
            Self::Axle => Self::AxleHole,
            Self::AxleHole => Self::Axle,
        }
    }
    fn kind(self) -> ConnectorKind {
        match self {
            Self::Pin => ConnectorKind::Pin,
            Self::PinHole => ConnectorKind::PinHole,
            Self::Axle => ConnectorKind::Axle,
            Self::AxleHole => ConnectorKind::AxleHole,
        }
    }
    fn male(self) -> bool {
        matches!(self, Self::Pin | Self::Axle)
    }
}

/// Parallel lines of one class in one part.
#[derive(Debug, Clone)]
pub struct Group {
    pub class: Class,
    /// Unit, signed so that parallel lines agree.
    pub axis: Vec3,
    /// Where each line is nearest the part's origin.
    pub feet: Vec<Vec3>,
    pub xy: Vec<[f32; 2]>,
    /// Where each line stands along the axis: a pin's direction (+1 or -1
    /// along `axis`) and where its collar is; a hole's two mouths. `None`
    /// for an axle, or a pin with halves both ways, which has no one seat.
    pub along: Vec<Option<[f32; 2]>>,
}

fn basis(u: Vec3) -> (Vec3, Vec3) {
    let helper = if u.y.abs() < 0.9 { Vec3::Y } else { Vec3::X };
    let e1 = u.cross(helper).normalize();
    (e1, u.cross(e1))
}

pub fn groups(connectors: &[litor_ldraw::Connector]) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for c in connectors {
        let Some(class) = Class::of(c.kind) else { continue };
        let mut u = c.axis.normalize_or(Vec3::Y);
        if u.dot(Vec3::new(1.0, 1.1, 1.3)) < 0.0 {
            u = -u;
        }
        let p = if class.male() { c.position } else { c.position + c.axis * c.middle };
        let foot = p - u * p.dot(u);
        let along = match class {
            Class::Pin => Some([c.axis.normalize_or(Vec3::Y).dot(u).signum(), p.dot(u)]),
            Class::PinHole => {
                let depth = if c.depth > 0.5 { c.depth } else { 20.0 };
                Some([p.dot(u) - depth * 0.5, p.dot(u) + depth * 0.5])
            }
            _ => None,
        };
        match out.iter_mut().find(|g| g.class == class && g.axis.dot(u) > 0.99) {
            Some(g) => match g.feet.iter().position(|f| f.distance(foot) < 0.5) {
                // The same line again: a pin's other half, a hole drawn twice.
                Some(k) => {
                    if class == Class::Pin && g.along[k].is_some_and(|a| a != along.unwrap_or_default()) {
                        g.along[k] = None;
                    }
                }
                None => {
                    g.feet.push(foot);
                    g.along.push(along);
                }
            },
            None => out.push(Group { class, axis: u, feet: vec![foot], xy: Vec::new(), along: vec![along] }),
        }
    }
    for g in &mut out {
        let (e1, e2) = basis(g.axis);
        g.xy = g.feet.iter().map(|f| [f.dot(e1), f.dot(e2)]).collect();
    }
    out
}

/// Whether the feet are all a whole number of 10 LDU apart in each of the
/// part's axes: a row of holes, a grid of them.
pub fn on_lattice(g: &Group) -> bool {
    g.feet.iter().all(|a| {
        g.feet.iter().all(|b| {
            let d = *a - *b;
            [d.x, d.y, d.z].iter().all(|v| ((v / 10.0) - (v / 10.0).round()).abs() * 10.0 < 0.6)
        })
    })
}

/// The points of `b` that `a` lies on, up to a turn or a turn over, within
/// half an LDU.
///
/// Every way, as (turned over, which of `b` each of `a` lies on).
pub fn congruent(a: &[[f32; 2]], b: &[[f32; 2]]) -> Vec<(bool, Vec<usize>)> {
    let mut found = Vec::new();
    if a.len() < 2 || b.len() < a.len() {
        return found;
    }
    let d = |p: [f32; 2], q: [f32; 2]| ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2)).sqrt();
    let Some((i2, dist)) = (1..a.len()).map(|i| (i, d(a[0], a[i]))).max_by(|x, y| x.1.total_cmp(&y.1)) else { return found };
    if dist < 1.0 {
        return found;
    }
    for i in 0..b.len() {
        for j in 0..b.len() {
            if i == j || (d(b[i], b[j]) - dist).abs() > 0.5 {
                continue;
            }
            for mirror in [false, true] {
                let m = |p: [f32; 2]| if mirror { [p[0], -p[1]] } else { p };
                let (a0, a1) = (m(a[0]), m(a[i2]));
                let th = (b[j][1] - b[i][1]).atan2(b[j][0] - b[i][0]) - (a1[1] - a0[1]).atan2(a1[0] - a0[0]);
                let (s, c) = th.sin_cos();
                let map = |p: [f32; 2]| {
                    let q = m(p);
                    let (x, y) = (q[0] - a0[0], q[1] - a0[1]);
                    [b[i][0] + c * x - s * y, b[i][1] + s * x + c * y]
                };
                let mut used: Vec<usize> = Vec::new();
                let ok = a.iter().all(|p| {
                    let q = map(*p);
                    match b.iter().position(|r| d(*r, q) <= 0.5) {
                        Some(k) if !used.contains(&k) => {
                            used.push(k);
                            true
                        }
                        _ => false,
                    }
                });
                if ok && found.len() < 16 {
                    found.push((mirror, used));
                }
            }
        }
    }
    found
}

/// Whether the pins of `a` stand along their axis as the holes of `b` they
/// lie on take them: every pin's collar flush on the mouth it goes in at,
/// the one translation along the axis for all of them. A torso's centre
/// pin stands 20 higher than the two beside it, and does not go into the
/// same flat beam as they do. Axles and pins with halves both ways pass.
pub fn along_fits(a: &Group, b: &Group, turned_over: bool, onto: &[usize]) -> bool {
    if a.class != Class::Pin {
        return true;
    }
    let mut shift: Option<f32> = None;
    for (i, k) in onto.iter().enumerate() {
        let (Some([dir, collar]), Some([lo, hi])) = (a.along[i], b.along[*k]) else { continue };
        // Turned over, the pin points the other way and its collar is at
        // the other end of the part's axis.
        let (dir, collar) = if turned_over { (-dir, -collar) } else { (dir, collar) };
        let mouth = if dir > 0.0 { lo } else { hi };
        let c = mouth - collar;
        match shift {
            None => shift = Some(c),
            Some(s) if (s - c).abs() > 1.0 => return false,
            _ => {}
        }
    }
    true
}

/// One natural pair: `male`'s group of pins (axles) lies on `female`'s holes.
#[derive(Debug, Clone)]
pub struct Pair {
    pub male: usize,
    pub female: usize,
    pub class: Class,
    pub n: usize,
    pub exact: bool,
    pub lattice: bool,
    /// The female's group it matched.
    pub female_group: Group,
    pub male_group: Group,
}

impl Pair {
    /// A pattern of the kind a hub, a wheel or a knuckle has: three lines
    /// or more, or lines that are not a whole number of 10 LDU apart; not
    /// two pins 20 apart, which fit any part with two holes there.
    pub fn hub_like(&self) -> bool {
        self.n >= 3 || !self.lattice
    }

    /// 0: hub-like and the same pattern on both parts (the natural pair);
    /// 1: hub-like, on part of a larger pattern of the other; 2: two lines
    /// on the lattice.
    pub fn tier(&self) -> u8 {
        match (self.hub_like(), self.exact) {
            (true, true) => 0,
            (true, false) => 1,
            _ => 2,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    Ok,
    /// Nothing took it.
    NoSnap,
    /// The seat is refused under Prevent, with the engine counting every pair seated there.
    RefusedAligned,
    /// Refused, with fewer pairs seated than the pattern has.
    RefusedPartial,
    /// Seated and valid, the engine counting fewer pairs than the pattern.
    EngineShort,
    /// Seated with every pair by the engine, joined by fewer in the model.
    ModelShort,
    ClickRefused,
    /// No socket of the fixed part for the line aimed at.
    NoSocket,
    /// The engine took a joint that is not a pin or an axle one — studs,
    /// a bar, a clip — where the pointer was on a pin or a hole: the
    /// pattern is not what it chose, which is not this audit's to judge.
    OtherJoint,
}

impl Outcome {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ok => "all pairs joined",
            Self::NoSnap => "no snap",
            Self::RefusedAligned => "refused under Prevent with every pair seated",
            Self::RefusedPartial => "refused under Prevent, fewer pairs seated than the pattern",
            Self::EngineShort => "seated, fewer pairs than the pattern (engine)",
            Self::ModelShort => "seated with every pair, fewer joined in the model",
            Self::ClickRefused => "click refused",
            Self::NoSocket => "no socket for the line aimed at",
            Self::OtherJoint => "snapped by studs, a bar or a clip instead",
        }
    }
}

pub struct Entry {
    pub id: PartId,
    pub designation: String,
    pub description: String,
    pub groups: Vec<Group>,
}

pub fn entries(catalog: &Catalog) -> Vec<Entry> {
    let all = parts(catalog);
    let rows = parallel(&all, |(id, d, n)| {
        let g = groups(&catalog.connectors(*id));
        Entry { id: *id, designation: d.clone(), description: n.clone(), groups: g }
    });
    rows.into_iter().filter(|e| e.groups.iter().any(|g| g.feet.len() >= 2)).collect()
}

/// Every natural pair among `entries`: exact patterns of at least two lines,
/// and any (inexact) match of a pattern that is off the lattice.
pub fn pairs(entries: &[Entry]) -> Vec<Pair> {
    let mut out = Vec::new();
    for (mi, m) in entries.iter().enumerate() {
        for mg in m.groups.iter().filter(|g| g.class.male() && g.feet.len() >= 2) {
            let lattice = on_lattice(mg);
            for (fi, f) in entries.iter().enumerate() {
                for fg in f.groups.iter().filter(|g| g.class == mg.class.complement() && g.feet.len() >= mg.feet.len()) {
                    let exact = fg.feet.len() == mg.feet.len();
                    if !exact && lattice {
                        continue;
                    }
                    if congruent(&mg.xy, &fg.xy).iter().any(|(turned_over, onto)| along_fits(mg, fg, *turned_over, onto)) {
                        out.push(Pair { male: mi, female: fi, class: mg.class, n: mg.feet.len(), exact, lattice, female_group: fg.clone(), male_group: mg.clone() });
                    }
                }
            }
        }
    }
    out
}

/// The thread mates between two placed parts.
pub fn thread_mates(w: &Workspace, catalog: &Catalog, a: PartInstanceId, b: PartInstanceId) -> usize {
    let Some(inst) = w.model().get(a) else { return 0 };
    let local = litor_build::connect::PartConnectors::connectors(catalog, inst.part);
    let sockets = litor_build::connect::world_sockets(inst, &local);
    litor_build::connect::joins(w.sockets(), &sockets)
        .into_iter()
        .filter(|m| matches!(m.male.1, ConnectorKind::Pin | ConnectorKind::Axle))
        .filter(|m| (m.male.0 == a && m.female.0 == b) || (m.male.0 == b && m.female.0 == a))
        .count()
}

/// One try: `fixed` at the origin, `held` aimed at `target` from `eye`.
pub fn attempt(catalog: &Catalog, fixed: PartId, held: PartId, target: &Socket, eye: Vec3, n: usize) -> (Outcome, String) {
    let mut w = Workspace::new();
    let Ok(base) = w.add_part(catalog, fixed, 1, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST) else {
        return (Outcome::NoSocket, "fixed part not placed".into());
    };
    let at = aim_point(target, eye);
    let ray = Ray { origin: eye, dir: (at - eye).normalize() };
    let Some(snap) = w.resolve_snap_turning(catalog, &ray, held, Orientation::IDENTITY, true, 0) else {
        return (Outcome::NoSnap, String::new());
    };
    let detail = format!("joints {} joint {:?} valid {} orient {}", snap.joints, snap.joint.map(|j| (j.mine, j.theirs)), snap.valid, snap.orient.index());
    if !snap.joint.is_some_and(|j| Class::of(j.mine).is_some()) {
        return (Outcome::OtherJoint, detail);
    }
    if !snap.valid {
        let mut probe = litor_model::PartInstance::on_grid(PartInstanceId(u64::MAX), held, 0, snap.pos, snap.orient, StepId::FIRST);
        probe.placement = snap.exact;
        let into: Vec<String> = w
            .blockers_placed(catalog, held, snap.exact)
            .into_iter()
            .filter_map(|b| w.model().get(b))
            .map(|other| {
                let met = litor_build::inspect::meetings(catalog, &probe, other, litor_build::surface::Tolerance::PARTS, 1);
                format!("{}{}", catalog.designation(other.part), met.first().map(|m| format!(" {:.1} deep at {:.0}", m.depth, m.at)).unwrap_or_default())
            })
            .collect();
        let o = if snap.joints >= n { Outcome::RefusedAligned } else { Outcome::RefusedPartial };
        return (o, format!("{detail} into [{}]", into.join(", ")));
    }
    let Ok(id) = w.add_part_placed(catalog, held, 4, snap.exact, StepId::FIRST) else {
        return (Outcome::ClickRefused, detail);
    };
    let joined = thread_mates(&w, catalog, id, base);
    let detail = format!("{detail} mates {joined}/{n}");
    if joined >= n {
        (Outcome::Ok, detail)
    } else if snap.joints < n {
        (Outcome::EngineShort, detail)
    } else {
        // What the model made of each candidate pair of the two.
        let why: Vec<String> = litor_build::connect::mates(w.sockets())
            .into_iter()
            .filter(|m| matches!(m.male.1, ConnectorKind::Pin | ConnectorKind::Axle))
            .filter(|m| (m.male.0 == id && m.female.0 == base) || (m.male.0 == base && m.female.0 == id))
            .map(|m| format!("{:?} d {:.1} along {:.1} align {:.2}", m.verdict, m.distance, m.along, m.alignment))
            .collect();
        (Outcome::ModelShort, format!("{detail} [{}]", why.join("; ")))
    }
}

/// The fixed part's sockets for the lines of `group` (of class `class`), up
/// to three, spread.
fn targets(catalog: &Catalog, fixed: PartId, class: Class, group: &Group) -> Vec<Socket> {
    let mut w = Workspace::new();
    let Ok(base) = w.add_part(catalog, fixed, 1, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST) else { return Vec::new() };
    let mut found: Vec<Socket> = Vec::new();
    for foot in &group.feet {
        let hit = w.sockets().of_owner(base).map(|(_, s)| *s).find(|s| {
            s.kind == class.kind() && s.axis.normalize().dot(group.axis).abs() > 0.99 && {
                let p = if class.male() { s.pos } else { s.pos + s.axis * s.middle };
                let f = p - group.axis * p.dot(group.axis);
                f.distance(*foot) < 1.0
            }
        });
        found.extend(hit);
    }
    let n = found.len();
    match n {
        0..=3 => found,
        _ => vec![found[0], found[n / 2], found[n - 1]],
    }
}

pub struct Tried {
    /// Held the pins (axles), aimed at the holes.
    pub male_held: Vec<(Outcome, String)>,
    pub female_held: Vec<(Outcome, String)>,
}

pub fn try_pair(catalog: &Catalog, entries: &[Entry], p: &Pair) -> Tried {
    let (m, f) = (&entries[p.male], &entries[p.female]);
    let mut male_held = Vec::new();
    let mut female_held = Vec::new();
    // The pins held, the holes fixed.
    for t in targets(catalog, f.id, p.class.complement(), &p.female_group) {
        for eye in eyes(&t) {
            male_held.push(attempt(catalog, f.id, m.id, &t, eye, p.n));
        }
    }
    // The holes held, the pins fixed.
    for t in targets(catalog, m.id, p.class, &p.male_group) {
        for eye in eyes(&t) {
            female_held.push(attempt(catalog, m.id, f.id, &t, eye, p.n));
        }
    }
    Tried { male_held, female_held }
}

fn verdict(tries: &[(Outcome, String)]) -> (Outcome, String) {
    tries.iter().find(|t| t.0 != Outcome::Ok).cloned().unwrap_or((Outcome::Ok, String::new()))
}

pub fn run(catalog: &Catalog, limit: usize, only: Option<&str>, partner: Option<&str>) -> String {
    let mut out = String::new();
    let started = std::time::Instant::now();
    let all = entries(catalog);
    let mut pairs = pairs(&all);
    let _ = writeln!(out, "## Pattern audit\n");
    let _ = writeln!(
        out,
        "{} parts have a group of two or more parallel pins, holes or axles; {} natural pairs ({} exact, {} off-lattice partial) in {:?}.\n",
        all.len(),
        pairs.len(),
        pairs.iter().filter(|p| p.exact).count(),
        pairs.iter().filter(|p| !p.exact).count(),
        started.elapsed()
    );
    if let Some(only) = only {
        let names: Vec<&str> = only.split(',').collect();
        pairs.retain(|p| names.contains(&all[p.male].designation.as_str()) || names.contains(&all[p.female].designation.as_str()));
    }
    if let Some(partner) = partner {
        pairs.retain(|p| all[p.male].designation == partner || all[p.female].designation == partner);
    }
    let verbose = only.is_some() && partner.is_some();
    let total = pairs.len();
    let results: Vec<Tried> = parallel(&pairs, |p| try_pair(catalog, &all, p));
    let mut by: BTreeMap<(u8, bool, Outcome), usize> = BTreeMap::new();
    let mut failing: Vec<(usize, bool, Outcome, String)> = Vec::new();
    for (i, (p, t)) in pairs.iter().zip(&results).enumerate() {
        for (held_male, tries) in [(true, &t.male_held), (false, &t.female_held)] {
            let (o, why) = verdict(tries);
            let o = if tries.is_empty() { Outcome::NoSocket } else { o };
            *by.entry((p.tier(), held_male, o)).or_default() += 1;
            if o != Outcome::Ok && p.tier() <= 1 {
                failing.push((i, held_male, o, why));
            }
            if verbose {
                for (o, why) in tries {
                    let _ = writeln!(out, "{} {} held {} x{}: {} {why}", all[p.male].designation, all[p.female].designation, if held_male { "pins" } else { "holes" }, p.n, o.label());
                }
            }
        }
    }
    let _ = writeln!(out, "{total} pairs tried, each held both ways ({:?}).\n", started.elapsed());
    table(
        &mut out,
        &["pattern", "held", "outcome", "tries"],
        by.iter().map(|((tier, m, o), n)| {
            vec![
                match tier {
                    0 => "A: three or more lines or off the lattice, the same pattern on both (hubs, wheels, knuckles)",
                    1 => "B: the same, on part of a larger pattern of the other part",
                    _ => "C: two lines on the lattice",
                }
                .into(),
                (if *m { "pins / axles held" } else { "holes held" }).into(),
                o.label().into(),
                n.to_string(),
            ]
        }),
    );
    failing.sort_by(|a, b| a.2.cmp(&b.2).then(a.0.cmp(&b.0)));
    // `limit` of each outcome, spread over the list rather than its head.
    let mut shown: Vec<&(usize, bool, Outcome, String)> = Vec::new();
    for o in failing.iter().map(|f| f.2).collect::<std::collections::BTreeSet<_>>() {
        let of: Vec<_> = failing.iter().filter(|f| f.2 == o).collect();
        let step = (of.len() as f32 / limit as f32).max(1.0);
        shown.extend((0..of.len().min(limit)).map(|k| of[(k as f32 * step) as usize]));
    }
    table(
        &mut out,
        &["male", "female", "n", "exact", "held", "outcome", "first failing try"],
        shown.iter().map(|(i, m, o, why)| {
            let p = &pairs[*i];
            let why: String = why.chars().take(300).collect();
            vec![
                format!("{} {}", all[p.male].designation, all[p.male].description),
                format!("{} {}", all[p.female].designation, all[p.female].description),
                p.n.to_string(),
                p.exact.to_string(),
                (if *m { "pins" } else { "holes" }).into(),
                o.label().into(),
                format!("`{why}`"),
            ]
        }),
    );
    out
}

/// What the engine says to one try, candidate by candidate: `fixed` at the
/// origin, `held` aimed at its `nth` line of `class` from the `eye`th of the
/// sides tried; `turned` as the app's second search.
pub fn explain(catalog: &Catalog, fixed: &str, held: &str, class: Class, nth: usize, eye: usize, turned: bool) -> String {
    let mut out = String::new();
    let (Some(fixed), Some(held)) = (catalog.find(fixed), catalog.find(held)) else { return "no such part\n".into() };
    let mut w = Workspace::new();
    let Ok(base) = w.add_part(catalog, fixed, 1, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST) else { return "not placed\n".into() };
    let mut targets: Vec<Socket> = w.sockets().of_owner(base).map(|(_, s)| *s).filter(|s| s.kind == class.kind()).collect();
    targets.sort_by(|a, b| (a.pos.x, a.pos.y, a.pos.z).partial_cmp(&(b.pos.x, b.pos.y, b.pos.z)).unwrap());
    let target = targets[nth.min(targets.len() - 1)];
    let eye = eyes(&target)[eye.min(2)];
    let at = aim_point(&target, eye);
    let ray = Ray { origin: eye, dir: (at - eye).normalize() };
    let cursor = match w.pick_box(catalog, &ray) {
        Some(hit) => ray.origin + ray.dir * hit.t,
        None => litor_build::pick::ground_hit(&ray).unwrap_or(at),
    };
    let _ = writeln!(out, "target {:?} at {:.1} axis {:.1}, eye {eye:.0}, aimed at {at:.1}, cursor {cursor:.1}", target.kind, target.pos, target.axis);
    let local: Vec<litor_snap::engine::LocalSocket> = catalog.connectors(held).iter().copied().map(litor_snap::engine::LocalSocket::from).collect();
    let (lo, hi) = catalog.mesh(held).bounds();
    let (lo, hi) = (Vec3::from(lo), Vec3::from(hi));
    let allow = if turned { litor_snap::Allowed::Any } else { litor_snap::Allowed::Only(Orientation::IDENTITY) };
    let params = litor_snap::Params { allow, sight: Some((ray.origin, ray.dir)), centre: Some((lo + hi) * 0.5), ..Default::default() };
    let under = w.pick_box(catalog, &ray);
    let surface = |owner: PartInstanceId| {
        if under.map(|h| h.id) != Some(owner) {
            return None;
        }
        w.sight_depth(catalog, &ray, owner).map(|t| t * ray.dir.length())
    };
    let found = litor_snap::candidates_through(&local, w.sockets(), cursor, params, &surface);
    let _ = writeln!(out, "{} candidates; sight depth {:?}", found.len(), w.sight_depth(catalog, &ray, base));
    for s in found.iter().take(std::env::var("TOP").ok().and_then(|v| v.parse().ok()).unwrap_or(10)) {
        let theirs = w.sockets().get(s.primary.1).copied();
        let _ = writeln!(
            out,
            "score {:7.2} joints {} {:?} orient {} aimed {:5.1} trans {:.1} mine #{} {:?} theirs {:?}",
            s.score, s.joints, s.kinds, s.orientation.index(), s.aimed, s.translation, s.primary.0, local[s.primary.0].pos, theirs.map(|t| (t.owner, t.kind, t.pos))
        );
    }
    out
}
