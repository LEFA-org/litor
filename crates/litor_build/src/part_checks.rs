//! What the web found out about the parts of a revision, matched to the lines
//! of a parts list.
//!
//! The pure half. Nothing here asks anyone anything: [`Checks`] is plain data
//! handed in by whoever fetched it (the desktop app, from LEFA, on a click).
//! A check is for one *revision* of the project; deciding whether the model
//! on screen still is that revision is the caller's job, and a line without a
//! check is "not checked", never "fine".
//!
//! A check line names a part the way the web has it. It is matched to a list
//! line by (LDraw part, LDraw colour) first, and only when that finds nothing
//! by (BrickLink part, BrickLink colour), through the same tables the prices
//! use ([`crate::cost::key_of`]), so a line whose BrickLink number is not
//! settled is never matched on a guess.

use std::collections::HashMap;

use crate::bom::{Bom, BomLine, part_number};

/// How a line stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Status {
    Ok,
    Scarce,
    Unavailable,
    Substitute,
    #[default]
    Unknown,
}

impl Status {
    /// A line to look at: scarce, unavailable, or with a stand-in.
    pub fn is_problem(self) -> bool {
        matches!(self, Self::Scarce | Self::Unavailable | Self::Substitute)
    }

    /// Which of two checks of the same line wins: the worse news.
    fn severity(self) -> u8 {
        match self {
            Self::Unknown => 0,
            Self::Ok => 1,
            Self::Scarce => 2,
            Self::Substitute => 3,
            Self::Unavailable => 4,
        }
    }
}

/// A stand-in the web suggests. A missing half is "the same as the line's".
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct StandIn {
    pub part: String,
    pub color: Option<u16>,
}

/// One checked line.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Check {
    /// LDraw part number; may be empty when the web only has BrickLink's.
    pub part: String,
    pub color: Option<u16>,
    pub bl_part: String,
    pub bl_color: Option<u32>,
    pub quantity: Option<u32>,
    pub status: Status,
    pub note: String,
    pub stand_in: Option<StandIn>,
}

impl Check {
    /// A check that changes what is bought: the line cannot be had, or a
    /// stand-in is suggested for a line that has a problem.
    pub fn is_flag(&self) -> bool {
        self.status == Status::Unavailable || (self.stand_in.is_some() && self.status.is_problem())
    }
}

/// A whole answer: which revision, when, by whom, and its lines.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Checks {
    pub revision: Option<u32>,
    pub checked_at: String,
    pub source: String,
    pub lines: Vec<Check>,
}

/// What a line of a list is, for matching.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Probe {
    /// LDraw part number, as [`part_number`] writes it.
    pub part: String,
    pub color: u16,
    /// BrickLink's part and colour, when both are settled.
    pub bricklink: Option<(String, u32)>,
}

impl Probe {
    pub fn of_line(line: &BomLine) -> Self {
        Self { part: part_number(&line.part), color: line.color, bricklink: crate::cost::key_of(line).ok() }
    }
}

/// How a check was found for a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Matched {
    /// By LDraw part and colour.
    LDraw,
    /// By BrickLink part and colour.
    BrickLink,
}

/// The checks of an answer, ready to be looked up.
#[derive(Debug, Default)]
pub struct Index<'a> {
    by_ldraw: HashMap<(String, u16), &'a Check>,
    by_bricklink: HashMap<(String, u32), &'a Check>,
}

impl<'a> Index<'a> {
    pub fn new(checks: &'a Checks) -> Self {
        let mut index = Self::default();
        for c in &checks.lines {
            let part = part_number(&c.part);
            if let (false, Some(color)) = (part.is_empty(), c.color) {
                keep(&mut index.by_ldraw, (part.clone(), color), c);
            }
            let bl_part = c.bl_part.trim().to_ascii_lowercase();
            // A line that gives BrickLink's colour is found by it; one that
            // gives only LDraw's is found by that colour's BrickLink number.
            let bl_color = c.bl_color.or_else(|| c.color.and_then(litor_parts::bricklink_colours::bricklink_for));
            if let (false, Some(bl_color)) = (bl_part.is_empty(), bl_color) {
                keep(&mut index.by_bricklink, (bl_part, bl_color), c);
            }
        }
        index
    }

