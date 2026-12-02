//! GPU runtime for the viewport.
//!
//! This crate is the leaf of the dependency graph in v0.2 §15: it knows about
//! meshes, instances and flags, and nothing about connections, physics or
//! rigging. Anything it needs to draw arrives as plain data.
//!
//! The batching strategy is the one §11.1 argues for — one geometry buffer per
//! part, one instance buffer per part — so a 50,000-part model issues a few
//! hundred draw calls rather than 50,000.
//!
//! Geometry is uploaded **on demand**. The catalog holds some 20,000 parts and
//! 49 million triangles in total, so only the handful a model actually uses
//! ever reaches the GPU.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use litor_model::PartId;
use litor_parts::Catalog;

/// Re-exported so downstream crates can name wgpu types without taking their
/// own dependency on a specific wgpu version.
pub use wgpu;

pub mod export;

/// Depth bias for the blended pass.
///
/// LEGO parts are designed to touch: a stud is exactly the bore of the tube it
/// goes into, so a transparent brick's inner wall and the stud inside it land
/// on the same depth. Two surfaces at the same depth disagree pixel by pixel
/// about which is in front, and that argument is visible as a hatched pattern
/// — it is what a transparent brick resting on another one looked like.
///
/// Pulling the blended pass a hair toward the eye settles it the same way
/// everywhere. A hair is the word: the offset is far below one LDU, so nothing
/// moves, and the pass still loses to anything genuinely in front of it.
mod logo;
mod textures;

const CONTACT_BIAS: wgpu::DepthBiasState =
    wgpu::DepthBiasState { constant: -16, slope_scale: -1.5, clamp: 0.0 };

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub const COLOR_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub const FLAG_SELECTED: u32 = 1;
pub const FLAG_HOVERED: u32 = 2;
pub const FLAG_INVALID: u32 = 4;
/// A part this step adds, while steps are being reviewed.
pub const FLAG_NEW: u32 = 8;
/// Draw the whole part in the instance's colour, print and all: for a
/// colour that stands for something else — a rig body, a heat map.
pub const FLAG_PLAIN: u32 = 16;
/// Push a printed face back the way [`dimmed`] pushes the part's colour,
/// for a part whose colour was dimmed with it.
pub const FLAG_DIMMED: u32 = 32;
/// Fade a printed face with the instance's alpha. Set by
/// [`Renderer::set_ghosts`] on everything it is given: a ghost is see-through
/// all over, where a transparent part with an opaque print is not.
pub const FLAG_GHOST: u32 = 64;

/// What a part drawn in [`DisplayMode::XRay`] stays solid for: the flags that
/// say "look here". Mirrors `xray_kept` in the shader.
pub const FLAGS_KEPT_IN_XRAY: u32 = FLAG_SELECTED | FLAG_HOVERED | FLAG_INVALID | FLAG_NEW;

/// How the parts of the model are drawn. Nothing about what the parts are:
/// the same instances, drawn another way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DisplayMode {
    /// Solid, lit surfaces; outlines when [`Renderer::set_show_edges`] says.
    #[default]
    Shaded,
    /// Outlines only, every one of them, the far ones through the near.
    /// Surfaces are not drawn at all.
    Wireframe,
    /// Surfaces faint enough to see through, over their own outlines. An
    /// instance with [`FLAGS_KEPT_IN_XRAY`] set — selected, hovered, invalid,
    /// a step's new part — stays solid, so it is still the one to look at.
    XRay,
}

/// The grey [`dimmed`] pushes a colour toward, linear, and how far.
const DIM_GREY: f32 = 0.32;
const DIM_AMOUNT: f32 = 0.55;

/// A colour pushed back toward grey, as INSTRUCTIONS draws what earlier steps
/// built. With [`FLAG_DIMMED`] a part's print is pushed back the same way.
pub fn dimmed(c: [f32; 4]) -> [f32; 4] {
    let d = |v: f32| v + (DIM_GREY - v) * DIM_AMOUNT;
    [d(c[0]), d(c[1]), d(c[2]), c[3]]
}

// ---------------------------------------------------------------------------
// GPU types
// ---------------------------------------------------------------------------

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct CameraUniform {
    view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
    light_dir: [f32; 4],
    /// For turning a pixel back into a direction: the backdrop needs it to
    /// look up the environment.
    inv_view_proj: [[f32; 4]; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PhotoUniform {
    key_dir: [f32; 4],
    key_color: [f32; 4],
    fill_dir: [f32; 4],
    fill_color: [f32; 4],
    rim_dir: [f32; 4],
    rim_color: [f32; 4],
    ambient_sky: [f32; 4],
    ambient_ground: [f32; 4],
    sky_top: [f32; 4],
    sky_bottom: [f32; 4],
    sweep: [f32; 4],
    params: [f32; 4],
    viewport: [f32; 4],
    /// x on, y wear, z shadow softness, w the floor's reflection.
    real: [f32; 4],
    /// Four extra lights, three vec4 each: position and kind, radiance and
    /// softness, reach and backdrop-only.
    extra: [[f32; 4]; 12],
    /// x on, y rotation, z intensity, w reflection.
    env: [f32; 4],
    /// x shown as the background, y how many mips.
    env2: [f32; 4],
    light_view_proj: [[f32; 4]; 4],
}

impl PhotoUniform {
    fn build(p: PhotoParams, viewport: (u32, u32), env_mips: Option<u32>) -> Self {
        let env_on = p.env.enabled && env_mips.is_some();
        let dir = |l: DirectionalLight| l.direction.extend(0.0).to_array();
        let rgb = |l: DirectionalLight| l.radiance.extend(0.0).to_array();
        Self {
            key_dir: dir(p.key),
            key_color: rgb(p.key),
            fill_dir: dir(p.fill),
            fill_color: rgb(p.fill),
            rim_dir: dir(p.rim),
            rim_color: rgb(p.rim),
            ambient_sky: p.ambient_sky.extend(0.0).to_array(),
            ambient_ground: p.ambient_ground.extend(0.0).to_array(),
            // Alpha rides along on the sky so every backdrop fragment agrees.
            sky_top: p.sky_top.extend(p.alpha).to_array(),
            sky_bottom: p.sky_bottom.extend(p.alpha).to_array(),
            sweep: p.sweep_color.extend(1.0).to_array(),
            params: [
                p.exposure,
                p.shadow_strength,
                p.sweep_radius,
                1.0 / SHADOW_RESOLUTION as f32,
            ],
            viewport: [
                viewport.0 as f32,
                viewport.1 as f32,
                p.subject_center.x,
                p.subject_center.z,
            ],
            real: [
                if p.real.enabled { 1.0 } else { 0.0 },
                p.real.wear,
                p.shadow_softness.clamp(0.25, 4.0),
                p.floor_reflection.clamp(0.0, 1.0),
            ],
            extra: {
                let mut out = [[0.0f32; 4]; 12];
                for (i, l) in p.extra.iter().enumerate() {
                    let kind = match l.kind {
                        ExtraKind::Off => 0.0,
                        ExtraKind::Directional => 1.0,
                        ExtraKind::Point => 2.0,
                        ExtraKind::Area => 3.0,
                    };
                    out[i * 3] = l.position.extend(kind).to_array();
                    out[i * 3 + 1] = l.radiance.extend(l.softness).to_array();
                    out[i * 3 + 2] = [l.reach.max(1.0), if l.backdrop_only { 1.0 } else { 0.0 }, 0.0, 0.0];
                }
                out
            },
            env: [if env_on { 1.0 } else { 0.0 }, p.env.rotation, p.env.intensity.max(0.0), p.env.reflection.clamp(0.0, 1.0)],
            env2: [if env_on && p.env.background { 1.0 } else { 0.0 }, env_mips.unwrap_or(1) as f32, 0.0, 0.0],
            light_view_proj: light_view_proj(p).to_cols_array_2d(),
        }
    }
}

/// Resolution of the shadow map, per side.
const SHADOW_RESOLUTION: u32 = 2048;

/// Orthographic view-projection from the key light, fitted to the subject.
///
/// Fitting to the subject rather than the scene is what keeps a 2048-pixel map
/// sharp: the whole of its resolution goes on what is being photographed.
fn light_view_proj(p: PhotoParams) -> Mat4 {
    let radius = p.subject_radius.max(10.0);
    let direction = p.key.direction;

    // Look at the subject's footprint rather than its centre: the shadow lands
    // on the sweep at Y = 0, so that is where the map's resolution should go.
    let focus = Vec3::new(p.subject_center.x, 0.0, p.subject_center.z);
    let eye = focus + direction * radius * 3.0;

    // `up` must not be parallel to the light direction.
    let up = if direction.y.abs() > 0.99 { Vec3::Z } else { Vec3::Y };
    let view = glam::camera::rh::view::look_at_mat4(eye, focus, up);

    // The box has to hold the shadow, not just the subject. A low key throws a
    // long one, and anything outside the map reads as unshadowed — which shows
    // up as a hard edge across the sweep, not as a missing shadow.
    let extent = radius * 2.5;
    let projection = glam::camera::rh::proj::directx::orthographic(
        -extent,
        extent,
        -extent,
        extent,
        0.1,
        radius * 8.0,
    );
    projection * view
}

/// One vertex as the GPU reads it: 24 bytes, as plain position and normal
/// were, with the colour of a printed face folded into them.
///
/// The normal is four signed 16-bit values, ample for a direction; the
/// fourth says whose colour the face is ([`paint`]). `paint` is the face's
/// fixed colour as sRGB and alpha, read only when the fourth says so. A plain
/// part costs nothing more than it did.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable, Debug, PartialEq)]
struct GpuVertex {
    position: [f32; 3],
    normal: [i16; 4],
    paint: [u8; 4],
}

/// Whose colour a face is drawn in: the value in the fourth component of
/// [`GpuVertex::normal`].
mod paint {
    /// The instance's colour (LDraw 16) — every face of a plain part.
    pub const OWN: i16 = 0;
    /// The instance's edge colour (LDraw 24).
    pub const EDGE: i16 = 1;
    /// A fixed colour, in the vertex's own `paint`; the material class of
    /// that colour is added to this.
    pub const FIXED: i16 = 2;
}

/// A face colour code as the vertex carries it: whose colour, and the fixed
/// colour's sRGB and alpha when it is one.
fn paint_of(code: u16, catalog: &Catalog) -> (i16, [u8; 4]) {
    match code {
        litor_parts::geometry::MAIN_COLOUR => (paint::OWN, [0; 4]),
        litor_parts::geometry::EDGE_COLOUR => (paint::EDGE, [0; 4]),
        code => {
            let c = catalog.color(code);
            (paint::FIXED + material_of(c.material) as i16, [c.rgb[0], c.rgb[1], c.rgb[2], c.alpha])
        }
    }
}

fn snorm16(v: f32) -> i16 {
    (v.clamp(-1.0, 1.0) * 32767.0).round() as i16
}

/// Per-instance data. The `group` field of v0.2 §11 will join this once
/// submodels exist; the layout leaves room for it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct Instance {
    pub transform: [f32; 16],
    pub color: [f32; 4],
    pub flags: u32,
    _pad: [u32; 3],
}

/// Material classes for the Real Photo shading. The viewport's own shading
/// ignores them; PHOTO with Real Photo on reads them per instance.
pub mod material {
    pub const SOLID: u32 = 0;
    pub const TRANSPARENT: u32 = 1;
    pub const CHROME: u32 = 2;
    pub const METAL: u32 = 3;
    pub const PEARL: u32 = 4;
    pub const RUBBER: u32 = 5;
    pub const GLITTER: u32 = 6;
    /// Glows of itself: glow-in-the-dark.
    pub const LUMINOUS: u32 = 7;
    /// Flecks of a second shade sprayed over the first.
    pub const SPECKLE: u32 = 8;
    /// Cloth: no coat, a soft sheen at grazing angles.
    pub const FABRIC: u32 = 9;
    /// Cloudy: light wraps round into the shadow side.
    pub const MILKY: u32 = 10;
    /// Satin trans with a colour that shifts with the angle.
    pub const OPAL: u32 = 11;
    /// Brighter than the light on it.
    pub const FLUORESCENT: u32 = 12;
    /// Between matte and glossy: a soft, broad sheen.
    pub const SATIN: u32 = 13;
    /// How many classes there are.
    pub const COUNT: u32 = 14;
}

/// The material class an LDraw colour is drawn with in Real Photo.
pub fn material_of(m: litor_parts::Material) -> u32 {
    use litor_parts::Material as M;
    match m {
        M::Transparent => material::TRANSPARENT,
        M::Chrome => material::CHROME,
        M::Metal => material::METAL,
        M::Pearlescent => material::PEARL,
        M::Rubber => material::RUBBER,
        M::Fabric => material::FABRIC,
        M::Glitter => material::GLITTER,
        M::Speckle => material::SPECKLE,
        M::Luminous => material::LUMINOUS,
        M::Milky => material::MILKY,
        M::Opalescent => material::OPAL,
        M::Fluorescent => material::FLUORESCENT,
        M::Solid => material::SOLID,
    }
}

impl Instance {
    pub fn new(transform: [f32; 16], color: [f32; 4], flags: u32) -> Self {
        Self { transform, color, flags, _pad: [0; 3] }
    }

    /// The same, of a material class — see [`material`].
    pub fn with_material(mut self, material: u32) -> Self {
        self._pad[0] = material;
        self
    }

    pub fn material(&self) -> u32 {
        self._pad[0]
    }

    /// Whether this instance belongs in the solid pass.
    ///
    /// The threshold is not zero: a colour a hair under 1.0 through rounding
    /// is opaque in every sense that matters, and sending it down the blended
    /// path would cost a sort and gain nothing.
    pub fn is_opaque(&self) -> bool {
        self.color[3] >= 0.999
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub struct LineVertex {
    pub position: [f32; 3],
    pub color: [f32; 4],
}

impl LineVertex {
    pub fn new(position: Vec3, color: [f32; 4]) -> Self {
        Self { position: position.to_array(), color }
    }
}

/// One directional light, as the shader wants it.
#[derive(Debug, Clone, Copy)]
pub struct DirectionalLight {
    /// From the subject toward the light.
    pub direction: Vec3,
    /// Linear RGB radiance: colour already multiplied by intensity.
    pub radiance: Vec3,
}

impl DirectionalLight {
    pub fn new(direction: Vec3, radiance: Vec3) -> Self {
        Self { direction: direction.normalize_or(Vec3::Y), radiance }
    }
}

/// Photographic parameters for a frame.
///
/// `litor_photo` produces these; this crate only consumes them. Keeping the
/// dependency one-way is what v0.2 §15 asks for — the renderer knows about
/// lights and colours, not about presets, lenses or workspaces.
#[derive(Debug, Clone, Copy)]
pub struct PhotoParams {
    pub key: DirectionalLight,
    pub fill: DirectionalLight,
    pub rim: DirectionalLight,
    pub ambient_sky: Vec3,
    pub ambient_ground: Vec3,
    /// Behind the sweep, top and bottom of frame.
    pub sky_top: Vec3,
    pub sky_bottom: Vec3,
    /// Albedo of the sweep surface.
    pub sweep_color: Vec3,
    /// How far the sweep extends before it has dissolved into the sky, in LDU.
    pub sweep_radius: f32,
    /// Centre of what is being photographed, so the shadow map can be fitted
    /// to it rather than to the whole world.
    pub subject_center: Vec3,
    /// Radius of the same.
    pub subject_radius: f32,
    /// Linear exposure multiplier.
    pub exposure: f32,
    /// 0 leaves the shadow side lit; 1 is a full cast shadow.
    pub shadow_strength: f32,
    /// Alpha the frame is cleared to. Zero cuts the subject out.
    pub alpha: f32,
    /// The photographic look: physically based plastic and a camera's
    /// post-processing. Off is the viewport's plain shading.
    pub real: RealParams,
    /// Up to four lights beyond key, fill and rim.
    pub extra: [ExtraLight; 4],
    /// Shadow edge softness: 1 the usual, more softer.
    pub shadow_softness: f32,
    /// The environment's settings; it takes effect once one is loaded.
    pub env: EnvParams,
    pub dof: DofParams,
    /// How strongly the floor mirrors the model, 0 (off, and free) to 1.
    /// Needs the backdrop; a cut-out frame has no floor to reflect in.
    pub floor_reflection: f32,
    /// A mark on top of every stud: a ring with an L in it, a plain mark of
    /// this program's own. Off draws nothing and builds nothing. See [`logo`].
    pub stud_logo: bool,
}

/// Depth of field, as a lens makes it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DofParams {
    pub enabled: bool,
    /// From the camera to what is sharp, LDU.
    pub focus: f32,
    pub focal_mm: f32,
    pub f_stop: f32,
}

impl Default for DofParams {
    fn default() -> Self {
        Self { enabled: false, focus: 600.0, focal_mm: 50.0, f_stop: 4.0 }
    }
}

impl DofParams {
    /// How wide a point at `distance` LDU blurs, as a fraction of the
    /// frame's height, on a full-frame (24 mm tall) sensor — the model at its
    /// real size, which is why a brick close up is so shallow.
    pub fn blur(&self, distance: f32) -> f32 {
        let mm = |ldu: f32| ldu * 0.4;
        let (s, focus, f) = (mm(distance).max(1.0), mm(self.focus).max(self.focal_mm + 1.0), self.focal_mm);
        let aperture = f / self.f_stop.max(0.7);
        let coc = aperture * (s - focus).abs() / s * f / (focus - f);
        coc / 24.0
    }
}

/// What kind of light an extra one is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExtraKind {
    #[default]
    Off,
    Directional,
    Point,
    Area,
}

/// A light beyond the three, as the shader wants it.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ExtraLight {
    pub kind: ExtraKind,
    /// A direction toward the light for a directional one, a world position
    /// otherwise.
    pub position: Vec3,
    pub radiance: Vec3,
    /// 0 hard, 1 soft: how far the light wraps round an edge.
    pub softness: f32,
    /// The distance at which `radiance` is what arrives, in LDU.
    pub reach: f32,
    /// Lights the backdrop and nothing else.
    pub backdrop_only: bool,
}

