//! A link from LEFA's web pages (`litor://lefa/open?…`), carried out.
//!
//! What the address says is `litor_lefa::DeepLink`, parsed strictly and
//! tested there. Here is what the app does with one, in order:
//!
//! 1. **Signed in?** If not, the Connect dialog opens and the link is
//!    remembered (one only; a newer link replaces it) until the connection
//!    is made. A dialog closed without connecting drops it, with a word.
//! 2. **Is it this account's?** `GET /projects/:id`. A 404 means no: the
//!    link is not opened, and the words say which account is signed in.
//! 3. **Is there a copy here?** The link index (`lefa-links.json`) knows the
//!    file last saved or opened for the project. With one whose base is the
//!    revision the link names, it is opened (unsaved edits in the open
//!    document are asked about first, as every open does). With one at
//!    another revision, a question: **Open my file**, or **Open v{N} as a new
//!    file (restore)**. With none, the Download & open dialog for that
//!    revision: it asks, as it always does.
//! 4. **Restore** never overwrites anything: the revision becomes a new file
//!    linked on top of the project's *newest* revision, so the next Sync
//!    uploads it as a new revision instead of being refused.
//! 5. **Select.** With `part` (and `color`) in the link, once the file is
//!    open every instance of that part is selected and framed, and the
//!    status line says how many, or that there are none.
//!
//! Nothing here saves, syncs, publishes or deletes, and nothing happens to
//! an open document without being asked about: the link only opens and
//! selects.

use std::path::{Path, PathBuf};

use litor_lefa::{DeepLink, Job, LefaError, Project};
use litor_model::PartInstanceId;

use super::AccountState;
use super::remote::Want;
use crate::app::LitorApp;
use crate::i18n::{t, tf};

/// The parts a link names, to select once the file is open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Select {
    /// An LDraw part number.
    pub part: Option<String>,
    /// An LDraw colour code.
    pub color: Option<u16>,
    /// A BrickLink part number, tried when `part` is absent or finds none.
    pub bl_part: Option<String>,
}

impl Select {
    /// What `link` selects, when it names a part.
    pub fn of(link: &DeepLink) -> Option<Self> {
        link.names_a_part().then(|| Self { part: link.part.clone(), color: link.color, bl_part: link.bl_part.clone() })
    }
}

/// The project being asked for, for a link that is signed in and waiting.
struct Asking {
    link: DeepLink,
    job: Job<Project>,
}

/// "My file, or the revision as a new file?": a copy here at another revision
/// than the link names.
pub struct Question {
    pub project: Project,
    pub link: DeepLink,
    /// The copy here.
    pub path: String,
    /// The revision it was last synced from, when it was.
    pub base: Option<u32>,
    /// The project's newest revision, which a restore is linked on.
    pub latest: u32,
}

/// What the question's buttons ask for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Answer {
    MyFile,
    Restore,
    Cancel,
}

/// A file about to open, and the parts to select in it once it has.
pub(super) struct Waiting {
    select: Select,
    path: PathBuf,
}

/// Where a link has got to.
#[derive(Default)]
pub struct DeepLinks {
    /// Waiting for the account to be connected: the one link remembered.
    pending: Option<DeepLink>,
    /// The Connect dialog was opened for `pending`: closing it unconnected
    /// is the person saying no.
    asked_to_connect: bool,
    asking: Option<Asking>,
    pub question: Option<Question>,
    waiting: Option<Waiting>,
    /// Parts to bring into view once the model has been framed whole.
    frame: Option<Vec<PartInstanceId>>,
}

impl DeepLinks {
    /// Where the link stands, in a word: for tests.
    pub fn stage(&self) -> &'static str {
        if self.question.is_some() {
            "question"
        } else if self.asking.is_some() {
            "asking"
        } else if self.pending.is_some() {
            "waiting for the account"
        } else if self.waiting.is_some() {
            "opening"
        } else {
            "idle"
        }
    }

    /// The link remembered until the account is connected.
    pub fn pending(&self) -> Option<&DeepLink> {
        self.pending.as_ref()
    }

    /// Forget whatever an older link was waiting for.
    fn clear(&mut self) {
        *self = Self::default();
    }
}

impl LitorApp {
    /// A link arrived, from the OS (`links.rs`): carry it out, or say why
    /// not. See the module docs for what that means.
    pub fn open_deep_link(&mut self, text: &str) {
        let link = match DeepLink::parse(text) {
            Ok(link) => link,
            Err(e) => {
                eprintln!("link: {e}");
                self.status = t("Litor could not read that link, so nothing was opened.").into();
                return;
            }
        };
        // A download under way is not interrupted by another link.
        if self.lefa.remote.open.as_ref().is_some_and(|o| o.downloading()) {
            self.status = t("Litor is still downloading a file. Open the link again when it is done.").into();
            return;
        }
        // The newest link wins: whatever the last one waited for is dropped,
        // and a Download & open dialog nobody has pressed Start in is too.
        self.lefa.deep.clear();
        self.lefa.remote.open = None;
        self.lefa.deep.pending = Some(link);
        self.lefa_deep_link_step();
    }

