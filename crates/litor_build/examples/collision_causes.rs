//! The sample's collisions as the app shows them (rig joints exempt), one
//! line a pair, and which parts they are between most often — the numbers a
//! false positive is hunted with. `ALL=1` lists every pair.
use std::collections::HashMap;

fn main() {
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let ws = sample.workspace;
    let rig = ws.rig(catalog);
    let exempt: std::collections::HashSet<_> = rig
        .links
        .iter()
        .filter(|l| litor_build::select::is_confirmed(l.verdict))
        .map(|l| litor_build::rig::pair(l.parts.0, l.parts.1))
        .collect();
    let t = std::time::Instant::now();
    let collisions = ws.collisions(catalog, &exempt);
    let took = t.elapsed();
    let relations: HashMap<_, _> = ws.relations().into_iter().map(|r| (r.parts, r)).collect();
    let links: HashMap<_, _> = rig.links.iter().map(|l| (litor_build::rig::pair(l.parts.0, l.parts.1), l)).collect();
    println!("{} collisions in {took:?} ({} rig pairs exempt)", collisions.len(), exempt.len());
    let name = |id| {
        ws.model()
            .get(id)
            .map(|i| format!("{} {}", catalog.designation(i.part), catalog.description(i.part)))
            .unwrap_or_default()
    };
    let mut by_part: HashMap<String, usize> = HashMap::new();
    let mut by_pair: HashMap<(String, String), usize> = HashMap::new();
    for c in &collisions {
        let (a, b) = (name(c.parts.0), name(c.parts.1));
        *by_part.entry(a.clone()).or_default() += 1;
        *by_part.entry(b.clone()).or_default() += 1;
        let key = if a <= b { (a.clone(), b.clone()) } else { (b.clone(), a.clone()) };
        *by_pair.entry(key).or_default() += 1;
        if std::env::var("ALL").is_ok() {
            let rel = relations.get(&c.parts).map(|r| r.explain()).unwrap_or_default();
            let link = links.get(&c.parts).map(|l| format!("{} {}", l.kind.label(), l.verdict.label())).unwrap_or_default();
            println!("{:>5} {:>5} {:5.1}  {a}  x  {b}  [{rel}] [{link}]", c.parts.0 .0, c.parts.1 .0, c.depth);
        }
    }
    let mut parts: Vec<_> = by_part.into_iter().collect();
    parts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    println!("\nby part:");
    for (p, n) in parts.iter().take(40) {
        println!("{n:>5}  {p}");
    }
    let mut pairs: Vec<_> = by_pair.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    println!("\nby pair:");
    for ((a, b), n) in pairs.iter().take(40) {
        println!("{n:>5}  {a}  x  {b}");
    }
}
