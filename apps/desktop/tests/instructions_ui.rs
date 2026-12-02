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
    ReviewAction, ReviewView, SheetView, StepProps, StepPropsAction, Tile,
};
use litor_model::StepId;
use litor_build::instructions::{ArrowCurve, ArrowEnds, NoteTint, PageOrientation, Severity};
use litor_desktop::ui::instructions_print as print;
use litor_desktop::ui::instructions::{CanvasIn, PageTool};

fn harness<State>(size: egui::Vec2, state: State, draw: impl FnMut(&mut egui::Ui, &mut State) + 'static) -> Harness<'static, State> {
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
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
        model: "Voltron".into(),
    }
}

struct DocsState {
    cards: Vec<DocCard>,
    needs_steps: Option<usize>,
    asked: Option<DocsAction>,
}

fn documents(cards: Vec<DocCard>, needs_steps: Option<usize>) -> Harness<'static, DocsState> {
    harness(egui::vec2(1200.0, 800.0), DocsState { cards, needs_steps, asked: None }, |ui, s: &mut DocsState| {
        let page = Documents { model: "Voltron", cards: &s.cards, needs_steps: s.needs_steps };
        if let Some(action) = view::documents(ui, &page) {
            s.asked = Some(action);
        }
    })
}

#[test]
fn the_documents_page_offers_three_ways_in_and_a_card_per_document() {
    let mut h = documents(vec![card(0, "Full build", true), card(1, "Sword only", false)], None);
    for label in ["Instructions for Voltron", "Templates", "New blank", "Create from steps", "Full build", "Sword only"] {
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
    let mut h = documents(Vec::new(), Some(2_317));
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
            title: "Voltron · Full build",
            meta: "English · 64 pages · from rev 16 · saved",
            mode,
            template: Template::TwoPerPage,
            preset: PagePreset::default(),
            zoom: Some(2.8),
            guides: true,
            note: None,
        };
        if let Some(action) = view::doc_bar(ui, &shown) {
            *out = Some(action);
        }
    })
}

#[test]
fn the_bar_switches_mode_and_exports() {
    let mut h = bar(Mode::Steps);
    assert!(has(&h, "Voltron · Full build"));
    assert!(has(&h, "English · 64 pages · from rev 16 · saved"));
    assert!(!has(&h, "Layout template"), "the layout is a Pages control");
    assert!(!has(&h, "Print guides"), "the guides are a Preview control");
    h.get_by_label("Pages").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Mode(Mode::Pages)));
    h.get_by_label("Preview").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Mode(Mode::Preview)));
    h.get_by_label("Export…").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Export));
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
            lift: None,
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
        blocks: vec![
            BlockView {
                id: BlockId(1),
                rect: RectMm::new(12.0, 12.0, 132.0, 178.0),
                what: BlockWhat::Step { number: 8, style: style.clone(), parts: vec![Tile::new(None, 2), Tile::new(None, 4)], picture: Picture::Pending, arrows: Vec::new() },
            },
            BlockView {
                id: BlockId(2),
                rect: RectMm::new(152.0, 12.0, 132.0, 178.0),
                what: BlockWhat::Step { number: 9, style, parts: vec![Tile::new(None, 8)], picture: Picture::Pending, arrows: Vec::new() },
            },
        ],
        ..SheetView::blank((297.0, 210.0), 10)
    }
}

