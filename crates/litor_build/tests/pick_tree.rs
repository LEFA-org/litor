//! Picking through the workspace's tree selects exactly what a scan of the
//! whole model selects, on the shipped sample: rays through the model as the
//! app frames it, random rays from every side, and both again after edits.
//! Skips itself without a library.

use glam::Vec3;
use litor_build::pick::{self, Ray};
use litor_build::{Workspace, camera_ray};
use litor_model::{PartInstanceId, Pos};
use litor_parts::Catalog;

/// The model's box.
fn bounds(w: &Workspace, catalog: &Catalog) -> (Vec3, Vec3) {
    w.model().iter().fold((Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)), |(lo, hi), inst| {
        let b = inst.aabb(catalog.size(inst.part).extent());
        (lo.min(Vec3::from(b.min)), hi.max(Vec3::from(b.max)))
    })
}

/// A grid of rays through the view the app opens on, and as many again from
/// random directions at random points of the model.
fn rays(lo: Vec3, hi: Vec3) -> Vec<Ray> {
    let target = (lo + hi) * 0.5;
    let eye = target + Vec3::new(0.72, 0.42, 0.92).normalize() * (hi - lo).length();
    let view_proj = glam::camera::rh::proj::directx::perspective(0.7, 1.6, 4.0, 20_000.0)
        * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
    let inv = view_proj.inverse();
    const N: i32 = 30;
    let mut out: Vec<Ray> = (0..N * N)
        .map(|i| {
            let (ix, iy) = (i % N, i / N);
            camera_ray(inv, (ix as f32 + 0.5) / N as f32 * 2.0 - 1.0, 1.0 - (iy as f32 + 0.5) / N as f32 * 2.0)
        })
        .collect();
    let mut seed = 0x9e37_79b9_7f4a_7c15u64;
    let mut unit = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed >> 11) as f32 / (1u64 << 53) as f32
    };
    for _ in 0..N * N {
        let at = lo + (hi - lo) * Vec3::new(unit(), unit(), unit());
        let from = Vec3::new(unit() - 0.5, unit() - 0.5, unit() - 0.5).normalize_or(Vec3::Y);
        let origin = at + from * (hi - lo).length();
        out.push(Ray { origin, dir: (at - origin).normalize() });
    }
    out
}

/// Every ray, both ways, both kinds of pick; and a filtered pick, as the
/// app hides parts.
fn agree(w: &Workspace, catalog: &Catalog, rays: &[Ray], when: &str) {
    let extent_of = |p| catalog.size(p).extent();
    let mesh_of = |p| Some(catalog.mesh(p));
    let shown = |inst: &litor_model::PartInstance| inst.id.0 % 7 != 0;
    let mut hits = 0;
    for (i, ray) in rays.iter().enumerate() {
        let scan = pick::pick_exact(w.model(), extent_of, mesh_of, ray);
        assert_eq!(w.pick_exact_where(catalog, ray, |_| true), scan, "exact pick, ray {i}, {when}");
        assert_eq!(
            w.pick_exact_where(catalog, ray, shown),
            pick::pick_exact_where(w.model(), extent_of, mesh_of, ray, shown),
            "exact pick of what is shown, ray {i}, {when}"
        );
        assert_eq!(w.pick_box(catalog, ray), pick::pick(w.model(), extent_of, ray), "box pick, ray {i}, {when}");
        hits += usize::from(scan.is_some());
    }
    assert!(hits * 4 > rays.len(), "only {hits} of {} rays hit the sample {when}", rays.len());
}

#[test]
fn the_tree_selects_what_the_scan_selects_on_the_sample() {
    let shared = Catalog::shared();
    if !shared.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(shared);
    // The parts the file carries itself are only in the catalog it comes back with.
    let catalog = sample.catalog.as_ref().unwrap_or(shared);
    let mut w = sample.workspace;
    w.set_allow_overlap(true);
    let (lo, hi) = bounds(&w, catalog);
    let rays = rays(lo, hi);
    agree(&w, catalog, &rays, "as loaded");

    // A few parts moved: set aside and tested on their own.
    let ids: Vec<PartInstanceId> = w.model().iter().map(|i| i.id).collect();
    for id in ids.iter().step_by(97) {
        let _ = w.move_part(catalog, *id, Pos::new(0, 24, 20));
    }
    agree(&w, catalog, &rays, "after moves");

    // One deleted, and one put back by undo at the end of the model.
    let _ = w.remove_part(catalog, ids[ids.len() / 2]);
    agree(&w, catalog, &rays, "after a delete");
    w.undo(catalog);
    agree(&w, catalog, &rays, "after an undo");
}
