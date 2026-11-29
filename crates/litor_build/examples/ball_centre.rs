//! Where the ball of a ball-joint part is, found in the part rather than
//! guessed from its box: the point inside it furthest from its own surface.
//!
//! A ball is the fattest thing on a ball part — the plate it sits on is four
//! LDU thick and the ball is six in radius — so the deepest point of the part
//! is the middle of the ball. Printed against the pivot the rig currently
//! uses, so the two can be compared before either is believed.
use litor_build::rig::PartShapes;
use litor_parts::joints::Port;

/// The point inside a part furthest from its surface, in the part's own frame.
fn deepest(surface: &[glam::Vec3], lo: glam::Vec3, hi: glam::Vec3) -> glam::Vec3 {
    let span = hi - lo;
    let steps = [0, 1, 2].map(|k| ((span[k] / 2.0).ceil() as usize).clamp(1, 24));
    let mut best = ((lo + hi) * 0.5, f32::NEG_INFINITY);
    for x in 0..=steps[0] {
        for y in 0..=steps[1] {
            for z in 0..=steps[2] {
                let c = lo
                    + glam::vec3(
                        span.x * x as f32 / steps[0] as f32,
                        span.y * y as f32 / steps[1] as f32,
                        span.z * z as f32 / steps[2] as f32,
                    );
                let room = surface
                    .iter()
                    .map(|s| s.distance_squared(c))
                    .fold(f32::INFINITY, f32::min);
                if room > best.1 {
                    best = (c, room);
                }
            }
        }
    }
    best.0
}

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(&catalog);
    let mut cache: std::collections::HashMap<litor_model::PartId, glam::Vec3> = Default::default();
    for j in &rig.joints {
        if !j.is_ball() {
            continue;
        }
        for id in [j.parts.0, j.parts.1] {
            let Some(inst) = model.get(id) else { continue };
            if catalog.joint(inst.part).map(|p| p.port) != Some(Port::Ball) {
                continue;
            }
            let local = *cache.entry(inst.part).or_insert_with(|| {
                let (lo, hi) = catalog.mesh_box(inst.part);
                deepest(&catalog.surface(inst.part), lo.min(hi), lo.max(hi))
            });
            let m = glam::Mat4::from_cols_array(&inst.transform().to_mat4());
            let ball = m.transform_point3(local);
            let (lo, hi) = catalog.mesh_box(inst.part);
            println!(
                "{:<8} #{:<5} ball at {:6.1}{:6.1}{:6.1} in the part  (box {:4.0}x{:4.0}x{:4.0})   pivot is {:5.2} LDU away",
                catalog.designation(inst.part),
                id.0,
                local.x, local.y, local.z,
                (hi.x - lo.x).abs(), (hi.y - lo.y).abs(), (hi.z - lo.z).abs(),
                ball.distance(j.pivot),
            );
        }
    }
}
