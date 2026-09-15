//! `.litor` project I/O.
//!
//! JSON for now — the ZIP container of v0.2 §16 arrives with scene and rig
//! data. The `schema_version` field of §16.1 is here from the start, and parts
//! are stored by *designation* so the catalog can be reordered freely.

use litor_model::{
    Model, PartInstance, Placement, Pos, Rotation, Step, StepId, Submodel, SubmodelId,
};
use serde::{Deserialize, Serialize};

/// Version 6 stores the pose library and any joint limits a builder changed.
/// Version 5 stores the model's assemblies and which one each part is in.
/// Version 4 adds free transforms, for parts off the build grid.
/// Version 3 stores the build's steps and which step each part belongs to.
/// Version 2 stores positions in LDU and one of the 24 lattice rotations.
/// Version 1 — whole cells and a yaw — still loads; see `from_json`.
pub const SCHEMA_VERSION: u32 = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProjectFile {
    pub schema_version: u32,
    pub name: String,
    /// Build order. Absent before version 3, and then the whole model is one
    /// step — which is exactly what those files meant.
    #[serde(default)]
    pub steps: Vec<SavedStep>,
    /// Assemblies. Absent before version 5, and then the whole model is one
    /// assembly — which is what those files meant.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submodels: Vec<SavedSubmodel>,
    /// Named poses. Version 6 on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub poses: Vec<SavedPose>,
    pub parts: Vec<SavedInstance>,
}

/// A named pose.
///
/// Joints are keyed by the **index of each part in `parts`**, not by part id
/// and not by joint number. Ids are handed out afresh on load and joints are
/// numbered afresh on every auto-rig; the position in the file is the one
/// thing that survives a round trip unchanged.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedPose {
    pub name: String,
    /// `[part a, part b, turn, lift, roll]` — two indices and three radians.
    pub joints: Vec<(usize, usize, f32, f32, f32)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSubmodel {
    pub id: u32,
    pub name: String,
    /// Absent for the model itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedStep {
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedInstance {
    /// Catalog designation, e.g. `"3001"`.
    pub part: String,
    pub color: u16,
    /// LDU from version 2 on; whole cells in version 1.
    pub x: i32,
    pub y: i32,
    pub z: i32,
    /// Index into the 24 lattice rotations. Version 2 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orient: Option<u8>,
    /// Version 1's quarter turn about Y.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rot: Option<Rotation>,
    /// Which step the part appears in. Version 3 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    /// A free transform, for parts the build grid cannot hold: three axes and
    /// a translation, twelve numbers. Version 4 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transform: Option<[f32; 12]>,
    /// Which assembly the part belongs to. Version 5 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submodel: Option<u32>,
}

#[derive(Debug)]
pub enum LoadError {
    Json(serde_json::Error),
    /// A newer file than this build understands (§16.1).
    UnsupportedVersion(u32),
    /// The catalog has no such part.
    UnknownPart(String),
}

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "malformed project file: {e}"),
            Self::UnsupportedVersion(v) => {
                write!(f, "project uses schema version {v}, this build supports {SCHEMA_VERSION}")
            }
            Self::UnknownPart(p) => write!(f, "part '{p}' is not in the catalog"),
        }
    }
}

impl std::error::Error for LoadError {}

/// Serialise a model.
pub fn to_json(model: &Model, name: &str, designation: impl Fn(litor_model::PartId) -> String) -> String {
    to_json_with(model, name, designation, &crate::rig::PoseLibrary::default())
}

