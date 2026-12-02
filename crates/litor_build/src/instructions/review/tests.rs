//! The review on constructed step sequences: what it finds, what it will
//! not say, and that applying any of it leaves the model's parts and
//! connections as they were and every part held.

use super::*;
use std::collections::BTreeMap;
use crate::instructions::lint::Approx;
use crate::instructions::{PagePreset, create_from_steps_on};
use litor_model::{Extent, GridSize, Orientation, PartId, Pos};

/// 0: a 2 x 2 brick, 1: a 2 x 2 plate, 2: an 8 x 8 plate, 3: a plate
/// 8 studs long and 2 wide.
struct Bricks;
impl PartMetrics for Bricks {
    fn extent(&self, part: PartId) -> Extent {
        match part.0 {
            0 => GridSize::new(2, 3, 2).extent(),
            1 => GridSize::new(2, 1, 2).extent(),
            2 => GridSize::new(8, 1, 8).extent(),
            _ => GridSize::new(8, 1, 2).extent(),
        }
    }
    fn weight_g(&self, _: PartId) -> f32 {
        1.0
    }
    fn has_top_studs(&self, _: PartId) -> bool {
        true
    }
}

const BRICK: u16 = 0;
const PLATE: u16 = 1;
const BASE: u16 = 2;
const BEAM: u16 = 3;

/// A part at stud (x, z), `y` plates up, in step `step`.
fn put(m: &mut Model, part: u16, x: i32, y: i32, z: i32, step: StepId) -> PartInstanceId {
    let id = m.allocate_id();
    m.insert(PartInstance::on_grid(id, PartId(part), 4, Pos::from_cells(x, y, z), Orientation::IDENTITY, step));
    id
}

/// `n` steps, the first being the model's own.
fn steps(m: &mut Model, n: usize) -> Vec<StepId> {
    let mut out = vec![StepId::FIRST];
    for i in 1..n {
        out.push(m.add_step(format!("Step {}", i + 1)));
    }
    out
}

/// Parts that touch end to end hold each other: what the rig would say of
/// plain stacked bricks.
fn stacked(m: &Model) -> Graph {
    let boxes: Vec<(PartInstanceId, Aabb)> = m.iter().map(|i| (i.id, i.aabb(Bricks.extent(i.part)))).collect();
    let mut pairs = Vec::new();
    for (i, (a, ba)) in boxes.iter().enumerate() {
        for (b, bb) in &boxes[i + 1..] {
            let apart = (ba.max[1] - bb.min[1]).abs() < 0.5 || (bb.max[1] - ba.min[1]).abs() < 0.5;
            if apart && overlap_len(*ba, *bb, 0) > 0.5 && overlap_len(*ba, *bb, 2) > 0.5 {
                pairs.push((*a, *b));
            }
        }
    }
    Graph::new(pairs, Vec::new())
}

fn run(m: &Model, g: &Graph, doc: Option<&InstructionDocument>, joins: Option<&Joins>) -> Review {
    let inputs = Inputs { model: m, graph: g, parts: &Bricks, joins, doc, measure: &Approx };
    review(&inputs, &HashSet::new(), &Settings::default())
}

fn workspace(model: Model) -> Workspace {
    let mut w = Workspace::new();
    w.model = model;
    w
}

fn name(n: usize) -> String {
    format!("Step {n}")
}

fn unheld_now(m: &Model, g: &Graph) -> usize {
    let holding = Holding::new(m, g, &Bricks, []);
    let loose = loose_parts(m, g, &holding);
    let holding = holding.with_loose(loose);
    let seq = Seq::of(m);
    let at = seq.place_of();
    seq.slots
        .iter()
        .enumerate()
        .map(|(i, s)| holding.unreached_by(&s.parts, &|q| at.get(&q).is_some_and(|k| *k < i)).len())
        .sum()
}

type Frozen = Vec<(PartInstanceId, PartId, u16, litor_model::Placement, litor_model::SubmodelId)>;

/// Everything about a part but its step.
fn frozen(m: &Model) -> Frozen {
    m.iter().map(|i| (i.id, i.part, i.color, i.placement, i.submodel)).collect()
}

