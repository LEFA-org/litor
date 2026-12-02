//! Instruction review: what is wrong with the order and the size of a
//! build's steps, said plainly, with the edit that would put it right.
//!
//! Nothing here changes anything. [`review`] reads the model's steps (and the
//! open document, when there is one) and answers with [`Suggestion`]s: each
//! has a reason with the numbers it was found from, the parts it would move
//! and where, and a [`Fix`] — a concrete edit. [`apply_suggestion`] turns an
//! accepted one into **one** [`Workspace::apply_steps`] edit (one undo for
//! the model) and, when the document is current, brings its pages in line
//! ([`InstructionDocument::relink`]) or changes the one page or block the
//! suggestion is about. Only `StepId` assignments and the document change:
//! no part is added, removed, moved in space or recoloured, and the
//! connections are the geometry's, so they cannot change either.
//!
//! What it looks for, in this order of weight:
//!
//! * **Before its support** ([`Kind::Order`]). A step puts a part where
//!   nothing built holds it: not on a floor, not joined to anything an
//!   earlier step built, not joined by a chain of the step's own parts to
//!   either — [`crate::autostep::Holding`], the check Generate steps
//!   is held to. The fix is the smaller of two: *pull* the support up into
//!   the part's step (the shortest chain of later parts that reaches
//!   something built or a floor), or *defer* the part, and whatever then
//!   loses its hold, to the first step where it is held.
//! * **Blocked** ([`Kind::Blocked`], **estimated**). The way a part goes on
//!   ([`super::lift`]: read off what holds it) runs into a part an earlier
//!   step already built. Boxes, not shapes, so it is a guess: it is never
//!   in "apply all safe ones".
//! * **Base first** ([`Kind::Base`]). A large flat part standing on the
//!   floor that an earlier step builds on, placed after them.
//! * **Too many parts** ([`Kind::Big`]) in a step, and **runs of one-part
//!   steps** that sit together ([`Kind::Merge`]), cut or joined so that each
//!   part is still held when it goes on.
//! * **Scattered sub-assemblies** ([`Kind::Group`]): a rigid piece of the rig
//!   of six or more parts, built across steps that are mostly other parts'.
//!   Its parts are gathered into steps of their own, one after another.
//! * **Layout** ([`Kind::Layout`]): a parts box that shows only some of its
//!   parts, a picture too small to make out what the step adds, text that
//!   runs out of its box — the checks the pages already make
//!   ([`super::lint`], [`super::grid::picture_need_mm`]), each with the
//!   change that clears it.
//!
//! **At most [`Settings::most`] suggestions, ranked, and none that
//! contradicts another**: two that touch one step or one part are not both
//! kept, and the ones kept are checked together at the end.
//!
//! Seam for the Assistant: [`Suggestion`] is serde, and [`ProposalItem`] is
//! the (for now) documented alias the Assistant's own proposal item will
//! replace. The apply path stays here until the two are unified.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::time::Instant;

use glam::Vec3;
use litor_model::{Aabb, Model, PartInstance, PartInstanceId, StepId};
use serde::{Deserialize, Serialize};

use super::lift::{self, Joins, LiftIndex};
use super::lint::Measure;
use super::{BlockId, BlockKind, InstructionDocument, PageId, RectMm, Template, grid, layout, subbuild};
use crate::Workspace;
use crate::analyze::PartMetrics;
use crate::autostep::{Graph, Holding, Plan, Planned};

// ---------------------------------------------------------------------------
// what is asked, and what is answered
// ---------------------------------------------------------------------------

/// The numbers the checks use. The defaults are the ones the review ships
/// with; a test or a probe may ask for others.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    /// A step adding more parts than this is "too many to follow".
    pub big_step: usize,
    /// A split cuts a step into pieces of about this many parts.
    pub split_to: usize,
    /// Joined one-part steps make steps of about this many.
    pub merge_to: usize,
    /// A run of this many one-part steps in a row is worth joining.
    pub merge_run: usize,
    /// How far apart, in LDU, the parts of one joined step may be.
    pub merge_reach: f32,
    /// A rigid piece this big is a sub-assembly.
    pub group_min: usize,
    /// A sub-assembly is gathered into steps of about this many parts.
    pub group_to: usize,
    /// At most this many suggestions are answered.
    pub most: usize,
    /// How far along its way a part is checked for being blocked, in LDU.
    pub sweep: f32,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            big_step: 12,
            split_to: 8,
            merge_to: 4,
            merge_run: 3,
            merge_reach: 200.0,
            group_min: 6,
            group_to: crate::autostep::DEFAULT_MAX_PARTS,
            most: 8,
            sweep: 300.0,
        }
    }
}

/// What a suggestion is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Kind {
    /// A part built before what it rests on.
    Order,
    /// A part whose way on is blocked by what was built before. Estimated.
    Blocked,
    /// A large flat part built late under what is built early.
    Base,
    /// A step with too many parts.
    Big,
    /// A run of one-part steps that could be one.
    Merge,
    /// A sub-assembly built in scattered steps.
    Group,
    /// A page that does not show the step whole.
    Layout,
}

impl Kind {
    pub const ALL: [Self; 7] = [Self::Order, Self::Blocked, Self::Base, Self::Big, Self::Merge, Self::Group, Self::Layout];

    /// Its English name, for a heading.
    pub fn label(self) -> &'static str {
        match self {
            Self::Order => "Order",
            Self::Blocked => "Blocked way on",
            Self::Base => "Base first",
            Self::Big => "Step size",
            Self::Merge => "Small steps",
            Self::Group => "Sub-assembly",
            Self::Layout => "Layout",
        }
    }

    /// How much one of this kind weighs against another when only a few
    /// are shown.
    fn weight(self) -> u32 {
        match self {
            Self::Order => 900,
            Self::Base => 800,
            Self::Blocked => 600,
            Self::Big => 500,
            Self::Group => 400,
            Self::Layout => 300,
            Self::Merge => 200,
        }
    }

    /// How many of a kind are kept before the rest of the room is shared.
    fn quota(self) -> usize {
        match self {
            Self::Order => 3,
            Self::Base => 1,
            Self::Blocked => 2,
            Self::Big => 2,
            Self::Group => 2,
            Self::Layout => 2,
            Self::Merge => 1,
        }
    }
}

/// Why a suggestion was made, and the numbers it was made from. Step
/// numbers are the build's own (Steps shows them), counted from 1, as the
/// model had them when the review was made.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Reason {
    /// `parts` parts of `step` rest on, or hang from, parts the build only
    /// gets to in `holder_step` (`holders` of them).
    BeforeSupport { step: usize, parts: usize, holder_step: usize, holders: usize, example: PartInstanceId },
    /// `parts` parts of `step` go on along a line `blockers` parts of
    /// `blocker_step` and after already stand in.
    Blocked { step: usize, parts: usize, blocker_step: usize, blockers: usize, example: PartInstanceId },
    /// `parts` parts of `step`, and parts standing on it first built in
    /// `over_step`: a base this big and flat goes first.
    BaseLate { step: usize, over_step: usize, over: usize, percent: u32, example: PartInstanceId },
    /// `parts` parts in one step, past the `limit` that is easy to follow.
    BigStep { step: usize, parts: usize, limit: usize, pieces: usize },
    /// `steps` steps in a row from `first`, each adding one part, joined
    /// into `into` steps.
    TinyRun { first: usize, steps: usize, into: usize },
    /// A rigid piece of `parts` parts built in `steps` steps out of the
    /// `span` between its first and last, among `foreign` parts that are
    /// not part of it.
    Scattered { parts: usize, steps: usize, span: usize, foreign: usize, into: usize, name: String },
    /// A step block on `page` shows `shown` of its `of` parts.
    PartsBoxCut { step: usize, page: usize, shown: usize, of: usize },
    /// A step's picture on `page` is `mm` wide at its narrowest and the
    /// step needs `need`.
    PictureSmall { step: usize, page: usize, mm: u32, need: u32 },
    /// Text on `page` at `pt` runs out of its box; it fits at `fit`.
    TextOverflow { page: usize, pt: f32, fit: f32 },
}

/// Where a part moves to, in a [`Restep`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Dest {
    /// A step the model has.
    Step(StepId),
    /// The step made by [`Restep::new_steps`], by place in it.
    New(u32),
}

