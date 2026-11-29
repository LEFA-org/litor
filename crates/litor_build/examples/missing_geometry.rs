//! Which parts in the sample have no geometry to draw.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    println!("{}\n", sample.status);
    let w = sample.workspace;

    let mut kinds: std::collections::HashMap<String, (usize, usize)> = Default::default();
    let mut empty: std::collections::HashMap<String, usize> = Default::default();
    for inst in w.model().iter() {
        let source = catalog.source(inst.part);
        let key = match &source {
            litor_parts::Source::Ldraw { .. } => "ldraw".to_string(),
            litor_parts::Source::Procedural => "procedural".to_string(),
            litor_parts::Source::Rejected { reason, .. } => format!("rejected: {reason}"),
        };
        let slot = kinds.entry(key).or_default();
        slot.0 += 1;
        if catalog.mesh(inst.part).indices.is_empty() {
            slot.1 += 1;
            *empty.entry(catalog.designation(inst.part).to_owned()).or_default() += 1;
        }
    }
    let mut rows: Vec<_> = kinds.into_iter().collect();
    rows.sort_by_key(|(_, v)| std::cmp::Reverse(v.0));
    for (k, (n, blank)) in rows {
        println!("{n:>6}  {k}   ({blank} with no triangles)");
    }
    let mut blanks: Vec<_> = empty.into_iter().collect();
    blanks.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    println!("\nparts with no triangles:");
    for (d, n) in blanks.iter().take(20) {
        println!("  {n:>4} x {d}  — {}", catalog.description(catalog.find_redirecting(d).unwrap()));
    }
    println!("  {} distinct", blanks.len());

    // A part whose geometry is far smaller than its declared footprint has
    // lost a subfile somewhere.
    let mut seen = std::collections::HashSet::new();
    let mut shrunk: Vec<(f32, String, usize)> = Vec::new();
    let mut counts: std::collections::HashMap<litor_model::PartId, usize> = Default::default();
    for inst in w.model().iter() {
        *counts.entry(inst.part).or_default() += 1;
    }
    for (id, n) in counts {
        if !seen.insert(id) {
            continue;
        }
        let e = catalog.size(id).extent();
        let want = (e.x as f32) * (e.y as f32) * (e.z as f32);
        let (lo, hi) = catalog.mesh(id).bounds();
        let got = (hi[0] - lo[0]) * (hi[1] - lo[1]).max(1.0) * (hi[2] - lo[2]);
        if want > 0.0 && got / want < 0.25 {
            shrunk.push((got / want, catalog.designation(id).to_owned(), n));
        }
    }
    shrunk.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap());
    println!("\nparts whose geometry is much smaller than their footprint:");
    for (ratio, d, n) in shrunk.iter().take(15) {
        let id = catalog.find_redirecting(d).unwrap();
        println!("  {ratio:.2}  {n:>4} x {d:<10} {}", catalog.description(id));
    }
    println!("  {} distinct", shrunk.len());
}
