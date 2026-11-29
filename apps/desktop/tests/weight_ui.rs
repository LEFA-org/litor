//! A part's weight, typed in the inspector and felt in the analysis.
//!
//! The Weight row is a free function over plain data (`ui/inspector.rs`);
//! here it is driven against a real workspace, so what the field sends is
//! what the model records and what the total then says.

use egui_kittest::Harness;
use egui_kittest::kittest::Queryable;
use litor_build::Workspace;
use litor_desktop::settings::Weight;
use litor_desktop::ui::inspector::{self as dock, WeightAction, WeightDraft, WeightProblem, WeightRow};
use litor_model::{Orientation, PartId, Pos, StepId};
use litor_parts::Catalog;

fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}

/// Two of one brick, the second selected, and the field's draft.
struct Bench {
    catalog: Catalog,
    workspace: Workspace,
    part: PartId,
    draft: WeightDraft,
    unit: Weight,
}

impl Bench {
    fn new(unit: Weight) -> Self {
        let catalog = Catalog::new();
        let part = catalog.find("3001").expect("the built-in catalog has a 2 x 4 brick");
        let mut workspace = Workspace::new();
        for y in [0, 3] {
            workspace
                .add_part(&catalog, part, 4, Pos::from_cells(0, y, 0), Orientation::IDENTITY, StepId::FIRST)
                .expect("room for it");
        }
        Self { catalog, workspace, part, draft: WeightDraft::default(), unit }
    }

    /// What the inspector hands the row: the model's figure over the catalog's.
    fn row(&self) -> WeightRow {
        let def = self.catalog.part(self.part);
        let set = self.workspace.model().weight_override(self.part);
        WeightRow {
            grams: set.unwrap_or(def.weight_g),
            catalog_g: def.weight_g,
            grade: def.weight_grade.label().to_owned(),
            set: set.is_some(),
            unit: self.unit,
        }
    }

    fn total(&self) -> f32 {
        self.workspace.analyze(&self.catalog).total_weight_g
    }
}

fn harness(unit: Weight) -> Harness<'static, Bench> {
    let mut harness = themed().with_size(egui::vec2(260.0, 200.0)).build_ui_state(
        |ui, bench: &mut Bench| {
            let row = bench.row();
            if let Some(action) = dock::weight_row(ui, &mut bench.draft, bench.part, &row) {
                let grams = match action {
                    WeightAction::Set(g) => Some(g),
                    WeightAction::Reset => None,
                };
                bench.workspace.set_part_weight(bench.part, grams).expect("the row only sends weights");
            }
            ui.label(format!("Total {}", dock::weight_text(bench.total(), bench.unit)));
        },
        Bench::new(unit),
    );
    harness.run();
    harness
}

/// Empty the field and type `text` into it, then press Enter.
fn type_weight(harness: &mut Harness<'_, Bench>, text: &str) {
    for _ in 0..12 {
        harness.key_press(egui::Key::Backspace);
    }
    harness.get_by_label("Part weight").type_text(text);
    harness.run();
    harness.key_press(egui::Key::Enter);
    harness.run();
}

#[test]
fn a_weight_typed_for_a_part_changes_the_total_and_resets_to_the_catalog() {
    let mut harness = harness(Weight::Gram);
    let catalog_total = harness.state().total();
    assert!((catalog_total - 4.6).abs() < 1e-3, "two bricks at the catalog's 2.3 g: {catalog_total}");
    assert!(harness.query_by_label("2.30 g · Curated").is_some(), "the catalog's figure and grade");
    assert!(harness.query_by_label("Total 4.60 g").is_some());
    assert!(harness.query_by_label("Reset to catalog").is_none(), "nothing to reset yet");

    // The pencil opens a field holding what it weighs now.
    harness.get_by_label("Edit weight").click();
    harness.run();
    assert!(harness.query_by_label("Part weight").is_some(), "the field is open");

    // Zero is refused in place, and nothing changes.
    type_weight(&mut harness, "0");
    assert!(harness.query_by_label(WeightProblem::NotPositive.note()).is_some(), "an inline note says why");
    assert_eq!(harness.state().workspace.model().weight_override(harness.state().part), None);
    assert!(harness.query_by_label("Total 4.60 g").is_some());

    // A real weight is kept, for every one of the part.
    type_weight(&mut harness, "5");
    assert_eq!(harness.state().workspace.model().weight_override(harness.state().part), Some(5.0));
    assert!(harness.query_by_label("Total 10.00 g").is_some(), "both bricks weigh what was typed");
    assert!(harness.query_by_label("5.00 g · Set by you").is_some(), "it says who set it");
    assert!(harness.query_by_label("Catalog 2.30 g · Curated").is_some(), "the catalog's figure as a hint");
    assert!(harness.query_by_label("Part weight").is_none(), "the field closed");

    // And back.
    harness.get_by_label("Reset to catalog").click();
    harness.run();
    assert_eq!(harness.state().workspace.model().weight_override(harness.state().part), None);
    assert!(harness.query_by_label("Total 4.60 g").is_some());
    assert!(harness.query_by_label("2.30 g · Curated").is_some());

    // Each of those was one undo.
    let bench = harness.state_mut();
    assert!(bench.workspace.undo(&bench.catalog));
    assert_eq!(bench.workspace.model().weight_override(bench.part), Some(5.0));
    assert!(bench.workspace.undo(&bench.catalog));
    assert_eq!(bench.workspace.model().weight_override(bench.part), None);
}

#[test]
fn escape_leaves_the_weight_as_it_was() {
    let mut harness = harness(Weight::Gram);
    harness.get_by_label("Edit weight").click();
    harness.run();
    harness.get_by_label("Part weight").type_text("9");
    harness.run();
    harness.key_press(egui::Key::Escape);
    harness.run();
    assert_eq!(harness.state().workspace.model().weight_override(harness.state().part), None);
    assert!(harness.query_by_label("Part weight").is_none());
}

#[test]
fn kilograms_are_typed_as_kilograms() {
    let mut harness = harness(Weight::Kilogram);
    assert!(harness.query_by_label("0.0023 kg · Curated").is_some());
    harness.get_by_label("Edit weight").click();
    harness.run();
    type_weight(&mut harness, "0.004");
    let set = harness.state().workspace.model().weight_override(harness.state().part).expect("set");
    assert!((set - 4.0).abs() < 1e-4, "0.004 kg is 4 g: {set}");
}

#[test]
fn a_typed_weight_is_validated() {
    use WeightProblem::*;
    let g = Weight::Gram;
    assert_eq!(dock::parse_weight("2.5", g), Ok(2.5));
    assert_eq!(dock::parse_weight(" 2,5 ", g), Ok(2.5), "a comma is a decimal point");
    assert_eq!(dock::parse_weight("2.5 g", g), Ok(2.5));
    assert_eq!(dock::parse_weight("0.0025 kg", g), Ok(2.5), "a unit typed wins");
    assert_eq!(dock::parse_weight("0.0025", Weight::Kilogram), Ok(2.5));
    assert_eq!(dock::parse_weight("0", g), Err(NotPositive));
    assert_eq!(dock::parse_weight("-1", g), Err(NotPositive));
    assert_eq!(dock::parse_weight("inf", g), Err(NotPositive));
    assert_eq!(dock::parse_weight("1e40", g), Err(NotPositive), "too large to hold");
    assert_eq!(dock::parse_weight("NaN", g), Err(NotANumber));
    assert_eq!(dock::parse_weight("", g), Err(NotANumber));
    assert_eq!(dock::parse_weight("heavy", g), Err(NotANumber));
}
