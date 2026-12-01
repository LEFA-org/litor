//! What a flexible part looks like in a model file, for [`crate::ldr`] to
//! read it as one and [`crate::write`] to write it back as it was.
//!
//! Three shapes turn up:
//!
//! * **An LSynth block.** `0 SYNTH BEGIN <TYPE> <colour>`, the control
//!   points (LSynth's own `LS01.dat` … `LS102.dat` for a hose, written as
//!   `1` lines when shown and behind a `0 ` when hidden; the pulleys
//!   themselves for a band), `0 SYNTH SHOW` or `HIDE`, then `0 SYNTH
//!   SYNTHESIZED BEGIN`, the segments LSynth generated, `0 SYNTH
//!   SYNTHESIZED END` and `0 SYNTH END`. LSynth writes the segments' numbers
//!   to four places (`%1.4f`), so only the lines as written give them back.
//! * **A plain run of segments**: consecutive references to parts LDraw
//!   numbers with a `~` because they are no part on their own — a flexible
//!   hose's link and centre sections, a ribbed hose's mid segment. The
//!   numbers are listed in [`SEGMENTS`]; a run of two or more of one kind
//!   is one flexible part.
//! * **An LDCad shape**: a submodel whose header holds `0 !LDCAD PATH_…` or
//!   `SPRING_…` lines and whose body is the plain parts LDCad generated for
//!   programs that read no path. Its parts are one flexible part; the path
//!   lines are not written back (see [`crate::ldr::Imported::flex_notes`]).

use glam::Mat4;
use litor_model::FlexKind;

/// The segment parts a plain run is made of: number (lower case, no
/// `.dat`), what a run of them is called, and its kind. Every one is a `~`
/// part in LDraw's library or one of LSynth's own (`ls…`, which the
/// official library does not have), and none is sold on its own.
pub const SEGMENTS: &[(&str, &str, FlexKind)] = &[
    ("754", "Flexible hose", FlexKind::Hose),
    ("755", "Flexible hose", FlexKind::Hose),
    ("756", "Flexible hose", FlexKind::Hose),
    ("757", "Flexible hose", FlexKind::Hose),
    ("30527k01", "Flexible hose", FlexKind::Hose),
    ("30527k02", "Flexible hose", FlexKind::Hose),
    ("79", "Ribbed hose", FlexKind::Hose),
    ("80", "Ribbed hose", FlexKind::Hose),
    ("71944k01", "Ribbed hose", FlexKind::Hose),
    ("71944k02", "Ribbed hose", FlexKind::Hose),
    ("u9053", "Flex-System hose", FlexKind::Hose),
    ("ls50", "Flex-System hose", FlexKind::Hose),
    ("ls51", "Flex-System hose", FlexKind::Hose),
    ("342", "Flex-System cable", FlexKind::Cable),
    ("ls20", "Pneumatic hose", FlexKind::Hose),
    ("ls21", "Pneumatic hose", FlexKind::Hose),
    ("ls40", "Flexible axle", FlexKind::Axle),
    ("ls41", "Flexible axle", FlexKind::Axle),
    ("ls10", "Electric cable", FlexKind::Cable),
    ("ls11", "Electric cable", FlexKind::Cable),
    ("ls70", "Electric cable", FlexKind::Cable),
    ("993", "Electric cable", FlexKind::Cable),
    ("ls30", "Fibre optic cable", FlexKind::Cable),
    ("ls60", "String", FlexKind::String),
    ("ls61", "String", FlexKind::String),
    ("680", "Tread", FlexKind::Tread),
    ("681", "Tread", FlexKind::Tread),
    ("682", "Tread", FlexKind::Tread),
    ("71372k01", "Tread", FlexKind::Tread),
    ("71372k02", "Tread", FlexKind::Tread),
    ("71372k03", "Tread", FlexKind::Tread),
];

/// A part number as the tables here hold it.
fn key(designation: &str) -> String {
    let name = designation.rsplit(['/', '\\']).next().unwrap_or(designation).to_ascii_lowercase();
    name.strip_suffix(".dat").unwrap_or(&name).to_owned()
}

/// What a run of this part is, when it is a segment.
pub fn segment(designation: &str) -> Option<(&'static str, FlexKind)> {
    let key = key(designation);
    SEGMENTS.iter().find(|(n, ..)| *n == key).map(|(_, name, kind)| (*name, *kind))
}

/// Whether a file a line names is this part: the same number, whatever
/// the case, the folder or the `.dat`.
pub(crate) fn same_part(file: &str, designation: &str) -> bool {
    key(&file.replace('\\', "/")) == key(designation)
}

