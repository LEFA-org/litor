//! What auto-rigging is not sure about, on the shipped sample.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let rig = w.rig(&catalog);
    let c = rig.check;
    println!("{} pieces, {} joints", rig.segments.len(), rig.joints.len());
    println!("  welded shut : {}", c.welded_shut);
    println!("  doubled     : {}", c.doubled);
    println!("  loops       : {}", c.loops);
    println!("  roots       : {}", c.roots);
    println!("  islands     : {} ({} parts)", c.islands, c.island_parts);
    println!("  rejected    : {}  (joint parts that meet without inserting)", c.rejected);
    println!("  unseated    : {}  (a free ball beside its only free socket)", c.unseated);
    println!("  locked      : {}  (joint also held rigidly)", c.locked);
    println!("  inferred    : {} attachments, {} parts", c.inferred, c.inferred_parts);
    println!("  clean       : {}", c.is_clean());
    let mut sizes: Vec<usize> = rig.segments.iter().map(|s| s.parts.len()).collect();
    sizes.sort_unstable_by(|a, b| b.cmp(a));
    println!("  biggest pieces: {:?}", &sizes[..sizes.len().min(14)]);

    // Contact attachments: which pieces were joined by nothing but touching.
    let inferred: Vec<_> = rig
        .links
        .iter()
        .filter(|l| l.verdict == litor_build::rig::LinkVerdict::Inferred)
        .collect();
    let model = w.model();
    let name = |id| model.get(id).map(|i| catalog.description(i.part).to_owned()).unwrap_or_default();
    let mut by_name: std::collections::HashMap<String, usize> = Default::default();
    for l in &inferred {
        *by_name.entry(format!("{}  <->  {}", name(l.parts.0), name(l.parts.1))).or_default() += 1;
    }
    let mut rows: Vec<_> = by_name.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    println!("\nmost common contact attachments:");
    for (n, c) in rows.iter().take(12) {
        println!("  {c:>3} x {n}");
    }
    let shallow: Vec<_> = rig.links.iter().filter(|l| l.verdict == litor_build::rig::LinkVerdict::Shallow).collect();
    println!("\nrejected joint candidates (depth):");
    for l in shallow.iter().take(12) {
        println!("  {:6.2}  {} <-> {}", l.depth.unwrap_or(0.0), name(l.parts.0), name(l.parts.1));
    }
}
