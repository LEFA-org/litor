//! Images laid over parts' faces: LDraw's `!TEXMAP`, on the GPU.
//!
//! A textured part keeps the vertex buffer every part has and gains one
//! more beside it, its faces' places on their images (8 bytes a vertex, and
//! only for a part that has a texture). Its textured faces are runs of its
//! index buffer, one run per image (`litor_parts::Mesh::textures`), drawn by
//! pipelines of their own with the image bound as group 2; the rest of it
//! is drawn as any part is. So a part without a texture costs exactly what
//! it did, and a model with a few stickers draws them in a few draw calls.
//!
//! An image is uploaded once, with its mips, however many parts use it, and
//! kept until the geometry is forgotten.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use litor_parts::texture::TextureImage;

/// A part's textured faces, as the GPU draws them.
pub(crate) struct TexturedGeometry {
    /// Where each vertex falls on its image; one entry per vertex of the
    /// part, zero where no image is.
    pub uvs: wgpu::Buffer,
    /// The runs of indices, each with its image.
    pub runs: Vec<Run>,
    /// Every textured face, in indices: inside the body, so inside every
    /// level of detail.
    pub span: Range<u32>,
}

pub(crate) struct Run {
    pub indices: Range<u32>,
    pub image: Arc<TextureImage>,
    /// `None` until the image is on the GPU, which takes a queue; until
    /// then the run is drawn plain.
    pub bind: Option<Arc<wgpu::BindGroup>>,
}

impl TexturedGeometry {
    /// Whether every run can be drawn with its image.
    pub fn bound(&self) -> bool {
        self.runs.iter().all(|r| r.bind.is_some())
    }
}

/// The images on the GPU and what binds them.
pub(crate) struct PartTextures {
    pub layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    /// By the address of the decoded image, which is held here so that the
    /// address is never another image's while the entry lives.
    uploaded: HashMap<usize, Uploaded>,
}

struct Uploaded {
    _image: Arc<TextureImage>,
    _texture: wgpu::Texture,
    bind: Arc<wgpu::BindGroup>,
    bytes: u64,
}

impl PartTextures {
    pub fn new(device: &wgpu::Device) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litor.part_texture.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        // Clamped: an image does not repeat, and what lies off its edge is
        // the face's own colour (the shader sees to that).
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("litor.part_texture.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        Self { layout, sampler, uploaded: HashMap::new() }
    }

    /// The bind group for an image, uploading it the first time.
    pub fn bind(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, image: &Arc<TextureImage>) -> Arc<wgpu::BindGroup> {
        let key = Arc::as_ptr(image) as usize;
        if let Some(hit) = self.uploaded.get(&key) {
            return hit.bind.clone();
        }
        let levels = mip_chain(image);
        let size = wgpu::Extent3d { width: image.width.max(1), height: image.height.max(1), depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.part_texture"),
            size,
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let mut bytes = 0;
        for (level, mip) in levels.iter().enumerate() {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &mip.rgba,
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(mip.width * 4), rows_per_image: Some(mip.height) },
                wgpu::Extent3d { width: mip.width, height: mip.height, depth_or_array_layers: 1 },
            );
            bytes += mip.rgba.len() as u64;
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = Arc::new(device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("litor.part_texture.bind"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
            ],
        }));
        self.uploaded.insert(key, Uploaded { _image: image.clone(), _texture: texture, bind: bind.clone(), bytes });
        bind
    }

    /// Bytes the images take on the GPU, mips and all.
    pub fn bytes(&self) -> u64 {
        self.uploaded.values().map(|u| u.bytes).sum()
    }

    pub fn clear(&mut self) {
        self.uploaded.clear();
    }
}

/// An image and each half of it down to one pixel: a sticker seen from
/// across the room is the average of its pixels, not a shimmer of some of
/// them.
fn mip_chain(image: &TextureImage) -> Vec<TextureImage> {
    let mut chain = vec![image.clone()];
    while let Some(last) = chain.last()
        && (last.width > 1 || last.height > 1)
    {
        chain.push(last.halved());
    }
    chain
}

/// Upload a mesh's textured faces: the coordinates now, the images when a
/// queue is to hand ([`PartTextures::bind`]).
pub(crate) fn upload(device: &wgpu::Device, mesh: &litor_parts::Mesh) -> Option<TexturedGeometry> {
    if !mesh.is_textured() || mesh.uvs.len() != mesh.vertices.len() {
        return None;
    }
    let uvs = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.part.uvs"),
        size: (mesh.uvs.len() * std::mem::size_of::<[f32; 2]>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    crate::fill_mapped(&uvs, bytemuck::cast_slice(&mesh.uvs));
    let runs = mesh
        .textures
        .iter()
        .map(|t| Run { indices: t.first..t.first + t.count, image: t.image.clone(), bind: None })
        .collect();
    Some(TexturedGeometry { uvs, runs, span: mesh.textured_span() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mip_chain_halves_down_to_one_pixel() {
        let image = TextureImage { name: "t".into(), width: 5, height: 2, rgba: vec![200; 5 * 2 * 4] };
        let sizes: Vec<(u32, u32)> = mip_chain(&image).iter().map(|m| (m.width, m.height)).collect();
        assert_eq!(sizes, vec![(5, 2), (2, 1), (1, 1)]);
        // Each level is the size wgpu works it out to be: the one above
        // halved, rounded down, never under one.
        for (level, (w, h)) in sizes.iter().enumerate() {
            assert_eq!(*w, (5u32 >> level).max(1));
            assert_eq!(*h, (2u32 >> level).max(1));
        }
    }
}
