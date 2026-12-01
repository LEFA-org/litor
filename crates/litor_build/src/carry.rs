//! What a model brings with it that no library has: its own part files, the
//! `!TEXMAP`s laid on its parts, and the images those use.
//!
//! An import reads them ([`litor_io::Imported`]), a `.litor` keeps them
//! ([`crate::project::Carried`]) and an LDraw export writes them back
//! ([`crate::export::to_exchange_carrying`]); all of this is kept so that
//! what the file held is still there after it has been through Litor. The
//! textures are drawn too, as parts of their own: see
//! [`crate::model_textures`].
//!
//! **A textured part that moves takes its texture with it.** A projection's
//! points and its `0 !:` lines are in the frame of the file the parts are
//! in, so each texture remembers where its parts stood when the projection
//! was where it is, and the export moves it by however far the first of
//! them has gone since. Parts of one texture moved apart from each other
//! leave it with the first. A texture goes out only while every part it
//! covers is still in the model: its `0 !:` lines usually are the textured
//! self of a stand-in, and a deleted part must not come back drawn by them.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet, VecDeque};

use glam::Mat4;
use litor_io::{Imported, ImportedTexture, TexMap};
use litor_model::PartInstanceId;
use serde::{Deserialize, Serialize};

/// A `!TEXMAP` as a project keeps it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedTexture {
    /// `NEXT`, which covers one part, rather than a `START` … `END` block.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub next: bool,
    /// The projection, the words after `START` or `NEXT`: `PLANAR x1 y1 z1
    /// … image.png`, in LDraw space where its parts stood in `parts`.
    pub map: String,
    /// The `0 !:` lines, without the `0 !:`, in the same frame.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<String>,
    /// The parts it covers.
    pub parts: Vec<TexturedPart>,
}

/// One part under a texture.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TexturedPart {
    pub id: u64,
    /// One of the plain stand-ins after `FALLBACK`, rather than a part the
    /// image is laid on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fallback: bool,
    /// Where it stood when the projection was where `map` says: its LDraw
    /// placement, the x, y and z axes and then the translation.
    pub at: [f32; 12],
}

impl SavedTexture {
    /// The images it names, gloss map too.
    pub fn images(&self) -> Vec<String> {
        litor_io::ldr::texture_images(&format!("0 !TEXMAP START {}", self.map))
    }
}

fn flat(t: [[f32; 3]; 4]) -> [f32; 12] {
    let mut out = [0.0; 12];
    for (slot, v) in out.iter_mut().zip(t.iter().flatten()) {
        *slot = *v;
    }
    out
}

fn matrix(t: &[f32; 12]) -> Mat4 {
    Mat4::from_cols_array(&[t[0], t[1], t[2], 0.0, t[3], t[4], t[5], 0.0, t[6], t[7], t[8], 0.0, t[9], t[10], t[11], 1.0])
}

/// The textures an import read, bound to the parts it placed: `placed[i]`
/// is the id `imported.parts[i]` was given, or `None` when it was not placed.
/// A texture none of whose parts was placed is not kept.
pub fn textures_of(imported: &Imported, placed: &[Option<PartInstanceId>]) -> Vec<SavedTexture> {
    let mut parts: Vec<Vec<TexturedPart>> = vec![Vec::new(); imported.textures.len()];
    for (part, id) in imported.parts.iter().zip(placed) {
        if let (Some(tag), Some(id)) = (part.texture, id)
            && let Some(slot) = parts.get_mut(tag.block)
        {
            slot.push(TexturedPart { id: id.0, fallback: tag.fallback, at: flat(part.transform) });
        }
    }
    imported
        .textures
        .iter()
        .zip(parts)
        .filter(|(_, parts)| !parts.is_empty())
        .map(|(texture, parts)| SavedTexture {
            next: texture.next,
            map: texture.map.words(),
            lines: texture.lines.clone(),
            parts,
        })
        .collect()
}

