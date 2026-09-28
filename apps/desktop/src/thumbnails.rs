//! Part thumbnails for the browser.
//!
//! Each part is drawn once into its own small texture, which is then handed to
//! egui to sample. A texture per part rather than one shared atlas keeps this
//! simple, and it is the only arrangement that works without re-rendering:
//! egui samples the texture during *its* pass, long after ours has finished.
//!
//! Generation is rate-limited. Browsing 20,000 parts means rows scroll past
//! faster than they can be drawn, so only the rows actually on screen are
//! queued and only a few are rendered per frame — the list stays responsive and
//! fills in behind the scroll.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use glam::Vec3;
use litor_model::PartId;
use litor_parts::Catalog;
use litor_render::{Instance, Renderer, thumbnail_camera};

/// Rendered size in pixels. Displayed smaller, so it stays crisp on a
/// high-DPI screen.
const SIZE: u32 = 128;
/// How many to render per frame.
const BUDGET_PER_FRAME: usize = 4;
/// Upper bound on cached thumbnails, so a long browse cannot grow without end.
/// At 128x128 RGBA that is 64 KB each.
const MAX_CACHED: usize = 512;

struct Entry {
    /// Held only to keep the texture alive for as long as egui may sample it.
    _texture: wgpu::Texture,
    id: egui::TextureId,
}

pub struct Thumbnails {
    renderer: Renderer,
    depth: wgpu::TextureView,
    cache: HashMap<u16, Entry>,
    queued: VecDeque<PartId>,
    egui_renderer: Arc<egui::epaint::mutex::RwLock<egui_wgpu::Renderer>>,
}

impl Thumbnails {
    pub fn new(
        device: &wgpu::Device,
        egui_renderer: Arc<egui::epaint::mutex::RwLock<egui_wgpu::Renderer>>,
    ) -> Self {
        let mut renderer = Renderer::new(device);
        // No ground plane, and a transparent background so a thumbnail sits on
        // whatever the row behind it is painted.
        renderer.set_show_grid(false);
        renderer.set_show_edges(true);
        renderer.set_clear_color(wgpu::Color { r: 0.0, g: 0.0, b: 0.0, a: 0.0 });

        let depth = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("litor.thumbnail.depth"),
                size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: litor_render::DEPTH_FORMAT,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&wgpu::TextureViewDescriptor::default());

        Self {
            renderer,
            depth,
            cache: HashMap::new(),
            queued: VecDeque::new(),
            egui_renderer,
        }
    }

    /// The thumbnail for a part, if it has been rendered yet.
    pub fn get(&self, part: PartId) -> Option<egui::TextureId> {
        self.cache.get(&part.0).map(|e| e.id)
    }

    /// Ask for a thumbnail. Cheap to call every frame for every visible row.
    pub fn request(&mut self, part: PartId) {
        if self.cache.contains_key(&part.0)
            || self.cache.len() >= MAX_CACHED
            || self.queued.contains(&part)
        {
            return;
        }
        self.queued.push_back(part);
    }

    /// Throw the cache away.
    ///
    /// Thumbnails are keyed by `PartId`, which is an index into whichever
    /// catalog drew them — so when the catalog is replaced, every one of them
    /// is a picture of the wrong part.
    pub fn forget_all(&mut self) {
        self.cache.clear();
        self.queued.clear();
    }

    pub fn cached(&self) -> usize {
        self.cache.len()
    }

    pub fn pending(&self) -> usize {
        self.queued.len()
    }

    /// Render up to [`BUDGET_PER_FRAME`] queued thumbnails.
    ///
    /// Returns `true` if anything was drawn, so the caller knows to repaint.
    pub fn process(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &Catalog,
    ) -> bool {
        let mut drawn = 0;
        while drawn < BUDGET_PER_FRAME {
            let Some(part) = self.queued.pop_front() else { break };
            if self.cache.contains_key(&part.0) {
                continue;
            }
            self.render_one(device, queue, catalog, part);
            drawn += 1;
        }
        drawn > 0
    }

    fn render_one(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &Catalog,
        part: PartId,
    ) {
        let mesh = catalog.mesh(part);
        let Some((lo, hi)) = bounds(&mesh) else {
            // A part with no geometry still gets an entry, so it is not
            // re-queued on every frame.
            return;
        };

        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.thumbnail"),
            size: wgpu::Extent3d { width: SIZE, height: SIZE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: litor_render::COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());

        // One instance, at the origin, in a neutral grey so the shape reads
        // rather than the colour.
        let identity = [
            1.0, 0.0, 0.0, 0.0, //
            0.0, 1.0, 0.0, 0.0, //
            0.0, 0.0, 1.0, 0.0, //
            0.0, 0.0, 0.0, 1.0_f32,
        ];
        let grouped = HashMap::from([(
            part,
            vec![Instance::new(identity, catalog.color(71).linear(), 0)],
        )]);
        self.renderer.set_instances(device, queue, catalog, &grouped);

        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.thumbnail") });
        self.renderer
            .render_into(queue, &mut encoder, &view, &self.depth, (SIZE, SIZE), thumbnail_camera(lo, hi));
        queue.submit([encoder.finish()]);

        let id = self.egui_renderer.write().register_native_texture(
            device,
            &view,
            wgpu::FilterMode::Linear,
        );
        self.cache.insert(part.0, Entry { _texture: texture, id });
    }
}

fn bounds(mesh: &litor_parts::Mesh) -> Option<(Vec3, Vec3)> {
    let mut iter = mesh.vertices.iter().map(|v| Vec3::from(v.position));
    let first = iter.next()?;
    Some(iter.fold((first, first), |(lo, hi), p| (lo.min(p), hi.max(p))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bounds_are_none_for_an_empty_mesh() {
        assert!(bounds(&litor_parts::Mesh::default()).is_none());
    }
}
