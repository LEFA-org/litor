//! Every connector mate and joint candidate touching a submodel's parts, with
//! its verdict — for a submodel that ended up somewhere it should not have.
fn main() {
    let want: u32 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(13);
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let sub = |id: litor_model::PartInstanceId| model.get(id).map(|i| i.submodel.0).unwrap_or(0);
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{} [sub {}]", catalog.description(i.part), id.0, i.submodel.0)).unwrap_or_default();
    println!("connector mates crossing out of submodel {want}:");
    for m in litor_build::connect::mates(w.sockets()) {
        let (a, b) = (sub(m.male.0) == want, sub(m.female.0) == want);
        if a == b { continue; }
        println!("  {:<10} {:<9} {} -> {}  off {:.2} along {:.1} align {:.2}", format!("{:?}", m.verdict), m.male.1.label(), desc(m.male.0), desc(m.female.0), m.distance, m.along, m.alignment);
    }
    println!("joint / other links crossing out:");
    for l in &rig.links {
        let (a, b) = (sub(l.parts.0) == want, sub(l.parts.1) == want);
        if a == b { continue; }
        println!("  {:<24} {:<30} {} <-> {}", l.kind.label(), l.verdict.label(), desc(l.parts.0), desc(l.parts.1));
    }
    println!("technic parts inside:");
    for i in model.iter().filter(|i| i.submodel.0 == want) {
        let d = catalog.description(i.part);
        if d.contains("Technic") || d.contains("Pin") || d.contains("Axle") {
            println!("  {}", desc(i.id));
        }
    }
}
