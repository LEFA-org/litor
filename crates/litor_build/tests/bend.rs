//! Bending a hose read from a file: an LSynth hose and a plain run of
//! segments bent by an end, written out as LDraw and read back as one hose
//! in its new shape, saved as a project and opened again, and — with the
//! LDraw library — a flexible hose's end put into a Technic beam's pin hole.
//!
//! The file tests need no library: their parts are boxes written here under
//! the library's numbers, as in `flexible.rs`.

use std::path::PathBuf;

use glam::{Quat, Vec3};
use litor_build::Workspace;
use litor_build::bend::{End, Shape};
use litor_io::WriteOptions;
use litor_model::{Orientation, Placement, Pos, StepId};
use litor_parts::Catalog;

const LSYNTH: &str = include_str!("../../litor_io/tests/fixtures/lsynth_hose.ldr");
const RUN: &str = include_str!("../../litor_io/tests/fixtures/segment_run.ldr");

fn box_part(description: &str, lo: [f32; 3], hi: [f32; 3]) -> String {
    let [x0, y0, z0] = lo;
    let [x1, y1, z1] = hi;
    let q = |a: [f32; 3], b: [f32; 3], c: [f32; 3], d: [f32; 3]| {
        let n: Vec<String> = [a, b, c, d].iter().flatten().map(|v| v.to_string()).collect();
        format!("4 16 {}\n", n.join(" "))
    };
    let mut out = format!("0 {description}\n0 !LDRAW_ORG Part\n");
    out += &q([x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]);
    out += &q([x0, y1, z0], [x1, y1, z0], [x1, y1, z1], [x0, y1, z1]);
    out += &q([x0, y0, z0], [x1, y0, z0], [x1, y1, z0], [x0, y1, z0]);
    out += &q([x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]);
    out += &q([x0, y0, z0], [x0, y0, z1], [x0, y1, z1], [x0, y1, z0]);
    out += &q([x1, y0, z0], [x1, y0, z1], [x1, y1, z1], [x1, y1, z0]);
    out
}

fn catalog() -> &'static Catalog {
    static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let root: PathBuf = std::env::temp_dir().join(format!("litor-bend-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("parts")).unwrap();
        std::fs::create_dir_all(root.join("p")).unwrap();
        // Off-centre on purpose, so the origin offset has to be put back.
        let segment = |d: &str| box_part(d, [-3.0, -1.0, -3.0], [3.0, 5.0, 3.0]);
        for (name, text) in [
            ("3001.dat", box_part("Brick  2 x  4", [-40.0, 0.0, -20.0], [40.0, 24.0, 20.0])),
            ("4185.dat", box_part("Technic Wedge Belt Wheel", [-12.0, -12.0, -3.0], [12.0, 12.0, 3.0])),
            ("79.dat", segment("~Technic Ribbed Hose End Segment")),
            ("80.dat", segment("~Technic Ribbed Hose Mid Segment")),
            ("755.dat", segment("~Hose Flexible Segment End Section")),
            ("756.dat", segment("~Hose Flexible Segment Center Section")),
            ("LS11.dat", box_part("~Electric Cable Segment", [-0.5, -1.0, -1.0], [0.5, 1.0, 1.0])),
        ] {
            std::fs::write(root.join("parts").join(name), text).unwrap();
        }
        Catalog::with_ldraw(&root)
    })
}

fn import_with(text: &str, catalog: &Catalog) -> Workspace {
    let mut w = Workspace::new();
    litor_build::import::into_workspace(&mut w, catalog, &litor_io::from_ldr(text));
    w
}

fn exported_with(w: &Workspace, catalog: &Catalog) -> String {
    let exchange = litor_build::export::to_exchange(w.model(), catalog, &[], "out");
    litor_io::to_ldr(&exchange, &WriteOptions { name: "out".into(), ..Default::default() })
}

/// Bend the first flexible part by its finish end to `at`, turned by `turn`,
/// as a drag does: previewed, then recorded once. Returns where each segment
/// went, in member order.
fn bend(w: &mut Workspace, catalog: &Catalog, at: Vec3, turn: Quat) -> Vec<litor_model::Transform> {
    let id = w.model().flexibles()[0].id;
    let shape = Shape::capture(w.model(), catalog, id).expect("bends");
    let from: Vec<(litor_model::PartInstanceId, Placement)> =
        shape.members.iter().map(|m| (*m, w.model().get(*m).unwrap().placement)).collect();
    let finish = shape.finish.turned(turn).moved(at);
    let bent = shape.bend(shape.start, finish, End::Finish);
    assert!(!bent.clamped, "within reach");
    w.set_allow_overlap(true);
    w.preview_bend(catalog, &bent.moves, &[]).expect("previewed");
    w.record_bend(catalog, &from, shape.flexible.clone(), bent.flexible.clone());
    bent.moves.iter().map(|(_, p)| p.transform()).collect()
}

