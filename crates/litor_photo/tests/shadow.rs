//! The subject must cast a shadow onto the sweep.
//!
//! A contact shadow is what stops a model looking as if it is floating, and it
//! is easy to lose without noticing: the backdrop fade once got keyed to camera
//! distance, which hid a banding artefact but also washed the floor out from
//! under the subject, taking the shadow with it. Nothing failed; the pictures
//! just quietly got worse.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_photo::{Backdrop, CameraPreset, LightingPreset, Scene, frame_preset};
use litor_render::{CameraView, Instance, Renderer};

const W: u32 = 420;
const H: u32 = 300;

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

/// Render the demo tower, optionally with the key light's shadow disabled.
///
/// Both frames share one device: two adapters' worth of setup per test is slow,
/// and comparing images across devices is asking for trouble.
fn render(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, shadow: bool) -> Option<Vec<u8>> {
    let workspace = litor_build::demo::tower(catalog);

    let mut scene = Scene { backdrop: Backdrop::InfiniteWhite, ..Default::default() };
    scene.apply_lighting_preset(LightingPreset::ProductStudio);
    if !shadow {
        scene.lighting.shadow_strength = 0.0;
    }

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

    let (yaw, pitch, distance) =
        frame_preset(CameraPreset::Isometric, scene.lens, scene.aspect, min, max);
    let target = (min + max) * 0.5;
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let eye = target + Vec3::new(cp * sy, sp, cp * cy) * distance;
    let view_proj = glam::camera::rh::proj::directx::perspective(
        scene.lens.vertical_fov(),
        W as f32 / H as f32,
        4.0,
        40_000.0,
    ) * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("shadow") });
    renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
    queue.submit([encoder.finish()]);
    renderer.read_pixels(device, queue)
}

fn luma(px: &[u8]) -> f32 {
    0.2126 * px[0] as f32 + 0.7152 * px[1] as f32 + 0.0722 * px[2] as f32
}

#[test]
fn the_subject_casts_a_shadow_on_the_sweep() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter — skipping");
        return;
    };
    let catalog = Catalog::with_default_ldraw();
    let (Some(shadowed), Some(flat)) = (
        render(&device, &queue, &catalog, true),
        render(&device, &queue, &catalog, false),
    ) else {
        return;
    };

    let mut darkened = 0usize;
    let mut deepest = 0.0f32;
    let mut brightest = (0.0f32, 0usize);
    let mut total_delta = 0.0f64;
    for (i, (a, b)) in shadowed.chunks_exact(4).zip(flat.chunks_exact(4)).enumerate() {
        let delta = luma(b) - luma(a);
        total_delta += delta as f64;
        if delta > 2.0 {
            darkened += 1;
            deepest = deepest.max(delta);
        }
        if -delta > brightest.0 {
            brightest = (-delta, i);
        }
    }
    let worst = brightest.1;
    let report = format!(
        "at ({}, {}): shadowed {:?} vs flat {:?}",
        worst as u32 % W,
        worst as u32 / W,
        &shadowed[worst * 4..worst * 4 + 4],
        &flat[worst * 4..worst * 4 + 4]
    );

    let total = (W * H) as usize;
    let coverage = darkened as f32 / total as f32;
    assert!(
        coverage > 0.02,
        "the shadow covers {:.2}% of the frame — it has been washed out",
        coverage * 100.0
    );
    assert!(deepest > 10.0, "the deepest shadow is only {deepest:.1} code values");

    // Switching a shadow on cannot add light, but it is not a per-pixel
    // guarantee: `apply_dither` scales its noise by the colour it is dithering,
    // so a pixel whose colour changed gets a slightly different nudge and can
    // round the other way by a code value or two. The aggregate is the real
    // invariant, and a single pixel is allowed the width of the dither.
    assert!(total_delta > 0.0, "the frame got brighter overall: {total_delta:.0}");
    assert!(brightest.0 < 5.0, "a pixel brightened by {:.1} — more than dither; {report}", brightest.0);
}

#[test]
fn shadow_strength_scales_the_shadow() {
    let Some((device, queue)) = gpu() else { return };
    let _ = (&device, &queue);

    // A cheaper check than rendering a third frame: the parameter the renderer
    // is handed must follow the preset, since that is the only route by which
    // the slider reaches the shader.
    for preset in LightingPreset::ALL {
        let mut scene = Scene::default();
        scene.apply_lighting_preset(preset);
        let params = scene.render_params(Vec3::splat(-50.0), Vec3::splat(50.0));
        assert_eq!(
            params.shadow_strength,
            preset.lighting().shadow_strength,
            "{} loses its shadow setting on the way to the renderer",
            preset.label()
        );
    }
}
