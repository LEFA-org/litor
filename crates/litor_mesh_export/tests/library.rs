//! Real parts from the LDraw library, written in every format and read back.
//! Skips itself without the library.

use glam::Vec3;
use litor_mesh_export::gltf::{bin_chunk, json_chunk};
use litor_mesh_export::{Format, Grouping, Scene, Tally, Units, files, obj, stl};
use litor_model::{Orientation, PartInstance, PartInstanceId, Placement, Pos, StepId};
use litor_parts::Catalog;
use serde_json::Value;

fn catalog() -> Option<&'static Catalog> {
    if litor_parts::default_ldraw_path().is_none() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(Catalog::shared())
}

fn one(catalog: &Catalog, designation: &str, color: u16) -> PartInstance {
    let part = catalog.find(designation).unwrap_or_else(|| panic!("{designation} in the library"));
    PartInstance {
        id: PartInstanceId(7),
        part,
        color,
        placement: Placement::Grid { pos: Pos { x: 0, y: 0, z: 0 }, orient: Orientation::IDENTITY },
        step: StepId::FIRST,
        submodel: litor_model::SubmodelId::ROOT,
        hidden: false,
        slot: None,
    }
}

fn scene_of(catalog: &Catalog, parts: &[PartInstance]) -> Scene {
    let refs: Vec<&PartInstance> = parts.iter().collect();
    Scene::build(catalog, &refs, "test", &mut |_, _| true).unwrap()
}

/// The POSITION accessors' box over every primitive of a GLB.
fn glb_box(glb: &[u8]) -> (Vec3, Vec3) {
    gltf::Gltf::from_slice(glb).expect("a valid glb");
    let doc = json_chunk(glb).unwrap();
    let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
    let v = |a: &Value| Vec3::new(a[0].as_f64().unwrap() as f32, a[1].as_f64().unwrap() as f32, a[2].as_f64().unwrap() as f32);
    for mesh in doc["meshes"].as_array().unwrap() {
        for p in mesh["primitives"].as_array().unwrap() {
            let a = &doc["accessors"][p["attributes"]["POSITION"].as_u64().unwrap() as usize];
            lo = lo.min(v(&a["min"]));
            hi = hi.max(v(&a["max"]));
        }
    }
    (lo, hi)
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3 * b.abs().max(1.0)
}

#[test]
fn a_one_by_one_brick_is_eight_millimetres_wide_and_nine_point_six_tall() {
    let Some(catalog) = catalog() else { return };
    let scene = scene_of(catalog, &[one(catalog, "3005", 4)]);
    let mesh = catalog.mesh(catalog.find("3005").unwrap());
    assert_eq!(scene.triangles(), mesh.indices.len() / 3, "every triangle, full detail");

    // GLB, metres: 0.008 m square, 0.0096 m to the top face and the stud's
    // 1.6 mm above it.
    let glb = files(&scene, Format::Glb(Units::Metres, Grouping::PerPart), "/x/b.glb".as_ref(), "t", &mut |_, _| true).unwrap();
    let (lo, hi) = glb_box(&glb[0].bytes);
    let size = hi - lo;
    assert!(close(size.x, 0.008) && close(size.z, 0.008), "{size}");
    assert!(close(size.y, 0.0112), "body and stud: {size}");
    assert!(close(lo.y, 0.0), "standing on the ground");

    // STL, millimetres, Z up.
    let stl_bytes = stl::write(&scene, &mut |_, _| true).unwrap();
    assert_eq!(stl::triangle_count(&stl_bytes), Some(scene.triangles() as u32));
    let corners: Vec<Vec3> = stl::corners(&stl_bytes).into_iter().flatten().collect();
    let lo = corners.iter().fold(Vec3::splat(f32::INFINITY), |a, b| a.min(*b));
    let hi = corners.iter().fold(Vec3::splat(f32::NEG_INFINITY), |a, b| a.max(*b));
    let size = hi - lo;
    assert!(close(size.x, 8.0) && close(size.y, 8.0) && close(size.z, 11.2), "{size}");
    // The top face is 9.6 mm up: corners there, and the stud's above.
    assert!(corners.iter().any(|c| close(c.z, 9.6)));

    // OBJ: a face per triangle, in millimetres.
    let (obj_bytes, _) = obj::write(&scene, Grouping::PerPart, "b.mtl", &mut |_, _| true).unwrap();
    let text = String::from_utf8(obj_bytes).unwrap();
    assert_eq!(obj::face_count(&text), scene.triangles());
    let ys: Vec<f32> = text.lines().filter_map(|l| l.strip_prefix("v ")).map(|l| l.split(' ').nth(1).unwrap().parse().unwrap()).collect();
    assert!(close(ys.iter().copied().fold(f32::NEG_INFINITY, f32::max), 11.2));
}

