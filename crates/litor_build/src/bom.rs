//! The parts list a model is bought from (03-08): one line per part and
//! colour, and the two files it leaves Litor as — a CSV for a spreadsheet
//! and a BrickLink Wanted List.
//!
//! The counting here is the one counting there is. Get parts on LEFA sends
//! [`tally`]'s lines, the INSTRUCTIONS parts page sums through it, and the
//! exports below are built on [`bom`]. Nothing is dropped on the way: a part
//! no library here has is still a part the builder needs, and so is one the
//! model file carries itself, so both are lines, marked for what they are.

use std::collections::BTreeMap;

use litor_model::{Model, PartInstance, PartInstanceId, SubmodelId};
use litor_parts::Catalog;
use litor_parts::availability::CrossReference;

use crate::import::MissingPart;

/// Which parts a list takes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Scope {
    #[default]
    All,
    Selected,
    /// The parts in a submodel and the assemblies inside it.
    Submodel,
}

/// A part number as a list carries it: no `.dat`, no folder, lower case.
pub fn part_number(designation: &str) -> String {
    let name = designation.trim().rsplit(['/', '\\']).next().unwrap_or("");
    let lower = name.to_ascii_lowercase();
    lower.strip_suffix(".dat").unwrap_or(&lower).to_owned()
}

/// Count anything per key, in key order: the one sum every parts list here
/// is made of.
pub fn count<K: Ord>(keys: impl IntoIterator<Item = K>) -> Vec<(K, u32)> {
    let mut tally: BTreeMap<K, u32> = BTreeMap::new();
    for key in keys {
        *tally.entry(key).or_default() += 1;
    }
    tally.into_iter().collect()
}

/// One line per part number and colour, summed, in part-number order. An
/// empty designation is no part and is not counted.
pub fn tally<'a>(parts: impl IntoIterator<Item = (&'a str, u16)>) -> Vec<(String, u16, u32)> {
    count(parts.into_iter().map(|(d, c)| (part_number(d), c)).filter(|(p, _)| !p.is_empty()))
        .into_iter()
        .map(|((part, color), qty)| (part, color, qty))
        .collect()
}

/// The parts of `model` a scope takes: all of them, the selection, or the
/// parts in `submodel` and the assemblies inside it. `None` when the scope
/// has nothing to take (no selection, no submodel).
pub fn scoped<'m>(
    model: &'m Model,
    scope: Scope,
    selection: &[PartInstanceId],
    submodel: Option<SubmodelId>,
) -> Option<Vec<&'m PartInstance>> {
    let parts: Vec<&PartInstance> = match scope {
        Scope::All => model.iter().collect(),
        Scope::Selected => selection.iter().filter_map(|id| model.get(*id)).collect(),
        Scope::Submodel => {
            let sub = submodel?;
            model.iter().filter(|p| model.submodel_contains(sub, p.submodel)).collect()
        }
    };
    (!parts.is_empty()).then_some(parts)
}

/// The parts no library here has that a scope takes. They are not in the
/// model, so they cannot be selected; a submodel takes the ones placed in it.
pub fn scoped_missing<'a>(
    model: &Model,
    missing: &'a [MissingPart],
    scope: Scope,
    submodel: Option<SubmodelId>,
) -> Vec<&'a MissingPart> {
    match (scope, submodel) {
        (Scope::All, _) => missing.iter().collect(),
        (Scope::Submodel, Some(sub)) => missing.iter().filter(|m| model.submodel_contains(sub, m.submodel)).collect(),
        _ => Vec::new(),
    }
}

/// Where a line's part comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Origin {
    /// A part of the library.
    Library,
    /// A part file the model carries itself: a Studio archive's
    /// `CustomParts`, an MPD's own part section. Real to this model, and very
    /// likely not on any shop's shelf under that number.
    Custom,
    /// A part the file names that no library here has: drawn as a
    /// placeholder, counted all the same.
    Missing,
    /// A hose, cable or band read as one ([`litor_model::flexible`]): its
    /// segments are no part on their own, so the line is the whole thing.
    /// Its part number is the one the file says it is sold as, when it says;
    /// otherwise its name, which no shop has, and the description says how
    /// long it is.
    Flexible,
}

