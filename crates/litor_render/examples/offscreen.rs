//! Render the demo model to a PNG without opening a window.
//!
//! `cargo run -p litor_render --example offscreen -- out.png [width] [height] [scene]`
//!
//! Scenes: `sample` (default — the shipped `.io` build, falling back to the
//! tower when the LDraw library is missing), `tower` (the procedural demo),
//! `studs` (a close-up of two bricks for eyeballing part geometry) and
//! `showcase` (a row of varied real parts, which only works with an LDraw
//! library present).
//!
//! This is the export path of v0.2 §22 in embryo: the same renderer the
//! viewport uses, pointed at an offscreen target and read back. It also makes
//! the viewport reviewable in a terminal-only session.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, LineVertex, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "litor-demo.png".into());
    let width: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1280);
    let height: u32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(800);
    let scene = args.next().unwrap_or_else(|| "sample".into());

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    eprintln!("adapter: {}", adapter.get_info().name);

    let mut catalog = Catalog::with_default_ldraw();
    let workspace = match scene.as_str() {
        "studs" => {
            // Two 2x4 bricks side by side, the view that exposed the stud
            // winding bug.
            let mut w = litor_build::Workspace::new();
            let brick = catalog.find("3001").expect("Brick 2 x 4");
            let step = w.model().first_step();
            for x in [0, 4] {
                w.add_part(
                    &catalog,
                    brick,
                    71,
                    litor_model::Pos::new(x, 0, 0),
                    litor_model::Orientation::IDENTITY,
                    step,
                )?;
            }
            w
        }
        "showcase" => {
            // A row of parts the procedural catalog could never produce. Each
            // is looked up by designation and resolved on demand, so this also
            // exercises the lazy path.
            let mut w = litor_build::Workspace::new();
            let step = w.model().first_step();
            let asked: Vec<String> = std::env::args().skip(5).collect();
            let owned: Vec<(String, u16)> =
                asked.iter().map(|d| (d.clone(), 71u16)).collect();
            let picks: Vec<(&str, u16)> = if owned.is_empty() {
                DEFAULT_PICKS.to_vec()
            } else {
                owned.iter().map(|(d, c)| (d.as_str(), *c)).collect()
            };
            const DEFAULT_PICKS: &[(&str, u16)] = &[
                ("3958", 71),   // Plate 6 x 6
                ("3001", 4),    // Brick 2 x 4
                ("3040b", 14),  // Slope Brick 45 2 x 1
                ("3062b", 2),   // Brick 1 x 1 Round with Hollow Stud
                ("3941", 1),    // Brick 2 x 2 Round
                ("6091", 25),   // Brick 2 x 1 x 1.333 with Curved Top
                ("3700", 72),   // Technic Brick 1 x 2 with Hole
                ("30136", 28),  // Brick 1 x 2 Log
                ("3068b", 15),  // Tile 2 x 2 with Groove
                ("2412b", 0),   // Tile 1 x 2 Grille
            ];
            // Two rows keep the composition from becoming a thin strip.
            let (mut x, mut z, mut column) = (0, 0, 0);
            for (designation, color) in picks {
                let Some(id) = catalog.find(designation) else {
                    eprintln!("{designation}: not in the catalog");
                    continue;
                };
                let size = catalog.size(id);
                match w.add_part(
                    &catalog,
                    id,
                    color,
                    litor_model::Pos::from_cells(x, 0, z),
                    litor_model::Orientation::IDENTITY,
                    step,
                ) {
                    Ok(_) => println!(
                        "  {designation:<8} {:<44} {}x{}x{} cells",
                        catalog.part(id).name,
                        size.w,
                        size.h,
                        size.d
                    ),
                    Err(e) => eprintln!("  {designation}: {e}"),
                }
                x += size.w + 4;
                column += 1;
                if column == 5 {
                    column = 0;
                    x = 0;
                    z = 8;
                }
            }
            w
        }
        "tower" => litor_build::demo::tower(&catalog),
        _ => {
            let sample = litor_build::demo::sample(&catalog);
            eprintln!("scene: {}", sample.status);
            // The sample's own parts are only in the catalog it comes back with.
            if let Some(larger) = sample.catalog {
                catalog = larger;
            }
            sample.workspace
        }
    };
    let analysis = workspace.analyze(&catalog);

    let mut renderer = Renderer::new(&device);
    renderer.resize(&device, width, height);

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

    // Support polygon and the centre-of-mass plumb line, as the app draws them.
    let mut lines = Vec::new();
    let poly = &analysis.support_polygon;
    for i in 0..poly.len() {
        let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
        lines.push(LineVertex::new(Vec3::new(a[0], 0.6, a[1]), [0.35, 0.55, 0.95, 0.9]));
        lines.push(LineVertex::new(Vec3::new(b[0], 0.6, b[1]), [0.35, 0.55, 0.95, 0.9]));
    }
    let com = Vec3::from(analysis.centre_of_mass);
    for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
        lines.push(LineVertex::new(com - axis * 14.0, [0.40, 0.85, 0.55, 1.0]));
        lines.push(LineVertex::new(com + axis * 14.0, [0.40, 0.85, 0.55, 1.0]));
    }
    lines.push(LineVertex::new(com, [0.40, 0.85, 0.55, 0.9]));
    lines.push(LineVertex::new(Vec3::new(com.x, 0.6, com.z), [0.40, 0.85, 0.55, 0.15]));
    renderer.set_overlay(&device, &queue, &lines);

    let b = bounds.expect("the demo model is not empty");
    let (min, max) = (Vec3::from(b.min), Vec3::from(b.max));
    let target = (min + max) * 0.5;
    let extent = (max - min) * 0.5;
    let fov = 0.7f32;
    let aspect = width as f32 / height as f32;
    // Fit width and height separately; a bounding sphere over-shoots badly for
    // anything long and flat.
    let half_fov = (fov * 0.5).tan();
    let distance = (extent.y.max(1.0) / half_fov)
        .max(extent.x.max(extent.z) / (half_fov * aspect))
        + extent.max_element() * 0.5;
    // The close-up looks down on the studs, the view that exposed the bug.
    let (direction, dolly) = match scene.as_str() {
        "studs" => (Vec3::new(0.30, 0.62, 0.95), 0.62),
        "showcase" => (Vec3::new(0.12, 0.55, 1.0), 1.05),
        _ => (Vec3::new(0.72, 0.42, 0.92), 1.0),
    };
    let eye = target + direction.normalize() * distance * dolly;

    let view_proj = glam::camera::rh::proj::directx::perspective(fov, aspect, 4.0, 12_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("offscreen") });
    renderer.render(
        &queue,
        &mut encoder,
        CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) },
    );
    queue.submit([encoder.finish()]);

    let pixels = renderer.read_pixels(&device, &queue).ok_or("readback failed")?;

    let file = std::fs::File::create(&path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)?;

    let stats = renderer.stats();
    println!("wrote {path} ({width}x{height})");
    println!(
        "  geometry            {} · {} of {} parts loaded · {} on the GPU",
        if catalog.has_ldraw() { "LDraw library" } else { "procedural" },
        catalog.resolved_count(),
        catalog.len(),
        renderer.uploaded_parts()
    );
    println!(
        "  {} parts · {} draw calls · {} instances · {} triangles",
        analysis.part_count, stats.draw_calls, stats.instances, stats.triangles
    );
    println!(
        "  {:.1} g · balance {} {:+.1} mm · {} connections",
        analysis.total_weight_g,
        analysis.balance.label(),
        analysis.balance_margin_mm,
        analysis.connections.len()
    );
    Ok(())
}
