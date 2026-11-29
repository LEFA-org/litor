//! How weight is spread through a model, and how poses compare. PRD §24.
//!
//! Two questions a builder posing a figure asks. *Where is the weight?* —
//! which body is the heavy one, and where its own centre is, which is what
//! decides whether a raised arm tips the model. And *which pose stands
//! best?* — the same model in each saved pose, side by side: stable,
//! marginal or unstable, by how many millimetres, and how far the centre of
//! mass moved. No percentages that nothing measured (§24).

use litor_model::Model;

use crate::analyze::{Balance, PartMetrics};
use crate::rig::{PoseLibrary, Rig, SegmentId};

/// One rigid body's share of the model.
#[derive(Debug, Clone, PartialEq)]
pub struct BodyMass {
    /// `None` for parts the rig puts in no body.
    pub segment: Option<SegmentId>,
    pub name: String,
    pub parts: usize,
    pub mass_g: f32,
    /// World LDU.
    pub centre: [f32; 3],
}

/// Mass and centre of every body, heaviest first. `model` is the model as
/// it stands — posed, if a pose is to be weighed.
pub fn bodies(model: &Model, rig: &Rig, parts: &impl PartMetrics) -> Vec<BodyMass> {
    use std::collections::HashMap;
    let mut sums: HashMap<Option<SegmentId>, (usize, f32, [f32; 3])> = HashMap::new();
    for inst in model.iter() {
        let w = crate::analyze::effective_weight_g(model, parts, inst.part);
        let c = inst.aabb(parts.extent(inst.part)).center();
        let entry = sums.entry(rig.segment_of(inst.id)).or_insert((0, 0.0, [0.0; 3]));
        entry.0 += 1;
        entry.1 += w;
        for k in 0..3 {
            entry.2[k] += c[k] * w;
        }
    }
    let mut out: Vec<BodyMass> = sums
        .into_iter()
        .map(|(segment, (n, mass, moment))| BodyMass {
            segment,
            name: segment
                .and_then(|s| rig.segment(s))
                .map(|s| s.name.clone())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| match segment {
                    Some(s) => format!("Body {}", s.0),
                    None => "Not rigged".into(),
                }),
            parts: n,
            mass_g: mass,
            centre: if mass > 0.0 { moment.map(|m| m / mass) } else { [0.0; 3] },
        })
        .collect();
    out.sort_by(|a, b| b.mass_g.total_cmp(&a.mass_g).then(a.segment.cmp(&b.segment)));
    out
}

/// One pose, weighed.
#[derive(Debug, Clone, PartialEq)]
pub struct PoseReport {
    pub name: String,
    pub balance: Balance,
    pub margin_mm: f32,
    /// World LDU.
    pub centre: [f32; 3],
    /// How far the centre of mass is from where it is unposed, in mm.
    pub shift_mm: f32,
    /// Saved joints that no longer land on the rig.
    pub lost: usize,
}

/// The model as built, and in every saved pose. `weigh` analyses a model
/// moved by a pose's transforms — the same analysis ANALYZE shows, so the
/// table and the panel agree.
pub fn compare(
    model: &Model,
    rig: &Rig,
    library: &PoseLibrary,
    weigh: &dyn Fn(&std::collections::HashMap<litor_model::PartInstanceId, litor_model::Transform>) -> crate::Analysis,
) -> Vec<PoseReport> {
    let rest = weigh(&Default::default());
    let mm = |a: [f32; 3], b: [f32; 3]| {
        let d = glam::Vec3::from(a) - glam::Vec3::from(b);
        // Sideways only: a centre that rises does not tip anything over.
        glam::Vec2::new(d.x, d.z).length() * crate::analyze::MM_PER_LDU
    };
    let mut out = vec![PoseReport {
        name: "As built".into(),
        balance: rest.balance,
        margin_mm: rest.balance_margin_mm,
        centre: rest.centre_of_mass,
        shift_mm: 0.0,
        lost: 0,
    }];
    for (index, saved) in library.poses.iter().enumerate() {
        let Some((pose, lost)) = library.load(index, rig) else { continue };
        let moved = crate::rig::pose_transforms(model, rig, &pose);
        let a = weigh(&moved);
        out.push(PoseReport {
            name: saved.name.clone(),
            balance: a.balance,
            margin_mm: a.balance_margin_mm,
            centre: a.centre_of_mass,
            shift_mm: mm(a.centre_of_mass, rest.centre_of_mass),
            lost,
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Extent, GridSize, Orientation, PartId, PartInstance, Pos, StepId};

    struct Parts;
    impl PartMetrics for Parts {
        fn extent(&self, _: PartId) -> Extent {
            GridSize::new(2, 3, 2).extent()
        }
        fn weight_g(&self, part: PartId) -> f32 {
            if part.0 == 1 { 3.0 } else { 1.0 }
        }
        fn has_top_studs(&self, _: PartId) -> bool {
            true
        }
    }

    #[test]
    fn without_a_rig_everything_is_one_unrigged_body_at_the_weighted_centre() {
        let mut m = Model::new();
        for (part, x) in [(0u16, 0), (1, 100)] {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(part), 4, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        }
        let b = bodies(&m, &Rig::default(), &Parts);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].name, "Not rigged");
        assert!((b[0].mass_g - 4.0).abs() < 1e-5);
        assert!((b[0].centre[0] - 75.0).abs() < 1e-3, "pulled toward the heavy part: {:?}", b[0].centre);
    }

    #[test]
    fn a_body_weighs_what_the_builder_set() {
        let mut m = Model::new();
        for (part, x) in [(0u16, 0), (1, 100)] {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(part), 4, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        }
        m.set_weight_override(PartId(0), Some(3.0));
        let b = bodies(&m, &Rig::default(), &Parts);
        assert!((b[0].mass_g - 6.0).abs() < 1e-5);
        assert!((b[0].centre[0] - 50.0).abs() < 1e-3, "now evenly weighted: {:?}", b[0].centre);
    }
}
