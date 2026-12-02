//! A page arranged by hand, on paper of another size, through the app as a
//! person reaches it: the sample's manual, a page given a colour and a moved
//! number, the paper changed to a custom sheet, a PNG at the dots per inch
//! asked for, and Undo. Skips itself without a GPU or a part library.

mod support;

use litor_build::instructions::{
    BlockKind, CustomSheet, Margins, PageOrientation, PagePreset, PageSize, Piece, RectMm, SizeUnit, Template,
};
use litor_desktop::app::Tab;
use litor_desktop::app::command::Command;
use litor_desktop::ui::instructions::{BarAction, DocsAction};
use litor_desktop::ui::instructions_print::ExportFormat;

/// A PNG's size and the dots per inch it says it was drawn at, and one pixel.
fn read_png(path: &std::path::Path, at: (u32, u32)) -> ((u32, u32), Option<u32>, [u8; 4]) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).expect("the page was written")));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buffer = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut buffer).expect("its pixels");
    let dpi = reader.info().pixel_dims.map(|d| (f64::from(d.xppu) * 25.4 / 1000.0).round() as u32);
    let at = ((at.1 * info.width + at.0) * 4) as usize;
    ((info.width, info.height), dpi, [buffer[at], buffer[at + 1], buffer[at + 2], buffer[at + 3]])
}

#[test]
fn a_hand_arranged_page_on_a_custom_sheet_is_exported_as_arranged_at_the_dpi_asked() {
    let Some(mut harness) = support::app(egui::vec2(1400.0, 900.0)) else { return };
    let app = harness.state_mut();
    app.headless_load_sample();
    if app.headless_part_ids().len() < 1000 {
        // No library here: the sample fell back to its tower.
        return;
    }
    app.headless_command(Command::Mode(Tab::Instructions));
    app.headless_manual(DocsAction::Create(Template::TwoPerPage));
    let doc = app.headless_manual_doc().expect("a document is open");
    let index = doc
        .pages
        .iter()
        .position(|p| p.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Step { .. })).count() >= 2)
        .expect("a page with two steps")
        + 4;
    let (_, block, first) = {
        let p = &doc.pages[index];
        let b = p.blocks.iter().find(|b| matches!(b.kind, BlockKind::Step { .. })).expect("a step block");
        (p.id, b.id, p.steps().next().expect("a step"))
    };
    let tint = [222, 236, 250];

    // Paper first: a custom sheet, 200 x 150 mm, with a margin on each side.
    let mut preset = PagePreset { size: PageSize::Custom, orientation: PageOrientation::Landscape, ..PagePreset::default() };
    preset.custom = CustomSheet { width_mm: 200.0, height_mm: 150.0, unit: SizeUnit::Mm };
    preset.set_margins(Margins { top: 8.0, right: 10.0, bottom: 12.0, left: 14.0 });
    app.headless_manual_bar(BarAction::Preset(preset));
    let doc = app.headless_manual_doc().expect("still open");
    assert_eq!(doc.preset.dimensions_mm(), (200.0, 150.0));
    let page_now = doc.page_of_step(first).expect("the step is still on a page");
    let (page, block) = {
        let p = &doc.pages[page_now];
        (p.id, p.blocks.iter().find(|b| b.kind == BlockKind::Step { step: first }).map_or(block, |b| b.id))
    };
    let _ = page;

    // Then the page by hand: its colour, the number moved to the block's foot.
    app.headless_manual_edit(|doc, _| {
        doc.set_page_background(page, Some(tint));
        let rect = doc.page(page).and_then(|p| p.block(block)).map(|b| b.rect).expect("the block");
        doc.set_piece(block, Piece::Number, Some(RectMm::new(rect.x + 4.0, rect.y + rect.h - 16.0, 12.0, 12.0)));
        doc.set_snap_grid(Some(5.0));
    });
    let dir = std::env::temp_dir().join(format!("litor-page-edit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let shown = page_now + 1;
    app.headless_manual_export_dpi(&dir.join("by-hand"), ExportFormat::Png, 100, Some((shown, shown)));
    let written = app.headless_manual_export_run().expect("the export runs");
    let png = written.join(format!("page-{shown:03}.png"));
    // 200 mm and 150 mm at 100 dpi, saying so, and the paper is the colour chosen.
    let (size, dpi, corner) = read_png(&png, (6, 6));
    assert_eq!(size, (787, 591), "the page is its sheet's size at the dpi asked");
    assert_eq!(dpi, Some(100), "and says how fine it is");
    assert!(corner[..3].iter().zip(tint).all(|(a, b)| a.abs_diff(b) <= 2), "the paper is the page's colour: {corner:?}");
    let by_hand = std::fs::read(&png).unwrap();
    eprintln!("page {shown}: {size:?} at {dpi:?} dpi, paper {corner:?}");

    // The same page with its number back where the layout puts it prints
    // differently: the export reads what was arranged, not the template.
    let app = harness.state_mut();
    app.headless_manual_edit(|doc, _| {
        doc.clear_pieces(block);
    });
    app.headless_manual_export_dpi(&dir.join("auto"), ExportFormat::Png, 100, Some((shown, shown)));
    let written = app.headless_manual_export_run().expect("the export runs");
    let auto = std::fs::read(written.join(format!("page-{shown:03}.png"))).unwrap();
    assert_ne!(by_hand, auto, "a moved number is printed where it was moved to");

    // A finer dpi is a bigger page of the same paper.
    app.headless_manual_export_dpi(&dir.join("fine"), ExportFormat::Png, 200, Some((shown, shown)));
    let written = app.headless_manual_export_run().expect("the export runs");
    let (size, dpi, _) = read_png(&written.join(format!("page-{shown:03}.png")), (0, 0));
    assert_eq!((size, dpi), ((1575, 1181), Some(200)));
    let _ = std::fs::remove_dir_all(&dir);

    // Every change was one undo: the paper goes back to A4.
    for _ in 0..3 {
        harness.state_mut().headless_command(Command::Undo);
    }
    let doc = harness.state_mut().headless_manual_doc().expect("open");
    assert_eq!(doc.preset.size, PageSize::A4, "{:?}", doc.preset);
    assert_eq!(doc.preset.margins, None);
    assert!(doc.pages.iter().all(|p| p.background.is_none()), "and the colour with it");
    assert_eq!(doc.snap_grid_mm, None);
}
