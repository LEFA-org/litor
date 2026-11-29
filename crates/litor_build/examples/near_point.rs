//! Every connector within a radius of a world point, with its mate verdicts.
fn main() {
    let a: Vec<f32> = std::env::args().skip(1).take(4).filter_map(|s| s.parse().ok()).collect();
    let (p, r) = (glam::Vec3::new(a[0], a[1], a[2]), a.get(3).copied().unwrap_or(8.0));
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    let w = sample.workspace;
    let model = w.model();
    let desc = |id: litor_model::PartInstanceId| model.get(id).map(|i| format!("{} #{}", catalog.description(i.part), id.0)).unwrap_or_default();
    let mates = litor_build::connect::mates(w.sockets());
    for (_, s) in w.sockets().iter() {
        let d = s.pos.distance(p);
        if d > r { continue; }
        println!("{:5.1}  {:<9} {:<52} at {:6.1} {:6.1} {:6.1} axis {:5.2} {:5.2} {:5.2}", d, s.kind.label(), desc(s.owner), s.pos.x, s.pos.y, s.pos.z, s.axis.x, s.axis.y, s.axis.z);
        for m in mates.iter().filter(|m| (m.male.0 == s.owner && m.male_pos.distance(s.pos) < 0.5) || (m.female.0 == s.owner && m.pos.distance(s.pos) < 3.0)) {
            println!("           mate {:?}: {} -> {}  dist {:.2} align {:.2}", m.verdict, desc(m.male.0), desc(m.female.0), m.distance, m.alignment);
        }
    }
}
