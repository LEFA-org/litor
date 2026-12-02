//! The connection engine — v0.2 §7.2 and checklist §4.
//!
//! What the editor has today is a grid: parts stack if their boxes line up.
//! That is enough for bricks and plates and nothing else. This crate works from
//! the connectors a part actually declares, so a pin goes into a pin hole and
//! an axle slides through a beam.

pub mod engine;
mod free;
pub mod index;
pub mod mating;
pub mod technic;

pub use engine::{AIM_LDU, Allowed, LocalSocket, Params, Snap, candidates, candidates_through, solve};
pub use index::{CELL_LDU, Index, Socket};
pub use litor_ldraw::ConnectorKind;
pub use mating::{Freedom, Grip, Mating, compatible, mating};
