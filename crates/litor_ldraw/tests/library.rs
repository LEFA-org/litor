//! Integration tests against the real LDraw parts library.
//!
//! These are the A0 gate of `docs/litor_architecture_v0.2.md` §7.4: unit tests
//! prove the parser handles the format, but only the official library proves it
//! handles 24,000 real parts. Every test skips itself when the library is
//! absent, so the suite still runs on a machine without it.

use glam::Vec3;
use litor_ldraw::{ConnectorKind, Library, connectors, normals};

/// `LITOR_LDRAW_PATH`, as the app reads it, else `assets/ldraw`.
fn library() -> Option<Library> {
    let root = std::env::var_os("LITOR_LDRAW_PATH")
        .filter(|v| !v.is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw"))
        .canonicalize()
        .ok()?;
    match Library::open(&root) {
        Ok(lib) => Some(lib),
        Err(e) => {
            eprintln!("skipping: {e}");
            None
        }
    }
}

macro_rules! lib_or_skip {
    () => {
        match library() {
            Some(l) => l,
            None => {
                litor_ldraw::skip::no_library();
                return;
            }
        }
    };
}

/// Studs on top of the given parts, from the catalog we curated by hand.
const EXPECTED_STUDS: &[(&str, usize)] = &[
    ("3005.dat", 1),  // Brick 1 x 1
    ("3004.dat", 2),  // Brick 1 x 2
    ("3622.dat", 3),  // Brick 1 x 3
    ("3010.dat", 4),  // Brick 1 x 4
    ("3009.dat", 6),  // Brick 1 x 6
    ("3003.dat", 4),  // Brick 2 x 2
    ("3002.dat", 6),  // Brick 2 x 3
    ("3001.dat", 8),  // Brick 2 x 4
    ("2456.dat", 12), // Brick 2 x 6
    ("3024.dat", 1),  // Plate 1 x 1
    ("3023.dat", 2),  // Plate 1 x 2
    ("3710.dat", 4),  // Plate 1 x 4
    ("3666.dat", 6),  // Plate 1 x 6
    ("3022.dat", 4),  // Plate 2 x 2
    ("3020.dat", 8),  // Plate 2 x 4
    ("3795.dat", 12), // Plate 2 x 6
    ("3070b.dat", 0), // Tile 1 x 1 — smooth top
    ("3069b.dat", 0), // Tile 1 x 2
    ("6636.dat", 0),  // Tile 1 x 6
    ("87079.dat", 0), // Tile 2 x 4
];

#[test]
fn the_library_indexes_parts_and_primitives() {
    let lib = lib_or_skip!();
    assert!(lib.len() > 20_000, "only {} files indexed", lib.len());
    assert!(lib.contains("3001.dat"));
    assert!(lib.contains("stud.dat"));
    // References are authored on Windows; case and separators must not matter.
    assert!(lib.contains("S\\3001S01.DAT"));
    assert!(lib.part_names().len() > 15_000);
}

#[test]
fn ldconfig_supplies_the_official_palette() {
    let lib = lib_or_skip!();
    let colors = lib.colors();
    assert!(colors.len() > 200, "only {} colours", colors.len());
    assert_eq!(colors.name(4), Some("Red"));
    assert_eq!(colors.get(0).unwrap().material, litor_ldraw::Material::Solid);
    assert!(colors.iter().any(|c| c.material == litor_ldraw::Material::Transparent));
    assert!(colors.iter().any(|c| c.material == litor_ldraw::Material::Chrome));
}

#[test]
fn the_real_ldconfig_groups_and_numbers_its_colours() {
    use litor_ldraw::ColorGroup;
    let lib = lib_or_skip!();
    let colors = lib.colors();

    // Counted off the file itself. A drift here means the library moved, not
    // that the parser guessed differently.
    let count = |group: ColorGroup| colors.iter().filter(|c| c.group == group).count();
    assert_eq!(count(ColorGroup::Solid), 102);
    assert_eq!(count(ColorGroup::Transparent), 29);
    assert_eq!(count(ColorGroup::Rubber), 52);
    assert_eq!(count(ColorGroup::Modulex), 41);
    assert_eq!(count(ColorGroup::Internal), 6);
    assert_eq!(count(ColorGroup::Obsolete), 1);
    assert_eq!(colors.iter().count(), 322, "every colour lands in some group");

    // 71 is LEGO's Medium Stone Grey, number 194 — the kind of identity a
    // builder matching a real part needs. Note the spelling: LDraw writes
    // "Grey", BrickLink writes "Gray". Same colour, same value, one letter
    // apart, and the name here is LDraw's own.
    assert_eq!(colors.name(71), Some("Light Bluish Grey"));
    assert_eq!(colors.get(71).unwrap().legoid, Some(194));
    assert_eq!(colors.lego_name(71), Some("Medium Stone Grey"));
    // 185 of the 322 carry LEGO's own numbering — exactly the number of
    // LEGOID comments in the file. Chrome, Modulex and rubber colours mostly
    // have none, and are left blank rather than invented.
    let numbered = colors.iter().filter(|c| c.legoid.is_some()).count();
    assert_eq!(numbered, 185, "every LEGOID comment in the file, and no more");
}

#[test]
fn the_pickable_groups_exclude_the_meta_codes() {
    let lib = lib_or_skip!();
    let colors = lib.colors();
    for code in [16, 24] {
        assert!(!colors.get(code).unwrap().group.is_pickable(), "{code} is a meta colour");
    }
    let pickable = colors.iter().filter(|c| c.group.is_pickable()).count();
    assert_eq!(pickable, 322 - 7, "six internal colours and one obsolete one");
}

#[test]
fn a_two_by_four_brick_loads_with_the_right_shape() {
    let lib = lib_or_skip!();
    let (raw, _) = lib.load("3001.dat").expect("3001 loads");
    let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);
    assert!(mesh.triangle_count() > 100, "only {} triangles", mesh.triangle_count());

    let (lo, hi) = mesh.bounds().expect("not empty");
    // A 2x4 is 80 x 40 LDU in plan and 24 tall, with 4 LDU of stud above.
    // LDraw puts the origin on the studded surface, so the body hangs below.
    assert!((hi.x - 40.0).abs() < 0.5 && (lo.x + 40.0).abs() < 0.5, "x {lo} {hi}");
    assert!((hi.z - 20.0).abs() < 0.5 && (lo.z + 20.0).abs() < 0.5, "z {lo} {hi}");
    assert!((hi.y - 4.0).abs() < 0.5, "studs should rise 4 LDU, got {}", hi.y);
    assert!((lo.y + 24.0).abs() < 0.5, "body should drop 24 LDU, got {}", lo.y);
}

