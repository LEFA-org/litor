//! The app's own log, and what it leaves when it crashes.
//!
//! Both live in `logs` under Litor's folder (`storage::support_dir`):
//! `~/Library/Application Support/Litor/logs` on the Mac,
//! `%APPDATA%\Litor\logs` on Windows. **Nothing here is sent anywhere.** The
//! Diagnostics window shows the folder and exports a copy; what happens to
//! that copy is the builder's call.
//!
//! - `litor.log`: one line per thing worth knowing after the fact — the app
//!   starting, a failure the status line reported. Capped at
//!   [`LOG_CAP`] bytes; past that it becomes `litor.1.log`, the old
//!   `litor.1.log` becomes `litor.2.log`, and the oldest is dropped.
//! - `crash-<when>.log`: written by the panic hook — the time, the version,
//!   the system, the message and a backtrace. The next launch notices one it
//!   has not shown and offers to open it.
//!
//! **What a log line may hold.** Every line goes through [`redact`] before it
//! is written: the home folder is written `~` and the folders under it are
//! dropped, so a path keeps only its file name — enough to tell which file
//! an error was about, and nothing about where a person keeps things or what
//! their account is called. Sign-in tokens and anything else that looks like
//! a secret are replaced. Model contents are never logged: the lines are the
//! status line's sentences, which name a model at most.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

/// How large `litor.log` grows before it is rotated.
pub const LOG_CAP: u64 = 512 * 1024;
/// Rotated logs kept beside the live one.
const ROTATED: usize = 2;
/// Crash logs kept; older ones are removed when a new one is written.
const CRASHES: usize = 10;

/// Where the logs live, once [`init`] has run.
static DIR: OnceLock<PathBuf> = OnceLock::new();
/// One writer at a time, so two threads' lines do not interleave.
static WRITE: Mutex<()> = Mutex::new(());

/// The logs folder: `logs` in Litor's own folder.
pub fn dir() -> Option<PathBuf> {
    Some(crate::storage::support_dir()?.join("logs"))
}

/// Start logging: note the launch and install the crash hook. Called once,
/// from `main`. Until it is, [`line`] writes nothing — which is what keeps
/// the tests from writing into a real log.
pub fn init() {
    let Some(dir) = dir() else { return };
    if std::fs::create_dir_all(&dir).is_err() || DIR.set(dir).is_err() {
        return;
    }
    install_crash_hook();
    line(Level::Info, &format!("Litor {} started · {}", env!("CARGO_PKG_VERSION"), system()));
}

/// "macos aarch64".
fn system() -> String {
    format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Level {
    Info,
    Warn,
    Error,
}

impl Level {
    fn word(self) -> &'static str {
        match self {
            Self::Info => "info ",
            Self::Warn => "warn ",
            Self::Error => "error",
        }
    }
}

/// Append a line to `litor.log`, redacted, rotating first when it is full.
/// Best effort: a log that cannot be written is not worth a complaint.
pub fn line(level: Level, message: &str) {
    let Some(dir) = DIR.get() else { return };
    let home = crate::storage::home_dir().map(|h| h.to_string_lossy().into_owned());
    let text = format_line(unix_now(), level, message, home.as_deref());
    let _guard = WRITE.lock();
    let _ = append_in(dir, &text, LOG_CAP);
}

/// One log line: `2026-11-29 10:04:31Z warn  Open failed — …`, redacted.
pub fn format_line(at: u64, level: Level, message: &str, home: Option<&str>) -> String {
    let one_line = message.replace(['\n', '\r'], " ");
    format!("{} {} {}", timestamp(at), level.word(), redact(&one_line, home))
}

fn append_in(dir: &Path, text: &str, cap: u64) -> io::Result<()> {
    let live = dir.join("litor.log");
    if std::fs::metadata(&live).is_ok_and(|m| m.len() + text.len() as u64 + 1 > cap) {
        rotate(dir);
    }
    let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&live)?;
    writeln!(file, "{text}")
}

