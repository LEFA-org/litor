//! A photograph comes out the size it was asked for, with the alpha its
//! backdrop says, on the device exports are drawn on.
//!
//! The export path in the app is this one: a scene, the export device
//! (`litor_render::export`), a frame at the scene's export resolution, read
//! back. What it checks is what a builder would notice first — a picture the
//! wrong size, or a cut-out that is not cut out — and that a frame past the
//! GPU's limits is refused by the check rather than by a panic.
//!
//! Skips itself where there is no GPU.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_photo::{AspectRatio, Backdrop, CameraPreset, ExportSize, Scene, frame_preset};
use litor_render::export::{ExportDevice, GpuError, check_frame, largest_frame};
use litor_render::{CameraView, Instance, Renderer};

fn export_device() -> Option<ExportDevice> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    let info = adapter.get_info();
    let limits = adapter.limits();
    eprintln!(
        "{} ({:?}): max_texture_dimension_2d {}, max_buffer_size {}",
        info.name, info.backend, limits.max_texture_dimension_2d, limits.max_buffer_size
    );
    Some(ExportDevice::new(adapter))
}

/// The demo tower, framed from the front, at `size`; RGBA8 back.
fn photograph(exports: &ExportDevice, scene: &Scene, (w, h): (u32, u32)) -> Result<Vec<u8>, GpuError> {
    let gpu = exports.gpu().expect("an export device");
    let catalog = Catalog::new();
    let workspace = litor_build::demo::tower(&catalog);
    gpu.guarded(|device, queue| {
        let mut renderer = Renderer::new(device);
        renderer.set_show_grid(false);
        renderer.set_show_edges(false);
        renderer.set_show_backdrop(true);
        renderer.set_clear_color(scene.clear_color());
        renderer.resize(device, w, h);
        let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
        let mut bounds: Option<litor_model::Aabb> = None;
        for inst in workspace.model().iter() {
            let size = catalog.size(inst.part).extent();
            let b = inst.aabb(size);
            bounds = Some(bounds.map_or(b, |acc: litor_model::Aabb| acc.union(b)));
            grouped.entry(inst.part).or_default().push(Instance::new(inst.model_matrix(size), catalog.color(inst.color).linear(), 0));
        }
        renderer.set_instances(device, queue, &catalog, &grouped);
        let b = bounds?;
        let (min, max) = (Vec3::from(b.min), Vec3::from(b.max));
        renderer.set_photo(scene.render_params(min, max));
        let (yaw, pitch, distance) = frame_preset(CameraPreset::Front, scene.lens, scene.aspect, min, max);
        let target = (min + max) * 0.5;
        let eye = target + Vec3::new(pitch.cos() * yaw.sin(), pitch.sin(), pitch.cos() * yaw.cos()) * distance;
        let view_proj = glam::camera::rh::proj::directx::perspective(scene.lens.vertical_fov(), w as f32 / h as f32, 4.0, 40_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("output") });
        renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
        queue.submit([encoder.finish()]);
        renderer.read_pixels(device, queue)
    })
}

fn alpha(pixels: &[u8], w: u32, x: u32, y: u32) -> u8 {
    pixels[((y * w + x) * 4 + 3) as usize]
}

#[test]
fn a_photograph_is_the_size_asked_for_with_its_backdrops_alpha() {
    let Some(exports) = export_device() else {
        eprintln!("no wgpu adapter — skipping");
        return;
    };
    let cases = [
        (AspectRatio::Landscape169, ExportSize::Hd720, Backdrop::Transparent),
        (AspectRatio::Portrait45, ExportSize::Uhd4K, Backdrop::Transparent),
        (AspectRatio::Square, ExportSize::Hd1080, Backdrop::InfiniteWhite),
    ];
    for (aspect, export, backdrop) in cases {
        let scene = Scene { aspect, export, backdrop, ..Scene::default() };
        let (w, h) = scene.export_resolution();
        assert_eq!(check_frame(&exports.limits(), w, h), Ok(()), "every preset fits this GPU");
        let pixels = photograph(&exports, &scene, (w, h)).expect("renders");
        let label = format!("{} {} {:?}", aspect.label(), export.label(), backdrop);
        assert_eq!(pixels.len(), (w * h * 4) as usize, "{label}: {w} × {h}, tightly packed");
        let corners = [(0, 0), (w - 1, 0), (0, h - 1), (w - 1, h - 1)].map(|(x, y)| alpha(&pixels, w, x, y));
        let middle = alpha(&pixels, w, w / 2, h / 2);
        if scene.export_has_alpha() {
            assert_eq!(corners, [0; 4], "{label}: the backdrop is see-through");
            assert_eq!(middle, 255, "{label}: the model is not");
        } else {
            assert!(pixels.chunks_exact(4).all(|p| p[3] == 255), "{label}: an opaque backdrop is opaque everywhere");
        }
    }
}

#[test]
fn the_export_device_goes_past_the_windows_limit_and_refuses_past_its_own() {
    let Some(exports) = export_device() else {
        eprintln!("no wgpu adapter — skipping");
        return;
    };
    let limits = exports.limits();
    let window = wgpu::Limits::default().max_texture_dimension_2d;
    // A strip one pixel wider than the window's device allows, on a GPU
    // that can: cheap to draw, and only possible on the export device.
    if limits.max_texture_dimension_2d > window {
        let size = (window + 2, 64);
        let scene = Scene { backdrop: Backdrop::Transparent, ..Scene::default() };
        let pixels = photograph(&exports, &scene, size).expect("renders past the window's limit");
        assert_eq!(pixels.len(), (size.0 * size.1 * 4) as usize);
    }

    // Past the GPU's own: the check says so before anything is drawn …
    let over = limits.max_texture_dimension_2d + 2;
    assert!(check_frame(&limits, over, 64).is_err());
    let (w, h) = largest_frame(&limits, 21, 9);
    assert_eq!(check_frame(&limits, w, h), Ok(()));
    eprintln!("largest 21:9 picture here: {w} × {h}");
    // … and had it been drawn anyway, the device reports it instead of
    // panicking, and is still there for the next render.
    let gpu = exports.gpu().expect("an export device");
    let refused = gpu.guarded(|device, _| {
        let mut renderer = Renderer::new(device);
        renderer.resize(device, over, 64);
        Some(())
    });
    assert!(matches!(refused, Err(GpuError::Failed(_))), "{refused:?}");
    let scene = Scene::default();
    assert!(photograph(&exports, &scene, (64, 64)).is_ok(), "a failed render leaves the device usable");
}
