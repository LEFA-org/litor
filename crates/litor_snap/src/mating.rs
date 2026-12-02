//! Which connectors mate, and what freedom is left when they do.
//!
//! Checklist §4 asks for nine connector types. Six of them — studs, anti-studs,
//! pins, pin holes, axles and axle holes — are *declared* by the LDraw
//! primitives a part is built from, and the extractor reads them straight off
//! the description line. The rest are not, and were left out for a while
//! rather than guessed:
//!
//! | asked for | declared in the library? | read from |
//! |---|---|---|
//! | Bar | no | a radius-4 cylinder, faces out |
//! | Clip | partly: 44 of 247 clip parts | the same radius, faces in, part of a turn |
//! | Bar hole | no | the same radius, faces in, all the way round |
//! | Ball, socket | 5 and 6 parts | a sphere a ball joint's size, out or in |
//! | Hinge | 84 click hinge parts | the `Click Lock Hinge` primitives' pivot circles |
//! | Turntable | no | the part's name: top or base, at its origin |
//!
//! Radius alone is not a discriminator — the bar parts and the hinge parts
//! carry a thousand radius-4 cylinders between them — and that is why the
//! first attempt stopped. Which way the faces point and how far round they go
//! is what tells a bar from a clip from a fillet; see `litor_ldraw::shapes`.
//! The read kinds join here so the connection graph sees them and BUILD's
//! snapping seats them — a clip along a bar, a ball in its socket — though
//! only where the builder points at one (see `engine`).

use litor_ldraw::ConnectorKind;

/// What a joined pair can still do — the checklist's "axle glide", generalised.
///
/// A stud in a tube is locked. An axle in an axle hole slides but cannot turn.
/// A pin in a pin hole turns but cannot slide. Treating every connection as
/// rigid would be wrong in both directions, and the difference is what makes a
/// gearbox a gearbox.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Freedom {
    /// No movement: the parts are fixed to each other.
    Fixed,
    /// Free to rotate about the shared axis.
    Rotate,
    /// Free to slide along the shared axis.
    Slide,
    /// Both.
    SlideRotate,
}

impl Freedom {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "fixed",
            Self::Rotate => "rotates",
            Self::Slide => "slides",
            Self::SlideRotate => "slides and rotates",
        }
    }

    pub fn rotates(self) -> bool {
        matches!(self, Self::Rotate | Self::SlideRotate)
    }

    pub fn slides(self) -> bool {
        matches!(self, Self::Slide | Self::SlideRotate)
    }
}

/// How a joined pair holds: what it takes to pull apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Grip {
    /// Clutch power — the connection a model is built out of.
    Clutch,
    /// Friction only: a plain pin in a hole.
    Friction,
}

/// A mating rule between two connector kinds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mating {
    pub freedom: Freedom,
    pub grip: Grip,
    /// How far apart the two connectors may be and still be considered the
    /// same joint, in LDU. Small: these are lattice features, and a loose
    /// threshold invents connections that are not there.
    pub tolerance_ldu: f32,
}

/// The compatibility table. `None` means the two do not join.
///
/// Only kinds the library actually declares appear here; see the module note.
pub fn mating(a: ConnectorKind, b: ConnectorKind) -> Option<Mating> {
    use ConnectorKind::*;
    let rule = |freedom, grip| Some(Mating { freedom, grip, tolerance_ldu: 2.0 });
    match (a, b) {
        // A stud in a tube is the connection the whole system is made of.
        (Stud, StudTube) | (StudTube, Stud) => rule(Freedom::Fixed, Grip::Clutch),
        // A pin turns in its hole; that is the point of a pin.
        (Pin, PinHole) | (PinHole, Pin) => rule(Freedom::Rotate, Grip::Friction),
        // An axle's cross-section keeps it from turning, but nothing stops it
        // sliding through — "axle glide" in the checklist.
        (Axle, AxleHole) | (AxleHole, Axle) => rule(Freedom::Slide, Grip::Friction),
        // A pin in an axle hole spins freely and slides: the standard way to
        // mount a wheel on a beam, and a real connection, just a loose one.
        (Pin, AxleHole) | (AxleHole, Pin) => rule(Freedom::SlideRotate, Grip::Friction),
        // An axle through a beam's round hole: it slides and it spins, which is
        // how every Technic bearing is built. This pairing was left out of the
        // first table on the reasoning that a round hole cannot hold a
        // cross-section — true, and beside the point: it is not meant to.
        (Axle, PinHole) | (PinHole, Axle) => rule(Freedom::SlideRotate, Grip::Friction),
        // A bar in a round hole and a clip on a bar both turn about it and
        // slide along it, held by friction.
        (Bar, BarHole) | (BarHole, Bar) | (Bar, Clip) | (Clip, Bar) => {
            rule(Freedom::SlideRotate, Grip::Friction)
        }
        // A ball turns every way; `Rotate` is the nearest this has.
        (Ball, Socket) | (Socket, Ball) => rule(Freedom::Rotate, Grip::Friction),
        (HingeFinger, HingeFork) | (HingeFork, HingeFinger) => rule(Freedom::Rotate, Grip::Friction),
        // A turntable's top turns on its base about the line through both.
        (TurntableTop, TurntableBase) | (TurntableBase, TurntableTop) => rule(Freedom::Rotate, Grip::Clutch),
        _ => None,
    }
}

