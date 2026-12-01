//! Writing a Studio `.io` — the other half of [`crate::from_io`].
//!
//! A `.io` is a ZIP. The one written here is the plain ZIP current Studio
//! itself saves, and nothing else: no entry is enciphered, and there is no
//! option to make one that is.
//!
//! What goes in, in the order Studio's own files have it, every entry
//! deflated:
//!
//! * **`model.ldr`** — the model as the LDraw MPD [`crate::to_ldr`] writes,
//!   one `0 FILE` … `0 NOFILE` per submodel, every step, LDraw colour codes;
//!   with a byte-order mark and CRLF line ends, as Studio writes it. This is
//!   the entry every reader of `.io` takes the model from.
//! * **`thumbnail.png`** — a picture of the model, when the caller has one.
//! * **`errorPartList.err`** — the parts Studio could not place: `[]`.
//! * **`.info`** — a small JSON object, the version of the format and how
//!   many parts the model has; see [`info`].
//! * **`CustomParts/…`** — the part files the model carries, laid out as a
//!   parts library lays them out (`CustomParts/parts/x.dat`,
//!   `CustomParts/parts/s/x.dat`, `CustomParts/p/x.dat`), and the images
//!   its textures use, under `CustomParts/parts/textures/`. Those are not
//!   also written into `model.ldr` as MPD sections, where a reader would
//!   find them twice.
//!
//! Left out on purpose: `modelv2.ldr` and `model2.ldr`, Studio's other
//! encodings of the same build, which carry identifiers and BrickLink
//! numbers only Studio assigns — one that disagreed with `model.ldr` would
//! be worse than none, and Studio files from before them open without
//! them. And `model.ins`, Studio's own instruction layout, which Litor has
//! nothing to say in.
//!
//! The layout is the one files saved by Studio 2.23 to 2.26 have, as
//! published readers of them describe it and as the entries of such files
//! show. That Studio opens this minimum is expected, not yet seen.
//!
//! What a written `.io` holds and what [`crate::from_io`] reads back from it
//! are the same model: the round-trip tests below and in `litor_build` hold
//! it to that.

use std::io::Write;

use crate::ldr::Imported;
use crate::write::{Assemblies, WriteOptions, to_ldr};

/// The entry the model is in.
pub const MODEL: &str = "model.ldr";
/// The picture of the model.
pub const THUMBNAIL: &str = "thumbnail.png";
/// The parts Studio could not place when it saved: none.
pub const ERRORS: &str = "errorPartList.err";
/// The entry that says what kind of file this is. Lower case, as Studio
/// writes it.
pub const INFO: &str = ".info";
/// Where the model's own part files and images go.
pub const CUSTOM_PARTS: &str = "CustomParts";

/// What to write besides the model.
#[derive(Debug, Clone, Default)]
pub struct IoOptions {
    /// The model's name, as `model.ldr`'s header says it.
    pub name: String,
    /// A PNG of the model, for `thumbnail.png`. Left out when `None`.
    pub thumbnail: Option<Vec<u8>>,
    /// The time each entry says it was written. `None` writes the ZIP
    /// format's own earliest date, so the same model writes the same bytes.
    pub modified: Option<std::time::SystemTime>,
}

/// The model as a Studio `.io`: a plain ZIP, laid out as above.
///
/// Submodels and steps are always kept: a `.io` is the whole model, as it
/// is built.
pub fn to_io(model: &Imported, options: &IoOptions) -> Result<Vec<u8>, crate::Error> {
    let zip_error = |e: zip::result::ZipError| crate::Error::Zip(e.to_string());
    let io_error = crate::Error::Io;

    // The part files and images go into `CustomParts`, not after the model.
    let mut bare = model.clone();
    bare.part_files.clear();
    bare.images.clear();
    let write = WriteOptions { name: options.name.clone(), assemblies: Assemblies::Keep, steps: true };
    let mut text = to_ldr(&bare, &write);
    // Every section closed, as Studio closes each.
    text.push_str("0 NOFILE\n");
    let text = format!("\u{feff}{}", text.replace('\n', "\r\n"));

    let when = options.modified.map(zip_time).unwrap_or_default();
    let deflated = zip::write::SimpleFileOptions::default()
        .compression_method(zip::CompressionMethod::Deflated)
        .last_modified_time(when)
        .unix_permissions(0o644);

    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let entry = |zip: &mut zip::ZipWriter<_>, name: &str, bytes: &[u8]| -> Result<(), crate::Error> {
        zip.start_file(name, deflated).map_err(zip_error)?;
        zip.write_all(bytes).map_err(io_error)
    };
    entry(&mut zip, MODEL, text.as_bytes())?;
    if let Some(png) = &options.thumbnail {
        entry(&mut zip, THUMBNAIL, png)?;
    }
    entry(&mut zip, ERRORS, b"[]")?;
    entry(&mut zip, INFO, info(model).as_bytes())?;
    // Two files under one name — the same part carried twice — write the
    // first: a ZIP that names an entry twice is one readers differ on.
    let mut taken = std::collections::HashSet::new();
    let custom = model
        .part_files
        .iter()
        .map(|(path, text)| (format!("{CUSTOM_PARTS}/{}", library_path(path)), text.as_bytes()))
        .chain(
            model.images.iter().map(|(image, bytes)| (format!("{CUSTOM_PARTS}/parts/textures/{}", clean(image)), &bytes[..])),
        );
    for (name, bytes) in custom {
        if taken.insert(name.to_ascii_lowercase()) {
            entry(&mut zip, &name, bytes)?;
        }
    }
    Ok(zip.finish().map_err(zip_error)?.into_inner())
}

