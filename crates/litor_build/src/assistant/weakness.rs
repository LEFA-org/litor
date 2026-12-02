//! Where a model is weak (LITOR-09-14): found by local algorithms, ranked,
//! with a plain reason and the numbers used.
//!
//! **Estimated, not measured.** Every figure here comes from the connection
//! engine's joins, the part weights, and the same order-of-magnitude holding
//! table the joint-load estimate uses ([`crate::load::TABLE`]). A score
//! orders spots against each other; it is not a strength, and nothing here
//! says what a real model survives.
//!
//! The finders, each a [`WeakKind`]:
//!
//! * **Contact** — a part resting on others with no connector seated: only
//!   gravity holds it ([`crate::Analysis::held_by_contact`]).
//! * **SingleAttachment**, **FewConnections** — one join, a stud or a pin or
//!   two studs, is all that joins a part, or a group of parts, to the rest;
//!   when it let go, that side would come away.
//! * **Cantilever** — the same, with several parts hanging a long way from
//!   the join: weight times lever, the moment the join has to hold.
//! * **HighJointLoad** — a joint of the rig whose load, from
//!   [`crate::load::joint_loads`], is estimated at over half of what that
//!   kind of joint holds.
//! * **OffBalance** — the centre of mass outside the support
//!   ([`crate::stability`], [`crate::Analysis::balance`]).
//! * **Swing** — two parts joined by a single pin: they can swing about it.
//! * **StudsOnly** — two sub-structures of several parts joined by one or
//!   two studs, where a pin or a plate across the join would hold.
//!
//! A join is only a spot if it is the **only way** the two sides are
//! connected ([`super::graph::Graph::cut`]): where another path exists
//! the model is held twice, and nothing is reported.

use std::collections::{HashMap, HashSet};
use std::time::{Duration, Instant};

use glam::Vec3;
use litor_model::{PartId, PartInstanceId};
use litor_parts::Catalog;
use serde::{Deserialize, Serialize};

use super::graph::{self, Cut, Edge, Graph};
use super::plan::Scope;
use crate::analyze::{Balance, MM_PER_LDU, effective_weight_g, weight_centre};
use crate::rig::{Pose, Rig};
use crate::{Workspace, load};

/// A join that holds no more than this, N·mm, is a candidate for a weak spot:
/// two studs, or one friction pin, or less.
pub const LOW_NMM: f32 = 16.0;
/// Newtons on a gram.
const N_PER_G: f32 = 9.81e-3;
/// The distance a part's weight is taken to act at when it only rests, mm: a
/// stud's width.
const REST_LEVER_MM: f32 = 8.0;
/// A lever past this, mm, with several parts on it, is a cantilever.
const CANTILEVER_MM: f32 = 32.0;
/// A joint at or above this share of what it is estimated to hold is listed.
const LOAD_RATIO: f32 = 0.6;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WeakKind {
    Contact,
    SingleAttachment,
    FewConnections,
    Cantilever,
    HighJointLoad,
    OffBalance,
    Swing,
    StudsOnly,
}

impl WeakKind {
    pub const ALL: [Self; 8] = [
        Self::Contact,
        Self::SingleAttachment,
        Self::FewConnections,
        Self::Cantilever,
        Self::HighJointLoad,
        Self::OffBalance,
        Self::Swing,
        Self::StudsOnly,
    ];

    /// How much a spot of this kind weighs before its load is counted.
    fn base(self) -> f32 {
        match self {
            Self::Contact => 30.0,
            Self::SingleAttachment => 40.0,
            Self::FewConnections => 30.0,
            Self::Cantilever => 55.0,
            Self::HighJointLoad => 45.0,
            Self::OffBalance => 70.0,
            Self::Swing => 30.0,
            Self::StudsOnly => 38.0,
        }
    }

    /// Whether the rules here can propose a reinforcement for it.
    pub fn has_remedy(self) -> bool {
        !matches!(self, Self::OffBalance)
    }
}