/// A base plate with three bricks stacked on it, built in the wrong order:
/// the top first, the base second.
fn upside_down() -> (Model, [PartInstanceId; 4]) {
    let mut m = Model::new();
    let s = steps(&mut m, 4);
    let top = put(&mut m, BRICK, 0, 7, 0, s[0]);
    let base = put(&mut m, PLATE, 0, 0, 0, s[1]);
    let lower = put(&mut m, BRICK, 0, 1, 0, s[2]);
    let middle = put(&mut m, BRICK, 0, 4, 0, s[3]);
    (m, [top, base, lower, middle])
}

#[test]
fn a_part_built_before_what_it_rests_on_waits_for_it() {
    let (m, [top, ..]) = upside_down();
    let g = stacked(&m);
    assert_eq!(unheld_now(&m, &g), 1);
    let r = run(&m, &g, None, None);
    assert_eq!(r.found[&Kind::Order], 1);
    let s = r.suggestions.iter().find(|s| s.kind == Kind::Order).expect("an order suggestion");
    let Reason::BeforeSupport { step, parts, holder_step, .. } = s.reason else { panic!("{:?}", s.reason) };
    assert_eq!((step, parts, holder_step), (1, 1, 4), "the top, in step 1, rests on what step 4 builds");
    // The smaller fix: the top goes where its support is, not the three
    // supports up to the top.
    assert_eq!(s.parts().collect::<Vec<_>>(), vec![top]);
    assert_eq!(s.steps, (4, 3), "step 1 is left empty and goes");
    assert!(s.is_safe() && !s.estimated);
    assert!(s.summary().contains("rests on 1 part"), "{}", s.summary());
}

#[test]
fn applying_puts_it_right_in_one_undo_and_changes_no_part() {
    let (m, _) = upside_down();
    let g = stacked(&m);
    let parts_before = frozen(&m);
    let mut w = workspace(m);
    let s = run(w.model(), &g, None, None).suggestions.remove(0);
    let before = w.history().depth();
    let done = apply_suggestion(&mut w, None, &g, &Bricks, &s, name).expect("applies");
    assert_eq!((done.moved, done.made, done.removed), (1, 0, 1));
    assert_eq!(w.history().depth(), before + 1, "one edit, one undo");
    assert_eq!(unheld_now(w.model(), &g), 0, "nothing is built before its support now");
    assert_eq!(frozen(w.model()), parts_before, "only the step a part is in changed");
    assert_eq!(stacked(w.model()).pairs(), g.pairs(), "and so the connections are the same");
    w.undo(litor_parts::Catalog::shared());
    assert_eq!(w.model().steps().len(), 4);
    assert_eq!(unheld_now(w.model(), &g), 1, "one undo puts every step back");
    // Asked again, with the model as it was made for, it applies; and
    // once more, with the parts not where it saw them, it does not.
    assert!(apply_suggestion(&mut w, None, &g, &Bricks, &s, name).is_ok());
    assert_eq!(apply_suggestion(&mut w, None, &g, &Bricks, &s, name), Err(ApplyError::Stale));
}

#[test]
fn the_tie_between_pulling_a_support_up_and_putting_a_part_off_goes_to_the_support() {
    let mut m = Model::new();
    let s = steps(&mut m, 3);
    let base = put(&mut m, PLATE, 0, 0, 0, s[1]);
    put(&mut m, BRICK, 0, 1, 0, s[0]);
    put(&mut m, BRICK, 0, 4, 0, s[2]);
    let g = stacked(&m);
    // The brick in step 1 rests on the plate of step 2: pulling the plate
    // up and deferring the brick are one part each.
    let r = run(&m, &g, None, None);
    let s = r.suggestions.iter().find(|s| s.kind == Kind::Order).expect("order");
    assert_eq!(s.parts().collect::<Vec<_>>(), vec![base], "supports first");
}

#[test]
fn a_clean_build_has_nothing_to_say() {
    let mut m = Model::new();
    let s = steps(&mut m, 3);
    for step in &s {
        for k in 0..3 {
            put(&mut m, PLATE, k * 2, 0, (s.iter().position(|x| x == step).unwrap() as i32) * 2, *step);
        }
    }
    let g = stacked(&m);
    let r = run(&m, &g, None, None);
    assert!(r.is_clean(), "{:?}", r.suggestions);
}

