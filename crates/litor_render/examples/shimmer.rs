//! Render a transparent brick resting on an opaque one, and write it out.
//!
//! `cargo run --release -p litor_render --example shimmer -- out.png`

use std::collections::HashMap;

use glam::Vec3;
use litor_build::Workspace;
use litor_model::{Orientation, Pos};
use litor_render::{CameraView, Instance, Renderer};

const W: u32 = 900;
const H: u32 = 600;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::args().nth(1).unwrap_or_else(|| "shimmer.png".into());
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&Default::default()))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;

    let catalog = litor_parts::Catalog::with_default_ldraw();
    println!("catalog: {}", if catalog.has_ldraw() { "LDraw" } else { "procedural" });
    let brick = catalog.find("3001").expect("Brick 2 x 4");

    let mut w = Workspace::new();
    let step = w.model().first_step();
    w.add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, step)?;
    // Trans Green, directly on top.
    w.add_part(&catalog, brick, 34, Pos::new(0, 24, 0), Orientation::IDENTITY, step)?;

    let mut renderer = Renderer::new(&device);
    renderer.set_show_edges(true);
    renderer.set_show_grid(true);
    renderer.resize(&device, W, H);

    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    for inst in w.model().iter() {
        let extent = catalog.size(inst.part).extent();
        grouped.entry(inst.part).or_default().push(Instance::new(
            inst.model_matrix(extent),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    renderer.set_instances(&device, &queue, &catalog, &grouped);

    // The app also draws a ghost of the part under the cursor. When that lands
    // on top of a part already placed, two nearly-coincident transparent
    // copies of the same mesh are blended together.
    let ghost_offset: i32 = std::env::args()
        .find_map(|a| a.strip_prefix("--ghost=").and_then(|v| v.parse().ok()))
        .unwrap_or(0);
    if std::env::args().any(|a| a.starts_with("--ghost")) {
        let extent = catalog.size(brick).extent();
        let probe = litor_model::PartInstance::on_grid(
            litor_model::PartInstanceId(u64::MAX),
            brick,
            34,
            Pos::new(ghost_offset, 24, ghost_offset),
            Orientation::IDENTITY,
            step,
        );
        let mut color = catalog.color(34).linear();
        color[3] = 0.55;
        renderer.set_ghosts(
            &device,
            &queue,
            &catalog,
            &[(brick, Instance::new(probe.model_matrix(extent), color, 0))],
        );
    }

    let zoom: f32 = std::env::args()
        .nth(2)
        .and_then(|s| s.parse().ok())
        .unwrap_or(1.0);
    // Eye direction from the arguments, so the same scene can be looked at
    // from the angle a bug was reported at.
    let top: f32 = std::env::args()
        .find_map(|a| a.strip_prefix("--top=").and_then(|v| v.parse().ok()))
        .unwrap_or(0.0);
    let base = Vec3::new(60.0, 120.0, 130.0).normalize();
    let above = Vec3::new(0.35, 1.0, 0.45).normalize();
    let eye = base.lerp(above, top).normalize() * 190.0 * zoom;
    let target = Vec3::new(0.0, 20.0, 0.0);
    let view_proj =
        glam::camera::rh::proj::directx::perspective(0.7, W as f32 / H as f32, 4.0, 4000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder = device.create_command_encoder(&Default::default());
    renderer.render(
        &queue,
        &mut encoder,
        CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) },
    );
    queue.submit([encoder.finish()]);

    let pixels = renderer.read_pixels(&device, &queue).expect("readback");
    let file = std::fs::File::create(&out)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), W, H);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&pixels)?;
    println!("wrote {out}");
    Ok(())
}
