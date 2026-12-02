//! Litor model graph — the single source of truth.
//!
//! See `docs/litor_architecture_v0.2.md` §9 / §9.1. Everything else in the
//! workspace (renderer, occupancy index, physics) is a *derived view* of the
//! data here, and every cross-reference is by [`PartInstanceId`], never by a
//! `Vec` index or ECS entity, so that undo can resurrect a part without
//! breaking connections.

pub mod flexible;
pub mod lefa;
pub mod orientation;
pub use flexible::{FlexIndex, FlexKind, Flexible, FlexibleId, SourceLine};
pub use orientation::Orientation;

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

// ---------------------------------------------------------------------------
// Units
// ---------------------------------------------------------------------------

/// LDraw Unit. The brick grid is anisotropic — 20 LDU horizontally, 8 LDU
/// vertically — which is why the build grid below uses separate axes
/// (v0.2 §19, "Spatial Index").
pub const LDU_PER_STUD: f32 = 20.0;
/// One plate of height.
pub const LDU_PER_PLATE: f32 = 8.0;
/// A brick is exactly three plates tall.
pub const PLATES_PER_BRICK: i32 = 3;

// ---------------------------------------------------------------------------
// Identity
// ---------------------------------------------------------------------------

/// Stable instance id. Monotonically increasing and **never reused**, so that
/// `Remove` followed by undo restores a part that connections still point at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct PartInstanceId(pub u64);

/// Stable step id. Like [`PartInstanceId`], never reused, so that undoing a
/// deletion cannot silently move parts into a different step than they were in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct StepId(pub u32);

impl StepId {
    /// Every model has a first step from the moment it exists.
    pub const FIRST: Self = Self(0);
}

/// Stable submodel id. `ROOT` is the model itself and always exists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct SubmodelId(pub u32);

impl SubmodelId {
    /// The model itself. Every part belongs to this unless it belongs to
    /// something inside it.
    pub const ROOT: Self = Self(0);
}

/// A named group of parts inside the model.
///
/// This is the assembly a builder thinks in — "the left wing", "the head" —
/// and the thing an `.mpd` or an `.io` is actually made of. Each *placement*
/// of a submodel is its own group: a wing used twice is two wings, because
/// selecting one and selecting both are different things to want.
///
/// Groups only. The parts keep world placements, so nothing about drawing,
/// collision or picking changes — which is what makes this safe to add to a
/// model that already works.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Submodel {
    pub id: SubmodelId,
    pub name: String,
    /// `None` only for [`SubmodelId::ROOT`].
    pub parent: Option<SubmodelId>,
    /// Set when this assembly is one instance of a linked definition: every
    /// instance in the group is the same parts, and an edit to one is made
    /// to all of them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<Link>,
}

/// Why an assembly cannot be moved where it was asked to go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReparentError {
    /// The model itself sits inside nothing.
    Root,
    /// No such assembly, here or there.
    Missing,
    /// The place is the assembly itself or inside it: the tree would loop.
    Cycle,
    /// Into or out of a linked instance, whose insides every instance shares.
    Linked,
}

impl std::fmt::Display for ReparentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Root => "the model itself cannot go inside a submodel",
            Self::Missing => "that submodel is not there",
            Self::Cycle => "a submodel cannot go inside itself or a submodel inside it",
            Self::Linked => "a linked submodel's insides are shared: release the link first",
        })
    }
}

impl std::error::Error for ReparentError {}

/// Which group of linked instances an assembly belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct LinkId(pub u32);

/// One instance of a linked definition.
///
/// **There is no stored definition.** The parts of every instance are real
/// parts at world placements — the renderer, collision and analysis never
/// hear of links — and the definition is what they have in common: the part
/// in slot 3 of one instance is the part in slot 3 of every other, placed by
/// that instance's `frame`. Taking `frame⁻¹` off a part's placement gives its
/// placement in the definition; putting another instance's `frame` on gives
/// where that instance's copy goes.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Link {
    pub group: LinkId,
    /// Where this instance sits relative to the definition.
    pub frame: Transform,
}

/// Stable group id. Like the other ids, never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct GroupId(pub u32);

/// A named set of parts inside a submodel or the model itself.
///
/// Lighter than a [`Submodel`]: a group is not reusable, cannot be linked and
/// changes no part's transform or owner. It is a handle for picking, hiding
/// and naming "the hips" without making them an assembly of their own.
///
/// A part is **directly** in at most one group, so the group it is directly
/// in is always the innermost one that holds it. Groups nest through
/// `parent`; a group holds its own members and those of the groups inside it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Group {
    pub id: GroupId,
    pub name: String,
    /// Where it sits: the nearest submodel holding every one of its parts.
    pub submodel: SubmodelId,
    /// The group it sits inside, when it is nested.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<GroupId>,
    /// The parts directly in it, not counting the groups inside it.
    pub members: Vec<PartInstanceId>,
}

/// One step of the build.
///
/// A step is not an instruction page — it is the state of the model at a point
/// in its assembly, and which parts have appeared by then. Everything else the
/// checklist wants from steps (instructions, build animation, exploded views,
/// per-step weight) reads this one structure rather than inventing its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub id: StepId,
    pub name: String,
    /// A builder's note for this step. Shown in the panel, and the caption an
    /// instruction page would start from.
    #[serde(default)]
    pub note: String,
    /// Where to look from for this step, when the builder set it: target
    /// x, y, z, then yaw and pitch in radians, then distance in LDU.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub camera: Option<[f32; 6]>,
}

/// Index into the part catalog. The on-disk project format stores the part
/// *designation* instead, so a catalog reorder cannot corrupt a saved model.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct PartId(pub u16);

// ---------------------------------------------------------------------------
// Build grid
// ---------------------------------------------------------------------------

/// Quarter-turn about the vertical axis.
///
/// Rectilinear parts only need four orientations, and restricting to them is
/// what makes snapping and collision exact rather than tolerance-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Rotation {
    #[default]
    Deg0,
    Deg90,
    Deg180,
    Deg270,
}

impl Rotation {
    pub const ALL: [Self; 4] = [Self::Deg0, Self::Deg90, Self::Deg180, Self::Deg270];

    pub fn radians(self) -> f32 {
        match self {
            Self::Deg0 => 0.0,
            Self::Deg90 => std::f32::consts::FRAC_PI_2,
            Self::Deg180 => std::f32::consts::PI,
            Self::Deg270 => std::f32::consts::PI * 1.5,
        }
    }

    /// `true` when the footprint's width and depth are exchanged.
    pub fn swaps_axes(self) -> bool {
        matches!(self, Self::Deg90 | Self::Deg270)
    }

    pub fn cw(self) -> Self {
        match self {
            Self::Deg0 => Self::Deg90,
            Self::Deg90 => Self::Deg180,
            Self::Deg180 => Self::Deg270,
            Self::Deg270 => Self::Deg0,
        }
    }

    pub fn ccw(self) -> Self {
        self.cw().cw().cw()
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Deg0 => "0°",
            Self::Deg90 => "90°",
            Self::Deg180 => "180°",
            Self::Deg270 => "270°",
        }
    }
}

/// A position in whole LDU. Y is up.
///
/// The build grid used to count studs and plates, one cell per unit, and that
/// could not express a part lying on its side: a 1 x 1 brick is 20 x 24 x 20
/// LDU, and turned over it is 20 x 20 x 24 — a whole number of neither studs
/// nor plates. LDU is the lattice both live on, and staying integer keeps
/// placement exact.
///
/// (LDraw itself is Y-down; the importer flips on the way in.)
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Pos {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Pos {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// From the old units: studs across, plates up.
    pub const fn from_cells(x: i32, y: i32, z: i32) -> Self {
        Self {
            x: x * LDU_PER_STUD as i32,
            y: y * LDU_PER_PLATE as i32,
            z: z * LDU_PER_STUD as i32,
        }
    }

    pub fn to_vec3(self) -> glam::Vec3 {
        glam::Vec3::new(self.x as f32, self.y as f32, self.z as f32)
    }

    pub fn to_ivec3(self) -> glam::IVec3 {
        glam::IVec3::new(self.x, self.y, self.z)
    }

    pub fn from_ivec3(v: glam::IVec3) -> Self {
        Self::new(v.x, v.y, v.z)
    }

    /// Nearest lattice point, given the pitch to snap each axis to.
    pub fn snapped(self, pitch: Pos) -> Self {
        let round = |v: i32, p: i32| {
            if p <= 0 {
                v
            } else {
                let half = p / 2;
                let shifted = if v >= 0 { v + half } else { v - half };
                shifted / p * p
            }
        };
        Self::new(round(self.x, pitch.x), round(self.y, pitch.y), round(self.z, pitch.z))
    }
}

impl std::ops::Add for Pos {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self::new(self.x + rhs.x, self.y + rhs.y, self.z + rhs.z)
    }
}

impl std::ops::Sub for Pos {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self::new(self.x - rhs.x, self.y - rhs.y, self.z - rhs.z)
    }
}

/// Footprint of a part in grid cells: `w` × `d` studs, `h` plates tall.
///
/// Still how the catalog reads a part's name — "Brick 2 x 4" is 4 x 3 x 2
/// cells — but the model itself works in LDU; see [`GridSize::extent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct GridSize {
    pub w: i32,
    pub h: i32,
    pub d: i32,
}

impl GridSize {
    pub const fn new(w: i32, h: i32, d: i32) -> Self {
        Self { w, h, d }
    }

    /// Footprint after applying `rot`.
    pub fn rotated(self, rot: Rotation) -> Self {
        if rot.swaps_axes() {
            Self::new(self.d, self.h, self.w)
        } else {
            self
        }
    }

    /// The same box in LDU.
    pub const fn extent(self) -> Extent {
        Extent::new(
            self.w * LDU_PER_STUD as i32,
            self.h * LDU_PER_PLATE as i32,
            self.d * LDU_PER_STUD as i32,
        )
    }
}

