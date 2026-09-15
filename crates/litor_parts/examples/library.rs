//! What the catalog found, and where.
//!
//! `cargo run --release -p litor_parts --example library`

fn main() {
    let c = litor_parts::Catalog::with_default_ldraw();
    println!("ldraw       {:?}", litor_parts::default_ldraw_path());
    println!("extras      {:?}", litor_parts::extra_ldraw_paths());
    println!("catalog     {} parts", c.len());
    println!("unofficial  {}", c.unofficial_count());
    println!("categories  {}", c.categories().len());
    println!("availability {} parts", c.availability_len());
    println!("colours     {} unmapped, {} cross-referenced", c.unmapped_colors(), c.cross_referenced());
    println!("xref table  {:?}", litor_parts::availability::CrossReference::default_path());
    for name in ["5414", "bl_7826", "3001", "bl_7510"] {
        println!(
            "  {name:<10} {}",
            match c.find_redirecting(name) {
                Some(id) => format!("{} ({})", c.description(id), if c.is_unofficial(id) { "unofficial" } else { "official" }),
                None => "not found".into(),
            }
        );
    }
}
