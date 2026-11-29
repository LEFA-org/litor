//! For two parts: box gap, how far each goes into the other, and which
//! connectors of each point at the other (base outside, tip within reach).
use litor_build::rig::PartShapes;
fn main() {
    let ids: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let shape = |id: u64| {
        let i = model.get(litor_model::PartInstanceId(id)).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        (m, m.inverse(), lo.min(hi), lo.max(hi), i.part)
    };
    let (ma, ia, loa, hia, pa) = shape(ids[0]);
    let (mb, ib, lob, hib, pb) = shape(ids[1]);
    let clamp = |inv: glam::Mat4, m: glam::Mat4, lo: glam::Vec3, hi: glam::Vec3, p: glam::Vec3| m.transform_point3(inv.transform_point3(p).clamp(lo, hi));
    let samples = |m: glam::Mat4, lo: glam::Vec3, hi: glam::Vec3| {
        let mut v = Vec::new();
        for x in 0..3 { for y in 0..3 { for z in 0..3 {
            v.push(m.transform_point3(glam::vec3(lo.x + (hi.x-lo.x)*x as f32*0.5, lo.y + (hi.y-lo.y)*y as f32*0.5, lo.z + (hi.z-lo.z)*z as f32*0.5)));
        }}}
        v
    };
    let depth = |pts: &[glam::Vec3], inv: glam::Mat4, lo: glam::Vec3, hi: glam::Vec3| pts.iter().map(|p| { let l = inv.transform_point3(*p); (0..3).map(|k| (l[k]-lo[k]).min(hi[k]-l[k])).fold(f32::INFINITY, f32::min) }).fold(f32::NEG_INFINITY, f32::max);
    println!("a into b: {:.2}   b into a: {:.2}", depth(&samples(ma, loa, hia), ib, lob, hib), depth(&samples(mb, lob, hib), ia, loa, hia));
    for (name, part, m, oinv, om, olo, ohi) in [("a", pa, ma, ib, mb, lob, hib), ("b", pb, mb, ia, ma, loa, hia)] {
        for c in catalog.connectors(part).iter() {
            let pos = m.transform_point3(c.position);
            let axis = m.transform_vector3(c.axis).normalize();
            let probe = pos + axis * 2.5;
            let base_out = clamp(oinv, om, olo, ohi, pos).distance(pos);
            let tip = clamp(oinv, om, olo, ohi, probe).distance(probe);
            if tip <= 2.5 {
                println!("  {name} {:<9} base {:.2} from other, tip {:.2}  -> facing {}", c.kind.label(), base_out, tip, base_out > 0.25);
            }
        }
    }
}
