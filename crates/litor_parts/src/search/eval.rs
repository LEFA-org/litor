//! Scoring a finder against the evaluation set (LITOR-09-11).
//!
//! The set is `eval/part_search.tsv`, written against the real library: a
//! query, the parts that answer it, the colour it names. A finder is scored
//! on where the first right part comes — recall at 1, 5 and 10, and the mean
//! reciprocal rank — and on whether it read the colour. Any [`PartFinder`]
//! can be scored, so a finder that ranks another way is measured on the same
//! questions as the local one before anything about it is decided.

use std::time::{Duration, Instant};

use super::{PartFinder, Request};
use crate::Catalog;

/// The set, as shipped.
pub const SET: &str = include_str!("../../eval/part_search.tsv");

/// One line of the set.
#[derive(Debug, Clone, PartialEq)]
pub struct Case {
    /// `en` or `ko`.
    pub lang: String,
    /// What it exercises: size, feature, typo, number, colour.
    pub group: String,
    pub query: String,
    /// Part numbers, a trailing `*` meaning any number starting so.
    pub parts: Vec<String>,
    pub colour: Option<u16>,
}

impl Case {
    /// Whether a part number answers this case.
    pub fn accepts(&self, designation: &str) -> bool {
        self.parts.iter().any(|p| match p.strip_suffix('*') {
            Some(start) => designation.starts_with(start),
            None => p == designation,
        })
    }
}

/// The set's lines; `Err` names a line that is not one.
pub fn cases(text: &str) -> Result<Vec<Case>, String> {
    let mut out = Vec::new();
    for (n, line) in text.lines().enumerate() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let fields: Vec<&str> = line.split('\t').collect();
        let (lang, group, query, parts) = match fields.as_slice() {
            [lang, group, query, parts, ..] => (lang, group, query, parts),
            _ => return Err(format!("line {}: wants kind, group, query and parts: {line:?}", n + 1)),
        };
        let colour = match fields.get(4).map(|c| c.trim()).filter(|c| !c.is_empty()) {
            Some(c) => Some(c.parse().map_err(|_| format!("line {}: colour {c:?} is not a code", n + 1))?),
            None => None,
        };
        out.push(Case {
            lang: lang.trim().to_owned(),
            group: group.trim().to_owned(),
            query: query.trim().to_owned(),
            parts: parts.split_whitespace().map(str::to_owned).collect(),
            colour,
        });
    }
    Ok(out)
}

/// The part numbers of a case that are not in the catalog's list.
pub fn unknown_parts(catalog: &Catalog, case: &Case) -> Vec<String> {
    case.parts
        .iter()
        .filter(|p| match p.strip_suffix('*') {
            Some(start) => !catalog.browse().any(|(_, d, _)| d.starts_with(start)),
            None => catalog.find(p).is_none_or(|id| !catalog.browse().any(|(other, ..)| other == id)),
        })
        .cloned()
        .collect()
}

/// How one case went.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub case: Case,
    /// 1-based, within the first [`DEPTH`]; `None` past it.
    pub rank: Option<usize>,
    /// The colour read, when the case names one.
    pub colour_right: Option<bool>,
    pub top: Vec<String>,
    pub took: Duration,
}

/// How far down a result list is looked.
pub const DEPTH: usize = 10;

/// Recall and reciprocal rank over some outcomes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Score {
    pub cases: usize,
    pub at1: f64,
    pub at5: f64,
    pub at10: f64,
    pub mrr: f64,
    /// Of the cases naming a colour, the share read right.
    pub colour: Option<f64>,
}

impl Score {
    pub fn of<'a>(outcomes: impl IntoIterator<Item = &'a Outcome>) -> Self {
        let outcomes: Vec<&Outcome> = outcomes.into_iter().collect();
        let n = outcomes.len();
        if n == 0 {
            return Self::default();
        }
        let within = |k: usize| outcomes.iter().filter(|o| o.rank.is_some_and(|r| r <= k)).count() as f64 / n as f64;
        let mrr = outcomes.iter().map(|o| o.rank.map_or(0.0, |r| 1.0 / r as f64)).sum::<f64>() / n as f64;
        let coloured: Vec<bool> = outcomes.iter().filter_map(|o| o.colour_right).collect();
        let colour = (!coloured.is_empty()).then(|| coloured.iter().filter(|c| **c).count() as f64 / coloured.len() as f64);
        Self { cases: n, at1: within(1), at5: within(5), at10: within(10), mrr, colour }
    }
}

impl std::fmt::Display for Score {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "{:>3} queries  R@1 {:.3}  R@5 {:.3}  R@10 {:.3}  MRR {:.3}",
            self.cases, self.at1, self.at5, self.at10, self.mrr
        )?;
        if let Some(c) = self.colour {
            write!(f, "  colour {c:.3}")?;
        }
        Ok(())
    }
}

/// Run every case through a finder.
pub fn run(finder: &dyn PartFinder, catalog: &Catalog, cases: &[Case]) -> Vec<Outcome> {
    cases
        .iter()
        .map(|case| {
            let started = Instant::now();
            let found = finder.find(catalog, &Request { text: &case.query, category: None, limit: DEPTH });
            let took = started.elapsed();
            let top: Vec<String> = found.hits.iter().map(|h| catalog.designation(h.part).to_owned()).collect();
            let rank = top.iter().position(|d| case.accepts(d)).map(|i| i + 1);
            let colour_right = case.colour.map(|c| found.understood.colour == Some(c));
            Outcome { case: case.clone(), rank, colour_right, top, took }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_set_reads_and_is_big_enough() {
        let cases = cases(SET).expect("the set reads");
        assert!(cases.len() >= 100, "{} cases", cases.len());
        assert!(cases.iter().filter(|c| c.lang == "ko").count() >= 40);
        assert!(cases.iter().all(|c| matches!(c.lang.as_str(), "en" | "ko") && !c.parts.is_empty()));
    }

    #[test]
    fn a_case_accepts_its_parts_and_prefixes() {
        let case = Case { lang: "en".into(), group: "x".into(), query: "q".into(), parts: vec!["3001".into(), "3626c*".into()], colour: None };
        assert!(case.accepts("3001") && case.accepts("3626cpr0001"));
        assert!(!case.accepts("3001b") && !case.accepts("3626b"));
        assert!(cases("en\tsize\tq").is_err());
    }
}