/// A step the edit makes, straight after one the model has (and after the
/// ones already made after it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct NewStep {
    pub after: StepId,
}

/// One part's move.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Move {
    pub part: PartInstanceId,
    pub to: Dest,
}

/// An edit of the steps: new ones, then parts moved. A step left with no
/// part by it goes.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Restep {
    pub new_steps: Vec<NewStep>,
    pub moves: Vec<Move>,
}

/// An edit of one page or block of the document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum LayoutFix {
    /// Cut this page, and the pages after it, in this template.
    PageTemplate { page: PageId, template: Template },
    /// Set this block's text this big.
    TextSize { block: BlockId, pt: f32 },
}

/// The edit a suggestion asks for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Fix {
    Restep(Restep),
    Layout(LayoutFix),
}

/// Where parts go, as the preview says it: counted from 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Where {
    /// Into a step that is there.
    Step(usize),
    /// Into a step made straight after this one.
    NewAfter(usize),
}

/// A line of the preview: these parts, from this step, to there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shift {
    pub parts: Vec<PartInstanceId>,
    /// The step they are in now, by number and by id.
    pub from: usize,
    pub step: StepId,
    pub to: Where,
}

/// One thing worth changing, why, and how.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Suggestion {
    /// The same for the same finding, so that an Ignore outlives a new
    /// review: the kind and what it is about.
    pub key: String,
    pub kind: Kind,
    pub reason: Reason,
    pub fix: Fix,
    /// What would move, for the preview. Empty for a layout fix.
    pub shifts: Vec<Shift>,
    /// How many steps the build has before and after. Equal for a layout fix.
    pub steps: (usize, usize),
    /// The steps whose parts it changes, or the pages' steps for a layout
    /// fix: what two suggestions are checked against each other by.
    pub touches: Vec<StepId>,
    /// A guess from boxes, not a measurement. Never applied with the safe
    /// ones.
    pub estimated: bool,
    /// Ranks suggestions. Higher first.
    pub score: u32,
}

impl Suggestion {
    /// Every part it moves.
    pub fn parts(&self) -> impl Iterator<Item = PartInstanceId> + '_ {
        self.shifts.iter().flat_map(|s| s.parts.iter().copied())
    }

    /// Safe to apply without a second look: not a guess, and the edit was
    /// checked to leave every part held.
    pub fn is_safe(&self) -> bool {
        !self.estimated
    }

    /// The reason in English, plainly. The app words it again in the
    /// interface's language; this is for logs, probes and the Assistant.
    pub fn summary(&self) -> String {
        let n = |n: usize, one: &str, many: &str| if n == 1 { format!("1 {one}") } else { format!("{n} {many}") };
        match &self.reason {
            Reason::BeforeSupport { step, parts, holder_step, holders, .. } => format!(
                "{} in step {step} {} on {} the build only gets to in step {holder_step}",
                n(*parts, "part", "parts"),
                if *parts == 1 { "rests" } else { "rest" },
                n(*holders, "part", "parts"),
            ),
            Reason::Blocked { step, parts, blocker_step, blockers, .. } => format!(
                "{} in step {step} go on along a line {} first built in step {blocker_step} stand in (estimated)",
                n(*parts, "part", "parts"),
                n(*blockers, "part", "parts"),
            ),
            Reason::BaseLate { step, over_step, over, percent, .. } => format!(
                "a flat part covering {percent}% of the model's footprint is built in step {step}, after {} that stand on it from step {over_step}",
                n(*over, "part", "parts"),
            ),
            Reason::BigStep { step, parts, limit, pieces } => {
                format!("step {step} adds {parts} parts, more than the {limit} that are easy to follow · {pieces} steps of about {} each", parts.div_ceil(*pieces))
            }
            Reason::TinyRun { first, steps, into } => format!("steps {first} to {} add one part each · {into} steps would do", first + steps - 1),
            Reason::Scattered { parts, steps, span, foreign, into, name } => format!(
                "{name}: {parts} parts that hold together are built in {steps} steps over a span of {span}, among {foreign} others · {into} steps in a row would do"
            ),
            Reason::PartsBoxCut { step, page, shown, of } => format!("step {step} shows {shown} of its {of} parts on page {page}"),
            Reason::PictureSmall { step, page, mm, need } => format!("step {step}'s picture on page {page} is {mm} mm across, {need} mm are needed"),
            Reason::TextOverflow { page, pt, fit } => format!("text on page {page} at {pt} pt runs out of its box · {fit} pt fits"),
        }
    }
}

/// The seam for the Assistant: what [`Suggestion`] becomes in the
/// Assistant's proposal. Until the two are unified the Assistant converts a
/// suggestion with its own code and applies it here, through
/// [`apply_suggestion`].
// TODO(assistant): replace with the Assistant's proposal item and give
// `Suggestion` an `into_proposal_items()` that returns it.
pub type ProposalItem = Suggestion;

/// What a review found.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Review {
    /// Ranked, best first, never more than [`Settings::most`].
    pub suggestions: Vec<Suggestion>,
    /// How many of each kind were found before the cuts: what "and 12 more
    /// like this" says.
    pub found: BTreeMap<Kind, usize>,
    /// Steps and parts looked at, and how many parts nothing held.
    pub steps: usize,
    pub parts: usize,
    pub unheld: usize,
    /// How long the review took.
    pub millis: u64,
}

impl Review {
    /// Nothing to say: every check passed.
    pub fn is_clean(&self) -> bool {
        self.suggestions.is_empty() && self.found.values().all(|n| *n == 0)
    }
}

// ---------------------------------------------------------------------------
// the steps as a sequence
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq)]
struct Slot {
    id: Option<StepId>,
    parts: Vec<PartInstanceId>,
}

/// The build as it stands: each step, in order, with its parts.
#[derive(Debug, Clone, PartialEq)]
struct Seq {
    slots: Vec<Slot>,
}

impl Seq {
    fn of(model: &Model) -> Self {
        let mut index: HashMap<StepId, usize> = HashMap::new();
        let mut slots: Vec<Slot> = Vec::with_capacity(model.steps().len());
        for (i, step) in model.steps().iter().enumerate() {
            index.insert(step.id, i);
            slots.push(Slot { id: Some(step.id), parts: Vec::new() });
        }
        for inst in model.iter() {
            if let Some(i) = index.get(&inst.step) {
                slots[*i].parts.push(inst.id);
            }
        }
        Self { slots }
    }

    fn place_of(&self) -> HashMap<PartInstanceId, usize> {
        self.slots.iter().enumerate().flat_map(|(i, s)| s.parts.iter().map(move |p| (*p, i))).collect()
    }
}

impl Restep {
    /// The steps as they would be: new ones made, parts moved, and every
    /// other step as it was. `None` when the edit names a step or a part
    /// the build does not have.
    fn target(&self, seq: &Seq) -> Option<Seq> {
        let mut slots = seq.slots.clone();
        // New steps: straight after the step named, in the order listed.
        let mut made: Vec<usize> = Vec::with_capacity(self.new_steps.len());
        for new in &self.new_steps {
            let mut at = slots.iter().position(|s| s.id == Some(new.after))? + 1;
            while slots.get(at).is_some_and(|s| s.id.is_none()) {
                at += 1;
            }
            slots.insert(at, Slot { id: None, parts: Vec::new() });
            // The ones made before shift if this one went in front of them.
            for m in &mut made {
                if *m >= at {
                    *m += 1;
                }
            }
            made.push(at);
        }
        let had: Vec<bool> = slots.iter().map(|s| !s.parts.is_empty()).collect();
        let mut at_of: HashMap<PartInstanceId, usize> = HashMap::new();
        for (i, s) in slots.iter().enumerate() {
            for p in &s.parts {
                at_of.insert(*p, i);
            }
        }
        let mut leaving: HashMap<usize, HashSet<PartInstanceId>> = HashMap::new();
        let mut arriving: Vec<(usize, PartInstanceId)> = Vec::with_capacity(self.moves.len());
        for m in &self.moves {
            let from = *at_of.get(&m.part)?;
            let to = match m.to {
                Dest::Step(id) => slots.iter().position(|s| s.id == Some(id))?,
                Dest::New(k) => *made.get(k as usize)?,
            };
            if from != to {
                leaving.entry(from).or_default().insert(m.part);
                arriving.push((to, m.part));
            }
        }
        for (from, gone) in leaving {
            slots[from].parts.retain(|p| !gone.contains(p));
        }
        for (to, part) in arriving {
            slots[to].parts.push(part);
        }
        // A step made and left empty is no step, and nor is one that had parts
        // and has none now. One that never had any is the builder's.
        let mut keep = had.into_iter();
        slots.retain(|s| {
            let had = keep.next().unwrap_or(false);
            !s.parts.is_empty() || (s.id.is_some() && !had)
        });
        Some(Seq { slots })
    }
}

