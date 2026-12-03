//! Part catalog: geometry, connectors, weight, colour.
//!
//! Two modes, same API:
//!
//! * **Procedural** — twenty hand-written rectilinear parts, generated in code.
//!   The fallback when no LDraw library is present.
//! * **Library-backed** — every part in the official LDraw library, around
//!   20,800 of them, with real geometry.
//!
//! The library mode is **lazy**. Listing 20,000 parts costs one pass over their
//! first lines (well under a second); loading their geometry costs about a
//! minute and 49 million triangles, so a part is only resolved when something
//! actually uses it. That is why [`Catalog::part`] and [`Catalog::mesh`] hand
//! back `Arc`s instead of references — the catalog fills in behind them.
//!
//! Curated data does not disappear when a library arrives: the sixteen measured
//! weights become calibration that overrides the density estimate for those
//! parts. See `docs/litor_architecture_v0.2.md` §7.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use litor_model::{GridSize, LDU_PER_PLATE, LDU_PER_STUD, PLATES_PER_BRICK, PartId};
use serde::{Deserialize, Serialize};

pub mod availability;
pub mod bricklink;
pub mod bricklink_colours;
pub mod browse;
pub mod geometry;
pub mod joints;
pub mod ldraw_source;
pub mod length;
pub mod palette;
pub mod search;
pub mod taxonomy;
pub mod texture;
pub mod usual;

/// For tests that need the LDraw library; see [`litor_ldraw::skip`].
pub use litor_ldraw::skip;
/// Which LDraw.org release a library is; see [`Catalog::release`].
pub use litor_ldraw::release;

pub use geometry::{Mesh, MeshTexture};
pub use ldraw_source::Source;
pub use palette::{Color, ColorGroup, Material, PaletteColor};

/// Provenance of a metadata field. See v0.2 §8.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DataGrade {
    /// Reviewed by a human against a physical part.
    Curated,
    /// Derived geometrically or by density estimate; shown as "Estimated".
    Inferred,
}

impl DataGrade {
    pub fn label(self) -> &'static str {
        match self {
            Self::Curated => "Curated",
            Self::Inferred => "Estimated",
        }
    }
}

/// A part category, interned by the catalog.
///
/// Categories are data, not a fixed enum. The official library sorts its 24,000
/// parts into about ninety of them — Brick, Plate, Tile, Slope, Technic, Wheel,
/// Minifig Accessory, Windscreen and so on — which is the order a real part
/// palette works at. Four hard-coded buckets were never going to be right.
///
/// **These are LDraw's names, not BrickLink's.** They overlap heavily but are
/// not the same taxonomy: LDraw says `Minifig` where BrickLink says
/// `Minifigure`, and BrickLink splits `Brick, Modified` and `Slope, Curved`
/// where LDraw keeps one category. Matching BrickLink exactly needs BrickLink's
/// category list, which is not in the parts library.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct CategoryId(pub u16);

/// One entry in the catalog's category table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CategoryInfo {
    pub name: String,
    /// How many parts fall under it.
    pub parts: usize,
}

/// A resolved catalog entry.
#[derive(Debug, Clone, PartialEq)]
pub struct PartDef {
    /// Canonical designation, e.g. `"3001"`.
    pub designation: String,
    pub name: String,
    pub category: CategoryId,
    pub size: GridSize,
    /// `Curated` when the footprint comes from the part's own name, `Inferred`
    /// when it was measured off a bounding box.
    pub size_grade: DataGrade,
    /// Grams.
    pub weight_g: f32,
    pub weight_grade: DataGrade,
    /// Tiles have a smooth top and therefore no studs to connect upward.
    pub has_top_studs: bool,
}

impl PartDef {
    /// Stud count on the top face — this prototype's stand-in for the full
    /// connector metadata of v0.2 §7.
    pub fn top_stud_count(&self) -> i32 {
        if self.has_top_studs { self.size.w * self.size.d } else { 0 }
    }

    pub fn height_ldu(&self) -> f32 {
        self.size.h as f32 * LDU_PER_PLATE
    }
}

/// What a catalog entry knows before anything is loaded.
#[derive(Clone)]
struct Entry {
    designation: String,
    description: String,
    category: CategoryId,
    /// Footprint read off the description, when its name states one.
    declared: Option<(GridSize, bool)>,
    /// Present in procedural mode, where there is no library to read.
    builtin: Option<PartDef>,
    /// What else finds the part: its `!KEYWORDS` and the numbers of the
    /// aliases that point at it, already in [`normalise`]d form.
    keywords: Vec<String>,
    aliases: Vec<String>,
    /// The BrickLink numbers its `!KEYWORDS` give, as written: LDraw notes
    /// `Bricklink 3070` on `3070b` because the two catalogues number that
    /// part differently. See [`Catalog::bricklink_numbers`].
    bricklink: Vec<String>,
    /// A part a model may use and the browser does not offer: an obsolete
    /// `~` number, a flexible hose's segment, a pre-coloured shortcut. See
    /// `litor_ldraw::ScannedPart::is_listable`.
    hidden: bool,
}

#[derive(Clone)]
struct Resolved {
    def: Arc<PartDef>,
    mesh: Arc<Mesh>,
    /// Connectors in the same space as the mesh, ready for the snap engine.
    connectors: Arc<[litor_ldraw::Connector]>,
    /// What was subtracted to re-origin the geometry: the LDraw part's own
    /// origin, in the part's space. An importer needs it, because a model file
    /// positions parts by *their* origin, not ours.
    origin_offset: [f32; 3],
    source: Source,
}

pub struct Catalog {
    entries: Vec<Entry>,
    /// How many entries the browser offers: all but the hidden ones.
    listed: usize,
    /// Which colours each part was made in, when the catalogue dump is there.
    availability: Option<Arc<availability::Availability>>,
    /// The category table, sorted by name. Entries hold indices into it.
    categories: Vec<CategoryInfo>,
    resolved: Mutex<HashMap<u16, Resolved>>,
    /// Texture images decoded, by `litor_ldraw::texture_key`: one copy
    /// however many parts use it, and an image that cannot be had is asked
    /// for once.
    textures: Mutex<HashMap<String, Result<Arc<texture::TextureImage>, texture::TextureError>>>,
    library: Option<litor_ldraw::Library>,
    colors: Option<litor_ldraw::ColorTable>,
    /// The picker's colours, in `LDConfig.ldr` order.
    palette: Vec<PaletteColor>,
    /// Which LDraw.org release the library is, as far as it says; see
    /// [`litor_ldraw::release`].
    release: Option<litor_ldraw::release::Release>,
    /// The local finder's index, built on the first search that wants it.
    search_index: std::sync::OnceLock<search::Index>,
    /// BrickLink's numbers against these parts, built on first use.
    bricklink_map: std::sync::OnceLock<bricklink::BrickLinkMap>,
    /// Where each part is in the browser's tree, worked out on first use.
    tree: std::sync::OnceLock<taxonomy::Tree>,
}

/// The BrickLink numbers in a part's `!KEYWORDS`: `Bricklink 3070`, however
/// it is capitalised, in the order the file gives them.
///
/// LDraw writes one where BrickLink numbers the part differently — the mould
/// variant `3070b` is BrickLink's `3070`, a printed `3001pr0001` is a `pb`
/// number there — and a sticker sheet used by two sets has one per set.
fn bricklink_keywords(keywords: &[String]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for keyword in keywords {
        let mut words = keyword.split_whitespace();
        let (Some(tag), Some(number), None) = (words.next(), words.next(), words.next()) else { continue };
        if tag.eq_ignore_ascii_case("bricklink") && !out.iter().any(|n| n == number) {
            out.push(number.to_owned());
        }
    }
    out
}

/// Intern a list of category names, returning the table and each part's index.
/// Where a part goes when nothing classifies it.
const UNSORTED: &str = "Unsorted";

/// The category of that name, or Unsorted, or else the first: for a part
/// that is not counted in any, but has to be in one.
fn category_for(table: &[CategoryInfo], name: &str) -> CategoryId {
    let at = table.iter().position(|c| c.name == name).or_else(|| table.iter().position(|c| c.name == UNSORTED));
    CategoryId(at.unwrap_or(0) as u16)
}

fn intern_categories(names: &[String]) -> (Vec<CategoryInfo>, Vec<CategoryId>) {
    let mut sorted: Vec<&str> = names.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.dedup();

    let index: HashMap<&str, u16> = sorted
        .iter()
        .enumerate()
        .map(|(i, name)| (*name, i as u16))
        .collect();

    let mut table: Vec<CategoryInfo> = sorted
        .iter()
        .map(|name| CategoryInfo { name: (*name).to_owned(), parts: 0 })
        .collect();

    let ids: Vec<CategoryId> = names
        .iter()
        .map(|name| {
            let id = index[name.as_str()];
            table[id as usize].parts += 1;
            CategoryId(id)
        })
        .collect();

    (table, ids)
}

impl Default for Catalog {
    fn default() -> Self {
        Self::new()
    }
}

impl Catalog {
    /// Twenty hand-written parts with procedurally generated geometry.
    pub fn new() -> Self {
        let parts = builtin_parts();
        let names: Vec<String> = parts
            .iter()
            .map(|(_, category)| (*category).to_owned())
            .collect();
        let (categories, ids) = intern_categories(&names);

        let entries: Vec<Entry> = parts
            .into_iter()
            .zip(ids)
            .map(|((mut def, _), category)| {
                def.category = category;
                Entry {
                    designation: def.designation.clone(),
                    description: def.name.clone(),
                    category,
                    declared: Some((def.size, def.has_top_studs)),
                    builtin: Some(def),
                    keywords: Vec::new(),
                    aliases: Vec::new(),
                    bricklink: Vec::new(),
                    hidden: false,
                }
            })
            .collect();

        Self {
            listed: entries.len(),
            entries,
            categories,
            resolved: Mutex::new(HashMap::new()),
            textures: Mutex::new(HashMap::new()),
            library: None,
            colors: None,
            palette: palette::builtin(),
            availability: None,
            release: None,
            search_index: std::sync::OnceLock::new(),
            bricklink_map: std::sync::OnceLock::new(),
            tree: std::sync::OnceLock::new(),
        }
    }

    /// Every part in an LDraw library, resolved on demand.
    ///
    /// Falls back to [`Catalog::new`] when the directory is not a library.
    pub fn with_ldraw(root: impl AsRef<std::path::Path>) -> Self {
        Self::with_ldraw_and(root, &[])
    }

    /// The same, with further part folders after [`extra_ldraw_paths`] — a
    /// folder of unofficial parts the builder keeps, say. Each is a library
    /// in shape (a `parts/` folder in it) and, like every extra, only adds
    /// numbers the library lacks.
    pub fn with_ldraw_and(root: impl AsRef<std::path::Path>, more: &[std::path::PathBuf]) -> Self {
        let mut extras = extra_ldraw_paths();
        extras.extend(more.iter().filter(|p| !extras.contains(p)).cloned().collect::<Vec<_>>());
        let Ok(library) = litor_ldraw::Library::open_with(root, &extras) else {
            return Self::new();
        };

        // Every part, listable or not. The browser offers the listable ones;
        // the rest are here so that a model naming one finds it — an obsolete
        // number is still the part an older model was built with. Aliases are
        // not: they are stubs pointing at the part they mean, and the importer
        // follows them there (`find_redirecting`).
        let all = library.scan_all_parts();
        // The newest update a certified part names: what dates a library
        // that ships no release notes. An extra root's parts are not the
        // library's, whatever they say.
        let newest = all.iter().filter(|p| !library.is_unofficial(&p.file)).filter_map(|p| p.update).max();
        let release = litor_ldraw::release::detect(library.root(), newest);
        let (listed, unlisted): (Vec<_>, Vec<_>) = all
            .into_iter()
            .filter(|p| !p.description.starts_with('=') && !p.kind.as_deref().is_some_and(|k| k.contains("Alias")))
            .partition(litor_ldraw::ScannedPart::is_listable);
        let scanned = listed;

        // The official library defines the taxonomy; an extra library joins it
        // rather than extending it.
        //
        // Most parts carry no `!CATEGORY` at all, so the category is inferred
        // from the description's first word — LDraw's own rule, and a sound one
        // across a curated library. Across an uncertified one it is not: a
        // shouty `MONSTER FIGHTER …` or a one-off `RING …` becomes a category
        // of one, and the browser's filter goes from 89 entries to 409 and
        // stops being a way to find anything. A part whose first word is not
        // already a category is Unsorted, which is what it is.
        let official: std::collections::HashSet<&str> = scanned
            .iter()
            .filter(|p| !library.is_unofficial(&p.file))
            .map(|p| p.category_or_inferred())
            .collect();
        let names: Vec<String> = scanned
            .iter()
            .map(|p| {
                let inferred = p.category_or_inferred();
                // A declared `!CATEGORY` is the author speaking and is taken
                // as given; only the guess is held to the official list.
                if p.category.is_some() || official.contains(inferred) {
                    inferred.to_owned()
                } else {
                    UNSORTED.to_owned()
                }
            })
            .collect();
        let (categories, ids) = intern_categories(&names);

        let mut entries: Vec<Entry> = scanned
            .into_iter()
            .zip(ids)
            .map(|(part, category)| Entry {
                designation: part.file.trim_end_matches(".dat").to_owned(),
                category,
                declared: parse_footprint(&part.description),
                description: part.description,
                builtin: None,
                keywords: part.keywords.iter().map(|k| normalise(k)).collect(),
                bricklink: bricklink_keywords(&part.keywords),
                aliases: part.aliases.iter().map(|a| a.to_lowercase()).collect(),
                hidden: false,
            })
            .collect();
        // After every listed part, so a listed part's id does not depend on
        // what is unlisted; in a category that exists, uncounted, since the
        // browser's counts are of what it shows.
        for part in unlisted {
            if entries.len() >= usize::from(u16::MAX) {
                break;
            }
            let category = category_for(&categories, part.category_or_inferred());
            entries.push(Entry {
                designation: part.file.trim_end_matches(".dat").to_owned(),
                category,
                declared: parse_footprint(&part.description),
                builtin: None,
                hidden: true,
                // Not searched, but kept the same way as a listed part's.
                keywords: part.keywords.iter().map(|k| normalise(k)).collect(),
                bricklink: bricklink_keywords(&part.keywords),
                aliases: part.aliases.iter().map(|a| a.to_lowercase()).collect(),
                description: part.description,
            });
        }

        // A library without a readable LDConfig.ldr keeps the short built-in
        // list rather than showing an empty picker.
        let table = litor_ldraw::ColorTable::parse(
            &std::fs::read_to_string(library.root().join("LDConfig.ldr")).unwrap_or_default(),
        );
        let mut palette = palette::from_table(&table);
        if palette.is_empty() {
            palette = palette::builtin();
        }

        // Colour availability is optional data from outside the library; see
        // `availability`. Without it every colour stays on offer, which is
        // what this editor did before the dump existed.
        let availability = default_rebrickable_path()
            .and_then(|dir| availability::Availability::load(&dir, &table))
            .map(Arc::new);

        Self {
            listed: entries.iter().filter(|e| !e.hidden).count(),
            entries,
            categories,
            resolved: Mutex::new(HashMap::new()),
            textures: Mutex::new(HashMap::new()),
            library: Some(library),
            colors: Some(table),
            palette,
            availability,
            release,
            search_index: std::sync::OnceLock::new(),
            bricklink_map: std::sync::OnceLock::new(),
            tree: std::sync::OnceLock::new(),
        }
    }

