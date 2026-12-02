//! The assembly audit: what the library gives every part to be put together
//! with, checked against what the part is drawn with (`data`), and every
//! family of joint put together the way the pointer puts it (`place`).
//!
//! `cargo probe assembly_audit --release -- data` sweeps every part the
//! browser lists: the connectors each part gets, by kind; the connector
//! primitives a part is drawn with that give it nothing; a primitive read as
//! a connector inside another one, which puts a second one where there is
//! one; a hole whose two mouths are not where the part's bore ends; a pin
//! with no shaft beyond its collar; an axle whose length is not what its
//! name says; a stud with no stud around it.
//!
//! `cargo probe assembly_audit --release -- place` puts every part carrying
//! a connector — or a deterministic sample of 300, where there are more —
//! against two or three partners, aiming at the partner's connector from
//! several sides as `resolve_snap_turning` is asked by the app, and counts
//! what goes wrong: nothing taken, the seat refused under Prevent, joined to
//! nothing afterwards, seated short or deep, turned up into the air, coming
//! off when turned about the joint.
//!
//! `rig-audit` is the same for what Pose makes of them: every part that
//! turns on its natural partner (a pin through two beams, a ball in its
//! socket, a bar in a clip or a hole, a hinge, a turntable, a wheel or a gear
//! on an axle), the rig built from the result as the app builds it, and five
//! checks — a joint, of the kind, about the line or point the connectors
//! give, between two pieces that nothing else holds as one, turnable without
//! refusal. `RIG_AUDIT_LINES=file` writes every failure, one a line, to
//! diff; `RIG_DEBUG=1` prints the mates and joints of the ones BUILD cannot
//! turn. `open --file F.litor [--parts ports|mates:ID,ID|near:X,Y,Z,R|ID,ID]`
//! runs a saved project through the same rig and says why parts are where
//! they are; `rig` prints the sample's pieces, joints, links and a hash.
//!
//! `time` is what a hover costs on the sample; `time-loop --parts 32524
//! --reps 3000` is the same hover over parts, for one part, repeated, to
//! hold a sampler to (`--fresh N` starts the workspace again N times,
//! `--prewarm 3001` asks another part's tries first).
//!
//! Either writes its findings as Markdown to `--out FILE` (stdout without).
//! `--limit N` lists that many offenders per table (default 25); `--only
//! FAMILY` runs one placement family.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use glam::{Mat4, Vec3};
use litor_build::{Ray, Workspace};
use litor_ldraw::{Command, ConnectorKind, connectors};
use litor_model::{Orientation, PartId, PartInstanceId, Pos, StepId};
use litor_parts::Catalog;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let value = |flag: &str| args.iter().position(|a| a == flag).and_then(|i| args.get(i + 1)).cloned();
    let limit: usize = value("--limit").and_then(|v| v.parse().ok()).unwrap_or(25);
    let catalog = Catalog::shared();
    assert!(catalog.has_ldraw(), "set LITOR_LDRAW_PATH to the LDraw library");
    let started = std::time::Instant::now();
    let report = match args.first().map(String::as_str) {
        Some("data") => data::run(catalog, limit, value("--parts").as_deref()),
        Some("place") => place::run(catalog, limit, value("--only").as_deref(), value("--parts").as_deref()),
        Some("rig") => rig_checksum(catalog),
        // Every part that turns, on its natural partner, through the rig.
        Some("rig-audit") => place::rig_audit(catalog, limit, value("--only").as_deref(), value("--parts").as_deref()),
        // `pattern-explain --fixed 22969a --parts 46490c01 --class pinhole --nth 0 --eye 0 [--turned]`
        Some("pattern-explain") => pattern::explain(
            catalog,
            &value("--fixed").unwrap_or_default(),
            &value("--parts").unwrap_or_default(),
            match value("--class").as_deref() {
                Some("pin") => pattern::Class::Pin,
                Some("axle") => pattern::Class::Axle,
                Some("axlehole") => pattern::Class::AxleHole,
                _ => pattern::Class::PinHole,
            },
            value("--nth").and_then(|v| v.parse().ok()).unwrap_or(0),
            value("--eye").and_then(|v| v.parse().ok()).unwrap_or(0),
            args.iter().any(|a| a == "--turned"),
        ),
        Some("pattern-audit") => pattern::run(catalog, limit, value("--parts").as_deref(), value("--partner").as_deref()),
        Some("explain") => {
            let eye: Vec<f32> = value("--eye").unwrap_or_default().split(',').filter_map(|v| v.parse().ok()).collect();
            place::explain(
                catalog,
                &value("--only").unwrap_or_default(),
                &value("--parts").unwrap_or_default(),
                &value("--partner").unwrap_or_default(),
                Vec3::new(eye[0], eye[1], eye[2]),
                value("--target").and_then(|v| v.parse().ok()).unwrap_or(0),
                args.iter().any(|a| a == "--turned"),
            )
        }
        // What a snap under the pointer costs on the sample: held, turned.
        Some("time") => {
            let sample = litor_build::demo::sample(catalog);
            let catalog = sample.catalog.as_ref().unwrap_or(catalog);
            let w = &sample.workspace;
            let mut out = String::new();
            // Over a part, anywhere — and on a stud facing up, where a
            // builder mostly points.
            let over: Vec<Vec3> = w.model().iter().step_by(97).take(24).map(|i| i.origin() + Vec3::new(0.0, 30.0, 0.0)).collect();
            let studs: Vec<Vec3> = w.sockets().iter().filter(|(_, s)| s.kind == ConnectorKind::Stud && s.axis.y > 0.99).step_by(23).take(40).map(|(_, s)| s.pos + Vec3::Y * 2.0).collect();
            for (label, targets) in [("over parts", over), ("on studs", studs)] {
            let _ = writeln!(out, "{label}:");
            for d in ["3001", "3023", "32524", "3705", "2780", "2540"] {
                let Some(p) = catalog.find(d) else { let _ = writeln!(out, "{d}: not found"); continue };
                let (mut held, mut any) = (std::time::Duration::ZERO, std::time::Duration::ZERO);
                let mut turning: Vec<std::time::Duration> = Vec::new();
                for t in &targets {
                    let eye = *t + Vec3::new(120.0, 260.0, 200.0);
                    let ray = Ray { origin: eye, dir: (*t - eye).normalize() };
                    // Twice, as a hover asks every frame: the first is the
                    // pointer arriving there, with nothing about it asked
                    // yet, the second it resting there.
                    for _ in 0..2 {
                        let s = std::time::Instant::now();
                        let _ = w.resolve_snap_turning(catalog, &ray, p, Orientation::IDENTITY, true, 0);
                        turning.push(s.elapsed());
                    }
                    let s = std::time::Instant::now();
                    let _ = w.resolve_snap(catalog, &ray, p, litor_snap::Allowed::Only(Orientation::IDENTITY));
                    held += s.elapsed();
                    let s = std::time::Instant::now();
                    let _ = w.resolve_snap(catalog, &ray, p, litor_snap::Allowed::Any);
                    any += s.elapsed();
                }
                let n = targets.len() as u32;
                turning.sort();
                let mean = turning.iter().sum::<std::time::Duration>() / turning.len().max(1) as u32;
                let p95 = turning.get((turning.len() * 95).div_ceil(100).saturating_sub(1)).copied().unwrap_or_default();
                let worst = turning.last().copied().unwrap_or_default();
                let _ = writeln!(out, "  {d}: held {:?}, any {:?}, as the pointer asks {mean:?} mean, {p95:?} p95, {worst:?} worst (of {n})", held / n, any / n);
            }
            }
            out
        }
        // The hover over parts, for one part, repeated: to profile with a
        // sampler. `--parts 32524 --reps 400`.
        Some("time-loop") => {
            let fresh: usize = value("--fresh").and_then(|v| v.parse().ok()).unwrap_or(1);
            let d = value("--parts").unwrap_or_else(|| "32524".into());
            let reps: usize = value("--reps").and_then(|v| v.parse().ok()).unwrap_or(200);
            let mut all = Vec::new();
            let mut per: Vec<Vec<std::time::Duration>> = Vec::new();
            // `--fresh N`: a new workspace N times over, so that every
            // call is the first at its target, caches and all.
            for _ in 0..fresh {
            let sample = litor_build::demo::sample(catalog);
            let catalog = sample.catalog.as_ref().unwrap_or(catalog);
            let w = &sample.workspace;
            let p = catalog.find(&d).expect("a part");
            let over: Vec<Vec3> = w.model().iter().step_by(97).take(24).map(|i| i.origin() + Vec3::new(0.0, 30.0, 0.0)).collect();
            per.resize(over.len(), Vec::new());
            // `--prewarm 3001`: another part's tries first, so that what is
            // cached per part (not per pair) is there.
            if let Some(q) = value("--prewarm").and_then(|d| catalog.find(&d)) {
                for t in &over {
                    let eye = *t + Vec3::new(120.0, 260.0, 200.0);
                    let ray = Ray { origin: eye, dir: (*t - eye).normalize() };
                    let _ = w.resolve_snap_turning(catalog, &ray, q, Orientation::IDENTITY, true, 0);
                }
            }
            for _ in 0..reps {
                for (n, t) in over.iter().enumerate() {
                    let eye = *t + Vec3::new(120.0, 260.0, 200.0);
                    let ray = Ray { origin: eye, dir: (*t - eye).normalize() };
                    let s = std::time::Instant::now();
                    let _ = w.resolve_snap_turning(catalog, &ray, p, Orientation::IDENTITY, true, 0);
                    all.push(s.elapsed());
                    per[n].push(s.elapsed());
                }
            }
            }
            all.sort();
            let mut each: Vec<(std::time::Duration, usize)> = per.iter_mut().enumerate().map(|(n, v)| { v.sort(); (v[v.len() / 2], n) }).collect();
            each.sort();
            let slow: Vec<String> = each.iter().rev().take(6).map(|(t, n)| format!("#{n} {t:?}")).collect();
            format!("{d}: {:?} median, {:?} p95, {:?} worst of {}; slowest targets (median): {}\n", all[all.len() / 2], all[all.len() * 95 / 100], all[all.len() - 1], all.len(), slow.join(", "))
        }
        // Every part of the library and its holes, to diff.
        Some("holes") => {
            let all = parts(catalog);
            let root = catalog.ldraw_root().expect("a library").to_path_buf();
            let library = litor_ldraw::Library::open(&root).expect("the library opens");
            let hole = |c: &litor_ldraw::Connector| matches!(c.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole);
            let rows = parallel(&all, |(id, d, n)| {
                let fitted = catalog.connectors(*id).iter().filter(|c| hole(c)).count();
                let by_mouths = library
                    .load(&format!("{d}.dat"))
                    .map(|(_, raw)| connectors::merge_holes(connectors::dedup(raw, 1.0), 1.0).iter().filter(|c| hole(c)).count())
                    .unwrap_or(0);
                (fitted != by_mouths).then(|| format!("{d} {by_mouths} -> {fitted} {n}"))
            });
            let rows: Vec<String> = rows.into_iter().flatten().collect();
            format!("{} parts change their hole count\n{}\n", rows.len(), rows.join("\n"))
        }
        // Every part with a pin half in a hole of its own, which placing it
        // does not offer: to see that what is left out is a composite's
        // inner pins and nothing a builder would put into a beam.
        Some("inner-pins") => {
            let all = parts(catalog);
            let rows = parallel(&all, |(id, d, n)| {
                let cs = catalog.connectors(*id);
                let holes: Vec<(Vec3, Vec3, f32)> = cs
                    .iter()
                    .filter(|c| matches!(c.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole))
                    .map(|c| (c.position + c.axis * c.middle, c.axis, if c.depth > 0.5 { c.depth } else { 20.0 }))
                    .collect();
                // The engine's rule (`litor_snap::technic::Lines::of`): the
                // hole's middle on the half, or the half's on the hole.
                let on = |from: Vec3, axis: Vec3, p: Vec3, lo: f32, hi: f32| {
                    let t = (p - from).dot(axis);
                    (lo..=hi).contains(&t) && (p - from - axis * t).length() <= 1.0
                };
                let inner = cs
                    .iter()
                    .filter(|c| c.kind == ConnectorKind::Pin)
                    .filter(|p| {
                        holes.iter().any(|(centre, axis, depth)| {
                            p.axis.dot(*axis).abs() >= 0.98
                                && (on(p.position, p.axis, *centre, 0.5, 19.5)
                                    || on(*centre, *axis, p.position + p.axis * 10.0, -depth * 0.5 + 0.5, depth * 0.5 - 0.5))
                        })
                    })
                    .count();
                let pins = cs.iter().filter(|c| c.kind == ConnectorKind::Pin).count();
                (inner > 0).then(|| format!("{d}: {inner} of {pins} halves inside its own holes — {n}"))
            });
            let rows: Vec<String> = rows.into_iter().flatten().collect();
            format!("{} parts\n{}\n", rows.len(), rows.join("\n"))
        }
        // Parts with a connector off whole LDU, by kind: where a snap's
        // translation is fractional and rounding the placement to whole
        // LDU puts the part up to half an LDU off its seat.
        Some("fractional") => {
            let all = parts(catalog);
            let rows = parallel(&all, |(id, _, _)| {
                let mut kinds: Vec<&'static str> = catalog
                    .connectors(*id)
                    .iter()
                    .filter(|c| (c.position - c.position.round()).abs().max_element() > 0.05)
                    .map(|c| c.kind.label())
                    .collect();
                kinds.sort_unstable();
                kinds.dedup();
                kinds
            });
            let mut by: BTreeMap<&str, usize> = BTreeMap::new();
            let mut any = 0;
            for r in &rows {
                any += usize::from(!r.is_empty());
                for k in r {
                    *by.entry(k).or_default() += 1;
                }
            }
            format!("{any} of {} parts have a connector off whole LDU; by kind (parts): {by:?}\n", all.len())
        }
        // A saved project through the rig the app builds: every part, then
        // every joint and every part's links. `--file F.litor`, `--parts
        // ID,ID` to ask what was decided about those instances.
        Some("open") => open_impl(catalog, value("--file").as_deref().unwrap_or(""), value("--parts").as_deref()),
        // The connectors of some parts, one a line.
        Some("show") => {
            let mut out = String::new();
            for d in value("--parts").unwrap_or_default().split(',') {
                let Some(p) = catalog.find(d) else { continue };
                let (lo, hi) = catalog.mesh(p).bounds();
                let _ = writeln!(out, "{d} {} box {lo:?}..{hi:?}", catalog.description(p));
                for c in catalog.connectors(p).iter() {
                    let _ = writeln!(out, "  {:?} at {:.2} axis {:.2} depth {:.1} middle {:.1}", c.kind, c.position, c.axis, c.depth, c.middle);
                }
            }
            out
        }
        // Every browsable part and its connectors by kind, one a line, to
        // diff before and after a change to what parts are read as.
        Some("kinds") => {
            let all = parts(catalog);
            let rows = parallel(&all, |(id, d, n)| {
                let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
                for c in catalog.connectors(*id).iter() {
                    *kinds.entry(c.kind.label()).or_default() += 1;
                }
                let kinds: Vec<String> = kinds.iter().map(|(k, n)| format!("{k}={n}")).collect();
                format!("{d}\t{}\t{n}", kinds.join(","))
            });
            rows.join("\n") + "\n"
        }
        // The mates of some sample instances, one a line: where each pair of
        // connectors is and which way it points. `--parts ID,ID`.
        Some("sample-mates") => {
            let sample = litor_build::demo::sample(catalog);
            let catalog = sample.catalog.as_ref().unwrap_or(catalog);
            let want: Vec<u64> = value("--parts").unwrap_or_default().split(',').filter_map(|v| v.parse().ok()).collect();
            let mut out = String::new();
            let name = |id: PartInstanceId| sample.workspace.model().get(id).map(|i| format!("#{} {}", id.0, catalog.designation(i.part))).unwrap_or_default();
            for m in litor_build::connect::mates(sample.workspace.sockets()) {
                if want.contains(&m.male.0.0) || want.contains(&m.female.0.0) {
                    let _ = writeln!(out, "{} {:?} / {} {:?} {:?} pos {:.1} male_pos {:.1} axis {:.2} dist {:.1} along {:.1}", name(m.male.0), m.male.1, name(m.female.0), m.female.1, m.verdict, m.pos, m.male_pos, m.axis, m.distance, m.along);
                }
            }
            out
        }
        // Every part of the sample and its connectors by kind, to diff.
        Some("sample-kinds") => {
            let sample = litor_build::demo::sample(catalog);
            let catalog = sample.catalog.as_ref().unwrap_or(catalog);
            let mut parts: Vec<PartId> = sample.workspace.model().iter().map(|i| i.part).collect();
            parts.sort_unstable();
            parts.dedup();
            let mut out = String::new();
            for p in parts {
                let mut kinds: BTreeMap<&str, usize> = BTreeMap::new();
                for c in catalog.connectors(p).iter() {
                    *kinds.entry(c.kind.label()).or_default() += 1;
                }
                let _ = writeln!(out, "{} {kinds:?}", catalog.designation(p));
            }
            out
        }
        _ => {
            eprintln!("usage: assembly_audit data|place [--out FILE] [--limit N] [--only FAMILY] [--parts A,B]");
            return;
        }
    };
    eprintln!("done in {:?}", started.elapsed());
    match value("--out") {
        Some(path) => std::fs::write(&path, report).expect("the report is written"),
        None => print!("{report}"),
    }
}

