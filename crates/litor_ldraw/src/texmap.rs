//! LDraw's `!TEXMAP`: an image projected onto the geometry under it.
//!
//! A part (or a model) says how an image lies over its faces with one of
//! three projections, each placed by three points in the frame of the file
//! the `!TEXMAP` line is in:
//!
//! * `PLANAR p1 p2 p3`: the image is a rectangle. `p1` is its top left
//!   corner, `p2` its top right and `p3` its bottom left; a point's `u` is
//!   how far it is along `p1 → p2`, over that length, and its `v` how far
//!   along `p1 → p3`.
//! * `CYLINDRICAL p1 p2 p3 a`: the image is wrapped round a cylinder whose
//!   axis runs from `p1` (the bottom) to `p2` (the top). `p3` is on the
//!   bottom edge where the middle of the image touches, and the image spans
//!   `a` degrees round the axis, half each side of it. `v` is the height up
//!   the axis over its length, the image's bottom at `p1`.
//! * `SPHERICAL p1 p2 p3 a b`: the image is wrapped round a sphere centred
//!   on `p1`. Its middle touches the sphere at `p2`, and `p3` with the other
//!   two makes the plane through the image's middle row. It spans `a`
//!   degrees across that plane and `b` degrees up and down from it.
//!
//! The specification (<https://www.ldraw.org/texmap-spec.html>) leaves the
//! image's orientation to the points. Read as here — `p1` top left, `v`
//! down the image, and a curved image facing out the way a sticker does,
//! with `p3` on the side the image runs on to — the official library's
//! textured parts come out the right way round and the right way up.
//!
//! Coordinates come back with `(0, 0)` the image's top left and `(1, 1)` its
//! bottom right. A point off the image comes back outside that square, and
//! is drawn in the colour of the face underneath: an image does not repeat.

use glam::{Vec2, Vec3};

/// How the image is laid on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Planar,
    Cylindrical,
    Spherical,
}

/// One `!TEXMAP` projection, as written: in the frame of the file it is in.
#[derive(Debug, Clone, PartialEq)]
pub struct TexMap {
    pub method: Method,
    pub points: [Vec3; 3],
    /// Degrees: the sweep of a cylinder; across and up-and-down of a sphere.
    pub angles: [f32; 2],
    /// The image, by the name the line gives it.
    pub image: String,
    /// The gloss map, if there is one. Read and kept; not drawn.
    pub gloss: Option<String>,
}

/// Where a point lies off the image when the projection cannot place it:
/// clearly outside, so the face's own colour shows.
const NOWHERE: Vec2 = Vec2::new(-1.0, -1.0);

impl TexMap {
    /// The words after `START` or `NEXT`: a method, its numbers, the image
    /// and perhaps `GLOSSMAP` and a second image. `None` for anything else,
    /// which a program drawing textures treats as no texture at all.
    pub fn parse(tokens: &[&str]) -> Option<Self> {
        let (method, rest) = tokens.split_first()?;
        let (method, wanted) = match method.to_ascii_uppercase().as_str() {
            "PLANAR" => (Method::Planar, 9),
            "CYLINDRICAL" => (Method::Cylindrical, 10),
            "SPHERICAL" => (Method::Spherical, 11),
            _ => return None,
        };
        let numbers: Vec<f32> = rest.iter().take(wanted).map_while(|t| t.parse::<f32>().ok()).collect();
        if numbers.len() < wanted || numbers.iter().any(|n| !n.is_finite()) {
            return None;
        }
        let names = rest[wanted..].join(" ");
        let (image, gloss) = match names.to_ascii_uppercase().find(" GLOSSMAP ") {
            Some(at) => (names[..at].to_owned(), Some(unquote(&names[at + " GLOSSMAP ".len()..]))),
            None => (names, None),
        };
        let image = unquote(&image);
        if image.is_empty() {
            return None;
        }
        let point = |i: usize| Vec3::new(numbers[i], numbers[i + 1], numbers[i + 2]);
        Some(Self {
            method,
            points: [point(0), point(3), point(6)],
            angles: [numbers.get(9).copied().unwrap_or(0.0), numbers.get(10).copied().unwrap_or(0.0)],
            image,
            gloss: gloss.filter(|g| !g.is_empty()),
        })
    }

    /// Where on the image a point falls, the point in the projection's own
    /// frame.
    pub fn uv(&self, p: Vec3) -> Vec2 {
        match self.method {
            Method::Planar => self.planar(p),
            Method::Cylindrical => self.cylindrical(p),
            Method::Spherical => self.spherical(p),
        }
    }

