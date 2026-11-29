//! Which pieces the biggest piece of a submodel touches, how much, and the
//! nearest compatible connectors across each boundary.
use std::collections::HashMap;

use litor_build::rig::PartShapes;
use litor_snap::mating::mating;

fn main() {
    let name = std::env::args().nth(1).unwrap_or_else(|| "submodel group 13".into());
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let me = rig.segments.iter().filter(|s| s.name == name).max_by_key(|s| s.parts.len()).unwrap();
    println!("{} ({} parts)", me.name, me.parts.len());
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let bx = |p: litor_model::PartInstanceId| {
        let i = model.get(p).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        let (mut x, mut y) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
        for k in 0..8 { let c = m.transform_point3(glam::vec3(if k&1==0{lo.x}else{hi.x}, if k&2==0{lo.y}else{hi.y}, if k&4==0{lo.z}else{hi.z})); x = x.min(c); y = y.max(c); }
        (x, y)
    };
    let mine: std::collections::HashSet<_> = me.parts.iter().copied().collect();
    let mut by_piece: HashMap<litor_build::rig::SegmentId, (usize, f32, String)> = HashMap::new();
    for pa in &me.parts {
        let (a0, a1) = bx(*pa);
        for inst in model.iter() {
            if mine.contains(&inst.id) { continue; }
            let (b0, b1) = bx(inst.id);
            let gap = (0..3).map(|k| (a0[k] - b1[k]).max(b0[k] - a1[k])).fold(f32::NEG_INFINITY, f32::max);
            if gap > 0.5 { continue; }
            let seg = rig.segment_of(inst.id).unwrap();
            let sa: Vec<_> = w.sockets().iter().filter(|(_, s)| s.owner == *pa).map(|(_, s)| *s).collect();
            let sb: Vec<_> = w.sockets().iter().filter(|(_, s)| s.owner == inst.id).map(|(_, s)| *s).collect();
            let entry = by_piece.entry(seg).or_insert((0, f32::INFINITY, String::new()));
            entry.0 += 1;
            for x in sa.iter().chain(sb.iter()) { for y in sa.iter().chain(sb.iter()) {
                if x.owner == y.owner || !x.kind.is_male() || mating(x.kind, y.kind).is_none() { continue; }
                let d = x.pos.distance(y.pos);
                if d < entry.1 { entry.1 = d; entry.2 = format!("{} of {} -> {} of {} (dot {:+.2})", x.kind.label(), desc(x.owner), y.kind.label(), desc(y.owner), x.axis.dot(y.axis)); }
            }}
        }
    }
    let mut rows: Vec<_> = by_piece.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1.0));
    for (seg, (n, d, s)) in rows {
        let sg = rig.segment(seg).unwrap();
        println!("  {:>3} contacts with {} ({} parts)   nearest connectors {:.1}: {}", n, sg.name, sg.parts.len(), d, s);
    }
    println!("\nlinks leaving the piece:");
    for pa in &me.parts {
        for l in rig.links_of(*pa) {
            let other = if l.parts.0 == *pa { l.parts.1 } else { l.parts.0 };
            if mine.contains(&other) { continue; }
            let sg = rig.segment_of(other).and_then(|s| rig.segment(s)).unwrap();
            println!("  {:<22} {:<30} {} -> {} [{} {}]", l.kind.label(), l.verdict.label(), desc(*pa), desc(other), sg.name, sg.parts.len());
        }
    }
}
