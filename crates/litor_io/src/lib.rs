//! Reading models other programs wrote, and writing them back out.
//!
//! Studio's `.io` is a ZIP with an LDraw model inside, so both formats come
//! down to the same parse. What makes them work is the two conversions nobody
//! sees:
//!
//! * **The Y flip.** LDraw's Y points down and Litor's points up, so a
//!   reference matrix `M` becomes `F M F`, with `F` the flip.
//! * **The origin.** LDraw puts a part's origin wherever the author did — a
//!   2 x 4 brick's is on its studded face — while Litor centres the part in X
//!   and Z and drops its underside to Y = 0. The difference has to be put back
//!   or every part lands a little off.
//!
//! Submodels are flattened into parts placed in world space, each part
//! remembering which assembly it came from, and a submodel's own steps
//! become steps of the build just before the step that places it; see
//! [`ldr::from_ldr`].

pub mod base64;
pub mod flex;
pub mod ldr;
pub mod library;
mod local;
pub mod md5;
pub mod studio;
mod studio_legacy;
pub mod write;

pub use ldr::{
    FlexLine, FlexNote, FlexPart, Imported, ImportedFlexible, ImportedPart, ImportedTexture, TexMap, TexturePart, Textured, from_ldr,
    parse_ldr,
};
pub use studio::{IoOptions, to_io};
pub use studio_legacy::OPENS_OLDER_FILES as OPENS_OLDER_STUDIO_FILES;
pub use write::{Assemblies, WriteOptions, to_ldr};

/// Why a file could not be read.
#[derive(Debug)]
pub enum Error {
    Zip(String),
    /// The archive had no model in it.
    NoModel,
    /// The model is there but enciphered, and this build could not read it:
    /// opening Studio files saved by older versions of Studio is turned off
    /// (the `studio-legacy-io` feature), or the cipher is not the one Studio
    /// used, or the file is damaged. Told apart from [`Error::NoModel`]
    /// because the two want different things done about them, and "no
    /// model" for a file that plainly has one sends the builder looking for a
    /// problem that is not there.
    Encrypted,
    /// Past one of the limits below: the file is read no further, and
    /// nothing of it is used.
    TooLarge(Limit),
    Io(std::io::Error),
}

/// How much of a file this will read. A model file comes from anywhere —
/// a download, a share — and one built to exhaust memory (a zip whose few
/// kilobytes unpack to gigabytes, a submodel placing itself a million times
/// over) has to end in a sentence, not in the editor being killed.
///
/// The numbers are far past any real build: the largest models LDraw's
/// own library ships are a few megabytes and tens of thousands of parts.
pub mod limits {
    /// A `.ldr`, `.mpd` or `.io` file on disk.
    pub const FILE_BYTES: u64 = 256 * 1024 * 1024;
    /// Entries in a `.io` archive. Studio writes about ten.
    pub const ARCHIVE_ENTRIES: usize = 10_000;
    /// What the entries of a `.io` that are read may unpack to, together.
    pub const UNPACKED_BYTES: u64 = 512 * 1024 * 1024;
    /// Parts placed, counting every placement of every submodel, and the
    /// submodel placements themselves.
    pub const PARTS: usize = 250_000;
    /// The part files and texture images one model may bring with it — from
    /// beside it, from inside a `.io` or an MPD, or back out of a `.litor`
    /// that kept them — and how many bytes of them in all. A model that
    /// needs more than this is not a model with a few custom parts; past it
    /// the rest stay missing, and that is said.
    pub const CARRIED_FILES: usize = 2_000;
    pub const CARRIED_BYTES: u64 = 64 * 1024 * 1024;
}

