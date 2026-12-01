//! Bringing a model file in, as the app runs it — and the system dialogs
//! that guard the file a project lives in. The drawing is `ui/dialogs.rs`.
//!
//! An import used to replace the document the moment the file was read.
//! Now it is read into a scratch workspace first and shown back: what came
//! through, what did not, and where the project will be written. Nothing
//! happens to the document until Open in BUILD, and the model file itself is
//! never written.
//!
//! What the engine can tell apart about a part it cannot draw as itself, and
//! so what the missing-parts table offers:
//!
//! * **Unknown part** — no library here has the number. Not placed; drawn as
//!   a marker where it stands ([`LitorApp::missing_parts`]).
//! * **Substituted preview** — the library says the number moved and points
//!   at another; that one is placed instead.
//! * **Missing geometry** — the library has the part but refused its shape;
//!   a stand-in is drawn.
//! * **Unsupported colour** — a colour code the colour table does not name;
//!   drawn grey with the code kept.
//!
//! Each row can be kept as it is or removed from this project. Nothing else
//! is offered because nothing else is safe: a substitute picked by Litor
//! would be saved under its own number, and the project format has nowhere
//! to keep the original beside it.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::SystemTime;

use litor_build::Workspace;
use litor_build::import::{MissingPart, Report};
use litor_model::{Model, PartId, PartInstanceId, SubmodelId};
use litor_parts::Catalog;
use serde::{Deserialize, Serialize};

use super::{LitorApp, Pending};
use crate::ui::dialogs::{
    self, DiskChoice, ImportAction, ImportView, MissingAction, MissingRow, MissingView, Note, Outcome, ReadView,
    ReplaceChoice, ReplaceView, ReportAction, ReportLine, ReportView, SaveChangesView, Tone, Use, Why,
};
use crate::i18n::{plural, t, tf};

/// Where an import's record rides inside the project's scene object.
const SCENE_KEY: &str = "import";

/// Everything the import flow keeps while the app runs.
#[derive(Default)]
pub(super) struct ImportFlow {
    preview: Option<Box<Preview>>,
    resolve: Option<Resolve>,
    report: Option<ReportOf>,
    replace: Option<Replace>,
    /// The open project's import: its report and what it renamed. Saved
    /// with the project.
    record: Option<ImportRecord>,
    disk: Disk,
}

/// A file read and waiting to be opened.
struct Preview {
    path: PathBuf,
    /// `voltron-21311.mpd`
    file: String,
    /// `io`
    kind: String,
    read: Result<Read, Failure>,
    /// Where Open in BUILD writes the project.
    target: PathBuf,
    /// Picked in the system's save panel, which already asked about a file
    /// that is there.
    target_chosen: bool,
    lines: Vec<ReportLine>,
    /// The catalog the file was read against, and the larger one its own
    /// parts make, if they make one; see [`ModelRead::catalog`].
    base: Arc<Catalog>,
    catalog: Option<Arc<Catalog>>,
}

struct Read {
    workspace: Workspace,
    report: Report,
    /// Part references in the file.
    parts: usize,
    renamed: Vec<Renamed>,
    rows: Vec<Row>,
    choices: Vec<Use>,
    notes: Vec<Note>,
    /// What the file brought besides its parts — its own part files, the
    /// textures on its parts and their images — for the project to keep.
    carried: litor_build::project::Carried,
    /// The thumbnail, rendered, until it is handed to egui.
    pixels: Option<(Vec<u8>, [usize; 2])>,
    texture: Option<egui::TextureHandle>,
}

#[derive(Debug, Clone, PartialEq)]
struct Failure {
    reason: String,
    detail: String,
}

/// The missing-parts dialog, open.
struct Resolve {
    rows: Vec<Row>,
    views: Vec<MissingRow>,
    choices: Vec<Use>,
    file: String,
    /// Choosing for the import preview, not yet for the document.
    for_preview: bool,
}

enum ReportOf {
    Preview,
    Project,
}

struct Replace {
    target: PathBuf,
    alternative: PathBuf,
}

/// The open document's file, as it was last seen.
#[derive(Default)]
struct Disk {
    /// What the time below was read for: the file, and the save it belongs to.
    key: Option<(PathBuf, u64, u64)>,
    modified: Option<SystemTime>,
    focused: bool,
    /// A newer time, found when the window came back to the front.
    changed: Option<SystemTime>,
}

/// One row of the missing-parts table, and what it acts on.
#[derive(Debug, Clone, PartialEq)]
struct Row {
    view: MissingRow,
    target: Target,
    /// The row as a line of the report.
    log: String,
}

#[derive(Debug, Clone, PartialEq)]
enum Target {
    /// Markers in [`LitorApp::missing_parts`], by part number.
    Markers(String),
    /// Placed parts.
    Parts(Vec<PartInstanceId>),
}

/// A part number the library renamed, and the parts placed under the new one.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Renamed {
    from: String,
    to: String,
    ids: Vec<u64>,
}

/// The import a project came from.
#[derive(Debug, Clone, Default)]
struct ImportRecord {
    file: String,
    lines: Vec<ReportLine>,
    renamed: Vec<Renamed>,
}

/// The record as it is written into the project.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Stored {
    file: String,
    lines: Vec<ReportLine>,
    renamed: Vec<Renamed>,
    /// The markers for parts no library had. Without them a reopened project
    /// would lose its holes, and a hole nobody can see is the bug they fix.
    missing: Vec<Marker>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Marker {
    part: String,
    at: [f32; 3],
    /// Absent in a project saved before markers kept their turn, and then
    /// the marker is unturned, as it was drawn then.
    #[serde(default = "unturned", skip_serializing_if = "is_unturned")]
    rotation: [[f32; 3]; 3],
    color: u16,
    submodel: u32,
}

fn unturned() -> [[f32; 3]; 3] {
    litor_build::import::UNTURNED
}

fn is_unturned(r: &[[f32; 3]; 3]) -> bool {
    *r == litor_build::import::UNTURNED
}

impl From<&MissingPart> for Marker {
    fn from(m: &MissingPart) -> Self {
        Self {
            part: m.designation.clone(),
            at: m.at.to_array(),
            rotation: m.rotation,
            color: m.color,
            submodel: m.submodel.0,
        }
    }
}

impl From<&Marker> for MissingPart {
    fn from(m: &Marker) -> Self {
        Self {
            designation: m.part.clone(),
            at: glam::Vec3::from(m.at),
            rotation: m.rotation,
            color: m.color,
            submodel: SubmodelId(m.submodel),
        }
    }
}

// ---------------------------------------------------------------------------
// time
// ---------------------------------------------------------------------------

pub(super) fn now() -> u64 {
    secs(SystemTime::now())
}