/// One weak spot, with the numbers it was ranked by.
#[derive(Debug, Clone, PartialEq)]
pub struct WeakSpot {
    pub kind: WeakKind,
    /// The join, as the part on the anchored side and the part on the side
    /// that would come away. `None` for a part held by contact only and for
    /// the balance.
    pub join: Option<(PartInstanceId, PartInstanceId)>,
    /// The parts that would come away (for contact, the part itself).
    pub hanging: Vec<PartInstanceId>,
    /// The parts on the other side, when the join is a bridge.
    pub anchor: Vec<PartInstanceId>,
    /// World LDU.
    pub at: [f32; 3],
    /// 0 to 100, for ordering. Not a strength.
    pub score: f32,
    /// Connectors seated across the join.
    pub connectors: usize,
    /// What the join is estimated to hold, N·mm.
    pub holds_nmm: f32,
    /// The moment gravity puts on it, N·mm.
    pub moment_nmm: f32,
    pub lever_mm: f32,
    pub hanging_g: f32,
    /// How many parts that is (`hanging` may be shorter, or empty, where the
    /// rig says only how many).
    pub hanging_parts: usize,
    /// The rig reads the join as a joint that is meant to turn.
    pub designed_joint: bool,
    /// Pins and axles that are parts of their own and make the join.
    pub via: Vec<PartInstanceId>,
    /// How far the centre of mass is inside the support, mm (negative:
    /// outside). Only for [`WeakKind::OffBalance`].
    pub margin_mm: Option<f32>,
}

