//! Line-level LDraw parser.
//!
//! One `.dat`/`.ldr` line becomes one [`Command`]. Nothing here resolves
//! subfiles, applies transforms or decides winding — that is [`crate::resolve`].
//! Keeping the two apart means the fiddly BFC rules can be tested against
//! hand-written command lists instead of against files on disk.

use glam::{Mat4, Vec3, Vec4};

/// Colour code 16: inherit the colour of the referencing line.
pub const COLOR_INHERIT: u16 = 16;
/// Colour code 24: the complement ("edge") colour. Only meaningful on the
/// line primitives, which we discard.
pub const COLOR_EDGE: u16 = 24;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Winding {
    Ccw,
    Cw,
}

impl Winding {
    pub fn flipped(self) -> Self {
        match self {
            Self::Ccw => Self::Cw,
            Self::Cw => Self::Ccw,
        }
    }
}

/// The BFC meta commands that affect geometry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bfc {
    /// `0 BFC CERTIFY [CCW|CW]` — declares the file's base winding.
    Certify(Winding),
    /// `0 BFC NOCERTIFY` — the file is not back-face-culling safe.
    NoCertify,
    /// `0 BFC CCW` / `0 BFC CW` — changes winding from here on.
    Winding(Winding),
    /// `0 BFC INVERTNEXT` — flip the winding inside the next subfile.
    InvertNext,
    /// `0 BFC CLIP` / `NOCLIP` — enable/disable culling from here on.
    Clip(bool),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Command {
    /// Line type 0 that carries no geometric meaning.
    Comment,
    Meta(Bfc),
    /// Line type 1.
    SubFile { color: u16, transform: Mat4, name: String },
    /// Line type 3.
    Triangle { color: u16, v: [Vec3; 3] },
    /// Line type 4.
    Quad { color: u16, v: [Vec3; 4] },
    /// Line type 2 — a hard edge. Not part of the surface, but what gives a
    /// rendered brick its outline and makes adjacent parts distinguishable.
    Line { color: u16, v: [Vec3; 2] },
    /// Line type 5 — a *conditional* edge, drawn only on a silhouette. Needs
    /// its two control points and a per-frame test, so it is dropped for now.
    OptionalLine,
    /// `0 !TEXMAP …`: an image laid over the geometry that follows.
    TexMap(TexMapLine),
    /// `0 !: <line>`: geometry only a program that draws textures reads —
    /// the textured stand-in for what follows `0 !TEXMAP FALLBACK`.
    TextureOnly(Box<Command>),
}

/// The four `!TEXMAP` statements. A projection that cannot be read is
/// `None`: the block is there, and is drawn as a program without textures
/// draws it.
#[derive(Debug, Clone, PartialEq)]
pub enum TexMapLine {
    Start(Option<crate::texmap::TexMap>),
    Next(Option<crate::texmap::TexMap>),
    Fallback,
    End,
}

/// A parsed file: its description line plus its commands.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ParsedFile {
    /// The first line, by convention the human-readable description
    /// (`0 Brick  2 x  4`). Connector classification keys off this.
    pub description: Option<String>,
    pub commands: Vec<Command>,
}

/// Parse a whole file. Unparseable lines are skipped rather than fatal: the
/// official library has a few malformed lines and refusing to open a part over
/// one of them would be worse than ignoring it.
pub fn parse(source: &str) -> Vec<Command> {
    parse_file(source).commands
}

pub fn parse_file(source: &str) -> ParsedFile {
    ParsedFile {
        description: description_in(source),
        commands: source.lines().filter_map(parse_line).collect(),
    }
}

/// The description of a file: its first real line.
///
/// A leading `0 FILE <name>` is stepped over. That header names the section of
/// an MPD, and some libraries write it at the top of a single part too — where
/// taking it as the description would name every such part "FILE" and file it
/// under a category of that name. Studio's uncertified library has hundreds.
///
/// Only one such header is skipped, and only at the top: two in a row is a
/// file this has no business guessing about.
pub fn description_in(source: &str) -> Option<String> {
    let mut lines = source.lines().filter(|l| !l.trim().is_empty());
    let first = lines.next()?;
    let is_file_header = first
        .trim()
        .strip_prefix("0 ")
        .is_some_and(|rest| rest.split_whitespace().next().is_some_and(|w| w.eq_ignore_ascii_case("FILE")));
    if is_file_header {
        return lines.next().and_then(description_of);
    }
    description_of(first)
}