    /// The part files [`Catalog::with_parts`] brought in, for another
    /// catalog's `with_parts`: a library swapped in under an open model
    /// needs the parts the model carried as much as the old one did.
    pub fn carried_files(&self) -> Vec<(String, String)> {
        self.library.as_ref().map(|l| l.carried_files()).unwrap_or_default()
    }

    /// This catalog with the parts a model carries added to the end: a
    /// Studio archive's `CustomParts`, or a parts folder beside the file.
    /// `files` are paths as such a folder lays them out, with their text;
    /// see [`litor_ldraw::Library::with_files`].
    ///
    /// **Every part already here keeps its id**, which is what makes the
    /// result safe to swap in under an open model: the new parts only come
    /// after the old ones. A file naming a part the library already has
    /// changes nothing — the library's part is the one used — and so does
    /// anything but a part file.
    ///
    /// `None` when there is nothing to add to: the procedural catalog has no
    /// library to resolve a part file's references against. Otherwise the
    /// catalog and the designations it gained, which may be none.
    pub fn with_parts(&self, files: &[(String, String)]) -> Option<(Self, Vec<String>)> {
        let library = self.library.as_ref()?;
        let (library, scanned) = library.with_files(files);

        let mut entries = self.entries.clone();
        let mut categories = self.categories.clone();
        let mut added = Vec::new();
        for part in scanned {
            let designation = part.file.trim_end_matches(".dat").to_owned();
            // A number the catalog already lists is already a part here.
            if entries.len() >= usize::from(u16::MAX) || self.find(&designation).is_some() {
                continue;
            }
            // Into a category that is already there, or Unsorted: the table is
            // sorted, and a new name anywhere but the end would renumber it.
            let wanted = part.category_or_inferred();
            let at = match categories.iter().position(|c| c.name == wanted) {
                Some(at) => at,
                None => match categories.iter().position(|c| c.name == UNSORTED) {
                    Some(at) => at,
                    None => {
                        categories.push(CategoryInfo { name: UNSORTED.to_owned(), parts: 0 });
                        categories.len() - 1
                    }
                },
            };
            let hidden = !part.is_listable();
            if !hidden {
                categories[at].parts += 1;
            }
            entries.push(Entry {
                designation: designation.clone(),
                category: CategoryId(at as u16),
                declared: parse_footprint(&part.description),
                builtin: None,
                hidden,
                keywords: part.keywords.iter().map(|k| normalise(k)).collect(),
                bricklink: bricklink_keywords(&part.keywords),
                aliases: part.aliases.iter().map(|a| a.to_lowercase()).collect(),
                description: part.description,
            });
            added.push(designation);
        }

        let resolved = self.resolved.lock().expect("catalog not poisoned").clone();
        let catalog = Self {
            listed: entries.iter().filter(|e| !e.hidden).count(),
            entries,
            categories,
            resolved: Mutex::new(resolved),
            textures: Mutex::new(self.textures.lock().expect("catalog not poisoned").clone()),
            library: Some(library),
            colors: self.colors.clone(),
            palette: self.palette.clone(),
            availability: self.availability.clone(),
            release: self.release.clone(),
            search_index: std::sync::OnceLock::new(),
            bricklink_map: std::sync::OnceLock::new(),
            tree: std::sync::OnceLock::new(),
        };
        Some((catalog, added))
    }

    /// This catalog with the images a model carries for its textures:
    /// from an MPD's `0 !DATA`, a Studio archive, or `textures/` beside the
    /// model. A part whose texture was missing is read again; every other
    /// part, and every id, stays as it was.
    ///
    /// `None` for the procedural catalog, which draws no textures.
    pub fn with_images(&self, images: &[(String, Vec<u8>)]) -> Option<Self> {
        let library = self.library.as_ref()?.with_images(images);
        let mut resolved = self.resolved.lock().expect("catalog not poisoned").clone();
        resolved.retain(|_, r| r.mesh.missing_textures.is_empty());
        let mut textures = self.textures.lock().expect("catalog not poisoned").clone();
        textures.retain(|_, t| t.is_ok());
        Some(Self {
            listed: self.listed,
            entries: self.entries.clone(),
            categories: self.categories.clone(),
            resolved: Mutex::new(resolved),
            textures: Mutex::new(textures),
            library: Some(library),
            colors: self.colors.clone(),
            palette: self.palette.clone(),
            availability: self.availability.clone(),
            release: self.release.clone(),
            search_index: std::sync::OnceLock::new(),
            bricklink_map: std::sync::OnceLock::new(),
            tree: std::sync::OnceLock::new(),
        })
    }

    /// The images [`Catalog::with_images`] added.
    pub fn carried_images(&self) -> Vec<(String, Vec<u8>)> {
        self.library.as_ref().map(|l| l.carried_images()).unwrap_or_default()
    }

    /// A texture's image, decoded once and shared by every part that uses it.
    pub fn texture_image(&self, name: &str) -> Result<Arc<texture::TextureImage>, texture::TextureError> {
        let key = litor_ldraw::texture_key(name);
        if let Some(hit) = self.textures.lock().expect("catalog not poisoned").get(&key) {
            return hit.clone();
        }
        let decoded = match self.library.as_ref().and_then(|l| l.texture_image(name)) {
            Some(bytes) => texture::decode(name, &bytes).map(Arc::new),
            None => Err(texture::TextureError::Missing),
        };
        self.textures.lock().expect("catalog not poisoned").insert(key, decoded.clone());
        decoded
    }

    /// Open against whatever library [`default_ldraw_path`] finds.
    pub fn with_default_ldraw() -> Self {
        match default_ldraw_path() {
            Some(root) => Self::with_ldraw(root),
            None => Self::new(),
        }
    }

