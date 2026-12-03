//! Which colours a part was actually made in.
//!
//! The LDraw library does not say. A part file colours its geometry `16`,
//! meaning "whatever the caller asked for", and its header records the author
//! and the edit history — nothing about which colours the part shipped in. So
//! this reads Rebrickable's catalogue dump, which does.
//!
//! Two things have to be lined up before the data is usable, and both were
//! measured rather than assumed (see `docs/litor_architecture_v0.2.md` B.11):
//!
//! * **Colours.** Rebrickable's colour ids are not LDraw's. Matching by RGB is
//!   worse than useless — Rebrickable's `Red` is `#C91A09`, which is the value
//!   LDraw gives *Trans Red* — so names are the key, normalised for the
//!   spelling differences, with the id as a fallback when it agrees.
//! * **Parts.** A plain part number usually means the same thing on both
//!   sides. Printed and sticker parts do not: LDraw's `3004prc` has no
//!   Rebrickable counterpart, and there is nothing to gain by guessing, since
//!   a printed part comes in the one colour it was printed on.
//!
//! Anything not mapped is reported as **unknown**, never as "no colours".

use std::collections::HashMap;
use std::path::Path;

/// Where a part's colour list came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    /// The part number matched exactly.
    Exact,
    /// Matched after dropping a mould-variant letter: LDraw's `3023b` against
    /// Rebrickable's `3023`. The moulds differ; the colours they came in are
    /// the same list as far as the catalogue is concerned.
    Variant,
    /// BrickLink's catalogue, asked about this part (see the desktop app's
    /// `bl_colours`), in LDraw's colour numbers.
    BrickLink,
}

/// Colour availability per part, keyed by LDraw designation.
#[derive(Debug, Default)]
pub struct Availability {
    /// LDraw colour codes, sorted, per part designation.
    parts: HashMap<String, Vec<u16>>,
    /// Rebrickable's colour id → the LDraw colour it is.
    code_of: HashMap<u32, u16>,
    /// How many Rebrickable colours could not be matched to an LDraw code.
    unmapped_colors: usize,
    /// How many colours the cross-reference table settled that name matching
    /// against LDraw alone got wrong or missed.
    cross_referenced: usize,
}

