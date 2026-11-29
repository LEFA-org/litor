//! Does the missing part change the rig? Put a 1 x 1 brick where each part
//! the catalog lacks would have gone, rig it again, and compare.

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let path = litor_build::demo::sample_path().expect("the sample ships with the repo");
    let imported = litor_io::read(&path).expect("reads");
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let mut w = sample.workspace;
    let before = w.rig(&catalog);

    let stand_in = catalog.find("3005").expect("Brick 1 x 1");
    let lift = {
        let known = imported.parts.iter().find(|p| catalog.find_redirecting(&p.designation).is_some()).unwrap();
        let placed = litor_io::ldr::to_litor(known.transform, [0.0; 3]);
        let first = w.model().iter().next().unwrap();
        glam::Vec3::from(first.transform().cols[3]) - glam::Vec3::from(placed.cols[3])
    };

    let mut model = w.model().clone();
    let mut added = Vec::new();
    for p in imported.parts.iter().filter(|p| catalog.find_redirecting(&p.designation).is_none()) {
        let mut t = litor_io::ldr::to_litor(p.transform, catalog.origin_offset(stand_in));
        t.cols[3][0] += lift.x;
        t.cols[3][1] += lift.y;
        t.cols[3][2] += lift.z;
        let id = model.allocate_id();
        model.insert(litor_model::PartInstance {
            id,
            part: stand_in,
            color: p.color,
            placement: litor_model::Placement::Free(t),
            step: model.first_step(),
            submodel: litor_model::SubmodelId(p.submodel as u32),
            hidden: false,
            slot: None,
        });
        added.push(id);
    }
    w.load_model(&catalog, model);
    let after = w.rig(&catalog);

    println!("before: {} pieces, {} joints, {} inferred attachments", before.segments.len(), before.joints.len(), before.check.inferred);
    println!("after : {} pieces, {} joints, {} inferred attachments", after.segments.len(), after.joints.len(), after.check.inferred);
    let model = w.model();
    for id in &added {
        let seg = after.segment_of(*id).and_then(|s| after.segment(s));
        let sub = model.get(*id).and_then(|i| model.submodel(i.submodel)).map(|s| s.name.clone()).unwrap_or_default();
        println!("\nstand-in in '{sub}' joined piece '{}'({})", seg.map(|s| s.name.clone()).unwrap_or_default(), seg.map_or(0, |s| s.parts.len()));
        for l in after.links_of(*id) {
            let other = if l.parts.0 == *id { l.parts.1 } else { l.parts.0 };
            let o = model.get(other).unwrap();
            println!("    {:<24} {:<30} {} #{} [{}]", l.kind.label(), l.verdict.label(), catalog.description(o.part), other.0,
                model.submodel(o.submodel).map(|s| s.name.clone()).unwrap_or_default());
        }
    }
}
