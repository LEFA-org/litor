//! How often does picking select the part the cursor is actually over?
//!
//! `cargo run --release -p litor_build --example picking`
//!
//! Casts a grid of rays through the shipped sample from a normal viewing angle
//! and compares three answers: the world AABB (what picking used to do), the
//! part's own box, and the part's triangles.
//!
//! `cargo run --release -p litor_build --example picking -- scale [counts...]`
//!
//! How long a pick takes as the model grows: the sample, and the sample
//! repeated to ten and fifty thousand parts ([`litor_build::demo::tiled`]).
//! The same rays are picked by a scan of every part and through the
//! workspace's tree, and the two answers are checked to be the same.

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
    if std::env::args().nth(1).as_deref() == Some("scale") {
        scale(&catalog, w.model());
        return;
    }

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

/// Pick timings at the sample's size and repeated past it.
fn scale(catalog: &litor_parts::Catalog, base: &litor_model::Model) {
    let counts: Vec<usize> = {
        let asked: Vec<usize> = std::env::args().skip(2).filter_map(|a| a.parse().ok()).collect();
        if asked.is_empty() { vec![base.len(), 10_000, 50_000] } else { asked }
    };
    const N: i32 = 60;
    println!(
        "{:>7} {:>5} │ {:>10} {:>10} │ {:>10} {:>10} {:>10} │ {:>9} {:>9} │ {:>8}",
        "parts", "hits", "scan p50", "scan p95", "tree p50", "tree p95", "build", "box scan", "box tree", "speed-up"
    );
    println!("{}", "─".repeat(110));
    for count in counts {
        let mut w = litor_build::Workspace::new();
        w.load_model(catalog, litor_build::demo::tiled(base, catalog, count));
        let extent_of = |p| catalog.size(p).extent();
        let mesh_of = |p| Some(catalog.mesh(p));

        // The whole model in view, as the app frames it on opening — the
        // view where the most parts lie along any one ray.
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for inst in w.model().iter() {
            let b = inst.aabb(catalog.size(inst.part).extent());
            lo = lo.min(Vec3::from(b.min));
            hi = hi.max(Vec3::from(b.max));
        }
        let target = (lo + hi) * 0.5;
        let eye = target + Vec3::new(0.72, 0.42, 0.92).normalize() * (hi - lo).length();
        let inv = (glam::camera::rh::proj::directx::perspective(0.7, 1.6, 4.0, 200_000.0)
            * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y))
        .inverse();
        let rays: Vec<Ray> = (0..N * N)
            .map(|i| {
                let (ix, iy) = (i % N, i / N);
                litor_build::camera_ray(inv, (ix as f32 + 0.5) / N as f32 * 2.0 - 1.0, 1.0 - (iy as f32 + 0.5) / N as f32 * 2.0)
            })
            .collect();

        // Building the tree is the first pick's cost, and every edit that
        // outgrows what it sets aside.
        let started = std::time::Instant::now();
        let _ = w.pick_exact_where(catalog, &rays[0], |_| true);
        let build = started.elapsed().as_secs_f64() * 1000.0;

        let (mut scan, mut tree, mut box_scan, mut box_tree) = (Vec::new(), Vec::new(), 0.0, 0.0);
        for ray in &rays {
            let started = std::time::Instant::now();
            let a = litor_build::pick::pick_exact(w.model(), extent_of, mesh_of, ray);
            scan.push(started.elapsed().as_secs_f64() * 1000.0);
            let started = std::time::Instant::now();
            let b = w.pick_exact_where(catalog, ray, |_| true);
            tree.push(started.elapsed().as_secs_f64() * 1000.0);
            assert_eq!(a, b, "the tree and the scan disagree");
            // A ray into empty sky is nearly free through the tree and says
            // nothing about it; what matters is the cursor over the model.
            if a.is_none() {
                scan.pop();
                tree.pop();
            }

            let started = std::time::Instant::now();
            let a = litor_build::pick::pick(w.model(), extent_of, ray);
            box_scan += started.elapsed().as_secs_f64() * 1000.0;
            let started = std::time::Instant::now();
            let b = w.pick_box(catalog, ray);
            box_tree += started.elapsed().as_secs_f64() * 1000.0;
            assert_eq!(a, b, "the tree and the scan disagree on boxes");
        }
        let p = |v: &mut Vec<f64>, q: usize| {
            v.sort_by(f64::total_cmp);
            v[(v.len() * q / 100).min(v.len() - 1)]
        };
        let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
        let speedup = mean(&scan) / mean(&tree);
        let (n, hit) = (rays.len() as f64, scan.len());
        println!(
            "{:>7} {:>5} │ {:>8.3}ms {:>8.3}ms │ {:>8.3}ms {:>8.3}ms {:>8.1}ms │ {:>7.3}ms {:>7.3}ms │ {:>7.0}x",
            w.model().len(),
            hit,
            p(&mut scan, 50),
            p(&mut scan, 95),
            p(&mut tree, 50),
            p(&mut tree, 95),
            build,
            box_scan / n,
            box_tree / n,
            speedup,
        );
    }
    println!("\n{} rays per row through the whole model in view. Exact-pick columns are over the rays that", N * N);
    println!("hit a part (the cursor over the model); box columns are means over every ray.");
}