#[test]
fn every_triangle_in_a_sample_of_parts_winds_to_face_its_normal() {
    let lib = lib_or_skip!();
    // The same invariant the procedural geometry has to satisfy. At this scale
    // it is entirely the work of BFC: CERTIFY, INVERTNEXT and the determinant
    // sign of each subfile matrix.
    for (name, _) in EXPECTED_STUDS {
        let (raw, _) = lib.load(name).expect(name);
        let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);
        let mut disagreeing = 0;
        for tri in mesh.indices.chunks_exact(3) {
            let p: Vec<Vec3> = tri
                .iter()
                .map(|i| Vec3::from(mesh.vertices[*i as usize].position))
                .collect();
            let geometric = (p[1] - p[0]).cross(p[2] - p[0]);
            if geometric.length_squared() <= f32::EPSILON {
                continue;
            }
            let n = Vec3::from(mesh.vertices[tri[0] as usize].normal);
            if n.dot(geometric.normalize()) < 0.0 {
                disagreeing += 1;
            }
        }
        assert_eq!(disagreeing, 0, "{name} has {disagreeing} inverted faces");
    }
}

#[test]
fn stud_extraction_matches_the_hand_curated_catalog() {
    let lib = lib_or_skip!();
    let mut wrong = Vec::new();

    for (name, expected) in EXPECTED_STUDS {
        let (_, found) = lib.load(name).expect(name);
        let found = connectors::dedup(found, 1.0);
        let studs = found
            .iter()
            .filter(|c| c.kind == ConnectorKind::Stud)
            .count();
        if studs != *expected {
            wrong.push(format!("{name}: expected {expected} studs, found {studs}"));
        }
    }

    assert!(wrong.is_empty(), "stud extraction disagrees:\n  {}", wrong.join("\n  "));
}

