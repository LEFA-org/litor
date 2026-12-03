//! Prices for the parts list, and what they add up to (LITOR-12-13, 09-15).
//!
//! This is the pure half. Nothing here fetches anything: a [`PriceTable`] is
//! handed in, filled by whoever asked a shop (the desktop app asks a
//! BrickLink proxy, on a click, and keeps the answers). What this decides is
//! which BrickLink part and colour a line is, what a line costs, what a list
//! costs and **how much of it is known** — a sum over some of the lines is
//! never passed off as the sum of all of them.
//!
//! The price is BrickLink's *stock average for a new part*: the mean asking
//! price of the lots on sale now. It is not a quote, says nothing about
//! whether the quantity is there, and leaves out shipping and fees. Every
//! number the app shows with one of these carries that, and the date it was
//! fetched.

use std::collections::HashMap;

use litor_parts::Catalog;
use litor_parts::bricklink::ToBrickLink;
use serde::{Deserialize, Serialize};

use crate::bom::{Bom, BomLine, Origin, PartMatch, bricklink_part, csv_field};

/// What every price here is, in words, for a tooltip or a CSV column.
pub const SOURCE: &str = "BrickLink, stock average, new";

/// How old a price may be before the list calls it old, in seconds: a week.
pub const STALE_AFTER: u64 = 7 * 24 * 3600;

/// BrickLink's figures for one part in one colour, in the currency asked for.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Price {
    /// The mean asking price of the lots on sale: the one number used.
    pub avg: f64,
    /// The same, weighted by how many are in each lot.
    pub qty_avg: f64,
    pub min: f64,
    pub max: f64,
    /// Lots on sale.
    pub lots: u32,
    /// Parts on sale, all lots together.
    pub qty: u64,
}

/// What is known of one part in one colour.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum Entry {
    /// Priced, as of `at` (seconds since 1970).
    Priced { price: Price, at: u64 },
    /// BrickLink does not sell it in this colour, or has no such part.
    NotSold { at: u64 },
}

impl Entry {
    pub fn at(&self) -> u64 {
        match self {
            Self::Priced { at, .. } | Self::NotSold { at } => *at,
        }
    }
}

/// BrickLink's numbers for a part and a colour: the part's, and the colour's
/// in BrickLink's numbering. These two are all that is ever sent anywhere.
pub type Key = (String, u32);

/// What is known, by BrickLink part and colour, in one currency.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PriceTable {
    /// ISO code, upper case: `KRW`.
    pub currency: String,
    entries: HashMap<Key, Entry>,
}

impl PriceTable {
    pub fn new(currency: impl Into<String>) -> Self {
        Self { currency: currency.into(), entries: HashMap::new() }
    }

    pub fn set(&mut self, part: &str, colour: u32, entry: Entry) {
        self.entries.insert((part.to_owned(), colour), entry);
    }

    /// A table with one price for each of `keys`, for a test.
    pub fn with_prices(currency: &str, prices: impl IntoIterator<Item = (Key, f64)>, at: u64) -> Self {
        let mut table = Self::new(currency);
        for ((part, colour), avg) in prices {
            table.set(&part, colour, Entry::Priced { price: Price { avg, qty_avg: avg, min: avg, max: avg, lots: 1, qty: 1 }, at });
        }
        table
    }

