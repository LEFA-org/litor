//! Handing a file to the system: show it in its folder, or open it.
//!
//! One place for what was three copies of `open -R`, each with its own idea
//! of what to do off the Mac.
//!
//! - macOS: `open -R <file>` selects it in Finder; `open <target>` opens it.
//! - Windows: `explorer /select,"<file>"` selects it in File Explorer;
//!   `explorer "<target>"` opens a file with its app, or a URL in the browser.
//!   Explorer is a windowed program, so no console flashes up, as it would
//!   for `cmd /c start`.
//! - Linux and the rest: `xdg-open <folder>` (there is no portable "select"),
//!   and `xdg-open <target>`.
//!
//! Both start the program and return; neither waits for it.

use std::io;
use std::path::Path;
use std::process::Command;

/// Show `file` selected in its folder.
pub fn reveal(file: &Path) -> io::Result<()> {
    reveal_command(file).spawn().map(drop)
}

/// Open `target` — a file, a folder or a URL — with what the system opens
/// it with.
pub fn open(target: impl AsRef<std::ffi::OsStr>) -> io::Result<()> {
    open_command(target.as_ref()).spawn().map(drop)
}

#[cfg(target_os = "macos")]
fn reveal_command(file: &Path) -> Command {
    let mut command = Command::new("open");
    command.arg("-R").arg(file);
    command
}

#[cfg(target_os = "macos")]
fn open_command(target: &std::ffi::OsStr) -> Command {
    let mut command = Command::new("open");
    command.arg(target);
    command
}

#[cfg(windows)]
fn reveal_command(file: &Path) -> Command {
    use std::os::windows::process::CommandExt as _;
    // Explorer reads `/select,` and the path as one argument and wants the
    // path itself quoted, which Rust's own quoting does not do — so the
    // argument goes in raw. It wants backslashes too.
    let mut command = Command::new("explorer");
    command.raw_arg(format!("/select,\"{}\"", windows_path(file.as_os_str())));
    command
}

#[cfg(windows)]
fn open_command(target: &std::ffi::OsStr) -> Command {
    use std::os::windows::process::CommandExt as _;
    let text = target.to_string_lossy();
    let shown = if text.contains("://") { text.into_owned() } else { windows_path(target) };
    let mut command = Command::new("explorer");
    command.raw_arg(format!("\"{shown}\""));
    command
}

#[cfg(windows)]
fn windows_path(path: &std::ffi::OsStr) -> String {
    path.to_string_lossy().replace('/', "\\")
}

#[cfg(not(any(target_os = "macos", windows)))]
fn reveal_command(file: &Path) -> Command {
    let folder = file.parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or(Path::new("."));
    let mut command = Command::new("xdg-open");
    command.arg(folder);
    command
}

#[cfg(not(any(target_os = "macos", windows)))]
fn open_command(target: &std::ffi::OsStr) -> Command {
    let mut command = Command::new("xdg-open");
    command.arg(target);
    command
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(command: &Command) -> Vec<String> {
        command.get_args().map(|a| a.to_string_lossy().into_owned()).collect()
    }

    #[test]
    fn each_platform_asks_its_own_file_browser() {
        let file = Path::new("/somewhere/Gao Icarus.litor");
        let reveal = reveal_command(file);
        let open = open_command(file.as_os_str());
        let program = reveal.get_program().to_string_lossy().into_owned();
        if cfg!(target_os = "macos") {
            assert_eq!(program, "open");
            assert_eq!(args(&reveal), ["-R", "/somewhere/Gao Icarus.litor"]);
            assert_eq!(args(&open), ["/somewhere/Gao Icarus.litor"]);
        } else if cfg!(windows) {
            assert_eq!(program, "explorer");
            assert_eq!(open.get_program(), "explorer");
        } else {
            assert_eq!(program, "xdg-open");
            assert_eq!(args(&reveal), ["/somewhere"]);
            assert_eq!(args(&open), ["/somewhere/Gao Icarus.litor"]);
        }
    }
}
