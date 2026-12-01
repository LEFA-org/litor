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
    /// The `!TEXMAP` it is under, if it is under one.
    pub texture: Option<TexturePart>,
    /// The flexible part it is a piece of, if it is one.
    pub flexible: Option<FlexPart>,
}

/// Where a part stands in a flexible part: which entry of
/// [`Imported::flexibles`], which of its lines, and whether it is a segment
/// of it or a part its block is built round (a band's pulley).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlexPart {
    pub block: usize,
    pub line: usize,
    pub member: bool,
}

/// A hose, a cable, a band: the lines one was written as, read as one. See
/// [`crate::flex`] for the shapes it comes in.
///
/// One per placement of the file it is in, in the model's frame as the
/// parts are; the parts that are pieces of it say so in
/// [`ImportedPart::flexible`].
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedFlexible {
    /// An LSynth type (`TECHNIC_RIBBED_HOSE`), or what a run of segments is
    /// (`Ribbed hose`), or an LDCad shape's file name.
    pub name: String,
    pub kind: litor_model::FlexKind,
    /// An LSynth block: written back as one, meta lines and all.
    pub synth: bool,
    pub color: u16,
    /// Its lines, in order, as the file has them — moved into the model's
    /// frame, which leaves them as they were for the model itself.
    pub lines: Vec<FlexLine>,
    /// Its control points, LDraw placements in the model's frame.
    pub controls: Vec<[[f32; 3]; 4]>,
    /// The part it is sold as, when the file says: an LDCad shape's
    /// `PATH_LENGTH` part.
    pub element: Option<String>,
}

/// One line of a flexible part.
#[derive(Debug, Clone, PartialEq)]
pub enum FlexLine {
    /// Written as it is.
    Text(String),
    /// The line one of the parts was read from.
    Part(String),
}

/// Where a part stands in a `!TEXMAP`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TexturePart {
    /// Which entry of [`Imported::textures`].
    pub block: usize,
    /// One of the parts after `FALLBACK`: the plain stand-in a program that
    /// draws no textures draws instead. Otherwise a part the image is laid on.
    pub fallback: bool,
}

/// A `!TEXMAP`: an image projected onto the parts under it.
///
/// Kept as the file has it, to be drawn and written back: the projection,
/// the lines only a program that draws textures reads, and — through
/// [`ImportedPart::texture`] — which parts it covers and which are its
/// plain stand-ins. The stand-ins come in as parts like any other; what is
/// drawn in their place is the drawing's business (`litor_build`'s
/// `model_textures`).
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedTexture {
    /// `NEXT`: the image is laid on the one line after it. Otherwise a
    /// `START` … `FALLBACK` … `END` block.
    pub next: bool,
    pub map: TexMap,
    /// The `0 !:` lines, without the `0 !:`: geometry a program that draws
    /// textures reads in place of the stand-ins. In the model's frame, as
    /// the parts are.
    pub lines: Vec<String>,
}

/// How a `!TEXMAP` lays its image: `PLANAR x1 y1 z1 x2 y2 z2 x3 y3 z3
/// image.png`, with the angles `CYLINDRICAL` and `SPHERICAL` take after the
/// points, and `GLOSSMAP gloss.png` at the end when there is one.
#[derive(Debug, Clone, PartialEq)]
pub struct TexMap {
    /// `PLANAR`, `CYLINDRICAL` or `SPHERICAL`, as written.
    pub method: String,
    /// The three points that place the image, in the model's frame.
    pub points: [[f32; 3]; 3],
    /// Whatever numbers follow the points: the angles of the curved methods.
    pub angles: Vec<f32>,
    /// The image, by the name the file gives it.
    pub image: String,
    pub gloss: Option<String>,
}

impl TexMap {
    /// The words after `START` or `NEXT`. `None` for a projection without
    /// three points and an image, which there is no writing back.
    pub fn parse(tokens: &[&str]) -> Option<Self> {
        let (method, rest) = tokens.split_first()?;
        let numbers: Vec<f32> = rest.iter().map_while(|t| t.parse::<f32>().ok()).collect();
        if numbers.len() < 9 || method.parse::<f32>().is_ok() {
            return None;
        }
        let names = rest[numbers.len()..].join(" ");
        let (image, gloss) = match names.to_ascii_uppercase().find(" GLOSSMAP ") {
            Some(at) => (names[..at].to_owned(), Some(unquote(&names[at + " GLOSSMAP ".len()..]))),
            None => (names, None),
        };
        let image = unquote(&image);
        if image.is_empty() {
            return None;
        }
        let point = |i: usize| [numbers[i], numbers[i + 1], numbers[i + 2]];
        Some(Self {
            method: method.to_ascii_uppercase(),
            points: [point(0), point(3), point(6)],
            angles: numbers[9..].to_vec(),
            image,
            gloss: gloss.filter(|g| !g.is_empty()),
        })
    }

    /// The projection, carried along by `m`: its points move with the parts
    /// it is laid on. The angles are the image's own and do not.
    pub fn moved(&self, m: &Mat4) -> Self {
        let mut out = self.clone();
        for p in &mut out.points {
            *p = m.transform_point3(Vec3::from(*p)).to_array();
        }
        out
    }

    /// The words [`TexMap::parse`] reads.
    pub fn words(&self) -> String {
        let mut out = self.method.clone();
        for n in self.points.iter().flatten().chain(&self.angles) {
            out.push(' ');
            out.push_str(&crate::write::number(*n));
        }
        out.push(' ');
        out.push_str(&quote(&self.image));
        if let Some(gloss) = &self.gloss {
            out.push_str(" GLOSSMAP ");
            out.push_str(&quote(gloss));
        }
        out
    }
}

/// A file name with spaces in it goes in double quotes.
fn quote(name: &str) -> String {
    if name.contains(char::is_whitespace) { format!("\"{name}\"") } else { name.to_owned() }
}

fn unquote(name: &str) -> String {
    let name = name.trim();
    name.strip_prefix('"').and_then(|n| n.strip_suffix('"')).unwrap_or(name).to_owned()
}

