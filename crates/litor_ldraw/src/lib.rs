//! LDraw parts library reader.
//!
//! Turns a `.dat`/`.ldr`/`.mpd` file plus the official parts library into a
//! triangle mesh, a colour table and a set of connector candidates. This is
//! step ① of the part data pipeline in `docs/litor_architecture_v0.2.md` §7.2.
//!
//! Three things about the format drive the design:
//!
//! * **LDraw is Y-down**, we are Y-up. The conversion is a mirror, which flips
//!   handedness and therefore winding, so it is folded into the root transform
//!   and carried by the same machinery that handles everything else.
//! * **Winding is declared, not implied.** `BFC INVERTNEXT` appears 21,211
//!   times across 4,080 files in the official library, and a subfile matrix
//!   with a negative determinant flips winding again. Get this wrong and parts
//!   turn inside out — the same failure the procedural studs once had, but at
//!   24,000-part scale.
//! * **Files are shared aggressively.** `p/stud.dat` is referenced by thousands
//!   of parts, so parsed command lists are cached and reused.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use glam::{Mat4, Vec3};

pub mod colors;
pub mod connectors;
pub mod crosses;
pub mod normals;
pub mod receptacles;
pub mod parse;
pub mod release;
mod scan_cache;
pub mod shapes;
pub mod skip;
pub mod sockets;
pub mod texmap;

pub use colors::{ColorGroup, ColorTable, LdrawColor, Material};
pub use connectors::{Connector, ConnectorKind};
pub use normals::Mesh;
pub use parse::{Bfc, Command, ParsedFile, TexMapLine, Winding};

/// LDraw's Y axis points down; ours points up. Mirroring one axis reverses
/// handedness, so this matrix also flips every polygon's winding — which the
/// resolver accounts for by seeding its invert flag from the determinant.
pub const LDRAW_TO_LITOR: Mat4 = Mat4::from_cols(
    glam::Vec4::new(1.0, 0.0, 0.0, 0.0),
    glam::Vec4::new(0.0, -1.0, 0.0, 0.0),
    glam::Vec4::new(0.0, 0.0, 1.0, 0.0),
    glam::Vec4::new(0.0, 0.0, 0.0, 1.0),
);

/// Guards against a reference cycle in a malformed file.
const MAX_DEPTH: u32 = 64;

#[derive(Debug)]
pub enum Error {
    /// The directory does not look like an LDraw library.
    NotALibrary(PathBuf),
    Io(std::io::Error),
    /// A referenced file is not in the library.
    Missing(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NotALibrary(p) => {
                write!(f, "{} has no parts/ and p/ directories", p.display())
            }
            Self::Io(e) => write!(f, "{e}"),
            Self::Missing(name) => write!(f, "'{name}' is not in the library"),
        }
    }
}

impl std::error::Error for Error {}

/// What part of a brick a triangle belongs to, for level of detail.
///
/// The resolver knows this for free: it already classifies the primitives it
/// descends into (§7.2), so a triangle inside `stud.dat` can be labelled as it
/// is emitted. No geometric analysis, no guessing.
///
/// It matters because studs *are* the triangle budget — a 2x4 brick is about
/// 700 triangles of which its body box is twelve.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Detail {
    /// The part's body: always drawn.
    Body,
    /// Studs on an outer surface. Visible, but not from far away.
    Stud,
    /// Underside tubes and other internal structure, hidden in normal use.
    Interior,
}

/// One catalog part, as read from its header alone.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct ScannedPart {
    /// File name, e.g. `3001.dat`.
    pub file: String,
    pub description: String,
    /// The part's `!CATEGORY`, when it declares one.
    pub category: Option<String>,
    /// The part's `!LDRAW_ORG` classification, minus its date suffix —
    /// `Part`, `Shortcut`, `Part Alias`, `Shortcut Physical_Colour` and so on.
    pub kind: Option<String>,
    /// What its `!KEYWORDS` lines say, one entry per comma-separated keyword:
    /// `BrickLink 3062`, `Set 6260`, `Pirates`. What a builder searches by
    /// when the description does not use their word for it.
    pub keywords: Vec<String>,
    /// Other numbers for the same part: the alias files that point at it —
    /// `3065` for the brick it is physically identical to. Aliases are not
    /// listed themselves (see [`Self::is_listable`]), so this is how their
    /// number still finds something.
    pub aliases: Vec<String>,
    /// The update its `!LDRAW_ORG` line says brought this file: `2004-03`.
    /// `None` for an `ORIGINAL`, an unofficial part, or a file that does not
    /// say. The newest of these is what dates a library that ships no
    /// release notes (see [`release`]).
    pub update: Option<release::Update>,
}

/// The part an alias file stands for: the file its one type-1 line names,
/// spelled the way the library's index spells names.
fn alias_target(line: &str) -> Option<String> {
    let mut words = line.split_whitespace();
    if words.next()? != "1" {
        return None;
    }
    // Colour, three of position and nine of rotation, then the file.
    let file = words.nth(13)?;
    Some(parse::normalize_name(file))
}

impl ScannedPart {
    /// Whether this belongs in a part palette.
    ///
    /// The library holds more than the things you build with. `!LDRAW_ORG`
    /// says which is which, and it is the authority — not the `=` and `_`
    /// prefixes on the description, which are only a convention that follows
    /// from it:
    ///
    /// * **Alias** (495 parts) — physically identical to another part, kept
    ///   only so both numbers resolve. Listing both would show the same brick
    ///   twice.
    /// * **Physical_Colour** (506) — a pre-coloured shortcut, such as one
    ///   specific minifigure in one specific set of colours. Colour is picked
    ///   separately here, so these are not palette entries.
    ///
    /// `Shortcut` *is* included: a wheel already fitted to its tyre is a thing
    /// people build with.
    ///
    /// Both signals get a veto. They agree on all but four parts out of twenty
    /// thousand — `4222889e.dat` reads `=Sticker …` yet is classified `Part` —
    /// and where the library contradicts itself, keeping the part is the worse
    /// mistake: it shows up in the palette as a duplicate of one already there.
    pub fn is_listable(&self) -> bool {
        if self.description.starts_with(['=', '_', '~']) {
            return false;
        }
        match &self.kind {
            Some(kind) => !kind.contains("Alias") && !kind.contains("Physical_Colour"),
            // No classification at all; the description has already spoken.
            None => true,
        }
    }

    /// The part's category, following LDraw's own rule.
    ///
    /// An explicit `!CATEGORY` wins; otherwise it is the description's first
    /// word. That fallback is not a guess — it is how the library is defined,
    /// and it is the only thing that classifies the 18,000 parts with no
    /// `!CATEGORY` line at all.
    pub fn category_or_inferred(&self) -> &str {
        if let Some(category) = &self.category {
            return category;
        }
        self.description
            .trim_start_matches(['~', '=', '_'])
            .split_whitespace()
            .next()
            .unwrap_or("Unsorted")
    }
}

/// Geometry straight out of the resolver: triangles, no normals yet.
#[derive(Debug, Clone, Default)]
pub struct RawMesh {
    pub positions: Vec<Vec3>,
    /// Triangle corners, three per face.
    pub indices: Vec<u32>,
    /// Resolved colour code per triangle. Printed parts use more than one.
    pub face_colors: Vec<u16>,
    /// Faces from files that opted out of back-face culling, which the caller
    /// must draw double-sided.
    pub double_sided: Vec<bool>,
    /// Which part of the brick each triangle belongs to.
    pub detail: Vec<Detail>,
    /// Hard edges (line type 2), as endpoint pairs in model space.
    pub edges: Vec<[Vec3; 2]>,
    /// Detail level of each edge.
    pub edge_detail: Vec<Detail>,
    /// The texture each triangle is drawn with: 0 for none, otherwise one
    /// more than its index in [`RawMesh::textures`].
    pub face_textures: Vec<u32>,
    /// The `!TEXMAP`s whose images were found, in the order they were met.
    pub textures: Vec<PlacedTexMap>,
    /// Images a `!TEXMAP` named that are nowhere to be found: the block is
    /// drawn as a program without textures draws it, fallback and all.
    pub missing_textures: Vec<String>,
}

