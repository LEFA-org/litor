//! BrickLink's colour numbers, in LDraw's.
//!
//! BrickLink and LDraw number colours differently (BrickLink's 5 is Red,
//! LDraw's 5 is Dark Pink), and what BrickLink's catalogue says about a part
//! — the colours it is sold in — is in BrickLink's numbers. This turns them
//! into LDraw's, from `data/bricklink_colours.tsv`: Rebrickable's colour
//! list gives each colour's BrickLink number, and agrees with LEGO's own
//! table everywhere the two overlap. Rebuilt by
//! `cargo run --release -p litor_parts --example bricklink_colours`.
//!
//! A BrickLink colour with no LDraw counterpart is simply not here: there is
//! nothing to show it as.

use std::collections::HashMap;
use std::sync::OnceLock;

const TABLE: &str = include_str!("../data/bricklink_colours.tsv");

struct Table {
    to_ldraw: HashMap<u32, u16>,
    to_bricklink: HashMap<u16, u32>,
}

fn table() -> &'static Table {
    static ONCE: OnceLock<Table> = OnceLock::new();
    ONCE.get_or_init(|| {
        let mut to_ldraw = HashMap::new();
        let mut to_bricklink = HashMap::new();
        for line in TABLE.lines().filter(|l| !l.starts_with('#')) {
            let mut cols = line.split('\t');
            let (Some(bl), Some(ldraw)) = (cols.next(), cols.next()) else { continue };
            let (Ok(bl), Ok(ldraw)) = (bl.trim().parse::<u32>(), ldraw.trim().parse::<u16>()) else { continue };
            to_ldraw.insert(bl, ldraw);
            to_bricklink.entry(ldraw).or_insert(bl);
        }
        Table { to_ldraw, to_bricklink }
    })
}

/// The LDraw colour for a BrickLink colour number.
pub fn ldraw_for(bricklink: u32) -> Option<u16> {
    table().to_ldraw.get(&bricklink).copied()
}

/// A BrickLink colour number for an LDraw colour (the lowest, when several
/// LDraw colours share one).
pub fn bricklink_for(ldraw: u16) -> Option<u32> {
    table().to_bricklink.get(&ldraw).copied()
}

/// How many colours are paired.
pub fn len() -> usize {
    table().to_ldraw.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_common_colours_pair_the_way_the_colour_guides_have_them() {
        // Black, white, red, blue, light and dark bluish grey, reddish brown.
        for (bl, ldraw) in [(11, 0), (1, 15), (5, 4), (7, 1), (86, 71), (85, 72), (88, 70), (3, 14)] {
            assert_eq!(ldraw_for(bl), Some(ldraw), "BrickLink {bl}");
            assert_eq!(bricklink_for(ldraw), Some(bl), "LDraw {ldraw}");
        }
    }

    #[test]
    fn the_numbers_are_not_the_same_numbers() {
        assert_eq!(ldraw_for(5), Some(4), "BrickLink 5 is Red, LDraw 4");
        assert_ne!(ldraw_for(4), Some(4), "BrickLink 4 is Orange");
    }

    #[test]
    fn most_of_brickliks_colours_are_paired() {
        assert!(len() > 150, "{} paired", len());
    }
}