    pub fn get(&self, key: &Key) -> Option<&Entry> {
        self.entries.get(key)
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Why a line has no price, and nothing more can be done about it here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Why {
    /// A part the library does not have, a part a file carries, or a hose:
    /// BrickLink does not list it under any number Litor knows.
    NotLibraryPart,
    /// The library's number may not be BrickLink's (a printed part, a sticker
    /// sheet, a number another part's keyword claims): asking would risk
    /// pricing a different part.
    PartNumberUnsettled,
    /// The colour has no BrickLink number.
    NoBrickLinkColour,
    /// BrickLink does not sell the part in this colour (or has no such part).
    NotSold,
}

/// What a line costs, as far as is known.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum LineQuote {
    Priced {
        /// Per part.
        unit: f64,
        /// Per part times how many.
        total: f64,
        /// When it was fetched, seconds since 1970.
        at: u64,
        price: Price,
    },
    /// Settled: there is nothing to ask.
    NoPrice(Why),
    /// Could be asked; has not been.
    NotAsked,
}

impl LineQuote {
    pub fn is_priced(&self) -> bool {
        matches!(self, Self::Priced { .. })
    }
}

/// BrickLink's part and colour for a line, or why there are none.
pub fn key_of(line: &BomLine) -> Result<Key, Why> {
    if !matches!(line.origin, Origin::Library) {
        return Err(Why::NotLibraryPart);
    }
    let (part, how) = bricklink_part(line);
    if how == PartMatch::Unsure {
        return Err(Why::PartNumberUnsettled);
    }
    let colour = litor_parts::bricklink_colours::bricklink_for(line.color).ok_or(Why::NoBrickLinkColour)?;
    Ok((part, colour))
}

/// BrickLink's part and colour for a library part in a colour, when the part
/// number is settled and the colour has a BrickLink number.
pub fn key_for(catalog: &Catalog, part: litor_model::PartId, colour: u16) -> Option<Key> {
    let part = bricklink_number(catalog, part)?;
    Some((part, litor_parts::bricklink_colours::bricklink_for(colour)?))
}

/// BrickLink's number for a library part, only when it is settled.
pub fn bricklink_number(catalog: &Catalog, part: litor_model::PartId) -> Option<String> {
    if catalog.is_carried(part) {
        return None;
    }
    let to: ToBrickLink = catalog.bricklink_map().to_bricklink(catalog, part);
    to.is_settled().then(|| to.number_or(catalog.designation(part)).to_owned())
}

/// What a line costs by `table`.
pub fn quote_line(line: &BomLine, table: &PriceTable) -> LineQuote {
    let key = match key_of(line) {
        Ok(key) => key,
        Err(why) => return LineQuote::NoPrice(why),
    };
    match table.get(&key) {
        None => LineQuote::NotAsked,
        Some(Entry::NotSold { .. }) => LineQuote::NoPrice(Why::NotSold),
        Some(Entry::Priced { price, at }) => {
            LineQuote::Priced { unit: price.avg, total: price.avg * f64::from(line.qty), at: *at, price: *price }
        }
    }
}

/// Every line of a list, quoted.
pub fn quote_all(bom: &Bom, table: &PriceTable) -> Vec<LineQuote> {
    bom.lines.iter().map(|l| quote_line(l, table)).collect()
}

/// What a list adds up to, and how much of it that is.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Totals {
    pub lines: usize,
    pub priced: usize,
    pub no_price: usize,
    pub not_asked: usize,
    /// The sum of the priced lines only.
    pub sum: f64,
    /// Parts in the priced lines, and in all.
    pub parts_priced: u64,
    pub parts: u64,
    /// The earliest and the latest fetch date among the priced lines.
    pub oldest: Option<u64>,
    pub newest: Option<u64>,
}

impl Totals {
    /// Every line is priced: the one case where [`Totals::sum`] is the cost
    /// of the list rather than of part of it.
    pub fn complete(&self) -> bool {
        self.lines > 0 && self.priced == self.lines
    }
}

/// Add lines up. `qtys` and `quotes` go together.
pub fn totals(lines: &[BomLine], quotes: &[LineQuote]) -> Totals {
    let mut t = Totals::default();
    for (line, quote) in lines.iter().zip(quotes) {
        t.lines += 1;
        t.parts += u64::from(line.qty);
        match quote {
            LineQuote::Priced { total, at, .. } => {
                t.priced += 1;
                t.sum += total;
                t.parts_priced += u64::from(line.qty);
                t.oldest = Some(t.oldest.map_or(*at, |o| o.min(*at)));
                t.newest = Some(t.newest.map_or(*at, |o| o.max(*at)));
            }
            LineQuote::NoPrice(_) => t.no_price += 1,
            LineQuote::NotAsked => t.not_asked += 1,
        }
    }
    t
}