/// A `!TEXMAP` and where it was: `frame` takes a point in the frame of the
/// file it was written in to the mesh's, so a point of the mesh is measured
/// against the projection by taking it back.
#[derive(Debug, Clone, PartialEq)]
pub struct PlacedTexMap {
    pub map: texmap::TexMap,
    pub frame: Mat4,
}

impl RawMesh {
    pub fn triangle_count(&self) -> usize {
        self.indices.len() / 3
    }

    fn push_triangle(
        &mut self,
        v: [Vec3; 3],
        reversed: bool,
        color: u16,
        double_sided: bool,
        detail: Detail,
        texture: u32,
    ) {
        let base = self.positions.len() as u32;
        self.positions.extend_from_slice(&v);
        if reversed {
            self.indices.extend_from_slice(&[base, base + 2, base + 1]);
        } else {
            self.indices.extend_from_slice(&[base, base + 1, base + 2]);
        }
        self.face_colors.push(color);
        self.double_sided.push(double_sided);
        self.detail.push(detail);
        self.face_textures.push(texture);
    }
}

/// What the resolver carries down the reference tree.
#[derive(Debug, Clone, Copy)]
struct Ctx {
    transform: Mat4,
    /// Accumulated winding reversal from `INVERTNEXT` and negative determinants.
    invert: bool,
    /// Colour substituted for code 16.
    color: u16,
    depth: u32,
    /// Which part of the brick we are inside.
    detail: Detail,
    /// Faces point inward: an odd number of `INVERTNEXT`s above. Not the
    /// winding flag above, which mirrors fold into as well.
    inward: bool,
    /// Which named primitive, if any, this is inside. See [`shapes::Within`].
    within: shapes::Within,
    /// Inside a round primitive already recorded: `4-4cylo.dat` is
    /// `4-4cyli.dat` and its edges, and counting both doubles the turn.
    in_round: bool,
    /// The texture laid over what is drawn here, as
    /// [`RawMesh::face_textures`] counts: a subfile under a `!TEXMAP` is
    /// under it too, unless it has one of its own.
    texture: u32,
    /// The outermost named connector this is inside, if any: what is named
    /// inside it is a piece of it, not another one. See
    /// [`connectors::counts_inside`].
    connector: Option<ConnectorKind>,
}

/// What a referenced primitive is, read off its description.
#[derive(Debug, Clone, Copy)]
struct Primitive {
    /// The connector it is, if it is one.
    kind: Option<ConnectorKind>,
    /// How many of it: a pin two halves long is two.
    halves: usize,
    /// A click hinge half: `Some(true)` for the dual finger.
    click: Option<bool>,
    /// A finger hinge half: `Some(true)` for the three fingers.
    fingers: Option<bool>,
}

/// One `!TEXMAP START` open in the file being read.
#[derive(Debug, Clone, Copy)]
struct OpenTexture {
    /// As [`Ctx::texture`]; `None` for one whose image is not to be had,
    /// which is drawn as a program without textures draws it.
    texture: Option<u32>,
    /// Past its `FALLBACK`.
    fallback: bool,
}

/// An opened LDraw parts library.
pub struct Library {
    root: PathBuf,
    /// Further roots searched only for names the primary root does not have.
    extras: Vec<PathBuf>,
    /// Every `parts/` directory, primary first — what tells a top-level part
    /// from a primitive or a subpart.
    parts_dirs: Vec<PathBuf>,
    /// Lower-cased relative name → path, searched parts/ then p/ then models/.
    index: HashMap<String, PathBuf>,
    /// A hash of every file the index walk saw, which is what decides whether
    /// a stored scan still describes this library. See the `scan_cache`
    /// module.
    fingerprint: scan_cache::Fingerprint,
    cache: Mutex<HashMap<String, Arc<ParsedFile>>>,
    colors: ColorTable,
    /// Files a model brought with it rather than found on disk — a Studio
    /// archive's custom parts — by the same lower-cased name the index uses.
    /// Searched after every root, so they can add parts and never replace
    /// one. See [`Library::with_files`].
    memory: HashMap<String, Arc<str>>,
    /// Which of those are parts rather than subparts or primitives.
    memory_parts: HashSet<String>,
    /// Images a model brought with it for its textures, by
    /// [`texture_key`]. Searched before the folders, since a model's own
    /// image is the one its texture was drawn with.
    images: HashMap<String, Arc<[u8]>>,
    /// Where each texture image asked for was found, or that it was not.
    image_paths: Mutex<HashMap<String, Option<PathBuf>>>,
}

/// The most of an image file a texture reads. The library's own are a few
/// hundred kilobytes; this is for a file that says it is something else.
pub const MAX_TEXTURE_FILE_BYTES: u64 = 32 * 1024 * 1024;

/// An image's name as texture names are compared: lower-cased, slashes
/// forward, and without the `textures/` folder every search path keeps
/// them in.
pub fn texture_key(name: &str) -> String {
    let lower = name.trim().replace('\\', "/").to_lowercase();
    lower.strip_prefix("textures/").unwrap_or(&lower).to_owned()
}

impl Library {
    /// Open a library rooted at a directory containing `parts/` and `p/`.
    ///
    /// Builds a case-insensitive name index up front: references are authored
    /// on Windows and their case does not reliably match what is on disk, and
    /// a single directory walk is far cheaper than probing per lookup.
    pub fn open(root: impl AsRef<Path>) -> Result<Self, Error> {
        Self::open_with(root, &[] as &[PathBuf])
    }

    /// Open a library, falling back to further roots for names it lacks.
    ///
    /// The official library is not the whole of LDraw. Parts live on the Parts
    /// Tracker for years before they are certified, and a program that ships
    /// its own copy — Studio does — has them long before `assets/ldraw` does.
    /// A model naming one of those is not a model with a broken reference; it
    /// is a model this library has not caught up with.
    ///
    /// **The primary root always wins.** An extra root only supplies names the
    /// primary does not have, so an unofficial draft can never displace the
    /// certified part of the same number, and removing an extra root can only
    /// ever take parts away, never change the ones that were already there.
    ///
    /// Colours come from the primary root alone, for the same reason.
    pub fn open_with(
        root: impl AsRef<Path>,
        extras: &[impl AsRef<Path>],
    ) -> Result<Self, Error> {
        let root = root.as_ref().to_path_buf();
        if !root.join("parts").is_dir() || !root.join("p").is_dir() {
            return Err(Error::NotALibrary(root));
        }

        let mut index = HashMap::new();
        let mut parts_dirs = Vec::new();
        let mut kept: Vec<PathBuf> = Vec::new();
        let mut fingerprint = scan_cache::Fingerprint::default();

        // Order is everything here: the first insert of a name wins, so the
        // primary root is indexed before any extra, and within a root parts/
        // beats p/ — LDraw's own documented search order.
        let mut roots = vec![root.clone()];
        for extra in extras {
            let extra = extra.as_ref().to_path_buf();
            // Silently skipping a root that is not a library is the right
            // failure: an extra is a bonus, and a stale path in a setting
            // must not stop the editor from opening.
            if extra != root && extra.join("parts").is_dir() {
                kept.push(extra.clone());
                roots.push(extra);
            }
        }

        for (n, base_root) in roots.iter().enumerate() {
            fingerprint.add_root(n, base_root);
            for dir in ["parts", "p", "models"] {
                let base = base_root.join(dir);
                if !base.is_dir() {
                    continue;
                }
                if dir == "parts" {
                    parts_dirs.push(base.clone());
                }
                collect(&base, &base, &mut index, &mut fingerprint)?;
            }
        }

        let colors = match std::fs::read_to_string(root.join("LDConfig.ldr")) {
            Ok(text) => ColorTable::parse(&text),
            Err(_) => ColorTable::fallback(),
        };

        Ok(Self {
            root,
            extras: kept,
            parts_dirs,
            index,
            fingerprint,
            cache: Mutex::new(HashMap::new()),
            colors,
            memory: HashMap::new(),
            memory_parts: HashSet::new(),
            images: HashMap::new(),
            image_paths: Mutex::new(HashMap::new()),
        })
    }

