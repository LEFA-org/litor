//! Headless render smoke test.
//!
//! The first step toward the golden-image regression test of v0.2 §27: stand up
//! a real device, draw the scene offscreen and read the pixels back. It catches
//! shader compilation failures, pipeline/layout mismatches and a silently empty
//! viewport — none of which unit tests can see.
//!
//! Skips itself when no adapter is available (CI without a GPU).

use std::collections::HashMap;

use glam::Vec3;
use litor_build::Workspace;
use litor_model::{Orientation, Pos};
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, Renderer};

const W: u32 = 320;
const H: u32 = 240;

/// The clear colour in `Renderer::render`, converted to 8-bit sRGB.
///
/// The target is `Rgba8UnormSrgb`, so the linear `Color { 0.043, 0.047, 0.055 }`
/// lands here rather than at `[11, 12, 14]`. Getting this wrong makes
/// `is_background` match nothing and the coverage assertion vacuous.
const BACKGROUND: [u8; 3] = [58, 61, 66];

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::default(),
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))
    .ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

struct Frame {
    pixels: Vec<u8>,
    stats: litor_render::FrameStats,
}

fn render_two_brick_stack(device: &wgpu::Device, queue: &wgpu::Queue) -> Frame {
    render_stack(device, queue, true)
}

fn render_two_brick_stack_without_edges(device: &wgpu::Device, queue: &wgpu::Queue) -> Frame {
    render_stack(device, queue, false)
}

fn render_stack(device: &wgpu::Device, queue: &wgpu::Queue, edges: bool) -> Frame {
    let catalog = Catalog::new();
    let mut renderer = Renderer::new(device);
    renderer.set_show_edges(edges);
    assert!(renderer.resize(device, W, H), "the first resize allocates targets");
    assert!(!renderer.resize(device, W, H), "an unchanged size must not reallocate");

    let brick = catalog.find("3001").expect("2x4 brick is in the catalog");
    let mut workspace = Workspace::new();
    let step = workspace.model().first_step();
    for y in [0, 3] {
        workspace
            .add_part(&catalog, brick, 4, Pos::from_cells(0, y, 0), Orientation::IDENTITY, step)
            .expect("the footprint is clear");
    }

    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    for inst in workspace.model().iter() {
        grouped.entry(inst.part).or_default().push(Instance::new(
            inst.model_matrix(catalog.size(inst.part).extent()),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    renderer.set_instances(device, queue, &catalog, &grouped);

    let eye = Vec3::new(150.0, 110.0, 190.0);
    let target = Vec3::new(40.0, 24.0, 20.0);
    let view_proj = glam::camera::rh::proj::directx::perspective(0.7, W as f32 / H as f32, 4.0, 4000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("test") });
    renderer.render(
        queue,
        &mut encoder,
        CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) },
    );
    queue.submit([encoder.finish()]);

    Frame {
        pixels: renderer.read_pixels(device, queue).expect("readback"),
        stats: renderer.stats(),
    }
}

fn is_background(px: &[u8]) -> bool {
    px[0].abs_diff(BACKGROUND[0]) < 8
        && px[1].abs_diff(BACKGROUND[1]) < 8
        && px[2].abs_diff(BACKGROUND[2]) < 8
}

#[test]
fn viewport_renders_the_model() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let frame = render_two_brick_stack(&device, &queue);

    assert_eq!(frame.pixels.len(), (W * H * 4) as usize, "tightly packed RGBA");

    // Instancing: both bricks share one geometry buffer and one draw call, so
    // the total is grid + surfaces + outlines (v0.2 §11.1).
    assert_eq!(frame.stats.instances, 2);
    assert_eq!(frame.stats.draw_calls, 3, "grid, one instanced batch, its edges");

    // The corners look past the grid into empty space, so they pin down that
    // `BACKGROUND` really is the clear colour.
    assert!(is_background(&frame.pixels[0..4]), "top-left should be empty sky");

    let lit: Vec<&[u8]> = frame
        .pixels
        .chunks_exact(4)
        .filter(|px| !is_background(px))
        .collect();
    let coverage = lit.len() as f32 / (W * H) as f32;
    assert!(
        (0.10..0.90).contains(&coverage),
        "model and grid should fill part of the frame, not none or all of it; got {:.1}%",
        coverage * 100.0
    );

    // The bricks are red (LDraw 4), so the lit pixels should skew red overall.
    let brick_pixels: Vec<&&[u8]> = lit
        .iter()
        .filter(|px| px[0] > 90 && px[0] > px[1] + 30 && px[0] > px[2] + 30)
        .collect();
    assert!(
        brick_pixels.len() > 500,
        "expected a visible red brick, found {} matching pixels",
        brick_pixels.len()
    );

    // Every pixel must be fully opaque — a hole would mean the depth or blend
    // state is wrong.
    assert!(
        frame.pixels.chunks_exact(4).all(|px| px[3] == 255),
        "the viewport must be opaque"
    );
}