#[test]
fn studs_point_up_and_tubes_point_down() {
    let lib = lib_or_skip!();
    let (_, found) = lib.load("3001.dat").expect("3001");
    let found = connectors::dedup(found, 1.0);

    let studs: Vec<_> = found.iter().filter(|c| c.kind == ConnectorKind::Stud).collect();
    let tubes: Vec<_> = found.iter().filter(|c| c.kind == ConnectorKind::StudTube).collect();

    assert_eq!(studs.len(), 8);
    // A 2x4 has three tubes on its underside.
    assert_eq!(tubes.len(), 3, "found {} tubes", tubes.len());

    for s in &studs {
        assert!(s.axis.dot(Vec3::Y) > 0.99, "stud axis {} is not up", s.axis);
        assert!(s.position.y.abs() < 0.5, "studs sit on the top surface");
    }
    for t in &tubes {
        assert!(t.axis.dot(Vec3::Y) < -0.99, "tube axis {} is not down", t.axis);
    }
}

#[test]
fn studs_land_on_the_expected_grid() {
    let lib = lib_or_skip!();
    let (_, found) = lib.load("3001.dat").expect("3001");
    let studs: Vec<_> = connectors::dedup(found, 1.0)
        .into_iter()
        .filter(|c| c.kind == ConnectorKind::Stud)
        .collect();

    // Stud pitch is 20 LDU, so a 2x4 studs sit at x = ±10, ±30 and z = ±10.
    let mut xs: Vec<i32> = studs.iter().map(|s| s.position.x.round() as i32).collect();
    let mut zs: Vec<i32> = studs.iter().map(|s| s.position.z.round() as i32).collect();
    xs.sort_unstable();
    xs.dedup();
    zs.sort_unstable();
    zs.dedup();
    assert_eq!(xs, vec![-30, -10, 10, 30]);
    assert_eq!(zs, vec![-10, 10]);
}

#[test]
fn moved_to_redirects_are_detected_and_kept_out_of_the_catalog() {
    let lib = lib_or_skip!();
    // 6637 reads as "Tile 2 x 4" in parts lists but redirects to an unrelated
    // fibre-optic element. Trusting the designation is how a curated catalog
    // silently acquires the wrong part.
    assert_eq!(lib.moved_to("6637.dat").as_deref(), Some("75815.dat"));
    assert_eq!(lib.moved_to("87079.dat"), None, "the real Tile 2 x 4");

    let catalog = lib.catalog_names();
    assert!(catalog.iter().any(|n| n == "87079.dat"));
    assert!(!catalog.iter().any(|n| n == "6637.dat"));
    assert!(catalog.len() < lib.part_names().len());
}

#[test]
fn technic_parts_yield_pin_and_axle_holes() {
    let lib = lib_or_skip!();
    // 3894: Technic Brick 1 x 6 with holes.
    if !lib.contains("3894.dat") {
        eprintln!("3894 not present — skipping");
        return;
    }
    let (_, found) = lib.load("3894.dat").expect("3894");
    let found = connectors::dedup(found, 1.0);
    let holes = found
        .iter()
        .filter(|c| c.kind == ConnectorKind::PinHole)
        .count();
    assert!(holes > 0, "a Technic brick should expose pin holes, found {found:?}");
}

