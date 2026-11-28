//! INSTRUCTIONS, driven rather than eyeballed: the documents page, the
//! document bar, the step outline, the step's and a block's properties, the
//! page list, the page itself, and Review changes.
//!
//! Every piece is a free function over plain data (`ui/instructions.rs`), so
//! none of this needs a model, a catalog or a GPU.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_build::instructions::{BlockId, BlockStyle, CalloutAt, DocumentId, PagePreset, PageId, RectMm, SectionId, Template};
use litor_desktop::ui::instructions::{
    self as view, Bar, BarAction, BlockAction, BlockProps, BlockView, BlockWhat, CanvasAction, DocCard, DocsAction,
    Documents, Mode, OutlineAction, OutlineFooter, OutlineSection, OutlineStep, PageGroup, PageThumb, Picture,
    ReviewAction, ReviewView, SheetView, StepProps, StepPropsAction,
};
use litor_model::StepId;

fn harness<State>(size: egui::Vec2, state: State, draw: impl FnMut(&mut egui::Ui, &mut State) + 'static) -> Harness<'static, State> {
    let mut harness = Harness::<State>::builder()
        .with_size(size)
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(draw, state);
    harness.run();
    harness
}

fn has(harness: &Harness<'_, impl Sized>, label: &str) -> bool {
    harness.query_all_by_label(label).next().is_some()
}

// -- the documents page (INS-04) -------------------------------------------------

fn card(id: u32, title: &str, stale: bool) -> DocCard {
    DocCard {
        id: DocumentId(id),
        title: title.into(),
        tag: "Draft".into(),
        meta: view::meta("English", 64, 14, None),
        stale: stale.then(|| view::stale_line(16, 14, 12)),
        cover: None,
        model: "Gao Icarus".into(),
    }
}

struct DocsState {
    cards: Vec<DocCard>,
    needs_steps: Option<usize>,
    asked: Option<DocsAction>,
}

fn documents(cards: Vec<DocCard>, needs_steps: Option<usize>) -> Harness<'static, DocsState> {
    harness(egui::vec2(1200.0, 800.0), DocsState { cards, needs_steps, asked: None }, |ui, s: &mut DocsState| {
        let page = Documents { model: "Gao Icarus", cards: &s.cards, needs_steps: s.needs_steps };
        if let Some(action) = view::documents(ui, &page) {
            s.asked = Some(action);
        }
    })
}

#[test]
fn the_documents_page_offers_three_ways_in_and_a_card_per_document() {
    let mut h = documents(vec![card(0, "Full build", true), card(1, "Wings only", false)], None);
    for label in ["Instructions for Gao Icarus", "Templates", "New blank", "Create from steps", "Full build", "Wings only"] {
        assert!(has(&h, label), "{label} is missing");
    }
    assert!(has(&h, "The model is now rev 16 · 12 parts changed"), "the stale card says so");
    assert_eq!(h.query_all_by_label("Review changes").count(), 1, "only the stale card asks for a review");

    h.get_by_label("Create from steps").click();
    h.run();
    assert_eq!(h.state().asked, Some(DocsAction::Create(Template::TwoPerPage)));

    h.get_by_label("Review changes").click();
    h.run();
    assert_eq!(h.state().asked, Some(DocsAction::Review(DocumentId(0))));

    h.get_all_by_label("Open").nth(1).expect("two Open buttons").click();
    h.run();
    assert_eq!(h.state().asked, Some(DocsAction::Open(DocumentId(1))));

    h.get_by_label("New blank").click();
    h.run();
    assert_eq!(h.state().asked, Some(DocsAction::Blank));
}

#[test]
fn templates_create_from_steps_with_another_layout() {
    let mut h = documents(Vec::new(), None);
    h.get_by_label("Templates").click();
    h.run();
    for template in Template::ALL {
        assert!(has(&h, template.label()), "{} is not offered", template.label());
    }
    h.get_by_label("3 steps per page").click();
    h.run();
    assert_eq!(h.state().asked, Some(DocsAction::Create(Template::ThreePerPage)));
}

