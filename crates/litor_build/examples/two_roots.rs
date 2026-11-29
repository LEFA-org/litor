//! Why does the sample come out with two roots? Report whether the second
//! root's subtree touches the first one's at all, and where.
use litor_build::rig::PartShapes;
use std::collections::HashSet;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    println!("{} segments, {} joints, {} roots", rig.segments.len(), rig.joints.len(), rig.roots.len());

    // Everything under each root.
    let mut trees: Vec<HashSet<litor_model::PartInstanceId>> = Vec::new();
    for root in &rig.roots {
        let mut parts = HashSet::new();
        let mut stack = vec![*root];
        while let Some(s) = stack.pop() {
            if let Some(seg) = rig.segment(s) {
                parts.extend(seg.parts.iter().copied());
            }
            for joint in rig.children_of(s) {
                if let Some(j) = rig.joint(*joint) {
                    stack.push(j.child);
                }
            }
        }
        trees.push(parts);
    }
    for (n, t) in trees.iter().enumerate() {
        println!("  tree {n}: {} parts", t.len());
    }
    if trees.len() < 2 {
        return;
    }

    let boxes: std::collections::HashMap<_, _> = model
        .iter()
        .map(|i| {
            let (lo, hi) = catalog.mesh_box(i.part);
            let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
            let (lo, hi) = (lo.min(hi), lo.max(hi));
            let mut min = glam::Vec3::splat(f32::INFINITY);
            let mut max = glam::Vec3::splat(f32::NEG_INFINITY);
            for k in 0..8 {
                let c = m.transform_point3(glam::vec3(
                    if k & 1 == 0 { lo.x } else { hi.x },
                    if k & 2 == 0 { lo.y } else { hi.y },
                    if k & 4 == 0 { lo.z } else { hi.z },
                ));
                min = min.min(c);
                max = max.max(c);
            }
            (i.id, (min, max, i.part))
        })
        .collect();

    let mut closest: Option<(f32, litor_model::PartInstanceId, litor_model::PartInstanceId)> = None;
    let mut overlapping = 0usize;
    for a in &trees[0] {
        let (amin, amax, _) = boxes[a];
        for b in &trees[1] {
            let (bmin, bmax, _) = boxes[b];
            let gap = (0..3)
                .map(|d| (amin[d] - bmax[d]).max(bmin[d] - amax[d]).max(0.0))
                .fold(0.0f32, f32::max);
            if gap <= 0.0 {
                overlapping += 1;
            }
            if closest.is_none_or(|(g, _, _)| gap < g) {
                closest = Some((gap, *a, *b));
            }
        }
    }
    println!("  part boxes of tree 0 overlapping tree 1: {overlapping}");
    if let Some((gap, a, b)) = closest {
        println!(
            "  closest: {} and {} — {gap:.1} LDU apart",
            catalog.designation(boxes[&a].2),
            catalog.designation(boxes[&b].2),
        );
    }
}