/// What Real Photo mode does to a frame. All zero is off.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct RealParams {
    pub enabled: bool,
    /// How used the plastic looks: 0 is fresh from the box, 1 handled for
    /// years — roughness that varies across a surface.
    pub wear: f32,
    /// 0..1 each, and each is meant to stay low: a photograph, not a filter.
    pub bloom: f32,
    pub vignette: f32,
    pub grain: f32,
    /// -1..1, around mid grey.
    pub contrast: f32,
}

impl RealParams {
    /// Whether a post-processing pass has anything to do.
    pub fn needs_post(&self) -> bool {
        self.enabled && (self.bloom > 0.0 || self.vignette > 0.0 || self.grain > 0.0 || self.contrast != 0.0)
    }
}

impl Default for PhotoParams {
    /// A neutral studio setup, so callers that never touch PHOTO — thumbnails,
    /// the offscreen tools — still get lit properly.
    fn default() -> Self {
        Self {
            key: DirectionalLight::new(Vec3::new(0.55, 0.80, 0.45), Vec3::splat(1.0)),
            fill: DirectionalLight::new(Vec3::new(-0.70, 0.25, 0.55), Vec3::splat(0.32)),
            rim: DirectionalLight::new(Vec3::new(-0.35, 0.55, -0.90), Vec3::splat(0.55)),
            ambient_sky: Vec3::new(0.30, 0.33, 0.38),
            ambient_ground: Vec3::new(0.16, 0.15, 0.14),
            sky_top: Vec3::new(0.043, 0.047, 0.055),
            sky_bottom: Vec3::new(0.043, 0.047, 0.055),
            sweep_color: Vec3::splat(0.85),
            sweep_radius: 1200.0,
            subject_center: Vec3::ZERO,
            subject_radius: 200.0,
            exposure: 1.0,
            shadow_strength: 0.55,
            alpha: 1.0,
            real: RealParams::default(),
            extra: [ExtraLight::default(); 4],
            shadow_softness: 1.0,
            env: EnvParams::default(),
            dof: DofParams::default(),
            floor_reflection: 0.0,
            stud_logo: false,
        }
    }
}

impl PhotoParams {
    /// Whether the floor is drawn mirroring the model: asked for, and with a
    /// floor to do it in.
    fn reflects(&self, show_backdrop: bool, eye: Vec3) -> bool {
        self.floor_reflection > 0.001 && show_backdrop && self.alpha >= 0.999 && eye.y > 1.0
    }
}

/// Camera parameters for one frame.
#[derive(Debug, Clone, Copy)]
pub struct CameraView {
    pub view_proj: Mat4,
    pub eye: Vec3,
    pub light_dir: Vec3,
}

/// A three-quarter camera that fits a part into a square viewport.
///
/// Used for browser thumbnails and for the contact-sheet tool, which is the
/// only way to review them without a screenshot of the running app.
pub fn thumbnail_camera(lo: Vec3, hi: Vec3) -> CameraView {
    const FOV: f32 = 0.7;

    let target = (lo + hi) * 0.5;
    let extent = (hi - lo) * 0.5;
    let half_fov = (FOV * 0.5).tan();
    // Square viewport, so width and height need the same allowance. The floor
    // keeps a 1 x 1 plate from putting the camera inside itself.
    let fit = extent.max_element().max(2.0) / half_fov;
    let distance = fit + extent.length();

    let eye = target + Vec3::new(0.62, 0.52, 1.0).normalize() * distance * 0.95;
    let view_proj = glam::camera::rh::proj::directx::perspective(FOV, 1.0, 1.0, 40_000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);

    CameraView { view_proj, eye, light_dir: Vec3::new(0.45, 0.82, 0.35) }
}

/// What the renderer drew, for the status bar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameStats {
    pub draw_calls: u32,
    pub instances: u32,
    pub triangles: u32,
    /// Instances skipped because nothing of them was in view.
    pub culled: u32,
}

/// What the renderer holds on the GPU, in bytes. Counted from the buffers
/// and the targets' sizes, not asked of the driver, which does not say.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GpuMemory {
    /// Part meshes and their edges.
    pub geometry: u64,
    /// Distinct parts uploaded.
    pub parts: u32,
    /// Instance buffers, with their spare room.
    pub instances: u64,
    /// The frame's colour and depth, the post-processing frame, the shadow
    /// map and the environment picture.
    pub targets: u64,
}

impl GpuMemory {
    pub fn total(&self) -> u64 {
        self.geometry + self.instances + self.targets
    }
}

// ---------------------------------------------------------------------------
// Buffers
// ---------------------------------------------------------------------------

struct PartGeometry {
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
    /// Indices to draw at each level of detail; the mesh is ordered so that a
    /// level is a prefix of the buffer.
    lod_indices: [u32; litor_parts::geometry::LOD_LEVELS],
    /// Hard edges, drawn instanced alongside the surface.
    edges: wgpu::Buffer,
    lod_edges: [u32; litor_parts::geometry::LOD_LEVELS],
    /// The geometry's box in part space, for culling.
    bounds: (Vec3, Vec3),
    /// Some face is printed in a colour that is not opaque, so the part is
    /// drawn with the transparent ones whatever its own colour.
    translucent_paint: bool,
    /// The faces an image is laid on, for a part with a `!TEXMAP`.
    textured: Option<textures::TexturedGeometry>,
    /// The mesh it was made from, kept so the marks on its studs can be
    /// made if they are ever asked for. Shared with the catalog.
    source: Option<Arc<litor_parts::Mesh>>,
    /// The marks on its studs: built the first frame they are drawn.
    logo: LogoState,
}

/// Whether a part's stud marks have been made, and if so what came of it.
enum LogoState {
    Unbuilt,
    /// The part has no studs to mark.
    None,
    Built(logo::Marks),
}

impl PartGeometry {
    /// The indices drawn as any part's are, of the first `indices`: all of
    /// them, or for a textured part those either side of its textured faces
    /// — unless its images are not on the GPU yet, when every face is drawn
    /// plain rather than not at all.
    fn plain(&self, indices: u32) -> [Range<u32>; 2] {
        match &self.textured {
            Some(t) if t.bound() => [0..t.span.start.min(indices), t.span.end.min(indices)..indices],
            _ => [0..indices, indices..indices],
        }
    }

    /// The textured faces to draw with their images, when they can be.
    fn textured(&self) -> Option<&textures::TexturedGeometry> {
        self.textured.as_ref().filter(|t| t.bound())
    }
}

/// An instance buffer that grows but never shrinks, so steady-state editing
/// does no allocation.
struct InstanceBatch {
    buffer: wgpu::Buffer,
    capacity: usize,
    len: u32,
    /// Runs of instances near each other, with the box around each run.
    ///
    /// The instances are written in space-filling-curve order, so a run is a
    /// patch of the model, and a patch out of view is skipped by drawing the
    /// ranges either side of it. Nothing is re-uploaded to cull.
    clusters: Vec<Cluster>,
    /// The box around all of them: the first, cheapest test.
    bounds: Option<(Vec3, Vec3)>,
}

#[derive(Debug, Clone, Copy)]
struct Cluster {
    start: u32,
    len: u32,
    lo: Vec3,
    hi: Vec3,
}

/// How many instances share one culling box. Small enough that a close-up
/// skips most of a big model, large enough that the boxes cost nothing to
/// test.
const CLUSTER: usize = 64;

/// The six planes of a view, for throwing away what cannot be seen.
#[derive(Debug, Clone, Copy)]
pub struct Frustum {
    planes: [glam::Vec4; 6],
}

impl Frustum {
    /// From a view-projection with depth in 0..1, as wgpu has it.
    pub fn of(view_proj: Mat4) -> Self {
        let row = |i: usize| glam::Vec4::new(view_proj.x_axis[i], view_proj.y_axis[i], view_proj.z_axis[i], view_proj.w_axis[i]);
        let (r0, r1, r2, r3) = (row(0), row(1), row(2), row(3));
        let planes = [r3 + r0, r3 - r0, r3 + r1, r3 - r1, r2, r3 - r2].map(|p| {
            let n = p.truncate().length();
            if n > 0.0 { p / n } else { p }
        });
        Self { planes }
    }

    /// Whether any of a box might be in view. Conservative: a box that is
    /// out of view but straddles two planes' corners can say yes.
    pub fn sees(&self, lo: Vec3, hi: Vec3) -> bool {
        self.planes.iter().all(|p| {
            let n = p.truncate();
            let far = Vec3::new(
                if n.x >= 0.0 { hi.x } else { lo.x },
                if n.y >= 0.0 { hi.y } else { lo.y },
                if n.z >= 0.0 { hi.z } else { lo.z },
            );
            n.dot(far) + p.w >= 0.0
        })
    }
}

/// A part-space box under an instance's transform, as a world box.
fn world_box(transform: &[f32; 16], lo: Vec3, hi: Vec3) -> (Vec3, Vec3) {
    let m = Mat4::from_cols_array(transform);
    let centre = m.transform_point3((lo + hi) * 0.5);
    let half = (hi - lo) * 0.5;
    let extent = Vec3::new(
        m.x_axis.x.abs() * half.x + m.y_axis.x.abs() * half.y + m.z_axis.x.abs() * half.z,
        m.x_axis.y.abs() * half.x + m.y_axis.y.abs() * half.y + m.z_axis.y.abs() * half.z,
        m.x_axis.z.abs() * half.x + m.y_axis.z.abs() * half.y + m.z_axis.z.abs() * half.z,
    );
    (centre - extent, centre + extent)
}

/// Interleave the bits of three 10-bit cells: nearby in space, nearby in
/// the order.
fn morton(p: Vec3, origin: Vec3, cell: f32) -> u32 {
    let spread = |v: f32| -> u32 {
        let mut x = (((v / cell).max(0.0)) as u32).min(1023);
        x = (x | (x << 16)) & 0x030000FF;
        x = (x | (x << 8)) & 0x0300F00F;
        x = (x | (x << 4)) & 0x030C30C3;
        (x | (x << 2)) & 0x09249249
    };
    let d = p - origin;
    spread(d.x) | (spread(d.y) << 1) | (spread(d.z) << 2)
}

impl InstanceBatch {
    /// The instance ranges to draw: whole when culling is off, otherwise the
    /// runs whose boxes are in view, adjacent ones merged into one draw.
    fn ranges(&self, frustum: Option<&Frustum>, out: &mut Vec<std::ops::Range<u32>>) {
        match frustum {
            Some(f) => self.ranges_where(Some(&|lo, hi| f.sees(lo, hi)), out),
            None => self.ranges_where(None, out),
        }
    }

    /// The same, with any test of a box.
    fn ranges_where(&self, sees: Option<&dyn Fn(Vec3, Vec3) -> bool>, out: &mut Vec<std::ops::Range<u32>>) {
        out.clear();
        if self.len == 0 {
            return;
        }
        let Some(sees) = sees.filter(|_| !self.clusters.is_empty()) else {
            out.push(0..self.len);
            return;
        };
        if let Some((lo, hi)) = self.bounds
            && !sees(lo, hi)
        {
            return;
        }
        for c in &self.clusters {
            if !sees(c.lo, c.hi) {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.end == c.start => last.end = c.start + c.len,
                _ => out.push(c.start..c.start + c.len),
            }
        }
    }
}