#[test]
fn the_cache_makes_repeated_loads_cheap() {
    let lib = lib_or_skip!();
    let cold = std::time::Instant::now();
    lib.load("3001.dat").expect("3001");
    let cold = cold.elapsed();

    let warm = std::time::Instant::now();
    for _ in 0..20 {
        lib.load("3001.dat").expect("3001");
    }
    let warm = warm.elapsed() / 20;

    // Not a benchmark — just proof the primitive cache is doing its job.
    assert!(warm < cold, "warm {warm:?} should beat cold {cold:?}");
}

#[test]
fn the_cheap_scan_agrees_with_the_full_one() {
    let lib = lib_or_skip!();
    let scanned = lib.scan_parts();
    assert!(scanned.len() > 15_000, "only {} parts scanned", scanned.len());
    assert_eq!(scanned.len(), lib.catalog_names().len());

    let brick = scanned
        .iter()
        .find(|p| p.file == "3001.dat")
        .expect("2x4 brick is a catalog part");
    assert_eq!(brick.description, "Brick 2 x 4");
    assert!(
        !scanned.iter().any(|p| p.file == "6637.dat"),
        "redirects excluded"
    );
}

#[test]
fn categories_come_from_the_header_or_the_description() {
    let lib = lib_or_skip!();
    let scanned = lib.scan_parts();

    // The 2 x 4 brick is a Brick whether or not this library's copy declares
    // a `!CATEGORY` (newer libraries add the header to more parts)…
    let brick = scanned.iter().find(|p| p.file == "3001.dat").unwrap();
    assert_eq!(brick.category_or_inferred(), "Brick");
    // …and with no header, the category comes from the description.
    let undeclared = litor_ldraw::ScannedPart {
        description: "Brick 2 x 4".into(),
        category: None,
        ..Default::default()
    };
    assert_eq!(undeclared.category_or_inferred(), "Brick");

    // Plenty of parts do declare one, and it can be more than one word.
    let declared: Vec<&litor_ldraw::ScannedPart> =
        scanned.iter().filter(|p| p.category.is_some()).collect();
    assert!(declared.len() > 2_000, "only {} declared categories", declared.len());
    assert!(
        declared.iter().any(|p| p.category_or_inferred().contains(' ')),
        "multi-word categories like 'Minifig Accessory' should survive"
    );

    // Every part lands somewhere.
    assert!(scanned.iter().all(|p| !p.category_or_inferred().is_empty()));
}

#[test]
fn the_library_has_a_real_taxonomy_not_a_handful_of_buckets() {
    let lib = lib_or_skip!();
    let categories: std::collections::HashSet<String> = lib
        .scan_parts()
        .iter()
        .map(|p| p.category_or_inferred().to_owned())
        .collect();

    // Around ninety, which is the order Studio's palette works at — not the
    // four the hand-written catalog started with.
    assert!(
        (50..200).contains(&categories.len()),
        "{} categories is not a plausible taxonomy",
        categories.len()
    );
    for expected in ["Brick", "Plate", "Tile", "Slope", "Technic", "Wheel", "Minifig"] {
        assert!(categories.contains(expected), "no {expected} category");
    }
}

#[test]
fn studs_dominate_a_brick_s_triangle_budget() {
    let lib = lib_or_skip!();
    let (raw, _) = lib.load("3001.dat").expect("3001");
    let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);

    let count = |want: litor_ldraw::Detail| mesh.detail.iter().filter(|d| **d == want).count();
    let body = count(litor_ldraw::Detail::Body);
    let studs = count(litor_ldraw::Detail::Stud);
    let interior = count(litor_ldraw::Detail::Interior);

    assert_eq!(body + studs + interior, mesh.triangle_count());
    assert!(body > 0, "a brick has a body");
    // This is the whole premise of the LOD chain: dropping studs and tubes
    // removes most of the geometry.
    assert!(
        (body as f32) < mesh.triangle_count() as f32 * 0.25,
        "body {body} of {} triangles — studs should dominate",
        mesh.triangle_count()
    );
    assert!(interior > 0, "a 2x4 brick has underside tubes");
}

