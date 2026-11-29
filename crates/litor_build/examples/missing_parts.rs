//! Where the parts the catalog does not have would have gone, and what is
//! already there.
use litor_build::rig::PartShapes;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let path = litor_build::demo::sample_path().expect("the sample ships with the repo");
    let imported = litor_io::read(&path).expect("reads");
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    println!("{}", sample.status);

    // The same lift the importer applied, worked out from a part that did load.
    let known = imported
        .parts
        .iter()
        .find(|p| catalog.find_redirecting(&p.designation).is_some())
        .expect("something loaded");
    let placed = litor_io::ldr::to_litor(known.transform, [0.0; 3]);
    let first = model.iter().next().unwrap();
    let lift = glam::Vec3::from(first.transform().cols[3]) - glam::Vec3::from(placed.cols[3]);
    println!("lift {lift:?}");

    let centre = |id: litor_model::PartInstanceId| {
        let i = model.get(id).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        m.transform_point3((lo + hi) * 0.5)
    };
    for p in imported.parts.iter().filter(|p| catalog.find_redirecting(&p.designation).is_none()) {
        let t = litor_io::ldr::to_litor(p.transform, [0.0; 3]);
        let at = glam::Vec3::from(t.cols[3]) + lift;
        let sub = imported.submodels.get(p.submodel).map(|s| s.name.as_str()).unwrap_or("?");
        println!("\n{} colour {} in '{sub}' at {:6.0} {:6.0} {:6.0}", p.designation, p.color, at.x, at.y, at.z);
        let mut near: Vec<(f32, String)> = model
            .iter()
            .map(|i| {
                (
                    centre(i.id).distance(at),
                    format!(
                        "{:<10} {:<48} #{:<5} piece '{}'",
                        catalog.designation(i.part),
                        catalog.description(i.part),
                        i.id.0,
                        rig.segment_of(i.id).and_then(|s| rig.segment(s)).map(|s| format!("{}({})", s.name, s.parts.len())).unwrap_or_default()
                    ),
                )
            })
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        for (d, s) in near.iter().take(5) {
            println!("   {d:5.1}  {s}");
        }
    }
}
