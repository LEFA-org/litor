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
    /// How the frame is flattened. Stored in the scene, because a shot has to
    /// remember it; kept here too so every read is one field away.
    pub projection: litor_photo::Projection,
}

impl Default for OrbitCamera {
    fn default() -> Self {
        Self {
            target: Vec3::new(0.0, 24.0, 0.0),
            yaw: -0.9,
            pitch: 0.55,
            distance: 420.0,
            fov_y: 0.7,
            projection: litor_photo::Projection::Perspective,
        }
    }
}

impl OrbitCamera {
    pub const MIN_DISTANCE: f32 = 40.0;
    /// Far enough back for a stage of several large models side by side.
    pub const MAX_DISTANCE: f32 = 10_000.0;
    /// Stop just short of the poles so `up` never degenerates.
    const MAX_PITCH: f32 = std::f32::consts::FRAC_PI_2 - 0.03;

    /// Take the stored camera's position.
    ///
    /// `fov_y` is not here: it comes from the lens, which the scene stores
    /// separately because it is a property of the glass, not of where you
    /// stand.
    pub fn take_photo_camera(&mut self, c: &litor_photo::Camera) {
        self.target = Vec3::from(c.target);
        self.yaw = c.yaw;
        self.pitch = c.pitch.clamp(-Self::MAX_PITCH, Self::MAX_PITCH);
        self.distance = c.distance.clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
        self.projection = c.projection;
    }

    /// Where it stands, as a value a scene can hold.
    pub fn to_photo_camera(&self) -> litor_photo::Camera {
        litor_photo::Camera {
            target: self.target.to_array(),
            yaw: self.yaw,
            pitch: self.pitch,
            distance: self.distance,
            projection: self.projection,
        }
    }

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
    const FAR: f32 = 30_000.0;

    // The near plane has to stay clear of the closest the camera can orbit,
    // or the model clips as you zoom in. Checked at compile time.
    const _NEAR_FITS: () = assert!(Self::NEAR < Self::MIN_DISTANCE);

    /// wgpu-convention projection: Z in [0, 1], Y up.
    pub fn projection(&self, aspect: f32) -> Mat4 {
        let aspect = aspect.max(0.01);
        match self.projection {
            litor_photo::Projection::Perspective => {
                glam::camera::rh::proj::directx::perspective(
                    self.fov_y,
                    aspect,
                    Self::NEAR,
                    Self::FAR,
                )
            }
            litor_photo::Projection::Orthographic => {
                // Half the height the perspective view covers **at the
                // target**, so switching projection leaves the subject the
                // size it was rather than cutting to a different shot.
                let h = self.visible_height() * 0.5;
                // A negative near plane, not `NEAR`. Orthographic has no
                // perspective divide, so the eye is not inside the frustum
                // the way it is for perspective — starting at 4 LDU would
                // slice the front half off anything the camera is close to.
                glam::camera::rh::proj::directx::orthographic(
                    -h * aspect,
                    h * aspect,
                    -h,
                    h,
                    -Self::FAR,
                    Self::FAR,
                )
            }
        }
    }

    /// The point the shader should light from.
    ///
    /// An orthographic view has no single eye — every ray is parallel — so
    /// shading from the orbit eye makes highlights drift across a wide frame
    /// as if the camera were closer than it is. Pushing the eye far away
    /// along the same direction is the cheap way to give the shader the
    /// constant view direction the projection already has.
    pub fn shading_eye(&self) -> Vec3 {
        match self.projection {
            litor_photo::Projection::Perspective => self.eye(),
            litor_photo::Projection::Orthographic => {
                self.target + (self.eye() - self.target).normalize_or(Vec3::Y) * Self::FAR
            }
        }
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        self.projection(aspect) * self.view()
    }

    /// Screen pixels per LDU at the point the camera is looking at.
    ///
    /// This is what level-of-detail selection keys off: it says how big the
    /// model actually appears, which is the only thing that decides whether a
    /// stud is worth drawing.
    /// How much of the world the frame covers vertically at the target, in
    /// LDU.
    ///
    /// Shared by panning, level of detail and the orthographic box — an
    /// orthographic view that kept the perspective formula would pick the
    /// wrong level of detail, which is the kind of bug that looks like a
    /// rendering fault.
    pub fn visible_height(&self) -> f32 {
        2.0 * (self.fov_y * 0.5).tan() * self.distance
    }

    pub fn pixels_per_ldu(&self, viewport_height_px: f32) -> f32 {
        viewport_height_px / self.visible_height().max(1e-3)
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
        self.frame_boxes(&[(min, max)], aspect);
    }

