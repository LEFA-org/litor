//! Why do complementary joint parts not pair up? Report, for every classified
//! joint part in the sample, the nearest part it could mate with and the gap
//! between their boxes.
use litor_build::rig::PartShapes;
use litor_model::PartInstanceId;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();

    struct P {
        id: PartInstanceId,
        designation: String,
        port: litor_parts::joints::Port,
        min: glam::Vec3,
        max: glam::Vec3,
        degenerate: bool,
    }
    let mut ps: Vec<P> = Vec::new();
    for inst in model.iter() {
        let Some(j) = catalog.joint(inst.part) else { continue };
        let (lo, hi) = catalog.mesh_box(inst.part);
        let m = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
        let (lo, hi) = (lo.min(hi), lo.max(hi));
        let mut min = glam::Vec3::splat(f32::INFINITY);
        let mut max = glam::Vec3::splat(f32::NEG_INFINITY);
        for k in 0..8 {
            let c = glam::vec3(
                if k & 1 == 0 { lo.x } else { hi.x },
                if k & 2 == 0 { lo.y } else { hi.y },
                if k & 4 == 0 { lo.z } else { hi.z },
            );
            let c = m.transform_point3(c);
            min = min.min(c);
            max = max.max(c);
        }
        ps.push(P {
            id: inst.id,
            designation: catalog.designation(inst.part).to_owned(),
            port: j.port,
            min,
            max,
            degenerate: (hi - lo).min_element() <= 0.001,
        });
    }
    println!("classified joint instances: {}", ps.len());
    let deg = ps.iter().filter(|p| p.degenerate).count();
    println!("with a degenerate (zero-thickness) mesh box: {deg}");

    let mut paired = 0usize;
    let mut misses: Vec<(f32, String, String, String)> = Vec::new();
    for (i, a) in ps.iter().enumerate() {
        let mut best: Option<(f32, &P)> = None;
        for (k, b) in ps.iter().enumerate() {
            if i == k || !a.port.mates_with().contains(&b.port) {
                continue;
            }
            // Gap between the two world boxes: 0 when they intersect.
            let gap = (0..3)
                .map(|d| (a.min[d] - b.max[d]).max(b.min[d] - a.max[d]).max(0.0))
                .fold(0.0f32, f32::max);
            if best.is_none_or(|(g, _)| gap < g) {
                best = Some((gap, b));
            }
        }
        match best {
            Some((gap, b)) if gap <= 0.0 => {
                paired += 1;
                let _ = b;
            }
            Some((gap, b)) => misses.push((
                gap,
                format!("{} {:?} #{:?}", a.designation, a.port, a.id),
                format!("{} {:?}", b.designation, b.port),
                format!("{gap:.1} LDU apart"),
            )),
            None => misses.push((
                f32::INFINITY,
                format!("{} {:?} #{:?}", a.designation, a.port, a.id),
                "nothing complementary in the whole model".into(),
                String::new(),
            )),
        }
    }
    println!("boxes already touching a mate: {paired}");
    println!("not touching any mate: {}", misses.len());
    misses.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (_, a, b, g) in &misses {
        println!("  {a:<46} nearest {b:<58} {g}");
    }
}
