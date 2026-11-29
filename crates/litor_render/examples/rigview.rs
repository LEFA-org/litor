//! Look at the rig. Renders the sample four ways into one PNG:
//!   top-left  pieces, each its own colour
//!   top-right the author's submodels, each its own colour
//!   bottom    the two biggest pieces after the root, lit up against grey
//! and, with a piece name as the second argument, that piece alone lit up
//! from four sides.
//!
//! `cargo run -p litor_render --example rigview -- out.png [piece name]`

use std::collections::HashMap;

use glam::Vec3;
use litor_build::rig::SegmentId;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, LineVertex, Renderer};

/// How a panel colours one placed part.
type Paint<'a> = Box<dyn Fn(&litor_model::PartInstance) -> [f32; 4] + 'a>;
/// A panel: its label, its paint, and the direction it is seen from.
type Panel<'a> = (String, Paint<'a>, Vec3);

fn hue(i: u32) -> [f32; 4] {
    let h = (i as f32 * 0.618_034) % 1.0 * 6.0;
    let (s, v) = (0.7, 0.95);
    let f = h - h.floor();
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - s * f), v * (1.0 - s * (1.0 - f)));
    let [r, g, b] = match h.floor() as i32 % 6 {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    };
    [r.powf(2.2), g.powf(2.2), b.powf(2.2), 1.0]
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "rig.png".into());
    let focus = args.next();
    let (tile, cols) = (900u32, 2u32);

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;

    let catalog = Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let workspace = sample.workspace;
    let model = workspace.model();
    let rig = workspace.rig(&catalog);

    let mut bounds: Option<litor_model::Aabb> = None;
    for inst in model.iter() {
        let b = inst.aabb(catalog.size(inst.part).extent());
        bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
    }
    let b = bounds.expect("not empty");
    let (min, max) = (Vec3::from(b.min), Vec3::from(b.max));
    let target = (min + max) * 0.5;
    let extent = (max - min) * 0.5;

    let mut renderer = Renderer::new(&device);
    renderer.resize(&device, tile, tile);
    renderer.set_show_grid(false);

    let piece_rank: HashMap<SegmentId, usize> = {
        let mut segs: Vec<_> = rig.segments.iter().collect();
        segs.sort_by_key(|s| std::cmp::Reverse(s.parts.len()));
        segs.iter().enumerate().map(|(i, s)| (s.id, i)).collect()
    };

    // Which colour each part gets in each panel.
    // `sub:12,13` lights the author's assemblies 12 and 13 (a different
    // colour each); a piece name lights that piece.
    let focus_subs: Vec<u32> = focus
        .as_deref()
        .and_then(|f| f.strip_prefix("sub:"))
        .map(|list| list.split(',').filter_map(|n| n.parse().ok()).collect())
        .unwrap_or_default();
    let focus_seg = focus.as_deref().filter(|f| !f.starts_with("sub:")).and_then(|name| {
        rig.segments.iter().filter(|s| s.name == name).max_by_key(|s| s.parts.len()).map(|s| s.id)
    });
    let panels: Vec<Panel<'_>> = if focus_seg.is_some() || !focus_subs.is_empty() {
        let dirs = [Vec3::new(0.72, 0.42, 0.92), Vec3::new(-0.72, 0.42, 0.92), Vec3::new(0.0, 0.3, -1.0), Vec3::new(1.0, 0.2, 0.0)];
        let rig = &rig;
        let subs = &focus_subs;
        dirs.iter().map(|d| {
            let f: Paint<'_> = Box::new(move |inst| {
                if let Some(k) = subs.iter().position(|s| *s == inst.submodel.0) {
                    hue(k as u32 * 3 + 1)
                } else if focus_seg.is_some() && rig.segment_of(inst.id) == focus_seg {
                    [1.0, 0.25, 0.02, 1.0]
                } else {
                    [0.18, 0.18, 0.2, 1.0]
                }
            });
            (format!("focus {}", focus.as_deref().unwrap_or("")), f, *d)
        }).collect()
    } else {
        let by_piece = |inst: &litor_model::PartInstance| hue(rig.segment_of(inst.id).map_or(0, |s| s.0));
        vec![
            ("pieces".into(), Box::new(by_piece) as Paint<'_>, Vec3::new(0.72, 0.42, 0.92)),
            ("submodels".into(), Box::new(|inst| hue(inst.submodel.0 * 7 + 3)), Vec3::new(0.72, 0.42, 0.92)),
            ("pieces from the front".into(), Box::new(by_piece), Vec3::new(0.0, 0.3, -1.0)),
            ("pieces from the side".into(), Box::new(by_piece), Vec3::new(1.0, 0.25, 0.0)),
        ]
    };

    let rows = (panels.len() as u32).div_ceil(cols);
    let (width, height) = (tile * cols, tile * rows);
    let mut sheet = vec![0u8; (width * height * 4) as usize];

    for (n, (label, color_of, dir)) in panels.iter().enumerate() {
        let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
        for inst in model.iter() {
            let size = catalog.size(inst.part).extent();
            grouped.entry(inst.part).or_default().push(Instance::new(inst.model_matrix(size), color_of(inst), 0));
        }
        renderer.set_instances(&device, &queue, &catalog, &grouped);
        // Joint pivots.
        let mut lines = Vec::new();
        for j in &rig.joints {
            let c = [1.0, 0.9, 0.1, 1.0];
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                lines.push(LineVertex::new(j.pivot - axis * 6.0, c));
                lines.push(LineVertex::new(j.pivot + axis * 6.0, c));
            }
        }
        renderer.set_overlay(&device, &queue, &lines);

        let fov = 0.7f32;
        let half_fov = (fov * 0.5).tan();
        let distance = (extent.max_element() / half_fov) + extent.max_element() * 0.3;
        let eye = target + dir.normalize() * distance;
        let view_proj = glam::camera::rh::proj::directx::perspective(fov, 1.0, 4.0, 20_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("rigview") });
        renderer.render(&queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) });
        queue.submit([encoder.finish()]);
        let pixels = renderer.read_pixels(&device, &queue).ok_or("readback failed")?;
        let (cx, cy) = ((n as u32 % cols) * tile, (n as u32 / cols) * tile);
        for y in 0..tile {
            let src = ((y * tile) * 4) as usize;
            let dst = (((cy + y) * width + cx) * 4) as usize;
            sheet[dst..dst + (tile * 4) as usize].copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
        }
        eprintln!("panel {n}: {label}");
    }

    let file = std::fs::File::create(&path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&sheet)?;
    println!("wrote {path}");

    // The legend: piece rank -> name, size, colour index.
    let mut segs: Vec<_> = rig.segments.iter().filter(|s| s.parts.len() >= 10).collect();
    segs.sort_by_key(|s| std::cmp::Reverse(s.parts.len()));
    for s in segs {
        println!("  piece #{:<3} {:<32} {:>4} parts  colour index {}", piece_rank[&s.id], s.name, s.parts.len(), s.id.0);
    }
    Ok(())
}
