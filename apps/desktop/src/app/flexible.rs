//! Flexible parts in the app: a click on one segment of a hose is the hose,
//! the inspector names it as one, and what an import could not read as one
//! goes into the file notes.
//!
//! The model and the build crate do the rest: a selection holding the hose's
//! every segment moves, turns, paints, hides, copies and deletes it whole,
//! and the parts list and the counts take it as one (see
//! `litor_model::flexible` and `litor_build::flex`).

use litor_io::FlexNote;
use litor_model::{Flexible, PartInstanceId};

use super::LitorApp;
use crate::i18n::{plural, t, tf};
use crate::ui::dialogs::{ReportLine, Tone};

/// "Flexible hose", in the builder's language.
fn kind_label(flex: &Flexible) -> &'static str {
    t(flex.kind.label())
}

/// `23 segments · 11L`, and the name the file gave it when that says more.
pub(super) fn meta(flex: &Flexible) -> String {
    let mut out = plural(flex.segments(), "{n} segment", "{n} segments");
    if flex.studs() > 0 {
        out.push_str(&format!(" · {}L", flex.studs()));
    }
    let name = litor_build::flex::display_name(flex);
    if name != flex.kind.label() {
        out.push_str(&format!(" · {name}"));
    }
    out
}

impl LitorApp {
    /// A click on `hit` reaching the rest of the hose it is a segment of:
    /// selected, the whole hose is; taken out by Shift, the whole hose goes.
    pub(super) fn widen_flexible(&mut self, hit: PartInstanceId) {
        let model = self.workspace.model();
        let Some(flex) = model.flexible_of(hit) else { return };
        let whole = model.whole(&[hit]);
        if self.selection.contains(hit) {
            // The clicked segment stays the one the panels describe.
            self.selection.remove(hit);
            self.selection.extend(whole);
            self.selection.remove(hit);
            self.selection.insert(hit);
            self.status = format!("{} · {}", kind_label(flex), meta(flex));
        } else {
            let gone: std::collections::HashSet<PartInstanceId> = whole.into_iter().collect();
            self.selection.retain(|id| !gone.contains(&id));
        }
    }

    /// The flexible part the selection is, when it is exactly one: every
    /// segment of it in the model and nothing else.
    pub(super) fn selected_flexible(&self) -> Option<&Flexible> {
        let model = self.workspace.model();
        let flex = model.flexible_of(self.selection.primary()?)?;
        let members = model.flexible_members(flex.id);
        (members.len() == self.selection.len() && members.iter().all(|m| self.selection.contains(*m))).then_some(flex)
    }

    /// The inspector's title and line under it for a selected hose.
    pub(super) fn flexible_header(&self) -> Option<(String, String)> {
        let flex = self.selected_flexible()?;
        Some((kind_label(flex).to_owned(), meta(flex)))
    }

    /// What an import could not read as one, or not wholly, into the file
    /// notes: one plain line each.
    pub(super) fn note_flexibles(&mut self, file: String, notes: &[FlexNote]) {
        let at = super::import_flow::now();
        let lines: Vec<ReportLine> = notes.iter().map(|n| ReportLine { at, tone: Tone::Info, text: note_line(n) }).collect();
        self.set_file_notes(file, lines);
    }
}