// ---------------------------------------------------------------------------
// the review
// ---------------------------------------------------------------------------

struct Ctx<'a, P: PartMetrics> {
    model: &'a Model,
    graph: &'a Graph,
    holding: Holding<'a>,
    parts: &'a P,
    settings: Settings,
    seq: Seq,
    /// Where each part is built, by place in the sequence.
    slot_of: HashMap<PartInstanceId, usize>,
    boxes: HashMap<PartInstanceId, Aabb>,
    /// Parts nothing built holds, as the model has it.
    bad: HashSet<PartInstanceId>,
    /// Steps framed as a sub-build: how many copies it is built in.
    copies: HashMap<StepId, usize>,
}

/// A suggestion in the making.
type Candidate = Suggestion;

/// The most parts a group put on together has for its way on to be checked.
const BLOCKED_MOST: usize = 12;

fn union(a: Aabb, b: Aabb) -> Aabb {
    Aabb {
        min: [a.min[0].min(b.min[0]), a.min[1].min(b.min[1]), a.min[2].min(b.min[2])],
        max: [a.max[0].max(b.max[0]), a.max[1].max(b.max[1]), a.max[2].max(b.max[2])],
    }
}

fn size(b: Aabb) -> [f32; 3] {
    [b.max[0] - b.min[0], b.max[1] - b.min[1], b.max[2] - b.min[2]]
}

fn overlap_len(a: Aabb, b: Aabb, k: usize) -> f32 {
    a.max[k].min(b.max[k]) - a.min[k].max(b.min[k])
}

/// A stable key from a kind and the parts a suggestion is about.
fn key_of(kind: Kind, parts: &[PartInstanceId]) -> String {
    let mut ids: Vec<u64> = parts.iter().map(|p| p.0).collect();
    ids.sort_unstable();
    // FNV-1a: the same on every machine and every run.
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for id in ids.iter().take(64) {
        for byte in id.to_le_bytes() {
            h ^= u64::from(byte);
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
    }
    format!("{kind:?}:{}:{h:016x}", ids.len())
}

/// What a review reads.
pub struct Inputs<'a, P: PartMetrics> {
    pub model: &'a Model,
    /// What holds what (`Graph::of_rig`).
    pub graph: &'a Graph,
    pub parts: &'a P,
    /// The connections the way on is read from (`Joins::of`), or `None` to
    /// skip the blocked check.
    pub joins: Option<&'a Joins>,
    /// The open document, for the layout checks.
    pub doc: Option<&'a InstructionDocument>,
    /// How wide its text sets.
    pub measure: &'a dyn Measure,
}

/// Look at the steps a model has, and at the pages of its document.
/// `ignored` are keys of suggestions the builder has set aside.
pub fn review<P: PartMetrics>(inputs: &Inputs<'_, P>, ignored: &HashSet<String>, settings: &Settings) -> Review {
    let Inputs { model, graph, parts, joins, doc, measure } = *inputs;
    let started = Instant::now();
    let seq = Seq::of(model);
    let slot_of = seq.place_of();
    let boxes: HashMap<PartInstanceId, Aabb> = model.iter().map(|i| (i.id, i.aabb(parts.extent(i.part)))).collect();
    let holding = Holding::new(model, graph, parts, []);
    // Parts that no chain of joins ties to a floor: nothing a reorder does
    // can hold them, and the rig has found nothing to say they are held.
    let loose = loose_parts(model, graph, &holding);
    let holding = holding.with_loose(loose);
    let mut copies: HashMap<StepId, usize> = HashMap::new();
    for sub in subbuild::sub_builds(model) {
        for step in &sub.steps {
            copies.insert(*step, sub.copies.len().max(1));
        }
    }
    let mut ctx = Ctx {
        model,
        graph,
        holding,
        parts,
        settings: settings.clone(),
        seq,
        slot_of,
        boxes,
        bad: HashSet::new(),
        copies,
    };
    ctx.bad = ctx.violations(&ctx.seq).into_iter().flat_map(|(_, p)| p).collect();

    let mut all: Vec<Candidate> = Vec::new();
    all.extend(ctx.order_suggestions());
    if let Some(joins) = joins {
        all.extend(ctx.blocked_suggestions(joins));
    }
    all.extend(ctx.base_suggestions());
    all.extend(ctx.big_suggestions());
    all.extend(ctx.merge_suggestions());
    all.extend(ctx.group_suggestions());
    if let Some(doc) = doc {
        all.extend(ctx.layout_suggestions(doc, measure));
    }

    let mut found: BTreeMap<Kind, usize> = Kind::ALL.iter().map(|k| (*k, 0)).collect();
    for c in &all {
        *found.entry(c.kind).or_default() += 1;
    }
    all.retain(|c| !ignored.contains(&c.key));
    let suggestions = ctx.choose(all);
    Review {
        suggestions,
        found,
        steps: model.steps().len(),
        parts: model.len(),
        unheld: ctx.bad.len(),
        millis: started.elapsed().as_millis() as u64,
    }
}

/// Parts in a piece of the graph (and its flexible parts) that has no part
/// on a floor.
fn loose_parts(model: &Model, graph: &Graph, holding: &Holding<'_>) -> Vec<PartInstanceId> {
    let ids: Vec<PartInstanceId> = model.iter().map(|i| i.id).collect();
    let index: HashMap<PartInstanceId, usize> = ids.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    let mut parent: Vec<usize> = (0..ids.len()).collect();
    fn find(parent: &mut [usize], mut x: usize) -> usize {
        while parent[x] != x {
            parent[x] = parent[parent[x]];
            x = parent[x];
        }
        x
    }
    for (i, p) in ids.iter().enumerate() {
        let join = |q: &PartInstanceId, parent: &mut Vec<usize>| {
            if let Some(j) = index.get(q) {
                let (a, b) = (find(parent, i), find(parent, *j));
                parent[a] = b;
            }
        };
        for q in graph.neighbours(*p) {
            join(q, &mut parent);
        }
        for q in model.whole(&[*p]) {
            if q != *p {
                join(&q, &mut parent);
            }
        }
    }
    let mut grounded: HashSet<usize> = HashSet::new();
    for (i, p) in ids.iter().enumerate() {
        if holding.on_a_floor(*p) {
            let root = find(&mut parent, i);
            grounded.insert(root);
        }
    }
    let mut out = Vec::new();
    for (i, p) in ids.iter().enumerate() {
        let root = find(&mut parent, i);
        if !grounded.contains(&root) {
            out.push(*p);
        }
    }
    out
}

/// The parts of a model that its steps build before what holds them: the
/// check a review and every apply is held to, on its own.
pub fn unheld_parts(model: &Model, graph: &Graph, parts: &impl PartMetrics) -> Vec<PartInstanceId> {
    let held = Holding::new(model, graph, parts, []);
    let loose = loose_parts(model, graph, &held);
    let holding = held.with_loose(loose);
    let seq = Seq::of(model);
    let at = seq.place_of();
    let mut out = Vec::new();
    for (i, slot) in seq.slots.iter().enumerate() {
        out.extend(holding.unreached_by(&slot.parts, &|q| at.get(&q).is_some_and(|k| *k < i)));
    }
    out.sort_unstable();
    out
}

impl<'a, P: PartMetrics> Ctx<'a, P> {
    // -- the check everything is held to ---------------------------------

    /// For each step, the parts nothing built holds.
    fn violations(&self, seq: &Seq) -> Vec<(usize, Vec<PartInstanceId>)> {
        let at = seq.place_of();
        let mut out = Vec::new();
        for (i, slot) in seq.slots.iter().enumerate() {
            if slot.parts.is_empty() {
                continue;
            }
            let before = |q: PartInstanceId| at.get(&q).is_some_and(|k| *k < i);
            let left = self.holding.unreached_by(&slot.parts, &before);
            if !left.is_empty() {
                out.push((i, left));
            }
        }
        out
    }