#[test]
fn outlines_can_be_switched_off() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let with = render_two_brick_stack(&device, &queue);
    let without = render_two_brick_stack_without_edges(&device, &queue);
    assert_eq!(
        without.stats.draw_calls + 1,
        with.stats.draw_calls,
        "the edge pass is exactly one draw call here"
    );
    assert_ne!(with.pixels, without.pixels, "outlines should change the image");
}

#[test]
fn an_empty_scene_renders_only_the_grid() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let catalog = Catalog::new();
    let mut renderer = Renderer::new(&device);
    renderer.resize(&device, W, H);
    renderer.set_instances(&device, &queue, &catalog, &HashMap::new());

    let eye = Vec3::new(150.0, 110.0, 190.0);
    let view_proj = glam::camera::rh::proj::directx::perspective(0.7, W as f32 / H as f32, 4.0, 4000.0)
        * glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("test") });
    renderer.render(
        &queue,
        &mut encoder,
        CameraView { view_proj, eye, light_dir: Vec3::Y },
    );
    queue.submit([encoder.finish()]);

    assert_eq!(renderer.stats().instances, 0);
    assert_eq!(renderer.stats().draw_calls, 1, "grid only");
}

/// Two bricks, one behind the other, with the front one either opaque or
/// transparent — the difference is what the pass is for.
fn render_pair(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    front_color: Option<u16>,
) -> (Frame, u32) {
    let catalog = Catalog::new();
    let mut renderer = Renderer::new(device);
    renderer.set_show_edges(false);
    renderer.set_show_grid(false);
    renderer.resize(device, W, H);

    let brick = catalog.find("3001").expect("2x4 brick is in the catalog");
    let mut workspace = Workspace::new();
    let step = workspace.model().first_step();
    // Behind: red. In front, nearer the camera: the colour under test.
    workspace
        .add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, step)
        .expect("clear");
    if let Some(color) = front_color {
        workspace
            .add_part(&catalog, brick, color, Pos::new(0, 0, 80), Orientation::IDENTITY, step)
            .expect("clear");
    }

    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    for inst in workspace.model().iter() {
        grouped.entry(inst.part).or_default().push(Instance::new(
            inst.model_matrix(catalog.size(inst.part).extent()),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    renderer.set_instances(device, queue, &catalog, &grouped);
    let blended = renderer.blended_count();

    // Straight down the Z axis, so the front brick covers the back one.
    let eye = Vec3::new(0.0, 12.0, 400.0);
    let target = Vec3::new(0.0, 12.0, 0.0);
    let view_proj = glam::camera::rh::proj::directx::perspective(0.7, W as f32 / H as f32, 4.0, 4000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("trans") });
    renderer.render(
        queue,
        &mut encoder,
        CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) },
    );
    queue.submit([encoder.finish()]);

    let frame = Frame {
        pixels: renderer.read_pixels(device, queue).expect("readback"),
        stats: renderer.stats(),
    };
    (frame, blended)
}

/// The mean colour of the middle of the frame, where the front brick is.
fn centre_colour(frame: &Frame) -> [f32; 3] {
    let mut sum = [0.0f32; 3];
    let mut count = 0.0;
    for y in (H / 2 - 10)..(H / 2 + 10) {
        for x in (W / 2 - 20)..(W / 2 + 20) {
            let i = ((y * W + x) * 4) as usize;
            for (c, channel) in sum.iter_mut().enumerate() {
                *channel += frame.pixels[i + c] as f32;
            }
            count += 1.0;
        }
    }
    [sum[0] / count, sum[1] / count, sum[2] / count]
}

