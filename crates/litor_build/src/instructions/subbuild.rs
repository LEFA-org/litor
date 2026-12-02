//! Sub-builds: an assembly built once and placed several times.
//!
//! Printed instructions do not show a wing built twice as twice the steps.
//! They frame the wing's steps once — a callout, or a run of them over a
//! page when it is long — with "×2" in its corner, list the parts for one
//! wing, and picture one wing. The step that puts the wings on then shows
//! the model with both attached, and its parts box holds the finished wing
//! with "×2" under it, not the wing's last few parts.
//!
//! The model holds no such thing: an import builds a file placed twice in
//! one step as two copies whose parts share the file's steps (see
//! `litor_io::ldr::from_ldr`). So a sub-build is read off the model: a run
//! of steps whose parts are all in copies of one assembly, as many of each
//! part in every copy. Where the copies' last step joins a step of the
//! model around them, that step is the one placing them; otherwise the
//! run's last step is, and it is shown twice — inside the frame as the
//! copy's last step, and outside it as the step that attaches the copies.
//!
//! A run whose placing step is itself built inside another run (a wing
//! twice on each of two arms) is not framed on its own: its steps print as
//! plain steps with every copy's parts, which is still the right count.

use std::collections::{BTreeMap, HashMap, HashSet};

use litor_model::{Model, PartId, PartInstance, PartInstanceId, StepId, SubmodelId};

use super::{BlockKind, BlockStyle, InstructionDocument, PartsLine};

/// One sub-build read off the model.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SubBuild {
    /// The assembly's name, as the file calls it.
    pub name: String,
    /// Every copy placed, in id order. The first is the one pictured.
    pub copies: Vec<SubmodelId>,
    /// The steps built inside the frame, in build order: the copies' own,
    /// and the placing step when the copies' last step is part of it.
    pub steps: Vec<StepId>,
    /// The step that attaches the copies.
    pub placed: StepId,
}

impl SubBuild {
    pub fn times(&self) -> usize {
        self.copies.len()
    }
}

/// The finished copy a placing step's parts box shows, and how many.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Assembly {
    pub copy: SubmodelId,
    pub times: usize,
}

/// What a step block's parts box holds: the parts it adds, and the
/// assembly it attaches when it places a sub-build.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StepTiles {
    pub lines: Vec<PartsLine>,
    pub assembly: Option<Assembly>,
}

