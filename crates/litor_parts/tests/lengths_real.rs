//! Part lengths against the real library: the parts a manual labels, the
//! ones it must not, and the whole library swept for names whose geometry
//! does not bear them out. Skips itself without a library.
//!
//! `cargo t1 litor_parts -- --nocapture lengths` prints the sweep, and with
//! `LITOR_PRINT_LENGTHS=1` every part labelled and its extent.

use std::collections::HashMap;

use litor_parts::Catalog;
use litor_parts::length::{self, Family};

fn library() -> Option<&'static Catalog> {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(catalog)
}

fn length_of(catalog: &Catalog, designation: &str) -> Option<String> {
    let id = catalog.find(designation).unwrap_or_else(|| panic!("{designation} is in the library"));
    catalog.part_length(id).map(|l| l.label())
}

#[test]
fn known_parts_have_the_lengths_a_manual_prints() {
    let Some(catalog) = library() else { return };
    for (part, want) in [
        ("3705", Some("4")),
        ("3706", Some("6")),
        ("32073", Some("5")),
        ("3708", Some("12")),
        ("87083", Some("4")),
        ("6587", Some("3")),
        ("15462", Some("5")),
        ("32209", Some("5.5")),
        ("32524", Some("7")),
        ("41239", Some("13")),
        ("32278", Some("15")),
        ("43857", Some("2")),
        ("32449", Some("4")),
        ("6632", Some("3")),
        ("87994", Some("3")),
        ("30374", Some("4")),
        ("3001", None),
        ("3004", None),
        ("32526", None),
        ("60484", None),
        ("32140", None),
        ("6558", None),
        ("2780", None),
        ("3749", None),
        ("32034", None),
    ] {
        assert_eq!(length_of(catalog, part).as_deref(), want, "{part} {}", catalog.description(catalog.find(part).unwrap()));
    }
}

#[test]
fn hoses_and_tubes_sold_by_length_are_labelled_bent_or_straight() {
    let Some(catalog) = library() else { return };
    for (part, want) in [("73590a", "8.5"), ("32580", "7"), ("32199", "11"), ("21761-f1", "3"), ("26439-f2", "48")] {
        if catalog.find(part).is_none() {
            continue;
        }
        assert_eq!(length_of(catalog, part).as_deref(), Some(want), "{part}");
    }
}

#[test]
fn the_whole_library_names_no_length_its_geometry_denies() {
    let Some(catalog) = library() else { return };
    let mut named = 0;
    let mut by_family: HashMap<Family, usize> = HashMap::new();
    let mut denied = Vec::new();
    for (id, designation, description) in catalog.browse() {
        let Some((len, family)) = length::from_description(description) else { continue };
        named += 1;
        match catalog.part_length(id) {
            Some(got) => {
                assert_eq!(got, len);
                if std::env::var("LITOR_PRINT_LENGTHS").is_ok() {
                    let (lo, hi) = catalog.mesh(id).bounds();
                    println!("  {family:?} {} {designation} {description:?} extent {:.0} {:.0} {:.0}", got.label(), hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]);
                }
                *by_family.entry(family).or_default() += 1;
            }
            None => {
                let (lo, hi) = catalog.mesh(id).bounds();
                denied.push(format!("{designation} {description:?} extent {:.0} {:.0} {:.0}", hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]));
            }
        }
    }
    let labelled: usize = by_family.values().sum();
    println!("{named} parts name a length; {labelled} labelled: {by_family:?}");
    for d in &denied {
        println!("  denied: {d}");
    }
    // Every family is there in numbers, and the names the geometry denies
    // are few (none, on the library this was written against: 223 parts,
    // every one borne out).
    assert!(by_family.get(&Family::Axle).copied().unwrap_or(0) >= 20, "{by_family:?}");
    assert!(by_family.get(&Family::Beam).copied().unwrap_or(0) >= 30, "{by_family:?}");
    assert!(by_family.get(&Family::Bar).copied().unwrap_or(0) >= 4, "{by_family:?}");
    assert!(by_family.get(&Family::Hose).copied().unwrap_or(0) >= 100, "{by_family:?}");
    assert!(by_family.get(&Family::FlexibleAxle).copied().unwrap_or(0) >= 5, "{by_family:?}");
    assert!(denied.len() * 20 <= named, "{} of {named} denied: {denied:#?}", denied.len());
    // No brick, plate, tile or pin anywhere among them.
    for (id, _, description) in catalog.browse() {
        if ["Brick", "Plate", "Tile", "Technic Pin", "Technic Brick", "Technic Gear", "Technic Bush"].iter().any(|w| description.starts_with(w)) {
            assert!(catalog.part_length(id).is_none(), "{description}");
        }
    }
}
