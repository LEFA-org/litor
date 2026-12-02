//! `.litor` project I/O.
//!
//! JSON for now — the ZIP container of v0.2 §16 arrives with scene and rig
//! data. The `schema_version` field of §16.1 is here from the start, and parts
//! are stored by *designation* so the catalog can be reordered freely.

use litor_model::{
    Model, PartInstance, Placement, Pos, Rotation, Step, StepId, Submodel, SubmodelId,
};
use litor_parts::joints::Port;
use serde::{Deserialize, Serialize};

pub use litor_model::lefa::{LefaLink, SyncPolicy};

pub use crate::carry::{SavedTexture, TexturedPart};

/// Version 17 stores flexible parts — a hose, a cable, a band read as one
/// (see [`litor_model::flexible`]): which parts are its segments, its
/// control points and the lines it was read from, to be written back as
/// they were. Absent when there are none, so a model without any writes
/// what 16 wrote, and an older file opens with every segment a part on its
/// own, as it always did. A build that reads 16 would drop them on the next
/// save, so the number moves. Part lengths and rulers came later inside 17,
/// with no new number: `show_lengths` in a manual's styles, written only
/// when turned off, and `ruler` in a block's style, which makes a plain box
/// (`shape`) a ruler at actual size. A 17 build that predates them prints
/// no lengths whatever the file says, and shows a ruler as the box it is
/// kept on — dropping both fields if it saves.
/// Version 16 lets a manual cut its step pages in rows × columns or by
/// Auto (`Grid`, `Auto`), a step page have a template of its own, and its
/// pages hold a turn sign (`turn`) and an image from a file (`image_file`)
/// whose bytes the manual carries in base64 (`images`), an image keeping
/// its shape unless told not to (`keep_aspect`). A build that reads 15
/// would stop at the first of them, so the number moves; a version 15 file
/// opens as it was, with no grids, signs or images. Lifting a step's new
/// parts out came later inside 16, with no new number: three optional
/// fields on records a 16 build already reads (`lift_new` in a manual's
/// styles, `lift` in a block's, the manual's `lifts`), each absent unless
/// used. A file without them lifts nothing; a 16 build that predates them
/// opens a file with them, draws its steps in place, and drops the fields
/// if it saves — as with the LEFA link's account under 13.
/// Version 15 lets a manual's pages hold a sub-build's frame — an assembly
/// built once and placed several times, its steps framed once with "×N" —
/// and a parts list that goes on from one page to the next (`from`), and
/// says whether a manual frames its sub-builds (`sub_builds`). A build that
/// reads 14 would stop at the first frame, so the number moves; a version
/// 14 file opens with its manuals as they were, framing nothing.
/// Version 14 stores what a model brought from the file it was imported
/// from that no library has: the part files its catalog gained from it, the
/// `!TEXMAP`s laid on its parts and the images they use (see
/// [`crate::carry`]). Absent when there are none, so a model without any
/// writes what 13 wrote, and an older file opens with none.
/// Version 13 stores the document's link to its project on LEFA: which
/// server and project, and the revision and content last synced. Absent when
/// the document is not linked, so an unlinked project writes what 12 wrote
/// (under the new number), and an older file loads unlinked. The link's
/// account (`user_id`, `user_handle`) came later inside the same record,
/// optional and with no new number: a link without it loads as nobody's,
/// and an older build reading one with it ignores the two fields.
/// Version 12 stores the weights a builder set for part definitions, in grams
/// by designation. Absent when there are none, so a model without any writes
/// what 11 wrote, and an older file loads with every part at its catalog
/// weight.
/// Version 11 stores instruction documents: manuals laid out from the build's
/// steps (see [`crate::instructions`]). Absent when there are none, so a
/// project without a manual writes what 10 wrote, and a version 10 file loads
/// with none.
/// Version 10 stores groups: named sets of parts inside a submodel. Absent
/// when there are none, so a model without groups writes what 9 wrote.
/// Version 9 stores linked submodels and the rig's root and effectors.
/// Version 8 records which parts the builder put out of the way, and carries
/// the slots the rest of P0 fills in: a stable id per part, the document's own
/// identity and revision, the working scene and any saved shots. Every one of
/// them is optional and writes nothing when unused, so a model that uses none
/// of it round-trips byte for byte as it did under 7.
/// Version 7 stores the builder's corrections to the rig — joints cut and
/// welded by hand, parts bonded, and per-joint overrides.
/// Version 6 stores the pose library and any joint limits a builder changed.
/// Version 5 stores the model's assemblies and which one each part is in.
/// Version 4 adds free transforms, for parts off the build grid.
/// Version 3 stores the build's steps and which step each part belongs to.
/// Version 2 stores positions in LDU and one of the 24 lattice rotations.
/// Version 1 — whole cells and a yaw — still loads; see `from_json`.
pub const SCHEMA_VERSION: u32 = 17;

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
    /// Groups. Version 10 on; absent before, and then there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub groups: Vec<SavedGroup>,
    /// Named poses. Version 6 on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub poses: Vec<SavedPose>,
    /// What the builder corrected about the rig. Version 7 on.
    #[serde(default, skip_serializing_if = "SavedRigEdits::is_empty")]
    pub rig: SavedRigEdits,
    /// What the builder decided about connections: candidates rejected and
    /// connections locked, by part id. Optional and absent when unused, so a
    /// file from before it loads with no decisions and one without any writes
    /// the same bytes it did.
    #[serde(default, skip_serializing_if = "SavedDecisions::is_empty")]
    pub connections: SavedDecisions,
    /// This document's own identity, for telling two lineages apart. Version 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doc_id: Option<String>,
    /// The next part id to hand out.
    ///
    /// Not derivable from `parts`: a document where part 400 was deleted before
    /// saving would reissue 400 on the next load, and anything outside the file
    /// still pointing at the old 400 would be quietly wrong. The allocator's
    /// high-water mark has to be durable. Version 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_part_id: Option<u64>,
    /// The same, for steps. Version 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_step_id: Option<u32>,
    /// The document's version in its own revision chain. Version 8.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub revision: Option<u64>,
    /// The working photograph setup — camera, lens, light, backdrop. Version
    /// 8; before it, the scene was not saved at all.
    ///
    /// Stored as the `litor_photo` value's own JSON rather than restated field
    /// by field. This crate cannot depend on `litor_photo` (§15), and a scene
    /// is a leaf of plain numbers with no ids in it, so there is nothing here
    /// to translate — unlike parts, which have to be named by designation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scene: Option<serde_json::Value>,
    /// Saved shots. Version 8.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub shots: Vec<serde_json::Value>,
    /// Instruction documents. Version 11 on; absent before, and then there
    /// are none. Steps are named by their stable ids, which the file keeps.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub instructions: Vec<crate::instructions::InstructionDocument>,
    /// The weights the builder set, in grams, by part **designation** — the
    /// catalog's index is not a name that survives a reorder. Version 12 on;
    /// absent before, and then every part weighs what the catalog says.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub weights: std::collections::BTreeMap<String, f32>,
    /// The project on LEFA this document is linked to. Version 13 on; absent
    /// before, and then the document is not linked. Never holds the token.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lefa: Option<LefaLink>,
    /// What the builder locked against editing: parts by id, submodels by
    /// id. Absent when nothing is, so a file without locks writes what it
    /// wrote before them, and an older file opens with nothing locked.
    ///
    /// **No schema bump**, on purpose: a lock is a guard on editing, not part
    /// of the model, and a build from before locks that opens a newer file
    /// and ignores the key loses nothing but the guard. Every other reader
    /// of the file is unaffected.
    #[serde(default, skip_serializing_if = "litor_model::Locks::is_empty")]
    pub locks: litor_model::Locks,
    /// The part files the model carries — those the file it came from
    /// brought, for parts no library has — by their path in a parts folder
    /// (`parts/x.dat`, `parts/s/x.dat`, `p/x.dat`), with their text. Only
    /// those the parts, the markers and the textures still reach. Version 14
    /// on; absent before, and then a part no library has is a marker.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub part_files: std::collections::BTreeMap<String, String>,
    /// The `!TEXMAP`s laid on the parts, kept to be written back. Version 14.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub textures: Vec<SavedTexture>,
    /// The images those textures and the part files' own use, by name, in
    /// base64 — the encoding an MPD's `0 !DATA` uses too. Version 14.
    #[serde(default, skip_serializing_if = "std::collections::BTreeMap::is_empty")]
    pub images: std::collections::BTreeMap<String, String>,
    /// Hoses, cables and bands read as one, their parts named by id.
    /// Version 17; absent before, and then there are none. Only those with
    /// a segment in the model, or with none to begin with (a hose no library
    /// here has a segment of, kept to be written back).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub flexibles: Vec<litor_model::Flexible>,
    pub parts: Vec<SavedInstance>,
}

/// A builder's corrections to the rig, keyed the same way poses are: by
/// **part id**. Joints are numbered afresh on every auto-rig, so the parts a
/// joint is made of are the only name for it that survives a reload.
///
/// Version 7 and earlier keyed these by position in `parts` instead. The
/// numbers did not have to change: ids were handed out in file order, so an
/// old file's index already was the id its part received.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedRigEdits {
    /// `[part a, part b, kind]` — a joint the builder cut by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cuts: Vec<(u64, u64, String)>,
    /// Joints the builder says do not move.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub welds: Vec<(u64, u64)>,
    /// Parts held together by hand.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bonds: Vec<(u64, u64)>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tuning: Vec<SavedTuning>,
    /// The part the builder said holds still. Version 9 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub root: Option<u64>,
    /// `[part, label, chain]` — parts to pull the model by. Version 9 on.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effectors: Vec<(u64, String, u8)>,
    /// The effectors held still while another is dragged, by part.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pinned: Vec<u64>,
}

impl SavedRigEdits {
    pub fn is_empty(&self) -> bool {
        self.cuts.is_empty()
            && self.welds.is_empty()
            && self.bonds.is_empty()
            && self.tuning.is_empty()
            && self.root.is_none()
            && self.effectors.is_empty()
    }
}

/// The builder's connection decisions, by part id. See
/// [`crate::decisions`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SavedDecisions {
    /// `[part a, part b, when]` — a candidate the builder rejected, and the
    /// Unix second it was rejected at.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rejected: Vec<(u64, u64, u64)>,
    /// `[part a, part b]` — a connection the builder locked.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub locked: Vec<(u64, u64)>,
}

impl SavedDecisions {
    pub fn is_empty(&self) -> bool {
        self.rejected.is_empty() && self.locked.is_empty()
    }
}

/// One joint's overrides. Every field is optional and absent means *what
/// auto-rigging said*, so a file records only what somebody actually changed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedTuning {
    pub a: u64,
    pub b: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// World LDU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pivot: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<[f32; 3]>,
    /// `[least, most]` in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<[f32; 2]>,
    /// Radians between the positions the joint holds, if it ratchets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<f32>,
    /// Held at its built angle. Version 9 on, as are the three below.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub locked: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis_locked: Option<[bool; 3]>,
    /// A ball's twist, `[least, most]` in radians.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub twist: Option<[f32; 2]>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub checked: bool,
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
    pub joints: Vec<(u64, u64, f32, f32, f32)>,
    /// Version 9 on.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub created: u64,
}

fn is_zero(n: &u64) -> bool {
    *n == 0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedSubmodel {
    pub id: u32,
    pub name: String,
    /// Absent for the model itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    /// The linked group this assembly is an instance of. Version 9 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<litor_model::Link>,
}

/// A group. Members are named by part id, as the rig's corrections are.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedGroup {
    pub id: u32,
    pub name: String,
    /// The submodel it sits in. Absent for the model itself.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submodel: Option<u32>,
    /// The group it sits inside, when nested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    #[serde(default)]
    pub members: Vec<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedStep {
    pub id: u32,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Where the step is looked at from. Version 9 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<[f32; 6]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedInstance {
    /// Stable instance id. Version 8 on.
    ///
    /// Absent in version 7 and earlier, where a part's **position in `parts`**
    /// was its identity — and since ids are handed out in file order on load,
    /// an old file's index already *is* the id it gets. That is what makes the
    /// migration free: the numbers in `rig` and `poses` mean the same thing
    /// before and after. `Option` rather than a defaulted `u64` because id 0
    /// is a real id and "absent" has to be distinguishable from it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<u64>,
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
    /// Put out of the way by the builder. Version 8 on.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Its place in a linked definition. Version 9 on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
}

/// Why a project file could not be opened at all.
///
/// Short on purpose. Anything a file says that this build or this library
/// cannot use — a part the catalog does not have, a pose naming a part that
/// is not there — is not a reason to refuse the file: it is carried
/// ([`Carried`]) and said ([`Note`]).
#[derive(Debug)]
pub enum LoadError {
    Json(serde_json::Error),
    /// A newer file than this build understands (§16.1).
    UnsupportedVersion(u32),
    /// Past what a project is read to: this many bytes, or this many parts.
    /// See [`MAX_FILE_BYTES`] and [`MAX_PARTS`].
    TooLarge { bytes: usize, parts: usize },
}

/// The largest `.litor` this reads. A project of the largest models LDraw
/// ships is a few megabytes; a file a hundred times that is not one.
pub const MAX_FILE_BYTES: usize = 256 * 1024 * 1024;
/// The most parts a project may hold — the importer's own limit
/// (`litor_io::limits::PARTS`), so a model that imports can be saved and
/// opened again.
pub const MAX_PARTS: usize = litor_io::limits::PARTS;

impl std::fmt::Display for LoadError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Json(e) => write!(f, "malformed project file: {e}"),
            Self::UnsupportedVersion(v) => {
                write!(f, "project uses schema version {v}, this build supports {SCHEMA_VERSION}")
            }
            Self::TooLarge { bytes, parts } => write!(
                f,
                "project is {bytes} bytes with {parts} parts; this reads up to {MAX_FILE_BYTES} bytes and {MAX_PARTS} parts"
            ),
        }
    }
}

