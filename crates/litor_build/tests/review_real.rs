//! The instruction review on real models, against the real library: the
//! shipped sample, and any `.litor` files in `~/Models` (read only — nothing
//! is copied, and no path is printed). For each: what it finds, how long it
//! takes, and that applying every suggestion — one at a time, each undone —
//! leaves the model's parts and connections as they were and no part built
//! before what holds it that was not already. Skips itself without a
//! library; the user's models are skipped when there are none.
//!
//! Run with `--nocapture` for the counts and examples.

use std::collections::HashSet;
use std::time::Instant;

use litor_build::autostep::Graph;
use litor_build::instructions::lint::Approx;
use litor_build::instructions::review::{self, Fix, Inputs, Kind, Reason, Settings, Suggestion, apply_suggestion};
use litor_build::instructions::{self as ins, InstructionDocument, Joins, Template};
use litor_build::{Workspace, project};
use litor_model::{Model, PartInstanceId};
use litor_parts::Catalog;

fn library() -> Option<&'static Catalog> {
    let c = Catalog::shared();
    if !c.has_ldraw() {
        litor_parts::skip::no_library();
        return None;
    }
    Some(c)
}

type Frozen = Vec<(PartInstanceId, litor_model::PartId, u16, litor_model::Placement, litor_model::SubmodelId)>;

fn frozen(m: &Model) -> Frozen {
    m.iter().map(|i| (i.id, i.part, i.color, i.placement, i.submodel)).collect()
}

fn name_of(catalog: &Catalog, model: &Model, id: PartInstanceId) -> String {
    model.get(id).map_or_else(|| "?".into(), |i| catalog.designation(i.part).to_owned())
}

/// What one suggestion is about, in the words of the library: part numbers
/// where there are parts.
fn describe(catalog: &Catalog, model: &Model, s: &Suggestion) -> String {
    let mut line = format!("[{:?}] {}", s.kind, s.summary());
    let mut names: Vec<String> = s.parts().take(6).map(|p| name_of(catalog, model, p)).collect();
    names.dedup();
    if !names.is_empty() {
        line.push_str(&format!(" · parts {}", names.join(", ")));
    }
    line.push_str(&format!(" · steps {} -> {}", s.steps.0, s.steps.1));
    line
}

struct Outcome {
    kinds: std::collections::BTreeMap<Kind, usize>,
    millis: u128,
}

/// Review one model, print what it says, and hold every suggestion to the
/// rules.
fn check(label: &str, catalog: &Catalog, mut workspace: Workspace, doc: Option<InstructionDocument>) -> Outcome {
    let model = workspace.model().clone();
    let rig = workspace.rig(catalog);
    let graph = Graph::of_rig(&rig);
    let joins = Joins::of(&model, catalog);
    let started = Instant::now();
    let inputs = Inputs { model: &model, graph: &graph, parts: catalog, joins: Some(&joins), doc: doc.as_ref(), measure: &Approx };
    let found = review::review(&inputs, &HashSet::new(), &Settings::default());
    let millis = started.elapsed().as_millis();
    let before_unheld = review::unheld_parts(&model, &graph, catalog);
    eprintln!(
        "{label}: {} parts, {} steps, {} built before their support · review {millis} ms · found {:?} · shown {}",
        model.len(),
        model.steps().len(),
        before_unheld.len(),
        found.found,
        found.suggestions.len()
    );
    for s in &found.suggestions {
        eprintln!("    {}", describe(catalog, &model, s));
    }

    let parts_before = frozen(&model);
    let pairs_before = graph.pairs();
    let mut doc = doc;
    for s in &found.suggestions {
        let depth = workspace.history().depth();
        let mut scratch = doc.clone();
        let applied = apply_suggestion(&mut workspace, scratch.as_mut(), &graph, catalog, s, |n| format!("Step {n}"));
        let done = applied.unwrap_or_else(|e| panic!("{label}: {} did not apply: {e:?}", s.key));
        assert_eq!(frozen(workspace.model()), parts_before, "{label}: {} changed the model's parts", s.key);
        if matches!(s.fix, Fix::Restep(_)) {
            assert_eq!(workspace.history().depth(), depth + 1, "{label}: {} is one undo", s.key);
            let after = review::unheld_parts(workspace.model(), &graph, catalog);
            let new: Vec<_> = after.iter().filter(|p| !before_unheld.contains(p)).collect();
            assert!(new.is_empty(), "{label}: {} left parts built before their support: {new:?}", s.key);
            if s.kind == Kind::Order {
                assert!(after.len() < before_unheld.len(), "{label}: {} fixed nothing", s.key);
            }
            if let Some(doc) = scratch.as_ref().filter(|_| done.relinked) {
                assert!(doc.is_current(workspace.model()), "{label}: the document follows the steps");
            }
            workspace.undo(catalog);
            assert_eq!(workspace.history().depth(), depth, "{label}: one undo takes it back");
            assert_eq!(review::unheld_parts(workspace.model(), &graph, catalog), before_unheld, "{label}: and puts the steps back");
        }
    }

    // All the safe ones, one after another, and the rig read again: the
    // connections are the geometry's, and the geometry did not move.
    let mut applied = 0;
    for s in found.suggestions.iter().filter(|s| s.is_safe() && matches!(s.fix, Fix::Restep(_))) {
        if apply_suggestion(&mut workspace, None, &graph, catalog, s, |n| format!("Step {n}")).is_ok() {
            applied += 1;
        }
    }
    if applied > 0 {
        assert_eq!(frozen(workspace.model()), parts_before, "{label}");
        let after = review::unheld_parts(workspace.model(), &graph, catalog);
        assert!(after.len() <= before_unheld.len(), "{label}: all together made it worse");
        let rig_after = workspace.rig(catalog);
        assert_eq!(Graph::of_rig(&rig_after).pairs(), pairs_before, "{label}: the connections changed");
        eprintln!("    all {applied} safe step edits together: {} -> {} unheld, {} steps", before_unheld.len(), after.len(), workspace.model().steps().len());
    }
    let _ = doc.take();
    let mut kinds = std::collections::BTreeMap::new();
    for s in &found.suggestions {
        *kinds.entry(s.kind).or_default() += 1;
    }
    Outcome { kinds, millis }
}

