//! Which connectors mate, and what freedom is left when they do.
//!
//! Checklist §4 asks for nine connector types. Six of them — studs, anti-studs,
//! pins, pin holes, axles and axle holes — are *declared* by the LDraw
//! primitives a part is built from, and the extractor reads them straight off
//! the description line. The other three are not:
//!
//! | asked for | declared in the library? | measured |
//! |---|---|---|
//! | Bar | no | the only "Bar …" primitives are the female handle attachments; a bar is a plain cylinder |
//! | Clip | partly | 11 clip primitives exist, but only 44 of 247 clip parts (17%) reference one |
//! | Hinge | barely | 5 hinge primitives; 31 of 327 hinge parts (9%) |
//! | Turntable | no | none |
//!
//! Geometry does not rescue them either: the 84 parts named "Bar …" contain
//! 1,025 cylinders of radius 4 between them, and so do the hinge parts. Radius
//! is not a discriminator, so a rule keyed on it would be a guess wearing a
//! measurement's clothes. Those four kinds are therefore *absent* here rather
//! than approximated; see `docs/litor_architecture_v0.2.md` 부록 B.4.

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
        _ => None,
    }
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
    fn the_table_is_symmetric() {
        let kinds = [Stud, StudTube, Pin, PinHole, Axle, AxleHole];
        for a in kinds {
            for b in kinds {
                assert_eq!(mating(a, b), mating(b, a), "{a:?}/{b:?} disagree by order");
            }
        }
    }

    #[test]
    fn like_never_mates_with_like() {
        // Two studs do not join, and neither do two tubes. The male/female
        // split is the whole grammar.
        for kind in [Stud, StudTube, Pin, PinHole, Axle, AxleHole] {
            assert!(!compatible(kind, kind), "{kind:?} mates with itself");
        }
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
