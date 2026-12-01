//! The local finder's index and its scoring.
//!
//! Built once per catalog from what the scan already read: each listed
//! part's description cut into words, its keywords, its size, whether it is
//! printed. A query is then one pass over twenty thousand small records —
//! measured in `tests/search_eval.rs`.

use std::collections::HashMap;

use litor_model::PartId;

use super::parse;
use super::{Found, Hit, Reason, Request, Suggestion, number, size_text, stem, words};
use crate::{Catalog, CategoryId};
use crate::taxonomy::{Group, Leaf, Node, Within};

/// A place's order in the tree, for a stable tie.
fn order(node: Node) -> (usize, usize) {
    let group = Group::ALL.iter().position(|g| *g == node.group()).unwrap_or(0);
    match node {
        Node::Group(_) => (group, 0),
        Node::Leaf(l) => (group, 1 + Leaf::ALL.iter().position(|x| *x == l).unwrap_or(0)),
    }
}

/// What each kind of match is worth. A part's score is the sum of the ones
/// that apply to it, and its reasons are the same list — the order a
/// builder sees is the arithmetic below and nothing else.
pub mod weights {
    /// Its own part number.
    pub const NUMBER: i32 = 1000;
    /// BrickLink's number for it.
    pub const BRICKLINK: i32 = 900;
    /// A number its aliases go by.
    pub const ALIAS: i32 = 850;
    /// Its number starts with what was typed.
    pub const NUMBER_START: i32 = 300;
    /// The size typed, exactly.
    pub const SIZE: i32 = 150;
    /// The first two sizes typed; the part has a third, or names its
    /// length alone ("Technic Beam 3" for "1 x 3").
    pub const SIZE_ALMOST: i32 = 90;
    /// Another size.
    pub const SIZE_OTHER: i32 = -200;
    /// No size in its name, when one was asked for.
    pub const SIZE_NONE: i32 = -120;
    /// A word that is the first of its name: "Brick" in "Brick 2 x 4",
    /// not in "Slope Brick 45 2 x 2".
    pub const HEAD: i32 = 70;
    /// A word anywhere in its name.
    pub const WORD: i32 = 50;
    /// A word its name has a longer form of: "curv", "curved".
    pub const PREFIX: i32 = 25;
    /// A word only its keywords have.
    pub const KEYWORD: i32 = 25;
    /// A word that is its category.
    pub const CATEGORY: i32 = 30;
    /// A word of the query it does not have.
    pub const MISSING: i32 = -80;
    /// Printed, decorated or a sticker, when that was not asked for.
    pub const PRINTED_UNASKED: i32 = -90;
    pub const PRINTED_ASKED: i32 = 40;
    /// Plain, when printed was asked for.
    pub const PLAIN_ASKED: i32 = -40;
    pub const OBSOLETE: i32 = -60;
    /// From a library other than the official one.
    pub const UNOFFICIAL: i32 = -15;
    /// A word asked for that is in what the part is, not only in what it
    /// has: "Round" in "Plate 2 x 2 Round", not in "Plate 2 x 2 with Corner
    /// Round".
    pub const MAIN: i32 = 8;
    /// Each word of what it is the query did not ask for: the plainer part
    /// first.
    pub const EXTRA_WORD: i32 = -4;
    /// Each word of what it has ("with Hollow Stud") not asked for.
    pub const EXTRA_DETAIL: i32 = -1;
    /// Another building system, not asked for.
    pub const OTHER_SYSTEM: i32 = -30;
    /// Per eight printed or sticker versions the library has of a plain
    /// part, up to three: the library's own measure of which parts are
    /// common, and what puts the 1 x 1 round tile above the 3 x 3 when
    /// neither is asked for by size. A tiebreak, not a reason.
    pub const COMMON_PER_EIGHT: i32 = 1;
    pub const COMMON_MAX: i32 = 3;
    /// A `u` number: a part LEGO's own number for is not known, and one
    /// rarely met.
    pub const UNNUMBERED: i32 = -5;
    /// The second size typed, as the part's second: the bracket's other
    /// arm. Another second size counts against it.
    pub const THEN_SIZE: i32 = 60;
    pub const THEN_SIZE_OTHER: i32 = -60;
    /// Made in the colour asked for, by the colour list (when there is one).
    pub const IN_COLOUR: i32 = 10;
    pub const NOT_IN_COLOUR: i32 = -10;
}

