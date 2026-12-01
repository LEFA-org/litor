//! What the parts browser does to a list once it has one: the order it is
//! shown in, and the colour it can be held to.
//!
//! Both are here rather than in the interface so they are the same for
//! every list — the library's, a favourite's, a palette's — and testable
//! without one.

use std::cmp::Ordering;

use litor_model::PartId;
use serde::{Deserialize, Serialize};

use crate::Catalog;

/// The order the browser lists parts in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum Sort {
    /// As found: the best match first while searching; with no search the
    /// plainest parts first (certified, shortest name), or a list's own
    /// order.
    #[default]
    Relevance,
    /// By part number, the way a person counts: 3001 before 3010 before
    /// 30010.
    Number,
    /// By name, numbers in it counted: "Brick 1 x 2" before "Brick 1 x 10".
    Name,
    /// By the stud footprint the name gives, smallest first, then height;
    /// a part whose name gives no size after every one that does.
    Size,
}

impl Sort {
    pub const ALL: [Sort; 4] = [Sort::Relevance, Sort::Number, Sort::Name, Sort::Size];
}

/// Two texts compared with the runs of digits in them read as numbers.
pub fn natural_cmp(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return Ordering::Equal,
            (None, Some(_)) => return Ordering::Less,
            (Some(_), None) => return Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let da = a.iter().take_while(|c| c.is_ascii_digit()).count();
                let db = b.iter().take_while(|c| c.is_ascii_digit()).count();
                let (na, nb) = (trim_zeros(&a[..da]), trim_zeros(&b[..db]));
                // A longer number, leading zeros aside, is a bigger one; the
                // same length compares digit by digit.
                let by_value = na.len().cmp(&nb.len()).then_with(|| na.cmp(nb));
                if by_value != Ordering::Equal {
                    return by_value;
                }
                (a, b) = (&a[da..], &b[db..]);
            }
            (Some(x), Some(y)) => {
                let by_char = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if by_char != Ordering::Equal {
                    return by_char;
                }
                (a, b) = (&a[1..], &b[1..]);
            }
        }
    }
}

fn trim_zeros(digits: &[u8]) -> &[u8] {
    let zeros = digits.iter().take_while(|c| **c == b'0').count();
    &digits[zeros.min(digits.len().saturating_sub(1))..]
}

/// Whether a part was made in a colour, by the colour list.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Made {
    Yes,
    No,
    /// The colour list says nothing about this part: a printed one, one too
    /// new or too rare for it, or there is no list at all.
    Unknown,
}

impl Catalog {
    /// Put `items` in `sort`'s order; `part` says which part each is.
    /// Stable: what ties keeps the order it came in.
    pub fn sort_parts<T>(&self, items: &mut [T], part: impl Fn(&T) -> PartId, sort: Sort) {
        match sort {
            Sort::Relevance => {}
            Sort::Number => items.sort_by(|a, b| natural_cmp(self.designation(part(a)), self.designation(part(b)))),
            Sort::Name => items.sort_by(|a, b| {
                let (a, b) = (part(a), part(b));
                natural_cmp(self.description(a), self.description(b))
                    .then_with(|| natural_cmp(self.designation(a), self.designation(b)))
            }),
            Sort::Size => {
                let index = self.search_index();
                let key = |id: PartId| -> Option<(u32, u32)> {
                    let size = index.named_size(id)?;
                    // Hundredths of a stud: 0.667 of a brick is a height too.
                    let units = |n: f32| (n * 100.0).round().max(0.0) as u32;
                    let footprint = units(size[0]) * units(size[1]);
                    let height = size.get(2).map_or(0, |h| units(*h));
                    Some((footprint, height))
                };
                items.sort_by(|a, b| {
                    let (a, b) = (part(a), part(b));
                    match (key(a), key(b)) {
                        (Some(x), Some(y)) => x.cmp(&y),
                        (Some(_), None) => Ordering::Less,
                        (None, Some(_)) => Ordering::Greater,
                        (None, None) => Ordering::Equal,
                    }
                    .then_with(|| natural_cmp(self.description(a), self.description(b)))
                });
            }
        }
    }

    /// Whether `part` was made in `colour`, by the colour list. A mould
    /// variant counts as its base number, as [`Catalog::colors_for`] matches
    /// it.
    pub fn made_in(&self, part: PartId, colour: u16) -> Made {
        match self.colors_for(part) {
            Some((colours, _)) if colours.contains(&colour) => Made::Yes,
            Some(_) => Made::No,
            None => Made::Unknown,
        }
    }