    /// This library, and these files besides: each a path as a model's own
    /// parts folder lays it out (`parts/x.dat`, `parts/s/x.dat`, `p/x.dat`,
    /// or a bare `x.dat`, which is a part) with its text.
    ///
    /// The same rule as an extra root: a name the library already has keeps
    /// the library's file, so a part a model carries can fill a hole and
    /// never change a part that was there. What it does add comes back as
    /// headers, for a catalog to list.
    ///
    /// The files [`Library::with_files`] added, laid out as it reads them:
    /// `parts/x.dat` for a part, `p/…` for anything else under the same
    /// name. Handed to another library's `with_files`, they add the same
    /// parts there. Sorted, so the same files come back the same.
    pub fn carried_files(&self) -> Vec<(String, String)> {
        let mut files: Vec<(String, String)> = self
            .memory
            .iter()
            .map(|(key, text)| {
                let path = if self.memory_parts.contains(key) { format!("parts/{key}") } else { format!("p/{key}") };
                (path, text.to_string())
            })
            .collect();
        files.sort();
        files
    }

    /// Everything already read is shared with the new library, so this costs
    /// a copy of the name index and nothing is read again.
    pub fn with_files(&self, files: &[(String, String)]) -> (Self, Vec<ScannedPart>) {
        let mut memory = self.memory.clone();
        let mut memory_parts = self.memory_parts.clone();
        let mut added = Vec::new();
        for (path, text) in files {
            let path = path.replace('\\', "/").to_lowercase();
            let path = path.trim_start_matches('/');
            let (key, part) = if let Some(rest) = path.strip_prefix("parts/") {
                (rest, !rest.contains('/'))
            } else if let Some(rest) = path.strip_prefix("p/") {
                (rest, false)
            } else {
                (path, !path.contains('/'))
            };
            let is_ldraw = key.ends_with(".dat") || key.ends_with(".ldr");
            if !is_ldraw || self.index.contains_key(key) || memory.contains_key(key) {
                continue;
            }
            memory.insert(key.to_owned(), Arc::from(text.as_str()));
            if part {
                memory_parts.insert(key.to_owned());
                let header: Vec<String> = text.lines().take(HEADER_LINES).map(str::to_owned).collect();
                if let Some(scanned) = scan_header(key, &header) {
                    added.push(scanned);
                }
            }
        }
        added.sort();
        let cache = self.cache.lock().expect("cache not poisoned").clone();
        let library = Self {
            root: self.root.clone(),
            extras: self.extras.clone(),
            parts_dirs: self.parts_dirs.clone(),
            index: self.index.clone(),
            fingerprint: self.fingerprint,
            cache: Mutex::new(cache),
            colors: self.colors.clone(),
            memory,
            memory_parts,
            images: self.images.clone(),
            image_paths: Mutex::new(self.image_paths.lock().expect("image paths not poisoned").clone()),
        };
        (library, added)
    }

    /// This library, and these texture images besides: a model's own, by the
    /// name its textures give them. As with [`Library::with_files`], what
    /// was read already is shared. An image the model carries comes before
    /// one of the same name in the library's folders.
    pub fn with_images(&self, images: &[(String, Vec<u8>)]) -> Self {
        let mut kept = self.images.clone();
        for (name, bytes) in images {
            if bytes.len() as u64 <= MAX_TEXTURE_FILE_BYTES {
                kept.insert(texture_key(name), Arc::from(bytes.as_slice()));
            }
        }
        Self {
            root: self.root.clone(),
            extras: self.extras.clone(),
            parts_dirs: self.parts_dirs.clone(),
            index: self.index.clone(),
            fingerprint: self.fingerprint,
            cache: Mutex::new(self.cache.lock().expect("cache not poisoned").clone()),
            colors: self.colors.clone(),
            memory: self.memory.clone(),
            memory_parts: self.memory_parts.clone(),
            images: kept,
            image_paths: Mutex::new(self.image_paths.lock().expect("image paths not poisoned").clone()),
        }
    }

    /// The images [`Library::with_images`] added, by their compared name.
    pub fn carried_images(&self) -> Vec<(String, Vec<u8>)> {
        let mut out: Vec<(String, Vec<u8>)> = self.images.iter().map(|(k, v)| (k.clone(), v.to_vec())).collect();
        out.sort();
        out
    }

    /// Whether a texture's image is to be had: one the model carries, or a
    /// file where LDraw looks — `textures/` under `parts/`, `p/` and
    /// `models/` of each root, then those folders themselves.
    pub fn has_texture_image(&self, name: &str) -> bool {
        self.images.contains_key(&texture_key(name)) || self.texture_path(name).is_some()
    }

    /// A texture's image file, as bytes: `None` when there is none, or it
    /// is larger than [`MAX_TEXTURE_FILE_BYTES`] or cannot be read.
    pub fn texture_image(&self, name: &str) -> Option<Arc<[u8]>> {
        if let Some(bytes) = self.images.get(&texture_key(name)) {
            return Some(bytes.clone());
        }
        let path = self.texture_path(name)?;
        if std::fs::metadata(&path).ok()?.len() > MAX_TEXTURE_FILE_BYTES {
            return None;
        }
        std::fs::read(path).ok().map(Arc::from)
    }

