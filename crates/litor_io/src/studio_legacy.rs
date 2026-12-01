//! Studio files saved by older versions of Studio.
//!
//! Current Studio writes a `.io` as a plain ZIP. Older versions enciphered
//! the entries of the same ZIP — ZipCrypto in most files, AES in a few —
//! all with one container password that Studio uses for every file it
//! writes and that is published. Reading such a file is reading the
//! builder's own model the way any plain `.io` is read: the entry is opened
//! with that password and unpacked in memory, straight into the same parse,
//! under the same limits ([`crate::limits`]) as every other entry. Nothing
//! is written anywhere: no deciphered copy, no temporary file. Litor never
//! writes a `.io` of this kind.
//!
//! All of it is behind the `studio-legacy-io` feature (on by default).
//! Without it an enciphered entry is never opened, and the file is refused
//! as [`crate::Error::Encrypted`], with the sentence telling the builder to
//! save it again in a current Studio or export it as LDraw. So it can be left
//! out of a release by taking the feature out of `default` in this crate's
//! `Cargo.toml`, and nothing else changes.

use std::io::{Read, Seek};

use zip::ZipArchive;
use zip::read::ZipFile;

/// Studio's published container password for `.io` archives, as documented
/// on LDraw.org's wiki page for the format (<https://wiki.ldraw.org/wiki/IO>).
/// It is the same for every file Studio writes and belongs to the file
/// format, not to anyone: it is not a user credential, and nothing a builder
/// chose. Kept as plain text on purpose.
#[cfg(feature = "studio-legacy-io")]
const CONTAINER_PASSWORD: &[u8] = b"soho0909";

/// Whether this build opens Studio files saved by older versions of Studio.
pub const OPENS_OLDER_FILES: bool = cfg!(feature = "studio-legacy-io");

/// Why an entry was not opened.
pub(crate) enum Unopened {
    /// The entry is not enciphered and still did not open: it is damaged, or
    /// compressed some way this does not read.
    Plain,
    /// The entry is enciphered and this build could not open it: the
    /// feature is off, the cipher or password is not Studio's, or the
    /// entry is damaged.
    Protected,
}

/// Entry `index` of a Studio archive, ready to read, and whether it was
/// enciphered — a read of one that fails part way is the file being
/// unreadable, not the disk.
pub(crate) fn entry<R: Read + Seek>(archive: &mut ZipArchive<R>, index: usize) -> Result<(ZipFile<'_, R>, bool), Unopened> {
    // The flag is in the archive's own directory: nothing is unpacked to
    // learn it.
    let protected = archive.by_index_raw(index).map_err(|_| Unopened::Plain)?.encrypted();
    if !protected {
        return archive.by_index(index).map(|entry| (entry, false)).map_err(|_| Unopened::Plain);
    }
    open_protected(archive, index).map(|entry| (entry, true)).ok_or(Unopened::Protected)
}

#[cfg(feature = "studio-legacy-io")]
fn open_protected<R: Read + Seek>(archive: &mut ZipArchive<R>, index: usize) -> Option<ZipFile<'_, R>> {
    archive.by_index_decrypt(index, CONTAINER_PASSWORD).ok()
}