impl StepTiles {
    /// How many tiles: the assembly's and one a line.
    pub fn len(&self) -> usize {
        self.lines.len() + usize::from(self.assembly.is_some())
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// An assembly and the ones it sits in, the model first.
fn chain(model: &Model, mut id: SubmodelId) -> Vec<SubmodelId> {
    let mut out = vec![id];
    for _ in 0..64 {
        match model.submodel(id).and_then(|s| s.parent) {
            Some(parent) => {
                out.push(parent);
                id = parent;
            }
            None => break,
        }
    }
    out.reverse();
    out
}

/// Every part in an assembly and the ones inside it, counted by part and
/// colour.
type Contents = BTreeMap<(u16, u16), u32>;

/// What each assembly holds, all the way down.
fn contents(model: &Model) -> HashMap<SubmodelId, Contents> {
    let mut out: HashMap<SubmodelId, Contents> = HashMap::new();
    for inst in model.iter() {
        for id in chain(model, inst.submodel) {
            *out.entry(id).or_default().entry((inst.part.0, inst.color)).or_default() += 1;
        }
    }
    out
}

/// The copies a step's parts are all in, when they are: assemblies of one
/// name holding the same parts in the same colours — in this step and in
/// all — two or more of them. The most copies wins, and of as many, the
/// outermost: a wing whose tip is its own file is still the wing built
/// twice.
fn copies_in(model: &Model, whole: &HashMap<SubmodelId, Contents>, parts: &[&PartInstance]) -> Option<(Vec<SubmodelId>, String)> {
    let chains: Vec<Vec<SubmodelId>> = parts.iter().map(|p| chain(model, p.submodel)).collect();
    let shallowest = chains.iter().map(Vec::len).min()?;
    let mut best: Option<(Vec<SubmodelId>, String)> = None;
    for depth in 1..shallowest {
        let mut groups: BTreeMap<SubmodelId, Contents> = BTreeMap::new();
        for (part, chain) in parts.iter().zip(&chains) {
            *groups.entry(chain[depth]).or_default().entry((part.part.0, part.color)).or_default() += 1;
        }
        if groups.len() < 2 {
            continue;
        }
        let (first, contents) = groups.iter().next().expect("two or more");
        let Some(name) = model.submodel(*first).map(|s| s.name.clone()) else { continue };
        let all = whole.get(first);
        let alike = groups
            .iter()
            .all(|(id, g)| g == contents && whole.get(id) == all && model.submodel(*id).is_some_and(|s| s.name == name));
        if alike && best.as_ref().is_none_or(|(b, _)| groups.len() > b.len()) {
            best = Some((groups.keys().copied().collect(), name));
        }
    }
    best
}

/// Whether a part is in one of these copies or an assembly inside one.
fn in_copies(model: &Model, copies: &[SubmodelId], part: &PartInstance) -> bool {
    copies.iter().any(|c| model.submodel_contains(*c, part.submodel))
}

/// Every sub-build in the model, in build order.
pub fn sub_builds(model: &Model) -> Vec<SubBuild> {
    let mut by_step: HashMap<StepId, Vec<&PartInstance>> = HashMap::new();
    for inst in model.iter() {
        by_step.entry(inst.step).or_default().push(inst);
    }
    let order: Vec<StepId> = model.steps().iter().map(|s| s.id).filter(|s| by_step.contains_key(s)).collect();
    let whole = contents(model);
    let per: Vec<Option<(Vec<SubmodelId>, String)>> = order.iter().map(|s| copies_in(model, &whole, &by_step[s])).collect();

    let mut runs = Vec::new();
    let mut i = 0;
    while i < order.len() {
        let Some((copies, name)) = &per[i] else {
            i += 1;
            continue;
        };
        let mut j = i;
        while per.get(j + 1).and_then(Option::as_ref).is_some_and(|(c, _)| c == copies) {
            j += 1;
        }
        let mut steps = order[i..=j].to_vec();
        let placed = match order.get(j + 1) {
            Some(next) if by_step[next].iter().any(|p| in_copies(model, copies, p)) => {
                steps.push(*next);
                *next
            }
            _ => order[j],
        };
        runs.push(SubBuild { name: name.clone(), copies: copies.clone(), steps, placed });
        i = j + 1;
    }
    let inside: HashSet<StepId> = runs.iter().flat_map(|r| r.steps.iter().copied().filter(move |s| *s != r.placed)).collect();
    runs.retain(|r| !inside.contains(&r.placed));
    runs
}

/// What one copy adds in a step: its parts, one line per part and colour.
pub fn copy_lines(model: &Model, step: StepId, copy: SubmodelId) -> Vec<PartsLine> {
    super::lines_of(model, model.parts_in_step(step).filter(|p| model.submodel_contains(copy, p.submodel)))
}

/// The numbers a document prints its steps with.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Numbers {
    /// A step shown as a step block of its own, numbered among those.
    pub main: HashMap<StepId, usize>,
    /// A step inside a sub-build, numbered from 1 in it.
    pub sub: HashMap<StepId, usize>,
}

fn ids(copies: &[u32]) -> Vec<SubmodelId> {
    copies.iter().map(|c| SubmodelId(*c)).collect()
}

impl InstructionDocument {
    /// The sub-build blocks, in page order: their steps, copies, placing
    /// step and first number.
    fn sub_blocks(&self) -> impl Iterator<Item = (&[StepId], &[u32], StepId, u32)> + '_ {
        self.pages.iter().flat_map(|p| &p.blocks).filter_map(|b| match &b.kind {
            BlockKind::SubBuild { steps, copies, placed, first } => Some((steps.as_slice(), copies.as_slice(), *placed, *first)),
            _ => None,
        })
    }

    /// The numbers the pages print. Without sub-builds, every step that
    /// adds parts in turn ([`super::printed_numbers`]). With them, a step
    /// built only inside a sub-build is numbered there, from 1, and the
    /// steps outside run on without it: the reader's step 12 follows step
    /// 11 whatever was built in a frame between them.
    pub fn numbers(&self, model: &Model) -> Numbers {
        let mut sub = HashMap::new();
        for (steps, _, _, first) in self.sub_blocks() {
            for (i, s) in steps.iter().enumerate() {
                sub.insert(*s, first as usize + i);
            }
        }
        if sub.is_empty() {
            return Numbers { main: super::printed_numbers(model), sub };
        }
        let own: HashSet<StepId> = self.pages.iter().flat_map(|p| p.main_steps()).collect();
        let adding: HashSet<StepId> = model.iter().map(|i| i.step).collect();
        let mut n = 0;
        let mut main = HashMap::new();
        for step in model.steps() {
            let framed_only = sub.contains_key(&step.id) && !own.contains(&step.id);
            if framed_only {
                continue;
            }
            main.insert(step.id, n + 1);
            if adding.contains(&step.id) {
                n += 1;
            }
        }
        Numbers { main, sub }
    }

    /// The sub-build a step places, by its copies.
    pub fn placing(&self, step: StepId) -> Option<Vec<SubmodelId>> {
        self.sub_blocks().find(|(_, _, placed, _)| *placed == step).map(|(_, copies, _, _)| ids(copies))
    }

