//! Calibrate stud insertion against the studs whose tube is already matched:
//! does looking find the same part matching found?
use std::collections::HashMap;

use litor_build::connect::{self, Verdict};
use litor_ldraw::ConnectorKind;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let known: HashMap<(litor_model::PartInstanceId, [i32; 3]), litor_model::PartInstanceId> = connect::mates(w.sockets())
        .iter()
        .filter(|m| m.verdict == Verdict::Confirmed && m.male.1 == ConnectorKind::Stud)
        .map(|m| ((m.male.0, (m.male_pos * 10.0).round().as_ivec3().to_array()), m.female.0))
        .collect();
    let all = connect::insertions_of_every_stud(w.model(), w.sockets(), &catalog);
    let seen: HashMap<_, _> = all.iter().map(|i| ((i.stud, (i.pos * 10.0).round().as_ivec3().to_array()), i.into)).collect();
    let model = w.model();
    let desc = |id| model.get(id).map(|i| catalog.description(i.part).to_owned()).unwrap_or_default();
    let (mut same, mut other, mut missed) = (0, 0, 0);
    let mut rows: HashMap<String, usize> = HashMap::new();
    for (k, female) in &known {
        match seen.get(k) {
            Some(into) if into == female => same += 1,
            Some(into) => {
                other += 1;
                *rows.entry(format!("OTHER  {} : tube in {} / looking says {}", desc(k.0), desc(*female), desc(*into))).or_default() += 1;
            }
            None => {
                missed += 1;
                *rows.entry(format!("NONE   {} : tube in {}", desc(k.0), desc(*female))).or_default() += 1;
            }
        }
    }
    let mut rows: Vec<_> = rows.into_iter().collect();
    rows.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (r, c) in rows.iter().take(20) {
        println!("  {c:>3} {r}");
    }
    println!("studs with a confirmed tube: {}", known.len());
    println!("  looking finds the same part : {same}");
    println!("  looking finds another part  : {other}");
    println!("  looking finds nothing       : {missed}");
    let total_studs = w.sockets().iter().filter(|(_, s)| s.kind == ConnectorKind::Stud).count();
    println!("all studs {total_studs}; insertions over every stud {}", all.len());
}
