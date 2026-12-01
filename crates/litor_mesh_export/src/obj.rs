//! A scene as Wavefront OBJ with its MTL.
//!
//! - **Units**: millimetres.
//! - **Frame**: the export frame ([`crate::scene`]): Y up, right-handed, the
//!   model's front facing +Z — what Blender's and most importers' OBJ
//!   defaults read as upright.
//! - **Materials**: one per colour in the `.mtl` beside it, named
//!   `4_Red` (LDraw code, then name): `Kd` the sRGB colour, `d` its alpha,
//!   and the PBR extension's `Pm` / `Pr` from the colour's finish.
//! - **Objects**: `o 3001_42` (part number, Litor instance id) per part
//!   instance, its faces under the `usemtl` of each colour it takes; or with
//!   [`Grouping::Merged`] one object for the model, a group per colour.
//!
//! Positions and normals are baked into model space, one normal per
//! position, so a face is `f a//a b//b c//c`.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use crate::glb::{Baked, Grouping, bake};
use crate::scene::{Scene, Swatch};

/// A number short: `8`, `-3.2`, `0.0004`, never `-0`.
fn num(out: &mut String, x: f32, places: usize) {
    let start = out.len();
    let _ = write!(out, "{x:.places$}");
    if out[start..].contains('.') {
        while out.ends_with('0') {
            out.pop();
        }
        if out.ends_with('.') {
            out.pop();
        }
    }
    if &out[start..] == "-0" {
        out.truncate(start);
        out.push('0');
    }
}

fn triple(out: &mut String, tag: &str, v: [f32; 3], places: usize) {
    out.push_str(tag);
    for x in v {
        out.push(' ');
        num(out, x, places);
    }
    out.push('\n');
}

/// Append one baked colour group's vertices and faces; `base` is how many
/// vertices the file already has.
fn emit(out: &mut String, baked: &BTreeMap<Swatch, Baked>, scene: &Scene, base: &mut usize, groups: bool) {
    for (swatch, b) in baked {
        if b.indices.is_empty() {
            continue;
        }
        let name = scene.look(*swatch).slug();
        if groups {
            let _ = writeln!(out, "g {name}");
        }
        let _ = writeln!(out, "usemtl {name}");
        for (p, n) in b.positions.iter().zip(&b.normals) {
            triple(out, "v", *p, 3);
            triple(out, "vn", *n, 3);
        }
        for tri in b.indices.chunks_exact(3) {
            let [a, b, c] = [tri[0], tri[1], tri[2]].map(|i| i as usize + *base + 1);
            let _ = writeln!(out, "f {a}//{a} {b}//{b} {c}//{c}");
        }
        *base += b.positions.len();
    }
}