#[test]
fn the_sample_is_reviewed_and_every_suggestion_applies_cleanly() {
    let Some(catalog) = library() else { return };
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let workspace = sample.workspace;
    assert!(workspace.model().len() > 1000, "the sample, not the tower: {}", sample.status);
    let doc = ins::create_from_steps_on(workspace.model(), Template::TwoPerPage, ins::PagePreset::default());
    let out = check("sample", catalog, workspace, Some(doc));
    assert!(out.millis < 20_000, "{} ms", out.millis);
}

#[test]
fn the_users_models_are_reviewed_too() {
    let Some(catalog) = library() else { return };
    let Some(home) = std::env::var_os("HOME") else { return };
    let dir = std::path::Path::new(&home).join("Models");
    let Ok(read) = std::fs::read_dir(&dir) else { return };
    let mut files: Vec<_> = read.filter_map(Result::ok).map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "litor")).collect();
    files.sort();
    let mut total: std::collections::BTreeMap<Kind, usize> = std::collections::BTreeMap::new();
    for (i, path) in files.iter().enumerate() {
        let Ok(text) = std::fs::read_to_string(path) else { continue };
        let Ok(loaded) = project::from_json_full(&text, |d| catalog.find(d), |p| catalog.size(p).extent()) else { continue };
        if loaded.model.len() < 2 {
            continue;
        }
        let doc = loaded.instructions.first().cloned();
        let mut workspace = Workspace::new();
        workspace.load_model(catalog, loaded.model);
        let out = check(&format!("model {}", i + 1), catalog, workspace, doc);
        for (k, n) in out.kinds {
            *total.entry(k).or_default() += n;
        }
        assert!(out.millis < 30_000, "{} ms", out.millis);
    }
    eprintln!("user models, suggestions shown by kind: {total:?}");
}

#[test]
fn a_reason_names_the_steps_it_is_about() {
    // The reasons carry numbers, not sentences: a step that is there.
    let Some(catalog) = library() else { return };
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let model = sample.workspace.model().clone();
    let graph = Graph::of_rig(&sample.workspace.rig(catalog));
    let inputs = Inputs { model: &model, graph: &graph, parts: catalog, joins: None, doc: None, measure: &Approx };
    let r = review::review(&inputs, &HashSet::new(), &Settings::default());
    let steps = model.steps().len();
    for s in &r.suggestions {
        let n = match &s.reason {
            Reason::BeforeSupport { step, holder_step, .. } => *step.max(holder_step),
            Reason::Blocked { step, blocker_step, .. } => *step.max(blocker_step),
            Reason::BaseLate { step, over_step, .. } => *step.max(over_step),
            Reason::BigStep { step, .. } => *step,
            Reason::TinyRun { first, steps, .. } => first + steps - 1,
            Reason::Scattered { span, .. } => *span,
            _ => 1,
        };
        assert!(n >= 1 && n <= steps, "{:?} names step {n} of {steps}", s.reason);
    }
}
