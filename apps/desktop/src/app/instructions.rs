//! INSTRUCTIONS — the app side of `ui::instructions`.
//!
//! A manual is a document made from the build's steps (IA V1.1). The steps
//! stay the model's: reordering, splitting or merging them here goes through
//! the same step edits BUILD uses, and Page Designer never edits the model at
//! all — "Edit in BUILD" is the way there. The documents live in
//! `LitorApp::manuals`, are saved with the project, and change through the
//! side undo like poses do.
//!
//! **A model change never rewrites a document.** A card says the model has
//! moved on; Review changes says how, and only "Update document" brings the
//! pages back in line.
//!
//! The seams for the next part: `ui::instructions::BlockWhat` already draws
//! text, arrows and pictures, so adding them is a toolbar and a drag;
//! Preview and Export… are drawn greyed with their reason; the pictures here
//! are made one a frame by `manual_pictures`, which is the place a PDF
//! export would ask for them at print resolution.

use std::collections::{HashMap, HashSet};

use egui::{Align2, vec2};
use litor_build::instructions::{
    self as ins, BlockId, BlockKind, Change, DocumentId, InstructionDocument, PageId, PageLayout, RectMm, SectionId,
};
use litor_model::{PartId, StepId};

use super::shell::BottomTab;
use super::steps_panel::StepAction;
use super::{LitorApp, Tab};
use crate::theme;
use crate::ui::instructions::{
    self as view, BarAction, BlockAction, BlockWhat, CanvasAction, DocsAction, Mode, OutlineAction, Picture,
    ReviewAction, StepPropsAction,
};

/// A page picture's resolution: pixels per millimetre of paper. About 76
/// dpi — enough for the screen; a PDF would ask for more.
const PICTURE_PX_PER_MM: f32 = 3.0;
/// The largest side of a page picture, in pixels.
const PICTURE_MAX: f32 = 960.0;
/// A step adding more than this is worth splitting.
const BIG_STEP: usize = 60;
/// The cover picture on a document's card.
const COVER: (u32, u32) = (600, 340);
/// How much an earlier step's parts are pushed back in Steps.
const DIM: f32 = 0.55;

/// Which picture: of the model through a step (or finished), from a view,
/// at a size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct PictureKey {
    step: Option<StepId>,
    camera: Option<[u32; 6]>,
    size: (u32, u32),
}

/// A picture made, and the model revision it was made at.
struct Made {
    revision: u64,
    texture: egui::TextureHandle,
}

/// INSTRUCTIONS' own state.
#[derive(Default)]
pub struct ManualView {
    /// The document open, if one is; the documents page otherwise.
    open: Option<DocumentId>,
    mode: Mode,
    /// The page on the canvas.
    page: Option<PageId>,
    /// The block selected on it.
    block: Option<BlockId>,
    /// Sections folded away in the outline.
    collapsed: HashSet<SectionId>,
    /// A document whose Review changes is open.
    review: Option<DocumentId>,
    /// How large the page was drawn last frame, points per millimetre.
    zoom: Option<f32>,
    pictures: HashMap<PictureKey, Made>,
    /// Pictures asked for this frame, most wanted first.
    wanted: Vec<PictureKey>,
    /// Pictures that could not be made, and at which revision.
    failed: HashSet<(PictureKey, u64)>,
    /// The note box's own text, and its step.
    note: String,
    note_for: Option<StepId>,
    /// A text block's own text, and its block.
    text: String,
    text_for: Option<BlockId>,
}

impl ManualView {
    /// Open a document in a mode.
    fn open(&mut self, id: DocumentId, mode: Mode) {
        self.open = Some(id);
        self.mode = mode;
        self.page = None;
        self.block = None;
    }
}

/// A colour as an earlier step's parts are drawn in Steps: towards grey.
pub fn dimmed(c: [f32; 4]) -> [f32; 4] {
    let grey = 0.32;
    [c[0] + (grey - c[0]) * DIM, c[1] + (grey - c[1]) * DIM, c[2] + (grey - c[2]) * DIM, c[3]]
}

fn camera_bits(c: Option<[f32; 6]>) -> Option<[u32; 6]> {
    c.map(|c| c.map(f32::to_bits))
}

impl LitorApp {
    // -- reading ---------------------------------------------------------------

    fn manual_index(&self) -> Option<usize> {
        let id = self.manual.open?;
        self.manuals.iter().position(|d| d.id == id)
    }

    fn manual_doc(&self) -> Option<&InstructionDocument> {
        self.manual_index().map(|i| &self.manuals[i])
    }

    /// A document is open, rather than the documents page.
    pub(super) fn manual_is_open(&self) -> bool {
        self.manual_index().is_some()
    }

    /// Steps: what the step adds is marked.
    pub(super) fn manual_highlights_new(&self) -> bool {
        self.manual.mode == Mode::Steps && self.manual_doc().is_none_or(|d| d.highlight_new)
    }

    /// Steps: this part, from an earlier step, is drawn pushed back.
    pub(super) fn manual_dims(&self, inst: &litor_model::PartInstance) -> bool {
        if self.tab != Tab::Instructions || self.manual.mode != Mode::Steps {
            return false;
        }
        if !self.manual_doc().is_some_and(|d| d.dim_earlier) {
            return false;
        }
        let model = self.workspace.model();
        let current = model.step_index(self.current_step).unwrap_or(0);
        model.part_step_index(inst).is_some_and(|i| i < current)
    }

