//! Checks over a document before it is printed: steps and layout.
//!
//! They look at what a document can know — which steps it shows, what each
//! adds, where its blocks sit on the paper — and nothing more. Whether the
//! real model goes together in this order is beyond them, and the checks
//! list says so.

use std::collections::{HashMap, HashSet};

use litor_model::{Model, StepId};

use super::{objects, BlockId, BlockKind, Change, InstructionDocument, PageId, PageLayout};

/// A step adding more than this is worth splitting.
pub const BIG_STEP: usize = 60;
/// A step page holding one step of at most this many parts has room to
/// spare.
pub const SMALL_STEP: usize = 4;
/// How far past the safe area a block may reach before it is called out,
/// in millimetres.
const SLACK_MM: f32 = 0.5;

/// How much a finding matters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Severity {
    /// Export waits until it is fixed.
    Blocking,
    /// Worth a look before printing.
    LookAt,
    /// Worth knowing.
    Note,
}

impl Severity {
    pub const ALL: [Self; 3] = [Self::Blocking, Self::LookAt, Self::Note];

    /// The heading the checks list groups it under.
    pub fn heading(self) -> &'static str {
        match self {
            Self::Blocking => "Blocks export",
            Self::LookAt => "Look at",
            Self::Note => "Notes",
        }
    }
}

/// Where a finding's link goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Target {
    /// A step, opened in Steps.
    Step(StepId),
    /// A block, selected on its page.
    Block { page: PageId, block: BlockId },
    /// A page, shown.
    Page(PageId),
    /// BUILD's steps panel: the parts no step holds are there.
    StepsPanel,
    /// Review changes, whose Update document draws the pictures again.
    Review,
}

impl Target {
    /// The words on the link.
    pub fn link(self) -> &'static str {
        match self {
            Self::Step(_) | Self::StepsPanel => "Open in Steps",
            Self::Block { .. } | Self::Page(_) => "Show on page",
            Self::Review => "Re-render",
        }
    }
}

/// One thing the checks found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Finding {
    pub severity: Severity,
    /// "Step 14 has no parts".
    pub title: String,
    /// "Feathers · Wings section".
    pub detail: String,
    pub target: Option<Target>,
}

/// "Step 9", "Steps 9-12", "Steps 3, 7 and 9".
fn steps_words(numbers: &[usize]) -> String {
    match numbers {
        [] => "Step".into(),
        [one] => format!("Step {one}"),
        many => {
            let run = many.windows(2).all(|w| w[1] == w[0] + 1);
            if run {
                format!("Steps {}-{}", many[0], many[many.len() - 1])
            } else if many.len() <= 3 {
                let (last, rest) = many.split_last().expect("not empty");
                let rest: Vec<String> = rest.iter().map(ToString::to_string).collect();
                format!("Steps {} and {last}", rest.join(", "))
            } else {
                format!("{} steps", many.len())
            }
        }
    }
}

/// A step block whose new parts, lifted out, or their arrow, run off its
/// picture: worth a look, never a reason to hold the export. Found by
/// whoever draws the picture, who alone knows its camera.
pub fn lift_leaves_picture(page: PageId, page_number: usize, block: BlockId, step_number: usize) -> Finding {
    Finding {
        severity: Severity::LookAt,
        title: format!("Step {step_number}'s lifted parts run off its picture"),
        detail: format!("Page {page_number} · frame the picture to fit, or lift them less far"),
        target: Some(Target::Block { page, block }),
    }
}

