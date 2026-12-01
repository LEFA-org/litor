//! Writing LDraw model files — the other half of [`crate::ldr`].
//!
//! The input is the reader's own output shape, [`Imported`]: parts placed in
//! LDraw space, each with its step and its assembly. That is deliberate. A
//! file written from an `Imported` and read back gives the same `Imported`,
//! and that one sentence is the whole specification of this module — the
//! round-trip tests below hold it to it.
//!
//! What a model carries beyond its parts goes out with it: each
//! `!TEXMAP` around the parts it covers (see [`texture_block`]), each
//! flexible part as the lines it was read from (see [`flex_block`]), and the
//! part files and images the model brought as `0 FILE` and `0 !DATA`
//! sections after it — the LDraw way of making one file that opens
//! anywhere, and the way the reader takes them in again.
//!
//! Two shapes come out:
//!
//! * **Flat.** One model, every part in it, the assemblies forgotten. What
//!   any LDraw tool opens.
//! * **MPD.** One `0 FILE` per assembly, each placed by its parent with an
//!   identity reference, so a part's line carries its world placement and
//!   nothing has to be multiplied back out. Each assembly keeps its own
//!   steps and is placed in the step its latest part is in, which is how the
//!   reader takes a submodel's steps apart again (see
//!   [`crate::ldr::from_ldr`]). That gives back the same steps whenever each
//!   assembly is built in a run of steps of its own ending where it is
//!   placed. One built in between its parent's steps comes back with the same
//!   steps in another order: every part still in a step, every step there.

use std::collections::{BTreeMap, HashSet};

use glam::Vec3;

use crate::ldr::{FlexLine, Imported, ImportedFlexible, ImportedPart, ImportedTexture};

/// How assemblies are written.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Assemblies {
    /// Every part into one model.
    Flatten,
    /// One `0 FILE` section per assembly.
    Keep,
}

/// What to write, besides the parts.
#[derive(Debug, Clone, PartialEq)]
pub struct WriteOptions {
    /// The model's name, as the header and the main file's name say it.
    pub name: String,
    pub assemblies: Assemblies,
    /// Write `0 STEP` between steps. Without them every part is in one step.
    pub steps: bool,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self { name: "model".into(), assemblies: Assemblies::Flatten, steps: true }
    }
}

/// The model as LDraw text.
pub fn to_ldr(model: &Imported, options: &WriteOptions) -> String {
    match options.assemblies {
        Assemblies::Flatten => flat(model, options),
        Assemblies::Keep => mpd(model, options),
    }
}

/// How many steps a written file will say it has.
pub fn written_steps(model: &Imported, options: &WriteOptions) -> usize {
    if options.steps { step_count(model) } else { 1 }
}

fn step_count(model: &Imported) -> usize {
    let last = model.parts.iter().map(|p| p.step + 1).max().unwrap_or(1);
    model.steps.max(last).max(1)
}

fn flat(model: &Imported, options: &WriteOptions) -> String {
    let mut out = String::new();
    let file = format!("{}.ldr", file_stem(&options.name));
    // Part files and images after the model make it an MPD, whose first
    // section has to be named like every other.
    if carries(model) {
        out.push_str(&format!("0 FILE {file}\n"));
    }
    header(&mut out, &options.name, &file);
    let steps = written_steps(model, options);
    let mut by_step: Vec<Vec<Entry<'_>>> = (0..steps).map(|_| Vec::new()).collect();
    for part in &model.parts {
        let step = if options.steps { part.step.min(steps - 1) } else { 0 };
        by_step[step].push(Entry::Part(part));
    }
    let mut done = HashSet::new();
    for (index, entries) in by_step.iter().enumerate() {
        if index > 0 {
            out.push_str("0 STEP\n");
        }
        entry_lines(&mut out, model, entries, &[], &mut done);
    }
    partless_blocks(&mut out, model);
    carried(&mut out, model);
    out
}

