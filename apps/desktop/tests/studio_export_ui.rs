//! Export › Studio file (.io), in the whole app: the sample written as a
//! Studio file, read back by Litor's own reader as the same model, and the
//! folder it went to remembered for the next one.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter. It needs no LDraw library:
//! without one the sample is the tower, and the file is written the same way.

mod support;

use std::io::Read;

use egui_kittest::kittest::Queryable;
use litor_build::bom::Scope;
use litor_desktop::ui::export::{Kind, Progress};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

#[test]
fn the_sample_goes_out_as_a_studio_file_and_comes_back_the_same() {
    let Some(mut harness) = support::app(SIZE) else { return };
    harness.state_mut().headless_load_sample();
    harness.run_steps(2);
    let dir = std::env::temp_dir().join(format!("litor-studio-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("Studio files").join("Sample.io");

    harness.state_mut().headless_export_center(Kind::Studio, Scope::All, &path);
    harness.run_steps(2);
    for label in ["For opening in Studio. Saved as a current Studio file.", "Includes", "Sample.io"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is missing");
    }
    let done = harness.state_mut().headless_export_now();
    assert!(matches!(done, Progress::Done { .. }), "{done:?}");

    let bytes = std::fs::read(&path).expect("written");
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&bytes)).expect("a ZIP");
    let names: Vec<String> = archive.file_names().map(str::to_owned).collect();
    for name in ["model.ldr", "errorPartList.err", ".info"] {
        assert!(names.iter().any(|n| n == name), "{name} in {names:?}");
    }
    for i in 0..archive.len() {
        assert!(!archive.by_index(i).unwrap().encrypted(), "plain");
    }
    let mut info = String::new();
    archive.by_name(".info").unwrap().read_to_string(&mut info).unwrap();

    let back = litor_io::from_io(&bytes).expect("Litor reads its own Studio file");
    assert_eq!(back.source, "model.ldr");
    let placed = harness.state().headless_workspace().model().len();
    assert_eq!(back.parts.len(), placed, "every part");
    assert!(info.contains(&format!("\"total_parts\":{placed}")), "{info}");

    // The next Studio file starts in that folder, whatever the kind before.
    let elsewhere = dir.join("elsewhere").join("Other.ldr");
    harness.state_mut().headless_export_center(Kind::Ldr, Scope::All, &elsewhere);
    harness.run_steps(2);
    harness.get_by_label("Studio file (.io)").click();
    harness.run_steps(2);
    let (kind, now) = harness.state().headless_export_target();
    assert_eq!(kind, Kind::Studio);
    assert_eq!(std::path::PathBuf::from(now), dir.join("Studio files").join("Other.io"));
    let _ = std::fs::remove_dir_all(&dir);
}
