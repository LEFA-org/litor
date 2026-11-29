//! Turn one joint and look at it. The only way to judge a pivot and an axis.
//!
//! `cargo run -p litor_render --example posed -- out.png <part id> <axis 0|1|2> [deg ...]`
//!
//! The joint is whichever one has that part as one of its two halves; the axis
//! is the slider index — for a ball 0 is Tilt, 1 Swing, 2 Twist. One panel per
//! angle, the moving piece lit up against grey, so a pivot in the wrong place
//! shows as the piece swinging away from where it is attached.
use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, LineVertex, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "posed.png".into());
    let want = args.next().and_then(|s| s.parse::<u64>().ok()).unwrap_or(217);
    let axis_index: usize = args.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut degrees: Vec<f32> = args.filter_map(|s| s.parse().ok()).collect();
    if degrees.is_empty() {
        degrees = vec![0.0, 20.0, 40.0, -40.0];
    }
    let (tile, cols) = (760u32, 2u32);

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
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let workspace = sample.workspace;
    let model = workspace.model();
    let rig = workspace.rig(&catalog);
    let part = litor_model::PartInstanceId(want);
    let joint = rig
        .joints
        .iter()
        .find(|j| j.parts.0 == part || j.parts.1 == part)
        .ok_or("no joint holds that part")?;
    let moving: std::collections::HashSet<_> = rig.moved_by(joint.id).into_iter().collect();
    eprintln!(
        "joint {:?} {} pivot {:?} axis {:?} — moves {} parts",
        joint.id,
        joint.port.label(),
        joint.pivot,
        joint.axis,
        moving.len()
    );

    // Framed on the joint, not on the model: a shoulder is 30 LDU across and
    // the model is 1,400.
    let target = joint.pivot;
    // `LITOR_RADIUS` how much of the model to take in, `LITOR_EYE=x,y,z` from
    // where.
    let radius: f32 =
        std::env::var("LITOR_RADIUS").ok().and_then(|v| v.parse().ok()).unwrap_or(200.0);

    let mut renderer = Renderer::new(&device);
    renderer.resize(&device, tile, tile);
    renderer.set_show_grid(false);

    let rows = (degrees.len() as u32).div_ceil(cols);
    let (width, height) = (tile * cols, tile * rows);
    let mut sheet = vec![0u8; (width * height * 4) as usize];

    for (n, deg) in degrees.iter().enumerate() {
        let mut pose = litor_build::rig::Pose::default();
        let mut angles = [0.0f32; 3];
        angles[axis_index] = deg.to_radians();
        pose.set(joint, angles);
        let posed = litor_build::rig::pose_transforms(model, &rig, &pose);

        let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
        for inst in model.iter() {
            let extent = catalog.size(inst.part).extent();
            let color = if moving.contains(&inst.id) {
                [1.0, 0.35, 0.05, 1.0]
            } else {
                [0.2, 0.2, 0.23, 1.0]
            };
            grouped.entry(inst.part).or_default().push(Instance::new(
                posed.get(&inst.id).map_or_else(|| inst.model_matrix(extent), |t| t.to_mat4()),
                color,
                0,
            ));
        }
        renderer.set_instances(&device, &queue, &catalog, &grouped);

        // The pivot, and the axis it turns about.
        let mut lines = Vec::new();
        let yellow = [1.0, 0.9, 0.1, 1.0];
        for a in [Vec3::X, Vec3::Y, Vec3::Z] {
            lines.push(LineVertex::new(joint.pivot - a * 8.0, yellow));
            lines.push(LineVertex::new(joint.pivot + a * 8.0, yellow));
        }
        let stalk = joint.axis.normalize_or(Vec3::Y);
        let cyan = [0.2, 0.9, 1.0, 1.0];
        lines.push(LineVertex::new(joint.pivot, cyan));
        lines.push(LineVertex::new(joint.pivot + stalk * 40.0, cyan));
        renderer.set_overlay(&device, &queue, &lines);

        let dir = std::env::var("LITOR_EYE")
            .ok()
            .and_then(|v| {
                let n: Vec<f32> = v.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                (n.len() == 3).then(|| Vec3::new(n[0], n[1], n[2]))
            })
            .unwrap_or(Vec3::new(0.3, 0.25, -1.0));
        let fov = 0.7f32;
        let eye = target + dir.normalize() * (radius / (fov * 0.5).tan());
        let view_proj = glam::camera::rh::proj::directx::perspective(fov, 1.0, 4.0, 20_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let mut encoder =
            device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("posed") });
        renderer.render(
            &queue,
            &mut encoder,
            CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) },
        );
        queue.submit([encoder.finish()]);
        let pixels = renderer.read_pixels(&device, &queue).ok_or("readback failed")?;
        let (cx, cy) = ((n as u32 % cols) * tile, (n as u32 / cols) * tile);
        for y in 0..tile {
            let src = ((y * tile) * 4) as usize;
            let dst = (((cy + y) * width + cx) * 4) as usize;
            sheet[dst..dst + (tile * 4) as usize]
                .copy_from_slice(&pixels[src..src + (tile * 4) as usize]);
        }
        eprintln!("panel {n}: {deg}°");
    }

    let file = std::fs::File::create(&path)?;
    let mut enc = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    enc.write_header()?.write_image_data(&sheet)?;
    println!("wrote {path}");
    Ok(())
}