    /// What a step block's parts box holds. A step placing a sub-build
    /// holds the finished copy, "×N", and only the parts it adds besides.
    pub fn step_tiles(&self, model: &Model, step: StepId) -> StepTiles {
        Boxes::new(self, model).step_tiles(step)
    }

    /// What a step block's parts box shows: its tiles less any the builder
    /// left out of this block.
    pub fn block_tiles(&self, model: &Model, step: StepId, style: &BlockStyle) -> StepTiles {
        Boxes::new(self, model).block_tiles(step, style)
    }

    /// Every parts box the step pages print, with how many times the
    /// reader builds what it lists: a step block's once, a sub-build's
    /// steps once a copy. Added up, they are the whole build.
    pub fn printed_lists(&self, model: &Model) -> Vec<(Vec<PartsLine>, usize)> {
        let boxes = Boxes::new(self, model);
        let mut out = Vec::new();
        for block in self.pages.iter().flat_map(|p| &p.blocks) {
            match &block.kind {
                BlockKind::Step { step } => out.push((boxes.block_tiles(*step, &block.style).lines, 1)),
                BlockKind::SubBuild { steps, copies, .. } => {
                    let Some(copy) = copies.first() else { continue };
                    for s in steps {
                        out.push((boxes.copy_lines(*s, SubmodelId(*copy)), copies.len()));
                    }
                }
                _ => {}
            }
        }
        out
    }
}

/// A document's parts boxes, read in one pass over the model: what each
/// step adds, and which steps place a sub-build. For asking about every
/// step at once — the checks, the totals — without a pass a step.
pub struct Boxes<'m> {
    model: &'m Model,
    by_step: HashMap<StepId, Vec<&'m PartInstance>>,
    placing: HashMap<StepId, Vec<SubmodelId>>,
}

impl<'m> Boxes<'m> {
    pub fn new(doc: &InstructionDocument, model: &'m Model) -> Self {
        let mut by_step: HashMap<StepId, Vec<&PartInstance>> = HashMap::new();
        for inst in model.iter() {
            by_step.entry(inst.step).or_default().push(inst);
        }
        let mut placing = HashMap::new();
        for (_, copies, placed, _) in doc.sub_blocks() {
            if !copies.is_empty() {
                placing.entry(placed).or_insert_with(|| ids(copies));
            }
        }
        Self { model, by_step, placing }
    }

    /// The same before there are pages: the sub-builds about to be framed
    /// say which steps place them.
    pub(super) fn of_subs(model: &'m Model, subs: &[SubBuild]) -> Self {
        let mut by_step: HashMap<StepId, Vec<&PartInstance>> = HashMap::new();
        for inst in model.iter() {
            by_step.entry(inst.step).or_default().push(inst);
        }
        let mut placing = HashMap::new();
        for sub in subs {
            if !sub.copies.is_empty() {
                placing.entry(sub.placed).or_insert_with(|| sub.copies.clone());
            }
        }
        Self { model, by_step, placing }
    }

    fn parts(&self, step: StepId) -> impl Iterator<Item = &'m PartInstance> + '_ {
        self.by_step.get(&step).into_iter().flatten().copied()
    }

    /// What a step block's parts box holds; see
    /// [`InstructionDocument::step_tiles`].
    pub fn step_tiles(&self, step: StepId) -> StepTiles {
        match self.placing.get(&step) {
            Some(copies) => StepTiles {
                lines: super::lines_of(self.model, self.parts(step).filter(|p| !in_copies(self.model, copies, p))),
                assembly: Some(Assembly { copy: copies[0], times: copies.len() }),
            },
            None => StepTiles { lines: super::lines_of(self.model, self.parts(step)), assembly: None },
        }
    }

    /// What a step block's parts box shows: [`Boxes::step_tiles`] less the
    /// lines the builder left out of it ([`BlockStyle::hidden_parts`]). The
    /// finished copy of a sub-build the step places is not a line and stays.
    /// A line is left out when any part the builder hid is one of its own.
    pub fn block_tiles(&self, step: StepId, style: &BlockStyle) -> StepTiles {
        let mut tiles = self.step_tiles(step);
        if style.hidden_parts.is_empty() {
            return tiles;
        }
        let hidden: HashSet<PartInstanceId> = style.hidden_parts.iter().copied().collect();
        let keys: HashSet<(PartId, u16)> =
            self.parts(step).filter(|i| hidden.contains(&i.id)).map(|i| (i.part, i.color)).collect();
        tiles.lines.retain(|l| !keys.contains(&(l.part, l.color)));
        tiles
    }

    /// The parts of a step in one line of its parts box: what hiding the
    /// line is made of, in id order.
    pub fn line_members(&self, step: StepId, part: PartId, color: u16) -> Vec<PartInstanceId> {
        let mut ids: Vec<PartInstanceId> =
            self.parts(step).filter(|i| i.part == part && i.color == color).map(|i| i.id).collect();
        ids.sort();
        ids
    }