/// The sample's rig, as numbers to compare before and after a change to
/// what parts are read as: pieces, joints, links, and a hash of who is
/// joined to whom by what and what each link was decided to be.
fn rig_checksum(catalog: &Catalog) -> String {
    use std::hash::{Hash, Hasher};
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let rig = sample.workspace.rig(catalog);
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for j in &rig.joints {
        (j.parts.0.0, j.parts.1.0, format!("{:?}", j.port)).hash(&mut h);
    }
    for l in &rig.links {
        (l.parts.0.0, l.parts.1.0, format!("{:?}", l.kind), format!("{:?}", l.verdict)).hash(&mut h);
    }
    let mates = litor_build::connect::mates(sample.workspace.sockets());
    let confirmed = mates.iter().filter(|m| m.verdict == litor_build::connect::Verdict::Confirmed).count();
    // `LITOR_RIG_DUMP=file`: every joint, link and mate, one a line, to diff.
    if let Ok(path) = std::env::var("LITOR_RIG_DUMP") {
        let mut lines: Vec<String> = Vec::new();
        let name = |id: PartInstanceId| sample.workspace.model().get(id).map(|i| catalog.designation(i.part).to_owned()).unwrap_or_default();
        for j in &rig.joints {
            lines.push(format!("joint {} {} {} {} {:?}", j.parts.0.0, name(j.parts.0), j.parts.1.0, name(j.parts.1), j.port));
        }
        for s in &rig.segments {
            let mut parts: Vec<u64> = s.parts.iter().map(|p| p.0).collect();
            parts.sort_unstable();
            lines.push(format!("segment {}", parts.iter().map(|p| p.to_string()).collect::<Vec<_>>().join(" ")));
        }
        for l in &rig.links {
            lines.push(format!("link {} {} {} {} {:?} {:?}", l.parts.0.0, name(l.parts.0), l.parts.1.0, name(l.parts.1), l.kind, l.verdict));
        }
        for m in &mates {
            lines.push(format!("mate {} {} {:?} / {} {} {:?} {:?}", m.male.0.0, name(m.male.0), m.male.1, m.female.0.0, name(m.female.0), m.female.1, m.verdict));
        }
        lines.sort();
        std::fs::write(path, lines.join("\n")).expect("the dump is written");
    }
    format!(
        "rig: {} pieces, {} joints, {} links, hash {}; {} sockets, {} mates ({} confirmed)\n",
        rig.segments.len(),
        rig.joints.len(),
        rig.links.len(),
        h.finish(),
        sample.workspace.sockets().len(),
        mates.len(),
        confirmed
    )
}

/// Every browsable part, in designation order.
fn parts(catalog: &Catalog) -> Vec<(PartId, String, String)> {
    let mut out: Vec<_> = catalog.browse().map(|(id, d, n)| (id, d.to_owned(), n.to_owned())).collect();
    out.sort_by(|a, b| a.1.cmp(&b.1));
    out
}

/// Run `f` over `items` on every core, keeping the order.
fn parallel<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = items.len().div_ceil(threads).max(1);
    std::thread::scope(|s| {
        let handles: Vec<_> = items.chunks(chunk).map(|c| s.spawn(|| c.iter().map(&f).collect::<Vec<R>>())).collect();
        handles.into_iter().flat_map(|h| h.join().expect("a worker")).collect()
    })
}

fn table(out: &mut String, head: &[&str], rows: impl IntoIterator<Item = Vec<String>>) {
    let _ = writeln!(out, "| {} |", head.join(" | "));
    let _ = writeln!(out, "|{}|", head.iter().map(|_| "---").collect::<Vec<_>>().join("|"));
    for row in rows {
        let _ = writeln!(out, "| {} |", row.join(" | ").replace('\n', " "));
    }
    let _ = writeln!(out);
}

#[path = "assembly_audit/pattern.rs"]
mod pattern;

mod data {
    use super::*;

