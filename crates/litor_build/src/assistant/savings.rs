//! Cost optimisation (LITOR-09-15): the lines of the parts list that cost
//! the most, and the parts that could stand in for them for less.
//!
//! **A pure function: prices in, proposals out.** Nothing here fetches a
//! price or knows a shop exists. [`find`] is handed a
//! [`crate::cost::PriceTable`] — whatever the caller has asked for and
//! kept — and works out three things:
//!
//! 1. which lines of the model are priced, and the most expensive few of
//!    them by line total;
//! 2. for each, the parts the Replace engine ([`crate::replace`]) ranks as
//!    standing in for it — every connector kept, a shape near enough — and
//!    which of them the table prices in the same colour;
//! 3. the proposals: a swap for each line where the best priced stand-in is
//!    cheaper, every item checked as any proposal is
//!    ([`super::Proposal::validate`]); and, when asked, the same part in a
//!    commoner colour as a proposal of its own, which changes how the model
//!    looks.
//!
//! What it does not do is guess. A stand-in the table has no price for is
//! **not proposed**; it is listed in [`Found::wanted`], so the caller can
//! ask for exactly those prices (a bounded few per line) and call again. A
//! stand-in BrickLink does not sell in the colour is dropped.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use litor_model::{PartId, PartInstanceId};
use litor_parts::Catalog;

use super::plan::Scope;
use super::proposal::{Change, Look, Proposal, Saving, Topic};
use crate::Workspace;
use crate::cost::{Entry, Key, PriceTable, bricklink_number, key_for};
use crate::replace;

/// How like the old part's box the new part's must be to be offered at all.
/// Below [`SAME_LOOK`] the swap is labelled as changing the shape.
pub const MIN_FIT: f32 = 0.7;
/// At or above this, and in the same category, nothing looks different.
pub const SAME_LOOK: f32 = 0.98;

/// The colours offered as a cheaper colour, commonest first: light and dark
/// bluish grey, black, white.
pub const COMMON_COLOURS: [u16; 4] = [71, 72, 0, 15];

/// How much it asks for.
#[derive(Debug, Clone)]
pub struct Options {
    /// How many of the most expensive priced lines to look at.
    pub top_lines: usize,
    /// How many stand-in parts to price per line.
    pub parts_per_line: usize,
    /// Also look at the same part in a commoner colour.
    pub colours: bool,
    /// How many commoner colours to price per line, when asked.
    pub colours_per_line: usize,
    /// How long the search for stand-ins may take; it returns what it has.
    pub budget: Duration,
}

impl Default for Options {
    fn default() -> Self {
        Self { top_lines: 10, parts_per_line: 3, colours: false, colours_per_line: 2, budget: Duration::from_secs(4) }
    }
}

/// What came of it.
#[derive(Debug, Clone, Default)]
pub struct Found {
    /// The proposals, the biggest saving first. Part swaps come before
    /// colour swaps. Every one has at least one applicable item.
    pub proposals: Vec<Proposal>,
    /// BrickLink part and colour the table has no answer for, among the
    /// stand-ins looked at: what to ask for to see more. At most
    /// `top_lines * (parts_per_line + colours_per_line)`, each once.
    pub wanted: Vec<Key>,
    /// Lines of the scope the table prices.
    pub priced_lines: usize,
    /// All lines of the scope.
    pub lines: usize,
    /// How many of the most expensive were looked at.
    pub looked_at: usize,
    /// What applying every part swap that can be applied saves, in the
    /// table's currency. Colour swaps are not in it: they change the look.
    pub saving: f64,
    /// The search ran out of its time.
    pub timed_out: bool,
}

/// One line of the model: a part in a colour, and the parts that are it.
struct Line {
    part: PartId,
    colour: u16,
    ids: Vec<PartInstanceId>,
    unit: f64,
    at: u64,
}

impl Line {
    fn total(&self) -> f64 {
        self.unit * self.ids.len() as f64
    }
}

