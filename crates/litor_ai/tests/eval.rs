//! "Ask the AI to rephrase" against the 189-query evaluation set, through the
//! whole path — gate, request, reply, parse, local search — with a stand-in
//! for Google that answers like an *oracle*: it reads which part the query is
//! the evaluation set's question for and answers with that part's own name.
//!
//! **What this measures is the pipeline, not Gemini.** It is an upper bound:
//! it proves the query is sent alone, the reply is read, and the rewritten
//! query is what the local search runs and ranks. How well the real model
//! rephrases is `examples/live.rs`'s question (a few dozen real calls, run by
//! hand). The set is the local search's own, written while that search was
//! tuned, and every query in it is one the local search already answers: it
//! is optimistic about the local finder too (see `docs/ai-part-search.md`).
//!
//! Skips itself without an LDraw library.

use std::collections::HashMap;
use std::time::Duration;

use litor_ai::mock::{Mock, Reply};
use litor_ai::parts::{self, RephrasingFinder};
use litor_ai::{AiGate, Feature, KeyProvider, Payload, Settings};
use litor_lefa::TokenStore;
use litor_parts::Catalog;
use litor_parts::search::eval::{self, Score};
use litor_parts::search::LocalFinder;
use serde_json::json;

#[test]
fn rephrasing_through_the_whole_path_keeps_the_eval_set_answered() {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let cases = eval::cases(eval::SET).expect("the set reads");
    // The oracle: query -> the description of the first part that answers it.
    let answers: HashMap<String, String> = cases
        .iter()
        .filter_map(|c| {
            let part = c.parts.iter().find_map(|p| catalog.find(p.trim_end_matches('*')))?;
            Some((c.query.clone(), catalog.description(part).to_owned()))
        })
        .collect();
    let mock = Mock::start_with(move |seen| {
        let body = seen.json();
        let text = body["contents"][0]["parts"][0]["text"].as_str().unwrap_or("");
        let query = text.strip_prefix("Search: ").unwrap_or(text);
        let description = answers.get(query).cloned().unwrap_or_default();
        let words: Vec<&str> = description.split_whitespace().collect();
        let keywords: Vec<String> = words.chunks(3).take(6).map(|c| c.join(" ")).collect();
        Reply::answer(&json!({ "keywords": keywords, "printed": false }))
    });

    let keys = KeyProvider::new(TokenStore::memory(), None).with_surroundings(vec![("GEMINI_API_KEY".into(), "AIzaSyCANARY-eval".into())], None);
    let gate = AiGate::new(None, keys).with_endpoint(&mock.url(), Duration::from_secs(5), vec![]);
    gate.set_policy(&Settings { online: true, daily_cap: 10_000, ..Settings::default() }.tap(|s| s.consent(Feature::PartSentence, true)));

    let rewrite = |query: &str| {
        gate.run(Feature::PartSentence, &Payload::new(query, query.len()), |g| parts::rephrase(g, query)).ok()
    };
    let rephrasing = RephrasingFinder { rewrite: &rewrite };

    let direct = Score::of(&eval::run(&LocalFinder, catalog, &cases));
    let outcomes = eval::run(&rephrasing, catalog, &cases);
    let rephrased = Score::of(&outcomes);
    eprintln!("189-query set through the stand-in (an oracle, not Gemini):");
    eprintln!("  local words only   {direct}");
    eprintln!("  rephrased + local  {rephrased}");

    assert_eq!(mock.count(), cases.len(), "one request a query, and no retries");
    assert!(
        mock.requests().iter().all(|r| {
            let parts = r.json()["contents"][0]["parts"].as_array().map_or(0, Vec::len);
            parts == 1 && r.body.contains("Search: ")
        }),
        "every request carried the query alone"
    );
    assert_eq!(gate.usage().count as usize, cases.len());
    assert!(rephrased.at5 >= 0.95, "{rephrased}");
    assert!(rephrased.at10 >= 0.95, "{rephrased}");
}

trait Tap: Sized {
    fn tap(mut self, f: impl FnOnce(&mut Self)) -> Self {
        f(&mut self);
        self
    }
}

impl Tap for Settings {}