    /// Frame a model by its parts' own boxes, centred on the box around
    /// them all.
    ///
    /// Fitting only that outer box's corners leaves a shape that does not
    /// fill it — a bird with its wings spread — standing small in the middle
    /// of the viewport, held off by corners nothing is near. Every part's
    /// corners fit instead, so the model itself reaches the frame's edge.
    pub fn frame_boxes(&mut self, boxes: &[(Vec3, Vec3)], aspect: f32) {
        let Some(&(first_min, first_max)) = boxes.first() else { return };
        let (min, max) = boxes
            .iter()
            .fold((first_min, first_max), |(lo, hi), &(a, b)| (lo.min(a), hi.max(b)));
        self.target = (min + max) * 0.5;
        // Fit the box's corners exactly, from where the camera is looking.
        // A size-only estimate ignores perspective: a long lineup seen at an
        // angle brings its near end much closer to the eye than its middle,
        // and that end left the frame. The box's corners already stand well
        // clear of most models, so the margin is small.
        let tan_v = (self.fov_y * 0.5).tan().max(1e-3) * 0.95;
        let tan_h = tan_v * aspect.max(0.1);
        let back = (self.eye() - self.target).normalize_or(Vec3::Z);
        let right = Vec3::Y.cross(back).normalize_or(Vec3::X);
        let up = back.cross(right);
        let perspective = self.projection == litor_photo::Projection::Perspective;
        let mut need: f32 = 1.0;
        let corners = boxes.iter().flat_map(|&(min, max)| {
            (0..8).map(move |i| {
                Vec3::new(
                    if i & 1 == 0 { min.x } else { max.x },
                    if i & 2 == 0 { min.y } else { max.y },
                    if i & 4 == 0 { min.z } else { max.z },
                )
            })
        });
        for corner in corners {
            let v = corner - self.target;
            // How far the corner sits toward the eye: it needs that much more.
            let toward = if perspective { v.dot(back) } else { 0.0 };
            need = need.max(toward + v.dot(right).abs() / tan_h).max(toward + v.dot(up).abs() / tan_v);
            if perspective {
                // And never so close that the near corner is behind the near plane.
                need = need.max(toward + Self::NEAR * 4.0);
            }
        }
        self.distance = need.clamp(Self::MIN_DISTANCE, Self::MAX_DISTANCE);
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
        assert!(c.distance <= OrbitCamera::MAX_DISTANCE);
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
    fn every_corner_of_a_framed_box_is_on_screen_from_any_angle() {
        let boxes = [
            (Vec3::new(0.0, 0.0, 0.0), Vec3::new(100.0, 50.0, 100.0)),
            // A lineup of three models: long, and seen at an angle.
            (Vec3::new(-1500.0, 0.0, -200.0), Vec3::new(1500.0, 900.0, 200.0)),
            (Vec3::new(-50.0, 0.0, -2000.0), Vec3::new(50.0, 40.0, 2000.0)),
        ];
        for (min, max) in boxes {
            for yaw in [-2.5f32, -0.9, 0.0, 0.7, 2.0] {
                for pitch in [-0.3f32, 0.2, 0.55, 1.2] {
                    for aspect in [0.5625f32, 1.0, 1.78, 2.4] {
                        let mut c = OrbitCamera { yaw, pitch, ..OrbitCamera::default() };
                        c.frame(min, max, aspect);
                        let vp = c.view_projection(aspect);
                        for i in 0..8 {
                            let p = Vec3::new(
                                if i & 1 == 0 { min.x } else { max.x },
                                if i & 2 == 0 { min.y } else { max.y },
                                if i & 4 == 0 { min.z } else { max.z },
                            );
                            let clip = vp * p.extend(1.0);
                            assert!(clip.w > 0.0, "corner behind the camera");
                            let ndc = clip.truncate() / clip.w;
                            assert!(
                                ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0,
                                "corner {p} off screen at yaw {yaw} pitch {pitch} aspect {aspect}: {ndc}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_spread_shape_frames_closer_than_its_outer_box() {
        // Two wings and a body: the outer box's far corners have nothing near
        // them, so fitting the parts brings the camera in.
        let parts = [
            (Vec3::new(-500.0, 400.0, -20.0), Vec3::new(-100.0, 440.0, 20.0)),
            (Vec3::new(-60.0, 0.0, -60.0), Vec3::new(60.0, 500.0, 60.0)),
            (Vec3::new(100.0, 400.0, -20.0), Vec3::new(500.0, 440.0, 20.0)),
        ];
        let mut by_parts = OrbitCamera::default();
        by_parts.frame_boxes(&parts, 1.6);
        let mut by_box = OrbitCamera::default();
        by_box.frame(Vec3::new(-500.0, 0.0, -60.0), Vec3::new(500.0, 500.0, 60.0), 1.6);
        assert_eq!(by_parts.target, by_box.target);
        assert!(by_parts.distance <= by_box.distance);
        // Every part's corners are still on screen.
        let vp = by_parts.view_projection(1.6);
        for (min, max) in parts {
            for p in [min, max] {
                let clip = vp * p.extend(1.0);
                let ndc = clip.truncate() / clip.w;
                assert!(ndc.x.abs() <= 1.0 && ndc.y.abs() <= 1.0, "{p} off screen: {ndc}");
            }
        }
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