#[test]
fn one_step_is_nothing_to_lay_out_yet() {
    let mut h = documents(Vec::new(), Some(2_646));
    assert!(has(&h, "Instructions need steps first"));
    assert!(h.get_by_label("Create from steps").accesskit_node().is_disabled(), "nothing to make pages from");
    assert!(h.get_by_label("Templates").accesskit_node().is_disabled());
    assert!(!h.get_by_label("New blank").accesskit_node().is_disabled(), "a blank document needs no steps");
    h.get_by_label("Open Steps").click();
    h.run();
    assert_eq!(h.state().asked, Some(DocsAction::OpenSteps));
}

#[test]
fn a_card_offers_duplicate_and_delete() {
    let mut h = documents(vec![card(4, "Full build", false)], None);
    h.get_by_label("More").click();
    h.run();
    h.get_by_label("Delete").click();
    h.run();
    assert_eq!(h.state().asked, Some(DocsAction::Delete(DocumentId(4))));
}

// -- the document bar ------------------------------------------------------------

fn bar(mode: Mode) -> Harness<'static, Option<BarAction>> {
    harness(egui::vec2(1100.0, 300.0), None, move |ui, out: &mut Option<BarAction>| {
        let shown = Bar {
            title: "Gao Icarus · Full build",
            meta: "English · 64 pages · from rev 16 · saved",
            mode,
            template: Template::TwoPerPage,
            preset: PagePreset::default(),
            zoom: Some(2.8),
        };
        if let Some(action) = view::doc_bar(ui, &shown) {
            *out = Some(action);
        }
    })
}

#[test]
fn the_bar_switches_mode_and_keeps_export_for_later() {
    let mut h = bar(Mode::Steps);
    assert!(has(&h, "Gao Icarus · Full build"));
    assert!(has(&h, "English · 64 pages · from rev 16 · saved"));
    assert!(h.get_by_label("Export…").accesskit_node().is_disabled(), "export is the next part");
    assert!(h.get_by_label("Preview").accesskit_node().is_disabled());
    assert!(!has(&h, "Layout template"), "the layout is a Pages control");
    h.get_by_label("Pages").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Mode(Mode::Pages)));
    h.get_by_label("All documents").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Back));
}

#[test]
fn pages_mode_picks_the_layout_and_the_paper() {
    let mut h = bar(Mode::Pages);
    assert!(has(&h, &view::zoom_label(2.8)), "the zoom is shown");
    h.get_by_label("Layout template").click();
    h.run();
    h.get_by_label("1 step per page").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Template(Template::OnePerPage)));

    h.get_by_label("Page size").click();
    h.run();
    h.run();
    h.get_by_label("Letter portrait").click();
    h.run();
    let Some(BarAction::Preset(preset)) = *h.state() else { panic!("{:?}", h.state()) };
    assert_eq!(preset.label(), "Letter portrait");
}

// -- the step outline (INS-05) ------------------------------------------------------

fn outline_step(id: u32, number: usize, name: &str, adds: usize, current: bool) -> OutlineStep {
    OutlineStep { id: StepId(id), number, name: name.into(), adds, current, warn: adds == 0 }
}

struct OutlineState {
    sections: Vec<OutlineSection>,
    footer: OutlineFooter,
    asked: Option<OutlineAction>,
}

fn outline(footer: OutlineFooter) -> Harness<'static, OutlineState> {
    let sections = vec![
        OutlineSection {
            id: SectionId(0),
            name: "Legs".into(),
            submodel: true,
            first: 1,
            last: 2,
            open: true,
            steps: vec![outline_step(0, 1, "Base plate", 22, false), outline_step(1, 2, "Feet", 36, true)],
        },
        OutlineSection {
            id: SectionId(1),
            name: "Body".into(),
            submodel: false,
            first: 3,
            last: 3,
            open: false,
            steps: vec![outline_step(2, 3, "Step 3", 0, false)],
        },
    ];
    harness(egui::vec2(280.0, 600.0), OutlineState { sections, footer, asked: None }, |ui, s: &mut OutlineState| {
        if let Some(action) = view::outline(ui, &s.sections, &s.footer) {
            s.asked = Some(action);
        }
    })
}

