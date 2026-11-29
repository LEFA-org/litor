//! Every ball joint's pivot, stalk axis, and the two swing axes a pose is
//! built on — for checking that "tilt" means the same thing on every joint
//! and that the pivot is on the ball rather than in the middle of a box.
use litor_build::rig::PartShapes;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let centre = |id: litor_model::PartInstanceId| {
        let i = model.get(id).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        m.transform_point3((lo + hi) * 0.5)
    };
    let name = |id: litor_model::PartInstanceId| {
        model.get(id).map(|i| format!("{} #{}", catalog.designation(i.part), id.0)).unwrap_or_default()
    };
    for j in &rig.joints {
        if !j.is_ball() {
            continue;
        }
        let axis = j.axis.normalize_or(glam::Vec3::Y);
        let (across, up) = j.swing_axes();
        println!(
            "{:<22} {:<22}\n   pivot {:7.1}{:7.1}{:7.1}   to parts {:5.1} / {:5.1}\n   axis  {:6.2}{:6.2}{:6.2}   across {:6.2}{:6.2}{:6.2}   up {:6.2}{:6.2}{:6.2}",
            name(j.parts.0),
            name(j.parts.1),
            j.pivot.x, j.pivot.y, j.pivot.z,
            j.pivot.distance(centre(j.parts.0)),
            j.pivot.distance(centre(j.parts.1)),
            axis.x, axis.y, axis.z,
            across.x, across.y, across.z,
            up.x, up.y, up.z,
        );
    }
}