    /// Whether an edit leaves every part held that was held before, and
    /// holds `fixed` besides.
    fn sound(&self, fix: &Restep, fixed: &[PartInstanceId]) -> Option<Seq> {
        let target = fix.target(&self.seq)?;
        let now: HashSet<PartInstanceId> = self.violations(&target).into_iter().flat_map(|(_, p)| p).collect();
        if now.iter().any(|p| !self.bad.contains(p)) || fixed.iter().any(|p| now.contains(p)) {
            return None;
        }
        Some(target)
    }

    /// Where a part is built; past the end for one the model does not have.
    fn slot(&self, q: &PartInstanceId) -> usize {
        self.slot_of.get(q).copied().unwrap_or(usize::MAX)
    }

    fn step_id(&self, slot: usize) -> StepId {
        self.seq.slots[slot].id.expect("the build's own steps have ids")
    }

    fn adjacent(&self, a: PartInstanceId, b: PartInstanceId) -> bool {
        self.graph.neighbours(a).binary_search(&b).is_ok()
    }

    fn bottom(&self, p: PartInstanceId) -> f32 {
        self.boxes.get(&p).map_or(0.0, |b| b.min[1])
    }

    /// Group parts into pieces that touch one another.
    fn clusters(&self, parts: &[PartInstanceId]) -> Vec<Vec<PartInstanceId>> {
        let set: HashSet<PartInstanceId> = parts.iter().copied().collect();
        let mut seen: HashSet<PartInstanceId> = HashSet::new();
        let mut out = Vec::new();
        for p in parts {
            if !seen.insert(*p) {
                continue;
            }
            let mut piece = vec![*p];
            let mut i = 0;
            while i < piece.len() {
                for q in self.graph.neighbours(piece[i]) {
                    if set.contains(q) && seen.insert(*q) {
                        piece.push(*q);
                    }
                }
                i += 1;
            }
            piece.sort_unstable();
            out.push(piece);
        }
        out
    }

    /// The shifts a restep makes, for the preview.
    fn shifts(&self, fix: &Restep) -> Vec<Shift> {
        let mut by: BTreeMap<(usize, i64), Vec<PartInstanceId>> = BTreeMap::new();
        let mut dest: HashMap<(usize, i64), Where> = HashMap::new();
        for m in &fix.moves {
            let from = self.slot_of[&m.part];
            let (key, to) = match m.to {
                Dest::Step(id) => {
                    let n = self.seq.slots.iter().position(|s| s.id == Some(id)).unwrap_or(0);
                    (n as i64, Where::Step(n + 1))
                }
                Dest::New(k) => {
                    let after = fix.new_steps.get(k as usize).and_then(|n| self.seq.slots.iter().position(|s| s.id == Some(n.after))).unwrap_or(0);
                    (-1 - i64::from(k), Where::NewAfter(after + 1))
                }
            };
            by.entry((from, key)).or_default().push(m.part);
            dest.insert((from, key), to);
        }
        by.into_iter()
            .map(|(k, mut parts)| {
                parts.sort_unstable();
                Shift { parts, from: k.0 + 1, step: self.step_id(k.0), to: dest[&k] }
            })
            .collect()
    }

    fn touches(&self, fix: &Restep) -> Vec<StepId> {
        let mut out: BTreeSet<StepId> = BTreeSet::new();
        for m in &fix.moves {
            out.insert(self.step_id(self.slot_of[&m.part]));
            if let Dest::Step(id) = m.to {
                out.insert(id);
            }
        }
        for n in &fix.new_steps {
            out.insert(n.after);
        }
        out.into_iter().collect()
    }

    fn make(&self, kind: Kind, reason: Reason, fix: Restep, target: &Seq, weight: u32, estimated: bool) -> Candidate {
        let parts: Vec<PartInstanceId> = fix.moves.iter().map(|m| m.part).collect();
        Suggestion {
            key: key_of(kind, &parts),
            kind,
            reason,
            shifts: self.shifts(&fix),
            steps: (self.seq.slots.len(), target.slots.len()),
            touches: self.touches(&fix),
            fix: Fix::Restep(fix),
            estimated,
            score: kind.weight() + weight.min(99),
        }
    }

    // -- (a) before its support ---------------------------------------------

    fn order_suggestions(&self) -> Vec<Candidate> {
        let mut groups: Vec<(usize, Vec<PartInstanceId>)> = Vec::new();
        for (slot, bad) in self.violations(&self.seq) {
            for g in self.clusters(&bad) {
                groups.push((slot, g));
            }
        }
        groups.sort_by(|a, b| b.1.len().cmp(&a.1.len()).then(a.0.cmp(&b.0)));
        let mut out = Vec::new();
        for (slot, g) in groups.into_iter().take(24) {
            if self.waits_for_a_sub_assembly(slot, &g) || !self.rests_on_later(slot, &g) {
                continue;
            }
            if let Some(c) = self.order_fix(slot, &g) {
                out.push(c);
            }
        }
        out
    }

    /// Whether a part of the group stands on a part built later: one under
    /// it, touching. A group that is only *joined* to later parts — beside
    /// them, or hung from them — is as likely a piece built in hand and put
    /// on later, which is how a printed manual builds most things, so it is
    /// not for this to call it out of order.
    fn rests_on_later(&self, slot: usize, g: &[PartInstanceId]) -> bool {
        g.iter().any(|p| {
            let Some(a) = self.boxes.get(p) else { return false };
            self.graph.neighbours(*p).iter().filter(|q| self.slot(q) > slot).any(|q| {
                self.boxes.get(q).is_some_and(|b| {
                    overlap_len(*a, *b, 0) > 1.0 && overlap_len(*a, *b, 2) > 1.0 && (a.min[1] - b.max[1]).abs() <= 3.0
                })
            })
        })
    }

    /// Whether what holds a group, later, is an assembly built in hand and
    /// attached to the one the group is in. The flat steps of a file put
    /// such an assembly's own steps wherever it was written, and what the
    /// step order says about the attachment is not for this to second-guess.
    fn waits_for_a_sub_assembly(&self, slot: usize, g: &[PartInstanceId]) -> bool {
        let subs: Vec<litor_model::SubmodelId> = g.iter().filter_map(|p| self.model.get(*p)).map(|i| i.submodel).collect();
        let holders: Vec<PartInstanceId> =
            g.iter().flat_map(|p| self.graph.neighbours(*p).iter().copied()).filter(|q| self.slot(q) > slot).collect();
        !holders.is_empty()
            && holders.iter().all(|h| {
                let Some(inside) = self.model.get(*h).map(|i| i.submodel) else { return false };
                subs.iter().any(|s| *s != inside && self.model.submodel_contains(*s, inside))
            })
    }

    /// The shortest chain of later parts that, built with the group,
    /// reaches something built or a floor.
    fn pull_path(&self, g: &[PartInstanceId], slot: usize) -> Option<Vec<PartInstanceId>> {
        const REACH: usize = 12;
        let anchored = |w: PartInstanceId| {
            self.holding.on_a_floor(w)
                || self.holding.loose().contains(&w)
                || self.graph.neighbours(w).iter().any(|q| {
                    let k = self.slot(q);
                    k < slot || (k == slot && !self.bad.contains(q))
                })
        };
        let mut parent: HashMap<PartInstanceId, Option<PartInstanceId>> = HashMap::new();
        let mut queue: std::collections::VecDeque<(PartInstanceId, usize)> = std::collections::VecDeque::new();
        for p in g {
            parent.insert(*p, None);
        }
        for p in g {
            for q in self.graph.neighbours(*p) {
                if self.slot(q) > slot && !parent.contains_key(q) {
                    parent.insert(*q, Some(*p));
                    queue.push_back((*q, 1));
                }
            }
        }
        while let Some((w, depth)) = queue.pop_front() {
            if anchored(w) {
                let mut path = vec![w];
                let mut at = w;
                while let Some(Some(up)) = parent.get(&at) {
                    if g.contains(up) {
                        break;
                    }
                    path.push(*up);
                    at = *up;
                }
                path.reverse();
                return Some(path);
            }
            if depth >= REACH {
                continue;
            }
            for q in self.graph.neighbours(w) {
                if self.slot(q) > slot && !parent.contains_key(q) {
                    parent.insert(*q, Some(w));
                    queue.push_back((*q, depth + 1));
                }
            }
        }
        None
    }

