//! Real Photo: a brick photographed, not rendered. PRD §29–33.
//!
//! Two halves. The **material** half is in the renderer — moulded plastic
//! with a clear coat, chrome that reflects in its own colour, rubber that
//! barely reflects. The **camera** half is post-processing, and it is kept
//! low on purpose: the point is a photograph's highlight roll-off, a faint
//! bloom on the brightest edges and a lens's fall-off, not a filter app.

use serde::{Deserialize, Serialize};

use crate::{Backdrop, LightingPreset, Scene};

/// How handled the plastic looks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Surface {
    #[default]
    Clean,
    SlightlyUsed,
}

impl Surface {
    pub const ALL: [Self; 2] = [Self::Clean, Self::SlightlyUsed];

    pub fn label(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::SlightlyUsed => "Slightly used",
        }
    }

    fn wear(self) -> f32 {
        match self {
            Self::Clean => 0.0,
            Self::SlightlyUsed => 0.6,
        }
    }
}

/// Real Photo settings, part of a scene so a shot remembers them.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RealPhoto {
    pub enabled: bool,
    pub surface: Surface,
    pub bloom: f32,
    pub vignette: f32,
    pub grain: f32,
    pub contrast: f32,
}

impl Default for RealPhoto {
    fn default() -> Self {
        Self { enabled: false, surface: Surface::Clean, bloom: 0.15, vignette: 0.18, grain: 0.15, contrast: 0.08 }
    }
}

impl RealPhoto {
    pub fn params(&self) -> litor_render::RealParams {
        litor_render::RealParams {
            enabled: self.enabled,
            wear: self.surface.wear(),
            bloom: self.bloom.clamp(0.0, 1.0),
            vignette: self.vignette.clamp(0.0, 1.0),
            grain: self.grain.clamp(0.0, 1.0),
            contrast: self.contrast.clamp(-1.0, 1.0),
        }
    }
}

/// One click to a finished look, then adjust (PRD §33).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RealPreset {
    CleanCatalog,
    StudioSoftbox,
    PremiumProduct,
    DarkShowcase,
    WarmHobbyDesk,
    /// Everything bright and white, shadows nearly gone: an online shop.
    HighKey,
    /// Hard sun from high up, a blue sky above: a model taken outside.
    Outdoor,
    /// A dark room and one spotlight from above: a museum case.
    MuseumSpot,
    /// A cool night, a warm lamp low beside it.
    NightCity,
    /// Warm, soft, grainy and a little faded: an old print.
    VintageFilm,
    /// Bright, saturated, playful: a toy box.
    ToyBox,
}

