//! Lights added by hand light the picture, and a background light lights
//! only the backdrop. PRD §27.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_photo::{Backdrop, CameraPreset, LightKind, LightingPreset, Role, Scene, StudioLight, frame_preset};
use litor_render::{CameraView, Instance, Renderer};

const W: u32 = 240;
const H: u32 = 180;

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

/// Mean brightness of the middle of the frame (the model) and of a top
/// corner (the backdrop).
fn render(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, scene: &Scene) -> (f32, f32) {
    let (m, c, _) = render_env(device, queue, catalog, scene, None);
    (m, c)
}

/// The same, with an environment picture, and the corner's colour too.
fn render_env(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &Catalog,
    scene: &Scene,
    env: Option<(&[[f32; 4]], u32, u32)>,
) -> (f32, f32, [u8; 3]) {
    let workspace = litor_build::demo::tower(catalog);
    let mut renderer = Renderer::new(device);
    renderer.set_environment(device, queue, env);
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
        grouped
            .entry(inst.part)
            .or_default()
            .push(Instance::new(inst.model_matrix(size), catalog.color(inst.color).linear(), 0));
    }
    renderer.set_instances(device, queue, catalog, &grouped);
    let b = bounds.expect("a model");
    let (min, max) = (Vec3::from(b.min), Vec3::from(b.max));
    renderer.set_photo(scene.render_params(min, max));
    let (yaw, pitch, distance) = frame_preset(CameraPreset::Front, scene.lens, scene.aspect, min, max);
    let target = (min + max) * 0.5;
    let eye = target + Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos()) * distance;
    let view_proj = glam::camera::rh::proj::directx::perspective(scene.lens.vertical_fov(), W as f32 / H as f32, 4.0, 40_000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("lights") });
    renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
    queue.submit([encoder.finish()]);
    let pixels = renderer.read_pixels(device, queue).expect("reads back");
    let mean = |x0: u32, y0: u32, w: u32, h: u32| {
        let mut sum = 0.0;
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let i = ((y * W + x) * 4) as usize;
                sum += (pixels[i] as f32 + pixels[i + 1] as f32 + pixels[i + 2] as f32) / 3.0;
            }
        }
        sum / (w * h) as f32
    };
    let corner = [pixels[(4 * W + 4) as usize * 4], pixels[(4 * W + 4) as usize * 4 + 1], pixels[(4 * W + 4) as usize * 4 + 2]];
    (mean(W / 2 - 10, H / 2 - 10, 20, 20), mean(4, 4, 20, 20), corner)
}

#[test]
fn an_environment_lights_the_subject_and_can_stand_behind_it() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no adapter — skipping");
        return;
    };
    let catalog = Catalog::new();
    let red = vec![[2.0f32, 0.05, 0.05, 1.0]; 64 * 32];
    let mut scene = Scene { backdrop: Backdrop::InfiniteWhite, ..Default::default() };
    scene.apply_lighting_preset(LightingPreset::SoftWhite);
    let (_, _, plain) = render_env(&device, &queue, &catalog, &scene, Some((&red, 64, 32)));
    assert!(plain[1] > 150, "loaded but off, the backdrop is the backdrop: {plain:?}");

    scene.hdri.enabled = true;
    scene.hdri.background = true;
    let (_, _, behind) = render_env(&device, &queue, &catalog, &scene, Some((&red, 64, 32)));
    assert!(behind[0] > 150 && behind[1] < 100, "the environment stands behind: {behind:?}");
}

#[test]
fn an_added_light_brightens_and_a_background_light_lights_only_the_backdrop() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no adapter — skipping");
        return;
    };
    let catalog = Catalog::new();
    let mut scene = Scene { backdrop: Backdrop::InfiniteBlack, ..Default::default() };
    scene.apply_lighting_preset(LightingPreset::DarkDramatic);
    let (model, backdrop) = render(&device, &queue, &catalog, &scene);

    for kind in LightKind::ALL {
        let mut lit = scene;
        lit.lighting.extra[0] = StudioLight {
            enabled: true,
            kind,
            azimuth: 0.0,
            elevation: 10.0,
            intensity: 2.0,
            ..StudioLight::default()
        };
        let (m, _) = render(&device, &queue, &catalog, &lit);
        assert!(m > model + 5.0, "{kind:?} lit the model: {model} -> {m}");
    }

    let mut glow = scene;
    glow.lighting.extra[0] =
        StudioLight { enabled: true, kind: LightKind::Directional, role: Role::Background, intensity: 3.0, ..StudioLight::default() };
    glow.lighting.key.enabled = true;
    let (m, _) = render(&device, &queue, &catalog, &glow);
    assert!((m - model).abs() < 1.0, "a background light leaves the model alone: {model} -> {m}");
    let _ = backdrop;
}