#[test]
fn a_big_flat_base_built_late_goes_first() {
    let mut m = Model::new();
    let s = steps(&mut m, 2);
    // A column on the floor beside the base's edge, a beam from it over
    // where the base goes, and some small parts on the floor.
    let column = put(&mut m, BRICK, 9, 0, 0, s[0]);
    let beam = put(&mut m, BEAM, 3, 3, 0, s[0]);
    for z in [4, 6, 8] {
        put(&mut m, PLATE, 9, 0, z, s[0]);
    }
    let base = put(&mut m, BASE, 0, 0, 0, s[1]);
    let g = Graph::new([(column, beam)], Vec::new());
    let r = run(&m, &g, None, None);
    let s = r.suggestions.iter().find(|s| s.kind == Kind::Base).expect("a base suggestion");
    let Reason::BaseLate { step, over_step, over, example, .. } = s.reason else { panic!() };
    assert_eq!((step, over_step, over, example), (2, 1, 1, base));
    assert_eq!(s.shifts, vec![Shift { parts: vec![base], from: 2, step: m.steps()[1].id, to: Where::Step(1) }]);
}

#[test]
fn a_step_with_too_many_parts_is_cut_and_each_piece_is_held() {
    let mut m = Model::new();
    let s = steps(&mut m, 1);
    for i in 0..30 {
        put(&mut m, PLATE, (i % 10) * 2, 0, (i / 10) * 2, s[0]);
    }
    let g = stacked(&m);
    let r = run(&m, &g, None, None);
    let sug = r.suggestions.iter().find(|s| s.kind == Kind::Big).expect("a size suggestion");
    let Reason::BigStep { step, parts, limit, pieces } = sug.reason else { panic!() };
    assert_eq!((step, parts, limit, pieces), (1, 30, 12, 4));
    assert_eq!(sug.steps, (1, 4));
    let mut w = workspace(m);
    let done = apply_suggestion(&mut w, None, &g, &Bricks, sug, name).expect("applies");
    assert_eq!((done.made, done.removed), (3, 0));
    let sizes: Vec<usize> = w.model().steps().iter().map(|s| w.model().parts_in_step(s.id).count()).collect();
    assert_eq!(sizes, vec![8, 8, 7, 7], "four steps of about eight: {sizes:?}");
}

#[test]
fn a_split_keeps_each_part_on_what_holds_it() {
    // A column of 14 bricks, all built in one step: cut, the pieces go up it.
    let mut m = Model::new();
    let s = steps(&mut m, 1);
    put(&mut m, BASE, 0, 0, 0, s[0]);
    for h in 0..13 {
        put(&mut m, BRICK, 0, 1 + 3 * h, 0, s[0]);
    }
    let g = stacked(&m);
    let r = run(&m, &g, None, None);
    let sug = r.suggestions.iter().find(|s| s.kind == Kind::Big).expect("a size suggestion");
    let mut w = workspace(m);
    apply_suggestion(&mut w, None, &g, &Bricks, sug, name).expect("applies");
    assert_eq!(w.model().steps().len(), 2);
    assert_eq!(unheld_now(w.model(), &g), 0);
    // The second step is the top of the column.
    let low = w.model().parts_in_step(w.model().steps()[0].id).map(|p| p.aabb(Bricks.extent(p.part)).min[1] as i64).max();
    let high = w.model().parts_in_step(w.model().steps()[1].id).map(|p| p.aabb(Bricks.extent(p.part)).min[1] as i64).min();
    assert!(low < high, "the lower parts first: {low:?} {high:?}");
}

