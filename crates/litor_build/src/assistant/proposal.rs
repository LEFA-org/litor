//! A [`Proposal`]: a list of changes from a **closed vocabulary**, each
//! checked by the local engines, and applied only as one undoable edit.
//!
//! The rule everything here serves: **no item is applicable unless it was
//! verified locally, against the model as it is now.** A proposal may be
//! written by the rules in [`super::reinforce`] or, later, by a language
//! model; it is plain data either way ([`serde`]), it holds no state, and
//! [`Proposal::validate`] gives the same answer to the same model. Parts are
//! named by their LDraw designation, never by a catalog index, so a proposal
//! written elsewhere means what it says here.
//!
//! What is checked, for the items that need it:
//!
//! | check | asked of |
//! |---|---|
//! | part exists | the library has the designation |
//! | colour exists | the colour is a known one, and the part is made in it when the library knows |
//! | target | the part being changed is in the model and not locked |
//! | seats | an added part is joined to the parts it says, by connectors the engine confirms |
//! | clear | nothing is in the way, by the face-level collision check |
//! | keeps | every connector the old part used is still used |
//! | steps | the build order still holds the part when its step comes |

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use litor_model::{PartId, PartInstance, PartInstanceId, Placement, StepId};
use litor_parts::Catalog;
use serde::{Deserialize, Serialize};

use super::weakness::WeakKind;
use crate::{Edit, Workspace, recommend, replace};

/// Who wrote a proposal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Origin {
    /// The rules in this crate.
    #[default]
    Local,
    /// Something else — a language model. Checked exactly the same.
    External,
}

/// One change. The vocabulary is closed: there is nothing a proposal can do
/// to a model that is not one of these.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// A new part, by designation, at a place. `joins` are the parts it is
    /// said to be attached to: it is applicable only if the engine seats it
    /// on every one of them.
    Add {
        part: String,
        colour: u16,
        at: Placement,
        #[serde(default)]
        step: Option<StepId>,
        #[serde(default)]
        joins: Vec<PartInstanceId>,
    },
    /// A part swapped for another in the same place, keeping its id.
    Replace {
        target: PartInstanceId,
        part: String,
        #[serde(default)]
        colour: Option<u16>,
    },
    Recolour {
        target: PartInstanceId,
        colour: u16,
    },
    Remove {
        target: PartInstanceId,
    },
    /// A part moved or turned to another place.
    Move {
        target: PartInstanceId,
        to: Placement,
    },
}

impl Change {
    /// The part this changes, when it changes one that is there.
    pub fn target(&self) -> Option<PartInstanceId> {
        match self {
            Self::Add { .. } => None,
            Self::Replace { target, .. } | Self::Recolour { target, .. } | Self::Remove { target } | Self::Move { target, .. } => Some(*target),
        }
    }
}

/// What a proposal is about, for the text a person reads. A proposal written
/// by a rule here names it; one written elsewhere may leave it out and rely
/// on its own `title` and `reason`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "topic", rename_all = "snake_case")]
pub enum Topic {
    /// A weak spot of this kind, strengthened this way.
    Reinforce { weak: WeakKind, how: Fix },
    /// Parts of one kind swapped for another the model already uses.
    Simplify { from: String, to: String, parts: usize },
    /// Parts swapped for a more common one.
    Common { from: String, to: String, parts: usize },
    /// Colours the library does not know, put right.
    Colours { parts: usize },
    /// Parts joined to nothing, seated.
    Loose { parts: usize },
    /// Parts placed twice in one place.
    Duplicates { parts: usize },
    /// Parts swapped for ones that cost less by BrickLink's stock average
    /// (`crate::cost`), or painted a colour that costs less. Written by
    /// [`super::savings`], from prices it was handed and never from ones it
    /// made up.
    Cheaper(Saving),
}

/// What kind of swap a [`Topic::Cheaper`] is.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "look", rename_all = "snake_case")]
pub enum Look {
    /// Another part number for the same part: the same shape, the same
    /// connectors, so nothing looks different.
    Same,
    /// A part of another shape that keeps every connector. It fills this
    /// much of the box the old one did (percent).
    Shape { fit_percent: u8 },
    /// The same part in another, more common colour: the model looks
    /// different.
    Colour,
}

