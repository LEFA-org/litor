//! Unpacking an LDraw library archive: the `complete.zip` LDraw.org
//! publishes, written out as the folder a catalog reads.
//!
//! The archive comes off the network, so it is held to the same kind of
//! limits a model file is (see [`crate::limits`]), sized for a library
//! rather than a model: LDraw.org's complete library is about 140 MB packed,
//! 38,000 files and 550 MB unpacked, and the caps are several times that.
//! Past one the archive is refused before anything is written, where the
//! archive's own word allows, and every entry's read is capped besides,
//! since a declared size is only what the archive says.
//!
//! **Nothing outside the folder it is given is written.** An entry's name is
//! taken only when it stays inside (`..`, an absolute path or a drive letter
//! is refused, the whole archive with it), links are skipped, and a library
//! that fails half-way is the caller's to delete — a folder of its own that
//! nothing reads yet.

use std::io::{Read, Write};
use std::path::{Path, PathBuf};

/// How much of a library archive this unpacks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Caps {
    /// The archive on disk.
    pub archive_bytes: u64,
    /// Entries in it.
    pub entries: usize,
    /// What they unpack to, together.
    pub unpacked_bytes: u64,
}

impl Caps {
    /// For LDraw.org's complete library, with room for it to grow for
    /// years: it has roughly doubled in the last ten.
    pub const LIBRARY: Self = Self { archive_bytes: 1024 * 1024 * 1024, entries: 250_000, unpacked_bytes: 4 * 1024 * 1024 * 1024 };
}

/// Why an archive was not unpacked.
#[derive(Debug)]
pub enum UnpackError {
    /// The archive is this many bytes, past [`Caps::archive_bytes`].
    ArchiveTooLarge(u64),
    /// It has this many entries, past [`Caps::entries`].
    TooManyEntries(usize),
    /// Its entries unpack to more than [`Caps::unpacked_bytes`].
    UnpacksTooLarge,
    /// An entry's name would land outside the folder.
    UnsafeName(String),
    /// An entry is locked with a password.
    Encrypted,
    /// It unpacked, and what came out has no `parts/` and `p/`.
    NotALibrary,
    /// The archive will not read.
    Zip(String),
    Io(std::io::Error),
    /// Stopped by the caller.
    Cancelled,
}

impl std::fmt::Display for UnpackError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ArchiveTooLarge(bytes) => write!(f, "the archive is {bytes} bytes, more than a library should be"),
            Self::TooManyEntries(n) => write!(f, "the archive has {n} files, more than a library should have"),
            Self::UnpacksTooLarge => write!(f, "the archive unpacks to more than a library should"),
            Self::UnsafeName(name) => write!(f, "the archive names a file outside its folder: {name}"),
            Self::Encrypted => write!(f, "the archive is password-protected"),
            Self::NotALibrary => write!(f, "the archive holds no LDraw library (no parts and p folders)"),
            Self::Zip(e) => write!(f, "the archive is damaged: {e}"),
            Self::Io(e) => write!(f, "{e}"),
            Self::Cancelled => write!(f, "cancelled"),
        }
    }
}

impl std::error::Error for UnpackError {}

