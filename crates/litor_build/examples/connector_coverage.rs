//! Which parts have connectors of each kind, and which used parts have none:
//! for the shipped sample by default, for every part in the library with
//! `cargo probe connector_coverage --release -- --library`. A number after
//! it lists that many parts per list (default 40).
use litor_build::coverage;

fn main() {
    let catalog = litor_parts::Catalog::shared();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let limit = args.iter().find_map(|a| a.parse().ok()).unwrap_or(40);
    let started = std::time::Instant::now();
    // `--kind Clip`: the library's parts that carry one, the ones whose name
    // says nothing of it first — where a rule reads too much.
    if let Some(label) = args.iter().position(|a| a == "--kind").and_then(|i| args.get(i + 1)) {
        let kind = litor_ldraw::ConnectorKind::ALL.into_iter().find(|k| k.label() == label.as_str()).expect("a kind's label");
        let mut carrying: Vec<_> = catalog
            .browse()
            .filter(|(id, ..)| catalog.connectors(*id).iter().any(|c| c.kind == kind))
            .map(|(id, designation, description)| (catalog.port(id).is_some(), designation.to_owned(), description.to_owned()))
            .collect();
        carrying.sort();
        println!("{} parts carry {label}", carrying.len());
        for (named, designation, description) in carrying.iter().take(limit) {
            println!("  {}{designation} {description}", if *named { "" } else { "unnamed: " });
        }
        return;
    }
    if args.iter().any(|a| a == "--library") {
        let parts: Vec<_> = catalog.browse().map(|(id, ..)| (id, 1)).collect();
        let c = coverage::of_parts(catalog, parts);
        println!("the library, in {:?}", started.elapsed());
        print!("{}", coverage::report(&c, limit));
        // What the read kinds stand on: the parts whose name says what they
        // are, and how many of those the shapes found.
        for port in litor_parts::joints::Port::ALL {
            let named: Vec<_> = catalog.browse().filter(|(id, ..)| catalog.port(*id) == Some(port)).map(|(id, ..)| id).collect();
            let read = named
                .iter()
                .filter(|id| {
                    let kinds = coverage::kinds_of(port);
                    catalog.connectors(**id).iter().any(|c| kinds.contains(&c.kind))
                })
                .count();
            println!("named {:12} {:5} parts, {:5} with its connector read", port.label(), named.len(), read);
        }
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let c = coverage::of_model(catalog, sample.workspace.model());
    println!("the sample, in {:?}", started.elapsed());
    print!("{}", coverage::report(&c, limit));
}
