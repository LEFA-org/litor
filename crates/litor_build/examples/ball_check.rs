//! Every ball-family joint part the rig left out of a joint, and the nearest
//! complementary half to it — measured between the two **boxes**, not their
//! centres, since a ball on a long stalk has its centre nowhere near its ball.
use litor_build::rig::PartShapes;
use litor_parts::joints::Port;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let world_box = |id: litor_model::PartInstanceId| {
        let i = model.get(id).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        let (mut a, mut b) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
        for k in 0..8 {
            let c = m.transform_point3(glam::vec3(
                if k & 1 == 0 { lo.x } else { hi.x },
                if k & 2 == 0 { lo.y } else { hi.y },
                if k & 4 == 0 { lo.z } else { hi.z },
            ));
            a = a.min(c);
            b = b.max(c);
        }
        (a, b)
    };
    let gap = |p: litor_model::PartInstanceId, q: litor_model::PartInstanceId| {
        let ((a0, a1), (b0, b1)) = (world_box(p), world_box(q));
        (0..3).map(|k| (a0[k] - b1[k]).max(b0[k] - a1[k])).fold(f32::NEG_INFINITY, f32::max)
    };
    let mut open = 0;
    for inst in model.iter() {
        let Some(j) = catalog.joint(inst.part) else { continue };
        if !matches!(j.port, Port::Ball | Port::Socket) {
            continue;
        }
        if rig.joints.iter().any(|jt| jt.parts.0 == inst.id || jt.parts.1 == inst.id) {
            continue;
        }
        open += 1;
        let mut near: Vec<(f32, String)> = model
            .iter()
            .filter(|o| {
                catalog.joint(o.part).is_some_and(|k| j.port.mates_with().contains(&k.port))
            })
            .map(|o| (gap(inst.id, o.id), format!("{} #{}", catalog.designation(o.part), o.id.0)))
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        println!(
            "{:<8} #{:<5} {:<7} {}",
            catalog.designation(inst.part),
            inst.id.0,
            j.port.label(),
            near.iter()
                .take(2)
                .map(|(d, n)| format!("gap {d:6.2} to {n}"))
                .collect::<Vec<_>>()
                .join("   ")
        );
    }
    println!("{open} ball-family parts in no joint");
}