/// The numbers of a cheaper swap: per part, before and after, in a currency.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Saving {
    /// LDraw part numbers.
    pub from: String,
    pub to: String,
    pub colour_from: u16,
    pub colour_to: u16,
    /// Parts it swaps, all of the one line.
    pub parts: usize,
    pub currency: String,
    /// BrickLink's stock average for one, now and after.
    pub before: f64,
    pub after: f64,
    pub look: Look,
    /// Connectors of the old part the new one keeps, and the old one had.
    pub kept: usize,
    pub of: usize,
    /// When the later of the two prices was fetched (seconds since 1970).
    pub priced_at: u64,
}

impl Saving {
    /// What one part saves.
    pub fn per_part(&self) -> f64 {
        self.before - self.after
    }

    /// What `n` parts save.
    pub fn total(&self, n: usize) -> f64 {
        self.per_part() * n as f64
    }

    /// What it saves, as a share of what it costs now.
    pub fn percent(&self) -> f64 {
        if self.before > 0.0 { 100.0 * self.per_part() / self.before } else { 0.0 }
    }

    /// Whether the model looks different afterwards.
    pub fn changes_look(&self) -> bool {
        !matches!(self.look, Look::Same)
    }
}

/// How a weak spot is strengthened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fix {
    /// A plate over free studs on both sides.
    Bridge,
    /// A second pin in a free hole beside the first.
    SecondPin,
    /// A pin with friction ridges for a plain one.
    FrictionPin,
    /// A longer part that spans two connections.
    Longer,
}

/// The numbers behind a reinforcement, all estimates: across the weak join,
/// before and after.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Estimate {
    /// Connectors seated across the join.
    pub connectors: (u32, u32),
    /// What the join is estimated to hold, N·mm ([`crate::load::TABLE`]).
    pub holds_nmm: (f32, f32),
    /// The moment gravity puts on it, N·mm.
    pub moment_nmm: f32,
    /// How far the weight hangs from the join, mm.
    pub lever_mm: f32,
    /// What hangs there.
    pub hanging_g: f32,
    pub hanging_parts: u32,
}

impl Estimate {
    /// Moment over holding, before and after. `None` where nothing is
    /// estimated to hold at all.
    pub fn ratios(&self) -> (Option<f32>, Option<f32>) {
        let r = |h: f32| (h > 0.0).then(|| self.moment_nmm / h);
        (r(self.holds_nmm.0), r(self.holds_nmm.1))
    }
}

/// A set of changes to approve, with the reason for them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proposal {
    /// Stable for one request: the UI keys on it.
    pub id: String,
    #[serde(default)]
    pub origin: Origin,
    /// One line, English.
    pub title: String,
    /// What is wrong and why this helps, in plain language, English.
    pub reason: String,
    #[serde(default)]
    pub topic: Option<Topic>,
    #[serde(default)]
    pub estimate: Option<Estimate>,
    /// Where to look, world LDU.
    #[serde(default)]
    pub focus: Option<[f32; 3]>,
    pub changes: Vec<Change>,
}

/// How a check came out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Status {
    Pass,
    /// Applicable, but worth saying.
    Warn,
    /// Not applicable.
    Fail,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CheckKind {
    Part,
    Colour,
    Target,
    Seats,
    Clear,
    Keeps,
    Steps,
}

/// What a check found. Structured, so the interface can say it in its own
/// language; `Display` is the English.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum Note {
    /// The part is in the library.
    PartFound,
    UnknownPart(String),
    ColourFound,
    UnknownColour(u16),
    /// The library lists the part, and not in this colour.
    NotMadeIn(u16),
    TargetFound,
    NoTarget,
    Locked,
    Seated { connectors: usize, parts: usize },
    NotSeated,
    MissingJoin(PartInstanceId),
    NoStep,
    Clear,
    Collides { parts: usize },
    Kept { kept: usize, used: usize },
    Loses { kept: usize, used: usize },
    /// Parts left with nothing holding them if this part goes.
    Strands { parts: usize },
    StepsQuiet,
    /// Nothing built by this step holds it. 1-based.
    UnheldAtStep { step: usize },
    /// Parts held only by what changes would be held by nothing, from this step.
    StrandedFromStep { parts: usize, step: usize },
    /// Two items change one part, or one item is in another's way.
    Conflict,
}