    /// What one copy adds in a step; see [`copy_lines`].
    pub fn copy_lines(&self, step: StepId, copy: SubmodelId) -> Vec<PartsLine> {
        super::lines_of(self.model, self.parts(step).filter(|p| self.model.submodel_contains(copy, p.submodel)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps, Template};

    /// A main model placing a wing twice in one step: the wing built in two
    /// steps, the second of them the step of the model that places it.
    const TWO_WINGS: &str = "\
0 FILE main.ldr
1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat
0 STEP
1 16 -40 -24 0 1 0 0 0 1 0 0 0 1 wing.ldr
1 16 40 -24 0 1 0 0 0 1 0 0 0 1 wing.ldr
0 STEP
1 4 0 -48 0 1 0 0 0 1 0 0 0 1 3001.dat
0 NOFILE
0 FILE wing.ldr
1 1 0 0 0 1 0 0 0 1 0 0 0 1 3022.dat
1 1 0 8 0 1 0 0 0 1 0 0 0 1 3022.dat
0 STEP
1 14 0 -8 0 1 0 0 0 1 0 0 0 1 3024.dat
0 STEP
0 NOFILE
";

    fn workspace(text: &str) -> crate::Workspace {
        let catalog = litor_parts::Catalog::new();
        let mut w = crate::Workspace::new();
        crate::import::into_workspace(&mut w, &catalog, &litor_io::ldr::from_ldr(text));
        w
    }

    #[test]
    fn a_wing_placed_twice_is_one_sub_build_of_two() {
        let w = workspace(TWO_WINGS);
        let m = w.model();
        let steps: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        assert_eq!(steps.len(), 4, "the brick, the wing's first step, the wings on, the top brick");
        let found = sub_builds(m);
        assert_eq!(found.len(), 1, "{found:?}");
        let wing = &found[0];
        assert_eq!(wing.name, "wing");
        assert_eq!(wing.times(), 2);
        assert_eq!(wing.steps, vec![steps[1], steps[2]], "the wing's own step, and its last, which places it");
        assert_eq!(wing.placed, steps[2]);
        // One copy's parts: two plates, then a tile.
        let first: usize = copy_lines(m, steps[1], wing.copies[0]).iter().map(|l| l.count).sum();
        assert_eq!(first, 2);
    }

    #[test]
    fn the_document_frames_it_and_its_lists_add_up_to_the_build() {
        let w = workspace(TWO_WINGS);
        let m = w.model();
        let steps: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        let doc = create_from_steps(m, Template::TwoPerPage);
        let framed: Vec<_> = doc.pages.iter().flat_map(|p| &p.blocks).filter(|b| matches!(b.kind, BlockKind::SubBuild { .. })).collect();
        assert_eq!(framed.len(), 1);
        // Saved and read back, the frame is the same frame.
        let back: InstructionDocument = serde_json::from_str(&serde_json::to_string(&doc).unwrap()).unwrap();
        assert_eq!(back, doc);
        // The placing step shows one wing, ×2, and nothing else.
        let tiles = doc.step_tiles(m, steps[2]);
        assert!(tiles.lines.is_empty(), "{tiles:?}");
        assert_eq!(tiles.assembly.map(|a| a.times), Some(2));
        // Numbered 1, 2 in the frame; the main steps run 1, 2, 3.
        let numbers = doc.numbers(m);
        assert_eq!((numbers.sub[&steps[1]], numbers.sub[&steps[2]]), (1, 2));
        assert_eq!((numbers.main[&steps[0]], numbers.main[&steps[2]], numbers.main[&steps[3]]), (1, 2, 3));
        assert!(!numbers.main.contains_key(&steps[1]), "built only in the frame");
        // Every list, times the copies it is built for, is the whole build.
        let mut total: BTreeMap<(u16, u16), usize> = BTreeMap::new();
        for (lines, times) in doc.printed_lists(m) {
            for l in lines {
                *total.entry((l.part.0, l.color)).or_default() += l.count * times;
            }
        }
        let whole: BTreeMap<(u16, u16), usize> =
            crate::bom::count(m.iter().map(|i| (i.part.0, i.color))).into_iter().map(|(k, n)| (k, n as usize)).collect();
        assert_eq!(total, whole);
    }

    #[test]
    fn copies_in_other_colours_are_not_one_build() {
        let text = TWO_WINGS.replace("1 16 40 -24 0", "1 2 40 -24 0").replace("1 1 0 0 0 1 0 0 0 1 0 0 0 1 3022.dat", "1 16 0 0 0 1 0 0 0 1 0 0 0 1 3022.dat");
        let w = workspace(&text);
        assert!(sub_builds(w.model()).is_empty(), "a red wing and a green one are two builds");
    }
}
