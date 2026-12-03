//! Pair BrickLink's colour numbers with LDraw's, and write
//! `crates/litor_parts/data/bricklink_colours.tsv`.
//!
//! ```text
//! LITOR_LDRAW_PATH=~/ldraw cargo run --release -p litor_parts --example bricklink_colours -- <colors.csv> <rebrickable colours json>
//! ```
//!
//! BrickLink's numbers are not LDraw's (BrickLink's 5 is Red, LDraw's 5 is
//! Dark Pink), and neither catalogue states the other's. Rebrickable does:
//! its colour list carries each colour's BrickLink number (`external_ids`),
//! and Rebrickable's colours already line up with LDraw's by name, which is
//! what the colour lists use ([`litor_parts::availability`]). So the chain
//! is BrickLink number → Rebrickable colour → LDraw colour.
//!
//! The two inputs:
//! * `colors.csv`, from the dump at <https://rebrickable.com/downloads/>;
//! * a JSON object of Rebrickable colours as `{ "<id>": { "id", "name",
//!   "bl_color_id" } }`, which is what Rebrickable's `/lego/colors/` answers
//!   with the BrickLink number picked out (the BrickLink proxy keeps one as
//!   `rb:colors`). The dump itself has no BrickLink numbers.
//!
//! A colour either side cannot place is left out and counted; a number that
//! two Rebrickable colours claim goes to the lower Rebrickable id.

use std::collections::BTreeMap;
use std::path::PathBuf;

use litor_parts::availability::{Availability, CrossReference};

fn main() {
    let mut args = std::env::args().skip(1);
    let csv = PathBuf::from(args.next().expect("colors.csv"));
    let json = PathBuf::from(args.next().expect("the Rebrickable colours json"));
    let ldraw = std::env::var("LITOR_LDRAW_PATH").expect("LITOR_LDRAW_PATH");
    let table = litor_ldraw::ColorTable::parse(
        &std::fs::read_to_string(PathBuf::from(ldraw).join("LDConfig.ldr")).expect("LDConfig.ldr"),
    );
    let colours = Availability::parse_with(
        &std::fs::read_to_string(&csv).expect("colors.csv"),
        "",
        &table,
        CrossReference::installed(),
    );
    let doc: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(&json).expect("json")).expect("valid json");
    // The proxy wraps the map as the cache entry's `body`; a bare map works too.
    let map = doc.get("body").unwrap_or(&doc).as_object().expect("a map of colours");

    let mut rows: BTreeMap<u32, (u32, u16, String)> = BTreeMap::new();
    let (mut without_bricklink, mut without_ldraw) = (0, 0);
    for colour in map.values() {
        let (Some(id), Some(name)) = (colour["id"].as_u64(), colour["name"].as_str()) else { continue };
        let Some(bl) = colour["bl_color_id"].as_u64().filter(|b| *b > 0) else {
            without_bricklink += 1;
            continue;
        };
        let Some(code) = u32::try_from(id).ok().and_then(|id| colours.ldraw_code(id)) else {
            without_ldraw += 1;
            continue;
        };
        let entry = rows.entry(bl as u32).or_insert((id as u32, code, name.to_owned()));
        if (id as u32) < entry.0 {
            *entry = (id as u32, code, name.to_owned());
        }
    }

    // Pairs Rebrickable's list leaves out, taken from the colour table the
    // LEFA server keeps; each agrees with Rebrickable's everywhere the two
    // overlap (50 of 50 when this was written).
    for (bl, code, name) in [(89u32, 85u16, "Dark Purple")] {
        rows.entry(bl).or_insert((u32::MAX, code, name.to_owned()));
    }

    let mut out = String::new();
    out.push_str("# BrickLink colour number -> LDraw colour code, by way of Rebrickable's colour list.\n");
    out.push_str("# Rebuilt by crates/litor_parts/examples/bricklink_colours.rs; see its notes.\n");
    out.push_str("# BrickLink number\tLDraw code\tRebrickable's name\n");
    for (bl, (_, code, name)) in &rows {
        out.push_str(&format!("{bl}\t{code}\t{name}\n"));
    }
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/bricklink_colours.tsv");
    std::fs::write(&path, out).expect("write the table");
    println!(
        "{} BrickLink colours paired; {without_bricklink} Rebrickable colours have no BrickLink number, {without_ldraw} have no LDraw match",
        rows.len()
    );
}