    /// The step's number in the build, from 1.
    fn step_number(&self, step: StepId) -> Option<usize> {
        self.workspace.model().step_index(step).map(|i| i + 1)
    }

    /// Open a step in Steps: the current step, seen from its saved view, or
    /// framed on what is built by then from the angle its picture is taken
    /// from — what the viewport shows is what the page prints.
    pub(super) fn manual_go_to_step(&mut self, step: StepId) {
        self.go_to_step(step);
        let model = self.workspace.model();
        if model.step(step).is_some_and(|s| s.camera.is_some()) || self.camera_locked() {
            return;
        }
        let Some(last) = model.step_index(step) else { return };
        let bounds = model
            .iter()
            .filter(|i| model.part_step_index(i).is_some_and(|n| n <= last))
            .map(|i| i.aabb(self.catalog.size(i.part).extent()))
            .reduce(|a, b| a.union(b));
        if let Some(b) = bounds {
            let (w, h) = self.renderer.size();
            let default = crate::camera::OrbitCamera::default();
            self.camera.yaw = default.yaw;
            self.camera.pitch = default.pitch;
            self.camera.frame(glam::Vec3::from(b.min), glam::Vec3::from(b.max), w as f32 / h.max(1) as f32);
        }
    }

    // -- changing a document -------------------------------------------------

    /// Change the open document, as one undoable step. `key` folds
    /// consecutive changes of the same thing into one, as a slider does.
    fn manual_edit(&mut self, label: &'static str, key: u64, change: impl FnOnce(&mut InstructionDocument, &litor_model::Model)) {
        let Some(index) = self.manual_index() else { return };
        self.side_edit(label, key);
        change(&mut self.manuals[index], self.workspace.model());
        self.touched();
    }

    /// A title no other document has: "Full build", "Full build 2".
    fn unused_title(&self, base: &str) -> String {
        let taken = |t: &str| self.manuals.iter().any(|d| d.title == t);
        if !taken(base) {
            return base.to_owned();
        }
        (2..).map(|n| format!("{base} {n}")).find(|t| !taken(t)).unwrap_or_else(|| base.to_owned())
    }

    fn next_document_id(&self) -> DocumentId {
        DocumentId(self.manuals.iter().map(|d| d.id.0 + 1).max().unwrap_or(0))
    }

    /// Add a document and open it.
    fn manual_add(&mut self, mut doc: InstructionDocument, mode: Mode) {
        doc.id = self.next_document_id();
        doc.source.revision = self.doc_revision_saved;
        self.side_edit("New instructions", 0);
        let id = doc.id;
        let title = doc.title.clone();
        self.manuals.push(doc);
        self.touched();
        self.manual.open(id, mode);
        self.status = format!("{title} made from {} steps.", self.workspace.model().steps().len());
    }

    fn docs_action(&mut self, action: DocsAction) {
        match action {
            DocsAction::Create(template) => {
                let mut doc = ins::create_from_steps(self.workspace.model(), template);
                doc.title = self.unused_title("Full build");
                if let Some(cover) = doc.pages.first_mut()
                    && let Some(text) = cover.blocks.iter_mut().find_map(|b| match &mut b.kind {
                        BlockKind::Text { text } => Some(text),
                        _ => None,
                    })
                {
                    *text = self.model_name();
                }
                self.manual_add(doc, Mode::Pages);
            }
            DocsAction::Blank => {
                let mut doc = InstructionDocument::blank(self.workspace.model());
                doc.title = self.unused_title("Untitled instructions");
                self.manual_add(doc, Mode::Pages);
            }
            DocsAction::Open(id) => self.manual.open(id, Mode::Pages),
            DocsAction::Review(id) => self.manual.review = Some(id),
            DocsAction::Duplicate(id) => {
                let Some(doc) = self.manuals.iter().find(|d| d.id == id).cloned() else { return };
                let mut copy = doc;
                copy.id = self.next_document_id();
                copy.title = self.unused_title(&format!("{} copy", copy.title));
                copy.exported = None;
                self.side_edit("Duplicate instructions", 0);
                self.manuals.push(copy);
                self.touched();
            }
            DocsAction::Delete(id) => {
                let Some(index) = self.manuals.iter().position(|d| d.id == id) else { return };
                self.side_edit("Delete instructions", 0);
                let gone = self.manuals.remove(index);
                self.touched();
                self.status = format!("Deleted {} · Cmd+Z brings it back.", gone.title);
            }
            DocsAction::OpenSteps => {
                self.tab = Tab::Build;
                self.shell.show(Tab::Build, BottomTab::Steps);
            }
        }
    }

    // -- pictures --------------------------------------------------------------

    /// The size, in pixels, of a picture for a rectangle of paper.
    fn picture_size(rect: RectMm) -> (u32, u32) {
        let (w, h) = (rect.w * PICTURE_PX_PER_MM, rect.h * PICTURE_PX_PER_MM);
        let shrink = (PICTURE_MAX / w.max(h).max(1.0)).min(1.0);
        // Rounded to eights so a block nudged by a millimetre keeps its picture.
        let round = |v: f32| (((v * shrink) / 8.0).round() as u32 * 8).max(32);
        (round(w), round(h))
    }