impl RealPreset {
    pub const ALL: [Self; 11] = [
        Self::CleanCatalog,
        Self::StudioSoftbox,
        Self::PremiumProduct,
        Self::DarkShowcase,
        Self::WarmHobbyDesk,
        Self::HighKey,
        Self::Outdoor,
        Self::MuseumSpot,
        Self::NightCity,
        Self::VintageFilm,
        Self::ToyBox,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::CleanCatalog => "Clean Catalog",
            Self::StudioSoftbox => "Studio Softbox",
            Self::PremiumProduct => "Premium Product",
            Self::DarkShowcase => "Dark Showcase",
            Self::WarmHobbyDesk => "Warm Hobby Desk",
            Self::HighKey => "High Key",
            Self::Outdoor => "Outdoor Sun",
            Self::MuseumSpot => "Museum Spot",
            Self::NightCity => "Night City",
            Self::VintageFilm => "Vintage Film",
            Self::ToyBox => "Toy Box",
        }
    }

    /// Light, backdrop, exposure and the photographic look, all at once.
    pub fn apply(self, scene: &mut Scene) {
        let (lighting, backdrop, ev, look) = match self {
            Self::CleanCatalog => (
                LightingPreset::Catalog,
                Backdrop::InfiniteWhite,
                0.2,
                RealPhoto { bloom: 0.05, vignette: 0.0, grain: 0.05, contrast: 0.0, ..RealPhoto::default() },
            ),
            Self::StudioSoftbox => (
                LightingPreset::SoftWhite,
                Backdrop::InfiniteWhite,
                0.0,
                RealPhoto { bloom: 0.12, vignette: 0.12, grain: 0.1, contrast: 0.06, ..RealPhoto::default() },
            ),
            Self::PremiumProduct => (
                LightingPreset::ProductStudio,
                Backdrop::Gradient { top: [0.30, 0.31, 0.33], bottom: [0.06, 0.06, 0.07] },
                0.0,
                RealPhoto { bloom: 0.2, vignette: 0.25, grain: 0.12, contrast: 0.12, ..RealPhoto::default() },
            ),
            Self::DarkShowcase => (
                LightingPreset::DarkDramatic,
                Backdrop::InfiniteBlack,
                0.3,
                RealPhoto { bloom: 0.3, vignette: 0.35, grain: 0.18, contrast: 0.18, ..RealPhoto::default() },
            ),
            Self::WarmHobbyDesk => (
                LightingPreset::WarmDaylight,
                Backdrop::Solid([0.42, 0.30, 0.20]),
                0.0,
                RealPhoto {
                    surface: Surface::SlightlyUsed,
                    bloom: 0.15,
                    vignette: 0.3,
                    grain: 0.25,
                    contrast: 0.05,
                    ..RealPhoto::default()
                },
            ),
            Self::HighKey => (
                LightingPreset::SoftWhite,
                Backdrop::InfiniteWhite,
                0.45,
                RealPhoto { bloom: 0.1, vignette: 0.0, grain: 0.04, contrast: -0.06, ..RealPhoto::default() },
            ),
            Self::Outdoor => (
                LightingPreset::WarmDaylight,
                Backdrop::Gradient { top: [0.42, 0.60, 0.86], bottom: [0.56, 0.52, 0.44] },
                0.1,
                RealPhoto { bloom: 0.12, vignette: 0.1, grain: 0.08, contrast: 0.14, ..RealPhoto::default() },
            ),
            Self::MuseumSpot => (
                LightingPreset::DarkDramatic,
                Backdrop::InfiniteBlack,
                0.0,
                RealPhoto { bloom: 0.22, vignette: 0.45, grain: 0.1, contrast: 0.2, ..RealPhoto::default() },
            ),
            Self::NightCity => (
                LightingPreset::CoolDisplay,
                Backdrop::Gradient { top: [0.05, 0.08, 0.16], bottom: [0.01, 0.01, 0.03] },
                0.2,
                RealPhoto { bloom: 0.35, vignette: 0.35, grain: 0.2, contrast: 0.15, ..RealPhoto::default() },
            ),
            Self::VintageFilm => (
                LightingPreset::WarmDaylight,
                Backdrop::Solid([0.55, 0.47, 0.36]),
                0.1,
                RealPhoto {
                    surface: Surface::SlightlyUsed,
                    bloom: 0.25,
                    vignette: 0.4,
                    grain: 0.45,
                    contrast: -0.12,
                    ..RealPhoto::default()
                },
            ),
            Self::ToyBox => (
                LightingPreset::SoftWhite,
                Backdrop::Gradient { top: [0.80, 0.50, 0.10], bottom: [0.62, 0.22, 0.08] },
                -0.1,
                RealPhoto { bloom: 0.1, vignette: 0.08, grain: 0.05, contrast: 0.18, ..RealPhoto::default() },
            ),
        };
        scene.apply_lighting_preset(lighting);
        scene.backdrop = backdrop;
        scene.exposure_ev = ev;
        scene.real = RealPhoto { enabled: true, ..look };
        self.add_lights(&mut scene.lighting);
    }

    /// The lamps a setup needs beyond key, fill and rim.
    fn add_lights(self, lighting: &mut crate::Lighting) {
        use crate::{LightKind, Role, StudioLight};
        let lamp = |kind, role, azimuth, elevation, temperature_k, intensity, softness| StudioLight {
            enabled: true,
            kind,
            role,
            azimuth,
            elevation,
            distance: 2.5,
            temperature_k,
            intensity,
            softness,
        };
        match self {
            Self::HighKey => {
                // The backdrop lit past white, so the subject floats.
                lighting.shadow_strength = 0.12;
                lighting.extra[0] = lamp(LightKind::Area, Role::Background, 180.0, 20.0, 6000.0, 1.2, 1.0);
            }
            Self::Outdoor => {
                // The sun: hard, high and warm, its shadow crisp.
                lighting.key.set_azimuth_elevation(40.0, 62.0);
                lighting.key.intensity = 1.35;
                lighting.key.temperature_k = 5200.0;
                lighting.shadow_strength = 0.85;
                lighting.shadow_softness = 0.6;
                lighting.ambient_sky = [0.30, 0.38, 0.52];
            }
            Self::MuseumSpot => {
                // Dim the three; one tight spot from straight above does the work.
                lighting.key.intensity = 0.25;
                lighting.fill.intensity = 0.02;
                lighting.rim.intensity = 0.35;
                lighting.ambient_sky = [0.03, 0.03, 0.04];
                lighting.ambient_ground = [0.01, 0.01, 0.01];
                lighting.shadow_strength = 0.95;
                lighting.extra[0] = lamp(LightKind::Point, Role::Key, 10.0, 80.0, 3600.0, 2.6, 0.1);
            }
            Self::NightCity => {
                lighting.key.intensity = 0.45;
                lighting.key.temperature_k = 9500.0;
                lighting.rim.intensity = 1.0;
                lighting.rim.temperature_k = 11_000.0;
                lighting.ambient_sky = [0.04, 0.06, 0.12];
                lighting.ambient_ground = [0.02, 0.02, 0.03];
                // A street lamp low on one side, and a glow behind.
                lighting.extra[0] =
                    StudioLight { distance: 4.0, ..lamp(LightKind::Point, Role::Accent, -70.0, 30.0, 2200.0, 0.7, 0.2) };
                lighting.extra[1] = lamp(LightKind::Directional, Role::Background, 180.0, 40.0, 10_000.0, 0.2, 1.0);
            }
            Self::VintageFilm => {
                lighting.key.temperature_k = 3400.0;
                lighting.shadow_softness = 2.0;
                lighting.shadow_strength = 0.5;
            }
            Self::ToyBox => {
                lighting.shadow_strength = 0.35;
                lighting.extra[0] = lamp(LightKind::Area, Role::Fill, -120.0, 30.0, 5000.0, 0.3, 0.8);
            }
            _ => {}
        }
    }
}

