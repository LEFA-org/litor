fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let _ = w.rig(&catalog); // warm the mesh cache
    let t = std::time::Instant::now();
    let m = litor_build::connect::mates(w.sockets());
    println!("mates {:?} ({})", t.elapsed(), m.len());
    let t = std::time::Instant::now();
    let i = litor_build::connect::insertions(w.model(), w.sockets(), &catalog);
    println!("insertions {:?} ({})", t.elapsed(), i.len());
    let t = std::time::Instant::now();
    let _ = w.rig(&catalog);
    println!("whole rig {:?}", t.elapsed());
}