/// Which limit a file went past; see [`limits`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Limit {
    /// The file is this many bytes.
    File(u64),
    /// The archive has this many entries.
    Entries(usize),
    /// The archive's entries would unpack to more than the limit.
    Unpacked,
    /// The model places more parts than the limit.
    Parts,
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Zip(e) => write!(f, "not a readable .io archive: {e}"),
            Self::NoModel => write!(f, "the archive contains no model.ldr"),
            Self::Encrypted => write!(f, "the archive's model is enciphered and could not be read"),
            Self::TooLarge(Limit::File(bytes)) => {
                write!(f, "the file is {bytes} bytes, past the {} this reads", limits::FILE_BYTES)
            }
            Self::TooLarge(Limit::Entries(n)) => {
                write!(f, "the archive has {n} entries, past the {} this reads", limits::ARCHIVE_ENTRIES)
            }
            Self::TooLarge(Limit::Unpacked) => {
                write!(f, "the archive unpacks to more than {} bytes", limits::UNPACKED_BYTES)
            }
            Self::TooLarge(Limit::Parts) => write!(f, "the model places more than {} parts", limits::PARTS),
            Self::Io(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for Error {}

/// The files a Studio `.io` is made of, best first.
///
/// `model.ldr` is the model as Studio last wrote it. The others are earlier
/// or alternative encodings of the same build, and are only worth trying when
/// the first is missing.
const MODEL_ENTRIES: [&str; 3] = ["model.ldr", "modelv2.ldr", "model2.ldr"];

/// Where a Studio archive keeps the parts its author made or imported,
/// laid out like a library: `CustomParts/parts/…`, `CustomParts/p/…`.
const CUSTOM_PARTS: &str = "customparts/";

/// Read a Studio `.io` file.
///
/// A file saved by an older version of Studio, whose entries Studio
/// enciphered, is read the same way, in memory (`studio_legacy`).
///
/// Its custom parts come with it, in [`Imported::part_files`]: a part made
/// in Studio's part designer is in no library anywhere, and without its file
/// it can only ever be a marker. So do the images under `CustomParts` its
/// textures use, in [`Imported::images`], by the name after `textures/`.
///
/// Limited by [`limits`]: the entry count and the sizes the archive declares
/// are checked before anything is unpacked, and every read is capped as well,
/// since a declared size is only what the archive says.
pub fn from_io(bytes: &[u8]) -> Result<Imported, Error> {
    use std::io::Read;

    if bytes.len() as u64 > limits::FILE_BYTES {
        return Err(Error::TooLarge(Limit::File(bytes.len() as u64)));
    }
    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| Error::Zip(e.to_string()))?;
    if archive.len() > limits::ARCHIVE_ENTRIES {
        return Err(Error::TooLarge(Limit::Entries(archive.len())));
    }
    // What is left to unpack, for every entry read from here on.
    let mut budget = limits::UNPACKED_BYTES;
    let mut take = |entry: &mut dyn Read, declared: u64| -> Result<Vec<u8>, Error> {
        if declared > budget {
            return Err(Error::TooLarge(Limit::Unpacked));
        }
        let mut out = Vec::new();
        entry.take(budget + 1).read_to_end(&mut out).map_err(Error::Io)?;
        if out.len() as u64 > budget {
            return Err(Error::TooLarge(Limit::Unpacked));
        }
        budget -= out.len() as u64;
        Ok(out)
    };

    // An enciphered entry is still listed under its own name — only its
    // contents are hidden — so a model that cannot be read is found and
    // refused, not missed.
    let mut locked = false;
    let mut found = None;
    for name in MODEL_ENTRIES {
        let Some(index) = archive.index_for_name(name) else { continue };
        let (mut entry, protected) = match studio_legacy::entry(&mut archive, index) {
            Ok(opened) => opened,
            Err(studio_legacy::Unopened::Protected) => {
                locked = true;
                continue;
            }
            Err(studio_legacy::Unopened::Plain) => continue,
        };
        let declared = entry.size();
        let raw = match take(&mut entry, declared) {
            Ok(raw) => raw,
            // An enciphered entry that opens and then does not read whole —
            // damaged, or not enciphered the way Studio does it — is a file
            // this cannot read, not a disk that failed.
            Err(Error::Io(_)) if protected => {
                locked = true;
                continue;
            }
            Err(e) => return Err(e),
        };
        found = Some((name, String::from_utf8_lossy(&raw).into_owned()));
        break;
    }
    let Some((name, text)) = found else {
        return Err(if locked { Error::Encrypted } else { Error::NoModel });
    };
    let mut imported = parse_ldr(&text)?;
    imported.source = name.to_owned();

    let mut images = (limits::CARRIED_FILES, limits::CARRIED_BYTES);
    for index in 0..archive.len() {
        // A custom part that will not open is a part that stays missing,
        // which the import already reports; it is no reason to refuse the
        // model it is in.
        let Ok((mut entry, _)) = studio_legacy::entry(&mut archive, index) else { continue };
        let path = entry.name().replace('\\', "/");
        let Some(rest) = path.get(CUSTOM_PARTS.len()..).filter(|_| {
            path.get(..CUSTOM_PARTS.len()).is_some_and(|head| head.eq_ignore_ascii_case(CUSTOM_PARTS))
        }) else {
            continue;
        };
        let lower = rest.to_ascii_lowercase();
        if !entry.is_dir() && lower.ends_with(".png") {
            let name = match lower.rfind("textures/") {
                Some(at) => rest[at + "textures/".len()..].to_owned(),
                None => rest.rsplit('/').next().unwrap_or(rest).to_owned(),
            };
            let declared = entry.size();
            if images.0 == 0 || declared > images.1 {
                continue;
            }
            match take(&mut entry, declared) {
                Ok(bytes) if bytes.len() as u64 <= images.1 => {
                    images = (images.0 - 1, images.1 - bytes.len() as u64);
                    imported.images.push((name, bytes));
                }
                Ok(_) => {}
                Err(e @ Error::TooLarge(_)) => return Err(e),
                Err(_) => {}
            }
            continue;
        }
        if entry.is_dir() || !(lower.ends_with(".dat") || lower.ends_with(".ldr")) {
            continue;
        }
        let rest = rest.to_owned();
        let declared = entry.size();
        // Past the limit is a refusal like any other; a read that fails
        // short of it leaves this one part missing.
        match take(&mut entry, declared) {
            Ok(bytes) => imported.part_files.push((rest, String::from_utf8_lossy(&bytes).into_owned())),
            Err(e @ Error::TooLarge(_)) => return Err(e),
            Err(_) => {}
        }
    }
    Ok(imported)
}

