//! Reading a query: its size, its colour, its words in the library's
//! terms, and what could not be read at all.

use super::index::Index;
use super::{is_hangul, lexicon, number, stem, words};

/// How a query was read. Everything a result is matched on is here, so the
/// browser can show it back.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Understood {
    /// "2 x 4", in the order typed.
    pub size: Option<Vec<f32>>,
    /// A second size, for a part named with two: "Bracket 1 x 2 - 2 x 2".
    pub then_size: Option<Vec<f32>>,
    /// An LDraw colour code.
    pub colour: Option<u16>,
    /// The words, each as the library spells it.
    pub words: Vec<Word>,
    /// Part numbers typed: LDraw's, BrickLink's, an alias.
    pub numbers: Vec<String>,
    /// A printed or decorated part was asked for.
    pub printed: bool,
    /// Words no part's name, keyword or category uses, nor any word table.
    pub unknown: Vec<String>,
    /// The query's words, for taking one out again (see
    /// [`Understood::without`]).
    pub(crate) tokens: Vec<String>,
    /// Which tokens the size was read from.
    pub(crate) size_at: Vec<usize>,
    pub(crate) unknown_at: Vec<usize>,
}

/// One word of a query, and the library's word it was read as.
#[derive(Debug, Clone, PartialEq)]
pub struct Word {
    /// As typed: "블록", "brcik", "tire".
    pub typed: String,
    /// As the library has it: "brick", "brick", "tyre".
    pub library: String,
    /// Read as a typing slip for `library`.
    pub corrected: bool,
    /// Only the start of a library word: "curv" for "curved".
    pub partial: bool,
    pub(crate) at: usize,
}

impl Understood {
    /// Whether anything was read at all.
    pub fn is_empty(&self) -> bool {
        self.size.is_none() && self.colour.is_none() && self.words.is_empty() && self.numbers.is_empty() && !self.printed
    }

    /// The query with the tokens at `at` taken out.
    pub(crate) fn without(&self, at: &[usize]) -> String {
        self.tokens
            .iter()
            .enumerate()
            .filter(|(i, _)| !at.contains(i))
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>()
            .join(" ")
    }
}

/// A Korean colour shade word: "밝은 회색" is light grey.
const KOREAN_SHADES: &[(&str, &str)] =
    &[("밝은", "light"), ("연한", "light"), ("어두운", "dark"), ("짙은", "dark"), ("진한", "dark"), ("진", "dark")];