    /// Keep only what may have been made in `colour`: a part the colour
    /// list says was never made in it goes, one it says nothing about
    /// stays. Returns how many of those that stayed it says nothing about.
    pub fn keep_made_in<T>(&self, items: &mut Vec<T>, part: impl Fn(&T) -> PartId, colour: u16) -> usize {
        let mut unknown = 0;
        items.retain(|item| match self.made_in(part(item), colour) {
            Made::Yes => true,
            Made::No => false,
            Made::Unknown => {
                unknown += 1;
                true
            }
        });
        unknown
    }

    /// Use this colour list rather than the one found on disk — for a test,
    /// or a tool holding a list of its own.
    pub fn with_availability(mut self, availability: crate::availability::Availability) -> Self {
        self.availability = Some(std::sync::Arc::new(availability));
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_text_count_as_numbers() {
        let mut v = vec!["30010", "3010", "3001", "3001p01", "3001b", "300", "3"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["3", "300", "3001", "3001b", "3001p01", "3010", "30010"]);
        let mut v = vec!["Brick 1 x 10", "Brick 1 x 2", "brick 1 x 1", "Arch 1 x 4"];
        v.sort_by(|a, b| natural_cmp(a, b));
        assert_eq!(v, ["Arch 1 x 4", "brick 1 x 1", "Brick 1 x 2", "Brick 1 x 10"]);
        assert_eq!(natural_cmp("007", "7"), Ordering::Equal);
    }

    fn ids(c: &Catalog, numbers: &[&str]) -> Vec<PartId> {
        numbers.iter().map(|n| c.find(n).unwrap()).collect()
    }

    fn numbers(c: &Catalog, parts: &[PartId]) -> Vec<String> {
        parts.iter().map(|p| c.designation(*p).to_owned()).collect()
    }

    #[test]
    fn each_sort_puts_the_parts_in_its_order() {
        let c = Catalog::new();
        let mut parts = ids(&c, &["3001", "3024", "3069b", "2456", "3005", "87079"]);
        let before = parts.clone();
        c.sort_parts(&mut parts, |p| *p, Sort::Relevance);
        assert_eq!(parts, before, "relevance keeps the order found");

        c.sort_parts(&mut parts, |p| *p, Sort::Number);
        assert_eq!(numbers(&c, &parts), ["2456", "3001", "3005", "3024", "3069b", "87079"]);

        c.sort_parts(&mut parts, |p| *p, Sort::Name);
        assert_eq!(
            parts.iter().map(|p| c.description(*p)).collect::<Vec<_>>(),
            ["Brick 1 x 1", "Brick 2 x 4", "Brick 2 x 6", "Plate 1 x 1", "Tile 1 x 2", "Tile 2 x 4"]
        );

        c.sort_parts(&mut parts, |p| *p, Sort::Size);
        // One stud, then two, then eight, then twelve; a tie by name.
        assert_eq!(numbers(&c, &parts), ["3005", "3024", "3069b", "3001", "87079", "2456"]);
    }

    /// A colour list of three parts: 3001 in red and black, 3024 in black
    /// only, and nothing at all about 3069b.
    fn with_colours() -> Catalog {
        let colours = "id,name,rgb,is_trans\n0,Black,05131D,False\n4,Red,C91A09,False\n";
        let elements = "element_id,part_num,color_id,design_id\n1,3001,4,3001\n2,3001,0,3001\n3,3024,0,3024\n";
        let table = litor_ldraw::ColorTable::parse(
            "0 !COLOUR Black CODE 0 VALUE #1B2A34 EDGE #808080\n0 !COLOUR Red CODE 4 VALUE #B40000 EDGE #333333\n",
        );
        Catalog::new().with_availability(crate::availability::Availability::parse(colours, elements, &table))
    }

    #[test]
    fn a_part_never_made_in_the_colour_is_left_out_and_one_unknown_stays() {
        let c = with_colours();
        let (brick, plate, tile) = (c.find("3001").unwrap(), c.find("3024").unwrap(), c.find("3069b").unwrap());
        assert_eq!(c.made_in(brick, 4), Made::Yes);
        assert_eq!(c.made_in(plate, 4), Made::No);
        assert_eq!(c.made_in(tile, 4), Made::Unknown);

        let mut parts = vec![brick, plate, tile];
        let unknown = c.keep_made_in(&mut parts, |p| *p, 4);
        assert_eq!(parts, [brick, tile], "the plate was never red; the tile may have been");
        assert_eq!(unknown, 1);

        let mut parts = vec![brick, plate, tile];
        assert_eq!(c.keep_made_in(&mut parts, |p| *p, 0), 1);
        assert_eq!(parts, [brick, plate, tile], "all of them in black, or not known not to be");
    }

    #[test]
    fn without_a_colour_list_nothing_is_left_out() {
        let c = Catalog::new();
        let mut parts = c.search("", None, usize::MAX).0;
        let n = parts.len();
        assert_eq!(c.keep_made_in(&mut parts, |p| *p, 4), n);
        assert_eq!(parts.len(), n);
    }
}