/// Serialise a model together with its pose library.
pub fn to_json_with(
    model: &Model,
    name: &str,
    designation: impl Fn(litor_model::PartId) -> String,
    poses: &crate::rig::PoseLibrary,
) -> String {
    let order: std::collections::HashMap<litor_model::PartInstanceId, usize> =
        model.iter().enumerate().map(|(i, inst)| (inst.id, i)).collect();
    let file = ProjectFile {
        schema_version: SCHEMA_VERSION,
        name: name.to_owned(),
        steps: model
            .steps()
            .iter()
            .map(|s| SavedStep { id: s.id.0, name: s.name.clone(), note: s.note.clone() })
            .collect(),
        // A model that is one assembly says so by saying nothing, which keeps
        // a hand-built file the same size it was.
        submodels: if model.submodels().len() > 1 {
            model
                .submodels()
                .iter()
                .map(|s| SavedSubmodel {
                    id: s.id.0,
                    name: s.name.clone(),
                    parent: s.parent.map(|p| p.0),
                })
                .collect()
        } else {
            Vec::new()
        },
        poses: poses
            .poses
            .iter()
            .map(|pose| SavedPose {
                name: pose.name.clone(),
                joints: pose
                    .angles
                    .iter()
                    .filter_map(|((a, b), r)| {
                        Some((*order.get(a)?, *order.get(b)?, r[0], r[1], r[2]))
                    })
                    .collect(),
            })
            .filter(|p| !p.joints.is_empty())
            .collect(),
        parts: model
            .iter()
            .map(|i| SavedInstance {
                part: designation(i.part),
                color: i.color,
                x: i.grid().map_or(0, |(pos, _)| pos.x),
                y: i.grid().map_or(0, |(pos, _)| pos.y),
                z: i.grid().map_or(0, |(pos, _)| pos.z),
                orient: i.grid().map(|(_, orient)| orient.index()),
                // A part the grid cannot hold carries its transform instead.
                // Twelve numbers is more than three, and it is what an
                // imported model needs to come back the way it went in.
                transform: i.placement.is_free().then(|| {
                    let c = i.transform().cols;
                    [
                        c[0][0], c[0][1], c[0][2], c[1][0], c[1][1], c[1][2], c[2][0], c[2][1],
                        c[2][2], c[3][0], c[3][1], c[3][2],
                    ]
                }),
                rot: None,
                step: Some(i.step.0),
                submodel: (i.submodel != SubmodelId::ROOT).then_some(i.submodel.0),
            })
            .collect(),
    };
    serde_json::to_string_pretty(&file).expect("project serialises")
}

/// Parse a model. Ids are reassigned on load; nothing outside the file refers
/// to them yet.
pub fn from_json(
    json: &str,
    lookup: impl Fn(&str) -> Option<litor_model::PartId>,
    extent_of: impl Fn(litor_model::PartId) -> litor_model::Extent,
) -> Result<(Model, String), LoadError> {
    let file: ProjectFile = serde_json::from_str(json).map_err(LoadError::Json)?;
    if file.schema_version > SCHEMA_VERSION {
        return Err(LoadError::UnsupportedVersion(file.schema_version));
    }

    let mut model = Model::new();

    // Steps first: a part cannot be put in a step that is not there yet.
    // A file without steps is one step long, and `Model::new` already made it.
    let mut steps: Vec<StepId> = vec![model.first_step()];
    if !file.steps.is_empty() {
        model.set_steps(
            file.steps
                .iter()
                .map(|s| Step { id: StepId(s.id), name: s.name.clone(), note: s.note.clone() })
                .collect(),
        );
        steps = model.steps().iter().map(|s| s.id).collect();
    }

    // Assemblies next, for the same reason.
    if !file.submodels.is_empty() {
        model.set_submodels(
            file.submodels
                .iter()
                .map(|s| Submodel {
                    id: SubmodelId(s.id),
                    name: s.name.clone(),
                    parent: s.parent.map(SubmodelId),
                })
                .collect(),
        );
    }
    let known: Vec<SubmodelId> = model.submodels().iter().map(|s| s.id).collect();

    for saved in &file.parts {
        let part = lookup(&saved.part).ok_or_else(|| LoadError::UnknownPart(saved.part.clone()))?;
        let id = model.allocate_id();
        // Version 1 stored the *corner* of a footprint in whole cells, and
        // only a yaw. Both still load: the corner becomes the part's origin
        // once its extent is known, which is why that lookup is a parameter.
        // An unknown step id would hide the part, so it falls back to the
        // first step rather than disappearing.
        let step = saved
            .step
            .map(StepId)
            .filter(|s| steps.contains(s))
            .unwrap_or_else(|| model.first_step());
        // An assembly the file never declared would hide the part from the
        // panel that lists them, so it belongs to the model itself.
        let submodel = saved
            .submodel
            .map(SubmodelId)
            .filter(|s| known.contains(s))
            .unwrap_or(SubmodelId::ROOT);

        if let Some(t) = saved.transform {
            let placement = Placement::Free(litor_model::Transform {
                cols: [
                    [t[0], t[1], t[2]],
                    [t[3], t[4], t[5]],
                    [t[6], t[7], t[8]],
                    [t[9], t[10], t[11]],
                ],
            });
            model.insert(PartInstance {
                id,
                part,
                color: saved.color,
                placement,
                step,
                submodel,
            });
            continue;
        }
        let (pos, orient) = match saved.orient {
            Some(index) => (
                Pos::new(saved.x, saved.y, saved.z),
                litor_model::Orientation::from_index(index)
                    .ok_or(LoadError::UnsupportedVersion(file.schema_version))?,
            ),
            None => {
                let orient = litor_model::Orientation::from_yaw(saved.rot.unwrap_or_default());
                let corner = Pos::from_cells(saved.x, saved.y, saved.z);
                let (lo, _) = extent_of(part).rotated(orient);
                (corner - lo, orient)
            }
        };
        // `on_grid` puts a part in the model itself; a saved one may belong
        // to an assembly inside it.
        model.insert(PartInstance {
            submodel,
            ..PartInstance::on_grid(id, part, saved.color, pos, orient, step)
        });
    }
    Ok((model, file.name))
}

