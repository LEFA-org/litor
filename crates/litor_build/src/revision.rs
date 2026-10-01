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
    },
    #[serde(rename = "REMOVE_PART")]
    RemovePart {
        id: u64,
        part: String,
        color: u16,
        place: SavedPlacement,
        step: u32,
        submodel: u32,
    },
    #[serde(rename = "TRANSFORM_PART")]
    TransformPart { id: u64, from: SavedPlacement, to: SavedPlacement },
    #[serde(rename = "CHANGE_COLOR")]
    ChangeColor { id: u64, from: u16, to: u16 },
    #[serde(rename = "CHANGE_STEP")]
    ChangeStep { id: u64, from: u32, to: u32 },
}

impl DeltaOp {
    /// The op that undoes this one.
    pub fn invert(&self) -> Self {
        match self.clone() {
            Self::AddPart { id, part, color, place, step, submodel } => {
                Self::RemovePart { id, part, color, place, step, submodel }
            }
            Self::RemovePart { id, part, color, place, step, submodel } => {
                Self::AddPart { id, part, color, place, step, submodel }
            }
            Self::TransformPart { id, from, to } => Self::TransformPart { id, from: to, to: from },
            Self::ChangeColor { id, from, to } => Self::ChangeColor { id, from: to, to: from },
            Self::ChangeStep { id, from, to } => Self::ChangeStep { id, from: to, to: from },
        }
    }

    pub fn part(&self) -> u64 {
        match self {
            Self::AddPart { id, .. }
            | Self::RemovePart { id, .. }
            | Self::TransformPart { id, .. }
            | Self::ChangeColor { id, .. }
            | Self::ChangeStep { id, .. } => *id,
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
        Edit::Batch(edits) => edits.iter().flat_map(|e| to_delta(e, designation)).collect(),
        _ => Vec::new(),
    }
}

/// Turn an op back into an edit this build can apply.
///
/// `None` when the catalog has no such part — a delta written against a
/// library this machine does not have.
pub fn from_delta(op: &DeltaOp, lookup: &impl Fn(&str) -> Option<PartId>) -> Option<Edit> {
    let instance = |id: &u64, part: &str, color: u16, place: SavedPlacement, step: u32, submodel: u32| {
        Some(PartInstance {
            id: PartInstanceId(*id),
            part: lookup(part)?,
            color,
            placement: place.into_placement()?,
            step: StepId(step),
            submodel: litor_model::SubmodelId(submodel),
            hidden: false,
            slot: None,
        })
    };
    Some(match op {
        DeltaOp::AddPart { id, part, color, place, step, submodel } => {
            Edit::Add(instance(id, part, *color, *place, *step, *submodel)?)
        }
        DeltaOp::RemovePart { id, part, color, place, step, submodel } => {
            Edit::Remove(instance(id, part, *color, *place, *step, *submodel)?)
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