/// The textures to write, for parts that stand where `now` says (their
/// LDraw placement, by id; `None` for a part no longer in the model). Each
/// comes with the ids it covers and whether each is a stand-in.
///
/// Moved with the first of its parts; left out unless all of them are
/// there. See the module comment.
pub fn placed_textures(
    textures: &[SavedTexture],
    now: impl Fn(u64) -> Option<[[f32; 3]; 4]>,
) -> Vec<(ImportedTexture, Vec<(u64, bool)>)> {
    let mut out = Vec::new();
    for texture in textures {
        let Some(first) = texture.parts.first() else { continue };
        if texture.parts.iter().any(|p| now(p.id).is_none()) {
            continue;
        }
        let words: Vec<&str> = texture.map.split_whitespace().collect();
        let Some(map) = TexMap::parse(&words) else { continue };
        let Some(here) = now(first.id) else { continue };
        let here = flat(here);
        let unmoved = here.iter().zip(&first.at).all(|(a, b)| (a - b).abs() < 1e-3);
        let (map, lines) = if unmoved {
            (map, texture.lines.clone())
        } else {
            let by = matrix(&here) * matrix(&first.at).inverse();
            let lines = texture.lines.iter().map(|l| litor_io::ldr::moved_line(l, &by, 16)).collect();
            (map.moved(&by), lines)
        };
        let parts = texture.parts.iter().map(|p| (p.id, p.fallback)).collect();
        out.push((ImportedTexture { next: texture.next, map, lines }, parts));
    }
    out
}

/// `parts/s/x.dat` → `s/x.dat`: a part file's path as its references name
/// it, the way the library compares names.
pub fn file_key(path: &str) -> String {
    let path = path.replace('\\', "/").to_lowercase();
    let path = path.trim_start_matches('/');
    path.strip_prefix("parts/").or_else(|| path.strip_prefix("p/")).unwrap_or(path).to_owned()
}

/// `3001` → `3001.dat`, as a part line names it.
fn part_key(designation: &str) -> String {
    let lower = designation.replace('\\', "/").to_lowercase();
    if lower.ends_with(".dat") || lower.ends_with(".ldr") { lower } else { format!("{lower}.dat") }
}

/// The files an LDraw text refers to, by key: every part line's, the
/// `0 !:` ones a texture draws included.
fn references(text: &str) -> impl Iterator<Item = String> + '_ {
    text.lines().filter_map(|line| {
        let line = line.trim_start();
        let line = line.strip_prefix("0 !:").map_or(line, str::trim_start);
        let tokens: Vec<&str> = line.split_whitespace().collect();
        (tokens.first() == Some(&"1") && tokens.len() >= 15).then(|| part_key(&tokens[14..].join(" ")))
    })
}

/// The part files the model reaches: those its parts are, and whatever
/// those refer to in turn. `designations` are the parts placed and kept as
/// markers; `lines` any other LDraw text that names parts, a texture's
/// `0 !:` lines.
pub fn reached<'a>(
    files: impl IntoIterator<Item = (&'a String, &'a String)>,
    designations: impl IntoIterator<Item = &'a str>,
    lines: impl IntoIterator<Item = &'a str>,
) -> BTreeMap<String, String> {
    let mut by_key: HashMap<String, Vec<(&String, &String)>> = HashMap::new();
    for (path, text) in files {
        by_key.entry(file_key(path)).or_default().push((path, text));
    }
    let mut queue: VecDeque<String> = designations.into_iter().map(part_key).collect();
    for line in lines {
        queue.extend(references(line));
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut out = BTreeMap::new();
    while let Some(key) = queue.pop_front() {
        if !seen.insert(key.clone()) {
            continue;
        }
        for (path, text) in by_key.get(&key).into_iter().flatten() {
            queue.extend(references(text));
            out.insert((*path).clone(), (*text).clone());
        }
    }
    out
}

/// The images that what is written names: the textures', and those of the
/// part files' own `!TEXMAP`s.
pub fn named_images<'a>(
    images: &'a BTreeMap<String, Vec<u8>>,
    textures: impl IntoIterator<Item = &'a SavedTexture>,
    part_files: impl IntoIterator<Item = &'a String>,
) -> BTreeMap<String, &'a [u8]> {
    let wanted: BTreeSet<String> = textures
        .into_iter()
        .flat_map(SavedTexture::images)
        .chain(part_files.into_iter().flat_map(|text| litor_io::ldr::texture_images(text)))
        .map(|name| litor_io::ldr::image_key(&name))
        .collect();
    images
        .iter()
        .filter(|(name, _)| wanted.contains(&litor_io::ldr::image_key(name)))
        .map(|(name, bytes)| (name.clone(), bytes.as_slice()))
        .collect()
}

