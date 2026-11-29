//! How deep does one half of each candidate joint go into the other?
//!
//! A candidate is two complementary joint parts whose boxes overlap. Real
//! joints have one part's geometry inside the other's; parts that merely sit
//! against each other have almost none. This measures whether that separates.
use litor_build::rig::PartShapes;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();

    struct P {
        id: litor_model::PartInstanceId,
        d: String,
        j: litor_parts::joints::PartJoint,
        m: glam::Mat4,
        lo: glam::Vec3,
        hi: glam::Vec3,
        verts: Vec<glam::Vec3>,
        min: glam::Vec3,
        max: glam::Vec3,
    }
    let mut ps = Vec::new();
    for i in model.iter() {
        let Some(j) = catalog.joint(i.part) else { continue };
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        // Vertices alone miss a rod through a clip: a cylinder has vertices
        // only at its two ends. Triangle centroids and edge midpoints land
        // along its length.
        let mesh = catalog.mesh(i.part);
        let at = |k: u32| glam::Vec3::from(mesh.vertices[k as usize].position);
        let mut local: Vec<glam::Vec3> = mesh.vertices.iter().map(|v| glam::Vec3::from(v.position)).collect();
        for t in mesh.indices.chunks_exact(3) {
            let (a, b, c) = (at(t[0]), at(t[1]), at(t[2]));
            local.extend([(a + b + c) / 3.0, (a + b) * 0.5, (b + c) * 0.5, (c + a) * 0.5]);
        }
        let verts: Vec<glam::Vec3> = local.iter().map(|v| m.transform_point3(*v)).collect();
        let (mut min, mut max) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
        for v in &verts {
            min = min.min(*v);
            max = max.max(*v);
        }
        ps.push(P { id: i.id, d: catalog.designation(i.part).to_owned(), j, m, lo, hi, verts, min, max });
    }

    // Deepest any vertex of `a` sits inside `b`'s box, in LDU; negative outside.
    let depth = |a: &P, b: &P| {
        let inv = b.m.inverse();
        a.verts
            .iter()
            .map(|v| {
                let l = inv.transform_point3(*v);
                (0..3).map(|k| (l[k] - b.lo[k]).min(b.hi[k] - l[k])).fold(f32::INFINITY, f32::min)
            })
            .fold(f32::NEG_INFINITY, f32::max)
    };

    let mut rows = Vec::new();
    for (i, a) in ps.iter().enumerate() {
        for b in &ps[i + 1..] {
            if !a.j.port.mates_with().contains(&b.j.port) {
                continue;
            }
            if (0..3).any(|k| a.min[k] > b.max[k] || b.min[k] > a.max[k]) {
                continue;
            }
            let d = depth(a, b).max(depth(b, a));
            rows.push((d, format!("{:?} {} #{} <-> {:?} {} #{}", a.j.port, a.d, a.id.0, b.j.port, b.d, b.id.0)));
        }
    }
    rows.sort_by(|x, y| x.0.total_cmp(&y.0));
    println!("candidates (complementary, boxes overlap): {}", rows.len());
    let buckets = [0.0f32, 0.5, 1.0, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, f32::INFINITY];
    for w in buckets.windows(2) {
        let n = rows.iter().filter(|(d, _)| *d >= w[0] && *d < w[1]).count();
        println!("  depth [{:>4}, {:>4})  {n}", w[0], w[1]);
    }
    println!("  depth < 0 {}", rows.iter().filter(|(d, _)| *d < 0.0).count());
    println!("\nshallowest 30:");
    for (d, s) in rows.iter().take(30) {
        println!("  {d:6.2}  {s}");
    }
}
