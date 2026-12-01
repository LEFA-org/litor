//! Connector extraction — step ① of v0.2 §7.2.
//!
//! LDraw parts do not declare their connectivity, but they *do* build it out of
//! named primitives: a 2x4 brick is eight `stud.dat` references on top and
//! three `stud4.dat` tubes underneath. Walking the reference tree therefore
//! yields connectors declaratively, with no geometric inference at all. That is
//! the lever the whole pipeline rests on.
//!
//! Classification keys off each primitive's **description line** rather than its
//! file name. There are eighty-odd `stud*.dat` files and the names do not sort
//! into kinds — `stud2.dat` is a stud while `stud3.dat` is a tube — whereas the
//! descriptions ("Stud Open", "Stud Tube Solid") say exactly what they are.

use glam::{Mat4, Vec3};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ConnectorKind {
    /// Male stud on an upper surface.
    Stud,
    /// The tube or anti-stud that receives a stud.
    StudTube,
    /// Technic pin hole.
    PinHole,
    /// Technic axle hole (cross-section).
    AxleHole,
    /// Male Technic pin.
    Pin,
    /// Male Technic axle.
    Axle,
    /// A 3.2 mm bar: what a clip grips and a bar hole takes. Read off the
    /// part's round shapes, not its names — see [`crate::shapes`].
    Bar,
    /// A round hole a bar goes into: an open stud, a hollow round plate, a
    /// minifig hand's grip.
    BarHole,
    /// A C- or U-clip, which grips a bar.
    Clip,
    /// A ball: Joint-8, towball, Technic ball joint.
    Ball,
    /// The cup a ball sits in.
    Socket,
    /// The single finger of a click hinge.
    HingeFinger,
    /// The two fingers of a click hinge a single one goes between.
    HingeFork,
}

impl ConnectorKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Stud => "Stud",
            Self::StudTube => "Tube",
            Self::PinHole => "Pin hole",
            Self::AxleHole => "Axle hole",
            Self::Pin => "Pin",
            Self::Axle => "Axle",
            Self::Bar => "Bar",
            Self::BarHole => "Bar hole",
            Self::Clip => "Clip",
            Self::Ball => "Ball",
            Self::Socket => "Ball socket",
            Self::HingeFinger => "Hinge finger",
            Self::HingeFork => "Hinge fork",
        }
    }

    /// Every kind, in declaration order, for a report that must not miss one.
    pub const ALL: [Self; 13] = [
        Self::Stud,
        Self::StudTube,
        Self::PinHole,
        Self::AxleHole,
        Self::Pin,
        Self::Axle,
        Self::Bar,
        Self::BarHole,
        Self::Clip,
        Self::Ball,
        Self::Socket,
        Self::HingeFinger,
        Self::HingeFork,
    ];

    /// Whether this connector protrudes (male) or receives (female).
    pub fn is_male(self) -> bool {
        matches!(self, Self::Stud | Self::Pin | Self::Axle | Self::Bar | Self::Ball | Self::HingeFinger)
    }

    /// Whether the library names it: the six kinds read off a primitive's
    /// description. The rest are read off the part's round shapes; BUILD
    /// seats them only where the builder points at one, and the rig leaves
    /// them to its own joint finding.
    pub fn is_declared(self) -> bool {
        matches!(self, Self::Stud | Self::StudTube | Self::PinHole | Self::AxleHole | Self::Pin | Self::Axle)
    }

    /// The kind this one mates with.
    pub fn mate(self) -> Self {
        match self {
            Self::Stud => Self::StudTube,
            Self::StudTube => Self::Stud,
            Self::PinHole => Self::Pin,
            Self::Pin => Self::PinHole,
            Self::AxleHole => Self::Axle,
            Self::Axle => Self::AxleHole,
            Self::Bar => Self::BarHole,
            Self::BarHole => Self::Bar,
            // A clip takes a bar as a hole does; the bar's own mate is the
            // hole, which is the one that names the pair.
            Self::Clip => Self::Bar,
            Self::Ball => Self::Socket,
            Self::Socket => Self::Ball,
            Self::HingeFinger => Self::HingeFork,
            Self::HingeFork => Self::HingeFinger,
        }
    }

    /// Direction the connector faces in its own primitive's local space,
    /// before the reference matrix is applied.
    ///
    /// Studs and tubes share a convention: both put their finished face — the
    /// stud's cap, the tube's ring — at local -Y. What makes a tube on a
    /// brick's underside point the *opposite* way from a stud on its top is
    /// not the primitive but the reference matrix, which scales Y negatively
    /// (`0 -5 0` in `s/3001s01.dat`). Assuming the primitives disagreed was
    /// wrong, and the real library said so.
    ///
    /// Pin and axle holes are built the other way up, with their mouth at
    /// local +Y. For a hole the axis is really a *line* — a pin enters from
    /// either end — so its sign carries no meaning.
    fn local_axis(self) -> Vec3 {
        match self {
            Self::Stud | Self::StudTube | Self::Pin | Self::Axle => Vec3::NEG_Y,
            Self::PinHole | Self::AxleHole => Vec3::Y,
            // Placed from their shapes, never through here.
            _ => Vec3::Y,
        }
    }

    /// Whether [`Connector::axis`] is a direction or merely a line.
    ///
    /// Everything read off a round shape is a line: a bar, a hole, a clip and
    /// a hinge turn about one, and a ball has no direction at all.
    pub fn axis_is_directional(self) -> bool {
        matches!(self, Self::Stud | Self::StudTube | Self::Pin | Self::Axle)
    }
}