/// The `.info` entry: `{"version":…,"total_parts":…}`, the two fields
/// every Studio file has. (Later ones add `parts_db_version`, the version
/// of Studio's own parts list, which a file Studio did not write has no
/// way to know.)
///
/// `total_parts` counts the parts the model places — not the submodel
/// references, not the lines under a texture that only a program drawing
/// textures reads.
pub fn info(model: &Imported) -> String {
    format!("{{\"version\":\"{FORMAT_VERSION}\",\"total_parts\":{}}}", model.parts.len())
}

/// The version `.info` says the file is in, in the form Studio writes it:
/// the earliest release whose files are seen laid out as this one is, with
/// exactly these two fields in `.info`.
pub const FORMAT_VERSION: &str = "2.23.12_1";

/// A carried part file's path inside `CustomParts`: forward slashes, and
/// under `parts/` when it says no folder of its own.
fn library_path(path: &str) -> String {
    let path = clean(path);
    let lower = path.to_ascii_lowercase();
    if lower.starts_with("parts/") || lower.starts_with("p/") { path } else { format!("parts/{path}") }
}

/// A path as an entry name: forward slashes, nothing that climbs out of the
/// folder it is put in, no empty or dot segments.
fn clean(path: &str) -> String {
    let path = path.replace('\\', "/");
    let segments: Vec<&str> = path.split('/').filter(|s| !s.is_empty() && *s != "." && *s != "..").collect();
    if segments.is_empty() { "unnamed".to_owned() } else { segments.join("/") }
}