/// What one piece of a Korean word is.
enum Piece {
    Words(&'static [&'static str]),
    Colour(&'static str),
    Shade(&'static str),
    Trans,
    Printed,
    Particle,
}

/// The longest piece `text` starts with, and its length in bytes.
fn korean_piece(text: &str) -> Option<(Piece, usize)> {
    let mut best: Option<(Piece, usize)> = None;
    let mut consider = |key: &str, piece: Piece| {
        if text.starts_with(key) && best.as_ref().is_none_or(|(_, n)| key.len() > *n) {
            best = Some((piece, key.len()));
        }
    };
    for (key, library) in lexicon::KOREAN {
        let piece = if lexicon::KOREAN_PRINTED.contains(key) && library.is_empty() { Piece::Printed } else { Piece::Words(library) };
        consider(key, piece);
    }
    for (key, english) in lexicon::KOREAN_COLOURS {
        consider(key, Piece::Colour(english));
    }
    for (key, shade) in KOREAN_SHADES {
        consider(key, Piece::Shade(shade));
    }
    for key in lexicon::TRANS.iter().filter(|k| k.chars().any(is_hangul)) {
        consider(key, Piece::Trans);
    }
    for key in lexicon::KOREAN_PARTICLES {
        consider(key, Piece::Particle);
    }
    best
}

/// A Korean token as pieces, or `None` when any of it is not understood —
/// a half-read word is more likely wrong than right.
fn korean(token: &str) -> Option<Vec<Piece>> {
    let mut out = Vec::new();
    let mut at = 0;
    while at < token.len() {
        let (piece, len) = korean_piece(&token[at..])?;
        out.push(piece);
        at += len;
    }
    Some(out)
}

/// A colour code for a colour named in English, by the table's own names
/// first and the builders' names after.
fn colour_named(index: &Index, phrase: &str) -> Option<u16> {
    let phrase = phrase.replace("gray", "grey");
    if let Some(code) = index.colour(&phrase) {
        return Some(code);
    }
    let alias = lexicon::ENGLISH_COLOURS.iter().find(|(k, _)| *k == phrase).map(|(_, v)| *v)?;
    index.colour(alias)
}

/// The transparent colour for a colour phrase: "trans dark blue" when the
/// table has it, the usual transparent of that colour when not.
fn trans_of(index: &Index, base: Option<&str>) -> Option<u16> {
    let Some(base) = base else { return index.colour("trans clear") };
    let base = base.replace("gray", "grey");
    let resolved = lexicon::ENGLISH_COLOURS.iter().find(|(k, _)| *k == base).map_or(base.as_str(), |(_, v)| *v);
    if resolved.starts_with("trans ") {
        return index.colour(resolved);
    }
    index
        .colour(&format!("trans {resolved}"))
        .or_else(|| index.colour(&format!("trans {base}")))
        .or_else(|| lexicon::TRANS_OF.iter().find(|(k, _)| *k == resolved || *k == base).and_then(|(_, v)| index.colour(v)))
}

/// Read a query against the index's words and colours.
pub(super) fn read(index: &Index, text: &str) -> Understood {
    let mut tokens = words(text);
    let mut out = Understood::default();

    // Number words beside a size mark are sizes: "two by four".
    let is_mark = |t: &str| t == "x" || t == "by";
    for i in 0..tokens.len() {
        let beside = (i > 0 && is_mark(&tokens[i - 1])) || tokens.get(i + 1).is_some_and(|t| is_mark(t));
        if beside && let Some((_, digit)) = lexicon::NUMBERS.iter().find(|(w, _)| *w == tokens[i]) {
            tokens[i] = (*digit).to_owned();
        }
    }
    for i in 1..tokens.len().saturating_sub(1) {
        if tokens[i] == "by" && number(&tokens[i - 1]).is_some() && number(&tokens[i + 1]).is_some() {
            tokens[i] = "x".to_owned();
        }
    }
    out.tokens = tokens.clone();
    let mut used = vec![false; tokens.len()];

    // The size: the first run of numbers joined by "x", and a second for
    // a part that has two ("Bracket 1 x 2 - 2 x 2").
    let mut i = 0;
    while i < tokens.len() && out.then_size.is_none() {
        if number(&tokens[i]).is_none() || tokens.get(i + 1).map(String::as_str) != Some("x") {
            i += 1;
            continue;
        }
        let mut size = vec![number(&tokens[i]).unwrap_or_default()];
        let mut at = vec![i];
        let mut j = i + 1;
        while tokens.get(j).map(String::as_str) == Some("x") {
            at.push(j);
            match tokens.get(j + 1).and_then(|t| number(t)) {
                Some(n) if size.len() < 3 => {
                    size.push(n);
                    at.push(j + 1);
                    j += 2;
                }
                _ => {
                    j += 1;
                    break;
                }
            }
        }
        for &k in &at {
            used[k] = true;
        }
        if size.len() >= 2 {
            if out.size.is_none() {
                out.size = Some(size);
                out.size_at = at;
            } else {
                out.then_size = Some(size);
                out.size_at.extend(at);
            }
        }
        i = j;
    }

    let mut trans = false;
    let mut colour: Option<String> = None;
    let mut shade: Option<&str> = None;
    let mut i = 0;
    while i < tokens.len() {
        if used[i] {
            i += 1;
            continue;
        }
        let token = tokens[i].clone();
        if token.chars().any(is_hangul) {
            match korean(&token) {
                Some(pieces) => {
                    for piece in pieces {
                        match piece {
                            Piece::Words(library) => {
                                for word in library.iter() {
                                    out.words.push(Word { typed: token.clone(), library: stem(word), corrected: false, partial: false, at: i });
                                }
                            }
                            Piece::Colour(english) => {
                                // Today's greys are the bluish ones: "밝은 회색" is
                                // Light Bluish Grey, not the Light Grey of 1990.
                                let shaded = shade.take().map(|s| match english {
                                    "grey" => format!("{s} bluish grey"),
                                    _ => format!("{s} {english}"),
                                });
                                colour = Some(match shaded {
                                    Some(s) if colour_named(index, &s).is_some() => s,
                                    _ => english.to_owned(),
                                });
                            }
                            Piece::Shade(s) => shade = Some(s),
                            Piece::Trans => trans = true,
                            Piece::Printed => out.printed = true,
                            Piece::Particle => {}
                        }
                    }
                }
                None => {
                    out.unknown.push(token);
                    out.unknown_at.push(i);
                }
            }
            i += 1;
            continue;
        }

        if lexicon::TRANS.contains(&token.as_str()) {
            trans = true;
            i += 1;
            continue;
        }
        // The longest colour name starting here, up to four words.
        let mut matched = 0;
        for len in (1..=4).rev() {
            if i + len > tokens.len() || (i..i + len).any(|k| used[k] || tokens[k].chars().any(is_hangul)) {
                continue;
            }
            let phrase = tokens[i..i + len].join(" ");
            if colour_named(index, &phrase).is_some() && index.may_be_colour(&phrase) {
                colour = Some(phrase);
                matched = len;
                break;
            }
        }
        if matched > 0 {
            i += matched;
            continue;
        }
        if lexicon::PRINTED.contains(&token.as_str()) {
            out.printed = true;
            i += 1;
            continue;
        }
        if lexicon::STOPWORDS.contains(&token.as_str()) {
            i += 1;
            continue;
        }
        if token.chars().any(|c| c.is_ascii_digit()) {
            // A short number is a word of a name — "Slope 45", "Beam 3";
            // a longer one, or one with letters, is a part number.
            if (number(&token).is_some() && token.len() <= 2) || token.contains('.') || token.contains('/') {
                out.words.push(Word { typed: token.clone(), library: token.clone(), corrected: false, partial: false, at: i });
            } else {
                out.numbers.push(token.clone());
            }
            i += 1;
            continue;
        }
        if let Some((_, library)) = lexicon::ENGLISH.iter().find(|(k, _)| *k == token || stem(k) == stem(&token)) {
            for word in library.iter() {
                out.words.push(Word { typed: token.clone(), library: stem(word), corrected: false, partial: false, at: i });
            }
            i += 1;
            continue;
        }
        let stemmed = stem(&token);
        // A word only some keywords have ("axel", on one part) is more
        // likely a slip for a word in a thousand names.
        let known = index.knows(&stemmed);
        let fixed = (known != Some(true)).then(|| index.correct(&stemmed)).flatten();
        if known == Some(true) || (known.is_some() && fixed.is_none()) {
            out.words.push(Word { typed: token.clone(), library: stemmed, corrected: false, partial: false, at: i });
        } else if let Some(fixed) = fixed {
            out.words.push(Word { typed: token.clone(), library: fixed, corrected: true, partial: false, at: i });
        } else if stemmed.len() >= 3 && index.starts_a_word(&stemmed) {
            out.words.push(Word { typed: token.clone(), library: stemmed, corrected: false, partial: true, at: i });
        } else {
            out.unknown.push(token.clone());
            out.unknown_at.push(i);
        }
        i += 1;
    }

    // "cheese slope" is one slope, not two.
    let mut seen = std::collections::HashSet::new();
    out.words.retain(|w| seen.insert(w.library.clone()));
    out.colour = if trans { trans_of(index, colour.as_deref()) } else { colour.and_then(|c| colour_named(index, &c)) };
    out
}
