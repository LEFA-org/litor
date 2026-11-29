//! Black parts whose neighbours are mostly orange — the corner of the model
//! the screenshot is of.
use litor_build::rig::PartShapes;

fn main() {
    let (want, near) = (0u16, 25u16);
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
    for i in model.iter().filter(|i| i.color == want) {
        let c = centre(i.id);
        let orange = model
            .iter()
            .filter(|o| o.color == near && centre(o.id).distance(c) < 60.0)
            .count();
        if orange < 4 {
            continue;
        }
        let seg = rig.segment_of(i.id).and_then(|s| rig.segment(s));
        rows.push((
            orange,
            format!(
                "{orange:>3} orange near  {:<10} {:<56} #{:<5} at {:6.0} {:6.0} {:6.0}  piece '{}'({})",
                catalog.designation(i.part),
                catalog.description(i.part),
                i.id.0,
                c.x, c.y, c.z,
                seg.map(|s| s.name.clone()).unwrap_or_default(),
                seg.map_or(0, |s| s.parts.len())
            ),
        ));
    }
    rows.sort_by_key(|r| std::cmp::Reverse(r.0));
    for (_, r) in rows.iter().take(25) {
        println!("  {r}");
    }
    println!("{} black parts with orange around them", rows.len());
}
