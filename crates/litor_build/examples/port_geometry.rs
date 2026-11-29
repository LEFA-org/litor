//! Where a ball, a socket, a clip and a bar actually *are* on their parts.
//!
//! The library does not draw these as primitives — `litor_snap::mating` has
//! the counts — so promoting them to connectors means finding the feature in
//! the part's own geometry. Before choosing a rule, this measures the
//! candidates against the joints the rig already found, which are known-good
//! answers: for every ball joint in the sample, the rig knows where it turns,
//! and a rule that puts the connector there is right.
use std::collections::HashMap;

use litor_build::rig::PartShapes;
use litor_parts::joints::Port;

/// Candidate: the centre of the part's mesh box.
fn box_centre(catalog: &litor_parts::Catalog, part: litor_model::PartId) -> glam::Vec3 {
    let (lo, hi) = catalog.mesh_box(part);
    (lo + hi) * 0.5
}

/// Candidate: the extreme surface point along a direction, in part space.
fn extremity(
    catalog: &litor_parts::Catalog,
    part: litor_model::PartId,
    dir: glam::Vec3,
) -> glam::Vec3 {
    catalog
        .surface(part)
        .into_iter()
        .max_by(|a, b| a.dot(dir).total_cmp(&b.dot(dir)))
        .unwrap_or(glam::Vec3::ZERO)
}

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);

    // Per part type, how far each candidate lands from where the rig says the
    // joint is. A rule is only worth having if it is *consistently* close.
    let mut by_part: HashMap<String, Vec<(f32, f32, f32)>> = HashMap::new();

    for joint in &rig.joints {
        for id in [joint.parts.0, joint.parts.1] {
            let Some(inst) = model.get(id) else { continue };
            let Some(p) = catalog.joint(inst.part) else { continue };
            if !matches!(p.port, Port::Ball | Port::Socket | Port::Clip | Port::Bar) {
                continue;
            }
            let matrix = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
            let inverse = matrix.inverse();
            // The pivot in the part's own frame: that is what a connector
            // position would have to be, since it is stored per part.
            let local_pivot = inverse.transform_point3(joint.pivot);

            let centre = box_centre(&catalog, inst.part);
            // Toward the pivot, which is the direction the feature faces.
            let dir = (local_pivot - centre).normalize_or(glam::Vec3::Y);
            let tip = extremity(&catalog, inst.part, dir);
            // Halfway between the centre and the tip: for a ball on a stalk
            // the feature sits out there but not at the very surface.
            let half = (centre + tip) * 0.5;

            by_part
                .entry(format!("{:<8} {}", catalog.designation(inst.part), p.port.label()))
                .or_default()
                .push((
                    centre.distance(local_pivot),
                    tip.distance(local_pivot),
                    half.distance(local_pivot),
                ));
        }
    }

    println!(
        "{:<22} {:>4}   {:>18} {:>18} {:>18}",
        "part", "n", "box centre", "extremity", "halfway"
    );
    println!("{:<22} {:>4}   {:>18} {:>18} {:>18}", "", "", "mean / spread", "mean / spread", "mean / spread");
    let mut rows: Vec<_> = by_part.into_iter().collect();
    rows.sort_by(|a, b| a.0.cmp(&b.0));
    let stat = |v: &[f32]| {
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let spread = v.iter().fold(0.0f32, |acc, x| acc.max((x - mean).abs()));
        format!("{mean:6.1} / {spread:5.1}")
    };
    for (part, rows) in rows {
        let c: Vec<f32> = rows.iter().map(|r| r.0).collect();
        let t: Vec<f32> = rows.iter().map(|r| r.1).collect();
        let h: Vec<f32> = rows.iter().map(|r| r.2).collect();
        println!(
            "{part:<22} {:>4}   {:>18} {:>18} {:>18}",
            rows.len(),
            stat(&c),
            stat(&t),
            stat(&h)
        );
    }
}
