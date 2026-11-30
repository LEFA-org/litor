//! Joint load on the shipped sample: every joint of its rig gets a load, the
//! order they come in does not depend on anything but the model, and holding
//! a limb out loads the joint it hangs from.
//!
//! The holding strengths are estimates (`litor_build::load::TABLE`), so what
//! is pinned here is the measurement and the order, not any one ratio. Joints
//! made to turn freely are listed apart, and the sample's plain-pin shoulder
//! is one of them. The top of each list is printed, for a person to read.
//! Skips itself when no LDraw library is installed.

use std::collections::HashMap;
use std::time::Instant;

use litor_build::load::{self, Carried, Loads};
use litor_build::posed;
use litor_build::rig::{Pose, Rig};
use litor_model::Model;
use litor_parts::Catalog;

fn loads_of(catalog: &Catalog, workspace: &litor_build::Workspace, rig: &Rig, pose: &Pose) -> Loads {
    let moved = litor_build::rig::pose_transforms(workspace.model(), rig, pose);
    let view = posed::View::of(catalog, workspace.model(), &moved, None);
    let support = workspace.analyze_posed(catalog, &view).support_parts;
    load::joint_loads(workspace.model(), rig, pose, catalog, &support)
}

fn print_top(title: &str, rig: &Rig, model: &Model, loads: &Loads) {
    eprintln!("{title}:");
    for (i, l) in loads.joints.iter().take(5).chain(loads.free.iter().take(5)).enumerate() {
        if i == loads.joints.len().min(5) {
            eprintln!("  turning freely:");
        }
        let joint = rig.joint(l.joint).expect("a joint of this rig");
        let body = rig.segment(joint.child).map_or("?", |s| s.name.as_str());
        let grips: Vec<&str> = l.grips.iter().map(|g| g.label()).collect();
        let part = model.get(joint.parts.0).map_or(0, |i| i.part.0);
        eprintln!(
            "  joint {:>3} ({body:?}, part {part}) {:>5.0}%  {:>7.1} N·mm of {:>5.1}  carries {:?} {} parts {:.1} g  [{}]",
            l.joint.0,
            l.ratio * 100.0,
            l.moment_nmm,
            l.capacity_nmm,
            l.carried,
            l.carried_parts,
            l.carried_g,
            grips.join(" + "),
        );
    }
}