/// Every image the `!TEXMAP` lines of an LDraw text name, texture and gloss
/// map alike, in the order they come — a part file's own textures as much
/// as a model's.
pub fn texture_images(text: &str) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for line in text.lines() {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let opens = tokens.len() > 3
            && tokens[0] == "0"
            && tokens[1] == "!TEXMAP"
            && (tokens[2].eq_ignore_ascii_case("START") || tokens[2].eq_ignore_ascii_case("NEXT"));
        if let Some(map) = opens.then(|| TexMap::parse(&tokens[3..])).flatten() {
            for name in std::iter::once(map.image).chain(map.gloss) {
                if !out.contains(&name) {
                    out.push(name);
                }
            }
        }
    }
    out
}

/// A geometry line (`1` to `5`) carried along by `m`, with an inherited
/// colour `16` made `color` — what flattening a submodel does to a part, done
/// to a line only a program that draws textures reads. Anything else, and
/// a line `m` does not change, comes back as it was written.
pub fn moved_line(line: &str, m: &Mat4, color: u16) -> String {
    let line = line.trim();
    let tokens: Vec<&str> = line.split_whitespace().collect();
    let count = match tokens.first().copied() {
        Some("1" | "4" | "5") => 12,
        Some("2") => 6,
        Some("3") => 9,
        _ => return line.to_owned(),
    };
    let recolour = tokens.get(1) == Some(&"16") && color != INHERIT;
    if (*m == Mat4::IDENTITY && !recolour) || tokens.len() < 2 + count || (tokens[0] == "1" && tokens.len() < 15) {
        return line.to_owned();
    }
    let mut numbers: Vec<f32> = Vec::with_capacity(count);
    for token in &tokens[2..2 + count] {
        match token.parse::<f32>() {
            Ok(n) => numbers.push(n),
            Err(_) => return line.to_owned(),
        }
    }
    if tokens[0] == "1" {
        let Some((_, child, _)) = reference(&tokens) else { return line.to_owned() };
        let [x, y, z, t] = columns(*m * child);
        numbers = vec![t[0], t[1], t[2], x[0], y[0], z[0], x[1], y[1], z[1], x[2], y[2], z[2]];
    } else {
        for point in numbers.chunks_mut(3) {
            let moved = m.transform_point3(Vec3::new(point[0], point[1], point[2]));
            point.copy_from_slice(&moved.to_array());
        }
    }
    let colour = if recolour { color.to_string() } else { tokens[1].to_owned() };
    let mut out = format!("{} {colour}", tokens[0]);
    for n in numbers {
        out.push(' ');
        out.push_str(&crate::write::number(n));
    }
    for rest in &tokens[2 + count..] {
        out.push(' ');
        out.push_str(rest);
    }
    out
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
    /// Part files the model brought with it, for parts no library has: a
    /// Studio archive's `CustomParts`, or the files beside an LDraw model
    /// that LDraw's own search would find there. Each is a path as a parts
    /// folder lays it out (`parts/x.dat`, `parts/s/x.dat`, `p/x.dat`) and
    /// its text; see `litor_parts::Catalog::with_parts`.
    pub part_files: Vec<(String, String)>,
    /// Parts placed under a `!TEXMAP` — an image projected onto them — and
    /// lines only a program that draws textures reads (`0 !:`); counted so
    /// the import can say so.
    pub textured: Textured,
    /// Those textures, kept to be written back: one per placement of the
    /// file each is in, in the model's frame as the parts are. The parts
    /// each one covers say so in [`ImportedPart::texture`].
    pub textures: Vec<ImportedTexture>,
    /// The images they use, by the name a `!TEXMAP` gives them: from an
    /// MPD's `0 !DATA` sections, a Studio archive, or `textures/` beside the
    /// model. Bounded by [`crate::limits::CARRIED_BYTES`].
    pub images: Vec<(String, Vec<u8>)>,
    /// Hoses, cables and bands, each read as one. See [`ImportedFlexible`].
    pub flexibles: Vec<ImportedFlexible>,
    /// What about the flexible parts could not be read as one, or not
    /// wholly. See [`FlexNote`].
    pub flex_notes: Vec<FlexNote>,
}

/// Something about a flexible part a builder should be told.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlexNote {
    /// An LSynth block with no `0 SYNTH END` in its step: its parts came in
    /// one by one, and its control points were left out.
    Unclosed { name: String },
    /// An LDCad shape: read as one part, its parts written back and its
    /// path lines not.
    Shape { name: String },
    /// Segments with no other of their kind beside them: each read as a
    /// part on its own.
    Lone { designation: String, count: usize },
    /// A flexible part none of whose segments a library here has: kept to
    /// be written back, and not drawn. Said by whoever has the library.
    Absent { name: String, segments: usize },
}

impl Imported {
    /// Every image a texture here names — the model's own, and those of the
    /// part files it carries.
    pub fn texture_images(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let model = self.textures.iter().flat_map(|t| std::iter::once(t.map.image.clone()).chain(t.map.gloss.clone()));
        let parts = self.part_files.iter().flat_map(|(_, text)| texture_images(text));
        for name in model.chain(parts) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&name)) {
                out.push(name);
            }
        }
        out
    }

    /// Whether an image of this name is here already, as LDraw compares
    /// names: without regard to case or which way the slashes lean.
    pub fn has_image(&self, name: &str) -> bool {
        let key = image_key(name);
        self.images.iter().any(|(n, _)| image_key(n) == key)
    }
}

/// An image's name as names are compared: lower-cased, slashes forward,
/// and without the `textures/` folder every search path keeps them in.
pub fn image_key(name: &str) -> String {
    let lower = name.trim().replace('\\', "/").to_lowercase();
    lower.strip_prefix("textures/").unwrap_or(&lower).to_owned()
}

/// What a file's textures came to. See [`Imported::textured`].
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Textured {
    pub parts: usize,
    pub lines: usize,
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
    /// The name its `0 FILE` line gave it, separators made `/`.
    name: String,
    lines: Vec<String>,
    /// Where it would sit in a library, when it is a part file rather than a
    /// model: `parts` or `p`. See [`Section::library_folder`].
    part: Option<&'static str>,
}