/// LSynth's hose control points, `LS00` to `LS09` and `LS100` to `LS102`:
/// where the hose was told to go, not part of it.
pub fn is_lsynth_constraint(designation: &str) -> bool {
    let key = key(designation);
    let Some(n) = key.strip_prefix("ls") else { return false };
    matches!(n, "00" | "01" | "02" | "03" | "04" | "05" | "06" | "07" | "08" | "09" | "100" | "101" | "102")
}

/// What an LSynth type is, from its name.
pub fn synth_kind(name: &str) -> FlexKind {
    let n = name.to_ascii_uppercase();
    if n.contains("AXLE") {
        FlexKind::Axle
    } else if n.contains("CHAIN") {
        FlexKind::Chain
    } else if n.contains("TREAD") {
        FlexKind::Tread
    } else if n.contains("CABLE") {
        FlexKind::Cable
    } else if n.contains("STRING") {
        FlexKind::String
    } else if n.contains("BAND") || n.contains("BELT") {
        FlexKind::Band
    } else {
        FlexKind::Hose
    }
}

/// `0 SYNTH <word> …`: the word, upper case.
pub(crate) fn synth_word(tokens: &[&str]) -> Option<String> {
    (tokens.first() == Some(&"0") && tokens.get(1).is_some_and(|t| t.eq_ignore_ascii_case("SYNTH")))
        .then(|| tokens.get(2).map(|t| t.to_ascii_uppercase()))
        .flatten()
}

/// A hidden or ghosted part line — `0 1 …` or `0 GHOST 1 …` — split into
/// what goes before the `1` and the `1` line itself.
pub(crate) fn behind_meta(line: &str) -> Option<(&str, &str)> {
    let trimmed = line.trim();
    let rest = trimmed.strip_prefix('0')?.trim_start();
    let rest = match rest.get(..6) {
        Some(word) if word.eq_ignore_ascii_case("GHOST ") => rest[6..].trim_start(),
        _ => rest,
    };
    rest.starts_with("1 ").then(|| (&trimmed[..trimmed.len() - rest.len()], rest))
}

/// A line of a flexible part, carried along by `m`: a geometry line as
/// [`crate::ldr::moved_line`] moves one, a hidden or ghosted part line the
/// same behind its prefix, anything else as it is. Unchanged by the
/// identity, to the byte.
pub fn moved_text(line: &str, m: &Mat4, color: u16) -> String {
    if *m == Mat4::IDENTITY && color == 16 {
        return line.to_owned();
    }
    match behind_meta(line) {
        Some((prefix, part)) => format!("{prefix}{}", crate::ldr::moved_line(part, m, color)),
        None if line.trim().is_empty() || line.trim_start().starts_with('0') => line.to_owned(),
        None => crate::ldr::moved_line(line, m, color),
    }
}

/// A part line of a flexible part — shown (`1 …`) or behind a `0 ` or
/// `0 GHOST ` — put at `to`, an LDraw placement in the model's frame: its
/// twelve numbers written again, its colour, its file and what stands before
/// the `1` kept as they were. `None` for a line that is no part line.
///
/// For a shape edited: the segments where they now are, the control points
/// where the new shape says they go.
pub fn placed_text(line: &str, to: &[[f32; 3]; 4]) -> Option<String> {
    let (prefix, part) = match behind_meta(line) {
        Some((prefix, part)) => (prefix, part),
        None => ("", line.trim()),
    };
    let tokens: Vec<&str> = part.split_whitespace().collect();
    if tokens.len() < 15 || tokens[0] != "1" {
        return None;
    }
    let [x, y, z, t] = *to;
    let numbers = [t[0], t[1], t[2], x[0], y[0], z[0], x[1], y[1], z[1], x[2], y[2], z[2]];
    let mut out = format!("{prefix}1 {}", tokens[1]);
    for n in numbers {
        out.push(' ');
        out.push_str(&crate::write::number(n));
    }
    for token in &tokens[14..] {
        out.push(' ');
        out.push_str(token);
    }
    Some(out)
}

/// Whether a line of an LSynth block is one of its control points: a part
/// line, shown or hidden, before `0 SYNTH SYNTHESIZED BEGIN`. The reader
/// takes them so (see `crate::ldr`); `before_synthesized` says which side
/// of that line this one is on.
pub fn is_control_line(line: &str, before_synthesized: bool) -> bool {
    if !before_synthesized {
        return false;
    }
    let trimmed = line.trim_start();
    behind_meta(line).is_some() || (trimmed.starts_with("1 ") && trimmed.split_whitespace().count() >= 15)
}

/// Whether a line is `0 SYNTH SYNTHESIZED BEGIN`: the generated segments
/// come after it.
pub fn opens_synthesized(line: &str) -> bool {
    let tokens: Vec<&str> = line.split_whitespace().collect();
    synth_word(&tokens).as_deref() == Some("SYNTHESIZED") && tokens.get(3).is_some_and(|t| t.eq_ignore_ascii_case("BEGIN"))
}

