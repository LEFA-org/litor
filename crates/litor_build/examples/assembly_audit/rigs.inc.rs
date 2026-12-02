// The rig audit, `assembly_audit rig-audit`. Included into `mod place`, which
// owns the fixtures, the eyes and the aim the placement audit snaps with.
//
// What it asks: put a part carrying a connector that turns against its
// natural partner the way the pointer would, build the rig of the result as
// the app does, and check what Pose would show a builder —
//
//   (a) a joint joins the two sides,
//   (b) of the kind the connection is, and BUILD's Rotate offers that kind,
//   (c) about the line (or the point) the two connectors share,
//   (d) the two sides are two rigid pieces, not welded by what else holds them,
//   (e) turned about it, nothing refuses it.
//
// A part that cannot be put on its partner at all is the placement audit's
// business and is counted apart.

use litor_build::pivot::PivotKind;
use litor_parts::joints::Port;

/// A family of the rig audit: how the part is put, and what the rig is to
/// make of it.
struct RigFamily {
    family: Family,
    /// Ports a joint of this connection may carry.
    ports: &'static [Port],
    /// What BUILD's Rotate is to call it.
    kind: PivotKind,
    /// A pin or an axle whose other end takes a second beam: the joint is
    /// between the two beams, since a pin turning in one beam only is a pin
    /// spinning, which the rig rightly does not offer.
    through: bool,
}

