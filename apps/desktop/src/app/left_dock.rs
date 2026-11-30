//! BUILD's left dock: Parts or Structure, one segmented control at the top.
//!
//! The Parts tab is a search field, one select for where parts come from,
//! a grid of parts and the colour in hand pinned under it. The Structure
//! tab is the model as a tree. What they draw is in `ui/parts.rs` and
//! `ui/structure.rs`; this is where it meets the model and the preferences.

use litor_model::{PartId, PartInstanceId, SubmodelId};
use litor_parts::CategoryId;
use litor_parts::search::{self, Reason, Suggestion, Understood};

use super::p1palette::{Manage, Pick};
use super::{LitorApp, Tool, thousands};
use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::build::{LeftTab, SubmodelAction};
use crate::ui::kit::{self, Tip};
use crate::ui::parts::{self, MenuEntry, Source, Swatch, Tile};
use crate::ui::structure::{self, StructureAction, TreeInput};
use crate::ui::{self, Tier};

/// How many parts "more like this" ranks. Each is loaded to be measured,
/// as Replace's are.
const SIMILAR_POOL: usize = 120;

/// "More like this", in place of the search.
#[derive(Debug, Clone)]
pub(super) struct Similar {
    pub(super) of: PartId,
    pub(super) ranked: Vec<litor_build::replace::Candidate>,
    /// Only the ones that fit where the selected part is.
    pub(super) only_fits: bool,
    /// Worked out for which part, at which revision.
    pub(super) fits: Option<(PartInstanceId, u64, Vec<litor_build::recommend::Fit>)>,
}

/// What a search read, as the chips under the field show it.
pub(crate) fn read_as(catalog: &litor_parts::Catalog, read: &Understood) -> Vec<parts::ReadAs> {
    let mut out = Vec::new();
    let chip = |text: String, warn: bool| parts::ReadAs { text, warn };
    for n in &read.numbers {
        out.push(chip(tf("number {n}", &[("n", n)]), false));
    }
    if let Some(size) = &read.size {
        let mut text = search::size_text(size);
        if let Some(then) = &read.then_size {
            text = format!("{text} - {}", search::size_text(then));
        }
        out.push(chip(text, false));
    }
    if let Some(code) = read.colour {
        out.push(chip(catalog.color_name(code).to_owned(), false));
    }
    if read.printed {
        out.push(chip(t("printed").to_owned(), false));
    }
    for word in &read.words {
        let text = if word.corrected {
            tf("{word} (typed {typed})", &[("word", &word.library), ("typed", &word.typed)])
        } else if word.partial {
            format!("{}…", word.library)
        } else if word.typed.to_lowercase() != word.library && !word.typed.is_ascii() {
            format!("{} ({})", word.library, word.typed)
        } else {
            word.library.clone()
        };
        out.push(chip(text, word.corrected));
    }
    for word in &read.unknown {
        out.push(chip(tf("not understood: {word}", &[("word", word)]), true));
    }
    out
}

/// Why a part was found, short enough for a line under its tile.
pub(crate) fn reason_line(catalog: &litor_parts::Catalog, found: &search::Found, hit: &search::Hit) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut add = |text: String| {
        if !text.is_empty() && !parts.iter().any(|p| p.eq_ignore_ascii_case(&text)) {
            parts.push(text);
        }
    };
    let size = found.understood.size.as_deref().map(search::size_text).unwrap_or_default();
    for reason in &hit.reasons {
        match reason {
            Reason::Number => add(t("its number").to_owned()),
            Reason::NumberStart => add(t("number starts so").to_owned()),
            Reason::BrickLink(n) => add(tf("BrickLink {n}", &[("n", n)])),
            Reason::Alias(n) => add(tf("also {n}", &[("n", n)])),
            Reason::Size => add(size.clone()),
            Reason::SizeAlmost => add(tf("about {size}", &[("size", &size)])),
            Reason::Category(c) => add(catalog.category_name(*c).to_owned()),
            Reason::Word(w) => add(w.clone()),
            Reason::Keyword(w) => add(tf("keyword {word}", &[("word", w)])),
            Reason::Printed => add(t("printed").to_owned()),
            Reason::InColour => add(t("made in that colour").to_owned()),
        }
    }
    if !hit.missing.is_empty() {
        add(tf("no {words}", &[("words", &hit.missing.join(", "))]));
    }
    parts.join(" · ")
}

/// A way out of a search, as its button says it.
pub(crate) fn suggestion_words(catalog: &litor_parts::Catalog, suggestion: &Suggestion) -> String {
    match suggestion {
        Suggestion::Without { word, count, .. } => tf("Without '{word}' ({n})", &[("word", word), ("n", &thousands(*count as u64))]),
        Suggestion::InCategory { category, count } => {
            tf("In {category} ({n})", &[("category", &catalog.category_name(*category)), ("n", &thousands(*count as u64))])
        }
        Suggestion::WithSize { size, count, .. } => tf("{size} ({n})", &[("size", size), ("n", &thousands(*count as u64))]),
        Suggestion::EveryCategory { count } => tf("In every category ({n})", &[("n", &thousands(*count as u64))]),
    }
}

