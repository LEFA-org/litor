//! The parts list window (LITOR-12-13): the model's parts, a line per part
//! and colour, sortable, groupable and searchable, with what each line costs
//! by BrickLink's stock average and how much of the list is priced.
//!
//! A click on a line selects those parts in the model and frames them.
//!
//! **Prices are fetched only when the button is pressed**, for the lines the
//! button names, through the one BrickLink queue (`bricklink.rs`) that the
//! colour picker shares, so the quiet period and the cache are shared too.
//! What is shown without a click is what the cache already holds, with its
//! date. Only part numbers and colour numbers ever go out.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use litor_build::bom::{self, Bom, Scope};
use litor_build::cost::{self, LineQuote, PriceTable, Totals, Why};
use litor_model::PartInstanceId;
use litor_parts::taxonomy::Leaf;

use super::bricklink::{BrickLink, Need, Refused, Stopped};
use super::command::Command;
use super::{LitorApp, Tab};
use crate::i18n::{t, tf};
use crate::ui::parts_list::{self as view, Action, Buttons, Column, Footer, Group, HeaderView, Item, PriceShown, RowView, Sort, WebBar, WebShown};

/// What a line is, besides its BOM numbers.
struct Line {
    /// The parts of the line, by the step they are in (`None`: not in a step,
    /// or not placed at all).
    ids_by_step: BTreeMap<Option<usize>, Vec<PartInstanceId>>,
    leaf: Leaf,
    rgb: [u8; 3],
    alpha: u8,
}

/// The list as it was worked out for one state of the model and the prices.
pub(super) struct Built {
    model_revision: u64,
    price_revision: u64,
    currency: String,
    bom: Bom,
    quotes: Vec<LineQuote>,
    table: PriceTable,
    lines: Vec<Line>,
    now: u64,
}

/// What is on screen for one state of the search, grouping and sort.
struct Shown {
    /// The model, the prices, the currency, the search, the grouping, the
    /// sort and the web check (its generation, how it stands, the filter).
    key: (u64, u64, String, String, Group, Sort, (u64, u8, bool)),
    items: Vec<Item>,
    /// Lines the web check marks as a problem, before the filter.
    problems: usize,
    /// Row key to the parts it selects.
    ids: HashMap<String, Vec<PartInstanceId>>,
    /// Row key to the BOM line it is of.
    line_of: HashMap<String, usize>,
}

/// The window's state.
#[derive(Default)]
pub struct PartsList {
    pub open: bool,
    query: String,
    group: Group,
    sort: Sort,
    picked: BTreeSet<String>,
    /// The web check: asked for on a press, kept for the session.
    pub(super) web: super::part_checks::Web,
    built: Option<Built>,
    shown: Option<Shown>,
    note: Option<(String, bool)>,
    /// A generation, bumped when what is shown has to be worked out again.
    stamp: u64,
}

impl LitorApp {
    pub(super) fn open_parts_list(&mut self) {
        self.tab = Tab::Build;
        self.parts_list.open = true;
    }

    pub(super) fn price_currency(&self) -> String {
        cost::clean_currency(&self.settings.parts.price_currency)
    }

