//! Enough SVG to read a Lucide icon, and no more.
//!
//! Lucide ships 24×24 line drawings: `<path>`, `<circle>` and `<rect>`, with
//! path data using only `M m L l H h V v A a Z z`. Not one of the icons this
//! app uses contains a cubic or quadratic curve. That is a small enough
//! grammar to read here rather than to pull a renderer in for — `resvg` and
//! its rasteriser would be the largest dependency in the workspace, to draw
//! thirteen pictures that are already line segments.
//!
//! Everything comes out as polylines in the file's own 24-unit box, so
//! [`crate::icon`] draws a Lucide icon exactly the way it drew the hand-made
//! ones: scale the box, stroke the lines.
//!
//! What is deliberately not here: fills, gradients, transforms, `<g>`,
//! `<polyline>`, `<line>`, and the cubic and quadratic curve commands. A file
//! that needs any of them parses to nothing rather than to something wrong,
//! and [`crate::icon`]'s tests are what notice.

/// A flattened drawing: polylines in the SVG's own coordinate box.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    /// The `viewBox` side. Lucide is always 24.
    pub box_size: f32,
    /// Stroke width in those same units. Lucide is always 2.
    pub stroke_width: f32,
    pub paths: Vec<Vec<[f32; 2]>>,
}

/// How finely an arc is broken into segments.
///
/// An icon is drawn at 12 to 20 pixels, where a 24-unit circle is about six
/// pixels across; a sixteenth of a turn per segment is already finer than the
/// pixel grid, and a rounder number would only cost vertices.
const RADIANS_PER_SEGMENT: f32 = std::f32::consts::FRAC_PI_8;

/// Read one Lucide SVG.
///
/// Returns `None` if the file has no `viewBox`, which is the one thing every
/// shape below depends on.
pub fn parse(source: &str) -> Option<Drawing> {
    let view_box = attribute(source, "viewBox")?;
    let box_size = view_box.split_whitespace().nth(2)?.parse().ok()?;
    let stroke_width = attribute(source, "stroke-width")
        .and_then(|w| w.parse().ok())
        .unwrap_or(2.0);

    let mut paths = Vec::new();
    for element in source.split('<').skip(1) {
        let (name, rest) = element.split_at(
            element.find(|c: char| c.is_whitespace() || c == '>' || c == '/').unwrap_or(0),
        );
        match name {
            "path" => {
                if let Some(d) = attribute(rest, "d") {
                    paths.extend(path_data(&d));
                }
            }
            "circle" => {
                let cx = number_attribute(rest, "cx")?;
                let cy = number_attribute(rest, "cy")?;
                let r = number_attribute(rest, "r")?;
                paths.push(ellipse(cx, cy, r, r));
            }
            "rect" => {
                let x = number_attribute(rest, "x").unwrap_or(0.0);
                let y = number_attribute(rest, "y").unwrap_or(0.0);
                let w = number_attribute(rest, "width")?;
                let h = number_attribute(rest, "height")?;
                // Lucide writes only `rx`, and means both.
                let r = number_attribute(rest, "rx").unwrap_or(0.0).min(w / 2.0).min(h / 2.0);
                paths.push(rounded_rect(x, y, w, h, r));
            }
            _ => {}
        }
    }
    (!paths.is_empty()).then_some(Drawing { box_size, stroke_width, paths })
}

/// The value of `name="…"`, taking the first match.
fn attribute(source: &str, name: &str) -> Option<String> {
    // `stroke-width` must not match inside `stroke-linewidth`, so the byte
    // before the name has to be a separator.
    let mut from = 0;
    loop {
        let at = from + source[from..].find(name)?;
        let before = source[..at].chars().next_back();
        let after = source[at + name.len()..].trim_start();
        if before.is_none_or(|c| c.is_whitespace() || c == '<') && after.starts_with('=') {
            let rest = after.trim_start_matches('=').trim_start();
            let quote = rest.chars().next()?;
            if quote == '"' || quote == '\'' {
                let body = &rest[1..];
                return Some(body[..body.find(quote)?].to_owned());
            }
        }
        from = at + name.len();
    }
}

