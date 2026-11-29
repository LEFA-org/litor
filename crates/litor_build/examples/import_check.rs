//! What an import of one model file brings in, and what it cannot.
//!
//! `cargo probe import_check -- "some model.mpd"`

fn main() {
    let Some(path) = std::env::args().nth(1) else {
        eprintln!("usage: import_check <file.io|file.ldr|file.mpd>");
        return;
    };
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let imported = litor_io::read(std::path::Path::new(&path)).expect("reads");
    let extended = litor_build::import::catalog_for(&catalog, &imported);
    if let Some((_, added)) = &extended {
        println!("the file brought {} part(s): {}", added.len(), added.join(", "));
    }
    let catalog = extended.as_ref().map_or(&catalog, |(c, _)| c);
    if let Some((_, added)) = &extended {
        for part in added {
            let id = catalog.find(part).expect("just added");
            let mesh = catalog.mesh(id);
            println!("  {part}: {} triangles, {:?}", mesh.indices.len() / 3, catalog.source(id));
        }
    }
    let mut w = litor_build::Workspace::new();
    let report = litor_build::import::into_workspace(&mut w, catalog, &imported);
    println!("{}", report.summary());
    let mut sizes: Vec<usize> = vec![0; report.steps];
    for inst in w.model().iter() {
        if let Some(i) = w.model().part_step_index(inst) {
            sizes[i] += 1;
        }
    }
    println!("largest step {} parts; {} steps add nothing", sizes.iter().max().unwrap_or(&0), sizes.iter().filter(|n| **n == 0).count());
    for (part, n) in &report.unknown_parts {
        println!("  missing {n:4} x {part}");
    }
}