fn same_places(a: &[litor_model::Transform], b: &[litor_model::Transform]) {
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(b) {
        assert!(x.approx_eq(y, 2e-3), "{x:?}\n{y:?}");
    }
}

fn members_now(w: &Workspace) -> Vec<litor_model::Transform> {
    let f = &w.model().flexibles()[0];
    f.members.iter().map(|m| w.model().get(*m).unwrap().transform()).collect()
}

#[test]
fn a_bent_lsynth_hose_goes_out_as_one_hose_in_its_new_shape() {
    let c = catalog();
    let mut w = import_with(LSYNTH, c);
    let shape = Shape::capture(w.model(), c, w.model().flexibles()[0].id).unwrap();
    // Fifty-four LDU long; its far end brought round to the side.
    let far = shape.start.at + Vec3::new(30.0, 0.0, -25.0);
    let placed = bend(&mut w, c, far, Quat::from_rotation_y(-std::f32::consts::FRAC_PI_2));
    let text = exported_with(&w, c);

    // Still an LSynth block, with a control point at each end where the
    // new shape has them, and every segment a part line.
    let lines: Vec<&str> = text.lines().collect();
    let begin = lines.iter().position(|l| l.starts_with("0 SYNTH BEGIN TECHNIC_RIBBED_HOSE")).expect("the block\n{text}");
    let end = begin + lines[begin..].iter().position(|l| *l == "0 SYNTH END").expect("closed");
    let block = &lines[begin..=end];
    assert_eq!(block.iter().filter(|l| l.ends_with("LS01.dat")).count(), 2, "{block:#?}");
    assert_eq!(block.iter().filter(|l| l.starts_with("1 0 ")).count(), 10, "{block:#?}");

    // Read back, it is one hose, its segments where the bend put them.
    let again = import_with(&text, c);
    let flexibles = again.model().flexibles();
    assert_eq!(flexibles.len(), 3, "the hose, the band and the hose with no segments");
    assert_eq!(flexibles[0].members.len(), 10);
    same_places(&members_now(&again), &placed);
    // And the control points where they were written.
    let controls = litor_build::flex::controls_now(again.model(), &flexibles[0]);
    assert_eq!(controls.len(), 2);
    assert!((controls[0].translation() - Vec3::new(0.0, 40.0, 0.0)).length() < 1e-2, "the start's stays: {:?}", controls[0]);
    let moved = controls[1].translation();
    assert!(moved.distance(far) < 10.0, "the finish's went with the end: {moved}");
}

#[test]
fn a_bent_run_of_segments_goes_out_and_comes_back_as_one_hose() {
    let c = catalog();
    let mut w = import_with(RUN, c);
    let shape = Shape::capture(w.model(), c, w.model().flexibles()[0].id).unwrap();
    let at = shape.start.at + Vec3::new(20.0, 20.0, 12.0);
    let placed = bend(&mut w, c, at, Quat::from_rotation_z(std::f32::consts::FRAC_PI_2));
    let text = exported_with(&w, c);
    let again = import_with(&text, c);
    assert_eq!(again.model().flexibles().len(), 1, "{text}");
    assert_eq!(again.model().flexibles()[0].members.len(), 9);
    same_places(&members_now(&again), &placed);
}

#[test]
fn a_bent_hose_saved_and_opened_keeps_its_shape_and_one_undo_takes_it_back() {
    let c = catalog();
    let mut w = import_with(LSYNTH, c);
    let before = members_now(&w);
    let record = w.model().flexibles()[0].clone();
    let shape = Shape::capture(w.model(), c, record.id).unwrap();
    let placed = bend(&mut w, c, shape.start.at + Vec3::new(0.0, 30.0, -30.0), Quat::from_rotation_x(1.0));

    let json = litor_build::project::to_json(w.model(), "bent", |p| c.designation(p).to_owned());
    let (model, _) = litor_build::project::from_json(&json, |d| c.find(d), |p| c.size(p).extent()).expect("opens");
    assert_eq!(model.flexibles(), w.model().flexibles(), "the record, lines and all");
    let mut opened = Workspace::new();
    opened.load_model(c, model);
    same_places(&members_now(&opened), &placed);
    assert_eq!(exported_with(&opened, c), exported_with(&w, c), "and it writes the same file");

    assert!(w.undo(c));
    same_places(&members_now(&w), &before);
    assert_eq!(w.model().flexibles()[0], record, "its record as it was");
    assert_eq!(
        exported_with(&w, c).lines().filter(|l| l.contains("LS01")).collect::<Vec<_>>(),
        LSYNTH.lines().filter(|l| l.contains("LS01")).collect::<Vec<_>>(),
        "undone, it writes its control points as it read them"
    );
}