impl std::error::Error for LoadError {}

/// What a file held that the model it opened into cannot: kept exactly as it
/// was written, so the next save writes it back.
///
/// Opening a file used to drop these. A part the catalog did not have
/// refused the whole file; a pose or a rig correction naming a part that was
/// not there was filtered out on the way in, and so out of the file on the
/// next save — without a word either time. A library that gains the part
/// later, or a build that knows the joint, finds everything where it was.
#[derive(Debug, Clone, Default)]
pub struct Carried {
    /// Parts the catalog has no entry for, as saved, each with the id it was
    /// read under.
    pub parts: Vec<SavedInstance>,
    /// Rig corrections that name a part the model does not have, or a kind
    /// of joint this build does not know.
    pub rig: SavedRigEdits,
    /// Pose joints that name a part the model does not have, under their
    /// pose's name and creation time.
    pub poses: Vec<SavedPose>,
    pub connections: SavedDecisions,
    /// Group members the model does not have, by group id.
    pub members: Vec<(u32, Vec<u64>)>,
    /// Groups with no member the model has, whole. The model keeps no empty
    /// group, and dropping one would lose its name and place in the tree.
    pub groups: Vec<SavedGroup>,
    /// Weights set for parts this library does not have, by designation.
    pub weights: std::collections::BTreeMap<String, f32>,
    /// Part files the model carries, by path in a parts folder; see
    /// [`ProjectFile::part_files`]. An import puts in what its file brought,
    /// and the app what its catalog gained since. Whatever the model does not
    /// reach is left out of the file.
    pub part_files: std::collections::BTreeMap<String, String>,
    /// The textures on the model's parts; see [`crate::carry`].
    pub textures: Vec<SavedTexture>,
    /// The images they and the part files use, by name.
    pub images: std::collections::BTreeMap<String, Vec<u8>>,
}

impl Carried {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
            && self.rig.is_empty()
            && self.rig.pinned.is_empty()
            && self.poses.is_empty()
            && self.connections.is_empty()
            && self.members.is_empty()
            && self.groups.is_empty()
            && self.weights.is_empty()
            && self.part_files.is_empty()
            && self.textures.is_empty()
            && self.images.is_empty()
    }

    /// These part files too, besides the ones already carried. A file
    /// already here — under its name as the library compares names, whatever
    /// its case or folder — keeps its text.
    pub fn add_part_files(&mut self, files: impl IntoIterator<Item = (String, String)>) {
        let mut have: std::collections::HashSet<String> = self.part_files.keys().map(|p| crate::carry::file_key(p)).collect();
        for (path, text) in files {
            if have.insert(crate::carry::file_key(&path)) {
                self.part_files.insert(path, text);
            }
        }
    }

    /// Whether every one of these part files is carried already, in the
    /// sense of [`Carried::add_part_files`].
    pub fn carries_all(&self, files: &[(String, String)]) -> bool {
        let have: std::collections::HashSet<String> = self.part_files.keys().map(|p| crate::carry::file_key(p)).collect();
        files.iter().all(|(path, _)| have.contains(&crate::carry::file_key(path)))
    }

    /// Where each carried part stands, as the markers an import draws for a
    /// part no library has ([`crate::import::MissingPart`]).
    pub fn markers(&self) -> Vec<crate::import::MissingPart> {
        self.parts
            .iter()
            .map(|p| crate::import::MissingPart {
                designation: p.part.clone(),
                at: match (p.transform, p.orient) {
                    (Some(t), _) => glam::Vec3::new(t[9], t[10], t[11]),
                    (None, Some(_)) => Pos::new(p.x, p.y, p.z).to_vec3(),
                    // Version 1's corner, in cells: close enough to mark.
                    (None, None) => Pos::from_cells(p.x, p.y, p.z).to_vec3(),
                },
                rotation: match (p.transform, p.orient) {
                    (Some(t), _) => [[t[0], t[1], t[2]], [t[3], t[4], t[5]], [t[6], t[7], t[8]]],
                    (None, Some(index)) => {
                        let m = litor_model::Orientation::from_index(index).unwrap_or_default().to_mat4();
                        [m.x_axis.truncate().to_array(), m.y_axis.truncate().to_array(), m.z_axis.truncate().to_array()]
                    }
                    (None, None) => crate::import::UNTURNED,
                },
                color: p.color,
                submodel: p.submodel.map_or(SubmodelId::ROOT, SubmodelId),
            })
            .collect()
    }

    /// Every part id the carried things name.
    fn ids(&self) -> impl Iterator<Item = u64> + '_ {
        let rig = &self.rig;
        self.parts
            .iter()
            .filter_map(|p| p.id)
            .chain(rig.cuts.iter().flat_map(|(a, b, _)| [*a, *b]))
            .chain(rig.welds.iter().chain(&rig.bonds).flat_map(|(a, b)| [*a, *b]))
            .chain(rig.tuning.iter().flat_map(|t| [t.a, t.b]))
            .chain(rig.root)
            .chain(rig.effectors.iter().map(|e| e.0))
            .chain(self.poses.iter().flat_map(|p| p.joints.iter().flat_map(|j| [j.0, j.1])))
            .chain(self.connections.rejected.iter().flat_map(|(a, b, _)| [*a, *b]))
            .chain(self.connections.locked.iter().flat_map(|(a, b)| [*a, *b]))
            .chain(self.members.iter().flat_map(|(_, m)| m.iter().copied()))
            .chain(self.groups.iter().flat_map(|g| g.members.iter().copied()))
    }
}

/// Something about a file worth telling the builder who opened it: what was
/// off, and what was done about it. Most are carried ([`Carried`]); the step
/// a part is put back into is the one thing changed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Note {
    /// A part the catalog has no entry for. Kept in the file, and drawn as a
    /// marker where it stands.
    UnknownPart { part: u64, designation: String },
    /// Something that names a part the model does not have — one the file
    /// has no entry for, or one the catalog does not. Kept.
    Dangling { what: Reference, parts: Vec<u64>, missing: Vec<u64> },
    /// A cut of a kind of joint this build does not know. Kept.
    UnknownJointKind { parts: [u64; 2], kind: String },
    /// A part in an assembly the file never declared. The assembly is
    /// declared again, under a made-up name, so the part stays in it.
    UndeclaredAssembly { part: u64, assembly: u32 },
    /// A part in a step the file does not have. It is put in the first step.
    UnknownStep { part: u64, step: u32 },
    /// A weight for a part this library does not have. Kept.
    UnknownWeight { designation: String },
    /// A submodel whose parents loop, or name one the file does not have.
    /// It is put in the model itself, with everything inside it.
    AssemblyOutOfTree { assembly: u32 },
    /// Part files and images the file carried past what a project may
    /// bring ([`litor_io::limits::CARRIED_FILES`] and
    /// [`litor_io::limits::CARRIED_BYTES`]), or images that were not
    /// base64. Left out; the parts that needed them are markers.
    CarriedFilesLeftOut { files: usize },
}

/// What a dangling reference is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Reference {
    Cut,
    Weld,
    Bond,
    Tuning,
    /// The part the model is hung from.
    Root,
    Effector { label: String },
    PoseJoint { pose: String },
    Rejected,
    Locked,
    GroupMember { group: String },
}

/// Serialise a model.
pub fn to_json(model: &Model, name: &str, designation: impl Fn(litor_model::PartId) -> String) -> String {
    to_json_with(
        model,
        name,
        designation,
        &crate::rig::PoseLibrary::default(),
        &crate::rig::RigEdits::default(),
    )
}

/// Serialise a model together with its pose library.
pub fn to_json_with(
    model: &Model,
    name: &str,
    designation: impl Fn(litor_model::PartId) -> String,
    poses: &crate::rig::PoseLibrary,
    edits: &crate::rig::RigEdits,
) -> String {
    to_json_full(model, name, designation, poses, edits, None, &[])
}

/// The same, with the photograph setup and any saved shots.
///
/// `scene` and `shots` arrive already serialised, because this crate cannot
/// see `litor_photo` (§15) and does not need to: they are leaves of plain
/// numbers with no part ids to translate.
#[allow(clippy::too_many_arguments)]
pub fn to_json_full(
    model: &Model,
    name: &str,
    designation: impl Fn(litor_model::PartId) -> String,
    poses: &crate::rig::PoseLibrary,
    edits: &crate::rig::RigEdits,
    scene: Option<serde_json::Value>,
    shots: &[serde_json::Value],
) -> String {
    to_json_document(model, name, designation, poses, edits, scene, shots, &[])
}

/// The whole document: model, poses, rig, scene, shots and instruction
/// documents. Unlinked; see [`to_json_linked`].
#[allow(clippy::too_many_arguments)]
pub fn to_json_document(
    model: &Model,
    name: &str,
    designation: impl Fn(litor_model::PartId) -> String,
    poses: &crate::rig::PoseLibrary,
    edits: &crate::rig::RigEdits,
    scene: Option<serde_json::Value>,
    shots: &[serde_json::Value],
    instructions: &[crate::instructions::InstructionDocument],
) -> String {
    to_json_linked(model, name, designation, poses, edits, scene, shots, instructions, None)
}

/// The whole document and its link to LEFA, if it has one. With `None` this
/// writes exactly what [`to_json_document`] does.
#[allow(clippy::too_many_arguments)]
pub fn to_json_linked(
    model: &Model,
    name: &str,
    designation: impl Fn(litor_model::PartId) -> String,
    poses: &crate::rig::PoseLibrary,
    edits: &crate::rig::RigEdits,
    scene: Option<serde_json::Value>,
    shots: &[serde_json::Value],
    instructions: &[crate::instructions::InstructionDocument],
    lefa: Option<&LefaLink>,
) -> String {
    to_json_carrying(model, name, designation, poses, edits, scene, shots, instructions, lefa, &Carried::default())
}

