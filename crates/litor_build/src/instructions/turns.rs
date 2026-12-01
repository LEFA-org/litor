//! "Turn the model": a sign by a step whose view swings round.
//!
//! A printed manual draws each step from where the step is best seen, and
//! when that changes a lot from one step to the next — the model shown from
//! its back, or from underneath — it puts a round arrow by the step so the
//! reader turns the model in their hands before looking for the new parts.
//!
//! Made with the document, a sign goes by every step block whose view has
//! turned more than [`TURN_YAW`] round, or over from above to below, from
//! the step block before it. After that it is a block like any other: the
//! builder moves it, deletes it, or adds one with the toolbar, and a
//! re-layout puts each back by its step ([`Carried`]) — where it was in the
//! step's block, or at its corner if it had not been moved. Laying out again
//! never puts back one that was deleted.

use std::collections::HashMap;

use litor_model::{Model, StepId};

use super::subbuild::Boxes;
use super::{layout, BlockKind, BlockStyle, InstructionDocument, PageBlock, RectMm};

/// The view a step with no saved view is drawn from, yaw and pitch in
/// radians: the app's orbit camera as it starts, framed on the model.
pub const DEFAULT_VIEW: [f32; 2] = [-0.9, 0.55];

/// How far round, in radians, the view turns before a step gets a sign:
/// sixty degrees.
pub const TURN_YAW: f32 = std::f32::consts::FRAC_PI_3;

/// How far a view has to tip, from above the model to below it or back,
/// to count as turning it over: thirty degrees.
pub const FLIP_PITCH: f32 = std::f32::consts::FRAC_PI_6;

/// The sign's side, in millimetres: a fifth of its step's picture, between
/// these.
pub const SIGN_MM: (f32, f32) = (12.0, 18.0);

/// A view's yaw and pitch: the block's own camera, the step's saved view,
/// or [`DEFAULT_VIEW`].
pub fn view_of(model: &Model, step: StepId, own: Option<[f32; 6]>) -> [f32; 2] {
    own.or_else(|| model.step(step).and_then(|s| s.camera)).map_or(DEFAULT_VIEW, |c| [c[3], c[4]])
}

