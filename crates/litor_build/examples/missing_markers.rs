//! Where the sample says its missing parts belong.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    println!("{}", sample.status);
    for m in &sample.missing {
        println!(
            "  {:<10} colour {:<4} submodel {:<3} at {:6.0} {:6.0} {:6.0}",
            m.designation, m.color, m.submodel.0, m.at.x, m.at.y, m.at.z
        );
    }
}