fn secs(time: SystemTime) -> u64 {
    time.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

fn modified(path: &Path) -> Option<SystemTime> {
    std::fs::metadata(path).ok()?.modified().ok()
}

/// The machine's offset from UTC, in seconds, asked of `date` once.
///
/// Nothing in the dependency tree knows the time zone, and a report that
/// says 09:02 for something that happened at 18:02 is worse than none.
pub(super) fn utc_offset() -> i64 {
    static OFFSET: std::sync::OnceLock<i64> = std::sync::OnceLock::new();
    *OFFSET.get_or_init(|| {
        std::process::Command::new("date")
            .arg("+%z")
            .output()
            .ok()
            .and_then(|out| parse_offset(String::from_utf8_lossy(&out.stdout).trim()))
            .unwrap_or(0)
    })
}

/// `+0900` as seconds.
fn parse_offset(text: &str) -> Option<i64> {
    let (sign, digits) = match text.as_bytes().first()? {
        b'+' => (1, &text[1..]),
        b'-' => (-1, &text[1..]),
        _ => return None,
    };
    if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let hours: i64 = digits[..2].parse().ok()?;
    let minutes: i64 = digits[2..].parse().ok()?;
    Some(sign * (hours * 3_600 + minutes * 60))
}

/// A time of day, `18:02:11`, at an offset.
fn clock_at(at: u64, offset: i64) -> String {
    let t = (at as i64 + offset).rem_euclid(86_400);
    format!("{:02}:{:02}:{:02}", t / 3_600, t % 3_600 / 60, t % 60)
}

pub(super) fn clock(at: u64) -> String {
    clock_at(at, utc_offset())
}

/// `18:02`
pub(super) fn clock_hm(at: u64) -> String {
    clock(at)[..5].to_owned()
}

fn line(at: u64, tone: Tone, text: impl Into<String>) -> ReportLine {
    ReportLine { at, tone, text: text.into() }
}

// ---------------------------------------------------------------------------
// what was read
// ---------------------------------------------------------------------------

fn file_name(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

fn home_dir() -> Option<String> {
    crate::storage::home_dir().map(|h| h.to_string_lossy().into_owned())
}

fn shown_path(path: &Path) -> String {
    crate::ui::home::short_path(&path.display().to_string(), home_dir().as_deref())
}

/// `Voltron 2.litor`, or the first number after that nothing is called.
fn free_name(path: &Path, exists: impl Fn(&Path) -> bool) -> PathBuf {
    let stem = path.file_stem().map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let ext = path.extension().map(|e| e.to_string_lossy().into_owned());
    let parent = path.parent().unwrap_or(Path::new(""));
    for n in 2.. {
        let name = match &ext {
            Some(ext) => format!("{stem} {n}.{ext}"),
            None => format!("{stem} {n}"),
        };
        let candidate = parent.join(name);
        if !exists(&candidate) {
            return candidate;
        }
    }
    unreachable!()
}

/// Why a file gave nothing, said so it can be acted on.
fn failure_of(error: &litor_io::Error) -> Failure {
    let retry = t("Open it in a current version of Studio and save it again, or export it as LDraw (File > Export As).");
    // The crate's own words go to the log, in English; the dialog says it
    // in the builder's language.
    eprintln!("import: {error}");
    match error {
        litor_io::Error::Zip(_) => Failure {
            reason: t("The file is not a Studio .io archive").into(),
            detail: tf("It could not be opened as one. {retry}", &[("retry", &retry)]),
        },
        litor_io::Error::NoModel => Failure {
            reason: t("The archive has no model in it").into(),
            detail: tf("Litor looks for model.ldr inside a .io file and found none. {retry}", &[("retry", &retry)]),
        },
        // Not "no model": the model is there, enciphered the way older
        // Studio saved it, and this build could not read it (left out of
        // it, or not the way Studio does it, or damaged). A current Studio
        // saves the same model as a plain archive.
        litor_io::Error::Encrypted => {
            Failure { reason: t("This Studio file could not be read").into(), detail: retry.into() }
        }
        // Past a limit set so that a hostile or broken file ends in this
        // sentence rather than in the app running out of memory.
        litor_io::Error::TooLarge(limit) => Failure {
            reason: t("The file is too large to open").into(),
            detail: match limit {
                litor_io::Limit::File(_) => tf(
                    "Litor opens model files of up to {mb} MB.",
                    &[("mb", &(litor_io::limits::FILE_BYTES / (1024 * 1024)))],
                ),
                litor_io::Limit::Entries(n) => tf(
                    "The archive holds {n} files, far more than a Studio model has. It may not be a Studio file, or it may be damaged.",
                    &[("n", &super::thousands(*n as u64))],
                ),
                litor_io::Limit::Unpacked => tf(
                    "Unpacked, the archive would take more than {mb} MB, far more than a model needs. It may be damaged, or built to fill memory.",
                    &[("mb", &(litor_io::limits::UNPACKED_BYTES / (1024 * 1024)))],
                ),
                litor_io::Limit::Parts => tf(
                    "The model places more than {parts} parts, counting every copy of every submodel. Litor stops there rather than run out of memory.",
                    &[("parts", &super::thousands(litor_io::limits::PARTS as u64))],
                ),
            },
        },
        litor_io::Error::Io(e) => Failure { reason: t("The file could not be read").into(), detail: super::reasons::io(e) },
    }
}

/// The markers to write into the scene: all of them but those for parts the
/// project file carries itself. Those are written as the parts they are and
/// made into markers again on the next open; written here too, they would
/// come back twice. One carried part takes out one marker, not every marker
/// that looks like it.
fn scene_markers(missing: &[MissingPart], mut carried: Vec<MissingPart>) -> Vec<Marker> {
    missing
        .iter()
        .filter(|m| match carried.iter().position(|c| c == *m) {
            Some(at) => {
                carried.swap_remove(at);
                false
            }
            None => true,
        })
        .map(Marker::from)
        .collect()
}

/// A file that read without an error and placed nothing is a failure too.
fn empty_failure(skipped: usize) -> Failure {
    Failure {
        reason: t("No parts were found in the file").into(),
        detail: if skipped > 0 {
            tf(
                "{lines} could not be understood. Check that it is an LDraw model.",
                &[("lines", &plural(skipped, "{n} line", "{n} lines"))],
            )
        } else {
            t("It has no part lines Litor can read. Check that it is an LDraw model.").into()
        },
    }
}

/// The parts the library renamed, found by asking the catalog the importer's
/// question again: placed, but not under the number the file used.
///
/// Parts are placed in file order, skipping the unknown ones, into a fresh
/// model whose ids count up from zero — so the k-th part placed is the k-th
/// smallest id.
fn renamed_of(catalog: &Catalog, imported: &litor_io::Imported, model: &Model) -> Vec<Renamed> {
    let mut ids: Vec<PartInstanceId> = model.iter().map(|i| i.id).collect();
    ids.sort_unstable();
    let mut lookup: HashMap<&str, Option<(PartId, bool)>> = HashMap::new();
    let mut found: BTreeMap<(String, String), Vec<u64>> = BTreeMap::new();
    let mut placed = 0;
    for part in &imported.parts {
        let resolved = *lookup.entry(part.designation.as_str()).or_insert_with(|| {
            let id = catalog.find_redirecting(&part.designation)?;
            Some((id, catalog.find(&part.designation).is_none()))
        });
        let Some((id, moved)) = resolved else { continue };
        let instance = ids.get(placed).copied();
        placed += 1;
        if moved && let Some(instance) = instance {
            found
                .entry((part.designation.clone(), catalog.designation(id).to_owned()))
                .or_default()
                .push(instance.0);
        }
    }
    if placed != ids.len() {
        // The importer did something this does not know about; better no
        // rows than rows naming the wrong parts.
        return Vec::new();
    }
    found.into_iter().map(|((from, to), ids)| Renamed { from, to, ids }).collect()
}

/// One row per part kind and reason, in the order the table shows them.
fn rows_of(catalog: &Catalog, model: &Model, missing: &[MissingPart], renamed: &[Renamed]) -> Vec<Row> {
    let mut rows = Vec::new();

    let mut unknown: BTreeMap<&str, usize> = BTreeMap::new();
    for m in missing {
        *unknown.entry(m.designation.as_str()).or_default() += 1;
    }
    for (part, qty) in unknown {
        rows.push(Row {
            view: MissingRow {
                part: part.to_owned(),
                name: t("Not in any library").into(),
                qty,
                why: Why::Unknown,
                keep: t("Keep placeholder").into(),
            },
            target: Target::Markers(part.to_owned()),
            log: format!("{part} × {qty} · not in any library · marked where it stands"),
        });
    }

    for r in renamed {
        let ids: Vec<PartInstanceId> =
            r.ids.iter().map(|i| PartInstanceId(*i)).filter(|id| model.get(*id).is_some()).collect();
        if ids.is_empty() {
            continue;
        }
        let name = catalog.find(&r.to).map_or_else(String::new, |id| catalog.description(id).to_owned());
        let qty = ids.len();
        rows.push(Row {
            view: MissingRow {
                part: r.from.clone(),
                name,
                qty,
                why: Why::Substituted,
                keep: tf("Show as {part}", &[("part", &r.to)]),
            },
            target: Target::Parts(ids),
            log: format!("{} × {qty} · renamed in the library · shown as {}", r.from, r.to),
        });
    }

    let mut refused: HashMap<PartId, Option<String>> = HashMap::new();
    let mut named: HashMap<u16, bool> = HashMap::new();
    let colours_known = catalog.has_ldraw();
    let mut no_shape: BTreeMap<String, (PartId, Vec<PartInstanceId>, String)> = BTreeMap::new();
    let mut odd: BTreeMap<(String, u16), (PartId, Vec<PartInstanceId>)> = BTreeMap::new();
    for inst in model.iter() {
        let reason = refused.entry(inst.part).or_insert_with(|| match catalog.source(inst.part) {
            litor_parts::ldraw_source::Source::Rejected { reason, .. } => Some(reason),
            _ => None,
        });
        if let Some(reason) = reason {
            no_shape
                .entry(catalog.designation(inst.part).to_owned())
                .or_insert_with(|| (inst.part, Vec::new(), reason.clone()))
                .1
                .push(inst.id);
        }
        let unnamed =
            colours_known && !*named.entry(inst.color).or_insert_with(|| catalog.color_name(inst.color) != "Unknown");
        if unnamed {
            odd.entry((catalog.designation(inst.part).to_owned(), inst.color))
                .or_insert_with(|| (inst.part, Vec::new()))
                .1
                .push(inst.id);
        }
    }
    for (part, (id, ids, reason)) in no_shape {
        let qty = ids.len();
        rows.push(Row {
            view: MissingRow {
                part: part.clone(),
                name: catalog.description(id).to_owned(),
                qty,
                why: Why::NoGeometry,
                keep: t("Keep placeholder").into(),
            },
            target: Target::Parts(ids),
            log: format!("{part} × {qty} · no usable shape · {reason}"),
        });
    }
    for ((part, code), (id, ids)) in odd {
        let qty = ids.len();
        rows.push(Row {
            view: MissingRow {
                part: format!("{part} · {code}"),
                name: tf("{name} · colour {code}", &[("name", &catalog.description(id)), ("code", &code)]),
                qty,
                why: Why::OddColour,
                keep: tf("Keep colour {code}", &[("code", &code)]),
            },
            target: Target::Parts(ids),
            log: format!("Colour {code} × {qty} on {part} · not in LDConfig · drawn grey"),
        });
    }
    rows
}

/// What the notes are made from.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Counts {
    /// Parts and kinds, for each reason; for colours, parts and codes.
    unknown: (usize, usize),
    renamed: (usize, usize),
    no_shape: (usize, usize),
    odd_colour: (usize, usize),
    /// Colours outside every LDraw code, which the reader already replaced.
    direct_colours: usize,
    skipped: usize,
    lifted_ldu: f32,
    steps: usize,
    submodels: usize,
    /// Parts under a texture, drawn with it and the texture kept.
    textured: usize,
}

fn counts_of(report: &Report, rows: &[MissingRow]) -> Counts {
    let mut c = Counts {
        direct_colours: report.unknown_colors.len(),
        skipped: report.skipped.len(),
        lifted_ldu: report.lifted_ldu,
        steps: report.steps,
        submodels: report.submodels,
        textured: report.textures.iter().map(|t| t.parts.len()).sum(),
        ..Counts::default()
    };
    let mut codes = BTreeSet::new();
    for row in rows {
        let slot = match row.why {
            Why::Unknown => &mut c.unknown,
            Why::Substituted => &mut c.renamed,
            Why::NoGeometry => &mut c.no_shape,
            Why::OddColour => {
                codes.insert(row.part.rsplit(" · ").next().unwrap_or_default().to_owned());
                c.odd_colour.0 += row.qty;
                continue;
            }
        };
        slot.0 += row.qty;
        slot.1 += 1;
    }
    c.odd_colour.1 = codes.len();
    c
}

/// "Litor noticed": what needs a look first, then what is worth knowing,
/// then what went as it should.
fn notes_for(c: &Counts) -> Vec<Note> {
    let note = |tone, title: String, detail: &str| Note { tone, title, detail: detail.to_owned() };
    // "14 parts (2 kinds) are not in the library": the sentence, said for
    // one part or for many, with the counts put in.
    let kinds = |(parts, kinds): (usize, usize), one: &'static str, many: &'static str| {
        tf(
            if parts == 1 { one } else { many },
            &[("parts", &plural(parts, "{n} part", "{n} parts")), ("kinds", &plural(kinds, "{n} kind", "{n} kinds"))],
        )
    };
    let steps = |n| plural(n, "{n} step", "{n} steps");
    let submodels = |n| plural(n, "{n} submodel", "{n} submodels");
    let mut notes = Vec::new();
    if c.unknown.0 > 0 {
        notes.push(note(
            Tone::Warn,
            kinds(c.unknown, "{parts} ({kinds}) is not in the library", "{parts} ({kinds}) are not in the library"),
            t("Marked where they stand with their numbers kept, listed in BUILD > In model"),
        ));
    }
    if c.no_shape.0 > 0 {
        notes.push(note(
            Tone::Warn,
            kinds(c.no_shape, "{parts} ({kinds}) has no usable shape", "{parts} ({kinds}) have no usable shape"),
            t("Drawn as stand-ins with their numbers kept"),
        ));
    }
    if c.odd_colour.0 > 0 {
        let template = if c.odd_colour.0 == 1 {
            "{parts} uses a colour LDraw does not define"
        } else {
            "{parts} use a colour LDraw does not define"
        };
        notes.push(note(
            Tone::Warn,
            tf(template, &[("parts", &plural(c.odd_colour.0, "{n} part", "{n} parts"))]),
            t("Drawn grey, with the colour code kept"),
        ));
    }
    if c.direct_colours > 0 {
        let template = if c.direct_colours == 1 {
            "{colours} is not an LDraw colour code"
        } else {
            "{colours} are not an LDraw colour code"
        };
        notes.push(note(
            Tone::Warn,
            tf(template, &[("colours", &plural(c.direct_colours, "{n} colour", "{n} colours"))]),
            t("Those parts take the colour of the part around them"),
        ));
    }
    if c.skipped > 0 {
        notes.push(note(
            Tone::Warn,
            tf("{lines} could not be read", &[("lines", &plural(c.skipped, "{n} line", "{n} lines"))]),
            t("Listed in the report"),
        ));
    }
    if c.renamed.0 > 0 {
        notes.push(note(
            Tone::Info,
            kinds(c.renamed, "{parts} ({kinds}) renamed in the library", "{parts} ({kinds}) renamed in the library"),
            t("Shown under their current numbers"),
        ));
    }
    if c.textured > 0 {
        notes.push(note(
            Tone::Info,
            tf("{parts} under a texture", &[("parts", &plural(c.textured, "{n} part", "{n} parts"))]),
            t("Drawn with their images. The texture is kept with the project and written back on an LDraw export"),
        ));
    }
    if c.lifted_ldu > 0.0 {
        notes.push(note(
            Tone::Info,
            t("The model sat below the ground").into(),
            &tf("Raised by {lift} onto the base plate · nothing else moved", &[("lift", &lift(c.lifted_ldu))]),
        ));
    }
    if c.steps > 1 || c.submodels > 0 {
        let (title, detail) = match (c.steps > 1, c.submodels > 0) {
            (true, true) => (
                t("Steps and submodels came through"),
                tf(
                    "{steps} and {submodels}, names and order kept from the file",
                    &[("steps", &steps(c.steps)), ("submodels", &submodels(c.submodels))],
                ),
            ),
            (true, false) => {
                (t("Steps came through"), tf("{steps}, in the file's order", &[("steps", &steps(c.steps))]))
            }
            _ => (
                t("Submodels came through"),
                tf("{submodels}, names kept from the file", &[("submodels", &submodels(c.submodels))]),
            ),
        };
        notes.push(note(Tone::Done, title.into(), &detail));
    }
    if !notes.iter().any(|n| n.tone.needs_a_look()) {
        notes.insert(0, note(Tone::Done, t("Every part and colour was found").into(), ""));
    }
    notes
}

/// A lift, in studs when it is at least one.
fn lift(ldu: f32) -> String {
    lift_in(crate::i18n::current(), ldu)
}

/// The report is kept with the project, so its lines are written in English
/// whatever the interface is drawn in.
fn en_plural(n: usize, one: &'static str, many: &'static str) -> String {
    crate::i18n::plural_in(crate::i18n::Lang::En, n, one, many)
}

fn lift_in(lang: crate::i18n::Lang, ldu: f32) -> String {
    if ldu >= 20.0 {
        let studs = (ldu / 20.0).round() as usize;
        crate::i18n::plural_in(lang, studs, "{n} stud", "{n} studs")
    } else {
        format!("{ldu:.0} LDU")
    }
}

/// The parts and markers a set of choices takes out.
fn removals(rows: &[Row], choices: &[Use]) -> (Vec<PartInstanceId>, BTreeSet<String>) {
    let mut ids = Vec::new();
    let mut markers = BTreeSet::new();
    for (row, choice) in rows.iter().zip(choices) {
        if *choice != Use::Remove {
            continue;
        }
        match &row.target {
            Target::Markers(part) => {
                markers.insert(part.clone());
            }
            Target::Parts(parts) => ids.extend(parts.iter().copied()),
        }
    }
    ids.sort_unstable();
    ids.dedup();
    (ids, markers)
}

fn removal_lines(at: u64, rows: &[Row], choices: &[Use]) -> Vec<ReportLine> {
    rows.iter()
        .zip(choices)
        .filter(|(_, c)| **c == Use::Remove)
        .map(|(row, _)| line(at, Tone::Info, format!("{} × {} · removed from this project", row.view.part, row.view.qty)))
        .collect()
}

// ---------------------------------------------------------------------------
// the app
// ---------------------------------------------------------------------------

/// A model file read and placed off the UI thread: everything the preview
/// needs but its picture, which wants the GPU.
pub(super) struct ModelRead {
    path: PathBuf,
    file: String,
    kind: String,
    lines: Vec<ReportLine>,
    read: Result<Read, Failure>,
    /// The catalog with the parts the file carries itself added, when it
    /// carries any the catalog lacks; the scratch workspace's ids are this
    /// one's. Made here, off the UI thread, and swapped in only when the
    /// preview is opened in BUILD (`open_import`), so a cancelled import
    /// leaves the catalog as it was.
    catalog: Option<Arc<Catalog>>,
}

/// The worker's half of an import: read the file and place it in a scratch
/// workspace of its own. `None` once cancelled. See `open_flow.rs`, which
/// runs it, and [`LitorApp::show_import`], which takes what it read.
pub(super) fn read_model(catalog: &Catalog, path: &Path, ticket: &crate::jobs::Ticket) -> Option<ModelRead> {
    let file = file_name(path);
    let kind = path.extension().map_or_else(String::new, |e| e.to_string_lossy().to_lowercase());
    let at = now();
    let mut lines = Vec::new();
    ticket.stage("Reading the file");
    let mut extended = None;
    let read = match litor_io::read(path) {
        Err(e) => Err(failure_of(&e)),
        Ok(imported) if imported.parts.is_empty() => Err(empty_failure(imported.skipped.len())),
        Ok(imported) => {
            ticket.check().ok()?;
            ticket.stage("Placing the parts");
            extended = part_files(catalog, &imported, at, &mut lines);
            let placed_in = extended.as_deref().unwrap_or(catalog);
            Ok(read_import(placed_in, path, &file, &imported, at, &mut lines))
        }
    };
    ticket.check().ok()?;
    if let Err(failure) = &read {
        lines.push(line(at, Tone::Bad, format!("Could not read {file} · {}", failure.reason)));
    }
    Some(ModelRead { path: path.to_path_buf(), file, kind, lines, read, catalog: extended })
}

/// The parts a file carries itself — a Studio archive's custom parts, an
/// MPD's own part files, the files beside a model — as a catalog with them
/// added, so they arrive as parts and not as markers. Every id already in
/// the catalog stays what it was. `None` when the file brings nothing the
/// catalog lacks.
fn part_files(catalog: &Catalog, imported: &litor_io::Imported, at: u64, lines: &mut Vec<ReportLine>) -> Option<Arc<Catalog>> {
    let (larger, added) = litor_build::import::catalog_for(catalog, imported)?;
    if added.is_empty() {
        // Only the images its textures use.
        return Some(Arc::new(larger));
    }
    const SHOWN: usize = 5;
    let mut names = added.iter().take(SHOWN).cloned().collect::<Vec<_>>().join(", ");
    if added.len() > SHOWN {
        names.push_str(", …");
    }
    lines.push(line(
        at,
        Tone::Info,
        format!("{} from the file itself · {names}", en_plural(added.len(), "{n} part", "{n} parts")),
    ));
    Some(Arc::new(larger))
}

fn read_import(
    catalog: &Catalog,
    path: &Path,
    file: &str,
    imported: &litor_io::Imported,
    at: u64,
    lines: &mut Vec<ReportLine>,
) -> Read {
    let mut workspace = Workspace::new();
    let report = litor_build::import::into_workspace(&mut workspace, catalog, imported);
    let renamed = renamed_of(catalog, imported, workspace.model());
    let rows = rows_of(catalog, workspace.model(), &report.missing_at, &renamed);
    let views: Vec<MissingRow> = rows.iter().map(|r| r.view.clone()).collect();
    let notes = notes_for(&counts_of(&report, &views));
    let carried = litor_build::import::carried(imported, &report);

    // The report: what was read, then each thing that did not come
    // through as itself.
    let mut first = format!("Read {file}");
    if !imported.source.is_empty() {
        first.push_str(&format!(" · Studio archive · {}", imported.source));
    }
    if let Ok(meta) = std::fs::metadata(path) {
        first.push_str(&format!(" · {:.1} MB", meta.len() as f64 / 1_048_576.0));
    }
    lines.push(line(at, Tone::Info, first));
    lines.push(line(
        at,
        Tone::Done,
        format!(
            "{}, {}, {}",
            en_plural(imported.parts.len(), "{n} part", "{n} parts"),
            en_plural(report.submodels, "{n} submodel", "{n} submodels"),
            en_plural(report.steps, "{n} step", "{n} steps")
        ),
    ));
    for row in &rows {
        let tone = if row.view.why == Why::Substituted { Tone::Info } else { Tone::Warn };
        lines.push(line(at, tone, row.log.clone()));
    }
    // Drawn with their images, and kept: saved with the project and written
    // back on an LDraw export. An image the file names and nothing has is
    // said, so plain parts are not taken for a texture drawn.
    let textured = imported.textured;
    if textured.parts + textured.lines > 0 {
        lines.push(line(
            at,
            Tone::Info,
            format!(
                "{} under a TEXMAP · drawn with its image, the texture is kept and written back on export{}",
                en_plural(textured.parts, "{n} part", "{n} parts"),
                if imported.images.is_empty() {
                    String::new()
                } else {
                    format!(" · {} kept with it", en_plural(imported.images.len(), "{n} image", "{n} images"))
                }
            ),
        ));
    }
    // An image a texture names that neither the file nor the library has,
    // or that is not a PNG that can be read: its parts are drawn plain.
    let unreadable: Vec<String> =
        imported.texture_images().into_iter().filter(|name| catalog.texture_image(name).is_err()).collect();
    if !unreadable.is_empty() {
        lines.push(line(
            at,
            Tone::Warn,
            format!(
                "{} not drawn · {} · not found, or not a PNG that can be read; the parts under it are drawn in their own colours",
                en_plural(unreadable.len(), "{n} texture image", "{n} texture images"),
                unreadable.join(", ")
            ),
        ));
    }
    for code in &report.unknown_colors {
        lines.push(line(at, Tone::Warn, format!("Colour 0x{code:X} · not an LDraw code · took the colour around it")));
    }
    const SHOWN: usize = 20;
    for skipped in report.skipped.iter().take(SHOWN) {
        lines.push(line(at, Tone::Warn, format!("Line not read · {skipped}")));
    }
    if report.skipped.len() > SHOWN {
        lines.push(line(at, Tone::Warn, format!("{} more lines not read", report.skipped.len() - SHOWN)));
    }
    if report.lifted_ldu > 0.0 {
        lines.push(line(at, Tone::Info, format!("Model sat {} below the ground · raised", lift_in(crate::i18n::Lang::En, report.lifted_ldu))));
    }

    // The picture is drawn on the UI thread when this lands
    // (`LitorApp::show_import`): it wants the GPU.
    Read {
        parts: imported.parts.len(),
        choices: vec![Use::Keep; rows.len()],
        workspace,
        report,
        renamed,
        rows,
        notes,
        carried,
        pixels: None,
        texture: None,
    }
}

impl LitorApp {
    /// **The hook `import_file` calls.** Read a model file into a scratch
    /// workspace and show it back; the document is untouched until Open in
    /// BUILD. The reading happens off the UI thread (`open_flow.rs`), and
    /// lands in [`LitorApp::show_import`].
    pub(super) fn preview_import(&mut self, path: &Path) {
        self.start_import(path);
    }

    /// What [`read_model`] read, shown as the preview.
    pub(super) fn show_import(&mut self, mut model: ModelRead) {
        if let Ok(read) = &mut model.read {
            let catalog = model.catalog.clone().unwrap_or_else(|| self.catalog.clone());
            read.pixels = self.import_thumbnail(&catalog, read.workspace.model());
        }
        let ModelRead { path, file, kind, lines, read, catalog } = model;
        self.status = match &read {
            Ok(_) => tf("Read {file} — check it, then open it in BUILD.", &[("file", &file)]),
            Err(failure) => tf("Could not read {file} — {reason}", &[("file", &file), ("reason", &failure.reason)]),
        };
        let target = self.import_target(&path);
        let base = self.catalog.clone();
        self.import_flow.preview =
            Some(Box::new(Preview { path, file, kind, read, target, target_chosen: false, lines, base, catalog }));
        self.import_flow.resolve = None;
        self.import_flow.report = None;
        self.import_flow.replace = None;
    }

    /// A picture of the model, through PHOTO's offscreen path. Once per
    /// import, so its cost is a moment at the end of reading the file.
    fn import_thumbnail(&self, catalog: &Catalog, model: &Model) -> Option<(Vec<u8>, [usize; 2])> {
        if model.is_empty() {
            return None;
        }
        let mut grouped: HashMap<PartId, Vec<litor_render::Instance>> = HashMap::new();
        let mut bounds: Option<litor_model::Aabb> = None;
        let mut boxes = Vec::with_capacity(model.len());
        for inst in model.iter() {
            let b = inst.aabb(catalog.size(inst.part).extent());
            bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
            boxes.push((glam::Vec3::from(b.min), glam::Vec3::from(b.max)));
            let colour = catalog.color(inst.color);
            grouped.entry(inst.part).or_default().push(
                litor_render::Instance::new(inst.transform().to_mat4(), colour.linear(), 0)
                    .with_material(litor_render::material_of(colour.material)),
            );
        }
        let b = bounds?;
        let (width, height) = (560u32, 464u32);
        let scene = litor_photo::Scene::default();
        let mut camera = crate::camera::OrbitCamera::default();
        camera.fov_y = scene.lens.vertical_fov();
        camera.frame_boxes(&boxes, width as f32 / height as f32);
        let pixels = crate::ui::photo::render_photo(
            &self.device,
            &self.queue,
            catalog,
            &(grouped, Some(b)),
            &scene,
            &camera,
            (width, height),
            None,
        )
        .ok()?;
        Some((pixels, [width as usize, height as usize]))
    }

    /// `~/Models/<name>.litor`, or the folder Preferences names.
    fn import_target(&self, path: &Path) -> PathBuf {
        let folder = if self.settings.general.project_directory.trim().is_empty() {
            home_dir().map_or_else(|| PathBuf::from("."), |h| PathBuf::from(h).join("Models"))
        } else {
            self.settings.general.resolved_directory()
        };
        let stem = path.file_stem().map_or_else(|| "model".into(), |s| s.to_string_lossy().into_owned());
        folder.join(format!("{stem}.litor"))
    }

    /// Open the previewed model as the document, and write it as a project
    /// at `target`.
    fn open_import(&mut self, target: PathBuf) {
        let Some(preview) = self.import_flow.preview.take() else { return };
        // The preview's ids are the catalog's it was read against. A library
        // swapped in since would make them other parts: read it again.
        if !Arc::ptr_eq(&preview.base, &self.catalog) {
            self.preview_import(&preview.path);
            return;
        }
        let Preview { path, file, read, mut lines, catalog, .. } = *preview;
        let Ok(mut read) = read else { return };
        // The parts the file brought join the catalog now, and only now:
        // every id already in it stays what it was.
        if let Some(catalog) = catalog {
            self.adopt_larger_catalog(catalog);
        }
        self.import_flow.resolve = None;
        self.import_flow.report = None;
        self.import_flow.replace = None;

        // The choices, made on the copy that is about to become the document.
        let at = now();
        let (ids, markers) = removals(&read.rows, &read.choices);
        lines.extend(removal_lines(at, &read.rows, &read.choices));
        lines.extend(read.report.flex_notes.iter().map(|n| line(at, Tone::Info, super::flexible::note_line(n))));
        read.workspace.remove_parts(&self.catalog, &ids);
        let mut missing = read.report.missing_at.clone();
        missing.retain(|m| !markers.contains(&m.designation));
        let model = read.workspace.model();
        let renamed: Vec<Renamed> = read
            .renamed
            .into_iter()
            .map(|mut r| {
                r.ids.retain(|i| model.get(PartInstanceId(*i)).is_some());
                r
            })
            .filter(|r| !r.ids.is_empty())
            .collect();

        // What `import_file` did when it replaced the document at once.
        //
        // Imported parts arrive with free transforms — a real Studio model
        // turns parts by fifteen degrees and places them a third of an LDU
        // off the lattice — so they are placed exactly as the file says
        // rather than rounded onto the build grid.
        self.workspace.load_model(&self.catalog, model.clone());
        self.missing_parts = missing;
        self.forget_file_notes();
        self.note_flexibles(file.clone(), &read.report.flex_notes);
        // Saved with the project from its first save on, which is below.
        self.opened.carried = std::mem::take(&mut read.carried);
        self.refresh_model_textures();
        self.undo_log.clear(&self.workspace);
        self.selection.clear();
        self.hover = None;
        self.current_step = self.workspace.model().last_step();
        self.step_name_for = None;
        self.step_view = super::StepView::Whole;
        self.active_submodel = None;
        self.document = None;
        self.lefa_link = None;
        self.stage = litor_photo::stage::Stage::default();
        self.references = crate::reference::References::default();
        self.reload_references();
        self.poses = litor_build::rig::PoseLibrary::default();
        self.held_part = None;
        self.rig_edits = litor_build::rig::RigEdits::default();
        self.rebuild_rig_quietly();
        self.frame_loaded();
        // An import *is* the document now, and nothing in it is unsaved
        // work the builder did here.
        self.mark_saved();
        self.begin_session();
        self.loaded(Some(&path), crate::storage::Touch::Imported);
        for (name, count) in read.report.unknown_parts.iter().take(3) {
            eprintln!("import: {count} x {name} is not in the catalog");
        }
        for skipped in read.report.skipped.iter().take(3) {
            eprintln!("import: {skipped}");
        }

        let summary = read.report.summary();
        lines.push(line(at, Tone::Done, format!("Opened in BUILD as {}", shown_path(&target))));
        self.import_flow.record = Some(ImportRecord { file, lines, renamed });

        if let Some(parent) = target.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        self.save_to(&target);
        if self.document.as_deref() == Some(target.as_path()) {
            self.status = tf("{summary} · saved as {path}", &[("summary", &summary), ("path", &shown_path(&target))]);
        } else if let Some(record) = &mut self.import_flow.record {
            // `save_to` said why in the status line; the model stays open,
            // unsaved, and Save asks where.
            record.lines.push(line(now(), Tone::Warn, format!("Not saved to {}", shown_path(&target))));
        }
    }

    // -- the parts it could not draw -----------------------------------------

    /// **The hook BUILD calls** — the "placeholder parts · Review" line, or
    /// Project, Missing parts: the table, for the open model.
    pub(super) fn open_missing_parts(&mut self) {
        let renamed = self.import_flow.record.as_ref().map_or(&[][..], |r| &r.renamed[..]);
        let rows = rows_of(&self.catalog, self.workspace.model(), &self.missing_parts, renamed);
        if rows.is_empty() {
            self.status = t("Every part in this model is drawn as itself.").into();
            return;
        }
        let file = match (&self.import_flow.record, &self.document) {
            (Some(record), _) if !record.file.is_empty() => record.file.clone(),
            (_, Some(doc)) => file_name(doc),
            _ => t("this model").into(),
        };
        self.import_flow.resolve = Some(Resolve {
            views: rows.iter().map(|r| r.view.clone()).collect(),
            choices: vec![Use::Keep; rows.len()],
            rows,
            file,
            for_preview: false,
        });
    }

    /// Take out of the open project what the builder chose to remove.
    fn apply_missing(&mut self, rows: &[Row], choices: &[Use]) {
        let (ids, markers) = removals(rows, choices);
        if ids.is_empty() && markers.is_empty() {
            self.status = t("Nothing changed: every part is kept as it is.").into();
            return;
        }
        let placed = self.workspace.remove_parts(&self.catalog, &ids);
        if placed > 0 {
            self.selection.retain(|id| ids.binary_search(&id).is_err());
        }
        let before = self.missing_parts.len();
        self.missing_parts.retain(|m| !markers.contains(&m.designation));
        // A marker for a part the project file itself carries goes from the
        // file with it.
        self.forget_carried_parts(&markers);
        let unplaced = before - self.missing_parts.len();
        if unplaced > 0 {
            // Markers are not in the undo history, but they are saved with
            // the project — so the project has changed.
            self.touched();
        }
        let added = removal_lines(now(), rows, choices);
        let record = self.import_flow.record.get_or_insert_with(ImportRecord::default);
        record.lines.extend(added);
        self.status = tf(
            "Removed {parts} from this project. The model file keeps them.",
            &[("parts", &plural(placed + unplaced, "{n} part", "{n} parts"))],
        );
    }

    // -- the report ----------------------------------------------------------

    /// Project, Import report.
    pub(super) fn open_import_report(&mut self) {
        if self.import_flow.record.is_some() {
            self.import_flow.report = Some(ReportOf::Project);
        }
    }

    /// Whether Project, Import report has anything to show: the project came
    /// from a model file. The menu greys the row otherwise.
    pub(super) fn has_import_report(&self) -> bool {
        self.import_flow.record.as_ref().is_some_and(|r| !r.lines.is_empty())
    }

    // -- saved with the project ------------------------------------------------

    /// **The hook `document_json_named` calls:** the import's record, into
    /// the scene object.
    pub(super) fn import_into_scene(&self, scene: &mut serde_json::Map<String, serde_json::Value>) {
        let missing = scene_markers(&self.missing_parts, self.carried_markers());
        if self.import_flow.record.is_none() && missing.is_empty() {
            return;
        }
        let record = self.import_flow.record.clone().unwrap_or_default();
        let stored = Stored { file: record.file, lines: record.lines, renamed: record.renamed, missing };
        if let Ok(value) = serde_json::to_value(stored) {
            scene.insert(SCENE_KEY.into(), value);
        }
    }

    /// **The hook `load_json` calls:** the record back out of the scene, and
    /// the markers with it. A project with none has no missing parts — not
    /// the last import's.
    pub(super) fn restore_import(&mut self, scene: Option<&serde_json::Value>) {
        let stored: Option<Stored> =
            scene.and_then(|s| s.get(SCENE_KEY)).and_then(|v| serde_json::from_value(v.clone()).ok());
        let Some(stored) = stored else {
            self.missing_parts.clear();
            self.import_flow.record = None;
            return;
        };
        self.missing_parts = stored.missing.iter().map(MissingPart::from).collect();
        let empty = stored.file.is_empty() && stored.lines.is_empty() && stored.renamed.is_empty();
        self.import_flow.record =
            (!empty).then_some(ImportRecord { file: stored.file, lines: stored.lines, renamed: stored.renamed });
    }

    /// A new model, or the sample: no import behind it, and no file.
    pub(super) fn forget_import(&mut self) {
        self.import_flow.record = None;
        self.forget_file_notes();
    }

    // -- unsaved changes -------------------------------------------------------

    /// The words of the unsaved-changes dialog, for `confirm_window`.
    pub(super) fn save_changes_words(&self, pending: &Pending) -> [String; 4] {
        let name = self
            .document
            .as_ref()
            .and_then(|p| p.file_stem())
            .map_or_else(|| t("Untitled").to_owned(), |n| n.to_string_lossy().into_owned());
        let n = self.document_revision().wrapping_sub(self.saved_revision);
        let n = if n == 0 || n > 1_000_000 { 1 } else { n as usize };
        let changes = plural(n, "{n} change", "{n} changes");
        let changes = match self.document.as_deref().and_then(modified).map(secs) {
            Some(at) if now().saturating_sub(at) < 20 * 3_600 => {
                tf("{changes} since {time}.", &[("changes", &changes), ("time", &clock_hm(at))])
            }
            Some(at) => tf("{changes} since {time}.", &[("changes", &changes), ("time", &crate::ui::home::ago(now(), at))]),
            None => tf("{changes}, never saved.", &[("changes", &changes)]),
        };
        let autosave = if !self.settings.files.autosave {
            t("Autosave is off.").to_owned()
        } else if self.autosaved_revision != self.saved_revision {
            let at = SystemTime::now().checked_sub(self.last_autosave.elapsed()).map_or_else(now, secs);
            tf("An autosave from {time} holds them; Don't save deletes it.", &[("time", &clock_hm(at))])
        } else {
            t("Nothing has been autosaved since.").to_owned()
        };
        [name, changes, autosave, tf("Then Litor will {what}", &[("what", &pending.describe())])]
    }

    /// D02's unsaved-changes dialog, for `confirm_window`.
    pub(super) fn ask_save_changes(&self, ctx: &egui::Context, pending: &Pending) -> Option<dialogs::SaveChoice> {
        let [name, changes, autosave, then] = self.save_changes_words(pending);
        dialogs::save_changes(ctx, &SaveChangesView { name: &name, changes: &changes, autosave: &autosave, then: &then })
    }

    // -- drawing -------------------------------------------------------------

    /// **The hook `ui()` calls once a frame:** whichever of these dialogs is
    /// on top, and the check for a file changed on disk.
    pub(super) fn import_dialogs(&mut self, ctx: &egui::Context) {
        self.watch_disk(ctx);
        if self.import_flow.replace.is_some() {
            self.replace_dialog(ctx);
        } else if self.import_flow.resolve.is_some() {
            self.resolve_dialog(ctx);
        } else if self.import_flow.report.is_some() {
            self.report_dialog(ctx);
        } else if self.file_notes_open() {
            self.file_notes_dialog(ctx);
        } else if self.import_flow.preview.is_some() {
            self.preview_dialog(ctx);
        } else if self.confirm.is_none() && self.import_flow.disk.changed.is_some() {
            self.disk_dialog(ctx);
        }
    }

    fn preview_dialog(&mut self, ctx: &egui::Context) {
        let Some(preview) = self.import_flow.preview.as_mut() else { return };
        if let Ok(read) = &mut preview.read
            && let Some((pixels, size)) = read.pixels.take()
        {
            let image = egui::ColorImage::from_rgba_unmultiplied(size, &pixels);
            read.texture = Some(ctx.load_texture("litor.import.thumbnail", image, egui::TextureOptions::LINEAR));
        }
        let target = shown_path(&preview.target);
        let exists = !preview.target_chosen && preview.target.exists();
        let outcome = match &preview.read {
            Ok(read) => Outcome::Read(ReadView {
                parts: read.parts,
                submodels: read.report.submodels,
                steps: read.report.steps,
                notes: &read.notes,
                thumbnail: read.texture.as_ref().map(egui::TextureHandle::id),
                kind: &preview.kind,
                target: &target,
                target_exists: exists,
                can_resolve: !read.rows.is_empty(),
            }),
            Err(failure) => Outcome::Failed { reason: &failure.reason, detail: &failure.detail },
        };
        let Some(action) = dialogs::import_preview(ctx, &ImportView { file: &preview.file, outcome }) else { return };

        match action {
            ImportAction::Cancel => {
                self.import_flow.preview = None;
                self.status = t("Import cancelled. Nothing was opened or saved.").into();
            }
            ImportAction::Open => {
                let target = preview.target.clone();
                if exists {
                    let alternative = free_name(&target, Path::exists);
                    self.import_flow.replace = Some(Replace { target, alternative });
                } else {
                    self.open_import(target);
                }
            }
            ImportAction::ChangeTarget => {
                let mut dialog = rfd::FileDialog::new()
                    .add_filter(t("Litor project"), &["litor"])
                    .set_title(t("Save the project as"));
                if let Some(folder) = preview.target.parent().filter(|p| p.is_dir()) {
                    dialog = dialog.set_directory(folder);
                }
                if let Some(name) = preview.target.file_name() {
                    dialog = dialog.set_file_name(name.to_string_lossy());
                }
                if let Some(mut picked) = dialog.save_file() {
                    if picked.extension().is_none() {
                        picked.set_extension("litor");
                    }
                    preview.target = picked;
                    preview.target_chosen = true;
                }
            }
            ImportAction::Resolve => {
                if let Ok(read) = &preview.read {
                    self.import_flow.resolve = Some(Resolve {
                        views: read.rows.iter().map(|r| r.view.clone()).collect(),
                        rows: read.rows.clone(),
                        choices: read.choices.clone(),
                        file: preview.file.clone(),
                        for_preview: true,
                    });
                }
            }
            ImportAction::SeeReport => self.import_flow.report = Some(ReportOf::Preview),
            ImportAction::ChooseAnother => {
                self.import_flow.preview = None;
                let picked = rfd::FileDialog::new()
                    .add_filter(t("Models"), &["io", "ldr", "mpd"])
                    .set_title(t("Import a model"))
                    .pick_file();
                if let Some(path) = picked {
                    self.preview_import(&path);
                }
            }
            ImportAction::CopyDetails => {
                if let Err(failure) = &preview.read {
                    ctx.copy_text(format!("Could not read {}\n{}\n{}", preview.path.display(), failure.reason, failure.detail));
                    self.status = t("Copied the details.").into();
                }
            }
        }
    }

    fn resolve_dialog(&mut self, ctx: &egui::Context) {
        let Some(resolve) = self.import_flow.resolve.as_mut() else { return };
        let note = if resolve.for_preview {
            t("Applied when you open the model")
        } else {
            t("Placed parts removed here come back with Undo")
        };
        let view = MissingView { file: &resolve.file, rows: &resolve.views, note };
        let Some(action) = dialogs::missing_parts(ctx, &view, &mut resolve.choices) else { return };
        let Some(resolve) = self.import_flow.resolve.take() else { return };
        if action == MissingAction::Cancel {
            return;
        }
        if resolve.for_preview {
            if let Some(Ok(read)) = self.import_flow.preview.as_mut().map(|p| &mut p.read) {
                read.choices = resolve.choices;
            }
        } else {
            self.apply_missing(&resolve.rows, &resolve.choices);
        }
    }

    fn report_dialog(&mut self, ctx: &egui::Context) {
        let (file, lines) = match self.import_flow.report {
            Some(ReportOf::Preview) => match &self.import_flow.preview {
                Some(p) => (p.file.as_str(), &p.lines[..]),
                None => ("", &[][..]),
            },
            Some(ReportOf::Project) => match &self.import_flow.record {
                Some(r) => (r.file.as_str(), &r.lines[..]),
                None => ("", &[][..]),
            },
            None => return,
        };
        let file = if file.is_empty() { t("this project") } else { file };
        let title = t("Import report");
        let under = tf("Kept with the project · from {file}", &[("file", &file)]);
        let action = dialogs::import_report(ctx, &ReportView { title, under: &under, lines, clock: &clock });
        match action {
            Some(ReportAction::Copy) => {
                ctx.copy_text(dialogs::report_text(title, file, lines, &clock));
                self.status = t("Copied the import report.").into();
            }
            Some(ReportAction::Close) => self.import_flow.report = None,
            None => {}
        }
    }

    fn replace_dialog(&mut self, ctx: &egui::Context) {
        let Some(replace) = &self.import_flow.replace else { return };
        let name = file_name(&replace.target);
        let folder = replace.target.parent().map_or_else(String::new, shown_path);
        let saved = modified(&replace.target).map(|t| crate::ui::home::ago(now(), secs(t)));
        let alternative = file_name(&replace.alternative);
        let view = ReplaceView { name: &name, folder: &folder, saved: saved.as_deref(), alternative: &alternative };
        let Some(choice) = dialogs::replace_file(ctx, &view) else { return };
        let Some(replace) = self.import_flow.replace.take() else { return };
        match choice {
            ReplaceChoice::Cancel => {}
            ReplaceChoice::Replace => self.open_import(replace.target),
            ReplaceChoice::KeepBoth => self.open_import(replace.alternative),
        }
    }

    // -- a file changed on disk ----------------------------------------------

    /// Notice when the open project's file was written by something else.
    ///
    /// Asked of the disk only when the window comes back to the front —
    /// which is when another app can have had it — and compared against the
    /// time read after this app last loaded or saved it.
    fn watch_disk(&mut self, ctx: &egui::Context) {
        let disk = &mut self.import_flow.disk;
        let focused = ctx.input(|i| i.viewport().focused.unwrap_or(true));
        let came_back = focused && !disk.focused;
        disk.focused = focused;
        let Some(doc) = self.document.clone() else {
            disk.key = None;
            disk.changed = None;
            return;
        };
        let key = (doc.clone(), self.saved_revision, self.doc_revision_saved);
        if disk.key.as_ref() != Some(&key) {
            disk.key = Some(key);
            disk.modified = modified(&doc);
            disk.changed = None;
            return;
        }
        if came_back && disk.changed.is_none() {
            let now = modified(&doc);
            if now.is_some() && now != disk.modified {
                disk.changed = now;
            }
        }
    }

    fn disk_dialog(&mut self, ctx: &egui::Context) {
        let Some(doc) = self.document.clone() else { return };
        let Some(at) = self.import_flow.disk.changed else { return };
        let name = file_name(&doc);
        let when = tf("at {time}", &[("time", &clock_hm(secs(at)))]);
        let view = dialogs::DiskView { name: &name, when: &when, dirty: self.is_dirty() };
        let Some(choice) = dialogs::changed_on_disk(ctx, &view) else { return };
        self.import_flow.disk.changed = None;
        self.import_flow.disk.modified = Some(at);
        match choice {
            DiskChoice::KeepMine => {
                self.status = tf("Kept your copy. The next save writes it over {name}.", &[("name", &name)]);
            }
            DiskChoice::LoadFromDisk => self.open_path(&doc),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report() -> Report {
        Report { placed: 10, steps: 1, ..Report::default() }
    }

    fn row(part: &str, qty: usize, why: Why) -> MissingRow {
        MissingRow { part: part.into(), name: String::new(), qty, why, keep: "Keep placeholder".into() }
    }

    #[test]
    fn a_clean_import_says_so_and_nothing_else_needs_a_look() {
        let notes = notes_for(&counts_of(&report(), &[]));
        assert_eq!(notes.len(), 1, "{notes:?}");
        assert_eq!(notes[0].title, "Every part and colour was found");
        assert!(!notes.iter().any(|n| n.tone.needs_a_look()));
    }

    #[test]
    fn missing_parts_are_counted_by_part_and_by_kind() {
        let rows = [row("99999", 6, Why::Unknown), row("x1960", 8, Why::Unknown), row("13965", 2, Why::NoGeometry)];
        let c = counts_of(&report(), &rows);
        assert_eq!(c.unknown, (14, 2));
        assert_eq!(c.no_shape, (2, 1));
        let notes = notes_for(&c);
        assert_eq!(notes[0].title, "14 parts (2 kinds) are not in the library");
        assert_eq!(notes[1].title, "2 parts (1 kind) have no usable shape");
        assert!(notes.iter().all(|n| n.title != "Every part and colour was found"));
    }

    #[test]
    fn one_missing_part_is_singular() {
        let notes = notes_for(&counts_of(&report(), &[row("99999", 1, Why::Unknown)]));
        assert_eq!(notes[0].title, "1 part (1 kind) is not in the library");
    }

    #[test]
    fn colours_are_counted_by_code_not_by_row() {
        let rows = [row("3069b · 511", 5, Why::OddColour), row("3001 · 511", 2, Why::OddColour)];
        let c = counts_of(&report(), &rows);
        assert_eq!(c.odd_colour, (7, 1));
    }

    #[test]
    fn a_renamed_part_and_a_lift_are_worth_knowing_not_a_warning() {
        let mut r = report();
        r.lifted_ldu = 800.0;
        r.steps = 19;
        r.submodels = 40;
        let notes = notes_for(&counts_of(&r, &[row("3665", 4, Why::Substituted)]));
        assert!(!notes.iter().any(|n| n.tone.needs_a_look()), "{notes:?}");
        let lift = notes.iter().find(|n| n.title == "The model sat below the ground").expect("the lift");
        assert_eq!(lift.detail, "Raised by 40 studs onto the base plate · nothing else moved");
        let kept = notes.iter().find(|n| n.title == "Steps and submodels came through").expect("structure");
        assert_eq!(kept.detail, "19 steps and 40 submodels, names and order kept from the file");
    }

    #[test]
    fn what_the_reader_could_not_read_is_a_warning() {
        let mut r = report();
        r.skipped = vec!["malformed reference: 1 4".into()];
        r.unknown_colors = vec![0x2FF0000];
        let notes = notes_for(&counts_of(&r, &[]));
        assert!(notes.iter().any(|n| n.title == "1 line could not be read" && n.tone == Tone::Warn));
        assert!(notes.iter().any(|n| n.title == "1 colour is not an LDraw colour code"));
    }

    #[test]
    fn a_lift_under_a_stud_is_said_in_ldu() {
        assert_eq!(lift(8.0), "8 LDU");
        assert_eq!(lift(20.0), "1 stud");
        assert_eq!(lift(48.0), "2 studs");
    }

    #[test]
    fn keep_both_finds_the_first_free_number() {
        let taken = ["/m/Voltron 2.litor", "/m/Voltron 3.litor"];
        let next = free_name(Path::new("/m/Voltron.litor"), |p| taken.iter().any(|t| Path::new(t) == p));
        assert_eq!(next, Path::new("/m/Voltron 4.litor"));
    }

    #[test]
    fn a_time_of_day_reads_in_the_local_zone() {
        assert_eq!(parse_offset("+0900"), Some(9 * 3_600));
        assert_eq!(parse_offset("-0530"), Some(-(5 * 3_600 + 30 * 60)));
        assert_eq!(parse_offset("KST"), None);
        // 09:02:11 UTC is 18:02:11 in Seoul, and yesterday's 23:00 in Hawaii.
        let at = 9 * 3_600 + 2 * 60 + 11;
        assert_eq!(clock_at(at, 9 * 3_600), "18:02:11");
        assert_eq!(clock_at(at, -10 * 3_600), "23:02:11");
    }

    #[test]
    fn removing_a_row_takes_out_exactly_its_parts_once() {
        let rows = vec![
            Row {
                view: row("99999", 2, Why::Unknown),
                target: Target::Markers("99999".into()),
                log: String::new(),
            },
            Row {
                view: row("x1960", 2, Why::NoGeometry),
                target: Target::Parts(vec![PartInstanceId(4), PartInstanceId(2)]),
                log: String::new(),
            },
            Row {
                view: row("x1960 · 511", 1, Why::OddColour),
                target: Target::Parts(vec![PartInstanceId(2)]),
                log: String::new(),
            },
        ];
        let (ids, markers) = removals(&rows, &[Use::Keep, Use::Remove, Use::Remove]);
        assert_eq!(ids, vec![PartInstanceId(2), PartInstanceId(4)]);
        assert!(markers.is_empty());
        let (ids, markers) = removals(&rows, &[Use::Remove, Use::Keep, Use::Keep]);
        assert!(ids.is_empty());
        assert!(markers.contains("99999"));
        assert_eq!(removal_lines(0, &rows, &[Use::Remove, Use::Keep, Use::Keep])[0].text, "99999 × 2 · removed from this project");
    }

    #[test]
    fn a_marker_survives_the_project_file() {
        // Turned a quarter about Y, which is what it has to come back as.
        let m = MissingPart {
            designation: "99999".into(),
            at: glam::Vec3::new(1.0, 2.0, 3.0),
            rotation: [[0.0, 0.0, -1.0], [0.0, 1.0, 0.0], [1.0, 0.0, 0.0]],
            color: 4,
            submodel: SubmodelId(2),
        };
        let stored = Stored { missing: vec![Marker::from(&m)], ..Stored::default() };
        let json = serde_json::to_value(&stored).unwrap();
        let back: Stored = serde_json::from_value(json).unwrap();
        assert_eq!(MissingPart::from(&back.missing[0]), m);
    }

    #[test]
    fn a_marker_saved_before_it_had_a_turn_loads_unturned() {
        let old = serde_json::json!({ "missing": [{ "part": "99999", "at": [1.0, 2.0, 3.0], "color": 4, "submodel": 0 }] });
        let back: Stored = serde_json::from_value(old).unwrap();
        assert_eq!(MissingPart::from(&back.missing[0]).rotation, litor_build::import::UNTURNED);
        // And an unturned one writes nothing about it.
        let written = serde_json::to_string(&back.missing[0]).unwrap();
        assert!(!written.contains("rotation"), "{written}");
    }

    #[test]
    fn a_failed_read_says_what_to_do() {
        let f = failure_of(&litor_io::Error::NoModel);
        assert_eq!(f.reason, "The archive has no model in it");
        assert!(f.detail.contains("export it as LDraw"));
        assert_eq!(empty_failure(3).detail, "3 lines could not be understood. Check that it is an LDraw model.");
    }

    #[test]
    fn an_unreadable_studio_file_says_to_save_it_again_not_that_it_is_empty() {
        let f = failure_of(&litor_io::Error::Encrypted);
        assert_eq!(f.reason, "This Studio file could not be read");
        assert_eq!(
            f.detail,
            "Open it in a current version of Studio and save it again, or export it as LDraw (File > Export As)."
        );
        assert_ne!(f, failure_of(&litor_io::Error::NoModel));
    }

    #[test]
    fn the_parts_a_file_carries_make_a_catalog_on_the_worker_and_leave_this_one_alone() {
        let catalog: &'static Catalog = Catalog::shared();
        if !catalog.has_ldraw() {
            litor_parts::skip::no_library();
            return;
        }
        let dir = std::env::temp_dir().join(format!("litor-import-carried-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("carried.mpd");
        std::fs::write(
            &path,
            "0 FILE main.ldr\n1 4 0 -24 0 1 0 0 0 1 0 0 0 1 mine.dat\n0 FILE mine.dat\n0 Brick Mine\n0 !LDRAW_ORG Unofficial_Part\n1 16 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n",
        )
        .unwrap();
        let from = path.clone();
        let read = crate::jobs::spawn("import", move |ticket| read_model(catalog, &from, ticket)).wait().expect("read");
        let larger = read.catalog.as_ref().expect("the file brought a part");
        assert!(larger.find("mine").is_some());
        assert!(catalog.find("mine").is_none(), "the catalog in use is not touched until Open");
        let placed = read.read.as_ref().expect("placed");
        assert_eq!((placed.report.placed, placed.report.missing()), (1, 0));
        assert!(read.lines.iter().any(|l| l.text.contains("from the file itself")), "{:?}", read.lines);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_texture_is_said_to_be_kept_and_comes_with_the_import() {
        let catalog: &'static Catalog = Catalog::shared();
        if !catalog.has_ldraw() {
            litor_parts::skip::no_library();
            return;
        }
        let dir = std::env::temp_dir().join(format!("litor-import-texture-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("textured.mpd");
        std::fs::write(
            &path,
            "0 FILE main.ldr\n0 !TEXMAP NEXT PLANAR 0 -8 0 20 -8 0 0 -8 20 logo.png\n1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat\n0 NOFILE\n0 !DATA logo.png\n0 !: Zm9v\n",
        )
        .unwrap();
        let from = path.clone();
        let read = crate::jobs::spawn("import", move |ticket| read_model(catalog, &from, ticket)).wait().expect("read");
        let placed = read.read.as_ref().expect("placed");
        assert_eq!(placed.carried.textures.len(), 1);
        assert_eq!(placed.carried.images.get("logo.png").map(Vec::as_slice), Some(&b"foo"[..]));
        assert!(placed.notes.iter().any(|n| n.title == "1 part under a texture"), "{:?}", placed.notes);
        let said = read.lines.iter().find(|l| l.text.contains("TEXMAP")).expect("the report says so");
        assert!(said.text.contains("the texture is kept") && said.text.contains("1 image"), "{}", said.text);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_file_past_a_limit_says_which_and_why_it_stopped() {
        let f = failure_of(&litor_io::Error::TooLarge(litor_io::Limit::Unpacked));
        assert_eq!(f.reason, "The file is too large to open");
        assert!(f.detail.contains("512 MB"), "{}", f.detail);
        let f = failure_of(&litor_io::Error::TooLarge(litor_io::Limit::Parts));
        assert!(f.detail.contains("250,000 parts"), "{}", f.detail);
    }

    #[test]
    fn a_zip_error_is_not_put_into_the_sentence() {
        let f = failure_of(&litor_io::Error::Zip("invalid Zip archive: Could not find EOCD".into()));
        assert!(!f.detail.contains("EOCD"), "{}", f.detail);
    }

    #[test]
    fn a_marker_for_a_part_the_file_carries_is_not_written_twice() {
        let marker = |part: &str, x: f32| MissingPart {
            designation: part.into(),
            at: glam::Vec3::new(x, 0.0, 0.0),
            rotation: litor_build::import::UNTURNED,
            color: 4,
            submodel: SubmodelId::ROOT,
        };
        // Two identical markers, one of them from an import and one for a
        // part the project file carries, and one other import marker.
        let missing = [marker("9999", 0.0), marker("9999", 0.0), marker("bl_7510", 8.0)];
        let written = scene_markers(&missing, vec![marker("9999", 0.0)]);
        let parts: Vec<&str> = written.iter().map(|m| m.part.as_str()).collect();
        assert_eq!(parts, ["9999", "bl_7510"]);
        assert_eq!(scene_markers(&missing, Vec::new()).len(), 3);
    }

    // -- against the real library ---------------------------------------------

    fn catalog() -> Option<&'static Catalog> {
        let c = Catalog::shared();
        if !c.has_ldraw() {
            litor_parts::skip::no_library();
            return None;
        }
        Some(c)
    }

    fn read(text: &str) -> (Workspace, Report, Vec<Renamed>, Vec<Row>) {
        let catalog = catalog().expect("checked by the caller");
        let imported = litor_io::from_ldr(text);
        let mut w = Workspace::new();
        let report = litor_build::import::into_workspace(&mut w, catalog, &imported);
        let renamed = renamed_of(catalog, &imported, w.model());
        let rows = rows_of(catalog, w.model(), &report.missing_at, &renamed);
        (w, report, renamed, rows)
    }

    #[test]
    fn an_unknown_part_and_an_unnamed_colour_are_two_rows() {
        let Some(_) = catalog() else { return };
        let (w, _, _, rows) = read(
            "1 4 0 0 0 1 0 0 0 1 0 0 0 1 nosuchpart9999.dat\n\
             1 4 0 0 0 1 0 0 0 1 0 0 0 1 nosuchpart9999.dat\n\
             1 9999 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat\n\
             1 4 0 -48 0 1 0 0 0 1 0 0 0 1 3001.dat",
        );
        let unknown = rows.iter().find(|r| r.view.why == Why::Unknown).expect("the unknown part");
        assert_eq!((unknown.view.part.as_str(), unknown.view.qty), ("nosuchpart9999", 2));
        assert_eq!(unknown.target, Target::Markers("nosuchpart9999".into()));
        let colour = rows.iter().find(|r| r.view.why == Why::OddColour).expect("the unnamed colour");
        assert_eq!(colour.view.part, "3001 · 9999");
        assert_eq!(colour.view.keep, "Keep colour 9999");
        let Target::Parts(ids) = &colour.target else { panic!("a placed part") };
        assert_eq!(ids.len(), 1);
        assert_eq!(w.model().get(ids[0]).map(|i| i.color), Some(9999));
        assert_eq!(rows.len(), 2, "the red brick is fine: {rows:?}");
    }

    #[test]
    fn a_renamed_part_is_found_and_names_the_part_it_became() {
        let Some(catalog) = catalog() else { return };
        // `30.dat` is a "~Moved to" file in the official library.
        if catalog.find("30").is_some() || catalog.find_redirecting("30").is_none() {
            return;
        }
        let (w, _, renamed, rows) = read(
            "1 4 0 0 0 1 0 0 0 1 0 0 0 1 3001.dat\n\
             1 4 0 -24 0 1 0 0 0 1 0 0 0 1 30.dat",
        );
        assert_eq!(renamed.len(), 1, "{renamed:?}");
        assert_eq!(renamed[0].from, "30");
        let target = catalog.find_redirecting("30").unwrap();
        assert_eq!(renamed[0].to, catalog.designation(target));
        // The id named is the second part placed, which is the renamed one.
        let inst = w.model().get(PartInstanceId(renamed[0].ids[0])).expect("placed");
        assert_eq!(inst.part, target);
        let row = rows.iter().find(|r| r.view.why == Why::Substituted).expect("a row");
        assert_eq!(row.view.keep, format!("Show as {}", catalog.designation(target)));
    }

    #[test]
    fn a_clean_file_has_no_rows() {
        let Some(_) = catalog() else { return };
        let (_, report, renamed, rows) = read("1 4 0 -24 0 1 0 0 0 1 0 0 0 1 3001.dat");
        assert!(renamed.is_empty());
        assert!(rows.is_empty(), "{rows:?}");
        let views: Vec<MissingRow> = rows.iter().map(|r| r.view.clone()).collect();
        assert_eq!(notes_for(&counts_of(&report, &views))[0].title, "Every part and colour was found");
    }
}
