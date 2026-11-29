//! What the sample is built out of, by part.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let mut count: std::collections::HashMap<litor_model::PartId, usize> = Default::default();
    for inst in w.model().iter() {
        *count.entry(inst.part).or_default() += 1;
    }
    let mut rows: Vec<_> = count
        .into_iter()
        .map(|(id, n)| (n, catalog.designation(id).to_owned(), catalog.description(id).to_owned()))
        .collect();
    rows.sort_by_key(|(n, _, _)| std::cmp::Reverse(*n));
    let needle: Vec<String> = std::env::args().skip(1).map(|s| s.to_lowercase()).collect();
    for (n, d, name) in &rows {
        if needle.is_empty() || needle.iter().any(|k| name.to_lowercase().contains(k)) {
            println!("{n:>5}  {d:<12} {name}");
        }
    }
}
