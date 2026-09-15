//! Backdrops.
//!
//! A product photograph is taken against a **sweep**: a sheet curving from
//! floor to wall with no seam, so the subject sits in light with no visible
//! horizon. Reproducing that — rather than putting the model on a grid — is
//! most of what separates a screenshot from a photo.

use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub enum Backdrop {
    /// Seamless white sweep. The catalogue default.
    #[default]
    InfiniteWhite,
    /// Seamless black sweep.
    InfiniteBlack,
    /// A vertical gradient behind the sweep.
    Gradient { top: [f32; 3], bottom: [f32; 3] },
    /// A flat colour.
    Solid([f32; 3]),
    /// No backdrop: the subject is cut out, for export with alpha.
    Transparent,
}

impl Backdrop {
    pub const PRESETS: [Self; 5] = [
        Self::InfiniteWhite,
        Self::InfiniteBlack,
        Self::Gradient { top: [0.16, 0.18, 0.23], bottom: [0.04, 0.04, 0.06] },
        Self::Solid([0.28, 0.30, 0.34]),
        Self::Transparent,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::InfiniteWhite => "Infinite White",
            Self::InfiniteBlack => "Infinite Black",
            Self::Gradient { .. } => "Gradient",
            Self::Solid(_) => "Solid Colour",
            Self::Transparent => "Transparent",
        }
    }

    /// Whether a sweep surface is drawn for the subject to stand on.
    ///
    /// Without one there is nothing to catch a shadow, which is why a
    /// transparent export reads as floating.
    pub fn has_sweep(&self) -> bool {
        !matches!(self, Self::Transparent)
    }

    /// Linear albedo of the sweep.
    pub fn sweep_color(&self) -> Vec3 {
        match self {
            Self::InfiniteWhite => Vec3::splat(0.85),
            Self::InfiniteBlack => Vec3::splat(0.02),
            Self::Gradient { bottom, .. } => Vec3::from(*bottom),
            Self::Solid(c) => Vec3::from(*c),
            Self::Transparent => Vec3::ZERO,
        }
    }

    /// Colour behind the sweep, top and bottom of frame.
    pub fn sky(&self) -> (Vec3, Vec3) {
        match self {
            Self::InfiniteWhite => (Vec3::splat(0.90), Vec3::splat(0.80)),
            Self::InfiniteBlack => (Vec3::splat(0.02), Vec3::splat(0.01)),
            Self::Gradient { top, bottom } => (Vec3::from(*top), Vec3::from(*bottom)),
            Self::Solid(c) => (Vec3::from(*c), Vec3::from(*c)),
            Self::Transparent => (Vec3::ZERO, Vec3::ZERO),
        }
    }

    /// Alpha to clear the frame with. Zero cuts the subject out.
    pub fn clear_alpha(&self) -> f32 {
        if matches!(self, Self::Transparent) { 0.0 } else { 1.0 }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_transparent_backdrop_has_no_sweep() {
        for backdrop in Backdrop::PRESETS {
            assert_eq!(
                backdrop.has_sweep(),
                backdrop != Backdrop::Transparent,
                "{}",
                backdrop.label()
            );
        }
    }

    #[test]
    fn white_and_black_sweeps_are_at_opposite_ends() {
        assert!(
            Backdrop::InfiniteWhite.sweep_color().x > Backdrop::InfiniteBlack.sweep_color().x
        );
        // A white sweep still reflects less than 100%: paper is not a mirror,
        // and an albedo of 1.0 blows out under any real key light.
        assert!(Backdrop::InfiniteWhite.sweep_color().x < 1.0);
    }

    #[test]
    fn a_gradient_runs_from_its_top_to_its_bottom() {
        let backdrop = Backdrop::Gradient { top: [0.5, 0.0, 0.0], bottom: [0.0, 0.0, 0.5] };
        let (top, bottom) = backdrop.sky();
        assert_eq!(top, Vec3::new(0.5, 0.0, 0.0));
        assert_eq!(bottom, Vec3::new(0.0, 0.0, 0.5));
    }

    #[test]
    fn a_solid_backdrop_does_not_gradate() {
        let (top, bottom) = Backdrop::Solid([0.3, 0.3, 0.3]).sky();
        assert_eq!(top, bottom);
    }

    #[test]
    fn transparency_is_the_only_thing_that_clears_to_alpha_zero() {
        for backdrop in Backdrop::PRESETS {
            let expected = if backdrop == Backdrop::Transparent { 0.0 } else { 1.0 };
            assert_eq!(backdrop.clear_alpha(), expected, "{}", backdrop.label());
        }
    }

    #[test]
    fn every_preset_produces_finite_colours() {
        for backdrop in Backdrop::PRESETS {
            assert!(backdrop.sweep_color().is_finite());
            let (top, bottom) = backdrop.sky();
            assert!(top.is_finite() && bottom.is_finite());
        }
    }
}