/// The most expensive priced lines and the proposals that cut them.
pub fn find(
    workspace: &Workspace,
    catalog: &Catalog,
    scope: &Scope,
    prices: &PriceTable,
    options: &Options,
    cancelled: Option<&dyn Fn() -> bool>,
) -> Found {
    let started = Instant::now();
    let model = workspace.model();
    let mut found = Found::default();

    // The model's lines, as the parts list has them: a part in a colour.
    let chosen: Option<std::collections::HashSet<PartInstanceId>> = match scope {
        Scope::Whole => None,
        Scope::Selection(ids) => Some(ids.iter().copied().collect()),
    };
    let mut groups: HashMap<(PartId, u16), Vec<PartInstanceId>> = HashMap::new();
    for inst in model.iter() {
        if chosen.as_ref().is_none_or(|c| c.contains(&inst.id)) && !catalog.is_carried(inst.part) {
            groups.entry((inst.part, inst.color)).or_default().push(inst.id);
        }
    }
    found.lines = groups.len();
    let mut lines: Vec<Line> = Vec::new();
    for ((part, colour), mut ids) in groups {
        let Some(key) = key_for(catalog, part, colour) else { continue };
        if let Some(Entry::Priced { price, at }) = prices.get(&key) {
            ids.sort_unstable();
            lines.push(Line { part, colour, ids, unit: price.avg, at: *at });
        }
    }
    found.priced_lines = lines.len();
    lines.sort_by(|a, b| b.total().total_cmp(&a.total()).then(a.part.0.cmp(&b.part.0)).then(a.colour.cmp(&b.colour)));
    lines.truncate(options.top_lines);
    found.looked_at = lines.len();

    let mut parts: Vec<(f64, Proposal)> = Vec::new();
    let mut colours: Vec<(f64, Proposal)> = Vec::new();
    let mut wanted: Vec<Key> = Vec::new();
    fn want(key: Key, wanted: &mut Vec<Key>) {
        if !wanted.contains(&key) {
            wanted.push(key);
        }
    }

    for line in &lines {
        if cancelled.is_some_and(|c| c()) {
            break;
        }
        if started.elapsed() > options.budget {
            found.timed_out = true;
            break;
        }
        // Stand-in parts, in the line's colour.
        let Some((_, bl_colour)) = key_for(catalog, line.part, line.colour) else { continue };
        let mut best: Option<Saving> = None;
        let stand_ins = replace::similar(catalog, line.part, 60)
            .into_iter()
            .filter(|c| c.lost() == 0 && c.fit >= MIN_FIT)
            .filter_map(|c| bricklink_number(catalog, c.part).map(|n| (c, n)))
            .take(options.parts_per_line);
        for (c, number) in stand_ins {
            let key = (number, bl_colour);
            match prices.get(&key) {
                None => want(key, &mut wanted),
                Some(Entry::NotSold { .. }) => {}
                Some(Entry::Priced { price, at }) => {
                    if price.avg >= line.unit {
                        continue;
                    }
                    let look = if c.fit >= SAME_LOOK && c.same_category { Look::Same } else { Look::Shape { fit_percent: (c.fit * 100.0).round() as u8 } };
                    let saving = Saving {
                        from: catalog.designation(line.part).to_owned(),
                        to: catalog.designation(c.part).to_owned(),
                        colour_from: line.colour,
                        colour_to: line.colour,
                        parts: line.ids.len(),
                        currency: prices.currency.clone(),
                        before: line.unit,
                        after: price.avg,
                        look,
                        kept: c.kept,
                        of: c.total,
                        priced_at: line.at.max(*at),
                    };
                    // The cheapest wins; stand-ins come best fit first, so a tie
                    // goes to the one that fits better.
                    if best.as_ref().is_none_or(|b| saving.after < b.after - 1e-9) {
                        best = Some(saving);
                    }
                }
            }
        }
        if let Some(saving) = best {
            let changes = line
                .ids
                .iter()
                .map(|id| Change::Replace { target: *id, part: saving.to.clone(), colour: None })
                .collect::<Vec<_>>();
            if let Some(p) = proposal("cost-part", &saving, changes, workspace, catalog) {
                parts.push((saving.total(applicable_of(&p, workspace, catalog)), p));
            }
        }

        // The same part in a commoner colour.
        if options.colours {
            let Some(number) = bricklink_number(catalog, line.part) else { continue };
            let mut best: Option<Saving> = None;
            let mut asked = 0;
            for colour in COMMON_COLOURS {
                if colour == line.colour || asked >= options.colours_per_line {
                    continue;
                }
                if catalog.colors_for(line.part).is_some_and(|(made, _)| !made.is_empty() && !made.contains(&colour)) {
                    continue;
                }
                let Some((_, bl)) = key_for(catalog, line.part, colour) else { continue };
                asked += 1;
                let key = (number.clone(), bl);
                match prices.get(&key) {
                    None => want(key, &mut wanted),
                    Some(Entry::NotSold { .. }) => {}
                    Some(Entry::Priced { price, at }) => {
                        if price.avg >= line.unit {
                            continue;
                        }
                        let saving = Saving {
                            from: catalog.designation(line.part).to_owned(),
                            to: catalog.designation(line.part).to_owned(),
                            colour_from: line.colour,
                            colour_to: colour,
                            parts: line.ids.len(),
                            currency: prices.currency.clone(),
                            before: line.unit,
                            after: price.avg,
                            look: Look::Colour,
                            kept: 0,
                            of: 0,
                            priced_at: line.at.max(*at),
                        };
                        if best.as_ref().is_none_or(|b| saving.after < b.after) {
                            best = Some(saving);
                        }
                    }
                }
            }
            if let Some(saving) = best {
                let changes = line.ids.iter().map(|id| Change::Recolour { target: *id, colour: saving.colour_to }).collect::<Vec<_>>();
                if let Some(p) = proposal("cost-colour", &saving, changes, workspace, catalog) {
                    colours.push((saving.total(applicable_of(&p, workspace, catalog)), p));
                }
            }
        }
    }

    parts.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    colours.sort_by(|a, b| b.0.total_cmp(&a.0).then(a.1.id.cmp(&b.1.id)));
    found.saving = parts.iter().map(|(s, _)| s).sum();
    found.proposals = parts.into_iter().chain(colours).map(|(_, p)| p).collect();
    found.wanted = wanted;
    found
}

