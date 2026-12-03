//! Changing the part library while the app runs.
//!
//! The library is read on a thread at launch (see `with_render_state`), and
//! a change in Preferences reads the new one the same way. Two things make
//! the swap more than an assignment:
//!
//! * **A part id is an index into one catalog.** The open model names its
//!   parts by id, so it is moved across by designation — the same key a
//!   saved project uses — and only when every part it uses is in the new
//!   library. A library that would turn parts into markers under an open
//!   model is not swapped in; it is read from the next launch instead, when
//!   a model opened against it says what it lacks.
//! * **A folder that is not a library is not swapped in at all.** Reading it
//!   gives the procedural catalog, and replacing a real library with twenty
//!   stand-in shapes because a path was mistyped would be worse than saying
//!   so. The old library stays, and so does the old setting.
//!
//! While the new one is read the old one stays in use; placing is refused
//! with the same "still reading" the launch shows, since the part placed
//! might not survive the swap as itself.
//!
//! An update from LDraw.org comes in the same way (`library_flow.rs`): the
//! same rules, with a library that has already been read.

use std::collections::BTreeMap;

use litor_model::PartId;
use litor_parts::Catalog;

use super::LitorApp;
use crate::i18n::{plural, t, tf};

/// What to go back to if the new library is not one.
pub(super) struct Reload {
    pub(super) ldraw_path: String,
    pub(super) parts_path: String,
    /// What Use previous library offers once this one is in: the library
    /// it is going back from. Set only by going back.
    pub(super) after: Option<crate::library_update::Previous>,
}

/// What became of a library handed to [`LitorApp::install_reloaded`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Swap {
    /// It is the library now.
    Swapped,
    /// It is not one: the old library and the old setting stay.
    Refused,
    /// It lacks parts the open model uses: the setting names it, and it is
    /// read from the next launch, where those parts show as missing.
    NextLaunch,
}

impl LitorApp {
    /// Read the library the settings now name, on a thread; it is swapped in
    /// by `take_catalog` when it arrives. `previous` is the setting before
    /// the change: the library path and the extra parts folder.
    pub(super) fn reload_library(&mut self, previous: (String, String)) {
        self.reload_library_then(previous, None);
    }