    fn texture_path(&self, name: &str) -> Option<PathBuf> {
        let key = texture_key(name);
        if key.is_empty() || key.split('/').any(|p| p == "..") || key.starts_with('/') || key.contains(':') {
            return None;
        }
        if let Some(hit) = self.image_paths.lock().expect("image paths not poisoned").get(&key) {
            return hit.clone();
        }
        let given = name.trim().replace('\\', "/");
        let given = given.strip_prefix("textures/").unwrap_or(&given).to_owned();
        let roots = std::iter::once(&self.root).chain(&self.extras);
        let mut found = None;
        'search: for root in roots {
            for dir in ["parts/textures", "p/textures", "models/textures", "parts", "p", "models"] {
                for file in [&given, &key] {
                    let path = root.join(dir).join(file);
                    if path.is_file() {
                        found = Some(path);
                        break 'search;
                    }
                }
            }
        }
        self.image_paths.lock().expect("image paths not poisoned").insert(key, found.clone());
        found
    }

    /// The further roots that were actually usable, in search order.
    pub fn extra_roots(&self) -> &[PathBuf] {
        &self.extras
    }

    /// Whether a file came from an extra root rather than the primary library.
    pub fn is_unofficial(&self, name: &str) -> bool {
        let key = parse::normalize_name(name);
        match self.index.get(&key) {
            Some(path) => !path.starts_with(&self.root),
            None => self.memory.contains_key(&key),
        }
    }

    /// Whether a part file came from [`Library::with_files`] — a model's own
    /// parts — rather than from a library folder.
    pub fn is_carried(&self, name: &str) -> bool {
        let key = parse::normalize_name(name);
        !self.index.contains_key(&key) && self.memory_parts.contains(&key)
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn colors(&self) -> &ColorTable {
        &self.colors
    }

    /// Number of indexed files, including subparts and primitives.
    pub fn len(&self) -> usize {
        self.index.len()
    }

    pub fn is_empty(&self) -> bool {
        self.index.is_empty()
    }

    /// Top-level parts, i.e. everything directly under `parts/`.
    pub fn part_names(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .index
            .iter()
            .filter(|(name, path)| !name.contains('/') && self.is_top_level_part(path))
            .map(|(name, _)| name.clone())
            .chain(self.memory_parts.iter().cloned())
            .collect();
        names.sort();
        names
    }

    /// Whether a path sits directly in some root's `parts/`, as opposed to a
    /// primitive or a subpart.
    fn is_top_level_part(&self, path: &Path) -> bool {
        path.parent().is_some_and(|p| self.parts_dirs.iter().any(|d| d == p))
    }

    pub fn contains(&self, name: &str) -> bool {
        let key = parse::normalize_name(name);
        self.index.contains_key(&key) || self.memory.contains_key(&key)
    }

    /// Read and parse one file, caching the result.
    ///
    /// `p/stud.dat` alone is referenced by thousands of parts, so the cache is
    /// what makes loading a model tractable rather than an optimisation.
    pub fn file(&self, name: &str) -> Result<Arc<ParsedFile>, Error> {
        let key = parse::normalize_name(name);
        if let Some(hit) = self.cache.lock().expect("cache not poisoned").get(&key) {
            return Ok(hit.clone());
        }
        let parsed = match self.index.get(&key) {
            Some(path) => Arc::new(parse::parse_file(&read_lossy(path).map_err(Error::Io)?)),
            None => {
                let text = self.memory.get(&key).ok_or_else(|| Error::Missing(key.clone()))?;
                Arc::new(parse::parse_file(text))
            }
        };
        self.cache
            .lock()
            .expect("cache not poisoned")
            .insert(key, parsed.clone());
        Ok(parsed)
    }

    /// The description on a file's first line, e.g. `Brick 2 x 4`.
    pub fn description(&self, name: &str) -> Option<String> {
        self.file(name).ok()?.description.clone()
    }

    /// The part a `~Moved to` redirect points at.
    ///
    /// When a part is renumbered the library leaves a stub behind whose whole
    /// body is a reference to the replacement — 1,160 of them at this writing.
    /// They load fine, but a catalog must not offer them: `6637.dat` reads as
    /// "Tile 2 x 4" in every parts list yet resolves to a fibre-optic element.
    pub fn moved_to(&self, name: &str) -> Option<String> {
        let description = self.description(name)?;
        let target = description.strip_prefix("~Moved to ")?.trim();
        Some(format!("{}.dat", target.to_lowercase()))
    }

    /// The part a stub file stands in for.
    ///
    /// The library keeps two kinds of stub, and they look identical inside: a
    /// header that disowns the file — `~Moved to 3665a` when a part was
    /// renumbered, `=Tile 1 x 2 …` with `!LDRAW_ORG Part Alias` when two
    /// numbers turned out to be the same mould — followed by a body that is
    /// one reference to the real part at the identity.
    ///
    /// Both are kept out of the palette on purpose ([`ScannedPart::is_listable`]),
    /// which is right for a parts browser and wrong for an importer: a model
    /// saved years ago names the old number, and the part it means is sitting
    /// in the library. This is what lets the importer follow it.
    ///
    /// Only a stub answers. A real part with a `~` description — a sticker
    /// sheet, say — has a body of its own and is not a redirect to anywhere.
    pub fn redirect_target(&self, name: &str) -> Option<String> {
        let file = self.file(name).ok()?;
        let description = file.description.as_deref()?;
        if !(description.starts_with("~Moved to") || description.starts_with('=')) {
            return None;
        }
        // One reference and nothing else is what makes it a stub rather than a
        // part that merely has an odd description.
        let mut references = file.commands.iter().filter_map(|c| match c {
            Command::SubFile { name, .. } => Some(name),
            _ => None,
        });
        let target = references.next()?;
        if references.next().is_some() {
            return None;
        }
        Some(target.to_lowercase())
    }

    /// Every catalog part's header, read cheaply.
    ///
    /// Only the first few lines of each file are touched — fully parsing 24,000
    /// parts costs about a minute, whereas this is well under a second, which
    /// is what makes a browser over the whole library practical.
    ///
    /// `!CATEGORY` is optional and mostly absent: 6,143 of 24,735 parts carry
    /// one, and `3001.dat` — the 2 x 4 brick — is not among them. LDraw's rule
    /// for the rest is that the category is the description's first word, which
    /// is [`ScannedPart::category_or_inferred`].
    ///
    /// The result is cached on disk against a fingerprint of the library, so
    /// only the first call in a while pays for it. `LITOR_NO_SCAN_CACHE=1`
    /// turns that off; see the `scan_cache` module for how it is invalidated.
    pub fn scan_parts(&self) -> Vec<ScannedPart> {
        self.scan_all_parts().into_iter().filter(ScannedPart::is_listable).collect()
    }

    /// Every top-level part's header, listable or not — what
    /// [`Library::scan_parts`] chooses from. Only `~Moved to` stubs are left
    /// out, being no part of their own. This is what is cached.
    pub fn scan_all_parts(&self) -> Vec<ScannedPart> {
        if let Some(cached) = scan_cache::load(self.fingerprint) {
            return cached;
        }
        let scanned = self.scan_parts_uncached();
        scan_cache::store(self.fingerprint, &scanned);
        scanned
    }

    /// Read every part header, which is what the cache exists to avoid.
    fn scan_parts_uncached(&self) -> Vec<ScannedPart> {
        use std::io::{BufRead, BufReader};

        let scanned: Vec<(ScannedPart, Option<String>)> = self
            .index
            .iter()
            .filter(|(name, path)| !name.contains('/') && self.is_top_level_part(path))
            .filter_map(|(name, path)| {
                let file = std::fs::File::open(path).ok()?;
                let mut lines = BufReader::new(file).lines().map_while(Result::ok);
                // The header is read once and looked at twice. The description
                // is not always the first line — see `parse::description_in` —
                // so it cannot be taken before the rest is in hand.
                let header: Vec<String> = lines.by_ref().take(HEADER_LINES).collect();
                let part = scan_header(name, &header)?;
                // An alias is one reference to the part it stands for, and
                // nothing else: that line is what ties its number to it. The
                // body is short, but a long history can push the line past
                // the header.
                let target = part
                    .kind
                    .as_deref()
                    .is_some_and(|k| k.contains("Alias"))
                    .then(|| header.iter().cloned().chain(lines.take(200)).find_map(|l| alias_target(&l)))
                    .flatten();
                Some((part, target))
            })
            .collect();

        let mut aliases: Vec<(String, String)> = scanned
            .iter()
            .filter_map(|(p, target)| Some((target.clone()?, p.file.trim_end_matches(".dat").to_owned())))
            .collect();
        let mut out: Vec<ScannedPart> = scanned.into_iter().map(|(p, _)| p).collect();
        out.sort();
        // Each alias number onto the part it stands for, so searching for it
        // finds something; the alias itself stays in the scan, unlisted, for
        // a model file that names it. Sorted, so the same library scans the
        // same.
        aliases.sort();
        for (target, alias) in aliases {
            if let Ok(at) = out.binary_search_by(|p| p.file.as_str().cmp(target.as_str())) {
                out[at].aliases.push(alias);
            }
        }
        out
    }

    /// Parts suitable for a user-facing catalog.
    ///
    /// Delegates to [`Library::scan_parts`], which applies the same rule far
    /// more cheaply — one header read per part instead of a full parse.
    pub fn catalog_names(&self) -> Vec<String> {
        self.scan_parts().into_iter().map(|p| p.file).collect()
    }

    /// Whether a name resolves into `p/`, the primitive directory.
    ///
    /// Connector classification is restricted to primitives: a *part* may well
    /// be described as "Stud ..." without itself being one connector.
    fn is_primitive(&self, key: &str) -> bool {
        self.index
            .get(key)
            .is_some_and(|path| path.starts_with(self.root.join("p")))
    }

    /// Classify a referenced file as a connector, if it is one — and how
    /// many it is, a pin two halves long being two — and as a click hinge
    /// half, if it is one of those.
    fn primitive_kind(&self, key: &str) -> Primitive {
        let none = Primitive { kind: None, halves: 0, click: None, fingers: None };
        if !self.is_primitive(key) {
            return none;
        }
        let Some(file) = self.file(key).ok() else { return none };
        let Some(description) = file.description.as_deref() else { return none };
        Primitive {
            kind: connectors::classify(description),
            halves: connectors::halves(description),
            click: shapes::hinge_of(description),
            fingers: shapes::finger_hinge_of(description),
        }
    }

    /// A piece of a pin drawn in pieces, if `key` is a primitive that is one.
    fn pin_piece(&self, key: &str, transform: Mat4) -> Option<connectors::PinPiece> {
        if !self.is_primitive(key) {
            return None;
        }
        let file = self.file(key).ok()?;
        connectors::pin_piece(file.description.as_deref()?, transform)
    }

    /// Flatten a part into triangles and connector candidates.
    pub fn load(&self, name: &str) -> Result<(RawMesh, Vec<Connector>), Error> {
        let (mesh, mut found) = self.load_without_crosses(name)?;
        // The axle holes drawn as a cross by hand: see [`crosses`].
        let triangles: Vec<[Vec3; 3]> = mesh
            .indices
            .chunks_exact(3)
            .map(|t| [mesh.positions[t[0] as usize], mesh.positions[t[1] as usize], mesh.positions[t[2] as usize]])
            .collect();
        let crosses = crosses::axle_holes(&triangles, &found);
        found.extend(crosses);
        Ok((mesh, found))
    }

    /// [`Library::load`] without the axle holes read off the faces by
    /// [`crosses`]: what it gave before they were — for a probe to say which
    /// parts gain one.
    pub fn load_without_crosses(&self, name: &str) -> Result<(RawMesh, Vec<Connector>), Error> {
        let mut mesh = RawMesh::default();
        let mut found = Vec::new();
        let mut pieces = Vec::new();
        let ctx = Ctx {
            transform: LDRAW_TO_LITOR,
            // Seed from the root transform so the Y flip reverses winding once,
            // consistently, for the whole tree.
            invert: LDRAW_TO_LITOR.determinant() < 0.0,
            color: parse::COLOR_INHERIT,
            depth: 0,
            detail: Detail::Body,
            inward: false,
            within: shapes::Within::Body,
            in_round: false,
            texture: 0,
            connector: None,
        };
        let mut pin_pieces = Vec::new();
        self.flatten(name, ctx, &mut mesh, &mut found, &mut pieces, &mut pin_pieces)?;
        // The named connectors, the pins drawn in pieces, then the ones read
        // off the round shapes.
        let pins = connectors::pins_from_pieces(&pin_pieces, &found);
        found.extend(pins);
        found.extend(shapes::derive(&pieces));
        let holes = through_holes(&mesh, &shapes::pin_bores(&pieces), &found);
        found.extend(holes);
        Ok((mesh, found))
    }

    fn flatten(
        &self,
        name: &str,
        ctx: Ctx,
        mesh: &mut RawMesh,
        found: &mut Vec<Connector>,
        pieces: &mut Vec<shapes::Piece>,
        pin_pieces: &mut Vec<connectors::PinPiece>,
    ) -> Result<(), Error> {
        if ctx.depth >= MAX_DEPTH {
            return Ok(());
        }
        let file = self.file(name)?;
        let commands = &file.commands;

        // Uncertified files are not cull-safe and must be drawn double-sided.
        let certified = commands
            .iter()
            .any(|c| matches!(c, Command::Meta(Bfc::Certify(_))));
        let base = commands
            .iter()
            .find_map(|c| match c {
                Command::Meta(Bfc::Certify(w)) => Some(*w),
                _ => None,
            })
            .unwrap_or(Winding::Ccw);

        let mut winding = base;
        let mut invert_next = false;
        let mut clip = true;
        // The `!TEXMAP`s started in this file and not yet ended, innermost
        // last, and a `NEXT` waiting for its line.
        let mut open: Vec<OpenTexture> = Vec::new();
        let mut next: Option<Option<u32>> = None;

        for command in commands.iter() {
            // A texture-only line is read as its geometry while a texture is
            // drawn here, and is a comment otherwise — as it is to a program
            // that draws none.
            let command = match command {
                Command::TextureOnly(line) => {
                    let drawn = match (next, open.last()) {
                        (Some(pending), _) => pending.is_some(),
                        (None, Some(innermost)) => innermost.texture.is_some() && !innermost.fallback,
                        (None, None) => ctx.texture != 0,
                    };
                    if !drawn {
                        next = None;
                        continue;
                    }
                    &**line
                }
                other => other,
            };
            // What a geometry line here is drawn with — or that it is not
            // drawn at all, being the plain stand-in for a texture that is.
            let texture = if let Some(pending) = next {
                pending.unwrap_or(ctx.texture)
            } else {
                let mut texture = Some(ctx.texture);
                for block in open.iter().rev() {
                    let Some(t) = block.texture else { continue };
                    texture = if block.fallback { None } else { Some(t) };
                    break;
                }
                match texture {
                    Some(t) => t,
                    // Everything in it, a `BFC INVERTNEXT` meant for a
                    // stand-in included; only the `!TEXMAP`s that close it
                    // are read.
                    None if !matches!(command, Command::TexMap(_)) => continue,
                    None => ctx.texture,
                }
            };
            if matches!(command, Command::Triangle { .. } | Command::Quad { .. } | Command::SubFile { .. } | Command::Line { .. } | Command::OptionalLine) {
                next = None;
            }
            match command {
                Command::TexMap(statement) => match statement {
                    TexMapLine::Start(map) => {
                        open.push(OpenTexture { texture: self.texture_slot(map.as_ref(), &ctx, mesh), fallback: false });
                    }
                    TexMapLine::Next(map) => next = Some(self.texture_slot(map.as_ref(), &ctx, mesh)),
                    TexMapLine::Fallback => {
                        if let Some(innermost) = open.last_mut() {
                            innermost.fallback = true;
                        }
                    }
                    TexMapLine::End => {
                        open.pop();
                    }
                },
                Command::TextureOnly(_) => {}
                Command::Meta(Bfc::Winding(w)) => winding = *w,
                Command::Meta(Bfc::InvertNext) => invert_next = true,
                Command::Meta(Bfc::Clip(on)) => clip = *on,
                Command::Meta(Bfc::Certify(_) | Bfc::NoCertify) | Command::OptionalLine => {}
                // A comment between `NEXT` and its line: the `NEXT` is spent
                // on nothing, as the specification has it.
                Command::Comment => next = None,

                // Edges are geometry-only: no winding, no culling, just the
                // transform.
                Command::Line { v, .. } => {
                    mesh.edges
                        .push(v.map(|p| ctx.transform.transform_point3(p)));
                    mesh.edge_detail.push(ctx.detail);
                }

                Command::SubFile { color, transform, name: child } => {
                    let child_name = parse::normalize_name(child);
                    let accumulated = ctx.transform * *transform;

                    let Primitive { kind, halves, click: hinge, fingers } = self.primitive_kind(&child_name);
                    if let Some(kind) = kind
                        && connectors::counts_inside(ctx.connector, kind)
                    {
                        let first = connectors::place(kind, accumulated);
                        found.extend((0..halves.max(1)).map(|k| connectors::Connector { position: first.position + first.axis * (k as f32 * connectors::PIN_HALF), ..first }));
                    }
                    // A finger hinge is where its primitive puts it; what it
                    // is drawn with is its own.
                    let fingers = fingers.filter(|_| ctx.connector.is_none()).map(|fork| shapes::finger_hinge(fork, accumulated));
                    found.extend(fingers);
                    let kind = kind.or(fingers.map(|f| f.kind));
                    // A piece of a pin drawn in pieces is no pin of its own,
                    // and still a pin's: what is under it is the pin's shape.
                    let piece = self.pin_piece(&child_name, accumulated);
                    if let (None, Some(piece)) = (ctx.connector, piece) {
                        pin_pieces.push(piece);
                    }
                    let named = kind.or(piece.map(|_| ConnectorKind::Pin));
                    let inward = ctx.inward ^ invert_next;
                    // The outermost named primitive decides what the round
                    // shapes under it may be.
                    let within = match (ctx.within, named, hinge) {
                        (shapes::Within::Body | shapes::Within::Stud, Some(ConnectorKind::Stud), _) => shapes::Within::Stud,
                        (shapes::Within::Body, Some(ConnectorKind::StudTube), _) => shapes::Within::Tube,
                        (shapes::Within::Body | shapes::Within::Stud, Some(_), _) => shapes::Within::Connector,
                        (shapes::Within::Body, None, Some(fork)) => shapes::Within::Hinge(fork),
                        (inherited, ..) => inherited,
                    };
                    let round = if ctx.in_round || !self.is_primitive(&child_name) {
                        None
                    } else {
                        shapes::round_of(&child_name)
                    };
                    if let Some((round, fraction)) = round {
                        pieces.push(shapes::Piece { round, fraction, transform: accumulated, inward, within: ctx.within });
                    }

                    // Once inside a stud or a tube, everything below is too.
                    let detail = match (ctx.detail, kind) {
                        (Detail::Body, Some(ConnectorKind::Stud)) => Detail::Stud,
                        (Detail::Body, Some(ConnectorKind::StudTube)) => Detail::Interior,
                        (inherited, _) => inherited,
                    };

                    // Winding flips once for INVERTNEXT and once more if this
                    // matrix mirrors. det(A*B) = det(A)det(B), so XOR-ing the
                    // per-level signs is the same as testing the accumulated one.
                    let child = Ctx {
                        transform: accumulated,
                        invert: ctx.invert ^ invert_next ^ (transform.determinant() < 0.0),
                        color: resolve_color(*color, ctx.color),
                        depth: ctx.depth + 1,
                        detail,
                        inward,
                        within,
                        in_round: ctx.in_round || round.is_some(),
                        texture,
                        connector: ctx.connector.or(named),
                    };
                    invert_next = false;

                    // A missing subfile costs us one detail, not the part.
                    match self.flatten(&child_name, child, mesh, found, pieces, pin_pieces) {
                        Ok(()) | Err(Error::Missing(_)) => {}
                        Err(e) => return Err(e),
                    }
                }

                Command::Triangle { color, v } => {
                    let color = resolve_color(*color, ctx.color);
                    let p = v.map(|p| ctx.transform.transform_point3(p));
                    mesh.push_triangle(
                        p,
                        needs_reverse(winding, ctx.invert),
                        color,
                        !clip || !certified,
                        ctx.detail,
                        texture,
                    );
                }
                Command::Quad { color, v } => {
                    let color = resolve_color(*color, ctx.color);
                    let p = v.map(|p| ctx.transform.transform_point3(p));
                    let reverse = needs_reverse(winding, ctx.invert);
                    let double = !clip || !certified;
                    mesh.push_triangle([p[0], p[1], p[2]], reverse, color, double, ctx.detail, texture);
                    mesh.push_triangle([p[0], p[2], p[3]], reverse, color, double, ctx.detail, texture);
                }
            }
        }
        Ok(())
    }

    /// A `!TEXMAP` met while flattening, as [`OpenTexture::texture`] has it:
    /// added to the mesh's textures when its image is here, and noted as
    /// missing when it is not.
    fn texture_slot(&self, map: Option<&texmap::TexMap>, ctx: &Ctx, mesh: &mut RawMesh) -> Option<u32> {
        let map = map?;
        if !self.has_texture_image(&map.image) {
            if !mesh.missing_textures.contains(&map.image) {
                mesh.missing_textures.push(map.image.clone());
            }
            return None;
        }
        let placed = PlacedTexMap { map: map.clone(), frame: ctx.transform };
        let at = match mesh.textures.iter().position(|t| *t == placed) {
            Some(at) => at,
            None => {
                mesh.textures.push(placed);
                mesh.textures.len() - 1
            }
        };
        Some(at as u32 + 1)
    }
}

