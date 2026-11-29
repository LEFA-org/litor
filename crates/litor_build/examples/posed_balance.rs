//! What a pose does to the balance panel — the numbers the viewport used to
//! disagree with.
use litor_build::posed;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let rig = w.rig(&catalog);
    let joint = rig
        .joints
        .iter()
        .max_by_key(|j| rig.moved_by(j.id).len())
        .copied()
        .expect("the sample turns");

    let show = |label: &str, a: &litor_build::Analysis| {
        println!(
            "{label:<14} connections {:>5}  groups {:>3}  floating {:>4}  ground {:>4}  \
             area {:>9.0} mm2",
            a.connections.len(),
            a.groups.len(),
            a.floating.len(),
            a.ground_contacts,
            a.support_area_mm2
        );
        println!(
            "{label:<14} CoM {:7.1}{:7.1}{:7.1}   balance {:<13} margin {:+7.1} mm   \
             hull {:>2}   posed {:>4}   unexamined {:>4}",
            a.centre_of_mass[0],
            a.centre_of_mass[1],
            a.centre_of_mass[2],
            a.balance.label(),
            a.balance_margin_mm,
            a.support_polygon.len(),
            a.posed_parts,
            a.free_parts
        );
    };

    // What the rig measured — the clips, bars, balls and sockets the
    // connector index cannot see.
    let joined: Vec<litor_build::analyze::Joined> = rig
        .links
        .iter()
        .filter(|l| {
            matches!(
                l.verdict,
                litor_build::rig::LinkVerdict::Rigid
                    | litor_build::rig::LinkVerdict::Joint
                    | litor_build::rig::LinkVerdict::Locked
            )
        })
        .map(|l| (l.parts.0, l.parts.1, litor_snap::Freedom::Fixed))
        .collect();

    let still = posed::View::of(&catalog, w.model(), &Default::default(), None);
    show("connectors only", &w.analyze_posed(&catalog, &still));
    show("plus the rig", &w.analyze_posed_with(&catalog, &still, &joined));

    for degrees in [20.0f32, 45.0, -45.0] {
        let mut pose = litor_build::rig::Pose::default();
        pose.set(&joint, [degrees.to_radians(), 0.0, 0.0]);
        let moved = litor_build::rig::pose_transforms(w.model(), &rig, &pose);
        let view = posed::View::of(&catalog, w.model(), &moved, None);
        show(&format!("tilt {degrees:>5.0}°"), &w.analyze_posed(&catalog, &view));
    }

    println!(
        "\njoint {:?} {} moves {} parts",
        joint.id,
        joint.port.label(),
        rig.moved_by(joint.id).len()
    );
}
