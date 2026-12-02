//! Preferences, the app side: what the window shows that is not a
//! preference — the shortcut table, the diagnostics card, the library and
//! the caches — and what its buttons ask for. `ui/settings.rs` draws it.

use std::path::Path;

use super::LitorApp;
use crate::diagnostics::bytes;
use crate::ui::settings::{self, Action, Cell, Diagnostics, Section, View};
use crate::i18n::{plural, t, tf};
use crate::ui::thousands;

/// A thumbnail on the GPU: 128 square, four bytes a pixel.
const THUMBNAIL_BYTES: u64 = 128 * 128 * 4;

/// A path as a person reads it: the home folder written `~`.
pub(super) fn tilde(path: &Path) -> String {
    crate::storage::tilde(&path.display().to_string())
}

/// A path with its folders left out: `~/…/name.litor`.
pub(super) fn redacted(path: &Path) -> String {
    let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
    format!("~/…/{name}")
}

impl LitorApp {
    pub(super) fn preferences_window(&mut self, ctx: &egui::Context) {
        if !self.settings_window.open {
            return;
        }
        self.ai_page_refresh();
        let view = self.preferences_view();
        let pose = self.settings.pose;
        let actions = settings::show(ctx, &mut self.settings_window, &mut self.settings, &view);
        // POSE's switches start from the preference, and follow it.
        if self.settings.pose != pose {
            let p = self.settings.pose;
            self.pose_draft.show_bodies = p.show_bodies;
            self.pose_draft.show_joints = p.show_joints;
            self.pose_draft.show_links = p.show_links;
        }
        for action in actions {
            self.preferences_action(ctx, action, &view);
        }
    }

    fn preferences_action(&mut self, ctx: &egui::Context, action: Action, view: &View) {
        let pick_folder = |start: std::path::PathBuf| rfd::FileDialog::new().set_directory(start).pick_folder();
        match action {
            Action::ChooseProjectsFolder => {
                if let Some(dir) = pick_folder(self.settings.general.resolved_directory()) {
                    self.settings.general.project_directory = dir.display().to_string();
                }
            }
            Action::ChoosePhotoFolder => {
                if let Some(dir) = pick_folder(self.settings.photo.resolved_directory()) {
                    self.settings.photo.directory = dir.display().to_string();
                }
            }
            Action::ChooseLdraw | Action::ChooseParts => {
                let parts = action == Action::ChooseParts;
                let start = litor_parts::default_ldraw_path().unwrap_or_else(|| self.settings.general.resolved_directory());
                if let Some(dir) = pick_folder(start) {
                    if dir.join("parts").is_dir() {
                        let previous = (self.settings.files.ldraw_path.clone(), self.settings.files.parts_path.clone());
                        let path = dir.display().to_string();
                        if parts {
                            self.settings.files.parts_path = path;
                        } else {
                            self.settings.files.ldraw_path = path;
                        }
                        self.reload_library(previous);
                    } else if parts {
                        self.status = tf("{path} has no parts folder, so there are no parts in it to read.", &[("path", &tilde(&dir))]);
                    } else {
                        self.status = tf("{path} is not an LDraw library: it has no parts folder.", &[("path", &tilde(&dir))]);
                    }
                }
            }
            Action::DefaultLdraw | Action::NoParts => {
                let previous = (self.settings.files.ldraw_path.clone(), self.settings.files.parts_path.clone());
                if action == Action::NoParts {
                    self.settings.files.parts_path.clear();
                } else {
                    self.settings.files.ldraw_path.clear();
                }
                self.reload_library(previous);
            }
            Action::ClearCache => {
                let n = self.thumbnails.cached();
                self.thumbnails.forget_all();
                self.status = plural(
                    n,
                    "{n} thumbnail cleared; it is drawn again when it is seen.",
                    "{n} thumbnails cleared; they are drawn again as they are seen.",
                );
            }
            Action::LefaConnect => self.lefa.request(crate::app::lefa::LefaAction::Connect),
            Action::LefaDisconnect => self.lefa.request(crate::app::lefa::LefaAction::Disconnect),
            Action::LefaRetry => self.lefa.request(crate::app::lefa::LefaAction::Retry),
            Action::CheckLibrary => self.library_check(),
            Action::DownloadLibrary => self.library_download(),
            Action::CancelLibrary => self.library_cancel(),
            Action::UseLibrary => self.library_use(),
            Action::DiscardLibrary => self.library_discard(),
            Action::PreviousLibrary => self.library_previous(),
            Action::LefaAbout => self.lefa_open_web("/about"),
            Action::LefaProfile => {
                let handle = self.lefa.me().map(|m| m.user.handle.clone()).unwrap_or_default();
                self.lefa_open_web(&format!("/u/{handle}"));
            }
            Action::AiSaveKey | Action::AiForgetKey | Action::AiLookAgain | Action::AiCheck | Action::AiClearLog => {
                self.ai_preferences_action(action)
            }
            Action::CopyDiagnostics => {
                let Some(card) = &view.diagnostics else { return };
                let mut text = card.to_text();
                if let Some(path) = &self.document {
                    let shown = if self.settings.advanced.include_paths { path.display().to_string() } else { redacted(path) };
                    text.push_str(&format!("File: {shown}\n"));
                }
                ctx.copy_text(text);
                self.status = t("Diagnostics copied.").into();
            }
        }
    }