#[test]
fn the_outline_has_sections_and_their_steps() {
    let mut h = outline(OutlineFooter::default());
    assert!(has(&h, "Step outline"));
    assert!(has(&h, "Legs · submodel · steps 1-2"));
    assert!(has(&h, "Step 1 · Base plate · +22"));
    assert!(has(&h, "Step 2 · Feet · +36"));
    assert!(!has(&h, "Step 3 · +0"), "a folded section hides its steps");
    assert_eq!(
        h.get_by_label("Step 2 · Feet · +36").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True),
        "the current step is the chosen row"
    );

    h.get_by_label("Step 1 · Base plate · +22").click();
    h.run();
    assert_eq!(h.state().asked, Some(OutlineAction::Select(StepId(0))));

    h.get_by_label("Body · steps 3").click();
    h.run();
    assert_eq!(h.state().asked, Some(OutlineAction::Toggle(SectionId(1))));

    h.get_by_label("Merge").click();
    h.run();
    assert_eq!(h.state().asked, Some(OutlineAction::Merge));
}

#[test]
fn split_merge_and_new_section_only_where_safe() {
    let footer = OutlineFooter {
        split: Some("A step needs two parts or more to split"),
        merge: Some("The last step has no step after it to merge"),
        new_section: Some("A section already starts at this step"),
    };
    let h = outline(footer);
    for label in ["Split", "Merge", "New section"] {
        assert!(h.get_by_label(label).accesskit_node().is_disabled(), "{label} should be greyed out");
    }
    assert!(h.get_by_label("New section at this step").accesskit_node().is_disabled());
}

// -- the step's properties ----------------------------------------------------------

#[test]
fn the_step_shows_what_it_adds_and_goes_to_build() {
    struct State {
        note: String,
        asked: Option<StepPropsAction>,
    }
    let tiles = vec![
        view::PartTile { picture: None, count: 2, name: "Brick 2 x 4".into() },
        view::PartTile { picture: None, count: 4, name: "Plate 1 x 2".into() },
    ];
    let mut h = harness(egui::vec2(300.0, 700.0), State { note: String::new(), asked: None }, move |ui, s: &mut State| {
        let props = StepProps {
            number: 8,
            name: "Upper body",
            section: "Body",
            adds: 6,
            parts: &tiles,
            view_saved: true,
            dim_earlier: true,
            highlight_new: true,
            note: &mut s.note,
        };
        if let Some(action) = view::step_props(ui, props) {
            s.asked = Some(action);
        }
    });
    assert!(has(&h, "Step 8 · Upper body"));
    assert!(has(&h, "Body section · +6 parts"));
    assert!(has(&h, "2 × Brick 2 x 4"));
    assert!(has(&h, "Camera") && has(&h, "Background"));
    h.get_by_label("Edit in BUILD").click();
    h.run();
    assert_eq!(h.state().asked, Some(StepPropsAction::EditInBuild));
    h.get_by_label("Highlight new parts").click();
    h.run();
    assert_eq!(h.state().asked, Some(StepPropsAction::HighlightNew(false)));
}

// -- the page (INS-06) ------------------------------------------------------------------

fn sheet() -> SheetView {
    let style = BlockStyle::default();
    SheetView {
        size_mm: (297.0, 210.0),
        number: 10,
        blocks: vec![
            BlockView {
                id: BlockId(1),
                rect: RectMm::new(12.0, 12.0, 132.0, 178.0),
                what: BlockWhat::Step { number: 8, style, parts: vec![(None, 2), (None, 4)], picture: Picture::Pending },
            },
            BlockView {
                id: BlockId(2),
                rect: RectMm::new(152.0, 12.0, 132.0, 178.0),
                what: BlockWhat::Step { number: 9, style, parts: vec![(None, 8)], picture: Picture::Pending },
            },
        ],
    }
}

#[test]
fn a_click_on_a_block_selects_it_and_the_paper_lets_go() {
    let page = sheet();
    let mut h = harness(egui::vec2(900.0, 700.0), (None, None::<BlockId>), move |ui, s: &mut (Option<CanvasAction>, Option<BlockId>)| {
        let (action, zoom) = view::canvas(ui, &page, s.1);
        assert!(zoom > 0.0);
        if let Some(action) = action {
            s.0 = Some(action);
            let CanvasAction::Select(block) = action;
            s.1 = block;
        }
    });
    assert!(has(&h, "Step 8 block") && has(&h, "Step 9 block"));
    h.get_by_label("Step 9 block").click();
    h.run();
    assert_eq!(h.state().1, Some(BlockId(2)));
    assert_eq!(
        h.get_by_label("Step 9 block").accesskit_node().toggled(),
        Some(egui::accesskit::Toggled::True),
        "the selected block says so"
    );
}