#[test]
fn a_printed_part_keeps_its_print_as_another_material() {
    let Some(catalog) = catalog() else { return };
    let scene = scene_of(catalog, &[one(catalog, "3626bp01", 14)]);
    assert!(scene.looks.len() > 1, "yellow and the print's black");
    let glb = litor_mesh_export::glb::write(&scene, Units::Metres, Grouping::PerPart, "t", &mut |_, _| true).unwrap();
    let doc = json_chunk(&glb).unwrap();
    let prims = doc["meshes"][0]["primitives"].as_array().unwrap();
    assert!(prims.len() > 1, "a primitive per colour of the head");
    let materials: std::collections::BTreeSet<u64> = prims.iter().map(|p| p["material"].as_u64().unwrap()).collect();
    assert!(materials.len() > 1);
    let codes: Vec<u64> = doc["materials"].as_array().unwrap().iter().map(|m| m["extras"]["ldraw_color"].as_u64().unwrap()).collect();
    assert!(codes.contains(&14) && codes.contains(&0), "{codes:?}");

    let (obj_bytes, mtl) = obj::write(&scene, Grouping::PerPart, "h.mtl", &mut |_, _| true).unwrap();
    let used = String::from_utf8(obj_bytes).unwrap().lines().filter(|l| l.starts_with("usemtl ")).count();
    assert!(used > 1);
    assert!(String::from_utf8(mtl).unwrap().matches("newmtl ").count() > 1);
}

#[test]
fn chrome_and_rubber_say_so_in_the_material() {
    let Some(catalog) = catalog() else { return };
    // 383 Chrome Silver, 256 Rubber Black.
    let scene = scene_of(catalog, &[one(catalog, "3005", 383), one(catalog, "3005", 256)]);
    let glb = litor_mesh_export::glb::write(&scene, Units::Metres, Grouping::Merged, "t", &mut |_, _| true).unwrap();
    let doc = json_chunk(&glb).unwrap();
    let by_code = |code: u64| doc["materials"].as_array().unwrap().iter().find(|m| m["extras"]["ldraw_color"] == code).unwrap().clone();
    assert_eq!(by_code(383)["extras"]["finish"], "chrome");
    assert_eq!(by_code(383)["pbrMetallicRoughness"]["metallicFactor"].as_f64(), Some(1.0));
    assert_eq!(by_code(256)["extras"]["finish"], "rubber");
}

#[test]
fn the_sample_writes_in_every_format() {
    let Some(catalog) = catalog() else { return };
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let model = sample.workspace.model();
    let parts: Vec<&PartInstance> = model.iter().collect();
    assert!(parts.len() > 2_000, "the sample, not the fallback tower");
    let started = std::time::Instant::now();
    let scene = Scene::build(catalog, &parts, "Voltron", &mut |_, _| true).unwrap();
    let tally = Tally::of(catalog, &parts);
    assert_eq!(tally.placed, scene.placed.len());
    assert_eq!(tally.triangles, scene.triangles());
    assert_eq!(tally.colours, scene.looks.len());
    eprintln!(
        "sample: {} placed, {} without geometry, {} triangles, {} colours, scene in {:?}",
        scene.placed.len(),
        scene.without_geometry,
        scene.triangles(),
        scene.looks.len(),
        started.elapsed()
    );
    let formats = [
        ("glb per part", Format::Glb(Units::Metres, Grouping::PerPart), "/s/v.glb"),
        ("glb merged", Format::Glb(Units::Metres, Grouping::Merged), "/s/v.glb"),
        ("stl", Format::Stl { per_colour: false }, "/s/v.stl"),
        ("stl per colour", Format::Stl { per_colour: true }, "/s/v.stl"),
        ("obj per part", Format::Obj(Grouping::PerPart), "/s/v.obj"),
    ];
    for (label, format, path) in formats {
        let started = std::time::Instant::now();
        let out = files(&scene, format, path.as_ref(), "t", &mut |_, _| true).unwrap();
        let bytes: usize = out.iter().map(|f| f.bytes.len()).sum();
        let estimate = tally.bytes(format) as f64;
        eprintln!(
            "{label}: {} file(s), {:.1} MB (estimated {:.1} MB) in {:?}",
            out.len(),
            bytes as f64 / 1e6,
            estimate / 1e6,
            started.elapsed()
        );
        assert!((estimate / bytes as f64 - 1.0).abs() < 0.35, "{label}: estimate {estimate} for {bytes}");
        match format {
            Format::Glb(..) => {
                let (lo, hi) = glb_box(&out[0].bytes);
                assert!((hi - lo).max_element() < 1.0, "metres: the model is under a metre");
                let doc = json_chunk(&out[0].bytes).unwrap();
                assert_eq!(doc["buffers"][0]["byteLength"].as_u64().unwrap() as usize, bin_chunk(&out[0].bytes).unwrap().len());
            }
            Format::Stl { .. } => {
                let total: u32 = out.iter().map(|f| stl::triangle_count(&f.bytes).expect("a whole STL")).sum();
                assert_eq!(total as usize, scene.triangles());
            }
            Format::Obj(_) => {
                assert_eq!(obj::face_count(std::str::from_utf8(&out[0].bytes).unwrap()), scene.triangles());
            }
        }
    }
}
