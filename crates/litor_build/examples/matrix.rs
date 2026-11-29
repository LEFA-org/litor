//! Each of the author's assemblies against the pieces its parts ended up in.
//! An assembly spread over pieces that no joint separates, or a piece mixing
//! assemblies, is a grouping to look at.
use std::collections::{BTreeMap, HashMap};

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let mut by_sub: BTreeMap<String, HashMap<litor_build::rig::SegmentId, usize>> = BTreeMap::new();
    for i in model.iter() {
        let name = model.submodel(i.submodel).map(|s| format!("{} (#{})", s.name, i.submodel.0)).unwrap_or_default();
        let seg = rig.segment_of(i.id).unwrap();
        *by_sub.entry(name).or_default().entry(seg).or_default() += 1;
    }
    for (name, pieces) in by_sub {
        let mut v: Vec<_> = pieces.into_iter().collect();
        v.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        let cells: Vec<String> = v.iter().map(|(s, n)| {
            let seg = rig.segment(*s).unwrap();
            format!("{n} in piece#{} '{}'({})", s.0, seg.name, seg.parts.len())
        }).collect();
        println!("{name:<36} {}", cells.join(" · "));
    }
}
