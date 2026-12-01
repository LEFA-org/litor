//! What changed, in a form that can be written down.
//!
//! [`crate::Edit`] is the in-memory command the undo stack is made of. It is
//! *not* what goes on disk, and the reason is one field: `Edit::Add` carries a
//! [`PartInstance`], whose `part` is a `PartId` — a `u16` index into whichever
//! catalog happened to be loaded. Writing that out would make a delta
//! meaningless the moment the library is rescanned, which is the precise
//! failure `SavedInstance` avoids by naming parts by designation. So this
//! module is the wire form, and [`to_delta`] is the one place the translation
//! happens.
//!
//! The op names are the ones the product brief asks for, verbatim.
//!
//! Every op carries enough to be run **backwards from its own contents** —
//! `REMOVE_PART` holds the whole instance, not just an id — which is what lets
//! a history be walked in either direction without consulting anything else.

use litor_model::{Model, Orientation, PartId, PartInstance, PartInstanceId, Placement, Pos, StepId};
use serde::{Deserialize, Serialize};

use crate::Edit;

/// A placement, as it goes on disk.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum SavedPlacement {
    Grid { x: i32, y: i32, z: i32, orient: u8 },
    /// The same twelve numbers `SavedInstance` writes.
    Free { m: [f32; 12] },
}

impl SavedPlacement {
    pub fn of(placement: Placement) -> Self {
        match placement {
            Placement::Grid { pos, orient } => {
                Self::Grid { x: pos.x, y: pos.y, z: pos.z, orient: orient.index() }
            }
            Placement::Free(t) => {
                let c = t.cols;
                Self::Free {
                    m: [
                        c[0][0], c[0][1], c[0][2], c[1][0], c[1][1], c[1][2], c[2][0], c[2][1],
                        c[2][2], c[3][0], c[3][1], c[3][2],
                    ],
                }
            }
        }
    }

    pub fn into_placement(self) -> Option<Placement> {
        Some(match self {
            Self::Grid { x, y, z, orient } => {
                Placement::Grid { pos: Pos::new(x, y, z), orient: Orientation::from_index(orient)? }
            }
            Self::Free { m } => Placement::Free(litor_model::Transform {
                cols: [
                    [m[0], m[1], m[2]],
                    [m[3], m[4], m[5]],
                    [m[6], m[7], m[8]],
                    [m[9], m[10], m[11]],
                ],
            }),
        })
    }
}

/// One change to a model, durable.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "op")]
pub enum DeltaOp {
    #[serde(rename = "ADD_PART")]
    AddPart {
        id: u64,
        /// Catalog **designation**, never an index. See the module note.
        part: String,
        color: u16,
        place: SavedPlacement,
        step: u32,
        submodel: u32,
        /// Its place in a linked definition, when it has one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<u32>,
    },
    #[serde(rename = "REMOVE_PART")]
    RemovePart {
        id: u64,
        part: String,
        color: u16,
        place: SavedPlacement,
        step: u32,
        submodel: u32,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        slot: Option<u32>,
    },
    #[serde(rename = "TRANSFORM_PART")]
    TransformPart { id: u64, from: SavedPlacement, to: SavedPlacement },
    #[serde(rename = "CHANGE_COLOR")]
    ChangeColor { id: u64, from: u16, to: u16 },
    #[serde(rename = "CHANGE_STEP")]
    ChangeStep { id: u64, from: u32, to: u32 },
    /// Assemblies made, removed, linked or released. Recorded so the history
    /// says so; restored from the checkpoint that every such revision takes
    /// (see [`checkpoint_due`]), not replayed.
    #[serde(rename = "SUBMODEL_CHANGE")]
    SubmodelChange { what: String },
    /// The rig was corrected: a joint cut, welded, tuned or locked.
    #[serde(rename = "JOINT_CHANGE")]
    JointChange { what: String },
    /// The pose library changed.
    #[serde(rename = "POSE_CHANGE")]
    PoseChange { what: String },
    /// A shot was added, changed or removed.
    #[serde(rename = "SHOT_CHANGE")]
    ShotChange { what: String },
}

