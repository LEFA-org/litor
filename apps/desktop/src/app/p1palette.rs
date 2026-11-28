//! Favourites, recent parts and named palettes — the app side of
//! `crate::palettes`. Drawn as sources in the Parts tab (`left_dock.rs`).

use litor_model::{PartId, PartInstanceId};

use super::{LitorApp, Tool};
use crate::palettes::{self, CustomPalette};

/// Something the parts browser asked for, collected while it is drawn.
pub(super) enum Pick {
    Part(PartId),
    Color(u16),
    Pin(String),
    PinColor(u16),
    /// Move a favourite part or colour: list, from, to.
    MoveFavourite(bool, usize, usize),
    /// Put a part or a colour in a custom palette, or take it out.
    TogglePart(usize, String),
    ToggleColor(usize, u16),
    /// Select every visible part of this kind, or in this colour.
    SelectPart(PartId),
    SelectColor(u16),
}

/// What the palette management row asked for.
#[derive(Default)]
pub(super) struct Manage {
    pub(super) from_selection: bool,
    pub(super) from_file: bool,
    pub(super) add_selection: bool,
    pub(super) delete: bool,
    pub(super) duplicate: bool,
    pub(super) export: bool,
    pub(super) rename: Option<String>,
}

impl LitorApp {
    /// Pick a part up to place, and remember it among the recent ones.
    pub(super) fn arm_part(&mut self, id: PartId) {
        self.active_part = id;
        self.tool = Tool::Place;
        self.settings.palettes.used(self.catalog.designation(id));
        // Resolving here rather than at click time keeps the first
        // placement from stuttering while the part loads.
        let def = self.catalog.part(id);
        self.status = format!(
            "{} · {} × {} studs · {:.2} g ({})",
            def.name,
            def.size.w,
            def.size.d,
            def.weight_g,
            def.weight_grade.label()
        );
        self.warn_unmade(id, self.active_color);
    }

    /// Choose a colour: the one new parts take, and a repaint of whatever is
    /// selected.
    pub(super) fn choose_color(&mut self, code: u16) {
        self.active_color = code;
        if !self.selection.is_empty() {
            let ids: Vec<PartInstanceId> = self.selection.iter().collect();
            let n = self.workspace.paint_many(&self.catalog, &ids, code);
            self.status = format!("Repainted {n} part(s).");
            // PRD §9: say so when a part was never made in that colour.
            let model = self.workspace.model();
            let unmade = ids
                .iter()
                .filter_map(|id| model.get(*id))
                .filter(|i| palettes::made_in(&self.catalog, i.part, code) == Some(false))
                .count();
            if unmade > 0 {
                self.status = format!(
                    "Repainted {n} part(s) — {unmade} of them were never made in {}.",
                    self.catalog.color_name(code)
                );
            }
        } else {
            self.warn_unmade(self.active_part, code);
        }
    }

    fn warn_unmade(&mut self, part: PartId, color: u16) {
        if palettes::made_in(&self.catalog, part, color) == Some(false) {
            self.status = format!(
                "{} was never made in {} — fine to build, not to buy.",
                self.catalog.designation(part),
                self.catalog.color_name(color)
            );
        }
    }

    pub(super) fn apply_pick(&mut self, pick: Option<Pick>) {
        match pick {
            Some(Pick::Part(id)) => self.arm_part(id),
            Some(Pick::Color(code)) => self.choose_color(code),
            Some(Pick::Pin(d)) => {
                let on = self.settings.palettes.toggle_favourite(&d);
                self.status = format!("{d} {}.", if on { "pinned" } else { "unpinned" });
            }
            Some(Pick::PinColor(code)) => {
                let on = self.settings.palettes.toggle_favourite_color(code);
                self.status = format!("{} {}.", self.catalog.color_name(code), if on { "pinned" } else { "unpinned" });
            }
            Some(Pick::MoveFavourite(colors, from, to)) => {
                let p = &mut self.settings.palettes;
                if colors {
                    palettes::reorder(&mut p.favourite_colors, from, to);
                } else {
                    palettes::reorder(&mut p.favourites, from, to);
                }
            }
            Some(Pick::TogglePart(at, d)) => {
                if let Some(palette) = self.settings.palettes.custom.get_mut(at) {
                    let on = palette.toggle_part(&d);
                    self.status = format!("{d} {} '{}'.", if on { "added to" } else { "taken out of" }, palette.name);
                }
            }
            Some(Pick::ToggleColor(at, code)) => {
                let name = self.catalog.color_name(code).to_owned();
                if let Some(palette) = self.settings.palettes.custom.get_mut(at) {
                    let on = palette.toggle_color(code);
                    self.status = format!("{name} {} '{}'.", if on { "added to" } else { "taken out of" }, palette.name);
                }
            }
            Some(Pick::SelectPart(id)) => self.select_matching(|i| i.part == id),
            Some(Pick::SelectColor(code)) => self.select_matching(|i| i.color == code),
            None => {}
        }
    }

