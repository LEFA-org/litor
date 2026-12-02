//! The axle holes drawn as crosses by hand: which parts have one the library
//! does not name, and how well the detector reads the ones it does.
//!
//! `LITOR_LDRAW_PATH=~/ldraw cargo run --release -p litor_ldraw --example cross_holes -- survey`
//!
//! * `survey`: every browsable part, loaded with and without
//!   [`litor_ldraw::crosses`]: the parts that gain a hole and where; and, run
//!   over what the library does name, how many of those holes it reads
//!   again, where it was asked with nothing known.
//! * `dump PART [x y z ax ay az radius]`: the faces of a part within
//!   `radius` (9) of the line through the point (the origin) along the
//!   direction (Z), to see what a hole is drawn with.

use std::fmt::Write as _;

use glam::Vec3;
use litor_ldraw::{ConnectorKind, Library, crosses};

fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = items.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = items.chunks(chunk).map(|c| s.spawn(|| c.iter().map(&f).collect::<Vec<R>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("a worker")).collect()
    })
}

fn triangles(mesh: &litor_ldraw::RawMesh) -> Vec<[Vec3; 3]> {
    mesh.indices.chunks_exact(3).map(|t| [mesh.positions[t[0] as usize], mesh.positions[t[1] as usize], mesh.positions[t[2] as usize]]).collect()
}

/// Whether two connectors are on one line.
fn same_line(a: &litor_ldraw::Connector, b: &litor_ldraw::Connector) -> bool {
    a.axis.dot(b.axis).abs() > 0.99 && (a.position - b.position).reject_from(b.axis).length() <= 1.5
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let root = std::env::var("LITOR_LDRAW_PATH").expect("LITOR_LDRAW_PATH");
    let library = Library::open(std::path::Path::new(&root)).expect("the library opens");
    match args.first().map(String::as_str) {
        Some("survey") => survey(&library),
        Some("dump") => dump(&library, &args[1..]),
        _ => eprintln!("survey | dump PART [x y z ax ay az radius]"),
    }
}

fn survey(library: &Library) {
    let names = library.catalog_names();
    let started = std::time::Instant::now();
    // (part, gained holes as (position, axis, depth), named axle hole lines,
    // how many of those the detector found with nothing known, of them it did
    // not, and how many holes it reads on lines nothing names)
    struct Row {
        name: String,
        gained: Vec<(Vec3, Vec3, f32)>,
        named: usize,
        reread: usize,
        missed: Vec<(Vec3, Vec3)>,
    }
    let rows: Vec<Row> = parallel(&names, |name| {
        let Ok((mesh, plain)) = library.load_without_crosses(name) else {
            return Row { name: name.clone(), gained: vec![], named: 0, reread: 0, missed: vec![] };
        };
        let tris = triangles(&mesh);
        let mouths = crosses::axle_holes(&tris, &plain);
        // Each hole by its two mouths, as the catalog merges them.
        let mut holes: Vec<(Vec3, Vec3, f32)> = Vec::new();
        for m in &mouths {
            match holes.iter_mut().find(|h| (h.0 - m.position).reject_from(h.1).length() <= 1.5 && h.1.dot(m.axis).abs() > 0.99) {
                Some(h) => {
                    let (lo, hi) = (h.0.dot(h.1).min(m.position.dot(h.1)), h.0.dot(h.1).max(m.position.dot(h.1)));
                    h.2 = hi - lo;
                    h.0 = (h.0 + m.position) * 0.5;
                }
                None => holes.push((m.position, m.axis, 0.0)),
            }
        }
        // What the library names, asked for again with nothing known.
        let named: Vec<&litor_ldraw::Connector> = plain.iter().filter(|c| c.kind == ConnectorKind::AxleHole).collect();
        let (mut reread, mut missed) = (0, Vec::new());
        if !named.is_empty() {
            let blind = crosses::axle_holes(&tris, &[]);
            let mut lines: Vec<&litor_ldraw::Connector> = Vec::new();
            for n in &named {
                if lines.iter().any(|l| same_line(l, n)) {
                    continue;
                }
                lines.push(n);
                if blind.iter().any(|b| same_line(b, n)) {
                    reread += 1;
                } else {
                    missed.push((n.position, n.axis));
                }
            }
        }
        Row { name: name.clone(), gained: holes, named: if named.is_empty() { 0 } else { reread + missed.len() }, reread, missed }
    });
    let mut out = String::new();
    let gained: Vec<&Row> = rows.iter().filter(|r| !r.gained.is_empty()).collect();
    let _ = writeln!(out, "{} parts, {:?}", names.len(), started.elapsed());
    let _ = writeln!(out, "gain an axle hole: {} parts, {} holes", gained.len(), gained.iter().map(|r| r.gained.len()).sum::<usize>());
    for r in &gained {
        let desc = library.file(&r.name).ok().and_then(|f| f.description.clone()).unwrap_or_default();
        let holes: Vec<String> = r.gained.iter().map(|(p, a, d)| format!("[{:.1},{:.1},{:.1}] axis [{:.0},{:.0},{:.0}] length {d:.1}", p.x, p.y, p.z, a.x, a.y, a.z)).collect();
        let _ = writeln!(out, "  {} {desc}: {}", r.name, holes.join("; "));
    }
    let named: usize = rows.iter().map(|r| r.named).sum();
    let reread: usize = rows.iter().map(|r| r.reread).sum();
    let _ = writeln!(out, "named axle hole lines: {named}, read again from the faces alone: {reread}, not: {}", named - reread);
    let mut misses: Vec<&Row> = rows.iter().filter(|r| !r.missed.is_empty()).collect();
    misses.sort_by_key(|r| std::cmp::Reverse(r.missed.len()));
    let parts_named = rows.iter().filter(|r| r.named > 0).count();
    let _ = writeln!(out, "parts with a named axle hole: {parts_named}, of them with one not read again: {}", misses.len());
    for r in misses.iter().take(25) {
        let _ = writeln!(out, "  not read again: {} ({} of {})", r.name, r.missed.len(), r.named);
    }
    print!("{out}");
}

fn dump(library: &Library, args: &[String]) {
    let name = args.first().expect("a part");
    let (mesh, _) = library.load(&format!("{name}.dat")).expect("loads");
    let f = |i: usize, d: f32| args.get(i).and_then(|v| v.parse().ok()).unwrap_or(d);
    let origin = Vec3::new(f(1, 0.0), f(2, 0.0), f(3, 0.0));
    let axis = Vec3::new(f(4, 0.0), f(5, 0.0), f(6, 1.0)).normalize();
    let radius = f(7, 9.0);
    let mut shown = 0;
    for t in triangles(&mesh) {
        let near = |p: Vec3| {
            let d = p - origin;
            (d - axis * d.dot(axis)).length() <= radius
        };
        if t.iter().all(|p| near(*p)) {
            let along = |p: Vec3| (p - origin).dot(axis);
            let fmt = |p: Vec3| {
                let d = p - origin;
                let r = d - axis * d.dot(axis);
                format!("({:.1},{:.1},{:.1})", r.x, r.y, r.z)
            };
            println!(
                "t {:.1}..{:.1}  {} {} {}",
                t.iter().map(|p| along(*p)).fold(f32::MAX, f32::min),
                t.iter().map(|p| along(*p)).fold(f32::MIN, f32::max),
                fmt(t[0]),
                fmt(t[1]),
                fmt(t[2])
            );
            shown += 1;
        }
    }
    println!("{shown} faces");
}
