fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let w = litor_build::demo::sample(&catalog).workspace;
    let model = w.model();
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{} [sub {}]", catalog.description(i.part), id.0, i.submodel.0)).unwrap_or_default();
    let s = w.seatings();
    println!("{} seatable parts", s.len());
    for x in &s { println!("  move {:5.2} {:5.2} {:5.2} ({} agree)  {}", x.by.x, x.by.y, x.by.z, x.agreeing, desc(x.part)); }
}