/// The flexible parts no part of the model is a piece of — a hose none of
/// whose segments a library had, kept only as its lines — at the end of the
/// main model: there is no part to say where else they stood.
fn partless_blocks(out: &mut String, model: &Imported) {
    let placed: HashSet<usize> = model.parts.iter().filter_map(|p| p.flexible.map(|f| f.block)).collect();
    for (block, flex) in model.flexibles.iter().enumerate() {
        if !placed.contains(&block) {
            flex_block(out, flex, &[]);
        }
    }
}

/// One thing a section holds, in the order it is written.
enum Entry<'a> {
    Part(&'a ImportedPart),
    /// A child assembly, by index.
    Child(usize),
}

fn mpd(model: &Imported, options: &WriteOptions) -> String {
    let count = model.submodels.len().max(1);
    let parent = |index: usize| model.submodels.get(index).and_then(|s| s.parent).filter(|p| *p < count && *p != index);

    // The latest step anything in each assembly's subtree is in. That is
    // the step that places it: the reader builds a submodel's earlier steps
    // just before the step that places it, and its last step joins that one.
    let mut latest = vec![0usize; count];
    for part in &model.parts {
        let step = if options.steps { part.step } else { 0 };
        let mut at = part.submodel.min(count - 1);
        // Bounded walk: a malformed parent chain cannot loop forever.
        for _ in 0..count {
            latest[at] = latest[at].max(step);
            match parent(at) {
                Some(p) => at = p,
                None => break,
            }
        }
    }

    // What each section holds, keyed by step so it can be written in order.
    let mut sections: Vec<BTreeMap<usize, Vec<Entry<'_>>>> = (0..count).map(|_| BTreeMap::new()).collect();
    for part in &model.parts {
        let step = if options.steps { part.step } else { 0 };
        sections[part.submodel.min(count - 1)].entry(step).or_default().push(Entry::Part(part));
    }
    for child in 1..count {
        // An assembly with no parent is placed by the model itself.
        let p = parent(child).unwrap_or(0);
        sections[p].entry(latest[child]).or_default().push(Entry::Child(child));
    }
    // The steps a submodel's own earlier steps will bring back on reading.
    // The main file writes no step line for one of those it has nothing in,
    // or the step would come back twice.
    let covered: HashSet<usize> = sections[1..]
        .iter()
        .flat_map(|entries| entries.keys().rev().skip(1).copied())
        .filter(|step| !sections[0].contains_key(step))
        .collect();

    // File names, unique as the reader compares them: case-insensitively,
    // and never the name of a part some line refers to.
    let mut taken: HashSet<String> = model.parts.iter().map(|p| part_file(&p.designation).to_lowercase()).collect();
    taken.extend(model.part_files.iter().map(|(path, _)| section_name(path).replace('\\', "/").to_lowercase()));
    let main = unique(&mut taken, &file_stem(&options.name));
    let mut files = vec![main];
    for index in 1..count {
        let name = model.submodels.get(index).map_or("submodel", |s| s.name.as_str());
        files.push(unique(&mut taken, &file_stem(name)));
    }

    let mut out = String::new();
    let steps = written_steps(model, options);
    let mut done = HashSet::new();
    for (index, entries) in sections.iter().enumerate() {
        if index > 0 {
            out.push_str("0 NOFILE\n");
        }
        out.push_str(&format!("0 FILE {}\n", files[index]));
        let title = if index == 0 {
            options.name.clone()
        } else {
            model.submodels.get(index).map_or_else(|| "submodel".to_owned(), |s| s.name.clone())
        };
        header(&mut out, &title, &files[index]);
        if index == 0 {
            // The main file's steps are the build's: every one is written,
            // empty or not, so the count survives — but for those a
            // submodel's own steps stand for.
            let mut first = true;
            for step in (0..steps).filter(|s| !covered.contains(s)) {
                if !std::mem::take(&mut first) {
                    out.push_str("0 STEP\n");
                }
                if let Some(group) = entries.get(&step) {
                    entry_lines(&mut out, model, group, &files, &mut done);
                }
            }
            // Anything past the last step lands in it rather than vanishing.
            for (_, rest) in entries.range(steps..) {
                entry_lines(&mut out, model, rest, &files, &mut done);
            }
            partless_blocks(&mut out, model);
        } else {
            // A submodel's own steps, only the ones with something in them:
            // the reader skips an empty one.
            for (n, (_, group)) in entries.iter().enumerate() {
                if n > 0 && options.steps {
                    out.push_str("0 STEP\n");
                }
                entry_lines(&mut out, model, group, &files, &mut done);
            }
        }
    }
    carried(&mut out, model);
    out
}

