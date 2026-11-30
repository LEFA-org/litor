//! Choosing a connection: which joint, in which orientation, and how good.
//!
//! The editor's grid placement answers "does this box rest on that box". This
//! answers "does this part's pin go into that part's hole", which is a
//! different question with three parts to it:
//!
//! 1. **Orientation correction** — a pin pointing up cannot enter a hole that
//!    faces sideways, so the part has to be turned first. Only the 24 lattice
//!    rotations are considered, so the answer stays exact.
//! 2. **Candidate scoring** — several joints are usually possible and the
//!    builder means one of them. More connectors seated at once wins, because a
//!    brick landing on eight studs is what was meant, not the one stud nearest
//!    the cursor.
//! 3. **Multi-point** — once a pair is seated, every other pair that lands on a
//!    partner is counted, which is also what makes the result stable: a whole
//!    row of studs is a much stronger signal than any single one.

use glam::Vec3;
use litor_ldraw::{Connector, ConnectorKind};
use litor_model::Orientation;

use crate::index::{Index, Socket};
use crate::mating::{Freedom, Grip, mating};

/// A connector of the part being placed, in the part's own space.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LocalSocket {
    pub kind: ConnectorKind,
    pub pos: Vec3,
    pub axis: Vec3,
}

impl From<Connector> for LocalSocket {
    fn from(c: Connector) -> Self {
        Self { kind: c.kind, pos: c.position, axis: c.axis }
    }
}

/// Which rotations the solver may put the part in.
///
/// Turning the part over to make a joint work is right when the builder asked
/// for a connection and wrong when they have already chosen a rotation and are
/// dropping a brick onto a stack. The caller knows which; the engine should not
/// guess.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Allowed {
    /// Any of the 24 — full orientation correction.
    Any,
    /// Upright only: the four quarter turns the grid editor has always had.
    Upright,
    /// Exactly this one: snap may move the part but never turn it.
    Only(Orientation),
}

impl Allowed {
    fn orientations(self) -> Vec<Orientation> {
        match self {
            Self::Any => Orientation::ALL.to_vec(),
            Self::Upright => {
                Orientation::ALL.into_iter().filter(|o| o.up() == glam::IVec3::Y).collect()
            }
            Self::Only(o) => vec![o],
        }
    }
}

/// Search settings.
#[derive(Debug, Clone, Copy)]
pub struct Params {
    /// Which rotations the part may be put in.
    pub allow: Allowed,
    /// How far from the cursor to look, in LDU. One brick is 20.
    pub radius: f32,
    /// How far two connectors may be apart and still count as one joint.
    pub seat_tolerance: f32,
    /// How closely the axes must line up: 1.0 is exact, and this is a cosine.
    pub axis_tolerance: f32,
}

impl Default for Params {
    fn default() -> Self {
        // Three studs of reach, a tenth of a stud of slop. LDraw geometry is
        // exact, so the tolerance is for float error, not for guessing.
        Self { allow: Allowed::Any, radius: 60.0, seat_tolerance: 2.0, axis_tolerance: 0.99 }
    }
}

/// A proposed placement of the moving part.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Snap {
    pub orientation: Orientation,
    /// Where the part's own origin goes, in world LDU.
    pub translation: Vec3,
    /// The pair that was seated first: a local connector and one in the index.
    pub primary: (usize, u32),
    /// How many pairs are seated in total, the primary included.
    pub joints: usize,
    pub freedom: Freedom,
    pub grip: Grip,
    pub score: f32,
}

/// Whether two connectors can be seated against each other.
///
/// A male connector points out of its part and a female one points out of
/// hers, so a seated pair points *at* each other: the dot product is -1. A
/// hole is a line rather than a direction, and then either sign will do.
fn axes_meet(a: &LocalSocket, a_axis: Vec3, b: &Socket, tolerance: f32) -> bool {
    let dot = a_axis.dot(b.axis);
    if a.kind.axis_is_directional() && b.kind.axis_is_directional() {
        dot <= -tolerance
    } else {
        dot.abs() >= tolerance
    }
}

/// Every lattice rotation that turns `local` into `target`, best first.
///
/// The checklist calls this orientation correction. There are always four —
/// the rolls about the shared axis — and they are returned in table order so
/// the same input gives the same answer twice running.
pub fn orientations_aligning(local: Vec3, target: Vec3) -> Vec<Orientation> {
    let local = local.normalize_or(Vec3::Y);
    let target = target.normalize_or(Vec3::Y);
    Orientation::ALL
        .into_iter()
        .filter(|o| o.apply_f32(local).dot(target) > 0.999)
        .collect()
}