/// The whole document, with what the file it was opened from held that the
/// model could not ([`Carried`]) written back beside it. With nothing carried
/// this writes exactly what [`to_json_linked`] does.
#[allow(clippy::too_many_arguments)]
pub fn to_json_carrying(
    model: &Model,
    name: &str,
    designation: impl Fn(litor_model::PartId) -> String,
    poses: &crate::rig::PoseLibrary,
    edits: &crate::rig::RigEdits,
    scene: Option<serde_json::Value>,
    shots: &[serde_json::Value],
    instructions: &[crate::instructions::InstructionDocument],
    lefa: Option<&LefaLink>,
    carried: &Carried,
) -> String {
    // A correction, pose or decision is written only while both its parts
    // are in the model. One left behind by a deletion would come back on the
    // next open as a reference to a part that is not there — which is what
    // the file is now careful to keep and to say — when it is only a part
    // somebody deleted. Undo still has it: this trims the file, not `edits`.
    let present: std::collections::HashSet<u64> = model.iter().map(|i| i.id.0).collect();
    let here = |p: litor_model::PartInstanceId| present.contains(&p.0);
    // No index map any more: a part's id *is* its name in the file, so a
    // joint cannot be silently dropped because its part moved in the vector.
    let mut file = ProjectFile {
        schema_version: SCHEMA_VERSION,
        name: name.to_owned(),
        steps: model
            .steps()
            .iter()
            .map(|s| SavedStep { id: s.id.0, name: s.name.clone(), note: s.note.clone(), camera: s.camera })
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
                    link: s.link,
                })
                .collect()
        } else {
            Vec::new()
        },
        // Only parts still in the model, and only groups still holding one —
        // a file never names a part it does not have.
        groups: {
            let stale: std::collections::HashSet<litor_model::PartInstanceId> = model
                .groups()
                .iter()
                .flat_map(|g| g.members.iter().copied())
                .filter(|p| model.get(*p).is_none())
                .collect();
            let mut pruned = model.groups_without(&stale);
            pruned.sort_by_key(|g| g.id);
            pruned
                .into_iter()
                .map(|g| SavedGroup {
                    id: g.id.0,
                    name: g.name,
                    submodel: (g.submodel != SubmodelId::ROOT).then_some(g.submodel.0),
                    parent: g.parent.map(|p| p.0),
                    members: {
                        let mut m: Vec<u64> = g.members.iter().map(|p| p.0).collect();
                        m.sort_unstable();
                        m
                    },
                })
                .collect()
        },
        poses: poses
            .poses
            .iter()
            .map(|pose| SavedPose {
                name: pose.name.clone(),
                joints: pose
                    .angles
                    .iter()
                    .filter(|((a, b), _)| here(*a) && here(*b))
                    .map(|((a, b), r)| (a.0, b.0, r[0], r[1], r[2]))
                    .collect(),
                note: pose.note.clone(),
                created: pose.created,
            })
            .collect(),
        rig: {
            let at = |(a, b): &crate::rig::PartPair| (here(*a) && here(*b)).then_some((a.0, b.0));
            SavedRigEdits {
                cuts: {
                    let mut out: Vec<(u64, u64, String)> = edits
                        .cuts
                        .iter()
                        .filter_map(|(k, port)| {
                            let (a, b) = at(k)?;
                            Some((a, b, port.key().to_owned()))
                        })
                        .collect();
                    out.sort_unstable();
                    out
                },
                // Sorted, because these are sets and maps: written in
                // whatever order they happened to hash, saving the same
                // project twice would produce two different files.
                welds: {
                    let mut out: Vec<(u64, u64)> =
                        edits.welds.iter().filter_map(at).collect();
                    out.sort_unstable();
                    out
                },
                bonds: {
                    let mut out: Vec<(u64, u64)> = edits.bonds.iter().filter_map(at).collect();
                    out.sort_unstable();
                    out
                },
                tuning: {
                    let mut tuning: Vec<(&crate::rig::PartPair, &crate::rig::JointTuning)> =
                        edits.tuning.iter().filter(|(_, t)| !t.is_empty()).collect();
                    tuning.sort_unstable_by_key(|(k, _)| **k);
                    tuning
                    .into_iter()
                    .filter_map(|(k, t)| {
                        let (a, b) = at(k)?;
                        Some(SavedTuning {
                            a,
                            b,
                            kind: t.port.map(|p| p.key().to_owned()),
                            pivot: t.pivot.map(|v| v.to_array()),
                            axis: t.axis.map(|v| v.to_array()),
                            limits: t.limits.map(|l| [l.min, l.max]),
                            step: t.limits.and_then(|l| l.step),
                            locked: t.locked,
                            axis_locked: t.axis_locked.iter().any(|b| *b).then_some(t.axis_locked),
                            twist: t.twist.map(|l| [l.min, l.max]),
                            checked: t.checked,
                        })
                    })
                    .collect()
                },
                root: edits.root.filter(|r| here(*r)).map(|r| r.0),
                effectors: edits
                    .effectors
                    .iter()
                    .filter(|e| here(e.part))
                    .map(|e| (e.part.0, e.label.clone(), e.chain))
                    .collect(),
                pinned: edits.effectors.iter().filter(|e| e.pinned && here(e.part)).map(|e| e.part.0).collect(),
            }
        },
        // Sorted already: the decisions are kept in ordered sets.
        connections: SavedDecisions {
            rejected: edits
                .connections
                .rejected
                .iter()
                .filter(|((a, b), _)| here(*a) && here(*b))
                .map(|(&(a, b), &at)| (a.0, b.0, at))
                .collect(),
            locked: edits
                .connections
                .locked
                .iter()
                .filter(|(a, b)| here(*a) && here(*b))
                .map(|&(a, b)| (a.0, b.0))
                .collect(),
        },
        doc_id: None,
        scene,
        shots: shots.to_vec(),
        instructions: instructions.to_vec(),
        // A map keyed by designation is sorted already, so the same weights
        // write the same bytes.
        weights: model.weight_overrides().iter().map(|(part, g)| (designation(*part), *g)).collect(),
        // Only what is still there: a lock kept for a deleted part's undo
        // has no business in the file.
        locks: litor_model::Locks {
            parts: model.locks().parts.iter().copied().filter(|id| model.get(*id).is_some()).collect(),
            submodels: model.locks().submodels.iter().copied().filter(|id| model.submodel(*id).is_some()).collect(),
        },
        lefa: lefa.cloned(),
        // From `carried`, once the parts are known; see `carry_files_into`.
        part_files: Default::default(),
        textures: Vec::new(),
        images: Default::default(),
        flexibles: model
            .flexibles()
            .iter()
            .filter(|f| f.members.is_empty() || f.members.iter().any(|m| here(*m)))
            .cloned()
            .collect(),
        next_part_id: Some(model.next_instance_id()),
        next_step_id: Some(model.next_step_id()),
        revision: None,
        // **Sorted by id.** The model's own order is insertion order, which
        // `remove`/`insert` shuffles: deleting a part and undoing put it back
        // at the end, so saving the same model twice produced two different
        // files. Ids give a stable order and the sorted-file discipline the
        // rest of this module already keeps.
        parts: {
            let mut parts: Vec<&PartInstance> = model.iter().collect();
            parts.sort_unstable_by_key(|i| i.id.0);
            parts
        }
            .into_iter()
            .map(|i| SavedInstance {
                id: Some(i.id.0),
                hidden: i.hidden,
                slot: i.slot,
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
    carry_into(&mut file, carried, model);
    carry_files_into(&mut file, carried);
    // A pose with no joint left says nothing; it is not written.
    file.poses.retain(|p| !p.joints.is_empty());
    serde_json::to_string_pretty(&file).expect("project serialises")
}

/// The part files, textures and images the model still has a use for.
///
/// A texture is written while every part it covers is in the file, placed
/// or carried; a part file while one of those parts, or a texture's lines,
/// reaches it; an image while a texture or a part file written names it.
fn carry_files_into(file: &mut ProjectFile, carried: &Carried) {
    if carried.part_files.is_empty() && carried.textures.is_empty() {
        return;
    }
    let ids: std::collections::HashSet<u64> = file.parts.iter().filter_map(|p| p.id).collect();
    file.textures =
        carried.textures.iter().filter(|t| t.parts.iter().all(|p| ids.contains(&p.id))).cloned().collect();
    file.part_files = crate::carry::reached(
        &carried.part_files,
        file.parts.iter().map(|p| p.part.as_str()),
        file.textures.iter().flat_map(|t| t.lines.iter().map(String::as_str)),
    );
    file.images = crate::carry::named_images(&carried.images, &file.textures, file.part_files.values())
        .into_iter()
        .map(|(name, bytes)| (name, litor_io::base64::encode(bytes)))
        .collect();
}

/// Put back what the file was opened with and the model could not hold.
///
/// Each list stays sorted, as the rest of the file is, so carrying something
/// does not make two saves of one document differ. Where the model has moved
/// on — a carried part's step or assembly deleted, a pose deleted or renamed,
/// a group deleted — what hangs off it goes the way the model's own would.
fn carry_into(file: &mut ProjectFile, carried: &Carried, model: &Model) {
    if carried.is_empty() {
        return;
    }
    let steps: std::collections::HashSet<u32> = model.steps().iter().map(|s| s.id.0).collect();
    let assemblies: std::collections::HashSet<u32> = model.submodels().iter().map(|s| s.id.0).collect();
    for saved in &carried.parts {
        let mut part = saved.clone();
        if part.step.is_some_and(|s| !steps.contains(&s)) {
            part.step = Some(model.first_step().0);
        }
        if part.submodel.is_some_and(|s| !assemblies.contains(&s)) {
            part.submodel = None;
        }
        file.parts.push(part);
    }
    file.parts.sort_by_key(|p| p.id.unwrap_or(u64::MAX));

    let rig = &mut file.rig;
    rig.cuts.extend(carried.rig.cuts.iter().cloned());
    rig.cuts.sort_unstable();
    rig.cuts.dedup();
    for (into, from) in [(&mut rig.welds, &carried.rig.welds), (&mut rig.bonds, &carried.rig.bonds)] {
        into.extend(from.iter().copied());
        into.sort_unstable();
        into.dedup();
    }
    rig.tuning.extend(carried.rig.tuning.iter().cloned());
    rig.tuning.sort_by_key(|t| (t.a, t.b));
    rig.root = rig.root.or(carried.rig.root);
    rig.effectors.extend(carried.rig.effectors.iter().cloned());
    rig.pinned.extend(carried.rig.pinned.iter().copied());

    for pose in &carried.poses {
        if let Some(into) = file.poses.iter_mut().find(|p| p.name == pose.name && p.created == pose.created) {
            into.joints.extend(pose.joints.iter().copied());
        }
    }

    let decisions = &mut file.connections;
    decisions.rejected.extend(carried.connections.rejected.iter().copied());
    decisions.rejected.sort_unstable();
    decisions.rejected.dedup();
    decisions.locked.extend(carried.connections.locked.iter().copied());
    decisions.locked.sort_unstable();
    decisions.locked.dedup();

    for (id, members) in &carried.members {
        if let Some(group) = file.groups.iter_mut().find(|g| g.id == *id) {
            group.members.extend(members.iter().copied());
            group.members.sort_unstable();
            group.members.dedup();
        }
    }
    for group in &carried.groups {
        // A group made since has the id now; the newer one wins.
        if !file.groups.iter().any(|g| g.id == group.id) {
            file.groups.push(group.clone());
        }
    }
    file.groups.sort_by_key(|g| g.id);

    for (designation, g) in &carried.weights {
        file.weights.entry(designation.clone()).or_insert(*g);
    }
}

/// Parse a model. Ids are reassigned on load; nothing outside the file refers
/// to them yet.
///
/// The model alone: what the file held that the model cannot is left out,
/// which is right for a look at an old revision and wrong for opening the
/// document — that is [`from_json_full`], which keeps it.
pub fn from_json(
    json: &str,
    lookup: impl Fn(&str) -> Option<litor_model::PartId>,
    extent_of: impl Fn(litor_model::PartId) -> litor_model::Extent,
) -> Result<(Model, String), LoadError> {
    from_json_full(json, lookup, extent_of).map(|l| (l.model, l.name))
}

/// The model, what it could not take, and what to say about that.
fn read_model(
    file: &ProjectFile,
    lookup: &impl Fn(&str) -> Option<litor_model::PartId>,
    extent_of: impl Fn(litor_model::PartId) -> litor_model::Extent,
) -> Result<(Model, Carried, Vec<Note>), LoadError> {
    if file.schema_version > SCHEMA_VERSION {
        return Err(LoadError::UnsupportedVersion(file.schema_version));
    }

    let mut model = Model::new();
    let mut carried = Carried::default();
    let mut notes = Vec::new();

    // Steps first: a part cannot be put in a step that is not there yet.
    // A file without steps is one step long, and `Model::new` already made it.
    let mut steps: Vec<StepId> = vec![model.first_step()];
    if !file.steps.is_empty() {
        model.set_steps(
            file.steps
                .iter()
                .map(|s| Step { id: StepId(s.id), name: s.name.clone(), note: s.note.clone(), camera: s.camera })
                .collect(),
        );
        steps = model.steps().iter().map(|s| s.id).collect();
    }

    // Assemblies next, for the same reason. One a part claims and the file
    // never declared is declared again rather than the part moved out of
    // it: put in the model itself, the part would be saved there next time,
    // and the assembly it was in would be gone from the file.
    let mut submodels: Vec<Submodel> = if file.submodels.is_empty() {
        model.submodels().to_vec()
    } else {
        file.submodels
            .iter()
            .map(|s| Submodel { id: SubmodelId(s.id), name: s.name.clone(), parent: s.parent.map(SubmodelId), link: s.link })
            .collect()
    };
    let declared: std::collections::HashSet<u32> = submodels.iter().map(|s| s.id.0).collect();
    let undeclared: std::collections::BTreeSet<u32> =
        file.parts.iter().filter_map(|p| p.submodel).filter(|s| !declared.contains(s)).collect();
    for id in &undeclared {
        submodels.push(Submodel {
            id: SubmodelId(*id),
            name: format!("Assembly {id}"),
            parent: Some(SubmodelId::ROOT),
            link: None,
        });
    }
    if !file.submodels.is_empty() || !undeclared.is_empty() {
        model.set_submodels(submodels);
        // A file can say what the editor never lets happen: a submodel
        // inside itself, or inside one that is not there. Each such is put
        // in the model itself rather than left unreachable in the tree.
        for id in model.break_submodel_cycles() {
            notes.push(Note::AssemblyOutOfTree { assembly: id.0 });
        }
    }
    let known: Vec<SubmodelId> = model.submodels().iter().map(|s| s.id).collect();

    let ids = assign_ids(&file.parts);
    for (saved, id) in file.parts.iter().zip(&ids) {
        let id = *id;
        if let Some(assembly) = saved.submodel.filter(|s| undeclared.contains(s)) {
            notes.push(Note::UndeclaredAssembly { part: id.0, assembly });
        }
        // A part no library here has is kept as it was written, under the id
        // it was read with, and written back on the next save. The import
        // draws one as a marker where it stands, and so does this.
        let Some(part) = lookup(&saved.part) else {
            notes.push(Note::UnknownPart { part: id.0, designation: saved.part.clone() });
            carried.parts.push(SavedInstance { id: Some(id.0), ..saved.clone() });
            continue;
        };
        // Version 1 stored the *corner* of a footprint in whole cells, and
        // only a yaw. Both still load: the corner becomes the part's origin
        // once its extent is known, which is why that lookup is a parameter.
        // An unknown step id would hide the part, so it falls back to the
        // first step rather than disappearing — and says so.
        let step = match saved.step.map(StepId) {
            Some(s) if steps.contains(&s) => s,
            Some(s) => {
                notes.push(Note::UnknownStep { part: id.0, step: s.0 });
                model.first_step()
            }
            None => model.first_step(),
        };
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
                hidden: saved.hidden,
                slot: saved.slot,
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
            hidden: saved.hidden,
            slot: saved.slot,
            ..PartInstance::on_grid(id, part, saved.color, pos, orient, step)
        });
    }
    // A weight for a part this library does not have is kept for the file,
    // and one that is not a weight is dropped by the model: losing a
    // correction is a small thing beside losing the model.
    if !file.weights.is_empty() {
        let mut weights = Vec::new();
        for (designation, g) in &file.weights {
            match lookup(designation) {
                Some(part) => weights.push((part, *g)),
                None => {
                    notes.push(Note::UnknownWeight { designation: designation.clone() });
                    carried.weights.insert(designation.clone(), *g);
                }
            }
        }
        model.set_weight_overrides(weights.into_iter().collect());
    }
    if !file.flexibles.is_empty() {
        // Kept whole, segments the model does not have included: they are
        // what an undo or a library that gains the part would bring back.
        model.set_flexibles(file.flexibles.clone());
    }
    if !file.locks.is_empty() {
        // A lock on a part or submodel the file does not have locks nothing.
        model.set_locks(litor_model::Locks {
            parts: file.locks.parts.iter().copied().filter(|id| model.get(*id).is_some()).collect(),
            submodels: file.locks.submodels.iter().copied().filter(|id| model.submodel(*id).is_some()).collect(),
        });
    }
    if !file.groups.is_empty() {
        // Members the model does not have stay with their group in the file.
        for g in &file.groups {
            let gone: Vec<u64> =
                g.members.iter().copied().filter(|p| model.get(litor_model::PartInstanceId(*p)).is_none()).collect();
            if !gone.is_empty() {
                notes.push(Note::Dangling {
                    what: Reference::GroupMember { group: g.name.clone() },
                    parts: gone.clone(),
                    missing: gone.clone(),
                });
                carried.members.push((g.id, gone));
            }
        }
        model.set_groups(groups_from(&file.groups, &model, &known));
        // Groups left holding nothing go, as they would have on deletion —
        // from the model. The file keeps them whole.
        model.prune_groups();
        let mut whole = std::collections::HashSet::new();
        for g in &file.groups {
            let id = litor_model::GroupId(g.id);
            if model.group(id).is_none() && carried.members.iter().any(|(m, _)| *m == g.id) && whole.insert(g.id) {
                carried.groups.push(g.clone());
            }
        }
        carried.members.retain(|(id, _)| !whole.contains(id));
    }
    // Restore the allocators, so a part that was deleted before the save does
    // not have its id handed out again. See `Model::next_instance_id`.
    if let Some(next) = file.next_part_id {
        model.set_next_instance_id(next);
    }
    if let Some(next) = file.next_step_id {
        model.set_next_step_id(next);
    }
    Ok((model, carried, notes))
}

