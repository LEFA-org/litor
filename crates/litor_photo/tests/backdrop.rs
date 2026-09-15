//! The backdrop must have no visible seam.
//!
//! A seamless sweep is the whole point of the PHOTO backdrop: floor and wall
//! are one sheet of paper, and the horizon dissolves instead of cutting across
//! the frame. Two ways of getting that wrong both shipped once and both were
//! invisible at a glance — the floor ended on a colour the sky never has, and
//! the radial fade drew concentric rings that read as a *floor disc*.
//!
//! They were obvious only after stretching the backdrop's contrast about
//! five-fold, which is what this test does numerically: with no model in the
//! scene the frame is nothing but backdrop, so any step between neighbouring
//! pixels is a seam.

use std::collections::HashMap;

use glam::Vec3;
use litor_photo::{AspectRatio, Backdrop, LightingPreset, Scene};
use litor_render::{CameraView, Renderer};

const W: u32 = 480;
const H: u32 = 320;

/// A backdrop is a very shallow gradient, so a seam need not be large to be
/// visible. One code value of noise is dither; three is a line.
const MAX_STEP: u8 = 2;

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

/// An empty scene, so every pixel is backdrop.
fn render_backdrop(scene: &Scene) -> Option<Vec<u8>> {
    let (device, queue) = gpu()?;

    let mut renderer = Renderer::new(&device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_show_backdrop(true);
    renderer.set_clear_color(scene.clear_color());
    renderer.resize(&device, W, H);
    renderer.set_instances(&device, &queue, &litor_parts::Catalog::new(), &HashMap::new());

    // A subject-sized volume at the origin, framed the way a photo would be.
    let (min, max) = (Vec3::new(-40.0, 0.0, -40.0), Vec3::new(40.0, 220.0, 40.0));
    renderer.set_photo(scene.render_params(min, max));

    let target = (min + max) * 0.5;
    let distance = litor_photo::fit_distance(-0.8, 0.35, scene.lens, scene.aspect, min, max);
    let eye = target + Vec3::new(0.35 * -0.8_f32.signum(), 0.35, 0.9).normalize() * distance;
    let view_proj = glam::camera::rh::proj::directx::perspective(
        scene.lens.vertical_fov(),
        W as f32 / H as f32,
        4.0,
        40_000.0,
    ) * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("backdrop") });
    renderer.render(
        &queue,
        &mut encoder,
        CameraView { view_proj, eye, light_dir: Vec3::Y },
    );
    queue.submit([encoder.finish()]);
    renderer.read_pixels(&device, &queue)
}

fn pixel(pixels: &[u8], x: u32, y: u32) -> [u8; 3] {
    let i = ((y * W + x) * 4) as usize;
    [pixels[i], pixels[i + 1], pixels[i + 2]]
}

fn step(a: [u8; 3], b: [u8; 3]) -> u8 {
    (0..3).map(|k| a[k].abs_diff(b[k])).max().unwrap_or(0)
}

/// The worst row-to-row change, averaged across the row.
///
/// A horizon shows up here and nowhere else: a single row where the whole
/// width shifts at once. Looking at individual pixels would drown it in dither.
fn worst_row_seam(pixels: &[u8]) -> (u32, f32) {
    let mut worst = (0, 0.0);
    for y in 1..H {
        let mean: f32 = (0..W)
            .map(|x| step(pixel(pixels, x, y - 1), pixel(pixels, x, y)) as f32)
            .sum::<f32>()
            / W as f32;
        if mean > worst.1 {
            worst = (y, mean);
        }
    }
    worst
}

fn worst_column_seam(pixels: &[u8]) -> (u32, f32) {
    let mut worst = (0, 0.0);
    for x in 1..W {
        let mean: f32 = (0..H)
            .map(|y| step(pixel(pixels, x - 1, y), pixel(pixels, x, y)) as f32)
            .sum::<f32>()
            / H as f32;
        if mean > worst.1 {
            worst = (x, mean);
        }
    }
    worst
}

#[test]
fn a_white_sweep_has_no_horizon() {
    let Some(pixels) = render_backdrop(&Scene::default()) else {
        eprintln!("no wgpu adapter — skipping");
        return;
    };

    let (row, seam) = worst_row_seam(&pixels);
    assert!(
        seam < MAX_STEP as f32,
        "row {row} steps by {seam:.2} code values across the frame — that is a horizon"
    );

    let (column, seam) = worst_column_seam(&pixels);
    assert!(seam < MAX_STEP as f32, "column {column} steps by {seam:.2}");
}

#[test]
fn every_backdrop_preset_is_seamless() {
    for backdrop in Backdrop::PRESETS {
        if backdrop == Backdrop::Transparent {
            continue; // nothing is drawn, so there is nothing to seam
        }
        let scene = Scene { backdrop, ..Default::default() };
        let Some(pixels) = render_backdrop(&scene) else { return };
        let (row, seam) = worst_row_seam(&pixels);
        assert!(
            seam < MAX_STEP as f32,
            "{}: row {row} steps by {seam:.2}",
            backdrop.label()
        );
    }
}

#[test]
fn a_dark_setup_is_seamless_too() {
    // The dark presets are where a seam shows worst: the eye reads a faint
    // edge against black far more easily than against white.
    let mut scene = Scene {
        backdrop: Backdrop::InfiniteBlack,
        aspect: AspectRatio::Square,
        ..Default::default()
    };
    scene.apply_lighting_preset(LightingPreset::DarkDramatic);

    let Some(pixels) = render_backdrop(&scene) else { return };
    let (row, seam) = worst_row_seam(&pixels);
    assert!(seam < MAX_STEP as f32, "row {row} steps by {seam:.2}");
}

#[test]
fn the_backdrop_still_gradates_rather_than_being_flat() {
    // A seamless backdrop is trivially achieved by making it one flat colour,
    // which is not what is wanted. Check on the preset whose whole purpose is
    // to gradate — a white sweep really is close to uniform, by design.
    let scene = Scene {
        backdrop: Backdrop::Gradient { top: [0.30, 0.33, 0.40], bottom: [0.03, 0.03, 0.05] },
        ..Default::default()
    };
    let Some(pixels) = render_backdrop(&scene) else { return };
    let top = pixel(&pixels, W / 2, 2);
    let bottom = pixel(&pixels, W / 2, H - 3);
    assert!(
        step(top, bottom) >= 20,
        "top {top:?} and bottom {bottom:?} barely differ — the gradient is gone"
    );
}

#[test]
fn dither_stays_sub_visible_on_a_dark_backdrop() {
    // The render target is sRGB-encoded, and its curve is near-vertical at the
    // bottom. Dither added in linear space without accounting for that turns a
    // black sweep into static.
    let scene = Scene { backdrop: Backdrop::InfiniteBlack, ..Default::default() };
    let Some(pixels) = render_backdrop(&scene) else { return };

    let worst = (1..H)
        .flat_map(|y| (0..W).map(move |x| (x, y)))
        .map(|(x, y)| step(pixel(&pixels, x, y - 1), pixel(&pixels, x, y)))
        .max()
        .unwrap_or(0);
    assert!(worst <= 2, "neighbouring pixels differ by {worst} code values");
}
