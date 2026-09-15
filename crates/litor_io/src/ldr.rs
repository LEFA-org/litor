//! LDraw model files, flattened.
//!
//! An `.ldr` holds one model; an `.mpd` holds several in one file, each
//! introduced by `0 FILE`, referring to each other by name. Studio writes the
//! second kind even when it saves a single model.

use std::collections::HashMap;

use glam::{Mat4, Vec3};

/// One part, placed.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedPart {
    /// The LDraw part number, without `.dat`.
    pub designation: String,
    /// LDraw colour code, already resolved through any inherited `16`.
    pub color: u16,
    /// Column-major: the x, y and z axes, then the translation, in LDraw
    /// space. The caller flips and re-origins it; see the crate note.
    pub transform: [[f32; 3]; 4],
    /// Which step of the build it appears in, counting from zero.
    pub step: usize,
    /// Which entry of [`Imported::submodels`] it belongs to; 0 is the model.
    pub submodel: usize,
}

/// What came out of a model file.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Imported {
    pub name: String,
    /// Which entry in the archive this came from, for `.io` files.
    pub source: String,
    pub parts: Vec<ImportedPart>,
    /// How many steps the file declared.
    pub steps: usize,
    /// Every assembly, the model itself first at index 0.
    ///
    /// One entry per *placement*, not per file: a wing used twice is two
    /// entries, because the builder who wants to select one of them does not
    /// mean both.
    pub submodels: Vec<ImportedSubmodel>,
    /// References that could not be followed or understood, with a reason.
    pub skipped: Vec<String>,
    /// Colour codes the file used that LDraw does not define — Studio numbers
    /// its own custom colours above anything LDraw uses. The parts keep their
    /// place and take the colour they were placed with.
    pub unknown_colors: Vec<u32>,
}

/// One assembly, as the file nests them.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedSubmodel {
    /// The `0 FILE` name it was written under.
    pub name: String,
    /// Index of the assembly that placed it; `None` for the model itself.
    pub parent: Option<usize>,
}

/// LDraw's colour 16 means "whatever colour the caller asked for".
const INHERIT: u16 = 16;
/// How deep a submodel chain may go before it is treated as a loop.
const MAX_DEPTH: usize = 32;

struct Section {
    lines: Vec<String>,
}

/// Parse a model file, flattening its submodels into one list of parts.
pub fn from_ldr(text: &str) -> Imported {
    let (order, sections, name) = split_sections(text);
    let mut out = Imported { name, ..Default::default() };
    let Some(root) = order.first() else { return out };

    let mut steps = 0;
    out.submodels.push(ImportedSubmodel { name: out.name.clone(), parent: None });
    walk(&sections, root, Mat4::IDENTITY, INHERIT, 0, &mut steps, &mut out, 0);
    out.steps = steps + 1;
    out
}

/// Split an MPD into its named sections, keeping their order.
///
/// A file with no `0 FILE` at all is one unnamed section, which is what a
/// plain `.ldr` is.
fn split_sections(text: &str) -> (Vec<String>, HashMap<String, Section>, String) {
    let mut order: Vec<String> = Vec::new();
    let mut sections: HashMap<String, Section> = HashMap::new();
    let mut current = String::new();
    let mut name = String::new();

    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}');
        let tokens: Vec<&str> = line.split_whitespace().collect();
        if tokens.first() == Some(&"0")
            && tokens.get(1).is_some_and(|t| t.eq_ignore_ascii_case("FILE"))
        {
            current = tokens[2..].join(" ").to_ascii_lowercase();
            if name.is_empty() {
                name = tokens[2..].join(" ");
            }
            order.push(current.clone());
            sections.insert(current.clone(), Section { lines: Vec::new() });
            continue;
        }
        let section = sections.entry(current.clone()).or_insert_with(|| {
            order.push(current.clone());
            Section { lines: Vec::new() }
        });
        section.lines.push(line.to_owned());
    }
    (order, sections, name)
}

