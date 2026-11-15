//! The Palette tab: the project's own parts and colours, favourites, recent
//! parts and named palettes — the app side of `crate::palettes`.

use crate::ui::kit::{self, Tip};
use egui::RichText;
use litor_model::{PartId, PartInstanceId};

use super::{LitorApp, Tool, swatch};
use crate::palettes::{self, CustomPalette};
use crate::theme;

/// Something the palette asked for, collected while it is drawn.
enum Pick {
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

/// The palette name box, by id, so Rename… can put the cursor in it.
const RENAME_FIELD: &str = "litor.palette.rename";

/// Which list a row is drawn in, for what its menu offers.
#[derive(Clone, Copy, PartialEq)]
enum Row {
    Model,
    /// The favourite at this index.
    Favourite(usize),
    Recent,
    /// In the custom palette at this index.
    Custom(usize),
}

/// What the palette management row asked for.
#[derive(Default)]
struct Manage {
    from_selection: bool,
    from_file: bool,
    add_selection: bool,
    delete: bool,
    duplicate: bool,
    export: bool,
    rename: Option<String>,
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

    /// Favorites (what was pinned, and the named palettes) or Recent (what
    /// was picked up lately, and what this model already uses).
    pub(super) fn palette_panel(&mut self, ui: &mut egui::Ui, view: crate::ui::build::LeftTab) {
        let recent = view == crate::ui::build::LeftTab::Recent;
        let chrome = self.chrome;
        let mut pick: Option<Pick> = None;
        let mut manage = Manage::default();
        let designation = |p: PartId| self.catalog.designation(p).to_owned();
        let (parts, colors) = palettes::of_model(self.workspace.model(), &designation);
        let filter = self.build_draft.palette_filter.clone();
        let filtering = !filter.trim().is_empty();

        chrome.live(ui, |ui| {
            ui.horizontal(|ui| {
                ui.add(
                    kit::TextEdit::singleline(&mut self.build_draft.palette_filter)
                        .hint_text("Filter by number or name")
                        .desired_width(ui.available_width() - 28.0),
                );
                if filtering && kit::small_button(ui, "x").tip("Clear the filter").clicked() {
                    self.build_draft.palette_filter.clear();
                }
            });
        });

        egui::ScrollArea::vertical().id_salt(("litor.palette", recent)).show(ui, |ui| {
            if recent {
                crate::ui::section(ui, "recently used");
                chrome.live(ui, |ui| {
                    for d in self.settings.palettes.recent.clone() {
                        if self.shows(&filter, &d) {
                            self.part_row(ui, &d, None, Row::Recent, &mut pick);
                        }
                    }
                });
                if self.settings.palettes.recent.is_empty() {
                    crate::ui::empty_note(ui, "Parts you pick up appear here.");
                }

                crate::ui::section(ui, "this model");
                chrome.live(ui, |ui| {
                    if !filtering {
                        self.color_row(ui, colors.iter().map(|(c, _)| *c), Row::Model, &mut pick);
                    }
                    for (d, n) in parts.iter().filter(|(d, _)| self.shows(&filter, d)).take(30) {
                        self.part_row(ui, d, Some(*n), Row::Model, &mut pick);
                    }
                });
                if parts.is_empty() {
                    crate::ui::empty_note(ui, "The parts and colours this model uses gather here.");
                }
            } else {
                crate::ui::section(ui, "favourites");
                chrome.live(ui, |ui| {
                    let favourite_colors = self.settings.palettes.favourite_colors.clone();
                    if !filtering {
                        self.color_row(ui, favourite_colors.into_iter(), Row::Favourite(0), &mut pick);
                    }
                    for (i, d) in self.settings.palettes.favourites.clone().iter().enumerate() {
                        if self.shows(&filter, d) {
                            self.part_row(ui, d, None, Row::Favourite(i), &mut pick);
                        }
                    }
                    ui.horizontal(|ui| {
                        if kit::small_button(ui, "Pin part").tip("The part being placed, or the one selected").clicked() {
                            let part = self
                                .selection
                                .primary()
                                .and_then(|id| self.workspace.model().get(id))
                                .map_or(self.active_part, |i| i.part);
                            pick = Some(Pick::Pin(self.catalog.designation(part).to_owned()));
                        }
                        if kit::small_button(ui, "Pin colour").tip("The colour picked in Parts").clicked() {
                            pick = Some(Pick::PinColor(self.active_color));
                        }
                    });
                });

                crate::ui::section(ui, "palettes");
                chrome.live(ui, |ui| self.custom_palettes(ui, &filter, &mut pick, &mut manage));
            }
        });

        self.apply_pick(pick);
        self.apply_manage(manage);
    }

