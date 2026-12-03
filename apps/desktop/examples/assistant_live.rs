//! A hand-run check of the Assistant against the real Gemini. **Not part of
//! any test run.**
//!
//! ```sh
//! LITOR_ENV_FILE=/path/to/.env LITOR_LDRAW_PATH=~/ldraw \
//!   cargo run --release -p litor-desktop --example assistant_live
//! ```
//!
//! Sends synthetic things only: sentences written for this check, and the
//! summary and proposals of the **shipped sample model** (never a user's
//! file, photo or screenshot). Each sentence is read by [`GeminiIntents`],
//! the Assistant's own `IntentSource`, through the same gate as the app's
//! (a daily cap of 30 kept in a folder of its own), and compared with what
//! the local rules make of it. Then the proposals the local engine finds in
//! the sample are explained, in English and in Korean.
//!
//! The key is found the way the app finds it and is never printed.

use std::time::Instant;

use litor_ai::{AiGate, Feature, KeyProvider, KeyStatus, Settings};
use litor_build::Workspace;
use litor_build::assistant::{self, Brief, Context, Intent, IntentSource, RuleIntents, Scope, Summary};
use litor_desktop::app::assistant_ai::{self, AiRead, Approved, GeminiIntents};
use litor_lefa::TokenStore;
use litor_parts::Catalog;

/// Sentence, what it should be read as (a word of the closed list).
const SENTENCES: [(&str, &str); 8] = [
    ("make the arm hold more weight", "sturdier"),
    ("use fewer kinds of parts", "fewer_part_types"),
    ("can you swap in parts that are cheaper and easier to buy", "use_common_parts"),
    ("something overlaps and a colour looks wrong, clean it up", "fix_problems"),
    ("why does this part wobble?", "explain"),
    ("이 팔이 더 많은 무게를 버티게 해줘", "sturdier"),
    ("stop it from falling apart when I lift it", "sturdier"),
    ("paint the whole thing purple and add a roof", "unknown"),
];

fn key_of(intent: Intent) -> &'static str {
    match intent {
        Intent::Sturdier(_) => "sturdier",
        Intent::FewerPartTypes => "fewer_part_types",
        Intent::UseCommonParts => "use_common_parts",
        Intent::FixProblems => "fix_problems",
        Intent::Explain(_) => "explain",
        Intent::Unknown => "unknown",
    }
}

fn main() {
    let keys = KeyProvider::new(TokenStore::memory(), None);
    match keys.status() {
        KeyStatus::Found(source) => println!("key: found ({source:?})"),
        _ => {
            println!("key: not found (LITOR_ENV_FILE, a .env above here, or GEMINI_API_KEY)");
            return;
        }
    }
    let gate = AiGate::new(Some(std::env::temp_dir().join("litor-ai-live-assistant")), keys);
    let mut policy = Settings { online: true, daily_cap: 30, ..Settings::default() };
    policy.consent(Feature::Assistant, true);
    gate.set_policy(&policy);
    println!("model: {}; calls so far today: {} of {}", policy.model_id(), gate.usage().count, gate.usage().cap);

    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        println!("no LDraw library: set LITOR_LDRAW_PATH");
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    let (workspace, catalog) = (sample.workspace, sample.catalog.as_ref().unwrap_or(catalog));
    println!("sample model: {} parts", workspace.model().len());

    // The region the sentences are about: the first part and what it is joined to.
    let first = workspace.model().iter().next().map(|p| p.id).expect("a part");
    let scope = Scope::Selection(vec![first]);
    let summary = Summary::of(&workspace, catalog, &scope);
    println!("summary: {} parts, {} links, {} bytes of JSON", summary.parts.len(), summary.links.len(), summary.to_json().len());

    let (mut right, mut asked, mut slowest) = (0, 0, 0u128);
    // `again` asks only the sentence that timed out in the first run, and the English explanation.
    let again = std::env::args().nth(1).as_deref() == Some("again");
    for (i, (sentence, expected)) in SENTENCES.into_iter().enumerate() {
        if again && i != 3 {
            continue;
        }
        let text = Approved::intent_text(sentence, &summary);
        let source = GeminiIntents::new(gate.clone(), Approved::for_intent(sentence, text));
        let started = Instant::now();
        let intent = source.read(sentence, &summary);
        let ms = started.elapsed().as_millis();
        let local = RuleIntents.read(sentence, &summary);
        let outcome = source.outcome();
        asked += 1;
        slowest = slowest.max(ms);
        let used = outcome == AiRead::Used;
        // `unknown` from the model falls back to the rules, so a sentence
        // that is none of the five is "right" when the model said so
        // (NotUsable) and the rules found nothing either.
        let good = if expected == "unknown" { outcome == AiRead::NotUsable } else { used && key_of(intent) == expected };
        right += usize::from(good);
        println!(
            "{} {:>5} ms · {:<58} -> {:<22} (expected {expected}; local rules: {}; {:?})",
            if good { "ok   " } else { "WRONG" },
            ms,
            format!("{sentence:?}"),
            key_of(intent),
            key_of(local),
            match outcome {
                AiRead::Failed { ref error, .. } => error.kind().to_owned(),
                ref other => format!("{other:?}"),
            }
        );
    }
    println!("intents: {right} of {asked} as expected; slowest {slowest} ms");

    // Explanations of what the local engine really proposes for the sample.
    let mut ws = Workspace::new();
    ws.load_model(catalog, workspace.model().clone());
    let rig = ws.rig(catalog);
    let ctx = Context { rig: Some(&rig), max_proposals: 3, ..Default::default() };
    let mut explained = 0;
    for intent in [Intent::FewerPartTypes, Intent::UseCommonParts] {
        let report = assistant::assist(&ws, catalog, intent, &Scope::Whole, &ctx);
        let Some(proposal) = report.proposals.first() else {
            println!("{}: the local engine found no proposal in the sample", key_of(intent));
            continue;
        };
        for language in if again { vec!["English"] } else { vec!["English", "Korean"] } {
            if explained >= 3 {
                break;
            }
            let brief = Brief::of(proposal, &ws, catalog, language).to_json();
            let started = Instant::now();
            let result = assistant_ai::explain(&gate, &Approved::for_explanation(brief.clone()));
            explained += 1;
            match result {
                Ok(text) => println!("explain {} ({language}, {} B sent, {} ms): {text}", key_of(intent), brief.len(), started.elapsed().as_millis()),
                Err(e) => println!("explain {} ({language}): {} ({})", key_of(intent), e.kind(), e.message()),
            }
        }
    }
    println!("calls today: {} of {}", gate.usage().count, gate.usage().cap);
}
