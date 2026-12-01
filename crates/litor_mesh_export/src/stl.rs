//! A scene as binary STL, for a slicer.
//!
//! - **Units**: millimetres, which is what every slicer assumes of STL.
//! - **Frame**: Z up, right-handed, the model's front facing −Y — a slicer's
//!   bed is the XY plane, so a model written Y up would lie on its back. It
//!   is the export frame ([`crate::scene`]) turned a quarter about X.
//! - **Triangles**: every face of every placed part, baked into model space,
//!   counter-clockwise from outside, with a facet normal worked out from the
//!   corners (readers ignore the stored one or expect exactly that).
//!
//! STL has no colours. [`write`] is the whole model in one body; [`per_colour`]
//! is one file per colour — the way a multi-material slicer takes a model,
//! one body per filament — with a print's faces in the print's colour.
//!
//! Library parts are not always watertight (studs and tubes are separate
//! shells, and some parts have open edges), so a slicer may need to repair
//! them.

use std::collections::BTreeMap;

use glam::Vec3;

use crate::scene::{Scene, Swatch};

/// Bytes a triangle takes: normal, three corners, attribute count.
const TRIANGLE: usize = 50;

/// The export frame (Y up) to STL's (Z up).
fn z_up(v: Vec3) -> Vec3 {
    Vec3::new(v.x, -v.z, v.y)
}

/// One body being written: the triangles' bytes and how many.
struct Body {
    bytes: Vec<u8>,
    count: u32,
}

impl Body {
    fn new() -> Self {
        Self { bytes: Vec::new(), count: 0 }
    }

    fn push(&mut self, corners: [Vec3; 3]) {
        let [a, b, c] = corners.map(z_up);
        let n = (b - a).cross(c - a).normalize_or_zero();
        for v in [n, a, b, c] {
            for x in v.to_array() {
                self.bytes.extend_from_slice(&x.to_le_bytes());
            }
        }
        self.bytes.extend_from_slice(&0u16.to_le_bytes());
        self.count += 1;
    }

    fn file(self, title: &str) -> Vec<u8> {
        // 80 bytes, ASCII, and not starting with `solid`, which some readers
        // take for the text format.
        let mut header = format!("Litor binary STL - {title} - mm, Z up").into_bytes();
        header.retain(u8::is_ascii);
        header.resize(80, b' ');
        let mut out = Vec::with_capacity(84 + self.bytes.len());
        out.extend_from_slice(&header);
        out.extend_from_slice(&self.count.to_le_bytes());
        out.extend_from_slice(&self.bytes);
        out
    }
}

/// The whole scene in one file. `progress` hears `(done, of)` placements and
/// stops the work by returning `false`.
pub fn write(scene: &Scene, progress: &mut dyn FnMut(usize, usize) -> bool) -> Option<Vec<u8>> {
    let mut body = Body::new();
    body.bytes.reserve(scene.triangles() * TRIANGLE);
    let total = scene.placed.len();
    for (done, placed) in scene.placed.iter().enumerate() {
        if done % 64 == 0 && !progress(done, total) {
            return None;
        }
        scene.triangles_of(placed, &mut |corners, _| body.push(corners));
    }
    progress(total, total).then(|| body.file(&scene.name))
}

/// One file per colour, in the scene's colour order.
pub fn per_colour(scene: &Scene, progress: &mut dyn FnMut(usize, usize) -> bool) -> Option<Vec<(Swatch, Vec<u8>)>> {
    let mut bodies: BTreeMap<Swatch, Body> = BTreeMap::new();
    let total = scene.placed.len();
    for (done, placed) in scene.placed.iter().enumerate() {
        if done % 64 == 0 && !progress(done, total) {
            return None;
        }
        scene.triangles_of(placed, &mut |corners, swatch| bodies.entry(swatch).or_insert_with(Body::new).push(corners));
    }
    if !progress(total, total) {
        return None;
    }
    Some(
        bodies
            .into_iter()
            .map(|(swatch, body)| {
                let look = scene.look(swatch);
                (swatch, body.file(&format!("{} - {}", scene.name, look.name)))
            })
            .collect(),
    )
}

/// The triangle count a binary STL says it holds, when its length agrees.
pub fn triangle_count(stl: &[u8]) -> Option<u32> {
    let count = u32::from_le_bytes(stl.get(80..84)?.try_into().ok()?);
    (stl.len() == 84 + count as usize * TRIANGLE).then_some(count)
}

/// The corners of every triangle in a binary STL.
pub fn corners(stl: &[u8]) -> Vec<[Vec3; 3]> {
    stl.get(84..)
        .unwrap_or_default()
        .chunks_exact(TRIANGLE)
        .map(|t| {
            let f = |k: usize| f32::from_le_bytes(t[k * 4..k * 4 + 4].try_into().unwrap());
            let v = |c: usize| Vec3::new(f(c * 3), f(c * 3 + 1), f(c * 3 + 2));
            [v(1), v(2), v(3)]
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::fixture;

    #[test]
    fn every_triangle_is_written_once_z_up_in_millimetres() {
        let scene = fixture::scene();
        let stl = write(&scene, &mut |_, _| true).unwrap();
        assert_eq!(triangle_count(&stl), Some(scene.triangles() as u32));
        assert!(!stl.starts_with(b"solid"));
        let all: Vec<Vec3> = corners(&stl).into_iter().flatten().collect();
        let lo = all.iter().fold(Vec3::splat(f32::INFINITY), |a, b| a.min(*b));
        let hi = all.iter().fold(Vec3::splat(f32::NEG_INFINITY), |a, b| a.max(*b));
        // Three cubes along X, -16 to 16; two high, which is Z now; the
        // fixture's Z of 0..8 is −Y.
        assert_eq!((lo.x, hi.x), (-16.0, 16.0));
        assert_eq!((lo.z, hi.z), (0.0, 16.0));
        assert_eq!((lo.y, hi.y), (-8.0, 0.0));
    }

    #[test]
    fn per_colour_splits_the_print_into_its_own_file() {
        let scene = fixture::scene();
        let files = per_colour(&scene, &mut |_, _| true).unwrap();
        let codes: Vec<Swatch> = files.iter().map(|(s, _)| *s).collect();
        assert_eq!(codes, [Swatch::Code(0), Swatch::Code(1), Swatch::Code(4), Swatch::Code(47)]);
        let total: u32 = files.iter().map(|(_, f)| triangle_count(f).unwrap()).sum();
        assert_eq!(total as usize, scene.triangles());
        // The print is the top face of one cube: two triangles.
        assert_eq!(triangle_count(&files[0].1), Some(2));
    }
}
