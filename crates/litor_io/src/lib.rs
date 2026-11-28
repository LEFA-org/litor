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
//! Submodels are flattened. The model graph has no hierarchy yet, and an
//! imported model with its parts in the wrong *place* would be worse than one
//! with its parts in the wrong *group*.

pub mod ldr;
pub mod write;

pub use ldr::{Imported, ImportedPart, from_ldr};
pub use write::{Assemblies, WriteOptions, to_ldr};

/// Why a file could not be read.
#[derive(Debug)]
pub enum Error {
    Zip(String),
    /// The archive had no model in it.
    NoModel,
    Io(std::io::Error),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Zip(e) => write!(f, "not a readable .io archive: {e}"),
            Self::NoModel => write!(f, "the archive contains no model.ldr"),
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

/// Read a Studio `.io` file.
pub fn from_io(bytes: &[u8]) -> Result<Imported, Error> {
    use std::io::Read;

    let reader = std::io::Cursor::new(bytes);
    let mut archive = zip::ZipArchive::new(reader).map_err(|e| Error::Zip(e.to_string()))?;

    for name in MODEL_ENTRIES {
        let Ok(mut entry) = archive.by_name(name) else { continue };
        let mut text = String::new();
        entry.read_to_string(&mut text).map_err(Error::Io)?;
        let mut imported = from_ldr(&text);
        imported.source = name.to_owned();
        return Ok(imported);
    }
    Err(Error::NoModel)
}

/// Read a `.io` or `.ldr`/`.mpd` file from disk, by extension.
pub fn read(path: &std::path::Path) -> Result<Imported, Error> {
    let bytes = std::fs::read(path).map_err(Error::Io)?;
    let is_io = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("io"));
    if is_io {
        return from_io(&bytes);
    }
    Ok(from_ldr(&String::from_utf8_lossy(&bytes)))
}