#[test]
fn a_click_on_a_block_selects_it_and_the_paper_lets_go() {
    let page = sheet();
    let mut h = harness(egui::vec2(900.0, 700.0), (None, None::<BlockId>), move |ui, s: &mut (Option<CanvasAction>, Option<BlockId>)| {
        let (action, zoom) = view::canvas(ui, CanvasIn { sheet: &page, selected: s.1, tool: PageTool::Select, editing: None, piece: None });
        assert!(zoom > 0.0);
        if let Some(action) = action {
            s.0 = Some(action);
            if let CanvasAction::Select(block) = action {
                s.1 = block;
            }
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
            step: Some((StepId(8), "Step 9 · Chest".into())),
            size_mm: (138.0, 170.0),
            ..BlockProps::plain("Step block", "Page 10 · right".into(), &steps)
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
fn the_validation_tab_follows_a_finding() {
    let found = vec![
        check(Severity::Note, "Page 23 holds one small step", Some("Show on page")),
        check(Severity::Blocking, "Step 3 has no parts", Some("Open in Steps")),
    ];
    let mut h = harness(egui::vec2(900.0, 200.0), None, move |ui, out: &mut Option<usize>| {
        if let Some(i) = view::checks(ui, &found) {
            *out = Some(i);
        }
    });
    assert!(has(&h, "Step 3 has no parts"));
    h.get_by_label("Open in Steps").click();
    h.run();
    assert_eq!(*h.state(), Some(1));
}

// -- page objects (INS-07) ------------------------------------------------------------

fn check(severity: Severity, title: &str, link: Option<&'static str>) -> view::Check {
    view::Check { severity, title: title.into(), detail: "Feathers · Wings section".into(), link }
}

#[test]
fn the_object_toolbar_offers_every_tool_and_picks_one() {
    let mut h = harness(egui::vec2(400.0, 80.0), None, |ui, out: &mut Option<PageTool>| {
        if let Some(t) = view::object_toolbar(ui, PageTool::Select, &[]) {
            *out = Some(t);
        }
    });
    for tool in PageTool::ALL {
        assert!(has(&h, tool.label()), "{} is missing", tool.label());
    }
    assert_eq!(h.get_by_label("Select").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    h.get_by_label("Arrow").click();
    h.run();
    assert_eq!(*h.state(), Some(PageTool::Arrow));
}

#[test]
fn a_blocked_tool_is_greyed_out() {
    let h = harness(egui::vec2(400.0, 80.0), (), |ui, _: &mut ()| {
        let _ = view::object_toolbar(ui, PageTool::Select, &[(PageTool::Image, "No picture to place yet")]);
    });
    assert!(h.get_by_label("Image").accesskit_node().is_disabled());
}

struct CanvasState {
    sheet: SheetView,
    selected: Option<BlockId>,
    tool: PageTool,
    last: Option<CanvasAction>,
    zoom: f32,
}

fn canvas(sheet: SheetView, selected: Option<BlockId>, tool: PageTool) -> Harness<'static, CanvasState> {
    let state = CanvasState { sheet, selected, tool, last: None, zoom: 0.0 };
    // Short steps, so two clicks a frame apart are a double click.
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<CanvasState>::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .with_step_dt(0.05)
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut CanvasState| {
                let (action, zoom) = view::canvas(ui, CanvasIn { sheet: &s.sheet, selected: s.selected, tool: s.tool, editing: None, piece: None });
                s.zoom = zoom;
                if action.is_some() {
                    s.last = action;
                }
            },
            state,
        );
    harness.run();
    harness
}

#[test]
fn a_click_with_a_tool_puts_a_block_down_where_it_was_clicked() {
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView { id: BlockId(1), rect: RectMm::new(100.0, 60.0, 80.0, 60.0), what: BlockWhat::Shape });
    let mut h = canvas(sheet, None, PageTool::Callout);
    let zoom = h.state().zoom;
    let target = h.get_by_label("Box 1").rect();
    h.get_by_label("Box 1").click();
    h.run();
    let Some(CanvasAction::Add(new)) = h.state().last else { panic!("{:?}", h.state().last) };
    assert_eq!(new.tool, PageTool::Callout);
    // Clicked at the box's middle: the new block's corner is there.
    let mm = (target.width() / zoom, target.height() / zoom);
    assert!((mm.0 - 80.0).abs() < 0.5 && (mm.1 - 60.0).abs() < 0.5, "the zoom is points per mm: {mm:?}");
    assert!((new.rect.x - 140.0).abs() < 1.0 && (new.rect.y - 90.0).abs() < 1.0, "{new:?}");
    assert!(new.rect.w > 10.0 && new.rect.h > 5.0, "a click gives the tool's own size");
}

#[test]
fn a_dragged_block_snaps_to_the_margin() {
    let style = BlockStyle::default();
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView {
        id: BlockId(5),
        rect: RectMm::new(40.0, 30.0, 132.0, 100.0),
        what: BlockWhat::Step { number: 4, style: style.clone(), parts: vec![Tile::new(None, 2)], picture: Picture::Pending, arrows: Vec::new() },
    });
    let mut h = canvas(sheet, Some(BlockId(5)), PageTool::Select);
    let zoom = h.state().zoom;
    let start = h.get_by_label("Step 4 block").rect().center();
    // 27 mm to the left lands it 1 mm off the 12 mm margin.
    let end = start - egui::vec2(27.0 * zoom, 0.0);
    h.hover_at(start);
    h.drag_at(start);
    h.run();
    for t in [0.3, 0.7, 1.0] {
        h.hover_at(start + (end - start) * t);
        h.run();
    }
    let Some(CanvasAction::Place { id, rect, .. }) = h.state().last else { panic!("{:?}", h.state().last) };
    assert_eq!(id, BlockId(5));
    assert!((rect.x - 12.0).abs() < 1e-3, "snapped to the margin: {rect:?}");
    assert_eq!((rect.w, rect.h), (132.0, 100.0), "a move keeps the size");
    h.drop_at(end);
    h.run();
}

#[test]
fn a_corner_handle_resizes() {
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView { id: BlockId(6), rect: RectMm::new(60.0, 50.0, 60.0, 40.0), what: BlockWhat::Shape });
    let mut h = canvas(sheet, Some(BlockId(6)), PageTool::Select);
    let zoom = h.state().zoom;
    let corner = h.get_by_label("Box 1").rect().right_bottom();
    let end = corner + egui::vec2(20.0 * zoom, 10.0 * zoom);
    h.hover_at(corner);
    h.drag_at(corner);
    h.run();
    for t in [0.5, 1.0] {
        h.hover_at(corner + (end - corner) * t);
        h.run();
    }
    let Some(CanvasAction::Place { rect, .. }) = h.state().last else { panic!("{:?}", h.state().last) };
    assert_eq!((rect.x, rect.y), (60.0, 50.0), "the far corner stays");
    assert!((rect.w - 80.0).abs() < 1.0 && (rect.h - 50.0).abs() < 1.0, "{rect:?}");
    h.drop_at(end);
    h.run();
}

#[test]
fn del_takes_the_selected_block_off_and_esc_lets_go() {
    let mut h = canvas(sheet(), Some(BlockId(2)), PageTool::Select);
    h.key_press(egui::Key::Delete);
    h.run();
    assert_eq!(h.state().last, Some(CanvasAction::Delete(BlockId(2))));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().last, Some(CanvasAction::Select(None)));
}

#[test]
fn words_are_edited_on_the_page_with_a_double_click() {
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView {
        id: BlockId(9),
        rect: RectMm::new(40.0, 30.0, 80.0, 12.0),
        what: BlockWhat::Callout { text: "Press firmly".into(), pt: 12.0 },
    });
    let mut h = canvas(sheet, None, PageTool::Select);
    let at = h.get_by_label("Callout · Press firmly").rect().center();
    h.hover_at(at);
    h.run();
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    // One frame a click (a quarter second in the harness), so the two are a
    // double click.
    h.event(press(true));
    h.event(press(false));
    h.step();
    assert_eq!(h.state().last, Some(CanvasAction::Select(Some(BlockId(9)))));
    h.event(press(true));
    h.event(press(false));
    h.step();
    assert_eq!(h.state().last, Some(CanvasAction::EditText(BlockId(9))));
}

#[test]
fn a_step_blocks_lift_is_one_switch_and_each_part_can_be_told_otherwise() {
    use litor_desktop::ui::instructions::{LiftAction, LiftProps, LiftRow};
    let steps: Vec<(StepId, String)> = Vec::new();
    let row = |name: &str, lifted: bool, own: bool, loose: bool| LiftRow {
        name: name.into(),
        lifted,
        flipped: false,
        distance: 48.0,
        own_distance: own,
        way: "Up",
        loose,
    };
    // Off: the switch, and nothing else.
    let mut h = harness(egui::vec2(300.0, 900.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps {
            step: Some((StepId(3), "Step 4".into())),
            lift: Some(LiftProps { on: false, parts: Vec::new() }),
            ..BlockProps::plain("Step block", "Page 3 · left".into(), &steps)
        };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(!has(&h, "Flip"));
    h.get_by_label("Show new parts lifted out").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Lift(LiftAction::Lift(true))));

    // On: a row a part, the way read off its connections said, a part
    // nothing holds said so.
    let steps: Vec<(StepId, String)> = Vec::new();
    let parts = vec![row("Plate 1 x 3", true, false, false), row("Tile 1 x 2", true, true, true), row("Brick 1 x 1", false, false, false)];
    let mut h = harness(egui::vec2(300.0, 900.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps {
            step: Some((StepId(3), "Step 4".into())),
            lift: Some(LiftProps { on: true, parts: parts.clone() }),
            ..BlockProps::plain("Step block", "Page 3 · left".into(), &steps)
        };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "Plate 1 x 3") && has(&h, "Up") && has(&h, "Drawn in place"));
    assert_eq!(h.query_all_by_label("Flip").count(), 2, "no flip for a part drawn in place");
    h.query_all_by_label("Flip").next().unwrap().click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Lift(LiftAction::PartFlipped(0, true))));
    h.query_all_by_label("Lift").nth(2).unwrap().click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Lift(LiftAction::PartLifted(2, true))));
    // The one with a distance of its own goes back to the automatic one.
    h.get_by_label("Auto").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Lift(LiftAction::PartDistance(1, None))));
}

