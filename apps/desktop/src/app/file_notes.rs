//! What was off about a project file, said once it is open.
//!
//! Opening a `.litor` no longer refuses a file over a part this library does
//! not have, or drops a pose joint naming a part that is not there: both are
//! carried to the next save (`litor_build::project::Carried`). What is left
//! is for the builder to know. The status line says how many things there
//! are, the health line keeps a finding until the list has been looked at,
//! and the list says which kind, how many, and which part, joint or pose.

use std::collections::BTreeMap;

use litor_build::project::{Carried, Note, Reference};
use litor_model::SubmodelId;

use super::LitorApp;
use crate::i18n::{plural, t, tf};
use crate::ui::dialogs::{self, ReportAction, ReportLine, ReportView, Tone};

/// The open document's file, as far as it was more than the model.
#[derive(Default)]
pub(super) struct Opened {
    /// What the file held that the model could not. Written back on every
    /// save of this document.
    pub carried: Carried,
    file: String,
    pub(super) lines: Vec<ReportLine>,
    /// The list is up.
    open: bool,
    /// The list has been looked at; the health line stops asking.
    seen: bool,
}

/// How many part ids a line names before it counts the rest.
const NAMED: usize = 6;

/// `#9, #12 and 3 more`
fn ids(parts: &[u64]) -> String {
    let mut words: Vec<String> = parts.iter().take(NAMED).map(|p| format!("#{p}")).collect();
    if parts.len() > NAMED {
        words.push(tf("{n} more", &[("n", &(parts.len() - NAMED))]));
    }
    words.join(", ")
}

/// What an assembly declared again on opening is called.
pub(super) fn assembly_name(id: u32) -> String {
    tf("Assembly {n}", &[("n", &id)])
}

/// The list, one line per kind of thing — and per part number, pose, group
/// or step, where those differ.
pub(super) fn lines(notes: &[Note], at: u64) -> Vec<ReportLine> {
    let mut unknown: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dangling: BTreeMap<(u8, &str), (usize, Vec<u64>)> = BTreeMap::new();
    let mut assemblies: BTreeMap<u32, usize> = BTreeMap::new();
    let mut steps: BTreeMap<u32, usize> = BTreeMap::new();
    let mut out = Vec::new();
    let line = |tone, text: String| ReportLine { at, tone, text };
    for note in notes {
        match note {
            Note::UnknownPart { designation, .. } => *unknown.entry(designation).or_default() += 1,
            Note::Dangling { what, missing, .. } => {
                let key = match what {
                    Reference::Cut => (0, ""),
                    Reference::Weld => (1, ""),
                    Reference::Bond => (2, ""),
                    Reference::Tuning => (3, ""),
                    Reference::Root => (4, ""),
                    Reference::Effector { .. } => (5, ""),
                    Reference::PoseJoint { pose } => (6, pose.as_str()),
                    Reference::Rejected => (7, ""),
                    Reference::Locked => (8, ""),
                    Reference::GroupMember { group } => (9, group.as_str()),
                };
                let (n, parts) = dangling.entry(key).or_default();
                *n += 1;
                parts.extend(missing.iter().copied());
            }
            Note::UndeclaredAssembly { assembly, .. } => *assemblies.entry(*assembly).or_default() += 1,
            Note::UnknownStep { step, .. } => *steps.entry(*step).or_default() += 1,
            Note::UnknownJointKind { parts: [a, b], kind } => out.push(line(
                Tone::Warn,
                tf(
                    "A cut joint between {a} and {b} is of a kind this version does not know ({kind}) — kept in the file",
                    &[("a", &format!("#{a}")), ("b", &format!("#{b}")), ("kind", kind)],
                ),
            )),
            Note::UnknownWeight { designation } => out.push(line(
                Tone::Info,
                tf("The weight set for {part} is kept, though the part library does not have it", &[("part", designation)]),
            )),
            Note::AssemblyOutOfTree { assembly } => out.push(line(
                Tone::Warn,
                tf(
                    "Submodel {n} sat inside itself or inside one the file does not list: it is in the model itself now",
                    &[("n", assembly)],
                ),
            )),
            Note::CarriedFilesLeftOut { files } => out.push(line(
                Tone::Warn,
                tf(
                    "{files} the file carries were left out: past what a project may bring, or not readable. Parts that needed them are markers",
                    &[("files", &plural(*files, "{n} part file or image", "{n} part files or images"))],
                ),
            )),
        }
    }
    let mut first = Vec::new();
    for (designation, n) in unknown {
        first.push(line(
            Tone::Warn,
            tf(
                "{part} is not in the part library: {parts} kept in the file and shown as markers",
                &[("part", &designation), ("parts", &plural(n, "{n} part", "{n} parts"))],
            ),
        ));
    }
    for (step, n) in steps {
        first.push(line(
            Tone::Warn,
            tf(
                "Step {step} is not in the file: {parts} moved to the first step",
                &[("step", &step), ("parts", &plural(n, "{n} part", "{n} parts"))],
            ),
        ));
    }
    for (id, n) in assemblies {
        first.push(line(
            Tone::Info,
            tf(
                "{parts} claimed an assembly the file does not list, listed again as {name}",
                &[("parts", &plural(n, "{n} part", "{n} parts")), ("name", &assembly_name(id))],
            ),
        ));
    }
    for ((kind, name), (n, mut parts)) in dangling {
        parts.sort_unstable();
        parts.dedup();
        let what = match kind {
            0 => plural(n, "{n} cut joint", "{n} cut joints"),
            1 => plural(n, "{n} welded joint", "{n} welded joints"),
            2 => plural(n, "{n} bond", "{n} bonds"),
            3 => plural(n, "{n} joint setting", "{n} joint settings"),
            4 => {
                first.push(line(
                    Tone::Warn,
                    tf("The model is held by {part}, which it does not have — kept in the file", &[("part", &ids(&parts))]),
                ));
                continue;
            }
            5 => plural(n, "{n} effector", "{n} effectors"),
            6 => tf("{joints} of pose {pose}", &[("joints", &plural(n, "{n} joint", "{n} joints")), ("pose", &name)]),
            7 => plural(n, "{n} rejected connection", "{n} rejected connections"),
            8 => plural(n, "{n} locked connection", "{n} locked connections"),
            _ => tf("{members} of group {group}", &[("members", &plural(n, "{n} member", "{n} members")), ("group", &name)]),
        };
        first.push(line(
            Tone::Warn,
            tf(
                "{what} pointing at {parts}, which the model does not have — kept in the file",
                &[("what", &what), ("parts", &ids(&parts))],
            ),
        ));
    }
    first.extend(out);
    first
}