impl std::fmt::Display for Note {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::PartFound => write!(f, "The part is in the library"),
            Self::UnknownPart(p) => write!(f, "No part {p} in the library"),
            Self::ColourFound => write!(f, "The colour exists"),
            Self::UnknownColour(c) => write!(f, "Colour {c} is not one the library knows"),
            Self::NotMadeIn(c) => write!(f, "The part is not made in colour {c}"),
            Self::TargetFound => write!(f, "The part is there and not locked"),
            Self::NoTarget => write!(f, "The part is no longer in the model"),
            Self::Locked => write!(f, "The part is locked"),
            Self::Seated { connectors, parts } => write!(f, "Seats {connectors} connectors on {parts} parts"),
            Self::NotSeated => write!(f, "Would not be joined to anything"),
            Self::MissingJoin(id) => write!(f, "Does not seat on #P-{:04}, as the proposal says", id.0),
            Self::NoStep => write!(f, "No such step"),
            Self::Clear => write!(f, "Runs into nothing"),
            Self::Collides { parts } => write!(f, "Runs into {parts} parts"),
            Self::Kept { kept, used } => write!(f, "Keeps every connector in use ({kept} of {used})"),
            Self::Loses { kept, used } => write!(f, "Keeps only {kept} of the {used} connectors in use"),
            Self::Strands { parts } => write!(f, "{parts} parts would be left held by nothing"),
            Self::StepsQuiet => write!(f, "The build order is unchanged"),
            Self::UnheldAtStep { step } => write!(f, "Nothing built by step {step} holds it"),
            Self::StrandedFromStep { parts, step } => write!(f, "{parts} parts would be held by nothing from step {step}"),
            Self::Conflict => write!(f, "Conflicts with another item"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Check {
    pub kind: CheckKind,
    pub status: Status,
    pub note: Note,
}

/// What the engines found about one item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ItemReport {
    pub checks: Vec<Check>,
}

impl ItemReport {
    /// Nothing failed. Only an applicable item can be applied.
    pub fn applicable(&self) -> bool {
        self.checks.iter().all(|c| c.status != Status::Fail)
    }

    /// The first thing that failed, for the line shown beside a greyed item.
    pub fn failure(&self) -> Option<&Check> {
        self.checks.iter().find(|c| c.status == Status::Fail)
    }

    pub fn warnings(&self) -> impl Iterator<Item = &Check> {
        self.checks.iter().filter(|c| c.status == Status::Warn)
    }
}

/// What a set of changes does, in counts. The cost line says what it is:
/// nothing is priced yet, so every proposal is cost-neutral by default.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Impact {
    pub added: usize,
    pub removed: usize,
    pub replaced: usize,
    pub recoloured: usize,
    pub moved: usize,
    /// Steps whose parts change, in build order.
    pub steps: Vec<StepId>,
    /// How many different parts the model uses, before and after.
    pub kinds: (usize, usize),
}

impl Impact {
    pub fn changes(&self) -> usize {
        self.added + self.removed + self.replaced + self.recoloured + self.moved
    }
}

/// Every item of a proposal, checked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Verified {
    pub items: Vec<ItemReport>,
    /// What all of it would do.
    pub impact: Impact,
}

impl Verified {
    /// How many items can be applied.
    pub fn applicable(&self) -> usize {
        self.items.iter().filter(|i| i.applicable()).count()
    }
}

/// What applying did.
#[derive(Debug, Clone, PartialEq)]
pub struct Applied {
    /// The parts made, in the order of the items that made them.
    pub added: Vec<PartInstanceId>,
    /// Every part the edit touched, for selecting.
    pub touched: Vec<PartInstanceId>,
    pub impact: Impact,
}

/// Why nothing was applied. The model is as it was.
#[derive(Debug, Clone, PartialEq)]
pub enum Refused {
    /// Nothing was ticked.
    Nothing,
    /// This item did not verify against the model as it is now.
    NotVerified { item: usize, note: Note },
    /// The ticked items get in each other's way.
    Conflict { note: Note },
}

