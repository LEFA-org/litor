//! Every material class draws, and the ones that light themselves do.
//! PRD §31.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_photo::real::RealPreset;
use litor_photo::{CameraPreset, Scene, frame_preset};
use litor_render::{CameraView, Instance, Renderer, material};

const W: u32 = 200;
const H: u32 = 150;

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

/// Mean brightness of the middle of the frame, every part in `class`.
fn render(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, scene: &Scene, class: u32) -> f32 {
    let workspace = litor_build::demo::tower(catalog);
    let mut renderer = Renderer::new(device);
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
        // One mid grey for all, so only the class differs.
        grouped
            .entry(inst.part)
            .or_default()
            .push(Instance::new(inst.model_matrix(size), [0.3, 0.3, 0.3, 1.0], 0).with_material(class));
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
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("materials") });
    renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
    queue.submit([encoder.finish()]);
    let pixels = renderer.read_pixels(device, queue).expect("reads back");
    let mut sum = 0.0;
    for y in H / 2 - 10..H / 2 + 10 {
        for x in W / 2 - 10..W / 2 + 10 {
            let i = ((y * W + x) * 4) as usize;
            sum += (pixels[i] as f32 + pixels[i + 1] as f32 + pixels[i + 2] as f32) / 3.0;
        }
    }
    sum / 400.0
}

#[test]
fn every_class_draws_and_the_glowing_ones_glow_in_the_dark() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no GPU adapter; skipping");
        return;
    };
    let catalog = Catalog::new();
    let mut dark = Scene::default();
    RealPreset::MuseumSpot.apply(&mut dark);
    dark.real.grain = 0.0;
    dark.real.vignette = 0.0;

    let mut lit = Scene::default();
    RealPreset::StudioSoftbox.apply(&mut lit);
    let lit_means: Vec<f32> = (0..material::COUNT).map(|c| render(&device, &queue, &catalog, &lit, c)).collect();
    for (class, m) in lit_means.iter().enumerate() {
        assert!(m.is_finite() && *m > 5.0, "class {class} drew nothing: {m}");
    }
    // Not all the same picture: the classes are told apart.
    let distinct = lit_means.iter().map(|m| (m * 2.0).round() as i32).collect::<std::collections::HashSet<_>>();
    assert!(distinct.len() >= 8, "{lit_means:?}");

    let means: Vec<f32> = (0..material::COUNT).map(|c| render(&device, &queue, &catalog, &dark, c)).collect();
    let solid = means[material::SOLID as usize];
    assert!(means[material::LUMINOUS as usize] > solid + 20.0, "glow {} vs solid {solid}", means[material::LUMINOUS as usize]);
    assert!(means[material::FLUORESCENT as usize] > solid + 3.0, "fluorescent {} vs solid {solid}", means[material::FLUORESCENT as usize]);
}
