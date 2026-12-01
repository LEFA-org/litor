//! Generate steps on the shipped sample, against the real library: every
//! new step's parts held by what is built or standing on a floor, every
//! part in exactly one step, the same answer twice, and one undo back to
//! the set designers' own steps. Skips itself without a library.

use std::collections::HashSet;
use std::time::Instant;

use litor_build::autostep::{self, Graph, Keep, Options, Order, Scope};
use litor_parts::Catalog;

#[test]
fn the_sample_steps_itself_and_every_step_is_held() {
    let shared = Catalog::shared();
    if !shared.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(shared);
    let catalog = sample.catalog.as_ref().unwrap_or(shared);
    let mut workspace = sample.workspace;
    let model = workspace.model().clone();
    assert!(model.len() > 1000, "the sample, not the tower: {}", sample.status);

    let started = Instant::now();
    let rig = workspace.rig(catalog);
    let rig_time = started.elapsed();
    let graph = Graph::of_rig(&rig);

    // The designers' own steps, for scale.
    let mut sizes: Vec<usize> = model.steps().iter().map(|s| model.parts_in_step(s.id).count()).filter(|n| *n > 0).collect();
    sizes.sort_unstable();
    eprintln!(
        "sample: {} parts, {} steps of its own (median {} parts, 90% at most {}), rig {:?}",
        model.len(),
        model.steps().len(),
        sizes[sizes.len() / 2],
        sizes[sizes.len() * 9 / 10],
        rig_time
    );

    for order in [Order::BottomUp, Order::Connections] {
        for max in [4, autostep::DEFAULT_MAX_PARTS, 8, 10] {
            let options = Options { scope: Scope::Model, order, max_parts: max, keep: Keep::Replace };
            let started = Instant::now();
            let plan = autostep::plan(&model, &graph, catalog, &options);
            let took = started.elapsed();

            // Counts add up: every part once, only new steps left.
            let all: Vec<_> = plan.steps.iter().flat_map(|s| s.parts.iter().copied()).collect();
            let unique: HashSet<_> = all.iter().copied().collect();
            assert_eq!(all.len(), model.len(), "every part in a step");
            assert_eq!(unique.len(), model.len(), "and in only one");
            assert_eq!(plan.moved, model.len());
            assert_eq!(plan.generated, plan.steps.len(), "replacing the whole model keeps none of its steps");
            assert_eq!(plan.removed.len(), model.steps().len());
            assert!(plan.fits(&model));

            // At most `max` a step, a sub-assembly built alongside its
            // copies counting once a copy.
            for step in &plan.steps {
                let copies = copies_in(&model, &step.parts);
                assert!(step.parts.len() <= max * copies, "{} parts in a step of {copies} copies", step.parts.len());
            }

            // Held: by an earlier step or a floor, or listed as loose.
            let unheld = autostep::unheld(&model, &graph, catalog, &plan);
            assert!(unheld.is_empty(), "{order:?}/{max}: steps whose parts nothing holds: {:?}", &unheld[..unheld.len().min(5)]);

            // The same model, the same steps.
            assert_eq!(autostep::plan(&model, &graph, catalog, &options), plan, "deterministic");

            let sizes: Vec<usize> = plan.steps.iter().map(|s| s.parts.len()).collect();
            let small = sizes.iter().filter(|n| **n <= 2).count();
            let mut hist = [0usize; 12];
            for n in &sizes {
                hist[(*n).min(11)] += 1;
            }
            let tiny_subs = plan
                .steps
                .iter()
                .filter(|s| s.parts.len() <= 2)
                .filter(|s| s.assembly.is_some_and(|a| model.iter().filter(|i| model.submodel_contains(a, i.submodel)).count() <= 2))
                .count();
            eprintln!("   sizes {hist:?}, tiny steps that are a whole tiny assembly: {tiny_subs}");
            eprintln!(
                "{order:?}, at most {max}: {} steps ({} sub-assemblies, {} of 1-2 parts, {} loose parts) in {took:?}",
                plan.steps.len(),
                plan.assemblies,
                small,
                plan.loose.len()
            );
        }
    }

    // Keeping the designers' steps: only the last step's parts move, and
    // they build onto what is standing.
    let last = model.steps().len();
    let in_last = model.parts_in_step(model.last_step()).count();
    let keep = Options { keep: Keep::LastStep, ..Options::default() };
    let plan = autostep::plan(&model, &graph, catalog, &keep);
    assert_eq!(plan.moved, in_last);
    assert_eq!(plan.steps.iter().filter(|s| s.keep.is_some()).count(), last - 1, "every step but the last kept");
    assert!(autostep::unheld(&model, &graph, catalog, &plan).is_empty());
    eprintln!("keeping its steps: the last one's {in_last} parts become {} steps", plan.generated);

    // One submodel, built in hand, where its first part was.
    let sub = model
        .submodels()
        .iter()
        .map(|s| s.id)
        .filter(|s| *s != litor_model::SubmodelId::ROOT)
        .max_by_key(|s| model.iter().filter(|i| model.submodel_contains(*s, i.submodel)).count())
        .expect("the sample has submodels");
    let inside = model.iter().filter(|i| model.submodel_contains(sub, i.submodel)).count();
    let plan = autostep::plan(&model, &graph, catalog, &Options { scope: Scope::Submodel(sub), ..Options::default() });
    assert_eq!(plan.moved, inside);
    assert!(autostep::unheld(&model, &graph, catalog, &plan).is_empty());
    eprintln!("the largest submodel's {inside} parts: {} steps", plan.generated);

    // Applied, it is one undo.
    let options = Options::default();
    let plan = autostep::plan(&model, &graph, catalog, &options);
    let before: Vec<_> = model.steps().to_vec();
    let steps_of = |m: &litor_model::Model| m.iter().map(|i| (i.id, i.step)).collect::<Vec<_>>();
    let was = steps_of(&model);
    assert!(workspace.apply_steps(&plan, |n| format!("Step {n}")));
    assert_eq!(workspace.model().steps().len(), plan.steps.len());
    let order = plan.order();
    for inst in workspace.model().iter() {
        assert_eq!(workspace.model().step_index(inst.step), order.get(&inst.id).copied(), "built where the plan said");
    }
    // The sub-builds the instructions frame are still read off it.
    let framed = litor_build::instructions::subbuild::sub_builds(workspace.model());
    eprintln!("applied: {} sub-builds framed", framed.len());
    assert!(workspace.undo(catalog));
    assert_eq!(workspace.model().steps(), &before[..], "one undo puts the steps back");
    assert_eq!(steps_of(workspace.model()), was);
}

/// How many copies of one assembly a step's parts are spread over: one,
/// unless every part is in a different placement of the same-named file.
fn copies_in(model: &litor_model::Model, parts: &[litor_model::PartInstanceId]) -> usize {
    let subs: HashSet<_> = parts.iter().filter_map(|p| model.get(*p)).map(|i| i.submodel).collect();
    subs.len().max(1)
}
