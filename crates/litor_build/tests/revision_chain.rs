//! A session's changes, written down and read back.
//!
//! The chain this exercises is the one the product brief asks for: what a
//! builder did becomes ops with the names it specified, those ops replay onto
//! the model they came from, and they can be walked backwards. Nothing here
//! touches a network — there is no service to talk to, and the point of doing
//! it locally first is that the record is right before anybody uploads it.

use litor_build::revision::{self, DeltaOp};
use litor_build::Workspace;
use litor_model::{Orientation, Pos};

fn catalog() -> litor_parts::Catalog {
    litor_parts::Catalog::new()
}

#[test]
fn a_session_becomes_ops_with_the_names_the_brief_asks_for() {
    let c = catalog();
    let brick = c.find("3001").expect("a brick");
    let mut w = Workspace::new();
    let first = w.model().first_step();

    let a = w
        .add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first)
        .expect("places");
    let b = w
        .add_part(&c, brick, 4, Pos::from_cells(5, 0, 0), Orientation::IDENTITY, first)
        .expect("places");
    w.paint_many(&c, &[a], 1);
    let second = w.add_step("Two");
    w.set_part_step(b, second);
    w.move_part(&c, a, Pos::new(0, 24, 0)).expect("moves");
    w.remove_parts(&c, &[b]);

    let name = |p| c.designation(p).to_owned();
    let ops: Vec<DeltaOp> =
        w.take_journal().iter().flat_map(|e| revision::to_delta(e, &name)).collect();

    let names: Vec<&str> = ops
        .iter()
        .map(|op| match op {
            DeltaOp::AddPart { .. } => "ADD_PART",
            DeltaOp::RemovePart { .. } => "REMOVE_PART",
            DeltaOp::TransformPart { .. } => "TRANSFORM_PART",
            DeltaOp::ChangeColor { .. } => "CHANGE_COLOR",
            DeltaOp::ChangeStep { .. } => "CHANGE_STEP",
        })
        .collect();
    assert_eq!(
        names,
        [
            "ADD_PART",
            "ADD_PART",
            "CHANGE_COLOR",
            "CHANGE_STEP",
            "TRANSFORM_PART",
            "REMOVE_PART"
        ],
        "every op the brief names, in the order they happened"
    );

    // And they survive being written down.
    let json = serde_json::to_string(&ops).expect("writes");
    assert!(json.contains("\"op\":\"ADD_PART\""), "{json}");
    let back: Vec<DeltaOp> = serde_json::from_str(&json).expect("reads");
    assert_eq!(back, ops);
}

#[test]
fn replaying_a_delta_reproduces_the_head() {
    let c = catalog();
    let brick = c.find("3001").expect("a brick");
    let mut w = Workspace::new();
    let first = w.model().first_step();
    for x in 0..5 {
        w.add_part(&c, brick, 4, Pos::from_cells(x * 5, 0, 0), Orientation::IDENTITY, first)
            .expect("places");
    }
    let ids: Vec<_> = w.model().iter().map(|i| i.id).collect();
    w.paint_many(&c, &ids[..2], 1);
    w.remove_parts(&c, &ids[4..]);

    let name = |p| c.designation(p).to_owned();
    let base = Workspace::new();
    let ops = revision::diff(base.model(), w.model(), &name);

    let mut replay = Workspace::new();
    // Overlap is allowed on a replay: the ops are a record of what happened,
    // and the model they describe already passed the placement rules once.
    replay.set_allow_overlap(true);
    let lookup = |d: &str| c.find(d);
    for op in &ops {
        if let Some(edit) = revision::from_delta(op, &lookup) {
            replay.apply_recorded(&c, edit);
        }
    }

    let mut theirs: Vec<(u64, u16)> =
        replay.model().iter().map(|i| (i.id.0, i.color)).collect();
    let mut ours: Vec<(u64, u16)> = w.model().iter().map(|i| (i.id.0, i.color)).collect();
    theirs.sort_unstable();
    ours.sort_unstable();
    assert_eq!(theirs, ours);
}

#[test]
fn a_chain_can_be_walked_backwards() {
    // Every op inverts from its own contents, which is what lets a history be
    // read in either direction without consulting the model it came from.
    let c = catalog();
    let brick = c.find("3001").expect("a brick");
    let mut w = Workspace::new();
    let first = w.model().first_step();
    let id = w
        .add_part(&c, brick, 4, Pos::from_cells(0, 0, 0), Orientation::IDENTITY, first)
        .expect("places");
    w.paint_many(&c, &[id], 1);

    let name = |p| c.designation(p).to_owned();
    let ops: Vec<DeltaOp> =
        w.take_journal().iter().flat_map(|e| revision::to_delta(e, &name)).collect();

    let lookup = |d: &str| c.find(d);
    for op in ops.iter().rev() {
        if let Some(edit) = revision::from_delta(&op.invert(), &lookup) {
            w.apply_recorded(&c, edit);
        }
    }
    assert_eq!(w.model().len(), 0, "walking the chain back empties the model");
}
