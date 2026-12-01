//! Finding a part from what a builder would say: "2x4 brick", "1 by 2
//! plate with clip", "경사 블록 2x2", "투명 파랑 원형 타일", "brcik 1x2",
//! "3070".
//!
//! **Everything here is local.** The query is read with word tables
//! ([`lexicon`]) and the library's own descriptions, keywords, categories,
//! aliases and BrickLink notes; nothing is sent anywhere and no model is
//! loaded. Whether anything may ever go to an outside service is a decision
//! not yet made (see `docs/ai-part-search.md`), so the one finder that exists
//! is [`LocalFinder`], behind [`PartFinder`] — the place another would plug
//! in, without the browser changing.
//!
//! The ranking is a sum of named parts ([`Reason`]), each with a fixed weight
//! (`index::weights`), so every result can say why it is where it is.

use litor_model::PartId;

use crate::taxonomy::{Node, Within};
use crate::{Catalog, CategoryId};

pub mod eval;
mod index;
pub mod lexicon;
mod parse;

pub(crate) use index::{Index, is_printed};
pub use parse::{Understood, Word};

/// What was asked.
#[derive(Debug, Clone, Copy)]
pub struct Request<'a> {
    pub text: &'a str,
    /// Only parts in this category, or this place in the tree.
    pub within: Option<Within>,
    /// How many hits to hand back; [`Found::total`] counts them all.
    pub limit: usize,
}

/// One part found, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub part: PartId,
    /// Higher is better. Only the order means anything.
    pub score: i32,
    /// What it matched on, strongest first.
    pub reasons: Vec<Reason>,
    /// The words of the query it does not have, for a part shown because
    /// nothing has them all.
    pub missing: Vec<String>,
}

/// Why a part was found.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    /// Its own part number, as typed.
    Number,
    /// Its part number starts with what was typed.
    NumberStart,
    /// BrickLink's number for it, as typed.
    BrickLink(String),
    /// A number the library keeps for it as an alias.
    Alias(String),
    /// Its size, as typed.
    Size,
    /// The first two of its sizes are the ones typed; it has a third.
    SizeAlmost,
    /// Its category is a word of the query.
    Category(CategoryId),
    /// A word of the query in its name (the library's word).
    Word(String),
    /// A word of the query in its keywords only.
    Keyword(String),
    /// Printed or decorated, as asked.
    Printed,
    /// Made in the colour asked for, by the colour list.
    InColour,
}

/// A way out of a search that found nothing, or too much.
#[derive(Debug, Clone, PartialEq)]
pub enum Suggestion {
    /// The same search without one of its words, and how many it finds.
    Without { word: String, query: String, count: usize },
    /// Only one place in the tree of what it found, and how many are there.
    InGroup { node: Node, count: usize },
    /// A size the parts it found come in, and how many do.
    WithSize { size: String, query: String, count: usize },
    /// The category or the tree's filter took everything away: how many
    /// there are in all.
    EveryCategory { count: usize },
}

/// What a search came back with.
#[derive(Debug, Clone, Default)]
pub struct Found {
    pub hits: Vec<Hit>,
    pub total: usize,
    /// How the query was read.
    pub understood: Understood,
    /// Nothing has every word; the hits are the closest.
    pub closest_only: bool,
    /// A query too broad to be useful as it stands.
    pub ambiguous: bool,
    pub suggestions: Vec<Suggestion>,
}

impl Found {
    pub fn parts(&self) -> Vec<PartId> {
        self.hits.iter().map(|h| h.part).collect()
    }
}

/// Something that finds parts from words.
///
/// The browser asks [`Catalog::find_parts`], which asks the local finder.
/// A finder that ranks another way — an embedding of the descriptions, a
/// service that has seen photographs — would implement this, and could be
/// handed the local [`Found`] to re-rank rather than starting over. None
/// does yet: see `docs/ai-part-search.md` on what waits for a decision.
pub trait PartFinder: Send + Sync {
    /// A short name, for the evaluation's output.
    fn name(&self) -> &'static str;
    fn find(&self, catalog: &Catalog, request: &Request<'_>) -> Found;
}

/// The finder that runs here, on the word tables and the library.
#[derive(Debug, Clone, Copy, Default)]
pub struct LocalFinder;

impl PartFinder for LocalFinder {
    fn name(&self) -> &'static str {
        "local"
    }

