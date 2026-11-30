//! The world connectors of a few of the sample's parts, by id:
//! `cargo probe sockets_of 548 543`.
fn main() {
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    for arg in std::env::args().skip(1) {
        let id = litor_model::PartInstanceId(arg.parse().expect("an id"));
        let Some(inst) = model.get(id) else { continue };
        println!("#{} {} {}", id.0, catalog.designation(inst.part), catalog.description(inst.part));
        let local: Vec<litor_snap::LocalSocket> = <litor_parts::Catalog as litor_build::connect::PartConnectors>::connectors(catalog, inst.part);
        for s in litor_build::connect::world_sockets(inst, &local) {
            println!("   {:10} at {:7.2?} axis {:5.2?}", s.kind.label(), s.pos.to_array(), s.axis.to_array());
        }
    }
}