impl Section {
    /// Whether this section is a part the file carries, not a submodel, and
    /// where a library would keep it.
    ///
    /// An MPD can hold the unofficial parts its model uses: a file of
    /// triangles under its own `0 FILE`, with a `!LDRAW_ORG` header saying it
    /// is a part. Followed as a submodel, every primitive inside it came out
    /// as a part this catalog has never heard of. The header is the
    /// authority; a section without one is a part when it is named like one
    /// and draws geometry of its own, which a model never does.
    fn library_folder(name: &str, lines: &[String]) -> Option<&'static str> {
        for line in lines.iter().take(20) {
            let mut tokens = line.split_whitespace();
            if tokens.next() != Some("0") || tokens.next() != Some("!LDRAW_ORG") {
                continue;
            }
            let kind = tokens.next().unwrap_or("").to_ascii_lowercase();
            return if kind.contains("subpart") || kind.contains("primitive") {
                Some("p")
            } else if kind.contains("part") || kind.contains("shortcut") {
                Some("parts")
            } else {
                None
            };
        }
        let named = name.ends_with(".dat");
        let draws = lines.iter().any(|l| matches!(l.split_whitespace().next(), Some("3" | "4")));
        (named && draws).then_some("parts")
    }

    /// The lines cut at each `STEP`: one more step than there are step
    /// lines, the last one running to the end of the file.
    fn steps(&self) -> Vec<&[String]> {
        let mut out = Vec::new();
        let mut from = 0;
        for (at, line) in self.lines.iter().enumerate() {
            if is_step(line) {
                out.push(&self.lines[from..at]);
                from = at + 1;
            }
        }
        out.push(&self.lines[from..]);
        out
    }
}

/// `0 STEP`, or `0 ROTSTEP …`, which ends a step the same way and turns the
/// view for the next one. Any meta line with the word in it counts, as it
/// always has here: the writer keeps the word out of titles for that reason.
pub(crate) fn is_step(line: &str) -> bool {
    let mut tokens = line.split_whitespace();
    tokens.next() == Some("0")
        && tokens.any(|t| t.eq_ignore_ascii_case("STEP") || t.eq_ignore_ascii_case("ROTSTEP"))
}

/// A step that places something: a part or a submodel.
fn places_anything(lines: &[String]) -> bool {
    lines.iter().any(|l| l.split_whitespace().next() == Some("1"))
}

/// Parse a model file, flattening its submodels into one list of parts.
///
/// **Steps.** The main model's steps are the build's, every one of them —
/// empty ones too, since a file that says it has nineteen steps should come
/// back with nineteen. A submodel's own steps are kept as well, the way the
/// tools that write them mean them: a sub-assembly is built first, step by
/// step, and its finished last step is the step of the model that places it.
/// So a submodel's steps but the last come in as steps of their own just
/// before that step, and its last step joins it. A submodel with no `STEP`
/// lines is one step, and its parts join the step it was placed in — which is
/// all an import did with any submodel before.
///
/// The same file placed more than once in one step is built once, the way
/// instructions show it with a "×2": both copies' parts share the
/// sub-assembly's steps rather than repeating them. Each placement is still
/// an assembly of its own.
pub fn from_ldr(text: &str) -> Imported {
    let (order, sections, name, images) = split_sections(text);
    let mut out = Imported { name, images, ..Default::default() };
    let Some(root) = order.first() else { return out };

    out.submodels.push(ImportedSubmodel { name: out.name.clone(), parent: None });
    let mut walker =
        Walker { sections: &sections, out: &mut out, next_step: 0, budget: crate::limits::PARTS, over: false, in_shape: false };
    let main = [Placement { transform: Mat4::IDENTITY, color: INHERIT, submodel: 0 }];
    let steps = sections[root].steps();
    for lines in steps {
        let pending = walker.step(lines, &main, 0);
        walker.close(pending);
    }
    let (steps, over) = (walker.next_step, walker.over);
    out.steps = steps;
    if over {
        out.skipped.push(format!("stopped after {} parts and submodels: the file places more", crate::limits::PARTS));
    }
    for key in &order {
        if let Some(Section { name, lines, part: Some(folder) }) = sections.get(key) {
            out.part_files.push((format!("{folder}/{name}"), lines.join("\n")));
        }
    }
    out
}

/// [`from_ldr`], refusing a file that places more than
/// [`crate::limits::PARTS`] parts rather than handing back the part of it
/// that fit.
pub fn parse_ldr(text: &str) -> Result<Imported, crate::Error> {
    let imported = from_ldr(text);
    let over = imported.parts.len() + imported.submodels.len() > crate::limits::PARTS
        || imported.skipped.last().is_some_and(|s| s.starts_with("stopped after"));
    if over { Err(crate::Error::TooLarge(crate::Limit::Parts)) } else { Ok(imported) }
}