/// A flexible hose's end into a Technic beam's pin hole, with the library.
#[test]
fn an_end_goes_into_a_pin_hole() {
    let c = Catalog::shared();
    if !c.has_ldraw() {
        litor_parts::skip::no_library();
        return;
    }
    let (Some(beam), Some(_)) = (c.find("32524"), c.find("756")) else { return };
    let mut w = import_with(RUN, c);
    let id = w.model().flexibles()[0].id;
    w.set_allow_overlap(true);
    let beam_at = Pos::new(70, 20, 24);
    let beam_id = w.add_part(c, beam, 4, beam_at, Orientation::IDENTITY, StepId::FIRST).expect("placed");
    let shape = Shape::capture(w.model(), c, id).expect("bends");
    let holes: Vec<litor_snap::Socket> = w
        .sockets()
        .of_owner(beam_id)
        .map(|(_, s)| *s)
        .filter(|s| s.kind == litor_ldraw::ConnectorKind::PinHole)
        .collect();
    assert!(!holes.is_empty(), "a beam has pin holes");
    // The hole nearest the hose's start, within its reach.
    let hole = holes
        .iter()
        .filter(|h| h.pos.distance(shape.start.at) < shape.length() * 0.9)
        .min_by(|a, b| a.pos.distance(shape.finish.at).total_cmp(&b.pos.distance(shape.finish.at)))
        .expect("a hole within reach");
    let near = hole.pos + Vec3::new(2.0, 1.0, 0.0);
    let snap = w.snap_flex_end(&shape, End::Finish, near, Vec3::NEG_Y, 20.0).expect("snapped");
    assert_eq!(snap.owner, beam_id);
    assert_eq!(snap.kind, litor_ldraw::ConnectorKind::PinHole);
    assert!(snap.at.distance(hole.pos) < 1e-3 && snap.out.dot(hole.axis).abs() > 0.999, "{snap:?} {hole:?}");
    let bent = shape.bend(shape.start, shape.finish.moved(snap.at).pointed(snap.out), End::Finish);
    assert!(bent.points.last().unwrap().distance(hole.pos) < 1e-3);
    // What the ends were in, and what the moved one is in now.
    let mut attached = w.flex_attachments(c, &shape);
    attached.push(snap.owner);
    w.set_allow_overlap(false);
    w.preview_bend(c, &bent.moves, &attached).expect("its end in the hole is no collision");
}

/// The first hose taken up again, its suggested control point kept, and
/// that point moved a third of the way towards the middle between the ends
/// and then by `by`, as a drag does — previewed, then recorded once.
fn move_a_point(w: &mut Workspace, catalog: &Catalog, by: Vec3) -> litor_build::bend::Bent {
    let id = w.model().flexibles()[0].id;
    let shape = Shape::capture(w.model(), catalog, id).expect("bends");
    let shape = shape.with_controls(shape.shown_points());
    assert_eq!(shape.control_points().len(), 1, "a short hose is offered one point");
    let from: Vec<(litor_model::PartInstanceId, Placement)> =
        shape.members.iter().map(|m| (*m, w.model().get(*m).unwrap().placement)).collect();
    let middle = (shape.start.at + shape.finish.at) * 0.5;
    let at = shape.control_points()[0].at.lerp(middle, 0.3) + by;
    let bent = shape.move_point(0, at);
    assert!(!bent.clamped, "within reach");
    w.set_allow_overlap(true);
    w.preview_bend(catalog, &bent.moves, &[]).expect("previewed");
    w.record_bend(catalog, &from, shape.flexible.clone(), bent.flexible.clone());
    bent
}

/// The first hose's finish brought in towards its start and a little to
/// the side, so the hose has slack to bend through a point.
fn slack(w: &mut Workspace, catalog: &Catalog) {
    let id = w.model().flexibles()[0].id;
    let shape = Shape::capture(w.model(), catalog, id).unwrap();
    let length = shape.length();
    let chord = (shape.finish.at - shape.start.at).normalize();
    let side = chord.any_orthonormal_vector();
    let at = shape.start.at + chord * length * 0.8 + side * length * 0.1;
    bend(w, catalog, at, Quat::IDENTITY);
}