/// Read a `.io` or `.ldr`/`.mpd` file from disk, by extension.
///
/// An LDraw model also takes the part files beside it that LDraw's own
/// search would find: the model's folder, and `parts/` and `p/` in it. That
/// is where a model's unofficial parts travel with it — and the images its
/// textures use, in a `textures/` folder there, that the file does not hold
/// itself.
pub fn read(path: &std::path::Path) -> Result<Imported, Error> {
    let size = std::fs::metadata(path).map_err(Error::Io)?.len();
    if size > limits::FILE_BYTES {
        return Err(Error::TooLarge(Limit::File(size)));
    }
    let bytes = std::fs::read(path).map_err(Error::Io)?;
    let is_io = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("io"));
    if is_io {
        return from_io(&bytes);
    }
    let mut imported = parse_ldr(&String::from_utf8_lossy(&bytes))?;
    if let Some(dir) = path.parent() {
        let beside = local::part_files(dir, &imported);
        imported.part_files.extend(beside);
        let images = local::images(dir, &imported);
        imported.images.extend(images);
    }
    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const ONE_BRICK: &str = "1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n";

    /// A `.io` made in memory: these entries, stored uncompressed.
    fn archive(entries: &[(&str, &str)]) -> Vec<u8> {
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
        for (name, text) in entries {
            zip.start_file(*name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// The same archive marked as enciphered: bit 0 of each entry's
    /// general-purpose flags set, in its local header and in the central
    /// directory. The bytes are not really enciphered, so no reader can make
    /// a model of them, and the refusal is what is tested; real enciphered
    /// archives are tested in `studio_legacy`.
    fn locked(mut bytes: Vec<u8>) -> Vec<u8> {
        const LOCAL: [u8; 4] = [b'P', b'K', 3, 4];
        const CENTRAL: [u8; 4] = [b'P', b'K', 1, 2];
        for at in 0..bytes.len().saturating_sub(10) {
            if bytes[at..at + 4] == LOCAL {
                bytes[at + 6] |= 1;
            } else if bytes[at..at + 4] == CENTRAL {
                bytes[at + 8] |= 1;
            }
        }
        bytes
    }

    #[test]
    fn a_studio_archive_reads_its_model() {
        let imported = from_io(&archive(&[("thumbnail.png", ""), ("model.ldr", ONE_BRICK)])).expect("reads");
        assert_eq!(imported.source, "model.ldr");
        assert_eq!(imported.parts.len(), 1);
        assert_eq!(imported.parts[0].designation, "3001");
    }

    #[test]
    fn an_older_encoding_is_read_when_model_ldr_is_missing() {
        let imported = from_io(&archive(&[("modelv2.ldr", ONE_BRICK)])).expect("reads");
        assert_eq!(imported.source, "modelv2.ldr");
    }

    #[test]
    fn an_archive_without_a_model_says_so() {
        assert!(matches!(from_io(&archive(&[("thumbnail.png", "")])), Err(Error::NoModel)));
    }

    #[test]
    fn an_enciphered_archive_it_cannot_read_is_not_reported_as_empty() {
        let bytes = locked(archive(&[("model.ldr", ONE_BRICK)]));
        let error = from_io(&bytes).expect_err("a locked model cannot be read");
        assert!(matches!(error, Error::Encrypted), "{error:?}");
        assert!(error.to_string().contains("enciphered"), "{error}");
    }

    #[test]
    fn a_studio_archive_brings_its_custom_parts() {
        let bytes = archive(&[
            ("model.ldr", "1 4 0 0 0 1 0 0 0 1 0 0 0 1 mine.dat\n"),
            ("CustomParts/parts/mine.dat", "0 My Part\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\mine s01.dat\n"),
            ("CustomParts/parts/s/mine s01.dat", "0 ~My Part Sub\n"),
            ("CustomParts/p/myprim.dat", "0 Primitive\n"),
            ("CustomParts/parts/textures/mine.png", "not a part"),
            ("thumbnail.png", ""),
        ]);
        let imported = from_io(&bytes).expect("reads");
        assert_eq!(imported.parts[0].designation, "mine");
        let names: Vec<&str> = imported.part_files.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(names, vec!["parts/mine.dat", "parts/s/mine s01.dat", "p/myprim.dat"], "part files only");
        assert!(imported.part_files[0].1.starts_with("0 My Part"));
        // The image is kept, by the name a `!TEXMAP` gives it.
        assert_eq!(imported.images, vec![("mine.png".to_owned(), b"not a part".to_vec())]);
    }

    #[test]
    fn an_archive_without_custom_parts_brings_none() {
        let imported = from_io(&archive(&[("model.ldr", ONE_BRICK)])).expect("reads");
        assert!(imported.part_files.is_empty());
    }

    /// The archive with one entry's declared size in both headers set to
    /// `size`, the way a zip bomb declares it — the bytes stay what they are.
    fn declaring(mut bytes: Vec<u8>, name: &str, size: u32) -> Vec<u8> {
        const LOCAL: [u8; 4] = [b'P', b'K', 3, 4];
        const CENTRAL: [u8; 4] = [b'P', b'K', 1, 2];
        let name = name.as_bytes();
        for at in 0..bytes.len().saturating_sub(46) {
            // Uncompressed size sits at 22 in a local header and 24 in a
            // central one; the name follows at 30 and 46.
            let (field, name_at) = if bytes[at..at + 4] == LOCAL {
                (22, 30)
            } else if bytes[at..at + 4] == CENTRAL {
                (24, 46)
            } else {
                continue;
            };
            if bytes.get(at + name_at..at + name_at + name.len()) == Some(name) {
                bytes[at + field..at + field + 4].copy_from_slice(&size.to_le_bytes());
            }
        }
        bytes
    }

    #[test]
    fn an_archive_that_says_it_unpacks_past_the_limit_is_refused_before_it_is_read() {
        let bytes = declaring(archive(&[("model.ldr", ONE_BRICK)]), "model.ldr", u32::MAX);
        let error = from_io(&bytes).expect_err("too large");
        assert!(matches!(error, Error::TooLarge(Limit::Unpacked)), "{error:?}");
        assert!(error.to_string().contains("unpacks"), "{error}");
    }

    #[test]
    fn an_archive_of_too_many_entries_is_refused() {
        let names: Vec<String> = (0..=limits::ARCHIVE_ENTRIES).map(|n| format!("e{n}")).collect();
        let mut entries: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "")).collect();
        entries.push(("model.ldr", ONE_BRICK));
        let error = from_io(&archive(&entries)).expect_err("too many");
        assert!(matches!(error, Error::TooLarge(Limit::Entries(n)) if n > limits::ARCHIVE_ENTRIES), "{error:?}");
    }

    #[test]
    fn a_model_that_multiplies_past_the_part_limit_is_refused() {
        // Eight submodels, each placing the next eight times: 8^8 bricks
        // from a file of a few hundred bytes.
        let mut text = String::from("0 FILE m0.ldr\n");
        for level in 0..8 {
            if level > 0 {
                text.push_str(&format!("0 FILE m{level}.ldr\n"));
            }
            for _ in 0..8 {
                text.push_str(&format!("1 16 0 0 0 1 0 0 0 1 0 0 0 1 m{}.ldr\n", level + 1));
            }
        }
        text.push_str("0 FILE m8.ldr\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n");
        let error = parse_ldr(&text).expect_err("too many parts");
        assert!(matches!(error, Error::TooLarge(Limit::Parts)), "{error:?}");
        // The unchecked reader stops at the limit and says so.
        let partial = from_ldr(&text);
        assert!(partial.parts.len() + partial.submodels.len() <= limits::PARTS + 1);
        assert!(partial.skipped.iter().any(|s| s.contains("stopped")), "{:?}", partial.skipped.last());
        // And a file under it reads as ever.
        assert!(parse_ldr(ONE_BRICK).is_ok());
    }

    #[test]
    fn a_model_file_past_the_size_limit_is_not_read() {
        assert!(matches!(
            Error::TooLarge(Limit::File(limits::FILE_BYTES + 1)).to_string().as_str(),
            s if s.contains("bytes")
        ));
    }

    #[test]
    fn something_that_is_not_an_archive_is_a_zip_error() {
        assert!(matches!(from_io(b"0 not a zip at all"), Err(Error::Zip(_))));
    }
}