/// A part's bounding box in LDU, in the part's own space.
///
/// Part geometry is authored centred in X and Z with its underside on Y = 0,
/// so the box runs from `(-x/2, 0, -z/2)` to `(x/2, y, z/2)`. The instance's
/// position is where that origin goes, which is also where the mesh and the
/// connectors are measured from — one convention for all three.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Extent {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl Extent {
    pub const fn new(x: i32, y: i32, z: i32) -> Self {
        Self { x, y, z }
    }

    /// The box in part space.
    pub const fn local_min(self) -> Pos {
        Pos::new(-self.x / 2, 0, -self.z / 2)
    }

    pub const fn local_max(self) -> Pos {
        Pos::new(self.x / 2, self.y, self.z / 2)
    }

    /// The box after a lattice rotation — still axis-aligned, still exact.
    pub fn rotated(self, orient: Orientation) -> (Pos, Pos) {
        let (lo, hi) = (self.local_min(), self.local_max());
        let mut min = glam::IVec3::MAX;
        let mut max = glam::IVec3::MIN;
        for corner in [
            glam::IVec3::new(lo.x, lo.y, lo.z),
            glam::IVec3::new(hi.x, lo.y, lo.z),
            glam::IVec3::new(lo.x, hi.y, lo.z),
            glam::IVec3::new(lo.x, lo.y, hi.z),
            glam::IVec3::new(hi.x, hi.y, lo.z),
            glam::IVec3::new(hi.x, lo.y, hi.z),
            glam::IVec3::new(lo.x, hi.y, hi.z),
            glam::IVec3::new(hi.x, hi.y, hi.z),
        ] {
            let turned = orient.apply(corner);
            min = min.min(turned);
            max = max.max(turned);
        }
        (Pos::from_ivec3(min), Pos::from_ivec3(max))
    }
}

/// Axis-aligned box in world LDU.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

impl Aabb {
    pub fn center(&self) -> [f32; 3] {
        [
            (self.min[0] + self.max[0]) * 0.5,
            (self.min[1] + self.max[1]) * 0.5,
            (self.min[2] + self.max[2]) * 0.5,
        ]
    }

    pub fn union(self, other: Self) -> Self {
        Self {
            min: [
                self.min[0].min(other.min[0]),
                self.min[1].min(other.min[1]),
                self.min[2].min(other.min[2]),
            ],
            max: [
                self.max[0].max(other.max[0]),
                self.max[1].max(other.max[1]),
                self.max[2].max(other.max[2]),
            ],
        }
    }
}

/// Which face of a box a ray entered through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Face {
    Top,
    Bottom,
    PosX,
    NegX,
    PosZ,
    NegZ,
}

impl Face {
    pub const ALL: [Self; 6] =
        [Self::Top, Self::Bottom, Self::PosX, Self::NegX, Self::PosZ, Self::NegZ];

    /// Outward unit normal.
    pub fn normal(self) -> glam::Vec3 {
        match self {
            Self::Top => glam::Vec3::Y,
            Self::Bottom => glam::Vec3::NEG_Y,
            Self::PosX => glam::Vec3::X,
            Self::NegX => glam::Vec3::NEG_X,
            Self::PosZ => glam::Vec3::Z,
            Self::NegZ => glam::Vec3::NEG_Z,
        }
    }

    /// The face whose outward normal points most nearly along `v`.
    ///
    /// What turns a face of a part into a face of the world: a brick laid on
    /// its side is entered through its own `PosX`, and what the caller wants
    /// to know is that the cursor is on the face pointing up.
    pub fn nearest_to(v: glam::Vec3) -> Self {
        Self::ALL
            .into_iter()
            .max_by(|a, b| {
                a.normal().dot(v).partial_cmp(&b.normal().dot(v)).unwrap_or(std::cmp::Ordering::Equal)
            })
            .unwrap_or(Self::Top)
    }
}

// ---------------------------------------------------------------------------
// Instances
// ---------------------------------------------------------------------------

/// A part's transform when the build grid cannot hold it.
///
/// Three axes and a translation, in world LDU. Imported models need this:
/// a real Studio model turns parts by 15° and places them a third of an LDU
/// off the lattice, and 60% of the parts in one are like that.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Transform {
    /// Column-major: the x, y and z axes, then the translation.
    pub cols: [[f32; 3]; 4],
}

impl Transform {
    pub fn from_grid(pos: Pos, orient: Orientation) -> Self {
        let m = orient.matrix();
        Self {
            cols: [
                [m[0] as f32, m[1] as f32, m[2] as f32],
                [m[3] as f32, m[4] as f32, m[5] as f32],
                [m[6] as f32, m[7] as f32, m[8] as f32],
                [pos.x as f32, pos.y as f32, pos.z as f32],
            ],
        }
    }

    pub fn translation(&self) -> glam::Vec3 {
        glam::Vec3::from(self.cols[3])
    }

    pub fn transform_point(&self, p: glam::Vec3) -> glam::Vec3 {
        self.transform_vector(p) + self.translation()
    }

    pub fn transform_vector(&self, v: glam::Vec3) -> glam::Vec3 {
        glam::Vec3::from(self.cols[0]) * v.x
            + glam::Vec3::from(self.cols[1]) * v.y
            + glam::Vec3::from(self.cols[2]) * v.z
    }

    pub fn to_mat4(&self) -> [f32; 16] {
        let c = self.cols;
        [
            c[0][0], c[0][1], c[0][2], 0.0, //
            c[1][0], c[1][1], c[1][2], 0.0, //
            c[2][0], c[2][1], c[2][2], 0.0, //
            c[3][0], c[3][1], c[3][2], 1.0,
        ]
    }

    pub fn translated(&self, delta: glam::Vec3) -> Self {
        let mut out = *self;
        out.cols[3] = (self.translation() + delta).to_array();
        out
    }

    pub const IDENTITY: Self = Self { cols: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, 0.0]] };

    pub fn translation_of(delta: glam::Vec3) -> Self {
        Self::IDENTITY.translated(delta)
    }

    /// `self` after `other`: the transform that applies `other` first.
    pub fn then(&self, other: &Self) -> Self {
        // self · other
        let mut out = *self;
        for k in 0..3 {
            out.cols[k] = self.transform_vector(glam::Vec3::from(other.cols[k])).to_array();
        }
        out.cols[3] = self.transform_point(other.translation()).to_array();
        out
    }

    /// The inverse of a rigid transform — a rotation and a translation, which
    /// is every transform a part can have.
    pub fn inverse(&self) -> Self {
        let r = glam::Mat3::from_cols(self.cols[0].into(), self.cols[1].into(), self.cols[2].into());
        let inv = r.transpose();
        let t = -(inv * self.translation());
        Self { cols: [inv.x_axis.to_array(), inv.y_axis.to_array(), inv.z_axis.to_array(), t.to_array()] }
    }

    /// Whether two transforms are the same to within `tolerance` LDU.
    pub fn approx_eq(&self, other: &Self, tolerance: f32) -> bool {
        self.cols
            .iter()
            .flatten()
            .zip(other.cols.iter().flatten())
            .enumerate()
            .all(|(i, (a, b))| (a - b).abs() <= if i < 9 { 1e-3 } else { tolerance })
    }

    /// Turn about the part's own origin by a lattice rotation.
    pub fn rotated(&self, orient: Orientation) -> Self {
        let mut out = *self;
        for axis in 0..3 {
            out.cols[axis] = orient.apply_f32(glam::Vec3::from(self.cols[axis])).to_array();
        }
        out
    }
}

/// Where a part is, and how exactly that can be said.
///
/// The editor's own placements are on the grid: whole LDU, one of the 24
/// lattice rotations, so two parts either occupy the same space or they do
/// not, with no tolerance anywhere. Imported models are not, and pretending
/// otherwise would mean dropping most of one — so they carry a transform and
/// pay for it with a collision box that is conservative by under half an LDU.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Placement {
    Grid { pos: Pos, orient: Orientation },
    Free(Transform),
}

impl Placement {
    /// A transform as a placement: back on the grid when it is a lattice
    /// rotation at whole LDU, free otherwise.
    pub fn from_transform(t: Transform) -> Self {
        let near = |v: f32| (v - v.round()).abs() < 1e-3;
        let rot: Vec<f32> = t.cols[..3].iter().flatten().copied().collect();
        if rot.iter().all(|v| near(*v)) && t.cols[3].iter().all(|v| near(*v)) {
            let m: Vec<i8> = rot.iter().map(|v| v.round() as i8).collect();
            if let Some(orient) = Orientation::from_matrix([m[0], m[1], m[2], m[3], m[4], m[5], m[6], m[7], m[8]]) {
                let p = t.cols[3];
                return Self::Grid {
                    pos: Pos::new(p[0].round() as i32, p[1].round() as i32, p[2].round() as i32),
                    orient,
                };
            }
        }
        Self::Free(t)
    }

    pub fn transform(&self) -> Transform {
        match self {
            Self::Grid { pos, orient } => Transform::from_grid(*pos, *orient),
            Self::Free(t) => *t,
        }
    }

    /// The grid position and rotation, when the part is on the grid.
    pub fn grid(&self) -> Option<(Pos, Orientation)> {
        match self {
            Self::Grid { pos, orient } => Some((*pos, *orient)),
            Self::Free(_) => None,
        }
    }

    pub fn is_free(&self) -> bool {
        matches!(self, Self::Free(_))
    }

