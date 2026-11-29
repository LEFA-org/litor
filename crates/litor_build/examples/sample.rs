//! What the shipped sample costs to open, and what it cannot find.
//!
//! `cargo run --release -p litor_build --example sample`

fn main() {
    let t = std::time::Instant::now();
    let catalog = litor_parts::Catalog::with_default_ldraw();
    println!("catalog        {:?}", t.elapsed());

    let path = litor_build::demo::sample_path().expect("assets/samples");
    let t0 = std::time::Instant::now();
    let imported = litor_io::read(&path).unwrap();
    println!("read           {:?}", t0.elapsed());
    // With the parts the file carries itself, as the app opens it.
    let catalog = litor_build::import::catalog_for(&catalog, &imported).map_or(catalog, |(c, _)| c);

    let t1 = std::time::Instant::now();
    let mut w = litor_build::Workspace::new();
    let report = litor_build::import::into_workspace(&mut w, &catalog, &imported);
    println!("into_workspace {:?}", t1.elapsed());

    let t2 = std::time::Instant::now();
    let parts: std::collections::HashSet<_> = w.model().iter().map(|i| i.part).collect();
    for id in &parts {
        let _ = catalog.mesh(*id);
    }
    println!("meshes         {:?} for {} distinct parts", t2.elapsed(), parts.len());

    let t3 = std::time::Instant::now();
    let analysis = w.analyze(&catalog);
    println!("analyze        {:?}", t3.elapsed());

    println!("total          {:?}", t.elapsed());
    println!("{}", report.summary());
    for (name, count) in &report.unknown_parts {
        println!("  {count:>4} x {name}");
    }
    println!("unknown colours: {:?}", report.unknown_colors);
    println!(
        "{} parts, {:.0} g, {} connections, {} floating",
        analysis.part_count,
        analysis.total_weight_g,
        analysis.connections.len(),
        analysis.floating.len()
    );
    println!(
        "balance {} {:+.1} mm, support polygon {} points",
        analysis.balance.label(),
        analysis.balance_margin_mm,
        analysis.support_polygon.len()
    );

    println!("\nassemblies:");
    for sub in w.model().submodels() {
        let depth = w.model().submodel_depth(sub.id);
        println!(
            "{:indent$}{} — {} parts{}",
            "",
            sub.name,
            w.model().parts_in(sub.id),
            if w.model().children_of(sub.id).count() > 0 {
                format!(", {} inside", w.model().children_of(sub.id).count())
            } else {
                String::new()
            },
            indent = depth * 2
        );
    }
    println!();

    let mut bounds: Option<litor_model::Aabb> = None;
    for inst in w.model().iter() {
        let b = inst.aabb(catalog.size(inst.part).extent());
        bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
    }
    let b = bounds.unwrap();
    println!("bounds min {:?}\n       max {:?}", b.min, b.max);
    println!(
        "       {:.1} x {:.1} x {:.1} studs",
        (b.max[0] - b.min[0]) / 20.0,
        (b.max[1] - b.min[1]) / 20.0,
        (b.max[2] - b.min[2]) / 20.0
    );
}