/// A look a builder made and kept: everything about a picture's light and
/// finish, without the camera or the frame. Applying one leaves the
/// composition alone, so the same shot can be tried in each.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub name: String,
    pub lighting: crate::Lighting,
    pub lighting_preset: LightingPreset,
    pub backdrop: Backdrop,
    pub exposure_ev: f32,
    pub real: RealPhoto,
    #[serde(default)]
    pub hdri: crate::Hdri,
    #[serde(default)]
    pub dof: crate::Dof,
}

impl Look {
    pub fn capture(name: impl Into<String>, scene: &Scene) -> Self {
        Self {
            name: name.into(),
            lighting: scene.lighting,
            lighting_preset: scene.lighting_preset,
            backdrop: scene.backdrop,
            exposure_ev: scene.exposure_ev,
            real: scene.real,
            hdri: scene.hdri,
            dof: scene.dof,
        }
    }

    /// Put the look on a scene. Focus distance belongs to the composition,
    /// so it is kept; whether depth of field is on and how wide comes along.
    pub fn apply(&self, scene: &mut Scene) {
        scene.lighting = self.lighting;
        scene.lighting_preset = self.lighting_preset;
        scene.backdrop = self.backdrop;
        scene.exposure_ev = self.exposure_ev;
        scene.real = self.real;
        scene.hdri = self.hdri;
        scene.dof = crate::Dof { focus: scene.dof.focus, ..self.dof };
    }
}