/// How far two balls' radii may differ and still be one size, LDU: the
/// system's sizes are 8, 12.81, 22.5 and 24, the nearest 1.5 apart.
pub const BALL_SIZE_SLACK: f32 = 0.75;

/// Whether two connectors of these kinds, each carrying `size` (a ball's or
/// a socket's radius, in `depth`; 0 where it is not known), are of a size
/// to join. Only a ball and a socket have one: a towball does not go in a
/// Technic socket, nor a Technic ball in a towball's.
pub fn sizes_fit(a: ConnectorKind, a_size: f32, b: ConnectorKind, b_size: f32) -> bool {
    let ball_and_socket = matches!((a, b), (ConnectorKind::Ball, ConnectorKind::Socket) | (ConnectorKind::Socket, ConnectorKind::Ball));
    !ball_and_socket || a_size <= 0.0 || b_size <= 0.0 || (a_size - b_size).abs() <= BALL_SIZE_SLACK
}

/// Whether two kinds join at all.
pub fn compatible(a: ConnectorKind, b: ConnectorKind) -> bool {
    mating(a, b).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ConnectorKind::*;

    #[test]
    fn a_ball_goes_in_a_socket_of_its_size_only() {
        use ConnectorKind::*;
        assert!(sizes_fit(Ball, 8.0, Socket, 8.0));
        assert!(sizes_fit(Socket, 12.81, Ball, 12.81));
        assert!(!sizes_fit(Ball, 8.0, Socket, 12.81));
        assert!(!sizes_fit(Socket, 22.5, Ball, 24.0));
        assert!(sizes_fit(Ball, 8.0, Socket, 0.0), "a size not known is not a refusal");
        assert!(sizes_fit(Pin, 3.0, PinHole, 20.0), "only balls have a size");
    }

    #[test]
    fn the_table_is_symmetric() {
        for a in ConnectorKind::ALL {
            for b in ConnectorKind::ALL {
                assert_eq!(mating(a, b), mating(b, a), "{a:?}/{b:?} disagree by order");
            }
        }
    }

    #[test]
    fn like_never_mates_with_like() {
        // Two studs do not join, and neither do two tubes. The male/female
        // split is the whole grammar.
        for kind in ConnectorKind::ALL {
            assert!(!compatible(kind, kind), "{kind:?} mates with itself");
        }
    }

    #[test]
    fn every_kind_mates_with_its_own_mate() {
        for kind in ConnectorKind::ALL {
            assert!(compatible(kind, kind.mate()), "{kind:?}");
        }
    }

    #[test]
    fn a_clip_and_a_hole_take_a_bar_and_nothing_else() {
        assert!(compatible(Bar, Clip) && compatible(Bar, BarHole));
        assert!(!compatible(Pin, Clip) && !compatible(Stud, BarHole) && !compatible(Axle, Clip));
        assert!(mating(Bar, Clip).unwrap().freedom.rotates());
    }

    #[test]
    fn an_axle_slides_and_a_pin_turns() {
        assert_eq!(mating(Axle, AxleHole).unwrap().freedom, Freedom::Slide);
        assert_eq!(mating(Pin, PinHole).unwrap().freedom, Freedom::Rotate);
        assert_eq!(mating(Stud, StudTube).unwrap().freedom, Freedom::Fixed);
        // A pin in an axle hole is the loose case: it does both.
        assert_eq!(mating(Pin, AxleHole).unwrap().freedom, Freedom::SlideRotate);
    }

    #[test]
    fn an_axle_through_a_round_hole_is_a_bearing() {
        // It cannot be held against turning there, which is exactly what a
        // bearing wants.
        let rule = mating(Axle, PinHole).expect("axles do pass through beams");
        assert!(rule.freedom.slides() && rule.freedom.rotates());
    }

    #[test]
    fn a_stud_does_not_go_into_a_technic_hole() {
        // Nothing in the system does this, and offering it would let the
        // engine assemble models that cannot be built in bricks.
        assert!(!compatible(Stud, PinHole));
        assert!(!compatible(Stud, AxleHole));
    }

    #[test]
    fn only_a_stud_grips() {
        assert_eq!(mating(Stud, StudTube).unwrap().grip, Grip::Clutch);
        assert_eq!(mating(Pin, PinHole).unwrap().grip, Grip::Friction);
        assert!(Grip::Clutch < Grip::Friction, "clutch sorts first when scoring");
    }
}
