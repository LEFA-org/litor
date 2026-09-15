//! What auto-rigging finds in a model.
//!
//! `cargo run --release -p litor_build --example rigging`

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    for (what, w) in [
        ("tower (on the grid)", litor_build::demo::tower(&catalog)),
        ("gao-icarus.io", litor_build::demo::sample(&catalog).workspace),
    ] {
        let model = w.model();
        let start = std::time::Instant::now();
        let rig = w.rig(&catalog);
        let elapsed = start.elapsed();

        let mut ports: std::collections::HashMap<&str, usize> = Default::default();
        for inst in model.iter() {
            if let Some(p) = catalog.port(inst.part) {
                *ports.entry(p.label()).or_default() += 1;
            }
        }
        let mut rows: Vec<_> = ports.into_iter().collect();
        rows.sort_by_key(|(_, n)| std::cmp::Reverse(*n));

        println!("{what}  ({elapsed:?})");
        println!("  {} parts, ports: {rows:?}", model.len());
        println!("  {} segments, {} joints", rig.segments.len(), rig.joints.len());
        println!("  segments holding more than one part: {}", rig.significant().len());
        let mut sizes: Vec<usize> = rig.segments.iter().map(|s| s.parts.len()).collect();
        sizes.sort_unstable_by_key(|n| std::cmp::Reverse(*n));
        println!("  biggest segments: {:?}", &sizes[..sizes.len().min(12)]);
        let in_top = sizes.iter().take(12).sum::<usize>();
        println!("  top twelve hold {in_top} of {} parts", model.len());
        let singles = rig.segments.iter().filter(|s| s.parts.len() == 1).count();
        println!("  single-part segments: {singles}");
        println!(
            "  {} roots, biggest holds {} parts",
            rig.roots.len(),
            rig.roots.first().and_then(|r| rig.segment(*r)).map_or(0, |s| s.parts.len())
        );
        let depth = rig.tree().iter().map(|(_, d, _)| *d).max().unwrap_or(0);
        println!("  tree depth {depth}, {} segments reachable", rig.tree().len());
        for joint in rig
            .joints
            .iter()
            .filter(|j| {
                std::env::args().nth(1).is_none()
                    || Some(j.port.label().to_owned()) == std::env::args().nth(1)
            })
            .take(12)
        {
            // What the axis ought to be for a clip: the bar it grips runs
            // along its own longest dimension.
            let bar = [joint.parts.0, joint.parts.1].into_iter().find(|id| {
                model.get(*id).is_some_and(|i| catalog.port(i.part) == Some(litor_parts::joints::Port::Bar))
            });
            let bar_axis = bar.and_then(|id| model.get(id)).map(|inst| {
                // The geometry's longest side, as the rig uses.
                let (lo, hi) = catalog.mesh(inst.part).bounds();
                let e = glam::Vec3::from(hi) - glam::Vec3::from(lo);
                let longest = if e.x >= e.y && e.x >= e.z {
                    glam::Vec3::X
                } else if e.y >= e.z {
                    glam::Vec3::Y
                } else {
                    glam::Vec3::Z
                };
                inst.transform().transform_vector(longest).normalize()
            });
            let side = |id: litor_model::PartInstanceId| {
                model
                    .get(id)
                    .and_then(|i| catalog.joint(i.part))
                    .map(|j| format!("{:?}", j.sex))
                    .unwrap_or_else(|| "—".into())
            };
            let moves_set: std::collections::HashSet<_> =
                rig.moved_by(joint.id).into_iter().collect();
            let moving = if moves_set.contains(&joint.parts.0) {
                side(joint.parts.0)
            } else {
                side(joint.parts.1)
            };
            // How far the pivot is from the nearest surface of each part it
            // joins — a pivot that is not on the joint sits out in the air.
            let gap = |id: litor_model::PartInstanceId| {
                model.get(id).map(|i| {
                    let (lo, hi) = catalog.mesh(i.part).bounds();
                    let m = glam::Mat4::from_cols_array(&i.transform().to_mat4());
                    let local = m.inverse().transform_point3(joint.pivot);
                    let clamped = local.clamp(glam::Vec3::from(lo), glam::Vec3::from(hi));
                    (m.transform_point3(clamped) - joint.pivot).length()
                })
            };
            let away = gap(joint.parts.0).unwrap_or(0.0).max(gap(joint.parts.1).unwrap_or(0.0));
            println!(
                "    {:<6} moving side {:<12} {}moves {:>4} parts · {:>4.1} LDU off · axis {:>5.2},{:>5.2},{:>5.2}{}",
                joint.port.label(),
                moving,
                if joint.anchored_by_size { "(by size) " } else { "" },
                rig.moved_by(joint.id).len(),
                away,
                joint.axis.x,
                joint.axis.y,
                joint.axis.z,
                match bar_axis {
                    Some(a) => format!(
                        "  bar runs {:>5.2},{:>5.2},{:>5.2}  dot {:+.2}",
                        a.x, a.y, a.z, a.dot(joint.axis)
                    ),
                    None => String::new(),
                }
            );
        }
        println!();
    }
}
