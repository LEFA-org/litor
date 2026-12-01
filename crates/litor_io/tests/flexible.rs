//! Flexible parts through the reader and the writer: an LSynth file and a
//! plain run of segments come in as one part each and go back out as the
//! lines they were, to the byte.

use litor_io::{Assemblies, FlexLine, FlexNote, WriteOptions, from_ldr, to_ldr};
use litor_model::FlexKind;

const LSYNTH: &str = include_str!("fixtures/lsynth_hose.ldr");
const RUN: &str = include_str!("fixtures/segment_run.ldr");

/// From the line starting `first` to the next line `last`, both in.
fn block<'a>(text: &'a str, first: &str, last: &str) -> Vec<&'a str> {
    let lines: Vec<&str> = text.lines().collect();
    let from = lines.iter().position(|l| l.starts_with(first)).unwrap_or_else(|| panic!("{first} in\n{text}"));
    let to = from + lines[from..].iter().position(|l| *l == last).expect("closed");
    lines[from..=to].to_vec()
}

#[test]
fn an_lsynth_block_is_one_part_with_its_segments_and_control_points() {
    let read = from_ldr(LSYNTH);
    assert!(read.skipped.is_empty(), "{:?}", read.skipped);
    assert!(read.flex_notes.is_empty(), "{:?}", read.flex_notes);
    assert_eq!(read.flexibles.len(), 3);

    let hose = &read.flexibles[0];
    assert_eq!((hose.name.as_str(), hose.kind, hose.synth, hose.color), ("TECHNIC_RIBBED_HOSE", FlexKind::Hose, true, 0));
    assert_eq!(hose.controls.len(), 2, "the two LS01 control points");
    let members: Vec<_> = read.parts.iter().filter(|p| p.flexible.is_some_and(|f| f.block == 0)).collect();
    assert_eq!(members.len(), 10);
    assert!(members.iter().all(|p| p.flexible.unwrap().member));
    assert!(read.parts.iter().all(|p| !p.designation.eq_ignore_ascii_case("LS01")), "a control point is no part");

    let band = &read.flexibles[1];
    assert_eq!(band.kind, FlexKind::Band);
    let pulleys: Vec<_> = read.parts.iter().filter(|p| p.flexible.is_some_and(|f| f.block == 1 && !f.member)).collect();
    assert_eq!(pulleys.len(), 2, "the pulleys stay parts, held by the band");
    assert!(pulleys.iter().all(|p| p.designation == "4185"));

    let pneumatic = &read.flexibles[2];
    assert_eq!(pneumatic.controls.len(), 2, "hidden behind `0 ` and read all the same");
    assert_eq!(pneumatic.color, 1);
    // Two bricks, ten hose segments, two pulleys and two band segments, two
    // pneumatic segments.
    assert_eq!(read.parts.len(), 18);
}

#[test]
fn an_lsynth_file_goes_back_out_as_it_came_to_the_byte() {
    let read = from_ldr(LSYNTH);
    for assemblies in [Assemblies::Flatten, Assemblies::Keep] {
        let written = to_ldr(&read, &WriteOptions { name: "lsynth_hose".into(), assemblies, steps: true });
        for (first, last) in [
            ("0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END"),
            ("0 SYNTH BEGIN RUBBER_BAND", "0 SYNTH END"),
            ("0 SYNTH BEGIN TECHNIC_PNEUMATIC_HOSE", "0 SYNTH END"),
        ] {
            assert_eq!(block(&written, first, last), block(LSYNTH, first, last), "{assemblies:?}\n{written}");
        }
        // And reads back as the same thing.
        let again = from_ldr(&written);
        assert_eq!(again.flexibles, read.flexibles, "{assemblies:?}");
        assert_eq!(again.parts.iter().filter(|p| p.flexible.is_some()).count(), 16);
    }
}

