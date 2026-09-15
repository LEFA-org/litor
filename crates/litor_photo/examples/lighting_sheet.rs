//! Render the demo model under every lighting preset.
//!
//! `cargo run --release -p litor_photo --example lighting_sheet -- out.png`
//!
//! The presets of v0.2 §22 are the whole product argument for PHOTO: a creator
//! should get a good photograph by picking one, not by learning a renderer. The
//! only way to know whether they do is to look at them side by side.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_photo::{AspectRatio, Backdrop, CameraPreset, LightingPreset, Scene, frame_preset};
use litor_render::{CameraView, Instance, Renderer};

const COLUMNS: u32 = 3;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "lighting.png".into());
    // A bigger cell when you need to judge a shadow rather than compare six.
    let cell_w: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(440);
    let cell_h = (cell_w as f32 * 9.0 / 16.0).round() as u32 & !1;
    // Name a preset to render just that one, large.
    let only: Option<String> = args.next().map(|a| a.to_lowercase());

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;

    let catalog = Catalog::with_default_ldraw();
    let workspace = litor_build::demo::tower(&catalog);

    let mut renderer = Renderer::new(&device);
    renderer.set_show_grid(false);
    renderer.set_show_backdrop(true);
    renderer.set_show_edges(false);
    renderer.resize(&device, cell_w, cell_h);

    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    let mut bounds: Option<litor_model::Aabb> = None;
    for inst in workspace.model().iter() {
        let size = catalog.size(inst.part).extent();
        let b = inst.aabb(size);
        bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
        grouped.entry(inst.part).or_default().push(Instance::new(
            inst.model_matrix(size),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    renderer.set_instances(&device, &queue, &catalog, &grouped);

    let b = bounds.ok_or("the demo model is empty")?;
    let (min, max) = (Vec3::from(b.min), Vec3::from(b.max));

    let presets: Vec<LightingPreset> = LightingPreset::ALL
        .into_iter()
        .filter(|p| {
            only.as_ref()
                .is_none_or(|want| p.label().to_lowercase().contains(want))
        })
        .collect();
    if presets.is_empty() {
        return Err("no lighting preset matched".into());
    }
    let columns = COLUMNS.min(presets.len() as u32);
    let rows = (presets.len() as u32).div_ceil(columns);
    let (sheet_w, sheet_h) = (cell_w * columns, cell_h * rows);
    let mut sheet = vec![0u8; (sheet_w * sheet_h * 4) as usize];

    for (index, preset) in presets.iter().copied().enumerate() {
        let mut scene = Scene::default();
        scene.apply_lighting_preset(preset);
        scene.aspect = AspectRatio::Landscape169;
        // A white sweep flatters most setups; the dark one gets a dark sweep,
        // as a photographer would swap the paper rather than fight the light.
        scene.backdrop = match preset {
            LightingPreset::DarkDramatic => Backdrop::InfiniteBlack,
            _ => Backdrop::InfiniteWhite,
        };

        renderer.set_photo(scene.render_params(min, max));
        renderer.set_clear_color(scene.clear_color());

        let (yaw, pitch, distance) =
            frame_preset(CameraPreset::Isometric, scene.lens, scene.aspect, min, max);
        let target = (min + max) * 0.5;
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let eye = target + Vec3::new(cp * sy, sp, cp * cy) * distance;

        let view_proj = glam::camera::rh::proj::directx::perspective(
            scene.lens.vertical_fov(),
            cell_w as f32 / cell_h as f32,
            4.0,
            40_000.0,
        ) * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("cell") });
        renderer.render(
            &queue,
            &mut encoder,
            CameraView { view_proj, eye, light_dir: Vec3::Y },
        );
        queue.submit([encoder.finish()]);

        let Some(pixels) = renderer.read_pixels(&device, &queue) else { continue };
        let (col, row_index) = (index as u32 % columns, index as u32 / columns);
        for row in 0..cell_h {
            let src = (row * cell_w * 4) as usize;
            let dst = (((row_index * cell_h + row) * sheet_w + col * cell_w) * 4) as usize;
            sheet[dst..dst + (cell_w * 4) as usize]
                .copy_from_slice(&pixels[src..src + (cell_w * 4) as usize]);
        }
        println!("{:>2}  {}", index + 1, preset.label());
    }

    let file = std::fs::File::create(&path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), sheet_w, sheet_h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&sheet)?;

    println!("\nwrote {path} ({sheet_w}x{sheet_h})");
    Ok(())
}