    /// Work the list out again when the model, the prices or the currency
    /// changed.
    fn parts_list_build(&mut self) {
        let currency = self.price_currency();
        let revision = self.workspace.revision();
        let prices = self.bricklink.price_revision();
        if self.parts_list.built.as_ref().is_some_and(|b| b.model_revision == revision && b.price_revision == prices && b.currency == currency) {
            return;
        }
        let model = self.workspace.model();
        let list = bom::bom(model, &self.catalog, &self.missing_parts, Scope::All, &[], None).unwrap_or_default();
        let table: PriceTable = self.bricklink.price_table(&currency);
        let quotes = cost::quote_all(&list, &table);

        // The model's parts, by the line they are of.
        let mut by_line: HashMap<(String, u16), Vec<(PartInstanceId, Option<usize>, Leaf)>> = HashMap::new();
        for inst in model.iter() {
            let key = (bom::part_number(self.catalog.designation(inst.part)), inst.color);
            by_line.entry(key).or_default().push((inst.id, model.part_step_index(inst), self.catalog.leaf(inst.part)));
        }
        let lines = list
            .lines
            .iter()
            .map(|l| {
                let found = by_line.get(&(l.part.clone(), l.color));
                let mut ids_by_step: BTreeMap<Option<usize>, Vec<PartInstanceId>> = BTreeMap::new();
                let mut leaf = Leaf::Other;
                if let Some(found) = found.filter(|_| !matches!(l.origin, bom::Origin::Flexible)) {
                    for (id, step, of) in found {
                        ids_by_step.entry(*step).or_default().push(*id);
                        leaf = *of;
                    }
                }
                let colour = self.catalog.color(l.color);
                Line { ids_by_step, leaf, rgb: colour.rgb, alpha: colour.alpha }
            })
            .collect();
        let was_picked = std::mem::take(&mut self.parts_list.picked);
        self.parts_list.built = Some(Built { model_revision: revision, price_revision: prices, currency, bom: list, quotes, table, lines, now: BrickLink::now() });
        self.parts_list.picked = was_picked;
        self.parts_list.stamp += 1;
    }