    /// The same, with what Use previous library offers once it is in.
    pub(super) fn reload_library_then(&mut self, previous: (String, String), after: Option<crate::library_update::Previous>) {
        let ldraw = self.settings.files.ldraw_override();
        let extra = self.settings.files.extra_parts();
        let (send, loading) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let _ = send.send(crate::settings::Files::open_catalog(ldraw, &extra));
        });
        self.loading = Some(loading);
        self.library_reload = Some(Reload { ldraw_path: previous.0, parts_path: previous.1, after });
        self.status = t("Reading the part library…").into();
    }

    /// The library a change in Preferences asked for has been read. Swap it
    /// in if it can be, and say what happened either way.
    pub(super) fn install_reloaded(&mut self, catalog: Catalog, reload: Reload) -> Swap {
        if !catalog.has_ldraw() && self.catalog.has_ldraw() {
            self.settings.files.ldraw_path = reload.ldraw_path;
            self.settings.files.parts_path = reload.parts_path;
            self.status = t("That folder could not be read as an LDraw library, so Litor keeps the one it had.").into();
            return Swap::Refused;
        }

        // The parts the open model brought with it come along: the new
        // library has its own files, not the model's.
        let carried = self.catalog.carried_files();
        let catalog = match catalog.with_parts(&carried) {
            Some((larger, _)) if !carried.is_empty() => larger,
            _ => catalog,
        };
        // And the images their textures, and the model's, are drawn with.
        let images = self.catalog.carried_images();
        let catalog = match catalog.with_images(&images) {
            Some(larger) if !images.is_empty() => larger,
            _ => catalog,
        };

        // The open model, by designation.
        let model = self.workspace.model();
        let mut moved = model.clone();
        let mut lacking: BTreeMap<String, usize> = BTreeMap::new();
        for inst in model.iter() {
            let designation = self.catalog.designation(inst.part);
            match catalog.find_redirecting(designation) {
                Some(id) => {
                    if let Some(part) = moved.get_mut(inst.id) {
                        part.part = id;
                    }
                }
                None => *lacking.entry(designation.to_owned()).or_default() += 1,
            }
        }
        if let Some(first) = lacking.keys().next() {
            let n: usize = lacking.values().sum();
            self.status = tf(
                "The new library lacks {parts} this model uses, {first} among them. Litor reads it from the next launch.",
                &[("parts", &plural(n, "{n} part", "{n} parts")), ("first", first)],
            );
            return Swap::NextLaunch;
        }

        let had_parts = !model.is_empty();
        let clean = !self.is_dirty();
        self.catalog = std::sync::Arc::new(catalog);
        // Everything keyed by part id belongs to the old catalog.
        self.renderer.forget_geometry();
        self.thumbnails.forget_all();
        self.future.clear();
        self.active_part = self.catalog.find("3001").unwrap_or(PartId(0));
        self.follow_usual_colour();
        self.results_key = None;
        self.refresh_results();
        if had_parts {
            self.workspace.load_model(&self.catalog, moved);
            // The parts the model's textures are drawn as are this
            // catalog's now.
            self.refresh_model_textures();
            // The undo history holds the model under the old ids.
            self.undo_log.clear(&self.workspace);
            self.last_written = Some(self.workspace.model().clone());
            self.rebuild_rig_quietly();
            // The same parts under new numbers: nothing to save.
            if clean {
                self.saved_revision = self.document_revision();
                self.autosaved_revision = self.saved_revision;
            }
        }
        let n = crate::app::thousands(self.catalog.len() as u64);
        self.status = if had_parts {
            tf("Library changed · {n} parts · the open model kept every part, and its undo history starts here.", &[("n", &n)])
        } else {
            tf("Library changed · {n} parts.", &[("n", &n)])
        };
        Swap::Swapped
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The app over a device with no surface, with the real part library
    /// read in and the sample open — or `None` where there is no GPU, no
    /// library or no sample.
    pub(in crate::app) fn app() -> Option<LitorApp> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let state = egui_wgpu::RenderState {
            available_adapters: vec![adapter.clone()],
            adapter,
            instance,
            device,
            queue,
            target_format: format,
            renderer: std::sync::Arc::new(egui::mutex::RwLock::new(renderer)),
        };
        let mut app = LitorApp::with_render_state(&state);
        let started = std::time::Instant::now();
        while !app.take_catalog() {
            if started.elapsed().as_secs() > 120 {
                return None;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        if !app.catalog.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        app.load_demo();
        (!app.workspace.model().is_empty()).then_some(app)
    }

    /// A library-shaped folder holding these part files.
    fn folder(tag: &str, files: &[(&str, &str)]) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-swap-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("p")).unwrap();
        std::fs::create_dir_all(dir.join("parts")).unwrap();
        for (name, body) in files {
            std::fs::write(dir.join(name), body).unwrap();
        }
        dir
    }

    fn designations(app: &LitorApp) -> Vec<(u64, String)> {
        let mut out: Vec<(u64, String)> =
            app.workspace.model().iter().map(|i| (i.id.0, app.catalog.designation(i.part).to_owned())).collect();
        out.sort();
        out
    }

    fn reload() -> Reload {
        Reload { ldraw_path: "/before".into(), parts_path: String::new(), after: None }
    }

    #[test]
    fn a_new_library_comes_in_under_the_open_model_with_every_part_still_itself() {
        let Some(mut app) = app() else { return };
        let before = designations(&app);
        // A part numbered to sort first moves every id in the library up by
        // one, so a model kept by id would come back as its neighbours.
        let extra = folder("shift", &[("parts/0000aaa.dat", "0 Brick 1 x 1 First\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 3005.dat\n")]);
        let root = litor_parts::default_ldraw_path().unwrap();
        let catalog = Catalog::with_ldraw_and(root, std::slice::from_ref(&extra));
        let first = catalog.find("0000aaa").expect("the extra part is read");
        assert_ne!(Some(first), app.catalog.find("0000aaa"));
        app.mark_saved();
        assert_eq!(app.install_reloaded(catalog, reload()), Swap::Swapped);
        assert!(app.catalog.find("0000aaa").is_some(), "{}", app.status);
        assert_eq!(designations(&app), before, "every part is the part it was");
        assert!(!app.is_dirty(), "the same parts under new numbers is nothing to save");
        assert!(app.status.starts_with("Library changed"), "{}", app.status);
        let _ = std::fs::remove_dir_all(&extra);
    }

    #[test]
    fn a_folder_that_is_no_library_leaves_the_old_one_and_the_old_setting() {
        let Some(mut app) = app() else { return };
        let parts = app.catalog.len();
        app.settings.files.ldraw_path = "/somewhere/wrong".into();
        assert_eq!(app.install_reloaded(Catalog::new(), reload()), Swap::Refused);
        assert_eq!(app.catalog.len(), parts);
        assert!(app.catalog.has_ldraw());
        assert_eq!(app.settings.files.ldraw_path, "/before", "the setting goes back too");
        assert!(app.status.contains("keeps the one it had"), "{}", app.status);
    }

    #[test]
    fn a_library_that_lacks_the_models_parts_is_not_swapped_in_under_it() {
        let Some(mut app) = app() else { return };
        let before = designations(&app);
        let tiny = folder("tiny", &[("parts/3005.dat", "0 Brick 1 x 1\n4 16 -10 0 -10 10 0 -10 10 0 10 -10 0 10\n")]);
        let catalog = Catalog::with_ldraw_and(&tiny, &[]);
        assert!(catalog.has_ldraw());
        assert_eq!(app.install_reloaded(catalog, reload()), Swap::NextLaunch);
        assert_eq!(designations(&app), before);
        assert!(app.catalog.len() > 1_000, "the old library stays");
        assert!(app.status.contains("next launch"), "{}", app.status);
        let _ = std::fs::remove_dir_all(&tiny);
    }
}