/// What the finders found.
#[derive(Debug, Clone, Default)]
pub struct Findings {
    /// Best (weakest) first.
    pub spots: Vec<WeakSpot>,
    pub parts: usize,
    /// Joins looked at that held little.
    pub low_joins: usize,
    pub took: Duration,
    /// Where the time went.
    pub stages: Vec<(&'static str, Duration)>,
}

/// 0 to 1: how heavy a load is, on a log scale (100 N·mm is a lot here).
fn load_factor(moment_nmm: f32) -> f32 {
    ((1.0 + moment_nmm.max(0.0)).log10() / 2.0).clamp(0.0, 1.0)
}

fn score_of(kind: WeakKind, moment_nmm: f32, both_stand: bool, designed: bool) -> f32 {
    let mut s = kind.base() * (0.35 + 0.65 * load_factor(moment_nmm));
    if both_stand {
        s *= 0.5;
    }
    if designed {
        s *= 0.5;
    }
    s.clamp(1.0, 100.0)
}

/// A set of parts' weight and where it acts.
struct Mass {
    g: f32,
    parts: usize,
    centre: Vec3,
}

fn mass_of(workspace: &Workspace, catalog: &Catalog, ids: &[PartInstanceId]) -> Mass {
    let model = workspace.model();
    let (mut g, mut moment) = (0.0, Vec3::ZERO);
    for inst in ids.iter().filter_map(|id| model.get(*id)) {
        let w = effective_weight_g(model, catalog, inst.part);
        g += w;
        moment += Vec3::from(weight_centre(inst, catalog)) * w;
    }
    let centre = if g > 0.0 {
        moment / g
    } else {
        // Weightless parts: the middle of the parts themselves.
        let n = ids.len().max(1) as f32;
        ids.iter().filter_map(|id| model.get(*id)).map(|i| Vec3::from(weight_centre(i, catalog))).sum::<Vec3>() / n
    };
    Mass { g, parts: ids.len(), centre }
}

/// What a join holds: its connectors' estimated holds, summed.
pub fn edge_holds(workspace: &Workspace, catalog: &Catalog, edge: &Edge) -> f32 {
    let model = workspace.model();
    edge.mates
        .iter()
        .map(|m| {
            let friction = model.get(m.male.0).is_some_and(|i| graph::is_friction_pin(catalog, i.part));
            graph::holds_nmm(m.male.1, friction)
        })
        .sum()
}

/// Whether a spot is about the selection: its join touches it, or what would
/// come away includes it. `None` is the whole model.
fn in_scope(chosen: &Option<HashSet<PartInstanceId>>, join: Option<(PartInstanceId, PartInstanceId)>, hanging: &[PartInstanceId], via: &[PartInstanceId]) -> bool {
    match chosen {
        None => true,
        Some(ids) => {
            join.is_some_and(|(a, b)| ids.contains(&a) || ids.contains(&b)) || hanging.iter().any(|h| ids.contains(h)) || via.iter().any(|v| ids.contains(v))
        }
    }
}

/// Find and rank the weak spots of the model, within `scope`. `rig` is the
/// model's rig when the caller has one; otherwise it is worked out, which on
/// a large model is the dear part.
pub fn find(workspace: &Workspace, catalog: &Catalog, scope: &Scope, rig: Option<&Rig>, graph: &Graph) -> Findings {
    let started = Instant::now();
    let mut lap = Instant::now();
    let mut stages: Vec<(&'static str, Duration)> = Vec::new();
    let model = workspace.model();
    // The model as built, measured as ANALYZE measures it: the analysis that
    // knows which parts only rest on others.
    let analysis = workspace.analyze_posed_with(catalog, &crate::posed::View::of_model(catalog, model, None), &[]);
    // What stands on the floor: the parts at the model's lowest. What does
    // not is what would come away.
    let floor = super::seat::floor_of(workspace, catalog);
    let support: HashSet<PartInstanceId> =
        model.iter().filter(|i| i.bounds(catalog.size(i.part).extent()).0.y <= floor + 1).map(|i| i.id).collect();
    stages.push(("analysis", lap.elapsed()));
    lap = Instant::now();
    let built;
    let rig = match rig {
        Some(r) => r,
        None => {
            built = workspace.rig(catalog);
            &built
        }
    };
    let chosen: Option<HashSet<PartInstanceId>> = match scope {
        Scope::Whole => None,
        Scope::Selection(ids) => Some(ids.iter().copied().collect()),
    };
    let joint_pairs: HashSet<(PartInstanceId, PartInstanceId)> =
        rig.joints.iter().map(|j| if j.parts.0 < j.parts.1 { j.parts } else { (j.parts.1, j.parts.0) }).collect();

    stages.push(("rig", lap.elapsed()));
    lap = Instant::now();
    let mut spots: Vec<WeakSpot> = Vec::new();
    let mut low_joins = 0;

    // Joins that hold little, and are the only way two sides are joined.
    for edge in graph.edges() {
        let holds = edge_holds(workspace, catalog, edge);
        if holds > LOW_NMM {
            continue;
        }
        // A turntable is made to turn: it is not a weak join.
        if edge.mates.iter().all(|m| m.male.1 == litor_ldraw::ConnectorKind::TurntableTop) {
            continue;
        }
        let (a, b) = edge.parts;
        low_joins += 1;
        let Cut::Bridge { a: side_a, b: side_b } = graph.cut(a, b) else { continue };
        let (a_stands, b_stands) = (side_a.iter().any(|i| support.contains(i)), side_b.iter().any(|i| support.contains(i)));
        let (mass_a, mass_b) = (mass_of(workspace, catalog, &side_a), mass_of(workspace, catalog, &side_b));
        let b_hangs = match (a_stands, b_stands) {
            (true, false) => true,
            (false, true) => false,
            _ => mass_b.g < mass_a.g || (mass_b.g == mass_a.g && side_b.len() <= side_a.len()),
        };
        let (anchor, hanging, mass) = if b_hangs { (side_a, side_b, mass_b) } else { (side_b, side_a, mass_a) };
        let (anchor_part, hanging_part) = if b_hangs { (a, b) } else { (b, a) };
        if !in_scope(&chosen, Some((a, b)), &hanging, &edge.via) {
            continue;
        }
        let at = edge.at();
        let lever_mm = Vec3::new(mass.centre.x - at.x, 0.0, mass.centre.z - at.z).length() * MM_PER_LDU;
        let moment = mass.g * N_PER_G * lever_mm;
        let designed = joint_pairs.contains(&edge.parts);
        let both_stand = a_stands && b_stands;
        let studs_only = edge.studs_only();
        let kind = if mass.parts >= 3 && lever_mm >= CANTILEVER_MM {
            WeakKind::Cantilever
        } else if edge.pins_only() && edge.connectors() == 1 {
            WeakKind::Swing
        } else if studs_only && mass.parts >= 2 && anchor.len() >= 2 {
            WeakKind::StudsOnly
        } else if edge.connectors() == 1 {
            WeakKind::SingleAttachment
        } else {
            WeakKind::FewConnections
        };
        spots.push(WeakSpot {
            kind,
            join: Some((anchor_part, hanging_part)),
            hanging,
            anchor,
            at: at.to_array(),
            score: score_of(kind, moment, both_stand, designed),
            connectors: edge.connectors(),
            holds_nmm: holds,
            moment_nmm: moment,
            lever_mm,
            hanging_g: mass.g,
            hanging_parts: mass.parts,
            designed_joint: designed,
            via: edge.via.clone(),
            margin_mm: None,
        });
    }

    stages.push(("joins", lap.elapsed()));
    lap = Instant::now();
    // Parts that only rest.
    for id in &analysis.held_by_contact {
        if !in_scope(&chosen, None, std::slice::from_ref(id), &[]) {
            continue;
        }
        let Some(inst) = model.get(*id) else { continue };
        let g = effective_weight_g(model, catalog, inst.part);
        let moment = g * N_PER_G * REST_LEVER_MM;
        spots.push(WeakSpot {
            kind: WeakKind::Contact,
            join: None,
            hanging: vec![*id],
            anchor: Vec::new(),
            at: weight_centre(inst, catalog),
            score: score_of(WeakKind::Contact, moment, false, false),
            connectors: 0,
            holds_nmm: 0.0,
            moment_nmm: moment,
            lever_mm: REST_LEVER_MM,
            hanging_g: g,
            hanging_parts: 1,
            designed_joint: false,
            via: Vec::new(),
            margin_mm: None,
        });
    }

    stages.push(("resting", lap.elapsed()));
    lap = Instant::now();
    // Joints the rig reads, loaded.
    if !rig.joints.is_empty() {
        let loads = load::joint_loads(model, rig, &Pose::default(), catalog, &analysis.support_parts);
        for l in loads.joints.iter().filter(|l| l.ratio >= LOAD_RATIO) {
            let Some(joint) = rig.joint(l.joint) else { continue };
            let hanging: Vec<PartInstanceId> = if l.carried == load::Carried::Child { rig.segment(joint.child).map(|s| s.parts.clone()).unwrap_or_default() } else { Vec::new() };
            let anchor: Vec<PartInstanceId> = rig.segment(joint.parent).map(|s| s.parts.clone()).unwrap_or_default();
            if !in_scope(&chosen, Some(joint.parts), &hanging, &[]) {
                continue;
            }
            // The same pair already listed as a thin join: this says more.
            let pair = if joint.parts.0 < joint.parts.1 { joint.parts } else { (joint.parts.1, joint.parts.0) };
            spots.retain(|s| s.join.map(|(x, y)| if x < y { (x, y) } else { (y, x) }) != Some(pair));
            spots.push(WeakSpot {
                kind: WeakKind::HighJointLoad,
                join: Some(joint.parts),
                hanging,
                anchor,
                at: joint.pivot.to_array(),
                score: (35.0 + 30.0 * l.ratio).clamp(1.0, 100.0),
                connectors: 1,
                holds_nmm: l.capacity_nmm,
                moment_nmm: l.moment_nmm,
                // Only where the side that moves is what is carried does the
                // moment say how far it hangs.
                lever_mm: if l.carried == load::Carried::Child && l.carried_g > 0.0 { l.moment_nmm / (l.carried_g * N_PER_G) } else { 0.0 },
                hanging_g: l.carried_g,
                hanging_parts: l.carried_parts,
                designed_joint: true,
                via: Vec::new(),
                margin_mm: None,
            });
        }
    }

    stages.push(("joint load", lap.elapsed()));
    // The balance, for the whole model only.
    if matches!(scope, Scope::Whole) && matches!(analysis.balance, Balance::Unstable | Balance::Marginal) {
        let kind = WeakKind::OffBalance;
        spots.push(WeakSpot {
            kind,
            join: None,
            hanging: analysis.support_parts.clone(),
            anchor: Vec::new(),
            at: analysis.centre_of_mass,
            score: if analysis.balance == Balance::Unstable { 80.0 } else { 50.0 },
            connectors: 0,
            holds_nmm: 0.0,
            moment_nmm: 0.0,
            lever_mm: 0.0,
            hanging_g: analysis.total_weight_g,
            hanging_parts: model.len(),
            designed_joint: false,
            via: Vec::new(),
            margin_mm: Some(analysis.balance_margin_mm),
        });
    }

    spots.sort_by(|a, b| b.score.total_cmp(&a.score).then(a.at.partial_cmp(&b.at).unwrap_or(std::cmp::Ordering::Equal)));
    Findings { spots, parts: model.len(), low_joins, took: started.elapsed(), stages }
}

/// How many spots of each kind.
pub fn counts(spots: &[WeakSpot]) -> HashMap<WeakKind, usize> {
    let mut out = HashMap::new();
    for s in spots {
        *out.entry(s.kind).or_default() += 1;
    }
    out
}

/// A part's designation and name, for a line that names it.
pub fn name_of(catalog: &Catalog, part: PartId) -> String {
    format!("{} {}", catalog.designation(part), catalog.description(part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_heavier_load_scores_higher_and_a_designed_joint_lower() {
        let light = score_of(WeakKind::SingleAttachment, 0.5, false, false);
        let heavy = score_of(WeakKind::SingleAttachment, 80.0, false, false);
        assert!(heavy > light * 1.5, "{light} {heavy}");
        assert!(score_of(WeakKind::Swing, 80.0, false, true) < score_of(WeakKind::Swing, 80.0, false, false));
        assert!(score_of(WeakKind::Cantilever, 10.0, true, false) < score_of(WeakKind::Cantilever, 10.0, false, false));
    }

    #[test]
    fn scores_stay_within_one_to_a_hundred() {
        for kind in WeakKind::ALL {
            for moment in [0.0, 1.0, 1e3, 1e9] {
                let s = score_of(kind, moment, false, false);
                assert!((1.0..=100.0).contains(&s), "{kind:?} {moment} {s}");
            }
        }
    }
}