/// One step of one section, in order. The parts under a texture go out
/// together, inside its block, where the first of them stands; `done` is
/// the textures already written, whose parts elsewhere — another step,
/// another assembly — are written plain rather than twice under one image.
fn entry_lines(out: &mut String, model: &Imported, entries: &[Entry<'_>], files: &[String], done: &mut HashSet<usize>) {
    let block_of = |entry: &Entry<'_>| match entry {
        Entry::Part(part) => part.texture.map(|t| t.block).filter(|b| *b < model.textures.len()),
        Entry::Child(_) => None,
    };
    // A flexible part goes out whole where the first of its parts stands,
    // as textures do. Numbered past the textures in `done`.
    let flex_of = |entry: &Entry<'_>| match entry {
        Entry::Part(part) => part.flexible.map(|f| f.block).filter(|b| *b < model.flexibles.len()),
        Entry::Child(_) => None,
    };
    let flex_key = |block: usize| model.textures.len() + block;
    let mut here = HashSet::new();
    for entry in entries {
        if let Some(block) = flex_of(entry) {
            if here.contains(&flex_key(block)) {
                continue;
            }
            if done.insert(flex_key(block)) {
                here.insert(flex_key(block));
                let parts: Vec<&ImportedPart> = entries
                    .iter()
                    .filter(|e| flex_of(e) == Some(block))
                    .filter_map(|e| match e {
                        Entry::Part(part) => Some(*part),
                        Entry::Child(_) => None,
                    })
                    .collect();
                flex_block(out, &model.flexibles[block], &parts);
                continue;
            }
        }
        match (entry, block_of(entry)) {
            (Entry::Part(_), Some(block)) if here.contains(&block) => {}
            (Entry::Part(_), Some(block)) if done.insert(block) => {
                here.insert(block);
                let parts: Vec<&ImportedPart> = entries
                    .iter()
                    .filter(|e| block_of(e) == Some(block))
                    .filter_map(|e| match e {
                        Entry::Part(part) => Some(*part),
                        Entry::Child(_) => None,
                    })
                    .collect();
                texture_block(out, &model.textures[block], &parts);
            }
            (Entry::Part(part), _) => part_line(out, part),
            (Entry::Child(index), _) => {
                out.push_str(&format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 {}\n", files[*index]));
            }
        }
    }
}

/// A `!TEXMAP` and the parts under it, the way the reader takes them in:
/// `NEXT` and the one part it is for, or `START`, the parts the image is
/// laid on, the lines only a program that draws textures reads,
/// `FALLBACK` and the plain stand-ins, `END`.
fn texture_block(out: &mut String, texture: &ImportedTexture, parts: &[&ImportedPart]) {
    let (on, plain): (Vec<&ImportedPart>, Vec<&ImportedPart>) =
        parts.iter().partition(|p| p.texture.is_some_and(|t| !t.fallback));
    if texture.next {
        // `NEXT` covers one line; anything else that claimed it is plain.
        let mut rest = on.into_iter().chain(plain);
        if let Some(first) = rest.next() {
            out.push_str(&format!("0 !TEXMAP NEXT {}\n", texture.map.words()));
            part_line(out, first);
        }
        for part in rest {
            part_line(out, part);
        }
        return;
    }
    out.push_str(&format!("0 !TEXMAP START {}\n", texture.map.words()));
    for part in on {
        part_line(out, part);
    }
    for line in &texture.lines {
        out.push_str(&format!("0 !: {}\n", line.trim()));
    }
    if !plain.is_empty() {
        out.push_str("0 !TEXMAP FALLBACK\n");
        for part in plain {
            part_line(out, part);
        }
    }
    out.push_str("0 !TEXMAP END\n");
}