/// Resolves designations once each.
struct Lookup<'a> {
    catalog: &'a Catalog,
    parts: RefCell<HashMap<String, Option<PartId>>>,
}

impl<'a> Lookup<'a> {
    fn new(catalog: &'a Catalog) -> Self {
        Self { catalog, parts: RefCell::new(HashMap::new()) }
    }

    fn part(&self, designation: &str) -> Option<PartId> {
        *self.parts.borrow_mut().entry(designation.to_owned()).or_insert_with(|| self.catalog.find_redirecting(designation))
    }
}

/// Whether the library knows `code`, and whether `part` is made in it.
fn colour_check(catalog: &Catalog, part: PartId, code: u16) -> Check {
    let known = catalog.color_name(code) != "Unknown" || catalog.palette().iter().any(|c| c.code == code);
    let (status, note) = if !known {
        (Status::Fail, Note::UnknownColour(code))
    } else if catalog.colors_for(part).is_some_and(|(made, _)| !made.is_empty() && !made.contains(&code)) {
        (Status::Fail, Note::NotMadeIn(code))
    } else {
        (Status::Pass, Note::ColourFound)
    };
    Check { kind: CheckKind::Colour, status, note }
}

fn check(kind: CheckKind, status: Status, note: Note) -> Check {
    Check { kind, status, note }
}

impl Proposal {
    /// A proposal from the rules here.
    pub fn local(id: impl Into<String>, title: impl Into<String>, reason: impl Into<String>, changes: Vec<Change>) -> Self {
        Self {
            id: id.into(),
            origin: Origin::Local,
            title: title.into(),
            reason: reason.into(),
            topic: None,
            estimate: None,
            focus: None,
            changes,
        }
    }

    /// Check every item against the model as it is. Pure: the same model
    /// gives the same answer, and nothing is changed.
    pub fn validate(&self, workspace: &Workspace, catalog: &Catalog) -> Verified {
        let lookup = Lookup::new(catalog);
        let items: Vec<ItemReport> = self.changes.iter().map(|c| ItemReport { checks: verify(workspace, catalog, &lookup, c) }).collect();
        let all = vec![true; self.changes.len()];
        Verified { items, impact: self.impact(workspace, catalog, &all) }
    }

    /// What the ticked items would do, in counts.
    pub fn impact(&self, workspace: &Workspace, catalog: &Catalog, ticked: &[bool]) -> Impact {
        let model = workspace.model();
        let lookup = Lookup::new(catalog);
        let on = |i: usize| ticked.get(i).copied().unwrap_or(false);
        let mut impact = Impact::default();
        let mut steps: HashSet<StepId> = HashSet::new();
        let mut kinds: HashMap<PartId, i64> = HashMap::new();
        for inst in model.iter() {
            *kinds.entry(inst.part).or_default() += 1;
        }
        let before = kinds.len();
        for (i, change) in self.changes.iter().enumerate().filter(|(i, _)| on(*i)) {
            let old = change.target().and_then(|t| model.get(t));
            match change {
                Change::Add { part, step, joins, .. } => {
                    impact.added += 1;
                    let at = step.or_else(|| joins.iter().filter_map(|j| model.get(*j)).map(|j| j.step).next());
                    steps.extend(at);
                    if let Some(p) = lookup.part(part) {
                        *kinds.entry(p).or_default() += 1;
                    }
                }
                Change::Replace { part, .. } => {
                    impact.replaced += 1;
                    if let Some(old) = old {
                        steps.insert(old.step);
                        *kinds.entry(old.part).or_default() -= 1;
                        if let Some(p) = lookup.part(part) {
                            *kinds.entry(p).or_default() += 1;
                        }
                    }
                }
                Change::Recolour { .. } => {
                    impact.recoloured += 1;
                    steps.extend(old.map(|o| o.step));
                }
                Change::Remove { .. } => {
                    impact.removed += 1;
                    if let Some(old) = old {
                        steps.insert(old.step);
                        *kinds.entry(old.part).or_default() -= 1;
                    }
                }
                Change::Move { .. } => {
                    impact.moved += 1;
                    steps.extend(old.map(|o| o.step));
                }
            }
            let _ = i;
        }
        let mut steps: Vec<StepId> = steps.into_iter().collect();
        steps.sort_by_key(|s| model.step_index(*s).unwrap_or(usize::MAX));
        impact.steps = steps;
        impact.kinds = (before, kinds.values().filter(|n| **n > 0).count());
        impact
    }

