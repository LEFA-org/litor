//! The floor's reflection and the mark on the studs: both off unless asked
//! for, and both change the picture when they are.
//!
//! The GPU tests skip without an adapter, as the other render tests do. Set
//! `LITOR_SAVE_DIR` to a folder to have them write the frames they compare.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_photo::{Backdrop, CameraPreset, LightingPreset, Scene, frame_preset};
use litor_render::{CameraView, Instance, Renderer};

const W: u32 = 480;
const H: u32 = 320;

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

/// How close the camera stands: the whole model, or near on its top.
#[derive(Clone, Copy)]
enum Shot {
    Whole,
    Studs,
    /// From low down and far enough back to have the floor in the frame.
    Low,
}

fn render(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &Catalog,
    scene: &Scene,
    shot: Shot,
    samples: u32,
) -> Option<Vec<u8>> {
    let workspace = litor_build::demo::tower(catalog);
    let mut renderer = Renderer::with_samples(device, samples);
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_show_backdrop(true);
    renderer.set_clear_color(scene.clear_color());
    renderer.resize(device, W, H);

    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    let mut bounds: Option<litor_model::Aabb> = None;
    for inst in workspace.model().iter() {
        let size = catalog.size(inst.part).extent();
        let b = inst.aabb(size);
        bounds = Some(bounds.map_or(b, |acc: litor_model::Aabb| acc.union(b)));
        grouped.entry(inst.part).or_default().push(Instance::new(
            inst.model_matrix(size),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    renderer.set_instances(device, queue, catalog, &grouped);

    let b = bounds?;
    let (min, max) = (Vec3::from(b.min), Vec3::from(b.max));
    renderer.set_photo(scene.render_params(min, max));

    let (yaw, pitch, distance) = frame_preset(CameraPreset::Isometric, scene.lens, scene.aspect, min, max);
    let (target, distance) = match shot {
        Shot::Whole => ((min + max) * 0.5, distance),
        // On the top of the model, close: the studs fill the frame.
        Shot::Studs => (Vec3::new((min.x + max.x) * 0.5, max.y, (min.z + max.z) * 0.5), distance * 0.3),
        Shot::Low => ((min + max) * 0.5, distance * 1.5),
    };
    let pitch = if matches!(shot, Shot::Low) { 0.22 } else { pitch };
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let eye = target + Vec3::new(cp * sy, sp, cp * cy) * distance;
    let view_proj = glam::camera::rh::proj::directx::perspective(
        scene.lens.vertical_fov(),
        W as f32 / H as f32,
        4.0,
        40_000.0,
    ) * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("floor") });
    renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
    queue.submit([encoder.finish()]);
    renderer.read_pixels(device, queue)
}

fn scene() -> Scene {
    let mut scene = Scene { backdrop: Backdrop::InfiniteWhite, ..Default::default() };
    scene.apply_lighting_preset(LightingPreset::ProductStudio);
    scene
}

/// How many pixels differ by more than the dither, and the rows they are on.
fn differ(a: &[u8], b: &[u8]) -> (usize, Option<(u32, u32)>) {
    let mut count = 0;
    let mut rows: Option<(u32, u32)> = None;
    for (i, (p, q)) in a.chunks_exact(4).zip(b.chunks_exact(4)).enumerate() {
        if (0..3).any(|c| (p[c] as i32 - q[c] as i32).abs() > 3) {
            count += 1;
            let y = i as u32 / W;
            rows = Some(rows.map_or((y, y), |(lo, hi)| (lo.min(y), hi.max(y))));
        }
    }
    (count, rows)
}

fn save(name: &str, pixels: &[u8]) {
    let Ok(dir) = std::env::var("LITOR_SAVE_DIR") else { return };
    let file = std::fs::File::create(std::path::Path::new(&dir).join(format!("{name}.png"))).unwrap();
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W, H);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(pixels).unwrap();
}

#[test]
fn both_are_off_by_default_and_a_scene_without_them_reads_as_off() {
    let scene = Scene::default();
    assert_eq!(scene.floor_reflection, 0.0);
    assert!(!scene.stud_logo);
    let params = scene.render_params(Vec3::splat(-50.0), Vec3::splat(50.0));
    assert_eq!(params.floor_reflection, 0.0);
    assert!(!params.stud_logo);

    // A scene saved before either existed has neither key.
    let mut json: serde_json::Value = serde_json::to_value(scene).unwrap();
    let keys = json.as_object_mut().unwrap();
    keys.remove("floor_reflection");
    keys.remove("stud_logo");
    let old: Scene = serde_json::from_value(json).unwrap();
    assert_eq!(old, scene);
}