struct Targets {
    color_texture: wgpu::Texture,
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    width: u32,
    height: u32,
}

pub struct Renderer {
    /// Kept to make the multisampled targets of whatever size a frame asks
    /// for, and to rebuild the pipelines when the sample count changes.
    device: wgpu::Device,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    /// The same with the image of a textured face as group 2.
    textured_layout: wgpu::PipelineLayout,
    pipes: Pipelines,
    shadow: wgpu::RenderPipeline,
    /// Samples per pixel in the main pass: 1, or more to smooth edges.
    samples: u32,
    /// The multisampled frame, when `samples` is more than one.
    msaa: Option<Msaa>,

    camera_buf: wgpu::Buffer,
    photo_buf: wgpu::Buffer,
    camera_bind: wgpu::BindGroup,
    /// The camera turned over the floor, for the reflection: the same photo
    /// uniform, another camera.
    mirror_buf: wgpu::Buffer,
    mirror_bind: wgpu::BindGroup,
    shadow_view: wgpu::TextureView,
    shadow_bind: wgpu::BindGroup,
    shadow_layout: wgpu::BindGroupLayout,
    shadow_sampler: wgpu::Sampler,
    env_sampler: wgpu::Sampler,
    /// The environment the subject sits in, `None` until one is loaded.
    env: Option<Environment>,
    sweep_quad: wgpu::Buffer,

    /// Uploaded geometry, keyed by part. Filled in as parts are used.
    geometry: HashMap<u16, PartGeometry>,
    /// Which of those have textured faces: the only ones the textured
    /// passes look at.
    textured_parts: BTreeSet<u16>,
    /// Some textured part's images are not on the GPU yet.
    textures_pending: bool,
    /// The images textured faces are drawn with.
    part_textures: textures::PartTextures,
    /// Instance batches, keyed by part.
    ///
    /// Ordered, not hashed: draw order decides the winner where two surfaces
    /// are coplanar, and brick geometry is full of those — a tile's underside
    /// sits exactly on the brick's top face. With a `HashMap` the iteration
    /// order varies per instance, so the same scene rendered twice could
    /// disagree on a pixel. A renderer should be deterministic.
    batches: BTreeMap<u16, InstanceBatch>,
    /// Blended, depth-read-only instances: the cursor preview, and the
    /// steps that have not been built yet.
    ghost_batches: BTreeMap<u16, InstanceBatch>,
    /// Parts whose colour is not opaque — trans, glitter, milky. Drawn after
    /// the solid model so that what is behind them is already there to show
    /// through (v0.2 §11.2).
    blended_batches: BTreeMap<u16, InstanceBatch>,

    grid: (wgpu::Buffer, u32),
    grid_colors: GridColors,
    overlay: InstanceBatchless,
    targets: Option<Targets>,
    stats: FrameStats,
    show_edges: bool,
    display: DisplayMode,
    /// Some opaque instance is one X-ray keeps solid: there is a pass to run.
    has_kept: bool,
    show_grid: bool,
    clear: wgpu::Color,
    lod: usize,
    /// Skip what is out of view. On by default; off only to measure what
    /// it buys.
    culling: bool,
    photo: PhotoParams,
    show_backdrop: bool,
    /// Real Photo's camera half: the frame is drawn into `post_target` and
    /// finished from there into the real target.
    post: Post,
    /// Reference images on planes in the scene.
    decals: Decals,
}

/// The world around the subject, as an equirectangular picture with a
/// chain of ever blurrier mips: the sharp top level for a polished
/// reflection and the background, the blurry bottom ones for a rough
/// reflection and the light that falls on everything (PRD §28).
struct Environment {
    _texture: wgpu::Texture,
    view: wgpu::TextureView,
    mips: u32,
}

/// What an environment does to a frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EnvParams {
    pub enabled: bool,
    /// About the vertical, radians.
    pub rotation: f32,
    pub intensity: f32,
    /// How much of it the surfaces reflect, 0..1.
    pub reflection: f32,
    /// Seen behind the subject rather than the backdrop.
    pub background: bool,
}

impl Default for EnvParams {
    fn default() -> Self {
        Self { enabled: false, rotation: 0.0, intensity: 1.0, reflection: 1.0, background: false }
    }
}

fn to_half(v: f32) -> u16 {
    // IEEE 754 binary16, round toward zero, no denormals: plenty for light.
    let bits = v.max(0.0).min(65_000.0).to_bits();
    let exp = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    if exp <= 0 {
        return 0;
    }
    ((exp as u16) << 10) | ((bits >> 13) & 0x3ff) as u16
}

impl Environment {
    fn blank(device: &wgpu::Device) -> Self {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.env.blank"),
            size: wgpu::Extent3d { width: 1, height: 1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { _texture: texture, view, mips: 1 }
    }

    /// Upload linear RGBA, building the mips by halving.
    fn upload(device: &wgpu::Device, queue: &wgpu::Queue, pixels: &[[f32; 4]], width: u32, height: u32) -> Self {
        let mut levels: Vec<(Vec<[f32; 4]>, u32, u32)> = vec![(pixels.to_vec(), width, height)];
        while let Some((last, w, h)) = levels.last()
            && (*w > 1 || *h > 1)
            && levels.len() < 12
        {
            let (nw, nh) = ((*w / 2).max(1), (*h / 2).max(1));
            let mut next = vec![[0.0f32; 4]; (nw * nh) as usize];
            for y in 0..nh {
                for x in 0..nw {
                    let mut sum = [0.0f32; 4];
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let sx = (x * 2 + dx).min(w - 1);
                        let sy = (y * 2 + dy).min(h - 1);
                        let p = last[(sy * w + sx) as usize];
                        for k in 0..4 {
                            sum[k] += p[k] * 0.25;
                        }
                    }
                    next[(y * nw + x) as usize] = sum;
                }
            }
            levels.push((next, nw, nh));
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.env"),
            size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
            mip_level_count: levels.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, (data, w, h)) in levels.iter().enumerate() {
            let half: Vec<u16> = data.iter().flat_map(|p| p.map(to_half)).collect();
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                bytemuck::cast_slice(&half),
                wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 8), rows_per_image: Some(*h) },
                wgpu::Extent3d { width: *w, height: *h, depth_or_array_layers: 1 },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        Self { _texture: texture, view, mips: levels.len() as u32 }
    }
}

fn shadow_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    shadow: &wgpu::TextureView,
    shadow_sampler: &wgpu::Sampler,
    env: &wgpu::TextureView,
    env_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("litor.shadow.bind"),
        layout,
        entries: &[
            wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(shadow) },
            wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(shadow_sampler) },
            wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(env) },
            wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(env_sampler) },
        ],
    })
}

/// Pictures on planes: reference images to build against (PRD §10).
struct Decals {
    pipeline: wgpu::RenderPipeline,
    shader: wgpu::ShaderModule,
    pipeline_layout: wgpu::PipelineLayout,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    slots: Vec<Option<DecalSlot>>,
}

struct DecalSlot {
    _texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    /// Where it is this frame, and how opaque; `None` is not drawn.
    quad: Option<([Vec3; 4], f32)>,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct DecalUniform {
    corners: [[f32; 4]; 4],
    params: [f32; 4],
}

impl Decals {
    fn new(device: &wgpu::Device, camera_layout: &wgpu::BindGroupLayout, samples: u32) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("litor.decal"),
            source: wgpu::ShaderSource::Wgsl(include_str!("decal.wgsl").into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litor.decal.layout"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("litor.decal.pipeline.layout"),
            bind_group_layouts: &[Some(camera_layout), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = Self::pipeline(device, &shader, &pipeline_layout, samples);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("litor.decal.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        Self { pipeline, shader, pipeline_layout, layout, sampler, slots: Vec::new() }
    }

    fn pipeline(device: &wgpu::Device, shader: &wgpu::ShaderModule, layout: &wgpu::PipelineLayout, samples: u32) -> wgpu::RenderPipeline {
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("litor.decal"),
            layout: Some(layout),
            vertex: wgpu::VertexState {
                module: shader,
                entry_point: Some("vs_decal"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState { cull_mode: None, ..Default::default() },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: shader,
                entry_point: Some("fs_decal"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
    }
}

/// The post-processing pass and the frame it reads from.
struct Post {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniform: wgpu::Buffer,
    target: Option<PostTarget>,
}

struct PostTarget {
    /// The frame, one sample a pixel: drawn into, or resolved into.
    view: wgpu::TextureView,
    /// Its own depth, when the frame is drawn one sample a pixel; with more
    /// it is drawn into the multisampled depth, which this then reads.
    depth: Option<wgpu::TextureView>,
    bind: wgpu::BindGroup,
    size: (u32, u32),
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PostUniform {
    params: [f32; 4],
    frame: [f32; 4],
    /// x on, y focus distance in LDU, z circle-of-confusion scale, w largest
    /// blur in pixels.
    dof: [f32; 4],
    /// x Real Photo's camera half on.
    flags: [f32; 4],
    inv_view_proj: [[f32; 4]; 4],
    eye: [f32; 4],
}

impl Post {
    fn new(device: &wgpu::Device, samples: u32) -> Self {
        let source = include_str!("post.wgsl");
        // The frame's depth is the multisampled one when there is more than
        // one sample: the same `textureLoad`, of sample 0, on another type.
        let source = if samples > 1 {
            source.replace("texture_depth_2d", "texture_depth_multisampled_2d")
        } else {
            source.to_owned()
        };
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("litor.post"),
            source: wgpu::ShaderSource::Wgsl(source.into()),
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litor.post.layout"),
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
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                // The frame's depth, for depth of field.
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: samples > 1,
                    },
                    count: None,
                },
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("litor.post.pipeline.layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("litor.post"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_post"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_post"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: COLOR_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("litor.post.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litor.post.uniform"),
            size: std::mem::size_of::<PostUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self { pipeline, layout, sampler, uniform, target: None }
    }

    /// A frame of `size` to draw into before finishing it, reading its depth
    /// from `msaa_depth` when the frame is multisampled.
    fn prepare(&mut self, device: &wgpu::Device, size: (u32, u32), msaa_depth: Option<&wgpu::TextureView>) {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.post.source"),
            size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: COLOR_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        // Its own depth, readable: depth of field needs to know how far away
        // every pixel is.
        let depth = match msaa_depth {
            Some(_) => None,
            None => Some(
                device
                    .create_texture(&wgpu::TextureDescriptor {
                        label: Some("litor.post.depth"),
                        size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                        mip_level_count: 1,
                        sample_count: 1,
                        dimension: wgpu::TextureDimension::D2,
                        format: DEPTH_FORMAT,
                        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
                        view_formats: &[],
                    })
                    .create_view(&wgpu::TextureViewDescriptor::default()),
            ),
        };
        let Some(read_depth) = msaa_depth.or(depth.as_ref()) else { return };
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("litor.post.bind"),
            layout: &self.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.uniform.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(read_depth) },
            ],
        });
        self.target = Some(PostTarget { view, depth, bind, size });
    }
}

/// How many samples a pixel is drawn with when nothing says otherwise.
///
/// Four is what smooths a brick's silhouette and its outlines without
/// costing a frame: WebGPU guarantees it for every format drawn here, and a
/// tiled GPU resolves it on chip.
pub const DEFAULT_SAMPLES: u32 = 4;

/// The most samples per pixel, up to `wanted`, that `device` can draw the
/// frame's colour and depth with. Always at least 1.
pub fn supported_samples(device: &wgpu::Device, wanted: u32) -> u32 {
    let features = device.features();
    samples_within(wanted, |n| {
        [COLOR_FORMAT, DEPTH_FORMAT]
            .iter()
            .all(|f| f.guaranteed_format_features(features).flags.sample_count_supported(n))
    })
}

/// The largest power of two up to `wanted` that `ok` accepts; 1 always is.
fn samples_within(wanted: u32, ok: impl Fn(u32) -> bool) -> u32 {
    let mut n = wanted.clamp(1, 16).next_power_of_two();
    if n > wanted.max(1) {
        n /= 2;
    }
    while n > 1 && !ok(n) {
        n /= 2;
    }
    n.max(1)
}

/// The multisampled colour and depth a frame is drawn into before it is
/// resolved to one sample a pixel.
///
/// One pair serves the plain frame and the one Real Photo finishes, since a
/// frame is one or the other: the colour resolves into whichever target the
/// frame ends in, and the depth stays readable for depth of field.
struct Msaa {
    color: wgpu::TextureView,
    depth: wgpu::TextureView,
    size: (u32, u32),
    samples: u32,
}

impl Msaa {
    fn new(device: &wgpu::Device, size: (u32, u32), samples: u32) -> Self {
        let make = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d { width: size.0, height: size.1, depth_or_array_layers: 1 },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        Self {
            color: make("litor.msaa.color", COLOR_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT),
            depth: make(
                "litor.msaa.depth",
                DEPTH_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            ),
            size,
            samples,
        }
    }