    /// Build the group's step later: to the first step where it is held,
    /// and the parts that lose their hold with it.
    fn defer(&self, g: &[PartInstanceId], slot: usize) -> Option<Vec<(PartInstanceId, usize)>> {
        const NOT_YET: usize = usize::MAX;
        let mut place: HashMap<PartInstanceId, usize> = HashMap::new();
        let mut pool: Vec<PartInstanceId> = g.to_vec();
        for p in g {
            place.insert(*p, NOT_YET);
        }
        let n = self.seq.slots.len();
        for k in slot..n {
            let mut cand: Vec<PartInstanceId> = pool.clone();
            for p in &self.seq.slots[k].parts {
                if place.get(p).copied().unwrap_or(k) == k && !pool.contains(p) {
                    cand.push(*p);
                }
            }
            let at = |q: PartInstanceId| place.get(&q).copied().unwrap_or_else(|| self.slot(&q)) < k;
            let left: Vec<PartInstanceId> = self.holding.unreached_by(&cand, &at).into_iter().filter(|p| !self.bad.contains(p) || g.contains(p)).collect();
            let left_set: HashSet<PartInstanceId> = left.iter().copied().collect();
            for p in &cand {
                if !left_set.contains(p) {
                    place.insert(*p, k);
                } else {
                    place.insert(*p, NOT_YET);
                }
            }
            pool = left;
            if pool.is_empty() {
                break;
            }
        }
        if !pool.is_empty() {
            return None;
        }
        let mut moves: Vec<(PartInstanceId, usize)> =
            place.into_iter().filter(|(p, k)| *k != self.slot(p)).collect();
        moves.sort_unstable();
        Some(moves)
    }

    fn order_fix(&self, slot: usize, g: &[PartInstanceId]) -> Option<Candidate> {
        let here = self.step_id(slot);
        let pulled = self.pull_path(g, slot).and_then(|path| {
            let fix = Restep { new_steps: Vec::new(), moves: path.iter().map(|p| Move { part: *p, to: Dest::Step(here) }).collect() };
            let target = self.sound(&fix, g)?;
            Some((path.len(), fix, target))
        });
        let deferred = self.defer(g, slot).and_then(|moves| {
            let fix = Restep {
                new_steps: Vec::new(),
                moves: moves.iter().map(|(p, k)| Move { part: *p, to: Dest::Step(self.step_id(*k)) }).collect(),
            };
            let target = self.sound(&fix, g)?;
            Some((moves.len(), fix, target))
        });
        let (fix, target) = match (pulled, deferred) {
            (Some((a, f, t)), Some((b, f2, t2))) => {
                if b < a { (f2, t2) } else { (f, t) }
            }
            (Some((_, f, t)), None) | (None, Some((_, f, t))) => (f, t),
            (None, None) => return None,
        };
        let holders: BTreeSet<PartInstanceId> =
            g.iter().flat_map(|p| self.graph.neighbours(*p).iter().copied()).filter(|q| self.slot(q) > slot).collect();
        let holder_step = holders.iter().map(|q| self.slot(q) + 1).min().unwrap_or(slot + 1);
        let moved = fix.moves.len();
        let reason = Reason::BeforeSupport { step: slot + 1, parts: g.len(), holder_step, holders: holders.len().max(1), example: g[0] };
        let mut c = self.make(Kind::Order, reason, fix, &target, g.len() as u32, false);
        // The group, not just the part moved, is what the key is about.
        c.key = key_of(Kind::Order, g);
        c.score = Kind::Order.weight() + (g.len() as u32).min(60) + 39u32.saturating_sub(moved as u32).min(39);
        Some(c)
    }

    // -- (a) blocked ---------------------------------------------------------

