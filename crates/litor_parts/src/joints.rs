//! Which parts articulate, and how.
//!
//! Rigging needs to know that a ball sits in a socket and a clip grips a bar.
//! Neither the LDraw library nor this catalog says so anywhere, and two routes
//! that looked promising were measured and abandoned:
//!
//! * **Declared connectors.** The six kinds this project extracts — studs,
//!   tubes, pins, axles and their holes — find **four** articulated pairs in a
//!   2,664-part model. LEGO articulation lives in balls, clips and hinges, and
//!   none of those is a connector in that sense.
//! * **LDraw's own primitives.** `joint8ball.dat` exists, and **five parts in
//!   the whole library use it**; the ball sockets, six. Most articulated parts
//!   model their geometry directly. There is nothing to read.
//!
//! What is left is the part's **description**, which the library does write
//! consistently — the same source the category of a part comes from, and for
//! the same reason: it is the only thing that covers all twenty-five thousand
//! of them. The rules below are deliberately narrow. A rule that catches a
//! soccer ball because its name ends in "Ball" does not make rigging better,
//! it makes it wrong in a way nobody can see.

/// Which half of a joint a part is.
///
/// The rule a builder uses without thinking about it: **the socket stays and
/// the ball moves.** A shoulder does not swing when you raise an arm. Without
/// this the rig has to guess which side to anchor, and guessing by size picks
/// the wrong one as soon as the moving half is the bigger one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Sex {
    /// The half that receives, and stays put.
    Female,
    /// The half that is received, and moves.
    Male,
    /// Both at once: a part carrying a pin *and* a socket, such as
    /// `79505 Technic Rotation Joint Disk with Pin and 2 Perpendicular Click
    /// Rotation Ring Sockets`. Which half it is depends on what it is fitted
    /// to, so it takes the opposite of whatever the other side is.
    Either,
}

/// One end of a joint, as a part offers it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Port {
    /// A ball on a stalk: the Joint-8 / towball family.
    Ball,
    /// The cup that receives one.
    Socket,
    /// A C- or U-clip, which grips a bar and turns about it.
    Clip,
    /// A 3.2 mm bar, the thing a clip grips.
    Bar,
    /// Half of a click hinge — the ratcheted rotation joint.
    Click,
    /// Half of a hinge: fingers and knuckles both, since the description does
    /// not reliably say which and a hinge only ever meets another hinge.
    Hinge,
    /// A turntable half.
    Turntable,
    /// A Technic pin in a hole. Unlike the rest, this one is not read off a
    /// description — it comes from the connectors themselves, so its pivot and
    /// its axis are measured rather than inferred.
    Pin,
}

impl Port {
    pub fn label(self) -> &'static str {
        match self {
            Self::Ball => "ball",
            Self::Socket => "socket",
            Self::Clip => "clip",
            Self::Bar => "bar",
            Self::Click => "click hinge",
            Self::Hinge => "hinge",
            Self::Turntable => "turntable",
            Self::Pin => "pin",
        }
    }

    /// Every kind of joint, for a menu that must not miss one.
    pub const ALL: [Self; 8] = [
        Self::Ball,
        Self::Socket,
        Self::Clip,
        Self::Bar,
        Self::Click,
        Self::Hinge,
        Self::Turntable,
        Self::Pin,
    ];

    /// A name that goes in a file and comes back out. Unlike [`Port::label`]
    /// this is not for reading, so it never changes.
    pub fn key(self) -> &'static str {
        match self {
            Self::Ball => "ball",
            Self::Socket => "socket",
            Self::Clip => "clip",
            Self::Bar => "bar",
            Self::Click => "click",
            Self::Hinge => "hinge",
            Self::Turntable => "turntable",
            Self::Pin => "pin",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    /// The ports this one joins onto.
    ///
    /// A hinge meets a hinge and a turntable meets a turntable — those parts
    /// come in halves of the same family. A ball needs a socket.
    pub fn mates_with(self) -> &'static [Port] {
        match self {
            Self::Ball => &[Self::Socket],
            Self::Socket => &[Self::Ball],
            Self::Clip => &[Self::Bar],
            Self::Bar => &[Self::Clip],
            Self::Click => &[Self::Click],
            Self::Hinge => &[Self::Hinge],
            Self::Turntable => &[Self::Turntable],
            Self::Pin => &[Self::Pin],
        }
    }

    /// How the joint moves: `None` is a ball, free in three axes; `Some` turns
    /// about one axis this project has to work out from the geometry.
    pub fn is_ball(self) -> bool {
        matches!(self, Self::Ball | Self::Socket)
    }

    /// The half this port always is, where the family settles it.
    ///
    /// A ball is male and a socket is female by definition. The families whose
    /// two halves share a name — hinges, click joints, turntables — cannot be
    /// told apart from the port alone, and [`joint_of`] reads the description
    /// for those.
    pub fn sex(self) -> Option<Sex> {
        match self {
            Self::Ball | Self::Bar => Some(Sex::Male),
            Self::Socket | Self::Clip => Some(Sex::Female),
            Self::Click | Self::Hinge | Self::Turntable | Self::Pin => None,
        }
    }
}