/// Code 16 means "inherit"; anything else is explicit.
/// Pin holes drawn by hand: the bores of [`shapes::pin_bores`] that are
/// open at both ends and on no line a hole is drawn on already, each as its
/// two mouths — the hole is put together from them as one drawn with a
/// hole primitive at each face is (see [`connectors::merge_holes_fitted`]).
///
/// Open is looked for just inside the bore's wall, where a pin's shaft
/// goes: a tube's inside is as round as a hole's and ends at the plate
/// above it, a round brick's at the ring round its open stud.
fn through_holes(mesh: &RawMesh, bores: &[shapes::Bore], found: &[Connector]) -> Vec<Connector> {
    if bores.is_empty() {
        return Vec::new();
    }
    let triangles: Vec<[Vec3; 3]> = mesh
        .indices
        .chunks_exact(3)
        .map(|t| [mesh.positions[t[0] as usize], mesh.positions[t[1] as usize], mesh.positions[t[2] as usize]])
        .collect();
    let mut out = Vec::new();
    for bore in bores {
        let drawn = found.iter().any(|c| {
            matches!(c.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole)
                && c.axis.dot(bore.axis).abs() > 0.99
                && (c.position - bore.origin).reject_from(bore.axis).length() <= 1.0
        });
        if drawn {
            continue;
        }
        let side = if bore.axis.y.abs() > 0.9 { Vec3::X } else { Vec3::Y };
        let (u, v) = (bore.axis.cross(side).normalize(), bore.axis.cross(bore.axis.cross(side)).normalize());
        let mid = (bore.lo + bore.hi) * 0.5;
        let reach = (bore.hi - bore.lo) * 0.5 + 2.0;
        let open = [u, -u, v, -v].iter().all(|w| {
            let from = bore.origin + bore.axis * mid + *w * 5.0;
            [bore.axis, -bore.axis].iter().all(|dir| !triangles.iter().any(|t| hit(from, *dir, t).is_some_and(|d| d <= reach)))
        });
        if open {
            for t in [bore.lo, bore.hi] {
                out.push(Connector { kind: ConnectorKind::PinHole, position: bore.origin + bore.axis * t, axis: bore.axis, depth: 0.0, middle: 0.0 });
            }
        }
    }
    out
}

