//! The joints holding the waist pieces, with pivot and axis.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let d = |id: litor_model::PartInstanceId| {
        model.get(id).map(|i| format!("{} #{}", catalog.designation(i.part), id.0)).unwrap_or_default()
    };
    for j in &rig.joints {
        let child = rig.segment(j.child).unwrap();
        if !(400.0..600.0).contains(&j.pivot.y) {
            continue;
        }
        println!(
            "piece#{:<3} {:<30} {:<12} pivot {:5.0} {:5.0} {:5.0}  axis {:5.2} {:5.2} {:5.2}  moves {:>3}  [{} | {}]",
            child.id.0, child.name, j.port.label(),
            j.pivot.x, j.pivot.y, j.pivot.z,
            j.axis.x, j.axis.y, j.axis.z,
            rig.moved_by(j.id).len(),
            d(j.parts.0), d(j.parts.1)
        );
    }
}
