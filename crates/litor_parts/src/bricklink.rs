//! BrickLink's part numbers against LDraw's, both ways.
//!
//! The two catalogues mostly agree, and LDraw says where they do not: a part
//! whose BrickLink number differs carries a `Bricklink <number>` keyword —
//! the mould variant `3070b` is BrickLink's `3070`, a printed `3001pr0001`
//! is a `pb` number there. Everything else here is read off that rule and the
//! library's own redirects, nothing is fetched or guessed:
//!
//! * **LDraw → BrickLink.** The keyword when there is one. Without one, a
//!   plain number (digits and at most one mould letter) is BrickLink's too —
//!   *unless another LDraw part's keyword claims that number*, in which case
//!   BrickLink's part of that number is the other one and this one is
//!   unsettled. A printed or patterned number with no keyword is unsettled.
//! * **BrickLink → LDraw.** The parts whose keyword names the number, then
//!   the part of that number, then wherever the library's `~Moved to` and
//!   alias stubs lead from it.
//!
//! [`Coverage`] counts how much of the library each rule settles; the
//! search ([`crate::search`]) and the parts list (`litor_build::bom`) both
//! read the one table.

use std::collections::HashMap;

use litor_model::PartId;

use crate::Catalog;

/// What BrickLink calls one LDraw part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToBrickLink {
    /// The library's `!KEYWORDS` name exactly this number.
    Noted(String),
    /// They name several — a sticker sheet used by two sets. The first is
    /// as good a guess as any, and a guess.
    Several(Vec<String>),
    /// A plain number the library notes nothing for: BrickLink uses the same.
    Same(String),
    /// A plain number another LDraw part's keyword claims: BrickLink's part
    /// of this number is that one (`by`), so this one's is not known.
    Taken { number: String, by: PartId },
    /// A printed or otherwise decorated number with no note.
    Unknown,
}

impl ToBrickLink {
    /// The number to write, settled or not.
    pub fn number_or<'a>(&'a self, designation: &'a str) -> &'a str {
        match self {
            Self::Noted(n) | Self::Same(n) => n,
            Self::Several(all) => all.first().map_or(designation, String::as_str),
            Self::Taken { number, .. } => number,
            Self::Unknown => designation,
        }
    }

    /// Whether the number can be trusted without a look.
    pub fn is_settled(&self) -> bool {
        matches!(self, Self::Noted(_) | Self::Same(_))
    }
}

/// How an LDraw part was reached from a BrickLink number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FromBrickLink {
    /// Its keyword names the number.
    Noted,
    /// It has the number itself, and no other part's keyword claims it.
    Same,
    /// A `~Moved to` or alias stub of that number leads to it.
    Redirect,
}

/// How much of the library each rule settles, over the parts the browser
/// lists.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Coverage {
    pub listed: usize,
    /// One keyword number.
    pub noted: usize,
    /// More than one.
    pub several: usize,
    /// A plain number, BrickLink's too.
    pub same: usize,
    /// A plain number another part's keyword claims.
    pub taken: usize,
    /// Nothing settles it.
    pub unknown: usize,
    /// Distinct BrickLink numbers the keywords name.
    pub bricklink_numbers: usize,
    /// Of those, the ones more than one listed LDraw part claims — moulds
    /// BrickLink does not tell apart.
    pub shared_numbers: usize,
}

impl Coverage {
    /// Listed parts with a number that needs no look.
    pub fn settled(&self) -> usize {
        self.noted + self.same
    }
}

/// The table, built once per catalog; see [`Catalog::bricklink_map`].
#[derive(Debug, Default)]
pub struct BrickLinkMap {
    /// A BrickLink number, lower-case, to the parts whose keyword names it:
    /// listed parts first, then by designation.
    claimed: HashMap<String, Vec<PartId>>,
    coverage: Coverage,
}

/// `3001`, `3070b`: digits, and at most one letter after them.
pub fn is_plain_number(part: &str) -> bool {
    let digits = part.trim_end_matches(|c: char| c.is_ascii_lowercase());
    !digits.is_empty() && digits.chars().all(|c| c.is_ascii_digit()) && part.len() - digits.len() <= 1
}

impl BrickLinkMap {
    pub fn build(catalog: &Catalog) -> Self {
        let mut claimed: HashMap<String, Vec<PartId>> = HashMap::new();
        for (i, entry) in catalog.entries.iter().enumerate() {
            for number in &entry.bricklink {
                let list = claimed.entry(number.to_lowercase()).or_default();
                let id = PartId(i as u16);
                if !list.contains(&id) {
                    list.push(id);
                }
            }
        }
        for list in claimed.values_mut() {
            list.sort_by_key(|id| (catalog.entries[id.0 as usize].hidden, catalog.designation(*id).len(), id.0));
        }
        let mut map = Self { claimed, coverage: Coverage::default() };

        let mut c = Coverage { bricklink_numbers: map.claimed.len(), ..Coverage::default() };
        c.shared_numbers = map
            .claimed
            .values()
            .filter(|ids| ids.iter().filter(|id| !catalog.entries[id.0 as usize].hidden).count() > 1)
            .count();
        for (id, ..) in catalog.browse() {
            c.listed += 1;
            match map.to_bricklink(catalog, id) {
                ToBrickLink::Noted(_) => c.noted += 1,
                ToBrickLink::Several(_) => c.several += 1,
                ToBrickLink::Same(_) => c.same += 1,
                ToBrickLink::Taken { .. } => c.taken += 1,
                ToBrickLink::Unknown => c.unknown += 1,
            }
        }
        map.coverage = c;
        map
    }