    /// Bytes it holds: four of colour and four of depth per sample.
    fn bytes(&self) -> u64 {
        u64::from(self.size.0) * u64::from(self.size.1) * u64::from(self.samples) * 8
    }
}

/// Everything drawn in the main pass. Rebuilt whole when the number of
/// samples changes, since a pipeline is made for one.
struct Pipelines {
    solid: wgpu::RenderPipeline,
    ghost: wgpu::RenderPipeline,
    ghost_front: wgpu::RenderPipeline,
    /// The same three for the faces an image is laid on: a third vertex
    /// buffer, the image as group 2. See [`textures`].
    solid_tex: wgpu::RenderPipeline,
    ghost_tex: wgpu::RenderPipeline,
    ghost_front_tex: wgpu::RenderPipeline,
    /// X-ray: every part but the kept ones, faint and writing no depth.
    xray: wgpu::RenderPipeline,
    /// X-ray: the kept parts alone, solid.
    xray_kept: wgpu::RenderPipeline,
    edges: wgpu::RenderPipeline,
    /// Outlines in a light colour, for the modes with nothing solid behind
    /// them to read against.
    edges_wire: wgpu::RenderPipeline,
    lines: wgpu::RenderPipeline,
    sky: wgpu::RenderPipeline,
    sweep: wgpu::RenderPipeline,
    /// The floor's mirror, in four steps, for a frame that has one: the sweep
    /// without its depth (so the reflection can go behind it), the model
    /// turned over — depth first, then colour, as the transparency in it
    /// would otherwise show the parts behind it — and the sweep's depth
    /// alone, put back where the mirror's was.
    sweep_flat: wgpu::RenderPipeline,
    mirror_depth: wgpu::RenderPipeline,
    mirror: wgpu::RenderPipeline,
    sweep_depth: wgpu::RenderPipeline,
    /// The marks on the studs. See [`logo`].
    logo: wgpu::RenderPipeline,
}

impl Pipelines {
    fn build(
        device: &wgpu::Device,
        layout: &wgpu::PipelineLayout,
        textured_layout: &wgpu::PipelineLayout,
        shader: &wgpu::ShaderModule,
        samples: u32,
    ) -> Self {
        let vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x4, 9 => Unorm8x4],
        };
        let uv_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 2]>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![10 => Float32x2],
        };
        let instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
                6 => Float32x4, 7 => Uint32, 8 => Uint32
            ],
        };
        let line_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<LineVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x4],
        };

        let solid = make_pipeline(
            device, samples, layout, shader, "litor.solid",
            &[Some(vertex_layout.clone()), Some(instance_layout.clone())],
            wgpu::PrimitiveTopology::TriangleList, "vs_main", "fs_main",
            true, None,
        );

        // The blended pass, in two halves.
        //
        // A transparent brick is a shell: its far wall, its tubes, and its near
        // wall all end up in the same pixel, and blending is order-dependent.
        // Drawing the back faces first and the front faces after puts them in
        // depth order for any convex-ish part, which is what a brick is — and
        // it costs one extra draw call per part rather than a per-triangle
        // sort. Without it the inside of a trans brick reads as a smear.
        let instance_layout_for_edges = instance_layout.clone();
        let vertex_layout_for_mirror = vertex_layout.clone();
        let instance_layout_for_mirror = instance_layout.clone();
        let instance_layout_for_wire = instance_layout.clone();
        let (xray_vertices, xray_instances) = (vertex_layout.clone(), instance_layout.clone());
        let (kept_vertices, kept_instances) = (vertex_layout.clone(), instance_layout.clone());
        let vertex_layout_for_front = vertex_layout.clone();
        let instance_layout_for_front = instance_layout.clone();
        // Textured faces: as the three above, with their places on the image.
        let textured_buffers =
            [Some(vertex_layout.clone()), Some(instance_layout.clone()), Some(uv_layout)];
        let solid_tex = make_pipeline(
            device, samples, textured_layout, shader, "litor.solid.textured",
            &textured_buffers,
            wgpu::PrimitiveTopology::TriangleList, "vs_tex", "fs_tex",
            true, None,
        );
        let ghost_tex = make_pipeline_with(
            device, samples, textured_layout, shader, "litor.blended.back.textured",
            &textured_buffers,
            wgpu::PrimitiveTopology::TriangleList, "vs_tex", "fs_tex",
            false, Some(wgpu::BlendState::ALPHA_BLENDING), Some(wgpu::Face::Front),
            CONTACT_BIAS,
        );
        let ghost_front_tex = make_pipeline_with(
            device, samples, textured_layout, shader, "litor.blended.front.textured",
            &textured_buffers,
            wgpu::PrimitiveTopology::TriangleList, "vs_tex", "fs_tex",
            false, Some(wgpu::BlendState::ALPHA_BLENDING), Some(wgpu::Face::Back),
            CONTACT_BIAS,
        );
        let ghost = make_pipeline_with(
            device, samples, layout, shader, "litor.blended.back",
            &[Some(vertex_layout), Some(instance_layout)],
            wgpu::PrimitiveTopology::TriangleList, "vs_main", "fs_main",
            false, Some(wgpu::BlendState::ALPHA_BLENDING), Some(wgpu::Face::Front),
            CONTACT_BIAS,
        );
        let ghost_front = make_pipeline_with(
            device, samples, layout, shader, "litor.blended.front",
            &[Some(vertex_layout_for_front), Some(instance_layout_for_front)],
            wgpu::PrimitiveTopology::TriangleList, "vs_main", "fs_main",
            false, Some(wgpu::BlendState::ALPHA_BLENDING), Some(wgpu::Face::Back),
            CONTACT_BIAS,
        );

        // Edges sit exactly on the surface they outline; `vs_edge` offsets
        // them in clip space, because WebGPU rejects `DepthBiasState` on line
        // topology.
        let edges = make_pipeline(
            device, samples, layout, shader, "litor.edges",
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<[f32; 3]>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                }),
                Some(instance_layout_for_edges),
            ],
            wgpu::PrimitiveTopology::LineList, "vs_edge", "fs_edge",
            false, Some(wgpu::BlendState::ALPHA_BLENDING),
        );

        let edges_wire = make_pipeline(
            device, samples, layout, shader, "litor.edges.wire",
            &[
                Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<[f32; 3]>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3],
                }),
                Some(instance_layout_for_wire),
            ],
            wgpu::PrimitiveTopology::LineList, "vs_edge_wire", "fs_edge",
            false, Some(wgpu::BlendState::ALPHA_BLENDING),
        );

        // X-ray: the front faces only, each part once — no far side, which
        // would double every wall — blended and writing no depth, so every
        // part shows through every other; and the parts that are to stay
        // readable drawn opaque, first, so what is in front of them blends
        // over them rather than hiding them.
        let xray = make_pipeline_with(
            device, samples, layout, shader, "litor.xray",
            &[Some(xray_vertices), Some(xray_instances)],
            wgpu::PrimitiveTopology::TriangleList, "vs_main", "fs_xray",
            false, Some(wgpu::BlendState::ALPHA_BLENDING), Some(wgpu::Face::Back),
            wgpu::DepthBiasState::default(),
        );
        let xray_kept = make_pipeline(
            device, samples, layout, shader, "litor.xray.kept",
            &[Some(kept_vertices), Some(kept_instances)],
            wgpu::PrimitiveTopology::TriangleList, "vs_main", "fs_xray_kept",
            true, None,
        );

        // The sky is a single oversized triangle at the far plane; it needs no
        // vertex data at all.
        let sky = make_pipeline_with(
            device, samples, layout, shader, "litor.sky",
            &[],
            wgpu::PrimitiveTopology::TriangleList, "vs_sky", "fs_sky",
            false, None, None, wgpu::DepthBiasState::default(),
        );

        let sweep = make_pipeline(
            device, samples, layout, shader, "litor.sweep",
            &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<[f32; 3]>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &wgpu::vertex_attr_array![0 => Float32x3],
            })],
            wgpu::PrimitiveTopology::TriangleList, "vs_sweep", "fs_sweep",
            true, None,
        );

        let lines = make_pipeline(
            device, samples, layout, shader, "litor.lines",
            &[Some(line_layout)],
            wgpu::PrimitiveTopology::LineList, "vs_line", "fs_line",
            false, Some(wgpu::BlendState::ALPHA_BLENDING),
        );

        // The floor's reflection. The model is drawn through a camera turned
        // over the floor, so what lands on screen is its mirror image, and
        // that flips every triangle: the faces to cull are the other ones.
        let mirror_buffers = [Some(vertex_layout_for_mirror), Some(instance_layout_for_mirror)];
        let sweep_buffers = [Some(wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<[f32; 3]>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3],
        })];
        let build = |label, buffers: &[Option<wgpu::VertexBufferLayout<'_>>], vs, fs, write, blend, cull, mask| {
            make_pipeline_full(
                device, samples, layout, shader, label, buffers,
                wgpu::PrimitiveTopology::TriangleList, vs, fs, write, blend, cull,
                wgpu::DepthBiasState::default(), mask,
            )
        };
        let sweep_flat = build(
            "litor.sweep.flat", &sweep_buffers, "vs_sweep", "fs_sweep",
            false, None, Some(wgpu::Face::Back), wgpu::ColorWrites::ALL,
        );
        let mirror_depth = build(
            "litor.mirror.depth", &mirror_buffers, "vs_main", "fs_mirror",
            true, None, Some(wgpu::Face::Front), wgpu::ColorWrites::empty(),
        );
        let mirror = build(
            "litor.mirror", &mirror_buffers, "vs_main", "fs_mirror",
            false, Some(wgpu::BlendState::ALPHA_BLENDING), Some(wgpu::Face::Front), wgpu::ColorWrites::ALL,
        );
        let sweep_depth = build(
            "litor.sweep.depth", &sweep_buffers, "vs_sweep", "fs_sweep",
            true, None, Some(wgpu::Face::Back), wgpu::ColorWrites::empty(),
        );
        // A mark is a flat shape a hair over a face: it takes no depth of
        // its own, and a part may be mirrored in the model, so it is seen
        // from both sides.
        let logo = make_pipeline_full(
            device, samples, layout, shader, "litor.logo", &mirror_buffers,
            wgpu::PrimitiveTopology::TriangleList, "vs_main", "fs_main",
            false, None, None, CONTACT_BIAS, wgpu::ColorWrites::ALL,
        );

        Self {
            solid, ghost, ghost_front, solid_tex, ghost_tex, ghost_front_tex, xray, xray_kept, edges, edges_wire,
            lines, sky, sweep, sweep_flat, mirror_depth, mirror, sweep_depth, logo,
        }
    }
}

/// A grow-only vertex buffer for per-frame line geometry.
struct InstanceBatchless {
    buffer: wgpu::Buffer,
    capacity: usize,
    len: u32,
}

impl Renderer {
    /// A renderer that smooths edges with [`DEFAULT_SAMPLES`], or as many as
    /// the device can.
    pub fn new(device: &wgpu::Device) -> Self {
        Self::with_samples(device, DEFAULT_SAMPLES)
    }

