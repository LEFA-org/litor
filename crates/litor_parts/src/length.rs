//! A part's length, for the circled number printed instructions put by an
//! axle or a beam: "5" next to a Technic Axle 5, so a builder can tell a 5
//! from a 6 without counting.
//!
//! **Which parts.** The ones bought, sorted and picked by length, whose
//! picture alone does not say it:
//!
//! * Technic axles, plain or with a stop, a stud, a notch or a thread
//!   ("Technic Axle  5 with Stop"), and flexible axles ("Technic Axle
//!   Flexible 11");
//! * straight Technic beams, thick or thin ("Technic Beam  7", "Technic Beam
//!   5 x  0.5 Liftarm"), with or without alternating holes;
//! * bars with nothing on them but a stop ("Bar  4L Lightsaber Blade" is the
//!   plain 4L bar), and hoses and tubes sold by length — flexible, ribbed,
//!   Flex-System, pneumatic — and the flexible cables.
//!
//! Not labelled: bent and shaped beams (an L, a T, a frame — two lengths, and
//! the shape is what the picture shows; official manuals leave them alone,
//! and so does Studio), bricks and plates ("1 x 8" is in the name and the
//! studs are there to count), chains and treads (counted in links), strings
//! and rubber bands, and anything with something on its end — a beam with a
//! ball joint, a bar with a clip, an axle with a pin hole across it.
//!
//! **Two witnesses.** The name says the length; the geometry has to agree.
//! A rigid part's extent along its longest axis must be its length in studs
//! times 20 LDU, give or take [`SLACK_LDU`] (a stud on an axle's end, a
//! thread). A flexible part can be modelled bent, so its longest extent may
//! fall short of its length but never run past it. A name that says 7 on a
//! part 9 long is a misnamed or unusual part, and it gets no label.

use litor_model::LDU_PER_STUD;

/// How far a rigid part's extent may differ from its stated length, in LDU:
/// a stud on an axle's end is 4, an axle's thread a little less.
pub const SLACK_LDU: f32 = 6.0;

/// A length in tenths of a stud: whole for nearly everything, 5.5 for an
/// axle with a stop, 4.4 for a bar with one.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Length(u16);

impl Length {
    /// A whole number of studs.
    pub const fn studs(n: u16) -> Self {
        Self(n * 10)
    }

    /// From a number of studs as a name writes it, "5" or "5.5". `None` for
    /// nothing, a negative or more than one decimal.
    pub fn parse(text: &str) -> Option<Self> {
        let text = text.strip_suffix('L').unwrap_or(text);
        let (whole, tenth) = match text.split_once('.') {
            Some((w, f)) if f.len() == 1 => (w, f.parse::<u16>().ok()?),
            Some(_) => return None,
            None => (text, 0),
        };
        if whole.is_empty() || !whole.bytes().all(|b| b.is_ascii_digit()) || whole.len() > 3 {
            return None;
        }
        let n = whole.parse::<u16>().ok()? * 10 + tenth;
        (n > 0).then_some(Self(n))
    }

    /// In studs.
    pub fn in_studs(self) -> f32 {
        f32::from(self.0) / 10.0
    }

    /// In LDU.
    pub fn in_ldu(self) -> f32 {
        self.in_studs() * LDU_PER_STUD
    }

    /// What the circle says: "5", "5.5".
    pub fn label(self) -> String {
        if self.0 % 10 == 0 { (self.0 / 10).to_string() } else { format!("{}.{}", self.0 / 10, self.0 % 10) }
    }
}

/// Whether a part keeps its shape or may be modelled bent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Build {
    Rigid,
    Flexible,
}

/// The families a length is read for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Family {
    Axle,
    FlexibleAxle,
    Beam,
    Bar,
    Hose,
}

impl Family {
    pub fn build(self) -> Build {
        match self {
            Self::Axle | Self::Beam | Self::Bar => Build::Rigid,
            Self::FlexibleAxle | Self::Hose => Build::Flexible,
        }
    }
}

