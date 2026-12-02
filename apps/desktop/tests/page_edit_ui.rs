//! A page arranged by hand, on paper of another size, through the app as a
//! person reaches it: the sample's manual, a page given a colour and a moved
//! number, the paper changed to a custom sheet, a PNG at the dots per inch
//! asked for, and Undo. Skips itself without a GPU or a part library.

mod support;

use egui_kittest::kittest::{NodeT, Queryable};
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

/// A page's pixels, row by row.
fn read_rgba(path: &std::path::Path) -> ((u32, u32), Vec<u8>) {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).expect("the page was written")));
    let mut reader = decoder.read_info().expect("a PNG");
    let mut buffer = vec![0; reader.output_buffer_size().expect("a size")];
    let info = reader.next_frame(&mut buffer).expect("its pixels");
    ((info.width, info.height), buffer)
}

/// Whether every pixel of a rectangle of the page, in mm at `dpi`, is the colour given.
fn is_all(png: &((u32, u32), Vec<u8>), rect: RectMm, dpi: f32, colour: [u8; 3]) -> bool {
    let ((w, h), pixels) = png;
    let px = |mm: f32| (mm / 25.4 * dpi).round() as i64;
    let (x0, y0) = (px(rect.x).max(0), px(rect.y).max(0));
    let (x1, y1) = (px(rect.x + rect.w).min(i64::from(*w)), px(rect.y + rect.h).min(i64::from(*h)));
    assert!(x1 > x0 && y1 > y0, "{rect:?} is on the page");
    (y0..y1).all(|y| {
        (x0..x1).all(|x| {
            let at = ((y as usize) * (*w as usize) + x as usize) * 4;
            pixels[at..at + 3].iter().zip(colour).all(|(a, b)| a.abs_diff(b) <= 2)
        })
    })
}