    /// Apply the ticked items as **one** undoable edit.
    ///
    /// The items are checked again against the model as it is when this is
    /// called, whatever `validate` said before: a model that changed in the
    /// meantime is a different question. Any ticked item that does not
    /// verify, or that gets in another's way, refuses the whole — the model
    /// is then exactly as it was.
    pub fn apply(&self, workspace: &mut Workspace, catalog: &Catalog, ticked: &[bool]) -> Result<Applied, Refused> {
        let on = |i: usize| ticked.get(i).copied().unwrap_or(false);
        if !(0..self.changes.len()).any(on) {
            return Err(Refused::Nothing);
        }
        let lookup = Lookup::new(catalog);
        for (i, change) in self.changes.iter().enumerate().filter(|(i, _)| on(*i)) {
            let checks = verify(workspace, catalog, &lookup, change);
            if let Some(failed) = checks.iter().find(|c| c.status == Status::Fail) {
                return Err(Refused::NotVerified { item: i, note: failed.note.clone() });
            }
        }
        let chosen: Vec<&Change> = self.changes.iter().enumerate().filter(|(i, _)| on(*i)).map(|(_, c)| c).collect();
        if let Some(note) = conflict(workspace, catalog, &lookup, &chosen) {
            return Err(Refused::Conflict { note });
        }
        let impact = self.impact(workspace, catalog, ticked);

        let mut adds: Vec<Edit> = Vec::new();
        let mut paints: Vec<Edit> = Vec::new();
        let mut moves: Vec<Edit> = Vec::new();
        let mut removes: Vec<Edit> = Vec::new();
        let mut swaps: Vec<Edit> = Vec::new();
        let mut added = Vec::new();
        let mut touched = Vec::new();
        for change in chosen {
            match change {
                Change::Add { part, colour, at, step, joins } => {
                    let Some(part) = lookup.part(part) else { continue };
                    let neighbour = joins.iter().filter_map(|j| workspace.model.get(*j)).next().map(|n| (n.step, n.submodel));
                    let step = step
                        .filter(|s| workspace.model.step(*s).is_some())
                        .or_else(|| neighbour.map(|n| n.0))
                        .unwrap_or_else(|| workspace.model.first_step());
                    let id = workspace.model.allocate_id();
                    let mut inst = super::seat::probe(part, *at);
                    inst.id = id;
                    inst.color = *colour;
                    inst.step = step;
                    if let Some(n) = neighbour {
                        inst.submodel = n.1;
                    }
                    added.push(id);
                    touched.push(id);
                    adds.push(Edit::Add(inst));
                }
                Change::Replace { target, part, colour } => {
                    let (Some(part), Some(old)) = (lookup.part(part), workspace.model.get(*target).cloned()) else { continue };
                    let new = PartInstance { part, color: colour.unwrap_or(old.color), ..old.clone() };
                    touched.push(*target);
                    removes.push(Edit::Remove(old));
                    swaps.push(Edit::Add(new));
                }
                Change::Recolour { target, colour } => {
                    if let Some(old) = workspace.model.get(*target) {
                        touched.push(*target);
                        paints.push(Edit::Paint { id: *target, from: old.color, to: *colour });
                    }
                }
                Change::Remove { target } => {
                    if let Some(old) = workspace.model.get(*target).cloned() {
                        removes.push(Edit::Remove(old));
                    }
                }
                Change::Move { target, to } => {
                    if let Some(old) = workspace.model.get(*target) {
                        touched.push(*target);
                        moves.push(Edit::Transform { id: *target, from: old.placement, to: *to });
                    }
                }
            }
        }
        // New parts first, then what changes in place, then what goes, then
        // what comes in under an old id: a swap is a removal and an addition
        // and must be taken in that order.
        let mut edits = adds;
        edits.extend(paints);
        edits.extend(moves);
        edits.extend(removes);
        edits.extend(swaps);
        match Edit::of(edits) {
            Some(edit) => workspace.commit(catalog, edit),
            None => return Err(Refused::Nothing),
        }
        Ok(Applied { added, touched, impact })
    }
}

