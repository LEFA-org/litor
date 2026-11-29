//! What welding the shoulder's clip joint does to the rig.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let before = w.rig(&catalog);
    let seg = |r: &litor_build::rig::Rig, id: litor_model::PartInstanceId| {
        r.segment_of(id).and_then(|s| r.segment(s)).map(|s| format!("'{}'({})", s.name, s.parts.len())).unwrap_or_default()
    };
    println!("before: {} pieces — the claw #75 is in {}, the green armour #1052 in {}",
        before.segments.len(), seg(&before, litor_model::PartInstanceId(75)), seg(&before, litor_model::PartInstanceId(1052)));

    let mut edits = litor_build::rig::RigEdits::default();
    for clip in [74u64, 78, 82] {
        edits.weld(litor_model::PartInstanceId(clip), litor_model::PartInstanceId(25));
    }
    let after = w.rig_edited(&catalog, None, &edits);
    println!("after : {} pieces — the claw #75 is in {}, the green armour #1052 in {}",
        after.segments.len(), seg(&after, litor_model::PartInstanceId(75)), seg(&after, litor_model::PartInstanceId(1052)));
    println!("the arm still turns: {}", after.joints.iter().filter(|j| j.port.is_ball()).count());
}
