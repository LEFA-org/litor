//! Print the catalog's colour palette, group by group.
//!
//! `cargo run --release -p litor_parts --example colors`
//!
//! Values, names and grouping come straight from `LDConfig.ldr`; the LEGO
//! column is LEGO's own number and name for the colour, where the file
//! records one.

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let palette = catalog.palette();

    println!(
        "{} colours in {} groups ({})\n",
        palette.len(),
        catalog.color_groups().len(),
        if catalog.has_ldraw() { "LDConfig.ldr" } else { "built-in shortlist" }
    );

    for (group, count) in catalog.color_groups() {
        println!("{} ({count})", group.label());
        for color in palette.iter().filter(|c| c.group == group) {
            let [r, g, b] = color.rgb;
            let alpha = if color.alpha == 255 {
                String::new()
            } else {
                format!("  alpha {}", color.alpha)
            };
            let lego = match (color.legoid, &color.lego_name) {
                (Some(id), Some(name)) => format!("  LEGO {id} · {name}"),
                (Some(id), None) => format!("  LEGO {id}"),
                (None, Some(name)) => format!("  LEGO · {name}"),
                (None, None) => String::new(),
            };
            println!("  {:5}  #{r:02X}{g:02X}{b:02X}  {:<32}{alpha}{lego}", color.code, color.name);
        }
        println!();
    }
}