/// Words that may follow an axle's length.
const AXLE_TAILS: [&str; 5] = ["with Stop", "with Stud", "with Middle Cylindrical Stop", "Notched", "Threaded"];
/// The whole of what may follow a straight beam's length.
const BEAM_TAILS: [&str; 4] = ["", "with Alternating Holes", "with Center Axle Hole", "with Axle Holes at Both Ends"];
/// The whole of what may follow a bar's length.
const BAR_TAILS: [&str; 5] = ["", "Straight", "with Stop", "with Thick Stop", "Lightsaber Blade"];
/// Hoses and tubes sold by length, as their names begin.
const HOSES: [&str; 6] =
    ["Hose Flexible", "Technic Pneumatic Tube", "Technic Pneumatic Hose", "Technic Ribbed Hose", "Technic Flex-System Hose", "Cable Flexible"];

/// A name with its decoration taken off: "Technic Beam  5 with Red Stripe on
/// Black Sticker" is a Technic Beam 5, "Bar  3L with White Ends Pattern" a
/// Bar 3L. Only the last "with" clause, and only when it is a sticker or a
/// print, so "Beam 3 with Panel Fairing Left with EV3 Sticker" stays a beam
/// with a fairing.
fn undecorated(name: &str) -> &str {
    match name.rfind(" with ") {
        Some(at) if ["Sticker", "Pattern"].iter().any(|w| name[at..].contains(w)) => &name[..at],
        _ => name,
    }
}

