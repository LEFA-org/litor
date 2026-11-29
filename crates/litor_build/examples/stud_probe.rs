//! For each stud of the given parts: which parts' boxes contain the middle of
//! the stud, and what the insertion test measures inside each.
use litor_build::rig::PartShapes;
use litor_ldraw::ConnectorKind;

fn hit(tris: &[[glam::Vec3; 3]], o: glam::Vec3, d: glam::Vec3) -> Option<f32> {
    let mut best = f32::INFINITY;
    for t in tris {
        let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
        let p = d.cross(e2);
        let det = e1.dot(p);
        if det.abs() < 1e-5 { continue; }
        let inv = 1.0 / det;
        let s = o - t[0];
        let u = s.dot(p) * inv;
        if !(-1e-5..=1.0 + 1e-5).contains(&u) { continue; }
        let q = s.cross(e1);
        let v = d.dot(q) * inv;
        if v < -1e-5 || u + v > 1.0 + 1e-5 { continue; }
        let dist = e2.dot(q) * inv;
        if dist > 1e-5 && dist < best { best = dist; }
    }
    best.is_finite().then_some(best)
}

fn main() {
    let ids: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    for id in ids {
        let id = litor_model::PartInstanceId(id);
        println!("{}", desc(id));
        for (_, s) in w.sockets().iter().filter(|(_, s)| s.owner == id && s.kind == ConnectorKind::Stud) {
            let probe = s.pos + s.axis * 2.0;
            println!("  stud at {:.1?} axis {:.2?}", s.pos, s.axis);
            for inst in model.iter() {
                if inst.id == id { continue; }
                let (lo, hi) = catalog.mesh_box(inst.part);
                let (lo, hi) = (lo.min(hi), lo.max(hi));
                let m = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
                let inv = m.inverse();
                let local = inv.transform_point3(probe);
                if (0..3).any(|k| local[k] < lo[k] - 0.5 || local[k] > hi[k] + 0.5) { continue; }
                let mesh = catalog.mesh(inst.part);
                let at = |k: u32| glam::Vec3::from(mesh.vertices[k as usize].position);
                let tris: Vec<[glam::Vec3; 3]> = mesh.indices.chunks_exact(3).map(|t| [at(t[0]), at(t[1]), at(t[2])]).collect();
                let axis = inv.transform_vector3(s.axis).normalize();
                let base = inv.transform_point3(s.pos + s.axis * 0.5);
                let ceiling = hit(&tris, base, axis).map(|c| c + 0.5);
                let side = axis.any_orthonormal_vector();
                let other = axis.cross(side);
                let grips: Vec<String> = (0..8).map(|i| {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    let d = side * a.cos() + other * a.sin();
                    hit(&tris, local, d).map_or("-".into(), |x| format!("{x:.1}"))
                }).collect();
                println!("     inside {:<60} ceiling {:?}  walls {}", desc(inst.id), ceiling.map(|c| format!("{c:.1}")), grips.join(" "));
            }
        }
    }
}
