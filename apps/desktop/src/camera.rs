//! Orbit camera for the viewport.

use glam::{Mat4, Quat, Vec3};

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
    /// The orientation of a freely tumbled view, which yaw and pitch alone
    /// cannot say (a roll, or a view past the pole). `None` is an upright
    /// camera, which is all yaw and pitch ever described.
    ///
    /// Valid only while `yaw` and `pitch` still read what they did when it was
    /// stored. A great many places set those two fields directly — a saved
    /// view, a pin, a preset — and every one of them means "stand upright
    /// here", so a stale value is ignored rather than fought: nothing that
    /// writes `yaw` or `pitch` has to know this exists.
    pub(crate) tumble: Option<Tumble>,
}

/// A quaternion orientation, with the yaw and pitch it was stored beside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Tumble {
    q: Quat,
    yaw: f32,
    pitch: f32,
}

/// How fast an easing camera closes on where it is going, per second: the
/// share of the remaining turn left after a second is `e^-9`.
pub const SETTLE_RATE: f32 = 9.0;

/// The upright orientation for a yaw and pitch: the camera's right, up and
/// back axes in the world, as a rotation. `eye = target + q * Z * distance`.
pub fn upright(yaw: f32, pitch: f32) -> Quat {
    Quat::from_rotation_y(yaw) * Quat::from_rotation_x(-pitch)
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
            tumble: None,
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
        self.tumble = None;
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

    /// The freely tumbled orientation, if there is one and it is still the
    /// one `yaw` and `pitch` describe.
    fn free(&self) -> Option<Quat> {
        self.tumble.filter(|t| t.yaw == self.yaw && t.pitch == self.pitch).map(|t| t.q)
    }

    /// Whether the view is one a turntable could not have made: rolled, or
    /// carried over a pole. An upright camera is not.
    pub fn is_tumbled(&self) -> bool {
        self.free().is_some()
    }

    /// Which way the camera is turned, as a rotation. Upright for a camera
    /// that has never tumbled.
    pub fn orientation(&self) -> Quat {
        self.free().unwrap_or_else(|| upright(self.yaw, self.pitch))
    }

    /// Stand at `q`. Yaw and pitch are kept equal to the direction the eye
    /// is in, so everything that reads them still sees where the camera is;
    /// only a roll, or a view carried over the pole, is left to `q`.
    pub fn set_orientation(&mut self, q: Quat) {
        let q = q.normalize();
        let back = q * Vec3::Z;
        // Straight up or down the horizontal direction is undefined: keep the
        // yaw it had rather than spin to zero.
        if back.x * back.x + back.z * back.z > 1e-10 {
            self.yaw = back.x.atan2(back.z);
        }
        self.pitch = back.y.clamp(-1.0, 1.0).asin();
        self.tumble = Some(Tumble { q, yaw: self.yaw, pitch: self.pitch });
    }

    /// Stand upright at `yaw` and `pitch`: no roll, the turntable's own
    /// range of pitch.
    pub fn set_upright(&mut self, yaw: f32, pitch: f32) {
        self.yaw = yaw;
        self.pitch = pitch.clamp(-Self::MAX_PITCH, Self::MAX_PITCH);
        self.tumble = None;
    }

    /// The rotation about the line of sight, in radians, away from upright:
    /// 0 when the horizon is level.
    pub fn roll(&self) -> f32 {
        let Some(q) = self.free() else { return 0.0 };
        let upright = upright(self.yaw, self.pitch);
        let right = q * Vec3::X;
        right.dot(upright * Vec3::Y).atan2(right.dot(upright * Vec3::X))
    }

    /// The upright `(yaw, pitch)` closest to this view: the roll taken out,
    /// facing the same way, the pitch within what a turntable allows. What
    /// "level the horizon" and a return to the turntable settle on.
    pub fn level_target(&self) -> (f32, f32) {
        (self.yaw, self.pitch.clamp(-Self::MAX_PITCH, Self::MAX_PITCH))
    }

    /// Whether the view has any tilt a level would take away.
    pub fn needs_level(&self) -> bool {
        self.is_tumbled() && (self.roll().abs() > 1e-3 || self.pitch.abs() > Self::MAX_PITCH)
    }

    pub fn eye(&self) -> Vec3 {
        if let Some(q) = self.free() {
            return self.target + q * Vec3::Z * self.distance;
        }
        let (sy, cy) = self.yaw.sin_cos();
        let (sp, cp) = self.pitch.sin_cos();
        self.target + Vec3::new(cp * sy, sp, cp * cy) * self.distance
    }

    pub fn view(&self) -> Mat4 {
        if let Some(q) = self.free() {
            return Mat4::from_quat(q.conjugate()) * Mat4::from_translation(-self.eye());
        }
        glam::camera::rh::view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }

    /// The camera's `(right, up, back)` axes in the world; `back` points from
    /// the target to the eye.
    pub fn axes(&self) -> (Vec3, Vec3, Vec3) {
        if let Some(q) = self.free() {
            return (q * Vec3::X, q * Vec3::Y, q * Vec3::Z);
        }
        let back = (self.eye() - self.target).normalize_or(Vec3::Z);
        let right = Vec3::Y.cross(back).normalize_or(Vec3::X);
        (right, back.cross(right), back)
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

    /// The turntable: about the vertical, and tilted up and down no further
    /// than just short of the poles. A tumbled camera is stood upright first.
    pub fn orbit(&mut self, dx: f32, dy: f32) {
        self.tumble = None;
        self.yaw -= dx * 0.008;
        self.pitch = (self.pitch + dy * 0.008).clamp(-Self::MAX_PITCH, Self::MAX_PITCH);
    }

    /// Radians of turn per point dragged, the turntable's own rate.
    const TURN_PER_POINT: f32 = 0.008;

    /// Free tumble: a drag turns the view about the world's vertical for a
    /// sideways drag and about the screen's horizontal axis for an up and down
    /// one, with no pole to stop at, so the view can go over the top,
    /// underneath and on round. The same rate as [`Self::orbit`], and the
    /// same sense: dragging right brings the model's right side toward you,
    /// down brings its top.
    ///
    /// The sideways turn is about the *world's* vertical, not the screen's,
    /// so a ground that was level stays level however the drags are mixed:
    /// only [`Self::roll_by`] tilts the horizon. Turned over the pole the
    /// picture is upside down, and a sideways drag is turned the other way
    /// with it so the model still follows the pointer.
    pub fn tumble(&mut self, dx: f32, dy: f32) {
        let q = self.orientation();
        let upside_down = (q * Vec3::Y).y < 0.0;
        let side = if upside_down { dx } else { -dx };
        let turn = Quat::from_rotation_y(side * Self::TURN_PER_POINT);
        self.set_orientation(turn * q * Quat::from_rotation_x(-dy * Self::TURN_PER_POINT));
    }

    /// Roll about the line of sight by a drag of `dx` points, wherever the
    /// camera is. Dragging right turns the picture clockwise.
    pub fn roll_by(&mut self, dx: f32) {
        self.set_orientation(self.orientation() * Quat::from_rotation_z(dx * Self::TURN_PER_POINT));
    }

    /// Turn the camera about the world's vertical by `angle`: what a
    /// turntable animation does each frame. A tumbled view keeps its tilt.
    pub fn spin(&mut self, angle: f32) {
        match self.free() {
            Some(q) => self.set_orientation(Quat::from_rotation_y(angle) * q),
            None => self.yaw += angle,
        }
    }

    /// Pan in the camera's screen plane, scaled so the model tracks the cursor
    /// at roughly 1:1 regardless of zoom.
    pub fn pan(&mut self, dx: f32, dy: f32, viewport_height: f32) {
        let (right, up, _) = self.axes();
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
        let (right, up, back) = self.axes();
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

    // -- the free tumble -------------------------------------------------------

    fn near(a: Vec3, b: Vec3, eps: f32) -> bool {
        (a - b).abs().max_element() < eps
    }

    #[test]
    fn an_upright_camera_is_read_exactly_as_it_always_was() {
        let c = OrbitCamera::default();
        assert!(!c.is_tumbled());
        assert_eq!(c.roll(), 0.0);
        // The quaternion form of yaw and pitch agrees with the old look-at.
        let back = c.orientation() * Vec3::Z;
        assert!(near(c.eye(), c.target + back * c.distance, 1e-3));
        let (r, u, b) = c.axes();
        assert!(near(r, c.orientation() * Vec3::X, 1e-5));
        assert!(near(u, c.orientation() * Vec3::Y, 1e-5));
        assert!(near(b, back, 1e-5));
        let from_quat = Mat4::from_quat(c.orientation().conjugate()) * Mat4::from_translation(-c.eye());
        assert!(c.view().abs_diff_eq(from_quat, 1e-3), "the same view either way");
    }

    #[test]
    fn a_tumble_drag_turns_about_the_screens_axes_and_round_trips_to_yaw_and_pitch() {
        let mut c = OrbitCamera::default();
        let (yaw0, pitch0) = (c.yaw, c.pitch);
        // Sideways is the same motion as the turntable's when upright and
        // level: the eye goes round the vertical... only from a level view.
        let mut level = OrbitCamera { pitch: 0.0, ..OrbitCamera::default() };
        let mut turntable = level;
        level.tumble(40.0, 0.0);
        turntable.orbit(40.0, 0.0);
        assert!(near(level.eye(), turntable.eye(), 1e-2), "{} vs {}", level.eye(), turntable.eye());
        assert!(level.roll().abs() < 1e-4, "a sideways drag from a level view does not roll");
        // Up and down likewise, from a level view.
        let mut level = OrbitCamera { pitch: 0.0, ..OrbitCamera::default() };
        let mut turntable = level;
        level.tumble(0.0, 25.0);
        turntable.orbit(0.0, 25.0);
        assert!(near(level.eye(), turntable.eye(), 1e-2));
        // Yaw and pitch are what the eye's direction says, so everything that
        // reads them still places the camera.
        let dir = (level.eye() - level.target).normalize();
        assert!((level.pitch - dir.y.asin()).abs() < 1e-5);
        assert!((dir.x.atan2(dir.z) - level.yaw).abs() < 1e-5);
        // And an untouched camera still reads its own.
        assert_eq!((c.yaw, c.pitch), (yaw0, pitch0));
        c.tumble(0.0, 0.0);
        assert!((c.yaw - yaw0).abs() < 1e-5 && (c.pitch - pitch0).abs() < 1e-5);
    }

    #[test]
    fn mixed_drags_never_tilt_the_horizon() {
        // Up, across, down, across, over the top and back: the ground stays
        // level, so the camera's right never leaves the horizontal and only a
        // roll could tilt it.
        let mut c = OrbitCamera::default();
        let drags = [(0.0, 60.0), (90.0, 0.0), (0.0, -140.0), (-70.0, 25.0), (40.0, 300.0), (130.0, 0.0), (-20.0, -330.0)];
        for (dx, dy) in drags.into_iter().cycle().take(60) {
            c.tumble(dx, dy);
            let (right, _, _) = c.axes();
            assert!(right.y.abs() < 1e-3, "the horizon tilted: right.y = {}", right.y);
        }
    }

    #[test]
    fn a_sideways_drag_follows_the_pointer_upside_down_too() {
        // A point in front of the model, toward the viewer, shows to the right
        // of centre after a drag to the right, whichever way up the view is.
        let mut right_way_up = OrbitCamera { pitch: 0.2, ..OrbitCamera::default() };
        let mut over = OrbitCamera { pitch: 0.2, ..OrbitCamera::default() };
        // Carry `over` across the pole.
        for _ in 0..40 {
            over.tumble(0.0, 10.0);
        }
        assert!(over.axes().1.y < -0.5, "turned over");
        for c in [&mut right_way_up, &mut over] {
            let front = c.axes().2 * 30.0;
            c.tumble(20.0, 0.0);
            let shown_at = front.dot(c.axes().0);
            assert!(shown_at > 0.0, "the front moved to {shown_at}, not toward the pointer");
        }
    }

    #[test]
    fn it_goes_over_the_pole_without_locking_and_keeps_going() {
        let mut c = OrbitCamera { pitch: 0.0, ..OrbitCamera::default() };
        let mut was = c.eye();
        let mut went_over = false;
        // 400 drags of 10 points down: a full lap and a half over the top.
        for _ in 0..400 {
            c.tumble(0.0, 10.0);
            assert!(c.view().is_finite() && c.eye().is_finite());
            let (r, u, b) = c.axes();
            assert!((r.length() - 1.0).abs() < 1e-3 && (u.length() - 1.0).abs() < 1e-3 && (b.length() - 1.0).abs() < 1e-3);
            assert!(r.dot(u).abs() < 1e-3 && u.dot(b).abs() < 1e-3, "the frame stays square");
            assert!((c.eye() - was).length() < 40.0, "the camera never jumps at the pole");
            was = c.eye();
            // Upside down: its up points down.
            went_over |= u.y < -0.5;
        }
        assert!(went_over, "it turned over");
        // Dragging sideways at the top still turns about the screen's vertical.
        let before = c.eye();
        c.tumble(30.0, 0.0);
        assert!(c.eye().distance(before) > 10.0, "no gimbal lock: the sideways drag still moves it");
    }

    #[test]
    fn it_can_look_at_the_bottom() {
        let mut c = OrbitCamera::default();
        for _ in 0..200 {
            c.tumble(0.0, -10.0);
            if c.eye().y < c.target.y - c.distance * 0.99 {
                break;
            }
        }
        assert!(c.eye().y < c.target.y - c.distance * 0.99, "the eye is under the model: {}", c.eye());
        // And what is beneath is what faces the eye: the view's forward points up.
        let forward = -c.axes().2;
        assert!(forward.y > 0.99);
    }

    #[test]
    fn a_roll_turns_the_picture_about_the_line_of_sight_only() {
        let mut c = OrbitCamera::default();
        let eye = c.eye();
        let (yaw, pitch) = (c.yaw, c.pitch);
        c.roll_by(50.0);
        assert!(near(c.eye(), eye, 1e-2), "the eye does not move");
        assert!((c.yaw - yaw).abs() < 1e-4 && (c.pitch - pitch).abs() < 1e-4);
        assert!((c.roll() - 50.0 * 0.008).abs() < 1e-4, "{}", c.roll());
        assert!(c.is_tumbled() && c.needs_level());
        // The screen's up is no longer the world's.
        assert!(c.axes().1.dot(Vec3::Y) < 1.0 - 1e-3);
    }

    #[test]
    fn levelling_takes_out_the_roll_and_keeps_where_the_eye_is() {
        let mut c = OrbitCamera::default();
        c.tumble(35.0, -22.0);
        c.roll_by(90.0);
        let eye = c.eye();
        let (yaw, pitch) = c.level_target();
        c.set_upright(yaw, pitch);
        assert!(!c.is_tumbled());
        assert_eq!(c.roll(), 0.0);
        assert!(near(c.eye(), eye, 1e-2), "same place, now upright");
        assert!(c.axes().1.y > 0.0, "and the right way up");
        // Past the pole it settles just short of it.
        let mut over = OrbitCamera { pitch: 0.0, ..OrbitCamera::default() };
        for _ in 0..170 {
            over.tumble(0.0, 10.0);
        }
        let (_, p) = over.level_target();
        assert!(p.abs() <= OrbitCamera::MAX_PITCH + 1e-6);
    }

    #[test]
    fn setting_yaw_or_pitch_directly_stands_the_camera_upright_again() {
        // The saved view, the pin and the preset all write the two fields.
        let mut c = OrbitCamera::default();
        c.tumble(30.0, 20.0);
        c.roll_by(80.0);
        assert!(c.is_tumbled());
        c.yaw += 0.1;
        assert!(!c.is_tumbled(), "a stale tumble is not obeyed");
        assert_eq!(c.roll(), 0.0);
        let want = OrbitCamera { yaw: c.yaw, pitch: c.pitch, ..OrbitCamera::default() };
        assert!(near(c.eye(), want.eye(), 1e-3));
        // And so does the stored camera of a photograph.
        let mut c = OrbitCamera::default();
        c.roll_by(80.0);
        c.take_photo_camera(&litor_photo::Camera::default());
        assert!(!c.is_tumbled());
    }

    #[test]
    fn a_tumbled_camera_pans_and_frames_along_its_own_screen() {
        let mut c = OrbitCamera::default();
        c.tumble(0.0, 400.0);
        c.roll_by(120.0);
        let (right, up, _) = c.axes();
        let target = c.target;
        c.pan(10.0, 0.0, 800.0);
        let moved = c.target - target;
        assert!(moved.normalize().dot(-right) > 0.999, "dragging right slides the picture right");
        c.pan(0.0, 10.0, 800.0);
        assert!((c.target - target - moved).normalize().dot(up) > 0.99);
        // Every corner of a framed box is on screen from where it is.
        let (min, max) = (Vec3::new(-100.0, 0.0, -50.0), Vec3::new(100.0, 80.0, 50.0));
        c.frame(min, max, 1.5);
        let vp = c.view_projection(1.5);
        for i in 0..8 {
            let p = Vec3::new(
                if i & 1 == 0 { min.x } else { max.x },
                if i & 2 == 0 { min.y } else { max.y },
                if i & 4 == 0 { min.z } else { max.z },
            );
            let clip = vp * p.extend(1.0);
            assert!(clip.w > 0.0);
            assert!(clip.x.abs() <= clip.w * 1.001 && clip.y.abs() <= clip.w * 1.001, "{p} off screen");
        }
    }

    #[test]
    fn a_turntable_animation_keeps_a_tumbled_views_tilt() {
        let mut upright = OrbitCamera::default();
        upright.spin(0.5);
        assert_eq!(upright.yaw, OrbitCamera::default().yaw + 0.5, "exactly the old yaw += turn");
        let mut c = OrbitCamera::default();
        c.roll_by(60.0);
        let roll = c.roll();
        let eye = c.eye();
        c.spin(0.5);
        assert!(c.is_tumbled());
        // The eye went round the vertical through the target by half a radian.
        let (a, b) = (eye - c.target, c.eye() - c.target);
        assert!((a.y - b.y).abs() < 1e-2);
        assert!(((b.x.atan2(b.z) - a.x.atan2(a.z)) - 0.5).abs() < 1e-3);
        assert!(c.roll().is_finite() && (c.roll() - roll).abs() < 0.2);
    }

    #[test]
    fn the_turntable_orbit_is_what_it_was() {
        // Stood upright by the turntable: a tumbled camera's next turntable
        // drag starts from its yaw and pitch.
        let mut c = OrbitCamera::default();
        c.tumble(10.0, 10.0);
        c.orbit(5.0, 5.0);
        assert!(!c.is_tumbled());
        assert!(c.pitch.abs() <= OrbitCamera::MAX_PITCH);
    }
}