/// A flexible part as the lines it was read from, the way the reader takes
/// it in again.
///
/// **Each line as the file had it**, to the byte, while it still says what
/// is there: a part's line while the part is where and what it says, and
/// every other line while the flexible part has not moved. A part changed
/// since is written as any part is; the other lines move with the first of
/// its parts. A part of it no longer in the model is left out.
fn flex_block(out: &mut String, flex: &ImportedFlexible, parts: &[&ImportedPart]) {
    let by_line: std::collections::HashMap<usize, &ImportedPart> =
        parts.iter().filter_map(|p| p.flexible.map(|f| (f.line, *p))).collect();
    // How far it has moved: from the first of its parts' line to where that
    // part is now.
    let moved = flex.lines.iter().enumerate().find_map(|(at, line)| match line {
        FlexLine::Part(text) => {
            let now = by_line.get(&at)?;
            let (_, was) = read_line(text)?;
            Some(matrix(&now.transform) * was.inverse())
        }
        FlexLine::Text(_) => None,
    });
    let moved = moved.filter(|m| !m.abs_diff_eq(glam::Mat4::IDENTITY, 1e-4)).unwrap_or(glam::Mat4::IDENTITY);
    for (at, line) in flex.lines.iter().enumerate() {
        match line {
            FlexLine::Text(text) => {
                out.push_str(&crate::flex::moved_text(text, &moved, 16));
                out.push('\n');
            }
            FlexLine::Part(text) => {
                let Some(part) = by_line.get(&at) else { continue };
                if says(text, part) {
                    out.push_str(text.trim_end());
                    out.push('\n');
                } else {
                    part_line(out, part);
                }
            }
        }
    }
}

/// A part line's colour, placement and file, or `None` for one that is not
/// a readable part line.
fn read_line(text: &str) -> Option<((u32, String), glam::Mat4)> {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    if tokens.len() < 15 || tokens[0] != "1" {
        return None;
    }
    let color = tokens[1].parse::<u32>().ok()?;
    let mut n = [0.0f32; 12];
    for (slot, token) in n.iter_mut().zip(&tokens[2..14]) {
        *slot = token.parse().ok()?;
    }
    let m = glam::Mat4::from_cols_array(&[
        n[3], n[6], n[9], 0.0, //
        n[4], n[7], n[10], 0.0, //
        n[5], n[8], n[11], 0.0, //
        n[0], n[1], n[2], 1.0,
    ]);
    Some(((color, tokens[14..].join(" ")), m))
}

fn matrix(t: &[[f32; 3]; 4]) -> glam::Mat4 {
    glam::Mat4::from_cols(
        Vec3::from(t[0]).extend(0.0),
        Vec3::from(t[1]).extend(0.0),
        Vec3::from(t[2]).extend(0.0),
        Vec3::from(t[3]).extend(1.0),
    )
}

/// Whether a part line still says what `part` is: its colour, its file and
/// where it stands, to a thousandth of an LDU.
fn says(text: &str, part: &ImportedPart) -> bool {
    let Some(((color, file), m)) = read_line(text) else { return false };
    color == u32::from(part.color)
        && crate::flex::same_part(&file, &part.designation)
        && m.abs_diff_eq(matrix(&part.transform), 1e-3)
}

/// Whether the model brings part files or images to write after it.
fn carries(model: &Imported) -> bool {
    !model.part_files.is_empty() || !model.images.is_empty()
}

/// The part files and images the model carries, each a section of its own
/// after the model: `0 FILE` under the name its references use, `0 !DATA`
/// with its bytes in base64.
fn carried(out: &mut String, model: &Imported) {
    for (path, text) in &model.part_files {
        out.push_str(&format!("0 NOFILE\n0 FILE {}\n", section_name(path)));
        for line in text.lines() {
            // A line that would end the section early is not the part's.
            let tokens: Vec<&str> = line.split_whitespace().collect();
            let ends = tokens.first() == Some(&"0")
                && tokens.get(1).is_some_and(|t| ["FILE", "NOFILE", "!DATA"].iter().any(|w| t.eq_ignore_ascii_case(w)));
            if !ends {
                out.push_str(line.trim_end());
                out.push('\n');
            }
        }
    }
    for (name, bytes) in &model.images {
        out.push_str(&format!("0 NOFILE\n0 !DATA {}\n", name.replace('\\', "/")));
        let base64 = crate::base64::encode(bytes);
        // Lines of 76, as MIME keeps them: short enough for any reader.
        for chunk in base64.as_bytes().chunks(76) {
            out.push_str("0 !: ");
            out.push_str(std::str::from_utf8(chunk).unwrap_or_default());
            out.push('\n');
        }
    }
}

