//! Pictures of library parts drawn off screen, to be read back as pixels.
//!
//! "Find by photo" compares a photograph with *pictures of parts of the
//! library*: these are drawn here with the renderer that draws the browser's
//! thumbnails (same pipelines, same three-quarter camera), then laid out as
//! one numbered sheet by [`litor_ai::sheet`]. The evaluation tool
//! (`examples/photo_eval.rs`) draws its stand-in photographs the same way.
//!
//! Nothing here touches the network or anything of the person's.

use std::collections::HashMap;

use glam::Vec3;
use litor_ai::AiError;
use litor_ai::sheet::{self, Sheet};
use litor_model::PartId;
use litor_parts::Catalog;
use litor_render::{CameraView, Instance, Renderer};

/// The side of one cell of the sheet, in pixels. 256 shows the studs and
/// holes of a part the size of a 2 x 4 brick; 20 cells make a 1300 px sheet.
pub const CELL: u32 = 256;

/// Where the camera looks from, as the browser's thumbnails do: front,
/// a little right, a little above.
pub const THREE_QUARTER: Vec3 = Vec3::new(0.62, 0.52, 1.0);

/// The neutral colour of a sheet's parts (light bluish grey): shape reads,
/// colour does not.
pub const SHEET_COLOUR: u16 = 71;

const IDENTITY: [f32; 16] = [1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0];

/// [`litor_render::thumbnail_camera`] looking from `direction` instead.
pub fn view_camera(lo: Vec3, hi: Vec3, direction: Vec3) -> CameraView {
    const FOV: f32 = 0.7;
    let target = (lo + hi) * 0.5;
    let extent = (hi - lo) * 0.5;
    let half_fov = (FOV * 0.5).tan();
    let fit = extent.max_element().max(2.0) / half_fov;
    let distance = fit + extent.length();
    let eye = target + direction.normalize() * distance * 0.95;
    let view_proj = glam::camera::rh::proj::directx::perspective(FOV, 1.0, 1.0, 40_000.0) * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) }
}

fn bounds(mesh: &litor_parts::Mesh) -> Option<(Vec3, Vec3)> {
    let mut iter = mesh.vertices.iter().map(|v| Vec3::from(v.position));
    let first = iter.next()?;
    Some(iter.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
}

/// An offscreen renderer of single parts.
pub struct PartPictures {
    renderer: Renderer,
    side: u32,
}

impl PartPictures {
    /// Square pictures of `side` pixels on a flat `background` (0 to 1).
    pub fn new(device: &wgpu::Device, side: u32, background: [f64; 3]) -> Self {
        let mut renderer = Renderer::new(device);
        renderer.set_show_grid(false);
        renderer.set_show_backdrop(false);
        renderer.set_show_edges(true);
        renderer.set_clear_color(wgpu::Color { r: background[0], g: background[1], b: background[2], a: 1.0 });
        renderer.resize(device, side, side);
        Self { renderer, side }
    }

    pub fn set_background(&mut self, background: [f64; 3]) {
        self.renderer.set_clear_color(wgpu::Color { r: background[0], g: background[1], b: background[2], a: 1.0 });
    }

    /// `part` in `colour` seen from `direction`, as RGBA8 (`side` × `side`).
    /// `None` for a part with no geometry.
    pub fn render(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, part: PartId, colour: u16, direction: Vec3) -> Option<Vec<u8>> {
        let mesh = catalog.mesh(part);
        let (lo, hi) = bounds(&mesh)?;
        let grouped = HashMap::from([(part, vec![Instance::new(IDENTITY, catalog.color(colour).linear(), 0)])]);
        self.renderer.set_instances(device, queue, catalog, &grouped);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.part-picture") });
        self.renderer.render(queue, &mut encoder, view_camera(lo, hi, direction));
        queue.submit([encoder.finish()]);
        self.renderer.read_pixels(device, queue)
    }

    pub fn side(&self) -> u32 {
        self.side
    }
}

/// The sheet of `parts`, in this order, numbered from 1: each in plain grey,
/// three-quarter view, on a light ground. Blocks until the GPU is done; the
/// first call makes a renderer, so call it when a sheet is wanted, not every
/// frame.
pub fn contact_sheet(device: &wgpu::Device, queue: &wgpu::Queue, catalog: &Catalog, parts: &[PartId]) -> Result<Sheet, AiError> {
    let mut pictures = PartPictures::new(device, CELL, [0.90, 0.90, 0.89]);
    let cells: Vec<Vec<u8>> = parts
        .iter()
        .map(|part| {
            let rgba = pictures.render(device, queue, catalog, *part, SHEET_COLOUR, THREE_QUARTER);
            // A part with no geometry is an empty cell, never a missing one:
            // the numbers must still match the parts.
            let rgba = rgba.unwrap_or_else(|| vec![230; (CELL * CELL * 4) as usize]);
            rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect()
        })
        .collect();
    sheet::compose(&cells, CELL)
}