    fn blocked_suggestions(&self, joins: &Joins) -> Vec<Candidate> {
        let aabb = |i: &PartInstance| i.aabb(self.parts.extent(i.part));
        let index = LiftIndex::new(self.model, &aabb);
        let mut out = Vec::new();
        for (slot, s) in self.seq.slots.iter().enumerate().skip(1) {
            if s.parts.is_empty() {
                continue;
            }
            let id = self.step_id(slot);
            let lifted = lift::lift_step_in(self.model, &index, id, joins, &[]);
            let held: HashMap<PartInstanceId, bool> = lifted.auto.iter().map(|a| (a.part, a.held)).collect();
            for group in &lifted.groups {
                // A big piece lifted whole is a sub-assembly put on, which no
                // box sweep says anything useful about.
                if group.parts.len() > BLOCKED_MOST
                    || group.parts.iter().any(|p| !held.get(p).copied().unwrap_or(false) || self.bad.contains(p))
                {
                    continue;
                }
                let subs: HashSet<litor_model::SubmodelId> =
                    group.parts.iter().filter_map(|p| self.model.get(*p)).map(|i| i.submodel).collect();
                let way = Vec3::from(group.way);
                let far = Vec3::from(group.seat.min) + way * self.settings.sweep;
                let far2 = Vec3::from(group.seat.max) + way * self.settings.sweep;
                let path = union(group.seat, Aabb { min: far.min(far2).to_array(), max: far.max(far2).to_array() });
                // A little inside, so what the part sits against is not in
                // its way.
                let path = Aabb {
                    min: [path.min[0] + 3.0, path.min[1] + 3.0, path.min[2] + 3.0],
                    max: [path.max[0] - 3.0, path.max[1] - 3.0, path.max[2] - 3.0],
                };
                if (0..3).any(|k| path.max[k] <= path.min[k]) {
                    continue;
                }
                let own: HashSet<PartInstanceId> = group.parts.iter().copied().collect();
                let mut near: HashSet<PartInstanceId> = own.clone();
                for p in &group.parts {
                    near.extend(self.graph.neighbours(*p).iter().copied());
                }
                let mut blockers: Vec<PartInstanceId> = Vec::new();
                for (q, k) in &self.slot_of {
                    if *k >= slot || near.contains(q) {
                        continue;
                    }
                    // What stands in the way is what is in the same
                    // assembly: another one is built in hand, elsewhere.
                    if !self.model.get(*q).is_some_and(|i| subs.contains(&i.submodel)) {
                        continue;
                    }
                    let Some(b) = self.boxes.get(q).copied() else { continue };
                    if (0..3).all(|a| overlap_len(path, b, a) > 2.0) {
                        blockers.push(*q);
                    }
                }
                if blockers.is_empty() {
                    continue;
                }
                blockers.sort_unstable();
                let first = blockers.iter().map(|q| self.slot(q)).min().expect("not empty");
                if first == 0 {
                    continue;
                }
                let to = self.step_id(first - 1);
                let mut parts = group.parts.clone();
                parts.sort_unstable();
                let fix = Restep { new_steps: Vec::new(), moves: parts.iter().map(|p| Move { part: *p, to: Dest::Step(to) }).collect() };
                let Some(target) = self.sound(&fix, &[]) else { continue };
                let reason = Reason::Blocked { step: slot + 1, parts: parts.len(), blocker_step: first + 1, blockers: blockers.len(), example: parts[0] };
                out.push(self.make(Kind::Blocked, reason, fix, &target, parts.len() as u32, true));
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then(a.key.cmp(&b.key)));
        out.truncate(24);
        out
    }

    // -- (e) the base first --------------------------------------------------

    fn base_suggestions(&self) -> Vec<Candidate> {
        let Some(total) = self.boxes.values().copied().reduce(union) else { return Vec::new() };
        let footprint = size(total)[0] * size(total)[2];
        if footprint <= 0.0 || self.seq.slots.len() < 2 {
            return Vec::new();
        }
        let mut areas: Vec<f32> = self.boxes.values().map(|b| size(*b)[0] * size(*b)[2]).collect();
        areas.sort_by(|a, b| a.total_cmp(b));
        let median = areas[areas.len() / 2];
        let first = self.seq.slots.iter().position(|s| !s.parts.is_empty()).unwrap_or(0);
        let mut best: Option<(f32, PartInstanceId, usize, usize)> = None;
        for inst in self.model.iter() {
            let slot = self.slot_of[&inst.id];
            if slot <= first || inst.submodel != litor_model::SubmodelId::ROOT || !self.holding.on_a_floor(inst.id) {
                continue;
            }
            let b = self.boxes[&inst.id];
            let area = size(b)[0] * size(b)[2];
            if size(b)[1] > 12.0 || area < 0.2 * footprint || area < 8.0 * median {
                continue;
            }
            // Parts built before it that stand on it.
            let over: Vec<PartInstanceId> = self
                .slot_of
                .iter()
                .filter(|(q, k)| {
                    **k < slot && **q != inst.id && {
                        let o = self.boxes[*q];
                        overlap_len(b, o, 0) > 1.0 && overlap_len(b, o, 2) > 1.0 && o.min[1] >= b.max[1] - 2.0 && o.min[1] <= b.max[1] + 40.0
                    }
                })
                .map(|(q, _)| *q)
                .collect();
            if over.is_empty() {
                continue;
            }
            let first_over = over.iter().map(|q| self.slot(q)).min().expect("not empty");
            if best.is_none_or(|(a, ..)| area > a) {
                best = Some((area, inst.id, over.len(), first_over));
            }
        }
        let Some((area, id, over, first_over)) = best else { return Vec::new() };
        let slot = self.slot_of[&id];
        let fix = Restep { new_steps: Vec::new(), moves: vec![Move { part: id, to: Dest::Step(self.step_id(first)) }] };
        let Some(target) = self.sound(&fix, &[]) else { return Vec::new() };
        let reason = Reason::BaseLate {
            step: slot + 1,
            over_step: first_over + 1,
            over,
            percent: (area / footprint * 100.0).round() as u32,
            example: id,
        };
        vec![self.make(Kind::Base, reason, fix, &target, over as u32, false)]
    }

    // -- (b) the size of a step -----------------------------------------------

    /// How many parts a step adds as a reader counts them: one copy's, in a
    /// sub-build built twice.
    fn effective(&self, slot: usize) -> usize {
        let n = self.seq.slots[slot].parts.len();
        let copies = self.seq.slots[slot].id.and_then(|id| self.copies.get(&id)).copied().unwrap_or(1);
        n.div_ceil(copies)
    }

    /// `parts` cut into runs of about `size`, each part held when it goes
    /// on: the lowest first, and one that touches what the run has before
    /// one that does not. Rigid pieces of four or fewer parts stay whole.
    /// `None` when some part cannot be put on at all.
    fn grow(&self, parts: &[PartInstanceId], before: &dyn Fn(PartInstanceId) -> bool, pieces: usize) -> Option<Vec<Vec<PartInstanceId>>> {
        let mut rigid: HashMap<PartInstanceId, &Vec<PartInstanceId>> = HashMap::new();
        for piece in self.graph.rigid() {
            if piece.len() > 1 && piece.len() <= 4 {
                for p in piece {
                    rigid.insert(*p, piece);
                }
            }
        }
        let mut remaining: Vec<PartInstanceId> = parts.to_vec();
        remaining.sort_by(|a, b| self.bottom(*a).total_cmp(&self.bottom(*b)).then(a.cmp(b)));
        let in_step: HashSet<PartInstanceId> = parts.iter().copied().collect();
        let mut taken: HashSet<PartInstanceId> = HashSet::new();
        let mut out: Vec<Vec<PartInstanceId>> = Vec::new();
        let pieces = pieces.max(1);
        let total = parts.len();
        while !remaining.is_empty() {
            let mut run: Vec<PartInstanceId> = Vec::new();
            // As even as it goes: 30 in four is 8, 8, 7, 7.
            let size = (total / pieces + usize::from(out.len() < total % pieces)).max(1);
            while run.len() < size && !remaining.is_empty() {
                let held = |p: PartInstanceId, taken: &HashSet<PartInstanceId>| {
                    self.holding.on_a_floor(p)
                        || self.holding.loose().contains(&p)
                        || self.graph.neighbours(p).iter().any(|q| before(*q) || (in_step.contains(q) && taken.contains(q)))
                        || self.model.whole(&[p]).iter().any(|q| *q != p && taken.contains(q))
                };
                let last: Option<PartInstanceId> = run.last().copied();
                let pick = remaining
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| held(**p, &taken))
                    .min_by_key(|(i, p)| (!last.is_some_and(|l| self.adjacent(l, **p)), *i))
                    .map(|(i, _)| i);
                let Some(i) = pick else { break };
                let p = remaining.remove(i);
                let mut add = vec![p];
                if let Some(piece) = rigid.get(&p) {
                    for q in piece.iter() {
                        if *q != p && in_step.contains(q) && !taken.contains(q) && remaining.contains(q) {
                            remaining.retain(|r| r != q);
                            add.push(*q);
                        }
                    }
                }
                for a in add {
                    taken.insert(a);
                    run.push(a);
                }
            }
            if run.is_empty() {
                // Parts nothing holds: not for this to put right.
                return None;
            }
            out.push(run);
        }
        Some(out)
    }

    fn big_suggestions(&self) -> Vec<Candidate> {
        let mut out = Vec::new();
        for (slot, s) in self.seq.slots.iter().enumerate() {
            let n = self.effective(slot);
            if n <= self.settings.big_step || self.copies.contains_key(&s.id.expect("id")) {
                continue;
            }
            // A step with parts nothing holds is the Order check's to put
            // right first.
            if s.parts.iter().any(|p| self.bad.contains(p)) {
                continue;
            }
            let pieces = s.parts.len().div_ceil(self.settings.split_to.max(1));
            let before = |q: PartInstanceId| self.slot_of.get(&q).is_some_and(|k| *k < slot);
            let Some(runs) = self.grow(&s.parts, &before, pieces) else { continue };
            if runs.len() < 2 {
                continue;
            }
            let id = self.step_id(slot);
            let mut fix = Restep::default();
            for (k, run) in runs.iter().enumerate().skip(1) {
                fix.new_steps.push(NewStep { after: id });
                for p in run {
                    fix.moves.push(Move { part: *p, to: Dest::New((k - 1) as u32) });
                }
            }
            let Some(target) = self.sound(&fix, &[]) else { continue };
            let reason = Reason::BigStep { step: slot + 1, parts: s.parts.len(), limit: self.settings.big_step, pieces: runs.len() };
            out.push(self.make(Kind::Big, reason, fix, &target, n as u32, false));
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then(a.key.cmp(&b.key)));
        out.truncate(24);
        out
    }

    /// Whether the parts of steps `a` to `b` fit in a box no bigger than
    /// the reach.
    fn near_enough(&self, a: usize, b: usize) -> bool {
        let all = (a..=b).flat_map(|k| self.seq.slots[k].parts.iter()).filter_map(|p| self.boxes.get(p).copied()).reduce(union);
        all.is_some_and(|u| size(u).iter().all(|d| *d <= self.settings.merge_reach))
    }

    fn merge_suggestions(&self) -> Vec<Candidate> {
        let one = |slot: usize| {
            let s = &self.seq.slots[slot];
            s.parts.len() == 1 && s.id.is_some_and(|id| !self.copies.contains_key(&id)) && !self.bad.contains(&s.parts[0])
        };
        let sub_of = |slot: usize| self.model.get(self.seq.slots[slot].parts[0]).map(|i| i.submodel);
        let mut out = Vec::new();
        let mut i = 0;
        let n = self.seq.slots.len();
        while i < n {
            if !one(i) {
                i += 1;
                continue;
            }
            let mut j = i;
            while j + 1 < n && one(j + 1) && sub_of(j + 1) == sub_of(i) {
                j += 1;
            }
            if j - i + 1 >= self.settings.merge_run {
                // Chunks of about `merge_to` steps, no wider than the reach.
                let mut chunks: Vec<(usize, usize)> = Vec::new();
                let mut start = i;
                let mut bounds: Option<Aabb> = None;
                for k in i..=j {
                    let b = self.boxes[&self.seq.slots[k].parts[0]];
                    let grown = bounds.map_or(b, |a| union(a, b));
                    let sz = size(grown);
                    let fits = sz[0].max(sz[1]).max(sz[2]) <= self.settings.merge_reach;
                    if k > start && (k - start >= self.settings.merge_to || !fits) {
                        chunks.push((start, k - 1));
                        start = k;
                        bounds = Some(b);
                    } else {
                        bounds = Some(grown);
                    }
                }
                chunks.push((start, j));
                // A lone step left over joins the one before, if it is near.
                if chunks.len() >= 2 && chunks[chunks.len() - 1].0 == chunks[chunks.len() - 1].1 {
                    let (_, last) = chunks.pop().expect("two or more");
                    let prev = chunks.last_mut().expect("one left");
                    if last - prev.0 < self.settings.merge_to + 2 && self.near_enough(prev.0, last) {
                        prev.1 = last;
                    } else {
                        chunks.push((last, last));
                    }
                }
                chunks.retain(|(a, b)| b > a);
                if !chunks.is_empty() {
                    let mut fix = Restep::default();
                    for (a, b) in &chunks {
                        let to = self.step_id(*a);
                        for k in a + 1..=*b {
                            fix.moves.push(Move { part: self.seq.slots[k].parts[0], to: Dest::Step(to) });
                        }
                    }
                    if let Some(target) = self.sound(&fix, &[]) {
                        let merged: usize = chunks.iter().map(|(a, b)| b - a).sum();
                        let reason = Reason::TinyRun { first: i + 1, steps: j - i + 1, into: j - i + 1 - merged };
                        out.push(self.make(Kind::Merge, reason, fix, &target, (j - i + 1) as u32, false));
                    }
                }
            }
            i = j + 1;
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then(a.key.cmp(&b.key)));
        out.truncate(24);
        out
    }

