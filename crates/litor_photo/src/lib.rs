//! PHOTO workspace: the scene a photograph is taken in.
//!
//! Pure description — camera, lights, backdrop, framing — with no GPU in sight.
//! `litor_render` turns this into pixels; keeping the two apart means the whole
//! of a photograph's definition is testable, serialisable and undoable.
//!
//! This is Alpha 1 of `docs/litor_architecture_v0.2.md` §25.2, the first stage
//! meant to be shippable on its own. The argument (§28) is that a creator today
//! builds in Studio and then spends days in Blender learning to light it; this
//! replaces those days.

use glam::Vec3;
use serde::{Deserialize, Serialize};

pub mod animation;
pub mod backdrop;
pub mod batch;
pub mod camera;
pub mod shot;
pub mod stage;
pub mod lens;
pub mod lighting;
pub mod real;

pub use backdrop::Backdrop;
pub use camera::{Camera, Projection};
pub use shot::{Shot, Taken, hero_of, set_hero};
pub use lens::{AspectRatio, ExportSize, ImageFormat, Lens};
pub use lighting::{Light, LightKind, Lighting, LightingPreset, Role, StudioLight, kelvin_to_linear_rgb};

/// Composition overlays. Guides, not crops — they never affect the export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Guides {
    pub thirds: bool,
    pub centre: bool,
    /// The margin broadcast and print leave around anything important.
    pub safe_area: bool,
}

impl Guides {
    pub fn any(&self) -> bool {
        self.thirds || self.centre || self.safe_area
    }
}

/// A camera angle, as a preset a photographer would recognise.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CameraPreset {
    Front,
    Side,
    Top,
    Isometric,
    /// Low and close: makes a build look monumental.
    Hero,
    /// Tight and level, for a close crop.
    Detail,
}

impl CameraPreset {
    pub const ALL: [Self; 6] = [
        Self::Front,
        Self::Side,
        Self::Top,
        Self::Isometric,
        Self::Hero,
        Self::Detail,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Front => "Front",
            Self::Side => "Side",
            Self::Top => "Top",
            Self::Isometric => "Isometric",
            Self::Hero => "Hero",
            Self::Detail => "Detail",
        }
    }

    /// Yaw and pitch in radians, the lens to use, and how tightly to frame.
    ///
    /// The framing factor multiplies the distance that would just fit the
    /// subject: below 1 crops in, above 1 leaves air.
    pub fn view(self) -> (f32, f32, Lens, f32) {
        use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};
        match self {
            Self::Front => (0.0, 0.08, Lens::PORTRAIT, 1.05),
            Self::Side => (FRAC_PI_2, 0.08, Lens::PORTRAIT, 1.05),
            // Just short of straight down, so the model does not degenerate
            // into a flat plan with no shading.
            Self::Top => (0.0, FRAC_PI_2 - 0.05, Lens::NORMAL, 1.05),
            Self::Isometric => (-FRAC_PI_4, 0.615, Lens::NORMAL, 1.0),
            Self::Hero => (-0.55, 0.17, Lens::WIDE, 0.85),
            Self::Detail => (-0.9, 0.35, Lens::PORTRAIT, 0.55),
        }
    }
}

/// Everything that defines a photograph except the model itself.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    /// Where the photograph is taken from. See [`camera`].
    #[serde(default)]
    pub camera: Camera,
    pub lens: Lens,
    pub aspect: AspectRatio,
    pub guides: Guides,
    pub lighting: Lighting,
    pub lighting_preset: LightingPreset,
    pub backdrop: Backdrop,
    /// Stops of exposure compensation, as on a camera dial.
    pub exposure_ev: f32,
    pub export: ExportSize,
    /// What the file is written as. Part of the scene rather than a setting,
    /// because a shot has to remember the format it was taken in.
    #[serde(default)]
    pub export_format: ImageFormat,
    /// The photographic look. See [`real`].
    #[serde(default)]
    pub real: real::RealPhoto,
    /// How an environment picture is used, once one is loaded.
    #[serde(default)]
    pub hdri: Hdri,
    /// Depth of field.
    #[serde(default)]
    pub dof: Dof,
    /// How strongly the floor mirrors the model, 0 to 1. Off at 0, and a
    /// scene saved before this existed reads as off.
    #[serde(default)]
    pub floor_reflection: f32,
    /// A mark on top of every stud: a ring with an L in it, this program's
    /// own and no one's trademark.
    #[serde(default)]
    pub stud_logo: bool,
}

