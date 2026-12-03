//! BUILD's left dock: Parts or Structure, one segmented control at the top.
//!
//! The Parts tab is a search field, one select for where parts come from,
//! a grid of parts and the colour in hand pinned under it. The Structure
//! tab is the model as a tree. What they draw is in `ui/parts.rs` and
//! `ui/structure.rs`; this is where it meets the model and the preferences.

use litor_model::{PartId, PartInstanceId, SubmodelId};
use litor_parts::browse::{Made, Sort};
use litor_parts::search::{self, Reason, Suggestion, Understood};
use litor_parts::taxonomy::{Group, Node, Within};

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

/// What the library list was worked out for: a new question, a new place in
/// the tree, a new order or a new colour to hold it to asks again.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct ResultsKey {
    query: String,
    scope: Option<Node>,
    sort: Sort,
    colour: Option<u16>,
}

/// A part on its way from the grid to the viewport, and what was in hand
/// before it, to go back to whether it lands or not.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TileDrag {
    part: PartId,
    tool: Tool,
    active_part: PartId,
    active_color: u16,
}

/// What egui carries while a tile is dragged.
#[derive(Debug, Clone, Copy)]
struct DraggedPart(PartId);

/// A place in the tree, in the interface's language. The names are
/// `litor_parts::taxonomy`'s; the Korean is in `i18n/ko/build.toml`.
pub(crate) fn node_label(node: Node) -> &'static str {
    t(node.name())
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
pub(crate) fn suggestion_words(_catalog: &litor_parts::Catalog, suggestion: &Suggestion) -> String {
    match suggestion {
        Suggestion::Without { word, count, .. } => tf("Without '{word}' ({n})", &[("word", word), ("n", &thousands(*count as u64))]),
        Suggestion::InGroup { node, count } => {
            tf("In {category} ({n})", &[("category", &node_label(*node)), ("n", &thousands(*count as u64))])
        }
        Suggestion::WithSize { size, count, .. } => tf("{size} ({n})", &[("size", size), ("n", &thousands(*count as u64))]),
        Suggestion::EveryCategory { count } => tf("In every category ({n})", &[("n", &thousands(*count as u64))]),
    }
}