/// One line of the list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BomLine {
    /// The LDraw part number, without `.dat`.
    pub part: String,
    /// The LDraw colour code.
    pub color: u16,
    /// LDraw's name for the colour.
    pub color_name: String,
    pub qty: u32,
    /// The part's description from its file; empty for a missing part.
    pub description: String,
    pub origin: Origin,
    /// The BrickLink numbers the library notes for the part, if any.
    pub bricklink: Vec<String>,
    /// Another LDraw part whose `Bricklink` keyword claims this part's own
    /// number: BrickLink's part of that number is that one, so this one's
    /// is not known. See [`litor_parts::bricklink`].
    pub bricklink_taken_by: Option<String>,
}

/// A whole list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Bom {
    pub lines: Vec<BomLine>,
}

impl Bom {
    /// How many parts, all lines together.
    pub fn parts(&self) -> usize {
        self.lines.iter().map(|l| l.qty as usize).sum()
    }

    /// How many lines are of this origin.
    pub fn lines_of(&self, origin: Origin) -> usize {
        self.lines.iter().filter(|l| l.origin == origin).count()
    }
}

/// The list for a scope: the model's parts it takes and the missing ones that
/// go with them. `None` when the scope takes nothing at all.
pub fn bom(
    model: &Model,
    catalog: &Catalog,
    missing: &[MissingPart],
    scope: Scope,
    selection: &[PartInstanceId],
    submodel: Option<SubmodelId>,
) -> Option<Bom> {
    let placed = scoped(model, scope, selection, submodel).unwrap_or_default();
    let absent = scoped_missing(model, missing, scope, submodel);
    if placed.is_empty() && absent.is_empty() {
        return None;
    }
    // A flexible part's segments are one line, the whole of it. A segment
    // that is a part of its own — a chain's link — stays a line of its own.
    let flex = model.flex_index();
    let mut flexibles: Vec<litor_model::FlexibleId> = Vec::new();
    let placed: Vec<&PartInstance> = placed
        .into_iter()
        .filter(|p| match flex.member_of(p.id) {
            Some(f) if catalog.description(p.part).starts_with('~') => {
                if !flexibles.contains(&f) {
                    flexibles.push(f);
                }
                false
            }
            _ => true,
        })
        .collect();

    // What each part number is, from the first part seen with it.
    let mut about: BTreeMap<String, (String, Origin, Vec<String>, Option<String>)> = BTreeMap::new();
    let map = catalog.bricklink_map();
    for p in &placed {
        about.entry(part_number(catalog.designation(p.part))).or_insert_with(|| {
            let origin = if catalog.is_carried(p.part) { Origin::Custom } else { Origin::Library };
            let taken = match map.to_bricklink(catalog, p.part) {
                litor_parts::bricklink::ToBrickLink::Taken { by, .. } => Some(catalog.designation(by).to_owned()),
                _ => None,
            };
            (catalog.description(p.part).to_owned(), origin, catalog.bricklink_numbers(p.part).to_vec(), taken)
        });
    }
    for m in &absent {
        about.entry(part_number(&m.designation)).or_insert_with(|| (String::new(), Origin::Missing, Vec::new(), None));
    }

    let keys = placed
        .iter()
        .map(|p| (catalog.designation(p.part), p.color))
        .chain(absent.iter().map(|m| (m.designation.as_str(), m.color)));
    let lines = tally(keys)
        .into_iter()
        .map(|(part, color, qty)| {
            let (description, origin, bricklink, bricklink_taken_by) =
                about.get(&part).cloned().unwrap_or((String::new(), Origin::Missing, Vec::new(), None));
            BomLine { color_name: catalog.color_name(color).to_owned(), part, color, qty, description, origin, bricklink, bricklink_taken_by }
        })
        .collect();
    let mut lines: Vec<BomLine> = lines;
    // A hose none of whose segments a library here has is still a hose the
    // builder needs; like a missing part, the whole model takes it.
    let unplaced = model.flexibles().iter().filter(|f| scope == Scope::All && f.members.is_empty() && f.absent > 0);
    let whole = flexibles.iter().filter_map(|f| model.flexible(*f)).chain(unplaced);
    for line in whole.map(|f| flexible_line(model, catalog, f)) {
        match lines.iter_mut().find(|l| l.origin == Origin::Flexible && l.part == line.part && l.color == line.color && l.description == line.description) {
            Some(same) => same.qty += 1,
            None => lines.push(line),
        }
    }
    Some(Bom { lines })
}