fn number_attribute(source: &str, name: &str) -> Option<f32> {
    attribute(source, name)?.trim().parse().ok()
}

/// Walk one `d` attribute, flattening as it goes.
fn path_data(d: &str) -> Vec<Vec<[f32; 2]>> {
    let mut lexer = Lexer::new(d);
    let mut paths: Vec<Vec<[f32; 2]>> = Vec::new();
    let mut current: Vec<[f32; 2]> = Vec::new();
    // Where the subpath began, for `Z`.
    let mut start = [0.0f32, 0.0];
    let mut at = [0.0f32, 0.0];
    let mut command = ' ';

    loop {
        // A command letter, or a repeat of the last one when a number comes
        // where a letter could have. `M 1 2 3 4` is a move and then a line.
        if let Some(letter) = lexer.command() {
            command = letter;
        } else if lexer.at_end() {
            break;
        } else if command == ' ' {
            // Numbers before any command: the file is not a path.
            break;
        } else if command == 'M' {
            command = 'L';
        } else if command == 'm' {
            command = 'l';
        }

        let relative = command.is_ascii_lowercase();
        let base = if relative { at } else { [0.0, 0.0] };
        match command.to_ascii_uppercase() {
            'M' => {
                if current.len() > 1 {
                    paths.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                let Some(p) = lexer.point(base) else { break };
                at = p;
                start = p;
                current.push(p);
            }
            'L' => {
                let Some(p) = lexer.point(base) else { break };
                at = p;
                current.push(p);
            }
            'H' => {
                let Some(x) = lexer.number() else { break };
                at = [base[0] + x, at[1]];
                current.push(at);
            }
            'V' => {
                let Some(y) = lexer.number() else { break };
                at = [at[0], base[1] + y];
                current.push(at);
            }
            'A' => {
                let (Some(rx), Some(ry), Some(rotation)) =
                    (lexer.number(), lexer.number(), lexer.number())
                else {
                    break;
                };
                // **Flags are one character each, not numbers.** `0 1-6` is a
                // flag, a flag and a coordinate; reading them as numbers turns
                // `1-6` into 1 and −6 and drags the next coordinate along.
                let (Some(large), Some(sweep)) = (lexer.flag(), lexer.flag()) else { break };
                let Some(end) = lexer.point(base) else { break };
                arc(&mut current, at, end, rx, ry, rotation.to_radians(), large, sweep);
                at = end;
            }
            'Z' => {
                if let Some(first) = current.first().copied() {
                    current.push(first);
                }
                at = start;
                if current.len() > 1 {
                    paths.push(std::mem::take(&mut current));
                } else {
                    current.clear();
                }
                // A `z` followed by more drawing continues from the start
                // point, which `scale.svg` relies on: `…a5 5 0 0 1-6 0zV7`.
                current.push(at);
            }
            _ => break,
        }
    }
    if current.len() > 1 {
        paths.push(current);
    }
    paths
}

/// A closed ellipse, sampled.
fn ellipse(cx: f32, cy: f32, rx: f32, ry: f32) -> Vec<[f32; 2]> {
    let steps = ((std::f32::consts::TAU / RADIANS_PER_SEGMENT).ceil() as usize).max(8);
    (0..=steps)
        .map(|i| {
            let t = std::f32::consts::TAU * i as f32 / steps as f32;
            [cx + rx * t.cos(), cy + ry * t.sin()]
        })
        .collect()
}

/// A rectangle, with quarter-circle corners when `r` is not zero.
fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Vec<[f32; 2]> {
    if r <= 0.0 {
        return vec![[x, y], [x + w, y], [x + w, y + h], [x, y + h], [x, y]];
    }
    let mut points = Vec::new();
    // Corners, clockwise from the top left, each with the centre of its arc
    // and the angle it starts at.
    let corners = [
        ([x + r, y + r], std::f32::consts::PI),
        ([x + w - r, y + r], -std::f32::consts::FRAC_PI_2),
        ([x + w - r, y + h - r], 0.0),
        ([x + r, y + h - r], std::f32::consts::FRAC_PI_2),
    ];
    let steps = ((std::f32::consts::FRAC_PI_2 / RADIANS_PER_SEGMENT).ceil() as usize).max(2);
    for (centre, from) in corners {
        for i in 0..=steps {
            let t = from + std::f32::consts::FRAC_PI_2 * i as f32 / steps as f32;
            points.push([centre[0] + r * t.cos(), centre[1] + r * t.sin()]);
        }
    }
    if let Some(first) = points.first().copied() {
        points.push(first);
    }
    points
}

/// SVG's elliptical arc, endpoint form, flattened onto `into`.
///
/// Straight out of the specification's F.6.5: an arc is given by where it
/// ends rather than by where it turns, so the centre has to be recovered
/// before it can be sampled.
#[allow(clippy::too_many_arguments)]
fn arc(
    into: &mut Vec<[f32; 2]>,
    from: [f32; 2],
    to: [f32; 2],
    rx: f32,
    ry: f32,
    rotation: f32,
    large: bool,
    sweep: bool,
) {
    // A radius of zero is a straight line, and so is going nowhere.
    if rx == 0.0 || ry == 0.0 || (from[0] == to[0] && from[1] == to[1]) {
        into.push(to);
        return;
    }
    let (mut rx, mut ry) = (rx.abs(), ry.abs());
    let (cos, sin) = (rotation.cos(), rotation.sin());

    let dx = (from[0] - to[0]) / 2.0;
    let dy = (from[1] - to[1]) / 2.0;
    let x1 = cos * dx + sin * dy;
    let y1 = -sin * dx + cos * dy;

    // Radii too small to reach both ends are scaled up until they just do.
    let lambda = (x1 * x1) / (rx * rx) + (y1 * y1) / (ry * ry);
    if lambda > 1.0 {
        let s = lambda.sqrt();
        rx *= s;
        ry *= s;
    }

    let numerator = (rx * rx * ry * ry - rx * rx * y1 * y1 - ry * ry * x1 * x1).max(0.0);
    let denominator = rx * rx * y1 * y1 + ry * ry * x1 * x1;
    let factor = if denominator == 0.0 { 0.0 } else { (numerator / denominator).sqrt() };
    let sign = if large == sweep { -1.0 } else { 1.0 };
    let cx1 = sign * factor * rx * y1 / ry;
    let cy1 = sign * factor * -ry * x1 / rx;

    let cx = cos * cx1 - sin * cy1 + (from[0] + to[0]) / 2.0;
    let cy = sin * cx1 + cos * cy1 + (from[1] + to[1]) / 2.0;

    let start = ((y1 - cy1) / ry).atan2((x1 - cx1) / rx);
    let end = ((-y1 - cy1) / ry).atan2((-x1 - cx1) / rx);
    let mut delta = end - start;
    if !sweep && delta > 0.0 {
        delta -= std::f32::consts::TAU;
    } else if sweep && delta < 0.0 {
        delta += std::f32::consts::TAU;
    }

    let steps = ((delta.abs() / RADIANS_PER_SEGMENT).ceil() as usize).clamp(2, 64);
    for i in 1..=steps {
        let t = start + delta * i as f32 / steps as f32;
        let (x, y) = (rx * t.cos(), ry * t.sin());
        into.push([cx + cos * x - sin * y, cy + sin * x + cos * y]);
    }
}

/// A reader for path data: numbers, flags and command letters, with the
/// separators SVG allows — whitespace, commas, or nothing at all.
struct Lexer<'a> {
    source: &'a [u8],
    at: usize,
}