#[test]
fn a_step_left_off_its_picture_number_and_a_part_is_left_off_the_export_and_comes_back_with_automatic() {
    use litor_build::instructions::layout::step_layout;
    use litor_desktop::ui::instructions::{BarAction, Mode};

    let Some(mut harness) = support::app(egui::vec2(1400.0, 900.0)) else { return };
    let app = harness.state_mut();
    app.headless_load_sample();
    if app.headless_part_ids().len() < 1000 {
        // No library here: the sample fell back to its tower.
        return;
    }
    app.headless_command(Command::Mode(Tab::Instructions));
    app.headless_manual(DocsAction::Create(Template::TwoPerPage));
    app.headless_manual_bar(BarAction::Mode(Mode::Pages));
    let doc = app.headless_manual_doc().expect("a document is open");
    let index = doc
        .pages
        .iter()
        .position(|p| p.blocks.iter().filter(|b| matches!(b.kind, BlockKind::Step { .. })).count() >= 2)
        .expect("a page with two steps")
        + 4;
    let page = doc.pages[index].id;
    let at = doc.pages[index].blocks.iter().position(|b| matches!(b.kind, BlockKind::Step { .. })).expect("a step block");
    let block = doc.pages[index].blocks[at].id;
    let tint = [222, 236, 250];
    // The rectangles of the step block's pieces, as the layout puts them.
    let mut laid = None;
    app.headless_manual_edit(|doc, model| {
        doc.set_page_background(page, Some(tint));
        let b = doc.page(page).and_then(|p| p.block(block)).expect("the block").clone();
        let step = b.kind.step().expect("a step");
        let number = doc.numbers(model).main[&step];
        let tiles = doc.block_tiles(model, step, &b.style).len();
        laid = Some(step_layout(b.rect, &b.style, number, tiles));
    });
    let laid = laid.expect("laid out");
    let (number, parts, picture) = (laid.number.expect("a number"), laid.callout.expect("a parts box"), laid.picture);

    let dir = std::env::temp_dir().join(format!("litor-page-hide-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let shown = index + 1;
    let dpi = 100.0;
    let export = |harness: &mut egui_kittest::Harness<'_, litor_desktop::app::LitorApp>, name: &str| {
        let app = harness.state_mut();
        app.headless_manual_export_dpi(&dir.join(name), ExportFormat::Png, dpi as u32, Some((shown, shown)));
        let written = app.headless_manual_export_run().expect("the export runs");
        let read = read_rgba(&written.join(format!("page-{shown:03}.png")));
        // The export's dialog is still up and takes the clicks: close it.
        harness.state_mut().headless_manual_export_close();
        harness.run_steps(4);
        read
    };
    // The glyph of the number is inside its box's first digit; the picture's
    // middle is clear of the number and the box.
    let digit = RectMm::new(number.x + 1.5, number.y + 3.0, 5.0, number.h - 6.0);
    let middle = RectMm::new(picture.x + picture.w * 0.4, picture.y + picture.h * 0.6, picture.w * 0.2, picture.h * 0.2);
    let inside_box = RectMm::new(parts.x + 1.0, parts.y + 1.0, parts.w - 2.0, parts.h - 2.0);

    // Through the right dock, as a person does it: select the block, untick the boxes.
    let whole = export(&mut harness, "whole");
    assert!(!is_all(&whole, digit, dpi, tint), "the number is printed");
    assert!(!is_all(&whole, middle, dpi, tint), "the picture is printed");
    assert!(!is_all(&whole, inside_box, dpi, tint), "so is the parts box");
    harness.state_mut().headless_manual_pick(index, Some(at));
    harness.run_steps(8);
    let tick = |harness: &mut egui_kittest::Harness<'_, litor_desktop::app::LitorApp>, label: &str| {
        harness.get_by_label(label).hover();
        harness.run_steps(3);
        harness.get_by_label(label).click();
        harness.run_steps(8);
    };
    let style_now = |harness: &egui_kittest::Harness<'_, litor_desktop::app::LitorApp>| {
        let doc = harness.state().headless_manual_doc().expect("open");
        doc.page(page).and_then(|p| p.block(block)).expect("the block").style.clone()
    };
    for label in ["Show step number", "Show step picture", "Show new parts"] {
        tick(&mut harness, label);
    }
    let style = style_now(&harness);
    assert!(!style.show_number && style.hide_picture && !style.show_parts, "{style:?}");
    let left_off = export(&mut harness, "left-off");
    assert!(is_all(&left_off, digit, dpi, tint), "the number is not in the export");
    assert!(is_all(&left_off, middle, dpi, tint), "nor is the picture");
    assert!(is_all(&left_off, inside_box, dpi, tint), "nor is the parts box");

    // The box back, with one part out of it: the box changes, the rest stays off.
    harness.state_mut().headless_manual_pick(index, Some(at));
    harness.run_steps(8);
    tick(&mut harness, "Show new parts");
    let box_only = export(&mut harness, "box-only");
    assert!(is_all(&box_only, middle, dpi, tint), "the picture is still off");
    assert_ne!(box_only.1, left_off.1, "the box is back");
    let step = doc.page(page).and_then(|p| p.block(block)).and_then(|b| b.kind.step()).expect("a step");
    let mut line = None;
    harness.state_mut().headless_manual_edit(|doc, model| {
        let l = doc.step_tiles(model, step).lines[0];
        line = Some(l);
        doc.set_tile_hidden(model, block, l.part, l.color, true);
    });
    assert!(!style_now(&harness).hidden_parts.is_empty(), "{line:?}");
    let one_out = export(&mut harness, "one-out");
    assert_ne!(one_out.1, box_only.1, "a part left out of the box is not in the export");

    // Back to automatic: everything shown again, in one step.
    harness.state_mut().headless_manual_pick(index, Some(at));
    harness.run_steps(8);
    tick(&mut harness, "Back to automatic");
    assert_eq!(style_now(&harness), litor_build::instructions::BlockStyle::default(), "back to automatic shows it all again");
    let back = export(&mut harness, "back");
    assert_eq!(back.1, whole.1, "the page is as it was before anything was left off");

    // Undo puts the hiding back, once.
    harness.state_mut().headless_command(Command::Undo);
    let doc = harness.state_mut().headless_manual_doc().expect("open");
    let style = doc.page(page).and_then(|p| p.block(block)).expect("the block").style.clone();
    assert!(style.hide_picture && !style.show_number && !style.hidden_parts.is_empty(), "undone: {style:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_piece_clicked_on_the_page_is_the_piece_in_hand_and_esc_goes_back_to_its_block() {
    use litor_desktop::ui::instructions::{BarAction, Mode};

    let Some(mut harness) = support::app(egui::vec2(1400.0, 900.0)) else { return };
    let app = harness.state_mut();
    app.headless_load_sample();
    if app.headless_part_ids().len() < 1000 {
        return;
    }
    app.headless_command(Command::Mode(Tab::Instructions));
    app.headless_manual(DocsAction::Create(Template::OnePerPage));
    app.headless_manual_bar(BarAction::Mode(Mode::Pages));
    let doc = app.headless_manual_doc().expect("a document is open");
    let index = doc.pages.iter().position(|p| p.blocks.iter().any(|b| matches!(b.kind, BlockKind::Step { .. }))).expect("a step page");
    let at = doc.pages[index].blocks.iter().position(|b| matches!(b.kind, BlockKind::Step { .. })).expect("a step block");
    let block = doc.pages[index].blocks[at].id;
    app.headless_manual_pick(index, Some(at));
    harness.run_steps(8);
    assert_eq!(harness.state().headless_manual_selection(), (Some(block), None), "the block as a whole");

    harness.get_by_label("Step number").click();
    harness.run_steps(8);
    assert_eq!(harness.state().headless_manual_selection(), (Some(block), Some(Piece::Number)));
    // (The dock has a "Parts box" heading of its own, so the picture is the second piece.)
    harness.get_by_label("Step picture").click();
    harness.run_steps(8);
    assert_eq!(harness.state().headless_manual_selection(), (Some(block), Some(Piece::Picture)));
    harness.key_press(egui::Key::Escape);
    harness.run_steps(8);
    assert_eq!(harness.state().headless_manual_selection(), (Some(block), None), "Esc goes back to the block");
    harness.key_press(egui::Key::Escape);
    harness.run_steps(8);
    assert_eq!(harness.state().headless_manual_selection().0, None, "and the next lets go of it");
}