/// The description is a plain comment — never a `!META` or `BFC` statement.
fn description_of(first_line: &str) -> Option<String> {
    let rest = first_line.trim().strip_prefix("0 ")?.trim();
    if rest.is_empty() || rest.starts_with('!') || rest.split_whitespace().next() == Some("BFC") {
        return None;
    }
    Some(rest.split_whitespace().collect::<Vec<_>>().join(" "))
}

fn parse_line(line: &str) -> Option<Command> {
    let line = line.trim();
    if line.is_empty() {
        return None;
    }
    let mut tokens = line.split_whitespace();
    match tokens.next()? {
        "0" => Some(parse_meta(tokens.collect::<Vec<_>>().as_slice())),
        "1" => parse_subfile(line),
        "2" => parse_polygon(line, 2).map(|(color, v)| Command::Line { color, v: [v[0], v[1]] }),
        "5" => Some(Command::OptionalLine),
        "3" => parse_polygon(line, 3).map(|(color, v)| Command::Triangle {
            color,
            v: [v[0], v[1], v[2]],
        }),
        "4" => parse_polygon(line, 4).map(|(color, v)| Command::Quad {
            color,
            v: [v[0], v[1], v[2], v[3]],
        }),
        _ => None,
    }
}

fn parse_meta(tokens: &[&str]) -> Command {
    match tokens.first().copied() {
        Some("!:") => {
            return match parse_line(&tokens[1..].join(" ")) {
                Some(line @ (Command::SubFile { .. } | Command::Triangle { .. } | Command::Quad { .. } | Command::Line { .. } | Command::OptionalLine)) => {
                    Command::TextureOnly(Box::new(line))
                }
                _ => Command::Comment,
            };
        }
        Some(word) if word.eq_ignore_ascii_case("!TEXMAP") => {
            let rest = &tokens[1..];
            let statement = match rest.first().map(|w| w.to_ascii_uppercase()).as_deref() {
                Some("START") => TexMapLine::Start(crate::texmap::TexMap::parse(&rest[1..])),
                Some("NEXT") => TexMapLine::Next(crate::texmap::TexMap::parse(&rest[1..])),
                Some("FALLBACK") => TexMapLine::Fallback,
                Some("END") => TexMapLine::End,
                _ => return Command::Comment,
            };
            return Command::TexMap(statement);
        }
        _ => {}
    }
    // Only BFC statements change how geometry is interpreted.
    if !tokens.first().is_some_and(|t| t.eq_ignore_ascii_case("BFC")) {
        return Command::Comment;
    }
    let rest: Vec<String> = tokens[1..].iter().map(|t| t.to_uppercase()).collect();
    let mut words = rest.iter().map(String::as_str);

    match words.next() {
        Some("CERTIFY") => Some(Command::Meta(Bfc::Certify(match words.next() {
            // `0 BFC CERTIFY` with no direction means CCW.
            Some("CW") => Winding::Cw,
            _ => Winding::Ccw,
        }))),
        Some("NOCERTIFY") => Some(Command::Meta(Bfc::NoCertify)),
        Some("INVERTNEXT") => Some(Command::Meta(Bfc::InvertNext)),
        Some("CW") => Some(Command::Meta(Bfc::Winding(Winding::Cw))),
        Some("CCW") => Some(Command::Meta(Bfc::Winding(Winding::Ccw))),
        Some("CLIP") => Some(Command::Meta(Bfc::Clip(true))),
        Some("NOCLIP") => Some(Command::Meta(Bfc::Clip(false))),
        _ => None,
    }
    .unwrap_or(Command::Comment)
}

