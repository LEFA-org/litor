//! Of the sample's parts held by contact alone, which BUILD's snapping would
//! seat where they are: each is taken out of the connector index and offered
//! back to it, turned as it is, with the cursor on its own connectors. A part
//! seated within reach of where it sits is one the snapper would have joined.
//! `cargo probe contact_seat`.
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
    let a = w.analyze_posed_with(catalog, &view, &joined);
    let mut seated = 0;
    for id in &a.held_by_contact {
        let inst = model.get(*id).unwrap();
        let t = inst.transform();
        // Its connectors turned as it is, not moved: the engine then only
        // has to find the move, in the one orientation it is in.
        let local: Vec<litor_snap::LocalSocket> = <litor_parts::Catalog as litor_build::connect::PartConnectors>::connectors(catalog, inst.part)
            .into_iter()
            .map(|s| litor_snap::LocalSocket { kind: s.kind, pos: t.transform_vector(s.pos), axis: t.transform_vector(s.axis).normalize_or(glam::Vec3::Y), depth: s.depth, middle: s.middle })
            .collect();
        let at = t.transform_point(glam::Vec3::ZERO);
        let mut index = litor_build::connect::index_of(model, catalog);
        index.remove_owner(*id);
        let params = litor_snap::Params { allow: litor_snap::Allowed::Only(litor_model::Orientation::IDENTITY), ..Default::default() };
        let cursor = if local.is_empty() { at } else { local.iter().map(|s| s.pos).sum::<glam::Vec3>() / local.len() as f32 + at };
        let best = litor_snap::candidates(&local, &index, cursor, params)
            .into_iter()
            .find(|s| s.translation.distance(at) <= litor_build::connect::SEAT_REACH);
        let what = format!("#{} {} {}", id.0, catalog.designation(inst.part), catalog.description(inst.part));
        match best {
            Some(s) => {
                seated += 1;
                println!("seats  {what}: {} joint(s), {}, moved {:.2} LDU", s.joints, s.freedom.label(), s.translation.distance(at));
            }
            None => println!("no     {what}: {} connector(s)", local.len()),
        }
    }
    println!("{seated} of {} held by contact would be seated", a.held_by_contact.len());
    println!("{} parts offered a seating move", w.seatings().len());
}