/// What the source select can pick.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SourcePick {
    Source(Source),
    /// The whole library, in one category or in all of them.
    Category(Option<CategoryId>),
}

/// What the model uses, most used first, and the revision it was counted at.
/// Kept between frames: counting fifty thousand parts every frame to draw a
/// row of eight swatches is not a good trade.
#[derive(Debug, Clone, Default)]
struct ModelUse {
    revision: u64,
    len: usize,
    parts: Vec<PartId>,
    colours: Vec<u16>,
}

impl LitorApp {
    /// Build's context panel: where things are found — parts to add, and the
    /// model's own structure.
    pub(super) fn left_dock(&mut self, ui: &mut egui::Ui) {
        ui.add_space(theme::space::XL);
        parts::padded(ui, |ui| {
            theme::segmented(ui, &mut self.build_draft.left_tab, &LeftTab::ALL, LeftTab::label);
        });
        ui.add_space(theme::space::MD);
        self.left_dock_body(ui);
    }

    fn left_dock_body(&mut self, ui: &mut egui::Ui) {
        match self.build_draft.left_tab {
            LeftTab::Parts => self.parts_panel(ui),
            LeftTab::Structure => self.structure_panel(ui),
        }
    }

    /// Recompute the browser's result list if the query changed.
    ///
    /// Ranking lives in [`litor_parts::Catalog::search`] so the browser and
    /// the contact-sheet tool agree; caching it here keeps 20,000
    /// comparisons off the per-frame path.
    pub(super) fn refresh_results(&mut self) {
        let key = (self.search.trim().to_lowercase(), self.category_filter);
        if self.results_key.as_ref() == Some(&key) {
            return;
        }
        // **Every match, not the first 150.** The cap used to stop the list
        // a fifth of the way down a library of 25,816 parts, which reads as a
        // scroll that gives up rather than as a limit. It was not buying
        // anything either: `search` ranks and sorts the whole library before
        // it truncates, so capping saved 0 ms of the 5 it costs.
        //
        // The local finder reads the query as a builder means it — sizes,
        // colours, Korean, slips — and says why each part is there
        // (`litor_parts::search`).
        let found = self.catalog.find_parts(&key.0, key.1, usize::MAX);
        self.result_count = found.total;
        self.results = found.parts();
        self.found = found;
        self.results_key = Some(key);
    }

    /// Show the parts like `part` in place of the search: ranked on
    /// connectors and shape, the way Replace ranks them.
    pub(super) fn show_similar(&mut self, part: PartId) {
        let ranked = litor_build::replace::similar(&self.catalog, part, SIMILAR_POOL);
        self.build_draft.left_tab = LeftTab::Parts;
        self.build_draft.source = Source::Library;
        self.status = tf("Parts like {part} {name}.", &[("part", &self.catalog.designation(part)), ("name", &self.catalog.description(part))]);
        self.similar = Some(Similar { of: part, ranked, only_fits: false, fits: None });
    }

    /// The similar parts the grid shows, with why: all of them, or the ones
    /// that fit where the selected part is.
    fn similar_items(&mut self) -> (Vec<PartId>, Vec<String>) {
        let primary = self.selection.primary().filter(|id| self.workspace.model().get(*id).is_some());
        let revision = self.workspace.revision();
        let Some(similar) = self.similar.as_mut() else { return (Vec::new(), Vec::new()) };
        if similar.only_fits
            && let Some(at) = primary
            && similar.fits.as_ref().is_none_or(|(for_at, rev, _)| *for_at != at || *rev != revision)
        {
            let parts: Vec<PartId> = similar.ranked.iter().map(|c| c.part).collect();
            let fits = litor_build::recommend::fits(&self.workspace, &self.catalog, at, &parts);
            similar.fits = Some((at, revision, fits));
        }
        let fits = match (&similar.fits, primary, similar.only_fits) {
            (Some((at, _, fits)), Some(now), true) if *at == now => Some(fits),
            _ => None,
        };
        let mut items = Vec::new();
        let mut why = Vec::new();
        for (i, c) in similar.ranked.iter().enumerate() {
            let fit = fits.and_then(|f| f.get(i));
            if fits.is_some() && !fit.is_some_and(|f| f.fits()) {
                continue;
            }
            items.push(c.part);
            let connectors = if c.total == 0 {
                t("no connectors").to_owned()
            } else {
                tf("{kept}/{total} connectors", &[("kept", &c.kept), ("total", &c.total)])
            };
            let mut line = tf("{connectors} · shape {fit}%", &[("connectors", &connectors), ("fit", &format!("{:.0}", c.fit * 100.0))]);
            if fit.is_some() {
                line = tf("{line} · fits", &[("line", &line)]);
            }
            why.push(line);
        }
        (items, why)
    }

    /// Ultima's search field, with the hint for the shortcut.
    ///
    /// Also the Korean IME probe called for in v0.2 §10.3 — type into it.
    /// Hangul only appears at all because `theme.rs` bundles a face that has
    /// it; egui's own draws every syllable as an empty box.
    fn search_box(&mut self, ui: &mut egui::Ui) {
        let field = parts::search_field(ui, &mut self.search, t("Search parts"), &super::command::Command::FindParts.shortcut_label());
        // Cmd+F asked for it (`Command::FindParts`).
        if std::mem::take(&mut self.focus_parts_search) {
            field.request_focus();
        }
    }