/// A moment as a ZIP entry's time, in UTC. A time the format cannot hold
/// (before 1980, after 2107) is its earliest date.
fn zip_time(at: std::time::SystemTime) -> zip::DateTime {
    let Ok(since) = at.duration_since(std::time::UNIX_EPOCH) else { return zip::DateTime::default() };
    let secs = since.as_secs();
    let (days, rest) = ((secs / 86_400) as i64, secs % 86_400);
    // Civil date from days since 1970-01-01 (Howard Hinnant's algorithm).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u8;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u8;
    let year = yoe + era * 400 + i64::from(month <= 2);
    let Ok(year) = u16::try_from(year) else { return zip::DateTime::default() };
    let (hour, minute, second) = ((rest / 3_600) as u8, (rest % 3_600 / 60) as u8, (rest % 60) as u8);
    zip::DateTime::from_date_and_time(year, month, day, hour, minute, second).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::from_io;
    use std::io::Read;

    /// Three assemblies, three steps, a custom part with a subpart, and a
    /// texture whose image the model carries.
    const BUILD: &str = "\
0 FILE main.ldr
0 Main
0 Name: main.ldr
1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 15 0 -48 0 0 0 1 0 1 0 -1 0 0 mine.dat
1 16 0 0 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 STEP
0 !TEXMAP NEXT PLANAR 60 -24 -20 140 -24 -20 60 -24 20 logo.png
1 1 100 -24 0 1 0 0 0 1 0 0 0 1 3001.dat
0 NOFILE
0 FILE wing.ldr
1 14 40 -56 0 1 0 0 0 1 0 0 0 1 3023.dat
1 16 0 0 0 1 0 0 0 1 0 0 0 1 tip.ldr
0 NOFILE
0 FILE tip.ldr
1 1 40 -64 20 1 0 0 0 1 0 0 0 1 3024.dat
";

    fn sample() -> Imported {
        let mut model = crate::from_ldr(BUILD);
        model.part_files = vec![
            ("parts/mine.dat".into(), "0 My Part\n0 !LDRAW_ORG Unofficial_Part\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\mine s01.dat\n".into()),
            ("parts/s/mine s01.dat".into(), "0 ~My Part Sub\n0 !LDRAW_ORG Unofficial_Subpart\n".into()),
            ("p/myprim.dat".into(), "0 Primitive\n0 !LDRAW_ORG Unofficial_Primitive\n".into()),
        ];
        model.images = vec![("logo.png".into(), vec![0x89, b'P', b'N', b'G', 1, 2, 3])];
        model
    }

    fn entries(bytes: &[u8]) -> Vec<(String, Vec<u8>, bool)> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("a ZIP");
        (0..archive.len())
            .map(|i| {
                let mut entry = archive.by_index(i).expect("plain");
                let mut out = Vec::new();
                entry.read_to_end(&mut out).expect("reads");
                (entry.name().to_owned(), out, entry.encrypted())
            })
            .collect()
    }

    fn options() -> IoOptions {
        IoOptions { name: "Main".into(), thumbnail: Some(b"\x89PNG thumb".to_vec()), modified: None }
    }

    #[test]
    fn the_archive_is_laid_out_as_studio_lays_it_out_and_nothing_is_enciphered() {
        let bytes = to_io(&sample(), &options()).expect("writes");
        let all = entries(&bytes);
        let names: Vec<&str> = all.iter().map(|(n, _, _)| n.as_str()).collect();
        assert_eq!(
            names,
            vec![
                "model.ldr",
                "thumbnail.png",
                "errorPartList.err",
                ".info",
                "CustomParts/parts/mine.dat",
                "CustomParts/parts/s/mine s01.dat",
                "CustomParts/p/myprim.dat",
                "CustomParts/parts/textures/logo.png",
            ]
        );
        assert!(all.iter().all(|(_, _, enciphered)| !enciphered), "every entry plain");
        // No bit 0 in any header's flags, the way a reader that never asks
        // would see it.
        for at in 0..bytes.len().saturating_sub(10) {
            if bytes[at..at + 4] == [b'P', b'K', 3, 4] {
                assert_eq!(bytes[at + 6] & 1, 0);
            }
        }
        assert_eq!(all[2].1, b"[]");
        let info = String::from_utf8(all[3].1.clone()).unwrap();
        assert_eq!(info, "{\"version\":\"2.23.12_1\",\"total_parts\":5}");
        let model = String::from_utf8(all[0].1.clone()).unwrap();
        assert!(model.starts_with("\u{feff}0 FILE Main.ldr\r\n"), "{model}");
        assert!(model.ends_with("0 NOFILE\r\n"), "{model}");
        assert!(!model.replace("\r\n", "").contains('\n'), "CRLF throughout");
        assert!(!model.contains("!DATA") && !model.contains("FILE mine.dat"), "carried files only once:\n{model}");
        // Every entry deflated, as Studio's are.
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).unwrap();
        for i in 0..archive.len() {
            assert_eq!(archive.by_index(i).unwrap().compression(), zip::CompressionMethod::Deflated);
        }
    }

    #[test]
    fn without_a_thumbnail_there_is_no_thumbnail_entry() {
        let options = IoOptions { thumbnail: None, ..options() };
        let names: Vec<String> = entries(&to_io(&sample(), &options).unwrap()).into_iter().map(|e| e.0).collect();
        assert!(!names.iter().any(|n| n == THUMBNAIL), "{names:?}");
    }

    #[test]
    fn what_is_written_reads_back_as_the_same_model() {
        let first = sample();
        let back = from_io(&to_io(&first, &options()).unwrap()).expect("reads");
        assert_eq!(back.source, MODEL);
        assert!(back.skipped.is_empty(), "{:?}", back.skipped);
        assert_eq!(back.steps, first.steps);
        assert_eq!(back.submodels.len(), first.submodels.len());
        let key = |m: &Imported| {
            let mut out: Vec<(String, u16, usize, usize, Vec<i64>)> = m
                .parts
                .iter()
                .map(|p| {
                    let cells = p.transform.iter().flatten().map(|v| (v * 1_000.0).round() as i64).collect();
                    (p.designation.clone(), p.color, p.step, p.submodel, cells)
                })
                .collect();
            out.sort();
            out
        };
        assert_eq!(key(&back), key(&first));
        assert_eq!(back.textures, first.textures);
        assert_eq!(back.part_files, first.part_files);
        assert_eq!(back.images, first.images);
    }

    #[test]
    fn the_same_model_writes_the_same_bytes() {
        assert_eq!(to_io(&sample(), &options()).unwrap(), to_io(&sample(), &options()).unwrap());
    }

    #[test]
    fn a_path_cannot_climb_out_of_custom_parts() {
        let mut model = sample();
        model.part_files = vec![("../../evil.dat".into(), "0 x\n".into()), ("loose.dat".into(), "0 y\n".into())];
        model.images = vec![("..\\up.png".into(), vec![1])];
        let names: Vec<String> = entries(&to_io(&model, &options()).unwrap()).into_iter().map(|e| e.0).collect();
        assert!(names.contains(&"CustomParts/parts/evil.dat".to_owned()), "{names:?}");
        assert!(names.contains(&"CustomParts/parts/loose.dat".to_owned()), "{names:?}");
        assert!(names.contains(&"CustomParts/parts/textures/up.png".to_owned()), "{names:?}");
    }

    #[test]
    fn a_time_is_written_as_the_zip_format_holds_it() {
        // 2026-12-01 09:30:12 UTC.
        let at = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_796_117_412);
        let t = zip_time(at);
        assert_eq!((t.year(), t.month(), t.day(), t.hour(), t.minute(), t.second()), (2026, 12, 1, 9, 30, 12));
        assert_eq!(zip_time(std::time::UNIX_EPOCH), zip::DateTime::default(), "before 1980");
    }
}
