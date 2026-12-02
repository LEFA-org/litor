//! A black wheel's outline.
//!
//! The report was that the outline of the black wheel 22969a "looks odd".
//! Drawn alone, from its face, on the viewport's dark ground, what was seen:
//! a part of some 2,400 outline segments (the tessellated barrel, the
//! spokes' inset panels, the hub's three peg rings) drawn near-white
//! (220 of 255) over a body that is black — a wireframe laid over the part,
//! not its outline. Not doubled lines: no segment of the part's outline runs
//! along another within 0.6 LDU (`no_line_of_the_wheel_is_drawn_twice`). The
//! light edge colour of a dark part is a mid grey now (`edge_colour` in
//! `shader.wgsl`).
//!
//! Needs the LDraw library and a GPU; skips itself without either.
//! `LITOR_DUMP=dir` writes the frames as PNG for looking at.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, PhotoParams, Renderer};

const W: u32 = 900;
const H: u32 = 700;

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

fn library() -> Option<&'static Catalog> {
    let c = Catalog::shared();
    if !c.has_ldraw() {
        eprintln!("no LDraw library — skipping");
        return None;
    }
    Some(c)
}

/// The part from its face (the side the spokes are on), a little above and
/// to one side, on the viewport's dark ground, with or without outlines.
fn frame(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, designation: &str, colour: u16, edges: bool, name: &str) -> Vec<u8> {
    let part = catalog.find(designation).expect(designation);
    let mut renderer = Renderer::new(device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(edges);
    renderer.set_clear_color(wgpu::Color { r: 0.012, g: 0.014, b: 0.018, a: 1.0 });
    renderer.set_photo(PhotoParams { shadow_strength: 0.0, ..PhotoParams::default() });
    renderer.resize(device, W, H);
    let grouped = HashMap::from([(part, vec![Instance::new(glam::Mat4::IDENTITY.to_cols_array(), catalog.color(colour).linear(), 0)])]);
    renderer.set_instances(device, queue, catalog, &grouped);
    let (lo, hi) = catalog.mesh(part).bounds();
    let centre = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
    let reach = (Vec3::from(hi) - Vec3::from(lo)).length() * 1.1;
    let eye = centre + Vec3::new(0.35, 0.15, -1.0).normalize() * reach;
    let view_proj = glam::camera::rh::proj::directx::perspective(0.8, W as f32 / H as f32, 4.0, reach * 6.0)
        * glam::camera::rh::view::look_at_mat4(eye, centre, Vec3::Y);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::new(0.3, 0.8, 0.5) });
    queue.submit([encoder.finish()]);
    let pixels = renderer.read_pixels(device, queue).expect("reads back");
    if let Some(dir) = std::env::var_os("LITOR_DUMP") {
        let path = std::path::Path::new(&dir).join(format!("{name}.png"));
        let file = std::fs::File::create(path).expect("a file");
        let mut enc = png::Encoder::new(std::io::BufWriter::new(file), W, H);
        enc.set_color(png::ColorType::Rgba);
        enc.set_depth(png::BitDepth::Eight);
        enc.write_header().expect("header").write_image_data(&pixels).expect("data");
    }
    pixels
}

/// The brightest channel of the pixels the outlines changed, of the frame
/// with them against the one without: how many, the median and the most.
fn outline_pixels(with: &[u8], without: &[u8]) -> (usize, u8, u8) {
    let mut seen: Vec<u8> = with
        .chunks_exact(4)
        .zip(without.chunks_exact(4))
        .filter(|(a, b)| (0..3).map(|i| (i32::from(a[i]) - i32::from(b[i])).abs()).max().unwrap_or(0) > 24)
        .map(|(a, _)| a[0].max(a[1]).max(a[2]))
        .collect();
    seen.sort_unstable();
    let n = seen.len();
    (n, seen.get(n / 2).copied().unwrap_or(0), seen.get(n * 99 / 100).copied().unwrap_or(0))
}