/// The checks for one item.
fn verify(workspace: &Workspace, catalog: &Catalog, lookup: &Lookup<'_>, change: &Change) -> Vec<Check> {
    let model = workspace.model();
    let mut checks = Vec::new();
    // A target that is there and free to edit.
    let target = |checks: &mut Vec<Check>, id: PartInstanceId, moving: bool| -> Option<PartInstance> {
        let Some(inst) = model.get(id) else {
            checks.push(check(CheckKind::Target, Status::Fail, Note::NoTarget));
            return None;
        };
        if workspace.guard(&[id], moving).is_err() {
            checks.push(check(CheckKind::Target, Status::Fail, Note::Locked));
            return None;
        }
        checks.push(check(CheckKind::Target, Status::Pass, Note::TargetFound));
        Some(inst.clone())
    };
    let part_of = |checks: &mut Vec<Check>, designation: &str| -> Option<PartId> {
        match lookup.part(designation) {
            Some(p) => {
                checks.push(check(CheckKind::Part, Status::Pass, Note::PartFound));
                Some(p)
            }
            None => {
                checks.push(check(CheckKind::Part, Status::Fail, Note::UnknownPart(designation.to_owned())));
                None
            }
        }
    };
    match change {
        Change::Add { part, colour, at, step, joins } => {
            let Some(part) = part_of(&mut checks, part) else { return checks };
            checks.push(colour_check(catalog, part, *colour));
            let (joined, mates) = super::seat::joins_of(workspace, catalog, part, *at);
            if joined.is_empty() {
                checks.push(check(CheckKind::Seats, Status::Fail, Note::NotSeated));
            } else if let Some(missing) = joins.iter().find(|j| !joined.contains(j)) {
                checks.push(check(CheckKind::Seats, Status::Fail, Note::MissingJoin(*missing)));
            } else {
                checks.push(check(CheckKind::Seats, Status::Pass, Note::Seated { connectors: mates.len(), parts: joined.len() }));
            }
            let inst = super::seat::probe(part, *at);
            let blockers = workspace.blockers_of(catalog, &inst);
            checks.push(if blockers.is_empty() {
                check(CheckKind::Clear, Status::Pass, Note::Clear)
            } else {
                check(CheckKind::Clear, Status::Fail, Note::Collides { parts: blockers.len() })
            });
            let step = step.or_else(|| joined.iter().filter_map(|j| model.get(*j)).map(|j| j.step).next()).unwrap_or_else(|| model.first_step());
            checks.push(match model.step_index(step) {
                None => check(CheckKind::Steps, Status::Fail, Note::NoStep),
                Some(at) => {
                    let held = joined.iter().filter_map(|j| model.get(*j)).filter_map(|j| model.part_step_index(j)).any(|k| k <= at);
                    if held {
                        check(CheckKind::Steps, Status::Pass, Note::StepsQuiet)
                    } else {
                        check(CheckKind::Steps, Status::Warn, Note::UnheldAtStep { step: at + 1 })
                    }
                }
            });
        }
        Change::Replace { target: id, part, colour } => {
            let old = target(&mut checks, *id, false);
            let new_part = part_of(&mut checks, part);
            let (Some(old), Some(new_part)) = (old, new_part) else { return checks };
            checks.push(colour_check(catalog, new_part, colour.unwrap_or(old.color)));
            let swapped = PartInstance { part: new_part, color: colour.unwrap_or(old.color), ..old.clone() };
            let blockers = workspace.blockers_of(catalog, &swapped);
            checks.push(if blockers.is_empty() {
                check(CheckKind::Clear, Status::Pass, Note::Clear)
            } else {
                check(CheckKind::Clear, Status::Fail, Note::Collides { parts: blockers.len() })
            });
            let fit = recommend::fits(workspace, catalog, *id, &[new_part]);
            if let Some(fit) = fit.first() {
                checks.push(if fit.kept == fit.used {
                    check(CheckKind::Keeps, Status::Pass, Note::Kept { kept: fit.kept, used: fit.used })
                } else {
                    check(CheckKind::Keeps, Status::Fail, Note::Loses { kept: fit.kept, used: fit.used })
                });
            }
            let impact = replace::step_impact(workspace, catalog, &[swapped]);
            if impact.is_quiet() {
                checks.push(check(CheckKind::Steps, Status::Pass, Note::StepsQuiet));
            } else if let Some(u) = impact.unheld.first() {
                let step = model.step_index(u.step).map_or(1, |k| k + 1);
                checks.push(check(CheckKind::Steps, Status::Warn, Note::UnheldAtStep { step }));
            } else if let Some(first) = impact.stranded.iter().filter_map(|(_, s)| model.step_index(*s)).min() {
                checks.push(check(CheckKind::Steps, Status::Warn, Note::StrandedFromStep { parts: impact.stranded.len(), step: first + 1 }));
            }
        }
        Change::Recolour { target: id, colour } => {
            if let Some(old) = target(&mut checks, *id, false) {
                checks.push(colour_check(catalog, old.part, *colour));
            }
        }
        Change::Remove { target: id } => {
            if target(&mut checks, *id, false).is_some() {
                let stranded = stranded_by_removing(workspace, *id);
                checks.push(if stranded == 0 {
                    check(CheckKind::Keeps, Status::Pass, Note::StepsQuiet)
                } else {
                    check(CheckKind::Keeps, Status::Warn, Note::Strands { parts: stranded })
                });
            }
        }
        Change::Move { target: id, to } => {
            let Some(old) = target(&mut checks, *id, true) else { return checks };
            let moved = PartInstance { placement: *to, ..old.clone() };
            let blockers = workspace.blockers_of(catalog, &moved);
            checks.push(if blockers.is_empty() {
                check(CheckKind::Clear, Status::Pass, Note::Clear)
            } else {
                check(CheckKind::Clear, Status::Fail, Note::Collides { parts: blockers.len() })
            });
            // What it joined where it was, it joins where it goes — less
            // itself, which is not in the index twice.
            let was = workspace.joined_at(catalog, &old);
            let now = workspace.joined_at(catalog, &moved);
            if let Some(lost) = was.iter().find(|w| !now.contains(w)) {
                let _ = lost;
                let kept = was.iter().filter(|w| now.contains(w)).count();
                checks.push(check(CheckKind::Keeps, Status::Fail, Note::Loses { kept, used: was.len() }));
            } else if now.is_empty() {
                checks.push(check(CheckKind::Seats, Status::Fail, Note::NotSeated));
            } else {
                checks.push(check(CheckKind::Seats, Status::Pass, Note::Seated { connectors: now.len(), parts: now.len() }));
            }
        }
    }
    checks
}