impl DeltaOp {
    /// The op that undoes this one.
    pub fn invert(&self) -> Self {
        match self.clone() {
            Self::AddPart { id, part, color, place, step, submodel, slot } => {
                Self::RemovePart { id, part, color, place, step, submodel, slot }
            }
            Self::RemovePart { id, part, color, place, step, submodel, slot } => {
                Self::AddPart { id, part, color, place, step, submodel, slot }
            }
            Self::TransformPart { id, from, to } => Self::TransformPart { id, from: to, to: from },
            Self::ChangeColor { id, from, to } => Self::ChangeColor { id, from: to, to: from },
            Self::ChangeStep { id, from, to } => Self::ChangeStep { id, from: to, to: from },
            // A marker says that something changed, not how; its inverse is
            // itself.
            marker => marker,
        }
    }

    /// The part an op is about; `None` for the structural markers.
    pub fn part(&self) -> Option<u64> {
        match self {
            Self::AddPart { id, .. }
            | Self::RemovePart { id, .. }
            | Self::TransformPart { id, .. }
            | Self::ChangeColor { id, .. }
            | Self::ChangeStep { id, .. } => Some(*id),
            _ => None,
        }
    }

    /// Whether this op changes something the part ops cannot replay.
    pub fn is_structural(&self) -> bool {
        matches!(self, Self::SubmodelChange { .. })
    }

    /// Apply to a model directly — no catalog, no occupancy — for rebuilding
    /// an old revision to look at. Markers do nothing here.
    pub fn apply_to(&self, model: &mut Model, lookup: &impl Fn(&str) -> Option<PartId>) {
        match from_delta(self, lookup) {
            Some(Edit::Add(inst)) => {
                model.remove(inst.id);
                model.insert(inst);
            }
            Some(Edit::Remove(inst)) => {
                model.remove(inst.id);
            }
            Some(Edit::Transform { id, to, .. }) => {
                if let Some(inst) = model.get_mut(id) {
                    inst.placement = to;
                }
            }
            Some(Edit::Paint { id, to, .. }) => {
                if let Some(inst) = model.get_mut(id) {
                    inst.color = to;
                }
            }
            Some(Edit::SetPartStep { id, to, .. }) => {
                model.set_part_step(id, to);
            }
            _ => {}
        }
    }
}

fn describe(inst: &PartInstance, designation: &impl Fn(PartId) -> String) -> DeltaOp {
    DeltaOp::AddPart {
        id: inst.id.0,
        part: designation(inst.part),
        color: inst.color,
        place: SavedPlacement::of(inst.placement),
        step: inst.step.0,
        submodel: inst.submodel.0,
        slot: inst.slot,
    }
}

/// Flatten an edit into the ops that describe it.
///
/// The structural step edits — adding, removing, renaming and reordering
/// steps — have no op in this vocabulary and stay in the snapshot. Only
/// `SetPartStep` maps across, as `CHANGE_STEP`, which is why it had to become
/// an [`Edit`] at all.
pub fn to_delta(edit: &Edit, designation: &impl Fn(PartId) -> String) -> Vec<DeltaOp> {
    match edit {
        Edit::Add(inst) => vec![describe(inst, designation)],
        Edit::Remove(inst) => vec![describe(inst, designation).invert()],
        Edit::Transform { id, from, to } => vec![DeltaOp::TransformPart {
            id: id.0,
            from: SavedPlacement::of(*from),
            to: SavedPlacement::of(*to),
        }],
        Edit::Paint { id, from, to } => {
            vec![DeltaOp::ChangeColor { id: id.0, from: *from, to: *to }]
        }
        Edit::SetPartStep { id, from, to } => {
            vec![DeltaOp::ChangeStep { id: id.0, from: from.0, to: to.0 }]
        }
        Edit::Batch(edits) => {
            let mut ops: Vec<DeltaOp> = edits.iter().flat_map(|e| to_delta(e, designation)).collect();
            // One marker for a gesture's worth of structure, not one per slot.
            let mut seen = false;
            ops.retain(|op| !op.is_structural() || !std::mem::replace(&mut seen, true));
            ops
        }
        Edit::AddSubmodel(s) => vec![DeltaOp::SubmodelChange { what: format!("added {}", s.name) }],
        Edit::RemoveSubmodel(s) => vec![DeltaOp::SubmodelChange { what: format!("removed {}", s.name) }],
        Edit::SetLink { to: Some(_), .. } | Edit::SetSlot { .. } => {
            vec![DeltaOp::SubmodelChange { what: "linked".into() }]
        }
        Edit::SetLink { to: None, .. } => vec![DeltaOp::SubmodelChange { what: "released".into() }],
        // The tree has no op of its own either; the checkpoint carries it.
        Edit::SetSubmodelParent { .. } => vec![DeltaOp::SubmodelChange { what: "moved".into() }],
        Edit::SetLocks { .. } => vec![DeltaOp::SubmodelChange { what: "locked".into() }],
        // Groups have no op of their own; the marker makes the next revision
        // a checkpoint, which carries them.
        Edit::SetGroups { .. } => vec![DeltaOp::SubmodelChange { what: "grouped".into() }],
        // Nor do weights, for the same reason: the checkpoint the marker
        // asks for carries them.
        Edit::SetWeight { .. } => vec![DeltaOp::SubmodelChange { what: "weight set".into() }],
        // A hose's record has no op either: its segments' moves are ops,
        // and the checkpoint the marker asks for carries its lines.
        Edit::SetFlexible { .. } => vec![DeltaOp::SubmodelChange { what: "bent".into() }],
        _ => Vec::new(),
    }
}