    /// Whether the part is turned by something that is not one of the
    /// lattice's 24 rotations: a free placement whose axes are not whole.
    /// (A free placement may be a lattice rotation off the grid by a
    /// fraction of an LDU.)
    pub fn is_off_lattice(&self) -> bool {
        match self {
            Self::Grid { .. } => false,
            Self::Free(t) => !t.cols[..3].iter().flatten().all(|v| (v - v.round()).abs() < 1e-3),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartInstance {
    pub id: PartInstanceId,
    pub part: PartId,
    /// LDraw colour code (see `litor_parts::palette`).
    pub color: u16,
    /// Where the part is: on the grid, or anywhere at all.
    pub placement: Placement,
    /// The step this part appears in.
    #[serde(default = "first_step")]
    pub step: StepId,
    /// The assembly this part belongs to. `ROOT` is the model itself.
    #[serde(default = "root_submodel")]
    pub submodel: SubmodelId,
    /// Put out of the way by the builder.
    ///
    /// **This changes nothing about the model.** A hidden part weighs the
    /// same, occupies the same cells, holds up whatever it held up and comes
    /// out in an export. It is not there to take a part out of the build; it
    /// is there so a builder can reach what is behind it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hidden: bool,
    /// Its place in a linked definition, when it belongs to a linked
    /// instance. See [`Link`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u32>,
}

fn first_step() -> StepId {
    StepId::FIRST
}

fn root_submodel() -> SubmodelId {
    SubmodelId::ROOT
}

impl PartInstance {
    /// A part on the build grid — what the editor itself places.
    pub fn on_grid(
        id: PartInstanceId,
        part: PartId,
        color: u16,
        pos: Pos,
        orient: Orientation,
        step: StepId,
    ) -> Self {
        Self {
            id,
            part,
            color,
            placement: Placement::Grid { pos, orient },
            step,
            submodel: SubmodelId::ROOT,
            hidden: false,
            slot: None,
        }
    }

    /// The part's grid position and rotation, when it has one.
    pub fn grid(&self) -> Option<(Pos, Orientation)> {
        self.placement.grid()
    }

    /// Where the part's origin sits, in world LDU.
    pub fn origin(&self) -> glam::Vec3 {
        self.placement.transform().translation()
    }

    pub fn transform(&self) -> Transform {
        self.placement.transform()
    }

    /// World-space AABB in LDU.
    ///
    /// Exact for a part on the grid: a lattice rotation maps the local box
    /// onto another axis-aligned box. For a free transform it is the box of
    /// the rotated corners, which is the tightest axis-aligned answer there is.
    pub fn aabb(&self, extent: Extent) -> Aabb {
        match &self.placement {
            Placement::Grid { .. } => {
                let (min, max) = self.bounds(extent);
                Aabb {
                    min: [min.x as f32, min.y as f32, min.z as f32],
                    max: [max.x as f32, max.y as f32, max.z as f32],
                }
            }
            Placement::Free(t) => {
                let (lo, hi) = (extent.local_min(), extent.local_max());
                let mut min = glam::Vec3::splat(f32::INFINITY);
                let mut max = glam::Vec3::splat(f32::NEG_INFINITY);
                for corner in corners(lo, hi) {
                    let p = t.transform_point(corner);
                    min = min.min(p);
                    max = max.max(p);
                }
                Aabb { min: min.to_array(), max: max.to_array() }
            }
        }
    }

    /// The same box in whole LDU — what collision compares.
    ///
    /// A free transform rarely lands on whole LDU, so its box is rounded
    /// *outward*: collision may report a touch that is up to one LDU — four
    /// tenths of a millimetre — short of real. Rounding inward would let parts
    /// intersect instead, which is the worse mistake.
    pub fn bounds(&self, extent: Extent) -> (Pos, Pos) {
        match &self.placement {
            Placement::Grid { pos, orient } => {
                let (min, max) = extent.rotated(*orient);
                (min + *pos, max + *pos)
            }
            Placement::Free(_) => {
                let b = self.aabb(extent);
                (
                    Pos::new(
                        b.min[0].floor() as i32,
                        b.min[1].floor() as i32,
                        b.min[2].floor() as i32,
                    ),
                    Pos::new(
                        b.max[0].ceil() as i32,
                        b.max[1].ceil() as i32,
                        b.max[2].ceil() as i32,
                    ),
                )
            }
        }
    }

    /// Model matrix as a column-major `[f32; 16]`, ready for the GPU.
    ///
    /// Part geometry is authored centred in X/Z with its underside at Y = 0,
    /// which is the origin the placement refers to, so there is no pivot
    /// correction to make.
    pub fn model_matrix(&self, _extent: Extent) -> [f32; 16] {
        self.placement.transform().to_mat4()
    }

    /// The stud-grid cells this instance's box touches.
    ///
    /// Only a broad phase: the box is the exact test, and this is what narrows
    /// the set of boxes worth testing.
    pub fn cells(&self, extent: Extent) -> impl Iterator<Item = Pos> + use<> {
        let (min, max) = self.bounds(extent);
        let cell = |v: i32, pitch: i32| v.div_euclid(pitch);
        let (x0, x1) = (cell(min.x, CELL_X), cell(max.x - 1, CELL_X));
        let (y0, y1) = (cell(min.y, CELL_Y), cell(max.y - 1, CELL_Y));
        let (z0, z1) = (cell(min.z, CELL_X), cell(max.z - 1, CELL_X));
        (x0..=x1).flat_map(move |x| {
            (y0..=y1).flat_map(move |y| (z0..=z1).map(move |z| Pos::new(x, y, z)))
        })
    }
}

fn corners(lo: Pos, hi: Pos) -> [glam::Vec3; 8] {
    let p = |x: i32, y: i32, z: i32| glam::Vec3::new(x as f32, y as f32, z as f32);
    [
        p(lo.x, lo.y, lo.z),
        p(hi.x, lo.y, lo.z),
        p(lo.x, hi.y, lo.z),
        p(lo.x, lo.y, hi.z),
        p(hi.x, hi.y, lo.z),
        p(hi.x, lo.y, hi.z),
        p(lo.x, hi.y, hi.z),
        p(hi.x, hi.y, hi.z),
    ]
}

/// Broad-phase cell pitch: one stud across, one plate up.
const CELL_X: i32 = LDU_PER_STUD as i32;
const CELL_Y: i32 = LDU_PER_PLATE as i32;

// ---------------------------------------------------------------------------
// Model
// ---------------------------------------------------------------------------

/// The model graph. Instance order is insertion order and is not meaningful;
/// step order is meaningful and is the order of [`Model::steps`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Model {
    instances: Vec<PartInstance>,
    /// Build order. Never empty: a model always has somewhere to put a part.
    steps: Vec<Step>,
    /// Assemblies. Never empty: index 0 is the model itself.
    submodels: Vec<Submodel>,
    next_id: u64,
    next_step: u32,
    next_submodel: u32,
    /// Named sets of parts. See [`Group`].
    #[serde(default)]
    groups: Vec<Group>,
    #[serde(default)]
    next_group: u32,
    /// Weights the builder set, in grams, by part definition. A part not
    /// here weighs what the catalog says. See [`Model::weight_override`].
    #[serde(default)]
    weights: std::collections::BTreeMap<PartId, f32>,
    /// What the builder locked against editing. See [`Locks`].
    #[serde(default)]
    locks: Locks,
    /// Hoses, cables and bands read as one. See [`flexible`].
    #[serde(default)]
    flexibles: Vec<Flexible>,
    #[serde(default)]
    next_flexible: u32,
    /// Where each part is in `instances`, built the first time a part is
    /// looked up by id and kept up to date by `insert`; dropped by `remove`
    /// and not saved. [`Model::get`] is asked thousands of times a hover.
    #[serde(skip)]
    slots: std::sync::OnceLock<HashMap<PartInstanceId, usize>>,
}

impl Default for Model {
    fn default() -> Self {
        Self::new()
    }
}

impl Model {
    pub fn new() -> Self {
        Self {
            instances: Vec::new(),
            steps: vec![Step { id: StepId::FIRST, name: "Step 1".into(), note: String::new(), camera: None }],
            submodels: vec![Submodel {
                id: SubmodelId::ROOT,
                name: "Model".into(),
                parent: None,
                link: None,
            }],
            next_id: 0,
            next_step: 1,
            next_submodel: 1,
            groups: Vec::new(),
            next_group: 0,
            weights: std::collections::BTreeMap::new(),
            locks: Locks::default(),
            flexibles: Vec::new(),
            next_flexible: 0,
            slots: std::sync::OnceLock::new(),
        }
    }

    // -- submodels ----------------------------------------------------------

    /// Every assembly, the model itself first.
    pub fn submodels(&self) -> &[Submodel] {
        &self.submodels
    }

    pub fn submodel(&self, id: SubmodelId) -> Option<&Submodel> {
        self.submodels.iter().find(|s| s.id == id)
    }

    /// Add an assembly under `parent`, or under the model when `None`.
    pub fn add_submodel(&mut self, name: impl Into<String>, parent: Option<SubmodelId>) -> SubmodelId {
        let id = self.allocate_submodel_id();
        self.submodels.push(Submodel {
            id,
            name: name.into(),
            parent: Some(parent.unwrap_or(SubmodelId::ROOT)),
            link: None,
        });
        id
    }

    /// An id for an assembly about to be made. Never reused.
    pub fn allocate_submodel_id(&mut self) -> SubmodelId {
        let id = SubmodelId(self.next_submodel);
        self.next_submodel += 1;
        id
    }

    /// Put an assembly back whole, id and all — undoing its removal.
    pub fn insert_submodel(&mut self, submodel: Submodel) -> bool {
        if self.submodel(submodel.id).is_some() {
            return false;
        }
        self.next_submodel = self.next_submodel.max(submodel.id.0 + 1);
        self.submodels.push(submodel);
        true
    }

    /// Take an assembly out. The model itself cannot be.
    pub fn remove_submodel(&mut self, id: SubmodelId) -> Option<Submodel> {
        if id == SubmodelId::ROOT {
            return None;
        }
        let at = self.submodels.iter().position(|s| s.id == id)?;
        Some(self.submodels.remove(at))
    }

    pub fn set_submodel_link(&mut self, id: SubmodelId, link: Option<Link>) -> bool {
        match self.submodels.iter_mut().find(|s| s.id == id) {
            Some(s) if id != SubmodelId::ROOT => {
                s.link = link;
                true
            }
            _ => false,
        }
    }

    /// The linked instance that governs an assembly: itself if it is one, or
    /// the nearest one it sits inside.
    pub fn governing_instance(&self, id: SubmodelId) -> Option<SubmodelId> {
        let mut current = id;
        for _ in 0..64 {
            let s = self.submodel(current)?;
            if s.link.is_some() {
                return Some(current);
            }
            current = s.parent?;
        }
        None
    }

    /// Every instance in a linked group.
    pub fn link_members(&self, group: LinkId) -> Vec<SubmodelId> {
        self.submodels.iter().filter(|s| s.link.is_some_and(|l| l.group == group)).map(|s| s.id).collect()
    }

    /// A group id nothing uses yet.
    pub fn next_link_id(&self) -> LinkId {
        LinkId(self.submodels.iter().filter_map(|s| s.link).map(|l| l.group.0 + 1).max().unwrap_or(0))
    }

    /// An assembly and every assembly inside it, parents before children.
    pub fn submodel_subtree(&self, id: SubmodelId) -> Vec<SubmodelId> {
        let mut out = vec![id];
        let mut i = 0;
        while i < out.len() && out.len() < 4096 {
            let current = out[i];
            out.extend(self.children_of(current).map(|s| s.id));
            i += 1;
        }
        out
    }

    pub fn rename_submodel(&mut self, id: SubmodelId, name: impl Into<String>) -> bool {
        // The model itself is not an assembly somebody named, and letting it
        // be renamed would put a second name on the document.
        if id == SubmodelId::ROOT {
            return false;
        }
        match self.submodels.iter_mut().find(|s| s.id == id) {
            Some(s) => {
                s.name = name.into();
                true
            }
            None => false,
        }
    }

    /// Move parts into an assembly.
    pub fn set_part_submodel(&mut self, ids: &[PartInstanceId], to: SubmodelId) -> usize {
        if self.submodels.iter().all(|s| s.id != to) {
            return 0;
        }
        let want: std::collections::HashSet<PartInstanceId> = ids.iter().copied().collect();
        let mut moved = 0;
        for inst in self.instances.iter_mut().filter(|i| want.contains(&i.id)) {
            if inst.submodel != to {
                inst.submodel = to;
                moved += 1;
            }
        }
        moved
    }

    /// Replace the whole set. The caller owns the ids; the root must be first.
    pub fn set_submodels(&mut self, submodels: Vec<Submodel>) {
        self.next_submodel =
            submodels.iter().map(|s| s.id.0 + 1).max().unwrap_or(1).max(1);
        self.submodels = submodels;
        if self.submodels.is_empty() {
            self.submodels.push(Submodel {
                id: SubmodelId::ROOT,
                name: "Model".into(),
                parent: None,
                link: None,
            });
        }
    }

    /// The assemblies directly inside `id`.
    pub fn children_of(&self, id: SubmodelId) -> impl Iterator<Item = &Submodel> {
        self.submodels.iter().filter(move |s| s.parent == Some(id))
    }

    /// How deep an assembly sits, the model itself being zero.
    pub fn submodel_depth(&self, id: SubmodelId) -> usize {
        let mut depth = 0;
        let mut current = id;
        // Bounded: a malformed parent chain must not hang the panel drawing it.
        while depth < 64 {
            match self.submodel(current).and_then(|s| s.parent) {
                Some(parent) => {
                    depth += 1;
                    current = parent;
                }
                None => break,
            }
        }
        depth
    }

    /// How many parts belong to an assembly, not counting those in assemblies
    /// inside it.
    pub fn parts_in(&self, id: SubmodelId) -> usize {
        self.instances.iter().filter(|i| i.submodel == id).count()
    }

    /// Whether `id` is `ancestor` or sits anywhere inside it.
    ///
    /// Walking up from the part is cheaper than walking down from the
    /// assembly, and the chain is bounded so that a file claiming a submodel
    /// is its own parent cannot hang the viewport.
    pub fn submodel_contains(&self, ancestor: SubmodelId, id: SubmodelId) -> bool {
        let mut current = id;
        for _ in 0..64 {
            if current == ancestor {
                return true;
            }
            match self.submodel(current).and_then(|s| s.parent) {
                Some(parent) => current = parent,
                None => return false,
            }
        }
        false
    }

    /// Whether an assembly may be moved to sit inside `to`, and why not.
    ///
    /// The tree must stay a tree: an assembly cannot go inside itself or
    /// anything inside it, which is the only way a cycle is ever made. A
    /// linked instance's insides are its definition, shared with every other
    /// instance, so nothing moves into or out of one; the instance itself
    /// moves freely.
    pub fn can_reparent(&self, id: SubmodelId, to: SubmodelId) -> Result<(), ReparentError> {
        if id == SubmodelId::ROOT {
            return Err(ReparentError::Root);
        }
        let Some(sub) = self.submodel(id) else { return Err(ReparentError::Missing) };
        if self.submodel(to).is_none() {
            return Err(ReparentError::Missing);
        }
        if self.submodel_subtree(id).contains(&to) {
            return Err(ReparentError::Cycle);
        }
        let governed = |s: Option<SubmodelId>| s.and_then(|s| self.governing_instance(s));
        if governed(sub.parent) != governed(Some(to)) {
            return Err(ReparentError::Linked);
        }
        Ok(())
    }

    /// Move an assembly, and everything inside it, to sit inside another.
    /// Its parts keep their places in the world: an assembly is a set of
    /// parts, not a frame they hang from.
    pub fn set_submodel_parent(&mut self, id: SubmodelId, to: SubmodelId) -> Result<(), ReparentError> {
        self.can_reparent(id, to)?;
        if let Some(s) = self.submodels.iter_mut().find(|s| s.id == id) {
            s.parent = Some(to);
        }
        Ok(())
    }

    /// Put back in the model itself every assembly whose parents never reach
    /// it — one that names itself, a loop of two or more, a parent that is
    /// not there. Returns which, so a file that held such a thing can say
    /// so. Afterwards every chain of parents ends at the model.
    pub fn break_submodel_cycles(&mut self) -> Vec<SubmodelId> {
        let mut fixed = Vec::new();
        for i in 0..self.submodels.len() {
            let id = self.submodels[i].id;
            if id == SubmodelId::ROOT {
                continue;
            }
            let mut seen = std::collections::HashSet::from([id]);
            let mut current = self.submodels[i].parent;
            let reaches_root = loop {
                match current {
                    Some(SubmodelId::ROOT) => break true,
                    Some(p) if seen.insert(p) => match self.submodel(p) {
                        Some(s) => current = s.parent,
                        None => break false,
                    },
                    _ => break false,
                }
            };
            if !reaches_root {
                self.submodels[i].parent = Some(SubmodelId::ROOT);
                fixed.push(id);
            }
        }
        fixed
    }

    /// Every assembly, depth-first, with how deep each sits.
    ///
    /// The order a panel draws them in: a child directly under its parent,
    /// rather than in whatever order the file happened to declare them.
    pub fn submodel_tree(&self) -> Vec<(SubmodelId, usize)> {
        let mut out = Vec::with_capacity(self.submodels.len());
        let mut stack = vec![(SubmodelId::ROOT, 0usize)];
        while let Some((id, depth)) = stack.pop() {
            out.push((id, depth));
            // Reversed, so that popping yields the file's own order.
            let children: Vec<_> = self.children_of(id).map(|s| s.id).collect();
            for child in children.into_iter().rev() {
                if depth < 64 {
                    stack.push((child, depth + 1));
                }
            }
        }
        out
    }

    // -- groups -------------------------------------------------------------

    /// Every group, in the order they were made.
    pub fn groups(&self) -> &[Group] {
        &self.groups
    }

    pub fn group(&self, id: GroupId) -> Option<&Group> {
        self.groups.iter().find(|g| g.id == id)
    }

    /// Replace the whole set: loading a project, or undoing a group edit.
    /// The id counter never goes back, so a group made after an undo cannot
    /// take an id a redo still wants.
    /// The id the next new group will get. Not taken until a group with it
    /// is put in with [`Self::set_groups`]; ids are never reused.
    pub fn next_group_id(&self) -> GroupId {
        GroupId(self.next_group)
    }

    pub fn set_groups(&mut self, groups: Vec<Group>) {
        self.next_group = groups.iter().map(|g| g.id.0 + 1).max().unwrap_or(0).max(self.next_group);
        self.groups = groups;
    }

    /// The group a part is directly in, which is its innermost one.
    pub fn group_of(&self, part: PartInstanceId) -> Option<GroupId> {
        self.groups.iter().find(|g| g.members.contains(&part)).map(|g| g.id)
    }

    /// The groups directly inside `id`.
    pub fn group_children(&self, id: GroupId) -> impl Iterator<Item = &Group> {
        self.groups.iter().filter(move |g| g.parent == Some(id))
    }

    /// Whether `id` is `ancestor` or sits anywhere inside it. Bounded, like
    /// [`Model::submodel_contains`], so a malformed chain cannot hang.
    pub fn group_contains(&self, ancestor: GroupId, id: GroupId) -> bool {
        let mut current = id;
        for _ in 0..64 {
            if current == ancestor {
                return true;
            }
            match self.group(current).and_then(|g| g.parent) {
                Some(parent) => current = parent,
                None => return false,
            }
        }
        false
    }

    /// Every part in a group and in the groups inside it that is still in
    /// the model.
    pub fn group_parts(&self, id: GroupId) -> Vec<PartInstanceId> {
        let present: std::collections::HashSet<PartInstanceId> =
            self.instances.iter().map(|i| i.id).collect();
        let mut out = Vec::new();
        for g in self.groups.iter().filter(|g| self.group_contains(id, g.id)) {
            out.extend(g.members.iter().copied().filter(|p| present.contains(p)));
        }
        out
    }

    /// Every part in the innermost group `part` is in, or just `part` when it
    /// is in none. What a click means under "Pick: Group".
    pub fn innermost_group_parts(&self, part: PartInstanceId) -> Vec<PartInstanceId> {
        match self.group_of(part) {
            Some(g) => self.group_parts(g),
            None => vec![part],
        }
    }

    /// Make a group of `parts` and return its id; `None` when none of them
    /// is in the model.
    ///
    /// Groups wholly inside the selection go into the new group whole, so
    /// grouping two groups nests them rather than flattening them. The other
    /// parts leave whatever group they were directly in. The new group sits
    /// inside the group all of that came from, when they agree on one.
    pub fn create_group(&mut self, name: impl Into<String>, parts: &[PartInstanceId]) -> Option<GroupId> {
        let mut wanted: Vec<PartInstanceId> = Vec::new();
        for p in parts {
            if self.get(*p).is_some() && !wanted.contains(p) {
                wanted.push(*p);
            }
        }
        if wanted.is_empty() {
            return None;
        }
        let set: std::collections::HashSet<PartInstanceId> = wanted.iter().copied().collect();
        let covered: Vec<GroupId> = self
            .groups
            .iter()
            .map(|g| g.id)
            .filter(|g| {
                let held = self.group_parts(*g);
                !held.is_empty() && held.iter().all(|p| set.contains(p))
            })
            .collect();
        let whole: Vec<GroupId> = covered
            .iter()
            .copied()
            .filter(|g| self.group(*g).and_then(|g| g.parent).is_none_or(|p| !covered.contains(&p)))
            .collect();
        let carried: std::collections::HashSet<PartInstanceId> =
            whole.iter().flat_map(|g| self.group_parts(*g)).collect();
        let loose: Vec<PartInstanceId> = wanted.iter().copied().filter(|p| !carried.contains(p)).collect();

        // The group every item comes from, when they agree on one.
        let mut from = whole
            .iter()
            .map(|g| self.group(*g).and_then(|g| g.parent))
            .chain(loose.iter().map(|p| self.group_of(*p)));
        let first = from.next().flatten();
        let parent = if from.all(|g| g == first) { first } else { None };
        let submodel = match parent.and_then(|p| self.group(p)) {
            Some(p) => p.submodel,
            None => self.common_submodel(&wanted),
        };

        let id = GroupId(self.next_group);
        self.next_group += 1;
        for g in &mut self.groups {
            g.members.retain(|p| !loose.contains(p));
            if whole.contains(&g.id) {
                g.parent = Some(id);
            }
        }
        self.groups.push(Group { id, name: name.into(), submodel, parent, members: loose });
        self.prune_groups();
        Some(id)
    }

    /// The deepest submodel every one of `parts` sits in.
    fn common_submodel(&self, parts: &[PartInstanceId]) -> SubmodelId {
        let chain = |s: SubmodelId| -> Vec<SubmodelId> {
            let mut out = vec![s];
            let mut current = s;
            while let Some(parent) = self.submodel(current).and_then(|x| x.parent) {
                if out.len() > 64 {
                    break;
                }
                out.push(parent);
                current = parent;
            }
            out
        };
        let mut common: Option<Vec<SubmodelId>> = None;
        for p in parts {
            let Some(inst) = self.get(*p) else { continue };
            let up = chain(inst.submodel);
            common = Some(match common {
                None => up,
                Some(c) => c.into_iter().filter(|s| up.contains(s)).collect(),
            });
        }
        common.and_then(|c| c.first().copied()).unwrap_or(SubmodelId::ROOT)
    }

    pub fn rename_group(&mut self, id: GroupId, name: impl Into<String>) -> bool {
        match self.groups.iter_mut().find(|g| g.id == id) {
            Some(g) => {
                g.name = name.into();
                true
            }
            None => false,
        }
    }

    /// Take a group apart. Its parts and the groups inside it go to the group
    /// it sat in, or out of groups altogether.
    pub fn ungroup(&mut self, id: GroupId) -> bool {
        let Some(at) = self.groups.iter().position(|g| g.id == id) else { return false };
        let gone = self.groups.remove(at);
        for g in &mut self.groups {
            if g.parent == Some(id) {
                g.parent = gone.parent;
            }
        }
        if let Some(parent) = gone.parent.and_then(|p| self.groups.iter_mut().find(|g| g.id == p)) {
            parent.members.extend(gone.members);
        }
        self.prune_groups();
        true
    }

    /// Put parts directly into a group, out of whatever group they were in.
    /// Returns how many joined.
    pub fn add_to_group(&mut self, id: GroupId, parts: &[PartInstanceId]) -> usize {
        if self.group(id).is_none() {
            return 0;
        }
        let mut joining: Vec<PartInstanceId> = Vec::new();
        for p in parts {
            if self.get(*p).is_some() && self.group_of(*p) != Some(id) && !joining.contains(p) {
                joining.push(*p);
            }
        }
        for g in &mut self.groups {
            g.members.retain(|p| !joining.contains(p));
        }
        if let Some(g) = self.groups.iter_mut().find(|g| g.id == id) {
            g.members.extend(joining.iter().copied());
        }
        self.prune_groups();
        joining.len()
    }

    /// Take parts out of every group. Returns how many were in one.
    pub fn remove_from_groups(&mut self, parts: &[PartInstanceId]) -> usize {
        let mut n = 0;
        for g in &mut self.groups {
            let before = g.members.len();
            g.members.retain(|p| !parts.contains(p));
            n += before - g.members.len();
        }
        self.prune_groups();
        n
    }

    /// The groups as they would be once `gone` are deleted: those parts
    /// dropped, and any group left holding nothing dropped with them.
    pub fn groups_without(&self, gone: &std::collections::HashSet<PartInstanceId>) -> Vec<Group> {
        let mut groups = self.groups.clone();
        for g in &mut groups {
            g.members.retain(|p| !gone.contains(p));
        }
        prune_empty(&mut groups);
        groups
    }

    /// Forget parts that are no longer in the model, and groups that hold
    /// nothing. A group goes away with its last part.
    pub fn prune_groups(&mut self) {
        let present: std::collections::HashSet<PartInstanceId> =
            self.instances.iter().map(|i| i.id).collect();
        for g in &mut self.groups {
            g.members.retain(|p| present.contains(p));
        }
        prune_empty(&mut self.groups);
    }

    // -- steps --------------------------------------------------------------

    /// The steps, in build order.
    pub fn steps(&self) -> &[Step] {
        &self.steps
    }

    pub fn step(&self, id: StepId) -> Option<&Step> {
        self.steps.iter().find(|s| s.id == id)
    }

    /// Where a step sits in the build order.
    pub fn step_index(&self, id: StepId) -> Option<usize> {
        self.steps.iter().position(|s| s.id == id)
    }

    pub fn first_step(&self) -> StepId {
        self.steps[0].id
    }

    pub fn last_step(&self) -> StepId {
        self.steps[self.steps.len() - 1].id
    }

    /// Append a step to the end of the build.
    pub fn add_step(&mut self, name: impl Into<String>) -> StepId {
        let id = StepId(self.next_step);
        self.next_step += 1;
        self.steps.push(Step { id, name: name.into(), note: String::new(), camera: None });
        id
    }

    /// Replace the whole step list, for loading a project.
    ///
    /// An empty list is refused: a model with no steps has nowhere to put a
    /// part, and every other method here relies on that not happening.
    pub fn set_steps(&mut self, steps: Vec<Step>) -> bool {
        if steps.is_empty() {
            return false;
        }
        self.next_step = steps.iter().map(|s| s.id.0 + 1).max().unwrap_or(1).max(self.next_step);
        self.steps = steps;
        true
    }

    pub fn rename_step(&mut self, id: StepId, name: impl Into<String>) {
        if let Some(step) = self.steps.iter_mut().find(|s| s.id == id) {
            step.name = name.into();
        }
    }

    pub fn set_step_note(&mut self, id: StepId, note: impl Into<String>) {
        if let Some(step) = self.steps.iter_mut().find(|s| s.id == id) {
            step.note = note.into();
        }
    }

    pub fn set_step_camera(&mut self, id: StepId, camera: Option<[f32; 6]>) {
        if let Some(step) = self.steps.iter_mut().find(|s| s.id == id) {
            step.camera = camera;
        }
    }

    /// Remove a step, moving its parts into its neighbour.
    ///
    /// Deleting a step never deletes parts — a step is a grouping, and losing
    /// work to a mis-click on a list is not a trade a builder would take. The
    /// last remaining step cannot be removed, because every part needs a step.
    pub fn remove_step(&mut self, id: StepId) -> bool {
        if self.steps.len() < 2 {
            return false;
        }
        let Some(index) = self.step_index(id) else { return false };
        // Parts fall back to the step before, or to the one after when the
        // first step is the one going.
        let heir = if index == 0 { self.steps[1].id } else { self.steps[index - 1].id };
        for inst in self.instances.iter_mut().filter(|i| i.step == id) {
            inst.step = heir;
        }
        self.steps.remove(index);
        true
    }

    /// Put a step back at a given place in the build order.
    ///
    /// The one primitive undo needs that building does not: `add_step`
    /// appends and mints an id, `set_steps` replaces the lot, and neither can
    /// return a particular step to a particular index.
    pub fn insert_step_at(&mut self, step: Step, index: usize) -> bool {
        if self.steps.iter().any(|s| s.id == step.id) {
            return false;
        }
        let index = index.min(self.steps.len());
        self.next_step = self.next_step.max(step.id.0 + 1);
        self.steps.insert(index, step);
        true
    }

    /// Move a step to another place in the build order.
    pub fn move_step(&mut self, id: StepId, to: usize) -> bool {
        let Some(from) = self.step_index(id) else { return false };
        let to = to.min(self.steps.len() - 1);
        if from == to {
            return false;
        }
        let step = self.steps.remove(from);
        self.steps.insert(to, step);
        true
    }

    /// Put a part in a step. Unknown steps are refused rather than created.
    pub fn set_part_step(&mut self, id: PartInstanceId, step: StepId) -> bool {
        if self.step(step).is_none() {
            return false;
        }
        match self.instances.iter_mut().find(|i| i.id == id) {
            Some(inst) => {
                inst.step = step;
                true
            }
            None => false,
        }
    }

    pub fn parts_in_step(&self, step: StepId) -> impl Iterator<Item = &PartInstance> {
        self.instances.iter().filter(move |i| i.step == step)
    }

    /// Every part that has appeared by the end of the step at `index`.
    pub fn parts_through(&self, index: usize) -> impl Iterator<Item = &PartInstance> {
        let order: HashMap<StepId, usize> =
            self.steps.iter().enumerate().map(|(i, s)| (s.id, i)).collect();
        self.instances
            .iter()
            .filter(move |i| order.get(&i.step).is_some_and(|position| *position <= index))
    }

    /// Where a part sits in the build order — `None` if its step is gone.
    pub fn part_step_index(&self, inst: &PartInstance) -> Option<usize> {
        self.step_index(inst.step)
    }

    /// Reserve a fresh id. Ids are never recycled (see the type docs).
    /// The next part id this model would hand out.
    ///
    /// Saved with the document, and that is not a nicety. `insert` only keeps
    /// the counter ahead of parts that are *present*, so a model where part
    /// 400 was deleted before saving would reissue 400 after a reload — and
    /// anything outside the file still naming the old 400 would then be
    /// quietly pointing at a different brick. **A never-reused id has to be
    /// durable to mean anything.**
    pub fn next_instance_id(&self) -> u64 {
        self.next_id
    }

    /// Restore the allocator's high-water mark. Never lowers it.
    pub fn set_next_instance_id(&mut self, next: u64) {
        self.next_id = self.next_id.max(next);
    }

    /// The next step id, for the same reason.
    pub fn next_step_id(&self) -> u32 {
        self.next_step
    }

    pub fn set_next_step_id(&mut self, next: u32) {
        self.next_step = self.next_step.max(next);
    }

    /// A fresh id: the next above every one issued so far.
    ///
    /// **The top of the range is reached only by a file that put a part
    /// there** — counting up from zero never gets near it. The counter then
    /// sticks at `u64::MAX` rather than overflowing, and once that is taken
    /// the lowest id not in use is given out instead: an id reused from a
    /// hand-made file is a smaller wrong than a panic or two parts sharing one.
    pub fn allocate_id(&mut self) -> PartInstanceId {
        let id = PartInstanceId(self.next_id);
        if id.0 == u64::MAX && self.get(id).is_some() {
            let mut used: Vec<u64> = self.instances.iter().map(|i| i.id.0).collect();
            used.sort_unstable();
            let free = used.iter().enumerate().find(|&(n, &u)| n as u64 != u).map_or(used.len() as u64, |(n, _)| n as u64);
            return PartInstanceId(free);
        }
        self.next_id = self.next_id.saturating_add(1);
        id
    }

    pub fn len(&self) -> usize {
        self.instances.len()
    }

    pub fn is_empty(&self) -> bool {
        self.instances.is_empty()
    }

    pub fn iter(&self) -> impl Iterator<Item = &PartInstance> {
        self.instances.iter()
    }

    /// Every part, in the order [`Model::iter`] gives them — for an index
    /// that remembers a part by where it is rather than by searching for it.
    pub fn as_slice(&self) -> &[PartInstance] {
        &self.instances
    }

    pub fn get(&self, id: PartInstanceId) -> Option<&PartInstance> {
        let slots = self.slots.get_or_init(|| {
            let mut slots = HashMap::with_capacity(self.instances.len());
            for (at, inst) in self.instances.iter().enumerate() {
                // The first of two parts with one id, as a search would find.
                slots.entry(inst.id).or_insert(at);
            }
            slots
        });
        match slots.get(&id) {
            Some(&at) if self.instances.get(at).is_some_and(|i| i.id == id) => Some(&self.instances[at]),
            // An id changed through `get_mut`, which nothing does: look.
            Some(_) => self.instances.iter().find(|i| i.id == id),
            None => None,
        }
    }

    pub fn get_mut(&mut self, id: PartInstanceId) -> Option<&mut PartInstance> {
        self.instances.iter_mut().find(|i| i.id == id)
    }

    pub fn insert(&mut self, inst: PartInstance) {
        // Keep `next_id` ahead of anything re-inserted by undo or by a load.
        // Saturating: a part at `u64::MAX` has no id after it (see
        // `allocate_id`), and `+ 1` there was a panic on load.
        self.next_id = self.next_id.max(inst.id.0.saturating_add(1));
        if let Some(slots) = self.slots.get_mut() {
            slots.entry(inst.id).or_insert(self.instances.len());
        }
        self.instances.push(inst);
    }

    pub fn remove(&mut self, id: PartInstanceId) -> Option<PartInstance> {
        let idx = self.instances.iter().position(|i| i.id == id)?;
        self.slots = std::sync::OnceLock::new();
        Some(self.instances.remove(idx))
    }

    // -- weights -------------------------------------------------------------

    /// The weight the builder set for a part definition, in grams, when they
    /// set one. Every instance of the part weighs this instead of the
    /// catalog's figure.
    pub fn weight_override(&self, part: PartId) -> Option<f32> {
        self.weights.get(&part).copied()
    }

    /// Every weight the builder set, by part definition.
    pub fn weight_overrides(&self) -> &std::collections::BTreeMap<PartId, f32> {
        &self.weights
    }

    /// Set a part definition's weight, or with `None` go back to the
    /// catalog's. A weight that is not a positive, finite number of grams is
    /// not a weight, and is refused: the return says whether it was kept.
    pub fn set_weight_override(&mut self, part: PartId, grams: Option<f32>) -> bool {
        match grams {
            Some(g) if is_weight(g) => {
                self.weights.insert(part, g);
                true
            }
            Some(_) => false,
            None => {
                self.weights.remove(&part);
                true
            }
        }
    }

    /// Replace every weight the builder set at once, dropping any that is not
    /// a weight. For a load, and for a model cut down from another.
    pub fn set_weight_overrides(&mut self, weights: std::collections::BTreeMap<PartId, f32>) {
        self.weights = weights.into_iter().filter(|(_, g)| is_weight(*g)).collect();
    }

    /// Empty the model, keeping one step to build into.
    /// Empty, as a new model is: no parts, one step, no assemblies but the
    /// model itself. Part ids keep counting, so nothing that remembered an
    /// old id can mistake a new part for it.
    // -- locks --------------------------------------------------------------

    pub fn locks(&self) -> &Locks {
        &self.locks
    }

    /// Replace the whole set. A lock on something the model does not have
    /// is kept: undoing a delete brings the part back under its own id.
    pub fn set_locks(&mut self, locks: Locks) {
        self.locks = locks;
    }

    /// Whether this submodel, or one it sits inside, is locked.
    pub fn submodel_locked(&self, id: SubmodelId) -> bool {
        self.locks.submodels.iter().any(|l| self.submodel_contains(*l, id))
    }

    /// Whether a part may not be edited: locked itself, or in a locked
    /// submodel. A part the model does not have is not locked.
    pub fn is_locked(&self, id: PartInstanceId) -> bool {
        let Some(inst) = self.get(id) else { return false };
        self.locks.parts.contains(&id) || (!self.locks.submodels.is_empty() && self.submodel_locked(inst.submodel))
    }

    /// The parts among `ids` that may not be edited, in the order given.
    pub fn locked_among(&self, ids: impl IntoIterator<Item = PartInstanceId>) -> Vec<PartInstanceId> {
        if self.locks.is_empty() {
            return Vec::new();
        }
        ids.into_iter().filter(|id| self.is_locked(*id)).collect()
    }

    pub fn clear(&mut self) {
        let next_id = self.next_id;
        *self = Self::new();
        self.next_id = next_id;
    }
}

/// What the builder has locked against editing: parts, and whole submodels.
///
/// **A lock is about editing, never about looking.** A locked part can still
/// be clicked, selected and inspected, its connections read, the model
/// analysed and exported with it in. What it cannot be is moved, turned,
/// deleted, repainted or swapped for another part until it is unlocked. A
/// locked submodel locks every part inside it, and inside the submodels
/// inside it.
///
/// Kept beside the parts rather than on them, so the parts' own records stay
/// what every importer and exporter already writes.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Locks {
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub parts: std::collections::BTreeSet<PartInstanceId>,
    #[serde(default, skip_serializing_if = "std::collections::BTreeSet::is_empty")]
    pub submodels: std::collections::BTreeSet<SubmodelId>,
}

impl Locks {
    pub fn is_empty(&self) -> bool {
        self.parts.is_empty() && self.submodels.is_empty()
    }
}

/// Whether a number of grams can be a part's weight: positive and finite.
pub fn is_weight(grams: f32) -> bool {
    grams.is_finite() && grams > 0.0
}

/// Drop every group with no parts in it or in any group inside it. A group
/// whose parent is gone (a malformed file) is left at the top.
fn prune_empty(groups: &mut Vec<Group>) {
    while let Some(at) =
        groups.iter().position(|g| g.members.is_empty() && !groups.iter().any(|c| c.parent == Some(g.id)))
    {
        groups.remove(at);
    }
    let ids: std::collections::HashSet<GroupId> = groups.iter().map(|g| g.id).collect();
    for g in groups.iter_mut() {
        if g.parent.is_some_and(|p| p == g.id || !ids.contains(&p)) {
            g.parent = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grouped_model() -> (Model, Vec<PartInstanceId>) {
        let mut m = Model::new();
        let ids: Vec<_> = (0..5)
            .map(|x| {
                let id = m.allocate_id();
                m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::from_cells(x * 4, 0, 0), Orientation::IDENTITY, StepId::FIRST));
                id
            })
            .collect();
        (m, ids)
    }

    #[test]
    fn a_part_turned_off_the_lattice_is_kept_as_it_is_and_saved_and_read_back() {
        // A pneumatic valve's axle at 30 degrees turned onto a cross: a
        // rotation about X by 30 degrees is not among the 24.
        let (s, c) = (0.5_f32, 0.866_025_4_f32);
        let turned = Transform { cols: [[1.0, 0.0, 0.0], [0.0, c, s], [0.0, -s, c], [12.5, -3.25, 40.0]] };
        let placement = Placement::from_transform(turned);
        assert!(placement.is_free() && placement.is_off_lattice());
        assert_eq!(placement.transform(), turned);
        // A lattice rotation off the grid by a fraction is free, and is not
        // turned off the lattice.
        let shifted = Placement::from_transform(Transform::from_grid(Pos::new(0, 0, 0), Orientation::ALL[5]).translated(glam::Vec3::new(0.375, 0.0, 0.0)));
        assert!(shifted.is_free() && !shifted.is_off_lattice());
        assert!(!Placement::Grid { pos: Pos::new(1, 2, 3), orient: Orientation::ALL[7] }.is_off_lattice());
        // In a model, through the file.
        let mut m = Model::new();
        let id = m.allocate_id();
        let mut inst = PartInstance::on_grid(id, PartId(3), 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST);
        inst.placement = placement;
        m.insert(inst);
        let text = serde_json::to_string(&m).expect("saved");
        let back: Model = serde_json::from_str(&text).expect("read back");
        assert_eq!(back.get(id).map(|i| i.placement), Some(placement));
        assert!(back.get(id).is_some_and(|i| i.placement.is_off_lattice()));
    }

    #[test]
    fn a_part_is_found_by_its_id_through_inserts_removals_and_copies() {
        // Looked up thousands of times a hover, by an index that is kept
        // up to date and not saved: every answer is the search's.
        let (mut m, ids) = grouped_model();
        let by_search = |m: &Model, id: PartInstanceId| m.iter().find(|i| i.id == id).map(|i| i.id);
        for id in &ids {
            assert_eq!(m.get(*id).map(|i| i.id), by_search(&m, *id));
        }
        // An insert after the index was built.
        let late = m.allocate_id();
        m.insert(PartInstance::on_grid(late, PartId(0), 4, Pos::from_cells(40, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        assert_eq!(m.get(late).map(|i| i.id), Some(late));
        // A removal moves every part after it.
        assert!(m.remove(ids[1]).is_some());
        assert!(m.get(ids[1]).is_none());
        for id in ids.iter().skip(2).chain([&ids[0], &late]) {
            assert_eq!(m.get(*id).map(|i| i.id), Some(*id), "{id:?} after a removal");
        }
        // A copy, and a model read back from a file, have their own.
        let copy = m.clone();
        m.remove(ids[0]);
        assert!(copy.get(ids[0]).is_some() && m.get(ids[0]).is_none());
        let saved = serde_json::to_string(&copy).expect("saves");
        let read: Model = serde_json::from_str(&saved).expect("reads");
        for id in ids.iter().skip(2).chain([&ids[0], &late]) {
            assert_eq!(read.get(*id).map(|i| i.id), Some(*id));
        }
        assert!(read.get(PartInstanceId(u64::MAX)).is_none());
    }

    #[test]
    fn a_submodel_moves_inside_another_but_never_inside_itself() {
        let mut m = Model::new();
        let wing = m.add_submodel("Wing", None);
        let flap = m.add_submodel("Flap", Some(wing));
        let body = m.add_submodel("Body", None);

        // Into another, and back out to the model.
        assert_eq!(m.set_submodel_parent(wing, body), Ok(()));
        assert_eq!(m.submodel(wing).and_then(|s| s.parent), Some(body));
        assert!(m.submodel_contains(body, flap), "what is inside goes with it");
        assert_eq!(m.set_submodel_parent(wing, SubmodelId::ROOT), Ok(()));

        // A loop is refused, whether direct or through a child.
        assert_eq!(m.set_submodel_parent(wing, wing), Err(ReparentError::Cycle));
        assert_eq!(m.set_submodel_parent(wing, flap), Err(ReparentError::Cycle));
        assert_eq!(m.submodel(wing).and_then(|s| s.parent), Some(SubmodelId::ROOT), "left as it was");
        assert_eq!(m.set_submodel_parent(SubmodelId::ROOT, body), Err(ReparentError::Root));
        assert_eq!(m.set_submodel_parent(wing, SubmodelId(99)), Err(ReparentError::Missing));
    }

    #[test]
    fn nothing_moves_into_or_out_of_a_linked_instance() {
        let mut m = Model::new();
        let wing = m.add_submodel("Wing", None);
        let flap = m.add_submodel("Flap", Some(wing));
        let loose = m.add_submodel("Loose", None);
        m.set_submodel_link(wing, Some(Link { group: LinkId(0), frame: Transform::IDENTITY }));
        assert_eq!(m.can_reparent(loose, wing), Err(ReparentError::Linked));
        assert_eq!(m.can_reparent(flap, SubmodelId::ROOT), Err(ReparentError::Linked));
        // The instance itself goes anywhere outside a link.
        assert_eq!(m.can_reparent(wing, loose), Ok(()));
    }

    #[test]
    fn a_parent_chain_that_never_reaches_the_model_is_cut() {
        let mut m = Model::new();
        let a = m.add_submodel("A", None);
        let b = m.add_submodel("B", Some(a));
        let c = m.add_submodel("C", None);
        let d = m.add_submodel("D", Some(c));
        // What a hand-edited file can say: A inside B inside A, and D inside
        // a submodel that is not there.
        let mut subs = m.submodels().to_vec();
        subs.iter_mut().find(|s| s.id == a).unwrap().parent = Some(b);
        subs.iter_mut().find(|s| s.id == d).unwrap().parent = Some(SubmodelId(77));
        m.set_submodels(subs);

        // Cutting the loop once opens it: A goes to the model and B, still
        // inside A, reaches it through A.
        let fixed = m.break_submodel_cycles();
        assert_eq!(fixed, vec![a, d], "the first of the loop, and the orphan");
        assert_eq!(m.submodel(b).and_then(|s| s.parent), Some(a));
        assert!(m.submodels().iter().all(|s| s.id == SubmodelId::ROOT || m.submodel_contains(SubmodelId::ROOT, s.id)));
        assert_eq!(m.submodel(c).and_then(|s| s.parent), Some(SubmodelId::ROOT), "a sound one is left alone");
        assert!(m.break_submodel_cycles().is_empty(), "and once is enough");
    }

    #[test]
    fn a_group_is_made_from_parts_and_changes_nothing_about_them() {
        let (mut m, ids) = grouped_model();
        let before: Vec<PartInstance> = m.iter().cloned().collect();
        let g = m.create_group("Hips", &ids[..2]).expect("made");
        assert_eq!(m.group(g).map(|g| g.name.as_str()), Some("Hips"));
        assert_eq!(m.group(g).map(|g| g.submodel), Some(SubmodelId::ROOT));
        assert_eq!(m.group_parts(g), ids[..2].to_vec());
        assert_eq!(m.group_of(ids[0]), Some(g));
        assert_eq!(m.group_of(ids[3]), None);
        assert_eq!(m.iter().cloned().collect::<Vec<_>>(), before, "no transform or owner moved");
        assert!(m.create_group("Nothing", &[PartInstanceId(999)]).is_none());
    }

    #[test]
    fn a_group_sits_in_the_submodel_that_holds_all_its_parts() {
        let (mut m, ids) = grouped_model();
        let body = m.add_submodel("Body", None);
        let chest = m.add_submodel("Chest", Some(body));
        let arm = m.add_submodel("Arm", Some(body));
        m.set_part_submodel(&ids[..1], chest);
        m.set_part_submodel(&ids[1..2], arm);
        let g = m.create_group("Front", &ids[..2]).unwrap();
        assert_eq!(m.group(g).unwrap().submodel, body);
    }

    #[test]
    fn grouping_groups_nests_them_and_a_click_finds_the_innermost() {
        let (mut m, ids) = grouped_model();
        let left = m.create_group("Left", &ids[..2]).unwrap();
        let right = m.create_group("Right", &ids[2..4]).unwrap();
        let both = m.create_group("Legs", &ids[..4]).unwrap();
        assert_eq!(m.group(left).unwrap().parent, Some(both));
        assert_eq!(m.group(right).unwrap().parent, Some(both));
        assert!(m.group(both).unwrap().members.is_empty(), "the parts stay in their own groups");
        assert_eq!(m.group_parts(both).len(), 4);
        assert_eq!(m.innermost_group_parts(ids[0]), ids[..2].to_vec());
        assert_eq!(m.innermost_group_parts(ids[4]), vec![ids[4]], "an ungrouped part is itself");

        // A part of a group grouped again goes one level deeper.
        let foot = m.create_group("Foot", &ids[..1]).unwrap();
        assert_eq!(m.group(foot).unwrap().parent, Some(left));
        assert_eq!(m.innermost_group_parts(ids[0]), vec![ids[0]]);
    }

    #[test]
    fn ungrouping_hands_everything_to_the_group_above() {
        let (mut m, ids) = grouped_model();
        let left = m.create_group("Left", &ids[..2]).unwrap();
        let legs = m.create_group("Legs", &ids[..3]).unwrap();
        assert!(m.ungroup(left));
        assert!(m.group(left).is_none());
        assert_eq!(m.group_of(ids[0]), Some(legs));
        assert!(m.ungroup(legs));
        assert!(m.groups().is_empty());
        assert_eq!(m.len(), 5, "ungrouping deletes no part");
        assert!(!m.ungroup(legs), "twice is nothing");
    }

    #[test]
    fn a_deleted_part_leaves_its_group_and_an_empty_group_goes() {
        let (mut m, ids) = grouped_model();
        let g = m.create_group("Pair", &ids[..2]).unwrap();
        m.remove(ids[0]);
        m.prune_groups();
        assert_eq!(m.group(g).unwrap().members, vec![ids[1]]);
        let gone: std::collections::HashSet<_> = [ids[1]].into();
        assert!(m.groups_without(&gone).is_empty(), "the last part takes the group with it");
        m.remove(ids[1]);
        m.prune_groups();
        assert!(m.groups().is_empty());
    }

    #[test]
    fn members_join_and_leave() {
        let (mut m, ids) = grouped_model();
        let a = m.create_group("A", &ids[..2]).unwrap();
        let b = m.create_group("B", &ids[2..3]).unwrap();
        assert_eq!(m.add_to_group(a, &ids[2..4]), 2);
        assert_eq!(m.group_of(ids[2]), Some(a));
        assert!(m.group(b).is_none(), "B lost its only part");
        assert_eq!(m.remove_from_groups(&ids[..1]), 1);
        assert_eq!(m.group_parts(a), vec![ids[1], ids[2], ids[3]]);
        assert!(m.rename_group(a, "Arm"));
        assert_eq!(m.group(a).unwrap().name, "Arm");
    }

    #[test]
    fn group_ids_are_never_reused() {
        let (mut m, ids) = grouped_model();
        let a = m.create_group("A", &ids[..1]).unwrap();
        let saved = m.groups().to_vec();
        m.ungroup(a);
        m.set_groups(Vec::new());
        let b = m.create_group("B", &ids[..1]).unwrap();
        assert_ne!(a, b);
        m.set_groups(saved);
        assert!(m.create_group("C", &ids[1..2]).unwrap().0 > b.0);
    }

    #[test]
    fn clearing_forgets_assemblies_and_steps_but_not_ids() {
        let mut m = Model::new();
        let sub = m.allocate_submodel_id();
        m.insert_submodel(Submodel { id: sub, name: "Arm".into(), parent: Some(SubmodelId::ROOT), link: None });
        m.add_step("Two");
        let id = m.allocate_id();
        m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        m.clear();
        assert!(m.is_empty());
        assert_eq!(m.submodels().len(), 1, "only the model itself");
        assert_eq!(m.steps().len(), 1);
        assert!(m.allocate_id() > id, "ids are not handed out twice");
    }

    const BRICK_2X4: GridSize = GridSize::new(4, 3, 2);

    fn inst(pos: Pos, orient: Orientation) -> PartInstance {
        PartInstance::on_grid(PartInstanceId(0), PartId(0), 4, pos, orient, StepId::FIRST)
    }

    #[test]
    fn quarter_turn_swaps_footprint() {
        assert_eq!(BRICK_2X4.rotated(Rotation::Deg90), GridSize::new(2, 3, 4));
        assert_eq!(BRICK_2X4.rotated(Rotation::Deg180), BRICK_2X4);
    }

    #[test]
    fn a_cell_footprint_becomes_an_ldu_box() {
        let e = BRICK_2X4.extent();
        assert_eq!(e, Extent::new(80, 24, 40));
        assert_eq!(e.local_min(), Pos::new(-40, 0, -20));
        assert_eq!(e.local_max(), Pos::new(40, 24, 20));
    }

    #[test]
    fn a_quarter_turn_exchanges_width_and_depth() {
        let e = BRICK_2X4.extent();
        let (min, max) = e.rotated(Orientation::from_yaw(Rotation::Deg90));
        assert_eq!(max - min, Pos::new(40, 24, 80), "80 x 40 in plan becomes 40 x 80");
    }

    #[test]
    fn a_brick_on_its_side_is_taller_than_it_is_wide() {
        // The case the cell grid could not hold: 20 x 24 x 20 laid over is
        // 20 x 20 x 24, a whole number of neither studs nor plates.
        let one = GridSize::new(1, 3, 1).extent();
        assert_eq!(one, Extent::new(20, 24, 20));
        let on_side = Orientation::ALL
            .into_iter()
            .find(|o| o.up() == glam::IVec3::Z)
            .expect("some rotation lays a part on its side");
        let (min, max) = one.rotated(on_side);
        assert_eq!(max - min, Pos::new(20, 20, 24));
    }

    #[test]
    fn the_box_follows_the_position() {
        let i = inst(Pos::from_cells(1, 2, 3), Orientation::IDENTITY);
        let (min, max) = i.bounds(BRICK_2X4.extent());
        assert_eq!(min, Pos::new(20 - 40, 16, 60 - 20));
        assert_eq!(max, Pos::new(20 + 40, 16 + 24, 60 + 20));
        let b = i.aabb(BRICK_2X4.extent());
        assert_eq!(b.min, [-20.0, 16.0, 40.0]);
    }

    #[test]
    fn the_model_matrix_puts_the_part_where_the_position_says() {
        let i = inst(Pos::new(40, 0, 20), Orientation::IDENTITY);
        let m = i.model_matrix(BRICK_2X4.extent());
        assert_eq!([m[12], m[13], m[14]], [40.0, 0.0, 20.0]);
    }

    #[test]
    fn the_broad_phase_covers_the_box_and_no_more() {
        let i = inst(Pos::new(0, 0, 0), Orientation::IDENTITY);
        // 80 x 24 x 40 LDU is 4 x 3 x 2 cells, wherever it sits.
        assert_eq!(i.cells(BRICK_2X4.extent()).count(), 4 * 3 * 2);
    }

    #[test]
    fn snapping_rounds_to_the_nearest_lattice_point_either_side_of_zero() {
        let pitch = Pos::new(20, 8, 20);
        assert_eq!(Pos::new(9, 3, -9).snapped(pitch), Pos::new(0, 0, 0));
        assert_eq!(Pos::new(11, 5, -11).snapped(pitch), Pos::new(20, 8, -20));
        // The classic bug: truncation towards zero makes -11 round to 0.
        assert_eq!(Pos::new(-31, -13, 0).snapped(pitch), Pos::new(-40, -16, 0));
    }

    #[test]
    fn ids_are_never_reused() {
        let mut m = Model::new();
        let a = m.allocate_id();
        let b = m.allocate_id();
        m.insert(inst(Pos::default(), Orientation::IDENTITY));
        m.remove(PartInstanceId(0));
        assert_ne!(a, b);
        assert_eq!(m.allocate_id(), PartInstanceId(2));
    }

    #[test]
    fn a_part_at_the_top_of_the_range_neither_panics_nor_shares_an_id() {
        let mut m = Model::new();
        for id in [u64::MAX - 1, u64::MAX, 0] {
            let mut part = inst(Pos::default(), Orientation::IDENTITY);
            part.id = PartInstanceId(id);
            m.insert(part);
        }
        assert_eq!(m.next_instance_id(), u64::MAX, "stuck at the top, not wrapped to zero");
        let fresh = m.allocate_id();
        assert_eq!(fresh, PartInstanceId(1), "the lowest id not in use");
        assert!(m.get(fresh).is_none());
    }
}

#[cfg(test)]
mod step_tests {
    use super::*;

    fn orientation() -> Orientation {
        Orientation::IDENTITY
    }

    fn model_with_parts(count: usize) -> Model {
        let mut m = Model::new();
        for _ in 0..count {
            let id = m.allocate_id();
            let step = m.first_step();
            m.insert(PartInstance::on_grid(id, PartId(0), 4, Pos::default(), orientation(), step));
        }
        m
    }

    #[test]
    fn a_model_always_has_somewhere_to_put_a_part() {
        let m = Model::new();
        assert_eq!(m.steps().len(), 1);
        assert_eq!(m.steps()[0].name, "Step 1");
        assert_eq!(m.first_step(), StepId::FIRST);
    }

    #[test]
    fn steps_keep_the_order_they_are_given() {
        let mut m = Model::new();
        let torso = m.add_step("Torso");
        let arm = m.add_step("Left arm");
        let names: Vec<&str> = m.steps().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Step 1", "Torso", "Left arm"]);
        assert_eq!(m.step_index(arm), Some(2));

        // Reordering moves the step, not its contents.
        assert!(m.move_step(arm, 1));
        let names: Vec<&str> = m.steps().iter().map(|s| s.name.as_str()).collect();
        assert_eq!(names, ["Step 1", "Left arm", "Torso"]);
        assert_eq!(m.step_index(torso), Some(2));
    }

    #[test]
    fn deleting_a_step_keeps_its_parts() {
        let mut m = model_with_parts(2);
        let torso = m.add_step("Torso");
        let id = m.iter().next().unwrap().id;
        assert!(m.set_part_step(id, torso));

        assert!(m.remove_step(torso));
        assert_eq!(m.len(), 2, "a step is a grouping, not a container that owns parts");
        // The orphan falls back to the step before it.
        assert_eq!(m.get(id).unwrap().step, m.first_step());
    }

    #[test]
    fn deleting_the_first_step_hands_its_parts_forward() {
        let mut m = model_with_parts(1);
        let second = m.add_step("Torso");
        let first = m.first_step();
        assert!(m.remove_step(first));
        assert_eq!(m.iter().next().unwrap().step, second);
    }

    #[test]
    fn the_last_step_cannot_be_removed() {
        let mut m = model_with_parts(1);
        assert!(!m.remove_step(m.first_step()), "every part needs a step to be in");
        assert_eq!(m.steps().len(), 1);
    }

    #[test]
    fn parts_through_a_step_is_everything_built_so_far() {
        let mut m = model_with_parts(3);
        let torso = m.add_step("Torso");
        let arm = m.add_step("Arm");
        let ids: Vec<PartInstanceId> = m.iter().map(|i| i.id).collect();
        m.set_part_step(ids[1], torso);
        m.set_part_step(ids[2], arm);

        assert_eq!(m.parts_through(0).count(), 1);
        assert_eq!(m.parts_through(1).count(), 2);
        assert_eq!(m.parts_through(2).count(), 3);
        // Reordering the steps reorders what "so far" means.
        m.move_step(arm, 1);
        let through_one: Vec<PartInstanceId> = m.parts_through(1).map(|i| i.id).collect();
        assert_eq!(through_one, vec![ids[0], ids[2]]);
    }

    #[test]
    fn a_part_cannot_be_put_in_a_step_that_does_not_exist() {
        let mut m = model_with_parts(1);
        let id = m.iter().next().unwrap().id;
        assert!(!m.set_part_step(id, StepId(99)), "a dangling step id would hide the part");
        assert_eq!(m.get(id).unwrap().step, m.first_step());
    }

    #[test]
    fn step_ids_are_never_reused() {
        let mut m = Model::new();
        let a = m.add_step("A");
        m.remove_step(a);
        let b = m.add_step("B");
        assert_ne!(a, b, "a recycled id would move parts into the wrong step on undo");
    }

    #[test]
    fn clearing_leaves_one_empty_step() {
        let mut m = model_with_parts(2);
        m.add_step("Torso");
        m.clear();
        assert!(m.is_empty());
        assert_eq!(m.steps().len(), 1);
    }
}

#[cfg(test)]
mod placement_tests {
    use super::*;

    const BRICK: GridSize = GridSize::new(4, 3, 2);

    fn free(t: Transform) -> PartInstance {
        PartInstance {
            id: PartInstanceId(0),
            part: PartId(0),
            color: 4,
            placement: Placement::Free(t),
            step: StepId::FIRST,
            submodel: SubmodelId::ROOT,
            hidden: false,
            slot: None,
        }
    }

    #[test]
    fn a_grid_placement_and_the_same_transform_agree() {
        let pos = Pos::new(40, 24, 20);
        let orient = Orientation::from_yaw(Rotation::Deg90);
        let on_grid = PartInstance::on_grid(
            PartInstanceId(0),
            PartId(0),
            4,
            pos,
            orient,
            StepId::FIRST,
        );
        let as_free = free(Transform::from_grid(pos, orient));

        assert_eq!(on_grid.model_matrix(BRICK.extent()), as_free.model_matrix(BRICK.extent()));
        assert_eq!(on_grid.origin(), as_free.origin());
        // And the boxes agree, because the corners land on whole LDU.
        assert_eq!(on_grid.bounds(BRICK.extent()), as_free.bounds(BRICK.extent()));
    }

    #[test]
    fn a_free_part_keeps_its_grid_answer_to_itself() {
        let t = Transform::from_grid(Pos::new(1, 2, 3), Orientation::IDENTITY);
        assert!(free(t).grid().is_none(), "a free part is not on the grid");
        assert!(free(t).placement.is_free());
    }

    #[test]
    fn a_turned_part_gets_the_box_of_its_corners() {
        // Forty-five degrees about Y: an 80 x 40 footprint sweeps a square
        // about 85 LDU across, which is what the corners say and what a
        // rotated footprint really needs.
        let (sin, cos) = std::f32::consts::FRAC_PI_4.sin_cos();
        let t = Transform {
            cols: [[cos, 0.0, -sin], [0.0, 1.0, 0.0], [sin, 0.0, cos], [0.0, 0.0, 0.0]],
        };
        let b = free(t).aabb(BRICK.extent());
        let width = b.max[0] - b.min[0];
        assert!((width - 84.85).abs() < 0.1, "got {width}");
        assert_eq!(b.min[1], 0.0, "the underside is still the underside");
    }

    #[test]
    fn a_free_box_rounds_outward_never_inward() {
        // Half an LDU off the lattice, which is where an imported model sits.
        let t = Transform {
            cols: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0], [0.5, 0.25, -0.5]],
        };
        let part = free(t);
        let exact = part.aabb(BRICK.extent());
        let (min, max) = part.bounds(BRICK.extent());

        assert!(min.x as f32 <= exact.min[0] && max.x as f32 >= exact.max[0]);
        assert!(min.y as f32 <= exact.min[1] && max.y as f32 >= exact.max[1]);
        // Never more than one LDU of slack on a side: four tenths of a
        // millimetre, which is below anything a builder can see.
        assert!((exact.min[0] - min.x as f32) < 1.0);
        assert!((max.x as f32 - exact.max[0]) < 1.0);
    }

    #[test]
    fn moving_and_turning_a_free_part_do_what_they_say() {
        let t = Transform::from_grid(Pos::new(20, 0, 0), Orientation::IDENTITY);
        assert_eq!(t.translated(glam::Vec3::new(0.0, 8.0, 0.0)).translation().y, 8.0);

        // A quarter turn about Y takes the part's +X axis to -Z.
        let turned = t.rotated(Orientation::from_yaw(Rotation::Deg90));
        let x = glam::Vec3::from(turned.cols[0]);
        assert!((x - glam::Vec3::new(0.0, 0.0, -1.0)).length() < 1e-6, "got {x}");
        assert_eq!(turned.translation(), t.translation(), "turning is about its own origin");
    }

    #[test]
    fn a_weight_must_be_positive_and_finite() {
        let mut m = Model::new();
        let part = PartId(3);
        for bad in [0.0, -1.0, f32::NAN, f32::INFINITY, -0.0] {
            assert!(!m.set_weight_override(part, Some(bad)), "{bad} is not a weight");
        }
        assert_eq!(m.weight_override(part), None);
        assert!(m.set_weight_override(part, Some(2.5)));
        assert_eq!(m.weight_override(part), Some(2.5));
        assert!(!m.set_weight_override(part, Some(0.0)), "a bad weight leaves the good one");
        assert_eq!(m.weight_override(part), Some(2.5));
        assert!(m.set_weight_override(part, None));
        assert_eq!(m.weight_override(part), None);
    }
}