/// The wheel 22969a in black is outlined, and in grey: its outline is
/// there (thousands of pixels), clearly lighter than the black body, and
/// nowhere near white.
#[test]
fn a_black_wheel_is_outlined_in_grey_not_white() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), library()) else { return };
    let with = frame(&device, &queue, catalog, "22969a", 0, true, "22969a-black-edges");
    let without = frame(&device, &queue, catalog, "22969a", 0, false, "22969a-black-plain");
    let (n, median, high) = outline_pixels(&with, &without);
    assert!(n > 3000, "the outline is drawn: {n} pixels changed");
    // Before: a median of 220 and a 99th percentile of 255.
    assert!((90..=185).contains(&median), "the median outline pixel is a mid grey, not white and not lost: {median}");
    assert!(high <= 200, "no outline pixel near white: {high}");
}

/// A light part's outline is the dark one, as it was.
#[test]
fn a_light_part_is_outlined_dark() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), library()) else { return };
    // Light bluish grey.
    let with = frame(&device, &queue, catalog, "22969a", 71, true, "22969a-grey-edges");
    let without = frame(&device, &queue, catalog, "22969a", 71, false, "22969a-grey-plain");
    let (n, _, _) = outline_pixels(&with, &without);
    assert!(n > 3000, "the outline is drawn: {n} pixels changed");
    let changed = |a: &[u8], b: &[u8]| (0..3).map(|i| (i32::from(a[i]) - i32::from(b[i])).abs()).max().unwrap_or(0) > 24;
    let (mut darker, mut total) = (0, 0);
    for (a, b) in with.chunks_exact(4).zip(without.chunks_exact(4)).filter(|(a, b)| changed(a, b)) {
        total += 1;
        darker += usize::from(a[0].max(a[1]).max(a[2]) < b[0].max(b[1]).max(b[2]));
    }
    assert!(darker * 10 >= total * 9, "a dark line on a light part: {darker} of {total} outline pixels are darker than the body");
}

/// Segments of one part's outline that run along another's, within `tol`
/// LDU, over more than half of the shorter, and not on it: a line drawn
/// twice, a hair apart.
fn doubled(catalog: &Catalog, designation: &str, tol: f32) -> usize {
    let part = catalog.find(designation).expect(designation);
    let seg: Vec<(Vec3, Vec3)> =
        catalog.mesh(part).edges.iter().map(|[a, b]| (Vec3::from(*a), Vec3::from(*b))).filter(|(a, b)| a.distance(*b) > 0.01).collect();
    let mut near = 0;
    for i in 0..seg.len() {
        for j in (i + 1)..seg.len() {
            let (a, b) = seg[i];
            let (c, d) = seg[j];
            let u = (b - a).normalize();
            if (d - c).normalize().dot(u).abs() < 0.999 {
                continue;
            }
            let perp = |p: Vec3| (p - a - u * (p - a).dot(u)).length();
            if perp(c) > tol || perp(d) > tol || (perp(c) < 0.01 && perp(d) < 0.01) {
                continue;
            }
            let (lo, hi) = ((c - a).dot(u).min((d - a).dot(u)), (c - a).dot(u).max((d - a).dot(u)));
            let len = a.distance(b);
            if hi.min(len) - lo.max(0.0) > 0.5 * len.min(hi - lo) {
                near += 1;
            }
        }
    }
    near
}

/// The outline of the wheel has no line drawn twice a hair apart: what the
/// eye reads as doubled is the geometry — the spokes' inset panels, the
/// rings of the hub — and is as LDraw draws it.
#[test]
fn no_line_of_the_wheel_is_drawn_twice() {
    let Some(catalog) = library() else { return };
    for d in ["22969a", "22969ac01", "3001", "3700"] {
        assert_eq!(doubled(catalog, d, 0.6), 0, "{d}: segments that run along another within 0.6 LDU");
    }
}