/// The `.obj` and its `.mtl`. `mtl_name` is the file name the `.obj`'s
/// `mtllib` names. `progress` hears `(done, of)` placements and stops the
/// work by returning `false`.
pub fn write(
    scene: &Scene,
    grouping: Grouping,
    mtl_name: &str,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Option<(Vec<u8>, Vec<u8>)> {
    let mut out = String::new();
    let _ = writeln!(out, "# {} - exported by Litor", scene.name);
    let _ = writeln!(out, "# Millimetres; Y up, right-handed, the model's front facing +Z.");
    let _ = writeln!(out, "mtllib {mtl_name}");
    let total = scene.placed.len();
    let mut base = 0;
    match grouping {
        Grouping::Merged => {
            let mut baked = BTreeMap::new();
            for (done, chunk) in scene.placed.chunks(64).enumerate() {
                if !progress(done * 64, total) {
                    return None;
                }
                bake(scene, chunk, &mut baked);
            }
            let _ = writeln!(out, "o {}", object_name(&scene.name));
            emit(&mut out, &baked, scene, &mut base, true);
        }
        Grouping::PerPart => {
            for (done, placed) in scene.placed.iter().enumerate() {
                if done % 64 == 0 && !progress(done, total) {
                    return None;
                }
                let mut baked = BTreeMap::new();
                bake(scene, [placed], &mut baked);
                let _ = writeln!(out, "o {}_{}", object_name(&scene.shapes[placed.shape].designation), placed.id);
                emit(&mut out, &baked, scene, &mut base, false);
            }
        }
    }
    if !progress(total, total) {
        return None;
    }
    Some((out.into_bytes(), mtl(scene).into_bytes()))
}

/// A name OBJ reads as one word.
fn object_name(name: &str) -> String {
    let s: String = name.chars().map(|c| if c.is_whitespace() { '_' } else { c }).collect();
    if s.is_empty() { "model".into() } else { s }
}

/// The material library: one material per colour.
pub fn mtl(scene: &Scene) -> String {
    let mut out = String::from("# Litor colours: LDraw code and name. Kd is sRGB.\n");
    for look in scene.looks.values() {
        let (metallic, roughness) = look.metallic_roughness();
        let rgb = look.rgb.map(|c| c as f32 / 255.0);
        let _ = writeln!(out, "\nnewmtl {}", look.slug());
        triple(&mut out, "Kd", rgb, 4);
        // A metal's highlight takes its colour; a plastic's is white.
        let specular = if metallic > 0.5 { rgb } else { [0.25; 3] };
        triple(&mut out, "Ks", specular, 4);
        out.push_str("Ns ");
        num(&mut out, (1.0 - roughness).powi(2) * 900.0, 1);
        out.push_str("\nd ");
        num(&mut out, look.alpha as f32 / 255.0, 4);
        out.push_str("\nPm ");
        num(&mut out, metallic, 2);
        out.push_str("\nPr ");
        num(&mut out, roughness, 2);
        out.push_str("\nillum 2\n");
    }
    out
}

/// Faces in an OBJ: lines starting `f `.
pub fn face_count(obj: &str) -> usize {
    obj.lines().filter(|l| l.starts_with("f ")).count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scene::fixture;

    #[test]
    fn numbers_are_short_and_never_negative_zero() {
        let s = |x: f32| {
            let mut out = String::new();
            num(&mut out, x, 4);
            out
        };
        assert_eq!(s(8.0), "8");
        assert_eq!(s(-3.2), "-3.2");
        assert_eq!(s(-0.00001), "0");
        assert_eq!(s(9.6), "9.6");
    }

    #[test]
    fn every_triangle_is_a_face_under_its_colour() {
        let scene = fixture::scene();
        for grouping in [Grouping::PerPart, Grouping::Merged] {
            let (obj, mtl) = write(&scene, grouping, "fixture.mtl", &mut |_, _| true).unwrap();
            let obj = String::from_utf8(obj).unwrap();
            let mtl = String::from_utf8(mtl).unwrap();
            assert_eq!(face_count(&obj), scene.triangles(), "{grouping:?}");
            assert!(obj.contains("mtllib fixture.mtl"));
            // Every face index names a vertex the file has.
            let vertices = obj.lines().filter(|l| l.starts_with("v ")).count();
            for line in obj.lines().filter(|l| l.starts_with("f ")) {
                for corner in line[2..].split(' ') {
                    let i: usize = corner.split("//").next().unwrap().parse().unwrap();
                    assert!((1..=vertices).contains(&i));
                }
            }
            // Every material used is defined.
            for used in obj.lines().filter_map(|l| l.strip_prefix("usemtl ")) {
                assert!(mtl.contains(&format!("newmtl {used}\n")), "{used}");
            }
        }
        let (obj, _) = write(&scene, Grouping::PerPart, "f.mtl", &mut |_, _| true).unwrap();
        let obj = String::from_utf8(obj).unwrap();
        assert_eq!(obj.lines().filter(|l| l.starts_with("o ")).count(), 4);
        assert!(obj.contains("o cube-print_3\n"));
        assert!(obj.contains("usemtl 0_Black\n"), "the print keeps its colour");
    }

    #[test]
    fn the_mtl_says_alpha_and_finish() {
        let scene = fixture::scene();
        let mtl = mtl(&scene);
        assert!(mtl.contains("newmtl 47_Trans-Clear\nKd 0.9882 0.9882 0.9882\n"), "{mtl}");
        assert!(mtl.contains("d 0.502\n"));
    }
}