    fn preferences_view(&self) -> View {
        let mem = self.renderer.memory();
        let thumbs = self.thumbnails.cached() as u64 * THUMBNAIL_BYTES;
        let cache = tf(
            "{size} · {meshes} part meshes and {thumbnails} thumbnails · rebuilt when needed",
            &[
                ("size", &bytes(mem.geometry + thumbs)),
                ("meshes", &thousands(mem.parts as u64)),
                ("thumbnails", &thousands(self.thumbnails.cached() as u64)),
            ],
        );
        let catalog = &self.catalog;
        let mut library = plural(catalog.len(), "{n} part", "{n} parts");
        if catalog.unofficial_count() > 0 {
            library.push_str(" · ");
            library.push_str(&tf("{n} not yet certified", &[("n", &thousands(catalog.unofficial_count() as u64))]));
        }
        if self.loading.is_some() {
            library = t("still being read").into();
        }
        let mut tables = tf(
            "{parts} with colour data · {colours} colours unmatched",
            &[("parts", &thousands(catalog.availability_len() as u64)), ("colours", &catalog.unmapped_colors())],
        );
        if catalog.cross_referenced() > 0 {
            tables.push_str(" · ");
            tables.push_str(&tf("{n} cross-referenced", &[("n", &catalog.cross_referenced())]));
        }
        View {
            shortcuts: crate::ui::shortcuts::rows(),
            diagnostics: (self.settings_window.section == Section::Advanced).then(|| self.preferences_diagnostics()),
            ldraw: self
                .settings
                .files
                .ldraw_override()
                .or_else(litor_parts::default_ldraw_path)
                .map(|p| tilde(&p)),
            library,
            release: if self.settings_window.section == Section::Files { self.library_view() } else { Default::default() },
            tables,
            cache,
            account: self.preferences_account(),
            ai: self.ai_view(),
        }
    }

    /// What Account & LEFA shows of the account.
    fn preferences_account(&self) -> settings::AccountView {
        use crate::app::lefa;
        let server = self.lefa.server_url();
        let now = lefa::now();
        let env = std::env::var("LEFA_URL").ok().filter(|v| !v.trim().is_empty());
        settings::AccountView {
            shown: crate::ui::lefa::AccountShown::of(self.lefa.account()),
            handle: self.lefa.me().map(|m| m.user.handle.clone()).unwrap_or_default(),
            projects: self.lefa.projects().map(<[_]>::len),
            keychain: self.lefa.token_place().to_owned(),
            last_synced: self.lefa.index.last_synced(server).map(|at| crate::ui::home::ago(now, at)),
            server_warning: lefa::server_warning(env.as_deref().unwrap_or(&self.settings.lefa.server)),
            server_from_env: env.map(|_| server.to_owned()),
            note: self.lefa.note.clone(),
        }
    }

