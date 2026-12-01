//! Textured parts: an image a `!TEXMAP` lays on a part reaches the screen.
//!
//! A hand-written part — a 1 x 1 tile with a textured square on its top,
//! and a red stand-in for programs that draw no textures — is given an image
//! made here: its left half blue, its right half clear. Placed in yellow and
//! seen from above, the top is blue on the left and yellow on the right,
//! where the part's own colour shows through the clear half; never the red
//! stand-in. The flags a printed face answers to, a textured one answers to
//! the same way; and with the image missing the stand-in is drawn instead.
//!
//! Needs the LDraw library and a GPU; skips itself without either.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, PhotoParams, Renderer};

const SIZE: u32 = 128;
const YELLOW: u16 = 14;

fn gpu() -> Option<(wgpu::Device, wgpu::Queue)> {
    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
    pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()
}

/// The tile, as a model carrying it would bring it: the textured square
/// just over the tile's top, the red stand-in in the same place.
const STICKERED: &str = "0 Tile 1 x 1 with Test Sticker\n0 BFC CERTIFY CCW\n\
0 !TEXMAP START PLANAR -10 -0.1 -10 10 -0.1 -10 -10 -0.1 10 halves.png\n\
0 !: 4 16 -10 -0.1 -10 10 -0.1 -10 10 -0.1 10 -10 -0.1 10\n\
0 !TEXMAP FALLBACK\n\
4 4 -10 -0.1 -10 10 -0.1 -10 10 -0.1 10 -10 -0.1 10\n\
0 !TEXMAP END\n\
1 16 0 0 0 1 0 0 0 1 0 0 0 1 3070b.dat\n";

/// A 2 x 1 PNG: blue, then clear.
fn halves_png() -> Vec<u8> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, 2, 1);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().unwrap().write_image_data(&[0, 0, 255, 255, 0, 0, 0, 0]).unwrap();
    out
}

/// The library with the tile, and with or without its image.
fn catalog(with_image: bool) -> Option<Catalog> {
    let shared = Catalog::shared();
    if !shared.has_ldraw() {
        eprintln!("no LDraw library — skipping");
        return None;
    }
    let (more, _) = shared.with_parts(&[("parts/stickered.dat".to_owned(), STICKERED.to_owned())])?;
    if !with_image {
        return Some(more);
    }
    more.with_images(&[("halves.png".to_owned(), halves_png())])
}

#[derive(Debug, Default)]
struct Seen {
    blue: usize,
    yellow: usize,
    red: usize,
    /// Mean column of the blue pixels and of the yellow ones.
    blue_x: f32,
    yellow_x: f32,
    /// How much bluer than red or green the bluest pixel is.
    blueness: i32,
}

#[derive(Clone, Copy)]
enum Draw {
    Solid(u32),
    Ghost,
}

/// The tile from straight above, the image's top edge (LDraw's -Z) at the
/// top of the frame, in `colour`.
fn look(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, colour: u16, draw: Draw, photo: PhotoParams) -> Seen {
    let part = catalog.find("stickered").expect("the tile joined the catalog");
    let mut renderer = Renderer::new(device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_clear_color(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });
    renderer.set_photo(PhotoParams { alpha: 0.0, shadow_strength: 0.0, ..photo });
    renderer.resize(device, SIZE, SIZE);
    let instance = |flags| Instance::new(glam::Mat4::IDENTITY.to_cols_array(), catalog.color(colour).linear(), flags);
    match draw {
        Draw::Solid(flags) => renderer.set_instances(device, queue, catalog, &HashMap::from([(part, vec![instance(flags)])])),
        Draw::Ghost => {
            renderer.set_instances(device, queue, catalog, &HashMap::new());
            renderer.set_ghosts(device, queue, catalog, &[(part, instance(0))]);
        }
    }
    let (lo, hi) = catalog.mesh(part).bounds();
    let centre = (Vec3::from(lo) + Vec3::from(hi)) * 0.5;
    let eye = centre + Vec3::Y * 60.0;
    // Litor's frame is LDraw's with Y turned over: -Z is still the image's top.
    let view_proj = glam::camera::rh::proj::directx::perspective(0.5, 1.0, 1.0, 200.0)
        * glam::camera::rh::view::look_at_mat4(eye, centre, -Vec3::Z);
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
    renderer.render(queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
    queue.submit([encoder.finish()]);
    let pixels = renderer.read_pixels(device, queue).expect("reads back");

    let mut seen = Seen::default();
    for (i, p) in pixels.chunks_exact(4).enumerate() {
        if p[3] < 40 {
            continue;
        }
        let x = (i as u32 % SIZE) as f32;
        let (r, g, b) = (i32::from(p[0]), i32::from(p[1]), i32::from(p[2]));
        seen.blueness = seen.blueness.max(b - r.max(g));
        if b > r + 40 && b > g + 40 {
            seen.blue += 1;
            seen.blue_x += x;
        } else if r > b + 60 && g > b + 40 {
            seen.yellow += 1;
            seen.yellow_x += x;
        } else if r > g + 60 && r > b + 60 {
            seen.red += 1;
        }
    }
    seen.blue_x /= seen.blue.max(1) as f32;
    seen.yellow_x /= seen.yellow.max(1) as f32;
    seen
}

#[test]
fn the_image_is_drawn_over_the_parts_colour_the_right_way_round() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), catalog(true)) else { return };
    let seen = look(&device, &queue, &catalog, YELLOW, Draw::Solid(0), PhotoParams::default());
    assert!(seen.blue > 400, "the image's blue half is drawn: {seen:?}");
    assert!(seen.yellow > 400, "the part's yellow shows through its clear half: {seen:?}");
    assert_eq!(seen.red, 0, "the stand-in is not drawn: {seen:?}");
    // The image's left is its first point's side: LDraw's -X, on the left
    // seen from above with -Z at the top.
    assert!(seen.blue_x + 10.0 < seen.yellow_x, "blue left of yellow: {seen:?}");
    assert!(seen.blue_x < SIZE as f32 / 2.0 && seen.yellow_x > SIZE as f32 / 2.0, "{seen:?}");
}

