//! Measure frame cost against the part-count targets of v0.2 §17.
//!
//! `cargo run --release -p litor_render --example stress -- [counts...]`
//!
//! Builds a wall of bricks and renders it repeatedly offscreen. Forcing the GPU
//! to finish means reading the frame back, and at 1920x1080 that copy alone
//! costs more than drawing 2,000 parts — so an empty scene is measured first
//! and subtracted. **The net column is the one that means anything.**
//!
//! Two things make the timing trustworthy. Frames are submitted in batches
//! with a **single readback at the end**, so the 8 MB copy that forces the GPU
//! to finish is amortised across the batch instead of dominating every sample.
//! And it reports the **fastest** batch rather than the median. Anything else sharing
//! the GPU — the editor itself, a compositor — only ever makes a frame slower,
//! so the minimum is the robust estimate of what the work actually costs. A
//! median is badly skewed by a busy machine; that is not a subtlety, it turned
//! a 4x speed-up into a column of zeroes once.
//!
//! Not a substitute for profiling the real app on a swapchain, but it drives
//! the same pipelines with the same geometry, and it answers what the gate
//! asks: does the batching of §11.1 hold up at ten and fifty thousand parts?

use std::collections::HashMap;

use glam::Vec3;
use litor_model::{Orientation, Pos};
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, Renderer};

const W: u32 = 1920;
const H: u32 = 1080;
const BATCHES: usize = 12;
/// Frames per readback. The copy costs more than drawing 2,000 parts, so
/// amortising it is what keeps the measurement about rendering.
const BATCH: usize = 8;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let counts: Vec<usize> = {
        let args: Vec<usize> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
        if args.is_empty() { vec![2_000, 10_000, 50_000] } else { args }
    };
    // `--closeup` frames one corner of the wall, the way an edit is made on
    // a big model; `--no-cull` turns frustum culling off to compare.
    let closeup = std::env::args().any(|a| a == "--closeup");
    let cull = !std::env::args().any(|a| a == "--no-cull");
    println!("view: {}  ·  culling {}", if closeup { "close-up" } else { "whole wall" }, if cull { "on" } else { "off" });

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))?;
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
    println!("adapter: {}  ·  {W}x{H}\n", adapter.get_info().name);

    let catalog = Catalog::with_default_ldraw();
    let brick = catalog.find("3001").expect("Brick 2 x 4");
    let plate = catalog.find("3020").expect("Plate 2 x 4");
    let tile = catalog.find("3068b").or_else(|| catalog.find("87079")).expect("a tile");
    let palette = [4u16, 14, 1, 2, 71, 72];

    // Calibrate the harness: one part is all geometry cost removed, leaving
    // submit plus the 8 MB readback.
    let floor = measure(&device, &queue, &catalog, &HashMap::new(), 1, closeup, cull).0;
    println!(
        "readback floor: {floor:.2} ms/frame (amortised over batches of {BATCH}) \
         — subtracted from every row below\n"
    );

    println!(
        "{:>8} {:>12} {:>7} {:>8} {:>9} {:>9} {:>9}  verdict",
        "parts", "tris/frame", "draws", "culled", "raw", "net", "fps"
    );
    println!("{}", "─".repeat(74));

    for count in counts {
        // A wall: parts stacked in courses, cycling three part types and six
        // colours so the batch count is realistic rather than one.
        let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
        let build_start = std::time::Instant::now();
        let side = (count as f32).sqrt().ceil() as i32;
        let mut placed = 0usize;
        'outer: for level in 0..side {
            for column in 0..side {
                if placed == count {
                    break 'outer;
                }
                let part = match placed % 3 {
                    0 => brick,
                    1 => plate,
                    _ => tile,
                };
                let inst = litor_model::PartInstance::on_grid(
                    litor_model::PartInstanceId(placed as u64),
                    part,
                    palette[placed % palette.len()],
                    Pos::from_cells(column * 5, level * 3, 0),
                    Orientation::IDENTITY,
                    litor_model::StepId::FIRST,
                );
                grouped.entry(part).or_default().push(Instance::new(
                    inst.model_matrix(catalog.size(part).extent()),
                    catalog.color(inst.color).linear(),
                    0,
                ));
                placed += 1;
            }
        }
        let build = build_start.elapsed();

        let _ = build;
        let (raw, stats) = measure(&device, &queue, &catalog, &grouped, side, closeup, cull);
        let net = (raw - floor).max(0.01);
        let fps = 1000.0 / net;
        let target_fps = match count {
            c if c <= 2_000 => 120.0,
            c if c <= 10_000 => 60.0,
            _ => 30.0,
        };
        println!(
            "{count:>8} {:>12} {:>7} {:>8} {raw:>8.1}ms {net:>8.1}ms {fps:>8.0}  {} (target {target_fps:.0})",
            thousands(stats.triangles as u64),
            stats.draw_calls,
            thousands(stats.culled as u64),
            if fps >= target_fps { "PASS" } else { "FAIL" }
        );
    }
    Ok(())
}

/// Median wall time for a frame, including the readback that forces completion.
fn measure(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &Catalog,
    grouped: &HashMap<litor_model::PartId, Vec<Instance>>,
    side: i32,
    closeup: bool,
    cull: bool,
) -> (f64, litor_render::FrameStats) {
    let mut renderer = Renderer::new(device);
    renderer.set_culling(cull);
    renderer.resize(device, W, H);
    renderer.set_instances(device, queue, catalog, grouped);
    // Again, now the geometry is loaded: what a selection change costs.
    let upload = std::time::Instant::now();
    renderer.set_instances(device, queue, catalog, grouped);
    if !grouped.is_empty() {
        println!("  re-upload of {} instances: {:?}", grouped.values().map(Vec::len).sum::<usize>(), upload.elapsed());
    }

    let span = (side.max(1) as f32 * 5.0 * 20.0).max(100.0);
    let (target, eye) = if closeup {
        // A metre-ish patch near one corner: what editing a big model is.
        let target = Vec3::new(400.0, 120.0, 0.0);
        (target, target + Vec3::new(0.2, 0.25, 1.0).normalize() * 600.0)
    } else {
        let target = Vec3::new(span * 0.5, side.max(1) as f32 * 1.5 * 8.0, 0.0);
        (target, target + Vec3::new(0.2, 0.25, 1.0).normalize() * span * 1.2)
    };
    let view_proj =
        glam::camera::rh::proj::directx::perspective(0.7, W as f32 / H as f32, 4.0, 100_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    let camera = CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) };

    // Level of detail follows how large the model appears, exactly as in the
    // app. Zoomed out far enough to see 50,000 parts, a stud is sub-pixel.
    let visible_height = 2.0 * (0.7f32 * 0.5).tan() * (eye - target).length();
    let pixels_per_ldu = H as f32 / visible_height;
    // Run the ladder to a stable level rather than one step of it.
    for _ in 0..4 {
        renderer.set_detail_scale(pixels_per_ldu);
    }

    let mut samples = Vec::with_capacity(BATCHES);
    for batch in 0..BATCHES + 2 {
        let start = std::time::Instant::now();
        for _ in 0..BATCH {
            let mut encoder = device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("stress") });
            renderer.render(queue, &mut encoder, camera);
            queue.submit([encoder.finish()]);
        }
        // One readback per batch, purely to wait for the GPU to drain.
        let _ = renderer.read_pixels(device, queue);
        if batch >= 2 {
            samples.push(start.elapsed().as_secs_f64() * 1000.0 / BATCH as f64);
        }
    }
    samples.sort_by(|a, b| a.partial_cmp(b).unwrap());
    (samples[0], renderer.stats())
}

fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