use weights as w;

const NONE: u32 = u32::MAX;

/// Words of a name that say nothing a builder would miss: LDraw names every
/// current tile "with Groove".
const NEUTRAL: &[&str] = &["groove"];

/// The first words of parts of other building systems. A search for "40
/// tooth gear" is after the Technic one unless it says Duplo.
const OTHER_SYSTEMS: &[&str] = &["duplo", "primo", "quatro", "znap", "modulex", "scala"];

/// A query too broad to use as it stands has at least this many matches.
const AMBIGUOUS: usize = 150;

/// One listed part, as the finder reads it.
struct Part {
    id: PartId,
    category: CategoryId,
    /// Its name's first word.
    head: u32,
    /// Its name's words, sorted.
    words: Box<[u32]>,
    /// The words with letters that say what it is, before any "with": what
    /// [`weights::EXTRA_WORD`] counts, and where [`weights::MAIN`] looks.
    main: Box<[u32]>,
    /// Those after it: what [`weights::EXTRA_DETAIL`] counts.
    detail: Box<[u32]>,
    /// Of another system — Duplo, Znap — and not System bricks.
    other_system: Option<u32>,
    keywords: Box<[u32]>,
    size: [f32; 3],
    sizes: u8,
    /// The size after it, when the name gives two.
    then: [f32; 3],
    thens: u8,
    unnumbered: bool,
    printed: bool,
    obsolete: bool,
    unofficial: bool,
    len: u16,
    /// Printed and sticker versions of it the library lists.
    variants: u16,
}

pub(crate) struct Index {
    vocab: HashMap<String, u32>,
    names: Vec<String>,
    /// How many names use each word; keyword-only words count 0.
    freq: Vec<u32>,
    parts: Vec<Part>,
    /// Each category's first word.
    category_head: Vec<u32>,
    /// Colour names, normalised, to codes.
    colours: HashMap<String, u16>,
    /// Alias numbers to the part they stand for.
    aliases: HashMap<String, PartId>,
}

/// Whether a part is printed or decorated: its name says so, or its number
/// has a pattern suffix — `3001p01`, `3626cpr0001`, `15068dy9`.
pub(crate) fn is_printed(designation: &str, name_words: &[String]) -> bool {
    if name_words.iter().any(|w| matches!(w.as_str(), "pattern" | "sticker" | "print" | "printed" | "decorated")) {
        return true;
    }
    let rest = designation.trim_start_matches(|c: char| c.is_ascii_digit());
    if rest.len() == designation.len() {
        return false;
    }
    let tail = |s: &str| (s.starts_with('p') || s.starts_with('d')) && s.chars().any(|c| c.is_ascii_digit());
    tail(rest) || rest.char_indices().nth(1).is_some_and(|(at, _)| rest.starts_with(|c: char| c.is_ascii_lowercase()) && tail(&rest[at..]))
}

/// The plain part a printed number is a version of: `98138d01` is `98138`,
/// `3626cpr0001` is `3626c`.
fn plain_of(designation: &str) -> &str {
    let digits = designation.len() - designation.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    let rest = &designation[digits..];
    let lettered = rest.len() > 1 && rest.starts_with(|c: char| c.is_ascii_lowercase()) && rest[1..].starts_with(['p', 'd']);
    &designation[..digits + usize::from(lettered)]
}

/// The first size a name gives: "Brick 2 x 4" is [2, 4].
fn size_of(tokens: &[String]) -> ([f32; 3], u8, usize) {
    for i in 0..tokens.len() {
        let Some(first) = number(&tokens[i]) else { continue };
        if tokens.get(i + 1).map(String::as_str) != Some("x") {
            continue;
        }
        let Some(second) = tokens.get(i + 2).and_then(|t| number(t)) else { continue };
        let third = (tokens.get(i + 3).map(String::as_str) == Some("x")).then(|| tokens.get(i + 4).and_then(|t| number(t))).flatten();
        return match third {
            Some(t) => ([first, second, t], 3, i + 5),
            None => ([first, second, 0.0], 2, i + 3),
        };
    }
    ([0.0; 3], 0, 0)
}