#[test]
fn the_page_list_groups_pages_and_picks_one() {
    let groups = vec![
        PageGroup {
            title: "Front".into(),
            pages: vec![PageThumb { id: PageId(0), caption: "1 · Cover".into(), sheet: sheet(), selected: false }],
        },
        PageGroup {
            title: "Body · steps 8-12".into(),
            pages: vec![PageThumb { id: PageId(7), caption: "10 · Steps 8-9".into(), sheet: sheet(), selected: true }],
        },
    ];
    let mut h = harness(egui::vec2(280.0, 700.0), None, move |ui, out: &mut Option<PageId>| {
        if let Some(id) = view::page_list(ui, 64, &groups) {
            *out = Some(id);
        }
    });
    assert!(has(&h, "Pages · 64"));
    assert!(has(&h, "Front") && has(&h, "Body · steps 8-12"));
    h.get_by_label("Page 1 · Cover").click();
    h.run();
    assert_eq!(*h.state(), Some(PageId(0)));
}

#[test]
fn a_step_blocks_properties_change_how_it_is_drawn() {
    let steps = vec![(StepId(7), "Step 8 · Upper body".to_owned()), (StepId(8), "Step 9 · Chest".to_owned())];
    let mut h = harness(egui::vec2(300.0, 700.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps {
            kind: "Step block",
            place: "Page 10 · right".into(),
            step: Some((StepId(8), "Step 9 · Chest".into())),
            steps: &steps,
            view_saved: false,
            show_parts: true,
            show_number: true,
            parts_at: CalloutAt::TopLeft,
            size_mm: (138.0, 170.0),
            text: None,
        };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "Step block") && has(&h, "Page 10 · right"));
    assert!(has(&h, "Moving parts between steps happens in Steps or BUILD, not on the page."));
    h.get_by_label("Show new parts").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ShowParts(false)));
    h.get_by_label("Left").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::PartsAt(CalloutAt::Left)));
    h.get_by_label("Step").click();
    h.run();
    h.get_by_label("Step 8 · Upper body").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Step(StepId(7))));
    h.get_by_label("Adjust camera…").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::AdjustCamera));
}

// -- Review changes ---------------------------------------------------------------------

#[test]
fn review_lists_the_changes_and_updates_only_when_asked() {
    let lines = vec!["+12 parts in step 9 · page 10 needs a new picture".to_owned(), "Step 14 lost 3 parts".to_owned()];
    let mut h = harness(egui::vec2(1000.0, 700.0), None, move |ui, out: &mut Option<ReviewAction>| {
        let shown = ReviewView { from: 14, now: 16, lines: &lines };
        if let Some(action) = view::review(ui.ctx(), &shown) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "Review changes from rev 14 to rev 16"));
    assert!(has(&h, "The document still shows rev 14. Nothing updates until you approve it."));
    assert!(has(&h, "Step 14 lost 3 parts"));
    h.get_by_label("Keep rev 14").click();
    h.run();
    assert_eq!(*h.state(), Some(ReviewAction::Keep));
    h.get_by_label("Update document").click();
    h.run();
    assert_eq!(*h.state(), Some(ReviewAction::Update));
}

#[test]
fn the_checks_go_to_their_step() {
    let found = vec![view::Check { text: "Step 3 adds no parts".into(), step: Some(StepId(2)) }];
    let mut h = harness(egui::vec2(700.0, 200.0), None, move |ui, out: &mut Option<StepId>| {
        if let Some(step) = view::checks(ui, &found) {
            *out = Some(step);
        }
    });
    assert!(has(&h, "Step 3 adds no parts"));
    h.get_by_label("Show").click();
    h.run();
    assert_eq!(*h.state(), Some(StepId(2)));
}
