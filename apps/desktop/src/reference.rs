//! Reference images: a photograph or a blueprint on a plane, to build
//! against. PRD §10.
//!
//! One slot per plane — front, side, top — and a custom one that can be
//! turned. An image is placed by its centre and its width in the world,
//! because "this drawing is 64 studs across" is how a builder knows its size;
//! calibration gets that number from two points the builder clicks.

use glam::Vec3;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Plane {
    /// Faces the front: the image lies in X and Y.
    Front,
    /// Faces the side: Z and Y.
    Side,
    /// Seen from above: X and Z.
    Top,
    /// Like Front, turned about the vertical by `turn`.
    Custom,
}

impl Plane {
    pub const ALL: [Self; 4] = [Self::Front, Self::Side, Self::Top, Self::Custom];

    pub fn label(self) -> &'static str {
        match self {
            Self::Front => crate::i18n::t("Front"),
            Self::Side => crate::i18n::t("Side"),
            Self::Top => crate::i18n::t("Top"),
            Self::Custom => crate::i18n::t("Custom"),
        }
    }

    /// The plane's right and up directions, and its normal.
    fn frame(self, turn_degrees: f32) -> (Vec3, Vec3, Vec3) {
        match self {
            Self::Front => (Vec3::X, Vec3::Y, Vec3::Z),
            Self::Side => (-Vec3::Z, Vec3::Y, Vec3::X),
            Self::Top => (Vec3::X, -Vec3::Z, Vec3::Y),
            Self::Custom => {
                let turn = glam::Quat::from_rotation_y(turn_degrees.to_radians());
                (turn * Vec3::X, Vec3::Y, turn * Vec3::Z)
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReferenceImage {
    pub plane: Plane,
    /// Where the file is. The pixels are read from it on open, not stored.
    pub path: String,
    /// Its size in pixels, for the aspect ratio.
    pub pixels: (u32, u32),
    /// Where its middle is, in LDU.
    pub centre: [f32; 3],
    /// How wide it is in the world, in LDU.
    pub width: f32,
    /// Turned in its own plane, degrees.
    pub rotation: f32,
    /// For the custom plane: turned about the vertical, degrees.
    #[serde(default)]
    pub turn: f32,
    pub opacity: f32,
    /// Placement controls are disabled while locked.
    pub locked: bool,
    pub visible: bool,
}

impl ReferenceImage {
    pub fn new(plane: Plane, path: String, pixels: (u32, u32)) -> Self {
        // A first guess at a sensible size: forty studs across, standing on
        // the ground behind, beside or under the model.
        let width = 800.0;
        let height = width * pixels.1 as f32 / pixels.0.max(1) as f32;
        let centre = match plane {
            Plane::Front | Plane::Custom => [0.0, height * 0.5, -200.0],
            Plane::Side => [-200.0, height * 0.5, 0.0],
            Plane::Top => [0.0, -1.0, 0.0],
        };
        Self { plane, path, pixels, centre, width, rotation: 0.0, turn: 0.0, opacity: 0.5, locked: false, visible: true }
    }

    pub fn height(&self) -> f32 {
        self.width * self.pixels.1 as f32 / self.pixels.0.max(1) as f32
    }

    /// The plane through the image: a point on it and its normal.
    pub fn plane_through(&self) -> (Vec3, Vec3) {
        let (_, _, normal) = self.plane.frame(self.turn);
        (Vec3::from(self.centre), normal)
    }

    /// Its corners in world LDU, top-left first, clockwise as seen from the
    /// front of the plane.
    pub fn corners(&self) -> [Vec3; 4] {
        let (right, up, normal) = self.plane.frame(self.turn);
        let spin = glam::Quat::from_axis_angle(normal, self.rotation.to_radians());
        let (right, up) = (spin * right * self.width * 0.5, spin * up * self.height() * 0.5);
        let c = Vec3::from(self.centre);
        [c - right + up, c + right + up, c + right - up, c - right - up]
    }

    /// Two points on the image are `real` LDU apart, and measure `measured`
    /// as it is placed: scale it so they agree, keeping its centre.
    pub fn calibrate(&mut self, measured: f32, real: f32) -> bool {
        if measured <= 1e-3 || real <= 1e-3 || !measured.is_finite() || !real.is_finite() {
            return false;
        }
        self.width *= real / measured;
        true
    }
}

/// Every reference image a document has, one slot per plane.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct References {
    pub images: Vec<Option<ReferenceImage>>,
}

impl References {
    pub fn slot(&self, plane: Plane) -> Option<&ReferenceImage> {
        self.images.get(plane as usize).and_then(Option::as_ref)
    }

    pub fn slot_mut(&mut self, plane: Plane) -> Option<&mut ReferenceImage> {
        self.images.get_mut(plane as usize).and_then(Option::as_mut)
    }

    pub fn set(&mut self, plane: Plane, image: Option<ReferenceImage>) {
        let at = plane as usize;
        if self.images.len() <= at {
            self.images.resize(at + 1, None);
        }
        self.images[at] = image;
    }

    pub fn is_empty(&self) -> bool {
        self.images.iter().all(Option::is_none)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_front_image_stands_upright_at_its_width() {
        let img = ReferenceImage { centre: [0.0, 100.0, -50.0], ..ReferenceImage::new(Plane::Front, "a".into(), (400, 200)) };
        let c = img.corners();
        assert!((c[1].x - c[0].x - img.width).abs() < 1e-3, "as wide as it says");
        assert!((c[0].y - c[3].y - img.width / 2.0).abs() < 1e-3, "and as tall as its aspect");
        assert!(c.iter().all(|p| (p.z + 50.0).abs() < 1e-3), "all on its plane");
    }

    #[test]
    fn a_top_image_lies_flat() {
        let img = ReferenceImage::new(Plane::Top, "a".into(), (100, 100));
        assert!(img.corners().iter().all(|p| (p.y - img.centre[1]).abs() < 1e-3));
    }

    #[test]
    fn calibration_scales_to_the_known_length() {
        let mut img = ReferenceImage::new(Plane::Front, "a".into(), (100, 100));
        let before = img.width;
        assert!(img.calibrate(200.0, 400.0));
        assert!((img.width - before * 2.0).abs() < 1e-3);
        assert!(!img.calibrate(0.0, 10.0), "nothing measured is not a calibration");
    }

    #[test]
    fn rotation_keeps_the_centre_and_the_size() {
        let mut img = ReferenceImage::new(Plane::Side, "a".into(), (300, 100));
        img.rotation = 90.0;
        let c = img.corners();
        let middle = (c[0] + c[2]) * 0.5;
        assert!((middle - Vec3::from(img.centre)).length() < 1e-3);
        assert!(((c[0] - c[1]).length() - img.width).abs() < 1e-3);
    }

    #[test]
    fn slots_are_per_plane() {
        let mut refs = References::default();
        refs.set(Plane::Top, Some(ReferenceImage::new(Plane::Top, "t".into(), (1, 1))));
        assert!(refs.slot(Plane::Front).is_none());
        assert_eq!(refs.slot(Plane::Top).map(|i| i.path.as_str()), Some("t"));
        assert!(!refs.is_empty());
    }
}