/// How far along `dir` from `from` a ray meets a triangle (Möller–Trumbore).
fn hit(from: Vec3, dir: Vec3, t: &[Vec3; 3]) -> Option<f32> {
    let (e1, e2) = (t[1] - t[0], t[2] - t[0]);
    let p = dir.cross(e2);
    let det = e1.dot(p);
    if det.abs() < 1e-6 {
        return None;
    }
    let inv = 1.0 / det;
    let s = from - t[0];
    let u = s.dot(p) * inv;
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = s.cross(e1);
    let v = dir.dot(q) * inv;
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let d = e2.dot(q) * inv;
    (d > 1e-4).then_some(d)
}

fn resolve_color(color: u16, inherited: u16) -> u16 {
    if color == parse::COLOR_INHERIT { inherited } else { color }
}

/// Our renderer wants counter-clockwise front faces.
fn needs_reverse(winding: Winding, invert: bool) -> bool {
    (winding == Winding::Cw) ^ invert
}

/// Some library files carry stray non-UTF-8 bytes in their history lines.
/// `!CATEGORY` sits in the header; there is no need to read the body.
const HEADER_LINES: usize = 20;

/// A part's header, as a catalog reads it; `None` for a file with no
/// description, or a `~Moved to` stub — whose whole body is a reference to
/// the part it was renumbered as, which is found by following it (see
/// [`Library::redirect_target`]).
///
/// Everything else comes back, listable or not: an obsolete `~` part or a
/// flexible hose's segment is no part to offer in a browser, and it is still
/// a part a model file can use.
fn scan_header(name: &str, header: &[String]) -> Option<ScannedPart> {
    let description = parse::description_in(&header.join("\n"))?;
    if description.starts_with("~Moved to") {
        return None;
    }

    let (mut category, mut kind, mut keywords, mut update) = (None, None, Vec::new(), None);
    for line in header {
        let line = line.trim();
        if let Some(rest) = line.strip_prefix("0 !KEYWORDS") {
            keywords.extend(
                rest.split(',').map(|k| k.split_whitespace().collect::<Vec<_>>().join(" ")).filter(|k| !k.is_empty()),
            );
        } else if let Some(rest) = line.strip_prefix("0 !CATEGORY") {
            let rest = rest.trim();
            if !rest.is_empty() {
                category = Some(rest.split_whitespace().collect::<Vec<_>>().join(" "));
            }
        } else if let Some(rest) = line.strip_prefix("0 !LDRAW_ORG") {
            update = release::Update::from_header(line);
            // Drop the trailing `UPDATE 2004-03` or `ORIGINAL`.
            let words: Vec<&str> = rest
                .split_whitespace()
                .take_while(|w| !matches!(*w, "UPDATE" | "ORIGINAL"))
                .collect();
            if !words.is_empty() {
                kind = Some(words.join(" "));
            }
        }
    }

    Some(ScannedPart { file: name.to_owned(), description, category, kind, keywords, aliases: Vec::new(), update })
}

