//! Everything the rig decided about the parts of the biggest joint: what each
//! side is, and every link of the two parts that make it.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let asked: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    for id in &asked {
        let part = litor_model::PartInstanceId(*id);
        let seg = |s| rig.segment(s).map(|s| format!("{} ({} parts)", s.name, s.parts.len())).unwrap_or_default();
        println!("{} — in segment {}", desc(part), rig.segment_of(part).map(seg).unwrap_or_default());
        for l in rig.links_of(part) {
            let other = if l.parts.0 == part { l.parts.1 } else { l.parts.0 };
            println!("      {:<24} {:<28} {}", l.kind.label(), l.verdict.label(), desc(other));
        }
    }
    if !asked.is_empty() {
        return;
    }
    let mut joints: Vec<_> = rig.joints.iter().map(|j| (rig.moved_by(j.id).len(), j)).collect();
    joints.sort_by_key(|j| std::cmp::Reverse(j.0));
    for (moves, j) in joints.iter().take(4) {
        let seg = |s| rig.segment(s).map(|s| format!("{} ({} parts)", s.name, s.parts.len())).unwrap_or_default();
        println!("\njoint {:?} moves {moves}: parent {} / child {}", j.port, seg(j.parent), seg(j.child));
        for part in [j.parts.0, j.parts.1] {
            println!("  {} — in segment {}", desc(part), rig.segment_of(part).map(seg).unwrap_or_default());
            for l in rig.links_of(part) {
                let other = if l.parts.0 == part { l.parts.1 } else { l.parts.0 };
                println!("      {:<24} {:<28} {}", l.kind.label(), l.verdict.label(), desc(other));
            }
        }
    }
}
