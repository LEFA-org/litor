//! Links that join a submodel's parts to parts outside it, and what they are.
use litor_build::rig::LinkVerdict;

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
    for l in &rig.links {
        let (a, b) = (sub(l.parts.0) == want, sub(l.parts.1) == want);
        if a == b || !matches!(l.verdict, LinkVerdict::Rigid | LinkVerdict::Inferred | LinkVerdict::Touching | LinkVerdict::Joint) { continue; }
        let piece = |p| rig.segment_of(p).map(|s| s.0).unwrap_or(999);
        println!("{:<24} {:<28} {}  <->  {}   pieces {} / {}", l.kind.label(), l.verdict.label(), desc(l.parts.0), desc(l.parts.1), piece(l.parts.0), piece(l.parts.1));
    }
    // Single-part pieces of this submodel.
    for s in rig.segments.iter().filter(|s| s.parts.len() == 1 && sub(s.parts[0]) == want) {
        println!("alone: {}", desc(s.parts[0]));
        for l in rig.links_of(s.parts[0]) {
            let o = if l.parts.0 == s.parts[0] { l.parts.1 } else { l.parts.0 };
            println!("     {:<22} {:<28} {}", l.kind.label(), l.verdict.label(), desc(o));
        }
    }
}