/// Normalise a colour name for comparison across the two catalogues.
///
/// `Trans-Dark Blue` and `Trans_Dark_Blue` are the same colour, and so are
/// `Grey` and `Gray` — the two projects simply spell them differently.
fn normalise(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.to_ascii_lowercase().chars() {
        match c {
            'a'..='z' | '0'..='9' => out.push(c),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ").replace("grey", "gray")
}

/// Split a CSV line, honouring the quoting Rebrickable uses for names with
/// commas in them.
fn fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut field = String::new();
    let mut quoted = false;
    for c in line.chars() {
        match c {
            '"' => quoted = !quoted,
            ',' if !quoted => out.push(std::mem::take(&mut field)),
            _ => field.push(c),
        }
    }
    out.push(field);
    out
}

fn column(header: &[String], name: &str) -> Option<usize> {
    header.iter().position(|h| h.trim() == name)
}

/// A colour name cross-reference, as Studio publishes one.
///
/// `StudioColorDefinition.txt` is a tab-separated table lining up Studio's,
/// BrickLink's, LDraw's and LDD's codes and names for the same colour. It is
/// exactly the join this module has to make by hand, done by people with the
/// catalogues in front of them.
///
/// Nothing is copied: the file is read where Studio installed it. Without it
/// everything below behaves as it did before.
#[derive(Debug, Default)]
pub struct CrossReference {
    /// Normalised colour name → LDraw code.
    by_name: HashMap<String, u16>,
    /// LDraw code → BrickLink's colour id, from the rows that give both.
    bricklink: HashMap<u16, u32>,
}

impl CrossReference {
    pub fn load(path: &Path) -> Option<Self> {
        Some(Self::parse(&std::fs::read_to_string(path).ok()?))
    }

    /// Where Studio keeps the table, if Studio is installed.
    pub fn default_path() -> Option<std::path::PathBuf> {
        let path = match std::env::var("LITOR_STUDIO_COLORS") {
            Ok(explicit) => std::path::PathBuf::from(explicit),
            Err(_) => super::studio_color_table(cfg!(windows), &super::host_env),
        };
        path.is_file().then_some(path)
    }

    /// The table Studio installed on this machine, read once; empty when
    /// there is none. Nothing is fetched: without Studio there is simply no
    /// table.
    pub fn installed() -> &'static Self {
        static INSTALLED: std::sync::OnceLock<CrossReference> = std::sync::OnceLock::new();
        INSTALLED.get_or_init(|| Self::default_path().and_then(|p| Self::load(&p)).unwrap_or_default())
    }

    pub fn parse(text: &str) -> Self {
        let mut by_name = HashMap::new();
        let mut bricklink = HashMap::new();
        let mut lines = text.lines();
        let header: Vec<String> =
            lines.next().unwrap_or_default().split('\t').map(|s| s.trim().to_owned()).collect();
        let column = |name: &str| header.iter().position(|h| h == name);
        let Some(code_col) = column("LDraw Color Code") else { return Self::default() };
        let bl_col = column("BL Color Code");
        // Every name the table knows for the colour is a way in: Rebrickable's
        // names follow BrickLink's more closely than LDraw's.
        let name_cols: Vec<usize> = ["BL Color Name", "Studio Color Name", "LDraw Color Name"]
            .iter()
            .filter_map(|n| column(n))
            .collect();

        for line in lines {
            let row: Vec<&str> = line.split('\t').collect();
            let Some(Ok(code)) = row.get(code_col).map(|c| c.trim().parse::<u16>()) else {
                continue;
            };
            // Studio writes `-1` or nothing where BrickLink has no such
            // colour; the first row with a real id is the one meant.
            if let Some(Ok(id)) = bl_col.and_then(|c| row.get(c)).map(|c| c.trim().parse::<u32>())
                && id > 0
            {
                bricklink.entry(code).or_insert(id);
            }
            for col in &name_cols {
                let Some(name) = row.get(*col) else { continue };
                let key = normalise(name);
                if !key.is_empty() {
                    by_name.entry(key).or_insert(code);
                }
            }
        }
        Self { by_name, bricklink }
    }

    pub fn len(&self) -> usize {
        self.by_name.len()
    }

    /// BrickLink's colour id for an LDraw colour code, where the table pairs
    /// them. The numbers are not the same thing: LDraw's 4 is Red and
    /// BrickLink's 4 is Orange.
    pub fn bricklink_color(&self, ldraw: u16) -> Option<u32> {
        self.bricklink.get(&ldraw).copied()
    }

    /// How many LDraw colours have a BrickLink id here.
    pub fn bricklink_len(&self) -> usize {
        self.bricklink.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_name.is_empty()
    }
}

/// Rebrickable writes its `rgb` column as six bare hex digits.
fn parse_hex(token: &str) -> Option<[u8; 3]> {
    let token = token.trim().trim_start_matches('#');
    if token.len() != 6 {
        return None;
    }
    let byte = |i: usize| u8::from_str_radix(&token[i..i + 2], 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?])
}

/// How far apart two colours are, as a plain distance in RGB.
///
/// **Not a way to match colours** — that was tried and is actively wrong, as
/// the module note says. It is only ever used to settle a disagreement between
/// two candidates that both claim the same *name*, where the question is no
/// longer "which colour is this" but "which of these two is the one meant".
fn rgb_distance(a: [u8; 3], b: [u8; 3]) -> f32 {
    let d = |i: usize| (a[i] as f32 - b[i] as f32).powi(2);
    (d(0) + d(1) + d(2)).sqrt()
}

impl Availability {
    /// Read `colors.csv` and `elements.csv` out of a directory.
    ///
    /// `ldraw_colors` is the official table, which supplies the names the
    /// mapping keys off.
    pub fn load(dir: &Path, ldraw_colors: &litor_ldraw::ColorTable) -> Option<Self> {
        let colors = std::fs::read_to_string(dir.join("colors.csv")).ok()?;
        let elements = std::fs::read_to_string(dir.join("elements.csv")).ok()?;
        let cross = CrossReference::default_path()
            .and_then(|p| CrossReference::load(&p))
            .unwrap_or_default();
        Some(Self::parse_with(&colors, &elements, ldraw_colors, &cross))
    }

    pub fn parse(
        colors_csv: &str,
        elements_csv: &str,
        ldraw_colors: &litor_ldraw::ColorTable,
    ) -> Self {
        Self::parse_with(colors_csv, elements_csv, ldraw_colors, &CrossReference::default())
    }