#[test]
fn a_run_of_one_part_steps_is_joined_into_steps_of_four() {
    let mut m = Model::new();
    let s = steps(&mut m, 6);
    for (i, step) in s.iter().enumerate() {
        put(&mut m, PLATE, i as i32 * 2, 0, 0, *step);
    }
    let g = stacked(&m);
    let r = run(&m, &g, None, None);
    let sug = r.suggestions.iter().find(|s| s.kind == Kind::Merge).expect("a merge suggestion");
    assert_eq!(sug.reason, Reason::TinyRun { first: 1, steps: 6, into: 2 });
    assert_eq!(sug.steps, (6, 2));
    let mut w = workspace(m);
    apply_suggestion(&mut w, None, &g, &Bricks, sug, name).expect("applies");
    let sizes: Vec<usize> = w.model().steps().iter().map(|s| w.model().parts_in_step(s.id).count()).collect();
    assert_eq!(sizes, vec![4, 2]);
}

#[test]
fn parts_far_apart_are_not_one_step() {
    let mut m = Model::new();
    let s = steps(&mut m, 4);
    for (i, step) in s.iter().enumerate() {
        put(&mut m, PLATE, i as i32 * 30, 0, 0, *step);
    }
    let g = stacked(&m);
    let r = run(&m, &g, None, None);
    assert!(r.suggestions.iter().all(|s| s.kind != Kind::Merge), "four parts 600 LDU apart are four steps: {:?}", r.suggestions);
}

#[test]
fn a_sub_assembly_built_in_scattered_steps_is_gathered() {
    let mut m = Model::new();
    let s = steps(&mut m, 8);
    let mut piece = Vec::new();
    for (i, step) in s.iter().enumerate() {
        piece.push(put(&mut m, PLATE, i as i32 * 2, 0, 0, *step));
        put(&mut m, PLATE, i as i32 * 2, 0, 4, *step);
        put(&mut m, PLATE, i as i32 * 2, 0, 6, *step);
    }
    let g = Graph::new(Vec::new(), vec![piece.clone()]);
    let r = run(&m, &g, None, None);
    let sug = r.suggestions.iter().find(|s| s.kind == Kind::Group).expect("a group suggestion");
    let Reason::Scattered { parts, steps, span, foreign, into, .. } = &sug.reason else { panic!() };
    assert_eq!((*parts, *steps, *span, *foreign, *into), (8, 8, 8, 16, 2));
    let mut w = workspace(m);
    apply_suggestion(&mut w, None, &g, &Bricks, sug, name).expect("applies");
    // Its parts are in consecutive steps now, nothing else among them.
    let places: Vec<usize> = w
        .model()
        .steps()
        .iter()
        .enumerate()
        .filter(|(_, st)| w.model().parts_in_step(st.id).any(|p| piece.contains(&p.id)))
        .map(|(i, _)| i)
        .collect();
    assert_eq!(places.len(), 2);
    assert_eq!(places[1], places[0] + 1);
    for i in places {
        assert!(w.model().parts_in_step(w.model().steps()[i].id).all(|p| piece.contains(&p.id)));
    }
}

#[test]
fn a_part_that_goes_on_through_what_is_built_is_flagged_as_an_estimate() {
    let mut m = Model::new();
    let s = steps(&mut m, 4);
    let base = put(&mut m, BASE, 0, 0, 0, s[0]);
    put(&mut m, BRICK, 0, 1, 0, s[1]);
    put(&mut m, BRICK, 6, 1, 0, s[1]);
    put(&mut m, BEAM, 0, 4, 0, s[2]);
    let under = put(&mut m, PLATE, 3, 1, 0, s[3]);
    let g = stacked(&m);
    // The plate goes on the base's studs from above, and the beam is
    // already across over it.
    let at = Vec3::new(70.0, 8.0, 10.0);
    let joins = Joins::new(vec![lift::Join { a: base, b: under, axis: Vec3::Y, line: false, at }]);
    let r = run(&m, &g, None, Some(&joins));
    let sug = r.suggestions.iter().find(|s| s.kind == Kind::Blocked).expect("a blocked suggestion");
    assert!(sug.estimated && !sug.is_safe(), "a guess from boxes is never safe");
    let Reason::Blocked { step, parts, blocker_step, .. } = sug.reason else { panic!() };
    assert_eq!((step, parts, blocker_step), (4, 1, 3));
    assert_eq!(sug.parts().collect::<Vec<_>>(), vec![under]);
    let Fix::Restep(fix) = &sug.fix else { panic!() };
    assert_eq!(fix.moves[0].to, Dest::Step(m.steps()[1].id), "before the beam's step");
    let without = run(&m, &g, None, None);
    assert!(without.suggestions.iter().all(|s| s.kind != Kind::Blocked), "without connections there is no way on to read");
}