/// Whether a price fetched at `at` is old at `now`.
pub fn is_stale(at: u64, now: u64) -> bool {
    now.saturating_sub(at) > STALE_AFTER
}

/// A date, `2026-12-03`, from seconds since 1970 (UTC).
pub fn date(secs: u64) -> String {
    // Howard Hinnant's days-to-civil.
    let days = (secs / 86_400) as i64 + 719_468;
    let era = days.div_euclid(146_097);
    let doe = days.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

/// An amount in a currency, the way the lists show it: no decimals in won
/// and yen (one for a part that costs under a hundred, so a 17.8 won part is
/// not 18), two elsewhere; thousands apart; the code after it.
pub fn money(amount: f64, currency: &str) -> String {
    let decimals = match currency {
        "KRW" | "JPY" if amount.abs() < 100.0 => 1,
        "KRW" | "JPY" => 0,
        _ => 2,
    };
    let text = format!("{:.*}", decimals, amount.abs());
    let (whole, fraction) = text.split_once('.').map_or((text.as_str(), None), |(w, f)| (w, Some(f)));
    let mut grouped = String::new();
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            grouped.push(',');
        }
        grouped.push(c);
    }
    let sign = if amount < 0.0 && text.chars().any(|c| c != '0' && c != '.') { "-" } else { "" };
    match fraction {
        Some(f) => format!("{sign}{grouped}.{f} {currency}"),
        None => format!("{sign}{grouped} {currency}"),
    }
}

/// The currencies the proxy converts to, in the order the setting lists them.
pub const CURRENCIES: [&str; 6] = ["KRW", "USD", "EUR", "JPY", "GBP", "CNY"];

/// A currency code as it may go on a request: three upper-case letters, or
/// the default when it is anything else.
pub fn clean_currency(code: &str) -> String {
    let code = code.trim().to_ascii_uppercase();
    if code.len() == 3 && code.chars().all(|c| c.is_ascii_uppercase()) { code } else { "KRW".to_owned() }
}

/// The note a CSV or a tooltip gives for a line with no price.
pub fn why_text(why: Why) -> &'static str {
    match why {
        Why::NotLibraryPart => "not a library part, so no BrickLink number",
        Why::PartNumberUnsettled => "the BrickLink part number is not settled",
        Why::NoBrickLinkColour => "the colour has no BrickLink number",
        Why::NotSold => "BrickLink does not sell it in this colour",
    }
}

// -- CSV ---------------------------------------------------------------------

/// The header of [`to_csv_priced`]: the plain list's five columns, then what
/// the price is made of. English, like the plain one.
pub const PRICED_HEADER: [&str; 12] = [
    "Part",
    "Colour code",
    "Colour",
    "Quantity",
    "Description",
    "BrickLink part",
    "BrickLink colour",
    "Unit price",
    "Line total",
    "Currency",
    "Price source and date",
    "Price note",
];

