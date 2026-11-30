//! The part search in BUILD's Parts tab (LITOR-09-08): what the query was
//! read as, why each part is there, the ways out of a search that finds
//! nothing or too much, and "similar" on every result.
//!
//! The pieces are drawn from plain data and driven here on their own; the
//! last test drives the whole app, and skips itself where there is no GPU.

mod support;

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_desktop::ui::parts::{self, Lines, ReadAs, Tile};

fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}

#[test]
fn what_the_query_was_read_as_is_shown_back_chip_by_chip() {
    let chips = vec![
        ReadAs { text: "2 × 4".into(), warn: false },
        ReadAs { text: "Trans Dark Blue".into(), warn: false },
        ReadAs { text: "brick (typed brcik)".into(), warn: true },
    ];
    let mut harness = themed().with_size(egui::vec2(280.0, 200.0)).build_ui(move |ui| parts::read_as(ui, &chips));
    harness.run();
    for label in ["Read as", "2 × 4", "Trans Dark Blue", "brick (typed brcik)"] {
        assert!(harness.query_by_label(label).is_some(), "no {label:?}");
    }
}

#[test]
fn a_suggestion_is_a_button_that_says_which_was_taken() {
    let items = vec!["Without 'qwzx' (2,801)".to_owned(), "In Brick (1,246)".to_owned()];
    let mut harness = themed().with_size(egui::vec2(280.0, 200.0)).build_ui_state(
        move |ui, picked: &mut Option<usize>| {
            if let Some(i) = parts::suggestions(ui, &items) {
                *picked = Some(i);
            }
        },
        None,
    );
    harness.run();
    harness.get_by_label("In Brick (1,246)").click();
    harness.run();
    assert_eq!(*harness.state(), Some(1));
}

#[test]
fn a_tile_says_why_it_was_found_on_a_third_line() {
    let mut harness = themed().with_size(egui::vec2(256.0, 400.0)).build_ui(|ui| {
        let lines = Lines { name: true, number: true, reason: true };
        let out = parts::tile_grid_with(
            ui,
            "test.grid",
            2,
            lines,
            |i| Tile {
                name: ["Brick 2 x 4", "Brick 2 x 4 with Pins"][i].into(),
                number: ["3001", "6249"][i].into(),
                reason: Some("2 × 4 · brick".into()),
                ..Tile::default()
            },
            |_, _| {},
        );
        assert_eq!(out.visible.len(), 2);
    });
    harness.run();
    assert!(harness.query_by_label("Brick 2 x 4 3001 · 2 × 4 · brick").is_some(), "the reason is part of the tile's name");
    // Without the line the tile is as tall as before.
    let with = parts::GridMetrics::with_lines(256.0, Lines { name: true, number: true, reason: true });
    let without = parts::GridMetrics::at(256.0, true, true);
    assert!((with.tile.y - without.tile.y - parts::GridMetrics::LINE).abs() < 0.01);
}

#[test]
fn the_similar_list_has_a_way_back() {
    let mut harness = themed().with_size(egui::vec2(280.0, 120.0)).build_ui_state(
        |ui, back: &mut bool| {
            if parts::similar_heading(ui, "Like 3001 Brick 2 x 4") {
                *back = true;
            }
        },
        false,
    );
    harness.run();
    assert!(harness.query_by_label("Like 3001 Brick 2 x 4").is_some());
    harness.get_by_label("Back to the search").click();
    harness.run();
    assert!(*harness.state());
}

#[test]
fn a_search_in_the_app_reads_size_and_colour_and_offers_similar() {
    use litor_desktop::app::command::Command;
    use litor_desktop::app::Tab;
    let Some(mut harness) = support::app(egui::vec2(1280.0, 800.0)) else { return };
    harness.state_mut().headless_load_sample();
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_search_parts("red 2x4 brick");
    support::settle(&mut harness);

    // Read as a size and a colour, and the plain brick first, saying why.
    // A chip is a label: its text is its value, which is what kittest's
    // label query reads too.
    assert!(harness.query_by_label("2 × 4").is_some(), "no size chip");
    assert!(harness.query_all_by_label("Red").count() >= 2, "no colour chip beside the swatch");
    let all = support::widgets(&harness);
    let tile = all
        .iter()
        .filter(|w| w.label.contains(" 3001 · "))
        .min_by(|a, b| a.rect.top().total_cmp(&b.rect.top()))
        .unwrap_or_else(|| panic!("no 3001 tile: {:?}", all.iter().map(|w| &w.label).collect::<Vec<_>>()));
    assert!(tile.label.contains("2 × 4"), "{}", tile.label);
    let label = tile.label.clone();

    // Picking it takes the colour the search named.
    harness.get_by_label(&label).click();
    support::settle(&mut harness);
    assert_eq!(harness.state().headless_in_hand(), ("3001".to_owned(), 4));

    // Every result offers the parts like it.
    harness.get_by_label(&label).click_secondary();
    harness.run_steps(4);
    harness.get_by_label("Similar parts").click();
    support::settle(&mut harness);
    let all = support::widgets(&harness);
    let name = label.split(" 3001 · ").next().unwrap_or_default();
    assert!(harness.query_by_label(&format!("Like 3001 {name}")).is_some(), "no similar heading");
    assert!(all.iter().any(|w| w.label.contains(" connectors · shape ")), "similar parts say why");
    harness.get_by_label("Back to the search").click();
    support::settle(&mut harness);
    assert!(harness.query_by_label("2 × 4").is_some(), "back on the search");
}