#[allow(clippy::too_many_arguments)]
fn walk(
    sections: &HashMap<String, Section>,
    name: &str,
    transform: Mat4,
    color: u16,
    depth: usize,
    step: &mut usize,
    out: &mut Imported,
    submodel: usize,
) {
    if depth > MAX_DEPTH {
        out.skipped.push(format!("{name}: submodels nested more than {MAX_DEPTH} deep"));
        return;
    }
    let Some(section) = sections.get(name) else {
        out.skipped.push(format!("{name}: no such submodel"));
        return;
    };

    for line in &section.lines {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        match tokens.first().copied() {
            // Only the main file's steps count: a submodel's own steps would
            // otherwise renumber everything placed after it.
            Some("0") if depth == 0 && tokens.iter().any(|t| t.eq_ignore_ascii_case("STEP")) => {
                *step += 1;
            }
            Some("1") => {
                // A short line is malformed too, and saying so beats dropping
                // it: a file that half-loads with no complaint is worse than
                // one that says which lines it could not read.
                let parsed = (tokens.len() >= 15).then(|| reference(&tokens)).flatten();
                let Some((child_color, child_transform, child_name)) = parsed else {
                    out.skipped.push(format!("malformed reference: {line}"));
                    continue;
                };
                // 16 means the colour the caller asked for; so does a colour
                // this build has no code for, since the alternative is to
                // throw the part away over its paint.
                let resolved = match u16::try_from(child_color) {
                    Ok(code) if code == INHERIT => color,
                    Ok(code) => code,
                    Err(_) => {
                        if !out.unknown_colors.contains(&child_color) {
                            out.unknown_colors.push(child_color);
                        }
                        color
                    }
                };
                let accumulated = transform * child_transform;

                let key = child_name.to_ascii_lowercase();
                if sections.contains_key(&key) {
                    // A placement, not a file: the same wing placed twice
                    // becomes two assemblies.
                    let child = out.submodels.len();
                    out.submodels.push(ImportedSubmodel {
                        name: child_name.trim_end_matches(".ldr").to_owned(),
                        parent: Some(submodel),
                    });
                    walk(sections, &key, accumulated, resolved, depth + 1, step, out, child);
                } else {
                    out.parts.push(ImportedPart {
                        designation: designation(&child_name),
                        color: resolved,
                        transform: columns(accumulated),
                        step: *step,
                        submodel,
                    });
                }
            }
            _ => {}
        }
    }
}

/// `1 <colour> x y z a b c d e f g h i <file>`
///
/// The colour comes back as written, which is not always a colour LDraw has:
/// Studio numbers custom colours in the millions, and one of those in a file
/// is not a reason to drop the part.
fn reference(tokens: &[&str]) -> Option<(u32, Mat4, String)> {
    let color = tokens[1].parse::<u32>().ok()?;
    let mut n = [0.0f32; 12];
    for (slot, token) in n.iter_mut().zip(&tokens[2..14]) {
        *slot = token.parse().ok()?;
    }
    let name = tokens[14..].join(" ").replace('\\', "/");
    // LDraw writes the translation first, then the matrix in row order.
    let m = Mat4::from_cols_array(&[
        n[3], n[6], n[9], 0.0, //
        n[4], n[7], n[10], 0.0, //
        n[5], n[8], n[11], 0.0, //
        n[0], n[1], n[2], 1.0,
    ]);
    Some((color, m, name))
}

fn designation(name: &str) -> String {
    let file = name.rsplit('/').next().unwrap_or(name);
    file.trim_end_matches(|_| false)
        .strip_suffix(".dat")
        .or_else(|| file.strip_suffix(".DAT"))
        .unwrap_or(file)
        .to_owned()
}

fn columns(m: Mat4) -> [[f32; 3]; 4] {
    [
        m.x_axis.truncate().to_array(),
        m.y_axis.truncate().to_array(),
        m.z_axis.truncate().to_array(),
        m.w_axis.truncate().to_array(),
    ]
}

