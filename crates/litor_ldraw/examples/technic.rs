//! How well the extractor reads Technic connectors.
//!
//! `cargo run --release -p litor_ldraw --example technic`
//!
//! §7.4 graded studs this way and got 100%, and that number has been quoted
//! since as "connector extraction works". It was only ever about studs. The
//! connection engine runs on pins, holes and axles, so those need a number of
//! their own, and the library supplies the ground truth as before: a part
//! described `Technic Beam  5` has five holes, and no one has to label it.

use std::path::Path;

use litor_ldraw::{ConnectorKind, Library, connectors};

/// What a description promises, for the descriptions plain enough to be sure.
fn expected(description: &str) -> Option<(&'static str, ConnectorKind, usize)> {
    let d = description.trim();
    let number = |s: &str| s.trim().parse::<usize>().ok().filter(|n| *n > 0);

    // "Technic Beam  5" — five holes, and nothing else in the name.
    if let Some(rest) = d.strip_prefix("Technic Beam ")
        && let Some(n) = number(rest)
    {
        return Some(("Technic Beam N", ConnectorKind::PinHole, n));
    }
    // "Technic Brick  1 x  6 with Holes" — one hole per stud but the two ends.
    // `scan_parts` normalises the library's column padding, so these read as
    // single-spaced here however they are written in the file.
    if let Some(rest) = d.strip_prefix("Technic Brick 1 x ")
        && let Some(n) = rest.strip_suffix(" with Holes").and_then(number)
    {
        // Only from 1 x 4 up. The short ones break the pattern and the
        // library is right, not the rule: 32000, "Technic Brick 1 x 2 with
        // Holes", really does have two. A ground truth that is smaller but
        // certain beats a larger one that has to be argued with.
        if n >= 4 {
            return Some(("Technic Brick 1 x N with Holes", ConnectorKind::PinHole, n - 1));
        }
    }
    // "Technic Axle  4" — one axle, however long it is.
    if let Some(rest) = d.strip_prefix("Technic Axle ")
        && number(rest).is_some()
    {
        return Some(("Technic Axle N", ConnectorKind::Axle, 1));
    }
    None
}

fn main() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw");
    let Ok(lib) = Library::open(&root) else {
        eprintln!("no LDraw library at {}", root.display());
        return;
    };

    let mut groups: std::collections::BTreeMap<&str, (usize, usize, Vec<String>)> =
        std::collections::BTreeMap::new();

    for part in lib.scan_parts() {
        let Some((group, kind, want)) = expected(&part.description) else { continue };
        let Ok((_, raw)) = lib.load(&part.file) else { continue };
        let merged = connectors::merge_holes(connectors::dedup(raw, 1.0), 1.0);
        let got = merged.iter().filter(|c| c.kind == kind).count();

        let entry = groups.entry(group).or_default();
        entry.1 += 1;
        let ok = if kind == ConnectorKind::Axle { got >= want } else { got == want };
        if ok {
            entry.0 += 1;
        } else if entry.2.len() < 4 {
            entry.2.push(format!("{} — wanted {want}, got {got}", part.description));
        }
    }

    for (group, (ok, total, misses)) in groups {
        let pct = if total == 0 { 0.0 } else { ok as f32 / total as f32 * 100.0 };
        println!("{group}: {ok}/{total} ({pct:.0}%)");
        for miss in misses {
            println!("    {miss}");
        }
    }
}
