//! Every connector of the given parts, and every candidate mate involving them.
fn main() {
    let ids: Vec<u64> = std::env::args().skip(1).filter_map(|a| a.parse().ok()).collect();
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    for id in &ids {
        let id = litor_model::PartInstanceId(*id);
        println!("{}", desc(id));
        for (_, s) in w.sockets().iter().filter(|(_, s)| s.owner == id) {
            println!("   {:<10} at {:7.1} {:7.1} {:7.1}  axis {:5.2} {:5.2} {:5.2}", s.kind.label(), s.pos.x, s.pos.y, s.pos.z, s.axis.x, s.axis.y, s.axis.z);
        }
        // Holes nearby, of any part.
        let me: Vec<_> = w.sockets().iter().filter(|(_, s)| s.owner == id).map(|(_, s)| *s).collect();
        for (_, s) in w.sockets().iter() {
            if s.owner == id || !matches!(s.kind, litor_ldraw::ConnectorKind::PinHole | litor_ldraw::ConnectorKind::AxleHole) { continue; }
            if me.iter().any(|m| m.pos.distance(s.pos) < 30.0) {
                let m = me.iter().min_by(|a, b| a.pos.distance(s.pos).total_cmp(&b.pos.distance(s.pos))).unwrap();
                let d = s.pos - m.pos;
                let along = d.dot(m.axis);
                println!("   near hole {:<9} of {:<48} dist {:5.1} along {:6.1} lateral {:5.2} dot {:+.2}", s.kind.label(), desc(s.owner), m.pos.distance(s.pos), along, (d - m.axis * along).length(), m.axis.dot(s.axis));
            }
        }
        for m in litor_build::connect::mates(w.sockets()).iter().filter(|m| m.male.0 == id || m.female.0 == id) {
            println!("   mate {:?}: {} -> {}  lateral {:.2} along {:.1}", m.verdict, desc(m.male.0), desc(m.female.0), m.distance, m.along);
        }
    }
}