    /// A picture of the model through `step` (finished, with `None`), from
    /// a view or framed to fit. Asked for this frame; one that is out of date
    /// is shown until its new one is made.
    fn manual_picture(&mut self, step: Option<StepId>, camera: Option<[f32; 6]>, size: (u32, u32), first: bool) -> Picture {
        let key = PictureKey { step, camera: camera_bits(camera), size };
        let revision = self.workspace.revision();
        let made = self.manual.pictures.get(&key);
        let fresh = made.is_some_and(|m| m.revision == revision);
        if !fresh && !self.manual.failed.contains(&(key, revision)) && !self.manual.wanted.contains(&key) {
            if first {
                self.manual.wanted.insert(0, key);
            } else {
                self.manual.wanted.push(key);
            }
        }
        match made {
            Some(m) => Picture::Ready(m.texture.id(), vec2(size.0 as f32, size.1 as f32)),
            None => Picture::Pending,
        }
    }

    /// Make the most wanted picture, one a frame, and ask for another frame
    /// while any are left.
    fn manual_pictures(&mut self, ctx: &egui::Context) {
        let wanted = std::mem::take(&mut self.manual.wanted);
        let Some(key) = wanted.first().copied() else { return };
        let revision = self.workspace.revision();
        match self.render_manual_picture(key) {
            Some(pixels) => {
                let image = egui::ColorImage::from_rgba_unmultiplied([key.size.0 as usize, key.size.1 as usize], &pixels);
                let name = format!("litor.manual.{:?}.{}x{}", key.step.map(|s| s.0), key.size.0, key.size.1);
                let texture = ctx.load_texture(name, image, egui::TextureOptions::LINEAR);
                self.manual.pictures.insert(key, Made { revision, texture });
                // Pictures of a model that has moved on, at sizes no block
                // has any more, are let go once there are many.
                if self.manual.pictures.len() > 160 {
                    self.manual.pictures.retain(|_, m| m.revision == revision);
                }
            }
            None => {
                self.manual.failed.retain(|(_, at)| *at == revision);
                self.manual.failed.insert((key, revision));
            }
        }
        if wanted.len() > 1 {
            ctx.request_repaint();
        }
    }

    /// Render one picture: the model as built through the step, unposed and
    /// every part shown, cut out of its background.
    fn render_manual_picture(&self, key: PictureKey) -> Option<Vec<u8>> {
        let model = self.workspace.model();
        let last = match key.step {
            Some(step) => Some(model.step_index(step)?),
            None => None,
        };
        let mut grouped: HashMap<PartId, Vec<litor_render::Instance>> = HashMap::new();
        let mut bounds: Option<litor_model::Aabb> = None;
        for inst in model.iter() {
            if let Some(last) = last
                && model.part_step_index(inst).is_some_and(|i| i > last)
            {
                continue;
            }
            let extent = self.catalog.size(inst.part).extent();
            let b = inst.aabb(extent);
            bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
            let colour = self.catalog.color(inst.color);
            grouped.entry(inst.part).or_default().push(
                litor_render::Instance::new(inst.model_matrix(extent), colour.linear(), 0)
                    .with_material(litor_render::material_of(colour.material)),
            );
        }
        let bounds = bounds?;
        let mut scene = litor_photo::Scene::default();
        // Cut out, so the picture is printed on the page's own white.
        scene.backdrop = litor_photo::Backdrop::Transparent;
        let mut camera = crate::camera::OrbitCamera { fov_y: scene.lens.vertical_fov(), ..Default::default() };
        match key.camera {
            Some(bits) => {
                let c = bits.map(f32::from_bits);
                camera.target = glam::Vec3::new(c[0], c[1], c[2]);
                camera.yaw = c[3];
                camera.pitch = c[4];
                camera.distance = c[5];
            }
            None => {
                let aspect = key.size.0 as f32 / key.size.1.max(1) as f32;
                camera.frame(glam::Vec3::from(bounds.min), glam::Vec3::from(bounds.max), aspect);
            }
        }
        crate::ui::photo::render_photo(
            &self.device,
            &self.queue,
            &self.catalog,
            &(grouped, Some(bounds)),
            &scene,
            &camera,
            key.size,
            None,
        )
        .ok()
    }

    /// A part's picture for a parts box, asked for if it is not drawn yet.
    fn part_picture(&mut self, part: PartId) -> Option<egui::TextureId> {
        let texture = self.thumbnails.get(part);
        if texture.is_none() {
            self.thumbnails.request(part);
        }
        texture
    }

    fn callout(&mut self, step: Option<StepId>) -> view::Callout {
        let lines = ins::parts_list(self.workspace.model(), step);
        lines.into_iter().map(|l| (self.part_picture(l.part), l.count)).collect()
    }

