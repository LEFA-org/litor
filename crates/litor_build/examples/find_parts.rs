//! Parts whose description matches a word, with the piece each is in.
fn main() {
    let word = std::env::args().nth(1).unwrap_or_else(|| "Claw".into()).to_lowercase();
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    for i in model.iter() {
        let d = catalog.description(i.part);
        if !d.to_lowercase().contains(&word) {
            continue;
        }
        let seg = rig.segment_of(i.id).and_then(|s| rig.segment(s));
        println!(
            "  {:<10} {:<52} #{:<5} colour {:<4} [{}]  piece#{} '{}'({})",
            catalog.designation(i.part),
            d,
            i.id.0,
            i.color,
            model.submodel(i.submodel).map(|s| s.name.clone()).unwrap_or_default(),
            seg.map_or(0, |s| s.id.0),
            seg.map(|s| s.name.clone()).unwrap_or_default(),
            seg.map_or(0, |s| s.parts.len())
        );
    }
}