/// A connector in model space: LDU, Y-up, axis pointing outward.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Connector {
    pub kind: ConnectorKind,
    pub position: Vec3,
    pub axis: Vec3,
    /// How far it runs along its axis, in LDU: a hole's depth, measured
    /// between the mouths the library draws it with (see [`merge_holes`]).
    /// 0 where nothing measures it — a stud, a pin, a hole drawn from one
    /// end only — and a reader takes a beam's thickness then.
    pub depth: f32,
    /// Where the middle of that depth is, along `axis` from `position`.
    ///
    /// A hole's `position` is the mean of every primitive it is drawn with,
    /// which is its middle when it is drawn the same at both faces and a
    /// third of the way along when it is not — a bush's, a thin liftarm's.
    /// The connection graph has always matched pins and axles against that
    /// point, and the rig is pinned to what it finds; seating a part goes
    /// by the middle, so a pin's collar lands flush on the face.
    pub middle: f32,
}

/// Classify a primitive from its description line.
///
/// Returns `None` for anything that is not a connector, including stud
/// *groups*: `stug-1x2.dat` is two `stud.dat` references, and the recursion
/// already records those. Counting the group as well would double them.
pub fn classify(description: &str) -> Option<ConnectorKind> {
    let d = description.trim().trim_start_matches('~').trim();

    // A "negative" primitive is material removed, not a feature added. The
    // beam primitive `beamhole.dat` carries two of them to cut into its
    // neighbour, and counting those reported nine holes in a five-hole beam.
    if d.split_whitespace().any(|word| word.trim_end_matches(&[',', '.'][..]) == "Negative") {
        return None;
    }

    if d.starts_with("Stud Group") || d.starts_with("Stud Placeholder") {
        return None;
    }
    if d.starts_with("Stud Tube") {
        return Some(ConnectorKind::StudTube);
    }
    if d.starts_with("Stud") {
        return Some(ConnectorKind::Stud);
    }
    if d.starts_with("Peg Hole")
        || d.starts_with("Technic Peg Hole")
        || d.starts_with("Technic Connector Hole")
    {
        return Some(ConnectorKind::PinHole);
    }
    // "Technic Axle Hole ..." is a hole; "Technic Axle Perimeter" is just the
    // outline of one, and "Technic Axle" on its own is the male part.
    if d.starts_with("Technic Axle Hole") {
        return Some(ConnectorKind::AxleHole);
    }
    // The shaft itself is `axle.dat`; its two ends are `axleend*.dat`, and
    // those are what an axle part is actually built from — 3705, "Technic Axle
    //  4", references no `axle.dat` at all and so reported nothing.
    if d == "Technic Axle" || d.starts_with("Technic Axle End") {
        return Some(ConnectorKind::Axle);
    }
    // "Technic Friction Pin 1.0 with Base Collar" is a pin; the classifier
    // used to miss it, and with it every friction pin in the library.
    if d.starts_with("Technic Pin") || d.starts_with("Technic Friction Pin") {
        return Some(ConnectorKind::Pin);
    }
    None
}

/// Build a connector from a classified primitive and its accumulated transform.
pub fn place(kind: ConnectorKind, transform: Mat4) -> Connector {
    Connector {
        kind,
        position: transform.transform_point3(Vec3::ZERO),
        axis: transform
            .transform_vector3(kind.local_axis())
            .try_normalize()
            .unwrap_or(Vec3::Y),
        depth: 0.0,
        middle: 0.0,
    }
}

