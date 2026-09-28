//! Where the camera stands.
//!
//! [`Scene`](crate::Scene) says it is "everything that defines a photograph
//! except the model itself", and for a long while that was not true: there was
//! no camera in it. So a shot could not remember where it was taken from, and
//! the numeric fields in the panel had nowhere to write that the rest of the
//! photograph would read.
//!
//! This is the *stored* camera — plain numbers in the orbit terms the viewport
//! already thinks in, so a `Scene` stays `Copy` and a shot stays a value. The
//! interactive camera lives in the app: it owns orbiting, panning, the clamps
//! that stop the poles degenerating and the near and far planes, none of which
//! belong in a file format.

use serde::{Deserialize, Serialize};

/// How the world is flattened onto the frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Projection {
    /// What an eye and a lens do: things further away are smaller.
    #[default]
    Perspective,
    /// Parallel. No convergence, so equal lengths measure equal anywhere in
    /// the frame — which is what makes it the projection for showing how a
    /// model is built rather than how it looks.
    Orthographic,
}

impl Projection {
    pub const ALL: [Self; 2] = [Self::Perspective, Self::Orthographic];

    pub fn label(self) -> &'static str {
        match self {
            Self::Perspective => "Perspective",
            Self::Orthographic => "Orthographic",
        }
    }
}

/// Where the camera is, as an orbit about a point.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Camera {
    /// What it is looking at, in world LDU.
    pub target: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    /// How far the eye is from the target, in LDU.
    pub distance: f32,
    pub projection: Projection,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: [0.0, 24.0, 0.0],
            yaw: -0.9,
            pitch: 0.55,
            distance: 420.0,
            projection: Projection::Perspective,
        }
    }
}

impl Camera {
    /// Half the height of what the frame covers at the target, in LDU.
    ///
    /// The one number the two projections have to agree on. Switching between
    /// them keeps this the same, so the subject stays the size it was and the
    /// change reads as a change of projection rather than a cut to a different
    /// shot.
    pub fn half_height(&self, vertical_fov: f32) -> f32 {
        (vertical_fov * 0.5).tan() * self.distance
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn both_projections_frame_the_same_thing_at_the_target() {
        let camera = Camera::default();
        let fov = 0.7;
        let half = camera.half_height(fov);
        // Perspective covers `2 * tan(fov/2) * distance` at the target plane,
        // which is exactly what the orthographic box is built from.
        assert!((half - (fov * 0.5).tan() * camera.distance).abs() < 1e-6);
        assert!(half > 0.0);
    }

    #[test]
    fn a_camera_survives_serialisation() {
        let camera = Camera { projection: Projection::Orthographic, ..Camera::default() };
        let json = serde_json::to_string(&camera).expect("writes");
        let back: Camera = serde_json::from_str(&json).expect("reads");
        assert_eq!(back, camera);
    }
}
