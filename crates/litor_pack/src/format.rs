//! The package files, version 1.0.

use std::collections::BTreeMap;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// The version every file in this module describes. A reader accepts the same
/// major version and ignores fields it does not know.
pub const SCHEMA_VERSION: &str = "1.0";

/// A stable instance id: Litor's `PartInstanceId`, as a decimal string.
#[derive(
    Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, JsonSchema,
)]
pub struct StableId(#[schemars(pattern(r"^[0-9]{1,20}$"))] pub String);

impl From<u64> for StableId {
    fn from(id: u64) -> Self {
        Self(id.to_string())
    }
}

/// A joint key: the two instances the joint turns between, smaller id first.
pub fn joint_key(a: u64, b: u64) -> String {
    let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
    format!("{lo}:{hi}")
}

pub type Vec3 = [f32; 3];

// ---------------------------------------------------------------------------
// manifest.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Manifest {
    /// Always [`SCHEMA_VERSION`] for packages this crate writes.
    pub schema_version: String,
    pub generator: Generator,
    pub model: ModelInfo,
    /// Where the instance ids came from. `file_order` means the source had no
    /// stable ids (a plain LDraw file) and ids were handed out in file order,
    /// so a re-upload of an edited file cannot be matched id for id.
    pub id_source: IdSource,
    pub counts: Counts,
    /// What the conversion made possible. LEFA shows or hides features by
    /// these, not by guessing from which files are present.
    pub capabilities: Capabilities,
    /// Every other file in the package with its hash.
    pub files: Vec<FileEntry>,
    /// The bricks the conversion could not match, by id and by part. Written
    /// by every package from this version on; a package without it is from
    /// before, and a reader must say the count is not known rather than
    /// assume there were none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unmatched: Option<Unmatched>,
}

