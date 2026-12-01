//! Printed parts: a minifig head's face reaches the screen.
//!
//! The head is placed in yellow and drawn from all round, cut out, with no
//! outlines (which are dark on yellow and would count as print). Its face is
//! printed in black, so dark pixels are the print; drawn with
//! [`litor_render::FLAG_PLAIN`], as a rig body's colour paints the whole
//! part, there are none.
//!
//! Needs the LDraw library and a GPU; skips itself without either.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, PhotoParams, Renderer};

const SIZE: u32 = 160;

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

struct Seen {
    /// Covered pixels.
    part: usize,
    /// Covered pixels near black.
    dark: usize,
}

/// The part from four sides, in `colour`, with `flags`.
fn look(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, designation: &str, colour: u16, flags: u32) -> Seen {
    let part = catalog.find(designation).expect(designation);
    let mut renderer = Renderer::new(device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_clear_color(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
    renderer.set_photo(PhotoParams { alpha: 0.0, shadow_strength: 0.0, ..PhotoParams::default() });
    renderer.resize(device, SIZE, SIZE);
    let grouped = HashMap::from([(
        part,
        vec![Instance::new(glam::Mat4::IDENTITY.to_cols_array(), catalog.color(colour).linear(), flags)],
    )]);
    renderer.set_instances(device, queue, catalog, &grouped);
    let (lo, hi) = catalog.mesh(part).bounds();
    let centre = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
    let reach = (Vec3::from(hi) - Vec3::from(lo)).length() * 1.6;
    let mut seen = Seen { part: 0, dark: 0 };
    for dir in [Vec3::Z, -Vec3::Z, Vec3::X, -Vec3::X] {
        let eye = centre + (dir + Vec3::Y * 0.15) * reach;
        let view_proj = glam::camera::rh::proj::directx::perspective(0.8, 1.0, 1.0, reach * 4.0)
            * glam::camera::rh::view::look_at_mat4(eye, centre, Vec3::Y);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
        queue.submit([encoder.finish()]);
        let pixels = renderer.read_pixels(device, queue).expect("reads back");
        for p in pixels.chunks_exact(4).filter(|p| p[3] == 255) {
            seen.part += 1;
            if p[0].max(p[1]).max(p[2]) < 60 {
                seen.dark += 1;
            }
        }
    }
    seen
}

#[test]
fn a_printed_head_shows_its_face_and_a_plain_one_does_not() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), library()) else { return };
    const YELLOW: u16 = 14;

    let printed = look(&device, &queue, catalog, "3626bp01", YELLOW, 0);
    assert!(printed.part > 2000, "the head is in the frame");
    assert!(printed.dark > 40, "the black eyes and grin are drawn: {} dark of {}", printed.dark, printed.part);

    let plain = look(&device, &queue, catalog, "3626b", YELLOW, 0);
    assert!(plain.dark * 10 < printed.dark, "a plain head has no print: {} dark", plain.dark);

    // A colour that stands for something else covers the print.
    let tinted = look(&device, &queue, catalog, "3626bp01", YELLOW, litor_render::FLAG_PLAIN);
    assert!(tinted.dark * 10 < printed.dark, "painted plain, the face is gone: {} dark", tinted.dark);
}

#[test]
fn the_print_keeps_its_own_colour_whatever_the_part_is_placed_in() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), library()) else { return };
    // White and yellow heads: the print is black on both.
    for colour in [14u16, 15] {
        let seen = look(&device, &queue, catalog, "3626bp01", colour, 0);
        assert!(seen.dark > 40, "colour {colour}: {} dark", seen.dark);
    }
}