    /// The default library, opened once per process and shared thereafter.
    ///
    /// [`Catalog::with_default_ldraw`] reads the header of every part file —
    /// some twenty thousand of them, several seconds. A suite that opens one
    /// catalog per test pays that per test; sharing turns the whole suite's
    /// cost back into a single scan. Nothing here is mutated after
    /// construction — `resolved` is a cache behind its own lock — so one
    /// instance serves every reader, in parallel, safely.
    ///
    /// Use this anywhere a read-only catalog against the real library will do;
    /// call `with_default_ldraw` only when a *fresh* one is the point, as in
    /// the test that asserts listing resolves nothing.
    pub fn shared() -> &'static Self {
        static SHARED: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
        SHARED.get_or_init(Self::with_default_ldraw)
    }

    /// How many parts the catalog offers. Parts kept only for the models
    /// that use them (see `Entry::hidden`) are not counted.
    pub fn len(&self) -> usize {
        self.listed
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn has_ldraw(&self) -> bool {
        self.library.is_some()
    }

    /// The folder the LDraw library was read from; `None` for the
    /// procedural catalog.
    pub fn ldraw_root(&self) -> Option<&std::path::Path> {
        self.library.as_ref().map(litor_ldraw::Library::root)
    }

    /// Which LDraw.org release the library is, when it says.
    pub fn release(&self) -> Option<&litor_ldraw::release::Release> {
        self.release.as_ref()
    }

    /// How many parts have been loaded so far.
    pub fn resolved_count(&self) -> usize {
        self.resolved.lock().expect("catalog not poisoned").len()
    }

    // -- cheap, index-only ---------------------------------------------------

    pub fn designation(&self, id: PartId) -> &str {
        &self.entries[id.0 as usize].designation
    }

    /// Display name. For library parts this is the LDraw description.
    pub fn description(&self, id: PartId) -> &str {
        &self.entries[id.0 as usize].description
    }

    pub fn category(&self, id: PartId) -> CategoryId {
        self.entries[id.0 as usize].category
    }

    /// Every category the catalog knows about, sorted by name with counts.
    pub fn categories(&self) -> &[CategoryInfo] {
        &self.categories
    }

    pub fn category_name(&self, category: CategoryId) -> &str {
        self.categories
            .get(category.0 as usize)
            .map_or(UNSORTED, |c| c.name.as_str())
    }

    /// The category a part belongs to, by name.
    pub fn category_of(&self, id: PartId) -> &str {
        self.category_name(self.category(id))
    }

    /// Walk the index without loading anything.
    pub fn browse(&self) -> impl Iterator<Item = (PartId, &str, &str)> {
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.hidden)
            .map(|(i, e)| (PartId(i as u16), e.designation.as_str(), e.description.as_str()))
    }

    /// Search the catalog, best match first.
    ///
    /// Ranking matters more than it looks. A bare substring search for "brick"
    /// returns thousands of sticker variants of one part before any actual
    /// brick, because they sort together by part number. Exact hits come
    /// first, then prefix matches, then the shortest descriptions — which is
    /// what puts "Brick 2 x 4" above "Slope Brick Curved 2 x 1 with ...
    /// Sticker".
    ///
    /// Returns the matches up to `limit`, and how many there were in total.
    pub fn search(
        &self,
        query: &str,
        category: Option<CategoryId>,
        limit: usize,
    ) -> (Vec<PartId>, usize) {
        self.search_within(query, category.map(taxonomy::Within::Category), limit)
    }

    /// [`Catalog::search`] in one category or one place in the tree.
    pub fn search_within(
        &self,
        query: &str,
        within: Option<taxonomy::Within>,
        limit: usize,
    ) -> (Vec<PartId>, usize) {
        let needle = Query::new(query);
        // Category names are searched too, and there are ninety of them
        // against twenty thousand parts: normalised once, not per part.
        let categories: Vec<String> = self.categories.iter().map(|c| normalise(&c.name)).collect();
        let mut ranked: Vec<(u8, u8, usize, &str, PartId)> = self
            .entries
            .iter()
            .enumerate()
            .map(|(i, e)| (PartId(i as u16), e))
            // A part the browser does not offer is not found by searching for
            // it either, by any of its names.
            .filter(|(_, e)| !e.hidden)
            .filter(|(id, _)| within.is_none_or(|w| w.admits(self, *id)))
            .filter_map(|(id, e)| {
                let (designation, description) = (e.designation.as_str(), e.description.as_str());
                let hay = Haystack {
                    designation,
                    description,
                    keywords: &e.keywords,
                    aliases: &e.aliases,
                    category: categories.get(e.category.0 as usize).map_or("", String::as_str),
                };
                rank_part(&needle, &hay).map(|rank| {
                    // **Certified first, before anything about the words.**
                    // A part no official library has usually has no
                    // description either, so it is the shortest text there
                    // is — which, on an empty query, floated every one of
                    // them to the top of the browser and buried the bricks.
                    let certified = u8::from(self.is_unofficial(id));
                    (rank, certified, description.len(), designation, id)
                })
            })
            .collect();

        ranked.sort_by(|a, b| (a.0, a.1, a.2, a.3).cmp(&(b.0, b.1, b.2, b.3)));
        let total = ranked.len();
        (ranked.into_iter().take(limit).map(|(.., id)| id).collect(), total)
    }

    /// Look a part up by designation, with or without the `.dat` suffix.
    pub fn find(&self, designation: &str) -> Option<PartId> {
        let needle = designation.trim_end_matches(".dat");
        self.entries
            .iter()
            .position(|e| e.designation == needle)
            .map(|i| PartId(i as u16))
    }

    /// Find a part the way an importer has to: following the library's own
    /// redirects.
    ///
    /// [`Catalog::find`] searches the palette, and the palette deliberately
    /// leaves out renumbered parts and aliases — listing `3665` beside
    /// `3665a` would show the same slope twice. A model written before the
    /// renumbering names the old number anyway, so an importer that stopped at
    /// `find` would report parts missing that are sitting in the library under
    /// a different name. In the Studio model this was measured on that was 49
    /// parts of 2,671.
    ///
    /// The chain is bounded because a library can contradict itself; eight
    /// hops is far more than the longest real one.
    pub fn find_redirecting(&self, designation: &str) -> Option<PartId> {
        if let Some(id) = self.find(designation) {
            return Some(id);
        }
        // A model may write the number in capitals (`LS11.dat`); the
        // library's files, and so its numbers, are lower case.
        let lower = designation.to_lowercase();
        if lower != designation
            && let Some(id) = self.find(&lower)
        {
            return Some(id);
        }
        let library = self.library.as_ref()?;
        let mut name = format!("{}.dat", designation.trim_end_matches(".dat").to_lowercase());
        for _ in 0..8 {
            let target = library.redirect_target(&name)?;
            if let Some(id) = self.find(target.trim_end_matches(".dat")) {
                return Some(id);
            }
            name = target;
        }
        None
    }

    // -- resolved ------------------------------------------------------------

    pub fn part(&self, id: PartId) -> Arc<PartDef> {
        self.resolve(id).def
    }

    pub fn mesh(&self, id: PartId) -> Arc<Mesh> {
        self.resolve(id).mesh
    }

    /// The length printed instructions label this part with — "5" by a
    /// Technic Axle 5 — when its name states one and its geometry agrees;
    /// see [`length`]. Loads the part's geometry if it is not loaded yet.
    pub fn part_length(&self, id: PartId) -> Option<length::Length> {
        let (length, family) = length::from_description(self.description(id))?;
        let (lo, hi) = self.mesh(id).bounds();
        length::agrees(length, family, [hi[0] - lo[0], hi[1] - lo[1], hi[2] - lo[2]]).then_some(length)
    }

    pub fn size(&self, id: PartId) -> GridSize {
        self.part(id).size
    }

    pub fn source(&self, id: PartId) -> Source {
        self.resolve(id).source
    }

    /// The colours a part was made in, and how sure the match is.
    ///
    /// `None` means the catalogue does not cover this part — a printed tile,
    /// say — and the caller should offer every colour rather than none.
    pub fn colors_for(&self, id: PartId) -> Option<(&[u16], availability::Source)> {
        self.availability.as_ref()?.colors_for(self.designation(id))
    }

    /// Whether colour availability data was found at all.
    pub fn has_availability(&self) -> bool {
        self.availability.as_ref().is_some_and(|a| !a.is_empty())
    }

    /// How many parts the availability dump covers.
    pub fn availability_len(&self) -> usize {
        self.availability.as_ref().map_or(0, |a| a.len())
    }

    /// How many catalogue colours had no LDraw counterpart at all.
    pub fn unmapped_colors(&self) -> usize {
        self.availability.as_ref().map_or(0, |a| a.unmapped_colors())
    }

    /// How many colours the cross-reference table supplied or corrected.
    pub fn cross_referenced(&self) -> usize {
        self.availability.as_ref().map_or(0, |a| a.cross_referenced())
    }

    /// How this part articulates, if it does. See [`joints::port_of`].
    pub fn port(&self, id: PartId) -> Option<joints::Port> {
        joints::port_of(self.description(id))
    }

    /// The same, with which half of the joint the part is.
    pub fn joint(&self, id: PartId) -> Option<joints::PartJoint> {
        joints::joint_of(self.description(id))
    }

    /// Whether this part came from an extra library rather than official
    /// LDraw — see [`extra_ldraw_paths`].
    ///
    /// Worth surfacing rather than hiding: an uncertified part can be wrong in
    /// ways a certified one is not, and a builder who knows which is which can
    /// judge a result that looks off.
    pub fn is_unofficial(&self, id: PartId) -> bool {
        let Some(library) = &self.library else { return false };
        library.is_unofficial(&format!("{}.dat", self.designation(id)))
    }

    /// Whether this part is one the open model carries itself — a Studio
    /// archive's `CustomParts`, an MPD's own part sections — rather than one
    /// any library here has. See [`Catalog::with_parts`].
    pub fn is_carried(&self, id: PartId) -> bool {
        let Some(library) = &self.library else { return false };
        library.is_carried(&format!("{}.dat", self.designation(id)))
    }

    /// The BrickLink numbers the library's `!KEYWORDS` give for this part,
    /// first as written; empty when it names none, which for a plain number
    /// usually means BrickLink uses the same one.
    pub fn bricklink_numbers(&self, id: PartId) -> &[String] {
        &self.entries[id.0 as usize].bricklink
    }

    /// BrickLink's numbers against this catalog's, both ways; see
    /// [`bricklink`].
    pub fn bricklink_map(&self) -> &bricklink::BrickLinkMap {
        self.bricklink_map.get_or_init(|| bricklink::BrickLinkMap::build(self))
    }

    /// The listed part a number comes to: itself when the browser lists
    /// it, else wherever the library's `~Moved to` and alias stubs lead.
    /// [`Catalog::find_redirecting`] stops at any part a model may name,
    /// listed or not; a search wants one the browser offers.
    pub fn follow_to_listed(&self, designation: &str) -> Option<PartId> {
        let listed = |id: PartId| !self.entries[id.0 as usize].hidden;
        if let Some(id) = self.find(designation).filter(|id| listed(*id)) {
            return Some(id);
        }
        let library = self.library.as_ref()?;
        let mut name = format!("{}.dat", designation.trim_end_matches(".dat").to_lowercase());
        for _ in 0..8 {
            let target = library.redirect_target(&name)?;
            if let Some(id) = self.find(target.trim_end_matches(".dat")).filter(|id| listed(*id)) {
                return Some(id);
            }
            name = target;
        }
        None
    }

    /// How many catalog parts came from an extra library.
    pub fn unofficial_count(&self) -> usize {
        let Some(library) = &self.library else { return 0 };
        (0..self.entries.len())
            .filter(|i| library.is_unofficial(&format!("{}.dat", self.entries[*i].designation)))
            .count()
    }

    /// What the pipeline subtracted to re-origin this part's geometry.
    ///
    /// Litor centres a part in X and Z and drops its underside onto Y = 0.
    /// LDraw does neither — a 2 x 4 brick's origin is on its studded face —
    /// so anything reading a model file has to put the difference back.
    pub fn origin_offset(&self, id: PartId) -> [f32; 3] {
        self.resolve(id).origin_offset
    }

    /// A part's connectors, in the same space as its mesh.
    ///
    /// Studs and Technic features come from the library's own primitives;
    /// sockets are measured off the part's underside, because the library does
    /// not declare them (see `litor_ldraw::receptacles`).
    pub fn connectors(&self, id: PartId) -> Arc<[litor_ldraw::Connector]> {
        self.resolve(id).connectors
    }

    fn resolve(&self, id: PartId) -> Resolved {
        if let Some(hit) = self.resolved.lock().expect("catalog not poisoned").get(&id.0) {
            return hit.clone();
        }

        let entry = &self.entries[id.0 as usize];
        let resolved = match (&entry.builtin, &self.library) {
            // Procedural: the definition is already complete.
            // Procedural parts have no connector data: the fallback geometry
            // exists to draw something without a library, not to build with.
            (Some(def), None) => Resolved {
                def: Arc::new(def.clone()),
                mesh: Arc::new(geometry::build_part_mesh(def)),
                connectors: Arc::from(vec![]),
                origin_offset: [0.0; 3],
                source: Source::Procedural,
            },
            (_, Some(library)) => {
                resolve_from_library(library, entry, self.category_name(entry.category), &|name| self.texture_image(name))
            }
            // A builtin with no procedural fallback cannot happen.
            (None, None) => Resolved {
                def: Arc::new(placeholder(entry)),
                mesh: Arc::new(Mesh::default()),
                connectors: Arc::from(vec![]),
                origin_offset: [0.0; 3],
                source: Source::Procedural,
            },
        };

        self.resolved
            .lock()
            .expect("catalog not poisoned")
            .insert(id.0, resolved.clone());
        resolved
    }

    /// Every colour the picker offers, in `LDConfig.ldr`'s own order.
    pub fn palette(&self) -> &[PaletteColor] {
        &self.palette
    }

    /// The palette's groups with their counts, in the file's order.
    pub fn color_groups(&self) -> Vec<(ColorGroup, usize)> {
        let mut groups: Vec<(ColorGroup, usize)> = Vec::new();
        for color in &self.palette {
            match groups.iter_mut().find(|(g, _)| *g == color.group) {
                Some((_, count)) => *count += 1,
                None => groups.push((color.group, 1)),
            }
        }
        groups
    }

    /// Resolve a colour code to its official value.
    ///
    /// Codes outside the palette still resolve — a file can reference an
    /// internal or retired colour, and a part that cannot be coloured would be
    /// a part that cannot be drawn.
    pub fn color(&self, code: u16) -> Color {
        if let Some(table) = &self.colors {
            let c = table.resolve(code);
            return Color { code, rgb: c.rgb, alpha: c.alpha, material: c.material };
        }
        match self.palette.iter().find(|c| c.code == code) {
            Some(c) => c.color(),
            None => Color { code, ..palette::UNKNOWN },
        }
    }

    /// The edge colour of a colour code — what LDraw's code 24 means on a
    /// part placed in it: `LDConfig.ldr`'s `EDGE`, or without the table the
    /// complement the renderer draws (dark on a light colour, light on a
    /// dark one).
    pub fn edge_color(&self, code: u16) -> [u8; 3] {
        if let Some(table) = &self.colors {
            return table.resolve(code).edge;
        }
        let [r, g, b, _] = self.color(code).linear();
        let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        if luma > 0.06 { [51, 51, 51] } else { [221, 221, 221] }
    }

    /// LDraw's name for a colour code.
    pub fn color_name(&self, code: u16) -> &str {
        if let Some(name) = self.colors.as_ref().and_then(|t| t.name(code)) {
            return name;
        }
        match self.palette.iter().find(|c| c.code == code) {
            Some(c) => &c.name,
            None => "Unknown",
        }
    }
}

fn placeholder(entry: &Entry) -> PartDef {
    let (size, has_top_studs) = entry.declared.unwrap_or((GridSize::new(1, 1, 1), false));
    PartDef {
        designation: entry.designation.clone(),
        name: entry.description.clone(),
        category: entry.category,
        size,
        size_grade: DataGrade::Inferred,
        weight_g: 0.0,
        weight_grade: DataGrade::Inferred,
        has_top_studs,
    }
}

/// Whether a part's name says it takes a ball: what the rig reads as a
/// socket (see [`joints`]), and the sockets named otherwise — a Technic
/// ball joint's socket, a connector's ball or axle socket, a hemispherical
/// one, a steering link's towball cups.
fn names_a_socket(description: &str) -> bool {
    let d = description.to_ascii_lowercase();
    joints::port_of(description) == Some(joints::Port::Socket)
        || (d.contains("socket") && (d.contains("ball") || d.contains("joint-8")))
        || d.contains("hemispherical socket")
        || d.contains("technic steering link")
}

/// A turntable half, from its name: what it is before any "with" says top,
/// or base or bottom.
///
/// No primitive draws a turntable and no shape tells one apart from any
/// other ring, but the library puts the two halves of each at one origin —
/// `3403c01`, `3680c01`, `76421` are the halves at the identity — so the
/// pivot is there, the top facing down out of it and the base up. A flat
/// base sits a plate under its top (`61485c01`), and its pivot a plate up.
fn turntable_of(description: &str) -> Option<litor_ldraw::Connector> {
    let d = description.trim();
    if d.starts_with('~') || d.starts_with("Sticker") {
        return None;
    }
    let what = d.split(" with ").next().unwrap_or(d);
    if !what.split_whitespace().any(|w| w == "Turntable") {
        return None;
    }
    let has = |word: &str| what.split_whitespace().any(|w| w == word);
    // A base named with its top is both halves, turning on each other
    // inside it: `4508c01`, a base "with Light Grey Top".
    let (kind, axis) = if has("Top") {
        (litor_ldraw::ConnectorKind::TurntableTop, glam::Vec3::NEG_Y)
    } else if (has("Base") || has("Bottom")) && !d.split_whitespace().any(|w| w == "Top") {
        (litor_ldraw::ConnectorKind::TurntableBase, glam::Vec3::Y)
    } else {
        return None;
    };
    let up = if what.contains("Flat Base") { 8.0 } else { 0.0 };
    Some(litor_ldraw::Connector { kind, position: glam::Vec3::new(0.0, up, 0.0), axis, depth: 0.0, middle: 0.0 })
}

/// How many sockets a part's name says it has: two for "Double" or
/// "Sockets", and for a steering link, a towball's at either end; one
/// otherwise.
fn sockets_named(description: &str) -> usize {
    let d = description.to_ascii_lowercase();
    if d.contains("sockets") || d.contains("double") || d.contains("two ball socket") || d.contains("steering link") { 2 } else { 1 }
}