/// An angle brought into -π..π.
fn wrapped(a: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (a + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

/// Whether the reader has to turn the model going from one view to the
/// next, and if so whether clockwise, seen from above. The camera going
/// one way round is the model turning the other way in the reader's hands.
pub fn turn_between(from: [f32; 2], to: [f32; 2]) -> Option<bool> {
    let yaw = wrapped(to[0] - from[0]);
    let flipped = from[1].signum() != to[1].signum() && (to[1] - from[1]).abs() > FLIP_PITCH;
    (yaw.abs() > TURN_YAW || flipped).then_some(yaw >= 0.0)
}

/// Where a step block's sign goes: the top right corner of its picture.
pub fn sign_rect(block: RectMm, style: &BlockStyle, number: usize, tiles: usize) -> RectMm {
    let picture = layout::step_layout(block, style, number, tiles).picture;
    let side = (picture.w.min(picture.h) * 0.2).clamp(SIGN_MM.0, SIGN_MM.1);
    RectMm::new(picture.x + picture.w - side, picture.y, side, side)
}

impl InstructionDocument {
    /// Put a turn sign by each step block whose view has turned from the
    /// step block before it, page by page, where it has none yet; with
    /// `only`, by those steps alone. Returns how many were put down.
    pub fn mark_turns(&mut self, model: &Model, only: Option<&[StepId]>) -> usize {
        let numbers = self.numbers(model);
        let boxes = Boxes::new(self, model);
        let signed: Vec<StepId> = self
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .filter_map(|b| match b.kind {
                BlockKind::Turn { step, .. } => Some(step),
                _ => None,
            })
            .collect();
        let mut wanted = Vec::new();
        let mut before: Option<[f32; 2]> = None;
        for page in &self.pages {
            for block in &page.blocks {
                let BlockKind::Step { step } = block.kind else { continue };
                let view = view_of(model, step, block.style.camera);
                if let Some(from) = before
                    && let Some(clockwise) = turn_between(from, view)
                    && only.is_none_or(|o| o.contains(&step))
                    && !signed.contains(&step)
                {
                    let number = numbers.main.get(&step).copied().unwrap_or(1);
                    let rect = sign_rect(block.rect, &block.style, number, boxes.step_tiles(step).len());
                    wanted.push((page.id, step, clockwise, rect));
                }
                before = Some(view);
            }
        }
        let n = wanted.len();
        for (page, step, clockwise, rect) in wanted {
            self.add_block(page, BlockKind::Turn { step, clockwise }, rect);
        }
        n
    }
}

/// Turn signs lifted off the step pages while they are cut again, each with
/// where it sat in its step's block.
pub(super) struct Carried {
    signs: Vec<(PageBlock, Place)>,
}

/// Where a sign sat.
enum Place {
    /// At its step's corner, where it was put down.
    Corner,
    /// Moved by the builder: its top left corner as shares of its step
    /// block's width and height.
    Share(f32, f32),
    /// Not by its step's block.
    Loose,
}

impl Carried {
    /// The signs on the step pages, and where each sat.
    pub(super) fn take(doc: &InstructionDocument, model: &Model) -> Self {
        let numbers = doc.numbers(model);
        let boxes = Boxes::new(doc, model);
        let mut signs = Vec::new();
        for page in doc.pages.iter().filter(|p| p.layout.is_steps()) {
            for block in &page.blocks {
                let BlockKind::Turn { step, .. } = block.kind else { continue };
                let host = page.blocks.iter().find(|b| b.kind == BlockKind::Step { step });
                let place = match host {
                    Some(host) => {
                        let number = numbers.main.get(&step).copied().unwrap_or(1);
                        let corner = sign_rect(host.rect, &host.style, number, boxes.step_tiles(step).len());
                        if near(corner, block.rect) {
                            Place::Corner
                        } else {
                            let r = host.rect;
                            Place::Share((block.rect.x - r.x) / r.w.max(1e-3), (block.rect.y - r.y) / r.h.max(1e-3))
                        }
                    }
                    None => Place::Loose,
                };
                signs.push((block.clone(), place));
            }
        }
        Self { signs }
    }

    /// Each sign back by its step's block on the new pages. One whose step
    /// is on no page now, or only in a sub-build's frame, goes.
    pub(super) fn put_back(self, doc: &mut InstructionDocument, model: &Model) {
        let numbers = doc.numbers(model);
        let tiles: HashMap<StepId, usize> = {
            let boxes = Boxes::new(doc, model);
            self.signs
                .iter()
                .filter_map(|(b, _)| b.kind.step())
                .map(|s| (s, boxes.step_tiles(s).len()))
                .collect()
        };
        let safe = doc.safe_area();
        for (mut sign, place) in self.signs {
            let Some(step) = sign.kind.step() else { continue };
            let Some(page) = doc.pages.iter_mut().find(|p| p.main_steps().any(|s| s == step)) else { continue };
            let Some(host) = page.blocks.iter().find(|b| b.kind == BlockKind::Step { step }) else { continue };
            let (w, h) = (sign.rect.w, sign.rect.h);
            sign.rect = match place {
                Place::Corner | Place::Loose => {
                    let number = numbers.main.get(&step).copied().unwrap_or(1);
                    sign_rect(host.rect, &host.style, number, tiles.get(&step).copied().unwrap_or(0))
                }
                Place::Share(sx, sy) => {
                    let r = host.rect;
                    let x = (r.x + sx * r.w).clamp(safe.x, (safe.x + safe.w - w).max(safe.x));
                    let y = (r.y + sy * r.h).clamp(safe.y, (safe.y + safe.h - h).max(safe.y));
                    RectMm::new(x, y, w, h)
                }
            };
            page.blocks.push(sign);
        }
    }
}

fn near(a: RectMm, b: RectMm) -> bool {
    (a.x - b.x).abs() < 0.5 && (a.y - b.y).abs() < 0.5 && (a.w - b.w).abs() < 0.5 && (a.h - b.h).abs() < 0.5
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instructions::{create_from_steps, lint::Approx, PagePreset, PageOrientation, Template};
    use litor_model::{Orientation, PartId, PartInstance, Pos};

    /// Five steps of two parts; step 3 seen from behind, step 5 from below.
    fn model() -> Model {
        let mut m = Model::new();
        for s in 0..5 {
            let step = if s == 0 { StepId::FIRST } else { m.add_step(format!("Step {}", s + 1)) };
            for p in 0..2 {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(id, PartId(p), 4, Pos::from_cells(s as i32 * 4, p as i32 * 3, 0), Orientation::IDENTITY, step));
            }
        }
        let ids: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        let [yaw, pitch] = DEFAULT_VIEW;
        m.set_step_camera(ids[2], Some([0.0, 0.0, 0.0, yaw + 2.6, pitch, 300.0]));
        m.set_step_camera(ids[3], Some([0.0, 0.0, 0.0, yaw + 2.7, pitch, 300.0]));
        m.set_step_camera(ids[4], Some([0.0, 0.0, 0.0, yaw + 2.7, -0.6, 300.0]));
        m
    }

    fn signs(doc: &InstructionDocument) -> Vec<(StepId, bool, RectMm)> {
        doc.pages
            .iter()
            .flat_map(|p| &p.blocks)
            .filter_map(|b| match b.kind {
                BlockKind::Turn { step, clockwise } => Some((step, clockwise, b.rect)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_turn_is_sixty_degrees_round_or_over() {
        let [yaw, pitch] = DEFAULT_VIEW;
        assert_eq!(turn_between([yaw, pitch], [yaw + 0.5, pitch]), None, "thirty degrees is a nudge");
        assert_eq!(turn_between([yaw, pitch], [yaw + 1.2, pitch]), Some(true));
        assert_eq!(turn_between([yaw, pitch], [yaw - 1.2, pitch]), Some(false));
        // Round the back the short way: 350 degrees one way is 10 the other.
        assert_eq!(turn_between([3.0, pitch], [3.0 - 6.1, pitch]), None);
        assert!(turn_between([yaw, pitch], [yaw, -0.4]).is_some(), "over to underneath");
        assert_eq!(turn_between([yaw, 0.1], [yaw, -0.1]), None, "level is not over");
    }

    #[test]
    fn a_new_document_signs_the_steps_whose_view_turns() {
        let m = model();
        let doc = create_from_steps(&m, Template::OnePerPage);
        let ids: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        let found = signs(&doc);
        let steps: Vec<StepId> = found.iter().map(|(s, _, _)| *s).collect();
        assert_eq!(steps, vec![ids[2], ids[4]], "behind, then underneath; not step 4, seen as step 3 was");
        assert!(found[0].1, "turned clockwise");
        // Each in the top right of its step's picture, on its step's page,
        // and nothing for the lint to say.
        let page = &doc.pages[doc.page_of_step(ids[2]).unwrap()];
        let host = page.blocks.iter().find(|b| b.kind == BlockKind::Step { step: ids[2] }).unwrap();
        let sign = found[0].2;
        assert!(sign.x + sign.w <= host.rect.x + host.rect.w + 1e-3 && sign.y >= host.rect.y);
        assert!(page.blocks.iter().any(|b| matches!(b.kind, BlockKind::Turn { .. })));
        assert!(doc.layout_lint(&m, &Approx).is_empty(), "{:?}", doc.layout_lint(&m, &Approx));
        // Asked again, nothing more: each step has its sign.
        let mut again = doc.clone();
        assert_eq!(again.mark_turns(&m, None), 0);
    }

    #[test]
    fn signs_stay_by_their_steps_through_a_relayout_and_a_deleted_one_stays_gone() {
        let m = model();
        let ids: Vec<StepId> = m.steps().iter().map(|s| s.id).collect();
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        let all = signs(&doc);
        // One moved to the step block's bottom left, the other deleted.
        let moved = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.kind.step() == Some(ids[2]) && matches!(b.kind, BlockKind::Turn { .. })).unwrap().id;
        let gone = doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.kind.step() == Some(ids[4]) && matches!(b.kind, BlockKind::Turn { .. })).unwrap().id;
        let host = |doc: &InstructionDocument, step: StepId| {
            doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.kind == BlockKind::Step { step }).unwrap().rect
        };
        let r = host(&doc, ids[2]);
        doc.place_block(moved, RectMm::new(r.x + 2.0, r.y + r.h - 20.0, all[0].2.w, all[0].2.h));
        doc.remove_block(gone);

        doc.relayout(&m, Template::ThreePerPage);
        let after = signs(&doc);
        assert_eq!(after.len(), 1, "the deleted one is not put back");
        assert_eq!(after[0].0, ids[2]);
        let r = host(&doc, ids[2]);
        let sign = after[0].2;
        assert!(sign.x >= r.x && sign.x < r.x + r.w / 2.0 && sign.y > r.y + r.h / 2.0, "still bottom left of its step: {sign:?} in {r:?}");
        let page = doc.page_of_step(ids[2]).unwrap();
        assert!(doc.pages[page].blocks.iter().any(|b| b.id == moved), "the same block, on its step's page");

        // Turned to portrait, an unmoved sign goes to its step's new corner.
        let mut fresh = create_from_steps(&m, Template::TwoPerPage);
        fresh.set_preset(&m, PagePreset { orientation: PageOrientation::Portrait, ..PagePreset::default() });
        for (step, _, sign) in signs(&fresh) {
            let r = host(&fresh, step);
            assert!(sign.x + sign.w <= r.x + r.w + 1e-3 && sign.y >= r.y && sign.y < r.y + r.h / 2.0, "{sign:?} in {r:?}");
        }
        assert_eq!(signs(&fresh).len(), 2);
    }
}
