//! Measure the part data pipeline against the whole LDraw library.
//!
//! `cargo run --release -p litor_ldraw --example survey -- [limit]`
//!
//! This produces the A0 Go/No-Go numbers of `docs/litor_architecture_v0.2.md`
//! §7.4. The ground truth is the library's own description lines: a part
//! described exactly as `Brick 2 x 4` must have eight studs on top, so a few
//! hundred parts grade themselves with no hand-labelling at all.

use std::collections::BTreeMap;
use std::time::Instant;

use glam::Vec3;
use litor_ldraw::{ConnectorKind, Library, connectors, normals};

/// Expected top-stud count, for descriptions plain enough to be certain about.
///
/// Only *exact* matches count. `Brick 2 x 4` has eight studs; `Brick 2 x 4
/// with Studs on Side` has more and `Tile 1 x 2 with Handle` may have none, so
/// anything carrying a `with ...` clause is left ungraded rather than guessed
/// at. A ground truth that is smaller but certain beats a large noisy one.
fn expected_studs(description: &str) -> Option<usize> {
    fn dim(token: &str) -> Option<usize> {
        token.parse::<usize>().ok().filter(|n| *n > 0)
    }

    match description.split_whitespace().collect::<Vec<_>>().as_slice() {
        // `Brick 2 x 4`, `Plate 2 x 4` — studs cover the whole top.
        ["Brick" | "Plate", w, "x", d] => Some(dim(w)? * dim(d)?),
        // `Brick 2 x 2 x 3` — a tall brick is still studded only on top.
        ["Brick", w, "x", d, "x", _height] => Some(dim(w)? * dim(d)?),
        // `Tile 1 x 2` — a tile's defining feature is a smooth top.
        ["Tile", w, "x", d] => dim(w).and(dim(d)).map(|_| 0),
        _ => None,
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let limit: usize = std::env::args()
        .nth(1)
        .and_then(|s| s.parse().ok())
        .unwrap_or(usize::MAX);

    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw");
    let lib = Library::open(&root)?;
    println!("library: {} files, {} colours", lib.len(), lib.colors().len());

    let names = lib.catalog_names();
    let total = names.len().min(limit);
    println!("scanning {total} of {} catalog parts\n", names.len());

    let start = Instant::now();
    let mut failed = 0usize;
    let mut empty = 0usize;
    let mut triangles = 0usize;
    let mut inverted = 0usize;
    let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
    let mut with_connectors = 0usize;

    // Ground truth.
    let mut graded = 0usize;
    let mut correct = 0usize;
    let mut misses: Vec<String> = Vec::new();

    for name in names.iter().take(total) {
        let Ok((raw, found)) = lib.load(name) else {
            failed += 1;
            continue;
        };
        let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);
        if mesh.is_empty() {
            empty += 1;
            continue;
        }
        triangles += mesh.triangle_count();

        for tri in mesh.indices.chunks_exact(3) {
            let p: Vec<Vec3> = tri
                .iter()
                .map(|i| Vec3::from(mesh.vertices[*i as usize].position))
                .collect();
            let geometric = (p[1] - p[0]).cross(p[2] - p[0]);
            if geometric.length_squared() > f32::EPSILON {
                let n = Vec3::from(mesh.vertices[tri[0] as usize].normal);
                if n.dot(geometric.normalize()) < 0.0 {
                    inverted += 1;
                }
            }
        }

        let found = connectors::dedup(found, 1.0);
        if !found.is_empty() {
            with_connectors += 1;
        }
        for c in &found {
            *kinds.entry(c.kind.label()).or_default() += 1;
        }

        if let Some(expected) = lib.description(name).as_deref().and_then(expected_studs) {
            graded += 1;
            let studs = found.iter().filter(|c| c.kind == ConnectorKind::Stud).count();
            if studs == expected {
                correct += 1;
            } else if misses.len() < 12 {
                misses.push(format!(
                    "{name}  {}  expected {expected}, found {studs}",
                    lib.description(name).unwrap_or_default()
                ));
            }
        }
    }

    let elapsed = start.elapsed();
    let scanned = total - failed - empty;

    println!("── geometry ──────────────────────────────");
    println!("  loaded              {scanned} / {total}");
    println!("  failed to load      {failed}");
    println!("  no geometry         {empty}");
    println!("  triangles           {triangles}");
    println!(
        "  inverted faces      {inverted}  ({:.4}%)",
        inverted as f64 / triangles.max(1) as f64 * 100.0
    );

    println!("\n── connectors ────────────────────────────");
    println!(
        "  parts with any      {with_connectors} ({:.1}%)",
        with_connectors as f64 / scanned.max(1) as f64 * 100.0
    );
    for (kind, n) in &kinds {
        println!("  {kind:<12}        {n}");
    }

    println!("\n── A0 gate: stud extraction accuracy ─────");
    println!("  ground truth set    {graded} parts (described exactly 'Brick|Plate W x D', 'Brick W x D x H', 'Tile W x D')");
    if graded > 0 {
        let pct = correct as f64 / graded as f64 * 100.0;
        println!("  correct             {correct}  ({pct:.2}%)");
        println!("  target              >= 90%   →  {}", if pct >= 90.0 { "PASS" } else { "FAIL" });
    }
    if !misses.is_empty() {
        println!("\n  first disagreements:");
        for m in &misses {
            println!("    {m}");
        }
    }

    println!("\n── cost ──────────────────────────────────");
    println!("  wall clock          {elapsed:.2?}");
    println!(
        "  per part            {:.2} ms",
        elapsed.as_secs_f64() * 1000.0 / scanned.max(1) as f64
    );
    Ok(())
}
