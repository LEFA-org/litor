//! What the Assistant finds in a model, with the time it took.
//!
//!   cargo probe assistant_audit --release -- sample
//!   cargo probe assistant_audit --release -- file F.litor [intent]
//!
//! `intent` is one of `sturdier` (the default), `fewer`, `common`, `fix`.
//! Prints no path and no file name: a model is "model" and its part count.

use std::time::Instant;

use litor_build::Workspace;
use litor_build::assistant::{self, Context, Intent, Scope, Target};
use litor_parts::Catalog;

fn main() {
    let mut args = std::env::args().skip(1);
    let source = args.next().unwrap_or_else(|| "sample".into());
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        eprintln!("no LDraw library");
        return;
    }
    let (ws, larger): (Workspace, Option<Catalog>) = if source == "sample" {
        let s = litor_build::demo::sample(catalog);
        (s.workspace, s.catalog)
    } else {
        let path = args.next().expect("a file");
        let text = std::fs::read_to_string(path).expect("the file reads");
        let (loaded, larger) = litor_build::project::from_json_in(&text, catalog).expect("opens");
        let mut w = Workspace::new();
        w.load_model(larger.as_ref().unwrap_or(catalog), loaded.model);
        (w, larger)
    };
    let catalog = larger.as_ref().unwrap_or(catalog);
    let which = args.next().unwrap_or_else(|| "sturdier".into());
    let intent = match which.as_str() {
        "fewer" => Intent::FewerPartTypes,
        "common" => Intent::UseCommonParts,
        "fix" => Intent::FixProblems,
        _ => Intent::Sturdier(Target::WholeModel),
    };
    println!("model: {} parts", ws.model().len());
    let started = Instant::now();
    let mut copy = Workspace::new();
    copy.load_model(catalog, ws.model().clone());
    println!("a worker indexes a copy in {:?}", started.elapsed());
    let started = Instant::now();
    let rig = ws.rig(catalog);
    println!("rig built in {:?} ({} joints)", started.elapsed(), rig.joints.len());
    let ctx = Context { rig: Some(&rig), max_proposals: 8, ..Default::default() };
    let started = Instant::now();
    let report = assistant::assist(&ws, catalog, intent, &Scope::Whole, &ctx);
    println!("{which}: {} spots, {} proposals in {:?}", report.spots_total, report.proposals.len(), started.elapsed());
    for (what, took) in &report.stages {
        println!("  stage {what}: {took:?}");
    }
    let mut kinds: std::collections::BTreeMap<String, usize> = Default::default();
    // The top 20 are kept; the counts come from a second pass.
    for s in &report.spots {
        *kinds.entry(format!("{:?}", s.kind)).or_default() += 1;
    }
    println!("top spots by kind: {kinds:?}");
    let name = |id| ws.model().get(id).map_or("?".to_owned(), |i| format!("{} {}", catalog.designation(i.part), catalog.description(i.part)));
    for s in report.spots.iter().take(10) {
        let (a, b) = s.join.map_or(("-".to_owned(), "-".to_owned()), |(a, b)| (name(a), name(b)));
        println!(
            "  {:?} score {:.0}: {a} | {b}; hangs {} parts {:.1} g at {:.0} mm = {:.2} N·mm vs {:.0} held by {} connectors{}",
            s.kind,
            s.score,
            s.hanging_parts,
            s.hanging_g,
            s.lever_mm,
            s.moment_nmm,
            s.holds_nmm,
            s.connectors,
            if s.designed_joint { " (a joint the rig reads)" } else { "" }
        );
    }
    let verified = report.proposals.iter().filter(|p| p.validate(&ws, catalog).applicable() == p.changes.len()).count();
    println!("proposals fully verified: {verified} of {}", report.proposals.len());
    for p in report.proposals.iter().take(8) {
        println!("  {} — {} change(s)", p.title, p.changes.len());
        let v = p.validate(&ws, catalog);
        for (c, item) in p.changes.iter().zip(&v.items).filter(|(_, i)| !i.applicable()) {
            let why: Vec<String> = item.checks.iter().filter(|k| k.status == assistant::Status::Fail).map(|k| k.note.to_string()).collect();
            println!("      not applicable: {:?} — {}", std::mem::discriminant(c), why.join("; "));
        }
    }
    println!("remarks: {:?}", report.remarks);
    // What a language model would be shown, if the person pressed Send: the
    // size only (it is part numbers, colour codes and connection kinds).
    let started = Instant::now();
    let summary = assistant::Summary::of(&ws, catalog, &Scope::Whole);
    println!(
        "would send a request: summary of {} parts{}, {} links, {} bytes of JSON, built in {:?}",
        summary.parts.len(),
        if summary.truncated { " (cut)" } else { "" },
        summary.links.len(),
        summary.to_json().len(),
        started.elapsed()
    );
    if let Some(p) = report.proposals.first() {
        let brief = assistant::Brief::of(p, &ws, catalog, "English");
        println!("would send to explain the first proposal: {} change(s) told, {} bytes of JSON", brief.changes.len(), brief.to_json().len());
    }
}