    /// What kind of connector a primitive's description says it is part of,
    /// whatever `classify` makes of it.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum Family {
        Stud,
        Tube,
        PinHole,
        AxleHole,
        Pin,
        Axle,
        Bush,
        Clip,
        Hinge,
    }

    pub fn family(description: &str) -> Option<Family> {
        let d = description.trim().trim_start_matches('~').trim();
        if d.contains("Negative") || d.starts_with("Moved to") {
            return None;
        }
        if d.starts_with("Stud Tube") || d.starts_with("Stud Duplo Tube") || d.contains("Quatro Tube") || d.starts_with("Underside Stud") {
            return Some(Family::Tube);
        }
        if d.starts_with("Stud") {
            return Some(Family::Stud);
        }
        if d.contains("Peg Hole") || d.contains("Connector Hole") || d.starts_with("Technic Beam Hole") {
            return Some(Family::PinHole);
        }
        if d.starts_with("Technic Axle Hole") || d.starts_with("Technic Axle Sleeve") {
            return Some(Family::AxleHole);
        }
        if d.starts_with("Technic Axle") {
            // The outline of one, which a hole is drawn with too.
            if d.contains("Perimeter") || d.contains("Edges") || d.contains("Edge Half") || d.contains("Base Surface") {
                return None;
            }
            return Some(Family::Axle);
        }
        if d.starts_with("Technic Pin") || d.starts_with("Technic Friction Pin") {
            return Some(Family::Pin);
        }
        if d.starts_with("Technic Bush") {
            return Some(Family::Bush);
        }
        if d.contains("Click Lock Hinge") {
            return Some(Family::Hinge);
        }
        if d.contains("Clip") {
            return Some(Family::Clip);
        }
        None
    }

    /// One primitive reference met walking a part.
    #[derive(Debug, Clone)]
    struct Met {
        description: String,
        kind: Option<ConnectorKind>,
        family: Option<Family>,
        pos: Vec3,
        /// The outermost primitive above it that `classify` read as a
        /// connector: its kind, its description, where it is.
        outer: Option<(ConnectorKind, String, Vec3)>,
    }

    fn walk(
        library: &litor_ldraw::Library,
        root: &Path,
        name: &str,
        transform: Mat4,
        outer: Option<(ConnectorKind, String, Vec3)>,
        depth: usize,
        out: &mut Vec<Met>,
    ) {
        if depth > 16 {
            return;
        }
        let Ok(file) = library.file(name) else { return };
        for command in &file.commands {
            let Command::SubFile { transform: t, name: child, .. } = command else { continue };
            let child = litor_ldraw::parse::normalize_name(child);
            let at = transform * *t;
            let primitive = root.join("p").join(&child).is_file();
            let mut next = outer.clone();
            if primitive {
                let description = library.file(&child).ok().and_then(|f| f.description.clone()).unwrap_or_default();
                let kind = connectors::classify(&description);
                let pos = at.transform_point3(Vec3::ZERO);
                out.push(Met {
                    description: description.clone(),
                    kind,
                    family: family(&description),
                    pos,
                    outer: outer.clone(),
                });
                if let (None, Some(kind)) = (&outer, kind) {
                    next = Some((kind, description, pos));
                }
            }
            walk(library, root, &child, at, next, depth + 1, out);
        }
    }

    /// The triangles of a part's mesh.
    fn triangles(catalog: &Catalog, id: PartId) -> Vec<[Vec3; 3]> {
        let mesh = catalog.mesh(id);
        mesh.indices
            .chunks_exact(3)
            .map(|t| [0, 1, 2].map(|k| Vec3::from(mesh.vertices[t[k] as usize].position)))
            .collect()
    }

    /// How far the part's material runs along a line through `centre`
    /// within `rmax` of it, as one stretch containing `at`: the triangles
    /// all of whose corners are that near the line, merged where they meet.
    pub fn extent(tris: &[[Vec3; 3]], centre: Vec3, axis: Vec3, rmin: f32, rmax: f32, at: f32, reach: f32) -> Option<(f32, f32)> {
        let mut spans: Vec<(f32, f32)> = tris
            .iter()
            .filter_map(|tri| {
                let mut lo = f32::MAX;
                let mut hi = f32::MIN;
                for v in tri {
                    let d = *v - centre;
                    let t = d.dot(axis);
                    let r = (d - axis * t).length();
                    if r > rmax || r < rmin || (t - at).abs() > reach {
                        return None;
                    }
                    lo = lo.min(t);
                    hi = hi.max(t);
                }
                Some((lo, hi))
            })
            .collect();
        spans.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut merged: Vec<(f32, f32)> = Vec::new();
        for (lo, hi) in spans {
            match merged.last_mut() {
                Some(last) if lo <= last.1 + 0.6 => last.1 = last.1.max(hi),
                _ => merged.push((lo, hi)),
            }
        }
        merged
            .iter()
            .copied()
            .find(|(lo, hi)| *lo <= at + 0.6 && *hi >= at - 0.6)
    }

    #[derive(Default)]
    struct PartFindings {
        designation: String,
        description: String,
        kinds: BTreeMap<&'static str, usize>,
        /// Family drawn with, kind it should give, given none.
        missing: Vec<&'static str>,
        unclassified: Vec<String>,
        nested: Vec<(String, String, bool)>,
        groups: Vec<String>,
        holes: Vec<String>,
        holes_checked: usize,
        holes_unmeasured: usize,
        pins: Vec<String>,
        pins_checked: usize,
        axles: Vec<String>,
        axles_checked: usize,
        duplicates: Vec<String>,
        studs: Vec<String>,
        studs_checked: usize,
        technic_named_bare: bool,
        /// The joint its name says it is, none of whose connectors is read.
        joint_unread: Option<&'static str>,
    }

    fn audit(catalog: &Catalog, library: &litor_ldraw::Library, root: &Path, id: PartId, designation: &str, description: &str) -> PartFindings {
        let mut f = PartFindings { designation: designation.to_owned(), description: description.to_owned(), ..Default::default() };
        let found = catalog.connectors(id);
        for c in found.iter() {
            *f.kinds.entry(c.kind.label()).or_default() += 1;
        }
        let has = |k: ConnectorKind| found.iter().any(|c| c.kind == k);

        // The primitives it is drawn with.
        let mut met = Vec::new();
        walk(library, root, &format!("{designation}.dat"), litor_ldraw::LDRAW_TO_LITOR, None, 0, &mut met);
        let offset = Vec3::from(catalog.origin_offset(id));
        let mut families: Vec<Family> = Vec::new();
        for m in &met {
            if let Some(fam) = m.family
                && m.outer.is_none()
                && !families.contains(&fam)
            {
                families.push(fam);
            }
            if m.kind.is_none() && m.outer.is_none() && !m.description.contains("Group") && !connectors::is_pin_piece(m.description.trim_start_matches('~')) && matches!(m.family, Some(Family::Pin | Family::PinHole | Family::AxleHole | Family::Axle | Family::Stud)) {
                f.unclassified.push(m.description.clone());
            }
            if let (Some(kind), Some((outer, od, opos))) = (m.kind, &m.outer) {
                // A hole drawn with its mouths, an axle with its tips, are
                // one line: what matters there is being off it.
                let lined = matches!(kind, ConnectorKind::PinHole | ConnectorKind::AxleHole | ConnectorKind::Axle);
                let produced = connectors::counts_inside(Some(*outer), kind);
                let apart = produced && (kind != *outer || if lined { false } else { m.pos.distance(*opos) > 0.5 });
                f.nested.push((od.clone(), m.description.clone(), apart));
            }
            if m.kind.is_some() && m.outer.is_none() && m.description.contains("Group") {
                f.groups.push(m.description.clone());
            }
        }
        f.unclassified.sort();
        f.unclassified.dedup();
        f.nested.sort();
        f.nested.dedup();
        f.groups.sort();
        f.groups.dedup();
        for (fam, kind, label) in [
            (Family::Pin, ConnectorKind::Pin, "pin"),
            (Family::PinHole, ConnectorKind::PinHole, "pin hole"),
            (Family::AxleHole, ConnectorKind::AxleHole, "axle hole"),
            (Family::Axle, ConnectorKind::Axle, "axle"),
            (Family::Stud, ConnectorKind::Stud, "stud"),
        ] {
            if families.contains(&fam) && !has(kind) {
                f.missing.push(label);
            }
        }
        let technic = [ConnectorKind::Pin, ConnectorKind::PinHole, ConnectorKind::Axle, ConnectorKind::AxleHole];
        f.technic_named_bare = description.contains("Technic")
            && !description.starts_with("Sticker")
            && !description.starts_with('~')
            && !technic.iter().any(|k| has(*k));
        let _ = offset;
        if let Some(port) = litor_parts::joints::port_of(description)
            && !description.starts_with("Sticker")
            && !description.starts_with('~')
        {
            let kinds = litor_build::coverage::kinds_of(port);
            if !kinds.is_empty() && !kinds.iter().any(|k| has(*k)) {
                f.joint_unread = Some(port.label());
            }
        }

        let tris = triangles(catalog, id);

        // Holes: their two mouths against where the bore ends.
        for c in found.iter().filter(|c| matches!(c.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole)) {
            f.holes_checked += 1;
            let middle = c.position + c.axis * c.middle;
            let depth = if c.depth > 0.5 { c.depth } else { 20.0 };
            if c.depth <= 0.5 {
                f.holes_unmeasured += 1;
            }
            match extent(&tris, middle, c.axis, 0.0, 8.3, 0.0, 60.0) {
                None => f.holes.push(format!("{} with no bore around it at {:.1?}", c.kind.label(), middle.to_array())),
                Some((lo, hi)) => {
                    let (want_lo, want_hi) = (-depth * 0.5, depth * 0.5);
                    if (lo - want_lo).abs() > 0.5 || (hi - want_hi).abs() > 0.5 {
                        f.holes.push(format!(
                            "{} {} {} at {:.1?}: mouths {:+.1}..{:+.1}, bore {:+.1}..{:+.1}",
                            c.kind.label(),
                            if c.depth <= 0.5 { "unmeasured," } else { "measured," },
                            if ((lo + hi) * 0.5).abs() > 0.5 { "middle off" } else { "depth off" },
                            middle.to_array(),
                            want_lo,
                            want_hi,
                            lo,
                            hi
                        ));
                    }
                }
            }
        }
        // Pins: a shaft from the collar to the tip.
        let pins: Vec<_> = found.iter().filter(|c| c.kind == ConnectorKind::Pin).collect();
        for (i, p) in pins.iter().enumerate() {
            f.pins_checked += 1;
            // The shaft is radius 6, ribs a little over; the collar 8.
            match extent(&tris, p.position, p.axis, 3.0, 6.6, 3.0, 50.0) {
                None => f.pins.push(format!("pin at {:.1?} along {:.2?}: no shaft beyond its start", p.position.to_array(), p.axis.to_array())),
                Some((_, hi)) if hi < 15.0 => f.pins.push(format!("pin at {:.1?} along {:.2?}: shaft only {hi:.1} long", p.position.to_array(), p.axis.to_array())),
                _ => {}
            }
            for q in &pins[i + 1..] {
                let d = q.position - p.position;
                let along = d.dot(p.axis);
                let across = (d - p.axis * along).length();
                if p.axis.dot(q.axis) > 0.99 && across < 1.0 && along.abs() > 1.0 && along.abs() < 19.0 {
                    f.duplicates.push(format!("pins {:.1}  apart on one line, overlapping halves at {:.1?}", along.abs(), p.position.to_array()));
                }
                if p.axis.dot(q.axis) < -0.99 && across > 1.0 && across < 6.0 {
                    f.duplicates.push(format!("pins side by side {across:.1} apart at {:.1?}", p.position.to_array()));
                }
            }
        }
        // Axles: the stretch between their tips against the name.
        let axle_tips: Vec<_> = found.iter().filter(|c| c.kind == ConnectorKind::Axle).collect();
        if !axle_tips.is_empty() {
            let mut lines: Vec<(Vec3, Vec3, f32, f32, usize)> = Vec::new();
            for t in &axle_tips {
                match lines.iter_mut().find(|(o, a, ..)| {
                    let d = t.position - *o;
                    a.dot(t.axis).abs() > 0.98 && (d - *a * d.dot(*a)).length() <= 1.0
                }) {
                    Some((o, a, lo, hi, n)) => {
                        let s = (t.position - *o).dot(*a);
                        *lo = lo.min(s);
                        *hi = hi.max(s);
                        *n += 1;
                    }
                    None => lines.push((t.position, t.axis, 0.0, 0.0, 1)),
                }
            }
            let named = litor_parts::length::from_description(description);
            for (o, a, lo, hi, n) in &lines {
                f.axles_checked += 1;
                let len = hi - lo;
                if *n == 1 || len < 1.0 {
                    f.axles.push(format!("lone axle tip at {:.1?} along {:.2?}", o.to_array(), a.to_array()));
                    continue;
                }
                // The shaft's own extent, radius 6 (the cross's arms).
                let shaft = extent(&tris, *o, *a, 0.0, 6.4, (lo + hi) * 0.5, 400.0);
                if let Some((slo, shi)) = shaft
                    && ((slo - lo).abs() > 1.0 || (shi - hi).abs() > 1.0)
                    && lines.len() == 1
                {
                    f.axles.push(format!("axle tips {lo:+.1}..{hi:+.1} ({len:.1}), shaft {slo:+.1}..{shi:+.1}"));
                }
                if let Some((length, _)) = named
                    && description.starts_with("Technic Axle")
                    && lines.len() == 1
                    && (length.in_ldu() - len).abs() > 1.0
                {
                    f.axles.push(format!("axle {len:.1} between its tips, its name says {}", length.in_ldu()));
                }
            }
        }
        // Coincident connectors of one kind.
        for (i, a) in found.iter().enumerate() {
            for b in &found[i + 1..] {
                if a.kind == b.kind && a.position.distance(b.position) < 1.5 && a.axis.dot(b.axis).abs() > 0.9 {
                    f.duplicates.push(format!("two {} at {:.1?}", a.kind.label(), a.position.to_array()));
                }
            }
        }
        // Studs: a stud's wall around it, on the side it points to.
        for s in found.iter().filter(|c| c.kind == ConnectorKind::Stud) {
            f.studs_checked += 1;
            // A stud is radius 6, a Duplo stud about twice that.
            let wall = |at: f32| extent(&tris, s.position, s.axis, 5.0, 6.6, at, 2.5).or_else(|| extent(&tris, s.position, s.axis, 11.0, 12.6, at, 4.5));
            let out = wall(2.0);
            let back = wall(-2.0);
            match (out, back) {
                (Some(_), _) => {}
                (None, Some(_)) => f.studs.push(format!("stud at {:.1?} points into its part ({:.2?})", s.position.to_array(), s.axis.to_array())),
                (None, None) => f.studs.push(format!("stud at {:.1?}: no stud there", s.position.to_array())),
            }
        }
        f
    }

    pub fn run(catalog: &Catalog, limit: usize, only: Option<&str>) -> String {
        let root = catalog.ldraw_root().expect("a library").to_path_buf();
        let library = litor_ldraw::Library::open(&root).expect("the library opens");
        let mut parts = parts(catalog);
        if let Some(only) = only {
            parts.retain(|(_, d, _)| only.split(',').any(|x| x == d));
        }
        eprintln!("{} parts", parts.len());
        let found = parallel(&parts, |(id, d, n)| audit(catalog, &library, &root, *id, d, n));
        if only.is_some() {
            let mut out = String::new();
            for (f, (id, ..)) in found.iter().zip(&parts) {
                let _ = writeln!(out, "{} {} {:?}", f.designation, f.description, f.kinds);
                for c in catalog.connectors(*id).iter() {
                    let _ = writeln!(out, "  {:10} {:6.1?} {:5.2?} depth {:.1} middle {:.1}", c.kind.label(), c.position.to_array(), c.axis.to_array(), c.depth, c.middle);
                }
                for line in f.missing.iter().map(|m| format!("missing {m}")).chain(f.unclassified.iter().map(|u| format!("unread {u}"))).chain(f.nested.iter().map(|n| format!("nested {n:?}"))).chain(f.holes.iter().cloned()).chain(f.pins.iter().cloned()).chain(f.axles.iter().cloned()).chain(f.duplicates.iter().cloned()).chain(f.studs.iter().cloned()) {
                    let _ = writeln!(out, "  ! {line}");
                }
            }
            return out;
        }

        let mut out = String::new();
        let _ = writeln!(out, "## 1. Connector data, every browsable part ({} parts)\n", found.len());

        // Counts by kind.
        let mut by_kind: BTreeMap<&str, (usize, usize)> = BTreeMap::new();
        for f in &found {
            for (k, n) in &f.kinds {
                let e = by_kind.entry(k).or_default();
                e.0 += 1;
                e.1 += n;
            }
        }
        let _ = writeln!(out, "### Connectors by kind\n");
        table(&mut out, &["kind", "parts", "connectors"], by_kind.iter().map(|(k, (p, n))| vec![k.to_string(), p.to_string(), n.to_string()]));

        let count = |pred: &dyn Fn(&PartFindings) -> bool| found.iter().filter(|f| pred(f)).count();
        let _ = writeln!(out, "### Summary of findings\n");
        let holes_checked: usize = found.iter().map(|f| f.holes_checked).sum();
        let holes_bad: usize = found.iter().map(|f| f.holes.len()).sum();
        let holes_unmeasured: usize = found.iter().map(|f| f.holes_unmeasured).sum();
        let pins_checked: usize = found.iter().map(|f| f.pins_checked).sum();
        let pins_bad: usize = found.iter().map(|f| f.pins.len()).sum();
        let axles_checked: usize = found.iter().map(|f| f.axles_checked).sum();
        let axles_bad: usize = found.iter().map(|f| f.axles.len()).sum();
        let studs_checked: usize = found.iter().map(|f| f.studs_checked).sum();
        let studs_bad: usize = found.iter().map(|f| f.studs.len()).sum();
        table(
            &mut out,
            &["finding", "parts", "items"],
            [
                vec!["drawn with a connector primitive, given no connector of that kind".into(), count(&|f| !f.missing.is_empty()).to_string(), found.iter().map(|f| f.missing.len()).sum::<usize>().to_string()],
                vec!["connector-family primitive `classify` does not read".into(), count(&|f| !f.unclassified.is_empty()).to_string(), found.iter().map(|f| f.unclassified.len()).sum::<usize>().to_string()],
                vec!["a connector read inside another, elsewhere or of another kind".into(), count(&|f| f.nested.iter().any(|n| n.2)).to_string(), found.iter().map(|f| f.nested.iter().filter(|n| n.2).count()).sum::<usize>().to_string()],
                vec!["a stud *group* read as one stud more".into(), count(&|f| !f.groups.is_empty()).to_string(), found.iter().map(|f| f.groups.len()).sum::<usize>().to_string()],
                vec![format!("hole mouths off the bore by > 0.5 LDU (of {holes_checked} holes, {holes_unmeasured} unmeasured)"), count(&|f| !f.holes.is_empty()).to_string(), holes_bad.to_string()],
                vec![format!("pin with no shaft from its collar (of {pins_checked})"), count(&|f| !f.pins.is_empty()).to_string(), pins_bad.to_string()],
                vec![format!("axle tips off its shaft or its name (of {axles_checked} axles)"), count(&|f| !f.axles.is_empty()).to_string(), axles_bad.to_string()],
                vec!["duplicated / overlapping connectors".into(), count(&|f| !f.duplicates.is_empty()).to_string(), found.iter().map(|f| f.duplicates.len()).sum::<usize>().to_string()],
                vec![format!("stud with no stud there or facing in (of {studs_checked})"), count(&|f| !f.studs.is_empty()).to_string(), studs_bad.to_string()],
                vec!["\"Technic\" in the name, no pin, axle or hole read".into(), count(&|f| f.technic_named_bare).to_string(), "".into()],
                vec!["named a joint (ball, socket, clip, bar, hinge, turntable), none of its connectors read".into(), count(&|f| f.joint_unread.is_some()).to_string(), "".into()],
            ],
        );

        // Unread primitives, by description.
        let mut unread: BTreeMap<&str, usize> = BTreeMap::new();
        for f in &found {
            for d in &f.unclassified {
                *unread.entry(d).or_default() += 1;
            }
        }
        let mut unread: Vec<_> = unread.into_iter().collect();
        unread.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let _ = writeln!(out, "### Connector-family primitives read as nothing, by parts using them\n");
        table(&mut out, &["primitive description", "parts"], unread.iter().take(limit * 2).map(|(d, n)| vec![format!("`{d}`"), n.to_string()]));

        let mut nested: BTreeMap<(String, String, bool), usize> = BTreeMap::new();
        for f in &found {
            for n in &f.nested {
                *nested.entry(n.clone()).or_default() += 1;
            }
        }
        let mut nested: Vec<_> = nested.into_iter().collect();
        nested.sort_by(|a, b| b.0.2.cmp(&a.0.2).then(b.1.cmp(&a.1)));
        let _ = writeln!(out, "### Connectors read inside other connectors (outer → inner), by parts\n");
        table(
            &mut out,
            &["outer primitive", "inner primitive", "elsewhere / other kind", "parts"],
            nested.iter().take(limit * 2).map(|((o, i, apart), n)| vec![format!("`{o}`"), format!("`{i}`"), if *apart { "yes" } else { "same place" }.into(), n.to_string()]),
        );

        let mut groups: BTreeMap<&str, usize> = BTreeMap::new();
        for f in &found {
            for d in &f.groups {
                *groups.entry(d).or_default() += 1;
            }
        }
        let _ = writeln!(out, "### Stud groups read as a stud of their own\n");
        table(&mut out, &["group primitive", "parts"], groups.iter().take(limit * 2).map(|(d, n)| vec![format!("`{d}`"), n.to_string()]));

        let mut missing: BTreeMap<&str, Vec<&PartFindings>> = BTreeMap::new();
        for f in &found {
            for m in &f.missing {
                missing.entry(m).or_default().push(f);
            }
        }
        let _ = writeln!(out, "### Drawn with a connector, given none of that kind\n");
        for (kind, list) in &missing {
            let _ = writeln!(out, "**{kind}** — {} parts: {}\n", list.len(), list.iter().take(limit).map(|f| format!("{} ({})", f.designation, f.description)).collect::<Vec<_>>().join("; "));
        }

        let lists: [(&str, &dyn Fn(&PartFindings) -> &Vec<String>); 5] = [
            ("Holes whose mouths are not where the bore ends", &|f| &f.holes),
            ("Pins with no shaft beyond the collar", &|f| &f.pins),
            ("Axles", &|f| &f.axles),
            ("Duplicated and overlapping connectors", &|f| &f.duplicates),
            ("Studs with no stud there", &|f| &f.studs),
        ];
        for (title, get) in lists {
            let mut offenders: Vec<&PartFindings> = found.iter().filter(|f| !get(f).is_empty()).collect();
            offenders.sort_by(|a, b| get(b).len().cmp(&get(a).len()).then(a.designation.cmp(&b.designation)));
            let _ = writeln!(out, "### {title} — {} parts, worst first\n", offenders.len());
            table(
                &mut out,
                &["part", "description", "n", "first"],
                offenders.iter().take(limit).map(|f| vec![f.designation.clone(), f.description.clone(), get(f).len().to_string(), get(f).iter().take(2).cloned().collect::<Vec<_>>().join("; ")]),
            );
            // By the shape of the finding: what an offender most often says.
            let mut shapes: BTreeMap<String, usize> = BTreeMap::new();
            for f in &offenders {
                for line in get(f) {
                    let shape: String = line.split(" at ").next().unwrap_or(line).chars().filter(|c| !c.is_ascii_digit()).collect();
                    *shapes.entry(shape).or_default() += 1;
                }
            }
            if shapes.len() > 1 {
                let mut shapes: Vec<_> = shapes.into_iter().collect();
                shapes.sort_by(|a, b| b.1.cmp(&a.1));
                let _ = writeln!(out, "By shape: {}\n", shapes.iter().take(8).map(|(s, n)| format!("{n}× \"{}\"", s.trim())).collect::<Vec<_>>().join(", "));
            }
        }

        // The holes of the parts a Technic model is built of — beams,
        // liftarms, Technic bricks and connectors — on their own: the
        // worst offenders above are motors and hubs.
        let common: Vec<&PartFindings> = found
            .iter()
            .filter(|f| {
                ["Technic Beam", "Technic Brick", "Technic Liftarm", "Technic Connector", "Technic Cross Block", "Technic Bush", "Technic Plate", "Technic Gear", "Technic Axle and Pin"]
                    .iter()
                    .any(|p| f.description.starts_with(p))
                    && !f.holes.is_empty()
            })
            .collect();
        let _ = writeln!(out, "### Holes off their bore on beams, liftarms, Technic bricks, connectors, bushes, gears — {} parts\n", common.len());
        table(
            &mut out,
            &["part", "description", "n", "first"],
            common.iter().take(limit * 3).map(|f| vec![f.designation.clone(), f.description.clone(), f.holes.len().to_string(), f.holes.iter().take(2).cloned().collect::<Vec<_>>().join("; ")]),
        );

        let mut unread_joints: BTreeMap<&str, Vec<&PartFindings>> = BTreeMap::new();
        for f in &found {
            if let Some(port) = f.joint_unread {
                unread_joints.entry(port).or_default().push(f);
            }
        }
        let _ = writeln!(out, "### Named a joint, none of its connectors read\n");
        table(
            &mut out,
            &["joint", "parts", "first"],
            unread_joints.iter().map(|(port, list)| vec![port.to_string(), list.len().to_string(), list.iter().take(limit).map(|f| format!("{} ({})", f.designation, f.description)).collect::<Vec<_>>().join("; ")]),
        );

        let bare: Vec<&PartFindings> = found.iter().filter(|f| f.technic_named_bare).collect();
        let _ = writeln!(out, "### \"Technic\" in the name, no pin, axle or hole read — {} parts\n", bare.len());
        let _ = writeln!(out, "{}\n", bare.iter().take(limit * 2).map(|f| format!("{} ({})", f.designation, f.description)).collect::<Vec<_>>().join("; "));
        out
    }
}

