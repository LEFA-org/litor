//! Parts whose boxes meet a given part's box, with the gap and their assembly.
use litor_build::rig::PartShapes;
fn main() {
    let ids: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let sub = |id: litor_model::PartInstanceId| model.get(id).and_then(|i| model.submodel(i.submodel)).map(|s| s.name.clone()).unwrap_or_default();
    let bx = |p: litor_model::PartInstanceId| {
        let i = model.get(p).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        let (mut x, mut y) = (glam::Vec3::splat(f32::INFINITY), glam::Vec3::splat(f32::NEG_INFINITY));
        for k in 0..8 { let c = m.transform_point3(glam::vec3(if k&1==0{lo.x}else{hi.x}, if k&2==0{lo.y}else{hi.y}, if k&4==0{lo.z}else{hi.z})); x = x.min(c); y = y.max(c); }
        (x, y)
    };
    for id in ids {
        let id = litor_model::PartInstanceId(id);
        let (a0, a1) = bx(id);
        println!("{} [{}]  box {:.1?}..{:.1?}", desc(id), sub(id), a0, a1);
        for inst in model.iter() {
            if inst.id == id { continue; }
            let (b0, b1) = bx(inst.id);
            let gap = (0..3).map(|k| (a0[k] - b1[k]).max(b0[k] - a1[k])).fold(f32::NEG_INFINITY, f32::max);
            if gap > 1.0 { continue; }
            println!("   gap {gap:5.1}  {:<56} [{}]", desc(inst.id), sub(inst.id));
        }
    }
}