/// Turn an op back into an edit this build can apply.
///
/// `None` when the catalog has no such part — a delta written against a
/// library this machine does not have.
pub fn from_delta(op: &DeltaOp, lookup: &impl Fn(&str) -> Option<PartId>) -> Option<Edit> {
    let instance =
        |id: &u64, part: &str, color: u16, place: SavedPlacement, step: u32, submodel: u32, slot: Option<u32>| {
            Some(PartInstance {
                id: PartInstanceId(*id),
                part: lookup(part)?,
                color,
                placement: place.into_placement()?,
                step: StepId(step),
                submodel: litor_model::SubmodelId(submodel),
                hidden: false,
                slot,
            })
        };
    Some(match op {
        DeltaOp::AddPart { id, part, color, place, step, submodel, slot } => {
            Edit::Add(instance(id, part, *color, *place, *step, *submodel, *slot)?)
        }
        DeltaOp::RemovePart { id, part, color, place, step, submodel, slot } => {
            Edit::Remove(instance(id, part, *color, *place, *step, *submodel, *slot)?)
        }
        DeltaOp::TransformPart { id, from, to } => Edit::Transform {
            id: PartInstanceId(*id),
            from: from.into_placement()?,
            to: to.into_placement()?,
        },
        DeltaOp::ChangeColor { id, from, to } => {
            Edit::Paint { id: PartInstanceId(*id), from: *from, to: *to }
        }
        DeltaOp::ChangeStep { id, from, to } => Edit::SetPartStep {
            id: PartInstanceId(*id),
            from: StepId(*from),
            to: StepId(*to),
        },
        _ => return None,
    })
}

/// What it would take to turn `a` into `b`.
///
/// The fallback when the journal is not available — a document opened without
/// one, or a session that made more changes than the journal holds. Same
/// output shape, so nothing downstream can tell which produced it.
///
/// Sorted by part id, so two runs give the same delta.
pub fn diff(a: &Model, b: &Model, designation: &impl Fn(PartId) -> String) -> Vec<DeltaOp> {
    use std::collections::HashMap;
    let before: HashMap<PartInstanceId, &PartInstance> = a.iter().map(|i| (i.id, i)).collect();
    let after: HashMap<PartInstanceId, &PartInstance> = b.iter().map(|i| (i.id, i)).collect();

    let mut ops = Vec::new();
    let mut ids: Vec<PartInstanceId> = before.keys().chain(after.keys()).copied().collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        match (before.get(&id), after.get(&id)) {
            (None, Some(now)) => ops.push(describe(now, designation)),
            (Some(was), None) => ops.push(describe(was, designation).invert()),
            (Some(was), Some(now)) => {
                if was.placement != now.placement {
                    ops.push(DeltaOp::TransformPart {
                        id: id.0,
                        from: SavedPlacement::of(was.placement),
                        to: SavedPlacement::of(now.placement),
                    });
                }
                if was.color != now.color {
                    ops.push(DeltaOp::ChangeColor { id: id.0, from: was.color, to: now.color });
                }
                if was.step != now.step {
                    ops.push(DeltaOp::ChangeStep {
                        id: id.0,
                        from: was.step.0,
                        to: now.step.0,
                    });
                }
            }
            (None, None) => {}
        }
    }
    ops
}

