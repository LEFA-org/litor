//! What rigging would look like if only *confirmed connector matings* joined
//! parts — no contact at all. Measures coverage before the rule is adopted.
use std::collections::{HashMap, HashSet};

use litor_model::PartInstanceId;
use litor_snap::mating::{Freedom, mating};

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let index = w.sockets();
    let n_parts = model.len();

    // Every compatible pair within 2 LDU, with the axis agreement recorded.
    let mut dots: Vec<(f32, f32, &'static str)> = Vec::new();
    let mut rigid: HashSet<(PartInstanceId, PartInstanceId)> = HashSet::new();
    let mut rigid_strict: HashSet<(PartInstanceId, PartInstanceId)> = HashSet::new();
    let mut turning: HashSet<(PartInstanceId, PartInstanceId)> = HashSet::new();
    for (_, s) in index.iter() {
        for (_, o) in index.near(s.pos, 2.0) {
            if o.owner == s.owner || !s.kind.is_male() {
                continue;
            }
            let Some(m) = mating(s.kind, o.kind) else { continue };
            let dot = s.axis.dot(o.axis);
            let dist = s.pos.distance(o.pos);
            dots.push((dot, dist, s.kind.label()));
            let pair = if s.owner < o.owner { (s.owner, o.owner) } else { (o.owner, s.owner) };
            if m.freedom == Freedom::Fixed || m.freedom == Freedom::Slide {
                rigid.insert(pair);
                if dot.abs() > 0.98 {
                    rigid_strict.insert(pair);
                }
            } else {
                turning.insert(pair);
            }
        }
    }

    let mut hist: HashMap<(&str, i32), usize> = HashMap::new();
    for (dot, _, k) in &dots {
        *hist.entry((k, (dot * 10.0).round() as i32)).or_default() += 1;
    }
    let mut rows: Vec<_> = hist.into_iter().collect();
    rows.sort();
    println!("male-side matings within 2 LDU: {}", dots.len());
    println!("axis dot (male · female), bucketed to 0.1:");
    for ((k, b), c) in rows {
        println!("  {k:<6} {:+.1}  {c}", b as f32 / 10.0);
    }

    // Parts covered by at least one connector mating, and components.
    let ids: Vec<PartInstanceId> = model.iter().map(|i| i.id).collect();
    let pos: HashMap<PartInstanceId, usize> = ids.iter().enumerate().map(|(i, p)| (*p, i)).collect();
    let components = |edges: &HashSet<(PartInstanceId, PartInstanceId)>| {
        let mut parent: Vec<usize> = (0..ids.len()).collect();
        fn find(p: &mut [usize], mut x: usize) -> usize {
            while p[x] != x {
                p[x] = p[p[x]];
                x = p[x];
            }
            x
        }
        for (a, b) in edges {
            let (ra, rb) = (find(&mut parent, pos[a]), find(&mut parent, pos[b]));
            parent[ra] = rb;
        }
        let mut sizes: HashMap<usize, usize> = HashMap::new();
        for i in 0..ids.len() {
            *sizes.entry(find(&mut parent, i)).or_default() += 1;
        }
        let mut v: Vec<usize> = sizes.into_values().collect();
        v.sort_unstable_by(|a, b| b.cmp(a));
        v
    };
    let touched: HashSet<PartInstanceId> =
        rigid.iter().chain(turning.iter()).flat_map(|(a, b)| [*a, *b]).collect();
    let port_parts = model.iter().filter(|i| catalog.joint(i.part).is_some()).count();
    println!("\nparts: {n_parts}");
    println!("parts in at least one declared-connector mating: {}", touched.len());
    println!("parts in none: {}  (of which {} are ball/clip/bar/hinge parts)",
        n_parts - touched.len(),
        model.iter().filter(|i| !touched.contains(&i.id) && catalog.joint(i.part).is_some()).count());
    println!("ball/clip/bar/hinge parts in the model: {port_parts}");
    let c = components(&rigid);
    println!("\nrigid pieces from connectors only: {}  single-part: {}  biggest: {:?}",
        c.len(), c.iter().filter(|s| **s == 1).count(), &c[..c.len().min(8)]);
    let cs = components(&rigid_strict);
    println!("same, axis |dot| > 0.98:         {}  single-part: {}  biggest: {:?}",
        cs.len(), cs.iter().filter(|s| **s == 1).count(), &cs[..cs.len().min(8)]);
    println!("rigid pairs {} (strict {}), turning pairs {}", rigid.len(), rigid_strict.len(), turning.len());

    // What the parts with no mating are.
    let mut names: HashMap<String, usize> = HashMap::new();
    for i in model.iter().filter(|i| !touched.contains(&i.id)) {
        *names.entry(catalog.description(i.part).to_owned()).or_default() += 1;
    }
    let mut names: Vec<_> = names.into_iter().collect();
    names.sort_by_key(|r| std::cmp::Reverse(r.1));
    println!("\nmost common parts with no connector mating:");
    for (n, c) in names.iter().take(25) {
        println!("  {c:>4} x {n}");
    }
}
