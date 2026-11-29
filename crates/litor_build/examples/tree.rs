//! The rig as a tree: every piece over 5 parts, indented under the joint that
//! carries it, with the two parts that joint is made of.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let d = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.designation(i.part), id.0)).unwrap_or_default();
    for (seg, depth, via) in rig.tree() {
        let s = rig.segment(seg).unwrap();
        let carried = via.map_or(0, |j| rig.moved_by(j).len());
        if carried < 6 && via.is_some() {
            continue;
        }
        let how = via.and_then(|j| rig.joint(j)).map_or(String::new(), |j| format!("{} [{} | {}]", j.port.label(), d(j.parts.0), d(j.parts.1)));
        println!("{}{} ({} parts, carries {}) {}", "  ".repeat(depth), s.name, s.parts.len(), carried, how);
    }
}
