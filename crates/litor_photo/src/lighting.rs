//! Three-point lighting.
//!
//! The whole point of the PHOTO workspace (v0.2 §22) is that a creator should
//! not have to learn a renderer to get a good image. So lights are described
//! the way a photographer describes them — key, fill, rim, each with an
//! intensity and a colour temperature — and the presets are lighting *setups*
//! rather than parameter dumps.

use glam::Vec3;
use serde::{Deserialize, Serialize};

/// One directional light.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Light {
    /// Direction **from the subject toward the light**, as in a shading
    /// calculation. Normalised on use.
    pub direction: [f32; 3],
    /// Colour temperature in kelvin. 5500 K is neutral daylight.
    pub temperature_k: f32,
    /// Multiplier. 1.0 is a full-strength key.
    pub intensity: f32,
    /// Switched off without losing where it was or how bright.
    #[serde(default = "on")]
    pub enabled: bool,
}

fn on() -> bool {
    true
}

impl Light {
    pub fn new(direction: Vec3, temperature_k: f32, intensity: f32) -> Self {
        Self {
            direction: direction.normalize_or(Vec3::Y).to_array(),
            temperature_k: temperature_k.clamp(1000.0, 12_000.0),
            intensity: intensity.max(0.0),
            enabled: true,
        }
    }

    /// Where it is, as a photographer says it: degrees round the subject
    /// from the camera's side, and degrees above the horizon.
    pub fn azimuth_elevation(&self) -> (f32, f32) {
        let d = self.direction();
        (d.x.atan2(d.z).to_degrees(), d.y.clamp(-1.0, 1.0).asin().to_degrees())
    }

    pub fn set_azimuth_elevation(&mut self, azimuth: f32, elevation: f32) {
        let (a, e) = (azimuth.to_radians(), elevation.clamp(-89.0, 89.0).to_radians());
        self.direction = Vec3::new(e.cos() * a.sin(), e.sin(), e.cos() * a.cos()).to_array();
    }

    pub fn direction(&self) -> Vec3 {
        Vec3::from(self.direction).normalize_or(Vec3::Y)
    }

    /// Linear RGB radiance: the temperature's colour, scaled by intensity.
    pub fn radiance(&self) -> Vec3 {
        if !self.enabled {
            return Vec3::ZERO;
        }
        kelvin_to_linear_rgb(self.temperature_k) * self.intensity
    }
}

/// What kind of lamp an added light is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum LightKind {
    /// Parallel rays from far away: the sun, a distant spot.
    #[default]
    Directional,
    /// A bulb: falls off with distance.
    Point,
    /// A softbox: falls off like a bulb and wraps round edges.
    Area,
}

impl LightKind {
    pub const ALL: [Self; 3] = [Self::Directional, Self::Point, Self::Area];

    pub fn label(self) -> &'static str {
        match self {
            Self::Directional => "Directional",
            Self::Point => "Point",
            Self::Area => "Area",
        }
    }
}

/// What an added light is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Role {
    Key,
    Fill,
    Rim,
    /// Lights the backdrop only — a glow behind the subject.
    Background,
    #[default]
    Accent,
}

impl Role {
    pub const ALL: [Self; 5] = [Self::Key, Self::Fill, Self::Rim, Self::Background, Self::Accent];

    pub fn label(self) -> &'static str {
        match self {
            Self::Key => "Key",
            Self::Fill => "Fill",
            Self::Rim => "Rim",
            Self::Background => "Background",
            Self::Accent => "Accent",
        }
    }
}

/// A light added by hand, beyond the three every setup has. PRD §27.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StudioLight {
    pub enabled: bool,
    pub kind: LightKind,
    pub role: Role,
    /// Round the subject and above it, degrees, as for the three.
    pub azimuth: f32,
    pub elevation: f32,
    /// How far from the subject, in subject radii. Bulbs and softboxes fall
    /// off with it; a directional light ignores it.
    pub distance: f32,
    pub temperature_k: f32,
    pub intensity: f32,
    /// 0 a hard bare bulb, 1 a big soft box.
    pub softness: f32,
}

