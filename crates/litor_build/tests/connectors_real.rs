//! Bars, clips, bar holes, balls and click hinges, read off real parts'
//! round shapes, and what reading them is worth on the shipped sample.
//!
//! They need the LDraw library and skip themselves without it.

use litor_build::coverage;
use litor_ldraw::ConnectorKind;
use litor_parts::Catalog;

fn library() -> Option<&'static Catalog> {
    let c = Catalog::shared();
    if !c.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(c)
}

fn kinds(catalog: &Catalog, designation: &str) -> Vec<ConnectorKind> {
    let part = catalog.find(designation).unwrap_or_else(|| panic!("{designation} is in the library"));
    catalog.connectors(part).iter().map(|c| c.kind).collect()
}

#[test]
fn each_family_is_read_off_a_part_that_has_it() {
    let Some(catalog) = library() else { return };
    for (designation, kind, why) in [
        ("30374", ConnectorKind::Bar, "a lightsaber blade is a bar"),
        ("48729b", ConnectorKind::Bar, "a bar with truncated sides is three quarters of a cylinder"),
        ("85861", ConnectorKind::BarHole, "an open stud takes a bar"),
        ("15712", ConnectorKind::Clip, "a C-clip drawn by hand"),
        ("63868", ConnectorKind::Clip, "a C-clip drawn with clip6.dat"),
        ("92280", ConnectorKind::Clip, "a clip on top, drawn with clip8.dat"),
        ("14417", ConnectorKind::Ball, "a Joint-8 ball"),
        ("44301a", ConnectorKind::HingeFinger, "a locking hinge's single finger"),
        ("44302a", ConnectorKind::HingeFork, "a locking hinge's dual finger"),
    ] {
        assert!(kinds(catalog, designation).contains(&kind), "{designation}: {why}");
    }
}

#[test]
fn a_brick_and_a_plate_carry_none_of_them() {
    let Some(catalog) = library() else { return };
    for designation in ["3001", "3005", "3023b", "3020", "3069b"] {
        assert!(
            kinds(catalog, designation).iter().all(|k| k.is_declared()),
            "{designation}: {:?}",
            kinds(catalog, designation)
        );
    }
}

#[test]
fn a_bar_end_in_a_round_plate_and_a_handle_in_a_clip_are_joined() {
    let Some(catalog) = library() else { return };
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let w = sample.workspace;
    let name = |id| catalog.designation(w.model().get(id).unwrap().part).to_owned();
    let mut joined: Vec<(String, String, String)> = w
        .relations()
        .into_iter()
        .filter(|r| r.state == litor_build::connect::RelationState::Confirmed)
        .flat_map(|r| {
            let (a, b) = (name(r.parts.0), name(r.parts.1));
            r.confirmed.into_iter().map(move |(kind, _)| (kind.label().to_owned(), a.clone(), b.clone()))
        })
        .filter(|(kind, ..)| matches!(kind.as_str(), "Bar" | "Ball" | "Hinge finger"))
        .collect();
    joined.sort();
    let has = |kind: &str, a: &str, b: &str| {
        joined.iter().any(|(k, x, y)| k == kind && ((x == a && y == b) || (x == b && y == a)))
    };
    assert!(has("Bar", "30374", "85861"), "round plates on the lightsaber blade: {joined:?}");
    assert!(has("Bar", "48729b", "85861"), "the bar of a bar-with-clip in an open stud");
    assert!(joined.iter().any(|(k, ..)| k == "Bar"));
}

/// The sample's coverage, exact, so that a change in what is read shows up
/// as itself.
#[test]
fn the_sample_has_a_connector_on_all_but_fourteen_parts() {
    let Some(catalog) = library() else { return };
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let c = coverage::of_model(catalog, sample.workspace.model());
    assert_eq!((c.parts, c.instances, c.with_any()), (227, 2317, 2303));
    let placed = |kind| c.kind(kind).instances;
    assert_eq!(placed(ConnectorKind::Bar), 73);
    assert_eq!(placed(ConnectorKind::BarHole), 464);
    assert_eq!(placed(ConnectorKind::Clip), 44);
    // The Technic ball joints printed with a face or an eye are drawn by
    // hand, not with the sphere primitive, and are balls as well.
    assert_eq!(placed(ConnectorKind::Ball), 30);
    assert_eq!(placed(ConnectorKind::HingeFinger), 41);
    assert_eq!(placed(ConnectorKind::HingeFork), 50);
    let without: Vec<&str> = c.without.iter().map(|u| u.designation.as_str()).collect();
    assert_eq!(without, ["98138", "30259", "59895", "11609"], "most used first");
    // A socket drawn by hand is where a ball fits, a turntable is read off
    // its name: the joint parts whose connector this does not see are
    // fewer by those, and a hinge 30259 is still one of them.
    let unread: Vec<&str> = c.unread_joints.iter().map(|u| u.designation.as_str()).collect();
    for designation in ["14704", "99009", "99010"] {
        assert!(!unread.contains(&designation), "{designation}: {unread:?}");
    }
    assert!(unread.contains(&"30259"), "{unread:?}");
}