    /// As [`Availability::parse`], with a colour cross-reference to consult.
    pub fn parse_with(
        colors_csv: &str,
        elements_csv: &str,
        ldraw_colors: &litor_ldraw::ColorTable,
        cross: &CrossReference,
    ) -> Self {
        // LDraw's colours, by normalised name.
        let mut by_name: HashMap<String, u16> = HashMap::new();
        for color in ldraw_colors.iter() {
            if let Some(name) = ldraw_colors.name(color.code) {
                by_name.entry(normalise(name)).or_insert(color.code);
            }
        }

        // Rebrickable colour id -> LDraw code.
        let mut code_of: HashMap<u32, u16> = HashMap::new();
        let mut unmapped_colors = 0;
        let mut lines = colors_csv.lines();
        let header = lines.next().map(fields).unwrap_or_default();
        let (id_col, name_col) = match (column(&header, "id"), column(&header, "name")) {
            (Some(a), Some(b)) => (a, b),
            _ => return Self::default(),
        };
        let rgb_col = column(&header, "rgb");
        let mut cross_referenced = 0;
        for line in lines {
            let row = fields(line);
            let (Some(id), Some(name)) = (row.get(id_col), row.get(name_col)) else { continue };
            let Ok(id) = id.trim().parse::<u32>() else { continue };
            let key = normalise(name);
            let rgb = rgb_col.and_then(|c| row.get(c)).and_then(|v| parse_hex(v.trim()));

            // Two independent claims about the same name. Where they agree —
            // which is 182 colours of 275 — there is nothing to decide. Where
            // they disagree, the question is no longer "which colour is this"
            // but "which of these two", and for that the catalogue's own RGB
            // is evidence: `Pearl Red` matches an LDraw colour of that name
            // 110 apart, and the cross-reference's `Metallic_Bright_Red`
            // exactly. Three of the four disagreements go that way, and one —
            // `Medium Brown` — goes the other. Neither source wins by rank.
            let chosen = match (by_name.get(&key).copied(), cross.by_name.get(&key).copied()) {
                (Some(a), Some(b)) if a != b => {
                    let closer = |code: u16| {
                        rgb.zip(ldraw_colors.get(code)).map(|(v, c)| rgb_distance(v, c.rgb))
                    };
                    match (closer(a), closer(b)) {
                        (Some(da), Some(db)) if db < da => {
                            cross_referenced += 1;
                            Some(b)
                        }
                        // No RGB to judge by: the library we ship is the one
                        // we can check, so it keeps the benefit of the doubt.
                        _ => Some(a),
                    }
                }
                (Some(a), _) => Some(a),
                (None, Some(b)) => {
                    cross_referenced += 1;
                    Some(b)
                }
                (None, None) => None,
            };

            match chosen {
                Some(code) => {
                    code_of.insert(id, code);
                }
                // The id agreeing with an LDraw code is corroboration, not
                // evidence on its own: Rebrickable's 43 is LDraw's 39. Only
                // accept it when LDraw has no colour of that name at all.
                None => match u16::try_from(id).ok().filter(|c| ldraw_colors.get(*c).is_some()) {
                    Some(code) if by_name.values().all(|c| *c != code) => {
                        code_of.insert(id, code);
                    }
                    _ => unmapped_colors += 1,
                },
            }
        }

        // Part -> the colours it was made in.
        let mut parts: HashMap<String, Vec<u16>> = HashMap::new();
        let mut lines = elements_csv.lines();
        let header = lines.next().map(fields).unwrap_or_default();
        let (part_col, color_col) =
            match (column(&header, "part_num"), column(&header, "color_id")) {
                (Some(a), Some(b)) => (a, b),
                _ => return Self { code_of, unmapped_colors, cross_referenced, ..Default::default() },
            };
        for line in lines {
            let row = fields(line);
            let (Some(part), Some(color)) = (row.get(part_col), row.get(color_col)) else {
                continue;
            };
            let Ok(color) = color.trim().parse::<u32>() else { continue };
            let Some(code) = code_of.get(&color) else { continue };
            let slot = parts.entry(part.trim().to_owned()).or_default();
            if !slot.contains(code) {
                slot.push(*code);
            }
        }
        for colors in parts.values_mut() {
            colors.sort_unstable();
        }

        Self { parts, code_of, unmapped_colors, cross_referenced }
    }

    pub fn len(&self) -> usize {
        self.parts.len()
    }

    pub fn is_empty(&self) -> bool {
        self.parts.is_empty()
    }

