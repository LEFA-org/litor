//! Would real connectors find the joints the stud lattice cannot?
//!
//! `cargo run --release -p litor_build --example joints`

use std::collections::{HashMap, HashSet};

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let tolerance: f32 = std::env::args()
        .nth(1)
        .and_then(|a| a.parse().ok())
        .unwrap_or(2.0);
    println!("tolerance {tolerance} LDU\n");
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    for (what, w) in [
        ("tower (on the grid)", litor_build::demo::tower(&catalog)),
        ("the sample (imported)", sample.workspace),
    ] {
        let model = w.model();
        let index = w.sockets();
        let analysis = w.analyze(&catalog);

        // Every socket pair within tolerance whose kinds actually mate.
        let mut pairs: HashMap<(u64, u64), u32> = HashMap::new();
        let mut freedoms: HashMap<String, usize> = HashMap::new();
        let mut articulated: HashMap<(u64, u64), String> = HashMap::new();
        let mut owners_with_sockets: HashSet<u64> = HashSet::new();
        let mut sockets = 0usize;
        for inst in model.iter() {
            let locals = litor_build::connect::PartConnectors::connectors(&catalog, inst.part);
            let world = litor_build::connect::world_sockets(inst, &locals);
            sockets += world.len();
            if !world.is_empty() {
                owners_with_sockets.insert(inst.id.0);
            }
            for socket in &world {
                for (_, other) in index.near(socket.pos, tolerance) {
                    if other.owner == socket.owner {
                        continue;
                    }
                    let Some(mating) = litor_snap::mating::mating(socket.kind, other.kind) else {
                        continue;
                    };
                    *freedoms.entry(format!("{:?}", mating.freedom)).or_default() += 1;
                    let key = if socket.owner.0 < other.owner.0 {
                        (socket.owner.0, other.owner.0)
                    } else {
                        (other.owner.0, socket.owner.0)
                    };
                    *pairs.entry(key).or_default() += 1;
                    if mating.freedom != litor_snap::mating::Freedom::Fixed {
                        articulated.insert(key, format!("{:?}", mating.freedom));
                    }
                }
            }
        }
        let joined: HashSet<u64> =
            pairs.keys().flat_map(|(a, b)| [*a, *b]).collect();

        println!("{what}");
        println!("  {} parts, {} of them with connectors", model.len(), owners_with_sockets.len());
        println!("  {sockets} connectors in world space");
        println!("  stud-lattice connections   {}", analysis.connections.len());
        println!("  connector-pair connections {}", pairs.len());
        println!(
            "  parts joined to something  {} of {} ({:.0}%)",
            joined.len(),
            model.len(),
            100.0 * joined.len() as f32 / model.len() as f32
        );
        // What the unjoined parts look like.
        let mut no_connectors = 0;
        let mut by_kind: HashMap<String, usize> = HashMap::new();
        let mut on_plate = 0;
        for inst in model.iter() {
            let extent = catalog.size(inst.part).extent();
            if inst.bounds(extent).0.y <= 0 {
                on_plate += 1;
            }
            if joined.contains(&inst.id.0) {
                continue;
            }
            let locals = litor_build::connect::PartConnectors::connectors(&catalog, inst.part);
            if locals.is_empty() {
                no_connectors += 1;
                continue;
            }
            for l in &locals {
                *by_kind.entry(format!("{:?}", l.kind)).or_default() += 1;
            }
        }
        println!("  by freedom: {freedoms:?}");
        println!("  articulated part pairs     {}", articulated.len());
        println!("  touching the plate         {on_plate}");
        let mut lows: Vec<f32> = model
            .iter()
            .map(|i| i.aabb(catalog.size(i.part).extent()).min[1])
            .collect();
        lows.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "  lowest points: {:?}",
            lows.iter().take(12).map(|v| (v * 10.0).round() / 10.0).collect::<Vec<_>>()
        );
        println!("  unjoined with no connectors {no_connectors}");
        let mut kinds: Vec<_> = by_kind.into_iter().collect();
        kinds.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
        println!("  unjoined parts carry: {:?}", &kinds[..kinds.len().min(6)]);
        println!();
    }
}
