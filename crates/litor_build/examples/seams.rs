//! Pieces of the rig that mix two of the author's assemblies through a
//! contact, with the contacts: the shape of every grouping worth doubting.
use std::collections::HashMap;
use litor_build::rig::LinkVerdict;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let sub = |id: litor_model::PartInstanceId| model.get(id).map(|i| i.submodel.0).unwrap_or(0);
    let subname = |id: u32| model.submodel(litor_model::SubmodelId(id)).map(|s| s.name.clone()).unwrap_or_default();
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let mut n = 0;
    for l in &rig.links {
        if !matches!(l.verdict, LinkVerdict::Inferred | LinkVerdict::Touching) { continue; }
        let (a, b) = (sub(l.parts.0), sub(l.parts.1));
        if a == b || rig.segment_of(l.parts.0) != rig.segment_of(l.parts.1) { continue; }
        n += 1;
        println!("{:<28} {} [{}]  <->  {} [{}]", l.verdict.label(), desc(l.parts.0), subname(a), desc(l.parts.1), subname(b));
    }
    println!("{n} cross-assembly contacts inside pieces");
    let mut mixed: HashMap<litor_build::rig::SegmentId, HashMap<u32, usize>> = HashMap::new();
    for i in model.iter() { *mixed.entry(rig.segment_of(i.id).unwrap()).or_default().entry(i.submodel.0).or_default() += 1; }
    for (seg, subs) in mixed { if subs.len() > 1 { let s = rig.segment(seg).unwrap(); let mut v: Vec<_> = subs.into_iter().map(|(k, n)| format!("{}:{n}", subname(k))).collect(); v.sort(); println!("piece '{}' ({}) mixes {}", s.name, s.parts.len(), v.join(" · ")); } }
}