    // -- (c) sub-assemblies ----------------------------------------------------

    fn group_suggestions(&self) -> Vec<Candidate> {
        let total = self.model.len();
        let mut out = Vec::new();
        let mut taken: HashSet<PartInstanceId> = HashSet::new();
        let mut pieces: Vec<&Vec<PartInstanceId>> = self.graph.rigid().iter().filter(|p| p.len() >= self.settings.group_min).collect();
        pieces.sort_by_key(|p| std::cmp::Reverse(p.len()));
        for piece in pieces.into_iter().take(32) {
            // The whole model, or most of it, is no sub-assembly.
            if piece.len() * 10 > total * 6 || piece.iter().any(|p| taken.contains(p) || self.bad.contains(p)) {
                continue;
            }
            let slots: BTreeSet<usize> = piece.iter().map(|p| self.slot_of[p]).collect();
            let (first, last) = (*slots.iter().next().expect("not empty"), *slots.iter().next_back().expect("not empty"));
            let in_span: usize = (first..=last).map(|k| self.seq.slots[k].parts.len()).sum();
            let foreign = in_span - piece.len();
            let share = piece.len() as f32 / in_span as f32;
            if slots.len() < 3 || share >= 0.6 || last - first < 3 {
                continue;
            }
            let whole: HashSet<PartInstanceId> = piece.iter().copied().collect();
            // Where to gather it: where most of it already is, then where it
            // starts, then where it ends.
            let heaviest = slots.iter().copied().max_by_key(|k| (self.seq.slots[*k].parts.iter().filter(|p| whole.contains(p)).count(), std::cmp::Reverse(*k))).expect("not empty");
            let mut anchors = vec![heaviest, first, last];
            anchors.dedup();
            let mut found = None;
            for anchor in anchors {
                // What stands before the anchor, less the piece.
                let before = |q: PartInstanceId| !whole.contains(&q) && self.slot_of.get(&q).is_some_and(|k| *k <= anchor);
                let mut ordered: Vec<PartInstanceId> = piece.clone();
                ordered.sort_unstable();
                let pieces = ordered.len().div_ceil(self.settings.group_to.max(1));
                let Some(runs) = self.grow(&ordered, &before, pieces) else { continue };
                let id = self.step_id(anchor);
                let mut fix = Restep::default();
                for (k, run) in runs.iter().enumerate() {
                    fix.new_steps.push(NewStep { after: id });
                    for p in run {
                        fix.moves.push(Move { part: *p, to: Dest::New(k as u32) });
                    }
                }
                if let Some(target) = self.sound(&fix, &[]) {
                    found = Some((fix, target, runs.len()));
                    break;
                }
            }
            let Some((fix, target, into)) = found else { continue };
            let name = self.piece_name(piece);
            let reason = Reason::Scattered { parts: piece.len(), steps: slots.len(), span: last - first + 1, foreign, into, name };
            taken.extend(piece.iter().copied());
            out.push(self.make(Kind::Group, reason, fix, &target, piece.len() as u32, false));
        }
        out
    }

    /// What to call a rigid piece: the model's name for it when it has one.
    fn piece_name(&self, piece: &[PartInstanceId]) -> String {
        let mut names: BTreeMap<String, usize> = BTreeMap::new();
        for p in piece {
            if let Some(sub) = self.model.get(*p).and_then(|i| self.model.submodel(i.submodel)) {
                if sub.id != litor_model::SubmodelId::ROOT && !sub.name.trim().is_empty() {
                    *names.entry(sub.name.trim().to_owned()).or_default() += 1;
                }
            }
        }
        names.into_iter().max_by_key(|(_, n)| *n).map_or_else(|| "Sub-assembly".to_owned(), |(name, _)| name)
    }

    // -- (d) the pages -----------------------------------------------------------

    fn layout_suggestions(&self, doc: &InstructionDocument, measure: &dyn Measure) -> Vec<Candidate> {
        let numbers = doc.numbers(self.model);
        let boxes = subbuild::Boxes::new(doc, self.model);
        let counts: HashMap<StepId, usize> = {
            let mut m = HashMap::new();
            for inst in self.model.iter() {
                *m.entry(inst.step).or_default() += 1;
            }
            m
        };
        let mut out = Vec::new();
        let mut paged: HashSet<PageId> = HashSet::new();
        for (pi, page) in doc.pages.iter().enumerate() {
            let n = pi + 1;
            let steps_here: Vec<StepId> = page.steps().collect();
            for block in &page.blocks {
                match &block.kind {
                    BlockKind::Step { step } => {
                        let Some(number) = numbers.main.get(step).copied() else { continue };
                        let tiles = boxes.block_tiles(*step, &block.style).len();
                        let need = grid::picture_need_mm(counts.get(step).copied().unwrap_or(0));
                        let fit = layout::step_layout(block.rect, &block.style, number, tiles);
                        let cut = block.style.show_parts && fit.shown < tiles;
                        let small = fit.picture_shown && fit.picture.w.min(fit.picture.h) < need;
                        if !(cut || small) || paged.contains(&page.id) {
                            continue;
                        }
                        // The one change a page can make: a sheet to itself.
                        let own = Template::OnePerPage;
                        let Some(first) = own.grid(&doc.preset).and_then(|g| g.cells(&doc.preset).first().copied()) else { continue };
                        let roomy = layout::step_layout(first, &block.style, number, tiles);
                        let ok = (!block.style.show_parts || roomy.shown >= tiles)
                            && (!roomy.picture_shown || roomy.picture.w.min(roomy.picture.h) >= need);
                        let already = matches!(page.layout, super::PageLayout::Steps { per_page: 1, .. });
                        if !ok || already || steps_here.len() < 2 {
                            continue;
                        }
                        let build_number = self.model.step_index(*step).map_or(number, |i| i + 1);
                        let reason = if cut {
                            Reason::PartsBoxCut { step: build_number, page: n, shown: fit.shown, of: tiles }
                        } else {
                            Reason::PictureSmall { step: build_number, page: n, mm: fit.picture.w.min(fit.picture.h).round() as u32, need: need.round() as u32 }
                        };
                        paged.insert(page.id);
                        out.push(Suggestion {
                            key: format!("Layout:page:{}:{}", page.id.0, if cut { "cut" } else { "small" }),
                            kind: Kind::Layout,
                            reason,
                            fix: Fix::Layout(LayoutFix::PageTemplate { page: page.id, template: own }),
                            shifts: Vec::new(),
                            steps: (self.seq.slots.len(), self.seq.slots.len()),
                            touches: steps_here.clone(),
                            estimated: false,
                            score: Kind::Layout.weight() + if cut { 20 } else { 10 },
                        });
                    }
                    BlockKind::Text { text } | BlockKind::Callout { text } => {
                        let pad = if matches!(block.kind, BlockKind::Callout { .. }) { layout::NOTE_PAD_MM } else { 0.0 };
                        let room = RectMm::new(0.0, 0.0, block.rect.w - 2.0 * pad, block.rect.h - 2.0 * pad);
                        let pt = block.style.text_pt;
                        let runs_out = |pt: f32| {
                            let size = pt * layout::PT_MM;
                            let (w, h) = measure.text(text.trim_end(), size, room.w.max(size));
                            !text.trim().is_empty() && (w > room.w + 0.5 || h > room.h + 0.5)
                        };
                        if !runs_out(pt) {
                            continue;
                        }
                        let mut fit = pt;
                        while fit > layout::MIN_TEXT_PT && runs_out(fit) {
                            fit = ((fit - 0.5) * 2.0).round() / 2.0;
                        }
                        if fit < layout::MIN_TEXT_PT || runs_out(fit) {
                            continue;
                        }
                        out.push(Suggestion {
                            key: format!("Layout:text:{}", block.id.0),
                            kind: Kind::Layout,
                            reason: Reason::TextOverflow { page: n, pt: (pt * 10.0).round() / 10.0, fit },
                            fix: Fix::Layout(LayoutFix::TextSize { block: block.id, pt: fit }),
                            shifts: Vec::new(),
                            steps: (self.seq.slots.len(), self.seq.slots.len()),
                            touches: steps_here.clone(),
                            estimated: false,
                            score: Kind::Layout.weight() + 5,
                        });
                    }
                    _ => {}
                }
            }
        }
        out.sort_by(|a, b| b.score.cmp(&a.score).then(a.key.cmp(&b.key)));
        out.truncate(24);
        out
    }