/// `parts/x.dat` → `x.dat`, `p/s/x.dat` → `s\x.dat`: the name the part's
/// references use, which is what an MPD section of it is called. The
/// reader puts the file back in its folder by its `!LDRAW_ORG` line.
fn section_name(path: &str) -> String {
    let path = path.replace('\\', "/");
    let lower = path.to_ascii_lowercase();
    let rest = if lower.starts_with("parts/") {
        &path["parts/".len()..]
    } else if lower.starts_with("p/") {
        &path["p/".len()..]
    } else {
        &path
    };
    rest.replace('/', "\\")
}

/// The title and name lines every LDraw file starts with.
fn header(out: &mut String, title: &str, file: &str) {
    let title = one_line(title);
    // The reader counts any header line with the word STEP in it as a step,
    // so a model called "Step by step" loses its title line rather than
    // gaining a step.
    if !title.is_empty() && !has_step_word(&title) {
        out.push_str(&format!("0 {title}\n"));
    }
    if !has_step_word(file) {
        out.push_str(&format!("0 Name: {file}\n"));
    }
    out.push_str("0 Author: Litor\n");
}

fn has_step_word(text: &str) -> bool {
    text.split_whitespace().any(|t| t.eq_ignore_ascii_case("STEP"))
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// `Voltron` → `Voltron.ldr`'s stem: one line, no path separators.
fn file_stem(name: &str) -> String {
    let name = one_line(name);
    let name = name.strip_suffix(".ldr").or_else(|| name.strip_suffix(".mpd")).unwrap_or(&name);
    let clean: String = name.chars().map(|c| if c == '/' || c == '\\' { '-' } else { c }).collect();
    let clean = clean.trim().to_owned();
    if clean.is_empty() { "model".to_owned() } else { clean }
}

/// `wing.ldr`, or `wing 2.ldr` when that is taken.
fn unique(taken: &mut HashSet<String>, stem: &str) -> String {
    let mut candidate = format!("{stem}.ldr");
    let mut n = 2;
    while taken.contains(&candidate.to_lowercase()) {
        candidate = format!("{stem} {n}.ldr");
        n += 1;
    }
    taken.insert(candidate.to_lowercase());
    candidate
}

/// The name a part line refers to: `3001.dat`, or the name as given when it
/// already has a model-file extension.
fn part_file(designation: &str) -> String {
    let lower = designation.to_ascii_lowercase();
    if [".dat", ".ldr", ".mpd"].iter().any(|ext| lower.ends_with(ext)) {
        designation.to_owned()
    } else {
        format!("{designation}.dat")
    }
}

/// The line [`part_line`] writes, without its line break.
pub(crate) fn part_text(part: &ImportedPart) -> String {
    let mut out = String::new();
    part_line(&mut out, part);
    out.truncate(out.trim_end().len());
    out
}

/// `1 <colour> x y z a b c d e f g h i <file>`
fn part_line(out: &mut String, part: &ImportedPart) {
    let [x, y, z, t] = part.transform;
    // LDraw writes the translation, then the matrix by rows; the transform
    // is by columns.
    let numbers = [t[0], t[1], t[2], x[0], y[0], z[0], x[1], y[1], z[1], x[2], y[2], z[2]];
    out.push_str(&format!("1 {}", part.color));
    for n in numbers {
        out.push(' ');
        out.push_str(&number(n));
    }
    out.push(' ');
    out.push_str(&part_file(&part.designation));
    out.push('\n');
}

/// A number as short as it can be and still read back as itself.
///
/// Rounded to four places when that changes it by less than a hundred
/// thousandth of an LDU — which turns 0.99999994 into 1 and leaves 0.38268
/// alone — and never `-0`.
pub(crate) fn number(v: f32) -> String {
    if !v.is_finite() || v.abs() < 1e-6 {
        return "0".to_owned();
    }
    let rounded = (v * 10_000.0).round() / 10_000.0;
    let v = if (rounded - v).abs() < 1e-5 { rounded } else { v };
    if v == 0.0 { "0".to_owned() } else { format!("{v}") }
}

/// Turn a Litor transform back into LDraw space: the inverse of
/// [`crate::ldr::to_litor`].
pub fn from_litor(transform: &litor_model::Transform, origin_offset: [f32; 3]) -> [[f32; 3]; 4] {
    let flip = |v: Vec3| Vec3::new(v.x, -v.y, v.z);
    let x = Vec3::from(transform.cols[0]);
    let y = Vec3::from(transform.cols[1]);
    let z = Vec3::from(transform.cols[2]);
    let rotated = |v: Vec3| x * v.x + y * v.y + z * v.z;
    let translation = Vec3::from(transform.cols[3]) - rotated(Vec3::from(origin_offset));
    [
        flip(x).to_array(),
        (-flip(y)).to_array(),
        flip(z).to_array(),
        flip(translation).to_array(),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ldr::{ImportedSubmodel, from_ldr, to_litor};

    fn part(designation: &str, color: u16, at: [f32; 3], step: usize, submodel: usize) -> ImportedPart {
        ImportedPart {
            designation: designation.into(),
            color,
            transform: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], at],
            step,
            submodel,
            texture: None,
            flexible: None,
        }
    }

    fn sample() -> Imported {
        let mut tilted = part("3023", 2, [20.0, -8.0, 0.0], 1, 1);
        // 22.5 degrees about X, by columns.
        tilted.transform[1] = [0.0, 0.923_88, 0.382_68];
        tilted.transform[2] = [0.0, -0.382_68, 0.923_88];
        Imported {
            name: "Test".into(),
            source: String::new(),
            parts: vec![
                part("3001", 4, [0.0, 0.0, 0.0], 0, 0),
                part("3001", 15, [0.0, -24.0, 0.0], 1, 0),
                tilted,
                part("3024", 16, [40.0, -8.0, 0.0], 1, 2),
                part("99999", 1, [100.0, 0.0, 0.0], 2, 0),
            ],
            steps: 3,
            submodels: vec![
                ImportedSubmodel { name: "Test".into(), parent: None },
                ImportedSubmodel { name: "wing".into(), parent: Some(0) },
                ImportedSubmodel { name: "tip".into(), parent: Some(1) },
            ],
            skipped: Vec::new(),
            unknown_colors: Vec::new(),
            part_files: Vec::new(),
            textured: Default::default(),
            textures: Vec::new(),
            images: Vec::new(),
            flexibles: Vec::new(),
            flex_notes: Vec::new(),
        }
    }

    fn same_parts(a: &[ImportedPart], b: &[ImportedPart]) {
        assert_eq!(a.len(), b.len());
        let key = |p: &ImportedPart| (p.designation.clone(), p.color, (p.transform[3][0] * 100.0) as i64);
        let mut a: Vec<&ImportedPart> = a.iter().collect();
        let mut b: Vec<&ImportedPart> = b.iter().collect();
        a.sort_by_key(|p| key(p));
        b.sort_by_key(|p| key(p));
        for (x, y) in a.iter().zip(&b) {
            assert_eq!(x.designation, y.designation);
            assert_eq!(x.color, y.color);
            for c in 0..4 {
                for r in 0..3 {
                    assert!((x.transform[c][r] - y.transform[c][r]).abs() < 1e-4, "{x:?} vs {y:?}");
                }
            }
        }
    }

    #[test]
    fn a_flat_file_reads_back_as_the_same_parts_and_steps() {
        let model = sample();
        let text = to_ldr(&model, &WriteOptions { name: "Test".into(), ..Default::default() });
        let back = from_ldr(&text);
        assert!(back.skipped.is_empty(), "{:?}", back.skipped);
        same_parts(&model.parts, &back.parts);
        assert_eq!(back.steps, 3);
        let steps: Vec<usize> = model.parts.iter().map(|p| p.step).collect();
        let back_steps: Vec<usize> = back.parts.iter().map(|p| p.step).collect();
        assert_eq!(steps, back_steps, "flat keeps file order, so the steps line up one for one");
        assert_eq!(back.submodels.len(), 1, "flattened");
    }

    #[test]
    fn an_mpd_keeps_the_assemblies_and_their_nesting() {
        let model = sample();
        let options = WriteOptions { name: "Test".into(), assemblies: Assemblies::Keep, steps: true };
        let text = to_ldr(&model, &options);
        let back = from_ldr(&text);
        assert!(back.skipped.is_empty(), "{:?}\n{text}", back.skipped);
        same_parts(&model.parts, &back.parts);
        assert_eq!(back.steps, 3);
        let names: Vec<&str> = back.submodels.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names[1..], ["wing", "tip"]);
        assert_eq!(back.submodels[2].parent, Some(1), "the tip hangs under the wing");
        // Each part is in the assembly it was in.
        for p in &back.parts {
            let want = match p.designation.as_str() {
                "3023" => 1,
                "3024" => 2,
                _ => 0,
            };
            assert_eq!(p.submodel, want, "{p:?}");
        }
    }

    #[test]
    fn an_mpd_keeps_every_step_when_each_assembly_is_built_in_one() {
        let model = sample();
        let options = WriteOptions { name: "Test".into(), assemblies: Assemblies::Keep, steps: true };
        let back = from_ldr(&to_ldr(&model, &options));
        let step_of = |parts: &[ImportedPart], d: &str| parts.iter().find(|p| p.designation == d).map(|p| p.step);
        for d in ["3023", "3024", "99999"] {
            assert_eq!(step_of(&model.parts, d), step_of(&back.parts, d), "{d}");
        }
    }

    #[test]
    fn an_mpd_keeps_an_assembly_built_over_several_steps() {
        // The wing takes steps 1 and 2 to itself and the model goes on in 3.
        // Written as the wing's own two steps, placed in the second, it reads
        // back as the same four steps with every part in its own.
        let mut model = sample();
        model.parts = vec![
            part("3001", 4, [0.0, 0.0, 0.0], 0, 0),
            part("3023", 2, [20.0, -8.0, 0.0], 1, 1),
            part("3023", 2, [40.0, -8.0, 0.0], 2, 1),
            part("3024", 2, [60.0, -8.0, 0.0], 2, 2),
            part("3001", 15, [0.0, -24.0, 0.0], 3, 0),
        ];
        model.steps = 4;
        let options = WriteOptions { name: "Test".into(), assemblies: Assemblies::Keep, steps: true };
        let text = to_ldr(&model, &options);
        let back = from_ldr(&text);
        assert_eq!(back.steps, 4, "{text}");
        let key = |p: &ImportedPart| (p.designation.clone(), p.transform[3][0] as i32, p.step, p.submodel);
        let mut want: Vec<_> = model.parts.iter().map(key).collect();
        let mut got: Vec<_> = back.parts.iter().map(key).collect();
        want.sort();
        got.sort();
        assert_eq!(got, want, "{text}");
    }

    #[test]
    fn without_step_lines_everything_is_one_step() {
        let model = sample();
        let text = to_ldr(&model, &WriteOptions { name: "Test".into(), steps: false, ..Default::default() });
        assert!(!text.contains("STEP"));
        let back = from_ldr(&text);
        assert_eq!(back.steps, 1);
        same_parts(&model.parts, &back.parts);
    }

    #[test]
    fn an_empty_step_is_still_a_step() {
        let mut model = sample();
        model.steps = 5;
        let back = from_ldr(&to_ldr(&model, &WriteOptions::default()));
        assert_eq!(back.steps, 5);
    }

    #[test]
    fn a_title_with_the_word_step_does_not_add_a_step() {
        let model = sample();
        let back = from_ldr(&to_ldr(&model, &WriteOptions { name: "Step by step".into(), ..Default::default() }));
        assert_eq!(back.steps, 3);
    }

    #[test]
    fn two_assemblies_with_one_name_get_two_files() {
        let mut model = sample();
        model.submodels[2].name = "Wing".into();
        let options = WriteOptions { name: "Test".into(), assemblies: Assemblies::Keep, steps: true };
        let text = to_ldr(&model, &options);
        assert!(text.contains("0 FILE Wing 2.ldr"), "{text}");
        let back = from_ldr(&text);
        assert_eq!(back.submodels.len(), 3);
        same_parts(&model.parts, &back.parts);
    }

    #[test]
    fn an_unknown_part_keeps_its_number() {
        let text = to_ldr(&sample(), &WriteOptions::default());
        assert!(text.contains(" 99999.dat\n"), "{text}");
    }

    const TEXTURED: &str = "\
0 FILE main.ldr
1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 !TEXMAP START PLANAR -20 -32 -10 20 -32 -10 -20 -32 10 logo.png
0 !: 1 15 0 -24 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP FALLBACK
1 15 0 -32 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP END
0 STEP
0 !TEXMAP NEXT PLANAR 0 0 0 20 0 0 0 0 20 logo.png
1 1 40 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 NOFILE
0 FILE mine.dat
0 My part
0 !LDRAW_ORG Unofficial_Part
3 16 0 0 0 1 0 0 0 0 1
0 NOFILE
0 !DATA logo.png
0 !: iVBORw0KGgo=";

    #[test]
    fn a_texture_its_image_and_the_part_files_go_out_and_come_back() {
        let model = from_ldr(TEXTURED);
        assert_eq!(model.textures.len(), 2);
        for assemblies in [Assemblies::Flatten, Assemblies::Keep] {
            let text = to_ldr(&model, &WriteOptions { name: "Textured".into(), assemblies, steps: true });
            let back = from_ldr(&text);
            assert!(back.skipped.is_empty(), "{:?}\n{text}", back.skipped);
            same_parts(&model.parts, &back.parts);
            assert_eq!(back.textures, model.textures, "{text}");
            let tags = |m: &Imported| m.parts.iter().map(|p| (p.designation.clone(), p.texture)).collect::<Vec<_>>();
            assert_eq!(tags(&back), tags(&model), "{text}");
            assert_eq!(back.images, model.images, "{text}");
            assert_eq!(back.part_files.len(), 1, "{text}");
            assert_eq!(back.part_files[0].0, "parts/mine.dat");
            assert_eq!(back.steps, 2);
        }
    }

    #[test]
    fn a_part_of_a_texture_in_another_step_is_written_plain_not_twice() {
        let mut model = from_ldr(TEXTURED);
        // The stand-in moved to the next step; the brick under NEXT stays.
        let at = model.parts.iter().position(|p| p.designation == "3068b").unwrap();
        model.parts[at].step = 1;
        let text = to_ldr(&model, &WriteOptions { name: "T".into(), ..Default::default() });
        assert_eq!(text.matches("!TEXMAP START").count(), 1, "{text}");
        let back = from_ldr(&text);
        assert_eq!(back.parts.len(), model.parts.len());
    }

    #[test]
    fn a_subpart_goes_out_under_the_name_its_references_use() {
        assert_eq!(section_name("parts/s/mine s01.dat"), "s\\mine s01.dat");
        assert_eq!(section_name("p/s/mine s01.dat"), "s\\mine s01.dat");
        assert_eq!(section_name("parts/mine.dat"), "mine.dat");
        assert_eq!(section_name("p/48/ring.dat"), "48\\ring.dat");
    }

    #[test]
    fn numbers_are_short_and_never_negative_zero() {
        assert_eq!(number(-0.0), "0");
        assert_eq!(number(0.999_999_94), "1");
        assert_eq!(number(-24.0), "-24");
        assert_eq!(number(0.382_68), "0.38268");
        assert_eq!(number(0.382_700_01), "0.3827");
        assert_eq!(number(1e-9), "0");
    }

    #[test]
    fn from_litor_undoes_to_litor() {
        let ldraw = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [30.0, -50.0, 70.0]];
        let offset = [0.0, -24.0, 10.0];
        let back = from_litor(&to_litor(ldraw, offset), offset);
        for c in 0..4 {
            for r in 0..3 {
                assert!((back[c][r] - ldraw[c][r]).abs() < 1e-5, "{back:?}");
            }
        }
    }
}