#[test]
fn both_survive_a_save() {
    let scene = Scene { floor_reflection: 0.35, stud_logo: true, ..Default::default() };
    let back: Scene = serde_json::from_str(&serde_json::to_string(&scene).unwrap()).unwrap();
    assert_eq!(back, scene);
    let params = back.render_params(Vec3::splat(-50.0), Vec3::splat(50.0));
    assert_eq!(params.floor_reflection, 0.35);
    assert!(params.stud_logo);

    // Out of range is kept in range on the way to the renderer; a cut-out
    // has no floor to reflect in.
    let wild = Scene { floor_reflection: 9.0, ..Default::default() };
    assert_eq!(wild.render_params(Vec3::ZERO, Vec3::ONE).floor_reflection, 1.0);
    let cut_out = Scene { floor_reflection: 0.5, backdrop: Backdrop::Transparent, ..Default::default() };
    assert_eq!(cut_out.render_params(Vec3::ZERO, Vec3::ONE).floor_reflection, 0.0);
}

#[test]
fn the_floor_mirrors_the_model_only_when_asked() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter — skipping");
        return;
    };
    let catalog = Catalog::shared();
    let plain = scene();
    let mirrored = Scene { floor_reflection: 0.6, ..plain };
    if let Some(low) = render(&device, &queue, &catalog, &mirrored, Shot::Low, 4) {
        save("floor-low", &low);
    }
    for samples in [1, 4] {
        let (Some(off), Some(again), Some(on)) = (
            render(&device, &queue, &catalog, &plain, Shot::Whole, samples),
            render(&device, &queue, &catalog, &plain, Shot::Whole, samples),
            render(&device, &queue, &catalog, &mirrored, Shot::Whole, samples),
        ) else {
            return;
        };
        save(&format!("floor-off-{samples}x"), &off);
        save(&format!("floor-on-{samples}x"), &on);
        assert_eq!(differ(&off, &again).0, 0, "{samples}x: off is the same picture twice");
        let (changed, rows) = differ(&off, &on);
        assert!(changed > 400, "{samples}x: only {changed} pixels changed with the reflection on");
        let (first, last) = rows.unwrap();
        assert!(last > first && last < H, "{samples}x: rows {first}..{last}");
        // The model itself is not painted over: the reflection goes behind
        // it, so the middle of the tower keeps its colour.
        let mid = ((H / 3) * W + W / 2) as usize * 4;
        assert!(
            (0..3).all(|c| (off[mid + c] as i32 - on[mid + c] as i32).abs() <= 3),
            "the tower itself changed: {:?} -> {:?}",
            &off[mid..mid + 4],
            &on[mid..mid + 4]
        );
    }
}

#[test]
fn a_mirror_with_nothing_to_stand_on_is_not_drawn() {
    let Some((device, queue)) = gpu() else { return };
    let catalog = Catalog::shared();
    let cut = Scene { backdrop: Backdrop::Transparent, ..scene() };
    let cut_mirrored = Scene { floor_reflection: 0.8, ..cut };
    let (Some(a), Some(b)) = (
        render(&device, &queue, &catalog, &cut, Shot::Whole, 4),
        render(&device, &queue, &catalog, &cut_mirrored, Shot::Whole, 4),
    ) else {
        return;
    };
    assert_eq!(differ(&a, &b).0, 0, "a cut-out has no floor, so no reflection");
}

#[test]
fn the_studs_carry_a_mark_only_when_asked() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter — skipping");
        return;
    };
    let catalog = Catalog::shared();
    let plain = scene();
    let marked = Scene { stud_logo: true, ..plain };
    for samples in [1, 4] {
        let (Some(off), Some(again), Some(on)) = (
            render(&device, &queue, &catalog, &plain, Shot::Studs, samples),
            render(&device, &queue, &catalog, &plain, Shot::Studs, samples),
            render(&device, &queue, &catalog, &marked, Shot::Studs, samples),
        ) else {
            return;
        };
        save(&format!("logo-off-{samples}x"), &off);
        save(&format!("logo-on-{samples}x"), &on);
        assert_eq!(differ(&off, &again).0, 0, "{samples}x: off is the same picture twice");
        let (changed, _) = differ(&off, &on);
        assert!(changed > 150, "{samples}x: only {changed} pixels changed with the stud mark on");
    }
}