    /// A renderer drawing `samples` samples a pixel, or as many below that
    /// as the device can; 1 draws without smoothing.
    pub fn with_samples(device: &wgpu::Device, samples: u32) -> Self {
        let samples = supported_samples(device, samples);
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("litor.viewport"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let camera_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litor.camera"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let photo_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litor.photo"),
            size: std::mem::size_of::<PhotoUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let uniform_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let camera_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litor.camera.layout"),
            entries: &[uniform_entry(0), uniform_entry(1)],
        });

        let camera_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("litor.camera.bind"),
            layout: &camera_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: camera_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: photo_buf.as_entire_binding() },
            ],
        });

        let mirror_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litor.camera.mirror"),
            size: std::mem::size_of::<CameraUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mirror_bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("litor.camera.mirror.bind"),
            layout: &camera_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: mirror_buf.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 1, resource: photo_buf.as_entire_binding() },
            ],
        });

        // Shadow map: a depth texture the key light renders into, sampled back
        // with a comparison sampler so the hardware does the depth test and the
        // filtering in one fetch.
        let shadow_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.shadow"),
            size: wgpu::Extent3d {
                width: SHADOW_RESOLUTION,
                height: SHADOW_RESOLUTION,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let shadow_view = shadow_texture.create_view(&wgpu::TextureViewDescriptor::default());
        let shadow_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("litor.shadow.sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            compare: Some(wgpu::CompareFunction::LessEqual),
            ..Default::default()
        });

        let shadow_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("litor.shadow.layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Depth,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Comparison),
                    count: None,
                },
                // The environment: an equirectangular picture of the world
                // around the subject, with its own blurred mips.
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let env_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("litor.env.sampler"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        // Nothing samples the environment until one is loaded; wgpu clears a
        // new texture to zero, which is all a stand-in needs.
        let placeholder = Environment::blank(device);
        let shadow_bind =
            shadow_bind_group(device, &shadow_layout, &shadow_view, &shadow_sampler, &placeholder.view, &env_sampler);

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("litor.pipeline.layout"),
            bind_group_layouts: &[Some(&camera_layout), Some(&shadow_layout)],
            immediate_size: 0,
        });

        let shadow_vertex_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuVertex>() as u64,
            step_mode: wgpu::VertexStepMode::Vertex,
            attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Snorm16x4, 9 => Unorm8x4],
        };
        let shadow_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<Instance>() as u64,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &wgpu::vertex_attr_array![
                2 => Float32x4, 3 => Float32x4, 4 => Float32x4, 5 => Float32x4,
                6 => Float32x4, 7 => Uint32, 8 => Uint32
            ],
        };
        let part_textures = textures::PartTextures::new(device);
        let textured_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("litor.pipeline.layout.textured"),
            bind_group_layouts: &[Some(&camera_layout), Some(&shadow_layout), Some(&part_textures.layout)],
            immediate_size: 0,
        });
        let pipes = Pipelines::build(device, &layout, &textured_layout, &shader, samples);

        // Depth only: the shadow pass has no colour target and no fragment
        // stage at all. It also needs its *own* layout without the shadow bind
        // group — the pass writes to the very texture that group samples, and
        // binding both at once is an exclusive-usage conflict.
        let shadow_pipeline_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("litor.shadow.pipeline.layout"),
                bind_group_layouts: &[Some(&camera_layout)],
                immediate_size: 0,
            });
        let shadow = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("litor.shadow.pipeline"),
            layout: Some(&shadow_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shadow"),
                compilation_options: Default::default(),
                buffers: &[Some(shadow_vertex_layout), Some(shadow_instance_layout)],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                strip_index_format: None,
                front_face: wgpu::FrontFace::Ccw,
                // Casting from the back faces pushes acne behind the surface
                // that receives the shadow, where it cannot be seen.
                cull_mode: Some(wgpu::Face::Front),
                unclipped_depth: false,
                polygon_mode: wgpu::PolygonMode::Fill,
                conservative: false,
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::LessEqual),
                stencil: Default::default(),
                bias: wgpu::DepthBiasState { constant: 2, slope_scale: 2.0, clamp: 0.0 },
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: None,
            multiview_mask: None,
            cache: None,
        });

        let grid_colors = GridColors::default();
        let grid = build_ground_grid(device, &grid_colors);
        let sweep_quad = build_sweep_quad(device);
        let post = Post::new(device, samples);
        let decals = Decals::new(device, &camera_layout, samples);

        Self {
            device: device.clone(),
            shader,
            pipeline_layout: layout,
            textured_layout,
            pipes,
            samples,
            msaa: None,
            post,
            decals,
            shadow,
            camera_buf,
            photo_buf,
            camera_bind,
            mirror_buf,
            mirror_bind,
            shadow_view,
            shadow_bind,
            shadow_layout,
            shadow_sampler,
            env_sampler,
            env: None,
            sweep_quad,
            geometry: HashMap::new(),
            textured_parts: BTreeSet::new(),
            textures_pending: false,
            part_textures,
            batches: BTreeMap::new(),
            ghost_batches: BTreeMap::new(),
            blended_batches: BTreeMap::new(),
            grid,
            grid_colors,
            overlay: InstanceBatchless {
                buffer: device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("litor.overlay"),
                    size: 4096,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }),
                capacity: 4096 / std::mem::size_of::<LineVertex>(),
                len: 0,
            },
            targets: None,
            stats: FrameStats::default(),
            show_edges: true,
            display: DisplayMode::Shaded,
            has_kept: false,
            show_grid: true,
            clear: wgpu::Color { r: 0.043, g: 0.047, b: 0.055, a: 1.0 },
            lod: 0,
            culling: true,
            photo: PhotoParams::default(),
            show_backdrop: false,
        }
    }

    /// Draw `samples` samples a pixel, or as many below that as the device
    /// can; 1 draws without smoothing. The pipelines and the multisampled
    /// frame are made again when it changes, and nothing else is.
    pub fn set_samples(&mut self, samples: u32) {
        let samples = supported_samples(&self.device, samples);
        if samples == self.samples {
            return;
        }
        self.samples = samples;
        self.pipes = Pipelines::build(&self.device, &self.pipeline_layout, &self.textured_layout, &self.shader, samples);
        self.decals.pipeline =
            Decals::pipeline(&self.device, &self.decals.shader, &self.decals.pipeline_layout, samples);
        self.post = Post::new(&self.device, samples);
        self.msaa = None;
        if let Some(size) = self.targets.as_ref().map(|t| (t.width, t.height)) {
            self.ensure_msaa(size);
            self.post.prepare(&self.device, size, self.msaa.as_ref().map(|m| &m.depth));
        }
    }

    /// Samples a pixel is drawn with: 1 when edges are not smoothed.
    pub fn samples(&self) -> u32 {
        self.samples
    }

    /// Make the multisampled frame for `size` if it is not there already.
    /// Whether it was made.
    fn ensure_msaa(&mut self, size: (u32, u32)) -> bool {
        if self.samples <= 1 {
            self.msaa = None;
            return false;
        }
        if self.msaa.as_ref().is_some_and(|m| m.size == size && m.samples == self.samples) {
            return false;
        }
        self.msaa = Some(Msaa::new(&self.device, size, self.samples));
        true
    }

    /// Lighting, exposure and backdrop for the frame.
    pub fn set_photo(&mut self, photo: PhotoParams) {
        self.photo = photo;
    }

    pub fn photo(&self) -> PhotoParams {
        self.photo
    }

    /// Whether to draw the photographic backdrop — sky gradient and sweep.
    ///
    /// Off in BUILD, where a measured grid is more useful than a seamless
    /// floor; on in PHOTO, where the opposite is true.
    pub fn set_show_backdrop(&mut self, on: bool) {
        self.show_backdrop = on;
    }

    /// Pick a level of detail from how large the model appears on screen.
    ///
    /// `pixels_per_ldu` is the scale at the model's distance. A stud is 12 LDU
    /// across, so the thresholds are really "how many pixels wide is a stud" —
    /// below about three there is no point drawing one at all, and that is
    /// where most of a brick's triangles go.
    ///
    /// The bands overlap deliberately: switching on a single threshold makes
    /// the whole model pop as you nudge the zoom.
    pub fn set_detail_scale(&mut self, pixels_per_ldu: f32) {
        const STUD_LDU: f32 = 12.0;
        let stud_px = STUD_LDU * pixels_per_ldu;

        // Coarsen at the threshold, refine only once clearly past it.
        self.lod = match self.lod {
            0 if stud_px < 7.0 => 1,
            1 if stud_px >= 9.0 => 0,
            1 if stud_px < 2.5 => 2,
            2 if stud_px >= 3.5 => 1,
            current => current,
        };
    }

    /// The level of detail currently in use, 0 being full.
    pub fn lod(&self) -> usize {
        self.lod
    }

    pub fn set_culling(&mut self, on: bool) {
        self.culling = on;
    }

    /// The world around the subject: linear RGBA, equirectangular — or none.
    pub fn set_environment(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, image: Option<(&[[f32; 4]], u32, u32)>) {
        self.env = image.map(|(pixels, w, h)| Environment::upload(device, queue, pixels, w, h));
        let blank;
        let view = match &self.env {
            Some(env) => &env.view,
            None => {
                blank = Environment::blank(device);
                &blank.view
            }
        };
        self.shadow_bind =
            shadow_bind_group(device, &self.shadow_layout, &self.shadow_view, &self.shadow_sampler, view, &self.env_sampler);
    }

    pub fn has_environment(&self) -> bool {
        self.env.is_some()
    }

    /// Give a reference-image slot a picture, RGBA8, or take it away.
    pub fn set_decal_image(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, slot: usize, image: Option<(&[u8], u32, u32)>) {
        if self.decals.slots.len() <= slot {
            self.decals.slots.resize_with(slot + 1, || None);
        }
        let Some((rgba, width, height)) = image else {
            self.decals.slots[slot] = None;
            return;
        };
        let size = wgpu::Extent3d { width, height, depth_or_array_layers: 1 };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.decal.image"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(width * 4), rows_per_image: Some(height) },
            size,
        );
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litor.decal.uniform"),
            size: std::mem::size_of::<DecalUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("litor.decal.bind"),
            layout: &self.decals.layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.decals.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: uniform.as_entire_binding() },
            ],
        });
        self.decals.slots[slot] = Some(DecalSlot { _texture: texture, bind, uniform, quad: None });
    }

    /// Where a reference image sits this frame: its four corners, top-left
    /// first and clockwise, and how opaque it is. `None` hides it.
    pub fn set_decal_quad(&mut self, slot: usize, quad: Option<([Vec3; 4], f32)>) {
        if let Some(Some(s)) = self.decals.slots.get_mut(slot) {
            s.quad = quad;
        }
    }

    /// Whether to draw the ground grid. Off for part thumbnails.
    pub fn set_show_grid(&mut self, on: bool) {
        self.show_grid = on;
    }

    /// The ground grid's three line weights. A no-op while they are what
    /// they were; the lines are laid out again when they change.
    pub fn set_grid_colors(&mut self, colors: GridColors) {
        if colors != self.grid_colors {
            self.grid = build_ground_grid(&self.device, &colors);
            self.grid_colors = colors;
        }
    }

    /// Background colour, in linear space.
    pub fn set_clear_color(&mut self, color: wgpu::Color) {
        self.clear = color;
    }

    /// Whether to draw part outlines.
    pub fn set_show_edges(&mut self, on: bool) {
        self.show_edges = on;
    }

    pub fn show_edges(&self) -> bool {
        self.show_edges
    }

    /// How the parts are drawn: solid, as outlines, or see-through.
    /// Wireframe and X-ray draw outlines whatever [`Self::set_show_edges`]
    /// says, since without them there is little to see.
    pub fn set_display_mode(&mut self, mode: DisplayMode) {
        self.display = mode;
    }

    pub fn display_mode(&self) -> DisplayMode {
        self.display
    }

    pub fn stats(&self) -> FrameStats {
        self.stats
    }

    /// What is held on the GPU now. See [`GpuMemory`].
    pub fn memory(&self) -> GpuMemory {
        let geometry = self
            .geometry
            .values()
            .map(|g| g.vertices.size() + g.indices.size() + g.edges.size() + g.textured.as_ref().map_or(0, |t| t.uvs.size()))
            .sum::<u64>()
            + self.part_textures.bytes();
        let instances = [&self.batches, &self.ghost_batches, &self.blended_batches]
            .iter()
            .flat_map(|m| m.values())
            .map(|b| b.buffer.size())
            .sum();
        // Colour 4 bytes and depth 4 a pixel; the post frame the same again.
        let frame = self.targets.as_ref().map_or(0, |t| u64::from(t.width) * u64::from(t.height) * 8);
        // The post frame's depth is the multisampled one's when there is one.
        let post = self.post.target.as_ref().map_or(0, |t| {
            u64::from(t.size.0) * u64::from(t.size.1) * if t.depth.is_some() { 8 } else { 4 }
        });
        let frame = frame + self.msaa.as_ref().map_or(0, Msaa::bytes);
        let shadow = u64::from(SHADOW_RESOLUTION) * u64::from(SHADOW_RESOLUTION) * 4;
        // Half-float RGBA, and a third more for the mips.
        let env = self.env.as_ref().map_or(0, |e| {
            let size = e._texture.size();
            u64::from(size.width) * u64::from(size.height) * 8 * 4 / 3
        });
        GpuMemory { geometry, parts: self.geometry.len() as u32, instances, targets: frame + post + shadow + env }
    }

    /// Allocate or reuse the offscreen colour and depth targets.
    ///
    /// Returns `true` when the colour view was recreated and the caller must
    /// re-register it with egui.
    pub fn resize(&mut self, device: &wgpu::Device, width: u32, height: u32) -> bool {
        let (width, height) = (width.max(1), height.max(1));
        if self
            .targets
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height)
        {
            return false;
        }

        let make = |label, format, usage| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d { width, height, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage,
                view_formats: &[],
            })
        };

        let color_texture = make(
            "litor.viewport.color",
            COLOR_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                // COPY_SRC is what `read_pixels` and the golden-image test of
                // v0.2 §27 need, and it is also the path PHOTO export will take.
                | wgpu::TextureUsages::COPY_SRC,
        );
        let depth =
            make("litor.viewport.depth", DEPTH_FORMAT, wgpu::TextureUsages::RENDER_ATTACHMENT);

        self.ensure_msaa((width, height));
        self.post.prepare(device, (width, height), self.msaa.as_ref().map(|m| &m.depth));
        self.targets = Some(Targets {
            color: color_texture.create_view(&wgpu::TextureViewDescriptor::default()),
            color_texture,
            depth: depth.create_view(&wgpu::TextureViewDescriptor::default()),
            width,
            height,
        });
        true
    }

    pub fn color_view(&self) -> Option<&wgpu::TextureView> {
        self.targets.as_ref().map(|t| &t.color)
    }

    pub fn size(&self) -> (u32, u32) {
        self.targets.as_ref().map_or((1, 1), |t| (t.width, t.height))
    }

    /// Read the last rendered frame back as tightly packed RGBA8.
    ///
    /// Blocks until the copy completes, so this is for export and tests, not
    /// for the per-frame path. It is the groundwork for PHOTO's image export
    /// (v0.2 §22).
    pub fn read_pixels(&self, device: &wgpu::Device, queue: &wgpu::Queue) -> Option<Vec<u8>> {
        let targets = self.targets.as_ref()?;
        let (w, h) = (targets.width, targets.height);

        // copy_texture_to_buffer requires 256-byte aligned rows.
        let padded_row = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let staging = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("litor.readback"),
            size: (padded_row * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.readback") });
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &targets.color_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &staging,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_row),
                    rows_per_image: Some(h),
                },
            },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        queue.submit([encoder.finish()]);

        let (tx, rx) = std::sync::mpsc::channel();
        staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        device.poll(wgpu::PollType::wait_indefinitely()).ok()?;
        rx.recv().ok()?.ok()?;

        let view = staging.slice(..).get_mapped_range().ok()?;
        let mut pixels = Vec::with_capacity((w * h * 4) as usize);
        for row in 0..h {
            let start = (row * padded_row) as usize;
            pixels.extend_from_slice(&view[start..start + (w * 4) as usize]);
        }
        drop(view);
        staging.unmap();
        Some(pixels)
    }

    /// Upload one part's geometry now, if it is not up already.
    ///
    /// For a caller that wants to say how far through a large model it is,
    /// and to stop between parts; [`Self::set_instances`] uploads whatever
    /// is still missing.
    pub fn upload_part(&mut self, device: &wgpu::Device, catalog: &Catalog, part: PartId) {
        self.ensure_geometry(device, catalog, part);
    }

    /// Upload a part's geometry if it has not been seen before.
    fn ensure_geometry(&mut self, device: &wgpu::Device, catalog: &Catalog, part: PartId) {
        if self.geometry.contains_key(&part.0) {
            return;
        }
        let mesh = catalog.mesh(part);
        let mut geometry = upload_mesh(device, &mesh, catalog);
        geometry.source = Some(mesh);
        if geometry.textured.is_some() {
            self.textured_parts.insert(part.0);
            self.textures_pending = true;
        }
        self.geometry.insert(part.0, geometry);
    }

    /// Put on the GPU the images of textured parts uploaded without a queue
    /// to hand ([`Self::upload_part`]).
    fn bind_textures(&mut self, device: &wgpu::Device, queue: &wgpu::Queue) {
        if !self.textures_pending {
            return;
        }
        self.textures_pending = false;
        for part in &self.textured_parts {
            let Some(textured) = self.geometry.get_mut(part).and_then(|g| g.textured.as_mut()) else { continue };
            for run in &mut textured.runs {
                if run.bind.is_none() {
                    run.bind = Some(self.part_textures.bind(device, queue, &run.image));
                }
            }
        }
    }

    /// Drop every part's geometry and instance batch. A part id names a part
    /// only within one catalog, so when the catalog is replaced by another
    /// what is on the GPU under an id may be some other part's shape.
    pub fn forget_geometry(&mut self) {
        self.geometry.clear();
        self.textured_parts.clear();
        self.textures_pending = false;
        self.part_textures.clear();
        self.batches.clear();
        self.blended_batches.clear();
        self.ghost_batches.clear();
    }

    /// How many parts currently have geometry on the GPU.
    pub fn uploaded_parts(&self) -> usize {
        self.geometry.len()
    }

    /// Upload the frame's instances, grouped by part.
    pub fn set_instances(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &Catalog,
        grouped: &HashMap<PartId, Vec<Instance>>,
    ) {
        // Zero out batches that no longer have instances rather than dropping
        // the buffers, so undo/redo churn does not reallocate.
        for batch in self.batches.values_mut() {
            batch.len = 0;
        }
        for batch in self.blended_batches.values_mut() {
            batch.len = 0;
        }
        self.has_kept = false;

        for (part, instances) in grouped {
            self.ensure_geometry(device, catalog, *part);
            // A part is drawn in the solid pass or the blended one according to
            // its colour, so a model can hold both — a trans-clear windscreen
            // on a red brick — without the caller sorting anything.
            // A part printed in a transparent colour goes with the
            // transparent parts too, so what is behind the print shows.
            let translucent = self.geometry.get(&part.0).is_some_and(|g| g.translucent_paint);
            let (opaque, blended): (Vec<Instance>, Vec<Instance>) =
                instances.iter().partition(|i| i.is_opaque() && !translucent);

            self.has_kept |= opaque.iter().any(|i| i.flags & FLAGS_KEPT_IN_XRAY != 0);
            let bounds = self.geometry.get(&part.0).map_or((Vec3::ZERO, Vec3::ZERO), |g| g.bounds);
            upload(device, queue, &mut self.batches, part.0, &opaque, bounds);
            upload(device, queue, &mut self.blended_batches, part.0, &blended, bounds);
        }
        self.bind_textures(device, queue);
    }

    /// Every part that is drawn with blending, by part id.
    pub fn blended_count(&self) -> u32 {
        self.blended_batches.values().map(|b| b.len).sum()
    }

    /// The translucent part following the cursor, if any.
    pub fn set_ghost(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &Catalog,
        ghost: Option<(PartId, Instance)>,
    ) {
        let one: Vec<(PartId, Instance)> = ghost.into_iter().collect();
        self.set_ghosts(device, queue, catalog, &one);
    }

    /// Every blended instance this frame: the cursor preview and, when steps
    /// are being reviewed, the parts that belong to steps still to come.
    ///
    /// Grouped by part like the solid batches, so a hundred ghosted parts cost
    /// one draw call per distinct part rather than one each.
    pub fn set_ghosts(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        catalog: &Catalog,
        ghosts: &[(PartId, Instance)],
    ) {
        self.ghost_batches.clear();
        if ghosts.is_empty() {
            return;
        }
        let mut grouped: BTreeMap<u16, Vec<Instance>> = BTreeMap::new();
        for (part, instance) in ghosts {
            self.ensure_geometry(device, catalog, *part);
            let mut instance = *instance;
            instance.flags |= FLAG_GHOST;
            grouped.entry(part.0).or_default().push(instance);
        }
        for (part, instances) in grouped {
            let batch = InstanceBatch {
                buffer: alloc_instance_buffer(device, instances.len()),
                capacity: instances.len(),
                len: instances.len() as u32,
                clusters: Vec::new(),
                bounds: None,
            };
            queue.write_buffer(&batch.buffer, 0, bytemuck::cast_slice(&instances));
            self.ghost_batches.insert(part, batch);
        }
        self.bind_textures(device, queue);
    }

    /// Per-frame overlay lines (centre of mass, support polygon, placement).
    pub fn set_overlay(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, lines: &[LineVertex]) {
        if lines.is_empty() {
            self.overlay.len = 0;
            return;
        }
        if self.overlay.capacity < lines.len() {
            let cap = lines.len().next_power_of_two();
            self.overlay.buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("litor.overlay"),
                size: (cap * std::mem::size_of::<LineVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.overlay.capacity = cap;
        }
        queue.write_buffer(&self.overlay.buffer, 0, bytemuck::cast_slice(lines));
        self.overlay.len = lines.len() as u32;
    }

    /// Draw one frame into the renderer's own offscreen targets.
    pub fn render(&mut self, queue: &wgpu::Queue, encoder: &mut wgpu::CommandEncoder, camera: CameraView) {
        let Some(targets) = self.targets.as_ref() else { return };
        // Split the borrow: the pass needs `&self.targets` while `render_into`
        // needs `&mut self` for the stats.
        let (color, depth) = (targets.color.clone(), targets.depth.clone());
        let size = (targets.width, targets.height);
        self.render_into(queue, encoder, &color, &depth, size, camera);
    }

    /// Draw one frame into caller-supplied targets.
    ///
    /// Used for part thumbnails, which need their own small texture per part so
    /// that egui can keep sampling it after the frame that drew it.
    ///
    /// `size` is those targets' pixel dimensions; the sweep needs it to work
    /// out which part of the backdrop gradient it should be dissolving into.
    pub fn render_into(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        color: &wgpu::TextureView,
        depth: &wgpu::TextureView,
        size: (u32, u32),
        camera: CameraView,
    ) {
        queue.write_buffer(
            &self.camera_buf,
            0,
            bytemuck::bytes_of(&CameraUniform {
                view_proj: camera.view_proj.to_cols_array_2d(),
                eye: camera.eye.extend(1.0).to_array(),
                light_dir: camera.light_dir.normalize_or(Vec3::Y).extend(0.0).to_array(),
                inv_view_proj: camera.view_proj.inverse().to_cols_array_2d(),
            }),
        );
        queue.write_buffer(
            &self.photo_buf,
            0,
            bytemuck::bytes_of(&PhotoUniform::build(self.photo, size, self.env.as_ref().map(|e| e.mips))),
        );
        // The floor is the plane Y = 0 the sweep lies in. A camera that
        // looks from under it sees the model through it, which is not a
        // reflection, so there is none then.
        let reflect = self.photo.reflects(self.show_backdrop, camera.eye);
        if reflect {
            let flip = Mat4::from_cols_array(&[1.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0]);
            let view_proj = camera.view_proj * flip;
            queue.write_buffer(
                &self.mirror_buf,
                0,
                bytemuck::bytes_of(&CameraUniform {
                    view_proj: view_proj.to_cols_array_2d(),
                    eye: Vec3::new(camera.eye.x, -camera.eye.y, camera.eye.z).extend(1.0).to_array(),
                    light_dir: camera.light_dir.normalize_or(Vec3::Y).extend(0.0).to_array(),
                    inv_view_proj: view_proj.inverse().to_cols_array_2d(),
                }),
            );
        }
        // The marks on the studs are made the first frame they are drawn.
        if self.photo.stud_logo && self.lod == 0 {
            for geo in self.geometry.values_mut() {
                if matches!(geo.logo, LogoState::Unbuilt) {
                    geo.logo = match geo.source.as_deref().and_then(|m| logo::upload(&self.device, m)) {
                        Some(marks) => LogoState::Built(marks),
                        None => LogoState::None,
                    };
                }
            }
        }

        // Shadow pass. Always cleared — the main shader samples the map
        // unconditionally, and a cleared depth of 1.0 reads as "fully lit", so
        // turning shadows off costs one clear rather than a shader variant.
        {
            let mut shadow_pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("litor.shadow"),
                color_attachments: &[],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.shadow_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });

            if self.photo.shadow_strength > 0.001 {
                shadow_pass.set_pipeline(&self.shadow);
                shadow_pass.set_bind_group(0, &self.camera_bind, &[]);
                // **A caster matters if its shadow can reach the view.** A
                // part out of shot can still throw a shadow into it, so the
                // camera's frustum alone is wrong here; the part's box swept
                // away from the light, as far as anything in the subject can
                // throw, is the box to test.
                let frustum = self.culling.then(|| Frustum::of(camera.view_proj));
                let away = -self.photo.key.direction.normalize_or(Vec3::Y) * self.photo.subject_radius * 2.0;
                let sees = frustum.map(|f| {
                    move |lo: Vec3, hi: Vec3| f.sees(lo.min(lo + away), hi.max(hi + away))
                });
                // The underside tubes are never lit from above and never
                // seen: level 1 is the shadow's whole outline for less.
                let lod = self.lod.max(1);
                let mut ranges: Vec<std::ops::Range<u32>> = Vec::new();
                // Blended parts cast too: a trans brick is not a hole in the
                // light. It casts a weaker shadow than an opaque one, which
                // this pass does not model yet.
                for (part, batch) in self.batches.iter().chain(&self.blended_batches) {
                    if batch.len == 0 {
                        continue;
                    }
                    let Some(geo) = self.geometry.get(part) else { continue };
                    let indices = geo.lod_indices[lod];
                    if indices == 0 {
                        continue;
                    }
                    batch.ranges_where(sees.as_ref().map(|f| f as &dyn Fn(Vec3, Vec3) -> bool), &mut ranges);
                    if ranges.is_empty() {
                        continue;
                    }
                    shadow_pass.set_vertex_buffer(0, geo.vertices.slice(..));
                    shadow_pass.set_vertex_buffer(1, batch.buffer.slice(..));
                    shadow_pass
                        .set_index_buffer(geo.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for r in &ranges {
                        shadow_pass.draw_indexed(0..indices, 0, r.clone());
                    }
                }
            }
        }

        // A frame of another size than the last — a thumbnail's — needs its
        // own multisampled frame; and the post frame of this size reads the
        // new one's depth.
        if self.ensure_msaa(size) && self.post.target.as_ref().is_some_and(|t| t.size == size) {
            self.post.prepare(&self.device, size, self.msaa.as_ref().map(|m| &m.depth));
        }

        let mut stats = FrameStats::default();
        // With Real Photo's camera half on, the frame is drawn into the post
        // source and finished into `color` at the end. Only for a target the
        // source was sized for: a thumbnail's own small texture goes plain.
        let finish = (self.photo.real.needs_post() || self.photo.dof.enabled)
            && self.post.target.as_ref().is_some_and(|t| t.size == size);
        let source = if finish { self.post.target.as_ref().map(|t| (t.view.clone(), t.depth.clone())) } else { None };
        let draw_into = source.as_ref().map_or(color, |s| &s.0);
        let depth = source.as_ref().and_then(|s| s.1.as_ref()).unwrap_or(depth);
        // Smoothed: drawn into the multisampled frame and resolved into the
        // one-sample target at the end of the pass. Its colour is not needed
        // after that, and its depth only for depth of field.
        let msaa = self.msaa.as_ref().filter(|_| self.samples > 1).map(|m| (m.color.clone(), m.depth.clone()));
        let (attach, resolve, depth) = match &msaa {
            Some((c, d)) => (c, Some(draw_into), d),
            None => (draw_into, None, depth),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("litor.viewport"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: attach,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(self.clear),
                    store: if resolve.is_some() { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: if resolve.is_some() && !finish { wgpu::StoreOp::Discard } else { wgpu::StoreOp::Store },
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_bind_group(0, &self.camera_bind, &[]);
        pass.set_bind_group(1, &self.shadow_bind, &[]);

        // The backdrop goes down before anything else: a gradient at the far
        // plane, then the sweep it stands on.
        if self.show_backdrop {
            pass.set_pipeline(&self.pipes.sky);
            pass.draw(0..3, 0..1);
            // With a mirror the sweep leaves its depth for after, so that
            // what lies under it can be drawn.
            pass.set_pipeline(if reflect { &self.pipes.sweep_flat } else { &self.pipes.sweep });
            pass.set_vertex_buffer(0, self.sweep_quad.slice(..));
            pass.draw(0..6, 0..1);
            stats.draw_calls += 2;
        }

        // The floor's reflection: the model's opaque parts, mirrored in the
        // sweep and faded with height and with distance from the subject.
        // Depth first, then colour at that depth, so that the nearer of two
        // mirrored parts is all there is of them and none shows through.
        if reflect {
            // A part is culled by its own box in the mirror's view.
            let mirrored = self
                .culling
                .then(|| Frustum::of(camera.view_proj * Mat4::from_scale(Vec3::new(1.0, -1.0, 1.0))));
            let mut ranges: Vec<std::ops::Range<u32>> = Vec::new();
            pass.set_bind_group(0, &self.mirror_bind, &[]);
            for pipeline in [&self.pipes.mirror_depth, &self.pipes.mirror] {
                pass.set_pipeline(pipeline);
                for (part, batch) in &self.batches {
                    if batch.len == 0 {
                        continue;
                    }
                    let Some(geo) = self.geometry.get(part) else { continue };
                    // Unseen detail stays unseen in a mirror: no tubes.
                    let indices = geo.lod_indices[self.lod.max(1)];
                    if indices == 0 {
                        continue;
                    }
                    batch.ranges(mirrored.as_ref(), &mut ranges);
                    if ranges.is_empty() {
                        continue;
                    }
                    pass.set_vertex_buffer(0, geo.vertices.slice(..));
                    pass.set_vertex_buffer(1, batch.buffer.slice(..));
                    pass.set_index_buffer(geo.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for r in &ranges {
                        for plain in geo.plain(indices).into_iter().filter(|p| !p.is_empty()) {
                            pass.draw_indexed(plain, 0, r.clone());
                            stats.draw_calls += 1;
                        }
                    }
                }
            }
            pass.set_bind_group(0, &self.camera_bind, &[]);
            // The floor's own depth over the mirror's, where the floor is.
            pass.set_pipeline(&self.pipes.sweep_depth);
            pass.set_vertex_buffer(0, self.sweep_quad.slice(..));
            pass.draw(0..6, 0..1);
            stats.draw_calls += 1;
        }

        // Ground grid first — it is opaque and cheap, and gives the depth
        // buffer something to reject against.
        if self.show_grid {
            pass.set_pipeline(&self.pipes.lines);
            pass.set_vertex_buffer(0, self.grid.0.slice(..));
            pass.draw(0..self.grid.1, 0..1);
            stats.draw_calls += 1;
        }

        // What is out of view is not drawn: a box test per batch, then per
        // run of instances inside it. The shadow pass above draws everything,
        // because a part behind the camera can still cast into the picture.
        let frustum = self.culling.then(|| Frustum::of(camera.view_proj));
        let mut ranges: Vec<std::ops::Range<u32>> = Vec::new();

        let display = self.display;
        // Opaque parts.
        if display == DisplayMode::Shaded {
            pass.set_pipeline(&self.pipes.solid);
            for (part, batch) in &self.batches {
                if batch.len == 0 {
                    continue;
                }
                let Some(geo) = self.geometry.get(part) else { continue };
                let indices = geo.lod_indices[self.lod];
                if indices == 0 {
                    continue;
                }
                batch.ranges(frustum.as_ref(), &mut ranges);
                let drawn: u32 = ranges.iter().map(|r| r.end - r.start).sum();
                stats.culled += batch.len - drawn;
                if ranges.is_empty() {
                    continue;
                }
                pass.set_vertex_buffer(0, geo.vertices.slice(..));
                pass.set_vertex_buffer(1, batch.buffer.slice(..));
                pass.set_index_buffer(geo.indices.slice(..), wgpu::IndexFormat::Uint32);
                if geo.textured.is_none() {
                    for r in &ranges {
                        pass.draw_indexed(0..indices, 0, r.clone());
                        stats.draw_calls += 1;
                    }
                } else {
                    for r in &ranges {
                        for plain in geo.plain(indices).into_iter().filter(|p| !p.is_empty()) {
                            pass.draw_indexed(plain, 0, r.clone());
                            stats.draw_calls += 1;
                        }
                    }
                }
                stats.instances += drawn;
                stats.triangles += indices / 3 * drawn;
            }
            // Their textured faces, with their images.
            if !self.textured_parts.is_empty() {
                pass.set_pipeline(&self.pipes.solid_tex);
                stats.draw_calls += draw_textured(&mut pass, &self.textured_parts, &self.batches, &self.geometry, frustum.as_ref(), &mut ranges);
            }
        }
        if display == DisplayMode::XRay {
            // What is to stay readable, solid, and then everything else over
            // it, faint. Whole parts, prints and images left off: a part
            // seen through is its shape, and an image on a shape that is
            // nearly not there says nothing.
            for (pipeline, kept) in [(&self.pipes.xray_kept, true), (&self.pipes.xray, false)] {
                if kept && !self.has_kept {
                    continue;
                }
                pass.set_pipeline(pipeline);
                for (part, batch) in &self.batches {
                    if batch.len == 0 {
                        continue;
                    }
                    let Some(geo) = self.geometry.get(part) else { continue };
                    let indices = geo.lod_indices[self.lod];
                    if indices == 0 {
                        continue;
                    }
                    batch.ranges(frustum.as_ref(), &mut ranges);
                    if ranges.is_empty() {
                        continue;
                    }
                    let drawn: u32 = ranges.iter().map(|r| r.end - r.start).sum();
                    if !kept {
                        stats.culled += batch.len - drawn;
                        stats.instances += drawn;
                        stats.triangles += indices / 3 * drawn;
                    }
                    pass.set_vertex_buffer(0, geo.vertices.slice(..));
                    pass.set_vertex_buffer(1, batch.buffer.slice(..));
                    pass.set_index_buffer(geo.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for r in &ranges {
                        pass.draw_indexed(0..indices, 0, r.clone());
                        stats.draw_calls += 1;
                    }
                }
            }
        }

        // The marks on the studs, over the faces they are on.
        if self.photo.stud_logo && self.lod == 0 {
            pass.set_pipeline(&self.pipes.logo);
            for (part, batch) in &self.batches {
                if batch.len == 0 {
                    continue;
                }
                let Some(LogoState::Built(marks)) = self.geometry.get(part).map(|g| &g.logo) else { continue };
                batch.ranges(frustum.as_ref(), &mut ranges);
                if ranges.is_empty() {
                    continue;
                }
                pass.set_vertex_buffer(0, marks.vertices.slice(..));
                pass.set_vertex_buffer(1, batch.buffer.slice(..));
                pass.set_index_buffer(marks.indices.slice(..), wgpu::IndexFormat::Uint32);
                for r in &ranges {
                    pass.draw_indexed(0..marks.count, 0, r.clone());
                    stats.draw_calls += 1;
                }
            }
        }

        // Part outlines, instanced exactly like the surfaces they belong to.
        // The two modes with no solid surface to read them against draw them
        // whatever the setting says, in a light colour of their own.
        if self.show_edges || display != DisplayMode::Shaded {
            pass.set_pipeline(if display == DisplayMode::Shaded { &self.pipes.edges } else { &self.pipes.edges_wire });
            for (part, batch) in self.batches.iter().chain(&self.blended_batches) {
                if batch.len == 0 {
                    continue;
                }
                let Some(geo) = self.geometry.get(part) else { continue };
                let edge_vertices = geo.lod_edges[self.lod];
                if edge_vertices == 0 {
                    continue;
                }
                batch.ranges(frustum.as_ref(), &mut ranges);
                if ranges.is_empty() {
                    continue;
                }
                pass.set_vertex_buffer(0, geo.edges.slice(..));
                pass.set_vertex_buffer(1, batch.buffer.slice(..));
                for r in &ranges {
                    pass.draw(0..edge_vertices, r.clone());
                    stats.draw_calls += 1;
                }
            }
        }

        // Reference images: under the model where it is in front of them,
        // over the ground and the backdrop.
        for slot in self.decals.slots.iter().flatten() {
            let Some((corners, opacity)) = slot.quad else { continue };
            if opacity <= 0.0 {
                continue;
            }
            queue.write_buffer(
                &slot.uniform,
                0,
                bytemuck::bytes_of(&DecalUniform {
                    corners: corners.map(|c| c.extend(1.0).to_array()),
                    params: [opacity, 0.0, 0.0, 0.0],
                }),
            );
            pass.set_pipeline(&self.decals.pipeline);
            pass.set_bind_group(1, &slot.bind, &[]);
            pass.draw(0..6, 0..1);
            stats.draw_calls += 1;
        }
        // The decals took group 1; the parts after them want the shadow map.
        pass.set_bind_group(1, &self.shadow_bind, &[]);

        // Overlays sit on top of the model but under the ghost.
        if self.overlay.len > 0 {
            pass.set_pipeline(&self.pipes.lines);
            pass.set_vertex_buffer(0, self.overlay.buffer.slice(..));
            pass.draw(0..self.overlay.len, 0..1);
            stats.draw_calls += 1;
        }

        // Transparent parts, over the solid model that shows through them.
        //
        // Within the pass they are not sorted back to front, so two trans
        // parts overlapping each other blend in draw order rather than in
        // depth order. Sorting per instance needs the camera at upload time;
        // until then this is right for the common case — trans parts over
        // opaque ones — and wrong only where trans meets trans.
        if !self.blended_batches.is_empty() && display != DisplayMode::Wireframe {
            // Far side first, near side second: see the pipeline's note.
            for (index, pipeline) in [&self.pipes.ghost, &self.pipes.ghost_front].into_iter().enumerate() {
                pass.set_pipeline(pipeline);
                for (part, batch) in &self.blended_batches {
                    if batch.len == 0 {
                        continue;
                    }
                    let Some(geo) = self.geometry.get(part) else { continue };
                    let indices = geo.lod_indices[self.lod];
                    if indices == 0 {
                        continue;
                    }
                    batch.ranges(frustum.as_ref(), &mut ranges);
                    let drawn: u32 = ranges.iter().map(|r| r.end - r.start).sum();
                    if index == 0 {
                        stats.culled += batch.len - drawn;
                        stats.instances += drawn;
                        stats.triangles += indices / 3 * drawn;
                    }
                    if ranges.is_empty() {
                        continue;
                    }
                    pass.set_vertex_buffer(0, geo.vertices.slice(..));
                    pass.set_vertex_buffer(1, batch.buffer.slice(..));
                    pass.set_index_buffer(geo.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for r in &ranges {
                        for plain in geo.plain(indices).into_iter().filter(|p| !p.is_empty()) {
                            pass.draw_indexed(plain, 0, r.clone());
                            stats.draw_calls += 1;
                        }
                    }
                }
                if !self.textured_parts.is_empty() {
                    pass.set_pipeline([&self.pipes.ghost_tex, &self.pipes.ghost_front_tex][index]);
                    stats.draw_calls += draw_textured(
                        &mut pass,
                        &self.textured_parts,
                        &self.blended_batches,
                        &self.geometry,
                        frustum.as_ref(),
                        &mut ranges,
                    );
                }
            }
        }

        if !self.ghost_batches.is_empty() {
            // The cursor preview is a hint, not a photograph: one pass, both
            // faces, drawn last so it reads as sitting over everything.
            pass.set_pipeline(&self.pipes.ghost_front);
            for (part, batch) in &self.ghost_batches {
                let Some(geo) = self.geometry.get(part) else { continue };
                pass.set_vertex_buffer(0, geo.vertices.slice(..));
                pass.set_vertex_buffer(1, batch.buffer.slice(..));
                pass.set_index_buffer(geo.indices.slice(..), wgpu::IndexFormat::Uint32);
                // Full detail: the preview is under the cursor, and a ghosted
                // step is what the builder is looking at next.
                for plain in geo.plain(geo.lod_indices[0]).into_iter().filter(|p| !p.is_empty()) {
                    pass.draw_indexed(plain, 0, 0..batch.len);
                    stats.draw_calls += 1;
                }
            }
            if self.ghost_batches.keys().any(|p| self.textured_parts.contains(p)) {
                pass.set_pipeline(&self.pipes.ghost_front_tex);
                stats.draw_calls +=
                    draw_textured(&mut pass, &self.textured_parts, &self.ghost_batches, &self.geometry, None, &mut ranges);
            }
        }

        drop(pass);
        self.stats = stats;

        if finish && let Some(target) = &self.post.target {
            let r = self.photo.real;
            let d = self.photo.dof;
            queue.write_buffer(
                &self.post.uniform,
                0,
                bytemuck::bytes_of(&PostUniform {
                    params: if r.enabled { [r.bloom, r.vignette, r.grain, r.contrast] } else { [0.0; 4] },
                    // A fixed grain: the same photograph every time it is
                    // exported, and no shimmer while it is framed.
                    frame: [size.0 as f32, size.1 as f32, 0.0, 0.0],
                    dof: [
                        if d.enabled { 1.0 } else { 0.0 },
                        d.focus,
                        // blur(distance) is linear in 1/distance; the shader
                        // works it out from these.
                        d.focal_mm,
                        d.f_stop,
                    ],
                    flags: [if r.enabled { 1.0 } else { 0.0 }, 0.0, 0.0, 0.0],
                    inv_view_proj: camera.view_proj.inverse().to_cols_array_2d(),
                    eye: camera.eye.extend(1.0).to_array(),
                }),
            );
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("litor.post"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: color,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations { load: wgpu::LoadOp::Clear(self.clear), store: wgpu::StoreOp::Store },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.post.pipeline);
            pass.set_bind_group(0, &target.bind, &[]);
            pass.draw(0..3, 0..1);
        }
    }
}

/// Write one part's instances into its batch, growing the buffer if needed.
///
/// Empty is not the same as absent: a batch that has run dry keeps its buffer
/// so that undo/redo churn does not reallocate every frame.
fn upload(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    batches: &mut BTreeMap<u16, InstanceBatch>,
    part: u16,
    instances: &[Instance],
    bounds: (Vec3, Vec3),
) {
    if instances.is_empty() {
        if let Some(batch) = batches.get_mut(&part) {
            batch.len = 0;
            batch.clusters.clear();
            batch.bounds = None;
        }
        return;
    }
    let batch = batches.entry(part).or_insert_with(|| InstanceBatch {
        buffer: alloc_instance_buffer(device, instances.len().max(64)),
        capacity: instances.len().max(64),
        len: 0,
        clusters: Vec::new(),
        bounds: None,
    });
    if batch.capacity < instances.len() {
        let cap = instances.len().next_power_of_two();
        batch.buffer = alloc_instance_buffer(device, cap);
        batch.capacity = cap;
    }
    // Space-filling order, so each run of `CLUSTER` is one patch of the
    // model. Stable on ties, so the same model always draws the same way.
    let boxes: Vec<(Vec3, Vec3)> = instances.iter().map(|i| world_box(&i.transform, bounds.0, bounds.1)).collect();
    let (lo, hi) = boxes.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), (l, h)| (a.min(*l), b.max(*h)));
    let cell = ((hi - lo).max_element() / 1023.0).max(1.0);
    // Keys first and an unstable sort on (key, index): the index breaks
    // ties, so the order is still the same every time, and no key is
    // worked out twice.
    let mut keyed: Vec<(u32, u32)> = boxes
        .iter()
        .enumerate()
        .map(|(i, (l, h))| (morton((*l + *h) * 0.5, lo, cell), i as u32))
        .collect();
    keyed.sort_unstable();
    let order: Vec<usize> = keyed.into_iter().map(|(_, i)| i as usize).collect();
    let sorted: Vec<Instance> = order.iter().map(|i| instances[*i]).collect();
    batch.clusters = order
        .chunks(CLUSTER)
        .enumerate()
        .map(|(n, run)| {
            let (lo, hi) = run.iter().fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), i| {
                (a.min(boxes[*i].0), b.max(boxes[*i].1))
            });
            Cluster { start: (n * CLUSTER) as u32, len: run.len() as u32, lo, hi }
        })
        .collect();
    batch.bounds = Some((lo, hi));
    queue.write_buffer(&batch.buffer, 0, bytemuck::cast_slice(&sorted));
    batch.len = instances.len() as u32;
}

fn alloc_instance_buffer(device: &wgpu::Device, capacity: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.instances"),
        size: (capacity * std::mem::size_of::<Instance>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// Write `bytes` to the start of a buffer made mapped at creation, and unmap
/// it.
///
/// On a device that has been lost the buffer is invalid and will not map;
/// then nothing is written, and the loss is the device's to report — a
/// render to keep checks for it (`export::Gpu::guarded`) rather than
/// panicking here.
fn fill_mapped(buffer: &wgpu::Buffer, bytes: &[u8]) {
    if let Ok(mut range) = buffer.slice(..).get_mapped_range_mut() {
        range.slice(..bytes.len()).copy_from_slice(bytes);
    }
    buffer.unmap();
}

fn upload_mesh(device: &wgpu::Device, mesh: &litor_parts::Mesh, catalog: &Catalog) -> PartGeometry {
    let (vertices, translucent_paint) = gpu_vertices(mesh, catalog);

    let vbuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.part.vertices"),
        size: (vertices.len() * std::mem::size_of::<GpuVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    fill_mapped(&vbuf, bytemuck::cast_slice(&vertices));

    let ibuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.part.indices"),
        size: (mesh.indices.len() * 4) as u64,
        usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    fill_mapped(&ibuf, bytemuck::cast_slice(&mesh.indices));

    let edge_points: Vec<[f32; 3]> = mesh.edges.iter().flatten().copied().collect();
    let ebuf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.part.edges"),
        // A zero-sized buffer is invalid, so keep a one-vertex stub for parts
        // that have no edges.
        size: (edge_points.len().max(1) * std::mem::size_of::<[f32; 3]>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    fill_mapped(&ebuf, bytemuck::cast_slice(&edge_points));

    PartGeometry {
        vertices: vbuf,
        indices: ibuf,
        lod_indices: mesh.lod_indices,
        edges: ebuf,
        // Two vertices per edge segment.
        lod_edges: mesh.lod_edges.map(|n| n * 2),
        bounds: {
            let (lo, hi) = mesh.bounds();
            (Vec3::from(lo), Vec3::from(hi))
        },
        translucent_paint,
        textured: textures::upload(device, mesh),
        source: None,
        logo: LogoState::Unbuilt,
    }
}

/// Draw the textured faces of these parts' instances in `batches`, with
/// whichever textured pipeline is set. The draw calls it took.
fn draw_textured(
    pass: &mut wgpu::RenderPass<'_>,
    parts: &BTreeSet<u16>,
    batches: &BTreeMap<u16, InstanceBatch>,
    geometry: &HashMap<u16, PartGeometry>,
    frustum: Option<&Frustum>,
    ranges: &mut Vec<Range<u32>>,
) -> u32 {
    let mut calls = 0;
    for part in parts {
        let Some(batch) = batches.get(part).filter(|b| b.len > 0) else { continue };
        let Some(geo) = geometry.get(part) else { continue };
        let Some(textured) = geo.textured() else { continue };
        batch.ranges(frustum, ranges);
        if ranges.is_empty() {
            continue;
        }
        pass.set_vertex_buffer(0, geo.vertices.slice(..));
        pass.set_vertex_buffer(1, batch.buffer.slice(..));
        pass.set_vertex_buffer(2, textured.uvs.slice(..));
        pass.set_index_buffer(geo.indices.slice(..), wgpu::IndexFormat::Uint32);
        for run in &textured.runs {
            let Some(bind) = &run.bind else { continue };
            pass.set_bind_group(2, &**bind, &[]);
            for r in ranges.iter() {
                pass.draw_indexed(run.indices.clone(), 0, r.clone());
                calls += 1;
            }
        }
    }
    calls
}

/// A mesh's vertices as the GPU reads them, and whether a face is printed
/// in a colour that is not opaque.
///
/// A face colour is looked up once per code rather than once per vertex: a
/// printed head has a handful of codes over thousands of vertices.
fn gpu_vertices(mesh: &litor_parts::Mesh, catalog: &Catalog) -> (Vec<GpuVertex>, bool) {
    let mut seen: HashMap<u16, (i16, [u8; 4])> = HashMap::new();
    let mut translucent = false;
    let vertices = mesh
        .vertices
        .iter()
        .enumerate()
        .map(|(i, v)| {
            let (tag, rgba) = match mesh.vertex_colors.get(i) {
                Some(code) => *seen.entry(*code).or_insert_with(|| paint_of(*code, catalog)),
                None => (paint::OWN, [0; 4]),
            };
            translucent |= tag >= paint::FIXED && rgba[3] < 255;
            let [x, y, z] = v.normal;
            GpuVertex { position: v.position, normal: [snorm16(x), snorm16(y), snorm16(z), tag], paint: rgba }
        })
        .collect();
    (vertices, translucent)
}

/// A unit quad in the XZ plane. `vs_sweep` scales it, so the subject's size
/// never requires rebuilding it.
fn build_sweep_quad(device: &wgpu::Device) -> wgpu::Buffer {
    let corners: [[f32; 3]; 6] = [
        [-1.0, 0.0, -1.0],
        [-1.0, 0.0, 1.0],
        [1.0, 0.0, 1.0],
        [-1.0, 0.0, -1.0],
        [1.0, 0.0, 1.0],
        [1.0, 0.0, -1.0],
    ];
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.sweep"),
        size: std::mem::size_of_val(&corners) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    fill_mapped(&buf, bytemuck::cast_slice(&corners));
    buf
}

/// The colours of the ground grid's lines, in linear light, as RGBA: the two
/// axes through the origin, every eighth stud, and the rest. Dark by default;
/// whoever draws on a light ground passes lines darker than it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridColors {
    pub axis: [f32; 4],
    pub major: [f32; 4],
    pub minor: [f32; 4],
}

impl Default for GridColors {
    fn default() -> Self {
        Self {
            axis: [0.24, 0.27, 0.33, 1.0],
            major: [0.115, 0.125, 0.15, 1.0],
            minor: [0.075, 0.08, 0.095, 1.0],
        }
    }
}

/// Baseplate-style ground grid: a line per stud, emphasised every 8.
fn build_ground_grid(device: &wgpu::Device, colors: &GridColors) -> (wgpu::Buffer, u32) {
    const HALF: i32 = 32;
    let pitch = litor_model::LDU_PER_STUD;
    let extent = HALF as f32 * pitch;

    let mut verts = Vec::new();
    for i in -HALF..=HALF {
        let p = i as f32 * pitch;
        // Values are linear; the sRGB target roughly doubles their apparent
        // lightness, so these are darker than they look here.
        let c = if i == 0 {
            colors.axis
        } else if i % 8 == 0 {
            colors.major
        } else {
            colors.minor
        };
        verts.push(LineVertex::new(Vec3::new(p, 0.0, -extent), c));
        verts.push(LineVertex::new(Vec3::new(p, 0.0, extent), c));
        verts.push(LineVertex::new(Vec3::new(-extent, 0.0, p), c));
        verts.push(LineVertex::new(Vec3::new(extent, 0.0, p), c));
    }

    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.grid"),
        size: (verts.len() * std::mem::size_of::<LineVertex>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: true,
    });
    fill_mapped(&buf, bytemuck::cast_slice(&verts));

    (buf, verts.len() as u32)
}

#[allow(clippy::too_many_arguments)]
fn make_pipeline(
    device: &wgpu::Device,
    samples: u32,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    topology: wgpu::PrimitiveTopology,
    vs: &str,
    fs: &str,
    depth_write: bool,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    // Lines and translucent geometry have no meaningful backface.
    let cull = (topology == wgpu::PrimitiveTopology::TriangleList && blend.is_none())
        .then_some(wgpu::Face::Back);
    make_pipeline_with(
        device, samples, layout, shader, label, buffers, topology, vs, fs, depth_write, blend, cull,
        wgpu::DepthBiasState::default(),
    )
}

/// As [`make_pipeline`], but with the face culling stated explicitly.
#[allow(clippy::too_many_arguments)]
fn make_pipeline_with(
    device: &wgpu::Device,
    samples: u32,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    topology: wgpu::PrimitiveTopology,
    vs: &str,
    fs: &str,
    depth_write: bool,
    blend: Option<wgpu::BlendState>,
    cull_mode: Option<wgpu::Face>,
    bias: wgpu::DepthBiasState,
) -> wgpu::RenderPipeline {
    make_pipeline_full(
        device, samples, layout, shader, label, buffers, topology, vs, fs, depth_write, blend, cull_mode, bias,
        wgpu::ColorWrites::ALL,
    )
}

/// As [`make_pipeline_with`], and with the colour channels it writes stated:
/// none, for a pass that is only there for its depth.
#[allow(clippy::too_many_arguments)]
fn make_pipeline_full(
    device: &wgpu::Device,
    samples: u32,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    label: &str,
    buffers: &[Option<wgpu::VertexBufferLayout<'_>>],
    topology: wgpu::PrimitiveTopology,
    vs: &str,
    fs: &str,
    depth_write: bool,
    blend: Option<wgpu::BlendState>,
    cull_mode: Option<wgpu::Face>,
    bias: wgpu::DepthBiasState,
    write_mask: wgpu::ColorWrites,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vs),
            compilation_options: Default::default(),
            buffers,
        },
        primitive: wgpu::PrimitiveState {
            topology,
            strip_index_format: None,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode,
            unclipped_depth: false,
            polygon_mode: wgpu::PolygonMode::Fill,
            conservative: false,
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(depth_write),
            depth_compare: Some(wgpu::CompareFunction::LessEqual),
            stencil: Default::default(),
            bias,
        }),
        multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: COLOR_FORMAT,
                blend,
                write_mask,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn samples_fall_back_to_what_the_device_can() {
        assert_eq!(samples_within(4, |_| true), 4);
        assert_eq!(samples_within(4, |n| n <= 2), 2, "a device without 4x gets 2x");
        assert_eq!(samples_within(4, |_| false), 1, "and one without either draws plain");
        assert_eq!(samples_within(1, |_| true), 1, "off is off");
        assert_eq!(samples_within(0, |_| true), 1);
        assert_eq!(samples_within(6, |_| true), 4, "never more than asked");
    }

    #[test]
    fn instance_is_gpu_aligned() {
        // 16 floats + 4 floats + 4 u32 = 96 bytes, a multiple of 16.
        assert_eq!(std::mem::size_of::<Instance>(), 96);
        assert_eq!(std::mem::size_of::<Instance>() % 16, 0);
    }

    #[test]
    fn camera_uniform_is_gpu_aligned() {
        assert_eq!(std::mem::size_of::<CameraUniform>() % 16, 0);
    }

    #[test]
    fn detail_coarsens_as_the_model_shrinks_on_screen() {
        let mut lod = 0usize;
        // Reproduce `set_detail_scale`'s ladder without needing a GPU.
        let step = |lod: usize, stud_px: f32| match lod {
            0 if stud_px < 7.0 => 1,
            1 if stud_px >= 9.0 => 0,
            1 if stud_px < 2.5 => 2,
            2 if stud_px >= 3.5 => 1,
            current => current,
        };

        for stud_px in [20.0, 8.0, 3.0, 1.0] {
            lod = step(lod, stud_px);
        }
        assert_eq!(lod, 2, "zoomed right out, studs should be dropped");

        for stud_px in [3.6, 10.0, 30.0] {
            lod = step(lod, stud_px);
        }
        assert_eq!(lod, 0, "zooming back in restores full detail");
    }

    #[test]
    fn the_detail_bands_overlap_so_the_model_does_not_flicker() {
        let step = |lod: usize, stud_px: f32| match lod {
            0 if stud_px < 7.0 => 1,
            1 if stud_px >= 9.0 => 0,
            1 if stud_px < 2.5 => 2,
            2 if stud_px >= 3.5 => 1,
            current => current,
        };
        // At 8 px a stud sits between the two thresholds: whichever level we
        // are already on must survive.
        assert_eq!(step(0, 8.0), 0);
        assert_eq!(step(1, 8.0), 1);
        // Likewise at 3 px, between levels 1 and 2.
        assert_eq!(step(1, 3.0), 1);
        assert_eq!(step(2, 3.0), 2);
    }

    #[test]
    fn thumbnail_framing_stands_off_the_part() {
        let (lo, hi) = (Vec3::new(-40.0, 0.0, -20.0), Vec3::new(40.0, 28.0, 20.0));
        let camera = thumbnail_camera(lo, hi);
        assert!((camera.eye - (lo + hi) * 0.5).length() > 40.0, "camera is inside the part");
        assert!(camera.view_proj.is_finite());
    }

    #[test]
    fn a_tiny_part_is_not_framed_from_inside_itself() {
        // A 1 x 1 plate is only 20 x 8 x 20 LDU.
        let camera = thumbnail_camera(Vec3::new(-10.0, 0.0, -10.0), Vec3::new(10.0, 8.0, 10.0));
        assert!((camera.eye - Vec3::new(0.0, 4.0, 0.0)).length() > 10.0);
    }

    #[test]
    fn flags_do_not_overlap() {
        let all = [FLAG_SELECTED, FLAG_HOVERED, FLAG_INVALID, FLAG_NEW, FLAG_PLAIN, FLAG_DIMMED, FLAG_GHOST];
        for (i, a) in all.iter().enumerate() {
            assert_eq!(a.count_ones(), 1);
            for b in &all[i + 1..] {
                assert_eq!(a & b, 0);
            }
        }
    }

    #[test]
    fn a_vertex_is_no_larger_for_carrying_a_print() {
        // Position and normal as three floats each were 24 bytes; so is this.
        assert_eq!(std::mem::size_of::<GpuVertex>(), 24);
    }

    fn triangle() -> Vec<litor_parts::geometry::Vertex> {
        [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]]
            .map(|position| litor_parts::geometry::Vertex { position, normal: [0.0, 1.0, 0.0] })
            .to_vec()
    }

    #[test]
    fn a_plain_part_is_all_its_own_colour() {
        let catalog = Catalog::new();
        let mesh = litor_parts::Mesh::from_triangles(triangle(), vec![0, 1, 2]);
        let (vertices, translucent) = gpu_vertices(&mesh, &catalog);
        assert!(!translucent);
        for v in vertices {
            assert_eq!(v.normal, [0, 32767, 0, paint::OWN]);
            assert_eq!(v.paint, [0; 4]);
        }
    }

    #[test]
    fn a_printed_face_carries_its_colour_and_its_material() {
        let catalog = Catalog::new();
        let mut verts = triangle();
        verts.extend(triangle());
        verts.extend(triangle());
        verts.extend(triangle());
        let mut mesh = litor_parts::Mesh::from_triangles(verts, (0..12).collect());
        // Own colour, edge colour, black, trans-clear.
        mesh.vertex_colors = [16u16, 24, 0, 47].iter().flat_map(|c| [*c; 3]).collect();
        let (v, translucent) = gpu_vertices(&mesh, &catalog);
        assert_eq!(v[0].normal[3], paint::OWN);
        assert_eq!(v[3].normal[3], paint::EDGE);

        let black = catalog.color(0);
        assert_eq!(v[6].normal[3], paint::FIXED + material_of(black.material) as i16);
        assert_eq!(v[6].paint, [black.rgb[0], black.rgb[1], black.rgb[2], 255]);

        let clear = catalog.color(47);
        assert!(clear.alpha < 255, "trans-clear is see-through");
        assert_eq!(v[9].normal[3], paint::FIXED + material::TRANSPARENT as i16);
        assert_eq!(v[9].paint[3], clear.alpha);
        assert!(translucent, "a see-through print sends the part to the blended pass");
        // Every tag fits what the shader reads back.
        assert!(v.iter().all(|v| (0..paint::FIXED + material::COUNT as i16).contains(&v.normal[3])));
    }

    #[test]
    fn dimming_pushes_toward_grey_and_keeps_alpha() {
        let d = dimmed([1.0, 0.0, 0.32, 0.5]);
        assert!((d[0] - (1.0 - 0.68 * 0.55)).abs() < 1e-6);
        assert!((d[1] - 0.32 * 0.55).abs() < 1e-6);
        assert!((d[2] - 0.32).abs() < 1e-6);
        assert_eq!(d[3], 0.5);
    }
}