/// What the conversion could not match.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct Unmatched {
    /// Instances in `parts.json` whose part has no geometry in the library:
    /// listed, counted and in the steps, but not drawn in `model.glb`, so
    /// they cannot be clicked or pinned. Empty exactly when
    /// [`Capabilities::part_selection`] is true.
    pub undrawn: Vec<StableId>,
    /// Parts in the source file that neither the library nor the file itself
    /// knows, left out of the model altogether, by designation as written.
    pub skipped: Vec<SkippedPart>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct SkippedPart {
    /// The part as the source file names it, e.g. `"3001"` or `"x1234.dat"`.
    pub designation: String,
    /// How many copies of it the file placed.
    pub count: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Generator {
    pub name: String,
    pub version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ModelInfo {
    pub name: String,
    /// sha256 of the source file, lowercase hex.
    pub source_hash: String,
    /// The file name the model was built from, e.g. `elephant_v3.io`.
    pub source_name: String,
    pub units: Units,
    pub up: Up,
    /// Axis-aligned bounds of the whole model in its rest pose.
    pub bounds: Bounds,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum Units {
    Mm,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub enum Up {
    #[serde(rename = "+y")]
    PosY,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Bounds {
    pub min: Vec3,
    pub max: Vec3,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum IdSource {
    Litor,
    FileOrder,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
pub struct Counts {
    pub instances: u32,
    pub unique_parts: u32,
    pub triangles: u64,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, JsonSchema)]
pub struct Capabilities {
    pub view_3d: bool,
    /// Every instance in `parts.json` matches one instance in `model.glb`.
    pub part_selection: bool,
    pub connections: bool,
    pub poses: bool,
    pub shots: bool,
    pub analysis: bool,
    pub steps: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct FileEntry {
    pub path: String,
    pub sha256: String,
    pub bytes: u64,
}

// ---------------------------------------------------------------------------
// model.glb
// ---------------------------------------------------------------------------

/// The conventions `model.glb` follows. Not a file of its own — the glTF
/// binary is standard — but the names a reader relies on live here.
///
/// Geometry is in millimetres like everything else. Each node carries
/// `extras.part` (index into [`PartsFile::parts`]) and `extras.instances`
/// (indices into [`PartsFile::instances`], one per copy the node draws), which
/// a loader that keeps glTF extras (three.js puts them on `userData`) can read
/// directly. A loader that drops them can still match instances, because of
/// [`Glb::ORDERING`].
pub struct Glb;

impl Glb {
    /// One mesh per entry of [`PartsFile::parts`], named by the part's
    /// designation and carrying `extras.part = <index into parts>`.
    pub const MESH_PER_PART: &'static str = "mesh per part, extras.part";
    /// Instanced nodes use `EXT_mesh_gpu_instancing` with `TRANSLATION`,
    /// `ROTATION` and `SCALE`. Listed in `extensionsUsed`.
    pub const INSTANCING: &'static str = "EXT_mesh_gpu_instancing";
    /// The per-instance attribute holding the instance's index into
    /// [`PartsFile::instances`] as a float (exact up to 2^24 instances).
    /// Picking reads this, then looks the stable id up in `parts.json`.
    pub const INSTANCE_INDEX_ATTRIBUTE: &'static str = "_INDEX";
    /// Colour is per instance too: `VEC4` float, **linear** RGBA — not sRGB,
    /// so a viewer must not convert it again. three.js maps it onto
    /// `InstancedMesh.instanceColor`, whose shader reads only RGB; alpha is
    /// repeated on the node's material so it is honoured — see
    /// [`Glb::TRANSPARENT`].
    pub const INSTANCE_COLOR_ATTRIBUTE: &'static str = "_COLOR_0";
    /// **Within a node, instances appear in ascending
    /// [`PartsFile::instances`] index order.** A reader that loses `_INDEX`
    /// and `extras.instances` can still recover which copy is which: the k-th
    /// copy a node draws is the k-th smallest index in that node.
    pub const ORDERING: &'static str = "instances ascend by parts.json index within a node";
    /// Transparent colours are split off. A part has at most one opaque
    /// instanced node and one instanced node per distinct alpha, whose
    /// material is `alphaMode: BLEND` with that alpha as `baseColorFactor[3]`;
    /// so opaque and transparent copies can be drawn in their own passes.
    pub const TRANSPARENT: &'static str = "one node per part and alpha, alphaMode BLEND";
    /// A placement that is not translation · rotation · scale — a mirror or a
    /// shear — cannot go through `EXT_mesh_gpu_instancing`. It gets a node of
    /// its own with a plain `matrix`, `extras.instances = [index]`, and a
    /// material carrying its colour (double-sided when mirrored, since a
    /// mirror turns the winding inside out).
    pub const MATRIX_NODES: &'static str = "one plain matrix node per non-TRS placement";
}

// ---------------------------------------------------------------------------
// parts.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PartsFile {
    /// Part kinds used by the model, in mesh order.
    pub parts: Vec<PartDef>,
    pub colors: Vec<ColorDef>,
    /// Every placed part. The index in this list is the `_INDEX` attribute.
    pub instances: Vec<Instance>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub submodels: Vec<Submodel>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct PartDef {
    /// Catalog designation, e.g. `"3001"` — what a BOM and a shop know.
    pub designation: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub category: String,
    /// Grams, when the catalog knows it or the builder set it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub weight_g: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct ColorDef {
    /// LDraw colour code.
    pub code: u16,
    pub name: String,
    /// sRGB, `#rrggbb`.
    pub rgb: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alpha: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Instance {
    pub id: StableId,
    /// Index into [`PartsFile::parts`].
    pub part: u32,
    /// LDraw colour code; see [`PartsFile::colors`].
    pub color: u16,
    /// Column-major 4x4, model space, millimetres. Rest pose. The same
    /// matrix the glb instance carries, here so a server can place a pin
    /// without parsing geometry.
    pub transform: [f32; 16],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submodel: Option<u32>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Submodel {
    pub id: u32,
    pub name: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Step {
    pub id: u32,
    /// Position in build order, from 1.
    pub index: u32,
}

// ---------------------------------------------------------------------------
// connections.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ConnectionsFile {
    pub edges: Vec<Edge>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Edge {
    pub a: StableId,
    pub b: StableId,
    pub kind: ConnectionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum ConnectionKind {
    Stud,
    Pin,
    Axle,
    Hinge,
    Ball,
    Clip,
    Other,
}

// ---------------------------------------------------------------------------
// rig.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RigFile {
    /// Groups of instances that move as one. Every instance is in exactly
    /// one segment; the root segment does not move.
    pub segments: Vec<Segment>,
    pub joints: Vec<Joint>,
    /// The segment a builder named as the one that holds still, or the first
    /// root. A model is a forest until every part is joined to every other:
    /// any segment that is no joint's `child` is a root too and stays put.
    pub root: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Segment {
    pub id: u32,
    pub instances: Vec<StableId>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Joint {
    /// [`joint_key`] of `a` and `b`.
    pub key: String,
    pub a: StableId,
    pub b: StableId,
    pub kind: JointKind,
    /// The segment nearer the root, and the one the joint turns.
    pub parent: u32,
    pub child: u32,
    /// Rest-pose pivot, model space, millimetres.
    pub pivot: Vec3,
    /// The three rotation axes of `[turn, lift, roll]`, unit vectors in model
    /// space. A hinge uses only the first; a ball uses all three.
    ///
    /// Posing walks the segments parent before child. A joint's pivot and
    /// axes are first carried by its parent's accumulated transform `P`, then
    /// the child segment turns about that pivot by
    /// `R(axes[0], a[0]) · R(axes[1], a[1]) · R(axes[2], a[2])` — the
    /// rotations applied right to left, so roll about the stalk first. The
    /// child's transform is `T(pivot) · R · T(-pivot) · P`, and every instance
    /// in it is drawn at that transform times its rest matrix.
    pub axes: [Vec3; 3],
    /// Radians, `[min, max]` for each of turn, lift, roll. Outside these the
    /// joint does not go — LEFA clamps, it does not warn.
    pub limits: [[f32; 2]; 3],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum JointKind {
    Hinge,
    ClickHinge,
    Ball,
    Axle,
    Turntable,
    Clip,
}

// ---------------------------------------------------------------------------
// poses.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct PosesFile {
    pub poses: Vec<Pose>,
    /// The pose a viewer opens in, when not the rest pose.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Pose {
    /// Stable within the project: a slug of the name at first save.
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Joint key → `[turn, lift, roll]` in radians. Joints not listed are at
    /// rest.
    pub joints: BTreeMap<String, Vec3>,
    /// The balance of the model in this pose, when Litor analysed it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub analysis: Option<Balance>,
}

// ---------------------------------------------------------------------------
// shots.json
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct ShotsFile {
    pub shots: Vec<Shot>,
    /// Shot ids in the order of the guided tour. Empty: no tour.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tour: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct Shot {
    pub id: String,
    pub name: String,
    pub camera: Camera,
    /// The pose the shot was framed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<String>,
    /// What the creator says at this stop of the tour.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
    /// Instances the shot is about; the viewer may highlight them.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub focus: Vec<StableId>,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Camera {
    pub position: Vec3,
    pub target: Vec3,
    /// Vertical field of view, degrees.
    pub fov: f32,
}

// ---------------------------------------------------------------------------
// revision.json
// ---------------------------------------------------------------------------

/// What changed since the previous version of the same project. LEFA uses
/// the id lists to draw a 3D diff and to move pinned comments forward: a pin
/// on a removed instance needs review, a pin on a moved one follows it.
#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
pub struct RevisionFile {
    /// `source_hash` of the version this one replaces. `None` for the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent_hash: Option<String>,
    pub added: Vec<StableId>,
    pub removed: Vec<StableId>,
    pub moved: Vec<StableId>,
    pub recolored: Vec<StableId>,
    /// Same id, different part: a pin there needs review too.
    pub replaced: Vec<StableId>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

// ---------------------------------------------------------------------------
// analysis.json
// ---------------------------------------------------------------------------

/// ANALYZE of the rest pose. Every number is a simulation estimate (v0.2
/// §21.3) and LEFA says so wherever it shows one.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct AnalysisFile {
    /// Always true. In the file so that no reader can miss it.
    pub estimate: bool,
    pub weight_g: f32,
    pub center_of_mass: Vec3,
    /// Absent when there is no honest verdict: nothing touches the ground,
    /// or the model is mostly imported free placements whose support cannot
    /// be worked out yet. Weight and centre of mass still hold then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub balance: Option<Balance>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub joint_loads: Vec<JointLoad>,
    /// Parts the catalog had no weight for; the totals leave them out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unweighed: Vec<String>,
    /// How much of each instance can be seen from outside the model, in the
    /// rest pose. Absent in packages written before it was measured, and
    /// when no instance has geometry to measure.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visibility: Option<Visibility>,
}

/// Which parts can be seen from outside the finished model — so a part
/// nobody can see may be bought in any colour.
///
/// A **sampling estimate**, like the rest of this file. Rays are cast at the
/// model's actual triangles (the geometry `model.glb` draws, as placed) from
/// `directions` directions spread evenly over the sphere, as a grid of
/// parallel rays `ray_spacing_mm` apart covering the whole model. The first
/// opaque surface a ray meets marks its instance as seen from that
/// direction; a transparent instance (a colour with alpha below 1) is marked
/// seen and the ray carries on through it, so what is behind a window counts
/// as seen. A face narrower than the spacing, or a gap narrower than it, can
/// be missed, so `0` means hidden from every sampled direction rather than
/// proven hidden. Rest pose only: a part that comes into view when the model
/// is posed is not caught.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, JsonSchema)]
pub struct Visibility {
    /// How the numbers were made. `"rays-v1"` is the method described above;
    /// a reader that does not know the method should not trust the numbers.
    pub method: String,
    /// How many directions were sampled (64 for `rays-v1`).
    pub directions: u32,
    /// The distance between neighbouring parallel rays, millimetres: 1.6 for
    /// models up to about 820 mm across, coarser for larger ones, so a model
    /// is never crossed by more than 512 rays per direction.
    pub ray_spacing_mm: f32,
    /// Stable id (the `id` of an instance in `parts.json`) → the share of the
    /// sampled directions from which some of the instance is seen, `0` to
    /// `1`. `0` is hidden: no ray from any direction reached it. Every
    /// instance with geometry is listed, the hidden ones included; an
    /// instance that is not listed was not measured (its part has no
    /// geometry in the library) and must be treated as unknown, not hidden.
    pub instances: BTreeMap<StableId, f32>,
}

impl Visibility {
    /// The instances seen from no sampled direction.
    pub fn hidden(&self) -> impl Iterator<Item = &StableId> {
        self.instances
            .iter()
            .filter(|(_, share)| **share <= 0.0)
            .map(|(id, _)| id)
    }
}

/// Signed margin in millimetres, never a percentage (v0.2 §21.1).
#[derive(Debug, Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct Balance {
    pub grade: BalanceGrade,
    /// How far inside the support polygon the centre of mass sits; negative
    /// is outside.
    pub margin_mm: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum BalanceGrade {
    Stable,
    Marginal,
    Unstable,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct JointLoad {
    pub key: String,
    pub torque_nm: f32,
    pub load: LoadGrade,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum LoadGrade {
    Low,
    Moderate,
    High,
}

/// The JSON files of a package with the type each one holds, for the schema
/// generator and for tests.
pub fn schemas() -> Vec<(&'static str, schemars::Schema)> {
    vec![
        ("manifest", schemars::schema_for!(Manifest)),
        ("parts", schemars::schema_for!(PartsFile)),
        ("connections", schemars::schema_for!(ConnectionsFile)),
        ("rig", schemars::schema_for!(RigFile)),
        ("poses", schemars::schema_for!(PosesFile)),
        ("shots", schemars::schema_for!(ShotsFile)),
        ("revision", schemars::schema_for!(RevisionFile)),
        ("analysis", schemars::schema_for!(AnalysisFile)),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn joint_key_is_order_free() {
        assert_eq!(joint_key(12, 3), "3:12");
        assert_eq!(joint_key(3, 12), "3:12");
    }

    #[test]
    fn stable_ids_are_strings_on_the_wire() {
        let id = StableId::from(u64::MAX);
        assert_eq!(
            serde_json::to_string(&id).unwrap(),
            "\"18446744073709551615\""
        );
    }

    #[test]
    fn every_file_has_a_schema() {
        let names: Vec<_> = schemas().into_iter().map(|(n, _)| n).collect();
        assert_eq!(
            names,
            [
                "manifest",
                "parts",
                "connections",
                "rig",
                "poses",
                "shots",
                "revision",
                "analysis"
            ]
        );
    }

    #[test]
    fn an_analysis_from_before_visibility_still_reads() {
        let old = r#"{"estimate":true,"weight_g":12.5,"center_of_mass":[0,1,2],
            "balance":{"grade":"stable","margin_mm":3.0}}"#;
        let a: AnalysisFile = serde_json::from_str(old).unwrap();
        assert!(a.visibility.is_none());
        // And one without it is written without it.
        assert!(!serde_json::to_string(&a).unwrap().contains("visibility"));
    }

    #[test]
    fn visibility_is_keyed_by_stable_id_strings() {
        let v = Visibility {
            method: "rays-v1".into(),
            directions: 64,
            ray_spacing_mm: 1.6,
            instances: [(StableId::from(u64::MAX), 0.0), (StableId::from(7), 0.5)].into(),
        };
        let json = serde_json::to_value(&v).unwrap();
        assert_eq!(json["instances"]["18446744073709551615"], 0.0);
        assert_eq!(json["instances"]["7"], 0.5);
        let back: Visibility = serde_json::from_value(json).unwrap();
        assert_eq!(back, v);
        assert_eq!(
            back.hidden().collect::<Vec<_>>(),
            [&StableId::from(u64::MAX)]
        );
    }

    #[test]
    fn units_and_up_are_spelled_as_documented() {
        assert_eq!(serde_json::to_string(&Units::Mm).unwrap(), "\"mm\"");
        assert_eq!(serde_json::to_string(&Up::PosY).unwrap(), "\"+y\"");
    }
}