/// The list as CSV with prices: every line, priced or not. A line with no
/// price has empty price cells and a note that says why, so a spreadsheet's
/// total of the column is the total of the priced lines and nothing in the
/// file claims more. The last row says how many lines are priced.
pub fn to_csv_priced(bom: &Bom, quotes: &[LineQuote], currency: &str) -> String {
    let mut out = String::from("\u{feff}");
    out.push_str(&PRICED_HEADER.iter().map(|h| csv_field(h, true)).collect::<Vec<_>>().join(","));
    out.push_str("\r\n");
    for (line, quote) in bom.lines.iter().zip(quotes) {
        let description = match line.origin {
            Origin::Library | Origin::Flexible => line.description.clone(),
            Origin::Custom if line.description.is_empty() => crate::bom::CUSTOM_MARK.to_owned(),
            Origin::Custom => format!("{} {}", line.description, crate::bom::CUSTOM_MARK),
            Origin::Missing => crate::bom::MISSING_MARK.to_owned(),
        };
        let key = key_of(line).ok();
        let (unit, total, source, note) = match quote {
            LineQuote::Priced { unit, total, at, .. } => (
                format!("{unit:.4}"),
                format!("{total:.4}"),
                format!("{SOURCE}, fetched {}", date(*at)),
                String::new(),
            ),
            LineQuote::NoPrice(why) => (String::new(), String::new(), String::new(), format!("no price: {}", why_text(*why))),
            LineQuote::NotAsked => (String::new(), String::new(), String::new(), "no price yet: not asked".to_owned()),
        };
        let fields = [
            csv_field(&line.part, true),
            line.color.to_string(),
            csv_field(&line.color_name, true),
            line.qty.to_string(),
            csv_field(&description, true),
            csv_field(&key.as_ref().map_or(String::new(), |k| k.0.clone()), true),
            key.as_ref().map_or(String::new(), |k| k.1.to_string()),
            unit,
            total,
            currency.to_owned(),
            csv_field(&source, true),
            csv_field(&note, true),
        ];
        out.push_str(&fields.join(","));
        out.push_str("\r\n");
    }
    let t = totals(&bom.lines, quotes);
    let note = if t.complete() {
        format!("all {} lines priced", t.lines)
    } else {
        format!("partial: {} of {} lines priced; the sum leaves the others out", t.priced, t.lines)
    };
    let fields = [
        csv_field("Total", true),
        String::new(),
        String::new(),
        t.parts.to_string(),
        String::new(),
        String::new(),
        String::new(),
        String::new(),
        format!("{:.4}", t.sum),
        currency.to_owned(),
        csv_field(SOURCE, true),
        csv_field(&note, true),
    ];
    out.push_str(&fields.join(","));
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(part: &str, color: u16, qty: u32, origin: Origin) -> BomLine {
        BomLine {
            part: part.into(),
            color,
            color_name: format!("Colour {color}"),
            qty,
            description: format!("Part {part}"),
            origin,
            bricklink: Vec::new(),
            bricklink_taken_by: None,
        }
    }

    #[test]
    fn a_line_is_a_bricklink_part_and_colour_or_says_why_not() {
        // LDraw 4 is Red, BrickLink 5.
        assert_eq!(key_of(&line("3001", 4, 1, Origin::Library)), Ok(("3001".into(), 5)));
        assert_eq!(key_of(&line("3626cpr0001", 4, 1, Origin::Library)), Err(Why::PartNumberUnsettled));
        assert_eq!(key_of(&line("3001", 4, 1, Origin::Missing)), Err(Why::NotLibraryPart));
        assert_eq!(key_of(&line("mine", 4, 1, Origin::Custom)), Err(Why::NotLibraryPart));
        assert_eq!(key_of(&line("3001", 9999, 1, Origin::Library)), Err(Why::NoBrickLinkColour));
    }

    #[test]
    fn a_price_is_a_line_total_and_a_missing_one_is_never_a_zero() {
        let mut table = PriceTable::new("KRW");
        table.set("3001", 5, Entry::Priced { price: Price { avg: 200.0, qty_avg: 250.0, min: 10.0, max: 900.0, lots: 3, qty: 99 }, at: 1_000 });
        table.set("3002", 5, Entry::NotSold { at: 1_000 });
        let lines = vec![
            line("3001", 4, 3, Origin::Library),
            line("3002", 4, 2, Origin::Library),
            line("3003", 4, 1, Origin::Library),
            line("3626cpr0001", 4, 1, Origin::Library),
        ];
        let quotes: Vec<LineQuote> = lines.iter().map(|l| quote_line(l, &table)).collect();
        assert!(matches!(quotes[0], LineQuote::Priced { unit, total, .. } if unit == 200.0 && total == 600.0));
        assert_eq!(quotes[1], LineQuote::NoPrice(Why::NotSold));
        assert_eq!(quotes[2], LineQuote::NotAsked);
        assert_eq!(quotes[3], LineQuote::NoPrice(Why::PartNumberUnsettled));
        let t = totals(&lines, &quotes);
        assert_eq!((t.lines, t.priced, t.no_price, t.not_asked), (4, 1, 2, 1));
        assert_eq!(t.sum, 600.0);
        assert_eq!((t.parts_priced, t.parts), (3, 7));
        assert!(!t.complete(), "one of four is not the cost of the list");
        assert_eq!((t.oldest, t.newest), (Some(1_000), Some(1_000)));
    }

    #[test]
    fn only_a_list_with_every_line_priced_is_complete() {
        let table = PriceTable::with_prices("USD", [(("3001".to_owned(), 5), 0.1)], 5);
        let lines = vec![line("3001", 4, 2, Origin::Library)];
        let quotes = quote_all(&Bom { lines: lines.clone() }, &table);
        assert!(totals(&lines, &quotes).complete());
        assert!(!totals(&[], &[]).complete(), "an empty list is not complete either");
    }

    #[test]
    fn a_price_is_old_after_a_week() {
        assert!(!is_stale(1_000, 1_000 + STALE_AFTER));
        assert!(is_stale(1_000, 1_001 + STALE_AFTER));
        assert!(!is_stale(5_000, 1_000), "a clock that went back is not old");
    }

    #[test]
    fn a_date_is_the_calendar_day_in_utc() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(951_782_400), "2000-02-29");
        assert_eq!(date(1_796_342_400), "2026-12-04");
        assert_eq!(date(1_796_342_399), "2026-12-03");
    }

    #[test]
    fn money_reads_the_way_the_currency_is_written() {
        assert_eq!(money(205.27, "KRW"), "205 KRW");
        assert_eq!(money(17.83, "KRW"), "17.8 KRW");
        assert_eq!(money(1_234_567.4, "KRW"), "1,234,567 KRW");
        assert_eq!(money(0.1, "USD"), "0.10 USD");
        assert_eq!(money(1234.5, "EUR"), "1,234.50 EUR");
        assert_eq!(money(-12.0, "USD"), "-12.00 USD");
        assert_eq!(money(0.0, "USD"), "0.00 USD");
    }

    #[test]
    fn a_currency_is_three_capital_letters_or_the_default() {
        assert_eq!(clean_currency(" usd "), "USD");
        assert_eq!(clean_currency("US&D"), "KRW");
        assert_eq!(clean_currency(""), "KRW");
        assert_eq!(clean_currency("EURO"), "KRW");
    }

    #[test]
    fn the_priced_csv_says_what_it_is_made_of_and_how_much_of_it_is_known() {
        let mut table = PriceTable::new("KRW");
        table.set("3001", 5, Entry::Priced { price: Price { avg: 200.0, qty_avg: 0.0, min: 0.0, max: 0.0, lots: 1, qty: 1 }, at: 1_796_342_399 });
        let bom = Bom { lines: vec![line("3001", 4, 3, Origin::Library), line("99999", 4, 1, Origin::Missing)] };
        let quotes = quote_all(&bom, &table);
        let csv = to_csv_priced(&bom, &quotes, "KRW");
        assert!(csv.starts_with('\u{feff}'));
        let rows: Vec<&str> = csv.trim_start_matches('\u{feff}').split("\r\n").collect();
        assert!(rows[0].starts_with("Part,Colour code,Colour,Quantity,Description,BrickLink part"), "{}", rows[0]);
        assert_eq!(
            rows[1],
            "3001,4,Colour 4,3,Part 3001,3001,5,200.0000,600.0000,KRW,\"BrickLink, stock average, new, fetched 2026-12-03\","
        );
        assert!(rows[2].contains("no price: not a library part"), "{}", rows[2]);
        assert!(rows[2].contains(",,,,KRW,,"), "no price cells for an unpriced line: {}", rows[2]);
        assert!(rows[3].starts_with("Total,,,4,"), "{}", rows[3]);
        assert!(rows[3].contains("partial: 1 of 2 lines priced"), "{}", rows[3]);
    }
}