/// What a part contributes to a joint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartJoint {
    pub port: Port,
    /// `None` when the description does not say — the rig then falls back to
    /// anchoring the larger side, and says so.
    pub sex: Option<Sex>,
}

/// What a part's description says it articulates as.
///
/// Order matters: a "Plate 1 x 2 with Socket Joint-8 with Friction and Ball
/// Joint-8" is both, and a part that offers two ports is reported by the first
/// rule that matches. That is a real limitation and it is named in the rig's
/// own docs rather than hidden here.
pub fn port_of(description: &str) -> Option<Port> {
    joint_of(description).map(|j| j.port)
}

/// What a part's description says it articulates as, and which half it is.
pub fn joint_of(description: &str) -> Option<PartJoint> {
    let port = port_only(description)?;
    let sex = port.sex().or_else(|| sex_from(description));
    Some(PartJoint { port, sex })
}

/// For the families whose halves share a name, the description is the only
/// thing that distinguishes them — and LDraw does name them consistently.
fn sex_from(description: &str) -> Option<Sex> {
    let d = description.to_ascii_lowercase();
    let receives = d.contains("socket") || d.contains("ring") || d.contains("receptacle");
    let received = d.contains(" pin") || d.ends_with(" pin") || d.contains("ball");
    // One part, both halves. Reading it as a socket because "socket" came
    // first in the rules left two of these fitted together with nothing to
    // say which one holds, and the rig fell back to anchoring the larger.
    if receives && received {
        return Some(Sex::Either);
    }
    if receives {
        return Some(Sex::Female);
    }
    if received {
        return Some(Sex::Male);
    }
    // Hinges and turntables are named by which half sits under the other, and
    // the one underneath is the one that stays.
    if d.contains("base") || d.contains("bottom") {
        return Some(Sex::Female);
    }
    if d.contains(" top") || d.ends_with(" top") {
        return Some(Sex::Male);
    }
    None
}