/// The saved groups, made safe to use.
///
/// A hand-edited or truncated file can name parts that are not there, put one
/// part in two groups, repeat a group id or make groups each other's parents.
/// Each is dropped or cut rather than refused: losing a grouping is a small
/// thing beside losing the model.
fn groups_from(saved: &[SavedGroup], model: &Model, known: &[SubmodelId]) -> Vec<litor_model::Group> {
    use litor_model::{Group, GroupId, PartInstanceId};
    let mut seen_parts = std::collections::HashSet::new();
    let mut seen_ids = std::collections::HashSet::new();
    let mut groups: Vec<Group> = Vec::new();
    for g in saved {
        if !seen_ids.insert(g.id) {
            continue;
        }
        let members = g
            .members
            .iter()
            .map(|p| PartInstanceId(*p))
            .filter(|p| model.get(*p).is_some() && seen_parts.insert(*p))
            .collect();
        groups.push(Group {
            id: GroupId(g.id),
            name: g.name.clone(),
            submodel: g.submodel.map(SubmodelId).filter(|s| known.contains(s)).unwrap_or(SubmodelId::ROOT),
            parent: g.parent.map(GroupId),
            members,
        });
    }
    // A parent chain that comes back round on itself is cut where it closes.
    for i in 0..groups.len() {
        let mut at = groups[i].parent;
        for _ in 0..=groups.len() {
            match at {
                Some(p) if p == groups[i].id => {
                    groups[i].parent = None;
                    break;
                }
                Some(p) => at = groups.iter().find(|g| g.id == p).and_then(|g| g.parent),
                None => break,
            }
        }
    }
    groups
}

/// What each saved part's id is.
///
/// **The ids in the file when they are all there and all different; the
/// position in `parts` otherwise.** One rule covers three cases with the same
/// answer: a version 7 file has no ids and its index *is* the id it used to
/// receive, a hand-edited file with a duplicate falls back rather than
/// collapsing two parts into one, and a truncated file does too.
fn assign_ids(parts: &[SavedInstance]) -> Vec<litor_model::PartInstanceId> {
    let declared: Option<Vec<u64>> = parts.iter().map(|p| p.id).collect();
    if let Some(ids) = declared {
        let distinct: std::collections::HashSet<u64> = ids.iter().copied().collect();
        if distinct.len() == ids.len() {
            return ids.into_iter().map(litor_model::PartInstanceId).collect();
        }
    }
    (0..parts.len() as u64).map(litor_model::PartInstanceId).collect()
}

/// Read a model, its name and the poses saved with it.
pub fn from_json_with(
    json: &str,
    lookup: impl Fn(&str) -> Option<litor_model::PartId>,
    extent_of: impl Fn(litor_model::PartId) -> litor_model::Extent,
) -> Result<(Model, String, crate::rig::PoseLibrary, crate::rig::RigEdits), LoadError> {
    from_json_full(json, lookup, extent_of).map(|l| (l.model, l.name, l.poses, l.edits))
}

/// Everything a project file holds.
pub struct Loaded {
    pub model: Model,
    pub name: String,
    pub poses: crate::rig::PoseLibrary,
    pub edits: crate::rig::RigEdits,
    /// The photograph setup, still as JSON — see [`to_json_full`].
    pub scene: Option<serde_json::Value>,
    pub shots: Vec<serde_json::Value>,
    /// Instruction documents, as saved. Version 11 on.
    pub instructions: Vec<crate::instructions::InstructionDocument>,
    /// The document's link to LEFA. Version 13 on; `None` for an older file
    /// or an unlinked one.
    pub lefa: Option<LefaLink>,
    /// What the file held that the model could not; hand it back to
    /// [`to_json_carrying`] so the next save keeps it.
    pub carried: Carried,
    /// What was off about the file, for the builder who opened it. Empty for
    /// a file this build wrote against this library.
    pub notes: Vec<Note>,
}

/// The part files and images a file carries, taken out of it within the
/// limits an import has, and how many were left out.
struct CarriedFiles {
    part_files: std::collections::BTreeMap<String, String>,
    images: std::collections::BTreeMap<String, Vec<u8>>,
    left_out: usize,
}

impl CarriedFiles {
    fn take(file: &mut ProjectFile) -> Self {
        let (part_files, images, left_out) =
            crate::carry::within_limits(std::mem::take(&mut file.part_files), std::mem::take(&mut file.images));
        Self { part_files, images, left_out }
    }
}

/// The catalog a project needs: this one, with the part files the project
/// carries added, when a part the project names is one this catalog lacks.
///
/// The same rule as an import's ([`crate::import::catalog_for`]): **the
/// library's own part wins**. A part file naming a part the library has is
/// not read, and neither is anything it would only have replaced; the
/// carried file fills holes and never changes a part that was there. So a
/// project opened against a newer library that has gained one of its parts
/// draws the library's, and still carries its own file for a library that
/// lacks it. Every part already in the catalog keeps its id.
///
/// `None` when there is nothing to add, and the caller goes on with the
/// catalog it has.
pub fn catalog_for(file: &ProjectFile, catalog: &litor_parts::Catalog) -> Option<litor_parts::Catalog> {
    let lacking = !file.part_files.is_empty() && file.parts.iter().any(|p| catalog.find(&p.part).is_none());
    if !lacking && file.images.is_empty() {
        return None;
    }
    let (part_files, images, _) = crate::carry::within_limits(file.part_files.clone(), file.images.clone());
    larger(catalog, if lacking { part_files } else { Default::default() }, &images)
}

/// The catalog with these part files and texture images added; `None` when
/// that adds nothing.
fn larger(
    catalog: &litor_parts::Catalog,
    files: std::collections::BTreeMap<String, String>,
    images: &std::collections::BTreeMap<String, Vec<u8>>,
) -> Option<litor_parts::Catalog> {
    let files: Vec<(String, String)> = files.into_iter().collect();
    let grown = if files.is_empty() {
        None
    } else {
        catalog.with_parts(&files).filter(|(_, added)| !added.is_empty()).map(|(c, _)| c)
    };
    if images.is_empty() {
        return grown;
    }
    let images: Vec<(String, Vec<u8>)> = images.iter().map(|(n, b)| (n.clone(), b.clone())).collect();
    grown.as_ref().unwrap_or(catalog).with_images(&images)
}

/// Read a project as the app opens one: against `catalog`, made larger by
/// the part files the project carries when it names a part the catalog
/// lacks (see [`catalog_for`] for which part wins). The larger catalog comes
/// back beside the project, and the model's ids are its; `None` when the
/// project needed nothing added.
///
/// Building it reads every carried part's header, so this belongs off the
/// UI thread with the rest of opening a file.
pub fn from_json_in(
    json: &str,
    catalog: &litor_parts::Catalog,
) -> Result<(Loaded, Option<litor_parts::Catalog>), LoadError> {
    let mut file = parse_file(json)?;
    if file.schema_version > SCHEMA_VERSION {
        return Err(LoadError::UnsupportedVersion(file.schema_version));
    }
    let files = CarriedFiles::take(&mut file);
    let lacking = file.parts.iter().any(|p| catalog.find(&p.part).is_none());
    let part_files = if lacking { files.part_files.clone() } else { Default::default() };
    let grown = larger(catalog, part_files, &files.images);
    let using = grown.as_ref().unwrap_or(catalog);
    let loaded = from_file(file, files, |d| using.find(d), |p| using.size(p).extent())?;
    Ok((loaded, grown))
}

/// The file, refused before anything is built from it when it is past
/// [`MAX_FILE_BYTES`] or [`MAX_PARTS`].
fn parse_file(json: &str) -> Result<ProjectFile, LoadError> {
    if json.len() > MAX_FILE_BYTES {
        return Err(LoadError::TooLarge { bytes: json.len(), parts: 0 });
    }
    let file: ProjectFile = serde_json::from_str(json).map_err(LoadError::Json)?;
    if file.parts.len() > MAX_PARTS {
        return Err(LoadError::TooLarge { bytes: json.len(), parts: file.parts.len() });
    }
    Ok(file)
}

/// Read a project, scene and shots included.
pub fn from_json_full(
    json: &str,
    lookup: impl Fn(&str) -> Option<litor_model::PartId>,
    extent_of: impl Fn(litor_model::PartId) -> litor_model::Extent,
) -> Result<Loaded, LoadError> {
    let mut file = parse_file(json)?;
    let files = CarriedFiles::take(&mut file);
    from_file(file, files, lookup, extent_of)
}