/// Split an MPD into its named sections, keeping their order, and the
/// images its `0 !DATA` sections hold.
///
/// A file with no `0 FILE` at all is one unnamed section, which is what a
/// plain `.ldr` is. A `0 !DATA` section is an image, its bytes base64 on
/// the `0 !:` lines that follow, up to the next section or `0 NOFILE`.
fn split_sections(text: &str) -> (Vec<String>, HashMap<String, Section>, String, Vec<(String, Vec<u8>)>) {
    let mut order: Vec<String> = Vec::new();
    let mut sections: HashMap<String, Section> = HashMap::new();
    let mut current = String::new();
    let mut name = String::new();
    let mut images: Vec<(String, Vec<u8>)> = Vec::new();
    // The image being read: its name and its base64 so far.
    let mut data: Option<(String, String)> = None;
    let mut budget = (crate::limits::CARRIED_FILES, crate::limits::CARRIED_BYTES);
    let mut finish = |data: &mut Option<(String, String)>, images: &mut Vec<(String, Vec<u8>)>| {
        let Some((name, text)) = data.take() else { return };
        // An image that is not base64 or does not fit is one texture the
        // model goes without; the parts under it are there all the same.
        let Some(bytes) = crate::base64::decode(&text) else { return };
        if budget.0 == 0 || bytes.len() as u64 > budget.1 {
            return;
        }
        budget = (budget.0 - 1, budget.1 - bytes.len() as u64);
        images.push((name, bytes));
    };

    for line in text.lines() {
        let line = line.trim_start_matches('\u{feff}');
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let meta = |word: &str| tokens.first() == Some(&"0") && tokens.get(1).is_some_and(|t| t.eq_ignore_ascii_case(word));
        if meta("FILE") || meta("NOFILE") || meta("!DATA") {
            finish(&mut data, &mut images);
        }
        if meta("!DATA") {
            let named = tokens[2..].join(" ").replace('\\', "/");
            if !named.is_empty() {
                data = Some((named, String::new()));
            }
            continue;
        }
        if let Some((_, base64)) = &mut data {
            if tokens.first() == Some(&"0") && tokens.get(1) == Some(&"!:") {
                base64.extend(tokens[2..].iter().copied());
            }
            continue;
        }
        if meta("FILE") {
            let written = tokens[2..].join(" ").replace('\\', "/");
            current = written.to_ascii_lowercase();
            if name.is_empty() {
                name = tokens[2..].join(" ");
            }
            order.push(current.clone());
            sections.insert(current.clone(), Section { name: written, lines: Vec::new(), part: None });
            continue;
        }
        let section = sections.entry(current.clone()).or_insert_with(|| {
            order.push(current.clone());
            Section { name: current.clone(), lines: Vec::new(), part: None }
        });
        section.lines.push(line.to_owned());
    }
    finish(&mut data, &mut images);
    // The first section is the model, whatever it looks like: a part file
    // opened on its own is still the thing being opened.
    for key in order.iter().skip(1) {
        if let Some(section) = sections.get_mut(key) {
            section.part = Section::library_folder(&section.name, &section.lines);
        }
    }
    (order, sections, name, images)
}

/// One placement of a file: where, in what colour, as which assembly.
#[derive(Clone, Copy)]
struct Placement {
    transform: Mat4,
    color: u16,
    submodel: usize,
}

/// One thing a step adds, in file order: a part, or a sub-assembly whose
/// last step's parts are filled in once it has been built.
enum Item {
    Part(ImportedPart),
    Built(usize),
}

struct Walker<'a> {
    sections: &'a HashMap<String, Section>,
    out: &'a mut Imported,
    /// The step the next closed step becomes.
    next_step: usize,
    /// How many more parts and submodel placements may be made; see
    /// [`crate::limits::PARTS`]. Depth alone does not bound a file: eight
    /// levels of a submodel placing the next eight times is sixteen
    /// million parts.
    budget: usize,
    /// Whether the budget ran out, and the rest of the file was not read.
    over: bool,
    /// Inside an LDCad shape, whose parts are one flexible part already:
    /// no run of segments is looked for in it.
    in_shape: bool,
}

/// An LSynth block being read: its flexible part for each placement, and
/// whether the segments LSynth generated have begun.
struct Synth {
    blocks: Vec<usize>,
    generated: bool,
}

/// A run of segments being read: what they are, and for each line, the
/// line and the item each placement made of it.
#[derive(Default)]
struct Run {
    family: Option<(&'static str, litor_model::FlexKind)>,
    lines: Vec<(String, Vec<usize>)>,
}

impl Walker<'_> {
    /// Spend one of the budget, or say it has run out.
    fn spend(&mut self) -> bool {
        match self.budget.checked_sub(1) {
            Some(left) => {
                self.budget = left;
                true
            }
            None => {
                self.over = true;
                false
            }
        }
    }

    /// Give these parts the next step of the build.
    fn close(&mut self, pending: Vec<ImportedPart>) {
        let step = self.next_step;
        self.next_step += 1;
        self.out.parts.extend(pending.into_iter().map(|p| ImportedPart { step, ..p }));
    }

    /// Build a submodel, placed these ways: each of its steps but the last
    /// becomes a step of the build, and the last one's parts are handed back
    /// for the step that placed it.
    fn submodel(&mut self, key: &str, placements: &[Placement], depth: usize) -> Vec<ImportedPart> {
        if depth > MAX_DEPTH {
            self.out.skipped.push(format!("{key}: submodels nested more than {MAX_DEPTH} deep"));
            return Vec::new();
        }
        let Some(section) = self.sections.get(key) else {
            self.out.skipped.push(format!("{key}: no such submodel"));
            return Vec::new();
        };
        // A step a submodel declares and places nothing in is a step of
        // nothing — Studio closes every file with one — and the same empty
        // step repeated for every placement would bury the build in them.
        let steps: Vec<&[String]> = section.steps().into_iter().filter(|s| places_anything(s)).collect();
        let Some((last, before)) = steps.split_last() else { return Vec::new() };
        let shape = !self.in_shape && section.lines.iter().any(|l| crate::flex::is_ldcad_shape(l));
        let (from, was) = (self.out.parts.len(), self.in_shape);
        self.in_shape |= shape;
        for lines in before {
            let pending = self.step(lines, placements, depth);
            self.close(pending);
        }
        let mut pending = self.step(last, placements, depth);
        self.in_shape = was;
        if shape {
            self.shape(&section.name, &section.lines, placements, from, &mut pending);
        }
        pending
    }

    /// An LDCad shape's parts, placed these ways: one flexible part for each
    /// placement, made of the parts the shape placed — those closed into
    /// steps since `from`, and `pending`.
    fn shape(&mut self, name: &str, lines: &[String], placements: &[Placement], from: usize, pending: &mut [ImportedPart]) {
        let lengths: Vec<&String> =
            lines.iter().filter(|l| l.to_ascii_uppercase().contains("!LDCAD PATH_LENGTH")).collect();
        let element = match lengths.as_slice() {
            [one] => crate::flex::ldcad_value(one, "partName").map(|n| designation(&n.replace('\\', "/"))),
            _ => None,
        };
        let stem = name.rsplit('/').next().unwrap_or(name);
        let stem = stem.strip_suffix(".ldr").or_else(|| stem.strip_suffix(".dat")).unwrap_or(stem).to_owned();
        self.out.flex_notes.push(FlexNote::Shape { name: stem.clone() });
        let out = &mut *self.out;
        for placement in placements {
            let block = out.flexibles.len();
            let mut flex = ImportedFlexible {
                name: stem.clone(),
                kind: litor_model::FlexKind::Hose,
                synth: false,
                color: placement.color,
                lines: Vec::new(),
                controls: Vec::new(),
                element: element.clone(),
            };
            let closed = out.parts[from..].iter_mut();
            for part in closed.chain(pending.iter_mut()).filter(|p| p.submodel == placement.submodel) {
                part.flexible = Some(FlexPart { block, line: flex.lines.len(), member: true });
                flex.lines.push(FlexLine::Part(crate::write::part_text(part)));
            }
            out.flexibles.push(flex);
        }
    }