fn read_lossy(path: &Path) -> std::io::Result<String> {
    Ok(String::from_utf8_lossy(&std::fs::read(path)?).into_owned())
}

/// Index one directory tree, folding what it holds into `fingerprint`.
///
/// The walk already had to ask each entry whether it was a directory, so the
/// length and modification time come out of a `stat` that was being paid for
/// anyway — the fingerprint is very nearly free. `metadata` rather than
/// `DirEntry::metadata` because the old `is_dir` followed symlinks and a
/// library may well be assembled out of them.
fn collect(
    base: &Path,
    dir: &Path,
    out: &mut HashMap<String, PathBuf>,
    fingerprint: &mut scan_cache::Fingerprint,
) -> Result<(), Error> {
    for entry in std::fs::read_dir(dir).map_err(Error::Io)? {
        let path = entry.map_err(Error::Io)?.path();
        let Ok(md) = std::fs::metadata(&path) else { continue };
        if md.is_dir() {
            collect(base, &path, out, fingerprint)?;
        } else if path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("dat") || e.eq_ignore_ascii_case("ldr"))
            && let Ok(rel) = path.strip_prefix(base)
        {
            let key = rel.to_string_lossy().replace('\\', "/").to_lowercase();
            fingerprint.add(&key, md.len(), scan_cache::mtime_nanos(&md));
            out.entry(key).or_insert(path);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A throwaway library root holding exactly the files named.
    fn scratch(tag: &str, files: &[(&str, &str)]) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-ldraw-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for (name, body) in files {
            let path = dir.join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body).unwrap();
        }
        std::fs::create_dir_all(dir.join("p")).unwrap();
        dir
    }

    /// `LITOR_LDRAW_PATH`, as the app reads it, else `assets/ldraw`.
    fn official() -> Option<PathBuf> {
        let root = std::env::var_os("LITOR_LDRAW_PATH")
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw"));
        if !root.join("parts").is_dir() {
            crate::skip::no_library();
            return None;
        }
        Some(root)
    }

    #[test]
    fn an_extra_root_supplies_only_the_names_the_library_lacks() {
        let Some(root) = official() else { return };
        // The extra claims 3001 — a part the official library certified years
        // ago — and offers one name nobody else has. Exactly one of those two
        // claims may be honoured: an uncertified draft must never displace the
        // certified part, or adding a second library would silently change
        // models that already load correctly.
        let extra = scratch(
            "precedence",
            &[
                ("parts/3001.dat", "0 Impostor 2 x 4\n"),
                ("parts/zz_only_here.dat", "0 Invented Part\n"),
            ],
        );
        let library = Library::open_with(&root, std::slice::from_ref(&extra)).unwrap();

        assert_eq!(library.description("3001.dat").as_deref(), Some("Brick 2 x 4"));
        assert!(!library.is_unofficial("3001.dat"), "official must win");
        assert_eq!(
            library.description("zz_only_here.dat").as_deref(),
            Some("Invented Part"),
            "and the gap must be filled"
        );
        assert!(library.is_unofficial("zz_only_here.dat"));
        assert_eq!(library.extra_roots(), std::slice::from_ref(&extra));

        // It reaches the part list too, or it could be resolved but never found.
        assert!(library.part_names().iter().any(|n| n == "zz_only_here.dat"));
        let _ = std::fs::remove_dir_all(&extra);
    }

    #[test]
    fn a_root_that_is_not_a_library_is_skipped_rather_than_fatal() {
        let Some(root) = official() else { return };
        let empty = std::env::temp_dir().join("litor-ldraw-nothing-here");
        let library = Library::open_with(&root, &[empty]).unwrap();
        assert!(library.extra_roots().is_empty());
        assert!(library.description("3001.dat").is_some(), "the library still opens");
    }

    #[test]
    fn the_y_flip_reverses_handedness() {
        assert!(LDRAW_TO_LITOR.determinant() < 0.0);
        // A point above the brick in LDraw (negative Y) lands above in ours.
        assert_eq!(
            LDRAW_TO_LITOR.transform_point3(Vec3::new(0.0, -24.0, 0.0)),
            Vec3::new(0.0, 24.0, 0.0)
        );
    }

    #[test]
    fn colour_sixteen_inherits_and_others_do_not() {
        assert_eq!(resolve_color(parse::COLOR_INHERIT, 4), 4);
        assert_eq!(resolve_color(1, 4), 1);
        assert_eq!(resolve_color(0, 4), 0, "black is a real colour, not a default");
    }

    #[test]
    fn reversal_is_the_exclusive_or_of_winding_and_invert() {
        assert!(!needs_reverse(Winding::Ccw, false));
        assert!(needs_reverse(Winding::Cw, false));
        assert!(needs_reverse(Winding::Ccw, true));
        assert!(!needs_reverse(Winding::Cw, true), "two flips cancel");
    }

    /// A part on the floor whose top is a textured square: the `!:` quad
    /// under a planar image, a plain red quad as its fallback.
    const TEXTURED: &str = "0 Textured Tile\n0 BFC CERTIFY CCW\n\
0 !TEXMAP START PLANAR -10 0 -10 10 0 -10 -10 0 10 face.png\n\
0 !: 4 16 -10 0 -10 -10 0 10 10 0 10 10 0 -10\n\
0 !TEXMAP FALLBACK\n\
4 4 -10 0 -10 -10 0 10 10 0 10 10 0 -10\n\
2 24 -10 0 -10 10 0 -10\n\
0 !TEXMAP END\n\
4 16 -10 4 -10 10 4 -10 10 4 10 -10 4 10\n";

    fn textured_library(tag: &str, with_image: bool) -> Library {
        let mut files = vec![("parts/tex.dat", TEXTURED)];
        if with_image {
            files.push(("parts/textures/face.png", "png"));
        }
        Library::open(scratch(tag, &files)).unwrap()
    }

    #[test]
    fn the_textured_geometry_is_drawn_and_its_fallback_is_not() {
        let library = textured_library("tex-drawn", true);
        let (mesh, _) = library.load("tex.dat").unwrap();
        assert_eq!(mesh.triangle_count(), 4, "the !: quad and the plain underside, not the fallback");
        assert_eq!(mesh.face_textures, vec![1, 1, 0, 0]);
        assert_eq!(mesh.face_colors[..2], [16, 16], "the textured face is the part's colour, not the fallback's red");
        assert!(mesh.edges.is_empty(), "the fallback's edge goes with it");
        assert_eq!(mesh.textures.len(), 1);
        assert!(mesh.missing_textures.is_empty());

        let built = normals::build(&mesh, normals::DEFAULT_CREASE_DEGREES);
        assert_eq!(built.uvs.len(), built.vertices.len());
        // Corners of the square land on the corners of the image, whatever
        // the mirror into Litor's frame did to the positions.
        for (v, uv) in built.vertices.iter().zip(&built.uvs).take(6) {
            let p = v.position;
            let want = [(p[0] + 10.0) / 20.0, (p[2] + 10.0) / 20.0];
            assert!((uv[0] - want[0]).abs() < 1e-5 && (uv[1] - want[1]).abs() < 1e-5, "{p:?} -> {uv:?}");
        }
        assert!(built.uvs[6..].iter().all(|uv| *uv == [0.0, 0.0]));
    }

    #[test]
    fn a_texture_without_its_image_is_drawn_as_its_fallback() {
        let library = textured_library("tex-missing", false);
        let (mesh, _) = library.load("tex.dat").unwrap();
        assert_eq!(mesh.missing_textures, vec!["face.png".to_owned()]);
        assert!(mesh.textures.is_empty());
        assert_eq!(mesh.triangle_count(), 4, "the fallback quad and the underside");
        assert_eq!(mesh.face_colors[..2], [4, 4], "the fallback's own red");
        assert_eq!(mesh.edges.len(), 1);
        assert!(mesh.face_textures.iter().all(|t| *t == 0));
        assert!(normals::build(&mesh, normals::DEFAULT_CREASE_DEGREES).uvs.is_empty());
    }

    #[test]
    fn an_image_the_model_carries_stands_in_for_the_folder() {
        let library = textured_library("tex-carried", false).with_images(&[("textures/Face.PNG".into(), b"png".to_vec())]);
        assert!(library.has_texture_image("face.png"));
        assert_eq!(library.texture_image("FACE.png").as_deref(), Some(&b"png"[..]));
        let (mesh, _) = library.load("tex.dat").unwrap();
        assert_eq!(mesh.textures.len(), 1);
        assert!(library.texture_image("../secret.png").is_none());
    }

    #[test]
    fn next_covers_one_line_and_a_subfile_takes_the_texture_with_it() {
        let root = scratch(
            "tex-next",
            &[
                ("parts/textures/a.png", "png"),
                ("parts/s/square.dat", "0 ~Square\n0 BFC CERTIFY CCW\n4 16 0 0 0 0 0 1 1 0 1 1 0 0\n"),
                (
                    "parts/next.dat",
                    "0 Next\n0 BFC CERTIFY CCW\n\
0 !TEXMAP NEXT PLANAR 0 0 0 20 0 0 0 0 20 a.png\n\
1 16 0 0 0 20 0 0 0 1 0 0 0 20 s\\square.dat\n\
1 16 0 8 0 20 0 0 0 1 0 0 0 20 s\\square.dat\n",
                ),
            ],
        );
        let library = Library::open(root).unwrap();
        let (mesh, _) = library.load("next.dat").unwrap();
        assert_eq!(mesh.face_textures, vec![1, 1, 0, 0], "NEXT covers the one reference after it");
        let built = normals::build(&mesh, normals::DEFAULT_CREASE_DEGREES);
        // The subfile is a unit square scaled by 20: the texture is measured
        // in the frame it was written in, so it spans the image exactly.
        let (lo, hi) = built.uvs[..6].iter().fold(([f32::MAX; 2], [f32::MIN; 2]), |(lo, hi), uv| {
            ([lo[0].min(uv[0]), lo[1].min(uv[1])], [hi[0].max(uv[0]), hi[1].max(uv[1])])
        });
        assert!(
            lo[0].abs() < 1e-5 && lo[1].abs() < 1e-5 && (hi[0] - 1.0).abs() < 1e-5 && (hi[1] - 1.0).abs() < 1e-5,
            "{lo:?} {hi:?}"
        );
    }

    #[test]
    fn a_stand_ins_bfc_statement_does_not_reach_past_it() {
        let square = "0 ~Square\n0 BFC CERTIFY CCW\n4 16 0 0 0 0 0 1 1 0 1 1 0 0\n";
        let part = |fallback: &str| {
            format!(
                "0 Part\n0 BFC CERTIFY CCW\n0 !TEXMAP START PLANAR 0 0 0 1 0 0 0 0 1 a.png\n0 !TEXMAP FALLBACK\n{fallback}0 !TEXMAP END\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\square.dat\n"
            )
        };
        let plain = part("");
        let inverted = part("0 BFC INVERTNEXT\n");
        let root = scratch(
            "tex-bfc",
            &[("parts/textures/a.png", "png"), ("parts/s/square.dat", square), ("parts/a.dat", &plain), ("parts/b.dat", &inverted)],
        );
        let library = Library::open(root).unwrap();
        let (a, _) = library.load("a.dat").unwrap();
        let (b, _) = library.load("b.dat").unwrap();
        assert_eq!(a.indices, b.indices, "the square after the block is wound as it would be without the stand-in");
    }

    #[test]
    fn the_official_textured_parts_load_their_images() {
        let Some(root) = official() else { return };
        let library = Library::open(root).unwrap();
        if !library.contains("13710f.dat") {
            return;
        }
        let (mesh, _) = library.load("13710f.dat").unwrap();
        assert!(mesh.missing_textures.is_empty(), "{:?}", mesh.missing_textures);
        assert_eq!(mesh.textures.len(), 1);
        let textured = mesh.face_textures.iter().filter(|t| **t != 0).count();
        assert!(textured > 50, "the sticker's top is textured: {textured}");
        let built = normals::build(&mesh, normals::DEFAULT_CREASE_DEGREES);
        let inside = built
            .uvs
            .iter()
            .zip(built.face_textures.iter().flat_map(|t| [*t; 3]))
            .filter(|(_, t)| *t != 0)
            .all(|(uv, _)| (-0.01..=1.01).contains(&uv[0]) && (-0.01..=1.01).contains(&uv[1]));
        assert!(inside, "the sticker lies within its image");
    }
}