/// [`from_json_full`], once the file is parsed and what it carries taken
/// out of it.
fn from_file(
    file: ProjectFile,
    files: CarriedFiles,
    lookup: impl Fn(&str) -> Option<litor_model::PartId>,
    extent_of: impl Fn(litor_model::PartId) -> litor_model::Extent,
) -> Result<Loaded, LoadError> {
    let (model, mut carried, mut notes) = read_model(&file, &lookup, extent_of)?;
    carried.part_files = files.part_files;
    carried.images = files.images;
    carried.textures = file.textures.clone();
    if files.left_out > 0 {
        notes.push(Note::CarriedFilesLeftOut { files: files.left_out });
    }

    // What a joint's two numbers name. A version 8 file wrote part ids, and
    // so — without knowing it — did every older file: ids were handed out in
    // file order, so an old file's index is the id its part received. One rule
    // reads both, and `assign_ids` is where that is decided.
    //
    // Only parts that made it into the model count. Anything naming another
    // — one the file has no entry for, or one the catalog does not have — is
    // carried as written and said, rather than filtered out of the file by
    // the next save.
    let present: std::collections::HashSet<u64> = model.iter().map(|i| i.id.0).collect();
    let at_one = |n: u64| present.contains(&n).then_some(litor_model::PartInstanceId(n));
    let missing = |parts: &[u64]| -> Vec<u64> { parts.iter().copied().filter(|p| !present.contains(p)).collect() };
    let dangling = |notes: &mut Vec<Note>, what: Reference, parts: &[u64]| -> bool {
        let gone = missing(parts);
        if gone.is_empty() {
            return false;
        }
        notes.push(Note::Dangling { what, parts: parts.to_vec(), missing: gone });
        true
    };

    let mut library = crate::rig::PoseLibrary::default();
    for pose in &file.poses {
        let mut angles = Vec::new();
        let mut kept = Vec::new();
        for &(a, b, x, y, z) in &pose.joints {
            if dangling(&mut notes, Reference::PoseJoint { pose: pose.name.clone() }, &[a, b]) {
                kept.push((a, b, x, y, z));
            } else {
                angles.push(((litor_model::PartInstanceId(a), litor_model::PartInstanceId(b)), [x, y, z]));
            }
        }
        if !kept.is_empty() {
            carried.poses.push(SavedPose { name: pose.name.clone(), joints: kept, note: String::new(), created: pose.created });
        }
        library.poses.push(crate::rig::NamedPose {
            note: pose.note.clone(),
            created: pose.created,
            name: pose.name.clone(),
            angles,
        });
    }

    let pair = |a: u64, b: u64| crate::rig::pair(litor_model::PartInstanceId(a), litor_model::PartInstanceId(b));
    let mut edits = crate::rig::RigEdits::default();
    for (a, b, kind) in &file.rig.cuts {
        if dangling(&mut notes, Reference::Cut, &[*a, *b]) {
            carried.rig.cuts.push((*a, *b, kind.clone()));
            continue;
        }
        match Port::from_key(kind) {
            Some(port) => edits.cuts.push((pair(*a, *b), port)),
            None => {
                notes.push(Note::UnknownJointKind { parts: [*a, *b], kind: kind.clone() });
                carried.rig.cuts.push((*a, *b, kind.clone()));
            }
        }
    }
    for &(a, b) in &file.rig.welds {
        if dangling(&mut notes, Reference::Weld, &[a, b]) {
            carried.rig.welds.push((a, b));
        } else {
            edits.welds.insert(pair(a, b));
        }
    }
    for &(a, b) in &file.rig.bonds {
        if dangling(&mut notes, Reference::Bond, &[a, b]) {
            carried.rig.bonds.push((a, b));
        } else {
            edits.bonds.push(pair(a, b));
        }
    }
    for t in &file.rig.tuning {
        if dangling(&mut notes, Reference::Tuning, &[t.a, t.b]) {
            carried.rig.tuning.push(t.clone());
            continue;
        }
        edits.tuning.insert(
            pair(t.a, t.b),
            crate::rig::JointTuning {
                port: t.kind.as_deref().and_then(Port::from_key),
                pivot: t.pivot.map(glam::Vec3::from),
                axis: t.axis.map(glam::Vec3::from),
                limits: t.limits.map(|[min, max]| crate::rig::Limits { min, max, step: t.step }),
                locked: t.locked,
                axis_locked: t.axis_locked.unwrap_or_default(),
                twist: t.twist.map(|[min, max]| crate::rig::Limits { min, max, step: None }),
                checked: t.checked,
            },
        );
    }
    if let Some(root) = file.rig.root {
        if dangling(&mut notes, Reference::Root, &[root]) {
            carried.rig.root = Some(root);
        } else {
            edits.root = at_one(root);
        }
    }
    for (part, label, chain) in &file.rig.effectors {
        let pinned = file.rig.pinned.contains(part);
        if dangling(&mut notes, Reference::Effector { label: label.clone() }, &[*part]) {
            carried.rig.effectors.push((*part, label.clone(), *chain));
            if pinned {
                carried.rig.pinned.push(*part);
            }
            continue;
        }
        edits.effectors.push(crate::rig::Effector {
            part: litor_model::PartInstanceId(*part),
            label: label.clone(),
            chain: *chain,
            pinned,
        });
    }
    for &(a, b, when) in &file.connections.rejected {
        if dangling(&mut notes, Reference::Rejected, &[a, b]) {
            carried.connections.rejected.push((a, b, when));
        } else {
            edits.connections.rejected.insert(pair(a, b), when);
        }
    }
    for &(a, b) in &file.connections.locked {
        if dangling(&mut notes, Reference::Locked, &[a, b]) {
            carried.connections.locked.push((a, b));
        } else {
            edits.connections.locked.insert(pair(a, b));
        }
    }

    // Nothing made from here on may take an id something carried names:
    // the carried reference would quietly start pointing at it.
    let mut model = model;
    if let Some(top) = carried.ids().max() {
        model.set_next_instance_id(top + 1);
    }
    Ok(Loaded {
        model,
        name: file.name,
        poses: library,
        edits,
        scene: file.scene,
        shots: file.shots,
        instructions: file.instructions,
        lefa: file.lefa,
        carried,
        notes,
    })
}