/// How many parts would be left with nothing holding them were `id` taken
/// out: parts it holds that no other part holds.
fn stranded_by_removing(workspace: &Workspace, id: PartInstanceId) -> usize {
    let sockets = workspace.sockets();
    let own: Vec<litor_snap::Socket> = sockets.of_owner(id).map(|(_, s)| *s).collect();
    let mut around = recommend::owners_near(sockets, own.iter().map(|s| s.pos), recommend::REACH);
    around.insert(id);
    let held = recommend::holds(&recommend::index_of(sockets, &around));
    let Some(mine) = held.get(&id) else { return 0 };
    mine.iter().filter(|n| held.get(n).is_some_and(|by| by.iter().all(|b| *b == id))).count()
}

/// Whether the chosen items get in each other's way, and how.
fn conflict(workspace: &Workspace, catalog: &Catalog, lookup: &Lookup<'_>, chosen: &[&Change]) -> Option<Note> {
    let mut seen: HashSet<PartInstanceId> = HashSet::new();
    let mut gone: HashSet<PartInstanceId> = HashSet::new();
    for c in chosen {
        if let Some(t) = c.target() {
            if !seen.insert(t) {
                return Some(Note::Conflict);
            }
            if matches!(c, Change::Remove { .. }) {
                gone.insert(t);
            }
        }
    }
    // An added part that is to sit on one that goes.
    if chosen.iter().any(|c| matches!(c, Change::Add { joins, .. } if joins.iter().any(|j| gone.contains(j)))) {
        return Some(Note::Conflict);
    }
    // The new and the changed against each other, by the index's boxes.
    let model = workspace.model();
    let mut probe = workspace.occ.clone();
    let mut fresh: Vec<PartInstance> = Vec::new();
    for (i, c) in chosen.iter().enumerate() {
        match c {
            Change::Add { part, colour, at, .. } => {
                if let Some(p) = lookup.part(part) {
                    let mut inst = super::seat::probe(p, *at);
                    inst.id = PartInstanceId(u64::MAX - 1 - i as u64);
                    inst.color = *colour;
                    fresh.push(inst);
                }
            }
            Change::Replace { target, part, colour } => {
                if let (Some(p), Some(old)) = (lookup.part(part), model.get(*target)) {
                    probe.remove(old, catalog.size(old.part).extent());
                    fresh.push(PartInstance { part: p, color: colour.unwrap_or(old.color), ..old.clone() });
                }
            }
            Change::Move { target, to } => {
                if let Some(old) = model.get(*target) {
                    probe.remove(old, catalog.size(old.part).extent());
                    fresh.push(PartInstance { placement: *to, ..old.clone() });
                }
            }
            Change::Remove { target } => {
                if let Some(old) = model.get(*target) {
                    probe.remove(old, catalog.size(old.part).extent());
                }
            }
            Change::Recolour { .. } => {}
        }
    }
    let ids: HashSet<PartInstanceId> = fresh.iter().map(|f| f.id).collect();
    for inst in &fresh {
        let extent = catalog.size(inst.part).extent();
        if probe.blockers(inst, extent).iter().any(|b| ids.contains(b) && *b != inst.id) {
            return Some(Note::Conflict);
        }
        probe.insert(inst, extent);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_proposal_round_trips_through_json_and_names_parts_by_designation() {
        let p = Proposal {
            id: "p1".into(),
            origin: Origin::External,
            title: "A plate over the join".into(),
            reason: "Two plates are joined by one stud.".into(),
            topic: Some(Topic::Reinforce { weak: WeakKind::SingleAttachment, how: Fix::Bridge }),
            estimate: None,
            focus: Some([1.0, 2.0, 3.0]),
            changes: vec![
                Change::Add {
                    part: "3020".into(),
                    colour: 4,
                    at: Placement::Grid { pos: litor_model::Pos::new(0, -8, 0), orient: litor_model::Orientation::IDENTITY },
                    step: None,
                    joins: vec![PartInstanceId(1), PartInstanceId(2)],
                },
                Change::Replace { target: PartInstanceId(3), part: "2780".into(), colour: None },
                Change::Recolour { target: PartInstanceId(3), colour: 1 },
                Change::Remove { target: PartInstanceId(4) },
            ],
        };
        let json = serde_json::to_string(&p).expect("serialises");
        assert!(json.contains("\"3020\"") && json.contains("\"kind\":\"add\""), "{json}");
        let back: Proposal = serde_json::from_str(&json).expect("reads back");
        assert_eq!(back, p);
    }

    #[test]
    fn an_external_proposal_may_leave_out_what_the_rules_fill_in() {
        let json = r#"{"id":"x","title":"t","reason":"r","changes":[{"kind":"recolour","target":7,"colour":4}]}"#;
        let p: Proposal = serde_json::from_str(json).expect("reads");
        assert_eq!(p.origin, Origin::Local);
        assert!(p.topic.is_none() && p.estimate.is_none());
    }

    #[test]
    fn a_failed_check_makes_an_item_unapplicable_and_a_warning_does_not() {
        let ok = ItemReport { checks: vec![check(CheckKind::Part, Status::Pass, Note::PartFound), check(CheckKind::Steps, Status::Warn, Note::UnheldAtStep { step: 2 })] };
        assert!(ok.applicable());
        assert_eq!(ok.warnings().count(), 1);
        let bad = ItemReport { checks: vec![check(CheckKind::Clear, Status::Fail, Note::Collides { parts: 2 })] };
        assert!(!bad.applicable());
        assert_eq!(bad.failure().map(|c| c.kind), Some(CheckKind::Clear));
    }
}
