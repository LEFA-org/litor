//! Every link of one joint family, with its verdict — for checking a threshold
//! against the parts it is applied to.
use litor_build::rig::LinkKind;

fn main() {
    let family = std::env::args().nth(1).unwrap_or_else(|| "click hinge".into());
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let rig = w.rig(&catalog);
    let model = w.model();
    let name = |id: litor_model::PartInstanceId| {
        model.get(id).map(|i| catalog.designation(i.part).to_owned()).unwrap_or_default()
    };
    for l in &rig.links {
        let LinkKind::Port(p) = l.kind else { continue };
        if p.label() != family {
            continue;
        }
        println!(
            "  {:<32} depth {:>6}  {} #{} <-> {} #{}",
            l.verdict.label(),
            l.depth.map_or("-".into(), |d| format!("{d:.2}")),
            name(l.parts.0),
            l.parts.0 .0,
            name(l.parts.1),
            l.parts.1 .0
        );
    }
}
