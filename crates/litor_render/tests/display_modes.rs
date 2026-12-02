//! Display modes: the same instances drawn solid, as outlines, or see-through.
//!
//! Told apart by alpha on a cut-out frame — cleared to alpha 0, one brick on
//! it, no grid. Solid, every covered pixel is opaque. Wireframe covers only
//! the lines. X-ray covers the whole silhouette, faintly, and a part with a
//! highlight flag stays as solid as it was.
//!
//! Skips itself when no adapter is available (CI without a GPU).

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, DisplayMode, FLAG_SELECTED, Instance, PhotoParams, Renderer};

const W: u32 = 200;
const H: u32 = 150;

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

fn camera() -> CameraView {
    let eye = Vec3::new(120.0, 90.0, 150.0);
    let target = Vec3::new(0.0, 12.0, 0.0);
    let view_proj = glam::camera::rh::proj::directx::perspective(0.7, W as f32 / H as f32, 4.0, 4000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    CameraView { view_proj, eye, light_dir: Vec3::Y }
}

fn identity() -> [f32; 16] {
    let mut m = [0.0f32; 16];
    for i in 0..4 {
        m[i * 5] = 1.0;
    }
    m
}

/// One red brick, flagged as asked, drawn in `mode` with outlines `edges`.
fn frame(device: &wgpu::Device, queue: &wgpu::Queue, mode: DisplayMode, edges: bool, flags: u32) -> Vec<u8> {
    let catalog = Catalog::new();
    let brick = catalog.find("3001").expect("a 2 x 4 brick");
    let mut renderer = Renderer::new(device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(edges);
    renderer.set_display_mode(mode);
    renderer.set_clear_color(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
    renderer.set_photo(PhotoParams { alpha: 0.0, shadow_strength: 0.0, ..Default::default() });
    renderer.resize(device, W, H);
    let grouped = HashMap::from([(brick, vec![Instance::new(identity(), catalog.color(4).linear(), flags)])]);
    renderer.set_instances(device, queue, &catalog, &grouped);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    renderer.render(queue, &mut encoder, camera());
    queue.submit([encoder.finish()]);
    renderer.read_pixels(device, queue).expect("reads back")
}

fn covered(pixels: &[u8]) -> usize {
    pixels.chunks_exact(4).filter(|p| p[3] != 0).count()
}

fn opaque(pixels: &[u8]) -> usize {
    pixels.chunks_exact(4).filter(|p| p[3] == 255).count()
}

#[test]
fn shaded_is_solid_wireframe_is_lines_and_xray_is_faint() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let shaded = frame(&device, &queue, DisplayMode::Shaded, false, 0);
    let solid = covered(&shaded);
    assert!(solid > 1000, "the brick is in the frame");
    assert!(opaque(&shaded) * 10 > solid * 9, "solid: nearly every covered pixel is opaque");

    // Wireframe: the outlines, and nothing between them — even with the
    // outlines setting off, which it overrides.
    let wire = frame(&device, &queue, DisplayMode::Wireframe, false, 0);
    let lines = covered(&wire);
    assert!(lines > 60, "the outlines are drawn though outlines are off, found {lines}");
    assert!(lines * 2 < solid, "and only they: {lines} pixels against {solid} solid");

    // X-ray: the whole silhouette is covered, and almost none of it opaque.
    let xray = frame(&device, &queue, DisplayMode::XRay, false, 0);
    let seen = covered(&xray);
    assert!(seen * 10 > solid * 8, "the faint surface covers the brick: {seen} of {solid}");
    assert!(opaque(&xray) * 4 < seen, "and is see-through, not solid: {} of {seen} opaque", opaque(&xray));
    assert!(opaque(&xray) < opaque(&shaded) / 3);
}

#[test]
fn a_selected_part_stays_solid_in_xray_and_lit_in_wireframe() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let plain = frame(&device, &queue, DisplayMode::XRay, true, 0);
    let picked = frame(&device, &queue, DisplayMode::XRay, true, FLAG_SELECTED);
    assert!(opaque(&picked) > opaque(&plain) * 3, "selected: {} opaque, not: {}", opaque(&picked), opaque(&plain));
    assert!(opaque(&picked) * 10 > covered(&picked) * 8, "a selected part is solid in X-ray");

    // Wireframe lines of a selected part are the selection's blue.
    let wire = frame(&device, &queue, DisplayMode::Wireframe, true, FLAG_SELECTED);
    let blue = wire.chunks_exact(4).filter(|p| p[3] > 128 && p[2] > p[0].saturating_add(60)).count();
    assert!(blue > 30, "found {blue} blue line pixels");
}

#[test]
fn the_mode_is_there_to_read_back_and_defaults_to_shaded() {
    let Some((device, _queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let mut renderer = Renderer::new(&device);
    assert_eq!(renderer.display_mode(), DisplayMode::Shaded);
    renderer.set_display_mode(DisplayMode::XRay);
    assert_eq!(renderer.display_mode(), DisplayMode::XRay);
}

#[test]
fn every_mode_draws_with_and_without_smoothing() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    // The pipelines are made again when the sample count changes; a mode's
    // must come back with it.
    let catalog = Catalog::new();
    let brick = catalog.find("3001").expect("a 2 x 4 brick");
    let mut renderer = Renderer::new(&device);
    renderer.set_show_grid(false);
    renderer.resize(&device, W, H);
    let grouped = HashMap::from([(brick, vec![Instance::new(identity(), catalog.color(4).linear(), FLAG_SELECTED)])]);
    renderer.set_instances(&device, &queue, &catalog, &grouped);
    for samples in [1, 4, 1] {
        renderer.set_samples(samples);
        for mode in [DisplayMode::Shaded, DisplayMode::Wireframe, DisplayMode::XRay] {
            renderer.set_display_mode(mode);
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            renderer.render(&queue, &mut encoder, camera());
            queue.submit([encoder.finish()]);
            let pixels = renderer.read_pixels(&device, &queue).expect("reads back");
            assert_eq!(pixels.len(), (W * H * 4) as usize);
            assert!(pixels.chunks_exact(4).any(|p| p[3] != 0 || p[0] != p[2]), "{mode:?} at {samples}x drew something");
        }
    }
}
