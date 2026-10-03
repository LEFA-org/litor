//! The Palette tab: the project's own parts and colours, favourites, recent
//! parts and named palettes — the app side of `crate::palettes`.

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

    pub(super) fn palette_panel(&mut self, ui: &mut egui::Ui) {
        let chrome = self.chrome;
        let mut pick: Option<Pick> = None;
        let mut new_from_selection = false;
        let mut new_from_file = false;
        let mut delete_custom = false;
        let designation = |p: PartId| self.catalog.designation(p).to_owned();
        let (parts, colors) = palettes::of_model(self.workspace.model(), &designation);

        egui::ScrollArea::vertical().id_salt("litor.palette").show(ui, |ui| {
            crate::ui::section(ui, "this model");
            chrome.live(ui, |ui| {
                self.color_row(ui, colors.iter().map(|(c, _)| *c), &mut pick);
                for (d, n) in parts.iter().take(30) {
                    self.part_row(ui, d, Some(*n), &mut pick);
                }
            });
            if parts.is_empty() {
                crate::ui::empty_note(ui, "The parts and colours this model uses gather here.");
            }

            crate::ui::section(ui, "favourites");
            chrome.live(ui, |ui| {
                let favourite_colors = self.settings.palettes.favourite_colors.clone();
                self.color_row(ui, favourite_colors.into_iter(), &mut pick);
                for d in self.settings.palettes.favourites.clone() {
                    self.part_row(ui, &d, None, &mut pick);
                }
                ui.horizontal(|ui| {
                    if ui.small_button("Pin part").on_hover_text("The part being placed, or the one selected").clicked() {
                        let part = self
                            .selection
                            .primary()
                            .and_then(|id| self.workspace.model().get(id))
                            .map_or(self.active_part, |i| i.part);
                        pick = Some(Pick::Pin(self.catalog.designation(part).to_owned()));
                    }
                    if ui.small_button("Pin colour").on_hover_text("The colour picked in Parts").clicked() {
                        pick = Some(Pick::PinColor(self.active_color));
                    }
                });
            });

            crate::ui::section(ui, "recently used");
            chrome.live(ui, |ui| {
                for d in self.settings.palettes.recent.clone() {
                    self.part_row(ui, &d, None, &mut pick);
                }
            });
            if self.settings.palettes.recent.is_empty() {
                crate::ui::empty_note(ui, "Parts you pick up appear here.");
            }

            crate::ui::section(ui, "palettes");
            chrome.live(ui, |ui| {
                let names: Vec<String> = self.settings.palettes.custom.iter().map(|p| p.name.clone()).collect();
                let current = self.build_draft.palette.min(names.len().saturating_sub(1));
                egui::ComboBox::from_id_salt("litor.palette.custom")
                    .width(ui.available_width() - 8.0)
                    .selected_text(names.get(current).cloned().unwrap_or_else(|| "None yet".into()))
                    .show_ui(ui, |ui| {
                        for (i, name) in names.iter().enumerate() {
                            ui.selectable_value(&mut self.build_draft.palette, i, name);
                        }
                    });
                ui.horizontal(|ui| {
                    if ui
                        .small_button("From selection")
                        .on_hover_text("A palette of the selected parts and their colours")
                        .clicked()
                    {
                        new_from_selection = true;
                    }
                    if ui
                        .small_button("From a file…")
                        .on_hover_text("Every part and colour in a model file — an official set, say")
                        .clicked()
                    {
                        new_from_file = true;
                    }
                    if !names.is_empty() && ui.small_button("Delete").clicked() {
                        delete_custom = true;
                    }
                });
                if let Some(palette) = self.settings.palettes.custom.get(current).cloned() {
                    self.color_row(ui, palette.colors.iter().copied(), &mut pick);
                    for d in palette.parts.iter().take(60) {
                        self.part_row(ui, d, None, &mut pick);
                    }
                    if palette.parts.len() > 60 {
                        crate::ui::hint(ui, &format!("and {} more", palette.parts.len() - 60));
                    }
                }
            });
        });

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
            None => {}
        }
        if new_from_selection {
            let model = self.workspace.model();
            let mut picked = litor_model::Model::new();
            for id in self.selection.iter() {
                if let Some(inst) = model.get(id) {
                    picked.insert(inst.clone());
                }
            }
            let palette = palettes::from_model("Selection", &picked, &designation_of(&self.catalog));
            if !palette.parts.is_empty() {
                self.build_draft.palette = self.settings.palettes.add_custom(palette);
            }
        }
        if new_from_file {
            self.palette_from_file();
        }
        if delete_custom {
            let at = self.build_draft.palette;
            if at < self.settings.palettes.custom.len() {
                self.settings.palettes.custom.remove(at);
                self.build_draft.palette = 0;
            }
        }
    }

    /// Read a model file — `.ldr`, `.mpd`, `.io` — into a palette of
    /// everything in it, without opening it.
    fn palette_from_file(&mut self) {
        let Some(path) = rfd::FileDialog::new().add_filter("Model", &["ldr", "mpd", "io", "litor"]).pick_file() else {
            return;
        };
        let name = path.file_stem().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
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

    /// One part in a palette list: click to pick it up.
    fn part_row(&self, ui: &mut egui::Ui, designation: &str, count: Option<usize>, pick: &mut Option<Pick>) {
        let Some(id) = self.catalog.find(designation) else { return };
        let label = match count {
            Some(n) => format!("{designation}  {}  ×{n}", self.catalog.description(id)),
            None => format!("{designation}  {}", self.catalog.description(id)),
        };
        let pinned = self.settings.palettes.is_favourite(designation);
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::Button::selectable(self.active_part == id && self.tool == Tool::Place, RichText::new(label).size(theme::text::BODY))
                    .truncate(),
            );
            if r.clicked() {
                *pick = Some(Pick::Part(id));
            }
            r.context_menu(|ui| {
                if ui.button(if pinned { "Unpin" } else { "Pin to favourites" }).clicked() {
                    *pick = Some(Pick::Pin(designation.to_owned()));
                    ui.close();
                }
            });
        });
    }

    /// A row of colour swatches: click to choose.
    fn color_row(&self, ui: &mut egui::Ui, colors: impl Iterator<Item = u16>, pick: &mut Option<Pick>) {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(2.0, 2.0);
            for code in colors {
                let c = self.catalog.color(code);
                let r = swatch(ui, c.rgb, c.alpha, code == self.active_color, 18.0)
                    .on_hover_text(format!("{} · {code}", self.catalog.color_name(code)));
                if r.clicked() {
                    *pick = Some(Pick::Color(code));
                }
            }
        });
    }
}

fn designation_of(catalog: &litor_parts::Catalog) -> impl Fn(PartId) -> String + '_ {
    |p| catalog.designation(p).to_owned()
}
