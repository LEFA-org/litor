//! Where the piece holding a given part touches other pieces, and what the
//! connectors across that boundary are.
use litor_build::rig::PartShapes;
use litor_snap::mating::mating;

fn main() {
    let id = litor_model::PartInstanceId(std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(261));
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let seg = rig.segment_of(id).unwrap();
    let mine: std::collections::HashSet<_> = rig.segment(seg).unwrap().parts.iter().copied().collect();
    println!("piece of {} parts:", mine.len());
    for p in &mine { println!("   {}", desc(*p)); }
    let bx = |p: litor_model::PartInstanceId| {
        let i = model.get(p).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        let (mut a, mut b) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
        for k in 0..8 { let c = m.transform_point3(glam::vec3(if k&1==0{lo.x}else{hi.x}, if k&2==0{lo.y}else{hi.y}, if k&4==0{lo.z}else{hi.z})); a = a.min(c); b = b.max(c); }
        (a, b)
    };
    println!("\ntouching other pieces:");
    for p in &mine {
        let (a0, a1) = bx(*p);
        for inst in model.iter() {
            if mine.contains(&inst.id) { continue; }
            let (b0, b1) = bx(inst.id);
            let gap = (0..3).map(|k| (a0[k] - b1[k]).max(b0[k] - a1[k])).fold(f32::NEG_INFINITY, f32::max);
            if gap > 0.5 { continue; }
            // Nearest compatible connectors between the two.
            let sa: Vec<_> = w.sockets().iter().filter(|(_, s)| s.owner == *p).map(|(_, s)| *s).collect();
            let sb: Vec<_> = w.sockets().iter().filter(|(_, s)| s.owner == inst.id).map(|(_, s)| *s).collect();
            let mut best: Option<(f32, String)> = None;
            for x in sa.iter().chain(sb.iter()) { for y in sa.iter().chain(sb.iter()) {
                if x.owner == y.owner || !x.kind.is_male() || mating(x.kind, y.kind).is_none() { continue; }
                let d = x.pos.distance(y.pos);
                if best.as_ref().is_none_or(|b| d < b.0) { best = Some((d, format!("{} of {} -> {} of {}  off {:.1},{:.1},{:.1}", x.kind.label(), x.owner.0, y.kind.label(), y.owner.0, y.pos.x-x.pos.x, y.pos.y-x.pos.y, y.pos.z-x.pos.z))); }
            }}
            let other_seg = rig.segment_of(inst.id).and_then(|s| rig.segment(s)).map(|s| s.parts.len()).unwrap_or(0);
            println!("   {:<44} touches {:<52} (piece {:>4})  box gap {:5.1}  nearest {}", desc(*p), desc(inst.id), other_seg, gap, best.map_or("no compatible connectors".into(), |b| format!("{:.1}: {}", b.0, b.1)));
        }
    }
}