#[test]
fn a_transparent_part_shows_what_is_behind_it() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };

    // Three frames, because two cannot tell "transparent" from "not drawn at
    // all": with the front brick missing, the red one behind is fully visible
    // and every "you can see through it" assertion passes for the wrong
    // reason. The transparent frame has to land *between* the other two.
    // 15 is white and opaque; 47 is Trans Clear.
    let (opaque, opaque_blended) = render_pair(&device, &queue, Some(15));
    let (trans, trans_blended) = render_pair(&device, &queue, Some(47));
    let (bare, bare_blended) = render_pair(&device, &queue, None);

    assert_eq!(opaque_blended, 0, "an opaque colour belongs in the solid pass");
    assert_eq!(trans_blended, 1, "a trans colour belongs in the blended pass");
    assert_eq!(bare_blended, 0);

    let solid = centre_colour(&opaque);
    let through = centre_colour(&trans);
    let behind = centre_colour(&bare);
    assert!(solid[0] > 20.0, "the white brick should be lit, got {solid:?}");

    // Red shows through the transparent brick and not through the white one.
    let redness = |c: [f32; 3]| c[0] - (c[1] + c[2]) * 0.5;
    assert!(
        redness(through) > redness(solid) + 10.0,
        "nothing showed through: opaque {solid:?} vs trans {through:?}"
    );
    // But the transparent brick is still there, tinting what is behind it.
    assert!(
        redness(through) < redness(behind) - 10.0,
        "the trans brick vanished instead of blending: bare {behind:?} vs trans {through:?}"
    );
}

#[test]
fn a_transparent_part_is_drawn_after_the_solid_model() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let (frame, blended) = render_pair(&device, &queue, Some(47));
    assert_eq!(blended, 1);
    // One solid batch, then the blended one twice — far side, near side — so
    // the inside of a transparent part is composited in depth order.
    assert_eq!(frame.stats.draw_calls, 3, "solid, blended back faces, blended front faces");
    assert_eq!(frame.stats.instances, 2, "counted once, not once per pass");
}

/// The screenshot that prompted this: a transparent brick sitting directly on
/// an opaque one, seen from above at an angle.
fn render_stacked_trans(device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Frame> {
    // The real geometry matters here: a library brick's tube is bored to the
    // exact diameter of the stud that goes into it, and that contact is what
    // the depth buffer has to be told about. The procedural stand-in has no
    // tubes, so it cannot show the bug.
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        return None;
    }
    let mut renderer = Renderer::new(device);
    renderer.set_show_edges(false);
    renderer.set_show_grid(false);
    renderer.resize(device, W, H);

    let brick = catalog.find("3001").expect("2x4 brick is in the catalog");
    let mut workspace = Workspace::new();
    let step = workspace.model().first_step();
    workspace
        .add_part(&catalog, brick, 4, Pos::new(0, 0, 0), Orientation::IDENTITY, step)
        .expect("clear");
    // Directly on top: its underside is exactly the red brick's top face.
    // Trans Green, directly on top: its tubes swallow the red brick's studs.
    workspace
        .add_part(&catalog, brick, 34, Pos::new(0, 24, 0), Orientation::IDENTITY, step)
        .expect("clear");

    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    for inst in workspace.model().iter() {
        grouped.entry(inst.part).or_default().push(Instance::new(
            inst.model_matrix(catalog.size(inst.part).extent()),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    renderer.set_instances(device, queue, &catalog, &grouped);

    // Looking down the studs, where the two cylinders are seen edge-on and
    // any disagreement about depth is at its most visible.
    // Looking down the studs, where the two cylinders are seen edge-on.
    let eye = Vec3::new(30.0, 86.0, 39.0);
    let target = Vec3::new(0.0, 20.0, 0.0);
    let view_proj = glam::camera::rh::proj::directx::perspective(0.7, W as f32 / H as f32, 4.0, 4000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("stack") });
    renderer.render(
        queue,
        &mut encoder,
        CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) },
    );
    queue.submit([encoder.finish()]);

    Some(Frame {
        pixels: renderer.read_pixels(device, queue).expect("readback"),
        stats: renderer.stats(),
    })
}