/// Unpack the library archive at `archive` into `into`, which should be an
/// empty folder of its own, and return the library's root in it: `into`
/// itself, or the one folder the archive keeps it in (`ldraw/`, as
/// LDraw.org's does).
///
/// `progress` is told how many entries are done of how many after each one,
/// and stops the unpacking by returning `false`.
pub fn unpack(
    archive: &Path,
    into: &Path,
    caps: Caps,
    progress: &mut dyn FnMut(usize, usize) -> bool,
) -> Result<PathBuf, UnpackError> {
    let size = std::fs::metadata(archive).map_err(UnpackError::Io)?.len();
    if size > caps.archive_bytes {
        return Err(UnpackError::ArchiveTooLarge(size));
    }
    let file = std::fs::File::open(archive).map_err(UnpackError::Io)?;
    let mut zip = zip::ZipArchive::new(std::io::BufReader::new(file)).map_err(|e| UnpackError::Zip(e.to_string()))?;
    let total = zip.len();
    if total > caps.entries {
        return Err(UnpackError::TooManyEntries(total));
    }

    // Everything checked that can be before a byte is written: the names,
    // and the sizes the archive declares.
    let mut declared = 0u64;
    let mut names = Vec::with_capacity(total);
    for index in 0..total {
        let entry = zip.by_index_raw(index).map_err(|e| UnpackError::Zip(e.to_string()))?;
        if entry.encrypted() {
            return Err(UnpackError::Encrypted);
        }
        let Some(name) = entry.enclosed_name() else {
            return Err(UnpackError::UnsafeName(entry.name().to_owned()));
        };
        declared = declared.saturating_add(entry.size());
        if declared > caps.unpacked_bytes {
            return Err(UnpackError::UnpacksTooLarge);
        }
        names.push((name, entry.is_dir(), entry.is_symlink()));
    }

    std::fs::create_dir_all(into).map_err(UnpackError::Io)?;
    let mut budget = caps.unpacked_bytes;
    let mut buffer = vec![0u8; 256 * 1024];
    for (index, (name, is_dir, is_link)) in names.into_iter().enumerate() {
        if !progress(index, total) {
            return Err(UnpackError::Cancelled);
        }
        // A library has no links in it; one in an archive is a way out.
        if is_link {
            continue;
        }
        let path = into.join(&name);
        if is_dir {
            std::fs::create_dir_all(&path).map_err(UnpackError::Io)?;
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(UnpackError::Io)?;
        }
        let mut entry = zip.by_index(index).map_err(|e| UnpackError::Zip(e.to_string()))?;
        let mut out = std::io::BufWriter::new(std::fs::File::create(&path).map_err(UnpackError::Io)?);
        loop {
            let n = entry.read(&mut buffer).map_err(|e| UnpackError::Zip(e.to_string()))?;
            if n == 0 {
                break;
            }
            if n as u64 > budget {
                return Err(UnpackError::UnpacksTooLarge);
            }
            budget -= n as u64;
            out.write_all(&buffer[..n]).map_err(UnpackError::Io)?;
        }
        out.flush().map_err(UnpackError::Io)?;
    }
    progress(total, total);
    library_root(into).ok_or(UnpackError::NotALibrary)
}

