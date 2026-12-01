//! Flexible parts in a model: an LSynth file and a plain run of segments
//! imported, picked as one, counted as one, moved and painted as one, saved
//! and exported as the lines they came from.
//!
//! No LDraw library is needed: the parts are a handful of boxes written
//! here under the library's own numbers, so this runs everywhere.

use std::collections::HashSet;
use std::path::PathBuf;

use litor_build::Workspace;
use litor_build::bom::{self, Origin, Scope};
use litor_io::{FlexNote, WriteOptions};
use litor_model::{Placement, PartInstanceId};
use litor_parts::Catalog;

const LSYNTH: &str = include_str!("../../litor_io/tests/fixtures/lsynth_hose.ldr");
const RUN: &str = include_str!("../../litor_io/tests/fixtures/segment_run.ldr");

/// A part file of one box, `lo` to `hi` in LDraw's own space.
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

/// The parts the fixtures use, as boxes, in a library of their own.
fn catalog() -> &'static Catalog {
    static CATALOG: std::sync::OnceLock<Catalog> = std::sync::OnceLock::new();
    CATALOG.get_or_init(|| {
        let root: PathBuf = std::env::temp_dir().join(format!("litor-flexible-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("parts")).unwrap();
        std::fs::create_dir_all(root.join("p")).unwrap();
        let segment = |d: &str| box_part(d, [-3.0, -3.0, -3.0], [3.0, 3.0, 3.0]);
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

fn import(text: &str) -> (Workspace, litor_build::import::Report) {
    let mut w = Workspace::new();
    let report = litor_build::import::into_workspace(&mut w, catalog(), &litor_io::from_ldr(text));
    (w, report)
}

fn exported(w: &Workspace) -> String {
    let exchange = litor_build::export::to_exchange(w.model(), catalog(), &[], "out");
    litor_io::to_ldr(&exchange, &WriteOptions { name: "out".into(), ..Default::default() })
}

/// From the line starting `first` to the next line `last`, both in.
fn block<'a>(text: &'a str, first: &str, last: &str) -> Vec<&'a str> {
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.iter().position(|l| l.starts_with(first)).unwrap_or_else(|| panic!("{first} in\n{text}"));
    let to = from + lines[from..].iter().position(|l| *l == last).expect("closed");
    lines[from..=to].to_vec()
}

fn hose(w: &Workspace) -> Vec<PartInstanceId> {
    w.model().flexibles()[0].members.clone()
}

#[test]
fn an_lsynth_file_comes_in_as_one_hose_one_band_and_a_hose_kept_unseen() {
    let (w, report) = import(LSYNTH);
    assert_eq!(report.missing(), 0, "a missing segment is the hose's, not a marker: {:?}", report.unknown_parts);
    assert_eq!(report.lifted_ldu, 0.0, "it stands on the plate as it is");
    let m = w.model();
    assert_eq!(m.flexibles().len(), 3);
    let [ribbed, band, pneumatic] = [&m.flexibles()[0], &m.flexibles()[1], &m.flexibles()[2]];
    assert_eq!(ribbed.members.len(), 10);
    assert_eq!(ribbed.controls.len(), 2, "its LS01 control points, kept for editing its shape");
    assert_eq!(ribbed.studs(), 3, "ten segments six LDU apart");
    assert_eq!((band.members.len(), band.holds.len()), (2, 2), "two pulleys held, two segments");
    assert!(pneumatic.members.is_empty());
    assert_eq!(pneumatic.absent, 2);
    assert_eq!(report.flexibles, 2);
    assert_eq!(report.flex_notes, vec![FlexNote::Absent { name: "TECHNIC_PNEUMATIC_HOSE".into(), segments: 2 }]);
    // The control points, where the file put them: the first at the hose's
    // first segment, 40 LDU up.
    let at = litor_build::flex::controls_now(m, ribbed);
    assert!((at[0].translation() - glam::Vec3::new(0.0, 40.0, 0.0)).length() < 1e-3, "{:?}", at[0]);
}

#[test]
fn one_segment_picks_the_whole_hose() {
    let (w, _) = import(LSYNTH);
    let segments = hose(&w);
    let mut picked = w.model().whole(&[segments[4]]);
    picked.sort();
    let mut all = segments.clone();
    all.sort();
    assert_eq!(picked, all);
    let brick = w.model().iter().find(|i| w.model().flexible_of(i.id).is_none()).unwrap().id;
    assert_eq!(w.model().whole(&[brick]), vec![brick]);
}

#[test]
fn the_parts_list_and_the_count_take_a_hose_as_one() {
    let (w, _) = import(LSYNTH);
    let list = bom::bom(w.model(), catalog(), &[], Scope::All, &[], None).unwrap();
    let flex: Vec<_> = list.lines.iter().filter(|l| l.origin == Origin::Flexible).collect();
    assert_eq!(flex.len(), 3, "{:#?}", list.lines);
    let ribbed = flex.iter().find(|l| l.part == "Technic ribbed hose").expect("named for what it is");
    assert_eq!((ribbed.qty, ribbed.color), (1, 0));
    assert_eq!(ribbed.description, "Technic ribbed hose, about 3L (10 segments)");
    let unseen = flex.iter().find(|l| l.part == "Technic pneumatic hose").expect("on the list though not drawn");
    assert_eq!(unseen.description, "Technic pneumatic hose (2 segments)");
    assert!(list.lines.iter().all(|l| !["79", "80", "ls11"].contains(&l.part.as_str())), "no segment line");
    assert_eq!(list.lines.iter().find(|l| l.part == "4185").map(|l| l.qty), Some(2), "the pulleys are parts");
    // Two bricks, two pulleys, a hose and a band — and the hose nothing of
    // the library has, on the list.
    assert_eq!(list.parts(), 7);
    let wanted = bom::to_bricklink_xml(&list, &Default::default());
    assert_eq!(wanted.left_out, 3, "no number to ask for");
    assert!(!wanted.xml.contains("hose"));

    let a = w.analyze(catalog());
    assert_eq!(a.part_count, 6, "what is in the model, a hose as one");
    let weighed: f32 = w.model().iter().map(|i| litor_build::analyze::effective_weight_g(w.model(), catalog(), i.part)).sum();
    assert!((a.total_weight_g - weighed).abs() < 1e-3, "every segment weighs in the whole");
    let members: HashSet<PartInstanceId> = w.model().flexibles().iter().flat_map(|f| f.members.clone()).collect();
    assert!(a.floating.iter().all(|id| !members.contains(id)), "no segment floats: {:?}", a.floating);
}

#[test]
fn a_manuals_parts_lists_count_a_hose_once() {
    use litor_build::instructions as ins;
    let (w, _) = import(LSYNTH);
    let m = w.model();
    let all = ins::parts_list(m, None);
    let hoses: Vec<_> = all.iter().filter(|l| l.hose.is_some()).collect();
    assert_eq!(hoses.len(), 2, "the ribbed hose and the band: {all:?}");
    assert!(hoses.iter().all(|l| l.count == 1));
    assert_eq!(all.iter().map(|l| l.count).sum::<usize>(), 6, "as the parts list counts: two bricks, two pulleys, two hoses");
    // The step that adds the hose adds one thing.
    let step = m.get(hose(&w)[0]).unwrap().step;
    let lines = ins::parts_list(m, Some(step));
    assert_eq!(lines.len(), 1);
    assert_eq!((lines[0].count, lines[0].hose), (1, Some(3)));
    // Its tile prints its length, as a manual prints a hose's; the band,
    // bought by its size, prints none.
    assert_eq!(lines[0].length(catalog()).map(|l| l.label()).as_deref(), Some("3"));
    let band = hoses.iter().find(|l| !l.by_length).expect("the band is not bought by length");
    assert_eq!(band.length(catalog()), None);
}

#[test]
fn a_hose_does_not_collide_with_itself() {
    let (w, _) = import(LSYNTH);
    let members: HashSet<PartInstanceId> = hose(&w).into_iter().collect();
    let found = w.collisions(catalog(), &Default::default());
    assert!(
        found.iter().all(|c| !(members.contains(&c.parts.0) && members.contains(&c.parts.1))),
        "{found:?}"
    );
    let mut inspector = litor_build::inspect::Inspector::new();
    inspector.update(catalog(), w.model());
    let found = inspector.collisions(catalog(), &Default::default());
    assert!(found.iter().all(|c| !(members.contains(&c.parts.0) && members.contains(&c.parts.1))), "{found:?}");
}

#[test]
fn an_lsynth_file_goes_back_out_as_it_came_to_the_byte() {
    let (w, _) = import(LSYNTH);
    let out = exported(&w);
    for (first, last) in [
        ("0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END"),
        ("0 SYNTH BEGIN RUBBER_BAND", "0 SYNTH END"),
        ("0 SYNTH BEGIN TECHNIC_PNEUMATIC_HOSE", "0 SYNTH END"),
    ] {
        assert_eq!(block(&out, first, last), block(LSYNTH, first, last), "{out}");
    }
}

#[test]
fn a_plain_run_goes_back_out_as_it_came_to_the_byte() {
    let (w, report) = import(RUN);
    assert_eq!(report.flexibles, 1);
    assert_eq!(report.flex_notes, vec![FlexNote::Lone { designation: "756".into(), count: 1 }]);
    let f = &w.model().flexibles()[0];
    assert_eq!((f.name.as_str(), f.members.len(), f.color), ("Flexible hose", 9, 15));
    let out = exported(&w);
    let (first, last) = ("1 15 50 -32 0 0 -1 0 1 0 0 0 0 1 755.dat", "1 15 88 -32 0 0 1 0 -1 0 0 0 0 1 755.dat");
    assert_eq!(block(&out, first, last), block(RUN, first, last), "{out}");
}

#[test]
fn moved_and_painted_whole_it_goes_out_moved_and_painted() {
    let (mut w, _) = import(LSYNTH);
    let segments = hose(&w);
    let moves: Vec<(PartInstanceId, Placement)> = segments
        .iter()
        .map(|id| {
            let t = w.model().get(*id).unwrap().transform().translated(glam::Vec3::new(20.0, 0.0, 0.0));
            (*id, Placement::Free(t))
        })
        .collect();
    w.transform_many(catalog(), &moves).expect("a hose moved whole does not run into itself");
    assert_eq!(w.paint_many(catalog(), &segments, 1), 10);
    let out = exported(&w);
    let hose = block(&out, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END");
    assert_eq!(hose[1], "0 SYNTH SHOW");
    assert!(hose[2].starts_with("1 16 20 -40 0 "), "the control point went with it: {}", hose[2]);
    assert!(hose[5].starts_with("1 1 20 -40 "), "a segment, blue, where it is now: {}", hose[5]);
    // Undone, it is back where the file had it, to the byte.
    w.undo(catalog());
    w.undo(catalog());
    let back = exported(&w);
    assert_eq!(block(&back, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END"), block(LSYNTH, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END"));
}

#[test]
fn one_segment_moved_turned_painted_or_deleted_takes_the_hose_with_it() {
    let (mut w, _) = import(LSYNTH);
    // About wholeness, not room: the band's stretched segments have boxes
    // far larger than they are, which a turned hose runs into.
    w.set_allow_overlap(true);
    let segments = hose(&w);
    let at = |w: &Workspace| -> Vec<glam::Vec3> { segments.iter().map(|s| w.model().get(*s).unwrap().origin()).collect() };
    let before = at(&w);
    w.move_part(catalog(), segments[3], litor_model::Pos::new(0, 8, 0)).expect("moves whole");
    assert!(at(&w).iter().zip(&before).all(|(a, b)| (*a - *b - glam::Vec3::new(0.0, 8.0, 0.0)).length() < 1e-3));
    let pivot = w.model().get(segments[0]).unwrap().origin();
    w.turn_part(catalog(), segments[0], litor_model::Orientation::IDENTITY.yaw_ccw()).expect("turns whole");
    let after = at(&w);
    let spacing = |p: &[glam::Vec3]| p.windows(2).map(|w| w[0].distance(w[1])).collect::<Vec<_>>();
    let (a, b) = (spacing(&after), spacing(&before));
    assert!(a.iter().zip(&b).all(|(x, y)| (x - y).abs() < 1e-3), "still in one piece: {a:?} vs {b:?}");
    assert!((after[0] - pivot).length() < 1e-3, "about the segment turned");
    w.paint_part(catalog(), segments[9], 2).unwrap();
    assert!(segments.iter().all(|s| w.model().get(*s).unwrap().color == 2));
    w.remove_part(catalog(), segments[5]).unwrap();
    assert!(segments.iter().all(|s| w.model().get(*s).is_none()));
    w.undo(catalog());
    assert!(segments.iter().all(|s| w.model().get(*s).is_some()), "one undo brings it all back");
}

#[test]
fn deleted_and_undone_it_is_one_hose_again() {
    let (mut w, _) = import(LSYNTH);
    let segments = hose(&w);
    assert_eq!(w.remove_parts(catalog(), &segments), 10);
    assert_eq!(w.model().live_flexibles().count(), 1, "only the band is left to see");
    assert!(!exported(&w).contains("TECHNIC_RIBBED_HOSE"));
    w.undo(catalog());
    assert_eq!(w.model().whole(&[segments[0]]).len(), 10);
}

#[test]
fn a_hose_saved_and_opened_is_the_same_hose() {
    let (w, _) = import(LSYNTH);
    let c = catalog();
    let json = litor_build::project::to_json(w.model(), "hoses", |p| c.designation(p).to_owned());
    assert!(json.contains("\"flexibles\""));
    let (model, _) = litor_build::project::from_json(&json, |d| c.find(d), |p| c.size(p).extent()).expect("opens");
    assert_eq!(model.flexibles(), w.model().flexibles());
    let mut opened = Workspace::new();
    opened.load_model(c, model);
    assert_eq!(
        block(&exported(&opened), "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END"),
        block(LSYNTH, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END")
    );
}

#[test]
fn a_copied_hose_is_one_hose_where_it_lands() {
    let (mut w, _) = import(LSYNTH);
    let clip = litor_build::clip::Clip::capture(w.model(), hose(&w));
    assert_eq!(clip.flexibles.len(), 1);
    let at = litor_build::clip::Landing {
        offset: glam::Vec3::new(0.0, 0.0, 200.0),
        step: w.model().first_step(),
        submodel: litor_model::SubmodelId::ROOT,
    };
    let made = w.paste(catalog(), &clip, at).expect("a hose's own segments are not in its way");
    assert_eq!(w.model().whole(&[made[3]]).len(), 10);
    assert_eq!(w.analyze(catalog()).part_count, 7, "one more hose");
}

#[test]
fn a_hose_sent_to_studio_comes_back_the_same_hose() {
    let (w, _) = import(LSYNTH);
    let c = catalog();
    let exchange = litor_build::export::to_exchange(w.model(), c, &[], "hoses");
    let options = litor_io::IoOptions { name: "hoses".into(), ..Default::default() };
    let back = litor_io::from_io(&litor_io::to_io(&exchange, &options).expect("writes")).expect("reads");
    let mut again = Workspace::new();
    let report = litor_build::import::into_workspace(&mut again, c, &back);
    assert_eq!(report.missing(), 0, "{:?}", report.unknown_parts);
    let shape = |w: &Workspace| -> Vec<_> {
        w.model()
            .flexibles()
            .iter()
            .map(|f| (f.name.clone(), f.color, f.members.len(), f.holds.len(), f.controls.len(), f.absent))
            .collect()
    };
    assert_eq!(shape(&again), shape(&w));
    // And its lines go out again as the file had them, to the byte.
    let text = exported(&again);
    for (first, last) in [
        ("0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END"),
        ("0 SYNTH BEGIN RUBBER_BAND", "0 SYNTH END"),
        ("0 SYNTH BEGIN TECHNIC_PNEUMATIC_HOSE", "0 SYNTH END"),
    ] {
        assert_eq!(block(&text, first, last), block(LSYNTH, first, last), "{text}");
    }
}
