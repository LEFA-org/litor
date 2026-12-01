//! The shipped sample's manual with its new parts lifted out, through the
//! app as a person reaches it: one switch, then the checks, a page as the
//! canvas draws it and a PNG export. Skips itself without a GPU or a part
//! library.

mod support;

use litor_build::instructions::{BlockKind, Severity, Template};
use litor_desktop::app::Tab;
use litor_desktop::app::command::Command;
use litor_desktop::ui::instructions::{BlockWhat, DocsAction, Picture};
use litor_desktop::ui::instructions_print::{ExportFormat, Quality};

#[test]
fn the_samples_manual_lifted_out_is_checked_drawn_and_exported() {
    let Some(mut harness) = support::app(egui::vec2(1400.0, 900.0)) else { return };
    let app = harness.state_mut();
    app.headless_load_sample();
    if app.headless_part_ids().len() < 1000 {
        // No library here: the sample fell back to its tower.
        return;
    }
    app.headless_command(Command::Mode(Tab::Instructions));
    app.headless_manual(DocsAction::Create(Template::Auto));
    let plain = app.headless_manual_findings();
    app.headless_manual_lift(true);
    let doc = app.headless_manual_doc().expect("a document is open");
    assert!(doc.styles.lift_new);

    // The one switch blocks nothing; what runs off a picture is worth a look.
    let started = std::time::Instant::now();
    let found = app.headless_manual_findings();
    let first = started.elapsed();
    let started = std::time::Instant::now();
    let again = app.headless_manual_findings();
    eprintln!("lift checks: {first:?} the first time, {:?} again", started.elapsed());
    assert_eq!(again, found, "kept, not found again, while nothing changes");
    assert!(found.iter().all(|f| f.severity != Severity::Blocking), "{found:?}");
    let leaving = found.iter().filter(|f| f.title.contains("lifted parts run off")).count();
    assert_eq!(found.len(), plain.len() + leaving, "the lift adds its own checks and nothing else");
    eprintln!("lifted throughout: {leaving} of the step blocks run off their pictures");

    // A step page drawn as the canvas draws it: arrows on its lifted steps.
    let page = doc
        .pages
        .iter()
        .position(|p| p.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Step { .. })).count() >= 2)
        .expect("a page with steps")
        + 4;
    let ctx = harness.ctx.clone();
    let sheet = harness.state_mut().headless_manual_sheet(page, &ctx).expect("the page");
    let mut arrows = 0;
    for block in &sheet.blocks {
        if let BlockWhat::Step { picture, arrows: a, .. } = &block.what {
            assert!(matches!(picture, Picture::Ready(..)), "the picture is drawn");
            for [from, to] in a {
                assert!(from.iter().chain(to).all(|v| v.is_finite()));
            }
            arrows += a.len();
        }
    }
    assert!(arrows > 0, "page {page}: no arrow on any lifted step");

    // And the pages print with them. LITOR_LIFT_KEEP=<folder> keeps six
    // pages from there to look at.
    let keep = std::env::var_os("LITOR_LIFT_KEEP");
    let dir = keep.clone().map_or_else(|| std::env::temp_dir().join(format!("litor-lift-{}", std::process::id())), std::path::PathBuf::from);
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
    std::fs::create_dir_all(&dir).unwrap();
    let app = harness.state_mut();
    let pages = if keep.is_some() { (page + 1, page + 6) } else { (page + 1, page + 1) };
    app.headless_manual_export(&dir.join("lifted"), ExportFormat::Png, Quality::Screen, Some(pages));
    let written = app.headless_manual_export_run().expect("the export runs");
    assert!(written.exists(), "{written:?}");
    if keep.is_none() {
        let _ = std::fs::remove_dir_all(&dir);
    }
}
