//! The pin joints the rig made, what each moves, and whether the same two
//! parts are joined by more than one pin.
use std::collections::HashMap;

use litor_build::rig::{LinkKind, LinkVerdict};

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let desc = |id| model.get(id).map(|i| catalog.description(i.part).to_owned()).unwrap_or_default();
    let turning = litor_build::connect::turning_pairs(w.sockets());
    let mut per_pair: HashMap<_, usize> = HashMap::new();
    for t in &turning {
        *per_pair.entry((t.held.min(t.moves), t.held.max(t.moves))).or_default() += 1;
    }
    println!("turning pairs {} (distinct part pairs {})", turning.len(), per_pair.len());
    for l in rig.links.iter().filter(|l| l.kind == LinkKind::Turning) {
        let j = rig.joints.iter().find(|j| (j.parts.0.min(j.parts.1), j.parts.0.max(j.parts.1)) == l.parts);
        println!(
            "  {:<8} moves {:>4}  {}  <->  {}",
            format!("{:?}", l.verdict),
            j.map_or(0, |j| rig.moved_by(j.id).len()),
            desc(l.parts.0),
            desc(l.parts.1)
        );
    }
    let _ = LinkVerdict::Joint;
}