fn near(a: f32, b: f32) -> bool {
    (a - b).abs() < 0.01
}

/// Optimal string alignment distance, cut off past `max`.
fn distance(a: &[u8], b: &[u8], max: usize) -> usize {
    if a.len().abs_diff(b.len()) > max {
        return max + 1;
    }
    let (n, m) = (a.len(), b.len());
    let mut d = vec![vec![0usize; m + 1]; n + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for j in 0..=m {
        d[0][j] = j;
    }
    for i in 1..=n {
        let mut best = usize::MAX;
        for j in 1..=m {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut v = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                v = v.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = v;
            best = best.min(v);
        }
        if best > max {
            return max + 1;
        }
    }
    d[n][m]
}

/// A word of a query, ready to hold against a part.
struct Term {
    typed: String,
    library: String,
    /// The vocabulary ids that count as the word, and the ones that count
    /// as a longer form of it.
    exact: Vec<u32>,
    prefix: Vec<u32>,
}

impl Term {
    fn matches(&self, word: u32) -> Option<bool> {
        if self.exact.contains(&word) {
            Some(true)
        } else if self.prefix.binary_search(&word).is_ok() {
            Some(false)
        } else {
            None
        }
    }
}

impl Index {
    pub(crate) fn build(catalog: &Catalog) -> Self {
        let mut index = Self {
            vocab: HashMap::new(),
            names: Vec::new(),
            freq: Vec::new(),
            parts: Vec::with_capacity(catalog.len()),
            category_head: Vec::new(),
            colours: HashMap::new(),
            aliases: HashMap::new(),
        };
        for info in catalog.categories() {
            let head = words(&info.name).first().map(|w| stem(w));
            let id = head.map_or(NONE, |h| index.intern(&h, false));
            index.category_head.push(id);
        }
        for (i, entry) in catalog.entries.iter().enumerate() {
            if entry.hidden {
                continue;
            }
            let id = PartId(i as u16);
            let tokens = words(&entry.description);
            let (size, sizes, end) = size_of(&tokens);
            let (then, thens, _) = if sizes > 0 { size_of(&tokens[end..]) } else { ([0.0; 3], 0, 0) };
            let named: Vec<String> = tokens.iter().filter(|t| t.as_str() != "x").map(|t| stem(t)).collect();
            let mut ids: Vec<u32> = named.iter().map(|t| index.intern(t, true)).collect();
            let head = ids.first().copied().unwrap_or(NONE);
            ids.sort_unstable();
            ids.dedup();
            // What it is, then what it has: "Tile 2 x 2 Round" "with Groove".
            let (mut main, mut detail): (Vec<u32>, Vec<u32>) = (Vec::new(), Vec::new());
            let mut after = false;
            let slope = named.first().is_some_and(|w| w == "slope");
            for word in &named {
                if word == "with" || word == "without" {
                    after = true;
                }
                let counted = word.chars().any(char::is_alphabetic)
                    && !super::lexicon::STOPWORDS.contains(&word.as_str())
                    && !matches!(word.as_str(), "with" | "without")
                    && !NEUTRAL.contains(&word.as_str())
                    // LDraw's older "Slope Brick 45" is a slope, as its newer
                    // "Slope 45" says.
                    && !(slope && word == "brick");
                if counted {
                    let id = index.vocab[word.as_str()];
                    if after { detail.push(id) } else { main.push(id) }
                }
            }
            for list in [&mut main, &mut detail] {
                list.sort_unstable();
                list.dedup();
            }
            let other_system = named.first().and_then(|w| OTHER_SYSTEMS.contains(&w.as_str()).then(|| index.vocab[w.as_str()]));
            let mut keywords: Vec<u32> = entry.keywords.iter().flat_map(|k| words(k)).map(|t| stem(&t)).map(|t| index.intern(&t, false)).collect();
            keywords.sort_unstable();
            keywords.dedup();
            for alias in &entry.aliases {
                index.aliases.insert(alias.to_lowercase(), id);
            }
            let description = entry.description.to_lowercase();
            index.parts.push(Part {
                id,
                category: entry.category,
                head,
                words: ids.into(),
                main: main.into(),
                detail: detail.into(),
                other_system,
                keywords: keywords.into(),
                size,
                sizes,
                then,
                thens,
                unnumbered: entry.designation.starts_with('u') && entry.designation[1..].starts_with(|c: char| c.is_ascii_digit()),
                printed: is_printed(&entry.designation, &named),
                obsolete: description.contains("obsolete") || description.starts_with('~'),
                unofficial: catalog.is_unofficial(id),
                len: entry.description.len().min(u16::MAX as usize) as u16,
                variants: 0,
            });
        }
        let mut variants: HashMap<&str, u16> = HashMap::new();
        for part in index.parts.iter().filter(|p| p.printed) {
            *variants.entry(plain_of(catalog.designation(part.id))).or_default() += 1;
        }
        let counts: Vec<u16> = index.parts.iter().map(|p| variants.get(catalog.designation(p.id)).copied().unwrap_or(0)).collect();
        for (part, n) in index.parts.iter_mut().zip(counts) {
            part.variants = if part.printed { 0 } else { n };
        }
        for colour in catalog.palette() {
            let key = |name: &str| name.to_lowercase().replace(['_', '-'], " ").replace("gray", "grey");
            index.colours.entry(key(&colour.name)).or_insert(colour.code);
            if let Some(lego) = &colour.lego_name {
                index.colours.entry(key(lego)).or_insert(colour.code);
            }
        }
        index
    }

    fn intern(&mut self, word: &str, named: bool) -> u32 {
        let id = match self.vocab.get(word) {
            Some(id) => *id,
            None => {
                let id = self.names.len() as u32;
                self.vocab.insert(word.to_owned(), id);
                self.names.push(word.to_owned());
                self.freq.push(0);
                id
            }
        };
        if named {
            self.freq[id as usize] += 1;
        }
        id
    }

    /// The colour of a normalised name.
    pub(super) fn colour(&self, phrase: &str) -> Option<u16> {
        self.colours.get(phrase).copied()
    }

    /// Whether a colour name typed is the colour rather than a word of a
    /// part's name: "red" is a colour, "rust" or "magnet" are better read as
    /// what the parts are called.
    pub(super) fn may_be_colour(&self, phrase: &str) -> bool {
        const PLAIN: &[&str] = &[
            "red", "blue", "yellow", "green", "black", "white", "orange", "tan", "lime", "purple", "pink", "grey", "gray",
            "brown", "gold", "silver", "clear", "azure", "navy", "beige", "teal", "lbg", "dbg", "magenta", "violet",
        ];
        if phrase.contains(' ') || PLAIN.contains(&phrase) {
            return true;
        }
        self.vocab.get(phrase).is_none_or(|id| self.freq[*id as usize] < 5)
    }

    /// Whether a word is in some part's name (`Some(true)`), or only in
    /// some keywords (`Some(false)`).
    pub(super) fn knows(&self, word: &str) -> Option<bool> {
        self.vocab.get(word).map(|id| self.freq[*id as usize] > 0)
    }

    pub(super) fn starts_a_word(&self, start: &str) -> bool {
        self.names.iter().zip(&self.freq).any(|(n, f)| *f > 0 && n.starts_with(start))
    }

    /// The word a slip was meant to be: the commonest name word within one
    /// edit (two for a long word).
    pub(super) fn correct(&self, word: &str) -> Option<String> {
        if word.len() < 4 || !word.chars().all(|c| c.is_ascii_alphabetic()) {
            return None;
        }
        let max = if word.len() >= 7 { 2 } else { 1 };
        let mut best: Option<(usize, u32, &str)> = None;
        for (name, freq) in self.names.iter().zip(&self.freq) {
            if *freq == 0 || name.len() < 3 || !name.is_ascii() {
                continue;
            }
            let d = distance(word.as_bytes(), name.as_bytes(), max);
            if d > max {
                continue;
            }
            if best.is_none_or(|(bd, bf, _)| d < bd || (d == bd && *freq > bf)) {
                best = Some((d, *freq, name));
            }
        }
        best.map(|(.., name)| name.to_owned())
    }

    fn term(&self, word: &parse::Word) -> Term {
        let mut exact: Vec<u32> = Vec::new();
        for form in [word.library.as_str(), &stem(&word.typed)] {
            if let Some(id) = self.vocab.get(form)
                && !exact.contains(id)
            {
                exact.push(*id);
            }
        }
        let prefix: Vec<u32> = if word.partial || exact.is_empty() {
            (0..self.names.len() as u32).filter(|i| self.freq[*i as usize] > 0 && self.names[*i as usize].starts_with(&word.library)).collect()
        } else {
            Vec::new()
        };
        Term { typed: word.typed.clone(), library: word.library.clone(), exact, prefix }
    }

    /// The parts a typed number is, and how.
    fn numbered(&self, catalog: &Catalog, numbers: &[String]) -> HashMap<PartId, (i32, Reason)> {
        let mut out: HashMap<PartId, (i32, Reason)> = HashMap::new();
        let mut offer = |id: PartId, score: i32, reason: Reason| {
            let slot = out.entry(id).or_insert((i32::MIN, Reason::Number));
            if score > slot.0 {
                *slot = (score, reason);
            }
        };
        let map = catalog.bricklink_map();
        for n in numbers {
            if let Some(id) = catalog.find(n)
                && !catalog.entries[id.0 as usize].hidden
            {
                offer(id, w::NUMBER, Reason::Number);
            }
            for (id, _) in map.to_ldraw(catalog, n) {
                if catalog.designation(id) != n.as_str() {
                    offer(id, w::BRICKLINK, Reason::BrickLink(n.clone()));
                }
            }
            if let Some(id) = self.aliases.get(n) {
                offer(*id, w::ALIAS, Reason::Alias(n.clone()));
            }
            if n.len() >= 3 {
                for part in &self.parts {
                    let d = catalog.designation(part.id);
                    if d.len() > n.len() && d.starts_with(n.as_str()) {
                        // The closer to what was typed, the better: 3001 before 3001pr0001.
                        let extra = (d.len() - n.len()).min(40) as i32;
                        offer(part.id, w::NUMBER_START - extra * 5, Reason::NumberStart);
                    }
                }
            }
        }
        out
    }

    /// Run a query. `suggest` adds the ways out of a search that found
    /// nothing or too much, each of which is a search of its own.
    pub(crate) fn find(&self, catalog: &Catalog, request: &Request<'_>, suggest: bool) -> Found {
        let understood = parse::read(self, request.text);
        if request.text.trim().is_empty() {
            let (parts, total) = catalog.search_within("", request.within, request.limit);
            let hits = parts.into_iter().map(|part| Hit { part, score: 0, reasons: Vec::new(), missing: Vec::new() }).collect();
            return Found { hits, total, understood, ..Found::default() };
        }
        let terms: Vec<Term> = understood.words.iter().map(|word| self.term(word)).collect();
        let numbered = self.numbered(catalog, &understood.numbers);
        let nothing_read = understood.is_empty();

        let mut scored: Vec<(Hit, bool, u16)> = Vec::new();
        for part in &self.parts {
            if request.within.is_some_and(|w| !w.admits(catalog, part.id)) {
                continue;
            }
            if nothing_read {
                break;
            }
            let mut score = 0;
            let mut reasons = Vec::new();
            let mut missing = Vec::new();
            let mut whole = true;
            let identity = numbered.get(&part.id);
            if let Some((s, reason)) = identity {
                score += s;
                reasons.push(reason.clone());
            } else if !understood.numbers.is_empty() {
                // A number that is not this part is a word it does not have.
                score += w::MISSING;
                whole = false;
            }

            if let Some(size) = &understood.size {
                match self.size_match(part, size) {
                    Some(true) => {
                        score += w::SIZE;
                        reasons.push(Reason::Size);
                    }
                    Some(false) => {
                        score += w::SIZE_ALMOST;
                        reasons.push(Reason::SizeAlmost);
                    }
                    None => {
                        score += if part.sizes == 0 { w::SIZE_NONE } else { w::SIZE_OTHER };
                        whole = false;
                        missing.push(size_text(size));
                    }
                }
            }

            if let Some(then) = &understood.then_size {
                let have = &part.then[..part.thens as usize];
                if have.len() >= 2 && self.sizes_match(then, have) {
                    score += w::THEN_SIZE;
                } else if !have.is_empty() {
                    score += w::THEN_SIZE_OTHER;
                }
            }

            let mut found = 0;
            let mut matched_words: Vec<u32> = Vec::new();
            let mut category_named = false;
            for term in &terms {
                let mut best = None::<i32>;
                if part.head != NONE && term.matches(part.head) == Some(true) {
                    best = Some(w::HEAD);
                }
                for &word in part.words.iter() {
                    if let Some(exact) = term.matches(word) {
                        let s = if exact { w::WORD } else { w::PREFIX };
                        best = Some(best.map_or(s, |b| b.max(s)));
                        matched_words.push(word);
                    }
                }
                let head = self.category_head.get(part.category.0 as usize).copied().unwrap_or(NONE);
                let names_category = head != NONE && term.matches(head) == Some(true);
                match best {
                    Some(s) => {
                        found += 1;
                        score += s;
                        if (part.head != NONE && term.matches(part.head).is_some()) || part.main.iter().any(|w| term.matches(*w).is_some()) {
                            score += w::MAIN;
                        }
                        reasons.push(Reason::Word(term.library.clone()));
                    }
                    None if part.keywords.iter().any(|k| term.matches(*k).is_some()) => {
                        found += 1;
                        score += w::KEYWORD;
                        reasons.push(Reason::Keyword(term.library.clone()));
                    }
                    None if names_category => found += 1,
                    None => {
                        score += w::MISSING;
                        whole = false;
                        missing.push(term.typed.clone());
                    }
                }
                category_named |= names_category;
            }
            if category_named {
                score += w::CATEGORY;
                reasons.push(Reason::Category(part.category));
            }

            // Something has to be about this part beyond its colour.
            let about = identity.is_some()
                || found > 0
                || (terms.is_empty() && understood.numbers.is_empty() && (understood.size.is_none() || whole));
            if !about {
                continue;
            }

            if part.printed {
                if understood.printed {
                    score += w::PRINTED_ASKED;
                    reasons.push(Reason::Printed);
                } else if identity.is_none() {
                    score += w::PRINTED_UNASKED;
                }
            } else if understood.printed {
                score += w::PLAIN_ASKED;
            }
            if part.obsolete {
                score += w::OBSOLETE;
            }
            if part.unofficial {
                score += w::UNOFFICIAL;
            }
            matched_words.sort_unstable();
            matched_words.dedup();
            let unasked = |list: &[u32]| list.iter().filter(|id| matched_words.binary_search(id).is_err()).count().min(20) as i32;
            score += w::EXTRA_WORD * unasked(&part.main) + w::EXTRA_DETAIL * unasked(&part.detail);
            if let Some(system) = part.other_system
                && !terms.iter().any(|t| t.exact.contains(&system))
            {
                score += w::OTHER_SYSTEM;
            }
            score += (w::COMMON_PER_EIGHT * i32::from(part.variants) / 8).min(w::COMMON_MAX);
            if part.unnumbered {
                score += w::UNNUMBERED;
            }
            if let Some(colour) = understood.colour
                && let Some((colours, _)) = catalog.colors_for(part.id)
            {
                if colours.contains(&colour) {
                    score += w::IN_COLOUR;
                    reasons.push(Reason::InColour);
                } else {
                    score += w::NOT_IN_COLOUR;
                }
            }
            scored.push((Hit { part: part.id, score, reasons, missing }, whole, part.len));
        }

        scored.sort_by(|a, b| {
            b.0.score
                .cmp(&a.0.score)
                .then(a.2.cmp(&b.2))
                .then_with(|| catalog.designation(a.0.part).cmp(catalog.designation(b.0.part)))
        });
        let whole = scored.iter().filter(|(_, whole, _)| *whole).count();
        let closest_only = whole == 0 && !scored.is_empty();
        let total = if closest_only { scored.len() } else { whole };
        if !closest_only {
            scored.retain(|(_, whole, _)| *whole);
        }
        let ambiguous = total >= AMBIGUOUS
            && understood.size.is_none()
            && understood.numbers.is_empty()
            && understood.words.iter().map(|w| w.at).collect::<std::collections::HashSet<_>>().len() <= 1;

        let mut found = Found {
            total,
            closest_only,
            ambiguous,
            suggestions: Vec::new(),
            understood,
            hits: Vec::new(),
        };
        if suggest {
            found.suggestions = self.suggestions(catalog, request, &found, &scored);
        }
        found.hits = scored.into_iter().take(request.limit).map(|(hit, ..)| hit).collect();
        found
    }

    /// Two sizes the same, either way round in the first two.
    fn sizes_match(&self, want: &[f32], have: &[f32]) -> bool {
        let pair = (near(want[0], have[0]) && near(want[1], have[1])) || (near(want[0], have[1]) && near(want[1], have[0]));
        pair && (want.len() < 3 || have.len() < 3 || near(want[2], have[2]))
    }

    /// `Some(true)` for the size typed, `Some(false)` for nearly it, `None`
    /// for another or none.
    fn size_match(&self, part: &Part, want: &[f32]) -> Option<bool> {
        let have = &part.size[..part.sizes as usize];
        let pair = |a: &[f32], b: &[f32]| (near(a[0], b[0]) && near(a[1], b[1])) || (near(a[0], b[1]) && near(a[1], b[0]));
        match (want.len(), have.len()) {
            (_, 0) => {
                // "1 x 3" against "Technic Beam 3": a length alone, when the
                // other side is one.
                let long = want.iter().copied().fold(0.0, f32::max);
                let ones = want.iter().filter(|n| near(**n, 1.0)).count();
                let says = part.words.iter().any(|id| number(&self.names[*id as usize]).is_some_and(|n| near(n, long)));
                (want.len() == 2 && ones >= 1 && says).then_some(false)
            }
            (2, 2) => pair(want, have).then_some(true),
            (2, 3) => pair(want, have).then_some(false),
            (3, 3) => (pair(want, have) && near(want[2], have[2])).then_some(true),
            (3, 2) => (pair(want, have) && near(want[2], 1.0)).then_some(false),
            _ => None,
        }
    }

    fn suggestions(&self, catalog: &Catalog, request: &Request<'_>, found: &Found, scored: &[(Hit, bool, u16)]) -> Vec<Suggestion> {
        let mut out = Vec::new();
        let u = &found.understood;
        let count = |text: &str, within: Option<Within>| {
            let f = self.find(catalog, &Request { text, within, limit: 0 }, false);
            if f.closest_only { 0 } else { f.total }
        };
        if found.total == 0 || found.closest_only {
            // Each word, the size, each unknown word: the search without it.
            let mut takes: Vec<(String, Vec<usize>)> = Vec::new();
            if let Some(size) = &u.size {
                takes.push((size_text(size), u.size_at.clone()));
            }
            for word in &u.words {
                if !takes.iter().any(|(_, at)| at == &vec![word.at]) {
                    takes.push((word.typed.clone(), vec![word.at]));
                }
            }
            for (word, at) in u.unknown.iter().zip(&u.unknown_at) {
                takes.push((word.clone(), vec![*at]));
            }
            if takes.len() > 1 {
                for (word, at) in takes {
                    let query = u.without(&at);
                    let n = count(&query, request.within);
                    if n > 0 {
                        out.push(Suggestion::Without { word, query, count: n });
                    }
                }
                out.sort_by_key(|s| match s {
                    Suggestion::Without { count, .. } => std::cmp::Reverse(*count),
                    _ => std::cmp::Reverse(0),
                });
                out.truncate(3);
            }
            if request.within.is_some() {
                let n = count(request.text, None);
                if n > 0 {
                    out.push(Suggestion::EveryCategory { count: n });
                }
            }
        } else if found.ambiguous {
            // Where in the tree they are: by leaf, a leaf alone in its group
            // offered as the group.
            let node_of = |leaf: Leaf| if leaf.group().leaves().count() == 1 { Node::Group(leaf.group()) } else { Node::Leaf(leaf) };
            let mut places: HashMap<Node, usize> = HashMap::new();
            let mut sizes: HashMap<String, (String, usize)> = HashMap::new();
            for (hit, ..) in scored {
                *places.entry(node_of(catalog.leaf(hit.part))).or_default() += 1;
                let part = &self.parts[self.position(hit.part)];
                if part.sizes >= 2 && !part.printed {
                    let typed = format!("{}x{}", size_text(&part.size[..1]), size_text(&part.size[1..2]));
                    sizes.entry(size_text(&part.size[..2])).or_insert((typed, 0)).1 += 1;
                }
            }
            // Anywhere: the three places most of them are. In a group: its
            // leaves. In a leaf or a category there is nowhere narrower.
            let offer = match request.within {
                None => true,
                Some(Within::Node(Node::Group(_))) => places.len() > 1,
                Some(_) => false,
            };
            if offer {
                let mut places: Vec<(Node, usize)> = places.into_iter().collect();
                places.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| order(a.0).cmp(&order(b.0))));
                out.extend(places.into_iter().take(3).map(|(node, count)| Suggestion::InGroup { node, count }));
            }
            let mut sizes: Vec<(String, (String, usize))> = sizes.into_iter().collect();
            sizes.sort_by(|a, b| b.1.1.cmp(&a.1.1).then(a.0.cmp(&b.0)));
            out.extend(sizes.into_iter().take(3).map(|(size, (typed, count))| Suggestion::WithSize {
                size,
                query: format!("{} {typed}", request.text.trim()),
                count,
            }));
        }
        out
    }

    /// The size a part's name gives — "Brick 2 x 4" is `[2, 4]` — when it
    /// gives one.
    pub(crate) fn named_size(&self, id: PartId) -> Option<&[f32]> {
        let part = self.parts.get(self.parts.binary_search_by_key(&id.0, |p| p.id.0).ok()?)?;
        (part.sizes > 0).then(|| &part.size[..part.sizes as usize])
    }

    fn position(&self, id: PartId) -> usize {
        self.parts.binary_search_by_key(&id.0, |p| p.id.0).unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_printed_number_is_told_from_a_mould_letter() {
        let none: Vec<String> = Vec::new();
        assert!(is_printed("3001p01", &none));
        assert!(is_printed("3626cpr0001", &none));
        assert!(is_printed("15068dy9", &none));
        assert!(is_printed("87079d01", &none));
        assert!(!is_printed("3070b", &none));
        assert!(!is_printed("60470a", &none));
        assert!(!is_printed("30343c01", &none));
        assert!(is_printed("3001", &["brick".into(), "pattern".into()]));
    }

    #[test]
    fn a_printed_number_comes_back_to_its_plain_part() {
        assert_eq!(plain_of("98138d01"), "98138");
        assert_eq!(plain_of("3626cpr0001"), "3626c");
        assert_eq!(plain_of("3070bpb2"), "3070b");
        assert_eq!(plain_of("3001p01"), "3001");
    }

    #[test]
    fn a_name_gives_its_first_size() {
        let size = |s: &str| {
            let (size, n, _) = size_of(&words(s));
            (size, n)
        };
        assert_eq!(size("Brick  2 x  4"), ([2.0, 4.0, 0.0], 2));
        assert_eq!(size("Slope Brick 31  1 x  1 x  0.667"), ([1.0, 1.0, 0.667], 3));
        assert_eq!(size("Technic Beam  3"), ([0.0; 3], 0));
        assert_eq!(size("Plate  3 x  3 with  2 x  2 Corner Round").1, 2);
    }

    #[test]
    fn a_slip_is_within_an_edit_or_two() {
        assert_eq!(distance(b"brick", b"brcik", 2), 1, "a swap is one");
        assert_eq!(distance(b"plate", b"palte", 2), 1);
        assert_eq!(distance(b"hinge", b"hnge", 2), 1);
        assert!(distance(b"brick", b"plate", 2) > 2);
    }
}
