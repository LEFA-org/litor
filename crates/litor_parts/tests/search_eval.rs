//! The part search against its evaluation set (LITOR-09-11), on the real
//! library: recall at 1, 5 and 10 and the mean reciprocal rank, in English
//! and in Korean, how long a query takes, and a floor under each — set a
//! little under what the finder scored when the set was written, so a change
//! that makes finding worse fails here rather than in a builder's hands.
//! Skips itself without a library.
//!
//! `cargo t1 litor_parts -- --nocapture search_eval` prints the report.

use litor_parts::Catalog;
use litor_parts::search::eval::{self, Score};
use litor_parts::search::{LocalFinder, PartFinder};

#[test]
fn the_local_finder_answers_the_evaluation_set() {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let cases = eval::cases(eval::SET).expect("the set reads");
    let broken: Vec<String> = cases
        .iter()
        .filter_map(|c| {
            let unknown = eval::unknown_parts(catalog, c);
            (!unknown.is_empty()).then(|| format!("{:?}: {unknown:?}", c.query))
        })
        .collect();
    assert!(broken.is_empty(), "the set names parts this library does not list: {broken:#?}");

    // The first query builds the index; it is not what a query costs.
    let built = std::time::Instant::now();
    let _ = catalog.find_parts("brick", None, 1);
    let index = built.elapsed();

    let finder = LocalFinder;
    let outcomes = eval::run(&finder, catalog, &cases);
    let all = Score::of(&outcomes);
    let en = Score::of(outcomes.iter().filter(|o| o.case.lang == "en"));
    let ko = Score::of(outcomes.iter().filter(|o| o.case.lang == "ko"));

    let mut took: Vec<f64> = outcomes.iter().map(|o| o.took.as_secs_f64() * 1000.0).collect();
    took.sort_by(f64::total_cmp);
    let mean = took.iter().sum::<f64>() / took.len() as f64;
    let p95 = took[(took.len() * 95 / 100).min(took.len() - 1)];
    let max = *took.last().unwrap_or(&0.0);

    eprintln!("part search, {} finder, {} listed parts (index built in {:.0} ms)", finder.name(), catalog.len(), index.as_secs_f64() * 1000.0);
    eprintln!("  all  {all}");
    eprintln!("  en   {en}");
    eprintln!("  ko   {ko}");
    let mut groups: Vec<&str> = outcomes.iter().map(|o| o.case.group.as_str()).collect();
    groups.sort_unstable();
    groups.dedup();
    for group in groups {
        eprintln!("  {group:<8} {}", Score::of(outcomes.iter().filter(|o| o.case.group == group)));
    }
    eprintln!("  latency per query: mean {mean:.1} ms, p95 {p95:.1} ms, max {max:.1} ms");
    for o in outcomes.iter().filter(|o| o.rank.is_none_or(|r| r > 1) || o.colour_right == Some(false)) {
        eprintln!(
            "  {:<5} {:?} wants {:?}{} — got {:?}",
            o.rank.map_or("miss".to_owned(), |r| format!("#{r}")),
            o.case.query,
            o.case.parts,
            if o.colour_right == Some(false) { " (colour misread)" } else { "" },
            &o.top[..o.top.len().min(3)],
        );
    }

    // Floors: what the finder scored when the set was written, less a margin.
    assert!(all.at1 >= FLOOR_AT1, "R@1 {:.3} under {FLOOR_AT1}", all.at1);
    assert!(all.at5 >= FLOOR_AT5, "R@5 {:.3} under {FLOOR_AT5}", all.at5);
    assert!(all.at10 >= FLOOR_AT10, "R@10 {:.3} under {FLOOR_AT10}", all.at10);
    assert!(all.mrr >= FLOOR_MRR, "MRR {:.3} under {FLOOR_MRR}", all.mrr);
    assert!(ko.at5 >= FLOOR_KO_AT5, "Korean R@5 {:.3} under {FLOOR_KO_AT5}", ko.at5);
    assert!(all.colour.unwrap_or(1.0) >= FLOOR_COLOUR, "colour read {:?} under {FLOOR_COLOUR}", all.colour);
    // A search runs on every keystroke. The bound is loose — a shared
    // machine, an unoptimised build — and still catches a pass that went
    // quadratic.
    assert!(p95 < 60.0, "p95 {p95:.1} ms per query");
}

// Scored when the set was written (189 queries, LDraw 2025 library): R@1
// 0.937, R@5 1.000, R@10 1.000, MRR 0.965; Korean R@5 1.000; colour 1.000.
const FLOOR_AT1: f64 = 0.90;
const FLOOR_AT5: f64 = 0.97;
const FLOOR_AT10: f64 = 0.98;
const FLOOR_MRR: f64 = 0.93;
const FLOOR_KO_AT5: f64 = 0.95;
const FLOOR_COLOUR: f64 = 0.95;