/// `[partName=73590b.dat]` and the like: the value of a `[key=value]` in an
/// LDCad meta line.
pub(crate) fn ldcad_value<'a>(line: &'a str, name: &str) -> Option<&'a str> {
    let lower = line.to_ascii_lowercase();
    let at = lower.find(&format!("[{}=", name.to_ascii_lowercase()))?;
    let from = at + name.len() + 2;
    let to = line[from..].find(']')? + from;
    Some(line[from..to].trim())
}

/// Whether an LDCad header line makes its file a shape LDCad generates.
pub(crate) fn is_ldcad_shape(line: &str) -> bool {
    let tokens: Vec<String> = line.split_whitespace().take(3).map(str::to_ascii_uppercase).collect();
    tokens.len() == 3
        && tokens[0] == "0"
        && tokens[1] == "!LDCAD"
        && ["PATH_POINT", "PATH_SKIN", "PATH_CAP", "PATH_ANCHOR", "SPRING_POINT", "SPRING_SECTION"].contains(&tokens[2].as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn segments_are_known_by_number_however_written() {
        assert_eq!(segment("79.DAT").map(|s| s.0), Some("Ribbed hose"));
        assert_eq!(segment("parts\\756.dat").map(|s| s.0), Some("Flexible hose"));
        assert_eq!(segment("3001"), None);
        assert!(is_lsynth_constraint("LS02.dat"));
        assert!(is_lsynth_constraint("ls101"));
        assert!(!is_lsynth_constraint("LS21.dat"), "a segment, not a control point");
    }

    #[test]
    fn a_hidden_control_point_moves_behind_its_zero() {
        let line = "0 1 16 0 0 0 1 0 0 0 1 0 0 0 1 LS02.dat";
        assert_eq!(behind_meta(line), Some(("0 ", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 LS02.dat")));
        assert_eq!(moved_text(line, &Mat4::IDENTITY, 16), line, "untouched to the byte");
        let m = Mat4::from_translation(glam::Vec3::new(10.0, 0.0, 0.0));
        assert_eq!(moved_text(line, &m, 16), "0 1 16 10 0 0 1 0 0 0 1 0 0 0 1 LS02.dat");
        assert_eq!(moved_text("0 GHOST 1 4 0 0 0 1 0 0 0 1 0 0 0 1 LS02.dat", &m, 16), "0 GHOST 1 4 10 0 0 1 0 0 0 1 0 0 0 1 LS02.dat");
        assert_eq!(moved_text("0 SYNTH SHOW", &m, 16), "0 SYNTH SHOW");
    }

    #[test]
    fn a_line_is_put_somewhere_else_keeping_its_colour_file_and_prefix() {
        let to = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [10.0, -8.5, 0.25]];
        assert_eq!(
            placed_text("0 1 16 40.0000 -60.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 0.0000 0.0000 0.0000 1.0000 LS02.dat", &to).as_deref(),
            Some("0 1 16 10 -8.5 0.25 0 0 1 0 1 0 -1 0 0 LS02.dat")
        );
        assert_eq!(
            placed_text("1 4 0 0 0 1 0 0 0 1 0 0 0 1 parts\\80.dat", &to).as_deref(),
            Some("1 4 10 -8.5 0.25 0 0 1 0 1 0 -1 0 0 parts\\80.dat")
        );
        assert_eq!(placed_text("0 SYNTH SHOW", &to), None);
        assert!(is_control_line("0 1 16 0 0 0 1 0 0 0 1 0 0 0 1 LS02.dat", true));
        assert!(is_control_line("1 16 0 0 0 1 0 0 0 1 0 0 0 1 LS01.dat", true));
        assert!(!is_control_line("1 16 0 0 0 1 0 0 0 1 0 0 0 1 LS01.dat", false));
        assert!(!is_control_line("0 SYNTH SHOW", true));
        assert!(opens_synthesized("0 SYNTH SYNTHESIZED BEGIN") && !opens_synthesized("0 SYNTH SYNTHESIZED END"));
    }

    #[test]
    fn ldcad_values_are_read_out_of_their_brackets() {
        let line = "0 !LDCAD PATH_LENGTH [lenTarget=170] [partName=73590b.dat] [partDescr=Hose Flexible  8.5L with Tabs]";
        assert_eq!(ldcad_value(line, "partName"), Some("73590b.dat"));
        assert!(is_ldcad_shape("0 !LDCAD PATH_POINT [type=bezier]"));
        assert!(!is_ldcad_shape("0 !LDCAD GENERATED [generator=LDCad 1.6]"));
    }
}
