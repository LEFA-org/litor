//! What a piece is made of, listed by assembly and by where the parts sit.
use litor_build::rig::PartShapes;

fn main() {
    let want: u32 = std::env::args().nth(1).and_then(|a| a.parse().ok()).unwrap_or(1);
    let only_sub: Option<u32> = std::env::args().nth(2).and_then(|a| a.parse().ok());
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let seg = rig.segments.iter().find(|s| s.id.0 == want).expect("no such piece");
    let centre = |id: litor_model::PartInstanceId| {
        let i = model.get(id).unwrap();
        let (lo, hi) = catalog.mesh_box(i.part);
        let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
        m.transform_point3((lo + hi) * 0.5)
    };
    println!("piece#{} '{}' — {} parts", seg.id.0, seg.name, seg.parts.len());
    let mut rows: Vec<(i32, String)> = Vec::new();
    for p in &seg.parts {
        let i = model.get(*p).unwrap();
        if only_sub.is_some_and(|s| i.submodel.0 != s) {
            continue;
        }
        let c = centre(*p);
        rows.push((
            c.y as i32,
            format!(
                "  y {:5.0}  at {:5.0} {:5.0} {:5.0}  {:<10} {:<50} #{:<5} colour {:<4} [{}]",
                c.y, c.x, c.y, c.z,
                catalog.designation(i.part),
                catalog.description(i.part),
                p.0,
                i.color,
                model.submodel(i.submodel).map(|s| s.name.clone()).unwrap_or_default()
            ),
        ));
    }
    rows.sort();
    for (_, r) in &rows {
        println!("{r}");
    }
    println!("{} shown", rows.len());
}