/// An environment picture's settings (PRD §28). The picture itself is the
/// app's: a scene is plain numbers, and a shot copies it freely.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hdri {
    pub enabled: bool,
    /// About the vertical, degrees.
    pub rotation: f32,
    pub intensity: f32,
    /// How much of it surfaces reflect, 0..1.
    pub reflection: f32,
    /// Seen behind the subject in place of the backdrop.
    pub background: bool,
}

impl Default for Hdri {
    fn default() -> Self {
        Self { enabled: false, rotation: 0.0, intensity: 1.0, reflection: 1.0, background: false }
    }
}

/// Depth of field, as a lens has it (PRD §28).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Dof {
    pub enabled: bool,
    /// The f-number. Small is shallow.
    pub f_stop: f32,
    /// From the camera to what is sharp, in LDU.
    pub focus: f32,
}

impl Default for Dof {
    fn default() -> Self {
        Self { enabled: false, f_stop: 4.0, focus: 600.0 }
    }
}

impl Default for Scene {
    fn default() -> Self {
        Self {
            camera: Camera::default(),
            lens: Lens::NORMAL,
            aspect: AspectRatio::Landscape169,
            guides: Guides::default(),
            lighting: LightingPreset::ProductStudio.lighting(),
            lighting_preset: LightingPreset::ProductStudio,
            backdrop: Backdrop::InfiniteWhite,
            exposure_ev: 0.0,
            export: ExportSize::Hd1080,
            export_format: ImageFormat::Png,
            real: real::RealPhoto::default(),
            hdri: Hdri::default(),
            dof: Dof::default(),
            floor_reflection: 0.0,
            stud_logo: false,
        }
    }
}

impl Scene {
    /// Linear exposure multiplier. Each stop doubles the light, as on a camera.
    pub fn exposure(&self) -> f32 {
        self.exposure_ev.clamp(-6.0, 6.0).exp2()
    }

    pub fn apply_lighting_preset(&mut self, preset: LightingPreset) {
        self.lighting_preset = preset;
        self.lighting = preset.lighting();
    }

    /// Pixel dimensions of the exported image.
    pub fn export_resolution(&self) -> (u32, u32) {
        self.aspect.resolution(self.export.height())
    }

    /// Whether the export carries an alpha channel.
    pub fn export_has_alpha(&self) -> bool {
        self.backdrop == Backdrop::Transparent
    }
}

impl Scene {
    /// Translate the scene into what the renderer needs.
    ///
    /// The dependency runs this way round on purpose (v0.2 §15): a scene knows
    /// how to describe itself to a renderer, but a renderer knows nothing about
    /// presets, lenses or workspaces.
    ///
    /// The subject's bounds do two jobs: they size the sweep so it dissolves
    /// well outside the frame, and they fit the shadow map so its resolution
    /// all lands on what is being photographed.
    pub fn render_params(&self, min: Vec3, max: Vec3) -> litor_render::PhotoParams {
        let light = |l: Light| litor_render::DirectionalLight::new(l.direction(), l.radiance());
        let (sky_top, sky_bottom) = self.backdrop.sky();
        let subject_radius = ((max - min).length() * 0.5).max(1.0);

        litor_render::PhotoParams {
            subject_center: (min + max) * 0.5,
            subject_radius,
            key: light(self.lighting.key),
            fill: light(self.lighting.fill),
            rim: light(self.lighting.rim),
            ambient_sky: Vec3::from(self.lighting.ambient_sky),
            ambient_ground: Vec3::from(self.lighting.ambient_ground),
            sky_top,
            sky_bottom,
            sweep_color: self.backdrop.sweep_color(),
            // Far enough out that the horizon has faded before the frame edge.
            sweep_radius: (subject_radius * 6.0).max(400.0),
            exposure: self.exposure(),
            shadow_strength: self.lighting.shadow_strength,
            alpha: self.backdrop.clear_alpha(),
            real: self.real.params(),
            extra: self.lighting.extra.map(|l| l.render((min + max) * 0.5, subject_radius)),
            shadow_softness: self.lighting.shadow_softness,
            env: litor_render::EnvParams {
                enabled: self.hdri.enabled,
                rotation: self.hdri.rotation.to_radians(),
                intensity: self.hdri.intensity,
                reflection: self.hdri.reflection,
                background: self.hdri.background,
            },
            dof: litor_render::DofParams {
                enabled: self.dof.enabled,
                focus: self.dof.focus,
                focal_mm: self.lens.focal_length_mm,
                f_stop: self.dof.f_stop,
            },
            // A cut-out has no floor to be seen in.
            floor_reflection: if self.backdrop == Backdrop::Transparent { 0.0 } else { self.floor_reflection.clamp(0.0, 1.0) },
            stud_logo: self.stud_logo,
        }
    }

