//! The colour a part is usually seen in.
//!
//! A part placed without being asked a colour should arrive in the one it most
//! often comes in: a pin black, a wheel light bluish grey, not whatever was
//! last in hand. "Most often" is measured, not guessed: `data/usual_colours.tsv`
//! is Rebrickable's inventories counted, part by part, by
//! `cargo run --release -p litor_parts --example usual_colours` (see its notes
//! for the counting rules). The table is data this crate carries; unlike
//! [`availability`](crate::availability) it needs nothing downloaded to use.
//!
//! A part the table has no row for takes the colour its place in the browser's
//! tree is usually seen in, and failing that [`FALLBACK`].

use std::collections::HashMap;
use std::sync::OnceLock;

use litor_model::PartId;

use crate::Catalog;
use crate::taxonomy::Leaf;

/// Light bluish grey: what a part takes when nothing is known of it, and the
/// colour the part thumbnails are drawn in.
pub const FALLBACK: u16 = 71;

const TABLE: &str = include_str!("../data/usual_colours.tsv");

struct Table {
    parts: HashMap<&'static str, u16>,
    leaves: HashMap<&'static str, u16>,
}

fn table() -> &'static Table {
    static TABLE_ONCE: OnceLock<Table> = OnceLock::new();
    TABLE_ONCE.get_or_init(|| {
        let mut parts = HashMap::new();
        let mut leaves = HashMap::new();
        for line in TABLE.lines().filter(|l| !l.starts_with('#')) {
            let mut cols = line.split('\t');
            let (Some(kind), Some(key), Some(code)) = (cols.next(), cols.next(), cols.next()) else { continue };
            let Ok(code) = code.trim().parse::<u16>() else { continue };
            match kind {
                "part" => {
                    parts.insert(key, code);
                }
                "leaf" => {
                    leaves.insert(key, code);
                }
                _ => {}
            }
        }
        Table { parts, leaves }
    })
}

/// The usual colour of the part numbered `designation`, which the browser's
/// tree files under `leaf`.
pub fn usual_colour_of(designation: &str, leaf: Leaf) -> u16 {
    let table = table();
    if let Some(code) = table.parts.get(designation) {
        return *code;
    }
    // A trailing mould-variant letter: `3023b` counts as `3023`, as it does
    // for the colour lists.
    let base = designation.trim_end_matches(|c: char| c.is_ascii_lowercase());
    if base.len() + 1 == designation.len()
        && !base.is_empty()
        && let Some(code) = table.parts.get(base)
    {
        return *code;
    }
    table.leaves.get(leaf.key()).copied().unwrap_or(FALLBACK)
}

/// Whether the part numbered `designation` is one the table has a row for,
/// which is to say one that is in Rebrickable's set inventories at all: a
/// part that real sets use, as against the printed and sticker variants and
/// the rarities that fill most of the library. A mould-variant letter counts
/// as its base part.
pub fn in_sets(designation: &str) -> bool {
    let table = table();
    if table.parts.contains_key(designation) {
        return true;
    }
    let base = designation.trim_end_matches(|c: char| c.is_ascii_lowercase());
    base.len() + 1 == designation.len() && !base.is_empty() && table.parts.contains_key(base)
}

impl Catalog {
    /// Whether real sets use `id` ([`in_sets`]): a prior for "which part
    /// could this photograph show", not a ranking.
    pub fn in_sets(&self, id: PartId) -> bool {
        in_sets(self.designation(id))
    }

    /// The colour `id` is most often made in — what a part new to the model
    /// takes when no colour was asked for.
    pub fn usual_colour(&self, id: PartId) -> u16 {
        usual_colour_of(self.designation(id), self.leaf(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_names_the_colours_a_builder_would() {
        // Technic pins are black in every set that has one; axles mostly so.
        assert_eq!(usual_colour_of("2780", Leaf::Pins), 0);
        assert_eq!(usual_colour_of("3705", Leaf::Axles), 0);
        // Tyres are black, whatever the wheel inside them is.
        assert_eq!(usual_colour_of("3641", Leaf::WheelsTyres), 0);
    }

    #[test]
    fn a_part_real_sets_use_is_told_from_a_rarity() {
        assert!(in_sets("3001") && in_sets("3069b") && in_sets("2780"));
        assert!(!in_sets("3001p01") && !in_sets("no-such-part"));
    }

    #[test]
    fn a_variant_letter_follows_its_base_part() {
        assert_eq!(usual_colour_of("2780z", Leaf::Pins), usual_colour_of("2780", Leaf::Pins));
    }

    #[test]
    fn a_part_the_table_does_not_know_takes_its_places_colour_then_the_fallback() {
        let leafy = usual_colour_of("no-such-part", Leaf::Pins);
        assert_eq!(leafy, table().leaves["Pins"]);
        assert!(table().parts.len() > 1000, "the table is the measured one, not a stub");
    }
}