    // -- choosing -------------------------------------------------------------------

    /// Two suggestions that touch a step or a part in common contradict
    /// each other: only one of them can be right about it.
    fn conflict(a: &Suggestion, b: &Suggestion) -> bool {
        if a.touches.iter().any(|s| b.touches.contains(s)) {
            return true;
        }
        let parts: HashSet<PartInstanceId> = a.parts().collect();
        b.parts().any(|p| parts.contains(&p))
    }

    /// The best that do not contradict one another: each kind keeps its
    /// share first, the rest of the room goes to the next best; the lot is
    /// then applied in the mind to the build, and any that spoils another
    /// is dropped.
    fn choose(&self, mut all: Vec<Candidate>) -> Vec<Suggestion> {
        all.sort_by(|a, b| b.score.cmp(&a.score).then(a.key.cmp(&b.key)));
        all.dedup_by(|a, b| a.key == b.key);
        let most = self.settings.most;
        let mut kept: Vec<Suggestion> = Vec::new();
        let mut per_kind: HashMap<Kind, usize> = HashMap::new();
        for pass in 0..2 {
            for c in &all {
                if kept.len() >= most || kept.iter().any(|k| k.key == c.key) {
                    continue;
                }
                if pass == 0 && per_kind.get(&c.kind).copied().unwrap_or(0) >= c.kind.quota() {
                    continue;
                }
                if kept.iter().any(|k| Self::conflict(k, c)) {
                    continue;
                }
                *per_kind.entry(c.kind).or_default() += 1;
                kept.push(c.clone());
            }
        }
        // Together: every one applied, in rank order, still holds every part.
        let mut seq = self.seq.clone();
        let mut sound: Vec<Suggestion> = Vec::new();
        for s in kept {
            match &s.fix {
                Fix::Restep(r) => {
                    let Some(next) = r.target(&seq) else { continue };
                    let now: HashSet<PartInstanceId> = self.violations(&next).into_iter().flat_map(|(_, p)| p).collect();
                    if now.iter().any(|p| !self.bad.contains(p)) {
                        continue;
                    }
                    seq = next;
                    sound.push(s);
                }
                Fix::Layout(_) => sound.push(s),
            }
        }
        sound.sort_by(|a, b| b.score.cmp(&a.score).then(a.key.cmp(&b.key)));
        sound
    }
}

// ---------------------------------------------------------------------------
// applying
// ---------------------------------------------------------------------------

/// Why a suggestion was not applied. Nothing has changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyError {
    /// The model's steps or parts are not what the suggestion was made
    /// for: review again.
    Stale,
    /// The edit would leave a part where nothing holds it.
    Unsound,
    /// The document has no such page or block any more.
    NoPage,
}

/// What applying did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Applied {
    /// Parts that went to another step.
    pub moved: usize,
    /// Steps made, and steps that went because nothing was left in them.
    pub made: usize,
    pub removed: usize,
    /// The document's pages were brought in line with the steps.
    pub relinked: bool,
}

/// The plan an edit makes of the model's steps as they are now.
fn plan_of(model: &Model, target: &Seq) -> Plan {
    let moved = target
        .slots
        .iter()
        .flat_map(|s| s.parts.iter().map(move |p| (s.id, *p)))
        .filter(|(step, p)| model.get(*p).map(|i| i.step) != *step)
        .count();
    let kept: HashSet<StepId> = target.slots.iter().filter_map(|s| s.id).collect();
    let steps: Vec<Planned> =
        target.slots.iter().map(|s| Planned { keep: s.id, parts: s.parts.clone(), assembly: None }).collect();
    let removed: Vec<StepId> = model.steps().iter().map(|s| s.id).filter(|id| !kept.contains(id)).collect();
    let generated = steps.iter().filter(|s| s.keep.is_none()).count();
    Plan { steps, removed, moved, generated, assemblies: 0, loose: Vec::new() }
}

/// Make a suggestion the build's own: **one** edit of the model's steps (one
/// undo), and the document brought in line with them when it is current —
/// or, for a layout fix, one change to one page or block.
///
/// Checked against the model as it is now, and refused with nothing changed
/// when it is not what the suggestion was made for, or when it would leave
/// a part where nothing holds it that something held before. `name` names a
/// step made, from its place in the build.
pub fn apply_suggestion(
    workspace: &mut Workspace,
    doc: Option<&mut InstructionDocument>,
    graph: &Graph,
    parts: &impl PartMetrics,
    suggestion: &Suggestion,
    name: impl Fn(usize) -> String,
) -> Result<Applied, ApplyError> {
    match &suggestion.fix {
        Fix::Layout(fix) => {
            let doc = doc.ok_or(ApplyError::NoPage)?;
            match fix {
                LayoutFix::PageTemplate { page, template } => {
                    if !doc.set_page_template(workspace.model(), *page, Some(*template)) {
                        return Err(ApplyError::NoPage);
                    }
                }
                LayoutFix::TextSize { block, pt } => {
                    let b = doc.block_mut(*block).ok_or(ApplyError::NoPage)?;
                    b.style.text_pt = *pt;
                }
            }
            Ok(Applied { moved: 0, made: 0, removed: 0, relinked: false })
        }
        Fix::Restep(fix) => {
            let (plan, current) = {
                let model = workspace.model();
                let seq = Seq::of(model);
                let held = Holding::new(model, graph, parts, []);
                let loose = loose_parts(model, graph, &held);
                let holding = held.with_loose(loose);
                let unheld = |s: &Seq| -> HashSet<PartInstanceId> {
                    let at = s.place_of();
                    let mut out = HashSet::new();
                    for (i, slot) in s.slots.iter().enumerate() {
                        let before = |q: PartInstanceId| at.get(&q).is_some_and(|k| *k < i);
                        out.extend(holding.unreached_by(&slot.parts, &before));
                    }
                    out
                };
                // Every step and part it names must still be there, and the
                // steps its parts are in must be the ones it was made for.
                let target = fix.target(&seq).ok_or(ApplyError::Stale)?;
                for shift in &suggestion.shifts {
                    let ok = shift.parts.iter().all(|p| model.get(*p).is_some_and(|i| i.step == shift.step));
                    if !ok {
                        return Err(ApplyError::Stale);
                    }
                }
                let before = unheld(&seq);
                let after = unheld(&target);
                if after.iter().any(|p| !before.contains(p)) {
                    return Err(ApplyError::Unsound);
                }
                let plan = plan_of(model, &target);
                if !plan.fits(model) {
                    return Err(ApplyError::Stale);
                }
                (plan, doc.as_ref().is_some_and(|d| d.is_current(model)))
            };
            let (made, removed, moved) = (plan.generated, plan.removed.len(), plan.moved);
            if !workspace.apply_steps(&plan, name) {
                return Err(ApplyError::Stale);
            }
            let mut relinked = false;
            if let (Some(doc), true) = (doc, current) {
                let revision = doc.source.revision;
                doc.relink(workspace.model(), revision);
                relinked = true;
            }
            Ok(Applied { moved, made, removed, relinked })
        }
    }
}

#[cfg(test)]
mod tests;
