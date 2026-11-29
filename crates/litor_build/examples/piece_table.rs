//! Every piece of the rig: size, where it sits, what carries it.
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
    let mut rows: Vec<(usize, String)> = Vec::new();
    for s in &rig.segments {
        let mut c = glam::Vec3::ZERO;
        for p in &s.parts {
            c += centre(*p);
        }
        c /= s.parts.len() as f32;
        let up = rig.joints.iter().find(|j| j.child == s.id);
        let parent = up
            .and_then(|j| rig.segment(j.parent))
            .map(|p| format!("{}({})", p.name, p.parts.len()))
            .unwrap_or_else(|| "ROOT".into());
        rows.push((
            s.parts.len(),
            format!(
                "piece#{:<3} {:>4} parts  at {:5.0} {:5.0} {:5.0}   {:<34} <- {:<10} from {}",
                s.id.0,
                s.parts.len(),
                c.x, c.y, c.z,
                s.name,
                up.map(|j| j.port.label()).unwrap_or(""),
                parent
            ),
        ));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (_, r) in rows {
        println!("{r}");
    }
}