impl Default for StudioLight {
    fn default() -> Self {
        Self {
            enabled: false,
            kind: LightKind::Point,
            role: Role::Accent,
            azimuth: 45.0,
            elevation: 30.0,
            distance: 2.5,
            temperature_k: 5600.0,
            intensity: 0.6,
            softness: 0.3,
        }
    }
}

impl StudioLight {
    /// From the subject toward the light, unit length.
    pub fn direction(&self) -> Vec3 {
        let mut l = Light::new(Vec3::Y, self.temperature_k, self.intensity);
        l.set_azimuth_elevation(self.azimuth, self.elevation);
        l.direction()
    }

    /// For the renderer: where it is in the world for a subject at `centre`
    /// with radius `radius`.
    pub fn render(&self, centre: Vec3, radius: f32) -> litor_render::ExtraLight {
        let radiance = if self.enabled { kelvin_to_linear_rgb(self.temperature_k) * self.intensity } else { Vec3::ZERO };
        let reach = self.distance.max(0.2) * radius.max(1.0);
        litor_render::ExtraLight {
            kind: match (self.enabled, self.kind) {
                (false, _) => litor_render::ExtraKind::Off,
                (_, LightKind::Directional) => litor_render::ExtraKind::Directional,
                (_, LightKind::Point) => litor_render::ExtraKind::Point,
                (_, LightKind::Area) => litor_render::ExtraKind::Area,
            },
            position: if self.kind == LightKind::Directional { self.direction() } else { centre + self.direction() * reach },
            radiance,
            softness: if self.kind == LightKind::Area { self.softness.max(0.3) } else { self.softness },
            reach,
            backdrop_only: self.role == Role::Background,
        }
    }
}

/// A complete lighting setup.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lighting {
    /// The light that defines form and casts the shadow.
    pub key: Light,
    /// Opens up the shadow side. Never casts.
    pub fill: Light,
    /// Separates the subject from the backdrop by catching its edges.
    pub rim: Light,
    /// Hemisphere ambient: sky above, bounce below.
    pub ambient_sky: [f32; 3],
    pub ambient_ground: [f32; 3],
    /// Shadow opacity, 0 to 1. Softens or removes the cast shadow without
    /// having to move the key.
    pub shadow_strength: f32,
    /// How soft the cast shadow's edge is: 1 is the usual, more is softer.
    #[serde(default = "one")]
    pub shadow_softness: f32,
    /// Lights added by hand.
    #[serde(default)]
    pub extra: [StudioLight; 4],
}

fn one() -> f32 {
    1.0
}

impl Lighting {
    /// Whether this is still exactly what a preset gives.
    ///
    /// The preset chips used to be lit by `scene.lighting_preset == preset`,
    /// which stays true after the lights have been edited — so the panel would
    /// claim a setup was "Product Studio" when it no longer was. Comparing the
    /// values cannot lie and costs nothing.
    pub fn matches(&self, preset: LightingPreset) -> bool {
        *self == preset.lighting()
    }
}

/// Named lighting setups, per v0.2 §22.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum LightingPreset {
    ProductStudio,
    SoftWhite,
    DarkDramatic,
    WarmDaylight,
    CoolDisplay,
    Catalog,
}

