//! What auto-rigging finds in a model.
//!
//! `cargo run --release -p litor_build --example rigging`

fn main() {
    let catalog = litor_parts::Catalog::with_default_ldraw();
    let sample = litor_build::demo::sample(&catalog);
    // The sample's own parts are only in the catalog it comes back with.
    let catalog = sample.catalog.unwrap_or(catalog);
    for (what, w) in [
        ("tower (on the grid)", litor_build::demo::tower(&catalog)),
        (litor_build::demo::SAMPLE_FILE, sample.workspace),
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
        let root = rig.roots[0];
        // Segments nothing can move: a root with no joints under it.
        let mut islands = 0;
        let mut island_parts = 0;
        for r in &rig.roots {
            if rig.children_of(*r).is_empty() {
                islands += 1;
                island_parts += rig.segment(*r).map_or(0, |s| s.parts.len());
            }
        }
        println!("  islands: {islands} segments, {island_parts} parts move with nothing");
        println!("  --- segments");
        let mut segs: Vec<_> = rig.segments.iter().collect();
        segs.sort_by_key(|s| std::cmp::Reverse(s.parts.len()));
        for seg in segs.iter().take(14) {
            println!(
                "    {:>4} parts  {}{}",
                seg.parts.len(),
                if seg.name.is_empty() { "(unnamed)" } else { &seg.name },
                if rig.roots.contains(&seg.id) { "  ROOT" } else { "" }
            );
        }
        println!("  --- joints in detail");
        for j in &rig.joints {
            let d = |id: litor_model::PartInstanceId| {
                let inst = model.get(id).unwrap();
                // A joint found from connectors alone has no entry in the joint table.
                let sex = catalog.joint(inst.part).and_then(|pj| pj.sex);
                let seg = rig.segment_of(id).unwrap();
                format!(
                    "{} {:?} seg{} ({} parts){}",
                    catalog.designation(inst.part),
                    sex,
                    seg.0,
                    rig.segment(seg).unwrap().parts.len(),
                    if seg == root { " ROOT" } else { "" }
                )
            };
            println!(
                "    parent seg{} child seg{} | {} <-> {}",
                j.parent.0,
                j.child.0,
                d(j.parts.0),
                d(j.parts.1)
            );
        }
        let mut female_off_root = 0;
        for j in &rig.joints {
            for id in [j.parts.0, j.parts.1] {
                let Some(inst) = model.get(id) else { continue };
                let Some(pj) = catalog.joint(inst.part) else { continue };
                if pj.sex == Some(litor_parts::joints::Sex::Female)
                    && rig.segment_of(id) != Some(root)
                {
                    female_off_root += 1;
                    println!(
                        "    female {} in segment of {} parts, not the root",
                        catalog.designation(inst.part),
                        rig.segment_of(id).and_then(|s| rig.segment(s)).map_or(0, |s| s.parts.len())
                    );
                }
            }
        }
        println!("  sockets not in the root segment: {female_off_root}");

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
            // For a ball: how long the neck this axis is measured over is. A
            // pivot sitting on the part's own centre gives a noisy direction.
            if joint.port == litor_parts::joints::Port::Ball
                || joint.port == litor_parts::joints::Port::Socket
            {
                for id in [joint.parts.0, joint.parts.1] {
                    let Some(inst) = model.get(id) else { continue };
                    if catalog.joint(inst.part).and_then(|j| j.sex)
                        != Some(litor_parts::joints::Sex::Male)
                    {
                        continue;
                    }
                    let b = inst.aabb(catalog.size(inst.part).extent());
                    let centre = glam::Vec3::from(b.center());
                    println!("      neck {:.1} LDU", (joint.pivot - centre).length());
                }
            }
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
