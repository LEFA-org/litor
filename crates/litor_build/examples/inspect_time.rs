//! What the connection and collision check costs per edit.
//!
//! `cargo run --release -p litor_build --example inspect_time -- [counts...]`
//!
//! The editor works out every relation and every collision after each edit
//! (`refresh_inspection`). This loads the shipped sample, repeats it up to
//! each count with [`litor_build::demo::tiled`], and makes a run of the edits
//! a builder makes — a part moved a stud, turned, added on top of another,
//! deleted — timing after each one both the whole model worked out from
//! scratch ([`Workspace::relations`] and [`Workspace::collisions`]) and the
//! [`Inspector`] that keeps the answer up to date. It checks they agree, too:
//! a fast wrong answer is not a result.

use std::collections::HashSet;
use std::time::Instant;

use litor_build::Workspace;
use litor_build::inspect::Inspector;
use litor_model::{Orientation, Pos, Rotation};

const EDITS: usize = 40;

fn main() {
    let shared = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&shared);
    // The parts the file carries itself are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(&shared);
    println!("{}\n", sample.status);
    let base = sample.workspace.model().clone();
    let counts: Vec<usize> = {
        let args: Vec<usize> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
        if args.is_empty() { vec![base.len(), 10_000] } else { args }
    };

    println!(
        "{:>7} {:>9} {:>10} │ {:>10} {:>10} {:>10} │ {:>10} {:>10} {:>10}",
        "parts", "relations", "collisions", "full cold", "full p50", "full p95", "incr cold", "incr p50", "incr p95"
    );
    println!("{}", "─".repeat(100));
    for count in counts {
        let mut w = Workspace::new();
        w.load_model(catalog, litor_build::demo::tiled(&base, catalog, count));
        // Edits are made the way the builder makes them, but the benchmark
        // must not stop at the first one the grid refuses.
        w.set_allow_overlap(true);
        let exempt = HashSet::new();

        let started = Instant::now();
        let (relations, collisions) = (w.relations(), w.collisions(catalog, &exempt));
        let full_cold = ms(started);
        let mut inspector = Inspector::new();
        let started = Instant::now();
        inspector.update(catalog, w.model());
        let _ = (inspector.relations(), inspector.collisions(catalog, &exempt));
        let incr_cold = ms(started);

        let mut ids: Vec<_> = w.model().iter().map(|i| i.id).collect();
        let brick = catalog.find("3001").expect("Brick 2 x 4");
        let mut rng = 0x2545_f491_4f6c_dd1du64;
        let mut next = move || {
            rng ^= rng << 13;
            rng ^= rng >> 7;
            rng ^= rng << 17;
            rng
        };
        let (mut full, mut incr) = (Vec::new(), Vec::new());
        for round in 0..EDITS {
            let at = (next() % ids.len() as u64) as usize;
            let id = ids[at];
            let _ = match round % 4 {
                0 => w.move_part(catalog, id, Pos::new(20, 0, 0)),
                1 => w.turn_part(catalog, id, Orientation::from_yaw(Rotation::Deg90)),
                2 => {
                    let at = w.model().get(id).map(|i| i.transform().translation()).unwrap_or_default();
                    let step = w.model().first_step();
                    let pos = Pos::new((at.x / 20.0).round() as i32 * 20, at.y.round() as i32 + 24, (at.z / 20.0).round() as i32 * 20);
                    w.add_part(catalog, brick, 4, pos, Orientation::IDENTITY, step).map(|made| ids.push(made))
                }
                _ => w.remove_part(catalog, ids.swap_remove(at)),
            };
            let started = Instant::now();
            let whole = (w.relations(), w.collisions(catalog, &exempt));
            full.push(ms(started));
            let started = Instant::now();
            inspector.update(catalog, w.model());
            let kept = (inspector.relations(), inspector.collisions(catalog, &exempt));
            incr.push(ms(started));
            assert!(whole == kept, "the inspector disagrees with the full recompute after edit {round}");
        }
        println!(
            "{:>7} {:>9} {:>10} │ {:>8.1}ms {:>8.2}ms {:>8.2}ms │ {:>8.1}ms {:>8.3}ms {:>8.3}ms",
            w.model().len(),
            relations.len(),
            collisions.len(),
            full_cold,
            percentile(&mut full, 50),
            percentile(&mut full, 95),
            incr_cold,
            percentile(&mut incr, 50),
            percentile(&mut incr, 95),
        );
    }
    println!("\n{EDITS} edits per row; full = Workspace::relations + collisions from scratch, incr = Inspector");
}

fn ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

fn percentile(samples: &mut [f64], p: usize) -> f64 {
    samples.sort_by(f64::total_cmp);
    samples[(samples.len() * p / 100).min(samples.len() - 1)]
}