/// `litor.log` → `litor.1.log` → `litor.2.log` → gone.
fn rotate(dir: &Path) {
    let name = |n: usize| if n == 0 { dir.join("litor.log") } else { dir.join(format!("litor.{n}.log")) };
    let _ = std::fs::remove_file(name(ROTATED));
    for n in (0..ROTATED).rev() {
        let _ = std::fs::rename(name(n), name(n + 1));
    }
}

/// The log files, oldest first: what Export puts together.
fn log_files(dir: &Path) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> =
        (1..=ROTATED).rev().map(|n| dir.join(format!("litor.{n}.log"))).chain([dir.join("litor.log")]).collect();
    out.extend(crash_logs(dir));
    out.retain(|p| p.is_file());
    out
}

/// Every log as one text, for Export logs. Redacted again on the way out,
/// in case a line came from a build that did not redact.
pub fn export_text() -> String {
    let Some(dir) = DIR.get().cloned().or_else(dir) else { return String::new() };
    let home = crate::storage::home_dir().map(|h| h.to_string_lossy().into_owned());
    let mut out = format!("Litor {} · {}\n", env!("CARGO_PKG_VERSION"), system());
    for path in log_files(&dir) {
        let Ok(text) = std::fs::read_to_string(&path) else { continue };
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        out.push_str(&format!("\n==> {name} <==\n"));
        for l in text.lines() {
            out.push_str(&redact(l, home.as_deref()));
            out.push('\n');
        }
    }
    out
}

// ---------------------------------------------------------------------------
// crashes
// ---------------------------------------------------------------------------

/// Write a crash log on any panic, then let the default hook print it as
/// before.
fn install_crash_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(dir) = DIR.get() {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_owned())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "(no message)".to_owned());
            let at = info.location().map(|l| format!("{}:{}", l.file(), l.line())).unwrap_or_default();
            let thread = std::thread::current().name().unwrap_or("unnamed").to_owned();
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let home = crate::storage::home_dir().map(|h| h.to_string_lossy().into_owned());
            let text = crash_text(unix_now(), &thread, &message, &at, &backtrace, home.as_deref());
            let _ = write_crash_in(dir, unix_now(), &text);
            line(Level::Error, &format!("panicked on thread {thread}: {message} at {at}"));
        }
        previous(info);
    }));
}

/// What a crash log says, redacted.
pub fn crash_text(at: u64, thread: &str, message: &str, location: &str, backtrace: &str, home: Option<&str>) -> String {
    let body = format!(
        "Litor crash log\n\
         time     {}\n\
         version  {}\n\
         system   {}\n\
         thread   {thread}\n\
         message  {message}\n\
         at       {location}\n\
         \n\
         backtrace\n{backtrace}\n",
        timestamp(at),
        env!("CARGO_PKG_VERSION"),
        system(),
    );
    body.lines().map(|l| redact(l, home)).collect::<Vec<_>>().join("\n") + "\n"
}

fn write_crash_in(dir: &Path, at: u64, text: &str) -> io::Result<PathBuf> {
    let stamp = timestamp(at).replace([' ', ':', '-'], "").replace('Z', "");
    let mut path = dir.join(format!("crash-{stamp}.log"));
    let mut n = 1;
    while path.exists() {
        n += 1;
        path = dir.join(format!("crash-{stamp}-{n}.log"));
    }
    std::fs::write(&path, text)?;
    let crashes = crash_logs(dir);
    if crashes.len() > CRASHES {
        for old in &crashes[..crashes.len() - CRASHES] {
            let _ = std::fs::remove_file(old);
        }
    }
    Ok(path)
}

/// The crash logs in `dir`, oldest first (the names sort by time).
fn crash_logs(dir: &Path) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut out: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("crash-") && n.ends_with(".log"))
        })
        .collect();
    out.sort();
    out
}

/// The newest crash log the builder has not been told about, if any.
pub fn unseen_crash() -> Option<PathBuf> {
    unseen_in(&DIR.get().cloned().or_else(dir)?)
}

fn unseen_in(dir: &Path) -> Option<PathBuf> {
    let newest = crash_logs(dir).pop()?;
    let seen = std::fs::read_to_string(dir.join("crash-seen")).unwrap_or_default();
    let name = newest.file_name()?.to_string_lossy().into_owned();
    (seen.trim() != name).then_some(newest)
}