impl<'a> Lexer<'a> {
    fn new(source: &'a str) -> Self {
        Self { source: source.as_bytes(), at: 0 }
    }

    fn skip_separators(&mut self) {
        while self.at < self.source.len() {
            match self.source[self.at] {
                b' ' | b'\t' | b'\n' | b'\r' | b',' => self.at += 1,
                _ => break,
            }
        }
    }

    fn at_end(&mut self) -> bool {
        self.skip_separators();
        self.at >= self.source.len()
    }

    /// The next command letter, if the next thing is one.
    fn command(&mut self) -> Option<char> {
        self.skip_separators();
        let c = *self.source.get(self.at)? as char;
        // `e` is an exponent, not a command, and no SVG command uses it.
        if c.is_ascii_alphabetic() && !matches!(c, 'e' | 'E') {
            self.at += 1;
            return Some(c);
        }
        None
    }

    /// One arc flag: exactly one character, `0` or `1`.
    fn flag(&mut self) -> Option<bool> {
        self.skip_separators();
        match *self.source.get(self.at)? {
            b'0' => {
                self.at += 1;
                Some(false)
            }
            b'1' => {
                self.at += 1;
                Some(true)
            }
            _ => None,
        }
    }

    fn number(&mut self) -> Option<f32> {
        self.skip_separators();
        let start = self.at;
        if matches!(self.source.get(self.at), Some(b'+' | b'-')) {
            self.at += 1;
        }
        while matches!(self.source.get(self.at), Some(b'0'..=b'9')) {
            self.at += 1;
        }
        if self.source.get(self.at) == Some(&b'.') {
            self.at += 1;
            while matches!(self.source.get(self.at), Some(b'0'..=b'9')) {
                self.at += 1;
            }
        }
        if matches!(self.source.get(self.at), Some(b'e' | b'E')) {
            let mark = self.at;
            self.at += 1;
            if matches!(self.source.get(self.at), Some(b'+' | b'-')) {
                self.at += 1;
            }
            if matches!(self.source.get(self.at), Some(b'0'..=b'9')) {
                while matches!(self.source.get(self.at), Some(b'0'..=b'9')) {
                    self.at += 1;
                }
            } else {
                self.at = mark;
            }
        }
        if self.at == start {
            return None;
        }
        std::str::from_utf8(&self.source[start..self.at]).ok()?.parse().ok()
    }