/// What may be read back of the part files and images a project carries:
/// as much as [`litor_io::limits::CARRIED_FILES`] and
/// [`litor_io::limits::CARRIED_BYTES`] allow, the same as for an import, and
/// how many were left out — for being past them, or, for an image, for not
/// being base64.
pub fn within_limits(
    part_files: BTreeMap<String, String>,
    images: BTreeMap<String, String>,
) -> (BTreeMap<String, String>, BTreeMap<String, Vec<u8>>, usize) {
    let (mut files, mut bytes) = (litor_io::limits::CARRIED_FILES, litor_io::limits::CARRIED_BYTES);
    let mut fits = |size: usize| -> bool {
        if files == 0 || size as u64 > bytes {
            return false;
        }
        files -= 1;
        bytes -= size as u64;
        true
    };
    let mut dropped = 0;
    let mut kept_files = BTreeMap::new();
    for (path, text) in part_files {
        if fits(text.len()) {
            kept_files.insert(path, text);
        } else {
            dropped += 1;
        }
    }
    let mut kept_images = BTreeMap::new();
    for (name, base64) in images {
        match litor_io::base64::decode(&base64) {
            Some(raw) if fits(raw.len()) => {
                kept_images.insert(name, raw);
            }
            _ => dropped += 1,
        }
    }
    (kept_files, kept_images, dropped)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files(list: &[(&str, &str)]) -> BTreeMap<String, String> {
        list.iter().map(|(p, t)| ((*p).to_owned(), (*t).to_owned())).collect()
    }

    #[test]
    fn only_the_part_files_the_model_reaches_are_kept() {
        let all = files(&[
            ("parts/mine.dat", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\Mine s01.dat\n"),
            ("p/s/mine s01.dat", "3 16 0 0 0 1 0 0 0 0 1\n"),
            ("parts/decal.dat", "3 16 0 0 0 1 0 0 0 0 1\n"),
            ("parts/other.dat", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 mine.dat\n"),
        ]);
        let kept = reached(&all, ["mine", "3001"], ["1 4 0 0 0 1 0 0 0 1 0 0 0 1 Decal.DAT"]);
        let names: Vec<&str> = kept.keys().map(String::as_str).collect();
        assert_eq!(names, vec!["p/s/mine s01.dat", "parts/decal.dat", "parts/mine.dat"], "not other.dat");
    }

    #[test]
    fn a_texture_follows_the_first_of_its_parts_and_goes_when_one_of_them_does() {
        let at = [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, -8.0, 0.0]];
        let texture = SavedTexture {
            next: false,
            map: "PLANAR 0 0 0 20 0 0 0 0 20 logo.png".into(),
            lines: vec!["1 15 0 -8 0 1 0 0 0 1 0 0 0 1 3068b.dat".into()],
            parts: vec![
                TexturedPart { id: 7, fallback: true, at: flat(at) },
                TexturedPart { id: 8, fallback: false, at: flat(at) },
            ],
        };
        let textures = std::slice::from_ref(&texture);
        // Where it was: written as it was read, to the character.
        let same = placed_textures(textures, |_| Some(at));
        assert_eq!(same[0].0.map.words(), texture.map);
        assert_eq!(same[0].0.lines, texture.lines);
        assert_eq!(same[0].1, vec![(7, true), (8, false)]);
        // Forty along x and a quarter turn about y: the projection with it.
        let turned = [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0], [40.0, -8.0, 0.0]];
        let moved = placed_textures(textures, |id| Some(if id == 7 { turned } else { at }));
        assert_eq!(moved[0].0.map.points, [[40.0, 0.0, 0.0], [40.0, 0.0, -20.0], [60.0, 0.0, 0.0]]);
        assert_eq!(moved[0].0.lines, vec!["1 15 40 -8 0 0 0 1 0 1 0 -1 0 0 3068b.dat"]);
        // One of them gone: the texture does not go out at all.
        assert!(placed_textures(textures, |id| (id == 7).then_some(at)).is_empty());
    }

    #[test]
    fn what_is_read_back_stays_within_the_import_limits() {
        let images: BTreeMap<String, String> =
            [("a.png".to_owned(), "Zm9v".to_owned()), ("bad.png".to_owned(), "*not base64*".to_owned())].into();
        let (kept, images, dropped) = within_limits(files(&[("parts/a.dat", "0 A")]), images);
        assert_eq!(kept.len(), 1);
        assert_eq!(images.get("a.png").map(Vec::as_slice), Some(&b"foo"[..]));
        assert_eq!(dropped, 1, "the one that is not an image");
        let many: BTreeMap<String, String> =
            (0..=litor_io::limits::CARRIED_FILES).map(|n| (format!("parts/{n}.dat"), "0".to_owned())).collect();
        let (kept, _, dropped) = within_limits(many, BTreeMap::new());
        assert_eq!((kept.len(), dropped), (litor_io::limits::CARRIED_FILES, 1));
    }
}