/// Remember that `crash` has been offered, so the next launch is quiet.
pub fn mark_seen(crash: &Path) {
    if let (Some(dir), Some(name)) = (crash.parent(), crash.file_name()) {
        let _ = crate::storage::write_atomic(&dir.join("crash-seen"), name.to_string_lossy().as_bytes());
    }
}

// ---------------------------------------------------------------------------
// redaction
// ---------------------------------------------------------------------------

/// `text` with nothing in it a log should not keep.
///
/// - The home folder becomes `~`, matched without regard to case on
///   Windows' drive-letter paths and with either slash; then the folders of
///   a path under it are dropped, `~/Models/Dragon.litor` → `~/…/Dragon.litor`.
/// - `Bearer …`, `token=…`, `"access_token": "…"` and the like lose their
///   value, and so does any word that looks like a LEFA token (`lefa_…`) or
///   an opaque secret: 32 or more letters, digits and `-_.=+/` with both
///   letters and digits in it. Content hashes go with them; a log has no use
///   for those either.
pub fn redact(text: &str, home: Option<&str>) -> String {
    let mut out = text.to_owned();
    if let Some(home) = home.map(|h| h.trim_end_matches(['/', '\\'])).filter(|h| h.len() > 1) {
        for spelling in [home.to_owned(), home.replace('\\', "/"), home.replace('/', "\\")] {
            out = replace_ignoring_case(&out, &spelling, "~");
        }
    }
    out = collapse_home_paths(&out);
    redact_secrets(&out)
}

/// Replace every `needle` in `haystack`, ASCII case aside, where it ends a
/// word or is followed by a path separator (so `/Users/ab` is not cut out of
/// `/Users/abc`).
fn replace_ignoring_case(haystack: &str, needle: &str, with: &str) -> String {
    if needle.is_empty() {
        return haystack.to_owned();
    }
    let lower = haystack.to_ascii_lowercase();
    let find = needle.to_ascii_lowercase();
    let mut out = String::with_capacity(haystack.len());
    let mut from = 0;
    while let Some(found) = lower[from..].find(&find) {
        let start = from + found;
        let end = start + find.len();
        let boundary = haystack[end..].chars().next().is_none_or(|c| !(c.is_alphanumeric() || c == '_' || c == '.'));
        out.push_str(&haystack[from..start]);
        out.push_str(if boundary { with } else { &haystack[start..end] });
        from = end;
    }
    out.push_str(&haystack[from..]);
    out
}

/// `~/a/b/c.litor` → `~/…/c.litor`: a path under home keeps its file name.
///
/// A path in a sentence ends at a quote, a newline, or one of the status
/// line's separators (` — `, ` · `, `: `, `, `, `)`); folders with spaces in
/// their names are part of it until then.
fn collapse_home_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = [rest.find("~/"), rest.find("~\\")].into_iter().flatten().min() {
        out.push_str(&rest[..at]);
        let path = &rest[at..];
        let stop = ["\"", "'", "\n", " — ", " · ", ": ", ", ", ")", "]", "`"]
            .iter()
            .filter_map(|s| path[1..].find(s).map(|i| i + 1))
            .min()
            .unwrap_or(path.len());
        let whole = &path[..stop];
        let sep = if whole.as_bytes().get(1) == Some(&b'\\') { '\\' } else { '/' };
        match whole[2..].rfind(['/', '\\']) {
            Some(last) => {
                out.push('~');
                out.push(sep);
                out.push('…');
                out.push_str(&whole[2 + last..]);
            }
            None => out.push_str(whole),
        }
        rest = &path[stop..];
    }
    out.push_str(rest);
    out
}

/// Names whose value is a secret wherever it appears as `name=value`,
/// `name: value` or `"name": "value"`.
const SECRET_KEYS: &[&str] =
    &["token", "access_token", "refresh_token", "authorization", "password", "secret", "code_verifier", "api_key"];

