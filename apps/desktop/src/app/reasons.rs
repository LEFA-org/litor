//! Why a file could not be opened or written, said in the builder's language.
//!
//! The crates' errors explain themselves in English, which is right for the
//! log and wrong for a status line read in Korean: put into "Open failed —
//! {e}", a Korean builder read half a sentence. Each error the open, import
//! and save paths can meet has its own sentence here instead, written as the
//! English source string the catalogs translate. The crate's own words still
//! go to the log.

use litor_build::project::{LoadError, SCHEMA_VERSION};
use litor_build::revision::RestoreError;

use crate::i18n::{t, tf};

/// A project file that could not be opened.
pub(super) fn load(error: &LoadError) -> String {
    eprintln!("open: {error}");
    match error {
        LoadError::Json(e) => match e.classify() {
            serde_json::error::Category::Eof => {
                t("The file ends too early. It may have been cut off while it was being written.").into()
            }
            serde_json::error::Category::Data => tf(
                "Something in the file is not what a Litor project holds (line {line}).",
                &[("line", &e.line())],
            ),
            serde_json::error::Category::Syntax | serde_json::error::Category::Io => {
                tf("The file is not a Litor project, or it is damaged (line {line}).", &[("line", &e.line())])
            }
        },
        LoadError::UnsupportedVersion(v) => tf(
            "It was saved by a newer Litor (format {v}; this one reads up to {max}). Update Litor to open it.",
            &[("v", v), ("max", &SCHEMA_VERSION)],
        ),
        LoadError::TooLarge { .. } => tf(
            "The file is larger than a Litor project gets (up to {mb} MB and {parts} parts), so it was not read.",
            &[
                ("mb", &(litor_build::project::MAX_FILE_BYTES / (1024 * 1024))),
                ("parts", &super::thousands(litor_build::project::MAX_PARTS as u64)),
            ],
        ),
    }
}

/// A file the system would not read or write.
pub(super) fn io(error: &std::io::Error) -> String {
    use std::io::ErrorKind;
    eprintln!("file: {error}");
    match error.kind() {
        ErrorKind::NotFound => t("The file or its folder is not there.").into(),
        ErrorKind::PermissionDenied => t("Litor is not allowed to use that file or folder.").into(),
        ErrorKind::StorageFull => t("The disk is full.").into(),
        ErrorKind::ReadOnlyFilesystem => t("The disk can only be read, not written.").into(),
        ErrorKind::IsADirectory => t("That is a folder, not a file.").into(),
        ErrorKind::InvalidData => t("The file is not text Litor can read.").into(),
        ErrorKind::AlreadyExists => t("A file with that name is already there.").into(),
        _ => match error.raw_os_error() {
            Some(code) => tf("The system reported error {code}.", &[("code", &code)]),
            None => t("The system reported an error.").into(),
        },
    }
}

/// An old revision that could not be rebuilt.
pub(super) fn restore(error: &RestoreError) -> String {
    eprintln!("history: {error}");
    match error {
        RestoreError::NoSuchRevision(r) => tf("There is no revision {rev}.", &[("rev", r)]),
        RestoreError::NoCheckpoint => {
            t("There is no snapshot to rebuild it from: it was saved before Litor kept them.").into()
        }
        // Already said in the builder's language: see `snapshot`.
        RestoreError::Unreadable(why) => why.clone(),
    }
}

/// A revision's snapshot, read and parsed — with any failure said as the
/// sentences above, so [`restore`] can pass it on.
pub(super) fn snapshot(
    document: &std::path::Path,
    name: &str,
    catalog: &litor_parts::Catalog,
) -> Result<litor_model::Model, String> {
    let json = crate::storage::read_object(document, name).map_err(|e| io(&e))?;
    litor_build::project::from_json(&json, |d| catalog.find(d), |p| catalog.size(p).extent())
        .map(|(model, _)| model)
        .map_err(|e| load(&e))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, has};

    fn json_error(text: &str) -> LoadError {
        LoadError::Json(serde_json::from_str::<litor_build::project::ProjectFile>(text).unwrap_err())
    }

    #[test]
    fn each_kind_of_bad_file_has_its_own_sentence() {
        assert!(load(&json_error("{\"schema_version\": 13, \"na")).contains("ends too early"));
        assert!(load(&json_error("not json")).contains("not a Litor project"));
        assert!(load(&json_error("{\"schema_version\": \"x\", \"name\": \"m\", \"parts\": []}")).contains("not what a Litor project holds"));
        let newer = load(&LoadError::UnsupportedVersion(99));
        assert!(newer.contains("format 99") && newer.contains(&SCHEMA_VERSION.to_string()), "{newer}");
    }

    #[test]
    fn a_system_error_is_said_without_the_systems_english() {
        let denied = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(io(&denied), "Litor is not allowed to use that file or folder.");
        let odd = std::io::Error::from_raw_os_error(9999);
        assert_eq!(io(&odd), "The system reported error 9999.");
    }

    #[test]
    fn every_sentence_here_has_korean() {
        for english in [
            "The file ends too early. It may have been cut off while it was being written.",
            "Something in the file is not what a Litor project holds (line {line}).",
            "The file is not a Litor project, or it is damaged (line {line}).",
            "It was saved by a newer Litor (format {v}; this one reads up to {max}). Update Litor to open it.",
            "The file or its folder is not there.",
            "Litor is not allowed to use that file or folder.",
            "The disk is full.",
            "The disk can only be read, not written.",
            "That is a folder, not a file.",
            "The file is not text Litor can read.",
            "A file with that name is already there.",
            "The system reported error {code}.",
            "The system reported an error.",
            "There is no revision {rev}.",
            "There is no snapshot to rebuild it from: it was saved before Litor kept them.",
            // The sentences they are put into, and the import's.
            "Open failed — {e}",
            "Save failed — {e}",
            "Could not write the recovery copy — {e}",
            "Cannot open revision {rev} — {e}",
            "The file is password-protected",
            "Studio saved it with a password, and Litor cannot open a locked file. In Studio, export the model as .ldr, or save it as .io with no password, and open that.",
            "It could not be opened as one. {retry}",
            "The file could not be read",
        ] {
            assert!(has(Lang::Ko, english), "no Korean for {english:?}");
        }
    }
}