    /// A page, resolved against the model: numbers, parts and pictures.
    fn sheet_view(&mut self, doc: &InstructionDocument, index: usize, first: bool) -> view::SheetView {
        let page = &doc.pages[index];
        let mut blocks = Vec::new();
        for block in &page.blocks {
            let what = match &block.kind {
                BlockKind::Step { step } => match self.step_number(*step) {
                    None => BlockWhat::Missing,
                    Some(number) => {
                        let parts = self.callout(Some(*step));
                        let layout = view::step_layout(block.rect, &block.style, number, parts.len());
                        let camera = block.style.camera.or_else(|| self.workspace.model().step(*step).and_then(|s| s.camera));
                        let picture = self.manual_picture(Some(*step), camera, Self::picture_size(layout.picture), first);
                        BlockWhat::Step { number, style: block.style, parts, picture }
                    }
                },
                BlockKind::Text { text } => BlockWhat::Text { text: text.clone(), pt: block.style.text_pt },
                BlockKind::PartsList { step } => BlockWhat::PartsList { parts: self.callout(*step) },
                BlockKind::Image { step } => {
                    if step.is_some_and(|s| self.step_number(s).is_none()) {
                        BlockWhat::Missing
                    } else {
                        let picture = self.manual_picture(*step, block.style.camera, Self::picture_size(block.rect), first);
                        BlockWhat::Image { picture }
                    }
                }
                BlockKind::Arrow { from, to } => BlockWhat::Arrow { from: *from, to: *to },
            };
            blocks.push(view::BlockView { id: block.id, rect: block.rect, what });
        }
        view::SheetView { size_mm: doc.preset.dimensions_mm(), number: index + 1, blocks }
    }

    /// "Cover", "Parts list", "Steps 8-9", "Step 10".
    fn page_caption(&self, doc: &InstructionDocument, index: usize) -> String {
        let page = &doc.pages[index];
        let what = match page.layout {
            PageLayout::Cover => "Cover".to_owned(),
            PageLayout::PartsList => "Parts list".to_owned(),
            PageLayout::Steps { .. } | PageLayout::Blank => {
                let numbers: Vec<usize> = page.steps().filter_map(|s| self.step_number(s)).collect();
                match (numbers.iter().min(), numbers.iter().max()) {
                    (Some(a), Some(b)) if a == b => format!("Step {a}"),
                    (Some(a), Some(b)) => format!("Steps {a}-{b}"),
                    _ if page.layout.is_steps() => "Steps gone".to_owned(),
                    _ => "Blank".to_owned(),
                }
            }
        };
        format!("{} · {what}", index + 1)
    }

    /// The page on the canvas: the one picked, or the page of the current
    /// step, or the first.
    fn current_page(&self, doc: &InstructionDocument) -> Option<usize> {
        self.manual
            .page
            .and_then(|id| doc.pages.iter().position(|p| p.id == id))
            .or_else(|| doc.page_of_step(self.current_step))
            .or((!doc.pages.is_empty()).then_some(0))
    }

    // -- the centre ------------------------------------------------------------

    /// The centre: the documents page, or the document bar over Steps' model
    /// or Pages' sheet.
    pub(super) fn manual_centre(&mut self, ui: &mut egui::Ui) {
        ui.painter().rect_filled(ui.max_rect(), 0, theme::CANVAS);
        if self.manual.open.is_some() && !self.manual_is_open() {
            // Its document was deleted or undone away.
            self.manual.open = None;
        }
        if !self.manual_is_open() {
            self.documents_page(ui);
            self.manual_pictures(ui.ctx());
            return;
        }
        let Some(doc) = self.manual_doc().cloned() else { return };
        let title = format!("{} · {}", self.model_name(), doc.title);
        let meta = view::meta(&doc.language, doc.page_count(), doc.source.revision, Some(!self.is_dirty()));
        let bar = view::Bar {
            title: &title,
            meta: &meta,
            mode: self.manual.mode,
            template: doc.template,
            preset: doc.preset,
            zoom: (self.manual.mode == Mode::Pages).then_some(self.manual.zoom).flatten(),
        };
        if let Some(action) = view::doc_bar(ui, &bar) {
            self.bar_action(action);
        }
        match self.manual.mode {
            Mode::Steps | Mode::Preview => self.manual_steps_centre(ui),
            Mode::Pages => self.manual_pages_centre(ui, &doc),
        }
        if self.thumbnails.process(&self.device, &self.queue, &self.catalog) {
            ui.ctx().request_repaint();
        }
        self.manual_pictures(ui.ctx());
    }

    fn bar_action(&mut self, action: BarAction) {
        match action {
            BarAction::Back => {
                self.manual.open = None;
                self.manual.block = None;
            }
            BarAction::Mode(mode) => {
                self.manual.mode = mode;
                if mode == Mode::Steps {
                    // The step of the page being looked at.
                    let step = self
                        .manual_doc()
                        .and_then(|d| self.current_page(d).map(|i| &d.pages[i]))
                        .and_then(|p| p.steps().next());
                    if let Some(step) = step {
                        self.manual_go_to_step(step);
                    }
                    self.uploaded = None;
                }
            }
            BarAction::Template(template) => {
                self.manual_edit("Change layout", 0, |doc, model| doc.relayout(model, template));
                self.manual.page = None;
                self.manual.block = None;
                self.status = format!("Step pages cut again · {}.", template.label());
            }
            BarAction::Preset(preset) => {
                self.manual_edit("Change page size", 0, |doc, model| doc.set_preset(model, preset));
                self.status = format!("Pages on {}.", preset.label());
            }
        }
    }