impl LitorApp {
    /// **The hook `load_json` calls** with what the file held beyond the
    /// model, before the model goes into the workspace: assemblies declared
    /// again get a name in the builder's language, the parts the catalog
    /// lacks become markers, and the status line says what there is to see.
    pub(super) fn take_file_notes(
        &mut self,
        model: &mut litor_model::Model,
        carried: Carried,
        notes: &[Note],
        file: String,
    ) -> usize {
        for note in notes {
            if let Note::UndeclaredAssembly { assembly, .. } = note {
                model.rename_submodel(SubmodelId(*assembly), assembly_name(*assembly));
            }
        }
        let lines = lines(notes, super::import_flow::now());
        let count = lines.len();
        self.opened = Opened { carried, file, lines, open: false, seen: count == 0 };
        self.model_textures = Default::default();
        count
    }

    /// The markers for the parts carried from the file, which `restore_import`
    /// does not know about: the file keeps them as parts, not as markers.
    pub(super) fn carried_markers(&self) -> Vec<litor_build::import::MissingPart> {
        self.opened.carried.markers()
    }

    /// Parts the builder removed in the missing-parts table go from the file
    /// too.
    pub(super) fn forget_carried_parts(&mut self, designations: &std::collections::BTreeSet<String>) {
        self.opened.carried.parts.retain(|p| !designations.contains(&p.part));
    }

    /// These lines for the file just brought in — what an import could not
    /// read as it was — for the health line to point at until looked at.
    pub(super) fn set_file_notes(&mut self, file: String, lines: Vec<ReportLine>) {
        let seen = lines.is_empty();
        self.opened.file = file;
        self.opened.lines = lines;
        self.opened.open = false;
        self.opened.seen = seen;
    }

    /// A new document, the sample, an import or an old revision: nothing is
    /// carried from the last file.
    pub(super) fn forget_file_notes(&mut self) {
        self.opened = Opened::default();
        self.model_textures = Default::default();
    }

    /// One more line in the file's notes, for something found about the
    /// file after it was read.
    pub(super) fn note_file(&mut self, tone: Tone, text: String) {
        let at = super::import_flow::now();
        self.opened.lines.push(ReportLine { at, tone, text });
        self.opened.seen = false;
    }

    /// How many lines the list has, while it has not been looked at — the
    /// health line's finding.
    pub(super) fn unseen_file_notes(&self) -> usize {
        if self.opened.seen { 0 } else { self.opened.lines.len() }
    }

    /// The finding's action: the list.
    pub(super) fn open_file_notes(&mut self) {
        self.opened.open = true;
        self.opened.seen = true;
    }

    pub(super) fn file_notes_open(&self) -> bool {
        self.opened.open
    }