#[test]
fn an_arrows_properties_set_its_shape_and_ends() {
    let steps: Vec<(StepId, String)> = Vec::new();
    let mut h = harness(egui::vec2(300.0, 700.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps {
            arrow: Some(view::ArrowProps { curve: ArrowCurve::Straight, weight_pt: 3.0, ends: ArrowEnds::End }),
            ..BlockProps::plain("Arrow", "Page 10 · points at step 8".into(), &steps)
        };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "Page 10 · points at step 8"));
    assert!(has(&h, "Straight") && has(&h, "Ends"), "the shape and the ends are offered");
    assert!(has(&h, "Document styles"));
    h.get_by_label("Curved").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Curve(ArrowCurve::Curved)));
    h.get_by_label("Ends").click();
    h.run();
    h.get_by_label("Arrow both ends").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Ends(ArrowEnds::Both)));
    h.get_by_label("Page setup…").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::PageSetup));
    h.get_by_label("Delete block").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Delete));
}

#[test]
fn a_pictures_camera_can_be_its_own_and_reset() {
    let steps = vec![(StepId(7), "Step 8 · Upper body".to_owned())];
    let mut h = harness(egui::vec2(300.0, 700.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps {
            step: Some((StepId(7), "Step 8 · Upper body".into())),
            view: "Own view",
            own_view: true,
            ..BlockProps::plain("Step block", "Page 10 · left".into(), &steps)
        };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "Own view"));
    h.get_by_label("Reset").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ResetCamera));
    h.get_by_label("Adjust camera…").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::AdjustCamera));
}

// -- preview and checks (INS-08) ---------------------------------------------------------

#[test]
fn the_checks_are_grouped_and_each_goes_somewhere() {
    let found = vec![
        check(Severity::Blocking, "Step 14 has no parts", Some("Open in Steps")),
        check(Severity::LookAt, "Text near the edge on page 11", Some("Show on page")),
        check(Severity::LookAt, "Steps 15-16 pictures are from rev 14", Some("Re-render")),
        check(Severity::Note, "Page 23 holds one small step", Some("Show on page")),
    ];
    let mut h = harness(egui::vec2(300.0, 900.0), None, move |ui, out: &mut Option<usize>| {
        if let Some(i) = print::checks_dock(ui, &found) {
            *out = Some(i);
        }
    });
    for label in ["Checks", "1 blocking", "2 to look at", "1 note", "Blocks export", "Look at", "Notes", print::CHECKS_LIMIT] {
        assert!(has(&h, label), "{label} is missing");
    }
    h.get_by_label("Re-render").click();
    h.run();
    assert_eq!(*h.state(), Some(2));
    h.get_by_label("Open in Steps").click();
    h.run();
    assert_eq!(*h.state(), Some(0));
}

#[test]
fn preview_shows_two_pages_and_flips() {
    let left = SheetView::blank((297.0, 210.0), 10);
    let right = SheetView::blank((297.0, 210.0), 11);
    let mut h = harness(egui::vec2(1000.0, 600.0), None, move |ui, out: &mut Option<print::SpreadAction>| {
        let spread = print::Spread { left: Some(&left), right: Some(&right), guides: true, zoom: 1.0, flags: &[], credit: "" };
        if let Some(a) = print::spread(ui, &spread) {
            *out = Some(a);
        }
    });
    assert!(has(&h, "Page 10") && has(&h, "Page 11"), "both pages of the spread");
    h.key_press(egui::Key::ArrowRight);
    h.run();
    assert_eq!(*h.state(), Some(print::SpreadAction::Next));

    let mut bar = harness(egui::vec2(400.0, 40.0), None, |ui, out: &mut Option<print::SpreadAction>| {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if let Some(a) = print::flip_bar(ui, &print::spread_label(9, 64), true, true) {
                *out = Some(a);
            }
        });
    });
    assert!(has(&bar, "Pages 10-11 of 64"));
    bar.get_by_label("Previous pages").click();
    bar.run();
    assert_eq!(*bar.state(), Some(print::SpreadAction::Previous));
}

// -- export (INS-09) ----------------------------------------------------------------------

struct ExportState {
    settings: print::ExportSettings,
    blocking: Vec<String>,
    stale: Option<String>,
    layout: Vec<(String, String)>,
    asked: Option<print::ExportAction>,
}

fn export(blocking: Vec<String>, path: &str) -> Harness<'static, ExportState> {
    export_with(blocking, None, path)
}

fn export_with(blocking: Vec<String>, stale: Option<&str>, path: &str) -> Harness<'static, ExportState> {
    export_found(blocking, stale, Vec::new(), path)
}

fn export_found(blocking: Vec<String>, stale: Option<&str>, layout: Vec<(String, String)>, path: &str) -> Harness<'static, ExportState> {
    let settings = print::ExportSettings { from: 1, to: 64, path: path.into(), credit: "Voltron".into(), ..Default::default() };
    let state = ExportState { settings, blocking, stale: stale.map(str::to_owned), layout, asked: None };
    harness(egui::vec2(1000.0, 900.0), state, |ui, s: &mut ExportState| {
        let shown = print::ExportView {
            under: "Voltron · Full build · 64 pages",
            pages: 64,
            sections: &[],
            blocking: &s.blocking,
            stale: s.stale.as_deref(),
            layout: &s.layout,
            file: "Voltron - Full build.pdf",
            size: "64 pages · about 48 MB",
        };
        if let Some(a) = print::export_dialog(ui.ctx(), &shown, &mut s.settings) {
            s.asked = Some(a);
        }
    })
}

#[test]
fn export_offers_format_pages_quality_credit_and_place() {
    let mut h = export(Vec::new(), "/tmp/Voltron - Full build.pdf");
    for label in ["Export instructions", "PDF", "PNG pages", "All", "Range", "Section", "Print · 300 dpi", "Screen · 150 dpi", "Save to", "Exporting never uploads anything."] {
        assert!(has(&h, label), "{label} is missing");
    }
    h.get_by_label("Screen · 150 dpi").click();
    h.run();
    assert_eq!(h.state().settings.quality, print::Quality::Screen);
    h.get_by_label("PNG pages").click();
    h.run();
    assert_eq!(h.state().settings.format, print::ExportFormat::Png);
    assert!(!h.get_by_label("Export").accesskit_node().is_disabled());
    h.get_by_label("Export").click();
    h.run();
    assert_eq!(h.state().asked, Some(print::ExportAction::Export));
}