/// The line a flexible part is, one of it.
fn flexible_line(model: &Model, catalog: &Catalog, flex: &litor_model::Flexible) -> BomLine {
    let live = model.flexible_members(flex.id);
    // The colour it is now: its segments', when they agree.
    let color = live.first().and_then(|m| model.get(*m)).map_or(flex.color, |i| i.color);
    let name = crate::flex::display_name(flex);
    // A length only where there are segments here to measure it by.
    let description = match flex.studs() {
        0 => format!("{name} ({} segments)", flex.segments()),
        studs => format!("{name}, about {studs}L ({} segments)", flex.segments()),
    };
    BomLine {
        part: flex.element.clone().unwrap_or_else(|| name.clone()),
        color,
        color_name: catalog.color_name(color).to_owned(),
        qty: 1,
        description,
        origin: Origin::Flexible,
        // The number to ask for, when there is one; none is no item to ask.
        bricklink: flex.element.iter().cloned().collect(),
        bricklink_taken_by: None,
    }
}

// -- CSV ---------------------------------------------------------------------

/// The CSV's header row. English: the file is data, read by a spreadsheet or
/// a script, whatever language the app is in.
pub const CSV_HEADER: [&str; 5] = ["Part", "Colour code", "Colour", "Quantity", "Description"];

/// What the Description column says of a part that is not an ordinary
/// library part. The line is there either way; this says why it may not be
/// buyable under that number.
pub const CUSTOM_MARK: &str = "[custom part carried by the model file]";
pub const MISSING_MARK: &str = "[not in the parts library]";

/// One CSV field, quoted the way RFC 4180 says: in double quotes when it
/// holds a comma, a quote or a line break, with each quote doubled.
///
/// A text field that would start with `=`, `+`, `-` or `@` gets a leading
/// `'` first. A spreadsheet reads such a cell as a formula, and a custom
/// part's description comes from whatever file the model was opened from.
pub(crate) fn csv_field(text: &str, is_text: bool) -> String {
    let guarded;
    let text = if is_text && text.starts_with(['=', '+', '-', '@']) {
        guarded = format!("'{text}");
        guarded.as_str()
    } else {
        text
    };
    if text.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.to_owned()
    }
}

/// The list as CSV: UTF-8, a header row, a CRLF after every record (RFC 4180).
///
/// It starts with a UTF-8 byte-order mark. Excel on Windows reads a CSV
/// without one in the machine's ANSI code page, so a description or colour
/// name with anything past ASCII in it comes out garbled there; with the mark
/// it is read as UTF-8. Numbers and Excel on the Mac take the mark the same
/// way, and so do the usual CSV readers (`utf-8-sig`).
pub fn to_csv(bom: &Bom) -> String {
    let mut out = String::from("\u{feff}");
    let header: Vec<String> = CSV_HEADER.iter().map(|h| csv_field(h, true)).collect();
    out.push_str(&header.join(","));
    out.push_str("\r\n");
    for line in &bom.lines {
        let description = match line.origin {
            Origin::Library => line.description.clone(),
            Origin::Custom if line.description.is_empty() => CUSTOM_MARK.to_owned(),
            Origin::Custom => format!("{} {CUSTOM_MARK}", line.description),
            Origin::Missing => MISSING_MARK.to_owned(),
            Origin::Flexible => line.description.clone(),
        };
        let fields = [
            csv_field(&line.part, true),
            line.color.to_string(),
            csv_field(&line.color_name, true),
            line.qty.to_string(),
            csv_field(&description, true),
        ];
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    out
}

// -- BrickLink ---------------------------------------------------------------

/// How sure a BrickLink part number is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PartMatch {
    /// The library's `!KEYWORDS` name exactly one BrickLink number.
    Noted,
    /// A plain number (digits, perhaps one mould letter) the library notes no
    /// other number for, and no other part's keyword claims: BrickLink uses
    /// the same one, as LDraw only writes a `Bricklink` keyword where the two
    /// differ.
    Same,
    /// Nothing settles it — a printed or patterned number with no note, a
    /// sticker sheet the library ties to several, a custom or missing part —
    /// so the LDraw number stands and the line wants checking.
    Unsure,
}