/// Where the library is in an unpacked folder: the folder itself, or the one
/// folder in it that has `parts/` and `p/`.
pub fn library_root(dir: &Path) -> Option<PathBuf> {
    let is_library = |p: &Path| p.join("parts").is_dir() && p.join("p").is_dir();
    if is_library(dir) {
        return Some(dir.to_path_buf());
    }
    let mut inside = std::fs::read_dir(dir).ok()?.flatten().map(|e| e.path()).filter(|p| p.is_dir());
    let only = inside.next()?;
    (inside.next().is_none() && is_library(&only)).then_some(only)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(tag: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-unpack-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A zip of these files, written to `at`.
    fn archive(at: &Path, files: &[(&str, &[u8])]) {
        let mut zip = zip::ZipWriter::new(std::fs::File::create(at).unwrap());
        let options = zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, body) in files {
            zip.start_file(*name, options).unwrap();
            zip.write_all(body).unwrap();
        }
        zip.finish().unwrap();
    }

    const BRICK: &[u8] = b"0 Brick 1 x 1\n0 Name: 3005.dat\n0 !LDRAW_ORG Part UPDATE 2004-03\n";

    fn all(_: usize, _: usize) -> bool {
        true
    }

    #[test]
    fn a_library_in_its_ldraw_folder_unpacks_and_is_found_there() {
        let dir = scratch("ok");
        let zip = dir.join("complete.zip");
        archive(&zip, &[("ldraw/parts/3005.dat", BRICK), ("ldraw/p/stud.dat", b"0 Stud\n"), ("ldraw/LDConfig.ldr", b"0 Colours\n")]);
        let mut seen = 0;
        let root = unpack(&zip, &dir.join("out"), Caps::LIBRARY, &mut |done, total| {
            seen = total;
            done <= total
        })
        .unwrap();
        assert_eq!(root, dir.join("out/ldraw"));
        assert_eq!(std::fs::read(root.join("parts/3005.dat")).unwrap(), BRICK);
        assert_eq!(seen, 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn each_cap_refuses_before_anything_is_written() {
        let dir = scratch("caps");
        let zip = dir.join("complete.zip");
        let big = vec![b'0'; 64 * 1024];
        archive(&zip, &[("ldraw/parts/3005.dat", BRICK), ("ldraw/p/stud.dat", &big)]);
        let size = std::fs::metadata(&zip).unwrap().len();
        let out = dir.join("out");

        let small = Caps { archive_bytes: size - 1, ..Caps::LIBRARY };
        assert!(matches!(unpack(&zip, &out, small, &mut all), Err(UnpackError::ArchiveTooLarge(n)) if n == size));
        let few = Caps { entries: 1, ..Caps::LIBRARY };
        assert!(matches!(unpack(&zip, &out, few, &mut all), Err(UnpackError::TooManyEntries(2))));
        // The deflated archive is small; what it says it unpacks to is not.
        let tight = Caps { unpacked_bytes: 32 * 1024, ..Caps::LIBRARY };
        assert!(size < 32 * 1024, "the test wants a small archive that unpacks large");
        assert!(matches!(unpack(&zip, &out, tight, &mut all), Err(UnpackError::UnpacksTooLarge)));
        assert!(!out.exists(), "nothing was written");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_name_that_leaves_the_folder_refuses_the_whole_archive() {
        let dir = scratch("slip");
        let zip = dir.join("evil.zip");
        archive(&zip, &[("ldraw/parts/3005.dat", BRICK), ("../../escaped.dat", b"0 Out\n")]);
        let out = dir.join("out");
        assert!(matches!(unpack(&zip, &out, Caps::LIBRARY, &mut all), Err(UnpackError::UnsafeName(_))));
        assert!(!dir.join("escaped.dat").exists() && !out.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn damage_and_no_library_are_said_apart() {
        let dir = scratch("bad");
        let zip = dir.join("cut.zip");
        archive(&zip, &[("ldraw/parts/3005.dat", BRICK), ("ldraw/p/stud.dat", b"0 Stud\n")]);
        let bytes = std::fs::read(&zip).unwrap();
        std::fs::write(&zip, &bytes[..bytes.len() / 2]).unwrap();
        assert!(matches!(unpack(&zip, &dir.join("a"), Caps::LIBRARY, &mut all), Err(UnpackError::Zip(_))));
        std::fs::write(&zip, b"not a zip at all").unwrap();
        assert!(matches!(unpack(&zip, &dir.join("b"), Caps::LIBRARY, &mut all), Err(UnpackError::Zip(_))));

        let models = dir.join("models.zip");
        archive(&models, &[("models/car.ldr", b"0 Car\n")]);
        assert!(matches!(unpack(&models, &dir.join("c"), Caps::LIBRARY, &mut all), Err(UnpackError::NotALibrary)));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn cancel_stops_between_files() {
        let dir = scratch("cancel");
        let zip = dir.join("complete.zip");
        archive(&zip, &[("ldraw/parts/3005.dat", BRICK), ("ldraw/p/stud.dat", b"0 Stud\n")]);
        let result = unpack(&zip, &dir.join("out"), Caps::LIBRARY, &mut |done, _| done < 1);
        assert!(matches!(result, Err(UnpackError::Cancelled)));
        assert!(!dir.join("out/ldraw/p/stud.dat").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
