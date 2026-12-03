//! Count which colour each part most often comes in, from Rebrickable's
//! inventories, and write `crates/litor_parts/data/usual_colours.tsv`.
//!
//! ```text
//! LITOR_LDRAW_PATH=~/ldraw cargo run --release -p litor_parts --example usual_colours -- <dump dir>
//! ```
//!
//! `<dump dir>` holds the unzipped `colors.csv`, `inventories.csv`, `sets.csv`
//! and `inventory_parts.csv` from <https://rebrickable.com/downloads/>.
//!
//! The rules, so the table can be rebuilt and argued with:
//!
//! * Spare parts are not counted; a part is counted by quantity.
//! * A part is judged on sets from `RECENT_FROM` on, which is what is in shops
//!   and boxes now — Light Gray, say, was last made in 2003 — unless fewer than
//!   `MIN_RECENT` of it were made since, in which case on every set.
//! * A part made fewer than `MIN_ALL` times in all gets no row: its place in
//!   the browser's tree answers for it.
//! * Colours are Rebrickable's, mapped to LDraw's the way the colour lists map
//!   them. A part with no Rebrickable counterpart (most printed ones) gets no
//!   row either.
//! * A tie goes to the lower colour code, so the file is the same every run.

use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;

use litor_parts::availability::{Availability, CrossReference};

const RECENT_FROM: u32 = 2015;
const MIN_RECENT: u32 = 50;
const MIN_ALL: u32 = 25;

type Counts = HashMap<u16, u32>;

fn read(dir: &std::path::Path, name: &str) -> String {
    std::fs::read_to_string(dir.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn top(counts: &Counts) -> Option<u16> {
    counts.iter().max_by(|a, b| a.1.cmp(b.1).then(b.0.cmp(a.0))).map(|(code, _)| *code)
}

fn main() {
    let dir = PathBuf::from(std::env::args().nth(1).expect("the folder of the unzipped dump"));
    let catalog = litor_parts::Catalog::with_default_ldraw();
    assert!(catalog.has_ldraw(), "needs the LDraw library: set LITOR_LDRAW_PATH");
    let ldraw = std::env::var("LITOR_LDRAW_PATH").expect("LITOR_LDRAW_PATH");
    let table = litor_ldraw::ColorTable::parse(
        &std::fs::read_to_string(PathBuf::from(ldraw).join("LDConfig.ldr")).expect("LDConfig.ldr"),
    );
    let colours = Availability::parse_with(&read(&dir, "colors.csv"), "", &table, CrossReference::installed());

    // Set number → year. A set's name may hold commas, so the year is read
    // from the right: the last fields are year, theme, parts and image.
    let mut year_of: HashMap<String, u32> = HashMap::new();
    for line in read(&dir, "sets.csv").lines().skip(1) {
        let mut tail = line.rsplitn(4, ',');
        let (_img, _parts, _theme, head) = (tail.next(), tail.next(), tail.next(), tail.next());
        let Some(head) = head else { continue };
        let year = head.rsplit(',').next().and_then(|y| y.trim().parse().ok());
        let set = head.split(',').next();
        if let (Some(set), Some(year)) = (set, year) {
            year_of.insert(set.to_owned(), year);
        }
    }
    // Inventory id → year of its set.
    let mut inventory_year: HashMap<String, u32> = HashMap::new();
    for line in read(&dir, "inventories.csv").lines().skip(1) {
        let cols: Vec<&str> = line.split(',').collect();
        if let [id, _version, set] = cols[..]
            && let Some(year) = year_of.get(set)
        {
            inventory_year.insert(id.to_owned(), *year);
        }
    }

    // Rebrickable part number → (recent counts, all counts), by LDraw colour.
    let mut by_part: HashMap<String, (Counts, Counts)> = HashMap::new();
    for line in read(&dir, "inventory_parts.csv").lines().skip(1) {
        let cols: Vec<&str> = line.splitn(6, ',').collect();
        let [inventory, part, colour, quantity, spare, ..] = cols[..] else { continue };
        if spare == "True" {
            continue;
        }
        let (Ok(colour), Ok(quantity)) = (colour.parse::<u32>(), quantity.parse::<u32>()) else { continue };
        let Some(code) = colours.ldraw_code(colour) else { continue };
        let entry = by_part.entry(part.to_owned()).or_default();
        *entry.1.entry(code).or_default() += quantity;
        if inventory_year.get(inventory).is_some_and(|y| *y >= RECENT_FROM) {
            *entry.0.entry(code).or_default() += quantity;
        }
    }

    let pick = |designation: &str| -> Option<Counts> {
        let base = designation.trim_end_matches(|c: char| c.is_ascii_lowercase());
        let variant = (base.len() + 1 == designation.len() && !base.is_empty()).then(|| by_part.get(base)).flatten();
        let found = by_part.get(designation).or(variant)?;
        let all: u32 = found.1.values().sum();
        let recent: u32 = found.0.values().sum();
        if all < MIN_ALL {
            return None;
        }
        Some(if recent >= MIN_RECENT { found.0.clone() } else { found.1.clone() })
    };

    let mut part_rows: BTreeMap<String, u16> = BTreeMap::new();
    let mut leaf_counts: BTreeMap<&'static str, Counts> = BTreeMap::new();
    for (id, designation, _) in catalog.browse() {
        let Some(counts) = pick(designation) else { continue };
        let Some(code) = top(&counts) else { continue };
        part_rows.insert(designation.to_owned(), code);
        let leaf = leaf_counts.entry(catalog.leaf(id).key()).or_default();
        for (c, n) in counts {
            *leaf.entry(c).or_default() += n;
        }
    }

    let mut out = String::new();
    out.push_str("# The colour each part most often comes in, counted from Rebrickable's inventories.\n");
    out.push_str("# Rebuilt by crates/litor_parts/examples/usual_colours.rs; see its notes for the rules.\n");
    out.push_str("# kind\tkey\tLDraw colour code\n");
    for (leaf, counts) in &leaf_counts {
        if let Some(code) = top(counts) {
            out.push_str(&format!("leaf\t{leaf}\t{code}\n"));
        }
    }
    for (part, code) in &part_rows {
        out.push_str(&format!("part\t{part}\t{code}\n"));
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/usual_colours.tsv");
    std::fs::write(&path, out).expect("write the table");
    println!("{} parts and {} places written to {}", part_rows.len(), leaf_counts.len(), path.display());
}