fn redact_secrets(text: &str) -> String {
    let mut words: Vec<String> = Vec::new();
    let mut hide_next = false;
    for word in split_keeping_spaces(text) {
        if word.trim().is_empty() {
            words.push(word.to_owned());
            continue;
        }
        if hide_next {
            words.push(hidden(word));
            hide_next = false;
            continue;
        }
        let bare = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '_' && c != '-').to_ascii_lowercase();
        if bare == "bearer" {
            words.push(word.to_owned());
            hide_next = true;
            continue;
        }
        // `token=abc` and `"token":"abc"` in one word; `token:` / `"token":` before the next.
        let key_value = word.find(['=', ':']).filter(|&i| {
            let key = word[..i].trim_matches(|c: char| c == '"' || c == '\'' || c == '{' || c == ',').to_ascii_lowercase();
            SECRET_KEYS.contains(&key.as_str())
        });
        if let Some(i) = key_value {
            if word[i + 1..].trim_matches(|c: char| c == '"' || c == ',' || c == '}').is_empty() {
                words.push(word.to_owned());
                hide_next = true;
            } else {
                words.push(format!("{}[redacted]", &word[..=i]));
            }
            continue;
        }
        if looks_secret(word) {
            words.push(hidden(word));
            continue;
        }
        words.push(word.to_owned());
    }
    words.concat()
}

/// The word with its run of secret-looking characters replaced, keeping
/// the punctuation around it.
fn hidden(word: &str) -> String {
    let start = word.find(|c: char| c.is_alphanumeric()).unwrap_or(0);
    let end = word.rfind(|c: char| c.is_alphanumeric() || c == '=').map_or(word.len(), |i| i + 1);
    format!("{}[redacted]{}", &word[..start], &word[end.max(start)..])
}

fn looks_secret(word: &str) -> bool {
    let core = word.trim_matches(|c: char| !(c.is_alphanumeric() || "-_.=+/".contains(c)));
    if core.to_ascii_lowercase().starts_with("lefa_") && core.len() > "lefa_".len() {
        return true;
    }
    core.len() >= 32
        && core.chars().all(|c| c.is_ascii_alphanumeric() || "-_.=+/".contains(c))
        && core.chars().any(|c| c.is_ascii_digit())
        && core.chars().any(|c| c.is_ascii_alphabetic())
        // A path is not a secret, and has been dealt with above.
        && !core.contains('/')
}

/// Words and the spaces between them, in order, so joining them gives the
/// text back.
fn split_keeping_spaces(text: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    let mut space = None;
    for (i, c) in text.char_indices() {
        let is_space = c.is_whitespace();
        if space.is_some_and(|s| s != is_space) {
            out.push(&text[start..i]);
            start = i;
        }
        space = Some(is_space);
    }
    if start < text.len() {
        out.push(&text[start..]);
    }
    out
}

// ---------------------------------------------------------------------------
// time
// ---------------------------------------------------------------------------