/// Turn an imported transform into Litor's space.
///
/// `origin_offset` is what the part pipeline subtracted to re-origin the
/// geometry; see `litor_parts::Catalog::origin_offset`.
pub fn to_litor(transform: [[f32; 3]; 4], origin_offset: [f32; 3]) -> litor_model::Transform {
    // The flip is its own inverse, so the rotation becomes F R F and the
    // translation F t. The offset then moves with the rotated part.
    let flip = |v: Vec3| Vec3::new(v.x, -v.y, v.z);
    // `F R F` changes the sign of the Y row *and* the Y column, so the entry
    // where they cross changes back. Column by column that is: flip the
    // column (the row part), then negate the middle column as a whole (the
    // column part). Flipping twice — which is what this used to do — is the
    // identity, and left every rotation exactly as LDraw wrote it. Rotations
    // about Y survive that unharmed, which is why a model can look almost
    // right and still have every tilted part mirrored.
    let x = flip(Vec3::from(transform[0]));
    let y = -flip(Vec3::from(transform[1]));
    let z = flip(Vec3::from(transform[2]));
    let rotated = |v: Vec3| x * v.x + y * v.y + z * v.z;
    let offset = Vec3::from(origin_offset);
    let translation = flip(Vec3::from(transform[3])) + rotated(offset);

    litor_model::Transform {
        cols: [x.to_array(), y.to_array(), z.to_array(), translation.to_array()],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIMPLE: &str = "\
0 Example
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 15 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat";

    const MPD: &str = "\
0 FILE main.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 STEP
1 4 100 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 FILE wing.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 3023.dat
1 2 20 0 0 1 0 0 0 1 0 0 0 1 3024.dat";

    #[test]
    fn a_plain_file_gives_its_parts_and_steps() {
        let m = from_ldr(SIMPLE);
        assert_eq!(m.parts.len(), 2);
        assert_eq!(m.parts[0].designation, "3001");
        assert_eq!(m.parts[0].color, 4);
        assert_eq!(m.parts[0].step, 0);
        assert_eq!(m.parts[1].step, 1, "the STEP line starts another");
        assert_eq!(m.steps, 2);
    }

    #[test]
    fn a_submodel_becomes_a_group_rather_than_disappearing() {
        let m = from_ldr(MPD);
        assert_eq!(m.parts.len(), 3, "two from the wing, one from the main file");
        assert!(m.skipped.is_empty());

        // Index 0 is the model itself; the wing hangs under it.
        assert_eq!(m.submodels.len(), 2);
        assert_eq!(m.submodels[0].parent, None);
        assert_eq!(m.submodels[1].name, "wing");
        assert_eq!(m.submodels[1].parent, Some(0));

        // And the parts say which they came from: the brick in the main file
        // belongs to the model, the wing's two to the wing.
        let in_wing = m.parts.iter().filter(|p| p.submodel == 1).count();
        assert_eq!(in_wing, 2, "{:?}", m.parts);
        assert_eq!(m.parts.iter().filter(|p| p.submodel == 0).count(), 1);
    }

    #[test]
    fn the_same_submodel_placed_twice_is_two_groups() {
        // A wing used on both sides is two wings. Keying groups by file would
        // make selecting the left one select the right one too.
        let text = "\
0 FILE main.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 wing.ldr
1 16 100 0 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 FILE wing.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3023.dat";
        let m = from_ldr(text);
        assert_eq!(m.submodels.len(), 3, "the model and two wings");
        assert_eq!(m.parts.len(), 2);
        assert_ne!(m.parts[0].submodel, m.parts[1].submodel);
    }

    #[test]
    fn an_inherited_colour_comes_from_the_reference() {
        // The wing is placed as colour 16 by a caller that is itself 16, so
        // its own 16 stays 16 and its explicit 2 stays 2.
        let m = from_ldr(MPD);
        assert_eq!(m.parts[0].color, 16, "nothing said otherwise");
        assert_eq!(m.parts[1].color, 2, "the part said so");
    }

    #[test]
    fn a_submodels_parts_join_the_step_it_was_placed_in() {
        let m = from_ldr(MPD);
        assert_eq!(m.parts[0].step, 0);
        assert_eq!(m.parts[1].step, 0);
        assert_eq!(m.parts[2].step, 1, "the brick after the STEP line");
    }

    #[test]
    fn a_submodels_transform_carries_into_its_parts() {
        let nested = "\
0 FILE main.ldr
1 16 100 0 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 FILE wing.ldr
1 4 20 0 0 1 0 0 0 1 0 0 0 1 3024.dat";
        let m = from_ldr(nested);
        assert_eq!(m.parts.len(), 1);
        assert_eq!(m.parts[0].transform[3], [120.0, 0.0, 0.0], "100 from the parent, 20 of its own");
    }

    #[test]
    fn a_reference_to_nothing_in_the_file_is_a_part_reference() {
        // That is LDraw's own rule: a name the file does not define is a part
        // to look up in the library. Whether the catalog has it is the
        // caller's question, and the importer reports what it could not find.
        let m = from_ldr("0 FILE main.ldr\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 ghost.ldr");
        assert_eq!(m.parts.len(), 1);
        assert_eq!(m.parts[0].designation, "ghost.ldr");
        assert!(m.skipped.is_empty(), "nothing was skipped — it was read as a part");
    }

    #[test]
    fn a_malformed_reference_is_skipped_with_its_line() {
        let m = from_ldr("1 4 0 0 0 1 0 0 0 1 0 0 nonsense 3001.dat");
        assert!(m.parts.is_empty());
        assert_eq!(m.skipped.len(), 1);
        assert!(m.skipped[0].contains("malformed"));
    }

    #[test]
    fn a_loop_stops_rather_than_running_forever() {
        let loopy = "\
0 FILE a.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 b.ldr
0 FILE b.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 a.ldr";
        let m = from_ldr(loopy);
        assert!(!m.skipped.is_empty(), "it has to say it gave up");
        assert!(m.skipped[0].contains("nested"));
    }

    #[test]
    fn the_flip_turns_ldraws_down_into_litors_up() {
        // A part 24 LDU *below* the origin in LDraw is 24 above it here.
        let t = to_litor(
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, -24.0, 0.0]],
            [0.0, 0.0, 0.0],
        );
        assert_eq!(t.cols[3], [0.0, 24.0, 0.0]);
    }

    #[test]
    fn the_parts_own_origin_is_put_back() {
        // A 2 x 4's geometry is re-origined by (0, -24, 0) in Litor space —
        // its underside drops to zero — so an identity placement has to move
        // by that much to land where LDraw meant.
        let t = to_litor(
            [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]],
            [0.0, -24.0, 0.0],
        );
        assert_eq!(t.cols[3], [0.0, -24.0, 0.0]);
    }
}