mod place {
    use super::*;
    use litor_snap::Socket;

    /// A joint family: what the moving part carries, what it is aimed at.
    #[derive(Debug, Clone, Copy)]
    struct Family {
        name: &'static str,
        /// The moving part's connector.
        mine: ConnectorKind,
        /// The partners, as (designation, fixture).
        partners: &'static [(&'static str, Fixture)],
        /// Which of the partner's connectors are aimed at.
        theirs: ConnectorKind,
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Fixture {
        /// The partner alone, at the origin.
        Alone,
        /// A pin 3673 standing in the partner's first hole that faces up:
        /// for a hole going onto a pin.
        StandingPin,
        /// An axle 3705 standing in the partner's first hole.
        StandingAxle,
    }

    const FAMILIES: &[Family] = &[
        Family { name: "stud-on-studs", mine: ConnectorKind::StudTube, theirs: ConnectorKind::Stud, partners: &[("3001", Fixture::Alone), ("3020", Fixture::Alone), ("3003", Fixture::Alone)] },
        Family { name: "studs-under-tubes", mine: ConnectorKind::Stud, theirs: ConnectorKind::StudTube, partners: &[("3001", Fixture::Alone), ("3020", Fixture::Alone), ("3003", Fixture::Alone)] },
        Family { name: "on-a-side-stud", mine: ConnectorKind::StudTube, theirs: ConnectorKind::Stud, partners: &[("87087", Fixture::Alone), ("99781", Fixture::Alone)] },
        Family { name: "pin-into-pin-hole", mine: ConnectorKind::Pin, theirs: ConnectorKind::PinHole, partners: &[("32523", Fixture::Alone), ("3700", Fixture::Alone), ("32063", Fixture::Alone)] },
        Family { name: "axle-into-axle-hole", mine: ConnectorKind::Axle, theirs: ConnectorKind::AxleHole, partners: &[("41677", Fixture::Alone), ("32064a", Fixture::Alone), ("3713", Fixture::Alone)] },
        // The same, into the holes drawn by hand: a gear's cross, a cone's (see `litor_ldraw::crosses`).
        Family { name: "axle-into-drawn-hole", mine: ConnectorKind::Axle, theirs: ConnectorKind::AxleHole, partners: &[("3648b", Fixture::Alone), ("3648a", Fixture::Alone), ("3942c", Fixture::Alone)] },
        Family { name: "axle-into-round-hole", mine: ConnectorKind::Axle, theirs: ConnectorKind::PinHole, partners: &[("32523", Fixture::Alone), ("3700", Fixture::Alone)] },
        Family { name: "pin-hole-onto-pin", mine: ConnectorKind::PinHole, theirs: ConnectorKind::Pin, partners: &[("32523", Fixture::StandingPin), ("3700", Fixture::StandingPin)] },
        Family { name: "axle-hole-onto-axle", mine: ConnectorKind::AxleHole, theirs: ConnectorKind::Axle, partners: &[("32523", Fixture::StandingAxle), ("3700", Fixture::StandingAxle)] },
        Family { name: "bar-into-clip", mine: ConnectorKind::Bar, theirs: ConnectorKind::Clip, partners: &[("4085c", Fixture::Alone), ("15712", Fixture::Alone)] },
        Family { name: "clip-onto-bar", mine: ConnectorKind::Clip, theirs: ConnectorKind::Bar, partners: &[("2540", Fixture::Alone), ("87994", Fixture::Alone)] },
        Family { name: "bar-into-bar-hole", mine: ConnectorKind::Bar, theirs: ConnectorKind::BarHole, partners: &[("85861", Fixture::Alone), ("6141", Fixture::Alone)] },
        Family { name: "bar-hole-onto-bar", mine: ConnectorKind::BarHole, theirs: ConnectorKind::Bar, partners: &[("2540", Fixture::Alone), ("30374", Fixture::Alone)] },
        // A Joint-8 socket, a towball's, a Technic one: the three sizes.
        Family { name: "ball-into-socket", mine: ConnectorKind::Ball, theirs: ConnectorKind::Socket, partners: &[("14418", Fixture::Alone), ("3730", Fixture::Alone), ("32174", Fixture::Alone)] },
        Family { name: "socket-onto-ball", mine: ConnectorKind::Socket, theirs: ConnectorKind::Ball, partners: &[("14417", Fixture::Alone), ("2736", Fixture::Alone), ("32474", Fixture::Alone)] },
        Family { name: "hinge-finger-into-fork", mine: ConnectorKind::HingeFinger, theirs: ConnectorKind::HingeFork, partners: &[("44302a", Fixture::Alone), ("30365", Fixture::Alone)] },
        Family { name: "hinge-fork-onto-finger", mine: ConnectorKind::HingeFork, theirs: ConnectorKind::HingeFinger, partners: &[("44301a", Fixture::Alone), ("30383", Fixture::Alone)] },
        Family { name: "turntable-top-onto-base", mine: ConnectorKind::TurntableTop, theirs: ConnectorKind::TurntableBase, partners: &[("3680", Fixture::Alone), ("3403", Fixture::Alone)] },
        Family { name: "turntable-base-under-top", mine: ConnectorKind::TurntableBase, theirs: ConnectorKind::TurntableTop, partners: &[("3679", Fixture::Alone), ("3404", Fixture::Alone)] },
    ];

    /// What went wrong with one try.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
    pub enum Failure {
        /// Nothing took it.
        NoSnap,
        /// It snapped onto another part than the one aimed at.
        WrongJoint,
        /// Onto the part aimed at, by another joint than the family's: a
        /// plate's tube onto the stud beside the clip pointed at, a wheel's
        /// pin hole onto the axle rather than its axle hole. Counted apart:
        /// some of it is a choice a builder would make too.
        OtherJoint,
        /// The seat it snapped to is refused under Prevent.
        Refused,
        /// The model refused the click.
        ClickRefused,
        /// Put there, it is joined to nothing.
        NotJoined,
        /// Joined, but not by the connector aimed at.
        WrongTarget,
        /// A pin's collar not flush, an axle not as deep as the hole, a
        /// stud not fully down.
        NotFlush,
        /// A part held upright, put on a stud on top, turned over or on its
        /// side; a part on a pin turned to stand up from what it is on.
        Orientation,
        /// Turned a quarter about its joint, it comes off or is refused.
        TurnBreaks,
        /// A ball put in a socket of another size, or the socket on it.
        WrongSize,
    }

    impl Failure {
        fn label(self) -> &'static str {
            match self {
                Self::NoSnap => "no snap",
                Self::WrongJoint => "onto another part",
                Self::OtherJoint => "another joint on the part aimed at",
                Self::Refused => "seat refused under Prevent",
                Self::ClickRefused => "click refused",
                Self::NotJoined => "not joined afterwards",
                Self::WrongTarget => "not on the connector aimed at",
                Self::NotFlush => "not flush / wrong depth",
                Self::Orientation => "orientation",
                Self::TurnBreaks => "turn about the joint breaks it",
                Self::WrongSize => "a ball in a socket of another size",
            }
        }
    }

    fn sample(mut ids: Vec<(PartId, String, String)>, n: usize) -> Vec<(PartId, String, String)> {
        if ids.len() <= n {
            return ids;
        }
        // Every k-th, in designation order: stratified across the library's
        // numbering, which keeps families of parts together.
        ids.sort_by(|a, b| a.1.cmp(&b.1));
        let step = ids.len() as f32 / n as f32;
        (0..n).map(|i| ids[(i as f32 * step) as usize].clone()).collect()
    }

    fn put(w: &mut Workspace, catalog: &Catalog, designation: &str, pos: Pos, orient: Orientation) -> Option<PartInstanceId> {
        w.add_part(catalog, catalog.find(designation)?, 1, pos, orient, StepId::FIRST).ok()
    }

    fn turn(from: Vec3, to: Vec3, from_up: Vec3, to_up: Vec3) -> Orientation {
        Orientation::ALL
            .into_iter()
            .find(|o| o.apply_f32(from).distance(to) < 1e-4 && o.apply_f32(from_up).distance(to_up) < 1e-4)
            .expect("a lattice turn")
    }

    /// The fixture: the partner, and a pin or an axle standing in it.
    fn fixture(catalog: &Catalog, partner: &str, fixture: Fixture) -> Option<(Workspace, PartInstanceId)> {
        let mut w = Workspace::new();
        let base = put(&mut w, catalog, partner, Pos::new(0, 0, 0), Orientation::IDENTITY)?;
        let hole = |w: &Workspace| -> Option<Socket> {
            w.sockets()
                .of_owner(base)
                .map(|(_, s)| *s)
                .filter(|s| matches!(s.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole) && s.axis.y.abs() > 0.99 || matches!(s.kind, ConnectorKind::PinHole) && s.axis.z.abs() > 0.99)
                .min_by(|a, b| a.pos.length().total_cmp(&b.pos.length()))
        };
        match fixture {
            Fixture::Alone => Some((w, base)),
            Fixture::StandingPin => {
                let h = hole(&w)?;
                let axis = if h.axis.dot(Vec3::Y).abs() > 0.99 { Vec3::Y } else { Vec3::Z };
                let middle = h.pos + h.axis * h.middle;
                let depth = if h.depth > 0.5 { h.depth } else { 20.0 };
                // 3673's collar is at its middle, 8 up from its underside, along X.
                let o = turn(Vec3::X, axis, Vec3::Y, if axis == Vec3::Y { Vec3::X } else { Vec3::Y });
                let collar = middle + axis * depth * 0.5;
                let at = collar - o.apply_f32(Vec3::new(0.0, 8.0, 0.0));
                let pin = put(&mut w, catalog, "3673", Pos::new(at.x.round() as i32, at.y.round() as i32, at.z.round() as i32), o)?;
                Some((w, pin))
            }
            Fixture::StandingAxle => {
                let h = hole(&w)?;
                let axis = if h.axis.dot(Vec3::Y).abs() > 0.99 { Vec3::Y } else { Vec3::Z };
                let middle = h.pos + h.axis * h.middle;
                let depth = if h.depth > 0.5 { h.depth } else { 20.0 };
                // 3705: along X, 80 long, axis 6 up its underside? Read it.
                let axle = catalog.find("3705")?;
                let tips: Vec<_> = catalog.connectors(axle).iter().filter(|c| c.kind == ConnectorKind::Axle).copied().collect();
                let lo = tips.iter().map(|c| c.position).min_by(|a, b| a.x.total_cmp(&b.x))?;
                let o = turn(Vec3::X, axis, Vec3::Y, if axis == Vec3::Y { Vec3::X } else { Vec3::Y });
                // Its low tip flush with the hole's far face.
                let far = middle - axis * depth * 0.5;
                let at = far - o.apply_f32(lo);
                let id = put(&mut w, catalog, "3705", Pos::new(at.x.round() as i32, at.y.round() as i32, at.z.round() as i32), o)?;
                Some((w, id))
            }
        }
    }

    fn joined(w: &Workspace, a: PartInstanceId, b: PartInstanceId) -> bool {
        w.relations().iter().any(|r| r.state == litor_build::connect::RelationState::Confirmed && (r.parts == (a, b) || r.parts == (b, a)))
    }

    /// The eyes a target is aimed at from: out of it along its axis, tilted
    /// three ways, and for a line from the side too.
    pub(crate) fn eyes(target: &Socket) -> Vec<Vec3> {
        let a = target.axis.normalize_or(Vec3::Y);
        let side = if a.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let other = a.cross(side).normalize();
        let mut out = vec![
            target.pos + (a * 200.0 + side * 70.0 + other * 110.0),
            target.pos + (a * 200.0 - side * 60.0 + other * 40.0),
        ];
        match target.kind {
            // A hole is a line: in from either end, underneath included.
            ConnectorKind::PinHole | ConnectorKind::AxleHole => out.push(target.pos + (-a * 200.0 + side * 50.0 - other * 90.0)),
            // Anything else from the other side, but from above: a builder
            // does not look up through the table at a clip.
            _ if !target.kind.axis_is_directional() => {
                let flat = Vec3::new(-a.x, 0.0, -a.z).normalize_or(Vec3::X);
                out.push(target.pos + flat * 200.0 + Vec3::new(0.0, 120.0, 0.0) + other.cross(Vec3::Y).normalize_or_zero() * 40.0);
            }
            _ => out.push(target.pos + (a * 200.0 + other * -120.0)),
        }
        out
    }

    /// Where on a target the pointer goes: the face of a hole on the eye's
    /// side, the cap of a stud, the connector itself otherwise.
    pub(crate) fn aim_point(target: &Socket, eye: Vec3) -> Vec3 {
        match target.kind {
            ConnectorKind::PinHole | ConnectorKind::AxleHole => {
                let middle = target.pos + target.axis * target.middle;
                let depth = if target.depth > 0.5 { target.depth } else { 20.0 };
                let out = if target.axis.dot(eye - middle) < 0.0 { -target.axis } else { target.axis };
                middle + out * depth * 0.5
            }
            ConnectorKind::Stud => target.pos + target.axis * 2.0,
            _ => target.pos,
        }
    }

    /// How much nearer than the target a face of the partner must be along
    /// the line of sight for the target to be behind the partner's wall: a
    /// stud and a half.
    const HIDDEN_BY: f32 = 6.0;

    /// One try's outcome; a failure says when the line from the eye to what
    /// is aimed at meets a face of the partner first, more than a stud in
    /// front of the target: what is aimed at is behind a wall of the part it
    /// is on, and the pointer is on the wall. A note on the failure, not a
    /// reason to skip the try, and asked of holes only: a pin, a bar or a stud
    /// is aimed at where it is, which is inside the part that holds it.
    fn attempt(catalog: &Catalog, family: &Family, part: PartId, designation: &str, setup: (&str, Fixture), target: &Socket, eye: Vec3) -> Result<(), (Failure, String)> {
        attempt_unmarked(catalog, family, part, designation, setup, target, eye).map_err(|(failure, why)| {
            let (w, partner) = fixture(catalog, setup.0, setup.1).expect("the fixture builds again");
            let at = aim_point(target, eye);
            let ray = Ray { origin: eye, dir: (at - eye).normalize() };
            let hidden = matches!(target.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole)
                && w.sight_depth(catalog, &ray, partner).is_some_and(|t| t < (at - eye).length() - HIDDEN_BY);
            (failure, if hidden { format!("[the line meets the partner's wall first] {why}") } else { why })
        })
    }

    fn attempt_unmarked(catalog: &Catalog, family: &Family, part: PartId, designation: &str, setup: (&str, Fixture), target: &Socket, eye: Vec3) -> Result<(), (Failure, String)> {
        let (mut w, partner) = fixture(catalog, setup.0, setup.1).expect("the fixture builds again");
        let w0 = &w;
        let at = aim_point(target, eye);
        let ray = Ray { origin: eye, dir: (at - eye).normalize() };
        let held = Orientation::IDENTITY;
        let snap = w0.resolve_snap_turning(catalog, &ray, part, held, true, 0);
        // A ball of one size aimed at a socket of another: it must not go
        // in, whatever else it does.
        if matches!(family.mine, ConnectorKind::Ball | ConnectorKind::Socket) {
            let sizes: Vec<f32> = catalog.connectors(part).iter().filter(|c| c.kind == family.mine && c.depth > 0.0).map(|c| c.depth).collect();
            let none_fits = !sizes.is_empty() && target.depth > 0.0 && sizes.iter().all(|s| !litor_snap::mating::sizes_fit(family.mine, *s, family.theirs, target.depth));
            if none_fits {
                return match snap {
                    Some(s) if s.joint.is_some_and(|j| j.onto == partner && j.mine == family.mine && j.theirs == family.theirs) => {
                        Err((Failure::WrongSize, format!("{s:?} sizes {sizes:?} into {}", target.depth)))
                    }
                    _ => Ok(()),
                };
            }
        }
        let snap = snap.ok_or((Failure::NoSnap, String::new()))?;
        let detail = format!("{snap:?}");
        if !snap.joint.is_some_and(|j| j.onto == partner) {
            return Err((Failure::WrongJoint, detail));
        }
        if !snap.joint.is_some_and(|j| j.mine == family.mine && j.theirs == family.theirs) {
            return Err((Failure::OtherJoint, detail));
        }
        if !snap.valid {
            // What it runs into, and where and how deep its body meets it.
            let probe = litor_model::PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, snap.pos, snap.orient, StepId::FIRST);
            let into: Vec<String> = w0
                .blockers(catalog, part, snap.pos, snap.orient)
                .into_iter()
                .filter_map(|b| w0.model().get(b))
                .map(|other| {
                    let met = litor_build::inspect::meetings(catalog, &probe, other, litor_build::surface::Tolerance::PARTS, 1);
                    let at = met.first().map(|m| format!(" {:.1} deep at {:.0}", m.depth, m.at)).unwrap_or_default();
                    format!("{}{at}", catalog.designation(other.part))
                })
                .collect();
            let class = if std::env::var_os("CLASSIFY").is_some() { classify(w0, catalog, part, &snap, &ray, target, family) } else { String::new() };
            return Err((Failure::Refused, format!("{class}into [{}] {detail}", into.join(", "))));
        }
        let id = w.add_part_placed(catalog, part, 4, snap.exact, StepId::FIRST).map_err(|e| (Failure::ClickRefused, format!("{e:?} {detail}")))?;
        if !joined(&w, id, partner) {
            let lines = |owner| -> Vec<String> {
                w.sockets()
                    .of_owner(owner)
                    .map(|(_, s)| *s)
                    .filter(|s| matches!(s.kind, ConnectorKind::Pin | ConnectorKind::PinHole | ConnectorKind::Axle | ConnectorKind::AxleHole))
                    .map(|s| format!("{:?} {:.1}/{:.1} m{:.1}", s.kind, s.pos, s.axis, s.middle))
                    .take(4)
                    .collect()
            };
            return Err((Failure::NotJoined, format!("{detail} mine {:?} theirs {:?}", lines(id), lines(partner))));
        }
        let mine: Vec<Socket> = w.sockets().of_owner(id).map(|(_, s)| *s).collect();
        // The connector aimed at is the one joined.
        let on_target = match family.theirs {
            ConnectorKind::PinHole | ConnectorKind::AxleHole => {
                let middle = target.pos + target.axis * target.middle;
                mine.iter().any(|s| {
                    matches!(s.kind, ConnectorKind::Pin | ConnectorKind::Axle) && s.axis.dot(target.axis).abs() > 0.99 && {
                        let d = middle - s.pos;
                        (d - s.axis * d.dot(s.axis)).length() < 1.5
                    }
                })
            }
            ConnectorKind::Pin | ConnectorKind::Axle | ConnectorKind::Bar => mine.iter().any(|s| {
                s.kind == family.mine && s.axis.dot(target.axis).abs() > 0.99 && {
                    let p = s.pos + s.axis * s.middle;
                    let d = p - target.pos;
                    (d - target.axis * d.dot(target.axis)).length() < 1.5
                }
            }),
            ConnectorKind::Clip | ConnectorKind::BarHole => mine.iter().any(|s| s.kind == ConnectorKind::Bar && {
                let d = target.pos - s.pos;
                (d - s.axis * d.dot(s.axis)).length() < 1.5 && s.axis.dot(target.axis).abs() > 0.99
            }),
            ConnectorKind::Stud
            | ConnectorKind::StudTube
            | ConnectorKind::Ball
            | ConnectorKind::Socket
            | ConnectorKind::HingeFinger
            | ConnectorKind::HingeFork
            | ConnectorKind::TurntableTop
            | ConnectorKind::TurntableBase => {
                mine.iter().any(|s| s.kind == family.mine && s.pos.distance(target.pos) < 1.5)
            }
        };
        if !on_target {
            return Err((Failure::WrongTarget, detail));
        }
        // Flush: family by family.
        match (family.mine, family.theirs) {
            (ConnectorKind::Pin, _) => {
                let middle = target.pos + target.axis * target.middle;
                let depth = if target.depth > 0.5 { target.depth } else { 20.0 };
                let out = if target.axis.dot(eye - middle) < 0.0 { -target.axis } else { target.axis };
                // A half in the hole: its collar on the face aimed at.
                let flush = mine.iter().filter(|s| s.kind == ConnectorKind::Pin && s.axis.dot(target.axis).abs() > 0.99).any(|s| {
                    let mid = s.pos + s.axis * depth * 0.5;
                    mid.distance(middle) <= 1.0 && s.axis.dot(out) < -0.99
                });
                if !flush {
                    return Err((Failure::NotFlush, format!("{detail} pins {:?}", mine.iter().filter(|s| s.kind == ConnectorKind::Pin).map(|s| (s.pos, s.axis)).collect::<Vec<_>>())));
                }
            }
            (ConnectorKind::Axle, _) => {
                let middle = target.pos + target.axis * target.middle;
                let depth = if target.depth > 0.5 { target.depth } else { 20.0 };
                let out = if target.axis.dot(eye - middle) < 0.0 { -target.axis } else { target.axis };
                // The tips of the axle that is in the hole: along its line.
                // A part with several axles (a hub with two at right angles,
                // a gear box with four stubs) has the tips of the others
                // too, which are nowhere near this hole and are no measure
                // of how deep this axle is in it.
                let ends: Vec<f32> = mine
                    .iter()
                    .filter(|s| s.kind == ConnectorKind::Axle && s.axis.dot(target.axis).abs() > 0.99 && {
                        let d = s.pos - middle;
                        (d - target.axis * d.dot(target.axis)).length() < 1.5
                    })
                    .map(|s| (s.pos - middle).dot(out))
                    .collect();
                let (lo, hi) = (ends.iter().copied().fold(f32::MAX, f32::min), ends.iter().copied().fold(f32::MIN, f32::max));
                let len = hi - lo;
                let ok = if ends.len() < 2 {
                    true
                } else if len >= depth {
                    (lo + depth * 0.5).abs() <= 1.0
                } else {
                    ((lo + hi) * 0.5).abs() <= 1.0
                };
                if !ok {
                    return Err((Failure::NotFlush, format!("{detail} axle {lo:+.1}..{hi:+.1} out of the hole's middle, depth {depth}")));
                }
            }
            (ConnectorKind::StudTube, ConnectorKind::Stud) | (ConnectorKind::Stud, ConnectorKind::StudTube) => {
                // Every stud under it seated: the count the snap saw.
                if snap.joints == 0 {
                    return Err((Failure::NotFlush, detail));
                }
            }
            _ => {}
        }
        // Orientation: put on a stud on top, a part held upright stays so;
        // under one, upright too (the stud is below). On a pin out of a
        // side, not standing up into the air.
        match family.name {
            "stud-on-studs" | "studs-under-tubes" if target.axis.y.abs() > 0.99 => {
                if snap.orient.up() != glam::IVec3::Y && catalog.connectors(part).iter().any(|c| c.kind == family.mine && c.axis.y.abs() > 0.99) {
                    return Err((Failure::Orientation, detail));
                }
            }
            _ => {}
        }
        // Turned a quarter about its joint, it stays on.
        if matches!(family.mine, ConnectorKind::Pin | ConnectorKind::PinHole) || (family.mine, family.theirs) == (ConnectorKind::Axle, ConnectorKind::PinHole) {
            if let Some(line) = w.joint_line(&[id]) {
                if line.parts.contains(&id) && !line.parts.contains(&partner) {
                    let moves: Vec<_> = line
                        .parts
                        .iter()
                        .filter_map(|p| w.model().get(*p).map(|i| (*p, litor_build::pivot::turned_about(i.placement, line.pos, line.axis, std::f32::consts::FRAC_PI_2))))
                        .collect();
                    match w.turn_many(catalog, &moves) {
                        Ok(_) if joined(&w, id, partner) => {}
                        Ok(_) => return Err((Failure::TurnBreaks, format!("{detail} comes off"))),
                        Err(e) => return Err((Failure::TurnBreaks, format!("{detail} refused {e:?}"))),
                    }
                }
            }
        }
        let _ = designation;
        Ok(())
    }

    /// How much of two parts' bodies is in one place, in LDU^3, by points on
    /// a 1 LDU grid through the boxes' common part and a ray-parity test of
    /// each body (three directions, the majority): an estimate of the volume
    /// the face test's verdict stands for, independent of that test.
    fn overlap_volume(catalog: &Catalog, a: &litor_model::PartInstance, b: &litor_model::PartInstance) -> f32 {
        overlap_cloud(catalog, a, b).len() as f32
    }

    /// The 1 LDU cells inside both bodies, by their centres.
    fn overlap_cloud(catalog: &Catalog, a: &litor_model::PartInstance, b: &litor_model::PartInstance) -> Vec<Vec3> {
        let tris = |i: &litor_model::PartInstance| -> Vec<[Vec3; 3]> {
            let mesh = catalog.mesh(i.part);
            let body = (mesh.lod_indices[mesh.lod_indices.len() - 1] as usize).min(mesh.indices.len());
            let m = Mat4::from_cols_array(&i.transform().to_mat4());
            mesh.indices[..body - body % 3].chunks_exact(3).map(|t| [0, 1, 2].map(|k| m.transform_point3(Vec3::from(mesh.vertices[t[k] as usize].position)))).collect()
        };
        let (ta, tb) = (tris(a), tris(b));
        let bounds = |t: &[[Vec3; 3]]| t.iter().flatten().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(lo, hi), p| (lo.min(*p), hi.max(*p)));
        let ((alo, ahi), (blo, bhi)) = (bounds(&ta), bounds(&tb));
        let (lo, hi) = (alo.max(blo), ahi.min(bhi));
        if lo.cmpgt(hi).any() {
            return Vec::new();
        }
        let dirs = [Vec3::new(0.577, 0.2113, 0.7887).normalize(), Vec3::new(-0.31, 0.83, 0.46).normalize(), Vec3::new(0.12, -0.45, 0.88).normalize()];
        let inside = |t: &[[Vec3; 3]], p: Vec3| -> bool {
            let votes = dirs.iter().filter(|d| {
                let mut hits = 0;
                for [v0, v1, v2] in t {
                    let (e1, e2) = (*v1 - *v0, *v2 - *v0);
                    let h = d.cross(e2);
                    let det = e1.dot(h);
                    if det.abs() < 1e-9 {
                        continue;
                    }
                    let f = 1.0 / det;
                    let sv = p - *v0;
                    let u = f * sv.dot(h);
                    if !(0.0..=1.0).contains(&u) {
                        continue;
                    }
                    let q = sv.cross(e1);
                    let v = f * d.dot(q);
                    if v < 0.0 || u + v > 1.0 {
                        continue;
                    }
                    if f * e2.dot(q) > 1e-6 {
                        hits += 1;
                    }
                }
                hits % 2 == 1
            });
            votes.count() >= 2
        };
        let mut n = Vec::new();
        let mut x = lo.x + 0.5;
        while x < hi.x {
            let mut y = lo.y + 0.5;
            while y < hi.y {
                let mut z = lo.z + 0.5;
                while z < hi.z {
                    let p = Vec3::new(x, y, z);
                    if inside(&ta, p) && inside(&tb, p) {
                        n.push(p);
                    }
                    z += 1.0;
                }
                y += 1.0;
            }
            x += 1.0;
        }
        n
    }

    /// A refused seat, classified (`CLASSIFY=1`): where its body meets what
    /// stands there, and whether the same joint made another way fits.
    /// `class=B...` another seat of the same joint fits: a roll, another hole
    /// of the part, a slide, or a lift along the pin of `k` LDU; `class=A`
    /// none does.
    fn classify(w: &Workspace, catalog: &Catalog, part: PartId, snap: &litor_build::SnapPlacement, ray: &Ray, target: &Socket, family: &Family) -> String {
        use litor_model::{Placement, Transform};
        let probe = |placement: Placement| litor_model::PartInstance { placement, ..litor_model::PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST) };
        let middle = target.pos + target.axis * target.middle;
        let mut why = Vec::new();
        for b in w.blockers_placed(catalog, part, snap.exact) {
            let Some(other) = w.model().get(b) else { continue };
            let met = litor_build::inspect::meetings(catalog, &probe(snap.exact), other, litor_build::surface::Tolerance::PARTS, 64);
            let deepest = met.iter().map(|m| m.depth).fold(0.0f32, f32::max);
            let rad = met.iter().map(|m| { let d = m.at - middle; (d - target.axis * d.dot(target.axis)).length() }).fold(f32::MAX, f32::min);
            let along = met.iter().map(|m| (m.at - middle).dot(target.axis)).fold(f32::MAX, f32::min);
            let flush = met.iter().filter(|m| m.flush).count();
            if std::env::var_os("DUMP").is_some() {
                eprintln!("DUMP part {} target {:?} {:?} middle {middle:?} placement {:?} other {:?}", catalog.designation(part), target.pos, target.axis, snap.exact, other.placement);
                let inv = Mat4::from_cols_array(&probe(snap.exact).transform().to_mat4()).inverse();
                let invn = glam::Mat3::from_mat4(inv);
                for m in &met {
                    eprintln!("  at {:.1} rel {:.1} partframe {:.1} normal(part frame) {:.2} other normal {:.2} depth {:.2} flush {}", m.at, m.at - middle, inv.transform_point3(m.at), invn * m.normals.0, m.normals.1, m.depth, m.flush);
                }
            }
            let vol = if std::env::var_os("VOLUME").is_some() { overlap_volume(catalog, &probe(snap.exact), other) } else { -1.0 };
            why.push(format!("{} n{} deepest {deepest:.1} flush {flush} nearest-axis r{rad:.1} lowest-along {along:.1} vol {vol:.0}", catalog.designation(other.part), met.len()));
        }
        // Another seat of the joint.
        let local: Vec<litor_snap::engine::LocalSocket> = catalog.connectors(part).iter().copied().map(litor_snap::engine::LocalSocket::from).collect();
        let (lo, hi) = catalog.mesh(part).bounds();
        let (lo, hi) = (Vec3::from(lo), Vec3::from(hi));
        let cursor = match w.pick_box(catalog, ray) {
            Some(hit) => ray.origin + ray.dir * hit.t,
            None => litor_build::pick::ground_hit(ray).unwrap_or(target.pos),
        };
        let params = litor_snap::Params { allow: litor_snap::Allowed::Any, sight: Some((ray.origin, ray.dir)), centre: Some((lo + hi) * 0.5), ..Default::default() };
        let found = litor_snap::candidates(&local, w.sockets(), cursor, params);
        let exact = |s: &litor_snap::Snap, lift: Vec3| Placement::from_transform(Transform::from_grid(Pos::new(0, 0, 0), s.orientation).translated(s.translation + lift));
        let mut kinds = String::new();
        'search: {
            let best = found.first().map(|f| f.score).unwrap_or(0.0);
            let on_target = |s: &litor_snap::Snap| s.kinds == (family.mine, family.theirs) && w.sockets().get(s.primary.1).is_some_and(|t| t.owner == target.owner && t.pos.distance(target.pos) < 2.0);
            static DONE: std::sync::Mutex<Vec<String>> = std::sync::Mutex::new(Vec::new());
            let key = format!("{}@{:?}@{:?}", catalog.designation(part), target.pos, target.axis);
            let first = {
                let mut d = DONE.lock().unwrap();
                if d.contains(&key) { false } else { d.push(key); true }
            };
            if first && std::env::var_os("SEATS").is_some() {
                eprintln!("PARTNER {}", w.blockers_placed(catalog, part, snap.exact).first().and_then(|b| w.model().get(*b)).map(|i| catalog.designation(i.part).to_owned()).unwrap_or_default());
                for s in found.iter().filter(|s| on_target(s) && s.slide_axis.is_none()) {
                    let at = exact(s, Vec3::ZERO);
                    let me = probe(at);
                    let mut vol = 0usize;
                    let (mut lo, mut hi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                    let mut sum = Vec3::ZERO;
                    for b in w.blockers_placed(catalog, part, at) {
                        if let Some(other) = w.model().get(b) {
                            for p in overlap_cloud(catalog, &me, other) {
                                vol += 1;
                                lo = lo.min(p - middle);
                                hi = hi.max(p - middle);
                                sum += p - middle;
                            }
                        }
                    }
                    let inv = Mat4::from_cols_array(&me.transform().to_mat4()).inverse();
                    let (mut llo, mut lhi) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
                    let cell = |p: Vec3| inv.transform_point3(p);
                    for b in w.blockers_placed(catalog, part, at) {
                        if let Some(other) = w.model().get(b) {
                            for p in overlap_cloud(catalog, &me, other) {
                                let q = cell(p);
                                llo = llo.min(q);
                                lhi = lhi.max(q);
                            }
                        }
                    }
                    eprintln!("   wheel-frame box {llo:.1}..{lhi:.1}");
                    if std::env::var("HIST").is_ok_and(|v| v.split(',').any(|x| x.parse::<usize>().ok() == Some(vol))) {
                        // Radius from the part's own middle line (its box's xy middle), by depth.
                        let (blo, bhi) = catalog.mesh(part).bounds();
                        let (cx, cy) = ((blo[0] + bhi[0]) * 0.5, (blo[1] + bhi[1]) * 0.5);
                        let mut bins: std::collections::BTreeMap<(i32, i32), usize> = Default::default();
                        for b in w.blockers_placed(catalog, part, at) {
                            if let Some(other) = w.model().get(b) {
                                for p in overlap_cloud(catalog, &me, other) {
                                    let q = cell(p);
                                    let r = ((q.x - cx).powi(2) + (q.y - cy).powi(2)).sqrt();
                                    *bins.entry(((r / 4.0).floor() as i32 * 4, (q.z / 4.0).floor() as i32 * 4)).or_default() += 1;
                                }
                            }
                        }
                        eprintln!("   HIST {} (r from the part's middle line, z) -> cells: {bins:?}", catalog.designation(part));
                    }
                    let c = if vol > 0 { sum / vol as f32 } else { Vec3::ZERO };
                    eprintln!("SEAT {} on {} hole#{} orient {} vol {vol} centroid {c:.1} box {lo:.1}..{hi:.1} score {:.1}", catalog.designation(part), catalog.designation(w.model().get(target.owner).map(|i| i.part).unwrap_or(part)), s.primary.0, s.orientation.index(), s.score);
                }
            }
            let mut rank = 0;
            let mut boxes_clear = 0;
            for s in found.iter().filter(|s| on_target(s)) {
                rank += 1;
                let probe_inst = litor_model::PartInstance { placement: exact(s, Vec3::ZERO), ..litor_model::PartInstance::on_grid(PartInstanceId(u64::MAX), part, 0, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST) };
                let _ = &probe_inst;
                if w.blockers_placed(catalog, part, exact(s, Vec3::ZERO)).is_empty() {
                    let same = s.orientation == snap.orient;
                    kinds = format!("{}-rank{}-o{}t{:.1},{:.1},{:.1}-gap{:.0}-joints{}of{}-{}", if s.slide_axis.is_some() { "B-slide" } else { "B-roll-or-hole" }, rank, s.orientation.index(), s.translation.x, s.translation.y, s.translation.z, best - s.score, s.joints, found[0].joints, if same { "sameorient" } else { "otherorient" });
                    let _ = boxes_clear;
                    break 'search;
                }
                boxes_clear += 1;
            }
            for k in 1..=14 {
                for s in found.iter().filter(|s| s.kinds == (family.mine, family.theirs) && s.slide_axis.is_none() && w.sockets().get(s.primary.1).is_some_and(|t| t.owner == target.owner && t.pos.distance(target.pos) < 2.0)) {
                    let at = exact(s, target.axis * k as f32);
                    let mut inst = probe(at);
                    inst.placement = at;
                    if w.blockers_placed(catalog, part, at).is_empty() && w.joined_at(catalog, &inst).contains(&target.owner) {
                        kinds = format!("B-lift{k}");
                        break 'search;
                    }
                }
            }
            kinds = "A".into();
        }
        format!("class={kinds} [{}] ", why.join("; "))
    }

    /// One try, explained: `--only family --parts designation --partner
    /// designation --eye x,y,z --target n`: the candidates the engine ranks, best first.
    pub fn explain(catalog: &Catalog, family: &str, designation: &str, partner: &str, eye: Vec3, nth: usize, turned: bool) -> String {
        let mut out = String::new();
        let Some(family) = FAMILIES.iter().find(|f| f.name == family) else { return "no such family\n".into() };
        let Some((_, fx)) = family.partners.iter().find(|(d, _)| *d == partner) else { return "no such partner\n".into() };
        let (w, base) = fixture(catalog, partner, *fx).expect("fixture");
        let mut targets: Vec<Socket> = w.sockets().iter().filter(|(_, s)| s.kind == family.theirs).map(|(_, s)| *s).collect();
        if *fx == Fixture::StandingPin {
            targets.retain(|s| s.axis.y > 0.5 || s.axis.z > 0.5);
        }
        targets.sort_by(|a, b| (a.pos.x, a.pos.y, a.pos.z).partial_cmp(&(b.pos.x, b.pos.y, b.pos.z)).unwrap());
        let target = targets[nth.min(targets.len() - 1)];
        let part = catalog.find(designation).expect("part");
        let at = aim_point(&target, eye);
        let ray = Ray { origin: eye, dir: (at - eye).normalize() };
        let cursor = match w.pick_box(catalog, &ray) {
            Some(hit) => ray.origin + ray.dir * hit.t,
            None => litor_build::pick::ground_hit(&ray).unwrap_or(at),
        };
        let _ = writeln!(out, "partner {base:?} target {:?} at {:.1} axis {:.1}, aimed at {at:.1}, cursor {cursor:.1}", target.kind, target.pos, target.axis);
        let local: Vec<litor_snap::engine::LocalSocket> = catalog.connectors(part).iter().copied().map(litor_snap::engine::LocalSocket::from).collect();
        let (lo, hi) = catalog.mesh(part).bounds();
        let (lo, hi) = (Vec3::from(lo), Vec3::from(hi));
        let allow = if turned { litor_snap::Allowed::Any } else { litor_snap::Allowed::Only(Orientation::IDENTITY) };
        let params = litor_snap::Params { allow, sight: Some((ray.origin, ray.dir)), centre: Some((lo + hi) * 0.5), ..Default::default() };
        let under = w.pick_box(catalog, &ray);
        let surface = |owner: PartInstanceId| {
            if under.map(|h| h.id) != Some(owner) {
                return None;
            }
            w.sight_depth(catalog, &ray, owner).map(|t| t * ray.dir.length())
        };
        let found = litor_snap::candidates_through(&local, w.sockets(), cursor, params, &surface);
        for s in found.iter().take(std::env::var("TOP").ok().and_then(|v| v.parse().ok()).unwrap_or(14)) {
            let theirs = w.sockets().get(s.primary.1).copied();
            let _ = writeln!(
                out,
                "score {:7.2} joints {} {:?} orient {} aimed {:5.1} trans {:.1} mine #{} {:?} theirs {:?}",
                s.score, s.joints, s.kinds, s.orientation.index(), s.aimed, s.translation, s.primary.0, local[s.primary.0].pos, theirs.map(|t| (t.owner, t.kind, t.pos))
            );
        }
        out
    }

    pub fn run(catalog: &Catalog, limit: usize, only: Option<&str>, only_parts: Option<&str>) -> String {
        let all = parts(catalog);
        let mut out = String::new();
        let _ = writeln!(out, "## 2. Placement, family by family\n");
        let _ = writeln!(
            out,
            "Every part carrying the family's connector (a sample of 300 in designation order where more), against each partner, aimed at up to three of the partner's connectors of the mating kind from three sides, the app's two tries (held as it is, then turned), Prevent on. A part fails a family when any try fails; the try's first failure is what is counted.\n"
        );
        let mut summary: Vec<Vec<String>> = Vec::new();
        let mut detail = String::new();
        for family in FAMILIES.iter().filter(|f| only.is_none_or(|o| o == f.name)) {
            let started = std::time::Instant::now();
            let carrying: Vec<_> = all
                .iter()
                .filter(|(id, d, _)| only_parts.is_none_or(|p| p.split(',').any(|x| x == d)) && catalog.connectors(*id).iter().any(|c| c.kind == family.mine))
                .cloned()
                .collect();
            let total = carrying.len();
            let chosen = sample(carrying, 300);
            let fixtures: Vec<(&str, Fixture, Vec<Socket>)> = family
                .partners
                .iter()
                .filter_map(|(designation, kind)| {
                    if std::env::var("PARTNER").is_ok_and(|p| p != *designation) {
                        return None;
                    }
                    let (w, partner) = fixture(catalog, designation, *kind)?;
                    let mut targets: Vec<Socket> = w.sockets().of_owner(partner).map(|(_, s)| *s).filter(|s| s.kind == family.theirs).collect();
                    // A pin standing in a hole: its free half, the one up.
                    if *kind == Fixture::StandingPin {
                        targets.retain(|s| s.axis.y > 0.5 || s.axis.z > 0.5);
                    }
                    // Up to three, spread: first, middle, last by position.
                    targets.sort_by(|a, b| (a.pos.x, a.pos.y, a.pos.z).partial_cmp(&(b.pos.x, b.pos.y, b.pos.z)).unwrap());
                    if family.theirs == ConnectorKind::Stud {
                        targets.retain(|s| s.axis.y > 0.99 || family.name == "on-a-side-stud" && s.axis.y.abs() < 0.01);
                    }
                    if family.theirs == ConnectorKind::StudTube {
                        targets.retain(|s| s.axis.y < -0.99);
                    }
                    let n = targets.len();
                    let picked: Vec<Socket> = match n {
                        0 => return None,
                        1 | 2 => targets,
                        _ => vec![targets[0], targets[n / 2], targets[n - 1]],
                    };
                    Some((*designation, *kind, picked))
                })
                .collect();
            if fixtures.is_empty() {
                summary.push(vec![family.name.into(), total.to_string(), "0".into(), "no partner".into(), String::new()]);
                continue;
            }
            let results: Vec<(String, String, usize, Vec<(Failure, String, String)>)> = parallel(&chosen, |(id, d, n)| {
                let mut fails = Vec::new();
                let mut tries = 0;
                for (partner_name, kind, targets) in &fixtures {
                    for target in targets {
                        for eye in eyes(target) {
                            tries += 1;
                            if let Err((f, why)) = attempt(catalog, family, *id, d, (partner_name, *kind), target, eye) {
                                fails.push((f, partner_name.to_string(), format!("eye {eye:.0?} at {:?} {:.1?} axis {:.1?}: {why}", target.kind, target.pos, target.axis)));
                            }
                        }
                    }
                }
                (d.clone(), n.clone(), tries, fails)
            });
            let tries: usize = results.iter().map(|r| r.2).sum();
            let failed_tries: usize = results.iter().map(|r| r.3.len()).sum();
            let failed_parts = results.iter().filter(|r| !r.3.is_empty()).count();
            let mut by: BTreeMap<Failure, usize> = BTreeMap::new();
            for r in &results {
                let mut seen: Vec<Failure> = r.3.iter().map(|f| f.0).collect();
                seen.sort();
                seen.dedup();
                for f in seen {
                    *by.entry(f).or_default() += 1;
                }
            }
            summary.push(vec![
                family.name.into(),
                format!("{total} ({} tried)", results.len()),
                format!("{failed_parts}"),
                format!("{failed_tries} / {tries}"),
                by.iter().map(|(f, n)| format!("{}: {n}", f.label())).collect::<Vec<_>>().join(", "),
            ]);
            let _ = writeln!(detail, "### {} — {failed_parts} of {} parts fail ({:?})\n", family.name, results.len(), started.elapsed());
            if std::env::var_os("CLASSIFY").is_some() {
                // Refused seats by class: tries, and parts by their first refused try.
                let class_of = |why: &str| why.split_once("class=").and_then(|(_, w)| w.split_whitespace().next()).map(|c| c.split("-rank").next().unwrap_or(c).trim_end_matches(['0', '1', '2', '3', '4', '5', '6', '7', '8', '9']).to_string()).unwrap_or_default();
                let (mut tries_by, mut parts_by): (BTreeMap<String, usize>, BTreeMap<String, usize>) = Default::default();
                for r in &results {
                    let mut first = true;
                    for (f, _, why) in &r.3 {
                        if *f != Failure::Refused { continue }
                        let c = class_of(why);
                        *tries_by.entry(c.clone()).or_default() += 1;
                        if first { *parts_by.entry(c).or_default() += 1; first = false; }
                    }
                }
                let _ = writeln!(detail, "refused seats by class — tries: {tries_by:?}; parts (first refused try): {parts_by:?}\n");
                for r in &results {
                    for (f, p, why) in r.3.iter().filter(|f| f.0 == Failure::Refused).take(1) {
                        let _ = f;
                        let why: String = why.chars().take(400).collect();
                        let _ = writeln!(detail, "- {} {} [{p}] `{why}`", family.name, r.0);
                    }
                }
            }
            let mut worst: Vec<_> = results.iter().filter(|r| !r.3.is_empty()).collect();
            worst.sort_by(|a, b| b.3.len().cmp(&a.3.len()).then(a.0.cmp(&b.0)));
            table(
                &mut detail,
                &["part", "description", "failed tries", "first failure", "partner", "detail"],
                worst.iter().take(limit).map(|r| {
                    let (f, p, why) = &r.3[0];
                    let why: String = why.chars().take(700).collect();
                    vec![r.0.clone(), r.1.clone(), format!("{}/{}", r.3.len(), r.2), f.label().into(), p.clone(), format!("`{why}`")]
                }),
            );
            // Named parts: every failed try, not the first only.
            if only_parts.is_some() {
                for r in results.iter().filter(|r| !r.3.is_empty()) {
                    for (f, p, why) in &r.3 {
                        let why: String = why.chars().take(500).collect();
                        let _ = writeln!(detail, "- {} {} [{p}] {}: `{why}`", family.name, r.0, f.label());
                    }
                }
            }
            eprintln!("{}: {failed_parts}/{} parts fail, {:?}", family.name, results.len(), started.elapsed());
        }
        table(&mut out, &["family", "parts carrying", "parts failing", "failed tries", "by failure (parts)"], summary);
        out.push_str(&detail);
        out
    }

    include!("assembly_audit/rigs.inc.rs");
}