#[cfg(test)]
mod culling_tests {
    use super::*;

    fn camera() -> Mat4 {
        glam::camera::rh::proj::directx::perspective(0.8, 1.0, 1.0, 1000.0)
            * glam::camera::rh::view::look_at_mat4(Vec3::new(0.0, 0.0, 100.0), Vec3::ZERO, Vec3::Y)
    }

    #[test]
    fn the_frustum_sees_what_is_in_front_and_not_behind_or_beside() {
        let f = Frustum::of(camera());
        assert!(f.sees(Vec3::splat(-5.0), Vec3::splat(5.0)), "straight ahead");
        assert!(!f.sees(Vec3::new(-5.0, -5.0, 200.0), Vec3::new(5.0, 5.0, 210.0)), "behind the camera");
        assert!(!f.sees(Vec3::new(500.0, -5.0, -5.0), Vec3::new(510.0, 5.0, 5.0)), "far off to the side");
        assert!(!f.sees(Vec3::new(-5.0, -5.0, -2000.0), Vec3::new(5.0, 5.0, -1990.0)), "past the far plane");
        assert!(f.sees(Vec3::new(-1000.0, -5.0, -5.0), Vec3::new(1000.0, 5.0, 5.0)), "a box through the view");
    }

    #[test]
    fn a_turned_box_is_still_contained() {
        let m = Mat4::from_rotation_y(0.7) * Mat4::from_translation(Vec3::new(10.0, 0.0, 0.0));
        let (lo, hi) = world_box(&m.to_cols_array(), Vec3::new(-10.0, 0.0, -20.0), Vec3::new(10.0, 24.0, 20.0));
        for corner in [Vec3::new(-10.0, 0.0, -20.0), Vec3::new(10.0, 24.0, 20.0), Vec3::new(10.0, 0.0, -20.0)] {
            let p = m.transform_point3(corner);
            assert!(p.cmpge(lo - 1e-4).all() && p.cmple(hi + 1e-4).all(), "{p:?} outside {lo:?}..{hi:?}");
        }
    }

    #[test]
    fn nearby_points_are_near_in_the_order() {
        let o = Vec3::ZERO;
        let a = morton(Vec3::new(1.0, 1.0, 1.0), o, 1.0);
        let b = morton(Vec3::new(2.0, 1.0, 1.0), o, 1.0);
        let far = morton(Vec3::new(900.0, 900.0, 900.0), o, 1.0);
        assert!(a.abs_diff(b) < a.abs_diff(far));
    }
}