    /// INS-04: every document for the model, and the ways to make one.
    fn documents_page(&mut self, ui: &mut egui::Ui) {
        view::documents_bar(ui, self.manuals.len());
        let model = self.workspace.model();
        let needs_steps = (model.steps().len() < 2).then_some(model.len());
        let cards: Vec<view::DocCard> = self
            .manuals
            .clone()
            .iter()
            .map(|doc| {
                let model = self.workspace.model();
                let stale = (!doc.is_current(model)).then(|| {
                    let changed: u32 = doc
                        .review(model)
                        .iter()
                        .map(|c| match c {
                            Change::Added { parts, .. } | Change::Gained { parts, .. } | Change::Lost { parts, .. } => *parts,
                            _ => 0,
                        })
                        .sum();
                    view::stale_line(self.doc_revision_saved, doc.source.revision, changed as usize)
                });
                let cover = match self.manual_picture(None, None, COVER, false) {
                    Picture::Ready(texture, size) => Some((texture, size)),
                    Picture::Pending => None,
                };
                view::DocCard {
                    id: doc.id,
                    title: doc.title.clone(),
                    tag: if doc.exported.is_some() { "Exported".into() } else { "Draft".into() },
                    meta: view::meta(&doc.language, doc.page_count(), doc.source.revision, None),
                    stale,
                    cover,
                    model: self.model_name(),
                }
            })
            .collect();
        let name = self.model_name();
        let page = view::Documents { model: &name, cards: &cards, needs_steps };
        if let Some(action) = view::documents(ui, &page) {
            self.docs_action(action);
        }
    }

    /// INS-05's centre: BUILD's step view of the model, the step's new parts
    /// marked and the steps before it pushed back.
    fn manual_steps_centre(&mut self, ui: &mut egui::Ui) {
        if self.workspace.model().step_index(self.current_step).is_none() {
            self.current_step = self.workspace.model().first_step();
        }
        let rect = ui.available_rect_before_wrap();
        self.viewport(ui);
        let model = self.workspace.model();
        let adds = model.parts_in_step(self.current_step).count();
        let highlight = self.manual_highlights_new();
        let dim = self.manual_doc().is_some_and(|d| d.dim_earlier);
        let mut words = vec![if highlight {
            format!("+{} highlighted", crate::ui::steps::parts(adds))
        } else {
            format!("+{}", crate::ui::steps::parts(adds))
        }];
        if dim && model.step_index(self.current_step).is_some_and(|i| i > 0) {
            words.push("earlier steps dimmed".into());
        }
        let text = words.join(" · ");
        egui::Area::new(egui::Id::unique("litor.manual.chip"))
            .pivot(Align2::CENTER_TOP)
            .fixed_pos(rect.center_top() + vec2(0.0, theme::space::XL))
            .interactable(false)
            .show(ui.ctx(), |ui| view::chip(ui, &text));
    }

    /// INS-06's centre: the page on the canvas.
    fn manual_pages_centre(&mut self, ui: &mut egui::Ui, doc: &InstructionDocument) {
        let Some(index) = self.current_page(doc) else {
            crate::ui::empty_note(ui, "This document has no pages.");
            return;
        };
        let sheet = self.sheet_view(doc, index, true);
        let selected = self.manual.block.filter(|b| doc.pages[index].block(*b).is_some());
        let (action, zoom) = view::canvas(ui, &sheet, selected);
        self.manual.zoom = Some(zoom);
        if let Some(CanvasAction::Select(block)) = action {
            self.manual.block = block;
            self.manual.page = Some(doc.pages[index].id);
        }
    }

    // -- the left dock ---------------------------------------------------------

    pub(super) fn manual_left(&mut self, ui: &mut egui::Ui) {
        match self.manual.mode {
            Mode::Steps | Mode::Preview => self.manual_outline(ui),
            Mode::Pages => self.manual_page_list(ui),
        }
    }

    fn manual_outline(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let model = self.workspace.model();
        let mut counts: HashMap<StepId, usize> = HashMap::new();
        for inst in model.iter() {
            *counts.entry(inst.step).or_default() += 1;
        }
        let sections: Vec<view::OutlineSection> = doc
            .outline(model)
            .into_iter()
            .map(|(section, steps)| {
                let numbers: Vec<usize> = steps.iter().filter_map(|s| model.step_index(*s).map(|i| i + 1)).collect();
                view::OutlineSection {
                    id: section.id,
                    name: section.name.clone(),
                    submodel: section.submodel.is_some(),
                    first: numbers.first().copied().unwrap_or(0),
                    last: numbers.last().copied().unwrap_or(0),
                    open: !self.manual.collapsed.contains(&section.id),
                    steps: steps
                        .iter()
                        .zip(&numbers)
                        .map(|(id, number)| {
                            let adds = counts.get(id).copied().unwrap_or(0);
                            view::OutlineStep {
                                id: *id,
                                number: *number,
                                name: model.step(*id).map(|s| s.name.clone()).unwrap_or_default(),
                                adds,
                                current: *id == self.current_step,
                                warn: adds == 0,
                            }
                        })
                        .collect(),
                }
            })
            .collect();
        let current = self.current_step;
        let index = model.step_index(current);
        let footer = view::OutlineFooter {
            split: (counts.get(&current).copied().unwrap_or(0) < 2).then_some("A step needs two parts or more to split"),
            merge: index
                .is_none_or(|i| i + 1 >= model.steps().len())
                .then_some("The last step has no step after it to merge"),
            new_section: doc.sections.iter().any(|s| s.first == current).then_some("A section already starts at this step"),
        };
        let Some(action) = view::outline(ui, &sections, &footer) else { return };
        match action {
            OutlineAction::Select(step) => self.manual_go_to_step(step),
            OutlineAction::Toggle(section) => {
                if !self.manual.collapsed.remove(&section) {
                    self.manual.collapsed.insert(section);
                }
            }
            OutlineAction::Move { step, to } => self.apply_step_action(StepAction::Move(step, to)),
            OutlineAction::Split => self.split_current_step(),
            OutlineAction::Merge => self.merge_next_step(),
            OutlineAction::NewSection => {
                let number = self.step_number(current).unwrap_or(0);
                let mut made = false;
                self.manual_edit("New section", 0, |doc, model| {
                    let name = format!("Section {}", doc.sections.len() + 1);
                    made = doc.start_section(model, current, name).is_some();
                });
                if made {
                    self.status = format!("A new section starts at step {number}.");
                }
            }
        }
    }