#[test]
fn an_lsynth_hose_bent_through_a_point_goes_out_with_every_control_point_and_comes_back_so() {
    let c = catalog();
    let mut w = import_with(LSYNTH, c);
    slack(&mut w, c);
    let bent = move_a_point(&mut w, c, Vec3::new(0.0, -4.0, 0.0));
    let point = bent.inner[0].at;
    let text = exported_with(&w, c);
    let lines: Vec<&str> = text.lines().collect();
    let begin = lines.iter().position(|l| l.starts_with("0 SYNTH BEGIN TECHNIC_RIBBED_HOSE")).expect("the block");
    let end = begin + lines[begin..].iter().position(|l| *l == "0 SYNTH END").expect("closed");
    let block = &lines[begin..=end];
    let synthesized = block.iter().position(|l| *l == "0 SYNTH SYNTHESIZED BEGIN").expect("its segments");
    let controls = block[..synthesized].iter().filter(|l| l.ends_with("LS01.dat")).count();
    assert_eq!(controls, 3, "one at each end and the one between, before the segments\n{block:#?}");
    assert_eq!(block.iter().filter(|l| l.starts_with("1 0 ")).count(), 10, "{block:#?}");

    let again = import_with(&text, c);
    let f = &again.model().flexibles()[0];
    assert_eq!(f.controls.len(), 3);
    same_places(&members_now(&again), &members_now(&w));
    let read = Shape::capture(again.model(), c, f.id).unwrap();
    assert_eq!(read.control_points().len(), 1, "read back as a point between the ends");
    assert!(read.control_points()[0].at.distance(point) < 1e-2, "{:?} {point}", read.control_points());
    // Turned with the line, and a rotation still.
    let middle = litor_build::flex::controls_now(again.model(), f)[1];
    let (x, y) = (Vec3::from(middle.cols[0]), Vec3::from(middle.cols[1]));
    assert!((x.length() - 1.0).abs() < 1e-3 && x.dot(y).abs() < 1e-3, "{middle:?}");
}

#[test]
fn a_run_bent_through_points_is_saved_with_them_and_their_locks() {
    let c = catalog();
    let mut w = import_with(RUN, c);
    slack(&mut w, c);
    let bent = move_a_point(&mut w, c, Vec3::new(0.0, 3.0, 2.0));
    // A second point added on the line, and locked: the record changes,
    // nothing moves, and it is one undo.
    let id = w.model().flexibles()[0].id;
    let shape = Shape::capture(w.model(), c, id).unwrap();
    assert_eq!(shape.control_points().len(), 1, "a plain run keeps its points in its record");
    let mut points = shape.control_points().to_vec();
    let on = shape.points()[2];
    let index = shape.insertion(on);
    assert_eq!(index, 0, "before the one further along");
    points.insert(index, litor_build::bend::ControlPoint { at: on, locked: true });
    let before = members_now(&w);
    let depth = w.history().depth();
    let from: Vec<(litor_model::PartInstanceId, Placement)> =
        shape.members.iter().map(|m| (*m, w.model().get(*m).unwrap().placement)).collect();
    w.record_bend(c, &from, shape.flexible.clone(), shape.record_points(&points));
    assert_eq!(w.history().depth(), depth + 1);
    same_places(&members_now(&w), &before);
    let f = w.model().flexibles()[0].clone();
    assert_eq!(f.controls.len(), 4);
    assert_eq!(f.locked, vec![1]);

    // Saved and opened: the points, the lock and the shape.
    let json = litor_build::project::to_json(w.model(), "bent", |p| c.designation(p).to_owned());
    assert!(json.contains("\"locked\""), "{json}");
    let (model, _) = litor_build::project::from_json(&json, |d| c.find(d), |p| c.size(p).extent()).expect("opens");
    assert_eq!(model.flexibles(), w.model().flexibles());
    let mut opened = Workspace::new();
    opened.load_model(c, model);
    let read = Shape::capture(opened.model(), c, id).unwrap();
    assert_eq!(read.control_points().len(), 2);
    assert!(read.control_points()[0].locked && !read.control_points()[1].locked);
    assert!(read.control_points()[1].at.distance(bent.inner[0].at) < 1e-3);
    // An LDraw file still has only its segments.
    let text = exported_with(&opened, c);
    assert!(!text.contains("LS0"), "{text}");
    assert_eq!(import_with(&text, c).model().flexibles()[0].members.len(), 9);

    // Undone: the added point and its lock go, then the drag's point.
    assert!(w.undo(c));
    assert_eq!(w.model().flexibles()[0].controls.len(), 3);
    assert!(w.undo(c));
    assert!(w.model().flexibles()[0].controls.is_empty(), "back to the bend before any point");
}

#[test]
fn a_point_dragged_is_one_undo() {
    let c = catalog();
    let mut w = import_with(LSYNTH, c);
    slack(&mut w, c);
    let before = members_now(&w);
    let record = w.model().flexibles()[0].clone();
    let depth = w.history().depth();
    let bent = move_a_point(&mut w, c, Vec3::new(3.0, -4.0, 0.0));
    assert_eq!(w.history().depth(), depth + 1);
    same_places(&members_now(&w), &bent.moves.iter().map(|(_, p)| p.transform()).collect::<Vec<_>>());
    assert!(w.undo(c));
    same_places(&members_now(&w), &before);
    assert_eq!(w.model().flexibles()[0], record);
    assert!(w.redo(c));
    assert_eq!(w.model().flexibles()[0].controls.len(), 3);
}