#[test]
fn a_blocking_issue_disables_export_and_points_to_steps() {
    let mut h = export(vec!["Step 14 has no parts. Fix it in Steps, or leave the step out of the document.".into()], "/tmp/x.pdf");
    assert!(has(&h, "1 issue blocks export"));
    assert!(h.get_by_label("Export").accesskit_node().is_disabled(), "blocked");
    h.get_by_label("Open in Steps").click();
    h.run();
    assert_eq!(h.state().asked, Some(print::ExportAction::OpenInSteps));
}

#[test]
fn an_out_of_date_document_is_said_but_does_not_stop_the_export() {
    let mut h = export_with(Vec::new(), Some("The model is now rev 18 · 3 parts changed"), "/tmp/x.pdf");
    assert!(has(&h, "This document is out of date with the model"));
    assert!(has(&h, "The model is now rev 18 · 3 parts changed"));
    assert!(has(&h, "It exports as it is unless you review the changes first."));
    assert!(!h.get_by_label("Export").accesskit_node().is_disabled(), "a warning, not a block");
    h.get_by_label("Review changes").click();
    h.run();
    assert_eq!(h.state().asked, Some(print::ExportAction::Review));

    // In step with the model: no warning.
    let h = export(Vec::new(), "/tmp/x.pdf");
    assert!(!has(&h, "This document is out of date with the model"));
}

#[test]
fn layout_findings_are_listed_with_go_to_page_and_do_not_stop_the_export() {
    let found: Vec<(String, String)> = (1..=6)
        .map(|n| (format!("Blocks overlap on page {}", n + 10), "Step 12 and Text".to_owned()))
        .chain([("Text below 7 pt on page 3".to_owned(), "5 pt · Too small to read in print".to_owned())])
        .collect();
    let mut h = export_found(Vec::new(), None, found, "/tmp/x.pdf");
    assert!(has(&h, "7 layout findings on the pages"));
    assert!(has(&h, "Blocks overlap on page 11") && has(&h, "Step 12 and Text"));
    assert!(has(&h, "and 3 more · see Checks"), "four are listed, the rest are in Checks");
    assert!(has(&h, "They do not stop the export."));
    assert!(!h.get_by_label("Export").accesskit_node().is_disabled(), "a look, not a block");
    h.get_by_label("Go to page · Blocks overlap on page 12").click();
    h.run();
    assert_eq!(h.state().asked, Some(print::ExportAction::GoToPage(1)));

    // Nothing found: nothing said.
    let h = export(Vec::new(), "/tmp/x.pdf");
    assert!(h.query_all_by_label_contains("layout finding").next().is_none());
}

#[test]
fn done_and_failed_say_what_happened() {
    let mut done = harness(egui::vec2(800.0, 500.0), None, |ui, out: &mut Option<print::DoneAction>| {
        if let Some(a) = print::export_done(ui.ctx(), "Voltron - Full build.pdf", "64 pages · 47.6 MB · ~/Documents", true) {
            *out = Some(a);
        }
    });
    assert!(has(&done, "Voltron - Full build.pdf") && has(&done, "64 pages · 47.6 MB · ~/Documents"));
    done.get_by_label("Show in Finder").click();
    done.run();
    assert_eq!(*done.state(), Some(print::DoneAction::ShowInFinder));

    let mut failed = harness(egui::vec2(800.0, 500.0), None, |ui, out: &mut Option<print::FailedAction>| {
        if let Some(a) = print::export_failed(ui.ctx(), "Export stopped at page 23", "The disk is full. Nothing was kept; try again.") {
            *out = Some(a);
        }
    });
    assert!(has(&failed, "Export stopped at page 23"));
    failed.get_by_label("Try again").click();
    failed.run();
    assert_eq!(*failed.state(), Some(print::FailedAction::TryAgain));

    let progress = harness(egui::vec2(800.0, 500.0), false, |ui, cancel: &mut bool| {
        *cancel |= print::export_progress(ui.ctx(), "Exporting PDF", "Page 41 of 64 · about 20 seconds left", 0.62);
    });
    assert!(has(&progress, "Exporting PDF") && has(&progress, "Page 41 of 64 · about 20 seconds left"));
}

#[test]
fn page_setup_edits_the_paper_and_the_styles() {
    let setup = print::PageSetup { preset: PagePreset::default(), styles: Default::default(), lang: litor_desktop::i18n::Lang::En };
    let mut h = harness(egui::vec2(900.0, 800.0), (setup, None), |ui, s: &mut (print::PageSetup, Option<print::SetupAction>)| {
        if let Some(a) = print::page_setup(ui.ctx(), &mut s.0) {
            s.1 = Some(a);
        }
    });
    for label in ["Page setup", "English", "A4", "Landscape", "Arrow ends", "Note", "Same on all sides"] {
        assert!(has(&h, label), "{label} is missing");
    }
    h.get_by_label("Portrait").click();
    h.run();
    assert_eq!(h.state().0.preset.orientation, PageOrientation::Portrait);
    h.get_by_label("Grey").click();
    h.run();
    assert_eq!(h.state().0.styles.note, NoteTint::Grey);
    // Part lengths are printed unless turned off here.
    assert!(h.state().0.styles.show_lengths);
    h.get_by_label("Show part lengths").click();
    h.run();
    assert!(!h.state().0.styles.show_lengths);
    // The manual's language is offered by its own name, whatever the
    // interface is in.
    h.get_by_label(litor_desktop::i18n::Lang::Ko.native_name()).click();
    h.run();
    assert_eq!(h.state().0.lang, litor_desktop::i18n::Lang::Ko);
    h.get_by_label("Apply").click();
    h.run();
    assert_eq!(h.state().1, Some(print::SetupAction::Apply));
}

#[test]
fn the_camera_dialog_saves_or_resets() {
    let mut h = harness(egui::vec2(900.0, 700.0), None, |ui, out: &mut Option<print::CameraAction>| {
        let shown = print::CameraView { subject: "Step 8 · Upper body", picture: None, own: false };
        if let Some(a) = print::camera_dialog(ui.ctx(), &shown) {
            *out = Some(a);
        }
    });
    assert!(has(&h, "Adjust camera") && has(&h, "Orbit view"));
    assert!(h.get_by_label("Reset").accesskit_node().is_disabled(), "nothing of its own to reset");
    h.get_by_label("Save view").click();
    h.run();
    assert_eq!(*h.state(), Some(print::CameraAction::Save));
}

// -- grids, turn signs and image files (LITOR-08-13, 08-15, 08-16, 08-17) ----------

