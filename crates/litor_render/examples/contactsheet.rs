//! Render part thumbnails to a contact sheet.
//!
//! `cargo run --release -p litor_render --example contactsheet -- out.png [query]`
//!
//! The browser draws each part into its own small texture and hands it to the
//! UI, which is not something you can inspect without screenshotting the app.
//! This drives exactly the same path — same camera, same size, same pipelines —
//! and writes the result to a file instead.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{Instance, Renderer, thumbnail_camera};

/// Matches the browser.
const CELL: u32 = 128;
const COLUMNS: u32 = 8;
const ROWS: u32 = 5;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "contactsheet.png".into());
    let query = args.next().unwrap_or_default().to_lowercase();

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
    // The browser's own ranking, so the sheet shows what the browser shows.
    let (hits, total) = catalog.search(&query, None, (COLUMNS * ROWS) as usize);
    let picks: Vec<_> = hits
        .into_iter()
        .map(|id| {
            (
                id,
                catalog.designation(id).to_owned(),
                catalog.description(id).to_owned(),
            )
        })
        .collect();
    println!("{} of {total} matches\n", picks.len());
    if picks.is_empty() {
        return Err("no parts matched".into());
    }

    let mut renderer = Renderer::new(&device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(true);
    // Opaque here, unlike the browser: a PNG has no row behind it to blend with.
    renderer.set_clear_color(wgpu::Color { r: 0.022, g: 0.024, b: 0.028, a: 1.0 });
    renderer.resize(&device, CELL, CELL);

    let (sheet_w, sheet_h) = (CELL * COLUMNS, CELL * ROWS);
    let mut sheet = vec![0u8; (sheet_w * sheet_h * 4) as usize];

    for (index, (id, designation, description)) in picks.iter().enumerate() {
        let mesh = catalog.mesh(*id);
        let mut iter = mesh.vertices.iter().map(|v| Vec3::from(v.position));
        let Some(first) = iter.next() else { continue };
        let (lo, hi) = iter.fold((first, first), |(l, h), p| (l.min(p), h.max(p)));

        let identity = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0_f32,
        ];
        let grouped = HashMap::from([(
            *id,
            vec![Instance::new(identity, catalog.color(71).linear(), 0)],
        )]);
        renderer.set_instances(&device, &queue, &catalog, &grouped);

        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("cell") });
        renderer.render(&queue, &mut encoder, thumbnail_camera(lo, hi));
        queue.submit([encoder.finish()]);

        let Some(pixels) = renderer.read_pixels(&device, &queue) else { continue };
        let (cx, cy) = (index as u32 % COLUMNS, index as u32 / COLUMNS);
        for row in 0..CELL {
            let src = (row * CELL * 4) as usize;
            let dst = (((cy * CELL + row) * sheet_w + cx * CELL) * 4) as usize;
            sheet[dst..dst + (CELL * 4) as usize]
                .copy_from_slice(&pixels[src..src + (CELL * 4) as usize]);
        }
        println!("{:>3}  {designation:<10} {description}", index + 1);
    }

    let file = std::fs::File::create(&path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), sheet_w, sheet_h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&sheet)?;

    println!("\nwrote {path} ({sheet_w}x{sheet_h}) — {} parts", picks.len());
    Ok(())
}