/// A hash of what a `.litor` file *says*, leaving out its LEFA link.
///
/// What "local changes" is measured with: the link records the hash at the
/// last sync, and recording it changes the link, so a hash over the whole
/// file could never match itself. The JSON is parsed and written back
/// compactly first, so indentation does not count either; the parser keeps
/// keys sorted, so the order is stable. `None` for text that is not JSON.
///
/// FNV-1a, 64 bits, written `fnv1a64:<16 hex digits>`. Not cryptographic and
/// not meant to be: it tells a document from its own earlier self, and the
/// prefix leaves room to change the function without misreading old links.
pub fn content_hash(text: &str) -> Option<String> {
    let mut value: serde_json::Value = serde_json::from_str(text).ok()?;
    if let Some(object) = value.as_object_mut() {
        object.remove("lefa");
    }
    let bytes = serde_json::to_vec(&value).ok()?;
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    Some(format!("fnv1a64:{h:016x}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rig::{PoseLibrary, RigEdits};
    use litor_model::{Extent, GridSize, Orientation, PartId};

    const BRICK: GridSize = GridSize::new(4, 3, 2);

    fn extent_of(_: PartId) -> Extent {
        BRICK.extent()
    }

    #[test]
    fn links_and_slots_survive_a_round_trip() {
        let mut m = model();
        let arm = m.add_submodel("arm", None);
        let copy = m.add_submodel("arm (linked)", None);
        let group = m.next_link_id();
        let shift = litor_model::Transform::translation_of(glam::Vec3::new(200.0, 0.0, 0.0));
        m.set_submodel_link(arm, Some(litor_model::Link { group, frame: litor_model::Transform::IDENTITY }));
        m.set_submodel_link(copy, Some(litor_model::Link { group, frame: shift }));
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        m.get_mut(ids[0]).unwrap().submodel = arm;
        m.get_mut(ids[0]).unwrap().slot = Some(0);
        m.get_mut(ids[1]).unwrap().submodel = copy;
        m.get_mut(ids[1]).unwrap().slot = Some(0);

        let json = to_json(&m, "linked", |_| "3001".into());
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.link_members(group), vec![arm, copy]);
        assert_eq!(back.submodel(copy).unwrap().link.unwrap().frame, shift);
        assert!(back.iter().all(|i| i.slot == Some(0)));
    }

    #[test]
    fn groups_survive_a_round_trip() {
        let mut m = model();
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(0), 1, Pos::from_cells(8, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        let wing = m.add_submodel("wing", None);
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        m.set_part_submodel(&ids, wing);
        let inner = m.create_group("Tip", &ids[..1]).unwrap();
        let outer = m.create_group("Edge", &ids[..2]).unwrap();

        let json = to_json(&m, "grouped", |_| "3001".into());
        assert!(json.contains("\"schema_version\": 17"), "{json}");
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.groups(), m.groups());
        assert_eq!(back.group(inner).unwrap().parent, Some(outer));
        assert_eq!(back.group(outer).unwrap().submodel, wing);
        assert_eq!(back.innermost_group_parts(ids[1]), ids[..2].to_vec());
        // A group made after the load does not take a saved one's id.
        let mut back = back;
        assert!(back.create_group("New", &ids[2..]).unwrap() > outer);
    }

    #[test]
    fn a_file_from_before_groups_loads_with_none() {
        // Schema 9 knew nothing about groups.
        let json = to_json(&model(), "old", |_| "3001".into()).replace("\"schema_version\": 17", "\"schema_version\": 9");
        assert!(json.contains("\"schema_version\": 9"));
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(back.groups().is_empty());
        assert_eq!(back.len(), 2);
    }

    #[test]
    fn a_model_without_groups_writes_nothing_about_them() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("groups"), "{json}");
    }

    #[test]
    fn a_saved_group_naming_missing_parts_keeps_only_what_is_there() {
        // A group of part 7 and part 77, neither of which the file has, and
        // a group of part 0 that claims itself as its parent.
        let json = to_json(&model(), "bad", |_| "3001".into()).replace(
            "\"parts\": [",
            "\"groups\": [{\"id\": 0, \"name\": \"Ghost\", \"members\": [7, 77]},\
             {\"id\": 1, \"name\": \"Real\", \"parent\": 1, \"members\": [0, 0]}],\n  \"parts\": [",
        );
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.groups().len(), 1, "{:?}", back.groups());
        let real = &back.groups()[0];
        assert_eq!(real.name, "Real");
        assert_eq!(real.parent, None);
        assert_eq!(real.members, vec![litor_model::PartInstanceId(0)]);
    }

    #[test]
    fn deleted_parts_are_not_written_into_groups() {
        let mut m = model();
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        m.create_group("Pair", &ids).unwrap();
        m.remove(ids[0]);
        let json = to_json(&m, "gap", |_| "3001".into());
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.groups()[0].members, vec![ids[1]]);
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
            note: "for the hero shot".into(),
            created: 1_790_000_000,
        });

        let json = to_json_with(&m, "posed", |_| "3001".into(), &library, &RigEdits::default());
        let (back, _, loaded, _) =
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
    fn connection_decisions_survive_a_round_trip_and_an_old_file_has_none() {
        use litor_ldraw::ConnectorKind;
        let m = model();
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        let mut edits = RigEdits::default();
        edits.connections.reject(ids[1], ids[0], 1_795_000_000);
        edits.connections.set_locked(ids[0], ids[1], true);

        let json = to_json_with(&m, "decided", |_| "3001".into(), &PoseLibrary::default(), &edits);
        assert!(json.contains("\"connections\""), "{json}");
        let (back, _, _, loaded) = from_json_with(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        let back_ids: Vec<_> = back.iter().map(|i| i.id).collect();
        assert_eq!(loaded.connections.rejected_at(back_ids[0], back_ids[1]), Some(1_795_000_000));
        assert!(loaded.connections.is_locked(back_ids[1], back_ids[0]), "lock round-trips");
        assert_eq!(loaded.connections, edits.connections);

        // The loaded rejection still suppresses the candidate: two loose
        // parts whose stud and tube stop 3 LDU short of each other.
        let mut index = litor_snap::Index::new();
        let at = glam::Vec3::new(0.0, 24.0, 0.0);
        index.insert(litor_snap::Socket::new(back_ids[0], ConnectorKind::Stud, at, glam::Vec3::Y));
        index.insert(litor_snap::Socket::new(back_ids[1], ConnectorKind::StudTube, at + glam::Vec3::X * 3.0, glam::Vec3::NEG_Y));
        assert!(!crate::connect::seatings(&index).is_empty(), "offered while nobody has said no");
        assert!(crate::connect::seatings_except(&index, &loaded.connections).is_empty(), "rejected: not offered");
        let mut restored = loaded.connections.clone();
        assert!(restored.restore(back_ids[0], back_ids[1]));
        assert_eq!(crate::connect::seatings_except(&index, &restored).len(), 2, "restored: offered again");

        // A file from before decisions existed loads with none, and a file
        // with none writes no `connections` at all.
        let plain = to_json_with(&m, "plain", |_| "3001".into(), &PoseLibrary::default(), &RigEdits::default());
        assert!(!plain.contains("connections"));
        let (_, _, _, old) = from_json_with(&plain, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(old.connections.is_empty());
    }

    #[test]
    fn rig_corrections_survive_a_round_trip() {
        let m = model();
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        let mut edits = RigEdits::default();
        edits.cut(ids[0], ids[1], Port::Turntable);
        edits.tune(ids[0], ids[1]).axis = Some(glam::Vec3::X);
        edits.tune(ids[0], ids[1]).limits =
            Some(crate::rig::Limits { min: -0.5, max: 0.5, step: Some(0.25) });
        edits.effectors = vec![
            crate::rig::Effector { part: ids[0], label: "Hand L".into(), chain: 3, pinned: true },
            crate::rig::Effector { part: ids[1], label: "Foot R".into(), chain: 2, pinned: false },
        ];

        let json = to_json_with(&m, "tuned", |_| "3001".into(), &PoseLibrary::default(), &edits);
        let (back, _, _, loaded) =
            from_json_with(&json, |_| Some(PartId(0)), extent_of).expect("loads");

        // Ids are handed out afresh on load, so a correction must come back
        // pointing at the parts in the *same positions*, not the same numbers.
        let back_ids: Vec<_> = back.iter().map(|i| i.id).collect();
        let key = crate::rig::pair(back_ids[0], back_ids[1]);
        assert_eq!(loaded.cuts, vec![(key, Port::Turntable)]);
        let tuning = loaded.tuning.get(&key).expect("the tuning came back");
        assert_eq!(tuning.axis, Some(glam::Vec3::X));
        assert_eq!(tuning.limits.map(|l| (l.min, l.max, l.step)), Some((-0.5, 0.5, Some(0.25))));
        assert_eq!(tuning.pivot, None, "nothing was said about the pivot");
        let effectors: Vec<_> = loaded.effectors.iter().map(|e| (e.part, e.label.as_str(), e.chain, e.pinned)).collect();
        assert_eq!(effectors, vec![(back_ids[0], "Hand L", 3, true), (back_ids[1], "Foot R", 2, false)]);
    }

    #[test]
    fn a_model_with_no_corrections_writes_nothing_about_the_rig() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("\"rig\""), "{json}");
    }

    #[test]
    fn a_model_with_no_poses_writes_nothing_about_poses() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("poses"), "{json}");
        let (_, _, library, edits) =
            from_json_with(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(library.is_empty());
        assert!(edits.is_empty());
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
    fn a_part_claiming_an_assembly_the_file_never_declared_keeps_it() {
        // Put in the model itself, the part would vanish from the assembly
        // the next save — so the assembly is declared again instead, and the
        // part stays reachable from the panel that lists them.
        let json = to_json(&model(), "bad", |_| "3001".into())
            .replace("\"step\": 0", "\"step\": 0,\n      \"submodel\": 77");
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        let back = &loaded.model;
        let assembly = back.submodel(SubmodelId(77)).expect("declared again");
        assert_eq!(assembly.name, "Assembly 77");
        assert_eq!(assembly.parent, Some(SubmodelId::ROOT));
        assert!(back.iter().all(|i| i.submodel == SubmodelId(77)));
        assert_eq!(
            loaded.notes,
            vec![
                Note::UndeclaredAssembly { part: 0, assembly: 77 },
                Note::UndeclaredAssembly { part: 1, assembly: 77 }
            ]
        );
        // And the next save says so in the file, so the one after is clean.
        let again = to_json(back, "bad", |_| "3001".into());
        let reloaded = from_json_full(&again, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(reloaded.notes.is_empty(), "{:?}", reloaded.notes);
        assert!(reloaded.model.iter().all(|i| i.submodel == SubmodelId(77)));
    }

    #[test]
    fn a_part_in_a_step_the_file_does_not_have_goes_to_the_first_and_says_so() {
        let json = to_json(&model(), "bad", |_| "3001".into()).replacen("\"step\": 0", "\"step\": 42", 1);
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(loaded.model.len(), 2);
        assert!(loaded.model.iter().all(|i| i.step == loaded.model.first_step()));
        assert_eq!(loaded.notes, vec![Note::UnknownStep { part: 0, step: 42 }]);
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
    fn ids_survive_a_round_trip() {
        let mut m = model();
        // Delete a part, so the ids are no longer 0..n and the file has to
        // say so rather than letting the reader count.
        let second = m.iter().nth(1).expect("two parts").id;
        m.remove(second);
        let next = m.next_instance_id();
        let json = to_json(&m, "gap", |_| "3001".into());
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        let before: Vec<u64> = {
            let mut v: Vec<u64> = m.iter().map(|i| i.id.0).collect();
            v.sort_unstable();
            v
        };
        let after: Vec<u64> = {
            let mut v: Vec<u64> = back.iter().map(|i| i.id.0).collect();
            v.sort_unstable();
            v
        };
        assert_eq!(before, after, "the ids came back as they went in");
        assert_eq!(back.next_instance_id(), next, "and so did the allocator");
    }

    /// Ids at the top of the range: past 2^53, where a JSON number read as
    /// a double stops being exact, and at `u64::MAX` itself.
    const HIGH_IDS: [u64; 5] = [(1 << 53) + 1, (1 << 63) + 7, u64::MAX - 2, u64::MAX - 1, u64::MAX];

    #[test]
    fn ids_near_the_top_of_the_range_survive_a_round_trip() {
        let mut m = Model::new();
        for (x, id) in HIGH_IDS.into_iter().enumerate() {
            m.insert(PartInstance::on_grid(
                litor_model::PartInstanceId(id),
                PartId(0),
                4,
                Pos::from_cells(x as i32 * 4, 0, 0),
                Orientation::IDENTITY,
                litor_model::StepId::FIRST,
            ));
        }
        let json = to_json(&m, "high", |_| "3001".into());
        // Written as integers, digit for digit — not `1.8446744073709552e19`.
        for id in HIGH_IDS {
            assert!(json.contains(&format!("\"id\": {id}")), "{id} as written:\n{json}");
        }
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        let mut back: Vec<u64> = loaded.model.iter().map(|i| i.id.0).collect();
        back.sort_unstable();
        assert_eq!(back, HIGH_IDS, "every id came back exact");
        assert!(loaded.notes.is_empty(), "{:?}", loaded.notes);
        // A second save writes the same file again.
        let mut model = loaded.model;
        assert_eq!(to_json(&model, "high", |_| "3001".into()), json);
        // And a part added after it still gets an id of its own.
        for _ in 0..3 {
            let fresh = model.allocate_id();
            assert!(model.get(fresh).is_none(), "{fresh:?} is already a part");
            model.insert(PartInstance::on_grid(
                fresh,
                PartId(0),
                4,
                Pos::from_cells(0, 3, 0),
                Orientation::IDENTITY,
                litor_model::StepId::FIRST,
            ));
        }
        assert_eq!(model.len(), HIGH_IDS.len() + 3);
    }

    #[test]
    fn a_deleted_id_is_not_reissued_after_a_reload() {
        // The reason `next_part_id` is in the file at all: the counter only
        // stays ahead of parts that are *present*.
        let mut m = model();
        let last = m.iter().map(|i| i.id.0).max().expect("parts");
        let doomed = m.iter().last().expect("parts").id;
        m.remove(doomed);
        let json = to_json(&m, "gap", |_| "3001".into());
        let (mut back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(back.allocate_id().0 > last, "a fresh id, not a recycled one");
    }

    #[test]
    fn a_file_with_duplicate_ids_falls_back_to_positions() {
        let m = model();
        let json = to_json(&m, "twins", |_| "3001".into()).replace("\"id\": 1", "\"id\": 0");
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads anyway");
        assert_eq!(back.len(), m.len(), "no part was collapsed into another");
    }

    #[test]
    fn visibility_survives_a_round_trip() {
        let mut m = model();
        let first = m.iter().next().expect("parts").id;
        m.get_mut(first).expect("there").hidden = true;
        let json = to_json(&m, "hidden", |_| "3001".into());
        let (back, _) = from_json(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert!(back.get(first).expect("still there").hidden);
        assert_eq!(back.iter().filter(|i| i.hidden).count(), 1);
    }

    #[test]
    fn a_model_with_nothing_hidden_writes_nothing_about_visibility() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("hidden"), "{json}");
    }

    #[test]
    fn saving_twice_after_an_undo_produces_the_same_bytes() {
        // The model's own order is insertion order, which remove-then-insert
        // shuffles — so this used to give two different files for one model.
        let mut m = model();
        let first = m.iter().next().expect("parts").id;
        let taken = m.get(first).expect("there").clone();
        let before = to_json(&m, "stable", |_| "3001".into());
        m.remove(first);
        m.insert(taken);
        let after = to_json(&m, "stable", |_| "3001".into());
        assert_eq!(before, after, "the same model writes the same file");
    }

    #[test]
    fn a_scene_and_its_shots_survive_a_round_trip() {
        // The scene was not saved at all before version 8: reopening a
        // project put the camera and the lights back to the defaults.
        let scene = serde_json::json!({ "exposure_ev": 1.5 });
        let shots = vec![serde_json::json!({ "name": "hero" })];
        let json = to_json_full(
            &model(),
            "shot",
            |_| "3001".into(),
            &crate::rig::PoseLibrary::default(),
            &crate::rig::RigEdits::default(),
            Some(scene.clone()),
            &shots,
        );
        let loaded =
            from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(loaded.scene, Some(scene));
        assert_eq!(loaded.shots, shots);
    }

    #[test]
    fn instruction_documents_survive_a_round_trip() {
        use crate::instructions::{Template, create_from_steps};
        let mut m = model();
        let second = m.add_step("Roof");
        let id = m.iter().nth(1).unwrap().id;
        m.set_part_step(id, second);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        doc.title = "Full build".into();
        doc.source.revision = 16;
        let json = to_json_document(
            &m,
            "manual",
            |_| "3001".into(),
            &crate::rig::PoseLibrary::default(),
            &crate::rig::RigEdits::default(),
            None,
            &[],
            std::slice::from_ref(&doc),
        );
        assert!(json.contains("\"schema_version\": 17"), "{json}");
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(loaded.instructions, vec![doc.clone()]);
        // The steps it points at are the model's, by id, after the load too.
        let page = loaded.instructions[0].page_of_step(second).expect("the step has a page");
        assert!(loaded.model.step(second).is_some());
        assert!(page >= 2, "after the cover and the parts list");
        assert!(loaded.instructions[0].is_current(&loaded.model), "nothing changed in the round trip");
    }

    #[test]
    fn lifted_new_parts_and_the_words_on_them_are_saved_with_no_new_number() {
        use crate::instructions::{BlockKind, PartLift, Template, create_from_steps};
        let mut m = model();
        let second = m.add_step("Roof");
        let id = m.iter().nth(1).unwrap().id;
        m.set_part_step(id, second);
        let mut doc = create_from_steps(&m, Template::OnePerPage);
        doc.styles.lift_new = true;
        let block = doc.pages.iter_mut().flat_map(|p| &mut p.blocks).find(|b| b.kind == BlockKind::Step { step: second }).unwrap();
        block.style.lift = Some(false);
        doc.set_part_lift(PartLift { flip: true, distance: Some(48.0), stay: false, part: id });
        let save = |doc: &crate::instructions::InstructionDocument| {
            to_json_document(
                &m,
                "manual",
                |_| "3001".into(),
                &crate::rig::PoseLibrary::default(),
                &crate::rig::RigEdits::default(),
                None,
                &[],
                std::slice::from_ref(doc),
            )
        };
        // Optional fields, read by a build that knows them and passed over by
        // one that does not: no new number.
        let json = save(&doc);
        assert!(json.contains(&format!("\"schema_version\": {SCHEMA_VERSION}")) && json.contains("\"lift_new\": true"), "{json}");
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(loaded.instructions, vec![doc.clone()]);
        assert_eq!(loaded.instructions[0].part_lift(id).distance, Some(48.0));
        // A manual that lifts nothing writes what it wrote before lifting.
        let plain = create_from_steps(&m, Template::OnePerPage);
        assert!(!save(&plain).contains("lift"));
    }

    #[test]
    fn a_hand_arranged_page_and_other_paper_are_saved_with_no_new_number() {
        use crate::instructions::{
            CustomSheet, Margins, PageOrientation, PagePreset, PageSize, Piece, RectMm, SizeUnit, Template, create_from_steps,
        };
        let m = model();
        let save = |doc: &crate::instructions::InstructionDocument| {
            to_json_document(
                &m,
                "manual",
                |_| "3001".into(),
                &crate::rig::PoseLibrary::default(),
                &crate::rig::RigEdits::default(),
                None,
                &[],
                std::slice::from_ref(doc),
            )
        };
        // A manual on A4 and untouched writes none of the new keys.
        let plain = create_from_steps(&m, Template::OnePerPage);
        let json = save(&plain);
        for key in ["background", "snap_grid_mm", "pieces", "\"margins\"", "\"custom\""] {
            assert!(!json.contains(key), "{key}: {json}");
        }
        // Every new thing used: the colour, a moved piece, the grid, a custom
        // sheet in inches with a margin on each side.
        let mut doc = plain.clone();
        let page = doc.pages.iter().find(|p| p.layout.is_steps()).unwrap().id;
        let block = doc.page(page).unwrap().blocks[0].id;
        doc.set_page_background(page, Some([250, 244, 224]));
        doc.set_piece(block, Piece::Picture, Some(RectMm::new(30.0, 30.0, 80.0, 60.0)));
        doc.set_snap_grid(Some(10.0));
        let mut preset = PagePreset { size: PageSize::Custom, orientation: PageOrientation::Portrait, ..PagePreset::default() };
        preset.custom = CustomSheet { width_mm: 8.5 * 25.4, height_mm: 11.0 * 25.4, unit: SizeUnit::Inch };
        preset.set_margins(Margins { top: 6.0, right: 8.0, bottom: 10.0, left: 12.0 });
        doc.set_preset(&m, preset);
        let json = save(&doc);
        assert!(json.contains(&format!("\"schema_version\": {SCHEMA_VERSION}")), "{json}");
        for key in ["background", "snap_grid_mm", "pieces", "\"margins\"", "\"custom\""] {
            assert!(json.contains(key), "{key}: {json}");
        }
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(loaded.instructions, vec![doc.clone()]);
        assert_eq!(loaded.instructions[0].preset.dimensions_mm(), doc.preset.dimensions_mm());
        assert_eq!(loaded.instructions[0].preset.margins(), doc.preset.margins());
    }

    #[test]
    fn what_a_step_leaves_off_its_page_is_saved_with_no_new_number() {
        use crate::instructions::{BlockKind, Template, create_from_steps};
        let m = model();
        let save = |doc: &crate::instructions::InstructionDocument| {
            to_json_document(
                &m,
                "manual",
                |_| "3001".into(),
                &crate::rig::PoseLibrary::default(),
                &crate::rig::RigEdits::default(),
                None,
                &[],
                std::slice::from_ref(doc),
            )
        };
        // As every manual starts: none of the keys.
        let plain = create_from_steps(&m, Template::OnePerPage);
        let json = save(&plain);
        for key in ["hide_picture", "hidden_parts"] {
            assert!(!json.contains(key), "{key}: {json}");
        }
        // A picture and a part left off one step block.
        let mut doc = plain.clone();
        let (block, step) = doc
            .pages
            .iter()
            .flat_map(|p| &p.blocks)
            .find_map(|b| match b.kind {
                BlockKind::Step { step } => Some((b.id, step)),
                _ => None,
            })
            .unwrap();
        let line = doc.step_tiles(&m, step).lines[0];
        assert!(doc.set_picture_hidden(block, true));
        assert!(doc.set_tile_hidden(&m, block, line.part, line.color, true));
        let json = save(&doc);
        assert!(json.contains(&format!("\"schema_version\": {SCHEMA_VERSION}")), "{json}");
        for key in ["hide_picture", "hidden_parts"] {
            assert!(json.contains(key), "{key}: {json}");
        }
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(loaded.instructions, vec![doc]);
        // A file from before reads the same as ever.
        let old = from_json_full(&save(&plain), |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(old.instructions, vec![plain]);
    }

    #[test]
    fn part_lengths_off_and_a_ruler_are_saved_with_no_new_number() {
        use crate::instructions::{Template, create_from_steps};
        let m = model();
        let save = |doc: &crate::instructions::InstructionDocument| {
            to_json_document(
                &m,
                "manual",
                |_| "3001".into(),
                &crate::rig::PoseLibrary::default(),
                &crate::rig::RigEdits::default(),
                None,
                &[],
                std::slice::from_ref(doc),
            )
        };
        // Lengths shown and no ruler, as every manual starts: neither key.
        let plain = create_from_steps(&m, Template::OnePerPage);
        assert!(plain.styles.show_lengths);
        let json = save(&plain);
        assert!(!json.contains("show_lengths") && !json.contains("ruler"), "{json}");
        // Turned off, and a ruler put down: both kept, on records a 17 build
        // already reads, the ruler on a plain box.
        let mut doc = plain.clone();
        doc.styles.show_lengths = false;
        let page = doc.pages[2].id;
        let ruler = doc.add_ruler(page, [20.0, 150.0], 12).unwrap();
        let json = save(&doc);
        assert!(json.contains(&format!("\"schema_version\": {SCHEMA_VERSION}")), "{json}");
        assert!(json.contains("\"show_lengths\": false") && json.contains("\"ruler\": 12") && json.contains("\"kind\": \"shape\""), "{json}");
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(loaded.instructions, vec![doc.clone()]);
        assert!(!loaded.instructions[0].styles.show_lengths);
        let block = loaded.instructions[0].pages[2].block(ruler).unwrap();
        assert_eq!((block.label(), block.ruler_studs()), ("Ruler", Some(12)));
    }

    #[test]
    fn a_version_10_file_loads_with_no_instructions() {
        // What version 10 wrote: no `instructions` key at all.
        let json = to_json(&model(), "old", |_| "3001".into()).replace("\"schema_version\": 17", "\"schema_version\": 10");
        assert!(json.contains("\"schema_version\": 10") && !json.contains("instructions"));
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("version 10 loads");
        assert!(loaded.instructions.is_empty());
        assert_eq!(loaded.model.len(), 2);
    }

    #[test]
    fn part_weights_survive_a_round_trip_by_designation() {
        let mut m = model();
        // Two kinds of part, one weighed by hand.
        m.get_mut(litor_model::PartInstanceId(1)).unwrap().part = PartId(1);
        assert!(m.set_weight_override(PartId(1), Some(3.25)));
        let name = |p: PartId| if p.0 == 0 { "3001".to_owned() } else { "3003".to_owned() };
        let json = to_json(&m, "weighed", name);
        assert!(json.contains("\"schema_version\": 17"), "{json}");
        assert!(json.contains("\"weights\"") && json.contains("\"3003\": 3.25"), "by designation: {json}");

        // Loaded into a library that numbers its parts differently.
        let lookup = |d: &str| match d {
            "3001" => Some(PartId(7)),
            "3003" => Some(PartId(9)),
            _ => None,
        };
        let back = from_json_full(&json, lookup, extent_of).expect("loads").model;
        assert_eq!(back.weight_override(PartId(9)), Some(3.25));
        assert_eq!(back.weight_override(PartId(7)), None);
        assert_eq!(back.weight_overrides().len(), 1);
        // And it writes the same bytes again.
        let again = to_json(&back, "weighed", |p: PartId| if p.0 == 7 { "3001".into() } else { "3003".into() });
        assert_eq!(again, json);
    }

    #[test]
    fn a_version_11_file_loads_with_every_part_at_its_catalog_weight() {
        // What version 11 wrote: no `weights` key at all.
        let json = to_json(&model(), "old", |_| "3001".into()).replace("\"schema_version\": 17", "\"schema_version\": 11");
        assert!(json.contains("\"schema_version\": 11") && !json.contains("weights"));
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("version 11 loads");
        assert!(loaded.model.weight_overrides().is_empty());
        assert_eq!(loaded.model.len(), 2);
    }

    fn linked(m: &Model, link: Option<&LefaLink>) -> String {
        to_json_linked(
            m,
            "linked",
            |_| "3001".into(),
            &PoseLibrary::default(),
            &RigEdits::default(),
            None,
            &[],
            &[],
            link,
        )
    }

    #[test]
    fn an_unlinked_project_writes_what_version_12_wrote() {
        let m = model();
        let json = linked(&m, None);
        assert!(!json.contains("lefa"), "{json}");
        assert_eq!(json, to_json(&m, "linked", |_| "3001".into()));
        // Byte for byte what 12 wrote, but for the number.
        let v12 = json.replace("\"schema_version\": 17", "\"schema_version\": 12");
        let back = from_json_full(&v12, |_| Some(PartId(0)), extent_of).expect("version 12 loads");
        assert_eq!(back.lefa, None, "an older file is not linked");
        assert_eq!(back.model.len(), 2);
    }

    #[test]
    fn a_link_survives_a_round_trip() {
        let link = LefaLink {
            base_revision: Some(3),
            published_revision: Some(2),
            last_synced_at: Some(1_790_000_000),
            last_synced_hash: Some("fnv1a64:00000000000000ff".into()),
            sync_policy: SyncPolicy::AfterSave,
            ..LefaLink::new("http://localhost:3000", "8a3c7d2e-0000-4000-8000-000000000001")
        };
        let json = linked(&model(), Some(&link));
        assert!(json.contains("\"schema_version\": 17"), "{json}");
        assert!(json.contains("\"lefa\": {"), "{json}");
        let back = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.lefa, Some(link.clone()));
        // And it writes the same bytes again.
        assert_eq!(linked(&back.model, back.lefa.as_ref()), json);
    }

    #[test]
    fn a_link_records_its_account_and_one_from_before_loads_without() {
        // Version 13 as first written: a link with no account in it.
        let old = LefaLink { base_revision: Some(3), ..LefaLink::new("http://localhost:3000", "p") };
        let json = linked(&model(), Some(&old));
        assert!(!json.contains("user_id"), "{json}");
        let back = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.lefa.as_ref().and_then(|l| l.user_id.clone()), None);
        // Linked now: the account goes with it, in the same version — an
        // older Litor reading it ignores the two fields, and loses nothing
        // it knew how to use.
        let now = old.owned_by("u-17", "mira");
        let json = linked(&model(), Some(&now));
        assert!(json.contains("\"schema_version\": 17") && json.contains("\"user_id\": \"u-17\""), "{json}");
        let back = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads");
        assert_eq!(back.lefa, Some(now));
    }

    #[test]
    fn the_content_hash_ignores_the_link_and_the_layout() {
        let m = model();
        let plain = linked(&m, None);
        let mut link = LefaLink::new("http://localhost:3000", "p");
        let with = linked(&m, Some(&link));
        let hash = content_hash(&plain).expect("a project is JSON");
        assert!(hash.starts_with("fnv1a64:") && hash.len() == 8 + 16, "{hash}");
        assert_eq!(content_hash(&with), Some(hash.clone()), "the link is not content");
        // Recording the hash in the link does not change the hash.
        link.last_synced_hash = Some(hash.clone());
        link.base_revision = Some(9);
        assert_eq!(content_hash(&linked(&m, Some(&link))), Some(hash.clone()));
        // Nor does indentation.
        let compact = serde_json::to_string(&serde_json::from_str::<serde_json::Value>(&plain).unwrap()).unwrap();
        assert_eq!(content_hash(&compact), Some(hash.clone()));
        // A change to the model does.
        let mut moved = m.clone();
        let id = moved.iter().next().unwrap().id;
        moved.remove(id);
        assert_ne!(content_hash(&linked(&moved, Some(&link))), Some(hash));
        assert_eq!(content_hash("not json"), None);
    }

    #[test]
    fn a_model_without_set_weights_writes_nothing_about_them() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("weights"), "{json}");
    }

    #[test]
    fn a_saved_weight_that_is_not_a_weight_is_dropped_and_one_for_no_part_is_kept() {
        let json = to_json(&model(), "hand-edited", |_| "3001".into()).replacen(
            "\"parts\": [",
            "\"weights\": {\"3001\": -4.0, \"3003\": 2.0, \"nonesuch\": 1.0},\n  \"parts\": [",
            1,
        );
        let lookup = |d: &str| match d {
            "3001" => Some(PartId(0)),
            "3003" => Some(PartId(1)),
            _ => None,
        };
        let loaded = from_json_full(&json, lookup, extent_of).expect("still loads");
        let back = &loaded.model;
        assert_eq!(back.weight_override(PartId(0)), None, "a negative weight is not one");
        assert_eq!(back.weight_override(PartId(1)), Some(2.0));
        assert_eq!(back.weight_overrides().len(), 1);
        // A library that has the part later finds its weight still there.
        assert_eq!(loaded.carried.weights.get("nonesuch"), Some(&1.0));
        assert_eq!(loaded.notes, vec![Note::UnknownWeight { designation: "nonesuch".into() }]);
    }

    #[test]
    fn a_project_without_instructions_writes_nothing_about_them() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("instructions"), "{json}");
    }

    #[test]
    fn a_project_with_no_shots_writes_nothing_about_them() {
        let json = to_json(&model(), "plain", |_| "3001".into());
        assert!(!json.contains("shots"), "{json}");
        assert!(!json.contains("scene"), "{json}");
    }

    #[test]
    fn locks_survive_a_round_trip_and_a_file_without_them_opens_unlocked() {
        let mut m = model();
        let first = m.iter().map(|i| i.id).min().expect("a part");
        let arm = m.add_submodel("arm", None);
        let mut locks = litor_model::Locks::default();
        locks.parts.insert(first);
        locks.submodels.insert(arm);
        // Not there any more: a part deleted while locked, kept for its undo.
        locks.parts.insert(litor_model::PartInstanceId(999));
        m.set_locks(locks);

        let json = to_json(&m, "locked", |_| "3001".into());
        assert!(json.contains("\"locks\""), "{json}");
        assert!(!json.contains("999"), "only what is still there is written: {json}");
        let back = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("loads").model;
        assert!(back.locks().parts.contains(&first));
        assert!(back.locks().submodels.contains(&arm));
        assert!(back.is_locked(first));

        // What every file written before locks looks like: no key at all,
        // and the same version number, which locks did not change.
        let plain = to_json(&model(), "old", |_| "3001".into());
        assert!(!plain.contains("locks"), "nothing locked writes nothing: {plain}");
        let old = from_json_full(&plain, |_| Some(PartId(0)), extent_of).expect("an older file loads").model;
        assert!(old.locks().is_empty());
        assert!(old.iter().all(|i| !old.is_locked(i.id)));
    }

    #[test]
    fn a_submodel_inside_itself_opens_in_the_model_itself_and_says_so() {
        // Nothing here makes one; a hand-edited file can. A loop of two, and
        // a parent the file does not have.
        let json = r#"{"schema_version":13,"name":"loop",
            "submodels":[{"id":0,"name":"Model"},{"id":1,"name":"A","parent":2},{"id":2,"name":"B","parent":1},
                         {"id":3,"name":"C","parent":9}],
            "parts":[{"id":0,"part":"3001","color":4,"x":0,"y":0,"z":0,"orient":0,"submodel":2}]}"#;
        let loaded = from_json_full(json, |_| Some(PartId(0)), extent_of).expect("still opens");
        let m = &loaded.model;
        assert!(
            m.submodels().iter().all(|s| m.submodel_contains(SubmodelId::ROOT, s.id)),
            "every submodel reachable from the model"
        );
        assert_eq!(m.get(litor_model::PartInstanceId(0)).map(|i| i.submodel), Some(SubmodelId(2)), "the part stays in B");
        assert_eq!(
            loaded.notes,
            vec![Note::AssemblyOutOfTree { assembly: 1 }, Note::AssemblyOutOfTree { assembly: 3 }]
        );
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
    fn the_schema_after_this_one_is_refused_by_both_readers() {
        // A version 14 file opens here; the next one, whatever it holds, is
        // refused by the reader the app opens with too, before it builds a
        // catalog out of part files it may mean something else by.
        let json = format!(
            r#"{{"schema_version":{},"name":"x","part_files":{{"parts/a.dat":"0 A"}},"parts":[{{"part":"a","color":4,"x":0,"y":0,"z":0}}]}}"#,
            SCHEMA_VERSION + 1
        );
        assert!(matches!(
            from_json(&json, |_| Some(PartId(0)), extent_of),
            Err(LoadError::UnsupportedVersion(v)) if v == SCHEMA_VERSION + 1
        ));
        let catalog = litor_parts::Catalog::new();
        assert!(matches!(from_json_in(&json, &catalog), Err(LoadError::UnsupportedVersion(_))));
        let current = json.replacen(&format!(":{}", SCHEMA_VERSION + 1), &format!(":{SCHEMA_VERSION}"), 1);
        assert!(from_json_in(&current, &catalog).is_ok());
    }

    #[test]
    fn carried_files_are_written_while_the_model_still_has_a_use_for_them() {
        let at = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0];
        let texture = |id: u64, image: &str| SavedTexture {
            next: true,
            map: format!("PLANAR 0 0 0 20 0 0 0 0 20 {image}"),
            lines: Vec::new(),
            parts: vec![TexturedPart { id, fallback: false, at }],
        };
        let carried = Carried {
            part_files: [
                ("parts/3001.dat".to_owned(), "1 16 0 0 0 1 0 0 0 1 0 0 0 1 s\\3001s01.dat".to_owned()),
                ("parts/s/3001s01.dat".to_owned(), "3 16 0 0 0 1 0 0 0 0 1".to_owned()),
                ("parts/gone.dat".to_owned(), "3 16 0 0 0 1 0 0 0 0 1".to_owned()),
            ]
            .into(),
            textures: vec![texture(0, "kept.png"), texture(77, "lost.png")],
            images: [("kept.png".to_owned(), b"k".to_vec()), ("lost.png".to_owned(), b"l".to_vec())].into(),
            ..Default::default()
        };
        let save = |carried: &Carried| {
            to_json_carrying(
                &model(),
                "m",
                |_| "3001".into(),
                &Default::default(),
                &Default::default(),
                None,
                &[],
                &[],
                None,
                carried,
            )
        };
        let file: ProjectFile = serde_json::from_str(&save(&carried)).unwrap();
        let files: Vec<&str> = file.part_files.keys().map(String::as_str).collect();
        assert_eq!(files, vec!["parts/3001.dat", "parts/s/3001s01.dat"], "not a part nothing uses");
        assert_eq!(file.textures, vec![texture(0, "kept.png")], "not one on a part that is not there");
        assert_eq!(file.images.keys().collect::<Vec<_>>(), vec!["kept.png"]);
        assert_eq!(file.images["kept.png"], "aw==");

        // Read back, they are what the next save writes.
        let loaded = from_json_full(&save(&carried), |_| Some(PartId(0)), extent_of).expect("opens");
        assert_eq!(loaded.carried.part_files.len(), 2);
        assert_eq!(loaded.carried.images.get("kept.png").map(Vec::as_slice), Some(&b"k"[..]));
        assert_eq!(save(&loaded.carried), save(&carried));
        // And a model that carries nothing writes nothing about it.
        let plain = save(&Carried::default());
        assert!(!plain.contains("part_files") && !plain.contains("textures") && !plain.contains("images"), "{plain}");
    }

    #[test]
    fn a_project_past_the_part_limit_is_refused_before_it_is_built() {
        let part = r#"{"part":"3001","color":4,"x":0,"y":0,"z":0}"#;
        let parts = vec![part; MAX_PARTS + 1].join(",");
        let json = format!(r#"{{"schema_version":2,"name":"x","parts":[{parts}]}}"#);
        let error = from_json(&json, |_| Some(PartId(0)), extent_of).expect_err("too many parts");
        assert!(matches!(error, LoadError::TooLarge { parts, .. } if parts == MAX_PARTS + 1), "{error:?}");
        // A few is a project.
        let parts = vec![part; 3].join(",");
        let json = format!(r#"{{"schema_version":2,"name":"x","parts":[{parts}]}}"#);
        assert!(from_json(&json, |_| Some(PartId(0)), extent_of).is_ok());
    }

    #[test]
    fn a_file_of_parts_the_catalog_does_not_have_still_opens() {
        // It used to refuse the whole file over one such part.
        let json = to_json(&model(), "demo", |_| "9999".into());
        let loaded = from_json_full(&json, |_| None, extent_of).expect("opens");
        assert!(loaded.model.is_empty());
        assert_eq!(loaded.carried.parts.len(), 2);
        assert_eq!(
            loaded.notes,
            vec![
                Note::UnknownPart { part: 0, designation: "9999".into() },
                Note::UnknownPart { part: 1, designation: "9999".into() }
            ]
        );
        // Drawn where they stand: the model's two bricks, at x 0 and 4 cells.
        let at: Vec<glam::Vec3> = loaded.carried.markers().iter().map(|m| m.at).collect();
        assert_eq!(at, vec![Pos::from_cells(0, 0, 0).to_vec3(), Pos::from_cells(4, 0, 0).to_vec3()]);
        assert!(loaded.carried.markers().iter().all(|m| m.designation == "9999"));
    }

    /// A model of four parts, two of them a part the library it is opened
    /// with will not have, and a correction, pose joint, decision and group
    /// of every kind that names one.
    fn with_a_part_the_library_lacks() -> String {
        let mut m = model();
        for x in [8, 12] {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(1), 1, Pos::from_cells(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        }
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        let (a, b, gone, ghost) = (ids[0], ids[1], ids[2], ids[3]);
        m.create_group("Wing", &[a, gone]).unwrap();
        m.create_group("Ghost", &[ghost]).unwrap();
        assert!(m.set_weight_override(PartId(1), Some(2.5)));

        let mut edits = RigEdits::default();
        edits.cut(a, gone, Port::Turntable);
        edits.welds.insert(crate::rig::pair(a, b));
        edits.bonds.push(crate::rig::pair(b, gone));
        edits.tune(a, gone).axis = Some(glam::Vec3::X);
        edits.root = Some(gone);
        edits.effectors = vec![
            crate::rig::Effector { part: a, label: "Hand L".into(), chain: 2, pinned: false },
            crate::rig::Effector { part: gone, label: "Hand R".into(), chain: 3, pinned: true },
        ];
        edits.connections.reject(gone, a, 1_795_000_000);
        edits.connections.set_locked(b, gone, true);
        let mut poses = PoseLibrary::default();
        poses.poses.push(crate::rig::NamedPose {
            name: "Wave".into(),
            angles: vec![((a, b), [0.25, 0.0, 0.0]), ((b, gone), [0.0, 0.5, 0.0])],
            note: String::new(),
            created: 1_790_000_000,
        });
        to_json_with(&m, "lacking", |p| if p.0 == 1 { "9999".into() } else { "3001".into() }, &poses, &edits)
    }

    fn without_9999(d: &str) -> Option<PartId> {
        (d == "3001").then_some(PartId(0))
    }

    fn save(loaded: &Loaded) -> String {
        to_json_carrying(
            &loaded.model,
            &loaded.name,
            |_| "3001".into(),
            &loaded.poses,
            &loaded.edits,
            loaded.scene.clone(),
            &loaded.shots,
            &loaded.instructions,
            loaded.lefa.as_ref(),
            &loaded.carried,
        )
    }

    #[test]
    fn what_names_a_part_the_library_lacks_survives_a_round_trip_byte_for_byte() {
        let json = with_a_part_the_library_lacks();
        let loaded = from_json_full(&json, without_9999, extent_of).expect("opens");
        assert_eq!(loaded.model.len(), 2, "the two parts the library has");
        assert_eq!(loaded.carried.parts.len(), 2);
        // What the model holds is only what it can use…
        assert_eq!(loaded.edits.cuts, vec![]);
        assert_eq!(loaded.edits.welds.len(), 1);
        assert_eq!(loaded.edits.root, None);
        assert_eq!(loaded.edits.effectors.len(), 1);
        assert_eq!(loaded.poses.poses[0].angles.len(), 1);
        assert_eq!(loaded.model.groups().len(), 1, "Ghost has nothing the model has");
        assert_eq!(loaded.model.weight_overrides().len(), 0);
        // …and the next save writes the rest back exactly where it was.
        assert_eq!(save(&loaded), json);
        // As often as it likes.
        let again = from_json_full(&save(&loaded), without_9999, extent_of).expect("opens");
        assert_eq!(save(&again), json);
        assert_eq!(again.notes, loaded.notes);
    }

    #[test]
    fn opening_lists_what_was_off_by_kind_and_by_part() {
        let loaded = from_json_full(&with_a_part_the_library_lacks(), without_9999, extent_of).expect("opens");
        let dangling = |what: Reference, parts: Vec<u64>| Note::Dangling { missing: vec![2], what, parts };
        let expected = vec![
            Note::UnknownPart { part: 2, designation: "9999".into() },
            Note::UnknownPart { part: 3, designation: "9999".into() },
            Note::UnknownWeight { designation: "9999".into() },
            Note::Dangling { what: Reference::GroupMember { group: "Wing".into() }, parts: vec![2], missing: vec![2] },
            Note::Dangling { what: Reference::GroupMember { group: "Ghost".into() }, parts: vec![3], missing: vec![3] },
            dangling(Reference::PoseJoint { pose: "Wave".into() }, vec![1, 2]),
            dangling(Reference::Cut, vec![0, 2]),
            dangling(Reference::Bond, vec![1, 2]),
            dangling(Reference::Tuning, vec![0, 2]),
            dangling(Reference::Root, vec![2]),
            dangling(Reference::Effector { label: "Hand R".into() }, vec![2]),
            dangling(Reference::Rejected, vec![0, 2]),
            dangling(Reference::Locked, vec![1, 2]),
        ];
        assert_eq!(loaded.notes, expected);
    }

    #[test]
    fn a_reference_to_a_part_the_file_does_not_have_is_kept_too() {
        // Hand-edited: a weld and a pose joint naming part 77, which no entry
        // in `parts` is.
        let json = to_json(&model(), "edited", |_| "3001".into()).replacen(
            "\"parts\": [",
            "\"poses\": [{\"name\": \"Odd\", \"joints\": [[0, 77, 0.5, 0.0, 0.0]]}],\n  \
             \"rig\": {\"welds\": [[0, 77]]},\n  \"parts\": [",
            1,
        );
        let mut loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("opens");
        assert!(loaded.edits.welds.is_empty());
        assert_eq!(loaded.notes.len(), 2, "{:?}", loaded.notes);
        assert!(loaded.notes.iter().all(|n| matches!(n, Note::Dangling { missing, .. } if *missing == vec![77])));
        // Nothing made after the load takes the id the weld still names.
        assert!(loaded.model.allocate_id().0 > 77);
        let saved: ProjectFile = serde_json::from_str(&save(&loaded)).unwrap();
        assert_eq!(saved.rig.welds, vec![(0, 77)]);
        assert_eq!(saved.poses[0].joints, vec![(0, 77, 0.5, 0.0, 0.0)]);
    }

    #[test]
    fn a_correction_for_a_deleted_part_is_not_written() {
        // Otherwise the next open would carry and report it, when it is only
        // a part somebody deleted.
        let mut m = model();
        let ids: Vec<_> = m.iter().map(|i| i.id).collect();
        let mut edits = RigEdits::default();
        edits.cut(ids[0], ids[1], Port::Turntable);
        edits.connections.set_locked(ids[0], ids[1], true);
        m.remove(ids[1]);
        let json = to_json_with(&m, "deleted", |_| "3001".into(), &PoseLibrary::default(), &edits);
        assert!(!json.contains("\"rig\"") && !json.contains("connections"), "{json}");
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("opens");
        assert!(loaded.notes.is_empty());
    }

    #[test]
    fn a_cut_of_a_joint_this_build_does_not_know_is_kept() {
        let json = to_json(&model(), "future", |_| "3001".into())
            .replacen("\"parts\": [", "\"rig\": {\"cuts\": [[0, 1, \"warp_drive\"]]},\n  \"parts\": [", 1);
        let loaded = from_json_full(&json, |_| Some(PartId(0)), extent_of).expect("opens");
        assert!(loaded.edits.cuts.is_empty());
        assert_eq!(loaded.notes, vec![Note::UnknownJointKind { parts: [0, 1], kind: "warp_drive".into() }]);
        let saved: ProjectFile = serde_json::from_str(&save(&loaded)).unwrap();
        assert_eq!(saved.rig.cuts, vec![(0, 1, "warp_drive".to_owned())]);
    }

    #[test]
    fn a_carried_part_whose_step_was_deleted_is_written_into_the_first() {
        let mut m = model();
        let roof = m.add_step("Roof");
        let id = m.iter().nth(1).unwrap().id;
        m.set_part_step(id, roof);
        // The part in the roof is one the library will not have.
        let json = {
            let mut file: ProjectFile = serde_json::from_str(&to_json(&m, "steps", |_| "3001".into())).unwrap();
            file.parts[1].part = "9999".into();
            serde_json::to_string_pretty(&file).unwrap()
        };
        let mut loaded = from_json_full(&json, without_9999, extent_of).expect("opens");
        assert!(loaded.model.remove_step(roof));
        let saved: ProjectFile = serde_json::from_str(&save(&loaded)).unwrap();
        let carried = saved.parts.iter().find(|p| p.part == "9999").expect("written back");
        assert_eq!(carried.step, Some(loaded.model.first_step().0));
    }

    #[test]
    fn loaded_ids_stay_unique() {
        let json = to_json(&model(), "demo", |_| "3001".into());
        let (loaded, _) = from_json(&json, |_| Some(PartId(0)), extent_of).unwrap();
        let ids: std::collections::HashSet<_> = loaded.iter().map(|i| i.id).collect();
        assert_eq!(ids.len(), loaded.len());
    }
}