/// BrickLink's number for a line's part, and how sure it is.
pub fn bricklink_part(line: &BomLine) -> (String, PartMatch) {
    if matches!(line.origin, Origin::Missing | Origin::Flexible) {
        return (line.part.clone(), PartMatch::Unsure);
    }
    match line.bricklink.as_slice() {
        [one] if line.origin == Origin::Library => (one.clone(), PartMatch::Noted),
        [first, ..] => (first.clone(), PartMatch::Unsure),
        [] if line.origin == Origin::Library && is_plain_number(&line.part) && line.bricklink_taken_by.is_none() => {
            (line.part.clone(), PartMatch::Same)
        }
        [] => (line.part.clone(), PartMatch::Unsure),
    }
}

use litor_parts::bricklink::is_plain_number;

/// A BrickLink Wanted List and what went into it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct WantedList {
    /// The upload, ready to paste or upload.
    pub xml: String,
    /// `<ITEM>`s written.
    pub items: usize,
    /// Of those, the ones whose part number or colour is not settled, each
    /// with a `<REMARKS>` saying what to look at.
    pub to_check: usize,
    /// List lines whose part number is settled ([`PartMatch::Noted`] or
    /// [`PartMatch::Same`]).
    pub parts_matched: usize,
    /// List lines whose colour has a BrickLink id.
    pub colors_matched: usize,
    /// Whether there was a colour table to map colours with at all.
    pub has_color_table: bool,
    /// Flexible parts left out: no part number to ask for, only a name
    /// and a length. The parts list has them.
    pub left_out: usize,
}

/// One `<ITEM>` on its way out.
struct Item {
    id: String,
    color: Option<u32>,
    qty: u32,
    remarks: Vec<String>,
}

/// Text inside an XML element: the five characters XML reserves become
/// entities. BrickLink's own rule is narrower — no bare `&`, no `<` `>` —
/// and this covers it.
fn xml_text(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && c != '\t' => {}
            c => out.push(c),
        }
    }
    out
}

