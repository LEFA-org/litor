//! Layout and legibility: what on a page overlaps, runs out of its box or
//! is too small to read once printed.
//!
//! It looks at the page as [`super::layout`] cuts it — the same rectangles
//! the app paints — and at words through a [`Measure`], since how wide a
//! line of text is depends on the font that sets it. The app hands in the
//! one it paints with; [`Approx`] is a measure that needs no font, a little
//! generous, for tests and for anything without one.
//!
//! Everything it finds is a Look at: a page with a note over a picture can
//! be what the builder meant, and nothing here stops an export.

use std::collections::HashSet;

use litor_model::{Model, SubmodelId};

use super::layout::{self, MIN_TEXT_PT, NOTE_PAD_MM, PT_MM};
use super::{BlockKind, Finding, InstructionDocument, PageBlock, RectMm, Severity, Target};

/// How far one box may run into another, or text out of its box, before it
/// is called out, in millimetres.
const SLACK_MM: f32 = 0.5;

/// How big a piece of text comes out.
pub trait Measure {
    /// The width and height of `text` set `size_mm` high (its em), wrapped
    /// at word breaks to `wrap_mm` wide. A word longer than that stays
    /// whole and makes the text wider.
    fn text(&self, text: &str, size_mm: f32, wrap_mm: f32) -> (f32, f32);
}

/// A measure from average letter widths, no font needed: about a half em a
/// letter, a full em for a Korean or Chinese one, lines an em and a quarter
/// apart. A touch wider than the bundled font sets, so what it passes fits.
#[derive(Debug, Clone, Copy, Default)]
pub struct Approx;

impl Approx {
    fn advance(c: char) -> f32 {
        match c {
            ' ' => 0.28,
            'i' | 'l' | 'j' | 't' | 'f' | 'r' | '.' | ',' | '\'' | '|' | '!' | ':' | ';' | 'I' => 0.32,
            'm' | 'w' | 'M' | 'W' => 0.85,
            c if c.is_ascii_uppercase() => 0.66,
            c if c.is_ascii() => 0.56,
            c if (c as u32) >= 0x1100 => 1.0,
            _ => 0.6,
        }
    }

    fn width(word: &str, size: f32) -> f32 {
        word.chars().map(Self::advance).sum::<f32>() * size
    }
}

impl Measure for Approx {
    fn text(&self, text: &str, size: f32, wrap: f32) -> (f32, f32) {
        let space = Self::advance(' ') * size;
        let mut widest: f32 = 0.0;
        let mut lines = 0usize;
        for paragraph in text.split('\n') {
            let mut line: f32 = 0.0;
            lines += 1;
            for word in paragraph.split(' ').filter(|w| !w.is_empty()) {
                let w = Self::width(word, size);
                if line > 0.0 && line + space + w > wrap {
                    widest = widest.max(line);
                    lines += 1;
                    line = w;
                } else {
                    line += if line > 0.0 { space + w } else { w };
                }
            }
            widest = widest.max(line);
        }
        (widest, lines as f32 * size * 1.25)
    }
}

/// Whether two rectangles share more than a sliver.
fn overlap(a: RectMm, b: RectMm) -> bool {
    let w = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let h = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    w > SLACK_MM && h > SLACK_MM
}

/// Whether `outer` holds all of `inner`.
fn holds(outer: RectMm, inner: RectMm) -> bool {
    inner.x >= outer.x - SLACK_MM
        && inner.y >= outer.y - SLACK_MM
        && inner.x + inner.w <= outer.x + outer.w + SLACK_MM
        && inner.y + inner.h <= outer.y + outer.h + SLACK_MM
}

/// What a finding calls a block: "Step 12", "Text", "Box".
fn what(block: &PageBlock, numbers: &super::Numbers) -> String {
    match &block.kind {
        BlockKind::Step { step } => numbers.main.get(step).map_or_else(|| "Step block".to_owned(), |n| format!("Step {n}")),
        kind if kind.text().is_some() => "Text".into(),
        _ => block.label().into(),
    }
}

