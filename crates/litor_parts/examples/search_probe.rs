//! Run searches against the real library and print what comes back:
//! `cargo run -p litor_parts --example search_probe -- "2x4 brick" "경사 블록 2x2"`.

use litor_parts::Catalog;

fn main() {
    let catalog = Catalog::shared();
    let started = std::time::Instant::now();
    let _ = catalog.find_parts("warm up", None, 1);
    eprintln!("{} parts; index built in {:?}", catalog.len(), started.elapsed());
    for query in std::env::args().skip(1) {
        let started = std::time::Instant::now();
        let found = catalog.find_parts(&query, None, 8);
        let took = started.elapsed();
        println!(
            "== {query}  ({} found, {took:?}){}{}",
            found.total,
            if found.closest_only { " closest only" } else { "" },
            if found.ambiguous { " ambiguous" } else { "" }
        );
        let u = &found.understood;
        println!("   read as size {:?} colour {:?} words {:?} numbers {:?} printed {} unknown {:?}", u.size, u.colour.map(|c| catalog.color_name(c)), u.words.iter().map(|w| format!("{}>{}", w.typed, w.library)).collect::<Vec<_>>(), u.numbers, u.printed, u.unknown);
        for hit in &found.hits {
            println!(
                "   {:>5} {:<12} {}  {:?} {:?}",
                hit.score,
                catalog.designation(hit.part),
                catalog.description(hit.part),
                hit.reasons,
                hit.missing
            );
        }
        for s in &found.suggestions {
            println!("   suggest {s:?}");
        }
    }
}