    /// The check for a line, and how it was found.
    pub fn find(&self, probe: &Probe) -> Option<(&'a Check, Matched)> {
        if let Some(c) = self.by_ldraw.get(&(probe.part.clone(), probe.color)) {
            return Some((c, Matched::LDraw));
        }
        let (part, color) = probe.bricklink.as_ref()?;
        self.by_bricklink.get(&(part.to_ascii_lowercase(), *color)).map(|c| (*c, Matched::BrickLink))
    }
}

/// Two checks of one key: the worse news stays.
fn keep<'a, K: std::hash::Hash + Eq>(map: &mut HashMap<K, &'a Check>, key: K, check: &'a Check) {
    match map.get(&key) {
        Some(old) if old.status.severity() >= check.status.severity() => {}
        _ => {
            map.insert(key, check);
        }
    }
}

/// A line of a list the web has something to say that changes what is
/// bought: it cannot be had, or a stand-in is suggested.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Flag {
    /// Index into the list's lines.
    pub line: usize,
    pub status: Status,
    pub note: String,
    pub stand_in: Option<StandIn>,
}

impl Flag {
    /// The line cannot be had at all: the one thing a person may choose to
    /// leave out.
    pub fn is_unavailable(&self) -> bool {
        self.status == Status::Unavailable
    }
}

/// The lines of `bom` that are unavailable or have a stand-in, in list order.
pub fn flags(bom: &Bom, index: &Index<'_>) -> Vec<Flag> {
    bom.lines
        .iter()
        .enumerate()
        .filter_map(|(line, l)| {
            let (check, _) = index.find(&Probe::of_line(l))?;
            check.is_flag().then(|| Flag { line, status: check.status, note: check.note.clone(), stand_in: check.stand_in.clone() })
        })
        .collect()
}