impl InstructionDocument {
    /// Everything on the pages that overlaps, runs out of its box or is too
    /// small to print, page by page.
    pub fn layout_lint(&self, model: &Model, measure: &dyn Measure) -> Vec<Finding> {
        let numbers = self.numbers(model);
        let boxes = super::subbuild::Boxes::new(self, model);
        let mut out = Vec::new();
        for (i, page) in self.pages.iter().enumerate() {
            let n = i + 1;
            let at = |block: &PageBlock| Some(Target::Block { page: page.id, block: block.id });
            // -- blocks over blocks -------------------------------------------
            // An arrow is drawn over what it points at, a turn sign over
            // its step's picture, and a plain box round what it frames;
            // anything else on top of another block hides some of it.
            let solid: Vec<&PageBlock> = page.blocks.iter().filter(|b| !b.kind.overlays()).collect();
            for (a_at, a) in solid.iter().enumerate() {
                for b in &solid[a_at + 1..] {
                    let frame = |x: &PageBlock| matches!(x.kind, BlockKind::Shape) && !x.is_ruler();
                    let framed = (frame(a) && holds(a.rect, b.rect)) || (frame(b) && holds(b.rect, a.rect));
                    if framed || !overlap(a.rect, b.rect) {
                        continue;
                    }
                    out.push(Finding {
                        severity: Severity::LookAt,
                        title: format!("Blocks overlap on page {n}"),
                        detail: format!("{} and {}", what(a, &numbers), what(b, &numbers)),
                        target: at(b),
                    });
                }
            }
            for block in &page.blocks {
                match &block.kind {
                    // -- words ------------------------------------------------
                    BlockKind::Text { text } | BlockKind::Callout { text } => {
                        let pad = if matches!(block.kind, BlockKind::Callout { .. }) { NOTE_PAD_MM } else { 0.0 };
                        let pt = block.style.text_pt;
                        if pt < MIN_TEXT_PT {
                            out.push(Finding {
                                severity: Severity::LookAt,
                                title: format!("Text below {MIN_TEXT_PT} pt on page {n}"),
                                detail: format!("{} pt · Too small to read in print", (pt * 10.0).round() / 10.0),
                                target: at(block),
                            });
                        }
                        let room = RectMm::new(0.0, 0.0, block.rect.w - 2.0 * pad, block.rect.h - 2.0 * pad);
                        let size = pt * PT_MM;
                        let (w, h) = measure.text(text.trim_end(), size, room.w.max(size));
                        if !text.trim().is_empty() && (w > room.w + SLACK_MM || h > room.h + SLACK_MM) {
                            out.push(Finding {
                                severity: Severity::LookAt,
                                title: format!("Text runs out of its box on page {n}"),
                                detail: "Make the box bigger or the text smaller".into(),
                                target: at(block),
                            });
                        }
                    }
                    // -- parts boxes ------------------------------------------
                    BlockKind::Step { step } => {
                        let Some(number) = numbers.main.get(step).copied() else { continue };
                        let tiles = boxes.block_tiles(*step, &block.style).len();
                        let fit = layout::step_layout(block.rect, &block.style, number, tiles);
                        if fit.shown < tiles && block.style.show_parts {
                            out.push(Finding {
                                severity: Severity::LookAt,
                                title: format!("Step {number} shows {} of its {tiles} parts on page {n}", fit.shown),
                                detail: "Its parts box is full · Give the step more room".into(),
                                target: at(block),
                            });
                        }
                    }
                    BlockKind::SubBuild { steps, copies, .. } => {
                        let Some(copy) = copies.first().map(|c| SubmodelId(*c)) else { continue };
                        let frame = layout::sub_build_layout(block.rect, steps.len());
                        if frame.panels.len() < steps.len() {
                            out.push(Finding {
                                severity: Severity::LookAt,
                                title: format!("A sub-build on page {n} has more steps than room"),
                                detail: format!("{} of {} steps fit", frame.panels.len(), steps.len()),
                                target: at(block),
                            });
                        }
                        for (step, panel) in steps.iter().zip(&frame.panels) {
                            let number = numbers.sub.get(step).copied().unwrap_or(1);
                            let tiles = boxes.copy_lines(*step, copy).len();
                            let fit = layout::step_layout_sized(*panel, &block.style, number, tiles, layout::SUB_NUMBER_MM);
                            if fit.shown < tiles {
                                out.push(Finding {
                                    severity: Severity::LookAt,
                                    title: format!("Step {number} of a sub-build shows {} of its {tiles} parts on page {n}", fit.shown),
                                    detail: "Its parts box is full · Give the sub-build more room".into(),
                                    target: at(block),
                                });
                            }
                        }
                    }
                    // -- rulers -----------------------------------------------
                    BlockKind::Shape if block.is_ruler() => {
                        let (w, h) = self.preset.dimensions_mm();
                        let m = self.preset.margins();
                        let r = block.rect;
                        if r.x < m.left - SLACK_MM
                            || r.y < m.top - SLACK_MM
                            || r.x + r.w > w - m.right + SLACK_MM
                            || r.y + r.h > h - m.bottom + SLACK_MM
                        {
                            out.push(Finding {
                                severity: Severity::LookAt,
                                title: format!("The ruler on page {n} runs past the margins"),
                                detail: "A printer may not reach the edge of the paper · Move it in or make it shorter".into(),
                                target: at(block),
                            });
                        }
                    }
                    // -- pictures from files ----------------------------------
                    BlockKind::ImageFile { image } => {
                        if self.image(*image).is_none_or(|i| i.data.is_empty()) {
                            out.push(Finding {
                                severity: Severity::LookAt,
                                title: format!("An image on page {n} is missing"),
                                detail: "Its file was not saved with the project · Put the image in again".into(),
                                target: at(block),
                            });
                        }
                    }
                    _ => {}
                }
            }
        }
        out.extend(self.parts_list_gaps(model));
        out
    }