    /// The same text on every placement's flexible part, moved by each.
    fn flex_text(&mut self, blocks: &[usize], line: &str, placements: &[Placement]) {
        for (block, placement) in blocks.iter().zip(placements) {
            let text = crate::flex::moved_text(line.trim_end(), &placement.transform, placement.color);
            self.out.flexibles[*block].lines.push(FlexLine::Text(text));
        }
    }

    /// A control point on every placement's flexible part.
    fn flex_control(&mut self, blocks: &[usize], line: &str, placements: &[Placement]) {
        let tokens: Vec<&str> = line.split_whitespace().collect();
        let Some((_, m, _)) = (tokens.len() >= 15).then(|| reference(&tokens)).flatten() else { return };
        for (block, placement) in blocks.iter().zip(placements) {
            self.out.flexibles[*block].controls.push(columns(placement.transform * m));
        }
    }

    /// End a run of segments: two or more make a flexible part for each
    /// placement, and the items made of its lines are pieces of it.
    fn close_run(&mut self, run: &mut Run, items: &mut [Item], placements: &[Placement]) {
        let run = std::mem::take(run);
        if let ([(line, made)], Some(_)) = (run.lines.as_slice(), run.family)
            && !made.is_empty()
        {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            let designation = designation(&tokens[14..].join(" ").replace('\\', "/"));
            let count = made.len();
            match self.out.flex_notes.iter_mut().find_map(|n| match n {
                FlexNote::Lone { designation: d, count } if *d == designation => Some(count),
                _ => None,
            }) {
                Some(n) => *n += count,
                None => self.out.flex_notes.push(FlexNote::Lone { designation, count }),
            }
        }
        let Some((name, kind)) = run.family.filter(|_| run.lines.len() >= 2) else { return };
        for (index, placement) in placements.iter().enumerate() {
            let block = self.out.flexibles.len();
            let mut color = None;
            let mut lines = Vec::with_capacity(run.lines.len());
            for (at, (line, made)) in run.lines.iter().enumerate() {
                lines.push(FlexLine::Part(moved_line(line, &placement.transform, placement.color)));
                if let Some(Item::Part(part)) = made.get(index).and_then(|i| items.get_mut(*i)) {
                    color.get_or_insert(part.color);
                    part.flexible = Some(FlexPart { block, line: at, member: true });
                }
            }
            self.out.flexibles.push(ImportedFlexible {
                name: name.to_owned(),
                kind,
                synth: false,
                color: color.unwrap_or(placement.color),
                lines,
                controls: Vec::new(),
                element: None,
            });
        }
    }