    /// Whether a part passes the filter.
    fn shows(&self, filter: &str, designation: &str) -> bool {
        if filter.trim().is_empty() {
            return true;
        }
        let description = self.catalog.find(designation).map(|id| self.catalog.description(id).to_owned()).unwrap_or_default();
        palettes::matches(filter, designation, &description)
    }

    /// The named palettes: choose one, manage it, and its contents.
    fn custom_palettes(&mut self, ui: &mut egui::Ui, filter: &str, pick: &mut Option<Pick>, manage: &mut Manage) {
        let names: Vec<String> = self.settings.palettes.custom.iter().map(|p| p.name.clone()).collect();
        let current = self.build_draft.palette.min(names.len().saturating_sub(1));
        match self.build_draft.palette_rename.as_mut() {
            Some(name) => {
                // The name on a line of its own and the buttons under it: on
                // one line the last button ran past the dock's edge.
                let r = ui.add(
                    kit::TextEdit::singleline(name).id(egui::Id::unique(RENAME_FIELD)).desired_width(ui.available_width()),
                );
                if std::mem::take(&mut self.build_draft.palette_rename_focus) {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                ui.horizontal(|ui| {
                    if kit::small_button(ui, "Rename").clicked() || enter {
                        manage.rename = Some(name.clone());
                    }
                    if kit::small_button(ui, "Cancel").clicked() {
                        manage.rename = Some(String::new());
                    }
                });
            }
            None => {
                kit::ComboBox::from_id_salt("litor.palette.custom")
                    .width(ui.available_width() - 8.0)
                    .selected_text(names.get(current).cloned().unwrap_or_else(|| "None yet".into()))
                    .show_ui(ui, |ui| {
                        for (i, name) in names.iter().enumerate() {
                            kit::selectable_value(ui, &mut self.build_draft.palette, i, name);
                        }
                    });
            }
        }
        ui.horizontal_wrapped(|ui| {
            if kit::small_button(ui, "From selection").tip("A new palette of the selected parts and their colours").clicked() {
                manage.from_selection = true;
            }
            if kit::small_button(ui, "From a file…")
                .tip("Every part and colour in a model file — an official set, say — or a palette file")
                .clicked()
            {
                manage.from_file = true;
            }
            if names.is_empty() {
                return;
            }
            kit::menu_button(ui, "More", |ui| {
                if ui
                    .add_enabled(!self.selection.is_empty(), kit::Button::new("Add the selection"))
                    .tip("The selected parts and their colours, into this palette")
                    .disabled_tip("Select one or more parts first")
                    .clicked()
                {
                    manage.add_selection = true;
                    ui.close();
                }
                if kit::button(ui, "Rename…").clicked() {
                    self.build_draft.palette_rename = names.get(current).cloned();
                    // Typing goes to the name, not to the model's shortcuts —
                    // focused when the box is drawn, next frame: focusing an
                    // id nothing has drawn yet is a focus on nothing.
                    self.build_draft.palette_rename_focus = true;
                    ui.close();
                }
                if kit::button(ui, "Duplicate").clicked() {
                    manage.duplicate = true;
                    ui.close();
                }
                if kit::button(ui, "Export…").tip("As a palette file to share").clicked() {
                    manage.export = true;
                    ui.close();
                }
                kit::separator(ui);
                if kit::button(ui, "Delete").clicked() {
                    manage.delete = true;
                    ui.close();
                }
            });
        });
        if let Some(palette) = self.settings.palettes.custom.get(current).cloned() {
            if filter.trim().is_empty() {
                self.color_row(ui, palette.colors.iter().copied(), Row::Custom(current), pick);
            }
            let shown: Vec<&String> = palette.parts.iter().filter(|d| self.shows(filter, d)).collect();
            for d in shown.iter().take(60) {
                self.part_row(ui, d, None, Row::Custom(current), pick);
            }
            if shown.len() > 60 {
                crate::ui::hint(ui, &format!("and {} more", shown.len() - 60));
            }
            if palette.parts.is_empty() && palette.colors.is_empty() {
                crate::ui::empty_note(ui, "Right-click a part or a colour anywhere here to add it.");
            }
        }
    }

    fn apply_pick(&mut self, pick: Option<Pick>) {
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
    fn select_matching(&mut self, keep: impl Fn(&litor_model::PartInstance) -> bool) {
        let ids: Vec<PartInstanceId> =
            self.workspace.model().iter().filter(|i| !i.hidden && keep(i)).map(|i| i.id).collect();
        self.selection.clear();
        self.selection.extend(ids.iter().copied());
        self.status = format!("Selected {} part(s).", ids.len());
    }

    fn apply_manage(&mut self, manage: Manage) {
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

    /// One part in a palette list: click to pick it up, right-click for
    /// the rest.
    fn part_row(&self, ui: &mut egui::Ui, designation: &str, count: Option<usize>, row: Row, pick: &mut Option<Pick>) {
        let Some(id) = self.catalog.find(designation) else { return };
        let label = match count {
            Some(n) => format!("{designation}  {}  ×{n}", self.catalog.description(id)),
            None => format!("{designation}  {}", self.catalog.description(id)),
        };
        let pinned = self.settings.palettes.is_favourite(designation);
        ui.horizontal(|ui| {
            let r = ui.add(
                kit::Button::selectable(self.active_part == id && self.tool == Tool::Place, RichText::new(label).size(theme::text::BODY))
                    .truncate(),
            );
            if r.clicked() {
                *pick = Some(Pick::Part(id));
            }
            r.context_menu(|ui| {
                if kit::button(ui, if pinned { "Unpin" } else { "Pin to favourites" }).clicked() {
                    *pick = Some(Pick::Pin(designation.to_owned()));
                    ui.close();
                }
                if let Row::Favourite(i) = row {
                    let n = self.settings.palettes.favourites.len();
                    if ui.add_enabled(i > 0, kit::Button::new("Move up")).disabled_tip("Already first").clicked() {
                        *pick = Some(Pick::MoveFavourite(false, i, i - 1));
                        ui.close();
                    }
                    if ui.add_enabled(i + 1 < n, kit::Button::new("Move down")).disabled_tip("Already last").clicked() {
                        *pick = Some(Pick::MoveFavourite(false, i, i + 1));
                        ui.close();
                    }
                }
                self.palette_menu(ui, row, pick, |p| p.parts.iter().any(|d| d == designation), |at| {
                    Pick::TogglePart(at, designation.to_owned())
                });
                kit::separator(ui);
                if kit::button(ui, "Select these in the model").clicked() {
                    *pick = Some(Pick::SelectPart(id));
                    ui.close();
                }
            });
        });
    }

    /// "Add to" each named palette, or "Remove from" the one this row is in.
    fn palette_menu(
        &self,
        ui: &mut egui::Ui,
        row: Row,
        pick: &mut Option<Pick>,
        has: impl Fn(&CustomPalette) -> bool,
        toggle: impl Fn(usize) -> Pick,
    ) {
        if let Row::Custom(at) = row {
            if kit::button(ui, "Remove from this palette").clicked() {
                *pick = Some(toggle(at));
                ui.close();
            }
            return;
        }
        if self.settings.palettes.custom.is_empty() {
            return;
        }
        kit::menu_button(ui, "Add to palette", |ui| {
            for (at, palette) in self.settings.palettes.custom.iter().enumerate() {
                let label = if has(palette) { format!("{} (remove)", palette.name) } else { palette.name.clone() };
                if kit::button(ui, label).clicked() {
                    *pick = Some(toggle(at));
                    ui.close();
                }
            }
        });
    }

    /// A row of colour swatches: click to choose, right-click for the rest.
    fn color_row(&self, ui: &mut egui::Ui, colors: impl Iterator<Item = u16>, row: Row, pick: &mut Option<Pick>) {
        let favourites = matches!(row, Row::Favourite(_));
        let n = self.settings.palettes.favourite_colors.len();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
            for (i, code) in colors.enumerate() {
                let c = self.catalog.color(code);
                let r = swatch(ui, c.rgb, c.alpha, code == self.active_color, 18.0)
                    .tip(format!("{} · {code}", self.catalog.color_name(code)));
                if r.clicked() {
                    *pick = Some(Pick::Color(code));
                }
                r.context_menu(|ui| {
                    let pinned = self.settings.palettes.favourite_colors.contains(&code);
                    if kit::button(ui, if pinned { "Unpin" } else { "Pin to favourites" }).clicked() {
                        *pick = Some(Pick::PinColor(code));
                        ui.close();
                    }
                    if favourites {
                        if ui.add_enabled(i > 0, kit::Button::new("Move left")).disabled_tip("Already first").clicked() {
                            *pick = Some(Pick::MoveFavourite(true, i, i - 1));
                            ui.close();
                        }
                        if ui.add_enabled(i + 1 < n, kit::Button::new("Move right")).disabled_tip("Already last").clicked() {
                            *pick = Some(Pick::MoveFavourite(true, i, i + 1));
                            ui.close();
                        }
                    }
                    self.palette_menu(ui, row, pick, |p| p.colors.contains(&code), |at| Pick::ToggleColor(at, code));
                    kit::separator(ui);
                    if kit::button(ui, "Select parts in this colour").clicked() {
                        *pick = Some(Pick::SelectColor(code));
                        ui.close();
                    }
                });
            }
        });
    }
}

fn designation_of(catalog: &litor_parts::Catalog) -> impl Fn(PartId) -> String + '_ {
    |p| catalog.designation(p).to_owned()
}