/// One entry in a document's history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BuildLogRecord {
    pub revision: u64,
    pub parent: Option<u64>,
    /// Seconds since the Unix epoch.
    pub at: u64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// A file beside the log, when one was captured.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumbnail: Option<String>,
    pub stats: BuildStats,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub delta: Vec<DeltaOp>,
    /// The whole project as it stood after this revision, by content name
    /// (see [`content_name`]), when this revision took a checkpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checkpoint: Option<String>,
}

/// What the model was, and what the batch did to it.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct BuildStats {
    pub parts: usize,
    pub unique_parts: usize,
    pub weight_g: f32,
    pub steps: usize,
    pub submodels: usize,
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
    pub painted: usize,
    pub restepped: usize,
}

impl BuildStats {
    /// Tally what a batch of ops did.
    pub fn of(ops: &[DeltaOp]) -> Self {
        let mut out = Self::default();
        for op in ops {
            match op {
                DeltaOp::AddPart { .. } => out.added += 1,
                DeltaOp::RemovePart { .. } => out.removed += 1,
                DeltaOp::TransformPart { .. } => out.moved += 1,
                DeltaOp::ChangeColor { .. } => out.painted += 1,
                DeltaOp::ChangeStep { .. } => out.restepped += 1,
                _ => {}
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn brick(id: u64, x: i32) -> PartInstance {
        PartInstance::on_grid(
            PartInstanceId(id),
            PartId(0),
            4,
            Pos::from_cells(x, 0, 0),
            Orientation::IDENTITY,
            StepId::FIRST,
        )
    }

    fn model_of(xs: &[i32]) -> Model {
        let mut m = Model::new();
        for (i, x) in xs.iter().enumerate() {
            m.insert(brick(i as u64, *x));
        }
        m
    }

    fn name(_: PartId) -> String {
        "3001".to_owned()
    }

    #[test]
    fn every_op_inverts() {
        let ops = vec![
            describe(&brick(1, 0), &name),
            describe(&brick(1, 0), &name).invert(),
            DeltaOp::TransformPart {
                id: 1,
                from: SavedPlacement::of(brick(1, 0).placement),
                to: SavedPlacement::of(brick(1, 4).placement),
            },
            DeltaOp::ChangeColor { id: 1, from: 4, to: 1 },
            DeltaOp::ChangeStep { id: 1, from: 0, to: 2 },
        ];
        for op in ops {
            assert_eq!(op.invert().invert(), op, "{op:?}");
        }
    }

    #[test]
    fn a_delta_never_writes_a_catalog_index() {
        // The whole reason this module exists rather than a `Serialize` on
        // `Edit`: a `PartId` is an index into whichever library was loaded.
        let json = serde_json::to_string(&describe(&brick(1, 0), &name)).expect("writes");
        assert!(json.contains("\"3001\""), "{json}");
        assert!(json.contains("ADD_PART"), "{json}");
    }

    #[test]
    fn a_diff_of_a_model_with_itself_is_empty() {
        let m = model_of(&[0, 4, 8]);
        assert!(diff(&m, &m, &name).is_empty());
    }

    #[test]
    fn a_diff_sees_what_was_added_moved_and_taken_away() {
        let before = model_of(&[0, 4]);
        let mut after = before.clone();
        after.remove(PartInstanceId(0));
        after.get_mut(PartInstanceId(1)).expect("there").color = 1;
        after.insert(brick(9, 12));

        let ops = diff(&before, &after, &name);
        let stats = BuildStats::of(&ops);
        assert_eq!((stats.added, stats.removed, stats.painted), (1, 1, 1));
    }

    #[test]
    fn a_diff_is_the_same_twice() {
        let before = model_of(&[0, 4, 8]);
        let mut after = before.clone();
        after.remove(PartInstanceId(1));
        assert_eq!(diff(&before, &after, &name), diff(&before, &after, &name));
    }

    #[test]
    fn an_edit_and_its_delta_say_the_same_thing() {
        let lookup = |_: &str| Some(PartId(0));
        let edit = Edit::Batch(vec![
            Edit::Add(brick(1, 0)),
            Edit::Paint { id: PartInstanceId(1), from: 4, to: 1 },
        ]);
        let ops = to_delta(&edit, &name);
        assert_eq!(ops.len(), 2);
        let back: Vec<Edit> = ops.iter().filter_map(|o| from_delta(o, &lookup)).collect();
        assert_eq!(back.len(), 2);
        assert_eq!(back[1], Edit::Paint { id: PartInstanceId(1), from: 4, to: 1 });
    }

    fn record(revision: u64, at: u64, delta: Vec<DeltaOp>, checkpoint: Option<&str>) -> BuildLogRecord {
        BuildLogRecord {
            revision,
            parent: revision.checked_sub(1).filter(|p| *p > 0),
            at,
            note: String::new(),
            thumbnail: None,
            stats: BuildStats::of(&delta),
            delta,
            checkpoint: checkpoint.map(str::to_owned),
        }
    }

    /// A history of five revisions over a model of bricks, with the model as
    /// it stood after each.
    fn history() -> (Vec<BuildLogRecord>, Vec<Model>) {
        let mut models = vec![model_of(&[0])];
        let mut log = Vec::new();
        let steps: Vec<Vec<DeltaOp>> = vec![
            vec![describe(&brick(0, 0), &name)],
            vec![describe(&brick(1, 4), &name)],
            vec![DeltaOp::TransformPart {
                id: 1,
                from: SavedPlacement::of(brick(1, 4).placement),
                to: SavedPlacement::of(brick(1, 8).placement),
            }],
            vec![DeltaOp::ChangeColor { id: 0, from: 4, to: 1 }],
            // Removed as it was by then: painted.
            vec![describe(&PartInstance { color: 1, ..brick(0, 0) }, &name).invert(), describe(&brick(2, 12), &name)],
        ];
        let mut model = Model::new();
        models.clear();
        for (i, delta) in steps.into_iter().enumerate() {
            for op in &delta {
                op.apply_to(&mut model, &|_| Some(PartId(0)));
            }
            models.push(model.clone());
            log.push(record(i as u64 + 1, 0, delta, None));
        }
        (log, models)
    }

    fn same(a: &Model, b: &Model) -> bool {
        diff(a, b, &name).is_empty()
    }

    #[test]
    fn any_revision_is_rebuilt_from_a_snapshot_before_it() {
        let (mut log, models) = history();
        log[0].checkpoint = Some("r1".into());
        let first = models[0].clone();
        let snapshot = |n: &str| if n == "r1" { Ok(first.clone()) } else { Err(n.to_owned()) };
        for target in 1..=5u64 {
            let got = reconstruct(&log, target, &snapshot, &|_| Some(PartId(0))).expect("rebuilds");
            assert!(same(&got, &models[target as usize - 1]), "revision {target}");
        }
    }

    #[test]
    fn or_backward_from_a_snapshot_after_it() {
        let (mut log, models) = history();
        log[4].checkpoint = Some("r5".into());
        let last = models[4].clone();
        let snapshot = |_: &str| Ok(last.clone());
        for target in 1..=4u64 {
            let got = reconstruct(&log, target, &snapshot, &|_| Some(PartId(0))).expect("rebuilds");
            assert!(same(&got, &models[target as usize - 1]), "revision {target}");
        }
    }

    #[test]
    fn without_any_snapshot_it_says_so() {
        let (log, _) = history();
        let none = |n: &str| Err(n.to_owned());
        assert_eq!(reconstruct(&log, 2, &none, &|_| Some(PartId(0))).err(), Some(RestoreError::NoCheckpoint));
        assert_eq!(reconstruct(&log, 99, &none, &|_| Some(PartId(0))).err(), Some(RestoreError::NoSuchRevision(99)));
    }

    #[test]
    fn checkpoints_come_first_regularly_and_after_structure() {
        assert!(checkpoint_due(None, &[]), "the first revision");
        assert!(!checkpoint_due(Some(0), &[]));
        assert!(checkpoint_due(Some(CHECKPOINT_EVERY - 1), &[]));
        assert!(checkpoint_due(Some(0), &[DeltaOp::SubmodelChange { what: "linked".into() }]));
        let (mut log, _) = history();
        assert_eq!(since_checkpoint(&log), None);
        log[2].checkpoint = Some("x".into());
        assert_eq!(since_checkpoint(&log), Some(2));
    }

    #[test]
    fn the_same_bytes_share_a_name_and_different_ones_do_not() {
        assert_eq!(content_name(b"model"), content_name(b"model"));
        assert_ne!(content_name(b"model"), content_name(b"models"));
    }

    #[test]
    fn a_day_of_revisions_is_one_update() {
        let mut log = vec![
            record(1, 86_400 * 3 + 10, vec![describe(&brick(0, 0), &name)], None),
            record(2, 86_400 * 3 + 500, vec![describe(&brick(1, 4), &name)], None),
            record(3, 86_400 * 4 + 5, vec![describe(&brick(1, 4), &name).invert()], None),
        ];
        log[1].note = "the base".into();
        let days = daily(&log);
        assert_eq!(days.len(), 2);
        assert_eq!((days[0].revisions.clone(), days[0].added), (vec![1, 2], 2));
        assert_eq!(days[0].notes, vec!["the base".to_owned()]);
        assert_eq!(days[1].removed, 1);
    }

    #[test]
    fn link_edits_become_one_submodel_marker() {
        let edit = Edit::Batch(vec![
            Edit::SetSlot { id: PartInstanceId(1), from: None, to: Some(0) },
            Edit::SetSlot { id: PartInstanceId(2), from: None, to: Some(1) },
            Edit::Add(brick(3, 0)),
        ]);
        let ops = to_delta(&edit, &name);
        assert_eq!(ops.iter().filter(|o| o.is_structural()).count(), 1, "{ops:?}");
        assert_eq!(ops.len(), 2);
    }

    #[test]
    fn a_structural_step_edit_has_no_op_and_says_so() {
        let edit = Edit::RenameStep {
            id: StepId::FIRST,
            from: "a".into(),
            to: "b".into(),
        };
        assert!(to_delta(&edit, &name).is_empty());
    }
}

// ---------------------------------------------------------------------------
// Checkpoints
// ---------------------------------------------------------------------------

/// How many revisions may pass without a checkpoint. Restoring an old
/// revision replays at most this many deltas.
pub const CHECKPOINT_EVERY: usize = 10;

/// A delta this long is cheaper to skip than to replay.
pub const CHECKPOINT_OPS: usize = 2_000;

/// Whether a revision should carry a whole snapshot (PRD §45): the first one,
/// every [`CHECKPOINT_EVERY`]th, one whose delta is large, and one whose
/// delta changes what ops cannot replay — the assemblies and their links.
pub fn checkpoint_due(since_last: Option<usize>, delta: &[DeltaOp]) -> bool {
    match since_last {
        None => true,
        Some(n) => n + 1 >= CHECKPOINT_EVERY || delta.len() >= CHECKPOINT_OPS || delta.iter().any(DeltaOp::is_structural),
    }
}

/// How many revisions back the last checkpoint was, along the log, or `None`
/// when there is none.
pub fn since_checkpoint(log: &[BuildLogRecord]) -> Option<usize> {
    log.iter().rev().position(|r| r.checkpoint.is_some())
}

/// A name for some bytes that two copies of them share, so the same snapshot
/// saved twice is stored once (PRD §46). FNV-1a, 64 bits, with the length:
/// for telling apart a few hundred snapshots of one project, not for
/// security.
pub fn content_name(bytes: &[u8]) -> String {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    format!("{hash:016x}-{}", bytes.len())
}

/// Why an old revision could not be rebuilt.
#[derive(Debug, Clone, PartialEq)]
pub enum RestoreError {
    NoSuchRevision(u64),
    /// No snapshot on either side of it to start from.
    NoCheckpoint,
    /// The snapshot is named but could not be read or parsed.
    Unreadable(String),
}

impl std::fmt::Display for RestoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoSuchRevision(r) => write!(f, "there is no revision {r}"),
            Self::NoCheckpoint => write!(f, "no snapshot to rebuild it from — saved before checkpoints existed"),
            Self::Unreadable(why) => write!(f, "the snapshot could not be read — {why}"),
        }
    }
}