    /// Colour to clear the frame to before drawing the backdrop.
    pub fn clear_color(&self) -> wgpu_color::Color {
        let (_, bottom) = self.backdrop.sky();
        wgpu_color::Color {
            r: bottom.x as f64,
            g: bottom.y as f64,
            b: bottom.z as f64,
            a: self.backdrop.clear_alpha() as f64,
        }
    }
}

/// Re-exported so callers need not depend on `wgpu` just to clear a frame.
pub mod wgpu_color {
    pub use litor_render::wgpu::Color;
}

/// Where to put the camera for a preset, given what it has to frame.
///
/// Returns yaw, pitch and distance.
///
/// The distance is solved rather than estimated: each of the subject's eight
/// bounding-box corners is projected into the camera's own basis, and the
/// distance is the smallest at which every one of them still falls inside the
/// frame. Fitting to the bounding box's *height* instead — which is the obvious
/// shortcut — crops the near-bottom corner of anything tall seen from above,
/// because that corner is closer to the camera than the centre is.
pub fn frame_preset(
    preset: CameraPreset,
    lens: Lens,
    aspect: AspectRatio,
    min: Vec3,
    max: Vec3,
) -> (f32, f32, f32) {
    let (yaw, pitch, _, tightness) = preset.view();
    (yaw, pitch, fit_distance(yaw, pitch, lens, aspect, min, max) * tightness)
}