impl InstructionDocument {
    /// Everything worth fixing or knowing before this document is printed,
    /// most serious first.
    ///
    /// `pictures_frozen` is whether the step pictures still show the
    /// revision the document was made from (`true`) or the model as it is
    /// now — which decides how a model that has moved on is put.
    pub fn checks(&self, model: &Model, pictures_frozen: bool) -> Vec<Finding> {
        let mut out = Vec::new();
        let mut counts: HashMap<StepId, usize> = HashMap::new();
        let known: HashSet<StepId> = model.steps().iter().map(|s| s.id).collect();
        let mut loose = 0usize;
        for inst in model.iter() {
            *counts.entry(inst.step).or_default() += 1;
            if !known.contains(&inst.step) {
                loose += 1;
            }
        }
        let has_step_pages = self.pages.iter().any(|p| p.layout.is_steps());

        // -- blocks export -------------------------------------------------
        // Empty steps a page shows, a run of them as one finding: "Steps 1-7
        // have no parts" is one thing to fix, not seven.
        let empty: Vec<usize> = model
            .steps()
            .iter()
            .enumerate()
            .filter(|(_, s)| counts.get(&s.id).copied().unwrap_or(0) == 0 && self.page_of_step(s.id).is_some())
            .map(|(i, _)| i)
            .collect();
        let mut runs: Vec<Vec<usize>> = Vec::new();
        for i in empty {
            match runs.last_mut() {
                Some(run) if run.last() == Some(&(i - 1)) => run.push(i),
                _ => runs.push(vec![i]),
            }
        }
        for run in runs {
            let first = &model.steps()[run[0]];
            let section = self.section_of(model, first.id).map(|s| s.name.clone()).unwrap_or_default();
            let name = (run.len() == 1).then(|| own_name(run[0] + 1, &first.name)).flatten();
            let detail = match (name, section.is_empty()) {
                (Some(name), false) => format!("{name} · {section} section"),
                (Some(name), true) => name.to_owned(),
                (None, false) => format!("{section} section"),
                (None, true) => "Its page would show nothing new".into(),
            };
            let numbers: Vec<usize> = run.iter().map(|i| i + 1).collect();
            let verb = if run.len() == 1 { "has" } else { "have" };
            out.push(Finding {
                severity: Severity::Blocking,
                title: format!("{} {verb} no parts", steps_words(&numbers)),
                detail,
                target: Some(Target::Step(first.id)),
            });
        }
        for (i, page) in self.pages.iter().enumerate() {
            let gone = |b: &&super::PageBlock| match &b.kind {
                BlockKind::SubBuild { steps, .. } => steps.iter().any(|s| !known.contains(s)),
                kind => kind.step().is_some_and(|s| !known.contains(&s)),
            };
            if let Some(block) = page.blocks.iter().find(gone) {
                out.push(Finding {
                    severity: Severity::Blocking,
                    title: format!("Page {} shows a step the model no longer has", i + 1),
                    detail: "Update the document, or take the block off the page".into(),
                    target: Some(Target::Block { page: page.id, block: block.id }),
                });
            }
        }

        // -- look at --------------------------------------------------------
        if loose > 0 {
            out.push(Finding {
                severity: Severity::LookAt,
                title: if loose == 1 { "1 part is not in any step".into() } else { format!("{loose} parts are not in any step") },
                detail: "They would be missing from the pages".into(),
                target: Some(Target::StepsPanel),
            });
        }
        if has_step_pages {
            for (i, step) in model.steps().iter().enumerate() {
                if counts.get(&step.id).copied().unwrap_or(0) > 0 && self.page_of_step(step.id).is_none() {
                    out.push(Finding {
                        severity: Severity::LookAt,
                        title: format!("Step {} is on no page", i + 1),
                        detail: "Update the document to give it one".into(),
                        target: Some(Target::Step(step.id)),
                    });
                }
            }
        }
        if !self.is_current(model) {
            let mut numbers: Vec<usize> = self.review(model).iter().filter_map(Change::step_number).collect();
            numbers.sort_unstable();
            numbers.dedup();
            let from = if self.source.revision == 0 { "before the change".to_owned() } else { format!("rev {}", self.source.revision) };
            let (title, detail) = if pictures_frozen {
                let verb = if numbers.len() == 1 { "picture is" } else { "pictures are" };
                (format!("{} {verb} from {from}", steps_words(&numbers)), "The model changed since".to_owned())
            } else {
                (
                    format!("The steps changed since {from}"),
                    "The pictures show the current model; the pages do not follow yet".to_owned(),
                )
            };
            out.push(Finding { severity: Severity::LookAt, title, detail, target: Some(Target::Review) });
        }
        let safe = self.safe_area();
        let (w, h) = self.preset.dimensions_mm();
        for (i, page) in self.pages.iter().enumerate() {
            for block in &page.blocks {
                let r = match block.kind {
                    BlockKind::Arrow { from, to } => objects::arrow_rect(from, to),
                    _ => block.rect,
                };
                let over_edge = r.x < 0.0 || r.y < 0.0 || r.x + r.w > w || r.y + r.h > h;
                let outside = r.x < safe.x - SLACK_MM
                    || r.y < safe.y - SLACK_MM
                    || r.x + r.w > safe.x + safe.w + SLACK_MM
                    || r.y + r.h > safe.y + safe.h + SLACK_MM;
                if !over_edge && !outside {
                    continue;
                }
                let what = if block.kind.text().is_some() { "Text" } else { block.kind.label() };
                let (title, detail) = if over_edge {
                    (format!("{what} over the edge on page {}", i + 1), "Part of it would be cut off")
                } else {
                    (format!("{what} near the edge on page {}", i + 1), "Inside the trim, outside the safe area")
                };
                out.push(Finding {
                    severity: Severity::LookAt,
                    title,
                    detail: detail.into(),
                    target: Some(Target::Block { page: page.id, block: block.id }),
                });
            }
        }

        // -- notes ------------------------------------------------------------
        for (i, page) in self.pages.iter().enumerate() {
            let PageLayout::Steps { per_page, .. } = page.layout else { continue };
            let steps: Vec<StepId> = page.steps().collect();
            if per_page > 1
                && let [only] = steps.as_slice()
                && (1..=SMALL_STEP).contains(&counts.get(only).copied().unwrap_or(0))
            {
                let many = match per_page {
                    2 => "Two".to_owned(),
                    3 => "Three".to_owned(),
                    4 => "Four".to_owned(),
                    n => n.to_string(),
                };
                out.push(Finding {
                    severity: Severity::Note,
                    title: format!("Page {} holds one small step", i + 1),
                    detail: format!("{many} steps would fit"),
                    target: Some(Target::Page(page.id)),
                });
            }
        }
        // A step is named by the number Steps shows, since that is where
        // the link goes; when the pages print another, the detail says so.
        let printed = self.numbers(model).main;
        for (i, step) in model.steps().iter().enumerate() {
            let n = counts.get(&step.id).copied().unwrap_or(0);
            if n > BIG_STEP {
                let on_paper = printed.get(&step.id).copied().filter(|p| *p != i + 1 && self.page_of_step(step.id).is_some());
                out.push(Finding {
                    severity: Severity::Note,
                    title: format!("Step {} adds {n} parts", i + 1),
                    detail: match on_paper {
                        Some(p) => format!("Printed as step {p} · Consider splitting it"),
                        None => "Consider splitting it".into(),
                    },
                    target: Some(Target::Step(step.id)),
                });
            }
        }
        out.extend(self.layout_lint(model, &super::lint::Approx));
        out.sort_by_key(|f| f.severity);
        out
    }