/// The length a part's LDraw description states, and its family, for the
/// families labelled. Spaces are as LDraw pads them ("Technic Axle  5").
pub fn from_description(description: &str) -> Option<(Length, Family)> {
    let words: Vec<&str> = description.split_whitespace().collect();
    let name = words.join(" ");
    let name = undecorated(&name);
    // "Technic Axle Flexible 11", nothing after.
    if let Some(rest) = name.strip_prefix("Technic Axle Flexible ") {
        return (!rest.contains(' ')).then(|| Length::parse(rest)).flatten().map(|l| (l, Family::FlexibleAxle));
    }
    if let Some(rest) = name.strip_prefix("Technic Axle ") {
        let (number, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        let length = Length::parse(number)?;
        return (tail.is_empty() || AXLE_TAILS.iter().any(|t| tail.starts_with(t))).then_some((length, Family::Axle));
    }
    if let Some(rest) = name.strip_prefix("Technic Beam ") {
        let (number, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        let length = Length::parse(number)?;
        // A thin beam is "N x 0.5"; any other "x" is a second dimension.
        let tail = tail.strip_prefix("x 0.5").map_or(tail, str::trim_start);
        let tail = tail.strip_prefix("Liftarm").map_or(tail, str::trim_start);
        return BEAM_TAILS.contains(&tail).then_some((length, Family::Beam));
    }
    if let Some(rest) = name.strip_prefix("Bar ") {
        let (number, tail) = rest.split_once(' ').unwrap_or((rest, ""));
        // A bar's length is written "3L"; "Bar 1 x 4" is a frame.
        if !number.ends_with('L') {
            return None;
        }
        let length = Length::parse(number)?;
        return BAR_TAILS.contains(&tail).then_some((length, Family::Bar));
    }
    for hose in HOSES {
        if let Some(rest) = name.strip_prefix(hose).and_then(|r| r.strip_prefix(' ')) {
            let number = rest.split(' ').next().unwrap_or("");
            return number.ends_with('L').then(|| Length::parse(number)).flatten().map(|l| (l, Family::Hose));
        }
    }
    None
}

/// Whether a part's geometry, `size` its extent in LDU on each axis, agrees
/// with the length its name gives: see the module's notes.
pub fn agrees(length: Length, family: Family, size: [f32; 3]) -> bool {
    let longest = size.iter().copied().fold(0.0, f32::max);
    let want = length.in_ldu();
    match family.build() {
        Build::Rigid => (longest - want).abs() <= SLACK_LDU,
        // Bent, it is shorter than it is long; never longer. A tube's end
        // bulges a little past its length.
        Build::Flexible => longest > 0.0 && longest <= want + SLACK_LDU * 2.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(d: &str) -> Option<String> {
        from_description(d).map(|(l, _)| l.label())
    }

    #[test]
    fn names_give_lengths_for_the_families_labelled() {
        assert_eq!(read("Technic Axle  4").as_deref(), Some("4"));
        assert_eq!(read("Technic Axle  5.5 with Stop Type 1").as_deref(), Some("5.5"));
        assert_eq!(read("Technic Axle  3 with Stud").as_deref(), Some("3"));
        assert_eq!(read("Technic Axle 10 Threaded").as_deref(), Some("10"));
        assert_eq!(read("Technic Axle  2 Notched").as_deref(), Some("2"));
        assert_eq!(read("Technic Axle Flexible 11").as_deref(), Some("11"));
        assert_eq!(read("Technic Beam  7").as_deref(), Some("7"));
        assert_eq!(read("Technic Beam  5 x  0.5 Liftarm with Axle Holes at Both Ends").as_deref(), Some("5"));
        assert_eq!(read("Technic Beam  2 Liftarm").as_deref(), Some("2"));
        assert_eq!(read("Technic Beam 15 with \"LO\" and \"HI\" on Dark Bluish Grey Sticker").as_deref(), Some("15"));
        assert_eq!(read("Bar  4L Lightsaber Blade").as_deref(), Some("4"));
        assert_eq!(read("Bar  3L with White Ends Pattern").as_deref(), Some("3"));
        assert_eq!(read("Bar  4.4L with Stop").as_deref(), Some("4.4"));
        assert_eq!(read("Hose Flexible  8.5L without Tabs").as_deref(), Some("8.5"));
        assert_eq!(read("Technic Pneumatic Tube 11L with End Bulges").as_deref(), Some("11"));
        assert_eq!(read("Technic Flex-System Hose 53L (1060LDU)").as_deref(), Some("53"));
        assert_eq!(read("Technic Ribbed Hose 17L").as_deref(), Some("17"));
    }

    #[test]
    fn shaped_and_fitted_parts_get_none() {
        for d in [
            "Brick  1 x  8",
            "Technic Brick  1 x 16 with Holes",
            "Technic Beam  3 x  5 Bent 90",
            "Technic Beam  3 x  3 T-shaped",
            "Technic Beam  3 with Panel Fairing Left with EV3 Sticker #13",
            "Technic Beam  2 Liftarm with Straight Ball Joint",
            "Technic Beam  9 Liftarm Offset with Boss",
            "Technic Axle Pin",
            "Technic Axle Joiner  3L",
            "Technic Axle  3L with Middle Perpendicular Pin Hole",
            "Technic Axle Flexible 26 with Axle 4.8L and Axle 2L on Ends",
            "Bar  1 x  8 x  2",
            "Bar  1.5L with Clip Type 3",
            "Hose Flexible End  1 x  1 x  0.667 with Tabs",
            "Technic Chain Link",
            "String Braided 11L with End Studs",
        ] {
            assert_eq!(read(d), None, "{d}");
        }
    }

    #[test]
    fn the_geometry_has_to_agree() {
        let seven = Length::studs(7);
        assert!(agrees(seven, Family::Beam, [140.0, 20.0, 20.0]));
        assert!(agrees(Length::studs(3), Family::Axle, [64.0, 8.0, 8.0]), "a stud on its end");
        assert!(!agrees(seven, Family::Beam, [180.0, 20.0, 20.0]));
        assert!(agrees(Length::studs(11), Family::Hose, [130.0, 90.0, 10.0]), "formed in a curve");
        assert!(!agrees(Length::studs(11), Family::Hose, [300.0, 10.0, 10.0]));
        assert_eq!(Length::parse("5.25"), None);
        assert_eq!(Length::parse("0"), None);
        assert_eq!(Length::studs(12).in_ldu(), 240.0);
    }
}
