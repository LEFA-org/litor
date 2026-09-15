//! What the library says about bars, balls, hinges and turntables.
//!
//! `cargo run --release -p litor_ldraw --example shafts`
//!
//! Studs and tubes are *declared*: the primitive's description line says
//! "Stud Tube Solid" and that is that. The connection engine's checklist asks
//! for nine connector types, so before promising them this measures whether the
//! other six are declared anywhere — or whether they have to be inferred from
//! geometry, which is a different kind of claim with a different error rate.

use std::collections::BTreeMap;

use glam::{Mat4, Vec3};
use litor_ldraw::{Library, parse::Command};

/// A cylinder or sphere reference, with the size the matrix gives it.
struct Shape {
    kind: &'static str,
    radius: f32,
    length: f32,
    axis: Vec3,
}

fn shape_of(name: &str, description: &str, m: Mat4) -> Option<Shape> {
    let file = name.rsplit(['\\', '/']).next()?.to_ascii_lowercase();
    let d = description.to_ascii_lowercase();
    let kind = if file.contains("cyli") || d.starts_with("cylinder") {
        "cylinder"
    } else if file.contains("sphe") || d.starts_with("sphere") {
        "sphere"
    } else {
        return None;
    };
    // LDraw primitives are unit-sized: a cylinder is radius 1 about local Y,
    // one unit tall. The reference matrix carries the real size.
    let x = m.x_axis.truncate().length();
    let y = m.y_axis.truncate().length();
    let z = m.z_axis.truncate().length();
    Some(Shape {
        kind,
        radius: (x + z) * 0.5,
        length: y,
        axis: m.y_axis.truncate().normalize_or_zero(),
    })
}

/// Every shape in a part, following subpart references one level deep — which
/// is where `s\...` subparts put the detail.
fn shapes(lib: &Library, name: &str, depth: usize, m: Mat4, out: &mut Vec<Shape>) {
    let Ok(file) = lib.file(name) else { return };
    for command in &file.commands {
        let Command::SubFile { transform, name: child, .. } = command else { continue };
        let accumulated = m * *transform;
        let description = lib
            .file(child)
            .ok()
            .and_then(|f| f.description.clone())
            .unwrap_or_default();
        if let Some(shape) = shape_of(child, &description, accumulated) {
            out.push(shape);
        } else if depth < 3 {
            shapes(lib, child, depth + 1, accumulated, out);
        }
    }
}

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw");
    let Ok(lib) = Library::open(&root) else {
        eprintln!("no LDraw library at {}", root.display());
        return;
    };

    // Parts whose own name says what they are: the labelled sample.
    let labels: [(&str, &str); 6] = [
        ("Bar", "bar "),
        ("Clip", "clip"),
        ("Ball joint", "ball joint"),
        ("Towball", "towball"),
        ("Hinge", "hinge "),
        ("Turntable", "turntable"),
    ];

    let mut sampled: BTreeMap<&str, Vec<(String, Vec<Shape>)>> = BTreeMap::new();
    for part in lib.scan_parts() {
        let description = part.description.to_ascii_lowercase();
        for (label, needle) in labels {
            if !description.contains(needle) {
                continue;
            }
            let entry = sampled.entry(label).or_default();
            if entry.len() < 400 {
                let mut found = Vec::new();
                shapes(&lib, &part.file, 0, Mat4::IDENTITY, &mut found);
                entry.push((part.description.clone(), found));
            }
        }
    }

    for (label, parts) in &sampled {
        println!("== {label} ({} parts sampled)", parts.len());
        let mut radii: BTreeMap<String, usize> = BTreeMap::new();
        let mut empty = 0;
        for (_, found) in parts {
            if found.is_empty() {
                empty += 1;
            }
            for s in found {
                // Round to the nearest LDU: the library's own numbers are
                // whole, and a histogram of floats says nothing.
                *radii
                    .entry(format!("{} r={:.0}", s.kind, s.radius))
                    .or_default() += 1;
            }
        }
        println!("   {empty} of {} parts contain no cylinder or sphere at all", parts.len());
        let mut common: Vec<_> = radii.into_iter().collect();
        common.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        for (what, count) in common.into_iter().take(6) {
            println!("   {count:5}  {what}");
        }
        // One worked example, to show what a rule would have to key off.
        if let Some((name, found)) = parts.iter().find(|(_, f)| !f.is_empty()) {
            let s = &found[0];
            println!(
                "   e.g. {name}: {} r={:.1} l={:.1} axis {:.2},{:.2},{:.2}",
                s.kind, s.radius, s.length, s.axis.x, s.axis.y, s.axis.z
            );
        }
        println!();
    }
}