    /// Each frame: an answer from LEFA, the account having come back.
    pub(super) fn lefa_deep_link_step(&mut self) {
        if let Some(asking) = &mut self.lefa.deep.asking
            && let Some(result) = asking.job.poll()
        {
            let Some(Asking { link, .. }) = self.lefa.deep.asking.take() else { return };
            self.deep_link_asked(link, result);
        }
        self.deep_link_frame_selected();
        if self.lefa.deep.pending.is_none() {
            return;
        }
        match self.lefa.account() {
            AccountState::Checking => {}
            AccountState::Offline => {
                self.lefa.deep.pending = None;
                self.lefa.retry();
                self.status = t("LEFA cannot be reached right now, so the link was not opened. Try it again in a moment.").into();
            }
            AccountState::Connected(_) => {
                // A sign-in the marker knows of is read here, for the link
                // the person clicked; one that cannot be read is a sign in
                // again.
                match self.lefa.client() {
                    Some(client) => {
                        let Some(link) = self.lefa.deep.pending.take() else { return };
                        let id = link.project.clone();
                        let job = self.lefa.jobs().run(move |_| client.project(&id));
                        self.lefa.deep.asking = Some(Asking { link, job });
                    }
                    None => self.deep_link_connect(),
                }
            }
            AccountState::SignedOut | AccountState::ReconnectNeeded => self.deep_link_connect(),
        }
    }

    /// Ask for the account, once; drop the link if that is turned down.
    fn deep_link_connect(&mut self) {
        if self.lefa.connecting() {
            self.lefa.deep.asked_to_connect = true;
        } else if !self.lefa.deep.asked_to_connect {
            self.lefa.deep.asked_to_connect = true;
            self.lefa.open_connect();
        } else {
            self.lefa.deep.clear();
            self.status = t("You are not connected to LEFA, so the link was not opened.").into();
        }
    }

    fn deep_link_asked(&mut self, link: DeepLink, result: Result<Project, LefaError>) {
        match result {
            Ok(project) => self.deep_link_found(link, project),
            Err(LefaError::NotFound { .. }) => {
                // The API never says whose a project is: for this account it
                // is not there. Nothing is opened.
                let handle = self.lefa.me().map(|m| m.user.handle.clone()).unwrap_or_default();
                self.status = if handle.is_empty() {
                    t("That project is not on the LEFA account you are signed in to, so Litor did not open it. Connect as the account it belongs to, then open the link again.").into()
                } else {
                    tf(
                        "That project is not on your LEFA account (@{handle}), so Litor did not open it. Connect as the account it belongs to, then open the link again.",
                        &[("handle", &handle)],
                    )
                };
            }
            Err(e @ LefaError::Unauthorized { .. }) => {
                // The token was refused: sign in again, and the link carries on.
                self.lefa.note_error(&e);
                self.lefa.deep.pending = Some(link);
                self.lefa.deep.asked_to_connect = false;
            }
            Err(e) => {
                self.lefa.note_error(&e);
                self.status = tf("Litor could not open the link — {e}", &[("e", &crate::app::reasons::lefa(&e))]);
            }
        }
    }

    /// The project is the account's: open it, or ask which file.
    fn deep_link_found(&mut self, link: DeepLink, project: Project) {
        let Some(latest) = project.latest_revision.as_ref().map(|r| r.number) else {
            self.status = t("Nothing has been uploaded to this project yet.").into();
            return;
        };
        self.lefa.note_latest(&project.id, latest);
        if link.revision > latest {
            self.status = tf(
                "{title} has no v{n} on LEFA; the newest is v{latest}. Nothing was opened.",
                &[("title", &project.title), ("n", &link.revision), ("latest", &latest)],
            );
            return;
        }
        let server = self.lefa.server_url().to_owned();
        let copy = self.lefa.index.find(&server, &project.id).filter(|e| Path::new(&e.path).exists()).cloned();
        let select = Select::of(&link);
        match copy {
            Some(entry) if entry.base_revision == Some(link.revision) => {
                self.lefa_open_remote_with(project, Want { select, ..Want::default() });
            }
            Some(entry) => {
                self.lefa.deep.question = Some(Question { project, path: entry.path, base: entry.base_revision, link, latest });
            }
            None => {
                self.lefa_open_remote_with(project, Want { revision: Some(link.revision), recover: false, select });
            }
        }
    }

    /// The question's answer, from its buttons (`app.rs` draws them) or a
    /// test's.
    pub(crate) fn deep_link_answer(&mut self, answer: Answer) {
        let Some(Question { project, link, .. }) = self.lefa.deep.question.take() else { return };
        let select = Select::of(&link);
        match answer {
            Answer::Cancel => self.status = t("Nothing was opened.").into(),
            Answer::MyFile => self.lefa_open_remote_with(project, Want { select, ..Want::default() }),
            Answer::Restore => {
                self.lefa_open_remote_with(project, Want { revision: Some(link.revision), recover: true, select });
            }
        }
    }

