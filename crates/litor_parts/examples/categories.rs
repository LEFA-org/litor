//! Print the catalog's category table.
//!
//! `cargo run --release -p litor_parts --example categories`
//!
//! Useful for comparing against BrickLink's own list — which is the one thing
//! this cannot be derived from, because the names here are LDraw's.

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let categories = catalog.categories();

    println!(
        "{} parts in {} categories ({})\n",
        catalog.len(),
        categories.len(),
        if catalog.has_ldraw() { "LDraw library" } else { "procedural fallback" }
    );

    let mut by_size: Vec<_> = categories.iter().collect();
    by_size.sort_by_key(|info| std::cmp::Reverse(info.parts));

    for info in by_size {
        println!("  {:6}  {}", info.parts, info.name);
    }
}
