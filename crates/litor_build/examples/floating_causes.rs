//! The sample's unsupported parts as ANALYZE shows them (connectors plus the
//! rig's links), each with the parts its box touches and the connectors and
//! links between them — the numbers a missing kind of join is hunted with.
//! Also the balance and where its support comes from.
use litor_build::rig::LinkVerdict;

fn main() {
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(catalog);
    let joined: Vec<litor_build::analyze::Joined> = rig
        .links
        .iter()
        .filter(|l| matches!(l.verdict, LinkVerdict::Rigid | LinkVerdict::Joint | LinkVerdict::Locked))
        .map(|l| (l.parts.0, l.parts.1, litor_snap::Freedom::Fixed))
        .collect();
    let view = litor_build::posed::View::of(catalog, model, &Default::default(), None);
    let started = std::time::Instant::now();
    let a = w.analyze_posed_with(catalog, &view, &joined);
    println!("analysis in {:?}", started.elapsed());
    let again = std::time::Instant::now();
    let _ = w.analyze_posed_with(catalog, &view, &joined);
    println!("asked again, nothing moved: {:?}", again.elapsed());
    println!(
        "{} held by contact, {} floating, {} groups, ground {} parts, area {:.0} mm2, CoM {:.1?}, balance {} {:+.2} mm, lean {:.2} deg, support {:?}",
        a.held_by_contact.len(),
        a.floating.len(),
        a.groups.len(),
        a.ground_contacts,
        a.support_area_mm2,
        a.centre_of_mass,
        a.balance.label(),
        a.balance_margin_mm,
        a.lean_deg,
        a.support_polygon
    );
    let desc = |id: litor_model::PartInstanceId| {
        model.get(id).map(|i| format!("#{} {} {}", id.0, catalog.designation(i.part), catalog.description(i.part))).unwrap_or_default()
    };
    let relations = w.relations();
    for id in &a.floating {
        let i = model.get(*id).unwrap();
        let sub = model.submodel(i.submodel).map(|s| s.name.clone()).unwrap_or_default();
        let kinds: Vec<_> = catalog.connectors(i.part).iter().map(|c| c.kind.label()).collect();
        println!("{} [{sub}] connectors {:?}", desc(*id), kinds);
        for o in w.occupancy().blockers(i, catalog.size(i.part).extent()) {
            let rel = relations.iter().find(|r| r.parts == litor_build::rig::pair(*id, o)).map(|r| r.explain()).unwrap_or_default();
            let link = rig
                .links
                .iter()
                .find(|l| litor_build::rig::pair(l.parts.0, l.parts.1) == litor_build::rig::pair(*id, o))
                .map(|l| format!("{} {}", l.kind.label(), l.verdict.label()))
                .unwrap_or_default();
            println!("     overlaps {}  [{rel}] [{link}]", desc(o));
        }
    }
    for inst in model.iter() {
        let e = catalog.size(inst.part).extent();
        if inst.bounds(e).0.y <= std::env::var("LOW").ok().and_then(|v| v.parse().ok()).unwrap_or(0) {
            println!("on the plate: {} box {:?}", desc(inst.id), inst.bounds(e));
        }
    }
    // Lowest geometry, by the mesh rather than the box.
    let mut low: Vec<(f32, String, glam::Vec3, glam::Vec3)> = model
        .iter()
        .map(|inst| {
            let m = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
            let mesh = catalog.mesh(inst.part);
            let pts: Vec<glam::Vec3> = mesh.vertices.iter().map(|v| m.transform_point3(glam::Vec3::from(v.position))).collect();
            let y = pts.iter().map(|p| p.y).fold(f32::INFINITY, f32::min);
            let bottom: Vec<_> = pts.iter().filter(|p| p.y < y + 0.5).collect();
            let lo = bottom.iter().fold(glam::Vec3::splat(f32::INFINITY), |a, p| a.min(**p));
            let hi = bottom.iter().fold(glam::Vec3::splat(f32::NEG_INFINITY), |a, p| a.max(**p));
            (y, desc(inst.id), lo, hi)
        })
        .collect();
    low.sort_by(|a, b| a.0.total_cmp(&b.0));
    for (y, d, lo, hi) in low.iter().take(24) {
        println!("mesh low {y:7.2}  {d}  bottom x {:.1}..{:.1} z {:.1}..{:.1}", lo.x, hi.x, lo.z, hi.z);
    }
}
