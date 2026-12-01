//! A model's geometry out of Litor, as files other 3D tools open: GLB
//! (glTF 2.0 binary), STL and OBJ + MTL.
//!
//! [`scene::Scene`] gathers what gets written — each part's triangles once,
//! every copy's placement, every colour — in **one frame for every format:
//! millimetres, Y up, right-handed, the model's front facing +Z**, which is
//! LDraw's frame turned half a turn about X (see [`scene`] for why Litor's
//! own frame, a mirror of LDraw's, needs Z negated on the way out). Then:
//!
//! - [`glb`] writes it as glTF, in metres or millimetres, a node per part
//!   instance or one merged mesh, a material per colour.
//! - [`stl`] writes binary STL in millimetres, Z up for a slicer, the whole
//!   model or a file per colour.
//! - [`obj`] writes OBJ with its MTL in millimetres.
//!
//! [`gltf`] is the binary container both this crate's GLB and litor_pack's
//! web-viewer `model.glb` are written through.
//!
//! The crate knows parts, colours and placements — `litor_parts` and
//! `litor_model` — and nothing of rigs, connections or photographs.

pub mod glb;
pub mod gltf;
pub mod obj;
pub mod plan;
pub mod scene;
pub mod stl;

pub use glb::{Grouping, Units};
pub use plan::{File, Format, Tally, files};
pub use scene::{MM_PER_LDU, Scene};
