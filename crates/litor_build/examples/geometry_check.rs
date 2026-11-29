//! Every distinct part in the sample against what the catalog says it is:
//! triangles, the box its geometry occupies, the box its footprint claims,
//! and how far apart those two are. A part whose mesh is far bigger than its
//! footprint swallows its neighbours; one far smaller is a part that failed
//! to load properly.
use std::collections::HashMap;

use litor_build::rig::PartShapes;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();

    let mut counts: HashMap<litor_model::PartId, (usize, HashMap<u16, usize>)> = HashMap::new();
    for i in model.iter() {
        let e = counts.entry(i.part).or_default();
        e.0 += 1;
        *e.1.entry(i.color).or_default() += 1;
    }

    let mut rows: Vec<(f32, String)> = Vec::new();
    for (part, (n, colors)) in counts {
        let mesh = catalog.mesh(part);
        let (lo, hi) = catalog.mesh_box(part);
        let span = (hi - lo).abs();
        let mesh_volume = (span.x * span.y * span.z).max(1.0);
        let extent = catalog.size(part).extent();
        let (flo, fhi) = (extent.local_min(), extent.local_max());
        let foot = glam::Vec3::new(
            (fhi.x - flo.x) as f32,
            (fhi.y - flo.y) as f32,
            (fhi.z - flo.z) as f32,
        );
        let foot_volume = (foot.x * foot.y * foot.z).max(1.0);
        let ratio = mesh_volume / foot_volume;
        // Colours, and whether each is in the palette at all.
        let mut cs: Vec<String> = colors
            .iter()
            .map(|(code, k)| {
                let c = catalog.color(*code);
                format!("{code}×{k}{}", if c.code == *code { "" } else { " UNKNOWN" })
            })
            .collect();
        cs.sort();
        rows.push((
            ratio,
            format!(
                "{ratio:6.2}  {:>4}×  {:<10} {:<58} tris {:>6}  mesh {:>5.0}×{:>5.0}×{:>5.0}  foot {:>4.0}×{:>4.0}×{:>4.0}  [{}]",
                n,
                catalog.designation(part),
                catalog.description(part),
                mesh.indices.len() / 3,
                span.x, span.y, span.z,
                foot.x, foot.y, foot.z,
                cs.join(" ")
            ),
        ));
    }
    rows.sort_by(|a, b| b.0.total_cmp(&a.0));
    println!("mesh box against footprint, biggest ratio first:");
    for (_, r) in rows.iter().take(14) {
        println!("  {r}");
    }
    println!("\n  ... smallest:");
    for (_, r) in rows.iter().rev().take(10) {
        println!("  {r}");
    }
}
