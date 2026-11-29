//! For every ball-socket brick in the model: where its cup is, and how far
//! the nearest ball joint's centre is from it.
use litor_build::rig::PartShapes;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    // Where the ball actually sits, in the socket brick's own frame —
    // measured from each pairing rather than guessed.
    let centre = |id: litor_model::PartInstanceId| {
        let i = model.get(id).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        m.transform_point3((lo + hi) * 0.5)
    };
    for inst in model.iter().filter(|i| catalog.designation(i.part) == "bl_7510") {
        let inv = glam::Mat4::from_cols_array(&inst.transform().to_mat4()).inverse();
        let mut near: Vec<(f32, glam::Vec3, String)> = model
            .iter()
            .filter(|o| catalog.joint(o.part).is_some_and(|j| j.port == litor_parts::joints::Port::Ball))
            .map(|o| {
                let c = centre(o.id);
                (
                    c.distance(centre(inst.id)),
                    inv.transform_point3(c),
                    format!("{} #{}", catalog.description(o.part), o.id.0),
                )
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let joined = rig.joints.iter().any(|j| j.parts.0 == inst.id || j.parts.1 == inst.id);
        let (d, local, name) = &near[0];
        println!(
            "bl_7510 #{:<5} joint: {}   nearest ball {:5.1} LDU away, at {:6.1} {:6.1} {:6.1} in the brick's own frame   {}",
            inst.id.0,
            if joined { "yes" } else { "NO " },
            d, local.x, local.y, local.z, name
        );
    }
}
