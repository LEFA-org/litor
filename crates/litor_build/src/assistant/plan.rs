//! From an [`Intent`] to a [`Report`] of proposals — all local.
//!
//! * **Sturdier** — the weak spots ([`super::weakness`]), the best few
//!   strengthened ([`super::reinforce`]), plus loose parts seated.
//! * **FewerPartTypes** — a part the model uses few of, swapped for a
//!   like part it already uses more of, wherever the swap keeps every
//!   connector and runs into nothing.
//! * **UseCommonParts** — a part swapped for a like one with more printed
//!   variants and colours in the library. A stand-in for cost: **no prices
//!   are used**, because there is no price data yet.
//! * **FixProblems** — colours the library does not know, parts joined to
//!   nothing that a small move would join, parts placed twice.
//! * **Explain** — how a part is joined; nothing changes.
//!
//! Every proposal a rule writes is validated before it is returned; what
//! does not verify is not offered.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::{Duration, Instant};

use litor_model::{PartId, PartInstanceId, Placement};
use litor_parts::Catalog;

use super::graph::Graph;
use super::intents::{Intent, Target};
use super::proposal::{Change, Fix, Proposal, Topic};
use super::reinforce;
use super::weakness::{self, WeakKind, WeakSpot};
use crate::{Workspace, replace};

/// What a request looks at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Scope {
    Whole,
    Selection(Vec<PartInstanceId>),
}

impl Scope {
    /// The selection, or the whole model when nothing is selected.
    pub fn of(selection: &[PartInstanceId]) -> Self {
        if selection.is_empty() { Self::Whole } else { Self::Selection(selection.to_vec()) }
    }

    pub fn is_selection(&self) -> bool {
        matches!(self, Self::Selection(_))
    }
}

/// What the caller can hand in, and how it can watch.
#[derive(Default)]
pub struct Context<'a> {
    /// The model's rig, when the caller has one. Worked out otherwise, which
    /// on a large model is the dearest step.
    pub rig: Option<&'a crate::rig::Rig>,
    /// Asked between spots: `true` stops the search and returns what is found.
    pub cancelled: Option<&'a dyn Fn() -> bool>,
    /// Told what the search is doing now.
    pub stage: Option<&'a dyn Fn(&'static str)>,
    /// At most this many proposals; 0 means the default, 6.
    pub max_proposals: usize,
    /// How long the search for remedies may take, after the weak spots are
    /// found; `None` is the default, 600 ms. A search that runs out of time
    /// returns what it has.
    pub budget: Option<Duration>,
}

impl Context<'_> {
    fn stopped(&self) -> bool {
        self.cancelled.is_some_and(|c| c())
    }

    fn said(&self, what: &'static str) {
        if let Some(s) = self.stage {
            s(what);
        }
    }
}

/// Something worth telling the builder that is not a proposal.
#[derive(Debug, Clone, PartialEq)]
pub enum Remark {
    /// A selection was asked for and nothing is selected: the model is used.
    NothingSelected,
    /// The checks ran and found nothing to propose.
    NothingFound,
    /// Parts overlap that no proposal can untangle.
    Collisions(usize),
    /// Weak spots no rule here has a remedy for.
    NoRemedy { spots: usize },
    /// The search was stopped; this is what it had.
    Stopped,
    /// The search ran out of its time and gave what it had: there may be
    /// more.
    TimedOut,
    /// The balance is poor: the centre of mass is outside the support.
    OffBalance { margin_mm: f32 },
}

/// How one part is joined, for an Explain.
#[derive(Debug, Clone, PartialEq)]
pub struct Explanation {
    pub part: PartInstanceId,
    pub designation: String,
    pub description: String,
    /// Parts it is joined to.
    pub neighbours: usize,
    /// Connectors seated, by the kind of the protruding one.
    pub kinds: Vec<(String, usize)>,
    /// Only resting on others, with no connector.
    pub resting: bool,
    /// The weak spots it is part of.
    pub weak: Vec<WeakKind>,
}

