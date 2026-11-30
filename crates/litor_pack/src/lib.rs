//! The LEFA Model Package — what a model becomes when it leaves Litor.
//!
//! LEFA is a web app; it does not run Litor's renderer, rigging or ANALYZE. What it needs
//! is the *results* of those engines in a form a browser can load: geometry it
//! can draw and pick, the parts behind every triangle, the rig and the poses,
//! the camera shots, what changed since the last version and the balance
//! figures. This crate is that form, and the one place it is defined. LEFA
//! validates against the JSON Schema generated from these types
//! (`cargo run -p litor_pack --bin litor-pack-schema -- <dir>`), so the two
//! sides cannot drift.
//!
//! A package is a directory (or a ZIP of one):
//!
//! ```text
//! manifest.json      schema version, hashes of every other file, capabilities
//! model.glb          geometry, one mesh per part, instanced (see `format::Glb`)
//! parts.json         every instance with its stable id, part, colour, step
//! connections.json   which instances are joined, and how
//! rig.json           segments and joints               (when the model is rigged)
//! poses.json         saved poses, keyed by joint        (when it has poses)
//! shots.json         camera shots and the guided tour   (when it has shots)
//! revision.json      what changed since the previous version
//! analysis.json      weight, centre of mass, balance, how visible each part is
//!                    — simulation estimates
//! poster.webp        the still the feed shows before anyone opens 3D
//! ```
//!
//! Three rules hold everywhere:
//!
//! * **Millimetres, Y up, right-handed.** LDraw's Y-down LDU are converted
//!   once, by the exporter; nothing downstream sees an LDU.
//! * **Instances are named by their stable id** — Litor's `PartInstanceId`,
//!   which is never reused — written as a *string*, because a JavaScript number
//!   loses integers above 2^53. A comment pinned to a part stores this id, so a
//!   pin follows its part through poses and versions.
//! * **Joints are named by the pair of instances they connect** (`"a:b"`, the
//!   smaller id first). Litor numbers joints afresh on every auto-rig; the two
//!   parts a joint turns between are what survives.

pub mod convert;
pub mod diff;
pub mod format;
pub mod glb;
pub mod visibility;

pub use convert::{Failure, Options, convert};
pub use format::*;