#[test]
fn text_that_runs_out_of_its_box_is_set_smaller() {
    let mut m = Model::new();
    let s = steps(&mut m, 2);
    put(&mut m, PLATE, 0, 0, 0, s[0]);
    put(&mut m, PLATE, 2, 0, 0, s[1]);
    let g = stacked(&m);
    let mut doc = create_from_steps_on(&m, Template::TwoPerPage, PagePreset::default());
    let page = doc.pages.iter().find(|p| p.layout.is_steps()).expect("a step page").id;
    let block = doc
        .add_block(page, BlockKind::Text { text: "Press each plate down until it clicks into place".into() }, RectMm::new(20.0, 20.0, 50.0, 6.0))
        .expect("added");
    let r = run(&m, &g, Some(&doc), None);
    let sug = r.suggestions.iter().find(|s| s.kind == Kind::Layout).expect("a layout suggestion");
    let Fix::Layout(LayoutFix::TextSize { block: b, pt }) = sug.fix else { panic!("{:?}", sug.fix) };
    assert_eq!(b, block);
    assert!(pt >= layout::MIN_TEXT_PT && pt < 12.0, "{pt}");
    let mut w = workspace(m);
    apply_suggestion(&mut w, Some(&mut doc), &g, &Bricks, sug, name).expect("applies");
    assert_eq!(doc.pages.iter().flat_map(|p| &p.blocks).find(|b| b.id == block).expect("there").style.text_pt, pt);
    let again = run(w.model(), &g, Some(&doc), None);
    assert!(again.suggestions.iter().all(|s| s.kind != Kind::Layout), "now it fits");
}

#[test]
fn applying_to_a_current_document_brings_its_pages_in_line() {
    let mut m = Model::new();
    let s = steps(&mut m, 1);
    for i in 0..30 {
        put(&mut m, PLATE, (i % 10) * 2, 0, (i / 10) * 2, s[0]);
    }
    // Two steps so that a document can be made of them.
    let extra = m.add_step("Step 2");
    put(&mut m, PLATE, 0, 0, 8, extra);
    let g = stacked(&m);
    let mut doc = create_from_steps_on(&m, Template::TwoPerPage, PagePreset::default());
    assert!(doc.is_current(&m));
    let sug = run(&m, &g, Some(&doc), None).suggestions.into_iter().find(|s| s.kind == Kind::Big).expect("a size suggestion");
    let mut w = workspace(m);
    let done = apply_suggestion(&mut w, Some(&mut doc), &g, &Bricks, &sug, name).expect("applies");
    assert!(done.relinked && doc.is_current(w.model()), "the document follows the steps");
    let shown: HashSet<StepId> = doc.pages.iter().flat_map(|p| p.steps().collect::<Vec<_>>()).collect();
    assert_eq!(shown.len(), w.model().steps().len(), "each new step has its page");
}

#[test]
fn what_is_set_aside_does_not_come_back() {
    let (m, _) = upside_down();
    let g = stacked(&m);
    let first = run(&m, &g, None, None);
    let key = first.suggestions[0].key.clone();
    let inputs = Inputs { model: &m, graph: &g, parts: &Bricks, joins: None, doc: None, measure: &Approx };
    let ignored: HashSet<String> = [key.clone()].into_iter().collect();
    let second = review(&inputs, &ignored, &Settings::default());
    assert!(second.suggestions.iter().all(|s| s.key != key));
    assert_eq!(second.found, first.found, "it was still found, only not shown");
}