/// The list without the lines at `drop` (indices into its lines).
pub fn without(bom: &Bom, drop: &[usize]) -> Bom {
    Bom { lines: bom.lines.iter().enumerate().filter(|(i, _)| !drop.contains(i)).map(|(_, l)| l.clone()).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bom::Origin;

    fn line(part: &str, color: u16, origin: Origin) -> BomLine {
        BomLine {
            part: part.into(),
            color,
            color_name: format!("Colour {color}"),
            qty: 2,
            description: format!("Part {part}"),
            origin,
            bricklink: Vec::new(),
            bricklink_taken_by: None,
        }
    }

    fn check(part: &str, color: Option<u16>, status: Status) -> Check {
        Check { part: part.into(), color, status, ..Check::default() }
    }

    #[test]
    fn a_line_is_found_by_its_ldraw_part_and_colour_first() {
        let checks = Checks {
            lines: vec![
                // The BrickLink numbers would point at the other one.
                Check { bl_part: "3001".into(), bl_color: Some(5), status: Status::Scarce, ..check("3001", Some(4), Status::Ok) },
                check("3001", Some(1), Status::Unavailable),
            ],
            ..Checks::default()
        };
        let index = Index::new(&checks);
        let red = Probe::of_line(&line("3001", 4, Origin::Library));
        let (c, how) = index.find(&red).unwrap();
        assert_eq!((c.status, how), (Status::Scarce, Matched::LDraw), "found by LDraw, though BrickLink numbers are there too");
        let blue = Probe::of_line(&line("3001", 1, Origin::Library));
        assert_eq!(index.find(&blue).unwrap().0.status, Status::Unavailable);
        assert!(index.find(&Probe::of_line(&line("3001", 14, Origin::Library))).is_none(), "another colour has no check");
        assert!(index.find(&Probe::of_line(&line("3002", 4, Origin::Library))).is_none());
    }

    #[test]
    fn a_dat_suffix_and_case_do_not_matter() {
        let checks = Checks { lines: vec![check("3626CPR0001.DAT", Some(14), Status::Scarce)], ..Checks::default() };
        let probe = Probe { part: "3626cpr0001".into(), color: 14, bricklink: None };
        assert!(Index::new(&checks).find(&probe).is_some());
    }

    #[test]
    fn a_line_with_only_brickline_numbers_is_found_through_the_tables() {
        // LDraw 4 is BrickLink 5 (Red).
        let checks = Checks {
            lines: vec![Check { bl_part: "3001".into(), bl_color: Some(5), status: Status::Unavailable, ..Check::default() }],
            ..Checks::default()
        };
        let index = Index::new(&checks);
        let probe = Probe::of_line(&line("3001", 4, Origin::Library));
        let (c, how) = index.find(&probe).expect("by BrickLink's numbers");
        assert_eq!((c.status, how), (Status::Unavailable, Matched::BrickLink));
        // The same line in blue is another BrickLink colour: no check.
        assert!(index.find(&Probe::of_line(&line("3001", 1, Origin::Library))).is_none());
    }

    #[test]
    fn a_check_with_ldraw_colour_only_still_meets_a_line_by_brickline_part() {
        // The web knows the BrickLink part but gave LDraw's colour code.
        let checks = Checks {
            lines: vec![Check { bl_part: "3001".into(), color: Some(4), status: Status::Scarce, ..Check::default() }],
            ..Checks::default()
        };
        let probe = Probe::of_line(&line("3001", 4, Origin::Library));
        assert_eq!(Index::new(&checks).find(&probe).unwrap().1, Matched::BrickLink);
    }

    #[test]
    fn a_line_whose_brickline_number_is_not_settled_is_never_matched_by_it() {
        // A part no library has: no settled BrickLink number, so only an
        // LDraw match could find it.
        let checks = Checks {
            lines: vec![Check { bl_part: "9999".into(), bl_color: Some(5), status: Status::Unavailable, ..Check::default() }],
            ..Checks::default()
        };
        let probe = Probe::of_line(&line("9999", 4, Origin::Missing));
        assert_eq!(probe.bricklink, None);
        assert!(Index::new(&checks).find(&probe).is_none());
    }

    #[test]
    fn of_two_checks_of_one_line_the_worse_news_stays() {
        let checks = Checks { lines: vec![check("3001", Some(4), Status::Ok), check("3001", Some(4), Status::Unavailable), check("3001", Some(4), Status::Scarce)], ..Checks::default() };
        let probe = Probe { part: "3001".into(), color: 4, bricklink: None };
        assert_eq!(Index::new(&checks).find(&probe).unwrap().0.status, Status::Unavailable);
    }

    #[test]
    fn flags_are_the_unavailable_lines_and_the_ones_with_a_stand_in() {
        let checks = Checks {
            lines: vec![
                check("3001", Some(4), Status::Ok),
                Check { note: "No source".into(), ..check("3023", Some(14), Status::Unavailable) },
                Check { stand_in: Some(StandIn { part: "3020".into(), color: Some(14) }), ..check("3024", Some(4), Status::Substitute) },
                Check { stand_in: Some(StandIn { part: "3020".into(), color: None }), ..check("3022", Some(4), Status::Scarce) },
                check("3710", Some(4), Status::Scarce),
                // A stand-in on a line that is fine is no flag.
                Check { stand_in: Some(StandIn { part: "x".into(), color: None }), ..check("3005", Some(4), Status::Ok) },
            ],
            ..Checks::default()
        };
        let bom = Bom {
            lines: [("3001", 4), ("3023", 14), ("3024", 4), ("3022", 4), ("3710", 4), ("3005", 4), ("3666", 4)]
                .into_iter()
                .map(|(p, c)| line(p, c, Origin::Library))
                .collect(),
        };
        let found = flags(&bom, &Index::new(&checks));
        assert_eq!(found.iter().map(|f| (f.line, f.status)).collect::<Vec<_>>(), [(1, Status::Unavailable), (2, Status::Substitute), (3, Status::Scarce)]);
        assert!(found[0].is_unavailable() && found[0].note == "No source");
        assert_eq!(found[1].stand_in, Some(StandIn { part: "3020".into(), color: Some(14) }));
    }

    #[test]
    fn leaving_lines_out_takes_exactly_those() {
        let bom = Bom { lines: vec![line("3001", 4, Origin::Library), line("3023", 14, Origin::Library), line("3024", 4, Origin::Library)] };
        let kept = without(&bom, &[1]);
        assert_eq!(kept.lines.iter().map(|l| l.part.as_str()).collect::<Vec<_>>(), ["3001", "3024"]);
        assert_eq!(without(&bom, &[]), bom);
    }
}