/// What the Assistant found.
#[derive(Debug, Clone)]
pub struct Report {
    pub intent: Intent,
    /// Verified: each item says whether it can be applied.
    pub proposals: Vec<Proposal>,
    /// The weak spots found, best first; at most 20 are kept.
    pub spots: Vec<WeakSpot>,
    pub spots_total: usize,
    pub explanations: Vec<Explanation>,
    pub remarks: Vec<Remark>,
    /// How much was looked at.
    pub parts: usize,
    pub took: Duration,
    /// Where the time went, stage by stage.
    pub stages: Vec<(&'static str, Duration)>,
}

impl Report {
    fn new(intent: Intent, parts: usize) -> Self {
        Self { intent, proposals: Vec::new(), spots: Vec::new(), spots_total: 0, explanations: Vec::new(), remarks: Vec::new(), parts, took: Duration::ZERO, stages: Vec::new() }
    }
}

/// Carry out what was asked, locally.
pub fn assist(workspace: &Workspace, catalog: &Catalog, intent: Intent, scope: &Scope, ctx: &Context<'_>) -> Report {
    let started = Instant::now();
    let mut report = Report::new(intent, workspace.model().len());
    let scope = match (scope, intent) {
        (Scope::Selection(ids), _) if ids.is_empty() => {
            report.remarks.push(Remark::NothingSelected);
            Scope::Whole
        }
        (Scope::Selection(_), Intent::Sturdier(Target::WholeModel) | Intent::Explain(Target::WholeModel)) => Scope::Whole,
        (s, _) => s.clone(),
    };
    let limit = if ctx.max_proposals == 0 { 6 } else { ctx.max_proposals };
    match intent {
        Intent::Sturdier(_) => sturdier(workspace, catalog, &scope, ctx, limit, &mut report),
        Intent::FewerPartTypes => fewer_types(workspace, catalog, &scope, ctx, limit, &mut report),
        Intent::UseCommonParts => common_parts(workspace, catalog, &scope, ctx, limit, &mut report),
        Intent::FixProblems => fix_problems(workspace, catalog, ctx, &mut report),
        Intent::Explain(_) => explain(workspace, catalog, &scope, ctx, &mut report),
        Intent::Unknown => {}
    }
    if ctx.stopped() {
        report.remarks.push(Remark::Stopped);
    }
    if report.proposals.is_empty() && report.explanations.is_empty() && !matches!(intent, Intent::Unknown) {
        report.remarks.push(Remark::NothingFound);
    }
    report.took = started.elapsed();
    report
}

// -- Sturdier -----------------------------------------------------------------

fn sturdier(workspace: &Workspace, catalog: &Catalog, scope: &Scope, ctx: &Context<'_>, limit: usize, report: &mut Report) {
    ctx.said("Looking for weak spots");
    let graph = Graph::of(workspace);
    let lap = Instant::now();
    let found = weakness::find(workspace, catalog, scope, ctx.rig, &graph);
    report.stages.extend(found.stages.iter().cloned());
    report.stages.push(("weak spots in all", lap.elapsed()));
    report.spots_total = found.spots.len();
    report.spots = found.spots.iter().take(20).cloned().collect();
    if let Some(s) = found.spots.iter().find(|s| s.kind == WeakKind::OffBalance) {
        report.remarks.push(Remark::OffBalance { margin_mm: s.margin_mm.unwrap_or(0.0) });
    }
    let lap = Instant::now();
    ctx.said("Finding parts that would hold it");
    let mut proposals: Vec<(f32, Proposal)> = Vec::new();
    let mut without = 0;
    let mut tried = 0;
    let until = Instant::now() + ctx.budget.unwrap_or(Duration::from_millis(600));
    // Judging stand-ins loads parts the model does not use: twice at most.
    let mut longer_left = 2;
    for spot in &found.spots {
        if ctx.stopped() || tried >= 40 || proposals.len() >= 3 * limit {
            break;
        }
        if Instant::now() >= until {
            report.remarks.push(Remark::TimedOut);
            break;
        }
        if !spot.kind.has_remedy() {
            continue;
        }
        if spot.kind == WeakKind::Contact {
            // A part that only rests: the small move that would seat it is
            // the same one FixProblems makes.
            continue;
        }
        tried += 1;
        let candidates = reinforce::for_spot(workspace, catalog, spot, &graph, 2, until, &mut longer_left);
        if candidates.is_empty() {
            without += 1;
            continue;
        }
        for c in candidates {
            let mut p = c.proposal;
            p.reason = format!("{} {}", why_weak(workspace, catalog, spot), p.reason);
            proposals.push((spot.score * (1.0 + c.gain_nmm / 16.0).min(3.0) / (1.0 + c.cost), p));
        }
    }
    // The loose parts in scope, seated, as one proposal.
    report.stages.push(("remedies", lap.elapsed()));
    let lap = Instant::now();
    if let Some(p) = loose_parts(workspace, catalog, scope) {
        proposals.push((20.0, p));
    }
    report.stages.push(("loose parts", lap.elapsed()));
    proposals.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut seen: Vec<Vec<String>> = Vec::new();
    for (_, p) in proposals {
        // The same part in the same place is one proposal, whichever spot
        // found it first.
        let signature: Vec<String> = p
            .changes
            .iter()
            .map(|c| match c {
                Change::Add { part, at, .. } => format!("add {part} {at:?}"),
                other => format!("{other:?}"),
            })
            .collect();
        if seen.contains(&signature) {
            continue;
        }
        seen.push(signature);
        report.proposals.push(p);
        if report.proposals.len() >= limit {
            break;
        }
    }
    if without > 0 {
        report.remarks.push(Remark::NoRemedy { spots: without });
    }
}

/// One English sentence on what is weak about a spot, with the numbers.
pub fn why_weak(workspace: &Workspace, catalog: &Catalog, spot: &WeakSpot) -> String {
    let model = workspace.model();
    let name = |id: PartInstanceId| model.get(id).map_or_else(|| "A part".to_owned(), |i| weakness::name_of(catalog, i.part));
    let hang = spot.hanging_parts;
    match spot.kind {
        WeakKind::Contact => format!(
            "{} only rests on other parts: no connector is seated, so nothing but gravity holds it.",
            spot.hanging.first().map_or_else(|| "A part".to_owned(), |id| name(*id))
        ),
        WeakKind::SingleAttachment => format!(
            "{} part(s) hang from the rest of the model by {} connector, estimated to hold {:.0} N·mm against a load of {:.1} N·mm.",
            hang, spot.connectors, spot.holds_nmm, spot.moment_nmm
        ),
        WeakKind::FewConnections => format!(
            "{} part(s) hang from the rest of the model by {} connectors, estimated to hold {:.0} N·mm against a load of {:.1} N·mm.",
            hang, spot.connectors, spot.holds_nmm, spot.moment_nmm
        ),
        WeakKind::Cantilever => format!(
            "{} parts ({:.1} g) stick out {:.0} mm from a join of {} connector(s): a load of {:.1} N·mm on something estimated to hold {:.0} N·mm.",
            hang, spot.hanging_g, spot.lever_mm, spot.connectors, spot.moment_nmm, spot.holds_nmm
        ),
        WeakKind::HighJointLoad => format!(
            "A joint carries {:.1} g at {:.0} mm: {:.1} N·mm against an estimated {:.0} N·mm that kind of joint holds.",
            spot.hanging_g, spot.lever_mm, spot.moment_nmm, spot.holds_nmm
        ),
        WeakKind::OffBalance => format!("The centre of mass is {:.0} mm outside the support.", -spot.margin_mm.unwrap_or(0.0)),
        WeakKind::Swing => "Two parts are joined by a single pin, so they can swing about it.".to_owned(),
        WeakKind::StudsOnly => format!(
            "{} parts are joined to the rest only by {} stud(s), estimated to hold {:.0} N·mm against a load of {:.1} N·mm.",
            hang, spot.connectors, spot.holds_nmm, spot.moment_nmm
        ),
    }
}

// -- Loose parts, colours, duplicates -----------------------------------------

/// The parts in scope that a small move would join, seated.
fn loose_parts(workspace: &Workspace, catalog: &Catalog, scope: &Scope) -> Option<Proposal> {
    let _ = catalog;
    let model = workspace.model();
    let chosen: Option<HashSet<PartInstanceId>> = match scope {
        Scope::Whole => None,
        Scope::Selection(ids) => Some(ids.iter().copied().collect()),
    };
    let mut changes = Vec::new();
    for s in workspace.seatings() {
        if chosen.as_ref().is_some_and(|c| !c.contains(&s.part)) {
            continue;
        }
        let Some(inst) = model.get(s.part) else { continue };
        let mut t = inst.transform();
        t.cols[3][0] += s.by.x;
        t.cols[3][1] += s.by.y;
        t.cols[3][2] += s.by.z;
        changes.push(Change::Move { target: s.part, to: Placement::from_transform(t) });
    }
    if changes.is_empty() {
        return None;
    }
    let n = changes.len();
    let mut p = Proposal::local(
        "loose-parts",
        format!("Seat {n} loose part(s)"),
        format!("{n} part(s) sit a small step from the parts they would join; moving them there seats their connectors."),
        changes,
    );
    p.topic = Some(Topic::Loose { parts: n });
    Some(p)
}

fn fix_problems(workspace: &Workspace, catalog: &Catalog, ctx: &Context<'_>, report: &mut Report) {
    ctx.said("Checking colours, loose parts and duplicates");
    let model = workspace.model();
    let mut proposals: Vec<Proposal> = Vec::new();

    // Colours the library does not know.
    let graph = Graph::of(workspace);
    let unknown = |code: u16| catalog.color_name(code) == "Unknown" && !catalog.palette().iter().any(|c| c.code == code);
    let mut recolour: Vec<Change> = Vec::new();
    for inst in model.iter().filter(|i| unknown(i.color)) {
        // What its neighbours are, when they are known; otherwise a grey.
        let mut votes: BTreeMap<u16, usize> = BTreeMap::new();
        for n in graph.neighbours(inst.id) {
            if let Some(c) = model.get(n).map(|i| i.color).filter(|c| !unknown(*c)) {
                *votes.entry(c).or_default() += 1;
            }
        }
        let colour = votes.into_iter().max_by_key(|(c, n)| (*n, std::cmp::Reverse(*c))).map_or(71, |(c, _)| c);
        recolour.push(Change::Recolour { target: inst.id, colour });
    }
    if !recolour.is_empty() {
        let n = recolour.len();
        let mut p = Proposal::local(
            "unknown-colours",
            format!("Give {n} part(s) a colour the library knows"),
            format!("{n} part(s) are in a colour code the library has no entry for. Each takes the colour most of the parts it is joined to have, or a light grey."),
            recolour,
        );
        p.topic = Some(Topic::Colours { parts: n });
        proposals.push(p);
    }

    // Parts joined to nothing, a small move from being joined.
    if let Some(p) = loose_parts(workspace, catalog, &Scope::Whole) {
        proposals.push(p);
    }

    // The same part twice in one place.
    let mut seen: HashMap<(PartId, String), PartInstanceId> = HashMap::new();
    let mut dupes: Vec<Change> = Vec::new();
    for inst in model.iter() {
        let key = (inst.part, format!("{:?}", inst.placement));
        match seen.get(&key) {
            Some(first) if *first != inst.id => dupes.push(Change::Remove { target: inst.id }),
            _ => {
                seen.insert(key, inst.id);
            }
        }
    }
    if !dupes.is_empty() {
        let n = dupes.len();
        let mut p = Proposal::local(
            "duplicates",
            format!("Remove {n} part(s) placed twice"),
            format!("{n} part(s) sit exactly where an identical part already is. Taking one of each pair away changes nothing you can see."),
            dupes,
        );
        p.topic = Some(Topic::Duplicates { parts: n });
        proposals.push(p);
    }

    // What is left over cannot be untangled by a rule.
    let collisions = workspace.collisions(catalog, &HashSet::new()).len();
    if collisions > 0 {
        report.remarks.push(Remark::Collisions(collisions));
    }
    report.proposals = proposals;
}

// -- Fewer part types, common parts -------------------------------------------

/// Parts in scope, counted by kind.
fn kinds_in(workspace: &Workspace, scope: &Scope) -> HashMap<PartId, Vec<PartInstanceId>> {
    let chosen: Option<HashSet<PartInstanceId>> = match scope {
        Scope::Whole => None,
        Scope::Selection(ids) => Some(ids.iter().copied().collect()),
    };
    let mut out: HashMap<PartId, Vec<PartInstanceId>> = HashMap::new();
    for inst in workspace.model().iter() {
        if chosen.as_ref().is_none_or(|c| c.contains(&inst.id)) {
            out.entry(inst.part).or_default().push(inst.id);
        }
    }
    out
}

/// How alike two parts must be to stand in for each other: the box they
/// fill, and every connector kept.
const ALIKE: f32 = 0.85;

/// A stand-in for `from` that keeps its connectors and its shape.
fn stand_ins(catalog: &Catalog, from: PartId) -> Vec<replace::Candidate> {
    replace::similar(catalog, from, 80).into_iter().filter(|c| c.lost() == 0 && c.fit >= ALIKE && c.same_category).collect()
}

fn swap_proposal(workspace: &Workspace, catalog: &Catalog, id: String, ids: &[PartInstanceId], to: PartId, title: String, reason: String, topic: Topic) -> Option<Proposal> {
    let changes: Vec<Change> = ids.iter().map(|id| Change::Replace { target: *id, part: catalog.designation(to).to_owned(), colour: None }).collect();
    let mut p = Proposal::local(id, title, reason, changes);
    p.topic = Some(topic);
    let v = p.validate(workspace, catalog);
    (v.applicable() > 0).then_some(p)
}

fn fewer_types(workspace: &Workspace, catalog: &Catalog, scope: &Scope, ctx: &Context<'_>, limit: usize, report: &mut Report) {
    ctx.said("Looking for parts that could be merged");
    let used = kinds_in(workspace, &Whole);
    let here = kinds_in(workspace, scope);
    let mut rare: Vec<(PartId, Vec<PartInstanceId>)> = here.into_iter().filter(|(_, ids)| ids.len() <= 4).collect();
    rare.sort_by(|a, b| a.1.len().cmp(&b.1.len()).then(a.0.cmp(&b.0)));
    let until = Instant::now() + ctx.budget.unwrap_or(Duration::from_millis(600));
    for (part, ids) in rare.into_iter().take(40) {
        if ctx.stopped() || report.proposals.len() >= limit {
            break;
        }
        if Instant::now() >= until {
            report.remarks.push(Remark::TimedOut);
            break;
        }
        // The stand-in the model already uses most.
        let best = stand_ins(catalog, part).into_iter().filter(|c| used.get(&c.part).is_some_and(|u| u.len() > ids.len())).max_by(|a, b| {
            used[&a.part].len().cmp(&used[&b.part].len()).then(a.score.total_cmp(&b.score))
        });
        let Some(to) = best else { continue };
        let (from_name, to_name) = (weakness::name_of(catalog, part), weakness::name_of(catalog, to.part));
        let n = ids.len();
        if let Some(p) = swap_proposal(
            workspace,
            catalog,
            format!("fewer-{}-{}", catalog.designation(part), catalog.designation(to.part)),
            &ids,
            to.part,
            format!("Use {} for {n} x {}", catalog.designation(to.part), catalog.designation(part)),
            format!("The model has only {n} of {from_name}. {to_name} keeps every connector, fills {:.0}% of the same space, and the model already uses {} of it: one part type fewer to find.", to.fit * 100.0, used[&to.part].len()),
            Topic::Simplify { from: catalog.designation(part).to_owned(), to: catalog.designation(to.part).to_owned(), parts: n },
        ) {
            report.proposals.push(p);
        }
    }
}

use Scope::Whole;

/// How common a part is in the library, from what the library says: how
/// many printed variants it has and how many colours it was made in. The
/// same signal the part search ranks by; **not a price**.
pub fn commonness(catalog: &Catalog, variants: &HashMap<String, u16>, part: PartId) -> f32 {
    let printed = variants.get(catalog.designation(part)).copied().unwrap_or(0);
    let colours = catalog.colors_for(part).map_or(0, |(c, _)| c.len());
    f32::from((printed / 8).min(3)) + (colours as f32 / 6.0).min(5.0)
}

/// Printed variants by the number of the plain part they come from.
pub fn printed_variants(catalog: &Catalog) -> HashMap<String, u16> {
    let plain = |d: &str| {
        let digits = d.len() - d.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        let rest = &d[digits..];
        let lettered = rest.len() > 1 && rest.starts_with(|c: char| c.is_ascii_lowercase()) && rest[1..].starts_with(['p', 'd']);
        d[..digits + usize::from(lettered)].to_owned()
    };
    let mut out: HashMap<String, u16> = HashMap::new();
    for (_, designation, _) in catalog.browse() {
        let base = plain(designation);
        if base != designation && (designation[base.len()..].starts_with('p') || designation[base.len()..].starts_with('d')) {
            *out.entry(base).or_default() += 1;
        }
    }
    out
}

fn common_parts(workspace: &Workspace, catalog: &Catalog, scope: &Scope, ctx: &Context<'_>, limit: usize, report: &mut Report) {
    ctx.said("Looking for more common parts");
    let variants = printed_variants(catalog);
    let used = kinds_in(workspace, &Whole);
    let mut kinds: Vec<(PartId, Vec<PartInstanceId>)> = kinds_in(workspace, scope).into_iter().collect();
    // The rarest first.
    kinds.sort_by(|a, b| commonness(catalog, &variants, a.0).total_cmp(&commonness(catalog, &variants, b.0)).then(a.0.cmp(&b.0)));
    let until = Instant::now() + ctx.budget.unwrap_or(Duration::from_millis(600));
    for (part, ids) in kinds.into_iter().take(40) {
        if ctx.stopped() || report.proposals.len() >= limit {
            break;
        }
        if Instant::now() >= until {
            report.remarks.push(Remark::TimedOut);
            break;
        }
        let was = commonness(catalog, &variants, part);
        let best = stand_ins(catalog, part)
            .into_iter()
            .map(|c| (commonness(catalog, &variants, c.part), c))
            .filter(|(now, _)| *now >= was + 1.0)
            .max_by(|a, b| a.0.total_cmp(&b.0).then(used.contains_key(&a.1.part).cmp(&used.contains_key(&b.1.part))));
        let Some((now, to)) = best else { continue };
        let n = ids.len();
        let (from_name, to_name) = (weakness::name_of(catalog, part), weakness::name_of(catalog, to.part));
        if let Some(p) = swap_proposal(
            workspace,
            catalog,
            format!("common-{}-{}", catalog.designation(part), catalog.designation(to.part)),
            &ids,
            to.part,
            format!("Use {} for {n} x {}", catalog.designation(to.part), catalog.designation(part)),
            format!("{to_name} keeps every connector of {from_name} and fills {:.0}% of the same space. The library lists more variants and colours for it (commonness {now:.1} against {was:.1}) — a stand-in for cost: no prices are used.", to.fit * 100.0),
            Topic::Common { from: catalog.designation(part).to_owned(), to: catalog.designation(to.part).to_owned(), parts: n },
        ) {
            report.proposals.push(p);
        }
    }
}

// -- Explain -------------------------------------------------------------------

fn explain(workspace: &Workspace, catalog: &Catalog, scope: &Scope, ctx: &Context<'_>, report: &mut Report) {
    ctx.said("Reading the joins");
    let graph = Graph::of(workspace);
    let model = workspace.model();
    let ids: Vec<PartInstanceId> = match scope {
        Scope::Selection(ids) => ids.iter().copied().take(12).collect(),
        Scope::Whole => Vec::new(),
    };
    let found = weakness::find(workspace, catalog, scope, ctx.rig, &graph);
    report.spots_total = found.spots.len();
    report.spots = found.spots.iter().take(20).cloned().collect();
    for id in ids {
        let Some(inst) = model.get(id) else { continue };
        let mut neighbours = graph.neighbours(id);
        // A pin is the join between the parts it goes through.
        neighbours.extend(graph.joined_by(id));
        let mut kinds: BTreeMap<String, usize> = BTreeMap::new();
        for n in &neighbours {
            if let Some(edge) = graph.edge(id, *n) {
                for m in &edge.mates {
                    *kinds.entry(m.male.1.label().to_lowercase()).or_default() += 1;
                }
            }
        }
        if !graph.joined_by(id).is_empty() {
            *kinds.entry("pin".to_owned()).or_default() += graph.joined_by(id).len();
        }
        let weak: Vec<WeakKind> =
            found.spots.iter().filter(|s| s.hanging.contains(&id) || s.join.is_some_and(|(a, b)| a == id || b == id) || s.via.contains(&id)).map(|s| s.kind).collect();
        report.explanations.push(Explanation {
            part: id,
            designation: catalog.designation(inst.part).to_owned(),
            description: catalog.description(inst.part).to_owned(),
            neighbours: neighbours.len(),
            kinds: kinds.into_iter().collect(),
            resting: neighbours.is_empty(),
            weak,
        });
    }
    if matches!(scope, Scope::Whole) {
        // Nothing selected: the whole model's spots are the explanation.
        report.spots = found.spots.iter().take(20).cloned().collect();
    }
    let _ = Fix::Bridge;
}