    /// What an export at `scale` does to the rulers on `pages` (indices):
    /// a ruler measures true only on paper printed at 100%. `scale` is the
    /// printed size over the page's own, `None` when the file says nothing
    /// a printer is bound to honour — a folder of PNG pages. Nothing when
    /// the pages hold no ruler, or the scale is 100% to a thousandth.
    pub fn ruler_scale_findings(&self, pages: &[usize], scale: Option<f32>) -> Vec<Finding> {
        if scale.is_some_and(|s| (s - 1.0).abs() <= 1e-3) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for &i in pages {
            let Some(page) = self.pages.get(i) else { continue };
            for block in page.blocks.iter().filter(|b| b.is_ruler()) {
                let n = i + 1;
                let (title, detail) = match scale {
                    Some(s) => (
                        format!("The ruler on page {n} prints at {}%", (s * 1000.0).round() / 10.0),
                        "It measures parts true only at 100% · Export at the page's own size".to_owned(),
                    ),
                    None => (
                        format!("The ruler on page {n} may not print at actual size"),
                        "PNG pages print true to size only where the program printing them honours their resolution · Export a PDF and print it at 100%"
                            .to_owned(),
                    ),
                };
                out.push(Finding { severity: Severity::LookAt, title, detail, target: Some(Target::Block { page: page.id, block: block.id }) });
            }
        }
        out
    }