/// `1 <colour> x y z a b c d e f g h i <file>`
///
/// The file name may contain spaces, so it is everything after the 14th token.
fn parse_subfile(line: &str) -> Option<Command> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 15 {
        return None;
    }
    let color: u16 = tokens[1].parse().ok()?;
    let n: Vec<f32> = tokens[2..14]
        .iter()
        .map(|t| t.parse::<f32>())
        .collect::<Result<_, _>>()
        .ok()?;

    // LDraw writes the matrix in row-major order with the translation first:
    //   | a b c x |
    //   | d e f y |
    //   | g h i z |
    let (x, y, z) = (n[0], n[1], n[2]);
    let (a, b, c) = (n[3], n[4], n[5]);
    let (d, e, f) = (n[6], n[7], n[8]);
    let (g, h, i) = (n[9], n[10], n[11]);
    let transform = Mat4::from_cols(
        Vec4::new(a, d, g, 0.0),
        Vec4::new(b, e, h, 0.0),
        Vec4::new(c, f, i, 0.0),
        Vec4::new(x, y, z, 1.0),
    );

    // Rejoin the remaining tokens: some names contain spaces.
    let name = tokens[14..].join(" ");
    Some(Command::SubFile { color, transform, name })
}

fn parse_polygon(line: &str, corners: usize) -> Option<(u16, Vec<Vec3>)> {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    if tokens.len() < 2 + corners * 3 {
        return None;
    }
    let color: u16 = tokens[1].parse().ok()?;
    let n: Vec<f32> = tokens[2..2 + corners * 3]
        .iter()
        .map(|t| t.parse::<f32>())
        .collect::<Result<_, _>>()
        .ok()?;
    Some((color, n.chunks_exact(3).map(|c| Vec3::new(c[0], c[1], c[2])).collect()))
}

