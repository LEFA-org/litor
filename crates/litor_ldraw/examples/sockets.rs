//! How well sockets are derived — the other half of a connection.
//!
//! `cargo run --release -p litor_ldraw --example sockets`
//!
//! Graded the same way §7.4 graded studs: the library's own description is the
//! ground truth, and only descriptions plain enough to be certain about count.
//! A part described exactly `Brick  2 x  4` takes eight studs underneath, and
//! nobody has to label it by hand.

use std::path::Path;

use litor_ldraw::{Library, connectors, normals, receptacles};

/// Expected socket count, for the plainest descriptions only.
fn expected(description: &str) -> Option<(&'static str, usize)> {
    let d = description.trim();
    for family in ["Brick", "Plate", "Tile"] {
        let Some(rest) = d.strip_prefix(family) else { continue };
        let mut parts = rest.split(" x ");
        let (Some(a), Some(b), None) = (parts.next(), parts.next(), parts.next()) else {
            continue;
        };
        // Anything with a "with …" clause has features the name does not
        // account for, so it is left ungraded rather than guessed at.
        let (Ok(w), Ok(d)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>()) else {
            continue;
        };
        let name = match family {
            "Brick" => "Brick W x D",
            "Plate" => "Plate W x D",
            _ => "Tile W x D",
        };
        return Some((name, w * d));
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
        let Some((group, want)) = expected(&part.description) else { continue };
        let Ok((raw, connectors)) = lib.load(&part.file) else { continue };
        let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);
        let studs = connectors::dedup(connectors, 1.0);
        let got = receptacles::derive(&mesh, &studs).len();

        let entry = groups.entry(group).or_default();
        entry.1 += 1;
        if got == want {
            entry.0 += 1;
        } else if entry.2.len() < 5 {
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