    /// The whole build's parts list, when its pages leave lines out.
    fn parts_list_gaps(&self, model: &Model) -> Vec<Finding> {
        let blocks: Vec<(usize, &PageBlock)> = self
            .pages
            .iter()
            .enumerate()
            .flat_map(|(i, p)| p.blocks.iter().map(move |b| (i, b)))
            .filter(|(_, b)| matches!(b.kind, BlockKind::PartsList { step: None, .. }))
            .collect();
        let Some(&(last, _)) = blocks.last() else { return Vec::new() };
        let total = super::parts_list(model, None).len();
        let mut shown: HashSet<usize> = HashSet::new();
        for (_, block) in &blocks {
            let BlockKind::PartsList { from, .. } = block.kind else { continue };
            shown.extend(from as usize..(from as usize + layout::parts_capacity(block.rect)).min(total));
        }
        if shown.len() >= total {
            return Vec::new();
        }
        vec![Finding {
            severity: Severity::LookAt,
            title: format!("The parts list shows {} of {total} lines", shown.len()),
            detail: "Lay the document out again to give it the pages it needs".into(),
            target: Some(Target::Page(self.pages[last].id)),
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps, BlockStyle, Template};
    use litor_model::{Orientation, PartId, PartInstance, Pos, StepId};

    fn model(steps: usize, per: usize) -> Model {
        let mut m = Model::new();
        for s in 0..steps {
            let step = if s == 0 { StepId::FIRST } else { m.add_step(format!("Step {}", s + 1)) };
            for p in 0..per {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(id, PartId(p as u16), 4, Pos::from_cells((s * 8) as i32, (p * 3) as i32, 0), Orientation::IDENTITY, step));
            }
        }
        m
    }

    #[test]
    fn a_fresh_document_has_nothing_to_say() {
        let m = model(5, 3);
        for template in Template::ALL {
            let doc = create_from_steps(&m, template);
            assert!(doc.layout_lint(&m, &Approx).is_empty(), "{template:?}: {:?}", doc.layout_lint(&m, &Approx));
        }
    }

    #[test]
    fn overlaps_overflows_and_small_text_are_found_on_their_page() {
        let m = model(2, 2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[2].id;
        let over = doc.add_block(page, BlockKind::Text { text: "Hi".into() }, RectMm::new(40.0, 40.0, 30.0, 10.0)).unwrap();
        let long = doc
            .add_block(page, BlockKind::Callout { text: "Press the two plates together until they click".into() }, RectMm::new(200.0, 160.0, 20.0, 10.0))
            .unwrap();
        doc.block_mut(over).unwrap().style = BlockStyle { text_pt: 5.0, ..BlockStyle::default() };
        // A box round the note frames it: not an overlap.
        doc.add_block(page, BlockKind::Shape, RectMm::new(195.0, 155.0, 30.0, 20.0)).unwrap();
        let found = doc.layout_lint(&m, &Approx);
        let titles: Vec<(&str, Option<Target>)> = found.iter().map(|f| (f.title.as_str(), f.target)).collect();
        assert!(titles.contains(&("Blocks overlap on page 3", Some(Target::Block { page, block: over }))), "{found:?}");
        assert!(found.iter().any(|f| f.title == "Text below 7 pt on page 3" && f.detail.starts_with("5 pt")), "{found:?}");
        assert!(titles.contains(&("Text runs out of its box on page 3", Some(Target::Block { page, block: long }))), "{found:?}");
        assert_eq!(found.iter().filter(|f| f.title.starts_with("Blocks overlap")).count(), 3, "the text, the note and the box, each over the step: {found:?}");
    }

    #[test]
    fn a_step_with_more_parts_than_its_box_holds_says_so() {
        let m = model(1, 120);
        let doc = create_from_steps(&m, Template::ThreePerPage);
        let found = doc.layout_lint(&m, &Approx);
        assert!(found.iter().any(|f| f.title.starts_with("Step 1 shows ") && f.title.contains("of its 120 parts")), "{found:?}");
    }

    #[test]
    fn a_ruler_is_no_frame_and_says_when_it_will_not_measure_true() {
        let m = model(2, 2);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let page = doc.pages[2].id;
        // Over the step block: a ruler hides what is under it, as any block.
        let over = doc.add_ruler(page, [20.0, 40.0], 4).unwrap();
        let found = doc.layout_lint(&m, &Approx);
        assert!(found.iter().any(|f| f.title == "Blocks overlap on page 3" && f.detail.contains("Ruler")), "{found:?}");
        doc.remove_block(over);
        // In the foot of the page, past the margin: said.
        let low = doc.add_ruler(page, [20.0, 200.0], 8).unwrap();
        let found = doc.layout_lint(&m, &Approx);
        assert!(
            found.iter().any(|f| f.title == "The ruler on page 3 runs past the margins" && f.target == Some(Target::Block { page, block: low })),
            "{found:?}"
        );
        // Exported: at 100% nothing; at 97% or as PNG pages, a Look at on
        // the page with the ruler and no other.
        let all: Vec<usize> = (0..doc.pages.len()).collect();
        assert!(doc.ruler_scale_findings(&all, Some(1.0)).is_empty());
        assert!(doc.ruler_scale_findings(&all, Some(0.9999)).is_empty());
        let shrunk = doc.ruler_scale_findings(&all, Some(0.97));
        assert_eq!(shrunk.len(), 1);
        assert_eq!(shrunk[0].title, "The ruler on page 3 prints at 97%");
        assert_eq!(doc.ruler_scale_findings(&all, None).len(), 1);
        assert!(doc.ruler_scale_findings(&[0, 1], None).is_empty(), "not on the pages exported");
    }

    #[test]
    fn approx_wraps_at_words_and_counts_lines() {
        let (w, h) = Approx.text("one two three", 4.0, 1000.0);
        assert!(w > 20.0 && w < 35.0, "{w}");
        assert!((h - 5.0).abs() < 1e-3);
        let (_, wrapped) = Approx.text("one two three", 4.0, 12.0);
        assert!((wrapped - 15.0).abs() < 1e-3, "three lines: {wrapped}");
    }
}