    /// The three corners of a face. As [`TexMap::uv`], except that a face
    /// across the back of a curved projection — where the angle runs out at
    /// half a turn and starts again on the other side — is kept whole on one
    /// side, so it does not sweep back across the image between its corners.
    pub fn triangle(&self, p: [Vec3; 3]) -> [Vec2; 3] {
        let mut uv = p.map(|p| self.uv(p));
        let sweep = self.angles[0];
        if self.method == Method::Planar || sweep <= 0.0 || uv.contains(&NOWHERE) {
            return uv;
        }
        // A whole turn, in image widths.
        let turn = 360.0 / sweep;
        let (lo, hi) = uv.iter().fold((f32::MAX, f32::MIN), |(lo, hi), c| (lo.min(c.x), hi.max(c.x)));
        if hi - lo > turn * 0.5 {
            for c in &mut uv {
                if c.x < lo + turn * 0.5 {
                    c.x += turn;
                }
            }
        }
        uv
    }

    fn planar(&self, p: Vec3) -> Vec2 {
        let [p1, p2, p3] = self.points;
        let (across, down) = (p2 - p1, p3 - p1);
        let (a, d) = (across.length_squared(), down.length_squared());
        if a <= f32::EPSILON || d <= f32::EPSILON {
            return NOWHERE;
        }
        let rel = p - p1;
        Vec2::new(rel.dot(across) / a, rel.dot(down) / d)
    }

    fn cylindrical(&self, p: Vec3) -> Vec2 {
        let [p1, p2, p3] = self.points;
        let axis = p2 - p1;
        let height = axis.length();
        let sweep = self.angles[0];
        if height <= f32::EPSILON || sweep <= 0.0 {
            return NOWHERE;
        }
        let up = axis / height;
        let Some(out) = (p3 - p1).reject_from_normalized(up).try_normalize() else { return NOWHERE };
        // Facing out, the image runs on to the right: up × out.
        let right = up.cross(out);
        let rel = p - p1;
        let angle = rel.dot(right).atan2(rel.dot(out)).to_degrees();
        Vec2::new(0.5 + angle / sweep, 1.0 - rel.dot(up) / height)
    }

    fn spherical(&self, p: Vec3) -> Vec2 {
        let [p1, p2, p3] = self.points;
        let [across, high] = self.angles;
        let Some(out) = (p2 - p1).try_normalize() else { return NOWHERE };
        let Some(up) = out.cross(p3 - p1).try_normalize() else { return NOWHERE };
        if across <= 0.0 || high <= 0.0 {
            return NOWHERE;
        }
        let right = up.cross(out);
        let rel = p - p1;
        let (x, y, z) = (rel.dot(right), rel.dot(up), rel.dot(out));
        let longitude = x.atan2(z).to_degrees();
        let latitude = y.atan2((x * x + z * z).sqrt()).to_degrees();
        Vec2::new(0.5 + longitude / across, 0.5 - latitude / high)
    }
}