fn resolve_from_library(
    library: &litor_ldraw::Library,
    entry: &Entry,
    category: &str,
    images: &dyn Fn(&str) -> Result<Arc<texture::TextureImage>, texture::TextureError>,
) -> Resolved {
    let file = format!("{}.dat", entry.designation);
    let Ok((raw, connectors)) = library.load(&file) else {
        return Resolved {
            def: Arc::new(placeholder(entry)),
            mesh: Arc::new(Mesh::default()),
            connectors: Arc::from(vec![]),
            origin_offset: [0.0; 3],
            source: Source::Rejected { designation: file, reason: "failed to load".into() },
        };
    };

    let built = litor_ldraw::normals::build(&raw, litor_ldraw::normals::DEFAULT_CREASE_DEGREES);
    let Some((lo, hi)) = built.bounds() else {
        return Resolved {
            def: Arc::new(placeholder(entry)),
            mesh: Arc::new(Mesh::default()),
            connectors: Arc::from(vec![]),
            origin_offset: [0.0; 3],
            source: Source::Rejected { designation: file, reason: "no geometry".into() },
        };
    };

    // A part's own name states its grid footprint more reliably than its
    // bounding box does: "Brick 2 x 4 with Studs on Side" is still two studs
    // deep, but its box is wider. Fall back to the box only when the name says
    // nothing, and mark that case Inferred.
    let measured = hi - lo;
    let (size, size_grade, has_top_studs) = match entry.declared {
        Some((declared, studs)) => (declared, DataGrade::Curated, studs),
        None => {
            let studded = connectors
                .iter()
                .any(|c| c.kind == litor_ldraw::ConnectorKind::Stud);
            // A brick is three plates tall *excluding* its studs — they live in
            // the cell above, which is what lets parts stack. The bounding box
            // includes them, so take them back off or every studded part comes
            // out one plate too tall.
            let body = measured.y - if studded { geometry::STUD_HEIGHT } else { 0.0 };
            (
                GridSize::new(
                    (measured.x / LDU_PER_STUD).ceil().max(1.0) as i32,
                    (body / LDU_PER_PLATE).round().max(1.0) as i32,
                    (measured.z / LDU_PER_STUD).ceil().max(1.0) as i32,
                ),
                DataGrade::Inferred,
                studded,
            )
        }
    };

    let (weight_g, weight_grade) = weight_of(&entry.designation, category, &built);

    // Connectors, cleaned up and completed:
    //  * a hole described from both ends becomes one hole at its centre, so
    //    that a pin — which records its centre — can meet it;
    //  * the `Stud Tube` primitives are dropped. They are stiffeners, not
    //    sockets: a 2 x 4 has three of them between eight studs and a 1 x 1
    //    has none. Seating a stud on one puts the part half a stud out;
    //  * sockets are measured off the part's own underside instead;
    //  * a hole is as deep as the part's bore round it, where one is drawn:
    //    see `merge_holes_fitted`.
    let faces: Vec<litor_ldraw::connectors::Face> = built
        .indices
        .chunks_exact(3)
        .map(|t| {
            let at = |k: usize| &built.vertices[t[k] as usize];
            let normal = (0..3).map(|k| glam::Vec3::from(at(k).normal)).sum::<glam::Vec3>().normalize_or_zero();
            ([0, 1, 2].map(|k| glam::Vec3::from(at(k).position)), normal)
        })
        .collect();
    //  * an axle drawn with one tip runs back as far as its shaft is drawn:
    //    see `lone_axle_ends`.
    let mut connectors = litor_ldraw::connectors::dedup(connectors, 1.0);
    let ends = litor_ldraw::connectors::lone_axle_ends(&connectors, &faces);
    connectors.extend(ends);
    let mut found = litor_ldraw::connectors::merge_holes_fitted(connectors, 1.0, &faces);
    found.retain(|c| c.kind != litor_ldraw::ConnectorKind::StudTube);
    found.extend(litor_ldraw::receptacles::derive(&built, &found));
    //  * a ball socket is where a ball fits, on a part that names one and
    //    is not drawn with the one socket primitive there is: see
    //    `litor_ldraw::sockets`.
    if names_a_socket(&entry.description) && !found.iter().any(|c| c.kind == litor_ldraw::ConnectorKind::Socket) {
        found.extend(litor_ldraw::sockets::sockets(&faces, sockets_named(&entry.description)));
    }
    //  * a ball drawn by hand rather than with the sphere primitive, on a
    //    part that names one: see `litor_ldraw::sockets::balls`.
    if joints::port_of(&entry.description) == Some(joints::Port::Ball)
        && !found.iter().any(|c| c.kind == litor_ldraw::ConnectorKind::Ball)
    {
        found.extend(litor_ldraw::sockets::balls(&faces));
    }
    //  * a turntable's top and base turn on each other about the line
    //    through their origins, where the library puts both halves of one:
    //    see `turntable_of`.
    found.extend(turntable_of(&entry.description));

    // Re-origin: centre in X/Z and drop the underside onto Y = 0.
    let offset = glam::Vec3::new((lo.x + hi.x) * 0.5, lo.y, (lo.z + hi.z) * 0.5);
    let triangles = built.triangle_count();

    // The textures' images, one run of faces each: projections that share
    // an image share its run. One whose image cannot be had is drawn in
    // the colour of its faces, and said.
    let mut images_used: Vec<Arc<texture::TextureImage>> = Vec::new();
    let mut missing_textures: Vec<(String, texture::TextureError)> =
        built.missing_textures.iter().map(|name| (name.clone(), texture::TextureError::Missing)).collect();
    let run_of: Vec<u32> = built
        .textures
        .iter()
        .map(|placed| match images(&placed.map.image) {
            Ok(image) => match images_used.iter().position(|i| Arc::ptr_eq(i, &image)) {
                Some(at) => at as u32 + 1,
                None => {
                    images_used.push(image);
                    images_used.len() as u32
                }
            },
            Err(why) => {
                if !missing_textures.iter().any(|(n, _)| *n == placed.map.image) {
                    missing_textures.push((placed.map.image.clone(), why));
                }
                0
            }
        })
        .collect();
    let run = |t: usize| -> u32 {
        built.face_textures.get(t).and_then(|i| i.checked_sub(1)).and_then(|i| run_of.get(i as usize)).copied().unwrap_or(0)
    };
    // A textured face is drawn at every level of detail, with the body.
    let detail = |t: usize| {
        if run(t) != 0 { litor_ldraw::Detail::Body } else { built.detail.get(t).copied().unwrap_or(litor_ldraw::Detail::Body) }
    };

    // Reorder body, then studs, then interior, so that a level of detail is a
    // prefix of the index buffer (see `Mesh::lod_indices`); within the body
    // the plain faces come first and each image's after them, so a texture
    // is one run to draw. A stable sort keeps the original order within each
    // group.
    let mut order: Vec<usize> = (0..built.triangle_count()).collect();
    order.sort_by_key(|t| (detail(*t), run(*t)));

    let mut indices = Vec::with_capacity(built.indices.len());
    let mut textures: Vec<MeshTexture> = Vec::new();
    for (at, t) in order.iter().enumerate() {
        indices.extend_from_slice(&built.indices[t * 3..t * 3 + 3]);
        let r = run(*t);
        if r == 0 {
            continue;
        }
        match textures.last_mut() {
            Some(last) if Arc::ptr_eq(&last.image, &images_used[r as usize - 1]) => last.count += 3,
            _ => textures.push(MeshTexture { image: images_used[r as usize - 1].clone(), first: (at * 3) as u32, count: 3 }),
        }
    }
    let triangles_of = |want| (0..triangles).filter(|t| detail(*t) == want).count();

    let mut edge_order: Vec<usize> = (0..raw.edges.len()).collect();
    edge_order
        .sort_by_key(|e| raw.edge_detail.get(*e).copied().unwrap_or(litor_ldraw::Detail::Body));
    let edges: Vec<[[f32; 3]; 2]> = edge_order
        .iter()
        .map(|e| {
            let [a, b] = raw.edges[*e];
            [(a - offset).to_array(), (b - offset).to_array()]
        })
        .collect();
    let edges_of = |want| raw.edge_detail.iter().filter(|d| **d == want).count();

    let mut mesh = Mesh {
        vertices: built
            .vertices
            .iter()
            .map(|v| geometry::Vertex {
                position: (glam::Vec3::from(v.position) - offset).to_array(),
                normal: v.normal,
            })
            .collect(),
        indices,
        edges,
        vertex_colors: vertex_colors(&built),
        uvs: if textures.is_empty() { Vec::new() } else { built.uvs.clone() },
        textures,
        missing_textures,
        ..Mesh::default()
    };
    mesh.seal_lods(
        triangles_of(litor_ldraw::Detail::Body),
        triangles_of(litor_ldraw::Detail::Stud),
        edges_of(litor_ldraw::Detail::Body),
        edges_of(litor_ldraw::Detail::Stud),
    );

    // Into the same space as the mesh: centred in X/Z, underside on Y = 0.
    let connectors: Vec<litor_ldraw::Connector> = found
        .into_iter()
        .map(|c| litor_ldraw::Connector { position: c.position - offset, ..c })
        .collect();

    Resolved {
        def: Arc::new(PartDef {
            designation: entry.designation.clone(),
            name: entry.description.clone(),
            category: entry.category,
            size,
            size_grade,
            weight_g,
            weight_grade,
            has_top_studs,
        }),
        mesh: Arc::new(mesh),
        connectors: Arc::from(connectors),
        origin_offset: offset.to_array(),
        source: Source::Ldraw { designation: file, triangles },
    }
}

/// Each vertex's face colour, or nothing when every face is the part's own.
///
/// The built mesh has three vertices of its own per face, in face order, so
/// a vertex's face is its index over three.
fn vertex_colors(built: &litor_ldraw::normals::Mesh) -> Vec<u16> {
    if built.face_colors.iter().all(|c| *c == geometry::MAIN_COLOUR)
        || built.vertices.len() != built.face_colors.len() * 3
    {
        return Vec::new();
    }
    built.face_colors.iter().flat_map(|c| [*c; 3]).collect()
}

// ---------------------------------------------------------------------------
// Weight
// ---------------------------------------------------------------------------

/// ABS, grams per cubic centimetre.
const ABS_DENSITY: f32 = 1.04;
/// One LDraw Unit is 0.4 mm.
const MM3_PER_LDU3: f32 = 0.4 * 0.4 * 0.4;

/// Per-category correction on the raw density estimate (v0.2 §7.3 step ②).
///
/// LDraw part meshes are mostly **not watertight** — only two of the sixteen
/// reference parts are — so the enclosed volume is approximate. The error is
/// systematic within a family rather than random, which is why one coefficient
/// per category recovers most of it. Derived by
/// `cargo run -p litor_ldraw --example weights`; provisional until the
/// reference weights themselves are measured on a scale rather than typed in.
fn density_correction(category: &str) -> f32 {
    match category {
        "Brick" => 0.891,
        "Plate" => 0.818,
        "Tile" => 1.223,
        // Everything else shares the bricks' correction until there is
        // measured data to do better.
        _ => 0.9,
    }
}

fn weight_of(designation: &str, category: &str, mesh: &litor_ldraw::Mesh) -> (f32, DataGrade) {
    if let Some((_, grams)) = CURATED_WEIGHTS.iter().find(|(d, _)| *d == designation) {
        return (*grams, DataGrade::Curated);
    }
    let volume = litor_ldraw::normals::volume(mesh).abs();
    let grams = volume * MM3_PER_LDU3 / 1000.0 * ABS_DENSITY * density_correction(category);
    (grams, DataGrade::Inferred)
}

/// Reference weights in grams. The only real measurements we have; everything
/// else is estimated from geometry.
const CURATED_WEIGHTS: &[(&str, f32)] = &[
    ("3005", 0.45),
    ("3004", 0.80),
    ("3622", 1.20),
    ("3010", 1.50),
    ("3003", 1.25),
    ("3002", 1.80),
    ("3001", 2.30),
    ("2456", 3.40),
    ("3024", 0.20),
    ("3023b", 0.35),
    ("3710", 0.60),
    ("3022", 0.55),
    ("3020", 1.10),
    ("3795", 1.60),
    ("3070b", 0.20),
    ("3069b", 0.40),
];

// ---------------------------------------------------------------------------
// Description parsing
// ---------------------------------------------------------------------------

/// Footprint stated by a part's name, e.g. `Brick 2 x 4` or `Brick 1 x 2 x 3`.
///
/// Only the prefix is read: `Brick 2 x 4 with Handle` still occupies a 2 x 4
/// grid footprint, so the trailing clause is irrelevant here.
///
/// Note the axis order. A "Brick 2 x 4" measures 80 LDU along X and 40 along
/// Z, so the **first** number is the depth and the second is the width — the
/// opposite of how it reads. Confirmed against the library's own geometry by
/// `declared_footprints_match_measured_geometry`.
fn parse_footprint(description: &str) -> Option<(GridSize, bool)> {
    let tokens: Vec<&str> = description.split_whitespace().collect();
    let dim = |t: &str| t.parse::<f32>().ok().filter(|n| *n > 0.0 && *n < 100.0);

    let (family, d, w) = match tokens.as_slice() {
        [family @ ("Brick" | "Plate" | "Tile"), d, "x", w, ..] => (*family, dim(d)?, dim(w)?),
        _ => return None,
    };

    // `Brick 1 x 2 x 3`: the third dimension is height in bricks.
    let height_bricks = match tokens.as_slice() {
        [_, _, "x", _, "x", h, ..] => dim(h)?,
        _ => 1.0,
    };

    let plates = match family {
        "Brick" => (height_bricks * PLATES_PER_BRICK as f32).round().max(1.0) as i32,
        _ => 1,
    };

    Some((
        GridSize::new(w.round() as i32, plates, d.round() as i32),
        family != "Tile",
    ))
}