    /// What one step of a file adds, for every placement of that file. The
    /// sub-assemblies it places are built first, their earlier steps closed
    /// on the way.
    fn step(&mut self, lines: &[String], placements: &[Placement], depth: usize) -> Vec<ImportedPart> {
        let mut items: Vec<Item> = Vec::new();
        // The files this step places, each with every placement of it.
        let mut built: Vec<(String, Vec<Placement>)> = Vec::new();
        // `START` … `FALLBACK` … `END`, or `NEXT` for one line. Lines before
        // `FALLBACK` are drawn with the texture by a program that can, and
        // plain by one that cannot; the parts after it are the plain
        // stand-ins only the second draws. Litor is the second: both come in
        // as parts, and the texture is kept beside them — one per placement
        // of this file, by index into `out.textures`.
        let (mut block, mut fallback, mut next) = (false, false, false);
        let mut blocks: Vec<usize> = Vec::new();
        let mut nexts: Vec<usize> = Vec::new();
        // The LSynth block open, and the run of segments being read; see
        // `crate::flex`.
        let mut synth: Option<Synth> = None;
        let mut run = Run::default();

        for line in lines {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            // Whether this line's part is a piece of the open LSynth block,
            // and if so a segment of it or a part it is built round.
            let mut piece: Option<bool> = None;
            let reference_to = (tokens.first() == Some(&"1") && tokens.len() >= 15).then(|| tokens[14..].join(" "));
            if let Some(open) = &mut synth {
                let word = crate::flex::synth_word(&tokens);
                let open_blocks = open.blocks.clone();
                match word.as_deref() {
                    Some("END") => {
                        self.flex_text(&open_blocks, line, placements);
                        synth = None;
                        continue;
                    }
                    Some("SYNTHESIZED") => {
                        open.generated = tokens.get(3).is_some_and(|t| t.eq_ignore_ascii_case("BEGIN"));
                        self.flex_text(&open_blocks, line, placements);
                        continue;
                    }
                    _ => {}
                }
                let generated = open.generated;
                match &reference_to {
                    Some(name) if generated || !crate::flex::is_lsynth_constraint(name) => {
                        let key = name.replace('\\', "/").to_ascii_lowercase();
                        // A submodel inside a block is placed as any other:
                        // it is no piece of it.
                        if !self.sections.get(&key).is_some_and(|s| s.part.is_none()) {
                            piece = Some(generated);
                        }
                    }
                    Some(_) => {
                        self.flex_control(&open_blocks, line, placements);
                        self.flex_text(&open_blocks, line, placements);
                        continue;
                    }
                    None => {
                        if let Some((_, part)) = crate::flex::behind_meta(line) {
                            self.flex_control(&open_blocks, part, placements);
                        }
                        self.flex_text(&open_blocks, line, placements);
                        continue;
                    }
                }
            } else if crate::flex::synth_word(&tokens).as_deref() == Some("BEGIN")
                && tokens.get(3).is_some_and(|t| !t.eq_ignore_ascii_case("DEFINE"))
            {
                self.close_run(&mut run, &mut items, placements);
                let name = tokens[3].to_owned();
                let written = tokens.get(4).and_then(|c| c.parse::<u16>().ok()).unwrap_or(INHERIT);
                let mut opened = Vec::with_capacity(placements.len());
                for placement in placements {
                    opened.push(self.out.flexibles.len());
                    self.out.flexibles.push(ImportedFlexible {
                        name: name.clone(),
                        kind: crate::flex::synth_kind(&name),
                        synth: true,
                        color: if written == INHERIT { placement.color } else { written },
                        lines: vec![FlexLine::Text(line.trim_end().to_owned())],
                        controls: Vec::new(),
                        element: None,
                    });
                }
                synth = Some(Synth { blocks: opened, generated: false });
                continue;
            }
            // A run of segments goes on while the lines are segments of one
            // kind; anything else ends it.
            let segment = (synth.is_none() && !self.in_shape)
                .then(|| reference_to.as_deref().and_then(crate::flex::segment))
                .flatten();
            let goes_on = segment.is_some() && segment.map(|s| s.0) == run.family.map(|f| f.0);
            if !goes_on && !tokens.is_empty() {
                self.close_run(&mut run, &mut items, placements);
            }
            let mut made: Vec<usize> = Vec::new();
            match (tokens.first().copied(), tokens.get(1).copied()) {
                (Some("0"), Some("!TEXMAP")) => {
                    let word = tokens.get(2).map(|t| t.to_ascii_uppercase());
                    match word.as_deref() {
                        Some(opens @ ("START" | "NEXT")) => {
                            let map = TexMap::parse(tokens.get(3..).unwrap_or_default());
                            let made: Vec<usize> = map
                                .map(|map| {
                                    placements
                                        .iter()
                                        .map(|p| {
                                            self.out.textures.push(ImportedTexture {
                                                next: opens == "NEXT",
                                                map: map.moved(&p.transform),
                                                lines: Vec::new(),
                                            });
                                            self.out.textures.len() - 1
                                        })
                                        .collect()
                                })
                                .unwrap_or_default();
                            if opens == "START" {
                                (block, fallback, blocks) = (true, false, made);
                            } else {
                                (next, nexts) = (true, made);
                            }
                        }
                        Some("FALLBACK") => fallback = true,
                        Some("END") => (block, fallback, blocks) = (false, false, Vec::new()),
                        _ => {}
                    }
                    continue;
                }
                (Some("0"), Some("!:")) => {
                    self.out.textured.lines += placements.len();
                    let body = line.trim_start().strip_prefix('0').map(str::trim_start).and_then(|l| l.strip_prefix("!:"));
                    if let Some(body) = body.filter(|_| block && !fallback) {
                        for (placement, at) in placements.iter().zip(&blocks) {
                            self.out.textures[*at].lines.push(moved_line(body, &placement.transform, placement.color));
                        }
                    }
                    continue;
                }
                _ => {}
            }
            if tokens.first().is_none_or(|t| *t == "0") {
                continue;
            }
            // A line that draws something is the line a `NEXT` was for,
            // whatever it draws.
            let after_next = std::mem::take(&mut next).then(|| std::mem::take(&mut nexts));
            if tokens.first() != Some(&"1") {
                continue;
            }
            let under: Option<(&[usize], bool)> = match &after_next {
                Some(nexts) => Some((nexts, false)),
                None if block => Some((&blocks, fallback)),
                None => None,
            };
            if after_next.is_some() || (block && !fallback) {
                self.out.textured.parts += placements.len();
            }
            // A short line is malformed too, and saying so beats dropping
            // it: a file that half-loads with no complaint is worse than one
            // that says which lines it could not read.
            let parsed = (tokens.len() >= 15).then(|| reference(&tokens)).flatten();
            let Some((child_color, child_transform, child_name)) = parsed else {
                self.out.skipped.push(format!("malformed reference: {line}"));
                continue;
            };
            let key = child_name.to_ascii_lowercase();
            // A part the file carries is a part like any other; it is in
            // `part_files` for the catalog to read.
            let is_submodel = self.sections.get(&key).is_some_and(|s| s.part.is_none());
            for (index, placement) in placements.iter().enumerate() {
                if !self.spend() {
                    break;
                }
                // 16 means the colour the caller asked for; so does a colour
                // this build has no code for, since the alternative is to
                // throw the part away over its paint.
                let resolved = match u16::try_from(child_color) {
                    Ok(code) if code == INHERIT => placement.color,
                    Ok(code) => code,
                    Err(_) => {
                        if !self.out.unknown_colors.contains(&child_color) {
                            self.out.unknown_colors.push(child_color);
                        }
                        placement.color
                    }
                };
                let accumulated = placement.transform * child_transform;

                if is_submodel {
                    // A placement, not a file: the same wing placed twice
                    // becomes two assemblies.
                    let child = self.out.submodels.len();
                    self.out.submodels.push(ImportedSubmodel {
                        name: child_name.trim_end_matches(".ldr").to_owned(),
                        parent: Some(placement.submodel),
                    });
                    let at = match built.iter().position(|(k, _)| *k == key) {
                        Some(at) => at,
                        None => {
                            items.push(Item::Built(built.len()));
                            built.push((key.clone(), Vec::new()));
                            built.len() - 1
                        }
                    };
                    built[at].1.push(Placement { transform: accumulated, color: resolved, submodel: child });
                } else {
                    let flexible = match (piece, &synth) {
                        (Some(member), Some(open)) => open.blocks.get(index).map(|block| {
                            let lines = &mut self.out.flexibles[*block].lines;
                            lines.push(FlexLine::Part(moved_line(line, &placement.transform, placement.color)));
                            FlexPart { block: *block, line: lines.len() - 1, member }
                        }),
                        _ => None,
                    };
                    if segment.is_some() {
                        made.push(items.len());
                    }
                    items.push(Item::Part(ImportedPart {
                        designation: designation(&child_name),
                        color: resolved,
                        transform: columns(accumulated),
                        step: 0,
                        submodel: placement.submodel,
                        texture: under.and_then(|(blocks, fallback)| {
                            blocks.get(index).map(|block| TexturePart { block: *block, fallback })
                        }),
                        flexible,
                    }));
                }
            }
            if let Some(family) = segment.filter(|_| !is_submodel) {
                run.family = Some(family);
                run.lines.push((line.trim().to_owned(), made));
            }
        }
        self.close_run(&mut run, &mut items, placements);
        if let Some(open) = synth {
            // Never closed: the parts in it come in as they are, and what
            // only it had is said to be gone.
            let first = open.blocks.first().copied().unwrap_or(self.out.flexibles.len());
            let name = self.out.flexibles.get(first).map_or_else(String::new, |f| f.name.clone());
            self.out.flexibles.truncate(first);
            for item in &mut items {
                if let Item::Part(part) = item
                    && part.flexible.is_some_and(|f| f.block >= first)
                {
                    part.flexible = None;
                }
            }
            self.out.flex_notes.push(FlexNote::Unclosed { name });
        }

        let mut finished: Vec<Vec<ImportedPart>> = built
            .iter()
            .map(|(key, placements)| self.submodel(key, placements, depth + 1))
            .collect();
        let mut pending = Vec::new();
        for item in items {
            match item {
                Item::Part(part) => pending.push(part),
                Item::Built(at) => pending.append(&mut finished[at]),
            }
        }
        pending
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

    /// A wing built in three steps — the last a Studio-style empty one — and
    /// placed in the main model's second step, beside a brick of its own.
    const WING_IN_STEPS: &str = "\
0 FILE main.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 16 0 -24 0 1 0 0 0 1 0 0 0 1 wing.ldr
1 4 100 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 4 0 -48 0 1 0 0 0 1 0 0 0 1 3001.dat
0 NOFILE
0 FILE wing.ldr
1 1 0 0 0 1 0 0 0 1 0 0 0 1 3023.dat
0 STEP
1 1 20 0 0 1 0 0 0 1 0 0 0 1 3023.dat
0 ROTSTEP 0 45 0 ABS
1 1 40 0 0 1 0 0 0 1 0 0 0 1 3024.dat
0 STEP
0 NOFILE";

    fn steps_of(m: &Imported, designation: &str) -> Vec<usize> {
        m.parts.iter().filter(|p| p.designation == designation).map(|p| p.step).collect()
    }

    #[test]
    fn a_submodels_own_steps_come_before_the_step_that_places_it() {
        // The builder makes the wing first, a step at a time, and its last
        // step is the one the model attaches it in.
        let m = from_ldr(WING_IN_STEPS);
        assert!(m.skipped.is_empty(), "{:?}", m.skipped);
        assert_eq!(m.steps, 5, "three of the model's, two of the wing's before its last");
        assert_eq!(steps_of(&m, "3023"), vec![1, 2], "the wing's first two steps, in order");
        assert_eq!(steps_of(&m, "3024"), vec![3], "the wing's last step is the one placing it");
        assert_eq!(steps_of(&m, "3001"), vec![0, 3, 4]);
        // Still the wing's parts, wherever they were built.
        assert!(m.parts.iter().filter(|p| p.designation != "3001").all(|p| p.submodel == 1));
    }

    #[test]
    fn a_submodels_empty_closing_step_adds_nothing() {
        // Studio ends every file with `0 STEP`. The model's own trailing one
        // is a step of the build, as it always was; a submodel's is not,
        // since it would come back once for every placement.
        let m = from_ldr(WING_IN_STEPS);
        let per_step = |s: usize| m.parts.iter().filter(|p| p.step == s).count();
        assert_eq!((0..m.steps).map(per_step).collect::<Vec<_>>(), vec![1, 1, 1, 2, 1]);
    }

    #[test]
    fn a_submodel_placed_twice_in_one_step_is_built_once() {
        // Two wings in one step are one wing built twice over — instructions
        // show its steps once with a "x2" — so both copies share its steps
        // rather than repeating them. They are still two assemblies.
        let text = WING_IN_STEPS.replace(
            "1 4 100 0 0 1 0 0 0 1 0 0 0 1 3001.dat",
            "1 4 100 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 16 0 -24 100 1 0 0 0 1 0 0 0 1 wing.ldr",
        );
        let m = from_ldr(&text);
        assert_eq!(m.steps, 5, "no more steps than one wing takes");
        assert_eq!(steps_of(&m, "3023"), vec![1, 1, 2, 2]);
        assert_eq!(steps_of(&m, "3024"), vec![3, 3]);
        assert_eq!(m.submodels.len(), 3, "the model and two wings");
        let wings: std::collections::HashSet<usize> =
            m.parts.iter().filter(|p| p.designation == "3024").map(|p| p.submodel).collect();
        assert_eq!(wings.len(), 2, "each copy's parts in its own assembly");
    }

    #[test]
    fn nested_submodels_are_built_inside_out() {
        // The tip is built before the wing it goes on, and the wing before
        // the model: each sub-assembly's steps come ahead of its parent's.
        let text = "\
0 FILE main.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 FILE wing.ldr
1 1 0 0 0 1 0 0 0 1 0 0 0 1 3023.dat
0 STEP
1 16 0 -8 0 1 0 0 0 1 0 0 0 1 tip.ldr
0 FILE tip.ldr
1 2 0 0 0 1 0 0 0 1 0 0 0 1 3024.dat
0 STEP
1 2 0 -8 0 1 0 0 0 1 0 0 0 1 3070b.dat";
        let m = from_ldr(text);
        assert_eq!(m.steps, 3);
        assert_eq!(steps_of(&m, "3023"), vec![0]);
        assert_eq!(steps_of(&m, "3024"), vec![1]);
        assert_eq!(steps_of(&m, "3070b"), vec![2], "the tip's last step, the wing's, the model's: one step");
    }

    #[test]
    fn a_part_the_file_carries_is_a_part_not_a_submodel() {
        // An MPD can hold its model's unofficial parts. Walked as submodels,
        // their primitives came out as parts no catalog has; they are parts,
        // for the catalog to read from `part_files`.
        let text = "\
0 FILE main.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 mine.dat
1 4 40 0 0 1 0 0 0 1 0 0 0 1 loose.dat
0 NOFILE
0 FILE mine.dat
0 My Part
0 Name: mine.dat
0 !LDRAW_ORG Unofficial_Part
1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\mine s01.dat
1 16 0 0 0 1 0 0 0 1 0 0 0 1 stud.dat
0 NOFILE
0 FILE s\\mine s01.dat
0 ~My Part Sub
0 !LDRAW_ORG Unofficial_Subpart
4 16 0 0 0 1 0 0 1 0 1 0 0 1
0 NOFILE
0 FILE loose.dat
0 No header at all
3 16 0 0 0 1 0 0 0 0 1";
        let m = from_ldr(text);
        assert_eq!(m.submodels.len(), 1, "no submodels: {:?}", m.submodels);
        let parts: Vec<&str> = m.parts.iter().map(|p| p.designation.as_str()).collect();
        assert_eq!(parts, vec!["mine", "loose"], "not stud, not the subpart's quad");
        let files: Vec<&str> = m.part_files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(files, vec!["parts/mine.dat", "p/s/mine s01.dat", "parts/loose.dat"]);
        assert!(m.part_files[0].1.contains("!LDRAW_ORG Unofficial_Part"));
    }

    #[test]
    fn a_model_section_named_like_a_part_is_still_a_submodel() {
        let text = "\
0 FILE main.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 wing.dat
0 FILE wing.dat
0 !LDRAW_ORG Unofficial_Model
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3023.dat";
        let m = from_ldr(text);
        assert_eq!(m.submodels.len(), 2);
        assert_eq!(m.parts[0].designation, "3023");
        assert!(m.part_files.is_empty());
    }

    #[test]
    fn a_texture_is_counted_and_its_fallback_comes_in() {
        let text = "\
0 !TEXMAP NEXT PLANAR 0 0 0 20 0 0 0 0 20 logo.png
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP START PLANAR 0 0 0 20 0 0 0 0 20 logo.png
0 !: 1 4 40 0 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP FALLBACK
1 4 40 0 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP END
1 4 80 0 0 1 0 0 0 1 0 0 0 1 3068b.dat";
        let m = from_ldr(text);
        assert_eq!(m.parts.len(), 3, "the plain stand-in comes in; the texture-only line does not");
        assert_eq!(m.textured, Textured { parts: 1, lines: 1 });
        assert_eq!(from_ldr(SIMPLE).textured, Textured::default());
    }

    #[test]
    fn a_texture_is_kept_with_the_parts_it_covers() {
        let text = "\
0 !TEXMAP NEXT PLANAR 0 0 0 20 0 0 0 0 20 logo.png
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP START CYLINDRICAL 0 0 0 0 -8 0 20 0 0 90 \"my logo.png\" GLOSSMAP shine.png
0 !: 3 16 0 0 0 20 0 0 0 0 20 0.5 0.5
0 !TEXMAP FALLBACK
1 4 40 0 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP END
1 4 80 0 0 1 0 0 0 1 0 0 0 1 3068b.dat";
        let m = from_ldr(text);
        assert_eq!(m.textures.len(), 2);
        let (next, block) = (&m.textures[0], &m.textures[1]);
        assert!(next.next && !block.next);
        assert_eq!(next.map.method, "PLANAR");
        assert_eq!(next.map.points, [[0.0; 3], [20.0, 0.0, 0.0], [0.0, 0.0, 20.0]]);
        assert_eq!(next.map.image, "logo.png");
        assert_eq!((block.map.image.as_str(), block.map.gloss.as_deref()), ("my logo.png", Some("shine.png")));
        assert_eq!(block.map.angles, vec![90.0]);
        assert_eq!(block.lines, vec!["3 16 0 0 0 20 0 0 0 0 20 0.5 0.5"], "kept as written");
        let tags: Vec<Option<TexturePart>> = m.parts.iter().map(|p| p.texture).collect();
        assert_eq!(
            tags,
            vec![
                Some(TexturePart { block: 0, fallback: false }),
                Some(TexturePart { block: 1, fallback: true }),
                None
            ]
        );
        // Written back as it was read.
        assert_eq!(TexMap::parse(&block.map.words().split_whitespace().collect::<Vec<_>>()).as_ref(), Some(&block.map));
    }

    #[test]
    fn a_texture_in_a_submodel_moves_with_each_placement() {
        let text = "\
0 FILE main.ldr
1 2 100 0 0 1 0 0 0 1 0 0 0 1 badge.ldr
1 2 0 0 50 0 0 1 0 1 0 -1 0 0 badge.ldr
0 FILE badge.ldr
0 !TEXMAP START PLANAR 0 0 0 20 0 0 0 0 20 logo.png
0 !: 1 16 0 -8 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP FALLBACK
1 16 0 -8 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 !TEXMAP END";
        let m = from_ldr(text);
        assert_eq!(m.textures.len(), 2, "one per placement");
        assert_eq!(m.textures[0].map.points[1], [120.0, 0.0, 0.0]);
        assert_eq!(m.textures[0].lines, vec!["1 2 100 -8 0 1 0 0 0 1 0 0 0 1 3068b.dat"], "placed and coloured as its part");
        // Turned a quarter about Y: the image's x axis now runs along -z.
        assert_eq!(m.textures[1].map.points[1], [0.0, 0.0, 30.0]);
        assert_eq!(m.parts[1].texture, Some(TexturePart { block: 1, fallback: true }));
    }

    #[test]
    fn an_mpds_data_section_is_an_image_and_not_part_of_any_model() {
        let text = "\
0 FILE main.ldr
0 !TEXMAP NEXT PLANAR 0 0 0 20 0 0 0 0 20 logo.png
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3068b.dat
0 NOFILE
0 !DATA logo.png
0 !: Zm9v
0 !: YmFy
0 NOFILE
0 FILE wing.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat";
        let m = from_ldr(text);
        assert_eq!(m.images, vec![("logo.png".to_owned(), b"foobar".to_vec())]);
        assert_eq!(m.textured.lines, 0, "the image's lines are not a texture's geometry");
        assert_eq!(m.parts.len(), 1, "the wing is not placed");
        assert!(m.skipped.is_empty(), "{:?}", m.skipped);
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
