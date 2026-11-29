fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let mut counts: std::collections::HashMap<litor_model::PartId, usize> = Default::default();
    for inst in w.model().iter() {
        *counts.entry(inst.part).or_default() += 1;
    }
    let mut rows: Vec<_> = counts
        .into_iter()
        .map(|(id, n)| (n, catalog.designation(id).to_owned(), catalog.description(id).to_owned(), catalog.joint(id)))
        .collect();
    rows.sort_by_key(|(n, _, _, _)| std::cmp::Reverse(*n));

    const HINTS: [&str; 12] = [
        "clip", "bar", "ball", "socket", "hinge", "joint", "rotation", "handle",
        "pin", "axle", "towball", "turntable",
    ];
    println!("looks like a joint, not classified:");
    for (n, d, name, j) in &rows {
        let low = name.to_lowercase();
        if j.is_none() && HINTS.iter().any(|h| low.contains(h)) {
            println!("  {n:>4} x {d:<10} {name}");
        }
    }
    println!("\nclassified:");
    for (n, d, name, j) in &rows {
        if let Some(j) = j {
            println!("  {n:>4} x {d:<10} {:?}/{:?}  {name}", j.port, j.sex);
        }
    }
}