#[cfg(not(feature = "studio-legacy-io"))]
fn open_protected<R: Read + Seek>(_: &mut ZipArchive<R>, _: usize) -> Option<ZipFile<'_, R>> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Error, from_io, read};
    use std::io::Write;
    use zip::write::SimpleFileOptions;

    /// A small model of our own, with a custom part and a texture image,
    /// the way a Studio file carries them.
    const ENTRIES: [(&str, &str); 5] = [
        ("model.ldr", "0 Test model\n1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n1 1 0 -24 0 1 0 0 0 1 0 0 0 1 mine.dat\n"),
        ("CustomParts/parts/mine.dat", "0 My Part\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 3003.dat\n"),
        ("CustomParts/parts/textures/mine.png", "an image"),
        (".info", "{}"),
        ("thumbnail.png", ""),
    ];

    /// How the entries of a fixture are written.
    #[derive(Clone, Copy)]
    enum Cipher {
        None,
        ZipCrypto(&'static [u8]),
        #[cfg(feature = "studio-legacy-io")]
        Aes256(&'static str),
    }

    const STUDIO: &[u8] = b"soho0909";

    /// The entries zipped in memory, deflated, each enciphered as asked.
    fn archive(entries: &[(&str, &str)], cipher: Cipher) -> Vec<u8> {
        use zip::unstable::write::FileOptionsExt;
        let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        let plain = SimpleFileOptions::default().compression_method(zip::CompressionMethod::Deflated);
        for (name, text) in entries {
            let options = match cipher {
                Cipher::None => plain,
                Cipher::ZipCrypto(password) => plain.with_deprecated_encryption(password),
                #[cfg(feature = "studio-legacy-io")]
                Cipher::Aes256(password) => plain.with_aes_encryption(zip::AesMode::Aes256, password),
            };
            zip.start_file(*name, options).unwrap();
            zip.write_all(text.as_bytes()).unwrap();
        }
        zip.finish().unwrap().into_inner()
    }

    /// What a model came to, in a form two imports can be compared by.
    #[cfg(feature = "studio-legacy-io")]
    fn summary(bytes: &[u8]) -> (String, Vec<String>, Vec<(String, String)>, Vec<(String, Vec<u8>)>) {
        let imported = from_io(bytes).expect("reads");
        let parts = imported.parts.iter().map(|p| format!("{} {} {:?} {}", p.designation, p.color, p.transform, p.step)).collect();
        (imported.source, parts, imported.part_files, imported.images)
    }

    #[test]
    fn the_test_archive_really_is_enciphered() {
        let bytes = archive(&ENTRIES, Cipher::ZipCrypto(STUDIO));
        let mut zip = ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        for index in 0..zip.len() {
            assert!(zip.by_index_raw(index).unwrap().encrypted());
        }
        // So it is not read as a plain one: by_index refuses it.
        assert!(zip.by_index(0).is_err());
    }

    #[cfg(feature = "studio-legacy-io")]
    #[test]
    fn an_older_studio_file_opens_with_the_same_parts_as_its_plain_twin() {
        let plain = summary(&archive(&ENTRIES, Cipher::None));
        assert_eq!(plain.1.len(), 2);
        assert_eq!(plain.2.len(), 1, "the custom part comes with it");
        assert_eq!(plain.3.len(), 1, "and its image");
        assert_eq!(summary(&archive(&ENTRIES, Cipher::ZipCrypto(STUDIO))), plain);
    }

    #[cfg(feature = "studio-legacy-io")]
    #[test]
    fn an_older_studio_file_in_aes_opens_too() {
        let plain = summary(&archive(&ENTRIES, Cipher::None));
        assert_eq!(summary(&archive(&ENTRIES, Cipher::Aes256("soho0909"))), plain);
    }

    #[cfg(not(feature = "studio-legacy-io"))]
    #[test]
    fn without_the_feature_an_older_studio_file_is_refused() {
        let error = from_io(&archive(&ENTRIES, Cipher::ZipCrypto(STUDIO))).expect_err("not opened");
        assert!(matches!(error, Error::Encrypted), "{error:?}");
        // And a plain one still opens.
        assert!(from_io(&archive(&ENTRIES, Cipher::None)).is_ok());
    }

    #[test]
    fn an_archive_enciphered_some_other_way_is_refused_not_misread() {
        for password in [&b"something else"[..], b"", b"SOHO0909"] {
            let error = from_io(&archive(&ENTRIES, Cipher::ZipCrypto(password))).expect_err("not Studio's");
            assert!(matches!(error, Error::Encrypted), "{password:?}: {error:?}");
        }
    }

    #[test]
    fn a_damaged_older_studio_file_is_refused_without_a_panic() {
        let whole = archive(&[("model.ldr", ENTRIES[0].1)], Cipher::ZipCrypto(STUDIO));
        // The model's local header is first; its name is 9 bytes and the
        // enciphered data follows. Every byte after the 12-byte header the
        // password is checked against is a byte of the model.
        let data = 30 + "model.ldr".len() + 12;
        for at in data..data + 16 {
            let mut bytes = whole.clone();
            bytes[at] ^= 0x5a;
            let error = from_io(&bytes).expect_err("damaged");
            assert!(matches!(error, Error::Encrypted | Error::Zip(_)), "byte {at}: {error:?}");
        }
        // Cut short anywhere, it is refused too.
        for len in (0..whole.len()).step_by(7) {
            assert!(from_io(&whole[..len]).is_err());
        }
    }

    /// The archive with one entry's declared size in both headers set to
    /// `size`, the way a zip bomb declares it.
    #[cfg(feature = "studio-legacy-io")]
    fn declaring(mut bytes: Vec<u8>, name: &str, size: u32) -> Vec<u8> {
        const LOCAL: [u8; 4] = [b'P', b'K', 3, 4];
        const CENTRAL: [u8; 4] = [b'P', b'K', 1, 2];
        let name = name.as_bytes();
        for at in 0..bytes.len().saturating_sub(46) {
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

    #[cfg(feature = "studio-legacy-io")]
    #[test]
    fn the_size_limits_hold_for_an_older_studio_file() {
        use crate::Limit;
        let bytes = declaring(archive(&ENTRIES, Cipher::ZipCrypto(STUDIO)), "model.ldr", u32::MAX);
        let error = from_io(&bytes).expect_err("too large");
        assert!(matches!(error, Error::TooLarge(Limit::Unpacked)), "{error:?}");
        // A custom part that says it is past what is left is refused too,
        // as in a plain file.
        let bytes = declaring(archive(&ENTRIES, Cipher::ZipCrypto(STUDIO)), "CustomParts/parts/mine.dat", u32::MAX);
        let error = from_io(&bytes).expect_err("too large");
        assert!(matches!(error, Error::TooLarge(Limit::Unpacked)), "{error:?}");
        // And the entry count is checked before anything is opened.
        let names: Vec<String> = (0..=crate::limits::ARCHIVE_ENTRIES).map(|n| format!("e{n}")).collect();
        let mut many: Vec<(&str, &str)> = names.iter().map(|n| (n.as_str(), "")).collect();
        many.push(ENTRIES[0]);
        let error = from_io(&archive(&many, Cipher::ZipCrypto(STUDIO))).expect_err("too many");
        assert!(matches!(error, Error::TooLarge(Limit::Entries(_))), "{error:?}");
    }

    #[test]
    fn opening_one_writes_nothing() {
        // Beside the file: the folder holds only the file afterwards.
        let dir = std::env::temp_dir().join(format!("litor-io-studio-legacy-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.io");
        std::fs::write(&path, archive(&ENTRIES, Cipher::ZipCrypto(STUDIO))).unwrap();
        let listing = || {
            let mut names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name()).collect();
            names.sort();
            names
        };
        let before = listing();
        let _ = read(&path);
        assert_eq!(listing(), before);
        let _ = std::fs::remove_dir_all(&dir);
        // Anywhere: the code that opens these files never touches the file
        // system — it is handed an archive already in memory.
        let source = include_str!("studio_legacy.rs");
        let code = &source[..source.find("#[cfg(test)]").unwrap()];
        for word in ["std::fs", "fs::", "File::", "temp_dir", "tempfile", "OpenOptions", "Write"] {
            assert!(!code.contains(word), "studio_legacy uses {word}");
        }
    }
}