/// The model as it stood at revision `target` (PRD §48): the nearest
/// snapshot, then the deltas between it and the target — forward from one
/// before it, or backward, inverted, from one after it.
///
/// `snapshot` turns a checkpoint name into the model it holds.
pub fn reconstruct(
    log: &[BuildLogRecord],
    target: u64,
    snapshot: &impl Fn(&str) -> Result<Model, String>,
    lookup: &impl Fn(&str) -> Option<PartId>,
) -> Result<Model, RestoreError> {
    let at = log.iter().position(|r| r.revision == target).ok_or(RestoreError::NoSuchRevision(target))?;
    // Forward from the last snapshot at or before the target.
    if let Some(from) = (0..=at).rev().find(|i| log[*i].checkpoint.is_some()) {
        let name = log[from].checkpoint.as_deref().expect("found by having one");
        let mut model = snapshot(name).map_err(RestoreError::Unreadable)?;
        for record in &log[from + 1..=at] {
            for op in &record.delta {
                op.apply_to(&mut model, lookup);
            }
        }
        return Ok(model);
    }
    // Backward from the first snapshot after it, undoing as it goes.
    if let Some(from) = (at + 1..log.len()).find(|i| log[*i].checkpoint.is_some()) {
        let name = log[from].checkpoint.as_deref().expect("found by having one");
        let mut model = snapshot(name).map_err(RestoreError::Unreadable)?;
        for record in log[at + 1..=from].iter().rev() {
            for op in record.delta.iter().rev() {
                op.invert().apply_to(&mut model, lookup);
            }
        }
        return Ok(model);
    }
    Err(RestoreError::NoCheckpoint)
}