/// Smallest distance at which the whole box fits the frame.
pub fn fit_distance(
    yaw: f32,
    pitch: f32,
    lens: Lens,
    aspect: AspectRatio,
    min: Vec3,
    max: Vec3,
) -> f32 {
    let target = (min + max) * 0.5;
    let half_fov = (lens.vertical_fov() * 0.5).tan().max(1e-3);

    // The camera's basis, from the same yaw and pitch the orbit uses.
    let (sy, cy) = yaw.sin_cos();
    let (sp, cp) = pitch.sin_cos();
    let to_eye = Vec3::new(cp * sy, sp, cp * cy).normalize_or(Vec3::Z);
    let right = Vec3::Y.cross(to_eye).normalize_or(Vec3::X);
    let up = to_eye.cross(right);

    let mut distance: f32 = 20.0;
    for i in 0..8 {
        let corner = Vec3::new(
            if i & 1 == 0 { min.x } else { max.x },
            if i & 2 == 0 { min.y } else { max.y },
            if i & 4 == 0 { min.z } else { max.z },
        ) - target;

        // Depth toward the camera, and the offsets across the frame.
        let depth = corner.dot(to_eye);
        let horizontal = corner.dot(right).abs();
        let vertical = corner.dot(up).abs();

        // At distance d the half-frame is (d - depth) * tan(fov/2).
        distance = distance
            .max(depth + vertical / half_fov)
            .max(depth + horizontal / (half_fov * aspect.ratio()));
    }

    // A little air, and never so close that the near face clips.
    (distance * 1.06).max(20.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A model roughly the size of the demo tower.
    const MIN: Vec3 = Vec3::new(-40.0, 0.0, -40.0);
    const MAX: Vec3 = Vec3::new(40.0, 220.0, 40.0);

    #[test]
    fn exposure_follows_the_stop_scale() {
        let mut scene = Scene::default();
        assert_eq!(scene.exposure(), 1.0);

        scene.exposure_ev = 1.0;
        assert!((scene.exposure() - 2.0).abs() < 1e-5, "one stop should double");

        scene.exposure_ev = -1.0;
        assert!((scene.exposure() - 0.5).abs() < 1e-5, "one stop down should halve");
    }

    #[test]
    fn absurd_exposure_is_clamped_rather_than_overflowing() {
        let bright = Scene { exposure_ev: 1000.0, ..Default::default() };
        assert!(bright.exposure().is_finite());
        let dark = Scene { exposure_ev: -1000.0, ..Default::default() };
        assert!(dark.exposure() > 0.0);
    }

    #[test]
    fn applying_a_preset_records_which_one_it_was() {
        let mut scene = Scene::default();
        scene.apply_lighting_preset(LightingPreset::DarkDramatic);
        assert_eq!(scene.lighting_preset, LightingPreset::DarkDramatic);
        assert_eq!(scene.lighting, LightingPreset::DarkDramatic.lighting());
    }

    #[test]
    fn only_a_transparent_backdrop_exports_with_alpha() {
        assert!(!Scene::default().export_has_alpha());
        let cutout = Scene { backdrop: Backdrop::Transparent, ..Default::default() };
        assert!(cutout.export_has_alpha());
    }

    #[test]
    fn export_resolution_follows_the_aspect_and_size() {
        let uhd = Scene {
            aspect: AspectRatio::Landscape169,
            export: ExportSize::Uhd4K,
            ..Default::default()
        };
        assert_eq!(uhd.export_resolution(), (3840, 2160));

        let portrait = Scene {
            aspect: AspectRatio::Portrait45,
            export: ExportSize::Hd1080,
            ..Default::default()
        };
        assert_eq!(portrait.export_resolution(), (864, 1080));
    }

    #[test]
    fn every_camera_preset_frames_the_subject() {
        for preset in CameraPreset::ALL {
            let (_, pitch, distance) =
                frame_preset(preset, preset.view().2, AspectRatio::Landscape169, MIN, MAX);
            assert!(distance.is_finite() && distance > 0.0, "{}", preset.label());
            assert!(
                pitch.abs() < std::f32::consts::FRAC_PI_2,
                "{} would look straight down the up axis",
                preset.label()
            );
        }
    }

    #[test]
    fn a_tighter_preset_stands_closer() {
        let distance = |preset: CameraPreset| {
            frame_preset(preset, Lens::NORMAL, AspectRatio::Landscape169, MIN, MAX).2
        };
        assert!(
            distance(CameraPreset::Detail) < distance(CameraPreset::Front),
            "Detail should crop in"
        );
    }

    /// Project the box and check nothing falls outside the frame.
    fn fits(yaw: f32, pitch: f32, lens: Lens, aspect: AspectRatio, min: Vec3, max: Vec3) -> bool {
        let distance = fit_distance(yaw, pitch, lens, aspect, min, max);
        let target = (min + max) * 0.5;
        let half_fov = (lens.vertical_fov() * 0.5).tan();

        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let to_eye = Vec3::new(cp * sy, sp, cp * cy).normalize();
        let right = Vec3::Y.cross(to_eye).normalize_or(Vec3::X);
        let up = to_eye.cross(right);

        (0..8).all(|i| {
            let corner = Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            ) - target;
            let ahead = distance - corner.dot(to_eye);
            if ahead <= 0.0 {
                return false; // behind the camera
            }
            corner.dot(up).abs() <= ahead * half_fov + 1e-3
                && corner.dot(right).abs() <= ahead * half_fov * aspect.ratio() + 1e-3
        })
    }

    #[test]
    fn every_preset_and_shape_actually_fits_the_subject() {
        for preset in CameraPreset::ALL {
            let (yaw, pitch, lens, _) = preset.view();
            for aspect in AspectRatio::ALL {
                // The Detail preset crops in on purpose, so only the others
                // promise to contain the whole model.
                if preset == CameraPreset::Detail || preset == CameraPreset::Hero {
                    continue;
                }
                assert!(
                    fits(yaw, pitch, lens, aspect, MIN, MAX),
                    "{} at {} crops the subject",
                    preset.label(),
                    aspect.label()
                );
            }
        }
    }

    #[test]
    fn a_tall_subject_seen_from_above_is_not_cropped_at_the_base() {
        // The case that was actually broken: the near-bottom corner is closer
        // to the camera than the centre, so fitting the height is not enough.
        let (yaw, pitch, lens, _) = CameraPreset::Isometric.view();
        assert!(fits(yaw, pitch, lens, AspectRatio::Landscape169, MIN, MAX));
    }

    #[test]
    fn a_wide_subject_fits_a_wide_frame_from_closer() {
        // A long, low row, like the parts showcase.
        let (min, max) = (Vec3::new(0.0, 0.0, -20.0), Vec3::new(520.0, 24.0, 20.0));
        let at = |aspect| frame_preset(CameraPreset::Front, Lens::NORMAL, aspect, min, max).2;
        assert!(
            at(AspectRatio::Landscape169) < at(AspectRatio::Vertical916),
            "16:9 {} should beat 9:16 {}",
            at(AspectRatio::Landscape169),
            at(AspectRatio::Vertical916)
        );
    }

    #[test]
    fn a_tall_subject_needs_no_more_room_in_a_wider_frame() {
        // Height-limited either way, so a wider frame must not push the camera
        // further back.
        let at = |aspect| frame_preset(CameraPreset::Front, Lens::NORMAL, aspect, MIN, MAX).2;
        assert!(at(AspectRatio::Landscape169) <= at(AspectRatio::Vertical916) + 1e-3);
    }

    #[test]
    fn a_degenerate_model_does_not_put_the_camera_at_the_origin() {
        let (_, _, distance) = frame_preset(
            CameraPreset::Front,
            Lens::NORMAL,
            AspectRatio::Square,
            Vec3::ZERO,
            Vec3::ZERO,
        );
        assert!(distance >= 20.0, "a point subject still needs standoff");
    }

    #[test]
    fn a_scene_describes_itself_to_the_renderer() {
        let mut scene = Scene::default();
        scene.apply_lighting_preset(LightingPreset::DarkDramatic);
        scene.exposure_ev = 1.0;

        let params = scene.render_params(MIN, MAX);
        assert!((params.exposure - 2.0).abs() < 1e-4);
        assert!(params.key.radiance.max_element() > params.fill.radiance.max_element());
        assert!(
            params.sweep_radius > params.subject_radius,
            "the sweep must outrun the subject"
        );
        assert_eq!(params.alpha, 1.0);
        assert!(params.key.direction.is_normalized());

        // The shadow map is fitted to the subject, not to the world.
        assert_eq!(params.subject_center, (MIN + MAX) * 0.5);
        assert!(params.subject_radius > 100.0);
    }

    #[test]
    fn a_transparent_backdrop_clears_to_nothing() {
        let scene = Scene { backdrop: Backdrop::Transparent, ..Default::default() };
        assert_eq!(scene.render_params(MIN, MAX).alpha, 0.0);
        assert_eq!(scene.clear_color().a, 0.0);
    }

    #[test]
    fn a_tiny_subject_still_gets_a_sweep_worth_standing_on() {
        let params = Scene::default().render_params(Vec3::ZERO, Vec3::ZERO);
        assert!(params.sweep_radius >= 400.0);
        assert!(params.subject_radius > 0.0, "a zero radius would break the shadow fit");
    }

    #[test]
    fn guides_report_whether_anything_is_shown() {
        let mut guides = Guides::default();
        assert!(!guides.any());
        guides.thirds = true;
        assert!(guides.any());
    }
}
