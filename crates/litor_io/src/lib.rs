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

pub mod ldr;
mod local;
pub mod write;

pub use ldr::{Imported, ImportedPart, Textured, from_ldr};
pub use write::{Assemblies, WriteOptions, to_ldr};

/// Why a file could not be read.
#[derive(Debug)]
pub enum Error {
    Zip(String),
    /// The archive had no model in it.
    NoModel,
    /// The model is there but locked: the archive was saved with a password.
    /// Told apart from [`Error::NoModel`] because the two want different
    /// things done about them, and "no model" for a file that plainly has one
    /// sends the builder looking for a problem that is not there.
    Encrypted,
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Zip(e) => write!(f, "not a readable .io archive: {e}"),
            Self::NoModel => write!(f, "the archive contains no model.ldr"),
            Self::Encrypted => write!(f, "the archive is password-protected"),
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
/// Its custom parts come with it, in [`Imported::part_files`]: a part made
/// in Studio's part designer is in no library anywhere, and without its file
/// it can only ever be a marker.
pub fn from_io(bytes: &[u8]) -> Result<Imported, Error> {
    use std::io::Read;

    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| Error::Zip(e.to_string()))?;

    // An entry saved with a password is still listed under its own name —
    // only its contents are locked — so a locked model is found and refused,
    // not missed.
    let mut locked = false;
    let mut found = None;
    for name in MODEL_ENTRIES {
        let mut entry = match archive.by_name(name) {
            Ok(entry) => entry,
            Err(zip::result::ZipError::UnsupportedArchive(why)) if why == zip::result::ZipError::PASSWORD_REQUIRED => {
                locked = true;
                continue;
            }
            Err(_) => continue,
        };
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(Error::Io)?;
        found = Some((name, text));
        break;
    }
    let Some((name, text)) = found else {
        return Err(if locked { Error::Encrypted } else { Error::NoModel });
    };
    let mut imported = from_ldr(&text);
    imported.source = name.to_owned();

    for index in 0..archive.len() {
        // A custom part that will not open is a part that stays missing,
        // which the import already reports; it is no reason to refuse the
        // model it is in.
        let Ok(mut entry) = archive.by_index(index) else { continue };
        let path = entry.name().replace('\\', "/");
        let Some(rest) = path.get(CUSTOM_PARTS.len()..).filter(|_| {
            path.get(..CUSTOM_PARTS.len()).is_some_and(|head| head.eq_ignore_ascii_case(CUSTOM_PARTS))
        }) else {
            continue;
        };
        let lower = rest.to_ascii_lowercase();
        if entry.is_dir() || !(lower.ends_with(".dat") || lower.ends_with(".ldr")) {
            continue;
        }
        let rest = rest.to_owned();
        let mut bytes = Vec::new();
        if entry.read_to_end(&mut bytes).is_ok() {
            imported.part_files.push((rest, String::from_utf8_lossy(&bytes).into_owned()));
        }
    }
    Ok(imported)
}

/// Read a `.io` or `.ldr`/`.mpd` file from disk, by extension.
///
/// An LDraw model also takes the part files beside it that LDraw's own
/// search would find: the model's folder, and `parts/` and `p/` in it. That
/// is where a model's unofficial parts travel with it.
pub fn read(path: &std::path::Path) -> Result<Imported, Error> {
    let bytes = std::fs::read(path).map_err(Error::Io)?;
    let is_io = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("io"));
    if is_io {
        return from_io(&bytes);
    }
    let mut imported = from_ldr(&String::from_utf8_lossy(&bytes));
    if let Some(dir) = path.parent() {
        let beside = local::part_files(dir, &imported);
        imported.part_files.extend(beside);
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

    /// The same archive as if saved with a password: bit 0 of each entry's
    /// general-purpose flags set, in its local header and in the central
    /// directory. The bytes are not really enciphered — the reader refuses on
    /// the flag before it reads one, and the refusal is what is tested.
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
    fn a_password_protected_archive_is_not_reported_as_empty() {
        let bytes = locked(archive(&[("model.ldr", ONE_BRICK)]));
        let error = from_io(&bytes).expect_err("a locked model cannot be read");
        assert!(matches!(error, Error::Encrypted), "{error:?}");
        assert!(error.to_string().contains("password"), "{error}");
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
    }

    #[test]
    fn an_archive_without_custom_parts_brings_none() {
        let imported = from_io(&archive(&[("model.ldr", ONE_BRICK)])).expect("reads");
        assert!(imported.part_files.is_empty());
    }

    #[test]
    fn something_that_is_not_an_archive_is_a_zip_error() {
        assert!(matches!(from_io(b"0 not a zip at all"), Err(Error::Zip(_))));
    }
}