    fn find(&self, catalog: &Catalog, request: &Request<'_>) -> Found {
        catalog.search_index().find(catalog, request, true)
    }
}

/// A word as the index keeps it: lower-case, a plural folded to its
/// singular. Numbers and words with digits are left as they are.
pub fn stem(word: &str) -> String {
    let w = word.to_lowercase();
    if w.chars().any(|c| c.is_ascii_digit()) || !w.is_ascii() || w.len() <= 3 {
        return w;
    }
    if let Some(base) = w.strip_suffix("ies") {
        return format!("{base}y");
    }
    for ending in ["ches", "shes", "sses", "xes"] {
        if w.ends_with(ending) {
            return w[..w.len() - 2].to_owned();
        }
    }
    if w.ends_with('s') && !w.ends_with("ss") && !w.ends_with("us") {
        return w[..w.len() - 1].to_owned();
    }
    w
}

pub(crate) fn is_hangul(c: char) -> bool {
    matches!(c, '\u{AC00}'..='\u{D7A3}' | '\u{3131}'..='\u{318E}' | '\u{1100}'..='\u{11FF}')
}

/// A number as a size: `2`, `0.667`, `2/3`.
pub(crate) fn number(token: &str) -> Option<f32> {
    if token.is_empty() || !token.chars().all(|c| c.is_ascii_digit() || c == '.' || c == '/') {
        return None;
    }
    if let Some((a, b)) = token.split_once('/') {
        let (a, b): (f32, f32) = (a.parse().ok()?, b.parse().ok()?);
        return (b != 0.0).then(|| a / b);
    }
    token.parse().ok()
}