/// How much a region shimmers: the share of pixels that disagree with *both*
/// of their horizontal neighbours.
///
/// A silhouette or an outline is a run — a pixel there differs from one side
/// and matches the other, or, with edges smoothed, lies between the two — so
/// it does not count. Two surfaces arguing about which is in front alternate
/// pixel by pixel, and every pixel in the argument is a spike: lighter than
/// both its neighbours, or darker than both.
fn speckle(frame: &Frame, x0: u32, y0: u32, x1: u32, y1: u32) -> f32 {
    let channel_diff = |a: usize, b: usize| -> u32 {
        (0..3).map(|c| frame.pixels[a + c].abs_diff(frame.pixels[b + c]) as u32).sum()
    };
    let sum = |a: usize| -> i32 { (0..3).map(|c| i32::from(frame.pixels[a + c])).sum() };
    let spike = |here: usize, left: usize, right: usize| (sum(here) - sum(left)) * (sum(here) - sum(right)) > 0;
    let mut spikes = 0.0f32;
    let mut total = 0.0f32;
    for y in y0..y1 {
        for x in (x0 + 1)..(x1 - 1) {
            let here = ((y * W + x) * 4) as usize;
            let left = ((y * W + x - 1) * 4) as usize;
            let right = ((y * W + x + 1) * 4) as usize;
            if channel_diff(here, left) > 24 && channel_diff(here, right) > 24 && spike(here, left, right) {
                spikes += 1.0;
            }
            total += 1.0;
        }
    }
    spikes / total.max(1.0)
}

#[test]
fn a_transparent_brick_resting_on_another_does_not_shimmer() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no wgpu adapter available — skipping");
        return;
    };
    let Some(frame) = render_stacked_trans(&device, &queue) else {
        litor_parts::skip::no_library();
        return;
    };
    // Most of the frame is the transparent brick over the studs beneath it.
    let noise = speckle(&frame, 20, 20, W - 20, H - 20);
    // A guard against the gross case rather than a precise measure: the
    // contact covers a small part of the frame, and this metric moved from
    // 0.24% to 0.19% when the bias went in. It would catch the pattern coming
    // back across the whole surface, which is what a lost depth bias or a
    // dropped blend order would look like. (Counting only true spikes, it
    // reads 0.19% drawn one sample a pixel and 0.23% smoothed.)
    assert!(
        noise < 0.005,
        "surfaces are arguing about depth: {:.2}% of pixels disagree with both neighbours",
        noise * 100.0
    );
}

#[test]
fn a_reference_image_is_drawn_and_hidden_behind_the_model() {
    let Some((device, queue)) = gpu() else {
        eprintln!("no adapter — skipping");
        return;
    };
    let catalog = Catalog::new();
    let mut renderer = Renderer::new(&device);
    renderer.set_show_grid(false);
    renderer.resize(&device, W, H);

    // A brick in front of a big green picture.
    let brick = catalog.find("3001").expect("brick");
    let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
    grouped.insert(
        brick,
        vec![Instance::new(glam::Mat4::from_translation(Vec3::new(0.0, -12.0, 0.0)).to_cols_array(), [0.9, 0.1, 0.1, 1.0], 0)],
    );
    renderer.set_instances(&device, &queue, &catalog, &grouped);
    let green: Vec<u8> = [0u8, 255, 0, 255].repeat(4);
    renderer.set_decal_image(&device, &queue, 0, Some((&green, 2, 2)));
    let z = -60.0;
    renderer.set_decal_quad(
        0,
        Some(([Vec3::new(-400.0, 300.0, z), Vec3::new(400.0, 300.0, z), Vec3::new(400.0, -300.0, z), Vec3::new(-400.0, -300.0, z)], 1.0)),
    );

    let eye = Vec3::new(0.0, 0.0, 300.0);
    let view_proj = glam::camera::rh::proj::directx::perspective(0.8, W as f32 / H as f32, 1.0, 5000.0)
        * glam::camera::rh::view::look_at_mat4(eye, Vec3::ZERO, Vec3::Y);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("decal") });
    renderer.render(&queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
    queue.submit([encoder.finish()]);
    let pixels = renderer.read_pixels(&device, &queue).expect("reads back");
    let at = |x: u32, y: u32| {
        let i = ((y * W + x) * 4) as usize;
        [pixels[i], pixels[i + 1], pixels[i + 2]]
    };
    let corner = at(10, 10);
    assert!(corner[1] > 200 && corner[0] < 60, "the picture fills the frame behind: {corner:?}");
    let middle = at(W / 2, H / 2);
    assert!(middle[0] > middle[1], "the brick in front hides it: {middle:?}");

    renderer.set_decal_quad(0, None);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("decal") });
    renderer.render(&queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
    queue.submit([encoder.finish()]);
    let pixels = renderer.read_pixels(&device, &queue).expect("reads back");
    let i = ((10 * W + 10) * 4) as usize;
    assert!(pixels[i + 1] < 120, "hidden, it is gone");
}