// ---------------------------------------------------------------------------
// Built-in parts
// ---------------------------------------------------------------------------

const B: i32 = PLATES_PER_BRICK;

/// The hand-written parts, each with the category name it belongs to.
///
/// The name is carried separately because [`PartDef::category`] is an index
/// into a table that does not exist until every part has been seen.
fn builtin_parts() -> Vec<(PartDef, &'static str)> {
    use DataGrade::{Curated, Inferred};

    macro_rules! part {
        ($des:literal, $name:literal, $cat:expr, $w:expr, $h:expr, $d:expr, $g:expr, $grade:expr, $studs:expr) => {
            (
                PartDef {
                    designation: $des.to_owned(),
                    name: $name.to_owned(),
                    // Filled in once the table is interned.
                    category: CategoryId(0),
                    size: GridSize::new($w, $h, $d),
                    size_grade: Curated,
                    weight_g: $g,
                    weight_grade: $grade,
                    has_top_studs: $studs,
                },
                $cat,
            )
        };
    }

    vec![
        part!("3005", "Brick 1 x 1", "Brick", 1, B, 1, 0.45, Curated, true),
        part!("3004", "Brick 1 x 2", "Brick", 2, B, 1, 0.80, Curated, true),
        part!("3622", "Brick 1 x 3", "Brick", 3, B, 1, 1.20, Curated, true),
        part!("3010", "Brick 1 x 4", "Brick", 4, B, 1, 1.50, Curated, true),
        part!("3009", "Brick 1 x 6", "Brick", 6, B, 1, 2.25, Inferred, true),
        part!("3003", "Brick 2 x 2", "Brick", 2, B, 2, 1.25, Curated, true),
        part!("3002", "Brick 2 x 3", "Brick", 3, B, 2, 1.80, Curated, true),
        part!("3001", "Brick 2 x 4", "Brick", 4, B, 2, 2.30, Curated, true),
        part!("2456", "Brick 2 x 6", "Brick", 6, B, 2, 3.40, Curated, true),
        part!("3024", "Plate 1 x 1", "Plate", 1, 1, 1, 0.20, Curated, true),
        // BrickLink still calls Plate 1 x 2 "3023"; LDraw renumbered it to
        // 3023b and left a redirect behind. The two catalogues diverge like
        // this in places, which matters for the Studio interop of v0.2 §1.2.
        part!("3023b", "Plate 1 x 2", "Plate", 2, 1, 1, 0.35, Curated, true),
        part!("3710", "Plate 1 x 4", "Plate", 4, 1, 1, 0.60, Curated, true),
        part!("3666", "Plate 1 x 6", "Plate", 6, 1, 1, 0.90, Inferred, true),
        part!("3022", "Plate 2 x 2", "Plate", 2, 1, 2, 0.55, Curated, true),
        part!("3020", "Plate 2 x 4", "Plate", 4, 1, 2, 1.10, Curated, true),
        part!("3795", "Plate 2 x 6", "Plate", 6, 1, 2, 1.60, Curated, true),
        part!("3070b", "Tile 1 x 1", "Tile", 1, 1, 1, 0.20, Curated, false),
        part!("3069b", "Tile 1 x 2", "Tile", 2, 1, 1, 0.40, Curated, false),
        part!("6636", "Tile 1 x 6", "Tile", 6, 1, 1, 1.00, Inferred, false),
        // 6637 is a "~Moved to" redirect pointing at a fibre-optic element
        // rather than a tile — caught by the extraction test once real part
        // data arrived. The real Tile 2 x 4 is 87079.
        part!("87079", "Tile 2 x 4", "Tile", 4, 1, 2, 1.25, Inferred, false),
    ]
}

/// How well a part matches a search, lower being better. `None` means no match.
///
/// An empty query matches everything at the same rank, so the length tiebreak
/// alone decides — which surfaces the plain parts rather than whatever happens
/// to sort first by part number.
pub fn rank_match(needle: &str, designation: &str, description: &str) -> Option<u8> {
    let hay = Haystack { designation, description, keywords: &[], aliases: &[], category: "" };
    rank_part(&Query::new(needle), &hay)
}

/// A search as typed, read once for every part it is held against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Query {
    /// Trimmed and lower-case: what a part number is compared with.
    raw: String,
    /// [`normalise`]d: what a description is compared with.
    text: String,
    /// The words of `text`, a run of dimensions kept as one phrase — "2 x 4"
    /// — so that "2x4 brick" finds "Brick 2 x 4" in either order without
    /// "2" and "4" matching anywhere on their own.
    phrases: Vec<String>,
}

impl Query {
    pub fn new(query: &str) -> Self {
        let raw = query.trim().to_lowercase();
        let text = normalise(&raw);
        let numeric = |s: &str| !s.is_empty() && s.chars().all(|c| c.is_ascii_digit() || c == '.');
        let mut phrases: Vec<String> = Vec::new();
        for word in text.split(' ').filter(|w| !w.is_empty()) {
            if let Some(last) = phrases.last_mut()
                && ((word == "x" && last.ends_with(|c: char| c.is_ascii_digit() || c == '.'))
                    || (numeric(word) && last.ends_with(" x")))
            {
                last.push(' ');
                last.push_str(word);
                continue;
            }
            phrases.push(word.to_owned());
        }
        Self { raw, text, phrases }
    }
}

/// Everything about one part a search can find it by.
pub struct Haystack<'a> {
    pub designation: &'a str,
    pub description: &'a str,
    /// Its `!KEYWORDS`, [`normalise`]d.
    pub keywords: &'a [String],
    /// The numbers its aliases go by, lower-case.
    pub aliases: &'a [String],
    /// Its category's name, [`normalise`]d.
    pub category: &'a str,
}

/// How well a part matches a search, lower being better; `None` is no match.
///
/// The ranking is the one [`rank_match`] always had — the exact part number,
/// then a prefix, then anywhere inside — compared on [`normalise`]d text, so
/// "2x4", "2 x 4" and the library's own "2 x  4" are one search. Below those
/// comes rank 3: every word of the search found *somewhere* the part is
/// known by — its description in any order, its keywords, its category, the
/// numbers its aliases go by. An alias number typed exactly ranks with a
/// prefix: it is the part, under a name the library keeps for it.
pub fn rank_part(query: &Query, part: &Haystack<'_>) -> Option<u8> {
    if query.raw.is_empty() {
        return Some(2);
    }
    let designation = part.designation.to_lowercase();
    let description = normalise(part.description);
    let (raw, text) = (query.raw.as_str(), query.text.as_str());

    if designation == raw {
        return Some(0);
    }
    if part.aliases.iter().any(|a| a == raw)
        || description.starts_with(text)
        || designation.starts_with(raw)
    {
        return Some(1);
    }
    if description.contains(text) || designation.contains(raw) {
        return Some(2);
    }
    let found = |phrase: &str| {
        description.contains(phrase)
            || designation.contains(phrase)
            || part.category.contains(phrase)
            || part.keywords.iter().any(|k| k.contains(phrase))
            || part.aliases.iter().any(|a| a.contains(phrase))
    };
    query.phrases.iter().all(|p| found(p)).then_some(3)
}

/// Text as a search compares it: lower-case, single-spaced, and a run of
/// dimensions spelled one way. "Brick  2 x  4", "brick 2x4" and "BRICK 2 X 4"
/// all come out "brick 2 x 4"; "1x2x3" is "1 x 2 x 3". A word with letters
/// other than the `x` in it is left alone, so a part number such as
/// "3626bpx1" is not taken apart.
pub fn normalise(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.to_lowercase().split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        let dims = word.contains('x')
            && word.chars().any(|c| c.is_ascii_digit())
            && word.chars().all(|c| c.is_ascii_digit() || c == '.' || c == 'x');
        if !dims {
            out.push_str(word);
            continue;
        }
        // "2x4" → "2 x 4", and a half-typed "2x" → "2 x", which is what a
        // prefix of "2 x 4" looks like.
        let mut first = true;
        for piece in word.split('x') {
            if !first {
                if !out.ends_with(' ') && !out.is_empty() {
                    out.push(' ');
                }
                out.push('x');
            }
            if !piece.is_empty() {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
                out.push_str(piece);
            }
            first = false;
        }
    }
    out
}

/// Nominal stud pitch, re-exported so downstream crates need not import
/// `litor_model` just for a constant.
pub const STUD_PITCH: f32 = LDU_PER_STUD;

/// Locate an LDraw parts library.
///
/// `LITOR_LDRAW_PATH` wins; otherwise `assets/ldraw` is looked for from the
/// working directory upward, so the app works whether it is launched from the
/// workspace root or from a crate directory.
/// Where the Rebrickable catalogue dump lives, if it has been downloaded.
///
/// Searched the same way as the parts library, and just as optional: without
/// it the editor behaves exactly as it did before.
pub fn default_rebrickable_path() -> Option<std::path::PathBuf> {
    if let Ok(explicit) = std::env::var("LITOR_REBRICKABLE_PATH") {
        let path = std::path::PathBuf::from(explicit);
        return path.join("elements.csv").is_file().then_some(path);
    }
    find_upward("assets/rebrickable", "elements.csv")
}

/// The LDraw library to open: `LITOR_LDRAW_PATH`, or `assets/ldraw` from
/// the working directory upward (see the note above).
///
/// Without either, an installed library is looked for where people put one
/// ([`ldraw_candidates`]) — on Windows only, for now: on the Mac a library
/// has always been named, by `LITOR_LDRAW_PATH` or Preferences.
pub fn default_ldraw_path() -> Option<std::path::PathBuf> {
    if let Ok(explicit) = std::env::var("LITOR_LDRAW_PATH") {
        let path = std::path::PathBuf::from(explicit);
        return path.join("parts").is_dir().then_some(path);
    }
    find_upward("assets/ldraw", "parts").or_else(|| {
        ldraw_candidates(cfg!(windows), &host_env).into_iter().find(|p| p.join("parts").is_dir())
    })
}

