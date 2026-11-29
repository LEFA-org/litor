//! Can each joint actually move? How deeply the two pieces a joint separates
//! push into each other, ignoring the joint's own parts.
use litor_build::rig::PartShapes;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let shape = |id: litor_model::PartInstanceId| {
        let i = model.get(id).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        (m, m.inverse(), lo.min(hi), lo.max(hi))
    };
    let samples = |m: glam::Mat4, lo: glam::Vec3, hi: glam::Vec3| {
        let mut v = Vec::with_capacity(27);
        for x in 0..3 { for y in 0..3 { for z in 0..3 {
            v.push(m.transform_point3(glam::vec3(
                lo.x + (hi.x - lo.x) * x as f32 * 0.5,
                lo.y + (hi.y - lo.y) * y as f32 * 0.5,
                lo.z + (hi.z - lo.z) * z as f32 * 0.5)));
        }}}
        v
    };
    let depth = |pts: &[glam::Vec3], inv: glam::Mat4, lo: glam::Vec3, hi: glam::Vec3| {
        pts.iter().map(|p| {
            let l = inv.transform_point3(*p);
            (0..3).map(|k| (l[k] - lo[k]).min(hi[k] - l[k])).fold(f32::INFINITY, f32::min)
        }).fold(f32::NEG_INFINITY, f32::max)
    };
    let mut rows: Vec<(i32, String)> = Vec::new();
    for j in &rig.joints {
        let (Some(parent), Some(child)) = (rig.segment(j.parent), rig.segment(j.child)) else { continue };
        let mut worst = f32::NEG_INFINITY;
        let mut which = String::new();
        for a in &parent.parts {
            if *a == j.parts.0 || *a == j.parts.1 { continue }
            let (ma, ia, loa, hia) = shape(*a);
            let sa = samples(ma, loa, hia);
            for b in &child.parts {
                if *b == j.parts.0 || *b == j.parts.1 { continue }
                let (mb, ib, lob, hib) = shape(*b);
                if ma.w_axis.truncate().distance(mb.w_axis.truncate()) > 120.0 { continue }
                let d = depth(&sa, ib, lob, hib).max(depth(&samples(mb, lob, hib), ia, loa, hia));
                if d > worst {
                    worst = d;
                    which = format!("{} #{} into {} #{}", catalog.description(model.get(*a).unwrap().part), a.0,
                        catalog.description(model.get(*b).unwrap().part), b.0);
                }
            }
        }
        rows.push(((worst * 100.0) as i32, format!(
            "{:6.2} LDU  {:<12} {:<28} ({:>3}) <- {:<28} ({:>3})   {}",
            worst, j.port.label(), parent.name, parent.parts.len(), child.name, child.parts.len(), which)));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (_, r) in rows.iter().take(18) { println!("{r}"); }
}