/// The best placement for a part whose connectors are `local`, or `None` when
/// nothing in reach can take it.
pub fn solve(
    local: &[LocalSocket],
    index: &Index,
    cursor: Vec3,
    params: Params,
) -> Option<Snap> {
    candidates(local, index, cursor, params).into_iter().next()
}

/// Every placement worth offering, best first.
pub fn candidates(
    local: &[LocalSocket],
    index: &Index,
    cursor: Vec3,
    params: Params,
) -> Vec<Snap> {
    let nearby = index.near(cursor, params.radius);
    if nearby.is_empty() || local.is_empty() {
        return Vec::new();
    }

    let mut found: Vec<Snap> = Vec::new();
    for orientation in params.allow.orientations() {
        // The part's connectors, turned but not yet moved.
        let turned: Vec<(Vec3, Vec3)> = local
            .iter()
            .map(|s| (orientation.apply_f32(s.pos), orientation.apply_f32(s.axis)))
            .collect();

        for (i, socket) in local.iter().enumerate() {
            let (pos, axis) = turned[i];
            // Only the declared kinds seat a part: a bar or a clip read off
            // its shape says what is joined, not how a part goes on.
            if !socket.kind.is_declared() {
                continue;
            }
            for (target_id, target) in &nearby {
                let Some(rule) = mating(socket.kind, target.kind) else { continue };
                if !axes_meet(socket, axis, target, params.axis_tolerance) {
                    continue;
                }

                // Seat this pair, then see what else lands.
                let translation = target.pos - pos;
                let joints = seated(local, &turned, &translation, index, params);
                let distance = target.pos.distance(cursor);
                let score = joints as f32 * 10.0
                    + if rule.grip == Grip::Clutch { 2.0 } else { 0.0 }
                    + axis.dot(target.axis).abs()
                    - distance * 0.05;

                found.push(Snap {
                    orientation,
                    translation,
                    primary: (i, *target_id),
                    joints,
                    freedom: rule.freedom,
                    grip: rule.grip,
                    score,
                });
            }
        }
    }

    // Best first, and deterministic all the way down: the same model and the
    // same cursor must propose the same connection every frame.
    found.sort_by(|a, b| {
        b.score
            .partial_cmp(&a.score)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then(a.orientation.index().cmp(&b.orientation.index()))
            .then(a.primary.0.cmp(&b.primary.0))
            .then(a.primary.1.cmp(&b.primary.1))
    });
    found
}

