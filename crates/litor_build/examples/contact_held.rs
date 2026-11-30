//! The sample's parts held by contact alone, each with what it is, what
//! connectors and joint port it has, and what it touches — the list a missing
//! kind of connector is hunted with.
use litor_build::rig::LinkVerdict;

fn main() {
    let catalog = litor_parts::Catalog::shared();
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let rig = w.rig(catalog);
    let joined: Vec<litor_build::analyze::Joined> = rig
        .links
        .iter()
        .filter(|l| matches!(l.verdict, LinkVerdict::Rigid | LinkVerdict::Joint | LinkVerdict::Locked))
        .map(|l| (l.parts.0, l.parts.1, litor_snap::Freedom::Fixed))
        .collect();
    let view = litor_build::posed::View::of(catalog, model, &Default::default(), None);
    let a = w.analyze_posed_with(catalog, &view, &joined);
    println!(
        "{} connections, {} held by contact, {} floating, balance {}",
        a.connections.len(),
        a.held_by_contact.len(),
        a.floating.len(),
        a.balance.label()
    );
    let desc = |id: litor_model::PartInstanceId| {
        model
            .get(id)
            .map(|i| format!("#{} {} {} [{:?}]", id.0, catalog.designation(i.part), catalog.description(i.part), catalog.port(i.part)))
            .unwrap_or_default()
    };
    for id in &a.held_by_contact {
        let i = model.get(*id).unwrap();
        let mut kinds: Vec<_> = catalog.connectors(i.part).iter().map(|c| c.kind.label()).collect();
        kinds.sort();
        kinds.dedup();
        println!("{} connectors {:?}", desc(*id), kinds);
        for o in w.occupancy().blockers(i, catalog.size(i.part).extent()) {
            let link = rig
                .links
                .iter()
                .find(|l| litor_build::rig::pair(l.parts.0, l.parts.1) == litor_build::rig::pair(*id, o))
                .map(|l| format!("{} {}", l.kind.label(), l.verdict.label()))
                .unwrap_or_default();
            let mut kinds: Vec<_> = catalog.connectors(model.get(o).unwrap().part).iter().map(|c| c.kind.label()).collect();
            kinds.sort();
            kinds.dedup();
            println!("     near {} {:?} [{link}]", desc(o), kinds);
        }
    }
}