    /// Whether anything stops this document being exported.
    pub fn blocks_export(&self, model: &Model) -> bool {
        self.checks(model, true).iter().any(|f| f.severity == Severity::Blocking)
    }

    /// The pages a section's steps are on, by index.
    pub fn pages_of_section(&self, model: &Model, section: super::SectionId) -> Vec<usize> {
        let Some(steps) = self.outline(model).into_iter().find(|(s, _)| s.id == section).map(|(_, s)| s) else {
            return Vec::new();
        };
        let mut pages: Vec<usize> = steps.iter().filter_map(|s| self.page_of_step(*s)).collect();
        pages.sort_unstable();
        pages.dedup();
        pages
    }
}

/// A step's own name, when it has one other than "Step 9".
fn own_name(number: usize, name: &str) -> Option<&str> {
    let name = name.trim();
    (!name.is_empty() && name != format!("Step {number}")).then_some(name)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps, Template};
    use crate::instructions::RectMm;
    use litor_model::{Orientation, PartId, PartInstance, Pos};

    /// Steps with these many parts each.
    fn model(parts: &[usize]) -> Model {
        let mut m = Model::new();
        for (s, n) in parts.iter().enumerate() {
            let step = if s == 0 { StepId::FIRST } else { m.add_step(format!("Step {}", s + 1)) };
            for p in 0..*n {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(
                    id,
                    PartId(0),
                    4,
                    Pos::from_cells((s * 8) as i32, (p * 3) as i32, 0),
                    Orientation::IDENTITY,
                    step,
                ));
            }
        }
        m
    }

    /// A document made while every step had parts, then the steps whose
    /// count is 0 here emptied into the last step: their blocks are still
    /// on the pages, showing nothing.
    fn emptied_after(parts: &[usize]) -> (Model, InstructionDocument) {
        let full: Vec<usize> = parts.iter().map(|n| (*n).max(1)).collect();
        let mut m = model(&full);
        let doc = create_from_steps(&m, Template::TwoPerPage);
        let last = m.steps().last().expect("a step").id;
        let steps: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        for (s, n) in parts.iter().enumerate() {
            if *n == 0 {
                let ids: Vec<_> = m.parts_in_step(steps[s]).map(|i| i.id).collect();
                for id in ids {
                    m.get_mut(id).expect("there").step = last;
                }
            }
        }
        (m, doc)
    }

    #[test]
    fn a_document_made_from_steps_leaves_the_empty_ones_out() {
        let m = model(&[0, 0, 8, 0, 8, 0]);
        let doc = create_from_steps(&m, Template::TwoPerPage);
        let found = doc.checks(&m, true);
        assert!(found.iter().all(|f| f.severity != Severity::Blocking), "{found:?}");
        assert!(!found.iter().any(|f| f.title.contains("on no page")), "an empty step is not missing: {found:?}");
    }

    #[test]
    fn a_fresh_document_from_good_steps_has_nothing_blocking() {
        let m = model(&[8, 8, 8, 8]);
        let doc = create_from_steps(&m, Template::TwoPerPage);
        let found = doc.checks(&m, true);
        assert!(found.iter().all(|f| f.severity != Severity::Blocking), "{found:?}");
        assert!(!doc.blocks_export(&m));
    }

    #[test]
    fn an_empty_step_on_a_page_blocks_export() {
        let (m, doc) = emptied_after(&[8, 0, 8]);
        let found = doc.checks(&m, true);
        let empty = found.iter().find(|f| f.title == "Step 2 has no parts").expect("found");
        assert_eq!(empty.severity, Severity::Blocking);
        assert_eq!(empty.target, Some(Target::Step(m.steps()[1].id)));
        assert_eq!(empty.target.unwrap().link(), "Open in Steps");
        assert!(doc.blocks_export(&m));
        assert_eq!(found[0].severity, Severity::Blocking, "most serious first");
    }

    #[test]
    fn a_run_of_empty_steps_is_one_finding() {
        let (m, doc) = emptied_after(&[0, 0, 0, 8, 0, 8]);
        let titles: Vec<String> =
            doc.checks(&m, true).into_iter().filter(|f| f.severity == Severity::Blocking).map(|f| f.title).collect();
        assert_eq!(titles, vec!["Steps 1-3 have no parts".to_owned(), "Step 5 has no parts".to_owned()]);
    }

    #[test]
    fn a_step_on_no_page_and_a_changed_model_are_looked_at() {
        let mut m = model(&[8, 8]);
        let doc = create_from_steps(&m, Template::OnePerPage);
        let new = m.add_step("Step 3");
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(40, 0, 0), Orientation::IDENTITY, new));
        let found = doc.checks(&m, true);
        assert!(found.iter().any(|f| f.title == "Step 3 is on no page" && f.severity == Severity::LookAt), "{found:?}");
        let old = found.iter().find(|f| f.target == Some(Target::Review)).expect("the pictures are older");
        assert_eq!(old.title, "Step 3 picture is from before the change");
        assert_eq!(old.target.unwrap().link(), "Re-render");
        let live = doc.checks(&m, false);
        assert!(live.iter().any(|f| f.title.starts_with("The steps changed since")));
    }

    #[test]
    fn blocks_near_or_over_the_edge_are_shown_on_their_page() {
        let m = model(&[8, 8]);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[2].id;
        let near = doc.add_block(page, BlockKind::Text { text: "Hi".into() }, RectMm::new(4.0, 50.0, 40.0, 8.0)).unwrap();
        let over = doc.add_block(page, BlockKind::Shape, RectMm::new(280.0, 50.0, 40.0, 8.0)).unwrap();
        let found = doc.checks(&m, true);
        let n = found.iter().find(|f| f.target == Some(Target::Block { page, block: near })).expect("near");
        assert_eq!(n.title, "Text near the edge on page 3");
        assert_eq!(n.detail, "Inside the trim, outside the safe area");
        let o = found.iter().find(|f| f.target == Some(Target::Block { page, block: over })).expect("over");
        assert_eq!(o.title, "Box over the edge on page 3");
        assert_eq!(o.target.unwrap().link(), "Show on page");
    }

    #[test]
    fn a_page_with_one_small_step_is_a_note() {
        let m = model(&[8, 8, 2]);
        let doc = create_from_steps(&m, Template::TwoPerPage);
        let found = doc.checks(&m, true);
        let note = found.iter().find(|f| f.severity == Severity::Note).expect("a note");
        assert_eq!(note.title, format!("Page {} holds one small step", doc.page_of_step(m.steps()[2].id).unwrap() + 1));
        assert_eq!(note.detail, "Two steps would fit");
    }

    #[test]
    fn step_words_read_naturally() {
        assert_eq!(steps_words(&[15, 16]), "Steps 15-16");
        assert_eq!(steps_words(&[3, 7, 9]), "Steps 3, 7 and 9");
        assert_eq!(steps_words(&[4]), "Step 4");
    }
}