    /// The LDraw colour a Rebrickable colour id is, by the same mapping the
    /// colour lists use.
    pub fn ldraw_code(&self, rebrickable_id: u32) -> Option<u16> {
        self.code_of.get(&rebrickable_id).copied()
    }

    /// How many Rebrickable colours had no LDraw counterpart.
    pub fn unmapped_colors(&self) -> usize {
        self.unmapped_colors
    }

    /// How many colours the cross-reference supplied or corrected.
    pub fn cross_referenced(&self) -> usize {
        self.cross_referenced
    }

    /// The colours a part was made in, or `None` when the catalogue does not
    /// cover it — which is not the same as "it was never made in any colour".
    pub fn colors_for(&self, designation: &str) -> Option<(&[u16], Source)> {
        if let Some(colors) = self.parts.get(designation) {
            return Some((colors, Source::Exact));
        }
        // A trailing mould-variant letter: `3023b` is Rebrickable's `3023`.
        let base = designation.trim_end_matches(|c: char| c.is_ascii_lowercase());
        if base.len() + 1 == designation.len()
            && !base.is_empty()
            && let Some(colors) = self.parts.get(base)
        {
            return Some((colors, Source::Variant));
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const COLORS: &str = "\
id,name,rgb,is_trans
0,Black,05131D,False
4,Red,C91A09,False
34,Trans-Green,84B68D,True
71,Light Bluish Gray,A0A5A9,False
9999,[No Color/Any Color],05131D,False";

    const ELEMENTS: &str = "\
element_id,part_num,color_id,design_id
300121,3001,4,3001
300126,3001,0,3001
302341,3001,34,3001
302342,3023,71,3023
999999,3001,9999,3001";

    fn ldraw() -> litor_ldraw::ColorTable {
        litor_ldraw::ColorTable::parse(
            "\
0 !COLOUR Black              CODE   0   VALUE #1B2A34   EDGE #808080
0 !COLOUR Red                CODE   4   VALUE #B40000   EDGE #333333
0 !COLOUR Trans_Red          CODE  36   VALUE #C91A09   EDGE #333333   ALPHA 128
0 !COLOUR Trans_Green        CODE  34   VALUE #237841   EDGE #174F2B   ALPHA 128
0 !COLOUR Light_Bluish_Grey  CODE  71   VALUE #969696   EDGE #333333",
        )
    }

    /// A cross-reference in Studio's own shape, cut down to the rows these
    /// tests need.
    const XREF: &str = "\
Studio Color Code\tBL Color Code\tLDraw Color Code\tStudio Color Name\tBL Color Name\tLDraw Color Name\tRGB value
11\t11\t0\tBlack\tBlack\tBlack\t#05131D
5\t5\t4\tRed\tRed\tRed\t#C91A09
82\t82\t36\tTrans-Red\tTrans-Red\tTrans_Red\t#C91A09
17\t17\t34\tTrans-Green\tTrans-Green\tTrans_Green\t#84B68D
99\t99\t36\tPearl Red\tPearl Red\tMetallic_Bright_Red\t#D60026";

    #[test]
    fn a_cross_reference_supplies_names_the_library_does_not_have() {
        // `Pearl Red` is not an LDraw colour name, so name matching alone
        // leaves the colour — and every part that only came in it — unmapped.
        let colors = format!("{COLORS}\n176,Pearl Red,D60026,False");
        let elements = format!("{ELEMENTS}\n300176,3001,176,3001");

        let without = Availability::parse(&colors, &elements, &ldraw());
        assert_eq!(without.colors_for("3001").unwrap().0, [0, 4, 34]);

        let with = Availability::parse_with(
            &colors,
            &elements,
            &ldraw(),
            &CrossReference::parse(XREF),
        );
        assert_eq!(with.colors_for("3001").unwrap().0, [0, 4, 34, 36]);
        assert_eq!(with.cross_referenced(), 1);
        assert!(with.unmapped_colors() < without.unmapped_colors());
    }

    #[test]
    fn when_the_two_disagree_the_catalogues_own_rgb_settles_it() {
        // Both sources claim the name `Red`. The library's own `Red` is
        // #B40000 and the cross-reference points at `Trans_Red`, whose value
        // is exactly what the catalogue records — which is how this colour
        // pair broke an earlier attempt to match on RGB alone, and why the
        // measurement is only ever used to choose between two named
        // candidates.
        let xref = "LDraw Color Code\tBL Color Name\n36\tRed";
        let a = Availability::parse_with(
            COLORS,
            ELEMENTS,
            &ldraw(),
            &CrossReference::parse(xref),
        );
        assert_eq!(a.colors_for("3001").unwrap().0, [0, 34, 36], "36 is the closer Red");
        assert_eq!(a.cross_referenced(), 1);

        // And the other way: when the library's own name is the closer match,
        // the cross-reference does not get to override it.
        let xref = "LDraw Color Code\tBL Color Name\n0\tRed";
        let b = Availability::parse_with(
            COLORS,
            ELEMENTS,
            &ldraw(),
            &CrossReference::parse(xref),
        );
        assert_eq!(b.colors_for("3001").unwrap().0, [0, 4, 34]);
        assert_eq!(b.cross_referenced(), 0);
    }

    #[test]
    fn the_table_pairs_ldraw_codes_with_bricklinks_ids() {
        let x = CrossReference::parse(XREF);
        assert_eq!(x.bricklink_color(4), Some(5), "LDraw Red is BrickLink 5");
        assert_eq!(x.bricklink_color(0), Some(11));
        assert_eq!(x.bricklink_color(36), Some(82), "the first row for a code is the one kept");
        assert_eq!(x.bricklink_color(71), None, "a code the table does not have");
        let none = CrossReference::parse("LDraw Color Code\tBL Color Code\tBL Color Name\n16\t-1\tNone\n24\t\tEdge");
        assert_eq!(none.bricklink_len(), 0, "-1 and blank are not ids");
    }

    #[test]
    fn no_cross_reference_changes_nothing() {
        let plain = Availability::parse(COLORS, ELEMENTS, &ldraw());
        let empty = Availability::parse_with(
            COLORS,
            ELEMENTS,
            &ldraw(),
            &CrossReference::default(),
        );
        assert_eq!(plain.colors_for("3001").unwrap().0, empty.colors_for("3001").unwrap().0);
        assert_eq!(empty.cross_referenced(), 0);
        assert!(CrossReference::parse("").is_empty());
        assert!(CrossReference::parse("no such columns here").is_empty());
    }

    #[test]
    fn names_line_up_across_the_two_spellings() {
        assert_eq!(normalise("Trans-Dark Blue"), normalise("Trans_Dark_Blue"));
        assert_eq!(normalise("Light Bluish Gray"), normalise("Light Bluish Grey"));
        assert_ne!(normalise("Dark Blue"), normalise("Dark Green"));
    }

    #[test]
    fn a_part_reports_the_colours_it_was_made_in() {
        let a = Availability::parse(COLORS, ELEMENTS, &ldraw());
        let (colors, source) = a.colors_for("3001").expect("3001 is in the catalogue");
        assert_eq!(colors, [0, 4, 34], "sorted, and only the mapped ones");
        assert_eq!(source, Source::Exact);
    }

    #[test]
    fn matching_by_value_would_have_got_red_wrong() {
        // Rebrickable's Red is #C91A09, which is the value LDraw gives Trans
        // Red — the two projects took their values from different places. A
        // mapping keyed on the value would paint every red brick transparent.
        let a = Availability::parse(COLORS, ELEMENTS, &ldraw());
        let (colors, _) = a.colors_for("3001").unwrap();
        assert!(colors.contains(&4), "Red must map to LDraw 4");
        assert!(!colors.contains(&36), "and never to Trans Red");
    }

    #[test]
    fn a_colour_with_no_ldraw_counterpart_is_dropped_not_guessed_at() {
        let a = Availability::parse(COLORS, ELEMENTS, &ldraw());
        assert_eq!(a.unmapped_colors(), 1, "[No Color/Any Color] has no counterpart");
        let (colors, _) = a.colors_for("3001").unwrap();
        assert_eq!(colors.len(), 3, "the unmapped one is simply absent");
    }

    #[test]
    fn a_mould_variant_falls_back_to_its_base_number() {
        let a = Availability::parse(COLORS, ELEMENTS, &ldraw());
        let (colors, source) = a.colors_for("3023b").expect("3023b follows 3023");
        assert_eq!(colors, [71]);
        assert_eq!(source, Source::Variant, "and says so, rather than pretending to be exact");
    }

    #[test]
    fn an_unknown_part_is_unknown_rather_than_colourless() {
        let a = Availability::parse(COLORS, ELEMENTS, &ldraw());
        assert!(a.colors_for("3004prc").is_none(), "a printed part is not in the dump");
        assert!(a.colors_for("").is_none());
    }
}