fn unquote(name: &str) -> String {
    let name = name.trim();
    name.strip_prefix('"').and_then(|n| n.strip_suffix('"')).unwrap_or(name).replace("\\\"", "\"")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn map(line: &str) -> TexMap {
        TexMap::parse(&line.split_whitespace().collect::<Vec<_>>()).expect("parses")
    }

    fn close(a: Vec2, b: Vec2) -> bool {
        (a - b).abs().max_element() < 1e-4
    }

    #[test]
    fn the_three_methods_and_their_words_are_read() {
        let flat = map("PLANAR 0 0 0 20 0 0 0 0 10 logo.png");
        assert_eq!(flat.method, Method::Planar);
        assert_eq!(flat.points[1], Vec3::new(20.0, 0.0, 0.0));
        assert_eq!(flat.image, "logo.png");
        assert_eq!(flat.gloss, None);

        let round = map("cylindrical 0 0 0 0 -8 0 10 0 0 90 \"my logo.png\" GLOSSMAP shine.png");
        assert_eq!(round.method, Method::Cylindrical);
        assert_eq!(round.angles, [90.0, 0.0]);
        assert_eq!(round.image, "my logo.png");
        assert_eq!(round.gloss.as_deref(), Some("shine.png"));

        let ball = map("SPHERICAL 0 -20 0 -26 -20 0 0 -20 -26 180 175 61287p02db.png");
        assert_eq!(ball.angles, [180.0, 175.0]);

        for bad in ["PLANAR 0 0 0 1 0 0 0 0", "PLANAR 0 0 0 20 0 0 0 0 10", "BOX 0 0 0 1 0 0 0 1 0 x.png", ""] {
            assert_eq!(TexMap::parse(&bad.split_whitespace().collect::<Vec<_>>()), None, "{bad}");
        }
    }

    #[test]
    fn planar_runs_from_the_first_point_across_to_the_second_and_down_to_the_third() {
        // A 20 × 10 image on the floor, its top left corner at the origin.
        let m = map("PLANAR 0 0 0 20 0 0 0 0 10 logo.png");
        assert!(close(m.uv(Vec3::ZERO), Vec2::new(0.0, 0.0)));
        assert!(close(m.uv(Vec3::new(20.0, 0.0, 0.0)), Vec2::new(1.0, 0.0)));
        assert!(close(m.uv(Vec3::new(0.0, 0.0, 10.0)), Vec2::new(0.0, 1.0)));
        assert!(close(m.uv(Vec3::new(5.0, 0.0, 5.0)), Vec2::new(0.25, 0.5)));
        // Off the plane, a point is where it would be dropped onto it.
        assert!(close(m.uv(Vec3::new(5.0, -7.0, 5.0)), Vec2::new(0.25, 0.5)));
        // And off the image is outside the unit square.
        assert!(m.uv(Vec3::new(30.0, 0.0, 5.0)).x > 1.0);
    }

    #[test]
    fn cylindrical_wraps_round_the_axis_from_the_bottom_up() {
        // Axis straight up (LDraw's -Y), 24 tall; the middle of the image
        // faces -Z, toward the front; a quarter turn each side.
        let m = map("CYLINDRICAL 0 0 0 0 -24 0 0 0 -10 180 label.png");
        assert!(close(m.uv(Vec3::new(0.0, 0.0, -10.0)), Vec2::new(0.5, 1.0)), "the bottom middle");
        assert!(close(m.uv(Vec3::new(0.0, -24.0, -10.0)), Vec2::new(0.5, 0.0)), "the top middle");
        assert!(close(m.uv(Vec3::new(0.0, -12.0, -10.0)), Vec2::new(0.5, 0.5)));
        // Seen from the front, the image runs on to the right (+X).
        assert!(close(m.uv(Vec3::new(10.0, -12.0, 0.0)), Vec2::new(1.0, 0.5)));
        assert!(close(m.uv(Vec3::new(-10.0, -12.0, 0.0)), Vec2::new(0.0, 0.5)));
        // Half way round to the side, half way across the half-image.
        let diagonal = Vec3::new(7.071, -12.0, -7.071);
        assert!(close(m.uv(diagonal), Vec2::new(0.75, 0.5)));
        // The radius does not matter, only the angle.
        assert!(close(m.uv(diagonal * Vec3::new(3.0, 1.0, 3.0)), Vec2::new(0.75, 0.5)));
    }

    #[test]
    fn spherical_spans_its_angles_across_and_up_from_the_middle() {
        // Centred on the origin, the image's middle at -Z, the middle row in
        // the horizontal plane, 180° across and 90° up and down.
        let m = map("SPHERICAL 0 0 0 0 0 -10 10 0 0 180 90 face.png");
        assert!(close(m.uv(Vec3::new(0.0, 0.0, -10.0)), Vec2::new(0.5, 0.5)), "the middle");
        // Up is LDraw's -Y, and the top of the image.
        assert!(close(m.uv(Vec3::new(0.0, -7.071, -7.071)), Vec2::new(0.5, 0.0)));
        assert!(close(m.uv(Vec3::new(0.0, 7.071, -7.071)), Vec2::new(0.5, 1.0)));
        // A quarter turn to the right is the right edge.
        assert!(close(m.uv(Vec3::new(10.0, 0.0, 0.0)), Vec2::new(1.0, 0.5)));
        assert!(close(m.uv(Vec3::new(-10.0, 0.0, 0.0)), Vec2::new(0.0, 0.5)));
    }

    #[test]
    fn the_official_heads_point_up() {
        // As 61287p01 writes it: the image's top is the head's top.
        let m = map("SPHERICAL 0 -20 0 -26 -20 0 0 -20 -26 180 175 61287p01db.png");
        let top = m.uv(Vec3::new(-18.0, -38.0, 0.0));
        let bottom = m.uv(Vec3::new(-18.0, -2.0, 0.0));
        assert!(top.y < 0.5 && bottom.y > 0.5, "{top} {bottom}");
    }

    #[test]
    fn a_face_across_the_back_of_a_curve_stays_on_one_side() {
        let m = map("CYLINDRICAL 0 0 0 0 -24 0 0 0 -10 180 label.png");
        // Straddling the back (+Z), a sliver either side of straight behind.
        let corners = [Vec3::new(-1.0, 0.0, 10.0), Vec3::new(1.0, 0.0, 10.0), Vec3::new(1.0, -24.0, 10.0)];
        let plain = corners.map(|c| m.uv(c));
        let spread = |uv: &[Vec2; 3]| {
            let xs = uv.map(|c| c.x);
            xs.iter().copied().fold(f32::MIN, f32::max) - xs.iter().copied().fold(f32::MAX, f32::min)
        };
        assert!(spread(&plain) > 1.5, "corner by corner, the face crosses the image");
        let kept = m.triangle(corners);
        assert!(spread(&kept) < 0.1, "{kept:?}");
        assert!(kept.iter().all(|c| c.x > 1.0 || c.x < 0.0), "and is off the image, as straight behind is");
    }

    #[test]
    fn a_projection_with_nothing_to_measure_by_is_off_the_image() {
        let m = map("PLANAR 0 0 0 0 0 0 0 0 10 logo.png");
        assert_eq!(m.uv(Vec3::ONE), NOWHERE);
        let m = map("CYLINDRICAL 0 0 0 0 -24 0 0 -5 0 90 label.png");
        assert_eq!(m.uv(Vec3::ONE), NOWHERE, "the third point on the axis");
    }
}