#[test]
fn the_layout_menu_offers_auto_and_rows_times_columns() {
    use litor_build::instructions::PageGrid;
    let mut h = bar(Mode::Pages);
    h.get_by_label("Layout template").click();
    h.run();
    assert!(has(&h, "Auto · by step size"));
    assert!(has(&h, "1 × 1 grid") && has(&h, "4 × 4 grid"), "every grid up to four by four");
    h.get_by_label("2 × 3 grid").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Template(Template::Grid(PageGrid::new(2, 3)))));
    h.get_by_label("Layout template").click();
    h.run();
    h.get_by_label("Auto · by step size").click();
    h.run();
    assert_eq!(*h.state(), Some(BarAction::Template(Template::Auto)));
    assert_eq!(view::template_label(Template::Grid(PageGrid::new(3, 2))), "3 × 2 grid");
}

#[test]
fn a_step_page_can_be_cut_its_own_way_and_handed_back() {
    use litor_build::instructions::PageGrid;
    use litor_desktop::ui::instructions::PageAction;
    let mut h = harness(egui::vec2(320.0, 700.0), (None, None), |ui, s: &mut (Option<Template>, Option<PageAction>)| {
        if let Some(action) = view::page_props(ui, "Page 4 · Steps 3-4", "2 steps per page", 2, Some((s.0, Template::TwoPerPage)), &view::PageArrange::default()) {
            s.1 = Some(action);
        }
    });
    h.get_by_label("This page's layout").click();
    h.run();
    assert!(has(&h, "As the document · 2 steps per page"), "the document's way, named");
    h.get_by_label("2 × 2 grid").click();
    h.run();
    assert_eq!(h.state().1, Some(PageAction::Template(Some(Template::Grid(PageGrid::new(2, 2))))));
    h.state_mut().0 = Some(Template::Grid(PageGrid::new(2, 2)));
    h.run();
    h.get_by_label("This page's layout").click();
    h.run();
    h.get_by_label("As the document · 2 steps per page").click();
    h.run();
    assert_eq!(h.state().1, Some(PageAction::Template(None)));
    // A cover has no layout of its own to choose.
    let h = harness(egui::vec2(320.0, 500.0), (), |ui, _| {
        let _ = view::page_props(ui, "Page 1 · Cover", "The cover", 2, None, &view::PageArrange::default());
    });
    assert!(!has(&h, "This page's layout"));
}

#[test]
fn an_image_keeps_its_shape_when_a_corner_is_dragged() {
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView {
        id: BlockId(8),
        rect: RectMm::new(60.0, 50.0, 80.0, 40.0),
        what: BlockWhat::ImageFile { picture: Picture::Pending, aspect: Some(2.0) },
    });
    let mut h = canvas(sheet, Some(BlockId(8)), PageTool::Select);
    let zoom = h.state().zoom;
    let corner = h.get_by_label("Image file 1").rect().right_bottom();
    // Pulled 40 mm right and only 5 mm down: the height follows the width.
    let end = corner + egui::vec2(40.0 * zoom, 5.0 * zoom);
    h.hover_at(corner);
    h.drag_at(corner);
    h.run();
    for t in [0.5, 1.0] {
        h.hover_at(corner + (end - corner) * t);
        h.run();
    }
    let Some(CanvasAction::Place { rect, .. }) = h.state().last else { panic!("{:?}", h.state().last) };
    assert_eq!((rect.x, rect.y), (60.0, 50.0), "the far corner stays");
    assert!((rect.w - 120.0).abs() < 1.0 && (rect.w / rect.h - 2.0).abs() < 1e-3, "two to one: {rect:?}");
    h.drop_at(end);
    h.run();
}

#[test]
fn a_turn_sign_is_named_on_the_page_and_its_way_can_be_changed() {
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView {
        id: BlockId(3),
        rect: RectMm::new(150.0, 40.0, 16.0, 16.0),
        what: BlockWhat::Turn { clockwise: true, weight_pt: 2.0 },
    });
    let h = canvas(sheet, None, PageTool::Select);
    assert!(has(&h, "Turn sign 1 · clockwise"));

    let steps: Vec<(StepId, String)> = Vec::new();
    let mut h = harness(egui::vec2(300.0, 700.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps {
            turn: Some(view::TurnProps { clockwise: true, weight_pt: 2.0 }),
            ..BlockProps::plain("Turn sign", "Page 12 · by step 40".into(), &steps)
        };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "Page 12 · by step 40"));
    h.get_by_label("Anticlockwise").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::TurnWay(false)));
}

#[test]
fn an_image_files_properties_say_what_it_is_and_free_its_shape() {
    let steps: Vec<(StepId, String)> = Vec::new();
    let mut h = harness(egui::vec2(300.0, 700.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps {
            file: Some(view::FileProps { name: "logo.png".into(), pixels: (800, 400), keep_aspect: true }),
            ..BlockProps::plain("Image file", "Page 1 · right".into(), &steps)
        };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "logo.png") && has(&h, "800 × 400"));
    h.get_by_label("Keep its shape").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::KeepAspect(false)));
}

#[test]
fn a_ruler_is_named_by_its_length_and_its_properties_set_it() {
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView { id: BlockId(4), rect: RectMm::new(20.0, 150.0, 86.0, 13.0), what: BlockWhat::Ruler { studs: 10 } });
    let h = canvas(sheet, None, PageTool::Select);
    assert!(has(&h, "Ruler 1 · 10 studs"));

    let steps: Vec<(StepId, String)> = Vec::new();
    let h = harness(egui::vec2(300.0, 700.0), None, move |ui, out: &mut Option<BlockAction>| {
        let props = BlockProps { ruler: Some(10), ..BlockProps::plain("Ruler", "Page 3 · bottom".into(), &steps) };
        if let Some(action) = view::block_props(ui, props) {
            *out = Some(action);
        }
    });
    assert!(has(&h, "Actual size: 80 mm long, 8 mm a stud. It measures true when the page is printed at 100%."));
    assert!(!has(&h, "Size"), "a ruler's size is its length");

    let mut bar = harness(egui::vec2(600.0, 120.0), None, |ui, out: &mut Option<PageTool>| {
        if let Some(t) = view::object_toolbar(ui, PageTool::Select, &[]) {
            *out = Some(t);
        }
    });
    bar.get_by_label("Ruler").click();
    bar.run();
    assert_eq!(*bar.state(), Some(PageTool::Ruler));
}

#[test]
fn the_toolbar_offers_a_turn_sign_and_an_image_file() {
    let mut h = harness(egui::vec2(600.0, 120.0), None, |ui, out: &mut Option<PageTool>| {
        if let Some(t) = view::object_toolbar(ui, PageTool::Select, &[]) {
            *out = Some(t);
        }
    });
    h.get_by_label("Turn sign").click();
    h.run();
    assert_eq!(*h.state(), Some(PageTool::Turn));
    h.get_by_label("Image file").click();
    h.run();
    assert_eq!(*h.state(), Some(PageTool::File));
}

