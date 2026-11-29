//! For tests that need the LDraw library: what they do when it is not there.
//!
//! The library is ~600 MB, separately licensed and not in the repository, so
//! a test that needs it returns early on a machine without one. An early
//! return looks exactly like a pass, which is how a CI run without the
//! library used to report seventy tests green that had not run. So every
//! such return goes through [`no_library`] first, which:
//!
//! - prints `SKIPPED (no LDraw library): <test>` (seen with `--nocapture`);
//! - appends the same line to the file `LITOR_SKIP_LOG` names, if set, so a
//!   run can count its skips without capturing every test's output;
//! - fails the test when `LITOR_REQUIRE_LDRAW` is set, so a run that is
//!   meant to have the library (CI downloads it) cannot quietly lose it.

use std::io::Write as _;

/// Say that the calling test is not running for want of the library — and
/// fail it instead when `LITOR_REQUIRE_LDRAW` is set. Call it right before
/// the early return.
#[track_caller]
pub fn no_library() {
    // libtest runs each test on a thread named after it.
    let thread = std::thread::current();
    let test = thread.name().filter(|n| *n != "main").unwrap_or("a test");
    let line = format!("SKIPPED (no LDraw library): {test}");
    eprintln!("{line}");
    if let Some(log) = std::env::var_os("LITOR_SKIP_LOG").filter(|v| !v.is_empty())
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(log)
    {
        // One write per line: appends this small do not interleave.
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
    if required() {
        panic!(
            "{test} needs the LDraw library, and LITOR_REQUIRE_LDRAW is set. \
             LITOR_LDRAW_PATH is {:?}; it must name a folder with parts/ in it.",
            std::env::var_os("LITOR_LDRAW_PATH")
        );
    }
}

/// `LITOR_REQUIRE_LDRAW` is set to anything but empty or `0`.
pub fn required() -> bool {
    std::env::var("LITOR_REQUIRE_LDRAW").is_ok_and(|v| !v.is_empty() && v != "0")
}