    fn parts_panel(&mut self, ui: &mut egui::Ui) {
        // The colour in hand is pinned to the bottom of the dock, and the
        // grid takes whatever is left above it.
        egui::Panel::bottom("litor.parts.colour")
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                theme::hairline(ui);
                ui.add_space(theme::space::MD);
                parts::padded(ui, |ui| self.colour_section(ui));
                ui.add_space(theme::space::XL);
            });

        let mut pick: Option<Pick> = None;
        let mut manage = Manage::default();
        parts::padded(ui, |ui| {
            let typed = self.search.clone();
            self.search_box(ui);
            // A new search is a new question: "like this" was an answer to
            // the last one.
            if self.search != typed {
                self.similar = None;
            }
            ui.add_space(theme::space::MD);
            self.source_select(ui);
            self.palette_rename(ui, &mut manage);
            ui.add_space(theme::space::XS);

            let source = self.build_draft.source;
            if source != Source::Library {
                self.similar = None;
            }
            let (items, total, why) = if self.similar.is_some() {
                let (items, why) = self.similar_items();
                (items, None, Some(why))
            } else {
                let (items, total) = self.source_items(&ui.ctx().clone(), source);
                (items, total, None)
            };
            let total = total.unwrap_or(items.len());
            let words = plural(total, "{n} part", "{n} parts");
            let mut menu = |ui: &mut egui::Ui| self.palette_menu(ui, &mut manage);
            parts::caption(ui, &words, Some(&mut menu));
            ui.add_space(theme::space::XS);
            let searching = source == Source::Library && self.similar.is_none() && !self.search.trim().is_empty();
            if self.similar.is_some() {
                self.similar_heading(ui);
            } else if searching {
                self.search_feedback(ui, items.is_empty());
            }

            if source == Source::Collection {
                self.chrome.planned(ui, Tier::P1, |ui| {
                    let _ = ui.add(kit::Button::new(t("Import collection")).full_width());
                });
                ui::empty_note(
                    ui,
                    t("Build from parts you already own. Routed through LEFA rather than straight to BrickLink."),
                );
                return;
            }
            if items.is_empty() && !searching {
                ui::empty_note(ui, empty_words(source, !self.search.trim().is_empty()));
            }

            let chosen = self.chosen_part();
            let lines = parts::Lines {
                name: self.settings.parts.show_name,
                number: self.settings.parts.show_number,
                reason: searching || why.is_some(),
            };
            // A search that named a colour hands it over with the part.
            let colour = self.found.understood.colour.filter(|_| searching);
            let found = &self.found;
            let catalog = &self.catalog;
            let thumbnails = &self.thumbnails;
            let palettes = &self.settings.palettes;
            // Reordering is by place in the list, so only while the grid is
            // the whole list: no filter, and every favourite found.
            let favourites_view = source == Source::Favourites
                && self.search.trim().is_empty()
                && items.len() == palettes.favourites.len();
            let in_palette = match source {
                Source::Palette(at) => Some(at),
                _ => None,
            };
            let output = parts::tile_grid_with(
                ui,
                "litor.parts.grid",
                items.len(),
                lines,
                |i| {
                    let id = items[i];
                    let designation = catalog.designation(id);
                    let reason = match &why {
                        Some(why) => why.get(i).cloned(),
                        None if lines.reason => found.hits.get(i).filter(|h| h.part == id).map(|h| reason_line(catalog, found, h)),
                        None => None,
                    };
                    Tile {
                        name: catalog.description(id).to_owned(),
                        number: designation.to_owned(),
                        texture: thumbnails.get(id),
                        chosen: chosen == Some(id),
                        favourite: palettes.is_favourite(designation),
                        unofficial: catalog.is_unofficial(id),
                        reason,
                    }
                },
                |ui, i| {
                    let id = items[i];
                    let designation = catalog.designation(id).to_owned();
                    if kit::button(ui, t("Similar parts")).clicked() {
                        pick = Some(Pick::Similar(id));
                        ui.close();
                    }
                    let pinned = palettes.is_favourite(&designation);
                    if kit::button(ui, if pinned { t("Unpin from favorites") } else { t("Pin to favorites") }).clicked() {
                        pick = Some(Pick::Pin(designation.clone()));
                        ui.close();
                    }
                    if favourites_view {
                        let n = palettes.favourites.len();
                        if i > 0 && kit::button(ui, t("Move earlier")).clicked() {
                            pick = Some(Pick::MoveFavourite(false, i, i - 1));
                            ui.close();
                        }
                        if i + 1 < n && kit::button(ui, t("Move later")).clicked() {
                            pick = Some(Pick::MoveFavourite(false, i, i + 1));
                            ui.close();
                        }
                    }
                    match in_palette {
                        Some(at) => {
                            if kit::button(ui, t("Remove from this palette")).clicked() {
                                pick = Some(Pick::TogglePart(at, designation.clone()));
                                ui.close();
                            }
                        }
                        None if !palettes.custom.is_empty() => {
                            kit::menu_button(ui, t("Add to palette"), |ui| {
                                for (at, palette) in palettes.custom.iter().enumerate() {
                                    let has = palette.parts.iter().any(|d| *d == designation);
                                    let label = if has { tf("{name} (remove)", &[("name", &palette.name)]) } else { palette.name.clone() };
                                    if kit::button(ui, label).clicked() {
                                        pick = Some(Pick::TogglePart(at, designation.clone()));
                                        ui.close();
                                    }
                                }
                            });
                        }
                        None => {}
                    }
                    kit::separator(ui);
                    if kit::button(ui, t("Select these in the model")).clicked() {
                        pick = Some(Pick::SelectPart(id));
                        ui.close();
                    }
                },
            );
            for i in output.visible {
                self.thumbnails.request(items[i]);
            }
            if let Some(i) = output.picked {
                pick = Some(match colour {
                    Some(c) => Pick::PartIn(items[i], c),
                    None => Pick::Part(items[i]),
                });
            }
            // The similar list is its own; the search's waits under it.
            if why.is_none() {
                self.put_back(source, items);
            }
        });
        self.apply_pick(pick);
        self.apply_manage(manage);
    }

    /// "Like 3001 Brick 2 x 4", the way back, and — when a part of the model
    /// is selected — the filter to what fits where it is.
    fn similar_heading(&mut self, ui: &mut egui::Ui) {
        let Some(similar) = self.similar.as_mut() else { return };
        let title = tf("Like {part} {name}", &[("part", &self.catalog.designation(similar.of)), ("name", &self.catalog.description(similar.of))]);
        if parts::similar_heading(ui, &title) {
            self.similar = None;
            return;
        }
        if self.selection.primary().is_some() {
            kit::checkbox(ui, &mut similar.only_fits, t("Only what fits the selection"))
                .tip(t("Collides with nothing where the selected part is, and keeps every connection it has there"));
        }
        ui.add_space(theme::space::XS);
    }

    /// What the search read, why it shows what it shows, and the searches
    /// worth trying instead.
    fn search_feedback(&mut self, ui: &mut egui::Ui, empty: bool) {
        let found = &self.found;
        parts::read_as(ui, &read_as(&self.catalog, &found.understood));
        if found.closest_only {
            parts::notice(ui, t("No part has every word — the closest are shown."), true);
        } else if empty {
            parts::notice(ui, t("No part matches."), true);
        } else if found.ambiguous {
            parts::notice(ui, t("Many parts match. Narrow it down:"), false);
        }
        let offers: Vec<String> = found.suggestions.iter().map(|s| suggestion_words(&self.catalog, s)).collect();
        if let Some(i) = parts::suggestions(ui, &offers) {
            match self.found.suggestions[i].clone() {
                Suggestion::Without { query, .. } | Suggestion::WithSize { query, .. } => self.search = query,
                Suggestion::InCategory { category, .. } => self.category_filter = Some(category),
                Suggestion::EveryCategory { .. } => self.category_filter = None,
            }
        }
        ui.add_space(theme::space::XS);
    }

    /// The part the grid outlines: the one being placed, or else the part
    /// of the selection.
    fn chosen_part(&self) -> Option<PartId> {
        if self.tool == Tool::Place {
            return Some(self.active_part);
        }
        let model = self.workspace.model();
        self.selection.primary().and_then(|id| model.get(id)).map(|i| i.part)
    }

    /// The parts the grid shows, and for the library how many matched in
    /// all (the list *is* every match, but the count is the library's).
    ///
    /// The library's list is taken out of `self` rather than cloned — it can
    /// be every part there is — and goes back with [`Self::put_back`].
    fn source_items(&mut self, ctx: &egui::Context, source: Source) -> (Vec<PartId>, Option<usize>) {
        let query = self.search.trim().to_owned();
        let shows = |catalog: &litor_parts::Catalog, d: &str| -> Option<PartId> {
            let id = catalog.find(d)?;
            (query.is_empty() || crate::palettes::matches(&query, d, catalog.description(id))).then_some(id)
        };
        match source {
            Source::Library => {
                self.refresh_results();
                (std::mem::take(&mut self.results), Some(self.result_count))
            }
            Source::Favourites => {
                let ids = self.settings.palettes.favourites.iter().filter_map(|d| shows(&self.catalog, d)).collect();
                (ids, None)
            }
            Source::Recent => {
                let mut ids: Vec<PartId> =
                    self.settings.palettes.recent.iter().filter_map(|d| shows(&self.catalog, d)).collect();
                for id in self.model_use(ctx).parts {
                    if !ids.contains(&id) && shows(&self.catalog, self.catalog.designation(id)).is_some() {
                        ids.push(id);
                    }
                }
                (ids, None)
            }
            Source::Collection => (Vec::new(), None),
            Source::Palette(at) => {
                let ids = self
                    .settings
                    .palettes
                    .custom
                    .get(at)
                    .map(|p| p.parts.iter().filter_map(|d| shows(&self.catalog, d)).collect())
                    .unwrap_or_default();
                (ids, None)
            }
        }
    }

    fn put_back(&mut self, source: Source, items: Vec<PartId>) {
        if source == Source::Library {
            self.results = items;
        }
    }

    /// The parts and colours the model uses, most used first.
    fn model_use(&self, ctx: &egui::Context) -> ModelUse {
        let revision = self.workspace.revision();
        let key = egui::Id::unique("litor.parts.model_use");
        if let Some(cached) = ctx.data(|d| d.get_temp::<ModelUse>(key))
            && cached.revision == revision && cached.len == self.workspace.model().len()
        {
            return cached;
        }
        let model = self.workspace.model();
        let mut parts: std::collections::HashMap<PartId, usize> = std::collections::HashMap::new();
        let mut colours: std::collections::HashMap<u16, usize> = std::collections::HashMap::new();
        for inst in model.iter() {
            *parts.entry(inst.part).or_default() += 1;
            *colours.entry(inst.color).or_default() += 1;
        }
        let mut parts: Vec<(PartId, usize)> = parts.into_iter().collect();
        parts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.0.cmp(&b.0.0)));
        let mut colours: Vec<(u16, usize)> = colours.into_iter().collect();
        colours.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        let counted = ModelUse {
            revision,
            len: model.len(),
            parts: parts.into_iter().map(|(p, _)| p).collect(),
            colours: colours.into_iter().map(|(c, _)| c).collect(),
        };
        ctx.data_mut(|d| d.insert_temp(key, counted.clone()));
        counted
    }

    /// The one select: All parts (in a category, or in all of them),
    /// Favorites, Recent, Collection, the named palettes.
    fn source_select(&mut self, ui: &mut egui::Ui) {
        let source = match self.build_draft.source {
            Source::Palette(at) if at >= self.settings.palettes.custom.len() => Source::Library,
            s => s,
        };
        self.build_draft.source = source;
        let current = match source {
            Source::Library => match self.category_filter {
                None => Source::Library.label().to_owned(),
                Some(c) => format!("{} · {}", Source::Library.label(), self.catalog.category_name(c)),
            },
            Source::Palette(at) => self.settings.palettes.custom[at].name.clone(),
            s => s.label().to_owned(),
        };

        let count = |n: usize| Some(thousands(n as u64));
        let p = &self.settings.palettes;
        let mut entries = vec![
            MenuEntry::Item {
                value: SourcePick::Category(None),
                label: Source::Library.label().to_owned(),
                count: count(self.catalog.len()),
                on: source == Source::Library && self.category_filter.is_none(),
            },
            MenuEntry::Item {
                value: SourcePick::Source(Source::Favourites),
                label: Source::Favourites.label().to_owned(),
                count: count(p.favourites.len()),
                on: source == Source::Favourites,
            },
            MenuEntry::Item {
                value: SourcePick::Source(Source::Recent),
                label: Source::Recent.label().to_owned(),
                count: count(p.recent.len()),
                on: source == Source::Recent,
            },
            MenuEntry::Item {
                value: SourcePick::Source(Source::Collection),
                label: Source::Collection.label().to_owned(),
                count: None,
                on: source == Source::Collection,
            },
        ];
        if !p.custom.is_empty() {
            entries.push(MenuEntry::Separator);
            entries.push(MenuEntry::Heading(t("Palettes").into()));
            for (at, palette) in p.custom.iter().enumerate() {
                entries.push(MenuEntry::Item {
                    value: SourcePick::Source(Source::Palette(at)),
                    label: palette.name.clone(),
                    count: count(palette.parts.len()),
                    on: source == Source::Palette(at),
                });
            }
        }
        entries.push(MenuEntry::Separator);
        entries.push(MenuEntry::Heading(t("Categories").into()));
        for (index, info) in self.catalog.categories().iter().enumerate() {
            let id = CategoryId(index as u16);
            entries.push(MenuEntry::Item {
                value: SourcePick::Category(Some(id)),
                label: info.name.clone(),
                count: count(info.parts),
                on: source == Source::Library && self.category_filter == Some(id),
            });
        }

        match parts::source_select(ui, "litor.parts.source", &current, &entries) {
            Some(SourcePick::Source(s)) => {
                self.build_draft.source = s;
                if let Source::Palette(at) = s {
                    self.build_draft.palette = at;
                }
            }
            Some(SourcePick::Category(c)) => {
                self.build_draft.source = Source::Library;
                self.category_filter = c;
            }
            None => {}
        }
    }

    /// The name box for a palette being renamed, under the select.
    fn palette_rename(&mut self, ui: &mut egui::Ui, manage: &mut Manage) {
        let Some(name) = self.build_draft.palette_rename.as_mut() else { return };
        ui.add_space(theme::space::XS);
        let field = ui.add(ultima_egui::TextInput::new(name).hint(t("Palette name")).id_salt("litor.palette.rename"));
        if std::mem::take(&mut self.build_draft.palette_rename_focus) {
            field.request_focus();
        }
        if field.lost_focus() {
            // Enter keeps the name; anything else leaves it as it was.
            let enter = ui.input(|i| i.key_pressed(egui::Key::Enter));
            manage.rename = Some(if enter { name.clone() } else { String::new() });
        }
    }

    /// The caption's More: making palettes, and managing the one shown.
    fn palette_menu(&mut self, ui: &mut egui::Ui, manage: &mut Manage) {
        let item = |ui: &mut egui::Ui, label: &str| ui.add(ultima_egui::MenuItem::new(label));
        if let Source::Palette(at) = self.build_draft.source {
            self.build_draft.palette = at;
            if ui
                .add(ultima_egui::MenuItem::new(t("Add the selection")).enabled(!self.selection.is_empty()))
                .tip(t("The selected parts and their colours, into this palette"))
                .clicked()
            {
                manage.add_selection = true;
                ui.close();
            }
            if item(ui, t("Rename…")).clicked() {
                self.build_draft.palette_rename = self.settings.palettes.custom.get(at).map(|p| p.name.clone());
                // Focused when the box is drawn, next frame: focusing an id
                // nothing has drawn yet is a focus on nothing.
                self.build_draft.palette_rename_focus = true;
                ui.close();
            }
            if item(ui, t("Duplicate")).clicked() {
                manage.duplicate = true;
                ui.close();
            }
            if item(ui, t("Export…")).tip(t("As a palette file to share")).clicked() {
                manage.export = true;
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(t("Delete")).danger()).clicked() {
                manage.delete = true;
                ui.close();
            }
            ultima_egui::menu_separator(ui);
        }
        if ui
            .add(ultima_egui::MenuItem::new(t("New palette from selection")).enabled(!self.selection.is_empty()))
            .tip(t("A new palette of the selected parts and their colours"))
            .clicked()
        {
            manage.from_selection = true;
            ui.close();
        }
        if item(ui, t("New palette from a file…"))
            .tip(t("Every part and colour in a model file — an official set, say — or a palette file"))
            .clicked()
        {
            manage.from_file = true;
            ui.close();
        }
        ultima_egui::menu_separator(ui);
        if item(ui, t("Get parts on LEFA…"))
            .tip(t("The model's parts as a list on LEFA: check what you own, get a quote and order"))
            .clicked()
        {
            self.lefa.request(super::lefa::LefaAction::GetParts);
            ui.close();
        }
    }

    // -- colour --------------------------------------------------------------

    fn swatch_of(&self, code: u16) -> Swatch {
        let c = self.catalog.color(code);
        Swatch { code, rgb: c.rgb, alpha: c.alpha, name: self.catalog.color_name(code).to_owned() }
    }

    /// The colour in hand, the colours the model uses, and the full picker
    /// folded away under More colours.
    fn colour_section(&mut self, ui: &mut egui::Ui) {
        let active = self.swatch_of(self.active_color);
        parts::colour_heading(ui, &active);
        ui.add_space(theme::space::XS);
        // "In this model" alone names parts elsewhere; here it heads colours.
        theme::label(ui, crate::ui::build::in_context(t("In this model (colours)"), "In this model (colours)", "In this model"));
        ui.add_space(theme::space::XS);
        let used: Vec<Swatch> = self.model_use(ui.ctx()).colours.into_iter().map(|c| self.swatch_of(c)).collect();
        let mut pick: Option<Pick> = None;
        if used.is_empty() {
            ui::hint(ui, t("The colours this model uses gather here."));
        } else {
            let picked = parts::swatch_row(ui, &used, self.active_color, |ui, s| self.swatch_menu(ui, s.code, &mut pick));
            if let Some(code) = picked {
                pick = Some(Pick::Color(code));
            }
        }
        ui.add_space(theme::space::XS);
        let mut open = self.build_draft.more_colours;
        egui::Frame::NONE
            .outer_margin(egui::Margin { left: -(theme::space::MD as i8), right: -(theme::space::MD as i8), top: 0, bottom: 0 })
            .show(ui, |ui| parts::more_colours(ui, &mut open));
        self.build_draft.more_colours = open;
        if open {
            let favourites: Vec<Swatch> =
                self.settings.palettes.favourite_colors.iter().map(|c| self.swatch_of(*c)).collect();
            if !favourites.is_empty() {
                theme::label(ui, t("Favorites"));
                ui.add_space(theme::space::XS);
                let picked =
                    parts::swatch_row(ui, &favourites, self.active_color, |ui, s| self.swatch_menu(ui, s.code, &mut pick));
                if let Some(code) = picked {
                    pick = Some(Pick::Color(code));
                }
                ui.add_space(theme::space::SM);
            }
            self.colour_picker(ui, self.active_color, self.active_part);
        }
        self.apply_pick(pick);
    }

    /// A swatch's right-click.
    fn swatch_menu(&self, ui: &mut egui::Ui, code: u16, pick: &mut Option<Pick>) {
        let pinned = self.settings.palettes.favourite_colors.contains(&code);
        if kit::button(ui, if pinned { t("Unpin from favorites") } else { t("Pin to favorites") }).clicked() {
            *pick = Some(Pick::PinColor(code));
            ui.close();
        }
        if !self.settings.palettes.custom.is_empty() {
            kit::menu_button(ui, t("Add to palette"), |ui| {
                for (at, palette) in self.settings.palettes.custom.iter().enumerate() {
                    let label = if palette.colors.contains(&code) {
                        tf("{name} (remove)", &[("name", &palette.name)])
                    } else {
                        palette.name.clone()
                    };
                    if kit::button(ui, label).clicked() {
                        *pick = Some(Pick::ToggleColor(at, code));
                        ui.close();
                    }
                }
            });
        }
        kit::separator(ui);
        if kit::button(ui, t("Select parts in this colour")).clicked() {
            *pick = Some(Pick::SelectColor(code));
            ui.close();
        }
    }

    // -- structure -----------------------------------------------------------

    fn structure_panel(&mut self, ui: &mut egui::Ui) {
        if self.build_draft.references_open {
            parts::padded(ui, |ui| {
                if ui
                    .add(
                        ultima_egui::Button::new(t("Structure"))
                            .ghost()
                            .size(ultima_egui::Size::Sm)
                            .leading_icon(ultima_egui::icons::ARROW_LEFT),
                    )
                    .tip(t("Back to the model's tree"))
                    .clicked()
                {
                    self.build_draft.references_open = false;
                }
                theme::label(ui, t("Reference images"));
            });
            egui::ScrollArea::vertical().id_salt("litor.structure.reference").show(ui, |ui| {
                parts::padded(ui, |ui| self.reference_panel(ui));
            });
            return;
        }

        let mut action = None;
        egui::Panel::bottom("litor.structure.footer")
            .resizable(false)
            .show_separator_line(false)
            .frame(egui::Frame::NONE)
            .show(ui, |ui| {
                theme::hairline(ui);
                ui.add_space(theme::space::SM);
                parts::padded(ui, |ui| action = structure::footer(ui, self.workspace.model()));
                ui.add_space(theme::space::SM);
            });

        let catalog = &self.catalog;
        let selection = &self.selection;
        let name = |p: PartId| catalog.description(p).to_owned();
        let selected = |id: PartInstanceId| selection.contains(id);
        let input = TreeInput {
            model: self.workspace.model(),
            name: &name,
            selected: &selected,
            active: self.active_submodel,
            isolate: self.isolate_submodel,
            has_selection: !self.selection.is_empty(),
        };
        if let Some(a) = structure::structure(ui, &mut self.build_draft.tree, &input) {
            action = Some(a);
        }
        if let Some(action) = action {
            self.structure_action(action);
        }
    }

    pub(super) fn structure_action(&mut self, action: StructureAction) {
        match action {
            StructureAction::Focus(id) => self.submodel_action(SubmodelAction::Focus(id)),
            StructureAction::Select { id, add } => {
                if add {
                    self.selection.toggle(id);
                } else {
                    self.selection.set_one(Some(id));
                }
            }
            StructureAction::SetHidden(ids, hidden) => {
                let n = self.workspace.set_hidden(&ids, hidden);
                if hidden {
                    // A selection you cannot see is a trap: Delete would
                    // take parts that are not on screen.
                    let gone: std::collections::HashSet<PartInstanceId> = ids.into_iter().collect();
                    self.selection.retain(|id| !gone.contains(&id));
                    self.status = plural(n, "Hid {n} part. Show all brings it back.", "Hid {n} parts. Show all brings them back.");
                } else {
                    self.status = plural(n, "Showing {n} part again.", "Showing {n} parts again.");
                }
            }
            StructureAction::SetLocked(ids, locked) => {
                // Selection is left alone: a locked part can still be looked at.
                let n = self.workspace.set_parts_locked(&ids, locked);
                self.status = if locked {
                    plural(n, "Locked {n} part. It can be selected and inspected, not edited.", "Locked {n} parts. They can be selected and inspected, not edited.")
                } else {
                    plural(n, "Unlocked {n} part.", "Unlocked {n} parts.")
                };
            }
            StructureAction::LockSubmodel(id, locked) => {
                let name = self.workspace.model().submodel(id).map(|s| s.name.clone()).unwrap_or_default();
                if self.workspace.set_submodel_locked(id, locked) {
                    self.status = if locked {
                        tf("Locked '{name}': nothing inside it can be edited until it is unlocked.", &[("name", &name)])
                    } else {
                        tf("Unlocked '{name}'.", &[("name", &name)])
                    };
                }
            }
            StructureAction::IsolateSubmodel(id) => {
                self.focus_submodel(Some(id));
                self.isolate_submodel = true;
                let parts = self.frame_submodel(id);
                self.status = tf("Showing one submodel — {parts} parts. The rest is faded.", &[("parts", &parts)]);
            }
            StructureAction::IsolatePart(id) => {
                self.selection.set_one(Some(id));
                self.isolate_selection();
            }
            StructureAction::NewSubmodel => {
                self.build_draft.submodel_name.clear();
                self.submodel_action(SubmodelAction::New);
            }
            StructureAction::FromSelection => {
                if self.selection.is_empty() {
                    return;
                }
                self.build_draft.submodel_name.clear();
                self.submodel_action(SubmodelAction::New);
                self.submodel_action(SubmodelAction::MoveSelection);
            }
            StructureAction::ShowAll => {
                let n = self.workspace.show_all();
                self.status = plural(n, "Showing {n} hidden part.", "Showing {n} hidden parts.");
            }
            StructureAction::Isolate(on) => self.submodel_action(SubmodelAction::Isolate(on)),
            StructureAction::StartRename(id) => {
                let name = self.workspace.model().submodel(id).map(|s| s.name.clone()).unwrap_or_default();
                self.build_draft.tree.renaming = Some((id, name));
                self.build_draft.tree.rename_focus = true;
                // The row has to be on screen to be renamed in.
                let mut at = self.workspace.model().submodel(id).and_then(|s| s.parent);
                while let Some(parent) = at {
                    self.build_draft.tree.expanded.insert(parent);
                    at = self.workspace.model().submodel(parent).and_then(|s| s.parent);
                }
            }
            StructureAction::Rename(id, name) => {
                self.focus_submodel(Some(id));
                self.build_draft.submodel_name = name;
                self.submodel_action(SubmodelAction::Rename);
            }
            StructureAction::DuplicateLinked(id) => {
                self.focus_submodel(Some(id));
                self.submodel_action(SubmodelAction::DuplicateLinked);
            }
            StructureAction::Release(id) => {
                self.focus_submodel(Some(id));
                self.submodel_action(SubmodelAction::Release);
            }
            StructureAction::MoveSubmodel { id, into } => {
                let model = self.workspace.model();
                let name = |s| model.submodel(s).map(|s| s.name.clone()).unwrap_or_default();
                let (what, place) = (name(id), if into == SubmodelId::ROOT { t("the model").to_owned() } else { name(into) });
                match self.workspace.reparent_submodel(id, into) {
                    Ok(()) => {
                        // Show where it went.
                        let mut at = Some(into);
                        while let Some(s) = at {
                            self.build_draft.tree.expanded.insert(s);
                            at = self.workspace.model().submodel(s).and_then(|s| s.parent);
                        }
                        self.status = tf("Moved '{name}' into {place}. Its parts stay where they are.", &[("name", &what), ("place", &place)]);
                    }
                    Err(litor_build::BuildError::Reparent(litor_model::ReparentError::Cycle)) => {
                        self.status = tf(
                            "Cannot move '{name}' into {place}: that is inside it, and a submodel cannot hold its own parent.",
                            &[("name", &what), ("place", &place)],
                        );
                    }
                    Err(litor_build::BuildError::Reparent(litor_model::ReparentError::Linked)) => {
                        self.status = t("Cannot move it there: a linked submodel's insides are shared. Release the link first.").into();
                    }
                    Err(e) => self.status = super::blocked(&e),
                }
            }
            StructureAction::SelectInstance(id) => {
                self.focus_submodel(Some(id));
                self.submodel_action(SubmodelAction::SelectInstance);
            }
            StructureAction::GroupSelection => self.group_selection(),
            StructureAction::SelectGroup { id, add } => {
                let ids = self.workspace.model().group_parts(id);
                if !add {
                    self.selection.clear();
                }
                self.selection.extend(ids.iter().copied());
                self.status = tf("{n} parts selected.", &[("n", &self.selection.len())]);
            }
            StructureAction::IsolateGroup(id) => {
                let ids = self.workspace.model().group_parts(id);
                self.selection.clear();
                self.selection.extend(ids);
                self.isolate_selection();
            }
            StructureAction::RenameGroup(id, name) => {
                if self.workspace.rename_group(id, &name) {
                    self.status = tf("Renamed to '{name}'.", &[("name", &name)]);
                }
            }
            StructureAction::Ungroup(id) => {
                if self.workspace.ungroup(id) {
                    self.status = t("Ungrouped. The parts stay where they are.").into();
                }
            }
            StructureAction::OpenReference => self.build_draft.references_open = true,
        }
    }

    /// Group the selection: Cmd+G, the inspector's Group, the tree's menus.
    pub(super) fn group_selection(&mut self) {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let Some(id) = self.workspace.group_parts(&ids, None) else { return };
        let model = self.workspace.model();
        let Some(group) = model.group(id) else { return };
        let name = group.name.clone();
        let n = model.group_parts(id).len();
        // Show where it went: its submodel and the groups around it open.
        let tree = &mut self.build_draft.tree;
        let mut at = Some(group.submodel);
        while let Some(sub) = at {
            tree.expanded.insert(sub);
            at = model.submodel(sub).and_then(|s| s.parent);
        }
        let mut up = group.parent;
        while let Some(g) = up {
            if !tree.expanded_groups.insert(g) {
                break;
            }
            up = model.group(g).and_then(|g| g.parent);
        }
        self.status = if n == 1 {
            tf("Grouped {n} part as '{name}'.", &[("n", &n), ("name", &name)])
        } else {
            tf("Grouped {n} parts as '{name}'.", &[("n", &n), ("name", &name)])
        };
    }

    /// Take apart the groups the selection names: Shift+Cmd+G.
    pub(super) fn ungroup_selection(&mut self) {
        let ids: Vec<PartInstanceId> = self.selection.iter().collect();
        let groups = self.workspace.groups_of_selection(&ids);
        let n = self.workspace.ungroup_many(&groups);
        if n > 0 {
            self.status = plural(n, "Ungrouped {n} group. The parts stay where they are.", "Ungrouped {n} groups. The parts stay where they are.");
        }
    }
}

/// What an empty grid says, by where it was looking.
fn empty_words(source: Source, searching: bool) -> &'static str {
    match (source, searching) {
        (_, true) => t("No parts match."),
        (Source::Favourites, false) => t("Right-click a part to pin it here."),
        (Source::Recent, false) => t("Parts you pick up appear here."),
        (Source::Palette(_), false) => t("Right-click a part or a colour to add it to this palette."),
        _ => t("No parts here yet."),
    }
}
