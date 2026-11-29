//! For two parts of the sample: where their faces run into each other, and
//! the connectors of each near the other. `cargo probe pair_meet 185 187 [more pairs]`.
fn main() {
    let ids: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let w = sample.workspace;
    let mut model = w.model().clone();
    // `SHIFT="id dx dy dz"` moves one part first: what the pair would be
    // with it where it seems to belong.
    if let Ok(shift) = std::env::var("SHIFT") {
        let v: Vec<f32> = shift.split_whitespace().filter_map(|x| x.parse().ok()).collect();
        let inst = model.get_mut(litor_model::PartInstanceId(v[0] as u64)).unwrap();
        let moved = inst.transform().translated(glam::Vec3::new(v[1], v[2], v[3]));
        inst.placement = litor_model::Placement::from_transform(moved);
    }
    let model = &model;
    for ids in ids.chunks_exact(2) {
    let (a, b) = (model.get(litor_model::PartInstanceId(ids[0])).unwrap(), model.get(litor_model::PartInstanceId(ids[1])).unwrap());
    for i in [a, b] {
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        println!("#{} {} {}  at {:.2?}", i.id.0, catalog.designation(i.part), catalog.description(i.part), m.w_axis.truncate());
        for c in catalog.connectors(i.part).iter() {
            println!("     {:<9} {:.2?} axis {:.2?}", c.kind.label(), m.transform_point3(c.position), m.transform_vector3(c.axis).normalize());
        }
    }
    let ma = glam::Mat4::from_cols_array(&a.transform().to_mat4());
    let mb = glam::Mat4::from_cols_array(&b.transform().to_mat4());
    let rel = ma.inverse() * mb;
    println!("b in a's frame: x {:.3?} y {:.3?} z {:.3?} at {:.2?}", rel.x_axis.truncate(), rel.y_axis.truncate(), rel.z_axis.truncate(), rel.w_axis.truncate());
    let found = litor_build::inspect::meetings(catalog, a, b, litor_build::surface::Tolerance { press: 0.5, ..litor_build::surface::Tolerance::PARTS }, 4000);
    let flush = found.iter().filter(|m| m.flush).count();
    let deepest = found.iter().map(|m| m.depth).fold(0.0f32, f32::max);
    println!("{} meetings ({} flush), deepest {:.2}", found.len(), flush, deepest);
    let mut sorted = found.clone();
    sorted.sort_by(|x, y| (y.flush, y.depth).partial_cmp(&(x.flush, x.depth)).unwrap());
    for m in sorted.iter().take(12) {
        let local = |i: &litor_model::PartInstance, p: glam::Vec3| glam::Mat4::from_cols_array(&i.transform().to_mat4()).inverse().transform_point3(p);
        let turn = |i: &litor_model::PartInstance, n: glam::Vec3| glam::Mat4::from_cols_array(&i.transform().to_mat4()).inverse().transform_vector3(n);
        println!(
            "   {} depth {:.2} at {:.1?}  in a {:.1?} n {:.2?}  in b {:.1?} n {:.2?}",
            if m.flush { "flush" } else { "cross" },
            m.depth,
            m.at,
            local(a, m.at),
            turn(a, m.normals.0),
            local(b, m.at),
            turn(b, m.normals.1)
        );
    }
    println!();
    }
}