/// Where an installed LDraw library usually is, most likely first.
///
/// On Windows: `%USERPROFILE%\ldraw` (where LDraw's own guides put it),
/// `C:\LDraw` (the all-in-one installer's), then BrickLink Studio's copy
/// under Program Files, which is a complete library. Elsewhere nothing: on
/// macOS a library is named by `LITOR_LDRAW_PATH`, Preferences or
/// `assets/ldraw`, as it always was. `env` reads the environment, so a test
/// can hand one in.
pub fn ldraw_candidates(windows: bool, env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> Vec<std::path::PathBuf> {
    use std::path::PathBuf;
    if !windows {
        return Vec::new();
    }
    let mut out = Vec::new();
    if let Some(profile) = env("USERPROFILE") {
        out.push(PathBuf::from(profile).join("ldraw"));
    }
    out.push(PathBuf::from(r"C:\LDraw"));
    out.push(studio_dir(windows, env).join("ldraw"));
    out
}

/// Where BrickLink Studio is installed: `/Applications/Studio 2.0` on the
/// Mac, `%ProgramFiles%\Studio 2.0` on Windows (`C:\Program Files` when the
/// variable is missing).
pub fn studio_dir(windows: bool, env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> std::path::PathBuf {
    use std::path::PathBuf;
    if windows {
        let programs = env("ProgramFiles").map_or_else(|| PathBuf::from(r"C:\Program Files"), PathBuf::from);
        programs.join("Studio 2.0")
    } else {
        PathBuf::from("/Applications/Studio 2.0")
    }
}

/// [`STUDIO_UNOFFICIAL`] on either platform: the same folder under
/// [`studio_dir`].
pub fn studio_unofficial(windows: bool, env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> std::path::PathBuf {
    studio_dir(windows, env).join("ldraw").join("UnOfficial")
}

/// [`STUDIO_COLOR_TABLE`] on either platform.
pub fn studio_color_table(windows: bool, env: &dyn Fn(&str) -> Option<std::ffi::OsString>) -> std::path::PathBuf {
    studio_dir(windows, env).join("data").join("StudioColorDefinition.txt")
}

/// The process environment, as the functions above read it; an empty
/// variable is a missing one.
pub(crate) fn host_env(key: &str) -> Option<std::ffi::OsString> {
    std::env::var_os(key).filter(|v| !v.is_empty())
}

/// Where Studio keeps the parts LDraw has not certified yet.
///
/// The official library is not the whole of LDraw: a part sits on the Parts
/// Tracker for months or years before it is certified, and Studio ships its
/// own copy of the tracker plus its own `bl_*` numbers. A model that names one
/// of those does not have a broken reference — this library simply has not
/// caught up. Against the shipped sample it is the difference between 27
/// parts missing and 8.
///
/// Nothing is copied. The directory is read where it already is, so this only
/// helps a machine that has Studio installed, and Litor ships no BrickLink
/// files of its own.
pub const STUDIO_UNOFFICIAL: &str = "/Applications/Studio 2.0/ldraw/UnOfficial";

/// Studio's colour cross-reference: Studio ↔ BrickLink ↔ LDraw ↔ LDD codes
/// and names for the same colour. See [`availability::CrossReference`].
pub const STUDIO_COLOR_TABLE: &str = "/Applications/Studio 2.0/data/StudioColorDefinition.txt";

/// Extra part libraries to fall back on, in order.
///
/// `LITOR_LDRAW_EXTRA` is a list written like `PATH` (`:` between folders,
/// `;` on Windows, where `:` is part of `C:\`) and replaces the search
/// entirely — including with an empty value, which is how to turn this off.
/// Otherwise it is Studio's unofficial parts when Studio is installed
/// ([`studio_unofficial`]).
pub fn extra_ldraw_paths() -> Vec<std::path::PathBuf> {
    if let Some(explicit) = std::env::var_os("LITOR_LDRAW_EXTRA") {
        return std::env::split_paths(&explicit)
            .filter(|p| !p.as_os_str().is_empty())
            .filter(|p| p.join("parts").is_dir())
            .collect();
    }
    let studio = studio_unofficial(cfg!(windows), &host_env);
    if studio.join("parts").is_dir() { vec![studio] } else { Vec::new() }
}

/// Look for `relative` from the working directory upward, accepting it only if
/// it contains `probe`.
///
/// The walk is what lets `cargo run -p litor_render --example offscreen` and a
/// launch from the workspace root both find `assets/`; the probe is what keeps
/// an empty directory of the right name from being mistaken for the real
/// thing.
pub fn find_upward(relative: &str, probe: &str) -> Option<std::path::PathBuf> {
    let mut dir = std::env::current_dir().ok()?;
    loop {
        let candidate = dir.join(relative);
        if candidate.join(probe).exists() {
            return Some(candidate);
        }
        if !dir.pop() {
            return None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_looks_for_a_library_where_people_install_one() {
        use std::ffi::OsString;
        use std::path::PathBuf;
        let env = |key: &str| match key {
            "USERPROFILE" => Some(OsString::from(r"C:\Users\a")),
            "ProgramFiles" => Some(OsString::from(r"D:\Programs")),
            _ => None,
        };
        assert_eq!(
            ldraw_candidates(true, &env),
            vec![
                PathBuf::from(r"C:\Users\a").join("ldraw"),
                PathBuf::from(r"C:\LDraw"),
                PathBuf::from(r"D:\Programs").join("Studio 2.0").join("ldraw"),
            ]
        );
        assert_eq!(
            studio_unofficial(true, &env),
            PathBuf::from(r"D:\Programs").join("Studio 2.0").join("ldraw").join("UnOfficial")
        );
        assert_eq!(
            studio_color_table(true, &env),
            PathBuf::from(r"D:\Programs").join("Studio 2.0").join("data").join("StudioColorDefinition.txt")
        );
        // No profile, no ProgramFiles: the usual places.
        let bare = |_: &str| None;
        assert_eq!(
            ldraw_candidates(true, &bare),
            vec![PathBuf::from(r"C:\LDraw"), PathBuf::from(r"C:\Program Files").join("Studio 2.0").join("ldraw")]
        );
        // The Mac keeps what it had: Studio's own paths, no guessing at a
        // primary library.
        assert!(ldraw_candidates(false, &env).is_empty());
        assert_eq!(studio_unofficial(false, &env), PathBuf::from(STUDIO_UNOFFICIAL));
        assert_eq!(studio_color_table(false, &env), PathBuf::from(STUDIO_COLOR_TABLE));
    }

    /// The real library, scanned once for the whole binary.
    ///
    /// Every test below wants the same read-only view of it, and the scan is
    /// seconds; see [`Catalog::shared`].
    fn ldraw_catalog() -> Option<&'static Catalog> {
        // The guard asks the same question `shared` does, so a library that
        // is found here is the one the catalog holds; otherwise every test
        // below would run against the built-in fallback and fail rather than
        // skip.
        if default_ldraw_path().is_none() {
            skip::no_library();
            return None;
        }
        Some(Catalog::shared())
    }

    /// A catalog of this library that nothing else has touched.
    ///
    /// Only for the two tests below that assert on `resolved_count`: they are
    /// about the lazy-resolve cache itself, so a catalog another test has
    /// already pulled a brick out of would tell them nothing. Everything else
    /// wants [`ldraw_catalog`], which is shared and therefore free.
    fn fresh_ldraw_catalog() -> Option<Catalog> {
        if default_ldraw_path().is_none() {
            skip::no_library();
            return None;
        }
        Some(Catalog::with_default_ldraw())
    }

    #[test]
    fn a_renumbered_part_still_resolves_for_an_importer() {
        let Some(c) = ldraw_catalog() else { return };
        // 3665 was renumbered 3665a in 2018. The palette lists only the new
        // number — as it should — but a model from before then says 3665.
        assert!(c.find("3665").is_none(), "a redirect must stay out of the palette");
        let id = c.find_redirecting("3665").expect("3665 -> 3665a");
        assert_eq!(c.designation(id), "3665a");
    }

    #[test]
    fn an_alias_resolves_to_the_mould_it_is_an_alias_of() {
        let Some(c) = ldraw_catalog() else { return };
        // 99563 and 96910 turned out to be the same chamfered tile.
        assert!(c.find("99563").is_none());
        let id = c.find_redirecting("99563").expect("99563 -> 96910");
        assert_eq!(c.designation(id), "96910");
    }

    #[test]
    fn a_part_that_is_simply_absent_still_comes_back_as_absent() {
        let Some(c) = ldraw_catalog() else { return };
        // Following redirects must not turn a miss into a wrong hit.
        assert!(c.find_redirecting("nosuchpart9999").is_none());
        // `stud` is real, and is a primitive rather than a part. Resolving it
        // as something to place would put a bare stud in the model.
        assert!(c.find_redirecting("stud").is_none());
    }

    #[test]
    fn the_library_says_which_release_it_is() {
        let Some(c) = ldraw_catalog() else { return };
        let release = c.release().expect("a library says something of its release");
        let update = release.update.expect("LDraw.org's library names its update");
        assert!(update >= release::Update { year: 2020, number: 1 }, "{update}");
        assert!(Catalog::new().release().is_none(), "the stand-ins are no release");
    }

    #[test]
    fn an_uncertified_library_fills_gaps_without_inventing_categories() {
        let Some(c) = ldraw_catalog() else { return };
        if c.unofficial_count() == 0 {
            return; // no second library on this machine
        }
        // Most parts declare no `!CATEGORY`, so it is guessed from the first
        // word of the description. That rule is sound across a curated library
        // and not across an uncertified one, where it produced 409 categories
        // from 89 — a filter with one part in most of its entries.
        assert!(
            (50..200).contains(&c.categories().len()),
            "{} categories",
            c.categories().len()
        );
        // And the gaps really are filled.
        let id = c.find_redirecting("5414").expect("an uncertified part");
        assert!(c.is_unofficial(id));
        assert!(!c.is_unofficial(c.find("3001").unwrap()), "3001 is certified");
    }

    #[test]
    fn an_ordinary_part_is_found_without_the_library_being_consulted() {
        let Some(c) = ldraw_catalog() else { return };
        assert_eq!(c.find_redirecting("3001"), c.find("3001"));
    }

    #[test]
    fn procedural_catalog_designations_are_unique() {
        let c = Catalog::new();
        let mut seen = std::collections::HashSet::new();
        for (_, designation, _) in c.browse() {
            assert!(seen.insert(designation.to_owned()), "duplicate {designation}");
        }
    }

    #[test]
    fn every_procedural_part_has_a_mesh() {
        let c = Catalog::new();
        for (id, designation, _) in c.browse().collect::<Vec<_>>() {
            let m = c.mesh(id);
            assert!(!m.vertices.is_empty(), "{designation} has no vertices");
            assert_eq!(m.indices.len() % 3, 0, "{designation} indices not triangles");
        }
    }

    #[test]
    fn find_accepts_a_designation_with_or_without_the_suffix() {
        let c = Catalog::new();
        let id = c.find("3001").expect("2x4 brick present");
        assert_eq!(c.find("3001.dat"), Some(id));
        assert_eq!(c.part(id).name, "Brick 2 x 4");
    }

    #[test]
    fn tiles_have_no_studs() {
        let c = Catalog::new();
        let id = c.find("3069b").unwrap();
        assert_eq!(c.part(id).top_stud_count(), 0);
    }

    #[test]
    fn brick_is_three_plates() {
        let c = Catalog::new();
        let brick = c.part(c.find("3001").unwrap()).height_ldu();
        let plate = c.part(c.find("3020").unwrap()).height_ldu();
        assert!((brick - plate * 3.0).abs() < f32::EPSILON);
    }

    #[test]
    fn footprints_are_read_off_part_names() {
        assert_eq!(parse_footprint("Brick 2 x 4"), Some((GridSize::new(4, 3, 2), true)));
        assert_eq!(parse_footprint("Plate 2 x 4"), Some((GridSize::new(4, 1, 2), true)));
        assert_eq!(parse_footprint("Tile 1 x 2"), Some((GridSize::new(2, 1, 1), false)));
        // A trailing clause does not change the footprint.
        assert_eq!(
            parse_footprint("Brick 2 x 4 with Studs on Side"),
            Some((GridSize::new(4, 3, 2), true))
        );
        // A third dimension is height in bricks.
        assert_eq!(parse_footprint("Brick 1 x 2 x 3"), Some((GridSize::new(2, 9, 1), true)));
        // Anything else has to be measured instead.
        assert_eq!(parse_footprint("Slope Brick 45 2 x 4"), None);
        assert_eq!(parse_footprint("Technic Axle 3"), None);
    }

    #[test]
    fn an_exact_part_number_outranks_everything() {
        assert_eq!(rank_match("3001", "3001", "Brick 2 x 4"), Some(0));
        assert_eq!(rank_match("3001", "3001a", "Brick 2 x 4 Variant"), Some(1));
    }

    #[test]
    fn a_prefix_match_outranks_one_buried_in_the_middle() {
        let prefix = rank_match("brick", "3001", "Brick 2 x 4");
        let buried = rank_match("brick", "11477dy8", "Slope Brick Curved 2 x 1 with Sticker");
        assert!(prefix < buried, "{prefix:?} should beat {buried:?}");
    }

    #[test]
    fn a_non_match_is_dropped() {
        assert_eq!(rank_match("technic", "3001", "Brick 2 x 4"), None);
    }

    #[test]
    fn dimensions_are_one_search_however_they_are_spaced() {
        assert_eq!(normalise("Brick  2 x  4"), "brick 2 x 4");
        assert_eq!(normalise("brick 2x4"), "brick 2 x 4");
        assert_eq!(normalise("BRICK 2 X 4"), "brick 2 x 4");
        assert_eq!(normalise("1x2x3"), "1 x 2 x 3");
        assert_eq!(normalise("2.5x3"), "2.5 x 3");
        // Half typed, it is still a prefix of the whole.
        assert_eq!(normalise("brick 2x"), "brick 2 x");
        // A part number is not dimensions.
        assert_eq!(normalise("3626bpx1"), "3626bpx1");

        // The library writes double spaces; the search does not care.
        for typed in ["2x4", "2 x 4", "2X4", "brick 2x4"] {
            assert!(rank_match(typed, "3001", "Brick  2 x  4").is_some(), "{typed}");
        }
        assert_eq!(rank_match("1x2x3", "3245c", "Brick  1 x  2 x  3"), Some(2));
        assert_eq!(rank_match("brick 1x2x3", "3245c", "Brick  1 x  2 x  3"), Some(1));
    }

    #[test]
    fn words_in_any_order_rank_below_the_words_as_written() {
        let written = rank_match("brick 2x4", "3001", "Brick 2 x 4");
        let reordered = rank_match("2x4 brick", "3001", "Brick 2 x 4");
        assert_eq!(written, Some(1));
        assert_eq!(reordered, Some(3));
        // A dimension run is one phrase: "2" and "4" alone do not make it.
        assert_eq!(rank_match("2x4 brick", "3002", "Brick 2 x 3 with 4 Studs"), None);
    }

    #[test]
    fn keywords_aliases_and_categories_find_a_part_below_its_own_words() {
        let keywords = vec![normalise("BrickLink 3062"), normalise("Round")];
        let aliases = vec!["3062a".to_owned()];
        let hay = |category| Haystack {
            designation: "3062b",
            description: "Brick 1 x 1 Round with Hollow Stud",
            keywords: &keywords,
            aliases: &aliases,
            category,
        };
        let q = |s: &str| Query::new(s);
        // Its own number still wins outright.
        assert_eq!(rank_part(&q("3062b"), &hay("brick")), Some(0));
        // An alias's number, exactly, is as good as a prefix.
        assert_eq!(rank_part(&q("3062a"), &hay("brick")), Some(1));
        // A keyword finds it, below anything its description says.
        assert_eq!(rank_part(&q("bricklink"), &hay("brick")), Some(3));
        // So does its category, when the description does not name it.
        assert_eq!(rank_part(&q("minifig hollow"), &hay("minifig accessory")), Some(3));
        assert_eq!(rank_part(&q("technic"), &hay("brick")), None);
    }

    #[test]
    fn an_empty_query_matches_everything_equally() {
        assert_eq!(rank_match("", "3001", "Brick 2 x 4"), Some(2));
        assert_eq!(rank_match("", "11477dy8", "Slope Brick Curved with Sticker"), Some(2));
    }

    #[test]
    fn searching_the_procedural_catalog_ranks_exact_numbers_first() {
        let c = Catalog::new();
        let (hits, total) = c.search("3001", None, 10);
        assert_eq!(c.designation(hits[0]), "3001");
        assert!(total >= 1);

        let brick_category = c
            .categories()
            .iter()
            .position(|info| info.name == "Brick")
            .map(|i| CategoryId(i as u16))
            .expect("the procedural catalog has bricks");
        let (bricks, total) = c.search("brick", Some(brick_category), 100);
        assert_eq!(bricks.len(), total, "all bricks fit under the limit");
        assert!(bricks.iter().all(|id| c.category(*id) == brick_category));
    }

    #[test]
    fn a_library_search_finds_parts_by_spacing_keyword_and_alias() {
        let Some(c) = ldraw_catalog() else { return };
        let first = |q: &str| c.search(q, None, 5).0.first().map(|id| c.designation(*id).to_owned());
        // The exact number still comes first.
        assert_eq!(first("3001").as_deref(), Some("3001"));
        // "2x4" is the library's "2 x  4".
        let (hits, _) = c.search("brick 2x4", None, 5);
        assert!(hits.iter().any(|id| c.designation(*id) == "3001"), "{:?}", hits.iter().map(|i| c.designation(*i)).collect::<Vec<_>>());
        // 11153 is an alias of the curved slope 61678, which is not listed
        // under its own number.
        assert_eq!(first("11153").as_deref(), Some("61678"));
        // An alias is no entry of its own (a model naming it is followed to
        // the part), and nothing hidden — an obsolete `~` part, or one an
        // alias points at — is offered by a search, by any of its names.
        assert!(c.find("11153").is_none());
        for q in ["11153", "bricklink", "set 6260", "brick 2x4", "obsolete"] {
            let (hits, _) = c.search(q, None, usize::MAX);
            assert!(hits.iter().all(|id| !c.entries[id.0 as usize].hidden), "{q}");
        }
        // A BrickLink number in `!KEYWORDS`.
        let (hits, _) = c.search("bricklink 3062", None, 20);
        assert!(hits.iter().any(|id| c.designation(*id).starts_with("3062")));
    }

    #[test]
    fn a_library_search_puts_plain_parts_above_sticker_variants() {
        let Some(c) = ldraw_catalog() else { return };
        let (hits, total) = c.search("brick", None, 20);
        assert!(total > 1_000, "only {total} matches for 'brick'");

        // Every part number long enough to be a printed or sticker variant
        // should have been pushed past the first screenful.
        for id in &hits {
            let description = c.description(*id);
            assert!(
                description.len() < 60,
                "'{description}' should not be in the first 20 results"
            );
        }
        assert!(
            hits.iter().any(|id| c.description(*id).starts_with("Brick ")),
            "a plain brick should be near the top"
        );
    }

    #[test]
    fn an_obsolete_part_is_found_for_a_model_and_not_offered_in_the_browser() {
        // `~` parts are not ones to build with today, and the browser leaves
        // them out. A model built before they were made obsolete names them
        // anyway, and so does a flexible hose, which is made of segments.
        let Some(c) = ldraw_catalog() else { return };
        for designation in ["3660a", "6190", "754"] {
            let id = c.find(designation).unwrap_or_else(|| panic!("{designation} is in the library"));
            assert!(c.description(id).starts_with('~'), "{designation}");
            assert!(c.browse().all(|(b, ..)| b != id), "{designation} is not offered");
            assert!(!c.mesh(id).indices.is_empty(), "{designation} has its shape");
        }
        // And `3660`, moved to `3660a`, now lands on it.
        assert_eq!(c.find_redirecting("3660"), c.find("3660a"));
        let obsolete = c.find("6190");
        assert!(!c.search("6190", None, 100).0.iter().any(|id| Some(*id) == obsolete), "nor does a search");
    }

    #[test]
    fn parts_a_model_brings_join_the_catalog_and_nothing_moves() {
        let Some(c) = ldraw_catalog() else { return };
        let brick = c.find("3001").unwrap();
        let files = vec![
            ("parts/mypart.dat".to_owned(), "0 Brick 1 x 1 Mine\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s/mypart s01.dat\n".to_owned()),
            ("parts/s/mypart s01.dat".to_owned(), "0 ~Mine Sub\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 3005.dat\n".to_owned()),
            // The library's own number keeps the library's part.
            ("parts/3001.dat".to_owned(), "0 Not a brick\n".to_owned()),
            ("parts/textures/x.png".to_owned(), String::new()),
        ];
        let (more, added) = c.with_parts(&files).expect("a library to add to");
        assert_eq!(added, vec!["mypart".to_owned()], "a part, not its subpart");
        assert_eq!(more.find("3001"), Some(brick), "every id stays what it was");
        assert_eq!(more.description(brick), c.description(brick));
        let mine = more.find("mypart").unwrap();
        assert!(mine.0 as usize >= c.entries.len(), "after everything that was there");
        assert!(more.is_unofficial(mine));
        assert_eq!(more.len(), c.len() + 1);
        // Its geometry is the 1 x 1 brick it is made of, through its subpart.
        let xs: Vec<f32> = more.mesh(mine).vertices.iter().map(|v| v.position[0]).collect();
        let width = xs.iter().copied().fold(f32::MIN, f32::max) - xs.iter().copied().fold(f32::MAX, f32::min);
        assert!((width - 20.0).abs() < 0.5, "{width}");
        assert!(c.find("mypart").is_none(), "the catalog it came from is unchanged");
    }

    fn tiny_png(width: u32, height: u32, rgba: [u8; 4]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, width, height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let data: Vec<u8> = (0..width * height).flat_map(|_| rgba).collect();
        encoder.write_header().unwrap().write_image_data(&data).unwrap();
        out
    }

    /// A tile whose top is a texture, as a model carries it.
    const STICKER: &str = "0 Tile 1 x 1 with Sticker Mine\n0 BFC CERTIFY CCW\n\
0 !TEXMAP START PLANAR -10 -8 -10 10 -8 -10 -10 -8 10 sticker.png\n\
0 !: 4 16 -10 -8 -10 -10 -8 10 10 -8 10 10 -8 -10\n\
0 !TEXMAP FALLBACK\n\
4 4 -10 -8 -10 -10 -8 10 10 -8 10 10 -8 -10\n\
0 !TEXMAP END\n\
1 16 0 0 0 1 0 0 0 1 0 0 0 1 3070b.dat\n";

    #[test]
    fn a_carried_part_draws_the_image_the_model_carries() {
        let Some(c) = ldraw_catalog() else { return };
        let (more, _) = c.with_parts(&[("parts/mysticker.dat".to_owned(), STICKER.to_owned())]).unwrap();
        let id = more.find("mysticker").unwrap();
        // Without the image: the plain stand-in, and a word about it.
        let plain = more.mesh(id);
        assert!(!plain.is_textured());
        assert_eq!(plain.missing_textures, vec![("sticker.png".to_owned(), texture::TextureError::Missing)]);
        assert!(plain.vertex_colors.contains(&4), "the fallback's red is drawn");

        let images = vec![("sticker.png".to_owned(), tiny_png(4, 2, [0, 0, 255, 255]))];
        let with = more.with_images(&images).unwrap();
        assert_eq!(with.find("mysticker"), Some(id));
        let mesh = with.mesh(id);
        assert!(mesh.is_textured() && mesh.missing_textures.is_empty());
        assert_eq!(mesh.textures.len(), 1);
        assert_eq!((mesh.textures[0].image.width, mesh.textures[0].image.height), (4, 2));
        assert_eq!(mesh.textures[0].count, 6, "the two triangles of the textured quad");
        assert_eq!(mesh.uvs.len(), mesh.vertices.len());
        assert!(!mesh.vertex_colors.contains(&4), "and not the fallback");
        // Inside the body, so every level of detail draws it.
        let span = mesh.textured_span();
        assert!(span.end <= mesh.lod_indices[LOD_LEVELS_FOR_TEST - 1], "{span:?} {:?}", mesh.lod_indices);
        for v in &mesh.indices[span.start as usize..span.end as usize] {
            let uv = mesh.uvs[*v as usize];
            assert!((0.0..=1.0).contains(&uv[0]) && (0.0..=1.0).contains(&uv[1]), "{uv:?}");
        }

        // An image that is not one: drawn in the face's colour, and said.
        let broken = more.with_images(&[("sticker.png".to_owned(), b"nope".to_vec())]).unwrap();
        let mesh = broken.mesh(id);
        assert!(!mesh.is_textured());
        assert!(matches!(mesh.missing_textures.as_slice(), [(name, texture::TextureError::Unreadable(_))] if name == "sticker.png"));
    }

    const LOD_LEVELS_FOR_TEST: usize = geometry::LOD_LEVELS;

    #[test]
    fn the_librarys_textured_parts_carry_their_images() {
        let Some(c) = ldraw_catalog() else { return };
        for number in ["13710f", "61287p01"] {
            let Some(id) = c.find(number) else { continue };
            let mesh = c.mesh(id);
            assert!(mesh.is_textured(), "{number}: {:?}", mesh.missing_textures);
            assert_eq!(mesh.uvs.len(), mesh.vertices.len());
            let span = mesh.textured_span();
            assert!(span.end <= mesh.lod_indices[LOD_LEVELS_FOR_TEST - 1]);
            assert_eq!(mesh.textures.iter().map(|t| t.count).sum::<u32>(), span.end - span.start);
        }
        // Parts that share an image share one decoded copy.
        if let (Some(a), Some(b)) = (c.find("61287p01"), c.find("61287p02")) {
            let (a, b) = (c.mesh(a), c.mesh(b));
            let shared = a.textures.iter().any(|t| b.textures.iter().any(|u| Arc::ptr_eq(&t.image, &u.image)));
            let same_names = a.textures.iter().any(|t| b.textures.iter().any(|u| t.image.name == u.image.name));
            assert_eq!(shared, same_names);
        }
    }

    #[test]
    fn limit_caps_the_result_list_but_not_the_count() {
        let Some(c) = ldraw_catalog() else { return };
        let (hits, total) = c.search("", None, 25);
        assert_eq!(hits.len(), 25);
        assert_eq!(total, c.len());
    }

    #[test]
    fn the_procedural_catalog_interns_its_three_categories() {
        let c = Catalog::new();
        let names: Vec<&str> = c.categories().iter().map(|i| i.name.as_str()).collect();
        assert_eq!(names, ["Brick", "Plate", "Tile"], "sorted, deduplicated");

        let counted: usize = c.categories().iter().map(|i| i.parts).sum();
        assert_eq!(counted, c.len(), "every part is counted exactly once");
        assert_eq!(c.category_of(c.find("3001").unwrap()), "Brick");
        assert_eq!(c.category_of(c.find("3069b").unwrap()), "Tile");
    }

    #[test]
    fn an_unknown_category_resolves_to_a_name_rather_than_panicking() {
        let c = Catalog::new();
        assert_eq!(c.category_name(CategoryId(9999)), "Unsorted");
    }

    #[test]
    fn the_library_catalog_has_the_full_taxonomy() {
        let Some(c) = ldraw_catalog() else { return };
        let categories = c.categories();
        assert!(
            (50..200).contains(&categories.len()),
            "{} categories is not a plausible taxonomy",
            categories.len()
        );

        // Sorted by name, deduplicated, and every part accounted for.
        assert!(categories.windows(2).all(|w| w[0].name < w[1].name));
        let counted: usize = categories.iter().map(|i| i.parts).sum();
        assert_eq!(counted, c.len());

        for expected in ["Brick", "Plate", "Tile", "Slope", "Technic", "Minifig"] {
            let info = categories
                .iter()
                .find(|i| i.name == expected)
                .unwrap_or_else(|| panic!("no {expected} category"));
            assert!(info.parts > 0);
        }
    }

    #[test]
    fn filtering_by_category_returns_only_that_category() {
        let Some(c) = ldraw_catalog() else { return };
        let slope = c
            .categories()
            .iter()
            .position(|i| i.name == "Slope")
            .map(|i| CategoryId(i as u16))
            .expect("slopes exist");
        let expected = c.categories()[slope.0 as usize].parts;

        let (hits, total) = c.search("", Some(slope), 50);
        assert_eq!(total, expected, "the count should match the table");
        assert!(hits.iter().all(|id| c.category(*id) == slope));
    }

    #[test]
    fn a_catalog_without_ldraw_still_works() {
        let c = Catalog::with_ldraw("/nonexistent");
        assert!(!c.has_ldraw());
        assert_eq!(c.len(), 20);
        assert_eq!(c.color_name(4), "Red");
        assert_eq!(c.palette().len(), 12, "the built-in shortlist");
    }

    // -- library-backed ------------------------------------------------------

    #[test]
    fn the_library_catalog_lists_everything_without_loading_it() {
        let Some(c) = fresh_ldraw_catalog() else { return };
        assert!(c.len() > 15_000, "only {} parts listed", c.len());
        assert_eq!(c.resolved_count(), 0, "listing must not load geometry");

        // Browsing is index-only too.
        let names: Vec<_> = c.browse().take(50).collect();
        assert_eq!(names.len(), 50);
        assert_eq!(c.resolved_count(), 0);
    }

    #[test]
    fn a_part_resolves_on_first_use_and_is_then_cached() {
        let Some(c) = fresh_ldraw_catalog() else { return };
        let id = c.find("3001").expect("2x4 brick");
        assert_eq!(c.resolved_count(), 0);

        let def = c.part(id);
        assert_eq!(c.resolved_count(), 1);
        assert_eq!(def.size, GridSize::new(4, 3, 2));
        assert_eq!(def.size_grade, DataGrade::Curated, "the name states the footprint");
        assert!(c.mesh(id).edges.len() > 50, "real parts ship hard edges");
        assert_eq!(c.resolved_count(), 1, "the second call must hit the cache");
    }

    #[test]
    fn an_edge_colour_is_the_tables_or_the_complement() {
        // Without the table: dark on a light colour, light on a dark one.
        let procedural = Catalog::new();
        assert_eq!(procedural.edge_color(15), [51, 51, 51], "white");
        assert_eq!(procedural.edge_color(0), [221, 221, 221], "black");
        // With it: LDConfig's EDGE.
        let Some(c) = ldraw_catalog() else { return };
        assert_ne!(c.edge_color(0), c.color(0).rgb, "black's edge is not black");
    }

    #[test]
    fn a_printed_part_keeps_the_colours_of_its_print() {
        let Some(c) = ldraw_catalog() else { return };
        // The standard grin: a head in the part's own colour, the face in
        // black on it.
        let head = c.mesh(c.find("3626bp01").expect("Minifig Head with Standard Grin"));
        assert!(head.is_printed());
        assert_eq!(head.vertex_colors.len(), head.vertices.len(), "one code per vertex");
        let codes: std::collections::BTreeSet<u16> = head.vertex_colors.iter().copied().collect();
        assert!(codes.contains(&geometry::MAIN_COLOUR), "the head itself takes the part's colour: {codes:?}");
        assert!(codes.contains(&0), "the face is printed in black: {codes:?}");
        // A face's three vertices agree: the colour is the face's.
        for tri in head.indices.chunks_exact(3) {
            let [a, b, d] = [0, 1, 2].map(|i| head.vertex_colors[tri[i] as usize]);
            assert!(a == b && b == d, "a face is one colour");
        }

        // A printed tile, the same.
        let tile = c.mesh(c.find("3069bp01").expect("a printed 1 x 2 tile"));
        assert!(tile.is_printed());
        assert!(tile.vertex_colors.iter().any(|code| *code != geometry::MAIN_COLOUR));

        // A plain part carries nothing.
        for plain in ["3001", "3626b", "3069b"] {
            let mesh = c.mesh(c.find(plain).expect(plain));
            assert!(!mesh.is_printed(), "{plain} is all its own colour");
            assert!(mesh.vertex_colors.is_empty());
        }
    }

    #[test]
    fn measured_weights_override_the_density_estimate() {
        let Some(c) = ldraw_catalog() else { return };
        let brick = c.part(c.find("3001").unwrap());
        assert_eq!(brick.weight_grade, DataGrade::Curated);
        assert!((brick.weight_g - 2.30).abs() < 1e-4);
    }

    #[test]
    fn parts_without_a_reference_weight_are_estimated_and_plausible() {
        let Some(c) = ldraw_catalog() else { return };
        // Brick 1 x 8 has no measured weight here; it should land between the
        // 1 x 6 (2.25 g) and twice the 1 x 4 (3.0 g).
        let id = c.find("3008").expect("Brick 1 x 8");
        let def = c.part(id);
        assert_eq!(def.weight_grade, DataGrade::Inferred);
        assert!((1.5..4.5).contains(&def.weight_g), "got {} g", def.weight_g);
    }

    #[test]
    fn a_part_the_name_cannot_size_is_measured_instead() {
        let Some(c) = ldraw_catalog() else { return };
        // "Slope Brick 45 2 x 1" — the prefix is not Brick/Plate/Tile, so the
        // footprint has to be measured.
        let id = c.find("3040b").expect("a slope");
        let def = c.part(id);
        assert_eq!(def.size_grade, DataGrade::Inferred);
        // One brick tall, and the studs must not be counted into that.
        assert_eq!(def.size.h, PLATES_PER_BRICK, "measured {} plates", def.size.h);
        assert!(def.has_top_studs);
    }

    #[test]
    fn measured_heights_agree_with_named_ones_for_ordinary_bricks() {
        let Some(c) = ldraw_catalog() else { return };
        // A Technic brick is named "Technic Brick 1 x 2 with Hole", so its size
        // is measured — but it is still exactly one brick tall.
        let id = c.find("3700").expect("Technic Brick 1 x 2 with Hole");
        let def = c.part(id);
        assert_eq!(def.size_grade, DataGrade::Inferred);
        assert_eq!(def.size.h, PLATES_PER_BRICK);
        assert_eq!((def.size.w, def.size.d), (2, 1));
    }

    /// The footprint a name states must match the part's real bounding box.
    ///
    /// This is what caught the axis order being backwards: "Brick 2 x 4" is
    /// four studs along X, not two.
    #[test]
    fn declared_footprints_match_measured_geometry() {
        let Some(c) = ldraw_catalog() else { return };

        let sample: Vec<_> = c
            .browse()
            .filter(|(_, _, description)| parse_footprint(description).is_some())
            .map(|(id, designation, _)| (id, designation.to_owned()))
            .take(300)
            .collect();
        assert!(sample.len() > 100, "expected plenty of named footprints");

        let mut wrong = Vec::new();
        for (id, designation) in sample {
            let def = c.part(id);
            let mesh = c.mesh(id);
            let xs = mesh.vertices.iter().map(|v| v.position[0]);
            let zs = mesh.vertices.iter().map(|v| v.position[2]);
            let span = |it: &mut dyn Iterator<Item = f32>| {
                let (lo, hi) = it.fold((f32::MAX, f32::MIN), |(l, h), v| (l.min(v), h.max(v)));
                hi - lo
            };
            let width = span(&mut xs.into_iter());
            let depth = span(&mut zs.into_iter());

            // Trailing clauses can add a little overhang, so allow one stud.
            let ok = (width - def.size.w as f32 * LDU_PER_STUD).abs() <= LDU_PER_STUD
                && (depth - def.size.d as f32 * LDU_PER_STUD).abs() <= LDU_PER_STUD;
            if !ok {
                wrong.push(format!(
                    "{designation} '{}' declares {}x{} studs but measures {:.0}x{:.0} LDU",
                    def.name, def.size.w, def.size.d, width, depth
                ));
            }
        }

        // Some named parts legitimately overhang their grid cell; a systematic
        // axis error would show up as most of them failing, not a handful.
        let rate = wrong.len() as f32 / 300.0;
        assert!(
            rate < 0.25,
            "{:.0}% of declared footprints disagree with geometry:\n  {}",
            rate * 100.0,
            wrong.iter().take(10).cloned().collect::<Vec<_>>().join("\n  ")
        );
    }

    #[test]
    fn an_imported_part_carries_usable_levels_of_detail() {
        let Some(c) = ldraw_catalog() else { return };
        let mesh = c.mesh(c.find("3001").expect("Brick 2 x 4"));

        assert_eq!(mesh.lod_indices[0], mesh.indices.len() as u32);
        assert!(mesh.lod_indices[1] < mesh.lod_indices[0], "level 1 drops the tubes");
        assert!(mesh.lod_indices[2] < mesh.lod_indices[1], "level 2 drops the studs");

        // The whole point: the coarsest level is a small fraction of the whole.
        let ratio = mesh.lod_indices[2] as f32 / mesh.lod_indices[0] as f32;
        assert!(ratio < 0.25, "body is {:.0}% of the mesh", ratio * 100.0);
        assert!(mesh.lod_indices[2] > 0, "something must still be drawn");
    }

    #[test]
    fn ldraw_colours_replace_the_typed_values() {
        let Some(c) = ldraw_catalog() else { return };
        let red = c.color(4);
        assert_eq!(c.color_name(4), "Red", "LDraw names the colour too");
        // LDraw and BrickLink do not use the same swatches, and since we render
        // LDraw geometry, LDConfig is the one to follow.
        let builtin = palette::builtin();
        let typed = builtin.iter().find(|p| p.code == 4).unwrap();
        assert_ne!(red.rgb, typed.rgb);
    }

    #[test]
    fn the_palette_is_the_whole_official_table() {
        let Some(c) = ldraw_catalog() else { return };
        let palette = c.palette();
        assert!(palette.len() > 250, "only {} colours", palette.len());

        let mut seen = std::collections::HashSet::new();
        for color in palette {
            assert!(seen.insert(color.code), "duplicate code {}", color.code);
            assert!(color.group.is_pickable(), "{} is not paintable", color.name);
        }
        // 16 means "inherit the caller's colour" and 24 "the edge colour".
        // They resolve, so nothing vanishes, but they are not on offer.
        assert!(!seen.contains(&16) && !seen.contains(&24));
        assert_eq!(c.color_name(16), "Main Colour");
    }

    #[test]
    fn the_palette_keeps_the_files_grouping() {
        let Some(c) = ldraw_catalog() else { return };
        let groups = c.color_groups();
        assert_eq!(groups.first().map(|(g, _)| *g), Some(ColorGroup::Solid), "solid leads");

        let total: usize = groups.iter().map(|(_, n)| n).sum();
        assert_eq!(total, c.palette().len(), "every colour lands in one group");

        let solid = groups.iter().find(|(g, _)| *g == ColorGroup::Solid).unwrap().1;
        assert!(solid > 90, "only {solid} solid colours");
    }

    #[test]
    fn a_transparent_colour_carries_its_own_alpha() {
        let Some(c) = ldraw_catalog() else { return };
        // 47 is Trans Clear; the alpha is the file's, not a constant we picked.
        let trans = c.color(47);
        assert!(trans.is_blended(), "trans clear must reach the blended pass");
        assert!(c.color(4).linear()[3] == 1.0, "solid red stays opaque");
    }
}

#[cfg(test)]
mod availability_tests {
    use super::*;

    fn catalog() -> Option<Catalog> {
        let c = Catalog::with_default_ldraw();
        if !c.has_ldraw() {
            skip::no_library();
            return None;
        }
        // The Rebrickable dump is a download of its own, not part of the
        // LDraw library, and its absence is no reason to fail a run.
        c.has_availability().then_some(c)
    }

    #[test]
    fn a_brick_knows_the_colours_it_was_made_in() {
        let Some(c) = catalog() else { return };
        let brick = c.find("3001").expect("Brick 2 x 4");
        let (colors, source) = c.colors_for(brick).expect("3001 is a catalogued part");
        assert_eq!(source, availability::Source::Exact);
        assert!(colors.len() > 40, "a 2 x 4 has been made in plenty: {}", colors.len());
        // Red, white and black, at least.
        for code in [4u16, 15, 0] {
            assert!(colors.contains(&code), "missing colour {code}");
        }
        // Chrome gold is in the list, and that is not a mapping error: chrome
        // 2 x 4 bricks were really made. Modulex is the safe negative — a
        // different product line with its own moulds entirely.
        assert!(
            !colors.iter().any(|code| *code >= 30_000),
            "a System brick was never a Modulex colour"
        );
    }

    #[test]
    fn a_printed_part_is_unknown_rather_than_colourless() {
        let Some(c) = catalog() else { return };
        // Printed and sticker parts are named differently in the two
        // catalogues, and a printed part comes in the one colour it was
        // printed on anyway. Reporting "no colours" would hide it.
        let Some(printed) = c.find("3004prc") else { return };
        assert!(c.colors_for(printed).is_none());
    }

    /// The coverage this feature actually has, measured rather than hoped for.
    ///
    /// Plain parts — a number and maybe one mould letter — are the ones a
    /// builder picks a colour for. Printed and sticker parts make up most of
    /// the library and almost all of the misses.
    #[test]
    fn coverage_of_the_parts_a_builder_colours() {
        let Some(c) = catalog() else { return };
        let mut plain = 0;
        let mut known = 0;
        for index in 0..c.len() {
            let id = PartId(index as u16);
            let designation = c.designation(id);
            let plain_number = designation.len() >= 3
                && designation.chars().take_while(|d| d.is_ascii_digit()).count() >= 3
                && designation
                    .chars()
                    .skip_while(|d| d.is_ascii_digit())
                    .all(|d| d.is_ascii_lowercase())
                && designation.chars().filter(|d| d.is_ascii_lowercase()).count() <= 1;
            if !plain_number {
                continue;
            }
            plain += 1;
            if c.colors_for(id).is_some() {
                known += 1;
            }
        }
        let share = known as f32 / plain.max(1) as f32;
        assert!(plain > 5_000, "only {plain} plain parts");
        // Just over half, and the floor is set below the measured 55% rather
        // than at it: the number moves when either catalogue is updated, and a
        // test that fails on someone else's release is noise. What it guards
        // is the mapping breaking altogether.
        assert!(
            share > 0.45,
            "colour data covers only {:.0}% of plain parts ({known}/{plain})",
            share * 100.0
        );
    }
}