/// One note as the list says it.
pub(super) fn note_line(note: &FlexNote) -> String {
    match note {
        FlexNote::Unclosed { name } => tf(
            "The LSynth part {name} has no SYNTH END in its step: its pieces came in as parts of their own",
            &[("name", name)],
        ),
        FlexNote::Shape { name } => tf(
            "{name} is an LDCad shape: it is one part here, and an export writes its pieces but not its path",
            &[("name", name)],
        ),
        FlexNote::Lone { designation, count } => tf(
            "{parts} with nothing of their kind beside them: each is a part of its own",
            &[("parts", &format!("{count} × {designation}"))],
        ),
        FlexNote::Absent { name, segments } => tf(
            "{name}: none of its {segments} is in the part library, so it is not drawn; it is kept in the file",
            &[("name", name), ("segments", &plural(*segments, "{n} segment", "{n} segments"))],
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, has};

    /// The app over a device with no surface, on the parts it has with no
    /// library — or `None` where there is no GPU.
    fn app() -> Option<LitorApp> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default())).ok()?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).ok()?;
        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let renderer = egui_wgpu::Renderer::new(&device, format, egui_wgpu::RendererOptions::default());
        let state = egui_wgpu::RenderState {
            available_adapters: vec![adapter.clone()],
            adapter,
            instance,
            device,
            queue,
            target_format: format,
            renderer: std::sync::Arc::new(egui::mutex::RwLock::new(renderer)),
        };
        Some(LitorApp::with_render_state(&state))
    }

    #[test]
    fn a_click_on_one_segment_selects_the_hose_and_shift_takes_it_out() {
        let Some(mut app) = app() else { return };
        let brick = app.catalog.find("3001").expect("a brick, library or not");
        let mut model = litor_model::Model::new();
        let ids: Vec<PartInstanceId> = (0..4)
            .map(|i| {
                let id = model.allocate_id();
                let at = litor_model::Pos::new(i * 80, 0, 0);
                model.insert(litor_model::PartInstance::on_grid(id, brick, 0, at, Default::default(), model.first_step()));
                id
            })
            .collect();
        model.add_flexible(Flexible {
            id: litor_model::FlexibleId(0),
            name: "Ribbed hose".into(),
            kind: litor_model::FlexKind::Hose,
            color: 0,
            members: ids[..3].to_vec(),
            holds: Vec::new(),
            controls: Vec::new(),
            locked: Vec::new(),
            length_ldu: 220.0,
            element: None,
            absent: 0,
            source: Vec::new(),
        });
        app.workspace.load_model(&app.catalog, model);

        app.selection.set_one(Some(ids[1]));
        app.widen_flexible(ids[1]);
        let mut picked: Vec<PartInstanceId> = app.selection.iter().collect();
        picked.sort();
        assert_eq!(picked, ids[..3].to_vec(), "the whole hose, not the brick beside it");
        assert_eq!(app.selection.primary(), Some(ids[1]), "the segment clicked is the one described");
        let (title, meta) = app.flexible_header().expect("named as one");
        assert_eq!(title, "Flexible hose");
        assert_eq!(meta, "3 segments · 11L · Ribbed hose");

        app.selection.insert(ids[3]);
        assert!(app.flexible_header().is_none(), "a hose and a brick are two things");
        // Shift on a segment of a selected hose takes the hose out.
        app.selection.toggle(ids[0]);
        app.widen_flexible(ids[0]);
        assert_eq!(app.selection.ids(), [ids[3]]);
    }

    #[test]
    fn every_note_says_one_plain_line_with_korean() {
        let notes = [
            FlexNote::Unclosed { name: "TECHNIC_RIBBED_HOSE".into() },
            FlexNote::Shape { name: "hose".into() },
            FlexNote::Lone { designation: "756".into(), count: 2 },
            FlexNote::Absent { name: "TECHNIC_PNEUMATIC_HOSE".into(), segments: 2 },
        ];
        for note in &notes {
            let line = note_line(note);
            assert!(!line.contains('\n') && !line.is_empty(), "{line}");
        }
        for english in [
            "The LSynth part {name} has no SYNTH END in its step: its pieces came in as parts of their own",
            "{name} is an LDCad shape: it is one part here, and an export writes its pieces but not its path",
            "{parts} with nothing of their kind beside them: each is a part of its own",
            "{name}: none of its {segments} is in the part library, so it is not drawn; it is kept in the file",
            "{n} segment",
            "{n} segments",
            "Flexible hose",
            "Flexible cable",
            "Flexible axle",
            "String",
            "Rubber band",
            "Chain",
            "Tread",
        ] {
            assert!(has(Lang::Ko, english), "no Korean for {english:?}");
        }
    }
}