    /// Split: the upper half of the current step's parts go to a new step
    /// right after it. Lower first is the order a model is built in.
    fn split_current_step(&mut self) {
        let current = self.current_step;
        let model = self.workspace.model();
        let parts: Vec<(litor_model::PartInstanceId, f32)> = model
            .parts_in_step(current)
            .map(|i| {
                let b = i.aabb(self.catalog.size(i.part).extent());
                (i.id, (b.min[1] + b.max[1]) * 0.5)
            })
            .collect();
        let (_, upper) = ins::split_halves(&parts);
        let number = self.step_number(current).unwrap_or(0);
        let name = format!("Step {}", number + 1);
        if let Some(new) = self.workspace.split_step(current, &upper, name) {
            self.status = format!("Step {number} split · {} went to step {}.", crate::ui::steps::parts(upper.len()), number + 1);
            self.manual_go_to_step(new);
        }
    }

    /// Merge: the next step's parts join the current one, and the next step
    /// goes. Its parts go to the step before it, which is this one.
    fn merge_next_step(&mut self) {
        let model = self.workspace.model();
        let Some(index) = model.step_index(self.current_step) else { return };
        let Some(next) = model.steps().get(index + 1).map(|s| s.id) else { return };
        if self.workspace.remove_step(next) {
            self.status = format!("Step {} merged into step {}.", index + 2, index + 1);
            self.step_name_for = None;
            self.step_note_for = None;
        }
    }

    fn manual_page_list(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let current = self.current_page(&doc);
        let mut groups: Vec<view::PageGroup> = Vec::new();
        for index in 0..doc.pages.len() {
            let page = &doc.pages[index];
            let heading = match page.layout {
                PageLayout::Cover | PageLayout::PartsList => Some("Front".to_owned()),
                _ => page.steps().next().and_then(|step| {
                    let model = self.workspace.model();
                    let section = doc.section_of(model, step)?;
                    let steps = doc.outline(model).into_iter().find(|(s, _)| s.id == section.id).map(|(_, s)| s)?;
                    let first = steps.first().and_then(|s| self.step_number(*s))?;
                    let last = steps.last().and_then(|s| self.step_number(*s))?;
                    Some(format!("{} · steps {}", section.name, view::range(first, last)))
                }),
            };
            let thumb = view::PageThumb {
                id: page.id,
                caption: self.page_caption(&doc, index),
                sheet: self.sheet_view(&doc, index, false),
                selected: Some(index) == current,
            };
            match (heading, groups.last_mut()) {
                (Some(h), Some(last)) if last.title == h => last.pages.push(thumb),
                (None, Some(last)) => last.pages.push(thumb),
                (heading, _) => groups.push(view::PageGroup { title: heading.unwrap_or_else(|| "Pages".into()), pages: vec![thumb] }),
            }
        }
        if let Some(id) = view::page_list(ui, doc.page_count(), &groups) {
            self.manual.page = Some(id);
            self.manual.block = None;
        }
    }

    // -- the right dock --------------------------------------------------------

    pub(super) fn manual_right(&mut self, ui: &mut egui::Ui) {
        match self.manual.mode {
            Mode::Steps | Mode::Preview => self.manual_step_props(ui),
            Mode::Pages => self.manual_block_props(ui),
        }
    }

    fn manual_step_props(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let current = self.current_step;
        let model = self.workspace.model();
        let Some(index) = model.step_index(current) else { return };
        let step = model.steps()[index].clone();
        if self.manual.note_for != Some(current) {
            self.manual.note_for = Some(current);
            self.manual.note = step.note.clone();
        }
        let section = doc.section_of(model, current).map(|s| s.name.clone()).unwrap_or_default();
        let adds = model.parts_in_step(current).count();
        let lines = ins::parts_list(model, Some(current));
        let tiles: Vec<view::PartTile> = lines
            .into_iter()
            .map(|l| view::PartTile {
                picture: self.part_picture(l.part),
                count: l.count,
                name: self.catalog.description(l.part).to_owned(),
            })
            .collect();
        let action = view::step_props(
            ui,
            view::StepProps {
                number: index + 1,
                name: &step.name,
                section: &section,
                adds,
                parts: &tiles,
                view_saved: step.camera.is_some(),
                dim_earlier: doc.dim_earlier,
                highlight_new: doc.highlight_new,
                note: &mut self.manual.note,
            },
        );
        match action {
            Some(StepPropsAction::EditInBuild) => {
                self.tab = Tab::Build;
                self.go_to_step(current);
                self.shell.show(Tab::Build, BottomTab::Steps);
            }
            Some(StepPropsAction::SaveView) => {
                let c = &self.camera;
                let saved = [c.target.x, c.target.y, c.target.z, c.yaw, c.pitch, c.distance];
                if self.workspace.set_step_camera(current, Some(saved)) {
                    self.status = format!("Step {}'s picture is taken from this view.", index + 1);
                }
            }
            Some(StepPropsAction::ClearView) => {
                self.workspace.set_step_camera(current, None);
            }
            Some(StepPropsAction::DimEarlier(dim)) => {
                self.manual_edit("Background", 0, |doc, _| doc.dim_earlier = dim);
                self.uploaded = None;
            }
            Some(StepPropsAction::HighlightNew(on)) => {
                self.manual_edit("Highlight new parts", 0, |doc, _| doc.highlight_new = on);
                self.uploaded = None;
            }
            Some(StepPropsAction::Note) => {
                let note = self.manual.note.clone();
                if self.workspace.set_step_note(current, &note) {
                    self.status = "Step note saved.".into();
                }
            }
            None => {}
        }
    }

