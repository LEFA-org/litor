//! Where a pin goes: LEFA's millimetres in, the viewport's LDU and screen
//! points out.
//!
//! LEFA's model space is Litor's world scaled to millimetres — the same
//! axes (Y up), `mm = LDU × 0.4` — because the package it draws was written
//! by `litor_pack`, which scales the translation of every part's transform
//! and the mesh, and leaves the rotation alone. So a pin's `local_point`,
//! in the part's own frame in mm, is put into the world by dividing by 0.4
//! and applying the part's transform as Litor holds it; its camera's
//! position and target are world points the same way.
//!
//! The screen point is the viewport's own `view_proj`, as the ANALYZE labels
//! use it. Nothing here touches `litor_render`.

use glam::{Mat4, Vec3, Vec4};
use litor_lefa::PinCamera;
use litor_model::Transform;

use crate::camera::OrbitCamera;

/// One LDraw unit is 0.4 mm.
pub const MM_PER_LDU: f32 = 0.4;

/// A point in a part's frame (mm) as a world point (LDU), through the part's
/// transform.
pub fn world_point(part: &Transform, local_mm: [f32; 3]) -> Vec3 {
    part.transform_point(Vec3::from(local_mm) / MM_PER_LDU)
}

/// A point in model space (mm), for a pin on no part.
pub fn model_point(mm: [f32; 3]) -> Vec3 {
    Vec3::from(mm) / MM_PER_LDU
}

/// A world point (LDU) in a part's own frame, in mm: what a re-attach sends.
pub fn local_point(part: &Transform, world: Vec3) -> [f32; 3] {
    (part.inverse().transform_point(world) * MM_PER_LDU).to_array()
}

/// A world direction in a part's own frame, as a unit vector.
pub fn local_normal(part: &Transform, world: Vec3) -> [f32; 3] {
    part.inverse().transform_vector(world).normalize_or_zero().to_array()
}

/// Where a world point lands in `rect`, or `None` when it is behind the
/// camera or outside the rectangle.
pub fn project(view_proj: Mat4, rect: egui::Rect, p: Vec3) -> Option<egui::Pos2> {
    let clip = view_proj * Vec4::new(p.x, p.y, p.z, 1.0);
    if clip.w <= 1e-4 {
        return None;
    }
    let ndc = clip.truncate() / clip.w;
    if !(0.0..=1.0).contains(&ndc.z) {
        return None;
    }
    let at = egui::pos2(rect.left() + (ndc.x + 1.0) * 0.5 * rect.width(), rect.top() + (1.0 - ndc.y) * 0.5 * rect.height());
    rect.contains(at).then_some(at)
}

/// The viewport camera that stands where a comment's camera stood: its
/// target, its distance and direction, and its field of view when it has one.
/// Everything else (projection) is `base`'s.
pub fn orbit_from(camera: &PinCamera, base: OrbitCamera) -> OrbitCamera {
    let eye = model_point(camera.position);
    let target = model_point(camera.target);
    let offset = eye - target;
    let distance = offset.length();
    let mut out = base;
    out.target = target;
    if distance > 1e-3 {
        let dir = offset / distance;
        // `OrbitCamera::eye` is target + (cos p · sin y, sin p, cos p · cos y) · d.
        out.pitch = dir.y.clamp(-1.0, 1.0).asin().clamp(-1.54, 1.54);
        out.yaw = dir.x.atan2(dir.z);
        out.tumble = None;
        out.distance = distance.clamp(OrbitCamera::MIN_DISTANCE, OrbitCamera::MAX_DISTANCE);
    }
    if camera.fov > 1.0 && camera.fov < 170.0 {
        out.fov_y = camera.fov.to_radians();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn turned_and_moved() -> Transform {
        // A quarter turn about Y, then 100 LDU along X and 24 up.
        Transform { cols: [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [100.0, 24.0, 0.0]] }
    }

    #[test]
    fn a_local_point_in_mm_lands_where_the_part_is() {
        let t = turned_and_moved();
        // 8 mm along the part's X = 20 LDU, which the turn points down -Z.
        let p = world_point(&t, [8.0, 4.0, 0.0]);
        assert!((p - Vec3::new(100.0, 34.0, -20.0)).length() < 1e-4, "{p}");
        // And back.
        let back = local_point(&t, p);
        for (a, b) in back.iter().zip([8.0, 4.0, 0.0]) {
            assert!((a - b).abs() < 1e-4, "{back:?}");
        }
        let n = local_normal(&t, Vec3::NEG_Z);
        assert!((Vec3::from(n) - Vec3::X).length() < 1e-5, "{n:?}");
        assert!((model_point([40.0, 0.0, -4.0]) - Vec3::new(100.0, 0.0, -10.0)).length() < 1e-4);
    }

    #[test]
    fn the_projection_is_the_viewports_and_hides_what_is_behind() {
        let camera = OrbitCamera { target: Vec3::ZERO, yaw: 0.0, pitch: 0.0, distance: 400.0, ..OrbitCamera::default() };
        let rect = egui::Rect::from_min_size(egui::pos2(100.0, 50.0), egui::vec2(800.0, 600.0));
        let vp = camera.view_projection(rect.width() / rect.height());
        // The target is the middle of the viewport.
        let mid = project(vp, rect, Vec3::ZERO).expect("in view");
        assert!((mid - rect.center()).length() < 0.5, "{mid:?}");
        // Up is up the screen; right is right.
        let up = project(vp, rect, Vec3::new(0.0, 40.0, 0.0)).unwrap();
        assert!(up.y < mid.y && (up.x - mid.x).abs() < 0.5);
        let right = project(vp, rect, Vec3::new(40.0, 0.0, 0.0)).unwrap();
        assert!(right.x > mid.x);
        // The eye is at +Z 400: a point behind it is not drawn.
        assert_eq!(project(vp, rect, Vec3::new(0.0, 0.0, 600.0)), None);
        // A part's pin, through its transform, projects like any point.
        let pin = world_point(&turned_and_moved(), [0.0, 0.0, 0.0]);
        let at = project(vp, rect, pin).unwrap();
        assert!(at.x > mid.x && at.y < mid.y, "100 right and 24 up of the middle");
    }

    #[test]
    fn a_comments_camera_becomes_the_orbit_camera_that_stands_there() {
        // In mm: 160 mm behind the target on +Z, 40 mm up.
        let pin = PinCamera { position: [40.0, 40.0, 160.0], target: [40.0, 0.0, 0.0], fov: 40.0 };
        let cam = orbit_from(&pin, OrbitCamera::default());
        assert!((cam.target - Vec3::new(100.0, 0.0, 0.0)).length() < 1e-3);
        let eye = cam.eye();
        assert!((eye - Vec3::new(100.0, 100.0, 400.0)).length() < 1e-2, "{eye}");
        assert!((cam.fov_y.to_degrees() - 40.0).abs() < 1e-3);
        // No field of view sent: the viewport's own stays.
        let cam = orbit_from(&PinCamera { fov: 0.0, ..pin }, OrbitCamera::default());
        assert_eq!(cam.fov_y, OrbitCamera::default().fov_y);
    }
}
