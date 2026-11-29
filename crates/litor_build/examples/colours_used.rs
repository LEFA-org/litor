//! Which colours the sample uses, by how many parts.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let mut counts: std::collections::HashMap<u16, usize> = Default::default();
    for i in w.model().iter() {
        *counts.entry(i.color).or_default() += 1;
    }
    let mut rows: Vec<_> = counts.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (code, n) in rows {
        let c = catalog.color(code);
        println!("  {n:>5}  code {code:<4} rgb {:?} alpha {} material {:?}", c.rgb, c.alpha, c.material);
    }
}
