//! Convert a model into a LEFA Model Package.
//!
//! ```text
//! litor-pack <input> -o <outdir> [--ldraw <dir>] [--previous <package dir>] [--name <name>]
//! ```
//!
//! Prints the manifest as JSON on success. On failure prints
//! `{"step": ..., "message": ...}` and exits 1 — LEFA's worker stores that
//! object as the revision's failure, so it is one line of JSON and nothing
//! else on stdout.

use std::path::PathBuf;

use litor_pack::{Failure, Options};

fn usage() -> ! {
    eprintln!(
        "usage: litor-pack <input.io|.ldr|.mpd|.litor> -o <outdir> [--ldraw <dir>] [--previous <package dir>] [--name <name>]"
    );
    std::process::exit(2);
}

fn fail(failure: &Failure) -> ! {
    println!(
        "{}",
        serde_json::to_string(failure).expect("failure serialises")
    );
    std::process::exit(1);
}

/// `--ldraw`, else `LDRAW_DIR`, else `LITOR_LDRAW_PATH`, else `~/ldraw`.
fn library(explicit: Option<PathBuf>) -> Option<PathBuf> {
    let home = std::env::var_os("HOME").map(|h| PathBuf::from(h).join("ldraw"));
    [
        explicit,
        std::env::var_os("LDRAW_DIR").map(PathBuf::from),
        std::env::var_os("LITOR_LDRAW_PATH").map(PathBuf::from),
        home,
    ]
    .into_iter()
    .flatten()
    .find(|p| p.join("parts").is_dir())
}

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut input, mut out, mut ldraw) = (None, None, None);
    let mut options = Options::default();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-o" | "--out" => out = args.next().map(PathBuf::from),
            "--ldraw" => ldraw = args.next().map(PathBuf::from),
            "--previous" => options.previous = args.next().map(PathBuf::from),
            "--name" => options.name = args.next(),
            "-h" | "--help" => usage(),
            _ if input.is_none() && !arg.starts_with('-') => input = Some(PathBuf::from(arg)),
            _ => usage(),
        }
    }
    let (Some(input), Some(out)) = (input, out) else {
        usage()
    };
    let Some(root) = library(ldraw) else {
        fail(&Failure {
            step: "library",
            message: "no LDraw parts library: pass --ldraw <dir> or set LDRAW_DIR".into(),
        })
    };
    let catalog = litor_parts::Catalog::with_ldraw(&root);
    match litor_pack::convert(&input, &out, &catalog, &options) {
        Ok(manifest) => println!(
            "{}",
            serde_json::to_string(&manifest).expect("manifest serialises")
        ),
        Err(failure) => fail(&failure),
    }
}