#[test]
fn suggestions_are_few_ranked_and_never_contradict_one_another() {
    // Many small problems in one build.
    let mut m = Model::new();
    let s = steps(&mut m, 40);
    for (i, step) in s.iter().enumerate() {
        put(&mut m, PLATE, i as i32 * 2, 0, 0, *step);
    }
    for i in 0..20 {
        put(&mut m, BRICK, i * 2, 1, 4, s[0]);
    }
    let g = stacked(&m);
    let r = run(&m, &g, None, None);
    assert!(!r.suggestions.is_empty() && r.suggestions.len() <= 8);
    assert!(r.suggestions.windows(2).all(|w| w[0].score >= w[1].score), "best first");
    for (i, a) in r.suggestions.iter().enumerate() {
        for b in &r.suggestions[i + 1..] {
            assert!(!Ctx::<Bricks>::conflict(a, b), "{} and {} touch the same steps or parts", a.key, b.key);
        }
    }
}

/// A small deterministic generator, so a failure can be replayed.
struct Lcg(u64);
impl Lcg {
    fn next(&mut self, n: u64) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (self.0 >> 33) % n.max(1)
    }
}

/// Towers on a base and rows beside them, parts handed to steps at random.
fn random_build(seed: u64) -> Model {
    let mut rng = Lcg(seed);
    let mut m = Model::new();
    let n_steps = 3 + rng.next(10) as usize;
    let s = steps(&mut m, n_steps);
    let towers = 1 + rng.next(4) as i32;
    for t in 0..towers {
        let height = 1 + rng.next(6) as i32;
        for h in 0..height {
            let part = if h == 0 { PLATE } else { BRICK };
            let y = if h == 0 { 0 } else { 1 + (h - 1) * 3 };
            put(&mut m, part, t * 4, y, 0, s[rng.next(n_steps as u64) as usize]);
        }
        for k in 0..rng.next(5) as i32 {
            put(&mut m, PLATE, t * 4, 0, 4 + k * 2, s[rng.next(n_steps as u64) as usize]);
        }
    }
    m
}

#[test]
fn every_suggestion_on_random_builds_keeps_the_parts_and_never_makes_it_worse() {
    let (mut seen, mut applied) = (0usize, 0usize);
    for seed in 0..300u64 {
        let m = random_build(seed);
        let g = stacked(&m);
        let before_unheld = unheld_now(&m, &g);
        let parts_before = frozen(&m);
        let pairs = g.pairs();
        let r = run(&m, &g, None, None);
        seen += r.suggestions.len();
        for s in &r.suggestions {
            let mut w = workspace(m.clone());
            match apply_suggestion(&mut w, None, &g, &Bricks, s, name) {
                Ok(_) => applied += 1,
                Err(e) => panic!("seed {seed}: {} did not apply: {e:?}", s.key),
            }
            assert_eq!(frozen(w.model()), parts_before, "seed {seed}: the model's parts changed");
            assert_eq!(stacked(w.model()).pairs(), pairs, "seed {seed}: the connections changed");
            let now = unheld_now(w.model(), &g);
            assert!(now <= before_unheld, "seed {seed}: {} left {now} parts unheld, was {before_unheld}", s.key);
            if s.kind == Kind::Order {
                assert!(now < before_unheld, "seed {seed}: an order fix that removed no violation");
            }
        }
        // All of them, one after another, in rank order.
        let mut w = workspace(m.clone());
        for s in &r.suggestions {
            // Steps move about as others are applied: a suggestion that is
            // stale is skipped, never wrong.
            let _ = apply_suggestion(&mut w, None, &g, &Bricks, s, name);
        }
        assert!(unheld_now(w.model(), &g) <= before_unheld, "seed {seed}: all together made it worse");
        assert_eq!(w.model().len(), m.len(), "seed {seed}");
    }
    assert!(seen > 100 && applied == seen, "the property was exercised: {seen} suggestions, {applied} applied");
}