fn port_only(description: &str) -> Option<Port> {
    let d = description.to_ascii_lowercase();

    // Sockets before balls: "Socket Joint-8" contains "joint-8".
    if d.contains("ball socket") || d.contains("socket joint") || d.contains("ball receptacle") {
        return Some(Port::Socket);
    }
    if d.contains("ball joint") || d.contains("towball") || d.contains("joint-8") {
        return Some(Port::Ball);
    }
    // Click hinges are ratcheted rotation joints and are their own family.
    if d.contains("click rotation") || d.contains("rotation joint") {
        return Some(Port::Click);
    }
    if d.contains("turntable") {
        return Some(Port::Turntable);
    }
    if d.contains("hinge") {
        return Some(Port::Hinge);
    }
    if d.contains("clip") {
        return Some(Port::Clip);
    }
    // A bar proper: "Bar 3L", "Bar Tube with Clip", "Plate 1 x 1 Round with
    // Bar".
    if d.starts_with("bar ") || d.contains("with bar") || d.contains("with angled bar") {
        return Some(Port::Bar);
    }
    // A **handle** is a bar. A clip grips one exactly the same way, and the
    // shipped model has fifty-one of them — "Plate 1 x 1 Round with
    // Horizontal Handle on Side" and its like — none of which was read as a
    // connection at all.
    //
    // Only on the elements that are bricks, though. "handle" alone catches a
    // door's, a screwdriver's and a beer stein's, which is why it was left
    // out to begin with.
    const BRICK_LIKE: [&str; 5] = ["plate ", "tile ", "brick ", "bar ", "panel "];
    if d.contains("handle") && BRICK_LIKE.iter().any(|k| d.starts_with(k)) {
        return Some(Port::Bar);
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_sample_families_are_recognised() {
        // Every one of these is in the shipped sample, with its description
        // copied from the library.
        for (description, want) in [
            ("Technic Ball Joint with Axlehole Open", Port::Ball),
            ("Plate 1 x 2 with Ball Joint-8 on End", Port::Ball),
            ("Technic Axle Towball", Port::Ball),
            ("Plate 1 x 2 with Socket Joint-8 with Friction Centre", Port::Socket),
            ("Brick 2 x 2 with Ball Socket Type 3 and Axlehole", Port::Socket),
            ("Tile 1 x 1 with Clip (Thick C-Clip)", Port::Clip),
            ("Plate 1 x 2 with Clip Horizontal on End (Thick C-Clip)", Port::Clip),
            ("Bar 3L", Port::Bar),
            ("Plate 1 x 1 Round with Horizontal Handle on Side", Port::Bar),
            ("Plate 1 x 2 with Handle on End", Port::Bar),
            ("Bar Tube with Handle", Port::Bar),
            ("Plate 1 x 1 Round with Angled Bar", Port::Bar),
            ("Technic Pin with Friction with Click Rotation Pin", Port::Click),
            ("Technic Beam 3 with Rotation Joint 3 Socket", Port::Click),
            ("Hinge Brick 1 x 4 Base", Port::Hinge),
            ("Turntable 2 x 2 Plate Base", Port::Turntable),
        ] {
            assert_eq!(port_of(description), Some(want), "{description}");
        }
    }

    #[test]
    fn a_socket_is_not_read_as_a_ball() {
        // "Socket Joint-8" contains "joint-8", so rule order is load-bearing.
        assert_eq!(port_of("Plate 1 x 2 with Socket Joint-8 with Friction"), Some(Port::Socket));
    }

    #[test]
    fn things_that_merely_sound_like_joints_are_left_alone() {
        // Each of these is a real part that an earlier, looser rule caught.
        for description in [
            "Minifig Soccer Ball",
            "Electric Mindstorms RCX 1.0 with AC Socket (Complete)",
            "Minifig Tool Screwdriver with Wide Head and 3-Rib Handle",
            "Door 1 x 3 x 4 Left with Vertical Handle",
            "Minifig Cup Stein with Handle",
            "Brick 2 x 4",
            "Windscreen 4 x 6 x 2 Round with Handle",
        ] {
            assert_eq!(port_of(description), None, "{description}");
        }
    }

    #[test]
    fn every_port_mates_with_something_that_mates_back() {
        for port in [
            Port::Ball,
            Port::Socket,
            Port::Clip,
            Port::Bar,
            Port::Click,
            Port::Hinge,
            Port::Turntable,
            Port::Pin,
        ] {
            assert!(!port.mates_with().is_empty(), "{port:?}");
            for other in port.mates_with() {
                assert!(other.mates_with().contains(&port), "{port:?} and {other:?} disagree");
            }
        }
    }
}
