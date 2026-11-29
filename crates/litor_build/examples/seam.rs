//! Between the two biggest pieces named by a submodel: every pair of parts that
//! touch across the seam, and the nearest compatible connectors between them.
use litor_build::rig::PartShapes;
use litor_snap::mating::mating;

fn main() {
    let (a_name, b_name) = (
        std::env::args().nth(1).unwrap_or_else(|| "submodel group 25".into()),
        std::env::args().nth(2).unwrap_or_else(|| "submodel group 13".into()),
    );
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let biggest = |name: &str| rig.segments.iter().filter(|s| s.name == name).max_by_key(|s| s.parts.len()).unwrap();
    let (a, b) = (biggest(&a_name), biggest(&b_name));
    println!("{} ({}) vs {} ({})", a.name, a.parts.len(), b.name, b.parts.len());
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let bx = |p: litor_model::PartInstanceId| {
        let i = model.get(p).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        let (mut x, mut y) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
        for k in 0..8 { let c = m.transform_point3(glam::vec3(if k&1==0{lo.x}else{hi.x}, if k&2==0{lo.y}else{hi.y}, if k&4==0{lo.z}else{hi.z})); x = x.min(c); y = y.max(c); }
        (x, y)
    };
    let mut n = 0;
    for pa in &a.parts {
        let (a0, a1) = bx(*pa);
        for pb in &b.parts {
            let (b0, b1) = bx(*pb);
            let gap = (0..3).map(|k| (a0[k] - b1[k]).max(b0[k] - a1[k])).fold(f32::NEG_INFINITY, f32::max);
            if gap > 1.0 { continue; }
            n += 1;
            let sa: Vec<_> = w.sockets().iter().filter(|(_, s)| s.owner == *pa).map(|(_, s)| *s).collect();
            let sb: Vec<_> = w.sockets().iter().filter(|(_, s)| s.owner == *pb).map(|(_, s)| *s).collect();
            let mut best: Option<(f32, String)> = None;
            for x in sa.iter().chain(sb.iter()) { for y in sa.iter().chain(sb.iter()) {
                if x.owner == y.owner || !x.kind.is_male() || mating(x.kind, y.kind).is_none() { continue; }
                let d = x.pos.distance(y.pos);
                let dot = x.axis.dot(y.axis);
                if best.as_ref().is_none_or(|bb| d < bb.0) { best = Some((d, format!("{} -> {} dot {:+.2} off {:.1},{:.1},{:.1}", x.kind.label(), y.kind.label(), dot, y.pos.x-x.pos.x, y.pos.y-x.pos.y, y.pos.z-x.pos.z))); }
            }}
            println!("  gap {gap:5.1}  {:<50} | {:<50} | {}", desc(*pa), desc(*pb), best.map_or("no compatible connectors".into(), |bb| format!("{:.1} {}", bb.0, bb.1)));
        }
    }
    println!("{n} touching pairs");
}