#[test]
fn a_moved_hose_takes_its_control_points_and_meta_lines_with_it() {
    let mut read = from_ldr(LSYNTH);
    for part in read.parts.iter_mut().filter(|p| p.flexible.is_some_and(|f| f.block == 0)) {
        part.transform[3][0] += 20.0;
    }
    let written = to_ldr(&read, &WriteOptions { name: "moved".into(), ..Default::default() });
    let hose = block(&written, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END");
    assert_eq!(hose.len(), block(LSYNTH, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END").len());
    assert_eq!(hose[1], "0 SYNTH SHOW");
    assert!(hose[2].starts_with("1 16 20 -40 0 ") && hose[2].ends_with("LS01.dat"), "{}", hose[2]);
    assert!(hose[5].starts_with("1 0 20 -40 0 "), "{}", hose[5]);
    // The band did not move and is still as it was.
    assert_eq!(block(&written, "0 SYNTH BEGIN RUBBER_BAND", "0 SYNTH END"), block(LSYNTH, "0 SYNTH BEGIN RUBBER_BAND", "0 SYNTH END"));
}

#[test]
fn a_deleted_segment_is_left_out_and_the_rest_stays() {
    let mut read = from_ldr(LSYNTH);
    let at = read.parts.iter().position(|p| p.flexible.is_some_and(|f| f.block == 0 && f.line == 6)).unwrap();
    read.parts.remove(at);
    let written = to_ldr(&read, &WriteOptions { name: "cut".into(), ..Default::default() });
    let hose = block(&written, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END");
    assert_eq!(hose.len() + 1, block(LSYNTH, "0 SYNTH BEGIN TECHNIC_RIBBED_HOSE", "0 SYNTH END").len());
}

#[test]
fn a_run_of_segments_is_one_hose_and_a_lone_segment_is_not() {
    let read = from_ldr(RUN);
    assert_eq!(read.flexibles.len(), 1, "{:?}", read.flexibles);
    let hose = &read.flexibles[0];
    assert_eq!((hose.name.as_str(), hose.kind, hose.synth, hose.color), ("Flexible hose", FlexKind::Hose, false, 15));
    assert_eq!(hose.lines.len(), 9);
    assert!(hose.lines.iter().all(|l| matches!(l, FlexLine::Part(_))));
    let tagged = read.parts.iter().filter(|p| p.flexible.is_some()).count();
    assert_eq!(tagged, 9);
    assert!(read.parts.last().unwrap().flexible.is_none(), "one 756 alone is a part on its own");
    assert_eq!(read.flex_notes, vec![FlexNote::Lone { designation: "756".into(), count: 1 }]);

    let written = to_ldr(&read, &WriteOptions { name: "segment_run".into(), ..Default::default() });
    let first = "1 15 50 -32 0 0 -1 0 1 0 0 0 0 1 755.dat";
    assert_eq!(block(&written, first, "1 15 88 -32 0 0 1 0 -1 0 0 0 0 1 755.dat"), block(RUN, first, "1 15 88 -32 0 0 1 0 -1 0 0 0 0 1 755.dat"));
    assert_eq!(from_ldr(&written).flexibles, read.flexibles);
}

#[test]
fn a_submodel_placed_twice_has_a_hose_for_each_placement() {
    let text = "\
0 FILE main.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 arm.ldr
1 16 100 0 0 1 0 0 0 1 0 0 0 1 arm.ldr
0 FILE arm.ldr
1 0 0 0 0 1 0 0 0 1 0 0 0 1 80.dat
1 0 0 0 -6 1 0 0 0 1 0 0 0 1 80.dat
1 0 0 0 -12 1 0 0 0 1 0 0 0 1 80.dat";
    let read = from_ldr(text);
    assert_eq!(read.flexibles.len(), 2);
    assert_eq!(read.flexibles[0].name, "Ribbed hose");
    for block in 0..2 {
        let mut at: Vec<f32> =
            read.parts.iter().filter(|p| p.flexible.is_some_and(|f| f.block == block)).map(|p| p.transform[3][0]).collect();
        at.dedup();
        assert_eq!(at, vec![block as f32 * 100.0], "each placement's own three");
    }
    // In the model's frame: the second one's lines are where its parts are.
    let FlexLine::Part(line) = &read.flexibles[1].lines[0] else { panic!() };
    assert!(line.starts_with("1 0 100 0 0 "), "{line}");
}

#[test]
fn an_lsynth_block_never_closed_is_said_and_its_parts_come_in_one_by_one() {
    let text = "\
0 SYNTH BEGIN TECHNIC_RIBBED_HOSE 0
0 SYNTH SYNTHESIZED BEGIN
1 0 0 0 0 1 0 0 0 1 0 0 0 1 80.dat
0 STEP
1 0 0 0 -6 1 0 0 0 1 0 0 0 1 80.dat";
    let read = from_ldr(text);
    assert!(read.flexibles.is_empty());
    assert_eq!(read.parts.len(), 2);
    assert!(read.parts.iter().all(|p| p.flexible.is_none()));
    assert!(read.flex_notes.contains(&FlexNote::Unclosed { name: "TECHNIC_RIBBED_HOSE".into() }), "{:?}", read.flex_notes);
}

#[test]
fn an_ldcad_shape_is_one_part_and_says_its_path_stays_behind() {
    let text = "\
0 FILE main.ldr
1 16 0 0 0 1 0 0 0 1 0 0 0 1 hose.ldr
0 FILE hose.ldr
0 Hose
0 !LDCAD GENERATED [generator=LDCad 1.6]
0 !LDCAD PATH_POINT [type=bezier] [posOri=0 0 0 1 0 0 0 1 0 0 0 1]
0 !LDCAD PATH_LENGTH [lenTarget=170] [partName=73590b.dat] [partDescr=Hose Flexible  8.5L with Tabs]
1 15 0 0 0 1 0 0 0 1 0 0 0 1 755.dat
1 15 0 0 -4 1 0 0 0 1 0 0 0 1 756.dat
1 15 0 0 -8 1 0 0 0 1 0 0 0 1 756.dat";
    let read = from_ldr(text);
    assert_eq!(read.flexibles.len(), 1, "one shape, not a run inside it as well");
    assert_eq!(read.flexibles[0].name, "hose");
    assert_eq!(read.flexibles[0].element.as_deref(), Some("73590b"));
    assert_eq!(read.parts.iter().filter(|p| p.flexible.is_some()).count(), 3);
    assert_eq!(read.flex_notes, vec![FlexNote::Shape { name: "hose".into() }]);
}