#[test]
fn a_textured_face_answers_to_the_flags_a_printed_one_does() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), catalog(true)) else { return };
    let base = look(&device, &queue, &catalog, YELLOW, Draw::Solid(0), PhotoParams::default());

    // A colour standing for something else paints the image over too.
    let plain = look(&device, &queue, &catalog, YELLOW, Draw::Solid(litor_render::FLAG_PLAIN), PhotoParams::default());
    assert_eq!(plain.blue, 0, "{plain:?}");
    assert!(plain.yellow > base.yellow, "{plain:?}");

    // Dimmed, as an earlier step in the instructions is: the blue is pushed
    // to grey with the rest of the part.
    let dimmed = look(&device, &queue, &catalog, YELLOW, Draw::Solid(litor_render::FLAG_DIMMED), PhotoParams::default());
    assert!(dimmed.blueness * 3 < base.blueness * 2, "{dimmed:?} against {base:?}");

    // Selected: the highlight lies over the image as over any face.
    let selected = look(&device, &queue, &catalog, YELLOW, Draw::Solid(litor_render::FLAG_SELECTED), PhotoParams::default());
    assert!(selected.blue > 0 && selected.blue < base.blue + base.yellow, "{selected:?}");

    // A ghost — the cursor's part, a step still to come — keeps its image.
    let ghost = look(&device, &queue, &catalog, YELLOW, Draw::Ghost, PhotoParams::default());
    assert!(ghost.blue > 100, "{ghost:?}");
    assert_eq!(ghost.red, 0, "{ghost:?}");
}

#[test]
fn a_transparent_part_and_real_photo_draw_the_image_too() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), catalog(true)) else { return };
    // Trans-clear: drawn in the blended passes, the image opaque on it.
    let trans = look(&device, &queue, &catalog, 47, Draw::Solid(0), PhotoParams::default());
    assert!(trans.blue > 400, "{trans:?}");

    let mut photo = PhotoParams::default();
    photo.real.enabled = true;
    let real = look(&device, &queue, &catalog, YELLOW, Draw::Solid(0), photo);
    assert!(real.blue > 400 && real.yellow > 400, "{real:?}");
}

#[test]
fn without_its_image_the_part_is_drawn_as_its_stand_in() {
    let (Some((device, queue)), Some(catalog)) = (gpu(), catalog(false)) else { return };
    let part = catalog.find("stickered").unwrap();
    assert_eq!(
        catalog.mesh(part).missing_textures,
        vec![("halves.png".to_owned(), litor_parts::texture::TextureError::Missing)]
    );
    let seen = look(&device, &queue, &catalog, YELLOW, Draw::Solid(0), PhotoParams::default());
    assert_eq!(seen.blue, 0, "{seen:?}");
    assert!(seen.red > 400, "the red stand-in: {seen:?}");

    // And an image that is not a PNG: drawn in the face's own colour.
    let broken = catalog.with_images(&[("halves.png".to_owned(), b"not a png".to_vec())]).unwrap();
    let seen = look(&device, &queue, &broken, YELLOW, Draw::Solid(0), PhotoParams::default());
    assert_eq!(seen.blue, 0, "{seen:?}");
    assert!(seen.yellow > 800, "{seen:?}");
}