/// Read a model, its name and the poses saved with it.
pub fn from_json_with(
    json: &str,
    lookup: impl Fn(&str) -> Option<litor_model::PartId>,
    extent_of: impl Fn(litor_model::PartId) -> litor_model::Extent,
) -> Result<(Model, String, crate::rig::PoseLibrary), LoadError> {
    let file: ProjectFile = serde_json::from_str(json).map_err(LoadError::Json)?;
    let (model, name) = from_json(json, lookup, extent_of)?;

    // The parts came back in the order they were written, so an index in the
    // file is an index into the model — which is what the poses are keyed by.
    let ids: Vec<litor_model::PartInstanceId> = model.iter().map(|i| i.id).collect();
    let library = crate::rig::PoseLibrary {
        poses: file
            .poses
            .iter()
            .map(|pose| crate::rig::NamedPose {
                name: pose.name.clone(),
                angles: pose
                    .joints
                    .iter()
                    .filter_map(|(a, b, x, y, z)| {
                        Some(((*ids.get(*a)?, *ids.get(*b)?), [*x, *y, *z]))
                    })
                    .collect(),
            })
            .collect(),
    };
    Ok((model, name, library))
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Extent, GridSize, Orientation, PartId};

    const BRICK: GridSize = GridSize::new(4, 3, 2);

    fn extent_of(_: PartId) -> Extent {
        BRICK.extent()
    }

    #[test]
    fn assemblies_survive_a_round_trip() {
        let mut m = model();
        let wing = m.add_submodel("wing", None);
        let tip = m.add_submodel("tip", Some(wing));
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        m.get_mut(ids[0]).unwrap().submodel = wing;
        m.get_mut(ids[1]).unwrap().submodel = tip;

        let json = to_json(&m, "nested", |_| "3001".into());
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");

        assert_eq!(back.submodels().len(), 3);
        assert_eq!(back.submodel(tip).map(|s| s.name.as_str()), Some("tip"));
        assert_eq!(back.submodel(tip).and_then(|s| s.parent), Some(wing));
        assert!(back.submodel_contains(wing, tip));

        let mut got: Vec<_> = back.iter().map(|i| i.submodel).collect();
        got.sort();
        assert_eq!(got, vec![wing, tip]);
    }

    #[test]
    fn a_pose_library_survives_a_round_trip() {
        use crate::rig::{Pose, PoseLibrary};

        let m = model();
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        // A library built by hand: the two parts of the model, turned.
        let mut library = PoseLibrary::default();
        library.poses.push(crate::rig::NamedPose {
            name: "Landing".into(),
            angles: vec![((ids[0], ids[1]), [0.25, 0.0, -0.5])],
        });

        let json = to_json_with(&m, "posed", |_| "3001".into(), &library);
        let (back, _, loaded) =
            from_json_with(&json, |_| Some(PartId(0)), extent_of).expect("loads");

        assert_eq!(loaded.poses.len(), 1);
        assert_eq!(loaded.poses[0].name, "Landing");
        // Ids are handed out afresh on load, so the pose must have come back
        // pointing at the parts in the *same positions*, not the same numbers.
        let back_ids: Vec<_> = back.iter().map(|i| i.id).collect();
        assert_eq!(loaded.poses[0].angles[0].0, (back_ids[0], back_ids[1]));
        assert_eq!(loaded.poses[0].angles[0].1, [0.25, 0.0, -0.5]);

        let _ = Pose::default();
    }

    #[test]
    fn a_model_with_no_poses_writes_nothing_about_poses() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("poses"), "{json}");
        let (_, _, library) =
            from_json_with(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(library.is_empty());
    }

    #[test]
    fn a_model_that_is_one_assembly_writes_nothing_about_assemblies() {
        // A hand-built model should not grow a section describing the one
        // group it trivially has.
        let json = to_json(&model(), "flat", |_| "3001".into());
        assert!(!json.contains("submodels"), "{json}");
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.submodels().len(), 1);
    }

    #[test]
    fn a_file_from_before_assemblies_puts_every_part_in_the_model() {
        // Schema 4 knew nothing about them; those parts belong to the model
        // itself, which is exactly what such a file meant.
        let json = to_json(&model(), "old", |_| "3001".into())
            .replace("\"schema_version\": 5", "\"schema_version\": 4");
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.submodels().len(), 1);
        assert!(back.iter().all(|i| i.submodel == litor_model::SubmodelId::ROOT));
    }

    #[test]
    fn a_part_claiming_an_assembly_the_file_never_declared_falls_back() {
        // Otherwise the part vanishes from the panel that lists assemblies —
        // present in the model, reachable from nothing.
        let json = to_json(&model(), "bad", |_| "3001".into())
            .replace("\"step\": 0", "\"step\": 0,\n      \"submodel\": 77");
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(back.iter().all(|i| i.submodel == litor_model::SubmodelId::ROOT));
    }

    fn model() -> Model {
        let mut m = Model::new();
        for (x, color) in [(0, 4u16), (4, 14)] {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(
                id,
                PartId(0),
                color,
                Pos::from_cells(x, 0, 0),
                Orientation::from_yaw(Rotation::Deg90),
                litor_model::StepId::FIRST,
            ));
        }
        m
    }

    #[test]
    fn round_trip_preserves_placement() {
        let json = to_json(&model(), "demo", |_| "3001".into());
        let (loaded, name) =
            from_json(&json, |d| (d == "3001").then_some(PartId(0)), extent_of).unwrap();
        assert_eq!(name, "demo");
        assert_eq!(loaded.len(), 2);
        let second = loaded.iter().nth(1).unwrap();
        assert_eq!(
            second.grid(),
            Some((Pos::from_cells(4, 0, 0), Orientation::from_yaw(Rotation::Deg90)))
        );
        assert_eq!(second.color, 14);
    }

    #[test]
    fn a_version_one_file_still_loads() {
        // Whole cells and a yaw, which is what every project saved before the
        // model moved to LDU looks like. The corner it stored becomes the
        // part's origin, which is why loading needs the part's extent.
        let json = r#"{"schema_version":1,"name":"old","parts":[
            {"part":"3001","color":4,"x":0,"y":0,"z":0,"rot":"Deg0"}
        ]}"#;
        let (loaded, name) =
            from_json(json, |_| Some(PartId(0)), extent_of).expect("version 1 loads");
        assert_eq!(name, "old");
        let inst = loaded.iter().next().unwrap();
        // A 2 x 4 whose corner was at the origin is centred 40 x 20 LDU in.
        assert_eq!(inst.grid(), Some((Pos::new(40, 0, 20), Orientation::IDENTITY)));
        // And its box is back where version 1 put it.
        assert_eq!(inst.bounds(BRICK.extent()).0, Pos::new(0, 0, 0));
    }

    #[test]
    fn a_future_schema_is_refused_rather_than_guessed_at() {
        let json = r#"{"schema_version":99,"name":"x","parts":[]}"#;
        assert!(matches!(
            from_json(json, |_| Some(PartId(0)), extent_of),
            Err(LoadError::UnsupportedVersion(99))
        ));
    }

    #[test]
    fn an_unknown_designation_names_itself() {
        let json = to_json(&model(), "demo", |_| "9999".into());
        let err = from_json(&json, |_| None, extent_of).unwrap_err();
        assert!(err.to_string().contains("9999"));
    }

    #[test]
    fn loaded_ids_stay_unique() {
        let json = to_json(&model(), "demo", |_| "3001".into());
        let (loaded, _) = from_json(&json, |_| Some(PartId(0)), extent_of).unwrap();
        let ids: std::collections::HashSet<_> = loaded.iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), loaded.len());
    }
}