/// Keep a look under a name nothing else has, replacing one of the same
/// name if `replace` says so. Returns where it went.
pub fn keep_look(looks: &mut Vec<Look>, mut look: Look, replace: bool) -> usize {
    let base = if look.name.trim().is_empty() { "My look".to_owned() } else { look.name.trim().to_owned() };
    if replace && let Some(at) = looks.iter().position(|l| l.name == base) {
        look.name = base;
        looks[at] = look;
        return at;
    }
    let mut name = base.clone();
    let mut n = 2;
    while looks.iter().any(|l| l.name == name) {
        name = format!("{base} {n}");
        n += 1;
    }
    look.name = name;
    looks.push(look);
    looks.len() - 1
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_preset_turns_real_photo_on_and_stays_subtle() {
        for preset in RealPreset::ALL {
            let mut scene = Scene::default();
            preset.apply(&mut scene);
            let p = scene.real.params();
            assert!(p.enabled, "{preset:?}");
            // A photograph, not a filter: nothing turned past halfway.
            assert!(p.bloom <= 0.5 && p.vignette <= 0.5 && p.grain <= 0.5 && p.contrast.abs() <= 0.5, "{preset:?}");
        }
    }

    #[test]
    fn presets_differ_from_one_another() {
        let mut seen: Vec<Scene> = Vec::new();
        for preset in RealPreset::ALL {
            let mut scene = Scene::default();
            preset.apply(&mut scene);
            assert!(!seen.contains(&scene), "{preset:?} is the same as another preset");
            seen.push(scene);
        }
    }

    #[test]
    fn a_preset_replaces_lamps_left_from_the_last() {
        let mut scene = Scene::default();
        RealPreset::NightCity.apply(&mut scene);
        assert!(scene.lighting.extra.iter().filter(|l| l.enabled).count() >= 2);
        RealPreset::CleanCatalog.apply(&mut scene);
        assert!(scene.lighting.extra.iter().all(|l| !l.enabled), "no lamps left over");
    }

    #[test]
    fn a_kept_look_comes_back_without_moving_the_camera() {
        let mut scene = Scene::default();
        RealPreset::MuseumSpot.apply(&mut scene);
        scene.exposure_ev = 0.7;
        scene.dof.enabled = true;
        let look = Look::capture("Spot", &scene);

        let mut other = Scene::default();
        other.camera.yaw = 1.2;
        other.dof.focus = 321.0;
        look.apply(&mut other);
        assert_eq!(other.lighting, scene.lighting);
        assert_eq!(other.backdrop, scene.backdrop);
        assert_eq!(other.exposure_ev, 0.7);
        assert!(other.dof.enabled);
        assert_eq!(other.dof.focus, 321.0, "focus belongs to the composition");
        assert_eq!(other.camera.yaw, 1.2);

        let json = serde_json::to_string(&look).unwrap();
        assert_eq!(serde_json::from_str::<Look>(&json).unwrap(), look);
    }

    #[test]
    fn looks_keep_distinct_names_unless_replaced() {
        let scene = Scene::default();
        let mut looks = Vec::new();
        keep_look(&mut looks, Look::capture("Warm", &scene), false);
        keep_look(&mut looks, Look::capture("Warm", &scene), false);
        keep_look(&mut looks, Look::capture("  ", &scene), false);
        let names: Vec<&str> = looks.iter().map(|l| l.name.as_str()).collect();
        assert_eq!(names, vec!["Warm", "Warm 2", "My look"]);
        let mut brighter = Look::capture("Warm", &scene);
        brighter.exposure_ev = 1.0;
        assert_eq!(keep_look(&mut looks, brighter, true), 0);
        assert_eq!(looks.len(), 3);
        assert_eq!(looks[0].exposure_ev, 1.0);
    }

    #[test]
    fn real_photo_is_off_until_asked_for() {
        assert!(!Scene::default().real.params().enabled);
        assert!(!Scene::default().real.params().needs_post());
    }

    #[test]
    fn an_older_scene_without_real_photo_still_loads() {
        let json = serde_json::to_value(Scene::default()).unwrap();
        let mut object = json.as_object().unwrap().clone();
        object.remove("real");
        let back: Scene = serde_json::from_value(serde_json::Value::Object(object)).unwrap();
        assert!(!back.real.enabled);
    }
}
