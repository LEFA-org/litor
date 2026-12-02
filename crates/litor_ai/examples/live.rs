//! A hand-run check against the real Gemini. **Not part of any test run.**
//!
//! ```sh
//! LITOR_ENV_FILE=/path/to/.env LITOR_LDRAW_PATH=~/ldraw \
//!   cargo run --release -p litor_ai --example live -- check
//! ... -- photo DIR      # each DIR/<part>.png is a picture of that part (see
//!                       # `cargo run -p litor_render --example partshot`)
//! ... -- rephrase 25    # at most 25 queries of the evaluation set
//! ```
//!
//! The key is found the way the app finds it (environment, `.env` in this
//! folder or above, `LITOR_ENV_FILE`) and is never printed: only where it
//! was found. Every call goes through the same gate as the app's, with a
//! daily cap of 40 kept in a folder of its own, so this cannot spend more
//! than that in a day however often it is run. Only synthetic inputs are
//! sent: pictures of library parts, and queries of the evaluation set.

use std::sync::Mutex;

use litor_ai::parts::{self, RephrasingFinder};
use litor_ai::{AiGate, Feature, KeyProvider, KeyStatus, Payload, Settings};
use litor_lefa::TokenStore;
use litor_parts::Catalog;
use litor_parts::search::eval::{self, Score};
use litor_parts::search::LocalFinder;

fn main() {
    let mut args = std::env::args().skip(1);
    let mode = args.next().unwrap_or_default();
    let arg = args.next();

    let dir = std::env::temp_dir().join("litor-ai-live");
    let keys = KeyProvider::new(TokenStore::memory(), None);
    match keys.status() {
        KeyStatus::Found(source) => println!("key: found ({source:?})"),
        _ => {
            println!("key: not found (looked for {}, in the environment, .env files, and the file LITOR_ENV_FILE names)", litor_ai::keys::NAMES.join(", "));
            return;
        }
    }
    let gate = AiGate::new(Some(dir), keys);
    let mut policy = Settings { online: true, daily_cap: 40, ..Settings::default() };
    for f in Feature::CONSENTED {
        policy.consent(f, true);
    }
    gate.set_policy(&policy);
    println!("model: {}; calls so far today: {} of {}", policy.model_id(), gate.usage().count, gate.usage().cap);

    match mode.as_str() {
        "check" => check(&gate),
        "photo" => photo(&gate, arg.as_deref().expect("a folder of pictures")),
        "rephrase" => rephrase(&gate, arg.and_then(|n| n.parse().ok()).unwrap_or(25).min(25)),
        other => println!("unknown mode {other:?}: check | photo DIR | rephrase N"),
    }
    println!("calls today: {} of {}", gate.usage().count, gate.usage().cap);
}

fn check(gate: &AiGate) {
    let started = std::time::Instant::now();
    let result = gate.run(Feature::Check, &Payload::new("ping", 4), |g| parts::check(g));
    match result {
        Ok(()) => println!("check: connected in {} ms", started.elapsed().as_millis()),
        Err(e) => println!("check: {} ({})", e.kind(), e.message()),
    }
}

fn photo(gate: &AiGate, dir: &str) {
    let catalog = Catalog::shared();
    let mut files: Vec<_> = std::fs::read_dir(dir).expect("the folder").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "png")).collect();
    files.sort();
    let (mut asked, mut top1, mut top5, mut any_possible) = (0, 0, 0, 0);
    for path in files {
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        // Only pictures of library parts, named by their number: anything
        // else in the folder is not ours to send.
        if catalog.find(&stem).is_none() {
            println!("{stem}: skipped (not named after a library part)");
            continue;
        }
        let prepared = litor_ai::image::prepare(&std::fs::read(&path).expect("a picture")).expect("a picture Litor can read");
        let payload = Payload::new("a picture of a part", prepared.jpeg.len()).confirmed();
        let started = std::time::Instant::now();
        let result = gate.run(Feature::PartPhoto, &payload, |g| parts::identify(g, &prepared.jpeg));
        asked += 1;
        match result {
            Err(e) => println!("{stem}: {} ({} ms)", e.kind(), started.elapsed().as_millis()),
            Ok(found) => {
                let possible = parts::map_candidates(catalog, &found);
                let designations: Vec<&str> = possible.iter().map(|p| catalog.designation(p.part)).collect();
                let rank = designations.iter().position(|d| *d == stem).map(|i| i + 1);
                top1 += usize::from(rank == Some(1));
                top5 += usize::from(rank.is_some_and(|r| r <= 5));
                any_possible += usize::from(!possible.is_empty());
                let best = found.candidates.first().map_or("none".to_owned(), |c| format!("{} {:.0}%", c.describe(), c.confidence * 100.0));
                println!(
                    "{stem}: {} ms · {} descriptions · best: {best} · doubtful: {} · {} library parts · expected at {}",
                    started.elapsed().as_millis(),
                    found.candidates.len(),
                    parts::doubtful(&found),
                    possible.len(),
                    rank.map_or("-".to_owned(), |r| r.to_string()),
                );
            }
        }
    }
    println!("photos: {asked} asked · the part at 1: {top1} · within 5: {top5} · some library part offered: {any_possible}");
}

fn rephrase(gate: &AiGate, n: usize) {
    let catalog = Catalog::shared();
    let all = eval::cases(eval::SET).expect("the set reads");
    // Where the local words did not already put the answer first, then the
    // rest spread across the set.
    let direct = eval::run(&LocalFinder, catalog, &all);
    let mut chosen: Vec<usize> = (0..all.len()).filter(|i| direct[*i].rank != Some(1)).collect();
    let mut spread = 0;
    while chosen.len() < n && spread < all.len() {
        let i = spread * 7 % all.len();
        if !chosen.contains(&i) {
            chosen.push(i);
        }
        spread += 1;
    }
    chosen.truncate(n);
    let cases: Vec<eval::Case> = chosen.iter().map(|i| all[*i].clone()).collect();

    let seen = Mutex::new(Vec::<(String, String)>::new());
    let rewrite = |query: &str| {
        let result = gate.run(Feature::PartSentence, &Payload::new(query, query.len()), |g| parts::rephrase(g, query));
        match result {
            Ok(r) => {
                seen.lock().unwrap().push((query.to_owned(), r.to_query()));
                Some(r)
            }
            Err(e) => {
                println!("  {query:?}: {}", e.kind());
                None
            }
        }
    };
    let finder = RephrasingFinder { rewrite: &rewrite };
    let local = eval::run(&LocalFinder, catalog, &cases);
    let rephrased = eval::run(&finder, catalog, &cases);
    for (a, b) in local.iter().zip(&rephrased) {
        let query = &a.case.query;
        let rewritten = seen.lock().unwrap().iter().find(|(q, _)| q == query).map(|(_, r)| r.clone());
        let show = |r: Option<usize>| r.map_or("-".to_owned(), |r| r.to_string());
        println!("  [{}] {query:?} -> {rewritten:?}   rank {} -> {}", a.case.lang, show(a.rank), show(b.rank));
    }
    println!("local words only   {}", Score::of(&local));
    println!("rephrased + local  {}", Score::of(&rephrased));
}