    fn manual_block_props(&mut self, ui: &mut egui::Ui) {
        let Some(doc) = self.manual_doc().cloned() else { return };
        let Some(index) = self.current_page(&doc) else { return };
        let page = &doc.pages[index];
        let Some(block) = self.manual.block.and_then(|b| page.block(b)).cloned() else {
            let caption = self.page_caption(&doc, index);
            let layout = match page.layout {
                PageLayout::Cover => "The cover".to_owned(),
                PageLayout::PartsList => "Every part the build uses".to_owned(),
                PageLayout::Steps { per_page } => {
                    if per_page == 1 { "1 step per page".to_owned() } else { format!("{per_page} steps per page") }
                }
                PageLayout::Blank => "A page of your own".to_owned(),
            };
            view::page_props(ui, &format!("Page {caption}"), &layout, page.blocks.len());
            return;
        };
        let (width, _) = doc.preset.dimensions_mm();
        let middle = block.rect.x + block.rect.w / 2.0;
        let place = if block.rect.w > width * 0.6 {
            "whole page"
        } else if middle < width / 3.0 {
            "left"
        } else if middle > width * 2.0 / 3.0 {
            "right"
        } else {
            "middle"
        };
        let model = self.workspace.model();
        let steps: Vec<(StepId, String)> = model
            .steps()
            .iter()
            .enumerate()
            .map(|(i, s)| (s.id, view::step_title(i + 1, &s.name)))
            .collect();
        let step = block.kind.step().and_then(|s| {
            let i = model.step_index(s)?;
            Some((s, view::step_title(i + 1, &model.steps()[i].name)))
        });
        let view_saved = block.style.camera.is_some()
            || block.kind.step().and_then(|s| model.step(s)).is_some_and(|s| s.camera.is_some());
        let is_step = matches!(block.kind, BlockKind::Step { .. });
        if let BlockKind::Text { text } = &block.kind
            && self.manual.text_for != Some(block.id)
        {
            self.manual.text_for = Some(block.id);
            self.manual.text = text.clone();
        }
        let is_text = matches!(block.kind, BlockKind::Text { .. });
        let mut text = std::mem::take(&mut self.manual.text);
        let action = view::block_props(
            ui,
            view::BlockProps {
                kind: block.kind.label(),
                place: format!("Page {} · {place}", index + 1),
                step: if is_step { step.clone() } else { None },
                steps: &steps,
                view_saved,
                show_parts: block.style.show_parts,
                show_number: block.style.show_number,
                parts_at: block.style.parts_at,
                size_mm: (block.rect.w, block.rect.h),
                text: is_text.then_some(&mut text),
            },
        );
        self.manual.text = text;
        let id = block.id;
        let key = u64::from(id.0) + 1;
        let edit = |app: &mut Self, label: &'static str, change: &dyn Fn(&mut ins::PageBlock)| {
            app.manual_edit(label, key, |doc, _| {
                if let Some(block) = doc.block_mut(id) {
                    change(block);
                }
            });
        };
        match action {
            Some(BlockAction::Step(step)) => edit(self, "Change step", &|b| b.kind = BlockKind::Step { step }),
            Some(BlockAction::AdjustCamera) => {
                if let Some((step, _)) = step {
                    self.manual.mode = Mode::Steps;
                    self.manual_go_to_step(step);
                    self.uploaded = None;
                    self.status = "Turn the model, then Camera > Save this view.".into();
                }
            }
            Some(BlockAction::ShowParts(on)) => edit(self, "Parts box", &|b| b.style.show_parts = on),
            Some(BlockAction::ShowNumber(on)) => edit(self, "Step number", &|b| b.style.show_number = on),
            Some(BlockAction::PartsAt(at)) => edit(self, "Parts box", &|b| b.style.parts_at = at),
            Some(BlockAction::Size(w, h)) => edit(self, "Block size", &|b| {
                b.rect.w = w;
                b.rect.h = h;
            }),
            Some(BlockAction::Text) => {
                let text = self.manual.text.clone();
                edit(self, "Text", &|b| {
                    if let BlockKind::Text { text: t } = &mut b.kind {
                        t.clone_from(&text);
                    }
                });
            }
            None => {}
        }
    }

    // -- dialogs, the bottom panel and the status bar -----------------------------

    /// Review changes, over everything.
    pub(super) fn manual_dialogs(&mut self, ctx: &egui::Context) {
        let Some(id) = self.manual.review else { return };
        let Some(doc) = self.manuals.iter().find(|d| d.id == id).cloned() else {
            self.manual.review = None;
            return;
        };
        let model = self.workspace.model();
        let mut lines: Vec<String> = doc
            .review(model)
            .iter()
            .map(|change| {
                let mut line = change.describe();
                if let Some(page) = change
                    .step_number()
                    .and_then(|n| model.steps().get(n - 1))
                    .and_then(|s| doc.page_of_step(s.id))
                {
                    line.push_str(&format!(" · page {} needs a new picture", page + 1));
                }
                line
            })
            .collect();
        if lines.is_empty() {
            lines.push("The steps are as the document has them.".into());
        }
        let shown = view::ReviewView { from: doc.source.revision, now: self.doc_revision_saved, lines: &lines };
        match view::review(ctx, &shown) {
            Some(ReviewAction::Update) => {
                self.manual.review = None;
                let revision = self.doc_revision_saved;
                let Some(index) = self.manuals.iter().position(|d| d.id == id) else { return };
                self.side_edit("Update instructions", 0);
                self.manuals[index].relink(self.workspace.model(), revision);
                self.touched();
                self.status = format!("{} now follows the model's steps.", doc.title);
            }
            Some(ReviewAction::Keep) => self.manual.review = None,
            None => {}
        }
    }

    /// What the checks find in the open document.
    pub(super) fn manual_checks(&self) -> Vec<view::Check> {
        let Some(doc) = self.manual_doc() else { return Vec::new() };
        let model = self.workspace.model();
        let mut out = Vec::new();
        if !doc.is_current(model) {
            out.push(view::Check {
                text: format!("The steps changed since the document was made {} · review the changes", view::from_rev(doc.source.revision)),
                step: None,
            });
        }
        let mut counts: HashMap<StepId, usize> = HashMap::new();
        for inst in model.iter() {
            *counts.entry(inst.step).or_default() += 1;
        }
        for (i, step) in model.steps().iter().enumerate() {
            let n = counts.get(&step.id).copied().unwrap_or(0);
            if n == 0 {
                out.push(view::Check { text: format!("Step {} adds no parts", i + 1), step: Some(step.id) });
            } else if n > BIG_STEP {
                out.push(view::Check {
                    text: format!("Step {} adds {} · consider splitting it", i + 1, crate::ui::steps::parts(n)),
                    step: Some(step.id),
                });
            }
            if doc.page_of_step(step.id).is_none() && !doc.pages.iter().all(|p| !p.layout.is_steps()) {
                out.push(view::Check { text: format!("Step {} is on no page", i + 1), step: Some(step.id) });
            }
        }
        for (i, page) in doc.pages.iter().enumerate() {
            if page.blocks.iter().any(|b| b.kind.step().is_some_and(|s| model.step_index(s).is_none())) {
                out.push(view::Check { text: format!("Page {} shows a step the model no longer has", i + 1), step: None });
            }
        }
        out
    }

    /// The Validation tab.
    pub(super) fn manual_validation_tab(&mut self, ui: &mut egui::Ui) {
        let found = self.manual_checks();
        if let Some(step) = view::checks(ui, &found) {
            self.manual.mode = Mode::Steps;
            self.manual_go_to_step(step);
            self.uploaded = None;
        }
    }

    /// The bottom panel's line at the right: where you are.
    pub(super) fn manual_summary(&self) -> String {
        let Some(doc) = self.manual_doc() else { return String::new() };
        match self.manual.mode {
            Mode::Pages => match self.current_page(doc) {
                Some(i) => format!("Page {} of {}", i + 1, doc.page_count()),
                None => String::new(),
            },
            _ => {
                let model = self.workspace.model();
                model.step_index(self.current_step).map_or_else(String::new, |i| format!("Step {} of {}", i + 1, model.steps().len()))
            }
        }
    }

    /// The status bar's counts in INSTRUCTIONS.
    pub(super) fn manual_counts(&self) -> Vec<String> {
        match self.manual_doc() {
            Some(doc) => vec![view::pages(doc.page_count()), doc.title.clone()],
            None => vec![match self.manuals.len() {
                1 => "1 document".to_owned(),
                n => format!("{n} documents"),
            }],
        }
    }

    // -- for headless screenshots ---------------------------------------------

    /// Do what the documents page's buttons do.
    pub(super) fn manual_docs_action(&mut self, action: DocsAction) {
        self.docs_action(action);
    }

    /// Do what the document bar's buttons do.
    pub(super) fn manual_bar_action(&mut self, action: BarAction) {
        self.bar_action(action);
    }

    /// Put the `page`th page on the canvas with its `block`th block
    /// selected, as two clicks would.
    pub(super) fn manual_pick(&mut self, page: usize, block: Option<usize>) {
        let Some(doc) = self.manual_doc() else { return };
        let Some(page) = doc.pages.get(page) else { return };
        let id = page.id;
        let block = block.and_then(|b| page.blocks.get(b)).map(|b| b.id);
        self.manual.page = Some(id);
        self.manual.block = block;
    }

    /// Just before a save writes revision `next`: a document made before the
    /// model was ever saved, and still in step with it, is from this save.
    pub(super) fn manual_before_save(&mut self, next: u64) {
        let model = self.workspace.model();
        for doc in &mut self.manuals {
            if doc.source.revision == 0 && doc.is_current(model) {
                doc.source.revision = next;
            }
        }
    }

    /// The outline's Split, for headless screenshots.
    pub(super) fn manual_split(&mut self) {
        self.split_current_step();
    }
}