#[test]
fn every_joint_of_the_sample_is_loaded_in_a_fixed_order_and_a_limb_held_out_loads_its_joint() {
    let catalog = Catalog::shared();
    if !catalog.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let sample = litor_build::demo::sample(catalog);
    let catalog = sample.catalog.as_ref().unwrap_or(catalog);
    let workspace = sample.workspace;
    let rig = workspace.rig(catalog);
    assert!(!rig.joints.is_empty(), "the sample has a rig");

    let still = Pose::default();
    let started = Instant::now();
    let built = loads_of(catalog, &workspace, &rig, &still);
    let with_support = started.elapsed();
    let support = {
        let view = posed::View::of(catalog, workspace.model(), &HashMap::new(), None);
        workspace.analyze_posed(catalog, &view).support_parts
    };
    assert!(!support.is_empty(), "the sample stands on something");
    let started = Instant::now();
    let runs = 20;
    for _ in 0..runs {
        let _ = load::joint_loads(workspace.model(), &rig, &still, catalog, &support);
    }
    let per = started.elapsed() / runs;
    eprintln!(
        "{} joints holding, {} turning freely, {} parts with no weight; joint load {per:?} a recompute ({with_support:?} with the analysis that finds the floor)",
        built.joints.len(),
        built.free.len(),
        built.unweighed
    );

    // Every joint, once, in one list or the other.
    let all: Vec<&load::JointLoad> = built.joints.iter().chain(&built.free).collect();
    assert_eq!(all.len(), rig.joints.len());
    let mut ids: Vec<_> = all.iter().map(|l| l.joint).collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), rig.joints.len());
    for l in &all {
        assert!(l.moment_nmm.is_finite() && l.moment_nmm >= 0.0, "{l:?}");
        assert_eq!(l.capacity_nmm > 0.0, !l.turns_freely, "{l:?}");
        assert!(l.carried_parts > 0, "{l:?}");
    }
    assert!(built.joints.iter().all(|l| !l.turns_freely) && built.free.iter().all(|l| l.turns_freely));
    assert!(built.joints.windows(2).all(|w| w[0].ratio >= w[1].ratio), "most at risk first");
    assert!(built.free.windows(2).all(|w| w[0].moment_nmm >= w[1].moment_nmm), "largest moment first");
    assert!(built.joints[0].ratio > 0.0, "something is loaded");
    // The Red Lion's shoulder is a Brick 1 x 2 with Pin in a cross block: a
    // plain pin, made to turn. It is listed apart, not at the top.
    let shoulder = built
        .free
        .iter()
        .find(|l| rig.joint(l.joint).and_then(|j| rig.segment(j.child)).is_some_and(|s| s.name.ends_with("Red Lion")))
        .expect("the Red Lion's shoulder turns freely");
    assert_eq!(shoulder.grips[0], load::Grip::Pin);
    assert!(shoulder.moment_nmm > 10.0, "and it is loaded: {}", shoulder.moment_nmm);

    // The same model, rigged again, comes out the same.
    let again = loads_of(catalog, &workspace, &workspace.rig(catalog), &still);
    assert_eq!(again, built, "the order depends on the model alone");
    print_top("as built", &rig, workspace.model(), &built);

    // A limb that hangs: carried by its joint alone, heavy, and pulling on
    // the joint least as built for its weight and reach.
    let lever = |l: &load::JointLoad| {
        let joint = rig.joint(l.joint).unwrap();
        let parts = rig.moved_by(l.joint);
        let (mut g, mut first) = (0.0f32, glam::Vec3::ZERO);
        for id in parts {
            let inst = workspace.model().get(id).unwrap();
            let w = litor_build::analyze::effective_weight_g(workspace.model(), catalog, inst.part);
            g += w;
            first += glam::Vec3::from(litor_build::analyze::weight_centre(inst, catalog)) * w;
        }
        (first / g.max(1e-3) - joint.pivot).length() * litor_build::analyze::MM_PER_LDU * g * 9.81e-3
    };
    let heaviest = all.iter().filter(|l| l.carried == Carried::Child).map(|l| l.carried_g).fold(0.0f32, f32::max);
    let limb = all
        .iter()
        .copied()
        .filter(|l| {
            // A joint gravity can turn: a ball, or one whose axis is not
            // upright.
            let j = rig.joint(l.joint).unwrap();
            let can_swing = !l.grips[0].about_axis() || j.axis.normalize().dot(glam::Vec3::Y).abs() < 0.5;
            l.carried == Carried::Child && l.carried_g >= heaviest * 0.1 && can_swing
        })
        .min_by(|a, b| (a.moment_nmm / lever(a)).total_cmp(&(b.moment_nmm / lever(b))).then(a.joint.cmp(&b.joint)))
        .expect("a heavy limb hangs from some joint");
    let joint = *rig.joint(limb.joint).unwrap();
    // Out to each side as far as it goes, and the most it is loaded.
    let (lo, hi) = (joint.limits_of(0).min, joint.limits_of(0).max);
    let mut best = (0.0f32, limb.moment_nmm);
    for k in 0..=16 {
        let angle = lo + (hi - lo) * k as f32 / 16.0;
        let mut pose = Pose::default();
        pose.set(&joint, [angle, 0.0, 0.0]);
        let moved = load::joint_loads(workspace.model(), &rig, &pose, catalog, &support);
        let own = moved.joints.iter().chain(&moved.free).find(|l| l.joint == joint.id).unwrap();
        if own.moment_nmm > best.1 {
            best = (angle, own.moment_nmm);
        }
    }
    eprintln!(
        "joint {} carries {:.1} g: {:.2} N·mm as built, {:.2} N·mm turned {:.0}°",
        joint.id.0,
        limb.carried_g,
        limb.moment_nmm,
        best.1,
        best.0.to_degrees()
    );
    assert!(best.1 > limb.moment_nmm * 1.2, "held out, joint {} takes more: {} vs {}", joint.id.0, best.1, limb.moment_nmm);

    let mut pose = Pose::default();
    pose.set(&joint, [best.0, 0.0, 0.0]);
    let started = Instant::now();
    let posed = loads_of(catalog, &workspace, &rig, &pose);
    eprintln!("posed recompute with the analysis: {:?}", started.elapsed());
    assert_eq!(posed.joints.len() + posed.free.len(), rig.joints.len());
    print_top(&format!("joint {} turned {:.0}°", joint.id.0, best.0.to_degrees()), &rig, workspace.model(), &posed);
}