    pub(super) fn file_notes_dialog(&mut self, ctx: &egui::Context) {
        let title = t("Notes on opening");
        let under = tf("Found when {file} was opened", &[("file", &self.opened.file)]);
        let clock = super::import_flow::clock;
        let view = ReportView { title, under: &under, lines: &self.opened.lines, clock: &clock };
        match dialogs::import_report(ctx, &view) {
            Some(ReportAction::Copy) => {
                ctx.copy_text(dialogs::report_text(title, &self.opened.file, &self.opened.lines, &clock));
                self.status = t("Copied the notes.").into();
            }
            Some(ReportAction::Close) => self.opened.open = false,
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::{Lang, has};

    fn sample_notes() -> Vec<Note> {
        let dangling = |what, missing: Vec<u64>| Note::Dangling { what, parts: missing.clone(), missing };
        vec![
            Note::UnknownPart { part: 2, designation: "9999".into() },
            Note::UnknownPart { part: 3, designation: "9999".into() },
            Note::UnknownWeight { designation: "9999".into() },
            Note::UndeclaredAssembly { part: 0, assembly: 77 },
            Note::UnknownStep { part: 1, step: 42 },
            Note::UnknownJointKind { parts: [0, 1], kind: "warp_drive".into() },
            dangling(Reference::Cut, vec![2]),
            dangling(Reference::Cut, vec![3]),
            dangling(Reference::Weld, vec![2]),
            dangling(Reference::Bond, vec![2]),
            dangling(Reference::Tuning, vec![2]),
            dangling(Reference::Root, vec![2]),
            dangling(Reference::Effector { label: "Hand R".into() }, vec![2]),
            dangling(Reference::PoseJoint { pose: "Wave".into() }, vec![2]),
            dangling(Reference::PoseJoint { pose: "Wave".into() }, vec![2]),
            dangling(Reference::Rejected, vec![2]),
            dangling(Reference::Locked, vec![2]),
            dangling(Reference::GroupMember { group: "Wing".into() }, vec![2, 3]),
        ]
    }

    #[test]
    fn the_list_says_which_kind_how_many_and_which() {
        let texts: Vec<String> = lines(&sample_notes(), 0).into_iter().map(|l| l.text).collect();
        for want in [
            "9999 is not in the part library: 2 parts kept in the file and shown as markers",
            "Step 42 is not in the file: 1 part moved to the first step",
            "1 part claimed an assembly the file does not list, listed again as Assembly 77",
            "2 cut joints pointing at #2, #3, which the model does not have — kept in the file",
            "The model is held by #2, which it does not have — kept in the file",
            "2 joints of pose Wave pointing at #2, which the model does not have — kept in the file",
            "1 member of group Wing pointing at #2, #3, which the model does not have — kept in the file",
            "A cut joint between #0 and #1 is of a kind this version does not know (warp_drive) — kept in the file",
            "The weight set for 9999 is kept, though the part library does not have it",
        ] {
            assert!(texts.iter().any(|t| t == want), "no {want:?} in {texts:#?}");
        }
        // One line per kind, not per note.
        assert_eq!(texts.len(), 15, "{texts:#?}");
    }

    #[test]
    fn a_long_list_of_parts_is_counted_not_spelled_out() {
        assert_eq!(ids(&[1, 2, 3, 4, 5, 6, 7, 8]), format!("#1, #2, #3, #4, #5, #6, {}", tf("{n} more", &[("n", &2)])));
    }

    #[test]
    fn every_string_the_list_says_has_korean() {
        // The source strings, as the code writes them: the catalog is keyed
        // on these, and a missing one shows English in the Korean UI.
        for english in [
            "A cut joint between {a} and {b} is of a kind this version does not know ({kind}) — kept in the file",
            "The weight set for {part} is kept, though the part library does not have it",
            "{part} is not in the part library: {parts} kept in the file and shown as markers",
            "Step {step} is not in the file: {parts} moved to the first step",
            "{parts} claimed an assembly the file does not list, listed again as {name}",
            "{n} cut joint",
            "{n} cut joints",
            "{n} welded joint",
            "{n} welded joints",
            "{n} bond",
            "{n} bonds",
            "{n} joint setting",
            "{n} joint settings",
            "The model is held by {part}, which it does not have — kept in the file",
            "{n} effector",
            "{n} effectors",
            "{joints} of pose {pose}",
            "{n} joint",
            "{n} joints",
            "{n} rejected connection",
            "{n} rejected connections",
            "{n} locked connection",
            "{n} locked connections",
            "{members} of group {group}",
            "{n} member",
            "{n} members",
            "{what} pointing at {parts}, which the model does not have — kept in the file",
            "{n} part",
            "{n} parts",
            "{n} more",
            "Assembly {n}",
            "Notes on opening",
            "Found when {file} was opened",
            "Copied the notes.",
            "{n} note about the opened file",
            "{n} notes about the opened file",
            "{n} file note",
            "{n} file notes",
            "Show list",
            "Opened '{name}' ({n} parts) · {notes} — click the health line to see them.",
            "{n} note",
            "{n} notes",
        ] {
            assert!(has(Lang::Ko, english), "no Korean for {english:?}");
        }
    }
}
