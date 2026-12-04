//! Litor desktop.
//!
//! The binary is a thin wrapper around this library so the UI can be driven
//! from tests: an immediate-mode panel is only "there" if something asks the
//! frame for it, and asking is exactly what a test can do.
//!
//! See `docs/litor_architecture_v0.2.md` for the plan this implements a slice
//! of, and `README.md` for what is and isn't here.

pub mod app;
#[cfg(target_os = "macos")]
pub mod macos;
pub mod camera;
pub mod diagnostics;
pub mod i18n;
pub mod jobs;
pub mod library_update;
pub mod links;
pub mod mouse;
pub mod part_pictures;
pub mod logs;
pub mod icon;
pub mod palettes;
pub mod print;
pub mod reference;
pub mod reveal;
pub mod selection;
pub mod settings;
pub mod status;
pub mod storage;
pub mod theme;
pub mod thumbnails;
pub mod ui;