// -- editing a page by hand, paper and resolution (08-19, 08-20) ----------------------

use litor_build::instructions::{CustomSheet, Order, PageSize, Piece, SizeUnit};

fn arrange_harness(
    props: impl Fn(&[(StepId, String)]) -> BlockProps<'_> + 'static,
) -> Harness<'static, Option<BlockAction>> {
    let steps: Vec<(StepId, String)> = vec![(StepId(3), "Step 4".to_owned())];
    harness(egui::vec2(320.0, 900.0), None, move |ui, out: &mut Option<BlockAction>| {
        if let Some(action) = view::block_props(ui, props(&steps)) {
            *out = Some(action);
        }
    })
}

#[test]
fn a_step_blocks_number_parts_box_and_picture_are_chosen_one_by_one() {
    let mut h = arrange_harness(|steps| BlockProps {
        step: Some((StepId(3), "Step 4".into())),
        pieces: Some(view::PiecesProps { current: None, moved: false }),
        ..BlockProps::plain("Step block", "Page 3 · left".into(), steps)
    });
    for label in ["Arrange", "Move", "Back to automatic"] {
        assert!(has(&h, label), "{label} is missing");
    }
    assert!(h.get_by_label("Back to automatic").accesskit_node().is_disabled(), "nothing moved, nothing to put back");
    h.get_by_label("Move").click();
    h.run();
    h.get_by_label("Step picture").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Piece(Some(Piece::Picture))));

    let mut h = arrange_harness(|steps| BlockProps {
        step: Some((StepId(3), "Step 4".into())),
        pieces: Some(view::PiecesProps { current: Some(Piece::Number), moved: true }),
        ..BlockProps::plain("Step block", "Page 3 · left".into(), steps)
    });
    h.get_by_label("Back to automatic").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ResetPieces));
}

#[test]
fn a_block_that_is_not_a_step_goes_up_and_down_the_stack() {
    let mut h = arrange_harness(|steps| BlockProps {
        order: Some([true, true, false, false]),
        ..BlockProps::plain("Box", "Page 3 · left".into(), steps)
    });
    assert!(has(&h, "Order"));
    assert!(h.get_by_label("Send backward").accesskit_node().is_disabled(), "already at the back");
    assert!(h.get_by_label("Send to back").accesskit_node().is_disabled());
    h.get_by_label("Bring to front").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Order(Order::Front)));
    h.get_by_label("Bring forward").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::Order(Order::Forward)));
    // A step block has no order of its own to set.
    let h = arrange_harness(|steps| BlockProps {
        step: Some((StepId(3), "Step 4".into())),
        ..BlockProps::plain("Step block", "Page 3 · left".into(), steps)
    });
    assert!(!has(&h, "Order"));
}

struct PageState {
    arrange: view::PageArrange,
    asked: Option<view::PageAction>,
}

fn page_harness(arrange: view::PageArrange) -> Harness<'static, PageState> {
    harness(egui::vec2(320.0, 1100.0), PageState { arrange, asked: None }, |ui, s: &mut PageState| {
        if let Some(a) = view::page_props(ui, "Page 4 · Steps 3-4", "2 steps per page", 2, None, &s.arrange) {
            s.asked = Some(a);
        }
    })
}

#[test]
fn a_page_has_a_paper_colour_a_grid_and_a_way_back_to_the_layout() {
    use litor_desktop::ui::instructions::PageAction;
    let mut h = page_harness(view::PageArrange::default());
    for label in ["Paper colour", "Snap to grid", "Add to this page", "Layout by hand", "Reset page to auto layout"] {
        assert!(has(&h, label), "{label} is missing");
    }
    assert!(h.get_by_label("Reset page to auto layout").accesskit_node().is_disabled(), "a page as the layout made it has nothing to reset");
    assert!(!has(&h, "Use this colour on every page"), "white is every page's already");
    h.get_by_label("Cream").click();
    h.run();
    assert_eq!(h.state().asked, Some(PageAction::Background(Some([250, 244, 224]))));
    h.get_by_label("Text box").click();
    h.run();
    assert_eq!(h.state().asked, Some(PageAction::AddText));
    h.get_by_label("Image…").click();
    h.run();
    assert_eq!(h.state().asked, Some(PageAction::AddImage));

    // Coloured, gridded and moved by hand.
    let mut h = page_harness(view::PageArrange { background: Some([250, 244, 224]), grid_mm: Some(5.0), hand_made: true });
    assert_eq!(h.state().arrange.grid_mm, Some(5.0));
    h.get_by_label("Paper white").click();
    h.run();
    assert_eq!(h.state().asked, Some(PageAction::Background(None)));
    h.get_by_label("Use this colour on every page").click();
    h.run();
    assert_eq!(h.state().asked, Some(PageAction::BackgroundAll(Some([250, 244, 224]))));
    h.get_by_label("Reset page to auto layout").click();
    h.run();
    assert_eq!(h.state().asked, Some(PageAction::Reset));
    h.get_by_label("Grid spacing").click();
    h.run();
    h.get_by_label("10 mm").click();
    h.run();
    assert_eq!(h.state().asked, Some(PageAction::Grid(Some(10.0))));
}

#[test]
fn page_setup_offers_every_paper_and_a_custom_one_in_either_unit() {
    let setup = print::PageSetup { preset: PagePreset::default(), styles: Default::default(), lang: litor_desktop::i18n::Lang::En };
    let mut h = harness(egui::vec2(900.0, 900.0), (setup, None), |ui, s: &mut (print::PageSetup, Option<print::SetupAction>)| {
        if let Some(a) = print::page_setup(ui.ctx(), &mut s.0) {
            s.1 = Some(a);
        }
    });
    assert!(!has(&h, "Sheet width"), "only a custom sheet has its own sides");
    h.get_by_label("A4").click();
    h.run();
    for size in ["A3", "A5", "B5", "Letter", "Legal", "Tabloid", "Square", "Custom"] {
        assert!(has(&h, size), "{size} is missing from the list");
    }
    h.get_by_label("A3").click();
    h.run();
    assert_eq!(h.state().0.preset.size, PageSize::A3);
    h.get_by_label("A3").click();
    h.run();
    h.get_by_label("Custom").click();
    h.run();
    assert_eq!(h.state().0.preset.size, PageSize::Custom);
    assert!(has(&h, "Sheet width") && has(&h, "Sheet height"));
    h.get_by_label("in").click();
    h.run();
    assert_eq!(h.state().0.preset.custom.unit, SizeUnit::Inch);
    assert_eq!(h.state().0.preset.custom, CustomSheet { unit: SizeUnit::Inch, ..CustomSheet::default() }, "the size itself stays");
    // The margins: one, or each side its own.
    h.get_by_label("Same on all sides").click();
    h.run();
    assert!(h.state().0.preset.margins.is_some());
    let margins = h.state().0.preset.margins.expect("each side has its own now");
    assert_eq!(margins, litor_build::instructions::Margins::all(h.state().0.preset.margin_mm));
    h.get_by_label("Same on all sides").click();
    h.run();
    assert_eq!(h.state().0.preset.margins, None);
}