/// What the source select can pick.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SourcePick {
    Source(Source),
    /// The whole library, everywhere in the tree.
    AllParts,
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
        let key = ResultsKey {
            query: self.effective_query().to_lowercase(),
            scope: self.scope(),
            sort: self.settings.parts.sort,
            colour: self.held_to_colour(),
        };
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
        //
        // The tree's node narrows the search itself, so the suggestions and
        // the count are of what it holds.
        let mut found = self.catalog.find_parts_within(&key.query, key.scope.map(Within::Node), usize::MAX);
        // Held to a colour: the one the search names, else the one in hand.
        self.results_unknown = match key.colour {
            Some(active) => {
                let colour = found.understood.colour.unwrap_or(active);
                self.catalog.keep_made_in(&mut found.hits, |h| h.part, colour)
            }
            None => 0,
        };
        // The order is the hits' own, so each keeps its reason.
        self.catalog.sort_parts(&mut found.hits, |h| h.part, key.sort);
        self.result_count = found.hits.len();
        self.results = found.parts();
        self.found = found;
        self.results_key = Some(key);
    }

    /// The place in the tree the library is browsed in, if any.
    pub(super) fn scope(&self) -> Option<Node> {
        Node::from_key(&self.settings.parts.scope)
    }

    /// The colour the lists are held to, when "Only parts made in" is on
    /// and there is a colour list to hold them with.
    fn held_to_colour(&self) -> Option<u16> {
        (self.settings.parts.only_made_in && self.catalog.has_availability()).then_some(self.active_color)
    }

    /// The colour "Only parts made in" names: the search's, while it names
    /// one, else the one in hand.
    fn filter_colour(&self, searching: bool) -> u16 {
        self.found.understood.colour.filter(|_| searching).unwrap_or(self.active_color)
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
        let mut drag: Option<(PartId, Option<u16>)> = None;
        parts::padded(ui, |ui| {
            let typed = self.search.clone();
            self.search_box(ui);
            // A new search is a new question: "like this" was an answer to
            // the last one.
            if self.search != typed {
                self.similar = None;
                self.ai.matches = None;
                if matches!(self.ai.rephrase, super::ai::Rephrase::Failed { .. }) {
                    self.ai.rephrase = super::ai::Rephrase::Idle;
                }
            }
            ui.add_space(theme::space::MD);
            self.source_select(ui);
            self.palette_rename(ui, &mut manage);
            ui.add_space(theme::space::XS);

            let source = self.build_draft.source;
            if source != Source::Library {
                self.similar = None;
            }
            // A photograph's possible matches, under the similar list.
            let photo_mode = self.similar.is_none() && self.ai.matches.is_some() && source == Source::Library;
            let (items, total, why, unknown) = if self.similar.is_some() {
                let (items, why) = self.similar_items();
                (items, None, Some(why), 0)
            } else if photo_mode {
                let (items, why) = self.photo_items();
                (items, None, Some(why), 0)
            } else {
                let (items, total, unknown) = self.source_items(&ui.ctx().clone(), source);
                (items, total, None, unknown)
            };
            let total = total.unwrap_or(items.len());
            let words = plural(total, "{n} part", "{n} parts");
            let mut sort = self.settings.parts.sort;
            let similar = self.similar.is_some() || photo_mode;
            let mut menu = |ui: &mut egui::Ui| self.palette_menu(ui, &mut manage);
            // The similar list is in its own order, best fit first; so is
            // the photograph's, most likely first.
            let sorted = parts::caption(ui, &words, (!similar).then_some(&mut sort), Some(&mut menu));
            if sorted {
                self.settings.parts.sort = sort;
            }
            ui.add_space(theme::space::XS);
            let searching = source == Source::Library && !similar && !self.search.trim().is_empty();
            if source != Source::Collection && !similar {
                self.made_in_toggle(ui, searching, unknown);
            }
            if self.similar.is_some() {
                self.similar_heading(ui);
            } else if photo_mode {
                self.photo_heading(ui);
            } else if searching {
                self.search_feedback(ui, items.is_empty());
            }
            if source == Source::Library && self.similar.is_none() && !photo_mode {
                self.photo_entry(ui);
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
            // Held to a colour: what the colour list says nothing about is
            // marked, not hidden.
            let held = self.held_to_colour().filter(|_| why.is_none()).map(|_| self.filter_colour(searching));
            let held_name = held.map(|c| self.catalog.color_name(c).to_owned()).unwrap_or_default();
            let found = &self.found;
            let catalog = &self.catalog;
            let thumbnails = &self.thumbnails;
            let palettes = &self.settings.palettes;
            // Reordering is by place in the list, so only while the grid is
            // the whole list: no filter, and every favourite found.
            let favourites_view = source == Source::Favourites
                && self.search.trim().is_empty()
                && self.settings.parts.sort == Sort::Relevance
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
                        marker: held.filter(|c| catalog.made_in(id, *c) == Made::Unknown).map(|_| {
                            tf(
                                "No colour data for this part: it may or may not come in {colour}, so it is shown rather than hidden.",
                                &[("colour", &held_name)],
                            )
                        }),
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
            if let Some(i) = output.dragged {
                drag = Some((items[i], colour));
            }
            // The similar list is its own; the search's waits under it.
            if why.is_none() {
                self.put_back(source, items);
            }
        });
        self.apply_pick(pick);
        self.apply_manage(manage);
        if let Some((part, colour)) = drag {
            self.start_tile_drag(ui.ctx(), part, colour);
        }
    }

    /// "Only parts made in Red", and what it leaves in that the colour list
    /// says nothing about.
    fn made_in_toggle(&mut self, ui: &mut egui::Ui, searching: bool, unknown: usize) {
        let colour = self.catalog.color_name(self.filter_colour(searching)).to_owned();
        let label = tf("Only parts made in {colour}", &[("colour", &colour)]);
        let known = self.catalog.has_availability();
        let mut on = self.settings.parts.only_made_in && known;
        let response = ui
            .add_enabled_ui(known, |ui| kit::checkbox(ui, &mut on, label))
            .inner;
        let response = if known {
            response.tip(t("By the colour list: the colour in hand, or the one the search names. A part the list says nothing about stays, marked."))
        } else {
            response.disabled_tip(t("Needs the colour list (Rebrickable's catalogue), and none is installed."))
        };
        if known && on != self.settings.parts.only_made_in {
            self.settings.parts.only_made_in = on;
        }
        if on && unknown > 0 {
            parts::notice(
                ui,
                &plural(
                    unknown,
                    "{n} part has no colour data and is shown, marked.",
                    "{n} parts have no colour data and are shown, marked.",
                ),
                false,
            );
        }
    }

    // -- dragging a part into the viewport -----------------------------------

    /// A drag began on a tile: the part is in hand, as a click would arm it,
    /// until it is let go — over the model it is placed, anywhere else it is
    /// put back, and either way what was in hand before comes back.
    fn start_tile_drag(&mut self, ctx: &egui::Context, part: PartId, colour: Option<u16>) {
        let before = self.tile_drag.map_or(
            TileDrag { part, tool: self.tool, active_part: self.active_part, active_color: self.active_color },
            |d| TileDrag { part, ..d },
        );
        self.tile_drag = Some(before);
        egui::DragAndDrop::set_payload(ctx, DraggedPart(part));
        self.active_part = part;
        match colour {
            Some(c) => self.active_color = c,
            None => self.follow_usual_colour(),
        }
        self.tool = Tool::Place;
        self.status = tf("Drag {part} onto the model to place it. Esc puts it back.", &[("part", &self.catalog.designation(part))]);
    }

    /// Where the pointer is while a tile is dragged over the viewport —
    /// egui gives a drag's hover to the tile, so the viewport asks itself.
    pub(super) fn tile_drag_pointer(&self, viewport: &egui::Response) -> Option<egui::Pos2> {
        self.tile_drag?;
        if !viewport.contains_pointer() {
            return None;
        }
        viewport.ctx.input(|i| i.pointer.hover_pos())
    }

    /// One frame of a tile being dragged: the ghost beside the pointer over
    /// the dock, the place on release over the model, the way back
    /// otherwise. Returns whether the drag owned the pointer this frame.
    pub(super) fn tile_drag_frame(
        &mut self,
        ui: &egui::Ui,
        viewport: &egui::Response,
        rect: egui::Rect,
        aspect: f32,
    ) -> bool {
        let Some(drag) = self.tile_drag else { return false };
        let ctx = ui.ctx();
        let carried = egui::DragAndDrop::payload::<DraggedPart>(ctx).is_some_and(|p| p.0 == drag.part);
        let released = ctx.input(|i| i.pointer.any_released());
        let over = self.tile_drag_pointer(viewport);
        if carried && !released {
            if over.is_none()
                && let Some(at) = ctx.input(|i| i.pointer.hover_pos())
            {
                parts::drag_ghost(ctx, at, self.thumbnails.get(drag.part));
            }
            return true;
        }
        if let (true, Some(at)) = (carried && released, over) {
            egui::DragAndDrop::clear_payload(ctx);
            let before = self.workspace.model().len();
            self.act_at(at, rect, aspect, crate::selection::SelectMode::Replace);
            let placed = self.workspace.model().len() > before;
            let status = self.status.clone();
            self.end_tile_drag(drag);
            if placed {
                self.settings.palettes.used(self.catalog.designation(drag.part));
            }
            self.status = status;
        } else {
            self.end_tile_drag(drag);
            // Esc, or let go anywhere but the model.
            self.status = tf("{part} put back: let go over the model to place it.", &[("part", &self.catalog.designation(drag.part))]);
        }
        true
    }

    fn end_tile_drag(&mut self, drag: TileDrag) {
        self.tile_drag = None;
        self.tool = drag.tool;
        self.active_part = drag.active_part;
        self.active_color = drag.active_color;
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

    // -- the AI's part of the browser -----------------------------------------

    /// "Find by photo", under the list's caption. Always there: with Online
    /// AI off it explains itself instead of sending anything.
    fn photo_entry(&mut self, ui: &mut egui::Ui) {
        // Not greyed while a photo is being worked on: asking again just
        // brings that step back (`ai_find_by_photo`).
        let response = ui.add(ultima_egui::Button::new(t("Find by photo")).ghost().size(ultima_egui::Size::Sm).leading_icon(ultima_egui::icons::CAMERA));
        if response.on_hover_text(t("Describe a part from a photo with the AI, then find it in the library")).clicked() {
            self.run(super::command::Command::FindByPhoto);
        }
    }

    /// The parts a photograph may show, and why each is there: which step
    /// named it, not how sure a model says it is.
    fn photo_items(&mut self) -> (Vec<PartId>, Vec<String>) {
        use super::ai::Checked;
        use litor_ai::verify::Agreement;
        let Some(matches) = self.ai.matches.as_ref() else { return (Vec::new(), Vec::new()) };
        let checked = matches!(matches.checked, Checked::Done { .. } | Checked::NoneFit { .. });
        let mut items = Vec::new();
        let mut why = Vec::new();
        for m in &matches.list {
            items.push(m.part);
            let what = m.described.as_ref().map_or(String::new(), |d| d.description.clone());
            let reason = m.reason.clone().unwrap_or_default();
            why.push(match (m.agreement, reason.is_empty()) {
                (Agreement::Both, true) => tf("Description and picture agree · {what}", &[("what", &what)]),
                (Agreement::Both, false) => tf("Description and picture agree · {what} — {reason}", &[("what", &what), ("reason", &reason)]),
                (Agreement::PictureOnly, true) => t("Picked from the pictures only").into(),
                (Agreement::PictureOnly, false) => tf("Picked from the pictures only · {reason}", &[("reason", &reason)]),
                (Agreement::DescriptionOnly, _) if checked => tf("Described only, not picked from the pictures · {what}", &[("what", &what)]),
                (Agreement::DescriptionOnly, _) => tf("Described by the AI, not checked against pictures · {what}", &[("what", &what)]),
            });
        }
        (items, why)
    }

    /// Over the photograph's matches: where they come from, how far to trust
    /// them, and the way out.
    fn photo_heading(&mut self, ui: &mut egui::Ui) {
        let Some(matches) = self.ai.matches.as_ref() else { return };
        if parts::similar_heading(ui, t("Possible matches from your photo")) {
            self.ai.matches = None;
            return;
        }
        use super::ai::Checked;
        use litor_ai::verify::Agreement;
        // Never "sure": at best two steps agree, and that is said as that.
        let agreed = matches.list.first().is_some_and(|m| m.agreement == Agreement::Both);
        if agreed {
            parts::notice(ui, t("Both steps named the first part. Still check the studs, holes and size yourself."), false);
        } else {
            parts::notice(ui, t("Not sure — check the studs, holes and size yourself."), true);
        }
        match &matches.checked {
            Checked::Done { seen } if !seen.is_empty() => parts::notice(ui, &tf("The picture check says it saw: {seen}", &[("seen", seen)]), false),
            Checked::NoneFit { seen } => {
                parts::notice(ui, t("The picture check found none of the pictured parts to be the same. The list below is from the description."), true);
                if !seen.is_empty() {
                    parts::notice(ui, &tf("The picture check says it saw: {seen}", &[("seen", seen)]), false);
                }
            }
            Checked::Failed(why) => parts::notice(ui, &tf("The picture check did not happen: {why} The list below is from the description only.", &[("why", why)]), true),
            Checked::NotOffered(Some(why)) => parts::notice(ui, &tf("No picture check: {why}", &[("why", why)]), true),
            Checked::Skipped => parts::notice(ui, t("You skipped the picture check; this list is from the description only."), false),
            Checked::NotOffered(None) | Checked::Done { .. } => {}
        }
        if !matches.caveats.is_empty() {
            let mut said: Vec<&str> = matches.caveats.iter().map(|c| t(c.label())).collect();
            said.dedup();
            parts::notice(ui, &tf("The AI says: {caveats}.", &[("caveats", &said.join("; "))]), true);
        }
        if matches.unmatched > 0 {
            parts::notice(
                ui,
                &plural(
                    matches.unmatched,
                    "{n} description matched no part in the library.",
                    "{n} descriptions matched no part in the library.",
                ),
                false,
            );
        }
        parts::notice(ui, t("The AI only describes the photo and picks from pictures; each part below is one the library has. Nothing is placed for you."), false);
        let mut none = false;
        ui.horizontal(|ui| {
            none = kit::button(ui, t("None of these")).clicked();
            if kit::button(ui, t("Try another photo…")).clicked() {
                self.run(super::command::Command::FindByPhoto);
            }
        });
        if none {
            self.ai.matches = None;
        }
        ui.add_space(theme::space::XS);
    }

    /// What follows a search the local finder did not fully take in: the
    /// AI's rephrasing beside what was typed, or the way to ask for one.
    fn rephrase_offer(&mut self, ui: &mut egui::Ui) {
        use super::ai::Rephrase;
        let typed = self.search.trim().to_owned();
        if let Some(r) = self.standing_rewrite() {
            let text = tf("The AI read it as: {query}", &[("query", &r.query)]);
            parts::notice(ui, &text, false);
            if kit::small_button(ui, t("Use my words")).clicked() {
                self.ai.rewritten = None;
            }
            return;
        }
        let waiting = matches!(self.ai.rephrase, Rephrase::Waiting { .. });
        if waiting {
            ui.horizontal(|ui| {
                ui.add(egui::Spinner::new());
                theme::label(ui, t("Asking the AI…"));
            });
        }
        if let Rephrase::Failed { original, error } = &self.ai.rephrase
            && *original == typed
        {
            parts::notice(ui, &super::ai::error_text(error), true);
        }
        if !waiting && litor_ai::parts::local_search_stumbled(&self.found) {
            let response = ui.add(ultima_egui::Button::new(t("Ask the AI to rephrase")).ghost().size(ultima_egui::Size::Sm).leading_icon(ultima_egui::icons::SPARKLES));
            if response.on_hover_text(t("Sends only the words you typed to Google Gemini, then searches the library with its answer")).clicked() {
                self.ai_rephrase();
            }
        }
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
                Suggestion::InGroup { node, .. } => self.settings.parts.scope = node.key(),
                Suggestion::EveryCategory { .. } => self.settings.parts.scope.clear(),
            }
        }
        self.rephrase_offer(ui);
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
    ///
    /// Held to a colour, and in the order chosen; the last number is how
    /// many the colour list says nothing about.
    fn source_items(&mut self, ctx: &egui::Context, source: Source) -> (Vec<PartId>, Option<usize>, usize) {
        let (mut ids, total) = self.source_list(ctx, source);
        if source == Source::Library {
            return (ids, total, self.results_unknown);
        }
        let unknown = match self.held_to_colour() {
            Some(colour) => self.catalog.keep_made_in(&mut ids, |p| *p, colour),
            None => 0,
        };
        self.catalog.sort_parts(&mut ids, |p| *p, self.settings.parts.sort);
        (ids, total, unknown)
    }

    fn source_list(&mut self, ctx: &egui::Context, source: Source) -> (Vec<PartId>, Option<usize>) {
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

    /// The one select: All parts (everywhere, or in a place in the tree),
    /// Favorites, Recent, Collection, the named palettes — and the tree.
    fn source_select(&mut self, ui: &mut egui::Ui) {
        let source = match self.build_draft.source {
            Source::Palette(at) if at >= self.settings.palettes.custom.len() => Source::Library,
            s => s,
        };
        self.build_draft.source = source;
        let scope = self.scope();
        let current = match source {
            Source::Library => match scope {
                None => Source::Library.label().to_owned(),
                Some(Node::Group(g)) => format!("{} · {}", Source::Library.label(), node_label(Node::Group(g))),
                Some(Node::Leaf(l)) => format!("{} · {}", node_label(Node::Group(l.group())), node_label(Node::Leaf(l))),
            },
            Source::Palette(at) => self.settings.palettes.custom[at].name.clone(),
            s => s.label().to_owned(),
        };

        let count = |n: usize| Some(thousands(n as u64));
        let p = &self.settings.palettes;
        let mut entries = vec![
            MenuEntry::Item {
                value: SourcePick::AllParts,
                label: Source::Library.label().to_owned(),
                count: count(self.catalog.len()),
                on: source == Source::Library && scope.is_none(),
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

        let nodes = category_nodes(&self.catalog);
        let mut selected = scope.filter(|_| source == Source::Library).map(|n| n.key());
        let mut expanded = self.settings.parts.open_groups.clone();
        let tree = parts::CategoryTree {
            heading: t("Categories"),
            nodes: &nodes,
            selected: &mut selected,
            expanded: &mut expanded,
        };
        let picked = parts::source_select_with(ui, "litor.parts.source", &current, &entries, Some(tree));
        if expanded != self.settings.parts.open_groups {
            self.settings.parts.open_groups = expanded;
        }
        match picked {
            Some(parts::Picked::Entry(SourcePick::Source(s))) => {
                self.build_draft.source = s;
                if let Source::Palette(at) = s {
                    self.build_draft.palette = at;
                }
            }
            Some(parts::Picked::Entry(SourcePick::AllParts)) => {
                self.build_draft.source = Source::Library;
                self.settings.parts.scope.clear();
            }
            Some(parts::Picked::Node(key)) => {
                self.build_draft.source = Source::Library;
                self.similar = None;
                self.settings.parts.scope = key;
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
        if parts::colour_heading(ui, &active, self.colour_held && self.settings.parts.usual_colour) {
            self.use_usual_colours();
        }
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

/// The tree the select shows: each group with its count, and its leaves
/// under it when it has more than one. A place with nothing in it is left
/// out.
pub(crate) fn category_nodes(catalog: &litor_parts::Catalog) -> Vec<ultima_egui::TreeNode> {
    let counts = catalog.tree_counts();
    let mut out = Vec::new();
    for group in Group::ALL {
        let total = counts.group(*group);
        if total == 0 {
            continue;
        }
        let node = Node::Group(*group);
        let mut row = ultima_egui::TreeNode::new(node.key(), node_label(node)).count(total as u32);
        let leaves: Vec<_> = group.leaves().filter(|l| counts.leaf(*l) > 0).collect();
        if group.leaves().count() > 1 {
            for leaf in leaves {
                let node = Node::Leaf(leaf);
                row = row.child(
                    ultima_egui::TreeNode::new(node.key(), node_label(node))
                        .count(counts.leaf(leaf) as u32)
                        .icon(ultima_egui::icons::BOX),
                );
            }
        } else {
            row = row.icon(ultima_egui::icons::BOX);
        }
        out.push(row);
    }
    out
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

#[cfg(test)]
mod tests {
    use litor_parts::taxonomy::{Group, Leaf};

    use crate::i18n::{Lang, has};

    #[test]
    fn every_place_in_the_tree_has_korean() {
        // The names are litor_parts', shown through t(): nothing else checks
        // a key that is not a literal at the call.
        for name in Group::ALL.iter().map(|g| g.name()).chain(Leaf::ALL.iter().map(|l| l.name())) {
            assert!(has(Lang::Ko, name), "{name:?} has no Korean");
        }
    }
}