    fn point(&mut self, base: [f32; 2]) -> Option<[f32; 2]> {
        let x = self.number()?;
        let y = self.number()?;
        Some([base[0] + x, base[1] + y])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (a[0] - b[0]).abs() < 1e-3 && (a[1] - b[1]).abs() < 1e-3
    }

    #[test]
    fn a_move_and_a_line() {
        let paths = path_data("M 2 3 L 8 9");
        assert_eq!(paths, vec![vec![[2.0, 3.0], [8.0, 9.0]]]);
    }

    #[test]
    fn a_move_repeats_as_a_line() {
        // `M 1 2 3 4` is a move and then a line, not two moves — which is how
        // `chevron-down` is written.
        assert_eq!(path_data("M 1 2 3 4"), vec![vec![[1.0, 2.0], [3.0, 4.0]]]);
        assert_eq!(path_data("m 1 2 3 4"), vec![vec![[1.0, 2.0], [4.0, 6.0]]]);
    }

    #[test]
    fn shorthand_axes_track_the_current_point() {
        assert_eq!(
            path_data("M 2 2 h 4 v 4 H 0 V 0"),
            vec![vec![[2.0, 2.0], [6.0, 2.0], [6.0, 6.0], [0.0, 6.0], [0.0, 0.0]]]
        );
    }