/// A day's revisions, rolled into one update for a build log (PRD §47: "many
/// revisions a day may be one daily update").
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DailyUpdate {
    /// Days since the Unix epoch, in UTC.
    pub day: u64,
    pub revisions: Vec<u64>,
    pub added: usize,
    pub removed: usize,
    /// Parts at the end of the day.
    pub parts: usize,
    /// Steps added over the day.
    pub steps: i64,
    pub notes: Vec<String>,
}

/// Group a log by day, oldest first.
pub fn daily(log: &[BuildLogRecord]) -> Vec<DailyUpdate> {
    let mut out: Vec<DailyUpdate> = Vec::new();
    let mut last_steps: Option<usize> = None;
    for r in log {
        let day = r.at / 86_400;
        if out.last().is_none_or(|d| d.day != day) {
            out.push(DailyUpdate { day, ..DailyUpdate::default() });
        }
        let d = out.last_mut().expect("just pushed");
        d.revisions.push(r.revision);
        d.added += r.stats.added;
        d.removed += r.stats.removed;
        d.parts = r.stats.parts;
        d.steps += r.stats.steps as i64 - last_steps.unwrap_or(r.stats.steps) as i64;
        last_steps = Some(r.stats.steps);
        if !r.note.is_empty() {
            d.notes.push(r.note.clone());
        }
    }
    out
}

/// Where a build log goes when it leaves this machine.
///
/// LEFA is the intended destination and there is no service to talk to yet, so
/// the only implementation is the local one. The trait exists so that when an
/// endpoint appears it is a new `impl` rather than a change to everything that
/// produces records — and so that the shape of what would be uploaded is
/// settled now, while the reasons for it are still in view.
///
/// Nothing here opens a socket. The workspace has no HTTP client and this
/// piece deliberately does not add one.
pub trait Sink {
    /// Offer one record. The thumbnail is PNG bytes when there is one.
    fn push(&mut self, record: &BuildLogRecord, thumbnail: Option<&[u8]>) -> Result<(), String>;
}

/// The only sink there is: keep it on this machine.
#[derive(Debug, Default)]
pub struct LocalSink {
    pub written: usize,
}

impl Sink for LocalSink {
    fn push(&mut self, _record: &BuildLogRecord, _thumbnail: Option<&[u8]>) -> Result<(), String> {
        self.written += 1;
        Ok(())
    }
}
