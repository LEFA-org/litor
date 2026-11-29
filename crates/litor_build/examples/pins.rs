//! Pins and axles against holes: how far off the line, and how far along it.
use litor_ldraw::ConnectorKind;
use litor_snap::mating::mating;

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let desc = |id| model.get(id).map(|i| catalog.description(i.part).to_owned()).unwrap_or_default();
    let socks: Vec<_> = w.sockets().iter().map(|(_, s)| *s).collect();
    let males: Vec<_> = socks.iter().filter(|s| matches!(s.kind, ConnectorKind::Pin | ConnectorKind::Axle)).collect();
    println!("pins+axle ends: {}  holes: {}", males.len(), socks.iter().filter(|s| matches!(s.kind, ConnectorKind::PinHole | ConnectorKind::AxleHole)).count());
    let mut rows = Vec::new();
    for m in &males {
        let mut best: Option<(f32, f32, &litor_snap::Socket)> = None;
        for h in &socks {
            if h.owner == m.owner || mating(m.kind, h.kind).is_none() || m.kind.is_male() == h.kind.is_male() {
                continue;
            }
            if m.axis.dot(h.axis).abs() < 0.98 {
                continue;
            }
            let d = h.pos - m.pos;
            let along = d.dot(m.axis);
            let lateral = (d - m.axis * along).length();
            if lateral > 3.0 || along.abs() > 60.0 {
                continue;
            }
            if best.is_none_or(|(l, a, _)| (lateral, along.abs()) < (l, a)) {
                best = Some((lateral, along.abs(), h));
            }
        }
        match best {
            Some((l, a, h)) => rows.push(format!("{:>5.2} lat {:>6.1} along  {} {} -> {} {}", l, a, m.kind.label(), desc(m.owner), h.kind.label(), desc(h.owner))),
            None => rows.push(format!("  none                {} {}", m.kind.label(), desc(m.owner))),
        }
    }
    rows.sort();
    for r in rows { println!("  {r}"); }
}