    #[test]
    fn a_flag_is_one_character_even_when_a_number_is_glued_to_it() {
        // `a5 5 0 0 1-6 0` from `scale.svg`. Read as numbers, the `1-6`
        // becomes 1 and −6, the sweep flag eats the x coordinate, and the arc
        // lands somewhere else entirely.
        let paths = path_data("M 19 8 a5 5 0 0 1-6 0");
        let line = &paths[0];
        assert!(close(line[0], [19.0, 8.0]), "{:?}", line[0]);
        assert!(close(*line.last().unwrap(), [13.0, 8.0]), "{:?}", line.last());
    }

    #[test]
    fn an_arc_stays_on_its_ellipse() {
        // Half of a unit circle, centre (0,0), from (1,0) round to (−1,0).
        let mut points = vec![[1.0f32, 0.0]];
        arc(&mut points, [1.0, 0.0], [-1.0, 0.0], 1.0, 1.0, 0.0, false, true);
        assert!(points.len() > 4);
        for p in &points {
            let r = (p[0] * p[0] + p[1] * p[1]).sqrt();
            assert!((r - 1.0).abs() < 1e-3, "{p:?} is {r} from the centre");
        }
        assert!(close(*points.last().unwrap(), [-1.0, 0.0]));
    }

    #[test]
    fn the_sweep_flag_picks_the_side() {
        let mut clockwise = vec![[1.0f32, 0.0]];
        arc(&mut clockwise, [1.0, 0.0], [-1.0, 0.0], 1.0, 1.0, 0.0, false, true);
        let mut widdershins = vec![[1.0f32, 0.0]];
        arc(&mut widdershins, [1.0, 0.0], [-1.0, 0.0], 1.0, 1.0, 0.0, false, false);
        // Same ends, opposite halves.
        assert!(clockwise[2][1] * widdershins[2][1] < 0.0);
    }

    #[test]
    fn a_radius_too_small_is_grown_rather_than_refused() {
        // The spec says to scale the radii up until the arc reaches both
        // ends. Refusing would leave a gap in the drawing.
        let mut points = vec![[0.0f32, 0.0]];
        arc(&mut points, [0.0, 0.0], [10.0, 0.0], 1.0, 1.0, 0.0, false, true);
        assert!(close(*points.last().unwrap(), [10.0, 0.0]));
    }

    #[test]
    fn a_close_returns_to_the_start_and_keeps_drawing() {
        // `scale.svg` does exactly this: `…z V7`. Losing the pen position at
        // `z` would send the next segment to the origin.
        let paths = path_data("M 2 2 L 6 2 L 6 6 z V 0");
        assert_eq!(paths.len(), 2);
        assert_eq!(paths[0].last(), Some(&[2.0, 2.0]), "the subpath closed");
        assert_eq!(paths[1], vec![[2.0, 2.0], [2.0, 0.0]], "and V ran from there");
    }

    #[test]
    fn an_attribute_is_not_matched_inside_a_longer_name() {
        assert_eq!(attribute(r#"<svg stroke-width="2" width="24">"#, "width").as_deref(), Some("24"));
        assert_eq!(
            attribute(r#"<svg stroke-width="2" width="24">"#, "stroke-width").as_deref(),
            Some("2")
        );
    }

    #[test]
    fn a_rounded_rect_has_corners_inside_its_box() {
        let points = rounded_rect(14.0, 2.0, 8.0, 8.0, 1.0);
        for p in &points {
            assert!((14.0..=22.0).contains(&p[0]) && (2.0..=10.0).contains(&p[1]), "{p:?}");
        }
        assert_eq!(points.first(), points.last(), "and it closes");
    }

    #[test]
    fn a_file_with_nothing_drawable_parses_to_nothing() {
        // Better than parsing to something wrong: `icon.rs` asserts every
        // icon draws, so an unhandled element fails a test rather than
        // quietly leaving a hole in a picture.
        assert!(parse(r#"<svg viewBox="0 0 24 24"><text>hello</text></svg>"#).is_none());
        assert!(parse(r#"<svg><path d="M0 0 L1 1"/></svg>"#).is_none(), "no viewBox");
    }
}
