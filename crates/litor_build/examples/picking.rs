//! How often does picking select the part the cursor is actually over?
//!
//! `cargo run --release -p litor_build --example picking`
//!
//! Casts a grid of rays through the shipped sample from a normal viewing angle
//! and compares three answers: the world AABB (what picking used to do), the
//! part's own box, and the part's triangles.

use glam::{Mat4, Vec3};
use litor_build::pick::Ray;
use litor_model::PartInstanceId;

fn ray_aabb(ray: &Ray, min: Vec3, max: Vec3) -> Option<f32> {
    let (mut near, mut far) = (f32::NEG_INFINITY, f32::INFINITY);
    for i in 0..3 {
        let (o, d) = (ray.origin[i], ray.dir[i]);
        if d.abs() < 1e-8 {
            if o < min[i] || o > max[i] {
                return None;
            }
            continue;
        }
        let (mut t0, mut t1) = ((min[i] - o) / d, (max[i] - o) / d);
        if t0 > t1 {
            std::mem::swap(&mut t0, &mut t1);
        }
        near = near.max(t0);
        far = far.min(t1);
        if near > far {
            return None;
        }
    }
    (far >= 0.0).then_some(if near < 0.0 { far } else { near })
}

/// Möller–Trumbore.
fn ray_triangle(ray: &Ray, a: Vec3, b: Vec3, c: Vec3) -> Option<f32> {
    let (e1, e2) = (b - a, c - a);
    let p = ray.dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1.0 / det;
    let tv = ray.origin - a;
    let u = tv.dot(p) * inv;
    if !(-1e-6..=1.0 + 1e-6).contains(&u) {
        return None;
    }
    let q = tv.cross(e1);
    let v = ray.dir.dot(q) * inv;
    if v < -1e-6 || u + v > 1.0 + 1e-6 {
        return None;
    }
    let t = e2.dot(q) * inv;
    (t > 0.0).then_some(t)
}

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    println!("{}\n", sample.status);

    // A camera looking at the model from the front-right, as the app frames it.
    let mut lo = Vec3::splat(f32::INFINITY);
    let mut hi = Vec3::splat(f32::NEG_INFINITY);
    for inst in w.model().iter() {
        let b = inst.aabb(catalog.size(inst.part).extent());
        lo = lo.min(Vec3::from(b.min));
        hi = hi.max(Vec3::from(b.max));
    }
    let target = (lo + hi) * 0.5;
    let eye = target + Vec3::new(0.72, 0.42, 0.92).normalize() * (hi - lo).length();
    let view_proj = glam::camera::rh::proj::directx::perspective(0.7, 1.6, 4.0, 20_000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    let inv = view_proj.inverse();

    let start = std::time::Instant::now();
    let (mut rays, mut old_hits, mut agree, mut old_wrong, mut new_wrong) = (0, 0, 0, 0, 0);
    let mut old_only = 0;
    const N: i32 = 220;
    for iy in 0..N {
        for ix in 0..N {
            let ndc_x = (ix as f32 + 0.5) / N as f32 * 2.0 - 1.0;
            let ndc_y = 1.0 - (iy as f32 + 0.5) / N as f32 * 2.0;
            let ray = litor_build::camera_ray(inv, ndc_x, ndc_y);
            rays += 1;

            // What picking used to do: nearest world AABB.
            let mut old: Option<(f32, PartInstanceId)> = None;
            for inst in w.model().iter() {
                let b = inst.aabb(catalog.size(inst.part).extent());
                if let Some(t) = ray_aabb(&ray, Vec3::from(b.min), Vec3::from(b.max))
                    && old.is_none_or(|(bt, _)| t < bt)
                {
                    old = Some((t, inst.id));
                }
            }
            let new = litor_build::pick::pick_exact(
                w.model(),
                |p| catalog.size(p).extent(),
                |p| Some(catalog.mesh(p)),
                &ray,
            );
            if old.is_none() && new.is_none() {
                continue;
            }
            old_hits += 1;
            if old.map(|(_, id)| id) == new.map(|h| h.id) {
                agree += 1;
            }

            // Does the chosen part's own geometry actually lie under the ray?
            let touches = |id: Option<PartInstanceId>| -> bool {
                let Some(inst) = id.and_then(|i| w.model().get(i)) else { return false };
                let extent = catalog.size(inst.part).extent();
                let m = Mat4::from_cols_array(&inst.model_matrix(extent));
                let mesh = catalog.mesh(inst.part);
                mesh.indices.chunks_exact(3).any(|t| {
                    let v = |k: usize| {
                        m.transform_point3(Vec3::from(mesh.vertices[t[k] as usize].position))
                    };
                    ray_triangle(&ray, v(0), v(1), v(2)).is_some()
                })
            };
            // "Wrong" means a part was selected whose geometry is not under
            // the ray. Selecting nothing where there is nothing is right.
            if old.is_some() && !touches(old.map(|(_, id)| id)) {
                old_wrong += 1;
            }
            if new.is_some() && !touches(new.map(|h| h.id)) {
                new_wrong += 1;
            }
            if old.is_some() && new.is_none() {
                old_only += 1;
            }
        }
    }

    println!("{rays} rays, {old_hits} of them hit something");
    println!("  the two agree            {agree:>6}  ({:.1}%)", 100.0 * agree as f32 / old_hits as f32);
    println!(
        "  world box picked empty air {old_wrong:>4}  ({:.1}% of hits)",
        100.0 * old_wrong as f32 / old_hits as f32
    );
    println!(
        "  exact pick picked empty air{new_wrong:>4}  ({:.1}% of hits)",
        100.0 * new_wrong as f32 / old_hits as f32
    );
    println!(
        "  world box selected something where there was nothing {old_only} ({:.1}%)",
        100.0 * old_only as f32 / old_hits as f32
    );
    println!("  {:.2} ms per pick", start.elapsed().as_secs_f64() * 1000.0 / rays as f64);
}
