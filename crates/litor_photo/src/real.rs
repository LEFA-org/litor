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
}

impl RealPreset {
    pub const ALL: [Self; 5] =
        [Self::CleanCatalog, Self::StudioSoftbox, Self::PremiumProduct, Self::DarkShowcase, Self::WarmHobbyDesk];

    pub fn label(self) -> &'static str {
        match self {
            Self::CleanCatalog => "Clean Catalog",
            Self::StudioSoftbox => "Studio Softbox",
            Self::PremiumProduct => "Premium Product",
            Self::DarkShowcase => "Dark Showcase",
            Self::WarmHobbyDesk => "Warm Hobby Desk",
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
        };
        scene.apply_lighting_preset(lighting);
        scene.backdrop = backdrop;
        scene.exposure_ev = ev;
        scene.real = RealPhoto { enabled: true, ..look };
    }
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