#[test]
fn export_offers_a_dpi_of_your_own_and_never_a_page_too_large_to_draw() {
    let mut h = export(Vec::new(), "/tmp/Voltron - Full build.pdf");
    assert!(!has(&h, "Dots per inch"), "the two fixed qualities have no dial");
    h.get_by_label("Custom").click();
    h.run();
    assert_eq!(h.state().settings.quality, print::Quality::Custom);
    assert!(has(&h, "Dots per inch"));
    // The choice is the dpi, held to what can be drawn.
    let mut s = h.state().settings.clone();
    let a4 = (297.0, 210.0);
    s.custom_dpi = 450;
    assert_eq!(s.dpi(a4), 450.0);
    s.custom_dpi = 9_000;
    assert_eq!(s.dpi(a4), 600.0, "no finer than {} dpi", print::DPI_MAX);
    s.custom_dpi = 1;
    assert_eq!(s.dpi(a4), 72.0);
    s.custom_dpi = 600;
    let poster = (1000.0, 1000.0);
    let fitted = s.dpi(poster);
    assert!(fitted < 600.0 && fitted >= 72.0, "{fitted}");
    let (w, h_px) = (poster.0 / 25.4 * fitted, poster.1 / 25.4 * fitted);
    assert!(f64::from(w) * f64::from(h_px) <= print::PAGE_PIXELS_MAX, "{w} x {h_px}");
    s.quality = print::Quality::Screen;
    assert_eq!(s.dpi(a4), 150.0);
}

#[test]
fn a_piece_dragged_on_the_page_is_asked_for_as_a_piece_not_a_block() {
    let style = BlockStyle::default();
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView {
        id: BlockId(5),
        rect: RectMm::new(20.0, 20.0, 160.0, 150.0),
        what: BlockWhat::Step { number: 4, style: style.clone(), parts: vec![Tile::new(None, 2)], picture: Picture::Pending, arrows: Vec::new() },
    });
    let laid = view::step_layout(RectMm::new(20.0, 20.0, 160.0, 150.0), &style, 4, 1);
    let state = CanvasState { sheet, selected: Some(BlockId(5)), tool: PageTool::Select, last: None, zoom: 0.0 };
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut h = Harness::<CanvasState>::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut CanvasState| {
                let (action, zoom) = view::canvas(
                    ui,
                    CanvasIn { sheet: &s.sheet, selected: s.selected, tool: s.tool, editing: None, piece: Some(Piece::Picture) },
                );
                s.zoom = zoom;
                if action.is_some() {
                    s.last = action;
                }
            },
            state,
        );
    h.run();
    let zoom = h.state().zoom;
    let block = h.get_by_label("Step 4 block").rect();
    // The sheet's top left, from the block: 20 mm in.
    let origin = block.left_top() - egui::vec2(20.0 * zoom, 20.0 * zoom);
    let at = |p: [f32; 2]| origin + egui::vec2(p[0] * zoom, p[1] * zoom);
    let inside = at([laid.picture.x + laid.picture.w / 2.0, laid.picture.y + laid.picture.h / 2.0]);
    let end = inside + egui::vec2(-10.0 * zoom, 0.0);
    h.hover_at(inside);
    h.drag_at(inside);
    h.run();
    for t in [0.4, 1.0] {
        h.hover_at(inside + (end - inside) * t);
        h.run();
    }
    let Some(CanvasAction::Piece { id, piece, rect, .. }) = h.state().last else { panic!("{:?}", h.state().last) };
    assert_eq!((id, piece), (BlockId(5), Piece::Picture));
    assert!((rect.w - laid.picture.w).abs() < 1e-3 && (rect.h - laid.picture.h).abs() < 1e-3, "a move keeps the size: {rect:?}");
    assert!(rect.x < laid.picture.x - 1.0, "it moved left: {rect:?} from {:?}", laid.picture);
    h.drop_at(end);
    h.run();
}

// -- leaving things off one step's page, and picking its pieces on the page ---------------

#[test]
fn a_step_block_leaves_off_its_number_box_picture_or_a_single_part() {
    use litor_desktop::ui::instructions::TileRow;
    use litor_model::PartId;
    let tiles = vec![
        TileRow { part: PartId(3), color: 4, name: "Brick 2 x 4".into(), count: 3, shown: true },
        TileRow { part: PartId(9), color: 1, name: "Plate 1 x 2".into(), count: 2, shown: false },
    ];
    let mut h = arrange_harness(move |steps| BlockProps {
        step: Some((StepId(3), "Step 4".into())),
        pieces: Some(view::PiecesProps { current: None, moved: true }),
        tiles: tiles.clone(),
        ..BlockProps::plain("Step block", "Page 3 · left".into(), steps)
    });
    for label in ["Shown on the page", "Show step number", "Show new parts", "Show step picture", "Brick 2 x 4 · 3x", "Plate 1 x 2 · 2x"] {
        assert!(has(&h, label), "{label} is missing");
    }
    h.get_by_label("Show step picture").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ShowPicture(false)));
    h.get_by_label("Show step number").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ShowNumber(false)));
    h.get_by_label("Brick 2 x 4 · 3x").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ShowTile { part: PartId(3), color: 4, shown: false }));
    h.get_by_label("Plate 1 x 2 · 2x").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ShowTile { part: PartId(9), color: 1, shown: true }));
    // Something is off: Back to automatic is there to put it back.
    assert!(!h.get_by_label("Back to automatic").accesskit_node().is_disabled());
    h.get_by_label("Back to automatic").click();
    h.run();
    assert_eq!(*h.state(), Some(BlockAction::ResetPieces));

    // With the parts box off its lines cannot be picked, and the picture is a tick.
    let h = arrange_harness(|steps| BlockProps {
        step: Some((StepId(3), "Step 4".into())),
        show_parts: false,
        show_picture: false,
        tiles: vec![TileRow { part: PartId(3), color: 4, name: "Brick 2 x 4".into(), count: 3, shown: true }],
        pieces: Some(view::PiecesProps::default()),
        ..BlockProps::plain("Step block", "Page 3 · left".into(), steps)
    });
    assert!(h.get_by_label("Brick 2 x 4 · 3x").accesskit_node().is_disabled());
    assert!(h.get_by_label("Back to automatic").accesskit_node().is_disabled(), "the props say nothing is moved");
}

