//! Shots come back from a `.litor` file framed exactly as they were saved,
//! and the hero shot is still the hero.
//!
//! Through the project file's own writer and reader (`litor_build::project`),
//! which hold a shot as its JSON: what is checked is that nothing on the way
//! rounds a float, drops a field or forgets which shot stands for the project.

use litor_photo::{AspectRatio, Camera, Lens, Projection, Scene, Shot, hero_of, set_hero};

fn shot(name: &str, camera: Camera, lens: f32, aspect: AspectRatio) -> Shot {
    Shot::new(name, Scene { camera, lens: Lens::new(lens), aspect, ..Scene::default() })
}

#[test]
fn every_shot_comes_back_framed_as_it_was_and_the_hero_with_it() {
    let mut shots = vec![
        shot(
            "Front",
            Camera { target: [12.5, 31.25, -7.0], yaw: 0.1, pitch: 0.08, distance: 512.333, projection: Projection::Perspective },
            85.0,
            AspectRatio::Landscape169,
        ),
        shot(
            // Numbers with no short decimal form, so a writer that rounds
            // to a few places is caught.
            "Hero",
            Camera {
                target: [1.0 / 3.0, 24.000_002, std::f32::consts::PI],
                yaw: -0.551_234_6,
                pitch: 0.170_000_01,
                distance: 287.654_3,
                projection: Projection::Perspective,
            },
            24.0,
            AspectRatio::Portrait45,
        ),
        shot(
            "Plan",
            Camera { target: [0.0, 0.0, 0.0], yaw: 0.0, pitch: 1.520_796_3, distance: 1e4 + 0.5, projection: Projection::Orthographic },
            50.0,
            AspectRatio::Cinema219,
        ),
    ];
    set_hero(&mut shots, Some(1));

    let values: Vec<serde_json::Value> = shots.iter().map(|s| serde_json::to_value(s).unwrap()).collect();
    let json = litor_build::project::to_json_full(
        &litor_model::Model::new(),
        "shots",
        |_| "3001".into(),
        &litor_build::rig::PoseLibrary::default(),
        &litor_build::rig::RigEdits::default(),
        Some(serde_json::to_value(Scene::default()).unwrap()),
        &values,
    );
    let (loaded, _) = litor_build::project::from_json_in(&json, &litor_parts::Catalog::new()).expect("reopens");
    let back: Vec<Shot> = loaded.shots.into_iter().map(|v| serde_json::from_value(v).expect("a shot")).collect();

    assert_eq!(back.len(), shots.len());
    for (was, now) in shots.iter().zip(&back) {
        let (a, b) = (&was.scene, &now.scene);
        // Bit for bit: the camera's place and aim, the lens and the frame.
        let bits = |c: &Camera| (c.target.map(f32::to_bits), c.yaw.to_bits(), c.pitch.to_bits(), c.distance.to_bits(), c.projection);
        assert_eq!(bits(&a.camera), bits(&b.camera), "{}: the camera moved", was.name);
        assert_eq!(a.lens.vertical_fov().to_bits(), b.lens.vertical_fov().to_bits(), "{}: the field of view changed", was.name);
        assert_eq!(a.aspect, b.aspect, "{}: the frame changed shape", was.name);
        assert_eq!(a.export_resolution(), b.export_resolution(), "{}", was.name);
        assert_eq!(was, now, "{}: something else changed", was.name);
    }
    assert_eq!(hero_of(&back), Some(1), "the hero shot is still the hero");
    assert_eq!(back.iter().filter(|s| s.hero).count(), 1);

    // A file with no hero writes no key for it: a project from before the
    // mark saves the bytes it did.
    set_hero(&mut shots, None);
    assert!(shots.iter().all(|s| !serde_json::to_string(s).unwrap().contains("\"hero\":")));
}