/// A saved project through the rig the app builds. See `open` above.
fn open_impl(catalog: &Catalog, file: &str, asked: Option<&str>) -> String {
    let text = std::fs::read_to_string(file).expect("the file reads");
    let (loaded, larger) = litor_build::project::from_json_in(&text, catalog).expect("the project opens");
    let catalog = larger.as_ref().unwrap_or(catalog);
    let mut w = Workspace::new();
    let edits = loaded.edits.clone();
    w.load_model(catalog, loaded.model);
    let rig = w.rig_edited(catalog, None, &edits);
    let model = w.model();
    let mut out = String::new();
    let name = |id: PartInstanceId| {
        model.get(id).map(|i| format!("#{} {} {}", id.0, catalog.designation(i.part), catalog.description(i.part))).unwrap_or_default()
    };
    let _ = writeln!(out, "{} parts, {} segments, {} joints, {} links", model.len(), rig.segments.len(), rig.joints.len(), rig.links.len());
    match asked {
        None => {
            let mut count: BTreeMap<String, usize> = BTreeMap::new();
            for i in model.iter() {
                *count.entry(format!("{} {}", catalog.designation(i.part), catalog.description(i.part))).or_default() += 1;
            }
            for (k, n) in &count {
                let _ = writeln!(out, "  {n:>4} x {k}");
            }
            for j in &rig.joints {
                let size = |s| rig.segment(s).map_or(0, |s| s.parts.len());
                let _ = writeln!(out, "joint {:?} {} / {} at {:.1} axis {:.2} moves {} (parent piece {}, child piece {})", j.port, name(j.parts.0), name(j.parts.1), j.pivot, j.axis, rig.moved_by(j.id).len(), size(j.parent), size(j.child));
            }
        }
        Some(near) if near.starts_with("near:") => {
            // `near:X,Y,Z,R` — the parts within R LDU of a point, and the piece of each.
            let v: Vec<f32> = near[5..].split(',').filter_map(|v| v.parse().ok()).collect();
            let c = Vec3::new(v[0], v[1], v[2]);
            for i in model.iter() {
                if i.origin().distance(c) <= v[3] {
                    let seg = rig.segment_of(i.id).and_then(|s| rig.segment(s)).map(|s| s.parts.len()).unwrap_or(0);
                    let _ = writeln!(out, "{} colour {:?} at {:.1} in a piece of {seg}", name(i.id), i.color, i.origin());
                }
            }
        }
        Some(m) if m.starts_with("mates:") => {
            // `mates:ID,ID` — the confirmed and refused mates of those instances, and where each part stands.
            let want: Vec<u64> = m[6..].split(',').filter_map(|v| v.parse().ok()).collect();
            for id in &want {
                if let Some(i) = model.get(PartInstanceId(*id)) {
                    let _ = writeln!(out, "{} matrix {:?}", name(i.id), i.transform().to_mat4().iter().map(|v| (v * 1e5).round() / 1e5).collect::<Vec<_>>());
                }
            }
            for m in litor_build::connect::mates(w.sockets()) {
                if want.contains(&m.male.0.0) || want.contains(&m.female.0.0) {
                    let _ = writeln!(out, "{} {:?} / {} {:?} {:?} pos {:.1} male_pos {:.1} axis {:.2} dist {:.1} along {:.1}", name(m.male.0), m.male.1, name(m.female.0), m.female.1, m.verdict, m.pos, m.male_pos, m.axis, m.distance, m.along);
                }
            }
        }
        Some("ports") => {
            // Every part that is half of a joint family, and what was decided
            // of each of its links that is not a stud and tube.
            for i in model.iter() {
                let Some(port) = catalog.port(i.part) else { continue };
                let seg = rig.segment_of(i.id).and_then(|s| rig.segment(s)).map(|s| s.parts.len()).unwrap_or(0);
                let _ = writeln!(out, "{} {:?} in a piece of {seg} at {:.1}", name(i.id), port, i.origin());
                for l in rig.links_of(i.id) {
                    let other = if l.parts.0 == i.id { l.parts.1 } else { l.parts.0 };
                    let _ = writeln!(out, "    {:<24} {:<20} depth {:?}  {}", l.kind.label(), l.verdict.label(), l.depth, name(other));
                }
            }
        }
        Some(list) => {
            for id in list.split(',').filter_map(|v| v.parse::<u64>().ok()) {
                let part = PartInstanceId(id);
                let seg = rig.segment_of(part).and_then(|s| rig.segment(s)).map(|s| s.parts.len()).unwrap_or(0);
                let _ = writeln!(out, "{} at {:?} in a piece of {seg}", name(part), model.get(part).map(|i| i.origin()));
                for l in rig.links_of(part) {
                    let other = if l.parts.0 == part { l.parts.1 } else { l.parts.0 };
                    let _ = writeln!(out, "    {:<24} {:<20} depth {:?} at {:.1}  {}", l.kind.label(), l.verdict.label(), l.depth, l.at, name(other));
                }
            }
        }
    }
    out
}