    pub fn coverage(&self) -> Coverage {
        self.coverage
    }

    /// BrickLink's number for an LDraw part.
    pub fn to_bricklink(&self, catalog: &Catalog, id: PartId) -> ToBrickLink {
        match catalog.bricklink_numbers(id) {
            [one] => return ToBrickLink::Noted(one.clone()),
            [_, _, ..] => return ToBrickLink::Several(catalog.bricklink_numbers(id).to_vec()),
            [] => {}
        }
        let designation = catalog.designation(id);
        if !is_plain_number(designation) {
            return ToBrickLink::Unknown;
        }
        match self.claimed.get(designation).and_then(|ids| ids.iter().find(|other| **other != id)) {
            Some(by) => ToBrickLink::Taken { number: designation.to_owned(), by: *by },
            None => ToBrickLink::Same(designation.to_owned()),
        }
    }

    /// The LDraw parts a BrickLink number can mean, best first. Hidden parts
    /// are followed to what they moved to rather than given back.
    pub fn to_ldraw(&self, catalog: &Catalog, number: &str) -> Vec<(PartId, FromBrickLink)> {
        let number = number.trim().to_lowercase();
        let mut out: Vec<(PartId, FromBrickLink)> = Vec::new();
        let push = |id: PartId, how: FromBrickLink, out: &mut Vec<(PartId, FromBrickLink)>| {
            if !catalog.entries[id.0 as usize].hidden && !out.iter().any(|(p, _)| *p == id) {
                out.push((id, how));
            }
        };
        let claimants = self.claimed.get(&number);
        for id in claimants.into_iter().flatten() {
            push(*id, FromBrickLink::Noted, &mut out);
        }
        if let Some(id) = catalog.find(&number)
            && !catalog.entries[id.0 as usize].hidden
            && catalog.bricklink_numbers(id).is_empty()
        {
            push(id, FromBrickLink::Same, &mut out);
        }
        if out.is_empty()
            && let Some(id) = catalog.follow_to_listed(&number)
        {
            push(id, FromBrickLink::Redirect, &mut out);
        }
        out
    }

    /// Whether any LDraw part's keyword names this number.
    pub fn is_claimed(&self, number: &str) -> bool {
        self.claimed.contains_key(&number.to_lowercase())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_number_is_digits_and_at_most_one_letter() {
        assert!(is_plain_number("3001") && is_plain_number("3070b"));
        assert!(!is_plain_number("3001ab") && !is_plain_number("abc") && !is_plain_number("") && !is_plain_number("3626cpr0001"));
    }

    #[test]
    fn the_procedural_catalog_maps_its_plain_numbers_to_themselves() {
        let c = Catalog::new();
        let map = BrickLinkMap::build(&c);
        let id = c.find("3001").expect("3001");
        assert_eq!(map.to_bricklink(&c, id), ToBrickLink::Same("3001".into()));
        assert_eq!(map.to_ldraw(&c, "3001"), vec![(id, FromBrickLink::Same)]);
        assert_eq!(map.coverage().listed, c.len());
        assert_eq!(map.coverage().same, c.len(), "every procedural number is plain");
    }

    #[test]
    fn the_library_maps_both_ways_and_says_how_much() {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            crate::skip::no_library();
            return;
        }
        let map = c.bricklink_map();
        let tile = c.find("3070b").expect("3070b");
        assert_eq!(map.to_bricklink(c, tile), ToBrickLink::Noted("3070".into()));
        // BrickLink's 3070 is LDraw's 3070b, not the `~Moved to 3070a` stub
        // LDraw keeps under that number.
        assert_eq!(map.to_ldraw(c, "3070").first().map(|(id, _)| c.designation(*id)), Some("3070b"));
        let brick = c.find("3001").expect("3001");
        assert_eq!(map.to_bricklink(c, brick), ToBrickLink::Same("3001".into()));
        assert_eq!(map.to_ldraw(c, "3001").first().map(|(id, _)| *id), Some(brick));
        // A number only a redirect knows: 3023 moved to 3023b.
        let plate = c.find("3023b").expect("3023b");
        assert!(map.to_ldraw(c, "3023").iter().any(|(id, _)| *id == plate), "{:?}", map.to_ldraw(c, "3023"));

        let cov = map.coverage();
        assert_eq!(cov.noted + cov.several + cov.same + cov.taken + cov.unknown, cov.listed);
        assert!(cov.settled() * 10 > cov.listed * 7, "{cov:?}");
        eprintln!(
            "BrickLink map over {} listed parts: {} noted, {} several, {} same number, {} taken by another part, {} unknown — {:.1}% settled; {} BrickLink numbers named, {} shared by more than one part",
            cov.listed,
            cov.noted,
            cov.several,
            cov.same,
            cov.taken,
            cov.unknown,
            100.0 * cov.settled() as f64 / cov.listed.max(1) as f64,
            cov.bricklink_numbers,
            cov.shared_numbers,
        );
    }
}
