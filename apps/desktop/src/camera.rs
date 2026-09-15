//! Orbit camera for the viewport.

use glam::{Mat4, Vec3};

/// Right-handed, Y-up, orbiting a target point. Distances are LDU.
#[derive(Debug, Clone, Copy)]
pub struct OrbitCamera {
    pub target: Vec3,
    pub yaw: f32,
    pub pitch: f32,
    pub distance: f32,
    pub fov_y: f32,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 24.0, 0.0),
            yaw: -0.9,
            pitch: 0.55,
            distance: 420.0,
            fov_y: 0.7,
        }
    }
}

impl OrbitCamera {
    const MIN_DISTANCE: f32 = 40.0;
    const MAX_DISTANCE: f32 = 4000.0;
    /// Stop just short of the poles so `up` never degenerates.
    const MAX_PITCH: f32 = std::f32::consts::FRAC_PI_2 - 0.03;

    pub fn eye(&self) -> Vec3 {
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(cp * sy, sp, cp * cy) * self.distance
    }

    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }

    /// Near plane, in LDU.
    ///
    /// A near plane of 1 against a far plane of 12,000 spends almost all of the
    /// depth buffer's precision on the first few units. The camera is clamped
    /// to [`Self::MIN_DISTANCE`], so it can afford to start much further out.
    const NEAR: f32 = 4.0;
    const FAR: f32 = 12_000.0;

    // The near plane has to stay clear of the closest the camera can orbit,
    // or the model clips as you zoom in. Checked at compile time.
    const _NEAR_FITS: () = assert!(Self::NEAR < Self::MIN_DISTANCE);

    /// wgpu-convention projection: Z in [0, 1], Y up.
    pub fn projection(&self, aspect: f32) -> Mat4 {
        glam::camera::rh::proj::directx::perspective(
            self.fov_y,
            aspect.max(0.01),
            Self::NEAR,
            Self::FAR,
        )
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// Screen pixels per LDU at the point the camera is looking at.
    ///
    /// This is what level-of-detail selection keys off: it says how big the
    /// model actually appears, which is the only thing that decides whether a
    /// stud is worth drawing.
    pub fn pixels_per_ldu(&self, viewport_height_px: f32) -> f32 {
        let visible_height = 2.0 * (self.fov_y * 0.5).tan() * self.distance;
        viewport_height_px / visible_height.max(1e-3)
    }

    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-Self::MAX_PITCH, Self::MAX_PITCH);
    }

    /// Pan in the camera's screen plane, scaled so the model tracks the cursor
    /// at roughly 1:1 regardless of zoom.
    pub fn pan(&mut self, dx: f32, dy: f32, viewport_height: f32) {
        let forward = (self.target - self.eye()).normalize();
        let right = forward.cross(Vec3::Y).normalize();
        let up = right.cross(forward);
        let units_per_pixel = 2.0 * self.distance * (self.fov_y * 0.5).tan() / viewport_height.max(1.0);
        self.target += (-right * dx + up * dy) * units_per_pixel;
    }

    pub fn zoom(&mut self, scroll: f32) {
        self.distance = (self.distance * (-scroll * 0.0015).exp())
            .clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
    }

    /// Frame a box, leaving a margin.
    ///
    /// Fitting a sphere around the box over-shoots badly for anything long and
    /// flat — a row of parts ends up a speck — so width and height are fitted
    /// separately and the larger requirement wins. Width is divided by the
    /// aspect ratio because the projection's field of view is vertical.
    pub fn frame(&mut self, min: Vec3, max: Vec3, aspect: f32) {
        self.target = (min + max) * 0.5;
        let extent = (max - min) * 0.5;
        let half_fov = (self.fov_y * 0.5).tan().max(1e-3);

        let vertical = extent.y.max(1.0) / half_fov;
        let horizontal = extent.x.max(extent.z).max(1.0) / (half_fov * aspect.max(0.1));
        // Stand off by part of the model's own size so the near face is not
        // clipped when the camera swings round to the long axis. Padding by the
        // full diagonal would double the distance for a long, flat row.
        let standoff = extent.max_element() * 0.5;

        self.distance = ((vertical.max(horizontal) + standoff) * 1.15)
            .clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eye_sits_at_distance_from_target() {
        let c = OrbitCamera::default();
        assert!(((c.eye() - c.target).length() - c.distance).abs() < 1e-3);
    }

    #[test]
    fn pitch_never_reaches_the_pole() {
        let mut c = OrbitCamera::default();
        for _ in 0..500 {
            c.orbit(0.0, 100.0);
        }
        assert!(c.pitch < std::f32::consts::FRAC_PI_2);
        // `up` must stay usable.
        assert!(c.view().is_finite());
    }

    #[test]
    fn zoom_is_clamped_both_ways() {
        let mut c = OrbitCamera::default();
        for _ in 0..500 {
            c.zoom(1000.0);
        }
        assert!(c.distance >= 40.0);
        for _ in 0..500 {
            c.zoom(-1000.0);
        }
        assert!(c.distance <= 4000.0);
    }

    #[test]
    fn projection_maps_the_near_plane_to_zero_depth() {
        let c = OrbitCamera::default();
        let p = c.projection(1.0) * glam::Vec4::new(0.0, 0.0, -OrbitCamera::NEAR, 1.0);
        assert!((p.z / p.w).abs() < 1e-4, "wgpu expects Z in [0, 1]");
    }

    #[test]
    fn zooming_out_shrinks_the_on_screen_scale() {
        let mut c = OrbitCamera::default();
        let near = c.pixels_per_ldu(1080.0);
        c.distance *= 4.0;
        let far = c.pixels_per_ldu(1080.0);
        assert!((near / far - 4.0).abs() < 1e-3, "scale should track distance");
    }

    #[test]
    fn framing_a_box_centres_on_it() {
        let mut c = OrbitCamera::default();
        c.frame(Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 50.0, 100.0), 1.5);
        assert_eq!(c.target, Vec3::new(50.0, 25.0, 50.0));
    }

    #[test]
    fn a_wide_flat_row_is_not_framed_as_if_it_were_a_sphere() {
        // A long, low row: fitting a bounding sphere would pull the camera far
        // enough back that the parts become specks.
        let (min, max) = (Vec3::new(0.0, 0.0, 0.0), Vec3::new(520.0, 24.0, 40.0));

        let mut wide = OrbitCamera::default();
        wide.frame(min, max, 2.26);
        let mut narrow = OrbitCamera::default();
        narrow.frame(min, max, 1.0);

        // A wider viewport needs *less* distance to fit the same row.
        assert!(wide.distance < narrow.distance, "{} vs {}", wide.distance, narrow.distance);

        // The row must fit, and fill a decent share of the frame rather than
        // sitting in the middle as a speck.
        let half_width_at_distance = (wide.fov_y * 0.5).tan() * wide.distance * 2.26;
        assert!(half_width_at_distance > 260.0, "the row would be cropped");
        assert!(half_width_at_distance < 650.0, "far too far back");
    }
}