    /// The question, over everything.
    pub(super) fn lefa_deep_link_window(&mut self, ctx: &egui::Context) {
        let Some(q) = &self.lefa.deep.question else { return };
        let title = q.project.title.clone();
        let view = crate::ui::lefa::OpenLinkView {
            title: &title,
            asked: q.link.revision,
            base: q.base,
            latest: q.latest,
            file: &crate::storage::tilde(&q.path),
        };
        let Some(answer) = crate::ui::lefa::open_link_dialog(ctx, &view) else { return };
        self.deep_link_answer(answer);
    }

    // -- selecting ---------------------------------------------------------

    /// The file at `path` is about to open: select in it once it has. `None`
    /// forgets what an earlier link was waiting to select.
    pub(super) fn lefa_wait_for_select(&mut self, select: Option<Select>, path: Option<PathBuf>) {
        self.lefa.deep.waiting = select.zip(path).map(|(select, path)| Waiting { select, path });
    }

    /// A file just opened (`lefa_loaded`): its parts, if a link asked.
    pub(super) fn lefa_loaded_select(&mut self, path: Option<&Path>) {
        let Some(waiting) = self.lefa.deep.waiting.take() else { return };
        // Some other file opened first: this link's moment has passed.
        if path != Some(waiting.path.as_path()) {
            return;
        }
        self.deep_link_select(&waiting.select);
    }

    /// The open document is the one the link named: no load will come.
    pub(super) fn lefa_select_now(&mut self) {
        let Some(waiting) = self.lefa.deep.waiting.take() else { return };
        self.deep_link_select(&waiting.select);
    }

    /// Select every instance of what a link names, and say how many.
    fn deep_link_select(&mut self, select: &Select) {
        let (ids, number) = self.deep_link_matches(select);
        let colour = select.color.map(|c| self.catalog.color_name(c).to_owned());
        let what = match (&number, &colour) {
            (Some(n), Some(c)) => format!("{n} · {c}"),
            (Some(n), None) => n.clone(),
            (None, Some(c)) => c.clone(),
            (None, None) => String::new(),
        };
        self.selection.clear();
        if ids.is_empty() {
            let named = number.is_some() || colour.is_some();
            self.status = if named {
                tf("That version has no such part ({what}).", &[("what", &what)])
            } else {
                t("That version has no such part.").into()
            };
            return;
        }
        self.selection.extend(ids.iter().copied());
        let count = ids.len();
        self.status = tf("{n} × {what} selected", &[("n", &count), ("what", &what)]);
        self.lefa.deep.frame = Some(ids);
    }

    /// The instances a link names, and the part number to say they are:
    /// by the LDraw number when it finds any, else by BrickLink's.
    fn deep_link_matches(&self, select: &Select) -> (Vec<PartInstanceId>, Option<String>) {
        let model = self.workspace.model();
        let of_colour = |inst: &litor_model::PartInstance| select.color.is_none_or(|c| inst.color == c);
        if let Some(part) = &select.part {
            let wanted = litor_build::bom::part_number(part);
            let ids: Vec<PartInstanceId> = model
                .iter()
                .filter(|i| of_colour(i) && litor_build::bom::part_number(self.catalog.designation(i.part)) == wanted)
                .map(|i| i.id)
                .collect();
            if !ids.is_empty() || select.bl_part.is_none() {
                return (ids, Some(wanted));
            }
        }
        match &select.bl_part {
            Some(number) => {
                let parts: Vec<litor_model::PartId> =
                    self.catalog.bricklink_map().to_ldraw(&self.catalog, number).into_iter().map(|(id, _)| id).collect();
                let ids: Vec<PartInstanceId> = model.iter().filter(|i| of_colour(i) && parts.contains(&i.part)).map(|i| i.id).collect();
                let shown = match ids.first().and_then(|id| model.get(*id)) {
                    Some(inst) => litor_build::bom::part_number(self.catalog.designation(inst.part)),
                    None => number.to_ascii_lowercase(),
                };
                (ids, Some(shown))
            }
            None => (Vec::new(), None),
        }
    }

    /// Each frame: bring the selected parts into view once the model has
    /// been framed whole at the viewport's real size (`reframe`), which
    /// would otherwise frame over it.
    fn deep_link_frame_selected(&mut self) {
        if self.reframe.is_some() || self.lefa.deep.frame.is_none() {
            return;
        }
        let Some(ids) = self.lefa.deep.frame.take() else { return };
        if self.camera_locked() {
            return;
        }
        self.frame_parts(&ids);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_link_selects_only_when_it_names_a_part() {
        let bare = DeepLink::new("0b9d1c3e-5a47-4f0e-9d21-7c1e5a9b3f10", 3);
        assert_eq!(Select::of(&bare), None);
        let colour_only = DeepLink { color: Some(4), ..bare.clone() };
        assert_eq!(Select::of(&colour_only), None, "a colour alone names nothing to select");
        let named = DeepLink { part: Some("3001".into()), color: Some(4), ..bare };
        assert_eq!(Select::of(&named), Some(Select { part: Some("3001".into()), color: Some(4), bl_part: None }));
    }
}