    /// Select every visible part that matches.
    pub(super) fn select_matching(&mut self, keep: impl Fn(&litor_model::PartInstance) -> bool) {
        let ids: Vec<PartInstanceId> =
            self.workspace.model().iter().filter(|i| !i.hidden && keep(i)).map(|i| i.id).collect();
        self.selection.clear();
        self.selection.extend(ids.iter().copied());
        self.status = format!("Selected {} part(s).", ids.len());
    }

    pub(super) fn apply_manage(&mut self, manage: Manage) {
        let at = self.build_draft.palette;
        if manage.from_selection || manage.add_selection {
            let model = self.workspace.model();
            let mut picked = litor_model::Model::new();
            for id in self.selection.iter() {
                if let Some(inst) = model.get(id) {
                    picked.insert(inst.clone());
                }
            }
            let palette = palettes::from_model("Selection", &picked, &designation_of(&self.catalog));
            if manage.add_selection {
                if let Some(target) = self.settings.palettes.custom.get_mut(at) {
                    let n = target.merge(palette.parts, palette.colors);
                    self.status = format!("{n} new part(s) and colour(s) in '{}'.", target.name);
                }
            } else if !palette.parts.is_empty() {
                self.build_draft.palette = self.settings.palettes.add_custom(palette);
            }
        }
        if manage.from_file {
            self.palette_from_file();
        }
        if let Some(name) = manage.rename {
            if !name.trim().is_empty()
                && let Some(name) = self.settings.palettes.rename_custom(at, &name)
            {
                self.status = format!("Palette renamed to '{name}'.");
            }
            self.build_draft.palette_rename = None;
        }
        if manage.duplicate
            && let Some(copy) = self.settings.palettes.duplicate_custom(at)
        {
            self.build_draft.palette = copy;
        }
        if manage.export
            && let Some(palette) = self.settings.palettes.custom.get(at).cloned()
            && let Some(path) = rfd::FileDialog::new()
                .add_filter("Litor palette", &["litorpalette"])
                .set_file_name(format!("{}.litorpalette", palette.name))
                .save_file()
        {
            self.status = match std::fs::write(&path, palette.to_file()) {
                Ok(()) => format!("Palette '{}' written to {}", palette.name, path.display()),
                Err(e) => format!("Palette not written — {e}"),
            };
        }
        if manage.delete && at < self.settings.palettes.custom.len() {
            let gone = self.settings.palettes.custom.remove(at);
            self.build_draft.palette = at.saturating_sub(1);
            self.status = format!("Palette '{}' deleted.", gone.name);
        }
    }

    /// Read a model file — `.ldr`, `.mpd`, `.io` — into a palette of
    /// everything in it, without opening it.
    fn palette_from_file(&mut self) {
        let Some(path) = rfd::FileDialog::new()
            .add_filter("Model or palette", &["ldr", "mpd", "io", "litor", "litorpalette"])
            .pick_file()
        else {
            return;
        };
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        if path.extension().is_some_and(|e| e == "litorpalette") {
            match std::fs::read_to_string(&path).map_err(|e| e.to_string()).and_then(|t| CustomPalette::from_file(&t)) {
                Ok(palette) => {
                    let n = palette.parts.len();
                    self.build_draft.palette = self.settings.palettes.add_custom(palette);
                    self.status = format!("Palette imported — {n} parts.");
                }
                Err(e) => self.status = format!("{} is not a palette Litor can read — {e}", path.display()),
            }
            return;
        }
        let model = if path.extension().is_some_and(|e| e == "litor") {
            std::fs::read_to_string(&path).ok().and_then(|json| {
                litor_build::project::from_json(&json, |d| self.catalog.find(d), |p| self.catalog.size(p).extent())
                    .ok()
                    .map(|(m, _)| m)
            })
        } else {
            litor_io::read(&path).ok().map(|imported| {
                let mut ws = litor_build::Workspace::new();
                litor_build::import::into_workspace(&mut ws, &self.catalog, &imported);
                ws.model().clone()
            })
        };
        match model {
            Some(model) if !model.is_empty() => {
                let palette: CustomPalette = palettes::from_model(&name, &model, &designation_of(&self.catalog));
                let n = palette.parts.len();
                self.build_draft.palette = self.settings.palettes.add_custom(palette);
                self.status = format!("Palette '{name}' — {n} parts.");
            }
            _ => self.status = format!("Nothing to make a palette from in {}.", path.display()),
        }
    }

}

fn designation_of(catalog: &litor_parts::Catalog) -> impl Fn(PartId) -> String + '_ {
    |p| catalog.designation(p).to_owned()
}