/// Merge connectors that describe the same physical feature.
///
/// Parts often stack decorated primitives over plain ones — a stud with a
/// printed logo sits exactly where a plain stud would — and both would
/// otherwise be reported.
pub fn dedup(mut connectors: Vec<Connector>, tolerance: f32) -> Vec<Connector> {
    let mut out: Vec<Connector> = Vec::with_capacity(connectors.len());
    // Sorting first makes the result order stable across runs.
    connectors.sort_by(|a, b| {
        (a.kind as u8, a.position.x, a.position.y, a.position.z)
            .partial_cmp(&(b.kind as u8, b.position.x, b.position.y, b.position.z))
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    for c in connectors {
        let duplicate = out.iter().any(|e| {
            e.kind == c.kind
                && e.position.distance(c.position) <= tolerance
                && e.axis.dot(c.axis) > 0.9
        });
        if !duplicate {
            out.push(c);
        }
    }
    out
}

/// Collapse a hole's two mouths into the hole itself.
///
/// A pin records its position at its centre, and a hole has to agree or the
/// two will never meet: a pin seated at a mouth is a pin sticking half out.
/// The library describes holes from both ends — `peghole.dat` twice, once per
/// face — and sometimes from the middle as well, so holes that lie on one line
/// are merged and placed at their mean. How far apart the two mouths
/// furthest apart are is the hole's depth, and midway between them its
/// middle, which is not the mean when a hole is drawn with more primitives
/// at one face than at the other; see [`Connector::middle`].
pub fn merge_holes(connectors: Vec<Connector>, tolerance: f32) -> Vec<Connector> {
    let mut holes: Vec<Vec<Connector>> = Vec::new();
    let mut rest = Vec::new();

    for c in connectors {
        // Only the declared holes: two clips side by side on one line are two
        // clips, and the shapes a bar hole is read from are joined already.
        if c.kind.axis_is_directional() || !c.kind.is_declared() {
            rest.push(c);
            continue;
        }
        let group = holes.iter_mut().find(|group| {
            let first = group[0];
            // Same line: parallel axes, and the offset between the two centres
            // has no component across the axis.
            let parallel = first.axis.dot(c.axis).abs() > 0.999;
            let across = (c.position - first.position).reject_from(first.axis);
            parallel && across.length() <= tolerance
        });
        match group {
            Some(group) => group.push(c),
            None => holes.push(vec![c]),
        }
    }

    for group in holes {
        let (origin, axis) = (group[0].position, group[0].axis);
        let along = |c: &Connector| (c.position - origin).dot(axis);
        let lo = group.iter().map(along).fold(f32::INFINITY, f32::min);
        let hi = group.iter().map(along).fold(f32::NEG_INFINITY, f32::max);
        let mean = group.iter().map(along).sum::<f32>() / group.len() as f32;
        let centre = group.iter().map(|c| c.position).sum::<Vec3>() / group.len() as f32;
        rest.push(Connector { kind: group[0].kind, position: centre, axis, depth: hi - lo, middle: (lo + hi) * 0.5 - mean });
    }
    rest
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn descriptions_sort_studs_from_tubes() {
        // Real description lines from the official library.
        assert_eq!(classify("Stud"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud Open"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud Open without Base Edges"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud with LEGO Logo - Non-3D Thin Lines"), Some(ConnectorKind::Stud));
        assert_eq!(classify("Stud Tube Solid"), Some(ConnectorKind::StudTube));
        assert_eq!(classify("Stud Tube Open"), Some(ConnectorKind::StudTube));
        assert_eq!(
            classify("Stud Tube Open without Base Edges"),
            Some(ConnectorKind::StudTube)
        );
    }

    #[test]
    fn a_friction_pin_is_a_pin() {
        // Verbatim from p/confric.dat. 6558, "Technic Pin Long with Friction
        // and Slot", reported no connectors at all until this.
        assert_eq!(
            classify("Technic Friction Pin 1.0 with Base Collar"),
            Some(ConnectorKind::Pin)
        );
        assert_eq!(
            classify("Technic Friction Pin 1.0 without Base Collar"),
            Some(ConnectorKind::Pin)
        );
    }

    #[test]
    fn a_holes_two_mouths_become_one_hole_at_its_centre() {
        let mouth = |y: f32, axis: Vec3| Connector {
            kind: ConnectorKind::PinHole,
            position: Vec3::new(0.0, y, 40.0),
            axis,
            depth: 0.0,
            middle: 0.0,
        };
        let merged = merge_holes(vec![mouth(-10.0, Vec3::Y), mouth(10.0, Vec3::NEG_Y)], 0.5);
        assert_eq!(merged.len(), 1, "one hole, not two");
        assert_eq!(merged[0].position, Vec3::new(0.0, 0.0, 40.0), "at the centre");
        assert_eq!(merged[0].depth, 20.0, "as deep as its mouths are apart");
    }

    #[test]
    fn a_hole_drawn_more_at_one_end_is_still_centred_between_its_mouths() {
        // A bush, as the library draws its hole: three primitives at one
        // face and two at the other. The mean of them is a third of the way
        // along, and stays the hole's position, which the rig reads.
        let mouth = |z: f32| Connector { kind: ConnectorKind::AxleHole, position: Vec3::new(0.0, 9.0, z), axis: Vec3::Z, depth: 0.0, middle: 0.0 };
        let merged = merge_holes(vec![mouth(-10.0), mouth(-10.0), mouth(10.0), mouth(-10.0), mouth(10.0)], 0.5);
        assert_eq!(merged.len(), 1);
        let middle = merged[0].position + merged[0].axis * merged[0].middle;
        assert!(middle.distance(Vec3::new(0.0, 9.0, 0.0)) < 1e-4, "{middle}");
        assert_eq!(merged[0].depth, 20.0);
    }

    #[test]
    fn holes_side_by_side_stay_separate() {
        // Two holes 20 LDU apart along the beam share an axis direction but not
        // a line, and merging them would invent a hole between them.
        let hole = |z: f32| Connector {
            kind: ConnectorKind::PinHole,
            position: Vec3::new(0.0, 0.0, z),
            axis: Vec3::Y,
            depth: 0.0,
            middle: 0.0,
        };
        assert_eq!(merge_holes(vec![hole(-20.0), hole(0.0), hole(20.0)], 0.5).len(), 3);
    }

    #[test]
    fn merging_leaves_studs_and_pins_alone() {
        let stud =
            Connector { kind: ConnectorKind::Stud, position: Vec3::ZERO, axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        let pin = Connector { kind: ConnectorKind::Pin, position: Vec3::ZERO, axis: Vec3::X, depth: 0.0, middle: 0.0 };
        assert_eq!(merge_holes(vec![stud, pin], 0.5).len(), 2);
    }

    #[test]
    fn negative_primitives_are_holes_cut_not_holes_offered() {
        // Verbatim from p/npeghol2.dat, which beamhole.dat references twice to
        // cut into the hole next door.
        assert_eq!(classify("Technic Peg Hole Negative with Top Surface Extensions"), None);
        assert_eq!(classify("Technic Axle Hole Negative"), None);
        // The real thing still classifies.
        assert_eq!(classify("Peg Hole"), Some(ConnectorKind::PinHole));
    }

    #[test]
    fn stud_groups_and_placeholders_are_not_connectors() {
        // stug-1x2.dat is two stud.dat references; the recursion counts those.
        assert_eq!(classify("Stud Group  1 x  2"), None);
        assert_eq!(classify("Stud Placeholder (SuperFast-Draw)"), None);
    }

    #[test]
    fn technic_primitives_are_classified() {
        assert_eq!(classify("Peg Hole End"), Some(ConnectorKind::PinHole));
        // This one used to assert `PinHole`, and the assertion was wrong: a
        // five-hole beam reported nine holes because `beamhole.dat` carries
        // two negative peg holes to cut into its neighbour. See
        // `negative_primitives_are_holes_cut_not_holes_offered`.
        assert_eq!(classify("Technic Peg Hole Negative without Top Surface Extensions"), None);
        assert_eq!(classify("Technic Connector Hole Long"), Some(ConnectorKind::PinHole));
        assert_eq!(classify("Technic Axle Hole Closed"), Some(ConnectorKind::AxleHole));
        assert_eq!(classify("Technic Axle"), Some(ConnectorKind::Axle));
        assert_eq!(classify("Technic Pin Long Stop Ring"), Some(ConnectorKind::Pin));
    }

    #[test]
    fn an_axle_perimeter_is_geometry_not_a_hole() {
        // The same primitive outlines a shaft in an axle part and a hole in a
        // beam, so it says nothing on its own.
        assert_eq!(classify("Technic Axle Perimeter"), None);
    }

    #[test]
    fn an_axle_is_recognised_by_its_ends() {
        assert_eq!(classify("Technic Axle End Beveled"), Some(ConnectorKind::Axle));
        assert_eq!(classify("Technic Axle End Surface"), Some(ConnectorKind::Axle));
        assert_eq!(classify("Technic Axle"), Some(ConnectorKind::Axle));
        // A hole is still a hole.
        assert_eq!(classify("Technic Axle Hole Closed"), Some(ConnectorKind::AxleHole));
    }

    #[test]
    fn the_leading_tilde_on_obsolete_primitives_is_ignored() {
        assert_eq!(classify("~Technic Peg Hole Corner"), Some(ConnectorKind::PinHole));
    }

    #[test]
    fn plain_geometry_is_not_a_connector() {
        for d in ["Circle 1.0", "Box with 5 Faces", "Cylinder 1.0", "Disc 1.0"] {
            assert_eq!(classify(d), None, "for {d}");
        }
    }

    #[test]
    fn a_stud_at_the_origin_points_up_after_the_y_flip() {
        let placed = place(ConnectorKind::Stud, crate::LDRAW_TO_LITOR);
        assert_eq!(placed.position, Vec3::ZERO);
        // LDraw -Y is up; the flip makes it our +Y.
        assert!((placed.axis - Vec3::Y).length() < 1e-5, "axis = {}", placed.axis);
    }

    /// The reference matrix, not the primitive, decides which way a tube faces.
    /// Both matrices below are copied out of `parts/s/3001s01.dat`.
    #[test]
    fn a_brick_s_studs_point_up_and_its_tubes_point_down() {
        let stud_ref = Mat4::from_cols_array_2d(&[
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [30.0, 0.0, 10.0, 1.0],
        ]);
        // `1 16 20 4 0 1 0 0 0 -5 0 0 0 1 stud4.dat` — note the negative Y.
        let tube_ref = Mat4::from_cols_array_2d(&[
            [1.0, 0.0, 0.0, 0.0],
            [0.0, -5.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [20.0, 4.0, 0.0, 1.0],
        ]);

        let stud = place(ConnectorKind::Stud, crate::LDRAW_TO_LITOR * stud_ref);
        let tube = place(ConnectorKind::StudTube, crate::LDRAW_TO_LITOR * tube_ref);

        assert!((stud.axis - Vec3::Y).length() < 1e-5, "stud axis {}", stud.axis);
        assert!((tube.axis - Vec3::NEG_Y).length() < 1e-5, "tube axis {}", tube.axis);
        assert!(stud.axis.dot(tube.axis) < -0.99);
    }

    #[test]
    fn a_hole_s_axis_is_a_line_not_a_direction() {
        assert!(ConnectorKind::Stud.axis_is_directional());
        assert!(!ConnectorKind::PinHole.axis_is_directional());
        assert!(!ConnectorKind::AxleHole.axis_is_directional());
    }

    #[test]
    fn mates_are_symmetric() {
        for k in ConnectorKind::ALL {
            if k != ConnectorKind::Clip {
                assert_eq!(k.mate().mate(), k, "{k:?}");
            }
            assert_ne!(k.is_male(), k.mate().is_male(), "{k:?}");
        }
    }

    #[test]
    fn every_kind_is_listed_once() {
        let mut seen: Vec<u8> = ConnectorKind::ALL.iter().map(|k| *k as u8).collect();
        seen.dedup();
        assert_eq!(seen, (0..ConnectorKind::ALL.len() as u8).collect::<Vec<_>>());
    }

    #[test]
    fn coincident_connectors_collapse() {
        let at = |x: f32| Connector { kind: ConnectorKind::Stud, position: Vec3::new(x, 0.0, 0.0), axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        // A plain stud and a logo stud in the same place are one feature.
        let merged = dedup(vec![at(0.0), at(0.2), at(20.0)], 1.0);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn different_kinds_in_one_place_are_kept_apart() {
        let stud = Connector { kind: ConnectorKind::Stud, position: Vec3::ZERO, axis: Vec3::Y, depth: 0.0, middle: 0.0 };
        let tube = Connector { kind: ConnectorKind::StudTube, position: Vec3::ZERO, axis: Vec3::NEG_Y, depth: 0.0, middle: 0.0 };
        assert_eq!(dedup(vec![stud, tube], 1.0).len(), 2);
    }
}
