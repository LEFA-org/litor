//! Which colours the sample uses, by how many parts.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let w = litor_build::demo::sample(&catalog).workspace;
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