/// How many of the part's connectors find a partner at this placement.
fn seated(
    local: &[LocalSocket],
    turned: &[(Vec3, Vec3)],
    translation: &Vec3,
    index: &Index,
    params: Params,
) -> usize {
    local
        .iter()
        .zip(turned)
        .filter(|(socket, (pos, axis))| {
            socket.kind.is_declared()
                && index
                .near(*pos + *translation, params.seat_tolerance)
                .iter()
                .any(|(_, other)| {
                    mating(socket.kind, other.kind).is_some()
                        && axes_meet(socket, *axis, other, params.axis_tolerance)
                })
        })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::PartInstanceId;

    const STUD_SPACING: f32 = 20.0;

    fn stud_row(owner: u64, count: usize, y: f32) -> Vec<Socket> {
        (0..count)
            .map(|i| {
                Socket::new(
                    PartInstanceId(owner),
                    ConnectorKind::Stud,
                    Vec3::new(i as f32 * STUD_SPACING, y, 0.0),
                    Vec3::Y,
                )
            })
            .collect()
    }

    /// A plate with `count` tubes underneath, facing down.
    fn tube_row(count: usize) -> Vec<LocalSocket> {
        (0..count)
            .map(|i| LocalSocket {
                kind: ConnectorKind::StudTube,
                pos: Vec3::new(i as f32 * STUD_SPACING, 0.0, 0.0),
                axis: Vec3::NEG_Y,
            })
            .collect()
    }

    fn index_of(sockets: Vec<Socket>) -> Index {
        let mut index = Index::new();
        for s in sockets {
            index.insert(s);
        }
        index
    }

    #[test]
    fn a_plate_seats_on_every_stud_it_covers() {
        let index = index_of(stud_row(1, 4, 0.0));
        let snap = solve(&tube_row(2), &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert_eq!(snap.joints, 2, "both tubes should find a stud");
        assert_eq!(snap.freedom, Freedom::Fixed);
        assert_eq!(snap.grip, Grip::Clutch);
        assert_eq!(snap.orientation.up(), glam::IVec3::Y);
    }

    #[test]
    fn more_studs_engaged_beats_the_stud_nearest_the_cursor() {
        // Two rows: a lone stud right under the cursor, and a pair one stud
        // over. The pair is what a builder means.
        let mut sockets = stud_row(1, 1, 0.0);
        sockets.extend(
            stud_row(2, 2, 0.0)
                .into_iter()
                .map(|mut s| {
                    s.pos.x += STUD_SPACING * 3.0;
                    s
                })
                .collect::<Vec<_>>(),
        );
        let index = index_of(sockets);
        let snap = solve(&tube_row(2), &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert_eq!(snap.joints, 2, "the pair wins even though it is further away");
    }

    #[test]
    fn a_tube_does_not_seat_on_a_stud_that_faces_away() {
        // Studs pointing down, tubes pointing down: they face the same way and
        // cannot meet, however close they are.
        let sockets: Vec<Socket> = stud_row(1, 2, 0.0)
            .into_iter()
            .map(|mut s| {
                s.axis = Vec3::NEG_Y;
                s
            })
            .collect();
        let index = index_of(sockets);
        let fixed = Params { allow: Allowed::Only(Orientation::IDENTITY), ..Params::default() };
        assert!(solve(&tube_row(2), &index, Vec3::ZERO, fixed).is_none());

        // Left free, though, the engine simply turns the part over — which is
        // what a builder does with an upside-down plate, so it is not a bug.
        let free = solve(&tube_row(2), &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert_eq!(free.orientation.up(), glam::IVec3::NEG_Y);
    }

    #[test]
    fn an_upright_search_never_turns_a_part_over() {
        // The editor's own default: the builder chose a rotation, and snapping
        // must not quietly overrule it.
        let index = index_of(stud_row(1, 4, 0.0));
        let upright = Params { allow: Allowed::Upright, ..Params::default() };
        for snap in candidates(&tube_row(2), &index, Vec3::ZERO, upright) {
            assert_eq!(snap.orientation.up(), glam::IVec3::Y);
        }
    }

    #[test]
    fn a_sideways_hole_turns_the_part_to_meet_it() {
        // A beam's pin hole facing +X. The pin points up in its own part, so
        // the only way in is to rotate the part a quarter turn.
        let mut index = Index::new();
        index.insert(Socket::new(
            PartInstanceId(1),
            ConnectorKind::PinHole,
            Vec3::new(40.0, 10.0, 0.0),
            Vec3::X,
        ));
        let pin = [LocalSocket { kind: ConnectorKind::Pin, pos: Vec3::ZERO, axis: Vec3::Y }];

        let snap = solve(&pin, &index, Vec3::new(40.0, 10.0, 0.0), Params::default())
            .expect("a pin goes into a hole");
        assert_eq!(snap.freedom, Freedom::Rotate, "a pin turns in its hole");
        // The part's own up axis now points along the hole.
        let turned = snap.orientation.apply_f32(Vec3::Y);
        assert!(turned.dot(Vec3::X).abs() > 0.99, "the pin should now lie along X, got {turned}");
        assert!(snap.translation.distance(Vec3::new(40.0, 10.0, 0.0)) < 0.01);
    }

    #[test]
    fn an_axle_slides_where_a_stud_is_fixed() {
        let mut index = Index::new();
        index.insert(Socket::new(
            PartInstanceId(1),
            ConnectorKind::AxleHole,
            Vec3::ZERO,
            Vec3::Y,
        ));
        let axle = [LocalSocket { kind: ConnectorKind::Axle, pos: Vec3::ZERO, axis: Vec3::NEG_Y }];
        let snap = solve(&axle, &index, Vec3::ZERO, Params::default()).expect("a snap");
        assert!(snap.freedom.slides(), "axle glide");
        assert!(!snap.freedom.rotates(), "the cross-section stops it turning");
    }

    #[test]
    fn nothing_in_reach_means_no_snap() {
        let index = index_of(stud_row(1, 4, 0.0));
        let far = Vec3::new(10_000.0, 0.0, 0.0);
        assert!(solve(&tube_row(2), &index, far, Params::default()).is_none());
    }

    #[test]
    fn the_same_question_gets_the_same_answer() {
        let index = index_of(stud_row(1, 6, 0.0));
        let first = candidates(&tube_row(2), &index, Vec3::ZERO, Params::default());
        let again = candidates(&tube_row(2), &index, Vec3::ZERO, Params::default());
        assert_eq!(first.len(), again.len());
        assert_eq!(first.first(), again.first(), "the proposal must not wander");
    }

    #[test]
    fn orientation_correction_offers_the_four_rolls() {
        let turns = orientations_aligning(Vec3::Y, Vec3::X);
        assert_eq!(turns.len(), 4, "four ways to point up at +X, differing by roll");
        for o in turns {
            assert!((o.apply_f32(Vec3::Y) - Vec3::X).length() < 1e-6);
        }
        // And turning something onto itself includes doing nothing.
        assert!(orientations_aligning(Vec3::Y, Vec3::Y).contains(&Orientation::IDENTITY));
    }
}