#[test]
fn a_tile_has_no_stud_geometry() {
    let lib = lib_or_skip!();
    let (raw, _) = lib.load("87079.dat").expect("Tile 2 x 4");
    let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);
    assert_eq!(
        mesh.detail.iter().filter(|d| **d == litor_ldraw::Detail::Stud).count(),
        0,
        "a tile's top is smooth"
    );
}

#[test]
fn aliases_and_pre_coloured_shortcuts_stay_out_of_the_palette() {
    let lib = lib_or_skip!();
    let scanned = lib.scan_parts();

    for part in &scanned {
        if let Some(kind) = &part.kind {
            assert!(!kind.contains("Alias"), "{} is an alias: {kind}", part.file);
            assert!(
                !kind.contains("Physical_Colour"),
                "{} is pre-coloured: {kind}",
                part.file
            );
        }
        // Those two classes are exactly what the `=` and `_` prefixes mark, so
        // none should survive either.
        assert!(
            !part.description.starts_with(['=', '_', '~']),
            "{} kept its convention prefix: {}",
            part.file,
            part.description
        );
    }

    // Shortcuts do belong: a wheel already on its tyre is a thing people build
    // with.
    assert!(
        scanned.iter().any(|p| p.kind.as_deref() == Some("Shortcut")),
        "shortcuts should be listed"
    );
    assert!(scanned.len() > 15_000, "only {} left after filtering", scanned.len());
}

#[test]
fn a_part_with_no_classification_falls_back_to_its_description() {
    let judge = |description: &str, kind: Option<&str>| {
        litor_ldraw::ScannedPart {
            file: "x.dat".into(),
            description: description.into(),
            category: None,
            kind: kind.map(str::to_owned),
            ..Default::default()
        }
        .is_listable()
    };

    assert!(judge("Brick 2 x 4", None));
    assert!(!judge("=Sticker 2.6 x 5.5", None), "the prefix is a signal on its own");
    assert!(!judge("_Figure Elves Goblin", None));

    // Either signal can veto, because the library contradicts itself on a
    // handful of parts.
    assert!(!judge("Brick 2 x 4", Some("Part Alias")));
    assert!(!judge("=Sticker 2.6 x 5.5", Some("Part")), "the real case: 4222889e.dat");
    assert!(judge("Brick 2 x 4", Some("Shortcut")));
}

#[test]
fn categories_never_keep_a_convention_prefix() {
    let part = |description: &str| litor_ldraw::ScannedPart {
        file: "x.dat".into(),
        description: description.into(),
        category: None,
        kind: None,
        ..Default::default()
    };
    assert_eq!(part("=Sticker 2.6 x 5.5").category_or_inferred(), "Sticker");
    assert_eq!(part("_Figure Elves Goblin").category_or_inferred(), "Figure");
    assert_eq!(part("Brick 2 x 4").category_or_inferred(), "Brick");
}

#[test]
fn a_scan_carries_keywords_and_the_numbers_aliases_give_a_part() {
    let lib = lib_or_skip!();
    let scanned = lib.scan_parts();
    let part = |file: &str| scanned.iter().find(|p| p.file == file).unwrap_or_else(|| panic!("{file} listed"));

    // `0 !KEYWORDS BrickLink 3062`: the number another catalogue uses.
    assert!(part("3062b.dat").keywords.iter().any(|k| k == "BrickLink 3062"), "{:?}", part("3062b.dat").keywords);
    // Comma-separated keywords come apart into one entry each.
    assert!(scanned.iter().any(|p| p.keywords.len() > 1), "some part lists several keywords");

    // 11153.dat is an alias of 61678 (Slope Brick Curved 4 x 1): not listed
    // itself, but its number is the slope's.
    assert!(!scanned.iter().any(|p| p.file == "11153.dat"), "aliases stay out of the list");
    assert!(part("61678.dat").aliases.iter().any(|a| a == "11153"), "{:?}", part("61678.dat").aliases);
}
