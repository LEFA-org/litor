//! How many unmated studs are found inside another part, and between which.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let t = std::time::Instant::now();
    let found = litor_build::connect::insertions(w.model(), w.sockets(), &catalog);
    println!("{} insertions in {:?}", found.len(), t.elapsed());
    let model = w.model();
    let desc = |id| model.get(id).map(|i| catalog.description(i.part).to_owned()).unwrap_or_default();
    let mut rows: std::collections::HashMap<String, usize> = Default::default();
    for f in &found {
        *rows.entry(format!("{}  ->  {}", desc(f.stud), desc(f.into))).or_default() += 1;
    }
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (r, c) in rows.iter().take(30) {
        println!("  {c:>4}  {r}");
    }
    let pairs: std::collections::HashSet<_> = found.iter().map(|f| (f.stud.min(f.into), f.stud.max(f.into))).collect();
    println!("distinct part pairs: {}", pairs.len());
}