/// How many of a proposal's items can be applied: the ones a saving counts.
fn applicable_of(p: &Proposal, workspace: &Workspace, catalog: &Catalog) -> usize {
    p.validate(workspace, catalog).applicable()
}

/// A proposal for one swap, when at least one of its items verifies.
fn proposal(kind: &str, saving: &Saving, changes: Vec<Change>, workspace: &Workspace, catalog: &Catalog) -> Option<Proposal> {
    let id = format!("{kind}-{}-{}-{}-{}", saving.from, saving.colour_from, saving.to, saving.colour_to);
    let n = saving.parts;
    let (title, reason) = match saving.look {
        Look::Colour => (
            format!(
                "Paint {n} x {} {} instead of {}",
                saving.from,
                catalog.color_name(saving.colour_to),
                catalog.color_name(saving.colour_from)
            ),
            format!(
                "The same part costs {} less each in {} ({:.0}%). The model looks different.",
                crate::cost::money(saving.per_part(), &saving.currency),
                catalog.color_name(saving.colour_to),
                saving.percent()
            ),
        ),
        _ => (
            format!("Use {} for {n} x {}", saving.to, saving.from),
            format!(
                "{} keeps every connector and costs {} less each ({:.0}%).",
                saving.to,
                crate::cost::money(saving.per_part(), &saving.currency),
                saving.percent()
            ),
        ),
    };
    let mut p = Proposal::local(id, title, reason, changes);
    p.topic = Some(Topic::Cheaper(saving.clone()));
    (p.validate(workspace, catalog).applicable() > 0).then_some(p)
}
