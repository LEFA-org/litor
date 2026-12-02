//! Render single parts of the LDraw library to PNG files, one picture each.
//!
//! `cargo run -p litor_render --example partshot -- OUT_DIR 3001 3020 3023 [--size 512] [--colour 4]`
//!
//! A synthetic, non-private picture of a part: what Litor's own thumbnails
//! draw, larger. Used to check "Find by photo" against a real service
//! without sending anyone's photographs (`crates/litor_ai/examples/live.rs`).

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{Instance, Renderer, thumbnail_camera};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dir = None;
    let mut parts = Vec::new();
    let (mut size, mut colour) = (512u32, 4u16);
    let mut args = std::env::args().skip(1);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--size" => size = args.next().and_then(|v| v.parse().ok()).unwrap_or(size),
            "--colour" => colour = args.next().and_then(|v| v.parse().ok()).unwrap_or(colour),
            _ if dir.is_none() => dir = Some(a),
            _ => parts.push(a),
        }
    }
    let dir = dir.ok_or("usage: partshot OUT_DIR PART... [--size N] [--colour CODE]")?;
    std::fs::create_dir_all(&dir)?;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    let catalog = Catalog::with_default_ldraw();

    let mut renderer = Renderer::new(&device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(true);
    renderer.set_clear_color(wgpu::Color { r: 0.80, g: 0.80, b: 0.78, a: 1.0 });
    renderer.resize(&device, size, size);

    for designation in &parts {
        let Some(id) = catalog.find(designation) else {
            eprintln!("{designation}: not in the library");
            continue;
        };
        let mesh = catalog.mesh(id);
        let mut iter = mesh.vertices.iter().map(|v| Vec3::from(v.position));
        let Some(first) = iter.next() else { continue };
        let (lo, hi) = iter.fold((first, first), |(l, h), p| (l.min(p), h.max(p)));
        let identity = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0_f32];
        let grouped = HashMap::from([(id, vec![Instance::new(identity, catalog.color(colour).linear(), 0)])]);
        renderer.set_instances(&device, &queue, &catalog, &grouped);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("shot") });
        renderer.render(&queue, &mut encoder, thumbnail_camera(lo, hi));
        queue.submit([encoder.finish()]);
        let Some(pixels) = renderer.read_pixels(&device, &queue) else { continue };

        let path = format!("{dir}/{designation}.png");
        let file = std::fs::File::create(&path)?;
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), size, size);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header()?.write_image_data(&pixels)?;
        println!("{designation}  {}  ->  {path}", catalog.description(id));
    }
    Ok(())
}
