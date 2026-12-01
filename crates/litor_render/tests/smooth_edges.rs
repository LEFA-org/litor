//! Smoothed edges: a frame drawn from several samples a pixel.
//!
//! The cut-out frame is the cleanest place to see it. Cleared to an alpha of
//! zero, with an opaque brick on it, a frame drawn one sample a pixel has
//! nothing but alpha 0 and alpha 255 — a pixel is in the brick or it is not.
//! Drawn from four, a pixel on the silhouette is partly covered, and its
//! alpha says by how much.
//!
//! Skips itself when no adapter is available (CI without a GPU).

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, DofParams, Instance, PhotoParams, RealParams, Renderer};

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

/// One brick on a transparent background, no grid, no outlines.
fn cut_out(device: &wgpu::Device, queue: &wgpu::Queue, renderer: &mut Renderer, photo: PhotoParams) -> Vec<u8> {
    let catalog = Catalog::new();
    let brick = catalog.find("3001").expect("a 2 x 4 brick");
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_clear_color(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
    renderer.set_photo(PhotoParams { alpha: 0.0, ..photo });
    renderer.resize(device, W, H);
    let mut identity = [0.0f32; 16];
    for i in 0..4 {
        identity[i * 5] = 1.0;
    }
    let grouped = HashMap::from([(brick, vec![Instance::new(identity, catalog.color(4).linear(), 0)])]);
    renderer.set_instances(device, queue, &catalog, &grouped);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    renderer.render(queue, &mut encoder, camera());
    queue.submit([encoder.finish()]);
    renderer.read_pixels(device, queue).expect("reads back")
}

/// Pixels partly covered: alpha neither 0 nor 255.
fn partial(pixels: &[u8]) -> usize {
    pixels.chunks_exact(4).filter(|p| p[3] != 0 && p[3] != 255).count()
}

fn covered(pixels: &[u8]) -> usize {
    pixels.chunks_exact(4).filter(|p| p[3] != 0).count()
}

#[test]
fn the_sample_count_follows_the_setting_within_what_the_device_can() {
    let Some((device, _queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let most = litor_render::supported_samples(&device, litor_render::DEFAULT_SAMPLES);
    assert!(most >= 1 && most <= litor_render::DEFAULT_SAMPLES);
    // WebGPU guarantees four samples for both formats the frame is drawn in.
    assert_eq!(most, 4, "four samples are guaranteed for Rgba8UnormSrgb and Depth32Float");

    let mut renderer = Renderer::new(&device);
    assert_eq!(renderer.samples(), most, "smooth by default");
    renderer.set_samples(1);
    assert_eq!(renderer.samples(), 1, "off is one sample a pixel");
    renderer.set_samples(litor_render::DEFAULT_SAMPLES);
    assert_eq!(renderer.samples(), most);
    // Asking for more than the device can gives what it can, never an error.
    renderer.set_samples(64);
    assert!(renderer.samples() >= most);
    assert_eq!(Renderer::with_samples(&device, 1).samples(), 1);
}

#[test]
fn smoothing_shades_the_pixels_an_edge_crosses() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let mut sharp = Renderer::with_samples(&device, 1);
    let rough = cut_out(&device, &queue, &mut sharp, PhotoParams::default());
    assert!(covered(&rough) > 1000, "the brick is in the frame");
    assert_eq!(partial(&rough), 0, "one sample a pixel: in the brick or not");

    let mut smooth = Renderer::new(&device);
    let soft = cut_out(&device, &queue, &mut smooth, PhotoParams::default());
    let edge = partial(&soft);
    assert!(edge > 100, "four samples: the silhouette is partly covered pixels, found {edge}");
    // And it is the same brick: the covered area barely moves.
    let (a, b) = (covered(&rough) as f32, covered(&soft) as f32);
    assert!((a - b).abs() / a < 0.08, "{a} against {b}");

    // Turned off on the same renderer, the staircase is back.
    smooth.set_samples(1);
    let again = cut_out(&device, &queue, &mut smooth, PhotoParams::default());
    assert_eq!(partial(&again), 0);
}

#[test]
fn a_finished_frame_is_smoothed_too_and_reads_its_depth() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    // Real Photo's camera half and depth of field both go through the post
    // pass, which reads the multisampled depth.
    let photo = PhotoParams {
        real: RealParams { enabled: true, vignette: 0.2, ..Default::default() },
        dof: DofParams { enabled: true, focus: 190.0, ..Default::default() },
        ..PhotoParams::default()
    };
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = Renderer::new(&device);
    let pixels = cut_out(&device, &queue, &mut renderer, photo);
    renderer.set_samples(1);
    let plain = cut_out(&device, &queue, &mut renderer, photo);
    assert!(pollster::block_on(scope.pop()).is_none(), "no validation error either way");
    assert!(covered(&pixels) > 1000 && covered(&plain) > 1000, "the brick is in both frames");
}

#[test]
fn a_frame_of_another_size_gets_its_own_smoothing() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    // As the part thumbnails draw: into a target of their own, of a size the
    // renderer was never resized to.
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let mut renderer = Renderer::new(&device);
    renderer.resize(&device, W, H);
    let make = |format, usage| {
        device
            .create_texture(&wgpu::TextureDescriptor {
                label: None,
                size: wgpu::Extent3d { width: 64, height: 64, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default())
    };
    let color = make(litor_render::COLOR_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let depth = make(litor_render::DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    renderer.render_into(&queue, &mut encoder, &color, &depth, (64, 64), camera());
    // And back to its own size.
    renderer.render(&queue, &mut encoder, camera());
    queue.submit([encoder.finish()]);
    assert!(pollster::block_on(scope.pop()).is_none(), "no validation error");
    assert!(renderer.memory().targets > 0);
}