    /// The Why of a line's missing price, in words.
    fn why_words(why: Why) -> &'static str {
        match why {
            Why::NotLibraryPart => t("Not a library part, so it has no BrickLink part number"),
            Why::PartNumberUnsettled => t("The BrickLink part number is not settled for this part, so it is left unpriced rather than risk pricing another part"),
            Why::NoBrickLinkColour => t("This colour has no BrickLink colour number"),
            Why::NotSold => t("BrickLink does not sell this part in this colour, or has no such part"),
        }
    }

    fn age_words(at: u64, now: u64) -> String {
        let days = now.saturating_sub(at) / 86_400;
        match days {
            0 => t("today").to_owned(),
            1 => t("yesterday").to_owned(),
            n => tf("{n} days ago", &[("n", &n)]),
        }
    }

    /// One row's price, in words and as a tooltip.
    fn price_of_row(&self, built: &Built, line: usize, qty: u32) -> (PriceShown, String) {
        let currency = &built.currency;
        match &built.quotes[line] {
            LineQuote::Priced { unit, at, price, .. } => {
                let old = cost::is_stale(*at, built.now);
                let mut tip = vec![
                    t("BrickLink, stock average, new").to_owned(),
                    tf("{unit} each, fetched {date} ({age})", &[("unit", &cost::money(*unit, currency)), ("date", &cost::date(*at)), ("age", &Self::age_words(*at, built.now))]),
                    tf(
                        "{lots} lots on sale, from {low} to {high}",
                        &[("lots", &price.lots), ("low", &cost::money(price.min, currency)), ("high", &cost::money(price.max, currency))],
                    ),
                    t("An average of what is asked now, not a quote. Shipping and fees are not included.").to_owned(),
                ];
                if old {
                    tip.push(t("More than a week old: Refresh old prices asks again.").to_owned());
                }
                (
                    PriceShown::Priced { unit: cost::money(*unit, currency), total: cost::money(unit * f64::from(qty), currency), old },
                    tip.join("\n"),
                )
            }
            LineQuote::NoPrice(why) => (PriceShown::No(Self::why_words(*why).to_owned()), Self::why_words(*why).to_owned()),
            LineQuote::NotAsked => (PriceShown::NotAsked, t("Not priced yet. Get prices asks BrickLink once and keeps the answer.").to_owned()),
        }
    }

    /// The rows and headings on screen, for the search, grouping and sort.
    pub(super) fn parts_list_show(&mut self) {
        self.parts_list_build();
        let Some(built) = &self.parts_list.built else { return };
        let basis = self.web_basis();
        let only_problems = self.parts_list.web.only_problems && basis.applies().is_some();
        let web_key = (self.parts_list.web.stamp(), basis.code(), only_problems);
        let key = (built.model_revision, built.price_revision, built.currency.clone(), self.parts_list.query.clone(), self.parts_list.group, self.parts_list.sort, web_key);
        if self.parts_list.shown.as_ref().is_some_and(|s| s.key == key && self.parts_list.stamp == 0) {
            return;
        }
        // What the web check says of each line, when there is one to show.
        let index = basis.applies().map(litor_build::part_checks::Index::new);
        let webs: Vec<(WebShown, String)> = built.bom.lines.iter().map(|l| self.web_row(&basis, index.as_ref(), l)).collect();
        let is_problem = |line: usize| matches!(&webs[line].0, WebShown::Checked { status, .. } if status.is_problem());
        let problems = (0..webs.len()).filter(|i| is_problem(*i)).count();
        let step_name = |n: Option<usize>| match n {
            Some(n) => tf("Step {n}", &[("n", &(n + 1))]),
            None => t("Not in a step").to_owned(),
        };
        // One entry per line, or per line and step when grouped by step.
        struct Entry {
            line: usize,
            step: Option<Option<usize>>,
            qty: u32,
            ids: Vec<PartInstanceId>,
        }
        let group = self.parts_list.group;
        let mut entries: Vec<Entry> = Vec::new();
        for (i, (l, extra)) in built.bom.lines.iter().zip(&built.lines).enumerate() {
            if group == Group::Step && !extra.ids_by_step.is_empty() {
                for (step, ids) in &extra.ids_by_step {
                    entries.push(Entry { line: i, step: Some(*step), qty: ids.len() as u32, ids: ids.clone() });
                }
            } else {
                let ids: Vec<PartInstanceId> = extra.ids_by_step.values().flatten().copied().collect();
                entries.push(Entry { line: i, step: group.eq(&Group::Step).then_some(None), qty: l.qty, ids });
            }
        }
        // Search: every word must be somewhere in the line.
        let terms: Vec<String> = self.parts_list.query.split_whitespace().map(str::to_lowercase).collect();
        if !terms.is_empty() {
            entries.retain(|e| {
                let l = &built.bom.lines[e.line];
                let hay = format!("{} {} {} {} {}", l.part, l.description, l.color_name, l.color, t(built.lines[e.line].leaf.name())).to_lowercase();
                terms.iter().all(|w| hay.contains(w.as_str()))
            });
        }
        if only_problems {
            entries.retain(|e| is_problem(e.line));
        }
        let unit_of = |line: usize| match built.quotes[line] {
            LineQuote::Priced { unit, .. } => Some(unit),
            _ => None,
        };
        let sort = self.parts_list.sort;
        entries.sort_by(|a, b| {
            let (la, lb) = (&built.bom.lines[a.line], &built.bom.lines[b.line]);
            let main = match sort.column {
                Column::Part => natural(&la.part).cmp(&natural(&lb.part)),
                Column::Colour => la.color_name.cmp(&lb.color_name).then(la.color.cmp(&lb.color)),
                Column::Qty => a.qty.cmp(&b.qty),
                Column::Unit => compare_prices(unit_of(a.line), unit_of(b.line), sort.ascending),
                Column::Total => compare_prices(unit_of(a.line).map(|u| u * f64::from(a.qty)), unit_of(b.line).map(|u| u * f64::from(b.qty)), sort.ascending),
            };
            let main = if matches!(sort.column, Column::Unit | Column::Total) || sort.ascending { main } else { main.reverse() };
            main.then(natural(&la.part).cmp(&natural(&lb.part))).then(la.color.cmp(&lb.color)).then(a.step.cmp(&b.step))
        });

        // Group.
        let group_of = |e: &Entry| -> (u32, String) {
            let l = &built.bom.lines[e.line];
            match group {
                Group::None => (0, String::new()),
                Group::Category => (0, t(built.lines[e.line].leaf.name()).to_owned()),
                Group::Colour => (u32::from(l.color), l.color_name.clone()),
                Group::Step => (e.step.flatten().map_or(u32::MAX, |n| n as u32), step_name(e.step.flatten())),
                Group::Price => match &built.quotes[e.line] {
                    LineQuote::Priced { at, .. } if !cost::is_stale(*at, built.now) => (0, t("Priced").to_owned()),
                    LineQuote::Priced { .. } => (1, t("Priced, more than a week old").to_owned()),
                    LineQuote::NoPrice(_) => (2, t("No price").to_owned()),
                    LineQuote::NotAsked => (3, t("Not asked yet").to_owned()),
                },
            }
        };
        let mut groups: Vec<((u32, String), Vec<&Entry>)> = Vec::new();
        for e in &entries {
            let g = group_of(e);
            match groups.iter_mut().find(|(k, _)| *k == g) {
                Some((_, rows)) => rows.push(e),
                None => groups.push((g, vec![e])),
            }
        }
        if group != Group::None {
            groups.sort_by(|a, b| a.0.0.cmp(&b.0.0).then_with(|| a.0.1.cmp(&b.0.1)));
        }

        let mut items = Vec::new();
        let mut ids: HashMap<String, Vec<PartInstanceId>> = HashMap::new();
        let mut line_of: HashMap<String, usize> = HashMap::new();
        for ((_, title), rows) in &groups {
            if group != Group::None {
                let parts: u64 = rows.iter().map(|e| u64::from(e.qty)).sum();
                let priced = rows.iter().filter(|e| built.quotes[e.line].is_priced()).count();
                let sum: f64 = rows.iter().filter_map(|e| unit_of(e.line).map(|u| u * f64::from(e.qty))).sum();
                let mut detail = vec![plural_lines(rows.len()), tf("{n} parts", &[("n", &parts)])];
                if priced > 0 {
                    detail.push(if priced == rows.len() {
                        cost::money(sum, &built.currency)
                    } else {
                        tf("{sum} ({priced} of {lines} priced)", &[("sum", &cost::money(sum, &built.currency)), ("priced", &priced), ("lines", &rows.len())])
                    });
                }
                items.push(Item::Header(HeaderView { title: title.clone(), detail: detail.join(" \u{b7} ") }));
            }
            for e in rows {
                let l = &built.bom.lines[e.line];
                let extra = &built.lines[e.line];
                let key = match e.step {
                    Some(step) => format!("{}|{}|s{}", l.part, l.color, step.map_or(-1, |n| n as i64)),
                    None => format!("{}|{}", l.part, l.color),
                };
                let (price, price_tip) = self.price_of_row(built, e.line, e.qty);
                ids.insert(key.clone(), e.ids.clone());
                line_of.insert(key.clone(), e.line);
                let name = match l.origin {
                    bom::Origin::Missing => t("Not in the parts library").to_owned(),
                    _ => l.description.clone(),
                };
                items.push(Item::Row(RowView {
                    key,
                    part: l.part.clone(),
                    name,
                    colour: l.color_name.clone(),
                    rgb: extra.rgb,
                    alpha: extra.alpha,
                    qty: e.qty,
                    price,
                    price_tip,
                    web: webs[e.line].0.clone(),
                    web_tip: webs[e.line].1.clone(),
                    can_select: !e.ids.is_empty(),
                }));
            }
        }
        self.parts_list.shown = Some(Shown { key, items, problems, ids, line_of });
        self.parts_list.stamp = 0;
    }

    /// What the list adds up to.
    pub(super) fn parts_list_footer(&self, built: &Built) -> Footer {
        let totals: Totals = cost::totals(&built.bom.lines, &built.quotes);
        let currency = &built.currency;
        let coverage = tf("{priced} of {lines} lines priced", &[("priced", &totals.priced), ("lines", &totals.lines)]);
        let sum = if totals.lines == 0 {
            String::new()
        } else if totals.priced == 0 {
            t("No prices yet").to_owned()
        } else if totals.complete() {
            tf("Total: {sum}", &[("sum", &cost::money(totals.sum, currency))])
        } else {
            tf("Sum of the priced lines: {sum}", &[("sum", &cost::money(totals.sum, currency))])
        };
        let mut left = Vec::new();
        if totals.no_price > 0 {
            left.push(plural_n(totals.no_price, "{n} line has no price: BrickLink does not sell it in that colour, or its part number is not settled.", "{n} lines have no price: BrickLink does not sell them in that colour, or their part numbers are not settled."));
        }
        if totals.not_asked > 0 {
            left.push(plural_n(totals.not_asked, "{n} line has not been asked yet.", "{n} lines have not been asked yet."));
        }
        let dates = match (totals.oldest, totals.newest) {
            (Some(a), Some(b)) if a == b => tf("fetched {date}", &[("date", &cost::date(a))]),
            (Some(a), Some(b)) => tf("fetched {from} to {to}", &[("from", &cost::date(a)), ("to", &cost::date(b))]),
            _ => t("nothing fetched yet").to_owned(),
        };
        Footer {
            coverage,
            sum,
            partial: totals.priced > 0 && !totals.complete(),
            left_out: left.join(" "),
            source: format!("{} \u{b7} {currency} \u{b7} {dates}", t("BrickLink, stock average, new")),
            limits: t("The price is BrickLink's stock average for a new part, not a quote. Whether the parts are in stock is not checked beyond what BrickLink lists, and shipping and fees are not included.").to_owned(),
        }
    }

    /// The keys a price button would ask for, each once.
    fn parts_list_wanted(&mut self, which: view::Action) -> Vec<cost::Key> {
        let Some(built) = &self.parts_list.built else { return Vec::new() };
        let mut keys: Vec<cost::Key> = Vec::new();
        let picked_lines: BTreeSet<usize> = self
            .parts_list
            .shown
            .as_ref()
            .map(|s| self.parts_list.picked.iter().filter_map(|k| s.line_of.get(k).copied()).collect())
            .unwrap_or_default();
        for (i, line) in built.bom.lines.iter().enumerate() {
            let Ok(key) = cost::key_of(line) else { continue };
            let age = match (built.quotes[i], built.table.get(&key).map(litor_build::cost::Entry::at)) {
                (LineQuote::NotAsked, _) => Need::Missing,
                (_, Some(at)) if cost::is_stale(at, built.now) => Need::Stale,
                _ => Need::Fresh,
            };
            let take = match which {
                Action::GetMissing => age == Need::Missing,
                Action::GetOld => age == Need::Stale,
                Action::GetPicked => picked_lines.contains(&i) && age != Need::Fresh,
                _ => false,
            };
            if take && !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }

    pub(super) fn parts_list_buttons(&mut self) -> Buttons {
        let missing = self.parts_list_wanted(Action::GetMissing).len();
        let old = self.parts_list_wanted(Action::GetOld).len();
        let picked_to_get = self.parts_list_wanted(Action::GetPicked).len();
        let progress = self.bricklink.progress();
        let blocked = if !self.bricklink.is_on() {
            Some(t("BrickLink is off: set its address in Preferences > Parts & Colors.").to_owned())
        } else {
            self.bricklink.quiet_left().map(|left| tf("BrickLink did not answer a moment ago, so nothing more is asked for {m} min.", &[("m", &(left.as_secs() / 60 + 1))]))
        };
        Buttons {
            missing,
            picked_to_get,
            picked: self.parts_list.picked.len(),
            old,
            running: progress.running().then_some((progress.done, progress.total)),
            blocked,
            can_find_cheaper: self.parts_list.built.as_ref().is_some_and(|b| b.quotes.iter().any(LineQuote::is_priced)),
        }
    }

    /// The line under the buttons: what a batch did, from where it stands.
    fn parts_list_note(&self) -> Option<(String, bool)> {
        let p = self.bricklink.progress();
        if p.total == 0 {
            return self.parts_list.note.clone();
        }
        match p.stopped {
            Some(Stopped::Unreachable) => Some((
                tf("BrickLink did not answer after {n} of {total}. It is left alone for a few minutes; what came back is kept.", &[("n", &p.done), ("total", &p.total)]),
                true,
            )),
            Some(Stopped::Cancelled) => Some((tf("Stopped after {n}. What came back is kept.", &[("n", &p.done)]), false)),
            None if p.running() => None,
            None => Some((tf("Got {n} prices from BrickLink.", &[("n", &p.done)]), false)),
        }
    }

    /// Select what a click on a row names, and frame it.
    fn parts_list_click(&mut self, key: &str, many: bool) {
        if !many {
            let only = self.parts_list.picked.len() == 1 && self.parts_list.picked.contains(key);
            self.parts_list.picked.clear();
            if !only {
                self.parts_list.picked.insert(key.to_owned());
            }
        } else if !self.parts_list.picked.remove(key) {
            self.parts_list.picked.insert(key.to_owned());
        }
        let Some(shown) = &self.parts_list.shown else { return };
        let mut ids: Vec<PartInstanceId> = self.parts_list.picked.iter().filter_map(|k| shown.ids.get(k)).flatten().copied().collect();
        ids.retain(|id| self.workspace.model().get(*id).is_some());
        ids.sort_unstable();
        ids.dedup();
        self.selection.clear();
        if ids.is_empty() {
            if !self.parts_list.picked.is_empty() {
                self.parts_list.note = Some((t("These are not placed in the model, so there is nothing to select.").to_owned(), false));
            }
            return;
        }
        self.parts_list.note = None;
        self.selection.extend(ids);
        if !many {
            self.run(Command::FrameSelection);
        }
    }

    pub(super) fn parts_list_fetch(&mut self, which: Action) {
        let keys = self.parts_list_wanted(which);
        let currency = self.price_currency();
        if keys.is_empty() {
            return;
        }
        match self.bricklink.fetch_prices(&keys, &currency) {
            Ok(n) => self.parts_list.note = Some((plural_n(n, "Asking BrickLink for {n} price…", "Asking BrickLink for {n} prices…"), false)),
            Err(Refused::Off) => self.parts_list.note = Some((t("BrickLink is off: set its address in Preferences > Parts & Colors.").to_owned(), true)),
            Err(Refused::Quiet(left)) => {
                self.parts_list.note =
                    Some((tf("BrickLink did not answer a moment ago, so nothing more is asked for {m} min.", &[("m", &(left.as_secs() / 60 + 1))]), true));
            }
        }
    }

    /// The list with its prices, as the CSV a spreadsheet reads.
    pub(super) fn parts_list_csv(&mut self) -> Option<String> {
        self.parts_list_build();
        let built = self.parts_list.built.as_ref()?;
        Some(cost::to_csv_priced(&built.bom, &built.quotes, &built.currency))
    }

    fn parts_list_export(&mut self) {
        let Some(text) = self.parts_list_csv() else { return };
        let Some(path) = rfd::FileDialog::new().set_file_name("parts-and-prices.csv").add_filter("CSV", &["csv"]).save_file() else { return };
        self.parts_list.note = Some(match std::fs::write(&path, text) {
            Ok(()) => (tf("Saved {name}", &[("name", &path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned()))]), false),
            Err(e) => (tf("Could not save: {why}", &[("why", &e.to_string())]), true),
        });
    }

    pub(super) fn parts_list_items(&self) -> Vec<Item> {
        self.parts_list.shown.as_ref().map(|s| s.items.clone()).unwrap_or_default()
    }

    pub(super) fn parts_list_built(&self) -> Option<&Built> {
        self.parts_list.built.as_ref()
    }

    pub(super) fn parts_list_set_view(&mut self, query: &str, group: Group) {
        self.parts_list.query = query.to_owned();
        self.parts_list.group = group;
        self.parts_list.picked.clear();
    }

    /// What a press in the window does.
    pub(super) fn parts_list_act(&mut self, action: Action) {
        match action {
            Action::Sort(column) => {
                let s = &mut self.parts_list.sort;
                if s.column == column {
                    s.ascending = !s.ascending;
                } else {
                    *s = Sort { column, ascending: matches!(column, Column::Part | Column::Colour) };
                }
            }
            Action::Group(g) => {
                self.parts_list.group = g;
                self.parts_list.picked.clear();
            }
            Action::Click { key, many } => self.parts_list_click(&key, many),
            Action::ClearPicked => self.parts_list.picked.clear(),
            Action::GetMissing | Action::GetPicked | Action::GetOld => self.parts_list_fetch(action),
            Action::CancelFetch => self.bricklink.cancel_prices(),
            Action::ExportCsv => self.parts_list_export(),
            Action::FindCheaper => {
                self.open_assistant();
                self.assistant_find_cheaper();
            }
            Action::GetWebChecks => self.web_get(),
            Action::OnlyProblems(on) => {
                self.parts_list.web.only_problems = on;
                self.parts_list.picked.clear();
            }
        }
    }

    /// The web check's controls and header, for what is on screen.
    pub(super) fn parts_list_web_bar(&self) -> WebBar {
        self.web_bar(self.parts_list.shown.as_ref().map_or(0, |s| s.problems))
    }

    pub(super) fn parts_list_window(&mut self, ctx: &egui::Context) {
        // What the web check asked for came back, or a Wanted list's question
        // is up: both go on whether or not this window is open.
        self.web_checks_frame(ctx);
        if !self.parts_list.open {
            return;
        }
        if self.workspace.model().is_empty() && self.missing_parts.is_empty() {
            self.parts_list.open = false;
            return;
        }
        self.parts_list_show();
        let (Some(built), Some(shown)) = (&self.parts_list.built, &self.parts_list.shown) else { return };
        let footer = self.parts_list_footer(built);
        let currency = built.currency.clone();
        let items: Vec<Item> = shown.items.clone();
        let buttons = self.parts_list_buttons();
        let web = self.parts_list_web_bar();
        let note = self.parts_list_note();
        let mut query = std::mem::take(&mut self.parts_list.query);
        let picked = self.parts_list.picked.clone();
        let (group, sort) = (self.parts_list.group, self.parts_list.sort);
        let mut open = true;
        let mut actions = Vec::new();
        let screen = ctx.content_rect();
        egui::Window::new(t("Parts list"))
            .id(egui::Id::unique("litor.parts_list.window"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size(egui::vec2(800.0, (screen.height() - 160.0).clamp(380.0, 640.0)))
            .default_pos(egui::pos2(screen.left() + 80.0, screen.top() + 70.0))
            .show(ctx, |ui| {
                actions = view::panel(
                    ui,
                    view::View { query: &mut query, group, sort, items: &items, selected: &picked, footer: &footer, buttons: &buttons, note: note.as_ref(), currency: &currency, web: &web },
                );
            });
        if query != self.parts_list.query {
            self.parts_list.query = query;
        }
        for action in actions {
            self.parts_list_act(action);
        }
        if !open {
            self.parts_list.open = false;
        }
    }
}

fn plural_lines(n: usize) -> String {
    crate::i18n::plural(n, "{n} line", "{n} lines")
}

fn plural_n(n: usize, one: &'static str, many: &'static str) -> String {
    crate::i18n::plural(n, one, many)
}

/// A part number ordered the way a person reads it: by its leading number,
/// then by what follows.
fn natural(part: &str) -> (u64, String) {
    let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
    let rest = part[digits.len()..].to_owned();
    (digits.parse().unwrap_or(u64::MAX), rest)
}

/// Prices in order, with the lines that have none after the ones that do,
/// whichever way it is sorted.
fn compare_prices(a: Option<f64>, b: Option<f64>, ascending: bool) -> std::cmp::Ordering {
    match (a, b) {
        (Some(a), Some(b)) => {
            let o = a.total_cmp(&b);
            if ascending { o } else { o.reverse() }
        }
        (Some(_), None) => std::cmp::Ordering::Less,
        (None, Some(_)) => std::cmp::Ordering::Greater,
        (None, None) => std::cmp::Ordering::Equal,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn part_numbers_sort_the_way_they_read() {
        let mut parts = vec!["3001", "30", "3023", "3001a", "x1", "4"];
        parts.sort_by_key(|p| natural(p));
        assert_eq!(parts, ["4", "30", "3001", "3001a", "3023", "x1"]);
    }

    #[test]
    fn lines_without_a_price_come_after_the_priced_ones_either_way() {
        use std::cmp::Ordering::*;
        assert_eq!(compare_prices(Some(1.0), Some(2.0), true), Less);
        assert_eq!(compare_prices(Some(1.0), Some(2.0), false), Greater);
        assert_eq!(compare_prices(Some(1.0), None, true), Less);
        assert_eq!(compare_prices(Some(1.0), None, false), Less);
        assert_eq!(compare_prices(None, None, true), Equal);
    }
}
