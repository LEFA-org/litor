//! What a piece is made of, by the author's submodels, and which links cross
//! between those submodels inside the piece.
use std::collections::HashMap;

fn main() {
    let name = std::env::args().nth(1).unwrap_or_else(|| "submodel group 13".into());
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let me = rig.segments.iter().filter(|s| s.name == name).max_by_key(|s| s.parts.len()).unwrap();
    let sub = |id: litor_model::PartInstanceId| model.get(id).and_then(|i| model.submodel(i.submodel)).map(|s| s.name.clone()).unwrap_or_default();
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let mut by_sub: HashMap<String, usize> = HashMap::new();
    for p in &me.parts { *by_sub.entry(sub(*p)).or_default() += 1; }
    let mut rows: Vec<_> = by_sub.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    println!("{} ({} parts) is made of:", me.name, me.parts.len());
    for (s, n) in &rows { println!("  {n:>4}  {s}"); }
    let mine: std::collections::HashSet<_> = me.parts.iter().copied().collect();
    println!("\nlinks inside the piece that cross between submodels:");
    for l in &rig.links {
        if !mine.contains(&l.parts.0) || !mine.contains(&l.parts.1) { continue; }
        if !matches!(l.verdict, litor_build::rig::LinkVerdict::Rigid | litor_build::rig::LinkVerdict::Inferred) { continue; }
        let (a, b) = (sub(l.parts.0), sub(l.parts.1));
        if a == b { continue; }
        println!("  {:<24} {:<32} {} [{}]  <->  {} [{}]", l.kind.label(), l.verdict.label(), desc(l.parts.0), a, desc(l.parts.1), b);
    }
}
