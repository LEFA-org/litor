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

/// A LEFA call that did not do what was asked. LEFA's own sentence (an
/// answer's `error`) is passed on as it came: LEFA says it in the account's
/// language. Everything the client put into words itself — a status with no
/// sentence, a server out of reach, an answer out of contract — is said
/// here instead, and the client's English goes to the log.
pub(crate) fn lefa(error: &litor_lefa::LefaError) -> String {
    use litor_lefa::LefaError;
    if let Some(said) = error.said() {
        return said.to_owned();
    }
    if !matches!(error, LefaError::Local { .. } | LefaError::Cancelled) {
        eprintln!("lefa: {error}");
    }
    match error {
        LefaError::Local { message } => message.clone(),
        LefaError::Unauthorized { .. } => t("LEFA did not accept the saved token. Connect again.").into(),
        LefaError::NotFound { .. } => t("LEFA has no such project or revision for this account.").into(),
        LefaError::Conflict { latest, .. } => tf("LEFA has a newer revision, v{n}.", &[("n", &latest.number)]),
        LefaError::NotReady { .. } => t("LEFA is still converting that revision.").into(),
        LefaError::Offline { .. } => t("LEFA could not be reached.").into(),
        LefaError::Server { status: 413, .. } => t("That is larger than LEFA takes.").into(),
        LefaError::Server { status: 429, .. } => t("LEFA is getting too many requests from this account. Wait a minute, then try again.").into(),
        LefaError::Server { status, .. } if *status >= 500 => {
            tf("LEFA had a problem on its side (error {status}). Try again in a moment.", &[("status", status)])
        }
        LefaError::Server { status, .. } => tf("LEFA turned the request down (error {status}).", &[("status", status)]),
        LefaError::Invalid { .. } => t("LEFA answered in a way this Litor does not understand. Litor or LEFA may need an update.").into(),
        LefaError::Insecure { server } => super::lefa::insecure_words(server),
        LefaError::Cancelled => t("Stopped before it finished.").into(),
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
    fn lefas_own_sentence_is_kept_and_the_clients_english_is_not() {
        use litor_lefa::LefaError;
        // LEFA wrote it: as it came, in whatever language LEFA chose.
        let said = LefaError::Server { status: 400, message: "\u{c81c}\u{baa9}\u{c744} \u{c801}\u{c5b4} \u{c8fc}\u{c138}\u{c694}.".into() };
        assert_eq!(lefa(&said), "\u{c81c}\u{baa9}\u{c744} \u{c801}\u{c5b4} \u{c8fc}\u{c138}\u{c694}.");
        let said = LefaError::NotFound { message: "Project not found.".into() };
        assert_eq!(lefa(&said), "Project not found.");
        // The client's words: never shown as they are.
        for (error, words) in [
            (LefaError::Offline { message: "Connection refused (os error 61)".into() }, "LEFA could not be reached."),
            (LefaError::Invalid { message: "missing field `id` at line 1".into() }, "LEFA answered in a way this Litor does not understand. Litor or LEFA may need an update."),
            (LefaError::Server { status: 502, message: "HTTP 502: Bad Gateway".into() }, "LEFA had a problem on its side (error 502). Try again in a moment."),
            (LefaError::Server { status: 500, message: "HTTP 500".into() }, "LEFA had a problem on its side (error 500). Try again in a moment."),
            (LefaError::Server { status: 413, message: "HTTP 413".into() }, "That is larger than LEFA takes."),
            (LefaError::Server { status: 429, message: "HTTP 429".into() }, "LEFA is getting too many requests from this account. Wait a minute, then try again."),
            (LefaError::Server { status: 418, message: "HTTP 418".into() }, "LEFA turned the request down (error 418)."),
            (LefaError::Unauthorized { message: "HTTP 401".into() }, "LEFA did not accept the saved token. Connect again."),
            (LefaError::NotFound { message: "HTTP 404".into() }, "LEFA has no such project or revision for this account."),
            (LefaError::NotReady { message: "HTTP 409".into() }, "LEFA is still converting that revision."),
            (LefaError::Cancelled, "Stopped before it finished."),
            (LefaError::Local { message: "The disk is full.".into() }, "The disk is full."),
        ] {
            assert_eq!(lefa(&error), words, "{error:?}");
        }
        let insecure = lefa(&LefaError::Insecure { server: "http://lefa.example".into() });
        assert!(insecure.starts_with("http://lefa.example is plain http"), "{insecure}");
    }

    #[test]
    fn every_lefa_sentence_here_has_korean() {
        for english in [
            "LEFA did not accept the saved token. Connect again.",
            "LEFA has no such project or revision for this account.",
            "LEFA has a newer revision, v{n}.",
            "LEFA is still converting that revision.",
            "LEFA could not be reached.",
            "That is larger than LEFA takes.",
            "LEFA is getting too many requests from this account. Wait a minute, then try again.",
            "LEFA had a problem on its side (error {status}). Try again in a moment.",
            "LEFA turned the request down (error {status}).",
            "LEFA answered in a way this Litor does not understand. Litor or LEFA may need an update.",
            "Stopped before it finished.",
            "{server} is plain http, so Litor does not sign in there: the token would cross the network unencrypted. Use its https address. Plain http is only for a LEFA on this computer (localhost).",
            "Write the whole address, starting with https://.",
            "the keychain did not answer",
        ] {
            assert!(has(Lang::Ko, english), "no Korean for {english:?}");
        }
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
