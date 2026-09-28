//! The author's assemblies as a tree, with how many parts sit directly in each.
fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let w = litor_build::demo::sample(&catalog).workspace;
    let model = w.model();
    let mut direct: std::collections::HashMap<litor_model::SubmodelId, usize> = Default::default();
    for i in model.iter() { *direct.entry(i.submodel).or_default() += 1; }
    fn walk(model: &litor_model::Model, id: litor_model::SubmodelId, depth: usize, direct: &std::collections::HashMap<litor_model::SubmodelId, usize>) {
        let s = model.submodel(id).unwrap();
        println!("{}{} (#{}) — {} parts directly", "  ".repeat(depth), s.name, id.0, direct.get(&id).copied().unwrap_or(0));
        let mut kids: Vec<_> = model.submodels().iter().filter(|c| c.parent == Some(id)).map(|c| c.id).collect();
        kids.sort();
        for k in kids { walk(model, k, depth + 1, direct); }
    }
    walk(model, litor_model::SubmodelId::ROOT, 0, &direct);
}
