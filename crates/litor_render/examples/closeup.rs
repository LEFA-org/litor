//! A close-up of the model in its own colours, aimed at one part.
//!
//! `cargo run -p litor_render --example closeup -- out.png <part id> [radius] [dx dy dz]`
//!
//! Four panels from four directions, so a part hidden from one side shows
//! from another. The part asked for is outlined in the selection colour.
use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "closeup.png".into());
    let want = args.next().and_then(|s| s.parse::<u64>().ok()).map(litor_model::PartInstanceId);
    let radius: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(120.0);
    let tile = 800u32;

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
    // `LITOR_PIECES=1` paints by rig piece instead of by part colour.
    let by_piece = std::env::var("LITOR_PIECES").is_ok();
    // `LITOR_FOCUS_PIECES=53,54` lights those pieces and greys the rest.
    let focus_pieces: Vec<u32> = std::env::var("LITOR_FOCUS_PIECES")
        .ok()
        .map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect())
        .unwrap_or_default();
    let rig = by_piece.then(|| workspace.rig(&catalog));
    let hue = |i: u32| {
        let h = (i as f32 * 0.618_034) % 1.0 * 6.0;
        let (s, v) = (0.75, 0.95);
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
    };

    let at: Vec<f32> = std::env::var("LITOR_AT")
        .ok()
        .map(|v| v.split(',').filter_map(|n| n.trim().parse().ok()).collect())
        .unwrap_or_default();
    let target = if at.len() == 3 {
        Vec3::new(at[0], at[1], at[2])
    } else {
        match want {
        Some(id) => {
            let i = model.get(id).ok_or("no such part")?;
            let mesh = catalog.mesh(i.part);
            let (lo, hi) = mesh.bounds();
            let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
            println!("aiming at {} #{}", catalog.description(i.part), id.0);
            m.transform_point3((Vec3::from(lo) + Vec3::from(hi)) * 0.5)
        }
        None => Vec3::ZERO,
        }
    };

    let mut renderer = Renderer::new(&device);
    renderer.resize(&device, tile, tile);
    renderer.set_show_grid(false);

    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    for inst in model.iter() {
        let size = catalog.size(inst.part).extent();
        // Only what is near, so the camera is not inside the rest of the model.
        let mesh = catalog.mesh(inst.part);
        let (lo, hi) = mesh.bounds();
        let m = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
        let c = m.transform_point3((Vec3::from(lo) + Vec3::from(hi)) * 0.5);
        if c.distance(target) > radius * 2.5 {
            continue;
        }
        let flags = if Some(inst.id) == want { 1 } else { 0 };
        let color = match &rig {
            Some(rig) => {
                let seg = rig.segment_of(inst.id).map_or(0, |s| s.0);
                if focus_pieces.is_empty() {
                    hue(seg)
                } else if let Some(k) = focus_pieces.iter().position(|p| *p == seg) {
                    hue(k as u32 * 5 + 1)
                } else {
                    [0.06, 0.06, 0.07, 1.0]
                }
            }
            None => catalog.color(inst.color).linear(),
        };
        grouped.entry(inst.part).or_default().push(Instance::new(inst.model_matrix(size), color, flags));
    }
    renderer.set_instances(&device, &queue, &catalog, &grouped);

    let dirs = [
        Vec3::new(0.72, 0.42, 0.92),
        Vec3::new(-0.72, 0.42, 0.92),
        Vec3::new(0.72, 0.42, -0.92),
        Vec3::new(-0.2, 0.95, 0.2),
    ];
    let (width, height) = (tile * 2, tile * 2);
    let mut sheet = vec![0u8; (width * height * 4) as usize];
    for (n, dir) in dirs.iter().enumerate() {
        let eye = target + dir.normalize() * radius;
        let view_proj = glam::camera::rh::proj::directx::perspective(0.7, 1.0, 1.0, 20_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("closeup") });
        renderer.render(&queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) });
        queue.submit([encoder.finish()]);
        let pixels = renderer.read_pixels(&device, &queue).ok_or("readback failed")?;
        let (cx, cy) = ((n as u32 % 2) * tile, (n as u32 / 2) * tile);
        for y in 0..tile {
            let src = ((y * tile) * 4) as usize;
            let dst = (((cy + y) * width + cx) * 4) as usize;
            sheet[dst..dst + (tile * 4) as usize].copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
        }
    }
    let file = std::fs::File::create(&path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&sheet)?;
    println!("wrote {path}");
    Ok(())
}