#[test]
fn applying_every_order_suggestion_leaves_no_part_before_its_support_when_all_are_found() {
    // With room for every group, applying them all clears the violations.
    let mut cleared = 0;
    for seed in 0..200u64 {
        let m = random_build(1000 + seed);
        let g = stacked(&m);
        let before = unheld_now(&m, &g);
        if before == 0 {
            continue;
        }
        let inputs = Inputs { model: &m, graph: &g, parts: &Bricks, joins: None, doc: None, measure: &Approx };
        let all = Settings { most: 64, ..Settings::default() };
        let r = review(&inputs, &HashSet::new(), &all);
        let mut w = workspace(m.clone());
        for s in r.suggestions.iter().filter(|s| s.kind == Kind::Order) {
            let _ = apply_suggestion(&mut w, None, &g, &Bricks, s, name);
        }
        let after = unheld_now(w.model(), &g);
        assert!(after <= before, "seed {seed}");
        if after == 0 {
            cleared += 1;
        }
    }
    assert!(cleared > 20, "{cleared} builds cleared");
}

/// Wide builds: a floor of plates with walls on it, in a few big steps and
/// some runs of one-part ones, and a rigid piece spread across them.
fn wide_build(seed: u64) -> (Model, Graph) {
    let mut rng = Lcg(seed);
    let mut m = Model::new();
    let n_steps = 4 + rng.next(14) as usize;
    let s = steps(&mut m, n_steps);
    let mut piece = Vec::new();
    for x in 0..(12 + rng.next(16) as i32) {
        let step = if rng.next(3) == 0 { s[rng.next(n_steps as u64) as usize] } else { s[(x as usize / 2).min(n_steps - 1)] };
        let id = put(&mut m, PLATE, x * 2, 0, 0, step);
        if x % 3 == 0 {
            piece.push(id);
        }
        for h in 0..(if x % 3 == 0 { 0 } else { rng.next(3) as i32 }) {
            let step = s[rng.next(n_steps as u64) as usize];
            put(&mut m, BRICK, x * 2, 1 + h * 3, 0, step);
        }
    }
    for k in 0..rng.next(25) as i32 {
        put(&mut m, PLATE, (k % 12) * 2, 0, 4 + (k / 12) * 2, s[0]);
    }
    let stacked = stacked(&m);
    let pairs = stacked.pairs();
    let rigid = if piece.len() >= 6 { vec![piece] } else { Vec::new() };
    (m, Graph::new(pairs, rigid))
}

#[test]
fn splits_joins_and_gathers_on_wide_random_builds_keep_everything_held() {
    let mut kinds: BTreeMap<Kind, usize> = BTreeMap::new();
    for seed in 0..250u64 {
        let (m, g) = wide_build(seed);
        let before_unheld = unheld_now(&m, &g);
        let parts_before = frozen(&m);
        let all = Settings { most: 64, ..Settings::default() };
        let inputs = Inputs { model: &m, graph: &g, parts: &Bricks, joins: None, doc: None, measure: &Approx };
        let r = review(&inputs, &HashSet::new(), &all);
        for s in &r.suggestions {
            *kinds.entry(s.kind).or_default() += 1;
            let mut w = workspace(m.clone());
            let done = apply_suggestion(&mut w, None, &g, &Bricks, s, name);
            assert!(done.is_ok(), "seed {seed}: {} did not apply: {done:?}", s.key);
            assert_eq!(frozen(w.model()), parts_before, "seed {seed}: {}: the model's parts changed", s.key);
            assert!(unheld_now(w.model(), &g) <= before_unheld, "seed {seed}: {} left a part unheld", s.key);
            assert!(w.model().steps().iter().all(|st| !st.name.is_empty()));
            // Applied, asked for again: it has nothing left to say about itself.
            let again = review(&Inputs { model: w.model(), ..inputs }, &HashSet::new(), &all);
            assert!(again.suggestions.iter().all(|a| a.key != s.key), "seed {seed}: {} is still there after it was applied", s.key);
        }
    }
    for (kind, least) in [(Kind::Big, 10), (Kind::Merge, 5), (Kind::Group, 2)] {
        assert!(kinds.get(&kind).copied().unwrap_or(0) >= least, "{kind:?} was barely exercised: {kinds:?}");
    }
}

#[test]
fn a_suggestion_goes_through_json_and_back() {
    let (m, _) = upside_down();
    let g = stacked(&m);
    let s = run(&m, &g, None, None).suggestions.remove(0);
    let text = serde_json::to_string(&s).expect("writes");
    let back: Suggestion = serde_json::from_str(&text).expect("reads");
    assert_eq!(back, s);
}