fn rig_families() -> Vec<RigFamily> {
    use ConnectorKind as K;
    let by = |name: &str| *FAMILIES.iter().find(|f| f.name == name).expect("a placement family");
    let mut out = Vec::new();
    let mut add = |name: &str, ports: &'static [Port], kind: PivotKind, through: bool| {
        out.push(RigFamily { family: by(name), ports, kind, through });
    };
    add("pin-into-pin-hole", &[Port::Pin], PivotKind::Pin, true);
    add("pin-hole-onto-pin", &[Port::Pin], PivotKind::Pin, false);
    add("axle-into-round-hole", &[Port::Pin], PivotKind::Bearing, true);
    add("bar-into-clip", &[Port::Clip, Port::Bar], PivotKind::Clip, false);
    add("clip-onto-bar", &[Port::Clip, Port::Bar], PivotKind::Clip, false);
    add("bar-into-bar-hole", &[Port::Clip, Port::Bar], PivotKind::Clip, false);
    add("bar-hole-onto-bar", &[Port::Clip, Port::Bar], PivotKind::Clip, false);
    add("ball-into-socket", &[Port::Ball, Port::Socket], PivotKind::Ball, false);
    add("socket-onto-ball", &[Port::Ball, Port::Socket], PivotKind::Ball, false);
    add("hinge-finger-into-fork", &[Port::Hinge, Port::Click], PivotKind::Hinge, false);
    add("hinge-fork-onto-finger", &[Port::Hinge, Port::Click], PivotKind::Hinge, false);
    add("turntable-top-onto-base", &[Port::Turntable], PivotKind::Turntable, false);
    add("turntable-base-under-top", &[Port::Turntable], PivotKind::Turntable, false);
    // Not in the placement audit: a wheel's round hole onto an axle standing
    // in a beam, and a gear's axle hole onto the same.
    let extra = |name: &'static str, mine, theirs, partners: &'static [(&'static str, Fixture)]| Family { name, mine, theirs, partners };
    out.push(RigFamily {
        family: extra("pin-hole-onto-axle", K::PinHole, K::Axle, &[("32523", Fixture::StandingAxle), ("3700", Fixture::StandingAxle)]),
        ports: &[Port::Pin],
        kind: PivotKind::Bearing,
        through: false,
    });
    out.push(RigFamily { family: by("axle-hole-onto-axle"), ports: &[Port::Pin], kind: PivotKind::Bearing, through: false });
    out
}

/// What became of one assembly.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
enum Cause {
    /// Could not be put there at all (the placement audit's).
    NotPlaced,
    /// The two sides are one rigid piece, held by what the string says.
    OnePiece(String),
    /// Two pieces, and nothing between them: the rig names no joint.
    NoJoint(String),
    /// A joint, of a port the connection is not.
    WrongPort(String),
    /// A joint, about the wrong line or point.
    WrongAxis(String),
    /// BUILD's Rotate offers no pivot of the kind.
    NoPivot(String),
    /// Turned about the joint, a part refuses it.
    TurnRefused(String),
}

impl Cause {
    fn label(&self) -> String {
        match self {
            Self::NotPlaced => "not placed".into(),
            Self::OnePiece(s) => format!("one piece: {s}"),
            Self::NoJoint(s) => format!("no joint: {s}"),
            Self::WrongPort(s) => format!("wrong kind: {s}"),
            Self::WrongAxis(s) => format!("wrong axis or centre: {s}"),
            Self::NoPivot(s) => format!("BUILD offers no pivot: {s}"),
            Self::TurnRefused(s) => format!("turn refused: {s}"),
        }
    }
}

/// Put `part` on whatever `target` is, the way the pointer does: from each
/// eye in turn, the first seat that is valid, onto the partner, by the
/// family's connectors, and joined afterwards.
#[allow(clippy::too_many_arguments)]
fn seat_on(w: &mut Workspace, catalog: &Catalog, part: PartId, mine: ConnectorKind, theirs: ConnectorKind, target: &Socket, onto: PartInstanceId) -> Option<PartInstanceId> {
    for eye in eyes(target) {
        let at = aim_point(target, eye);
        let ray = Ray { origin: eye, dir: (at - eye).normalize() };
        let Some(snap) = w.resolve_snap_turning(catalog, &ray, part, Orientation::IDENTITY, true, 0) else { continue };
        if !snap.valid || !snap.joint.is_some_and(|j| j.onto == onto && j.mine == mine && j.theirs == theirs) {
            continue;
        }
        let Ok(id) = w.add_part_placed(catalog, part, 4, snap.exact, StepId::FIRST) else { continue };
        if joined(w, id, onto) {
            return Some(id);
        }
        // Not joined by the seat: take it back and try the next eye.
        w.retract(catalog);
    }
    None
}

/// One assembly, built and judged.
fn assess(catalog: &Catalog, fam: &RigFamily, part: PartId, setup: (&str, Fixture), target: &Socket) -> Result<(), (Cause, String)> {
    let family = &fam.family;
    let Some((mut w, partner)) = fixture(catalog, setup.0, setup.1) else { return Err((Cause::NotPlaced, "fixture".into())) };
    let Some(id) = seat_on(&mut w, catalog, part, family.mine, family.theirs, target, partner) else { return Err((Cause::NotPlaced, String::new())) };
    // The sides of the joint: the part and its partner — or, for a pin or an
    // axle with a free end, the partner and a second one on that end.
    let mut sides = (id, partner);
    // A pin or an axle standing in a beam is not a side: the beam is.
    if matches!(setup.1, Fixture::StandingPin | Fixture::StandingAxle) {
        let base = w.model().iter().map(|i| i.id).min().expect("the fixture has a beam");
        sides = (id, base);
    }
    if fam.through {
        let used = w.sockets().of_owner(id).map(|(_, s)| *s).filter(|s| s.kind == family.mine).collect::<Vec<_>>();
        // A round hole takes the second beam, on a pin and on an axle alike.
        let hole = ConnectorKind::PinHole;
        let theirs = if family.mine == ConnectorKind::Pin { ConnectorKind::Pin } else { ConnectorKind::Axle };
        // The ends of the rod that are not in the first beam, farthest first.
        let first = w.sockets().of_owner(partner).map(|(_, s)| s.pos).fold(Vec3::ZERO, |a, p| a + p) / w.sockets().of_owner(partner).count().max(1) as f32;
        // Only ends on the line of the one in the first beam: a part with two
        // pins side by side is held by both, not turned on either.
        let collinear = used.iter().all(|s| {
            let l = used[0];
            let d = s.pos - l.pos;
            s.axis.dot(l.axis).abs() > 0.99 && (d - l.axis * d.dot(l.axis)).length() < 1.5
        });
        let mut ends: Vec<Socket> = if collinear { used.clone() } else { Vec::new() };
        ends.sort_by(|a, b| b.pos.distance(first).total_cmp(&a.pos.distance(first)));
        if let Some(b) = catalog.find(setup.0) {
            for end in ends.iter().take(2) {
                if let Some(second) = seat_on(&mut w, catalog, b, hole, theirs, end, id) {
                    sides = (partner, second);
                    break;
                }
            }
        }
    }
    let rig = w.rig(catalog);
    let model = w.model();
    let desc = |i: PartInstanceId| model.get(i).map(|p| catalog.designation(p.part).to_owned()).unwrap_or_default();
    let (sa, sb) = (rig.segment_of(sides.0), rig.segment_of(sides.1));
    // The connections the pair is held by that turn: a confirmed mate that is
    // not a stud, whichever of the pair's several it is.
    let mates = litor_build::connect::mates(w.sockets());
    let turning_between = |a: PartInstanceId, b: PartInstanceId| -> Vec<litor_build::connect::Mate> {
        mates
            .iter()
            .filter(|m| {
                m.verdict == litor_build::connect::Verdict::Confirmed
                    && !matches!((m.male.1, m.female.1), (ConnectorKind::Stud, _) | (_, ConnectorKind::Stud))
                    && ((m.male.0 == a && m.female.0 == b) || (m.male.0 == b && m.female.0 == a))
            })
            .copied()
            .collect()
    };
    if !mates.iter().any(|m| m.verdict == litor_build::connect::Verdict::Confirmed && [m.male.0, m.female.0].contains(&id) && !matches!((m.male.1, m.female.1), (ConnectorKind::Stud, _) | (_, ConnectorKind::Stud))) {
        return Err((Cause::NotPlaced, "no confirmed mate".into()));
    }
    let links = |a: PartInstanceId, b: PartInstanceId| -> String {
        let mut v: Vec<String> = rig.links.iter().filter(|l| l.parts == litor_build::rig::pair(a, b)).map(|l| format!("{} {}", l.kind.label(), l.verdict.label())).collect();
        v.sort();
        v.dedup();
        v.join("; ")
    };
    if sa == sb {
        let why = {
            let l = links(sides.0, sides.1);
            if l.is_empty() { "through a third part".to_string() } else { l }
        };
        // By contact, when the names found no joint: say what they said.
        let named = |i: PartInstanceId| model.get(i).and_then(|p| catalog.joint(p.part)).map_or("-", |j| j.port.label());
        let why = if why.contains("contact") { format!("{why} (names: {}/{})", named(sides.0), named(sides.1)) } else { why };
        return Err((Cause::OnePiece(short(&why)), format!("{} / {} {why}", desc(sides.0), desc(sides.1))));
    }
    let joint = rig.joints.iter().find(|j| {
        let (p, c) = (rig.segment_of(j.parts.0), rig.segment_of(j.parts.1));
        (p == sa && c == sb) || (p == sb && c == sa)
    });
    let Some(joint) = joint.copied() else {
        let (ja, jb) = (catalog.joint(model.get(sides.0).unwrap().part).map(|j| j.port), catalog.joint(model.get(sides.1).unwrap().part).map(|j| j.port));
        let l = links(sides.0, sides.1);
        let why = match (ja, jb) {
            (None, None) => "neither part names a joint".to_string(),
            (None, Some(p)) => format!("the {} names none (the other: {})", family.mine.label(), p.label()),
            (Some(p), None) => format!("the partner names none ({} names {})", family.mine.label(), p.label()),
            (Some(a), Some(b)) if !a.mates_with().contains(&b) => format!("{} does not mate {}", a.label(), b.label()),
            (Some(a), Some(b)) => format!("{}/{} named, links: {l}", a.label(), b.label()),
        };
        return Err((Cause::NoJoint(why.clone()), format!("{} / {}: {why}; links {l}", desc(sides.0), desc(sides.1))));
    };
    // (b) the kind.
    if !fam.ports.contains(&joint.port) {
        return Err((Cause::WrongPort(format!("{} for {}", joint.port.label(), family.name)), format!("{:?}", joint.port)));
    }
    // (c) the line, or for a ball the point: any one of the mates between the
    // joint's two parts is what it turns about.
    let held = turning_between(joint.parts.0, joint.parts.1);
    let fits = |m: &litor_build::connect::Mate| {
        let axis = m.axis.normalize_or_zero();
        let d = joint.pivot - m.male_pos;
        let off = if joint.port.is_ball() { joint.pivot.distance(m.pos).min(joint.pivot.distance(m.male_pos)) } else { (d - axis * d.dot(axis)).length() };
        (joint.port.is_ball() || joint.axis.dot(axis).abs() >= 0.99, off)
    };
    if !held.is_empty() && !held.iter().any(|m| {
        let (a, off) = fits(m);
        a && off <= 1.0
    }) {
        let m = held[0];
        let (a, off) = fits(&m);
        return Err((
            Cause::WrongAxis(if !a { "axis".into() } else { "centre".into() }),
            format!("joint axis {:.2} pivot {:.1}; connection axis {:.2} at {:.1}; {off:.1} off ({} mates)", joint.axis, joint.pivot, m.axis, m.male_pos, held.len()),
        ));
    }
    // BUILD's Rotate: a pivot of the kind on either side.
    let offered = [sides.0, sides.1].iter().any(|s| w.pivot_connectors(catalog, *s).iter().any(|c| c.kind == fam.kind || (fam.kind == PivotKind::Pin && c.kind == PivotKind::PinHole) || (fam.kind == PivotKind::Hinge && c.kind == PivotKind::ClickHinge)))
        || [sides.0, sides.1].iter().any(|s| w.joint_line(&[*s]).is_some_and(|l| l.kind == fam.kind));
    if !offered {
        if std::env::var_os("RIG_DEBUG").is_some() {
            eprintln!("{} {} sides {:?}: joints {:?}", family.name, catalog.designation(part), sides, rig.joints.iter().map(|j| (j.parts, j.port, j.pivot, j.axis)).collect::<Vec<_>>());
            for m in mates.iter().filter(|m| !matches!((m.male.1, m.female.1), (ConnectorKind::Stud, _) | (_, ConnectorKind::Stud))) {
                eprintln!("   {:?} {:?} / {:?} {:?} {:?} pos {:.1} male {:.1} axis {:.2}", m.male.0, m.male.1, m.female.0, m.female.1, m.verdict, m.pos, m.male_pos, m.axis);
            }
        }
        let have: Vec<String> = [sides.0, sides.1].iter().flat_map(|s| w.pivot_connectors(catalog, *s)).map(|c| c.kind.label().to_string()).collect();
        return Err((Cause::NoPivot(fam.kind.label().into()), format!("has {have:?}")));
    }
    // (e) Turned about it: the child side and what hangs from it, as Rotate
    // turns them.
    let moves: Vec<_> = rig
        .moved_by(joint.id)
        .iter()
        .filter_map(|p| model.get(*p).map(|i| (*p, litor_build::pivot::turned_about(i.placement, joint.pivot, joint.axis, 0.5))))
        .collect();
    let mut turned = w;
    if let Err(e) = turned.turn_many(catalog, &moves) {
        return Err((Cause::TurnRefused(short(&format!("{e:?}"))), format!("{e:?}")));
    }
    Ok(())
}

fn short(s: &str) -> String {
    // Numbers and ids out of a cause, so that like causes group.
    let mut out = String::new();
    let mut digits = false;
    for c in s.chars() {
        if c.is_ascii_digit() {
            if !digits {
                out.push('#');
            }
            digits = true;
        } else {
            digits = false;
            out.push(c);
        }
    }
    out.chars().take(110).collect()
}

/// The family of a part for grouping: its first two words, sizes left out.
fn part_family(description: &str) -> String {
    let mut words = description.split_whitespace().filter(|w| !w.chars().next().is_some_and(|c| c.is_ascii_digit()));
    let first = words.next().unwrap_or("");
    let second = if matches!(first, "Technic" | "Minifig" | "Electric" | "Plate" | "Tile" | "Brick") { words.next().unwrap_or("") } else { "" };
    format!("{first} {second}").trim().to_string()
}

pub fn rig_audit(catalog: &Catalog, limit: usize, only: Option<&str>, only_parts: Option<&str>) -> String {
    let all = parts(catalog);
    let mut out = String::new();
    let mut summary: Vec<Vec<String>> = Vec::new();
    let mut detail = String::new();
    let mut causes: BTreeMap<String, usize> = BTreeMap::new();
    let mut lines = String::new();
    for fam in rig_families().iter().filter(|f| only.is_none_or(|o| o == f.family.name)) {
        let started = std::time::Instant::now();
        let family = &fam.family;
        let carrying: Vec<_> = all
            .iter()
            .filter(|(id, d, _)| only_parts.is_none_or(|p| p.split(',').any(|x| x == d)) && catalog.connectors(*id).iter().any(|c| c.kind == family.mine))
            .cloned()
            .collect();
        let total = carrying.len();
        // The first partner only, at its first connector of the kind aimed at
        // (or the third of a standing rod's): what the audit is about is the
        // rig, not the many seats the placement audit already sweeps.
        let partner_pick = |n: usize| -> Option<(&str, Fixture, Socket)> {
            let (designation, kind) = family.partners.get(n)?;
            let (w, partner) = fixture(catalog, designation, *kind)?;
            let mut targets: Vec<Socket> = w.sockets().of_owner(partner).map(|(_, s)| *s).filter(|s| s.kind == family.theirs).collect();
            if *kind == Fixture::StandingPin {
                targets.retain(|s| s.axis.y > 0.5 || s.axis.z > 0.5);
            }
            targets.sort_by(|a, b| (a.pos.x, a.pos.y, a.pos.z).partial_cmp(&(b.pos.x, b.pos.y, b.pos.z)).unwrap());
            Some((*designation, *kind, *targets.first()?))
        };
        let setups: Vec<(&str, Fixture, Socket)> = (0..family.partners.len()).filter_map(partner_pick).collect();
        if setups.is_empty() {
            continue;
        }
        let results: Vec<(String, String, String, Vec<(Cause, String)>, usize)> = parallel(&carrying, |(id, d, n)| {
            let mut fails = Vec::new();
            let mut placed = 0;
            for (designation, kind, target) in &setups {
                match assess(catalog, fam, *id, (designation, *kind), target) {
                    Ok(()) => placed += 1,
                    Err((Cause::NotPlaced, _)) => {}
                    Err((cause, why)) => {
                        placed += 1;
                        fails.push((cause, format!("[{designation}] {why}")));
                    }
                }
            }
            (d.clone(), n.clone(), part_family(n), fails, placed)
        });
        let tried = results.iter().filter(|r| r.4 > 0).count();
        let failing = results.iter().filter(|r| !r.3.is_empty()).count();
        let mut by: BTreeMap<String, usize> = BTreeMap::new();
        for r in &results {
            let mut seen: Vec<String> = r.3.iter().map(|f| f.0.label()).collect();
            seen.sort();
            seen.dedup();
            for c in seen {
                *by.entry(c.clone()).or_default() += 1;
                *causes.entry(format!("{} | {c}", family.name)).or_default() += 1;
            }
        }
        summary.push(vec![
            family.name.into(),
            total.to_string(),
            tried.to_string(),
            failing.to_string(),
            by.iter().map(|(c, n)| format!("{c}: {n}")).collect::<Vec<_>>().join("; "),
        ]);
        let _ = writeln!(detail, "### {} — {failing} of {tried} placed parts fail ({total} carry it; {:?})\n", family.name, started.elapsed());
        // By part family.
        let mut fams: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        for r in results.iter().filter(|r| r.4 > 0) {
            let e = fams.entry(r.2.clone()).or_default();
            e.0 += 1;
            if !r.3.is_empty() {
                e.1 += 1;
            }
        }
        let mut worst: Vec<_> = fams.iter().filter(|(_, (_, f))| *f > 0).collect();
        worst.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(b.0)));
        if !worst.is_empty() {
            let _ = writeln!(detail, "By part family (failing / placed): {}\n", worst.iter().take(14).map(|(k, (n, f))| format!("{k} {f}/{n}")).collect::<Vec<_>>().join(", "));
        }
        let mut offenders: Vec<_> = results.iter().filter(|r| !r.3.is_empty()).collect();
        offenders.sort_by(|a, b| a.0.cmp(&b.0));
        for r in &offenders {
            for (c, why) in &r.3 {
                let _ = writeln!(lines, "{}\t{}\t{}\t{}", family.name, r.0, c.label(), why);
            }
        }
        table(
            &mut detail,
            &["part", "description", "cause", "detail"],
            offenders.iter().take(limit).map(|r| {
                let (c, why) = &r.3[0];
                let why: String = why.chars().take(260).collect();
                vec![r.0.clone(), r.1.clone(), c.label(), format!("`{why}`")]
            }),
        );
        eprintln!("{}: {failing}/{tried} fail, {:?}", family.name, started.elapsed());
    }
    let _ = writeln!(out, "## Rig audit\n");
    table(&mut out, &["family", "parts carrying", "placed", "failing", "by cause (parts)"], summary);
    let mut by_cause: BTreeMap<String, usize> = BTreeMap::new();
    for (k, n) in &causes {
        let cause = k.split_once(" | ").map(|(_, c)| c).unwrap_or(k);
        *by_cause.entry(cause.to_string()).or_default() += n;
    }
    let _ = writeln!(out, "### Failures by cause (part x family)\n");
    let mut rows: Vec<_> = by_cause.into_iter().collect();
    rows.sort_by(|a, b| b.1.cmp(&a.1));
    table(&mut out, &["cause", "count"], rows.into_iter().map(|(c, n)| vec![c, n.to_string()]));
    out.push_str(&detail);
    if let Ok(path) = std::env::var("RIG_AUDIT_LINES") {
        std::fs::write(path, lines).expect("the lines are written");
    }
    out
}