fn unix_now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// `2026-11-29 10:04:31Z`, in UTC: a log read on another machine, or after
/// the clocks change, still means one moment.
pub fn timestamp(at: u64) -> String {
    let (year, month, day) = crate::ui::home::civil(at / 86_400);
    let secs = at % 86_400;
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}:{:02}Z", secs / 3600, secs / 60 % 60, secs % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-logs-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const TOKEN: &str = "lefa_9f8e7d6c5b4a39281706f5e4d3c2b1a0";

    #[test]
    fn a_log_line_never_holds_a_token_or_a_path_under_home() {
        let mac = "/Users/someone";
        let lines = [
            format!("Open failed — {mac}/Models/Secret Plans/Dragon.litor: cut short"),
            format!("Could not read {mac}/Downloads/x.io · bad zip"),
            format!("GET https://lefa.example/api with Authorization: Bearer {TOKEN}"),
            format!("{{\"access_token\": \"{TOKEN}\", \"user\": 1}}"),
            format!("token={TOKEN}&next=1"),
            format!("Could not read the LEFA token — {TOKEN}"),
            format!("refresh_token: eyJhbGciOiJIUzI1NiJ9.eyJzdWIiOiIxMjM0NSJ9.c2lnbmF0dXJlMTIzNDU2"),
        ];
        for message in &lines {
            let line = format_line(1_764_410_671, Level::Warn, message, Some(mac));
            assert!(!line.contains(TOKEN), "{line}");
            assert!(!line.contains("lefa_9f8e"), "{line}");
            assert!(!line.contains("eyJ"), "{line}");
            assert!(!line.contains(mac), "{line}");
            assert!(!line.contains("someone"), "{line}");
            assert!(!line.contains("Secret Plans"), "the folders go too: {line}");
        }
        let first = format_line(1_764_410_671, Level::Warn, &lines[0], Some(mac));
        assert_eq!(first, "2025-11-29 10:04:31Z warn  Open failed — ~/…/Dragon.litor: cut short");
        let second = format_line(0, Level::Info, &lines[1], Some(mac));
        assert!(second.ends_with("Could not read ~/…/x.io · bad zip"), "{second}");
    }

    #[test]
    fn a_windows_home_is_redacted_whatever_its_case_or_slashes() {
        let home = r"C:\Users\Someone";
        for message in [
            r"Open failed — C:\Users\Someone\Documents\Dragon.litor: cut short",
            r"Open failed — c:\users\someone\Documents\Dragon.litor: cut short",
            "Open failed — C:/Users/Someone/Documents/Dragon.litor: cut short",
        ] {
            let line = redact(message, Some(home));
            assert!(!line.to_ascii_lowercase().contains("someone"), "{line}");
            assert!(!line.contains("Documents"), "{line}");
            assert!(line.contains("Dragon.litor"), "{line}");
        }
        // A neighbour whose name starts the same is not someone else's home.
        assert_eq!(redact(r"C:\Users\Someone2\x", Some(home)), r"C:\Users\Someone2\x");
    }

    #[test]
    fn what_is_not_secret_is_left_as_written() {
        let plain = "Opened 'Clockwork Dragon' (1,204 parts) · 3 notes";
        assert_eq!(redact(plain, Some("/Users/someone")), plain);
        assert_eq!(redact("saved at rev 16", None), "saved at rev 16");
    }

    #[test]
    fn the_log_rotates_at_its_cap_and_keeps_two_old_ones() {
        let dir = scratch("rotate");
        let line = "x".repeat(99);
        for _ in 0..40 {
            append_in(&dir, &line, 1000).unwrap();
        }
        let live = std::fs::metadata(dir.join("litor.log")).unwrap().len();
        assert!(live <= 1000, "{live}");
        assert!(dir.join("litor.1.log").is_file());
        assert!(dir.join("litor.2.log").is_file());
        assert!(!dir.join("litor.3.log").exists(), "only two old ones");
        assert_eq!(log_files(&dir).len(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_crash_log_says_what_happened_and_is_offered_once() {
        let dir = scratch("crash");
        assert!(unseen_in(&dir).is_none());
        let text = crash_text(
            1_764_410_671,
            "main",
            &format!("token {TOKEN} in /Users/someone/Models/a.litor"),
            "apps/desktop/src/app.rs:10",
            "   0: litor::main\n             at /Users/someone/.cargo/registry/src/x.rs:1:1",
            Some("/Users/someone"),
        );
        assert!(text.contains("version  ") && text.contains("system   ") && text.contains("backtrace"));
        assert!(text.contains("litor::main"));
        assert!(!text.contains(TOKEN) && !text.contains("someone"), "{text}");
        let path = write_crash_in(&dir, 1_764_410_671, &text).unwrap();
        assert_eq!(path.file_name().unwrap(), "crash-20251129100431.log");
        assert_eq!(unseen_in(&dir).as_deref(), Some(path.as_path()));
        mark_seen(&path);
        assert!(unseen_in(&dir).is_none(), "told once");
        // Only the newest few are kept.
        for n in 0..(CRASHES as u64 + 3) {
            write_crash_in(&dir, 1_764_500_000 + n, "x").unwrap();
        }
        assert_eq!(crash_logs(&dir).len(), CRASHES);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn nothing_is_written_until_the_log_is_started() {
        // Tests run without `init`, so a line from a test touches no disk.
        assert!(DIR.get().is_none());
        line(Level::Error, "nowhere");
    }
}