/// Text cut into the words a search compares: lower-case runs of letters
/// and digits, a decimal or a fraction kept whole, Hangul apart from the
/// Latin beside it, and "2x4" or "2by4" taken apart into "2 x 4".
pub fn words(text: &str) -> Vec<String> {
    let lower = text.to_lowercase().replace(['×', '✕', '*'], " x ").replace("곱하기", " x ");
    let chars: Vec<char> = lower.chars().collect();
    let mut raw: Vec<String> = Vec::new();
    let mut current = String::new();
    for (i, &c) in chars.iter().enumerate() {
        let joins = c.is_alphanumeric()
            || ((c == '.' || c == '/')
                && current.chars().last().is_some_and(|p| p.is_ascii_digit())
                && chars.get(i + 1).is_some_and(|n| n.is_ascii_digit()));
        if joins {
            // Hangul beside Latin is two words: "2x2경사".
            if current.chars().last().is_some_and(|p| is_hangul(p) != is_hangul(c)) {
                raw.push(std::mem::take(&mut current));
            }
            current.push(c);
        } else if !current.is_empty() {
            raw.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        raw.push(current);
    }

    let mut out = Vec::with_capacity(raw.len());
    for token in raw {
        match split_size(&token) {
            Some(pieces) => out.extend(pieces),
            None => out.push(token),
        }
    }
    out
}

/// "2x4", "1x2x3", "2by4", "2x" as their pieces; `None` for anything else.
fn split_size(token: &str) -> Option<Vec<String>> {
    let spaced = token.replace("by", "x").replace("바이", "x");
    if !spaced.contains('x') || !spaced.starts_with(|c: char| c.is_ascii_digit()) {
        return None;
    }
    let pieces: Vec<&str> = spaced.split('x').collect();
    let ok = pieces.iter().enumerate().all(|(i, p)| number(p).is_some() || (p.is_empty() && i == pieces.len() - 1));
    if !ok || pieces.len() < 2 {
        return None;
    }
    let mut out = Vec::new();
    for (i, p) in pieces.iter().enumerate() {
        if i > 0 {
            out.push("x".to_owned());
        }
        if !p.is_empty() {
            out.push((*p).to_owned());
        }
    }
    Some(out)
}

/// A size as the browser shows it: "2 × 4", "1 × 1 × 0.667".
pub fn size_text(size: &[f32]) -> String {
    size.iter()
        .map(|n| {
            if n.fract() == 0.0 {
                format!("{}", *n as i64)
            } else {
                let s = format!("{n:.3}");
                s.trim_end_matches('0').trim_end_matches('.').to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" × ")
}

impl Catalog {
    /// Search with the local finder: natural words, sizes, colours, numbers
    /// in either catalogue, in English or Korean. See [`crate::search`].
    pub fn find_parts(&self, text: &str, category: Option<CategoryId>, limit: usize) -> Found {
        self.find_parts_within(text, category.map(Within::Category), limit)
    }

    /// [`Catalog::find_parts`] in one category or one place in the tree.
    pub fn find_parts_within(&self, text: &str, within: Option<Within>, limit: usize) -> Found {
        LocalFinder.find(self, &Request { text, within, limit })
    }

    /// The index the local finder reads, built on first use: one pass over
    /// the descriptions, well under the scan that listed them.
    pub(crate) fn search_index(&self) -> &Index {
        self.search_index.get_or_init(|| Index::build(self))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_take_sizes_apart_and_keep_numbers_whole() {
        assert_eq!(words("2x4 Brick"), ["2", "x", "4", "brick"]);
        assert_eq!(words("Brick  2 x  4"), ["brick", "2", "x", "4"]);
        assert_eq!(words("2×4"), ["2", "x", "4"]);
        assert_eq!(words("2by4"), ["2", "x", "4"]);
        assert_eq!(words("Slope 1 x 1 x 0.667"), ["slope", "1", "x", "1", "x", "0.667"]);
        assert_eq!(words("Technic Pin 1/2"), ["technic", "pin", "1/2"]);
        assert_eq!(words("2x2경사블록"), ["2", "x", "2", "경사블록"]);
        assert_eq!(words("3626cpr0001"), ["3626cpr0001"]);
        assert_eq!(words("(Thick C-Clip)"), ["thick", "c", "clip"]);
        assert_eq!(words("box"), ["box"], "a word with an x in it is a word");
    }

    #[test]
    fn plurals_fold_and_numbers_stay() {
        assert_eq!(stem("Clips"), "clip");
        assert_eq!(stem("axles"), "axle");
        assert_eq!(stem("boxes"), "box");
        assert_eq!(stem("glass"), "glass");
        assert_eq!(stem("studs"), "stud");
        assert_eq!(stem("accessories"), "accessory");
        assert_eq!(stem("3001s"), "3001s");
        assert_eq!(stem("bus"), "bus");
    }

    #[test]
    fn a_size_reads_back_as_it_was_meant() {
        assert_eq!(size_text(&[2.0, 4.0]), "2 × 4");
        assert_eq!(size_text(&[1.0, 1.0, 0.667]), "1 × 1 × 0.667");
        assert_eq!(number("2/3").map(|n| (n * 1000.0).round()), Some(667.0));
    }

    fn first(c: &Catalog, q: &str) -> Option<String> {
        c.find_parts(q, None, 5).hits.first().map(|h| c.designation(h.part).to_owned())
    }

    #[test]
    fn the_procedural_parts_are_found_in_either_language_and_through_a_slip() {
        let c = Catalog::new();
        for q in ["2x4 brick", "brick 2 x 4", "4 by 2 brick", "two by four brick", "2x4 블록", "2X4블록", "brcik 2x4", "3001"] {
            assert_eq!(first(&c, q).as_deref(), Some("3001"), "{q}");
        }
        assert_eq!(first(&c, "1x2 플레이트").as_deref(), Some("3023b"));
        assert_eq!(first(&c, "1x1 타일").as_deref(), Some("3070b"));

        let found = c.find_parts("red 2x4 brick", None, 5);
        assert_eq!(found.understood.colour, Some(4));
        assert_eq!(found.understood.size, Some(vec![2.0, 4.0]));
        let hit = &found.hits[0];
        assert!(hit.reasons.contains(&Reason::Size) && hit.reasons.contains(&Reason::Word("brick".into())), "{:?}", hit.reasons);

        let slip = c.find_parts("brcik 2x4", None, 5);
        assert!(slip.understood.words.iter().any(|w| w.typed == "brcik" && w.library == "brick" && w.corrected));
    }

    #[test]
    fn a_search_that_finds_nothing_says_what_to_drop() {
        let c = Catalog::new();
        let found = c.find_parts("qwzx", None, 5);
        assert_eq!((found.total, found.understood.unknown.clone()), (0, vec!["qwzx".to_owned()]));

        // No 2 x 6 tile among the twenty: the closest come back, marked, with
        // the searches that would find something — a 2 x 6 of another kind,
        // a tile of another size.
        let found = c.find_parts("2x6 tile", None, 5);
        assert!(found.closest_only, "{:?}", found.hits);
        assert!(!found.hits.is_empty() && !found.hits[0].missing.is_empty());
        let without: Vec<&str> = found
            .suggestions
            .iter()
            .filter_map(|s| match s {
                Suggestion::Without { query, .. } => Some(query.as_str()),
                _ => None,
            })
            .collect();
        assert!(without.contains(&"tile"), "{without:?}");
        assert!(without.iter().any(|q| q.contains('2') && q.contains('6')), "{without:?}");

        // A category that has none: the count across every category.
        let plates = c.categories().iter().position(|i| i.name == "Plate").map(|i| CategoryId(i as u16));
        let found = c.find_parts("2x4 brick", plates, 5);
        assert!(found.suggestions.iter().any(|s| matches!(s, Suggestion::EveryCategory { count } if *count > 0)), "{:?}", found.suggestions);
    }

    #[test]
    fn an_empty_search_is_the_whole_list_in_the_browsers_order() {
        let c = Catalog::new();
        let found = c.find_parts("  ", None, usize::MAX);
        assert_eq!(found.total, c.len());
        assert_eq!(found.parts(), c.search("", None, usize::MAX).0);
    }

    #[test]
    fn the_library_reads_korean_colours_features_and_numbers() {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            crate::skip::no_library();
            return;
        }
        let colour = |q: &str| c.find_parts(q, None, 1).understood.colour.map(|code| c.color_name(code).to_owned());
        assert_eq!(colour("투명 파랑 원형 타일").as_deref(), Some("Trans Dark Blue"));
        assert_eq!(colour("밝은 회색 플레이트").as_deref(), Some("Light Bluish Grey"));
        assert_eq!(colour("trans-clear tile").as_deref(), Some("Trans Clear"));
        assert_eq!(colour("lbg plate").as_deref(), Some("Light Bluish Grey"));
        assert_eq!(colour("magnet"), None, "a part's name, not a colour");

        let read = c.find_parts("클립이 달린 1x2 플레이트", None, 1).understood;
        let words: Vec<&str> = read.words.iter().map(|w| w.library.as_str()).collect();
        assert_eq!((words, read.size.clone(), read.unknown.clone()), (vec!["clip", "plate"], Some(vec![1.0, 2.0]), vec![]));

        // BrickLink's number, and the reason says so.
        let found = c.find_parts("3070", None, 3);
        assert_eq!(c.designation(found.hits[0].part), "3070b");
        assert_eq!(found.hits[0].reasons, vec![Reason::BrickLink("3070".into())]);

        // Printed parts wait until asked for.
        let plain = c.find_parts("1x1 round tile", None, 20);
        assert!(plain.hits.iter().take(10).all(|h| !c.description(h.part).contains("Sticker")));
        let printed = c.find_parts("printed 1x1 round tile", None, 5);
        assert!(printed.hits.iter().all(|h| h.reasons.contains(&Reason::Printed)), "{:?}", printed.hits);

        // Too broad: where to look, and the sizes it comes in.
        let broad = c.find_parts("brick", None, 5);
        assert!(broad.ambiguous);
        assert!(broad.suggestions.iter().any(|s| matches!(s, Suggestion::InGroup { .. })));
        assert!(broad.suggestions.iter().any(|s| matches!(s, Suggestion::WithSize { .. })));
    }
}
