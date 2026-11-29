//! How many parts of the sample run into each other, and why — the numbers
//! behind the collision overlay.
fn main() {
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let ws = sample.workspace;
    let t = std::time::Instant::now();
    let relations = ws.relations();
    let collisions = ws.collisions(catalog, &Default::default());
    println!("{} parts, {} relations ({} confirmed), {} collisions in {:?}",
        ws.model().len(),
        relations.len(),
        relations.iter().filter(|r| r.state == litor_build::connect::RelationState::Confirmed).count(),
        collisions.len(),
        t.elapsed());
    let mut depths: Vec<f32> = collisions.iter().map(|c| c.depth).collect();
    depths.sort_by(f32::total_cmp);
    if !depths.is_empty() {
        println!("depth min {:.2} median {:.2} max {:.2}", depths[0], depths[depths.len() / 2], depths[depths.len() - 1]);
    }
    let rig = ws.rig(catalog);
    let linked: std::collections::HashSet<_> = rig
        .links
        .iter()
        .filter(|l| litor_build::select::is_confirmed(l.verdict) || std::env::var("ANY").is_ok())
        .map(|l| if l.parts.0 < l.parts.1 { l.parts } else { (l.parts.1, l.parts.0) })
        .collect();
    let near: std::collections::HashSet<_> = relations.iter().map(|r| r.parts).collect();
    let rest: Vec<_> = collisions
        .iter()
        .filter(|c| !linked.contains(&c.parts) && (std::env::var("ANY").is_err() || !near.contains(&c.parts)))
        .collect();
    let deep = rest.iter().filter(|c| c.depth > 4.0).count();
    println!("after rig links: {} ({} deeper than 4 LDU)", rest.len(), deep);
    for c in rest.iter().filter(|c| c.depth > 4.0).take(8) {
        let name = |id| ws.model().get(id).map(|i| catalog.designation(i.part).to_owned()).unwrap_or_default();
        println!("  {} x {}: {}", name(c.parts.0), name(c.parts.1), c.reason);
    }
}