struct PieceCanvas {
    sheet: SheetView,
    selected: Option<BlockId>,
    piece: Option<Piece>,
    last: Option<CanvasAction>,
    zoom: f32,
}

/// A canvas whose selection follows what it asks for, as the app's does.
fn piece_canvas(style: BlockStyle, piece: Option<Piece>) -> Harness<'static, PieceCanvas> {
    let mut sheet = SheetView::blank((297.0, 210.0), 3);
    sheet.blocks.push(BlockView {
        id: BlockId(5),
        rect: RectMm::new(20.0, 20.0, 160.0, 150.0),
        what: BlockWhat::Step {
            number: 4,
            style,
            parts: vec![Tile::new(None, 2), Tile::new(None, 5)],
            picture: Picture::Pending,
            arrows: Vec::new(),
        },
    });
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut h = Harness::<PieceCanvas>::builder()
        .with_size(egui::vec2(900.0, 700.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut PieceCanvas| {
                let (action, zoom) = view::canvas(
                    ui,
                    CanvasIn { sheet: &s.sheet, selected: s.selected, tool: PageTool::Select, editing: None, piece: s.piece },
                );
                s.zoom = zoom;
                if let Some(action) = action {
                    match action {
                        CanvasAction::Select(block) => {
                            s.selected = block;
                            s.piece = None;
                        }
                        CanvasAction::SelectPiece { piece, .. } => s.piece = piece,
                        _ => {}
                    }
                    s.last = Some(action);
                }
            },
            PieceCanvas { sheet, selected: Some(BlockId(5)), piece, last: None, zoom: 0.0 },
        );
    h.run();
    h
}

#[test]
fn a_click_on_a_pieces_of_the_selected_step_block_picks_that_piece() {
    let mut h = piece_canvas(BlockStyle::default(), None);
    for label in ["Step number", "Parts box", "Step picture"] {
        assert!(has(&h, label), "{label} can be clicked on the page");
    }
    h.get_by_label("Step number").click();
    h.run();
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: Some(Piece::Number) }));
    assert_eq!(h.state().piece, Some(Piece::Number));
    assert_eq!(h.get_by_label("Step number").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True), "the piece in hand says so");
    h.get_by_label("Parts box").click();
    h.run();
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: Some(Piece::Parts) }));
    h.get_by_label("Step picture").click();
    h.run();
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: Some(Piece::Picture) }));
}

/// A click at a point on the sheet, in millimetres.
fn click_mm(h: &mut Harness<'static, PieceCanvas>, mm: [f32; 2]) {
    let zoom = h.state().zoom;
    let block = h.get_by_label("Step 4 block").rect();
    let origin = block.left_top() - egui::vec2(20.0 * zoom, 20.0 * zoom);
    let at = origin + egui::vec2(mm[0] * zoom, mm[1] * zoom);
    h.hover_at(at);
    h.run_steps(2);
    let press = |pressed| egui::Event::PointerButton { pos: at, button: egui::PointerButton::Primary, pressed, modifiers: Default::default() };
    h.event(press(true));
    h.event(press(false));
    h.run_steps(3);
}

#[test]
fn a_click_is_taken_by_the_piece_painted_on_top_where_pieces_overlap() {
    // The picture stretched over the whole block runs under the number and
    // the box, which are painted over it: where they overlap, the click is
    // theirs; elsewhere it is the picture's.
    let style = BlockStyle {
        pieces: litor_build::instructions::Pieces { picture: Some([0.0, 0.0, 1.0, 1.0]), ..Default::default() },
        ..BlockStyle::default()
    };
    let rect = RectMm::new(20.0, 20.0, 160.0, 150.0);
    let laid = view::step_layout(rect, &style, 4, 2);
    let (number, parts) = (laid.number.expect("a number"), laid.callout.expect("a box"));
    let mut h = piece_canvas(style, None);
    click_mm(&mut h, [number.x + number.w / 2.0, number.y + number.h / 2.0]);
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: Some(Piece::Number) }), "{number:?}");
    click_mm(&mut h, [parts.x + parts.w / 2.0, parts.y + parts.h / 2.0]);
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: Some(Piece::Parts) }), "{parts:?}");
    click_mm(&mut h, [rect.x + rect.w - 10.0, rect.y + rect.h - 10.0]);
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: Some(Piece::Picture) }));
}

#[test]
fn a_piece_left_off_the_page_is_not_there_to_be_clicked() {
    let style = BlockStyle { show_number: false, hide_picture: true, ..BlockStyle::default() };
    let h = piece_canvas(style, None);
    assert!(!has(&h, "Step number"), "no number is painted");
    assert!(!has(&h, "Step picture"), "no picture is painted");
    assert!(has(&h, "Parts box"));
    let laid = view::step_layout(RectMm::new(20.0, 20.0, 160.0, 150.0), &BlockStyle { hide_picture: true, ..BlockStyle::default() }, 4, 2);
    assert!(!laid.picture_shown);
}

#[test]
fn esc_goes_from_a_piece_to_its_block_and_then_lets_go() {
    let mut h = piece_canvas(BlockStyle::default(), Some(Piece::Parts));
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: None }));
    assert_eq!(h.state().piece, None);
    assert_eq!(h.state().selected, Some(BlockId(5)), "the block is still the selection");
    h.key_press(egui::Key::Escape);
    h.run();
    assert_eq!(h.state().last, Some(CanvasAction::Select(None)));
}

#[test]
fn the_bare_paper_of_the_block_takes_a_piece_back_to_the_block() {
    // The picture put in the block's top half leaves its bottom bare.
    let style = BlockStyle {
        pieces: litor_build::instructions::Pieces { picture: Some([0.0, 0.0, 1.0, 0.5]), ..Default::default() },
        ..BlockStyle::default()
    };
    let mut h = piece_canvas(style, Some(Piece::Number));
    click_mm(&mut h, [100.0, 20.0 + 150.0 * 0.85]);
    assert_eq!(h.state().last, Some(CanvasAction::SelectPiece { id: BlockId(5), piece: None }));
    assert_eq!(h.state().piece, None);
    // And with no piece in hand it keeps the block selected as it was.
    click_mm(&mut h, [100.0, 20.0 + 150.0 * 0.85]);
    assert_eq!(h.state().last, Some(CanvasAction::Select(Some(BlockId(5)))));
    assert_eq!(h.state().selected, Some(BlockId(5)));
}
