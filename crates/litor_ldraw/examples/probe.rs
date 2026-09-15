use glam::Vec3;
use litor_ldraw::{Library, connectors, normals};

fn main() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw");
    let lib = Library::open(&root).unwrap();
    for part in ["3003.dat", "3022.dat", "3068b.dat", "3460.dat"] {
        let (raw, cons) = lib.load(part).unwrap();
        let mesh = normals::build(&raw, normals::DEFAULT_CREASE_DEGREES);
        let (min, max) = mesh.bounds().unwrap();
        let studs = connectors::dedup(cons, 1.0);
        println!(
            "== {part} {} | bounds {:?}..{:?} | studs {}",
            lib.file(part).unwrap().description.clone().unwrap_or_default(),
            min, max, studs.iter().filter(|c| c.kind == litor_ldraw::ConnectorKind::Stud).count()
        );
        for (x, z) in [(0.0f32, 0.0f32), (10.0, 10.0), (-10.0, -10.0)] {
            if x < min.x || x > max.x || z < min.z || z > max.z { continue; }
            let sockets = litor_ldraw::receptacles::derive(&mesh, &studs);
            let here = sockets.iter().find(|c| (c.position.x - x).abs() < 0.1 && (c.position.z - z).abs() < 0.1);
            println!("   at ({x},{z}) socket: {}", here.is_some());
        }
        println!("   derived {} sockets at {:?}", litor_ldraw::receptacles::derive(&mesh, &studs).len(),
            litor_ldraw::receptacles::derive(&mesh, &studs).iter().map(|c| (c.position.x, c.position.z)).collect::<Vec<_>>());
        let _ = Vec3::ZERO;
    }
}