    /// The card on the Advanced page: the numbers a bug report starts from.
    fn preferences_diagnostics(&self) -> Diagnostics {
        let cell = |label, value: String| Cell { label, value, warn: false };
        let stats = self.renderer.stats();
        let model = self.workspace.model();
        let catalog = &self.catalog;

        let library = if self.loading.is_some() {
            "Reading the LDraw library…".to_owned()
        } else if catalog.has_ldraw() {
            format!("LDraw · {} of {} parts loaded", thousands(catalog.resolved_count() as u64), thousands(catalog.len() as u64))
        } else {
            format!("Built-in stand-ins · {} parts", catalog.len())
        };

        let mut seen = std::collections::HashSet::new();
        let duplicates = model.iter().filter(|i| !seen.insert(i.id)).count();

        // Parts with nothing to snap to. Only the library has connector
        // data: the stand-ins never do, so counting them would be noise.
        let connectors = if catalog.has_ldraw() && self.loading.is_none() {
            let mut bare: std::collections::HashMap<litor_model::PartId, bool> = std::collections::HashMap::new();
            let missing = model
                .iter()
                .filter(|i| *bare.entry(i.part).or_insert_with(|| catalog.connectors(i.part).is_empty()))
                .count();
            Cell {
                label: "Connectors",
                value: if missing == 0 {
                    "Every part has connector data".into()
                } else {
                    format!("{} parts without connector data", thousands(missing as u64))
                },
                warn: missing > 0,
            }
        } else {
            cell("Connectors", "Not counted until the library is read".into())
        };

        let unsaved = self.document_revision().saturating_sub(self.saved_revision);
        let revision = if unsaved == 0 {
            format!("rev {} · saved", self.workspace.revision())
        } else {
            format!("rev {} · {} unsaved changes", self.workspace.revision(), thousands(unsaved))
        };

        let files = &self.settings.files;
        let autosave = if !files.autosave {
            "Off".to_owned()
        } else {
            let elapsed = self.last_autosave.elapsed();
            let last = if self.autosaved_revision == self.saved_revision {
                "nothing autosaved".to_owned()
            } else {
                let at = std::time::SystemTime::now()
                    .checked_sub(elapsed)
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                format!("last {}", super::import_flow::clock_hm(at))
            };
            let next = if self.is_dirty() {
                let left = files.interval().saturating_sub(elapsed).as_secs().div_ceil(60).max(1);
                format!("next in {left} min")
            } else {
                "nothing to keep".to_owned()
            };
            format!("{last} · {next}")
        };

        Diagnostics {
            title: self
                .document
                .as_ref()
                .and_then(|p| p.file_stem())
                .map_or_else(|| "Untitled".to_owned(), |n| n.to_string_lossy().into_owned()),
            cells: vec![
                cell("Renderer", format!("{} draw calls · {} triangles", stats.draw_calls, thousands(stats.triangles as u64))),
                cell("Instances", format!("{} on the GPU · LOD {}", thousands(stats.instances as u64), self.renderer.lod())),
                cell("Library", library),
                cell("Part IDs", format!("{} instances · {} duplicates", thousands(model.len() as u64), duplicates)),
                connectors,
                cell("Rig", format!("{} bodies · {} joints", self.rig.segments.len(), self.rig.joints.len())),
                cell("Revision", revision),
                cell("Autosave", autosave),
            ],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_path_without_its_folders_keeps_only_the_name() {
        assert_eq!(redacted(Path::new("/Users/someone/Models/voltron.litor")), "~/…/voltron.litor");
    }
}