impl LightingPreset {
    pub const ALL: [Self; 6] = [
        Self::ProductStudio,
        Self::SoftWhite,
        Self::DarkDramatic,
        Self::WarmDaylight,
        Self::CoolDisplay,
        Self::Catalog,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::ProductStudio => "Product Studio",
            Self::SoftWhite => "Soft White",
            Self::DarkDramatic => "Dark Dramatic",
            Self::WarmDaylight => "Warm Daylight",
            Self::CoolDisplay => "Cool Display",
            Self::Catalog => "Catalog",
        }
    }

    pub fn lighting(self) -> Lighting {
        // Directions are given as (right, up, toward viewer) from the subject.
        let key = |x, y, z, k, i| Light::new(Vec3::new(x, y, z), k, i);
        match self {
            // Classic three-point: key high off one shoulder, soft fill, rim
            // behind. The default because it flatters almost anything.
            Self::ProductStudio => Lighting {
                key: key(0.55, 0.80, 0.45, 5600.0, 1.00),
                fill: key(-0.70, 0.25, 0.55, 6200.0, 0.32),
                rim: key(-0.35, 0.55, -0.90, 6500.0, 0.55),
                ambient_sky: [0.30, 0.33, 0.38],
                ambient_ground: [0.16, 0.15, 0.14],
                shadow_strength: 0.55,
                shadow_softness: 1.0,
                extra: Default::default(),
            },
            // Big soft source, shadows almost filled in. Flat and friendly.
            Self::SoftWhite => Lighting {
                key: key(0.30, 0.90, 0.60, 5800.0, 0.85),
                fill: key(-0.55, 0.45, 0.60, 5800.0, 0.60),
                rim: key(0.0, 0.40, -0.80, 6000.0, 0.25),
                ambient_sky: [0.46, 0.47, 0.49],
                ambient_ground: [0.34, 0.33, 0.32],
                shadow_strength: 0.25,
                shadow_softness: 1.0,
                extra: Default::default(),
            },
            // One hard key, deep shadows, strong rim.
            Self::DarkDramatic => Lighting {
                key: key(0.85, 0.55, 0.20, 4800.0, 1.25),
                fill: key(-0.80, 0.15, 0.35, 7000.0, 0.06),
                rim: key(-0.60, 0.45, -0.95, 8500.0, 0.90),
                ambient_sky: [0.07, 0.08, 0.11],
                ambient_ground: [0.03, 0.03, 0.04],
                shadow_strength: 0.90,
                shadow_softness: 1.0,
                extra: Default::default(),
            },
            // Late afternoon through a window.
            Self::WarmDaylight => Lighting {
                key: key(0.70, 0.62, 0.35, 4200.0, 1.10),
                fill: key(-0.50, 0.35, 0.70, 7600.0, 0.28),
                rim: key(-0.20, 0.30, -0.85, 5200.0, 0.35),
                ambient_sky: [0.34, 0.33, 0.30],
                ambient_ground: [0.22, 0.18, 0.13],
                shadow_strength: 0.70,
                shadow_softness: 1.0,
                extra: Default::default(),
            },
            // Cool, even, slightly clinical — a display case.
            Self::CoolDisplay => Lighting {
                key: key(0.25, 0.92, 0.30, 7200.0, 0.95),
                fill: key(-0.60, 0.40, 0.50, 7800.0, 0.45),
                rim: key(0.40, 0.35, -0.85, 8200.0, 0.50),
                ambient_sky: [0.34, 0.38, 0.46],
                ambient_ground: [0.18, 0.20, 0.24],
                shadow_strength: 0.45,
                shadow_softness: 1.0,
                extra: Default::default(),
            },
            // Flat, shadowless, white — for a parts listing.
            Self::Catalog => Lighting {
                key: key(0.20, 0.95, 0.45, 6000.0, 0.80),
                fill: key(-0.45, 0.55, 0.65, 6000.0, 0.70),
                rim: key(0.0, 0.30, -0.70, 6000.0, 0.20),
                ambient_sky: [0.62, 0.62, 0.63],
                ambient_ground: [0.52, 0.52, 0.53],
                shadow_strength: 0.12,
                shadow_softness: 1.0,
                extra: Default::default(),
            },
        }
    }
}

impl Default for Lighting {
    fn default() -> Self {
        LightingPreset::ProductStudio.lighting()
    }
}

/// Colour temperature to linear RGB, normalised so the brightest channel is 1.
///
/// Uses the Tanner Helland approximation of the Planckian locus, which is close
/// enough for a preview and far cheaper than a real blackbody integral. The
/// result is linear, not sRGB, because that is what the shader wants.
pub fn kelvin_to_linear_rgb(kelvin: f32) -> Vec3 {
    let t = kelvin.clamp(1000.0, 40_000.0) / 100.0;

    let r = if t <= 66.0 {
        255.0
    } else {
        329.698_73 * (t - 60.0).powf(-0.133_204_76_f32)
    };
    let g = if t <= 66.0 {
        99.4708 * t.ln() - 161.1196
    } else {
        288.122_16 * (t - 60.0).powf(-0.075_514_85_f32)
    };
    let b = if t >= 66.0 {
        255.0
    } else if t <= 19.0 {
        0.0
    } else {
        138.517_73 * (t - 10.0).ln() - 305.044_8
    };

    let srgb = Vec3::new(r, g, b).clamp(Vec3::ZERO, Vec3::splat(255.0)) / 255.0;
    Vec3::new(srgb_to_linear(srgb.x), srgb_to_linear(srgb.y), srgb_to_linear(srgb.z))
}