/// Normalise a subfile reference to a forward-slash relative path.
///
/// LDraw files are authored on Windows and use backslashes (`s\3001s01.dat`).
pub fn normalize_name(name: &str) -> String {
    name.replace('\\', "/").trim().to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn subfile_matrix_matches_the_ldraw_row_major_layout() {
        // Translation (10, 20, 30), then a 2x uniform scale.
        let cmds = parse("1 16 10 20 30 2 0 0 0 2 0 0 0 2 stud.dat");
        let Command::SubFile { color, transform, name } = &cmds[0] else {
            panic!("expected a subfile, got {:?}", cmds[0]);
        };
        assert_eq!(*color, COLOR_INHERIT);
        assert_eq!(name, "stud.dat");
        assert_eq!(transform.transform_point3(Vec3::ZERO), Vec3::new(10.0, 20.0, 30.0));
        assert_eq!(transform.transform_vector3(Vec3::X), Vec3::new(2.0, 0.0, 0.0));
    }

    #[test]
    fn a_real_stud_reference_has_a_negative_determinant() {
        // Straight out of p/stud.dat — the Y axis is scaled by -4, which flips
        // handedness and therefore winding. This is the case BFC exists for.
        let cmds = parse("1 16 0 0 0 6 0 0 0 -4 0 0 0 6 4-4cyli.dat");
        let Command::SubFile { transform, .. } = &cmds[0] else { panic!() };
        assert!(transform.determinant() < 0.0, "det = {}", transform.determinant());
    }

    #[test]
    fn quads_and_triangles_keep_their_winding_order() {
        let cmds = parse("4 16 -40 0 -20 -40 24 -20 40 24 -20 40 0 -20");
        let Command::Quad { v, .. } = &cmds[0] else { panic!() };
        assert_eq!(v[0], Vec3::new(-40.0, 0.0, -20.0));
        assert_eq!(v[3], Vec3::new(40.0, 0.0, -20.0));
    }

    #[test]
    fn bfc_statements_are_recognised() {
        let cases = [
            ("0 BFC CERTIFY CCW", Bfc::Certify(Winding::Ccw)),
            ("0 BFC CERTIFY CW", Bfc::Certify(Winding::Cw)),
            ("0 BFC CERTIFY", Bfc::Certify(Winding::Ccw)),
            ("0 BFC INVERTNEXT", Bfc::InvertNext),
            ("0 BFC CW", Bfc::Winding(Winding::Cw)),
            ("0 BFC NOCLIP", Bfc::Clip(false)),
            ("0 BFC NOCERTIFY", Bfc::NoCertify),
        ];
        for (line, expected) in cases {
            assert_eq!(parse(line), vec![Command::Meta(expected)], "for {line}");
        }
    }

    #[test]
    fn ordinary_comments_are_not_mistaken_for_bfc() {
        assert_eq!(parse("0 Brick  2 x  4"), vec![Command::Comment]);
        assert_eq!(parse("0 Name: 3001.dat"), vec![Command::Comment]);
        assert_eq!(parse("0 !HISTORY 2002-05-07 {unknown} BFC Certification"), vec![Command::Comment]);
    }

    #[test]
    fn hard_edges_are_kept_and_conditional_ones_dropped() {
        assert_eq!(
            parse("2 24 0 0 0 1 0 0"),
            vec![Command::Line { color: COLOR_EDGE, v: [Vec3::ZERO, Vec3::X] }]
        );
        assert_eq!(parse("5 24 0 0 0 1 0 0 2 0 0 3 0 0"), vec![Command::OptionalLine]);
    }

    #[test]
    fn windows_paths_and_case_are_normalised() {
        assert_eq!(normalize_name("s\\3001s01.dat"), "s/3001s01.dat");
        assert_eq!(normalize_name("STUD.DAT"), "stud.dat");
    }

    #[test]
    fn malformed_lines_are_skipped_not_fatal() {
        let src = "1 16 0 0 0\n3 16 nonsense\n4 16 -40 0 -20 -40 24 -20 40 24 -20 40 0 -20";
        // Only the well-formed quad survives.
        assert_eq!(parse(src).len(), 1);
    }

    #[test]
    fn the_first_line_becomes_the_description() {
        let f = parse_file("0 Brick  2 x  4\n0 Name: 3001.dat\n0 BFC CERTIFY CCW\n");
        // Runs of spaces collapse: the library pads names for alignment.
        assert_eq!(f.description.as_deref(), Some("Brick 2 x 4"));
    }

    #[test]
    fn meta_and_bfc_first_lines_are_not_descriptions() {
        assert_eq!(parse_file("0 !LDRAW_ORG Primitive").description, None);
        // A `0 FILE` header names a section, not the part. Taking it as the
        // description named hundreds of Studio's parts "FILE" and filed them
        // under a category of that name.
        assert_eq!(
            parse_file("0 FILE 10055.dat\n0 Minifigure, Hair Long\n0 Name: 10055.dat")
                .description
                .as_deref(),
            Some("Minifigure, Hair Long")
        );
        // Only the one, and only at the top.
        assert_eq!(parse_file("0 FILE a.dat\n0 FILE b.dat").description.as_deref(), Some("FILE b.dat"));
        assert_eq!(parse_file("0 BFC CERTIFY CCW").description, None);
        assert_eq!(parse_file("1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat").description, None);
    }

    #[test]
    fn texture_statements_and_texture_only_lines_are_recognised() {
        let cmds = parse(
            "0 !TEXMAP START PLANAR 0 0 0 1 0 0 0 0 1 a.png\n0 !: 3 16 0 0 0 1 0 0 0 0 1\n0 !TEXMAP FALLBACK\n0 !TEXMAP END\n0 !TEXMAP NEXT BOX 1 2 3\n0 !: 0 // a comment",
        );
        assert!(matches!(&cmds[0], Command::TexMap(TexMapLine::Start(Some(m))) if m.image == "a.png"));
        assert!(matches!(&cmds[1], Command::TextureOnly(line) if matches!(**line, Command::Triangle { .. })));
        assert_eq!(cmds[2], Command::TexMap(TexMapLine::Fallback));
        assert_eq!(cmds[3], Command::TexMap(TexMapLine::End));
        assert_eq!(cmds[4], Command::TexMap(TexMapLine::Next(None)), "a block whose projection cannot be read");
        assert_eq!(cmds[5], Command::Comment);
    }

    #[test]
    fn blank_lines_and_bare_zero_are_ignored_cleanly() {
        assert_eq!(parse("\n\n0\n  \n"), vec![Command::Comment]);
    }
}
