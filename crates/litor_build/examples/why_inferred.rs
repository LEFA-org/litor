//! For every attachment made by contact alone, why no connector joined the two
//! parts: one has no connectors, the nearest compatible pair is too far, or it
//! was found and turned down.
use std::collections::HashMap;

use litor_build::rig::LinkVerdict;
use litor_snap::mating::mating;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let index = w.sockets();

    let mut by_owner: HashMap<litor_model::PartInstanceId, Vec<litor_snap::Socket>> = HashMap::new();
    for (_, s) in index.iter() {
        by_owner.entry(s.owner).or_default().push(*s);
    }
    let desc = |id| model.get(id).map(|i| catalog.description(i.part).to_owned()).unwrap_or_default();

    let mut reasons: HashMap<String, usize> = HashMap::new();
    let mut no_conn_parts: HashMap<String, usize> = HashMap::new();
    let mut far: Vec<(f32, f32, String)> = Vec::new();
    for l in rig.links.iter().filter(|l| l.verdict == LinkVerdict::Inferred) {
        let (a, b) = l.parts;
        let (sa, sb) = (by_owner.get(&a).cloned().unwrap_or_default(), by_owner.get(&b).cloned().unwrap_or_default());
        if sa.is_empty() || sb.is_empty() {
            *reasons.entry("a part with no connectors at all".into()).or_default() += 1;
            for (id, s) in [(a, &sa), (b, &sb)] {
                if s.is_empty() {
                    *no_conn_parts.entry(desc(id)).or_default() += 1;
                }
            }
            continue;
        }
        // Nearest compatible pair across the two parts.
        let mut best: Option<(f32, f32, &litor_snap::Socket, &litor_snap::Socket)> = None;
        for x in sa.iter().chain(sb.iter()) {
            for y in sa.iter().chain(sb.iter()) {
                if x.owner == y.owner || !x.kind.is_male() || mating(x.kind, y.kind).is_none() {
                    continue;
                }
                let d = x.pos.distance(y.pos);
                let dot = x.axis.dot(y.axis);
                let al = if y.kind.axis_is_directional() { -dot } else { dot.abs() };
                if best.is_none_or(|(bd, _, _, _)| d < bd) {
                    best = Some((d, al, x, y));
                }
            }
        }
        match best {
            None => {
                *reasons.entry("connectors, but no compatible kinds between them".into()).or_default() += 1;
                let ka: Vec<_> = sa.iter().map(|s| s.kind.label()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
                let kb: Vec<_> = sb.iter().map(|s| s.kind.label()).collect::<std::collections::BTreeSet<_>>().into_iter().collect();
                *reasons.entry(format!("    kinds {ka:?} vs {kb:?}")).or_default() += 1;
            }
            Some((d, al, x, y)) => {
                let r = if d > 2.0 { "nearest compatible pair farther than 2 LDU" } else if al < 0.98 { "within reach but misaligned" } else { "within reach and aligned — lost to occupancy" };
                *reasons.entry(r.into()).or_default() += 1;
                if d > 2.0 {
                    far.push((d, al, format!("{} {} -> {} {}  (off {:.1},{:.1},{:.1})", x.kind.label(), desc(x.owner), y.kind.label(), desc(y.owner), y.pos.x - x.pos.x, y.pos.y - x.pos.y, y.pos.z - x.pos.z)));
                }
            }
        }
    }
    let mut rows: Vec<_> = reasons.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    println!("contact-only attachments, by why no connector held them:");
    for (r, c) in rows {
        println!("  {c:>4}  {r}");
    }
    let mut rows: Vec<_> = no_conn_parts.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    println!("\nparts with no connectors at all, in those attachments:");
    for (r, c) in rows.iter().take(25) {
        println!("  {c:>4}  {r}");
    }
    far.sort_by(|a, b| a.0.total_cmp(&b.0));
    println!("\nnearest pair too far, distance histogram:");
    for w in [2.0f32, 3.0, 4.0, 6.0, 8.0, 12.0, 20.0, 1e9].windows(2) {
        println!("  [{:>4},{:>5})  {}", w[0], if w[1] > 1e8 { "inf".into() } else { w[1].to_string() }, far.iter().filter(|f| f.0 > w[0] && f.0 <= w[1]).count());
    }
    for (d, al, s) in far.iter().take(25) {
        println!("  {d:5.1} al {al:+.2}  {s}");
    }

    // The big ones: which attachments carry the most parts with them.
    let mut parent: HashMap<litor_model::PartInstanceId, litor_model::PartInstanceId> = HashMap::new();
    fn find(p: &mut HashMap<litor_model::PartInstanceId, litor_model::PartInstanceId>, x: litor_model::PartInstanceId) -> litor_model::PartInstanceId {
        let mut r = x;
        while let Some(&n) = p.get(&r) { if n == r { break } r = n; }
        r
    }
    for l in rig.links.iter().filter(|l| matches!(l.verdict, LinkVerdict::Rigid | LinkVerdict::Joint)) {
        let (a, b) = (find(&mut parent, l.parts.0), find(&mut parent, l.parts.1));
        if a != b { parent.insert(a.max(b), a.min(b)); }
    }
    let mut size: HashMap<litor_model::PartInstanceId, usize> = HashMap::new();
    for i in model.iter() { *size.entry(find(&mut parent, i.id)).or_default() += 1; }
    let mut comps: Vec<_> = size.iter().map(|(k, v)| (*v, *k)).collect();
    comps.sort_by_key(|c| std::cmp::Reverse(c.0));
    println!("\nconfirmed-only components, biggest: {:?}", comps.iter().take(12).map(|c| c.0).collect::<Vec<_>>());
    for l in rig.links.iter().filter(|l| l.verdict == LinkVerdict::Inferred) {
        let (ra, rb) = (find(&mut parent, l.parts.0), find(&mut parent, l.parts.1));
        let (na, nb) = (size[&ra], size[&rb]);
        if na.min(nb) >= 20 {
            println!("  {na:>4} <-> {nb:<4} via {}  <->  {}", desc(l.parts.0), desc(l.parts.1));
        }
    }
}
