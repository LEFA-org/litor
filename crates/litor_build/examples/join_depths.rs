//! How far the faces of parts that are *known* to be joined go into each
//! other, on the sample — confirmed connectors and the rig's joints. LDraw
//! draws friction ridges, clips, tyres and sockets with some interference,
//! and this measures how much: the number the collision test's tolerance for
//! crossing faces is set from.
fn main() {
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let ws = sample.workspace;
    let model = ws.model();
    let rig = ws.rig(catalog);
    let mut joined: std::collections::BTreeMap<_, &str> = Default::default();
    for r in ws.relations().iter().filter(|r| r.state == litor_build::connect::RelationState::Confirmed) {
        joined.insert(r.parts, "connector");
    }
    for l in rig.links.iter().filter(|l| litor_build::select::is_confirmed(l.verdict)) {
        joined.entry(litor_build::rig::pair(l.parts.0, l.parts.1)).or_insert("rig");
    }
    let mut depths: Vec<(f32, &str, String)> = Vec::new();
    for (a, b, _) in ws.occupancy().overlapping_pairs() {
        let Some(how) = joined.get(&(a, b)) else { continue };
        let (ia, ib) = (model.get(a).unwrap(), model.get(b).unwrap());
        let deepest = litor_build::inspect::meetings(catalog, ia, ib, litor_build::surface::Tolerance { press: 0.0, ..litor_build::surface::Tolerance::PARTS }, 100_000)
            .iter()
            .filter(|m| !m.flush)
            .map(|m| m.depth)
            .fold(0.0f32, f32::max);
        depths.push((deepest, how, format!("#{} {} x #{} {}", a.0, catalog.description(ia.part), b.0, catalog.description(ib.part))));
    }
    depths.sort_by(|x, y| x.0.total_cmp(&y.0));
    let n = depths.len();
    println!("{n} joined pairs whose boxes overlap");
    for limit in [0.5f32, 0.75, 1.0, 1.25, 1.5, 1.75, 2.0, 3.0, 5.0] {
        let over = depths.iter().filter(|d| d.0 > limit).count();
        println!("  crossing deeper than {limit:>4.2} LDU: {over:>5} ({:.1}%)", 100.0 * over as f32 / n.max(1) as f32);
    }
    for (d, how, what) in depths.iter().rev().take(30) {
        println!("  {d:5.2}  {how:<9} {what}");
    }
}