/// The list as a BrickLink Wanted List upload.
///
/// The format is BrickLink's own "BrickLink XML" for wanted lists, as its
/// help page documents it (<https://www.bricklink.com/help.asp?helpID=207>):
/// an `<INVENTORY>` of `<ITEM>`s, each with `<ITEMTYPE>` (`P` for a part)
/// and `<ITEMID>` (BrickLink's catalogue number), and optionally `<COLOR>`
/// (a colour id from BrickLink's colour guide, "only needed when this item
/// is a part … wanted in a specific color"), `<MINQTY>` and `<REMARKS>`
/// (private to the list's owner). The page also says such a file "can not
/// have an XML declaration", so there is none, and that values may not hold
/// a bare `&` or `<` `>`, so they are escaped.
///
/// BrickLink numbers parts and colours its own way. Parts go by
/// [`bricklink_part`]. Colours go by `colors`, Studio's colour table where
/// Studio is installed; a colour it does not pair is left out rather than
/// guessed — written as LDraw's code it would ask for another colour
/// (LDraw's 4 is Red, BrickLink's 4 Orange) — so the item asks for the part
/// in any colour and its remark names the colour meant. Lines that come out
/// as the same BrickLink part in the same colour are one item.
pub fn to_bricklink_xml(bom: &Bom, colors: &CrossReference) -> WantedList {
    let mut items: Vec<Item> = Vec::new();
    let mut parts_matched = 0;
    let mut colors_matched = 0;
    let mut left_out = 0;
    for line in &bom.lines {
        if line.origin == Origin::Flexible && line.bricklink.is_empty() {
            left_out += 1;
            continue;
        }
        let (id, part_match) = bricklink_part(line);
        let color = colors.bricklink_color(line.color);
        parts_matched += usize::from(part_match != PartMatch::Unsure);
        colors_matched += usize::from(color.is_some());

        let mut what: Vec<String> = Vec::new();
        match (line.origin, part_match, &line.bricklink_taken_by) {
            (Origin::Missing, ..) => what.push("part not in the LDraw library".into()),
            (Origin::Custom, ..) => what.push("custom part carried by the model file".into()),
            (Origin::Flexible, ..) => what.push(format!("a flexible part, {}: check the length", line.description)),
            (_, PartMatch::Unsure, Some(other)) => {
                what.push(format!("check the part number: BrickLink {} is LDraw {other}", line.part));
            }
            (_, PartMatch::Unsure, None) => what.push("check the part number".into()),
            _ => {}
        }
        if color.is_none() {
            what.push("set the colour".into());
        }
        let remarks = if what.is_empty() {
            Vec::new()
        } else {
            vec![format!("LDraw {} in {} ({}): {}", line.part, line.color, line.color_name, what.join(", "))]
        };

        // The same BrickLink part in the same known colour is one item. A
        // line without a colour stays its own: two of them are two colours.
        match items.iter_mut().find(|i| color.is_some() && i.id == id && i.color == color) {
            Some(item) => {
                item.qty += line.qty;
                item.remarks.extend(remarks);
            }
            None => items.push(Item { id, color, qty: line.qty, remarks }),
        }
    }

    let mut xml = String::from("<INVENTORY>\n");
    for item in &items {
        xml.push_str("  <ITEM>\n    <ITEMTYPE>P</ITEMTYPE>\n");
        xml.push_str(&format!("    <ITEMID>{}</ITEMID>\n", xml_text(&item.id)));
        if let Some(color) = item.color {
            xml.push_str(&format!("    <COLOR>{color}</COLOR>\n"));
        }
        xml.push_str(&format!("    <MINQTY>{}</MINQTY>\n", item.qty));
        if !item.remarks.is_empty() {
            xml.push_str(&format!("    <REMARKS>{}</REMARKS>\n", xml_text(&item.remarks.join("; "))));
        }
        xml.push_str("  </ITEM>\n");
    }
    xml.push_str("</INVENTORY>\n");

    WantedList {
        xml,
        items: items.len(),
        to_check: items.iter().filter(|i| !i.remarks.is_empty()).count(),
        parts_matched,
        colors_matched,
        has_color_table: colors.bricklink_len() > 0,
        left_out,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(part: &str, color: u16, qty: u32, origin: Origin, bricklink: &[&str]) -> BomLine {
        BomLine {
            part: part.into(),
            color,
            color_name: format!("Colour {color}"),
            qty,
            description: format!("Part {part}"),
            origin,
            bricklink: bricklink.iter().map(|s| s.to_string()).collect(),
            bricklink_taken_by: None,
        }
    }

    const XREF: &str = "LDraw Color Code\tBL Color Code\tBL Color Name\n4\t5\tRed\n0\t11\tBlack";

    #[test]
    fn tally_sums_per_part_and_colour_without_dat() {
        let parts = [("3001", 4), ("3001.dat", 4), ("3001", 1), ("parts/3023.DAT", 4), ("s\\3024.dat", 0), ("", 0)];
        assert_eq!(
            tally(parts),
            vec![("3001".into(), 1, 1), ("3001".into(), 4, 2), ("3023".into(), 4, 1), ("3024".into(), 0, 1)]
        );
        assert_eq!(part_number("3626cpr0001.dat"), "3626cpr0001");
    }

    #[test]
    fn csv_quotes_the_way_rfc_4180_says() {
        let mut odd = line("3001", 4, 2, Origin::Library, &[]);
        odd.description = "Brick 2 x 4, \"Classic\"\nsecond line".into();
        let mut formula = line("3002", 0, 1, Origin::Library, &[]);
        formula.description = "=HYPERLINK(\"x\")".into();
        let csv = to_csv(&Bom { lines: vec![odd, formula] });
        assert!(csv.starts_with('\u{feff}'), "the byte-order mark Excel on Windows needs");
        let body = csv.trim_start_matches('\u{feff}');
        let records: Vec<&str> = body.split("\r\n").collect();
        assert_eq!(records[0], "Part,Colour code,Colour,Quantity,Description");
        assert_eq!(records[1], "3001,4,Colour 4,2,\"Brick 2 x 4, \"\"Classic\"\"\nsecond line\"");
        assert_eq!(records[2], "3002,0,Colour 0,1,\"'=HYPERLINK(\"\"x\"\")\"", "a formula is not run");
        assert_eq!(records[3], "", "every record ends in CRLF");
        assert_eq!(records.len(), 4);
    }

    #[test]
    fn csv_marks_custom_and_missing_parts() {
        let csv = to_csv(&Bom {
            lines: vec![line("mypart", 4, 1, Origin::Custom, &[]), line("99999", 0, 3, Origin::Missing, &[])],
        });
        assert!(csv.contains(&format!("mypart,4,Colour 4,1,Part mypart {CUSTOM_MARK}\r\n")), "{csv}");
        assert!(csv.contains(&format!("99999,0,Colour 0,3,{MISSING_MARK}\r\n")), "{csv}");
    }

    #[test]
    fn bricklink_numbers_come_from_the_library_or_stay() {
        let check = |l: BomLine| bricklink_part(&l);
        assert_eq!(check(line("3070b", 4, 1, Origin::Library, &["3070"])), ("3070".into(), PartMatch::Noted));
        assert_eq!(check(line("3001", 4, 1, Origin::Library, &[])), ("3001".into(), PartMatch::Same));
        assert_eq!(check(line("3062b", 4, 1, Origin::Library, &[])), ("3062b".into(), PartMatch::Same));
        assert_eq!(check(line("3626cpr0001", 4, 1, Origin::Library, &[])), ("3626cpr0001".into(), PartMatch::Unsure));
        assert_eq!(check(line("191906a", 4, 1, Origin::Library, &["7730stk01a", "7730stk01b"])).1, PartMatch::Unsure);
        assert_eq!(check(line("3001", 4, 1, Origin::Missing, &[])).1, PartMatch::Unsure);
        assert_eq!(check(line("3001", 4, 1, Origin::Custom, &[])).1, PartMatch::Unsure);
        assert!(!is_plain_number("3001ab") && !is_plain_number("abc") && !is_plain_number(""));
        // LDraw's 3941 is not BrickLink's: 6143's keyword claims that number.
        let taken = BomLine { bricklink_taken_by: Some("6143".into()), ..line("3941", 4, 1, Origin::Library, &[]) };
        assert_eq!(bricklink_part(&taken), ("3941".into(), PartMatch::Unsure));
        let list = to_bricklink_xml(&Bom { lines: vec![taken] }, &CrossReference::parse(XREF));
        assert!(list.xml.contains("BrickLink 3941 is LDraw 6143"), "{}", list.xml);
    }

    #[test]
    fn the_wanted_list_maps_what_it_can_and_counts_the_rest() {
        let bom = Bom {
            lines: vec![
                line("3001", 4, 2, Origin::Library, &[]),
                line("3070b", 4, 1, Origin::Library, &["3070"]),
                line("3070", 4, 3, Origin::Library, &[]),
                line("3626cpr0001", 0, 1, Origin::Library, &[]),
                line("3001", 71, 5, Origin::Library, &[]),
                line("3002", 72, 1, Origin::Library, &[]),
                line("a&b<c>", 4, 1, Origin::Missing, &[]),
            ],
        };
        let list = to_bricklink_xml(&bom, &CrossReference::parse(XREF));
        assert!(list.has_color_table);
        assert_eq!(list.items, 6, "3070b and 3070 in Red are one item");
        assert_eq!(list.to_check, 4, "the printed head, two unpaired colours, the missing part");
        assert_eq!(list.parts_matched, 5);
        assert_eq!(list.colors_matched, 5);
        assert!(list.xml.contains("<ITEMID>3070</ITEMID>\n    <COLOR>5</COLOR>\n    <MINQTY>4</MINQTY>"), "{}", list.xml);
        assert!(list.xml.contains("<ITEMID>3001</ITEMID>\n    <MINQTY>5</MINQTY>\n    <REMARKS>LDraw 3001 in 71 (Colour 71): set the colour</REMARKS>"), "{}", list.xml);
        assert!(list.xml.contains("<ITEMID>a&amp;b&lt;c&gt;</ITEMID>"), "{}", list.xml);
        assert!(!list.xml.contains("<?xml"), "BrickLink takes no declaration");

        let without = to_bricklink_xml(&bom, &CrossReference::default());
        assert!(!without.has_color_table);
        assert_eq!(without.colors_matched, 0);
        assert!(!without.xml.contains("<COLOR>"), "no colour is guessed");
        assert_eq!(without.items, 7, "nothing merges without a colour");
        assert_eq!(without.to_check, 7);
    }
}