fn srgb_to_linear(c: f32) -> f32 {
    if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn warm_light_is_red_heavy_and_cool_light_is_blue_heavy() {
        let candle = kelvin_to_linear_rgb(2000.0);
        assert!(candle.x > candle.z, "2000 K should lean red: {candle}");

        let overcast = kelvin_to_linear_rgb(9000.0);
        assert!(overcast.z > overcast.x, "9000 K should lean blue: {overcast}");
    }

    #[test]
    fn daylight_is_close_to_neutral() {
        let daylight = kelvin_to_linear_rgb(6500.0);
        let spread = daylight.max_element() - daylight.min_element();
        assert!(spread < 0.25, "6500 K should be near neutral, spread {spread}");
    }

    #[test]
    fn temperature_moves_the_balance_monotonically() {
        let mut previous = f32::MAX;
        for k in [2000.0, 3000.0, 4500.0, 6000.0, 8000.0, 10_000.0] {
            let rgb = kelvin_to_linear_rgb(k);
            let warmth = rgb.x / rgb.z.max(1e-4);
            assert!(warmth < previous, "{k} K should be cooler than the last");
            previous = warmth;
        }
    }

    #[test]
    fn every_temperature_produces_a_usable_colour() {
        for k in [1000.0, 2500.0, 5500.0, 6600.0, 12_000.0, 40_000.0] {
            let rgb = kelvin_to_linear_rgb(k);
            assert!(rgb.is_finite(), "{k} K produced {rgb}");
            assert!(rgb.max_element() > 0.05, "{k} K is black");
            assert!(rgb.max_element() <= 1.0, "{k} K is out of range");
        }
    }

    #[test]
    fn every_preset_is_a_usable_setup() {
        for preset in LightingPreset::ALL {
            let l = preset.lighting();
            let name = preset.label();

            assert!(l.key.intensity > 0.0, "{name} has no key light");
            // A key that does not dominate is not a key.
            assert!(l.key.intensity > l.fill.intensity, "{name}: fill rivals the key");
            assert!((0.0..=1.0).contains(&l.shadow_strength), "{name}: bad shadow strength");

            for (role, light) in [("key", l.key), ("fill", l.fill), ("rim", l.rim)] {
                assert!(light.radiance().is_finite(), "{name} {role} radiance is not finite");
                assert!(
                    light.direction().length() > 0.9,
                    "{name} {role} has no direction"
                );
            }
        }
    }

    #[test]
    fn lights_come_from_above_and_the_rim_from_behind() {
        for preset in LightingPreset::ALL {
            let l = preset.lighting();
            assert!(l.key.direction().y > 0.0, "{}: key from below", preset.label());
            // The rim sits behind the subject, opposite the camera.
            assert!(l.rim.direction().z < 0.0, "{}: rim is not behind", preset.label());
        }
    }

    #[test]
    fn the_dramatic_preset_really_is_darker_than_the_flat_one() {
        let dramatic = LightingPreset::DarkDramatic.lighting();
        let catalog = LightingPreset::Catalog.lighting();
        assert!(dramatic.ambient_sky[0] < catalog.ambient_sky[0]);
        assert!(dramatic.shadow_strength > catalog.shadow_strength);
        assert!(dramatic.fill.intensity < catalog.fill.intensity);
    }

    #[test]
    fn a_degenerate_direction_does_not_produce_nan() {
        let light = Light::new(Vec3::ZERO, 5500.0, 1.0);
        assert!(light.direction().is_finite());
        assert!((light.direction().length() - 1.0).abs() < 1e-4);
    }
}
