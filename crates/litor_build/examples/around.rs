//! Everything whose box comes within a few LDU of one part's box, nearest
//! first — for looking at what a joint the rig refused actually sits in.
use litor_build::rig::PartShapes;

fn main() {
    let want: u64 = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(217);
    let reach: f32 = std::env::args().nth(2).and_then(|v| v.parse().ok()).unwrap_or(4.0);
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
    let me = model
        .iter()
        .find(|i| i.id.0 == want)
        .unwrap_or_else(|| panic!("no part #{want}"));
    let (a0, a1) = world_box(me.id);
    println!(
        "#{want} {} {}  piece {:?}  submodel {:?}",
        catalog.designation(me.part),
        catalog.description(me.part),
        rig.segment_of(me.id).map(|s| s.0),
        me.submodel.0
    );
    let mut rows: Vec<(f32, String)> = model
        .iter()
        .filter(|o| o.id != me.id)
        .filter_map(|o| {
            let (b0, b1) = world_box(o.id);
            let gap =
                (0..3).map(|k| (a0[k] - b1[k]).max(b0[k] - a1[k])).fold(f32::NEG_INFINITY, f32::max);
            (gap <= reach).then(|| {
                (
                    gap,
                    format!(
                        "{:<8} #{:<5} piece {:<4} sub {:<3} {:<10} {}",
                        catalog.designation(o.part),
                        o.id.0,
                        rig.segment_of(o.id).map_or(-1, |s| s.0 as i32),
                        o.submodel.0,
                        catalog.joint(o.part).map_or("-".into(), |j| j.port.label().to_owned()),
                        catalog.description(o.part)
                    ),
                )
            })
        })
        .collect();
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (gap, row) in rows {
        println!("  gap {gap:7.2}  {row}");
    }
}
