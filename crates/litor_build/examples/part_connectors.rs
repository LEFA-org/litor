//! A part's connectors in part space, and its geometry's box:
//! `cargo probe part_connectors 85861 48729b`.
fn main() {
    let catalog = litor_parts::Catalog::shared();
    for designation in std::env::args().skip(1) {
        let Some(part) = catalog.find(&designation) else {
            println!("{designation}: not in the library");
            continue;
        };
        let (lo, hi) = catalog.mesh(part).bounds();
        println!("{designation} {} box {lo:.2?}..{hi:.2?}", catalog.description(part));
        for c in catalog.connectors(part).iter() {
            println!("   {:12} at {:7.2?} axis {:5.2?}", c.kind.label(), c.position.to_array(), c.axis.to_array());
        }
    }
}
