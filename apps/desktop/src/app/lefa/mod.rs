//! LEFA, as the app runs it: the account, the calls in the background, and
//! the one queue every LEFA button goes through. The drawing is
//! `ui/lefa.rs`; the client is the `litor_lefa` crate.
//!
//! LEFA is optional. With no account nothing here talks to the network,
//! the status bar says nothing about LEFA, and every screen still works.
//! Save, Sync and Publish stay three acts: Save is `LitorApp::save_project`
//! and never leaves the machine; Sync and Publish are requests in the queue
//! below, carried out by `share.rs`.
//!
//! # The core API
//!
//! For the share/sync/publish work (`share.rs`) and the feedback/export work
//! (`feedback.rs`). Everything else in this folder is the core's own.
//!
//! On [`Lefa`], held as `self.lefa` by `LitorApp`:
//!
//! - [`Lefa::client`] `-> Option<Client>`: a client signed in as the account,
//!   or `None` when there is no usable token (signed out, or the token was
//!   refused). Cheap to clone; move it into a job.
//! - [`Lefa::account`] `-> &AccountState`, [`Lefa::is_connected`],
//!   [`Lefa::me`] (the account as last seen, kept while offline).
//! - [`Lefa::jobs`] `-> &Jobs`: run every call through it. Its waker redraws
//!   the window when a job ends, so poll your `Job` each frame.
//! - [`Lefa::server_url`]: the LEFA in use (`LEFA_URL`, else Preferences).
//! - [`Lefa::request`]`(LefaAction::…)`: ask for something. The queue is
//!   drained at the start of the next frame by `LitorApp::lefa_dispatch`,
//!   which calls the method named for each action.
//! - [`Lefa::note_error`]`(&LefaError)`: hand back any error a call ended
//!   in. A 401 turns the account to Reconnect needed, an unreachable server
//!   to Offline; the status bar and the Share menu follow.
//! - [`Lefa::note_latest`]`(project_id, n)` / [`Lefa::latest_for`]: the
//!   newest revision number the server has, which `lefa_link_state` reads.
//!   Call it after an upload or a revision list.
//! - [`Lefa::activity`] (a public field): set it to an [`Activity`] while a
//!   sync or an upload runs, with its steps; set its `error` when it fails,
//!   and `None` when it is done. The status bar and its popover draw it.
//! - [`Lefa::notice`]`(text)`: a line for the status bar.
//! - [`Lefa::ctx`]: the `egui::Context`, for `copy_text` and repaints.
//!
//! On `LitorApp`:
//!
//! - `self.lefa_link_state() -> LinkState`: the open document against its
//!   project, from `self.lefa_link`, the content hash of the document as
//!   last saved (cached here, worked out once per save) and whether it has
//!   unsaved edits, and the server's newest revision.
//! - `self.lefa_require_connection() -> bool`: true when connected;
//!   otherwise opens the Connect dialog (or retries, when offline) and
//!   returns false. Call it first in every action that needs the account.
//! - `self.lefa_open_web(path)`: open a LEFA page (a path such as
//!   `/projects/<id>`, or a whole URL) in the browser.
//! - `self.lefa_remember_link()`: after changing `self.lefa_link` and saving,
//!   so Home's LEFA page knows where the project lives on this machine
//!   (see `index.rs`). Saves and opens call it already.
//!
//! # Who does what
//!
//! The dispatcher (`lefa_dispatch`, below) is the core's. The core actions
//! are carried out here; the others call a method with an empty body in
//! `share.rs` or `feedback.rs`, which their owners fill in. Those two files
//! hold nothing else, so the three pieces of work never edit one file.

pub mod connect;
pub mod deep_link;
pub mod feedback;
pub mod index;
pub mod indicator;
pub mod marker;
pub mod remote;
pub mod share;
pub mod sync;

use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::time::{Duration, Instant};

use litor_lefa::{Client, Job, Jobs, LefaError, LinkState, Local, Me, Project, StoreKind, TokenStore};

use super::LitorApp;
use crate::i18n::{t, tf};

/// How long an unreachable server is left before it is asked again.
const OFFLINE_RETRY: Duration = Duration::from_secs(60);
/// How long the server field in Preferences must sit still before Litor
/// switches to the server typed there.
const SERVER_SETTLE: Duration = Duration::from_millis(900);

// ---------------------------------------------------------------------------
// the account
// ---------------------------------------------------------------------------

/// Where the account stands.
#[derive(Debug, Clone, PartialEq)]
pub enum AccountState {
    /// No token on this machine for this server.
    SignedOut,
    /// Reading the token and asking the server whose it is.
    Checking,
    /// The server knows the token.
    Connected(Me),
    /// The server refused the token (401): revoked, or expired. It is kept
    /// until the person connects again or disconnects.
    ReconnectNeeded,
    /// A token, and no answer from the server. Saving works as always;
    /// LEFA is asked again every minute.
    Offline,
}

impl AccountState {
    pub fn is_connected(&self) -> bool {
        matches!(self, Self::Connected(_))
    }
}

/// What a check found.
#[derive(Debug)]
enum Check {
    NoToken,
    /// The token was read, and the server asked whose it is.
    Answer { token: String, me: Result<Me, LefaError> },
    /// The token is already in hand: only the server was asked.
    Again(Result<Me, LefaError>),
}

/// Whether the token has been read from the keychain yet.
///
/// A launch decides "linked or not" from [`marker::Marker`], a plain file,
/// and leaves the keychain alone: reading it can make the OS ask the person
/// for a password. The token is read the first time something needs it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Seal {
    /// The token is in the client, or there is none to read.
    Open,
    /// Linked by the marker; the keychain has not been asked.
    Sealed,
    /// The keychain was asked and gave no token. It is not asked again until
    /// the person signs in or chooses Check connection.
    Failed,
}

/// Something to do with LEFA, asked for from anywhere: a button, a menu,
/// the palette. See [`Lefa::request`].
#[derive(Debug, Clone, PartialEq)]
pub enum LefaAction {
    // -- the core's ---------------------------------------------------------
    /// Open the Connect dialog (LF-01).
    Connect,
    /// Revoke the token, forget it here, and sign out.
    Disconnect,
    /// Ask the server again whose the token is.
    Retry,
    /// Preferences, on Account & LEFA.
    OpenPreferences,
    /// Open a project of the account's: its copy on this machine if there is
    /// one, or the Download & open dialog (LF-04).
    OpenRemote(Project),
    /// List the account's projects again.
    RefreshProjects,
    /// A LEFA page in the browser: a path (`/settings/connections`) or a URL.
    OpenWeb(String),

    // -- the share agent's (`share.rs`) --------------------------------------
    /// Link the open document to a project: a new one, or `project` when one
    /// was picked already (Home's "Attach local model").
    Link { project: Option<Project> },
    /// Upload the document as a private revision.
    Sync,
    /// Stop LEFA converting the revision just synced.
    CancelConversion,
    /// Convert again, on LEFA, the revision whose conversion failed, from
    /// the same upload (or upload again, where LEFA cannot).
    RetryConversion,
    /// Make a revision the one others see.
    Publish,
    /// The linked project's page in the browser.
    ViewOnLefa,
    /// The linked project's address, onto the clipboard.
    CopyLink,
    /// The link's own settings: which project, sync after save, unlink.
    ProjectSettings,

    // -- the feedback agent's (`feedback.rs`) --------------------------------
    /// The feedback dock: comments pinned to parts.
    OpenFeedback,
    /// Photos to the project's gallery, cover or a draft post.
    ExportPhotos,
    /// The instructions PDF to the project.
    ExportManual,
    /// A Wanted list from the parts, opened on LEFA.
    GetParts,
}

/// One line of a sync, publish or download checklist (the SyncStep
/// component). The current one is the only orange mark; a failed one says
/// what failed in `note`.
#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub label: String,
    pub state: StepState,
    /// At the right: `38.4 MB`, `68%`, `Connection lost`.
    pub note: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepState {
    Done,
    Current,
    Waiting,
    Failed,
}

impl Step {
    pub fn new(label: impl Into<String>, state: StepState) -> Self {
        Self { label: label.into(), state, note: String::new() }
    }

    pub fn note(mut self, note: impl Into<String>) -> Self {
        self.note = note.into();
        self
    }
}

/// Work with LEFA under way, which the status bar shows (LF-16). Filled in
/// by whoever runs it — the share agent's sync — and drawn by the core.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Activity {
    /// "Syncing Voltron", "Sync failed".
    pub label: String,
    /// The sentence under it: "Revision 16 goes up as a private revision.
    /// Everyone still sees v4."
    pub detail: String,
    /// 0 to 1 while it moves; `None` when there is no fraction to show.
    pub progress: Option<f32>,
    pub steps: Vec<Step>,
    /// Set when it failed: the status bar then says "Sync failed · Retry"
    /// in red, above everything else, and the popover says this.
    pub error: Option<String>,
    /// What Retry asks for when it failed.
    pub retry: Option<LefaAction>,
    /// While it runs: what Cancel asks for, when it can be stopped (a
    /// conversion on LEFA).
    pub cancel: Option<LefaAction>,
}

// ---------------------------------------------------------------------------
// the state
// ---------------------------------------------------------------------------

type Opener = Box<dyn Fn(&str) -> std::io::Result<()>>;

/// LEFA's state while the app runs. See the module docs for the API.
pub struct Lefa {
    server: String,
    store: TokenStore,
    /// Signed in with the account's token when there is one to use.
    client: Client,
    jobs: Jobs,
    ctx: Option<egui::Context>,
    started: bool,
    account: AccountState,
    /// Who is linked, from a file ([`marker`]): what launch goes by.
    marker: marker::Marker,
    seal: Cell<Seal>,
    /// The token once read for a request, while the client is without it.
    token: RefCell<Option<String>>,
    /// Why the keychain gave none, until the next frame says so.
    unreadable: RefCell<Option<String>>,
    /// The keychain was read once for an install that has no marker.
    legacy_probed: bool,
    me: Option<Me>,
    check: Option<Job<Check>>,
    checked_at: Option<Instant>,
    revoking: Option<Job<()>>,
    queue: VecDeque<LefaAction>,
    /// A sync or upload running, or one that failed. See [`Activity`].
    pub activity: Option<Activity>,
    pub(crate) connect: Option<connect::ConnectFlow>,
    pub(crate) remote: remote::Remote,
    /// A link from the web, on its way to being opened (`deep_link.rs`).
    pub(crate) deep: deep_link::DeepLinks,
    pub(crate) index: index::LinkIndex,
    /// The content hash of the document as last saved: `None` until it has
    /// been worked out since the last save or open.
    saved_hash: Option<Option<String>>,
    notices: Vec<String>,
    /// The account page's last word, after a disconnect.
    pub(crate) note: Option<String>,
    opener: Opener,
    /// A server typed in Preferences, and since when, until it settles.
    typed_server: Option<(String, Instant)>,
    /// Open the Share button's menu on the next frame (headless captures).
    pub(crate) show_share_menu: bool,
    /// Share, Sync and Publish's own state (`share.rs`).
    pub(crate) share: share::Share,
}

impl std::fmt::Debug for Lefa {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lefa").field("server", &self.server).field("account", &self.account).finish_non_exhaustive()
    }
}

impl Lefa {
    /// LEFA at `server`, with the token in this machine's keychain and the
    /// link index and the marker beside the preferences. **The keychain is
    /// not touched**, here or at the first frame: [`Lefa::poll`] says who is
    /// linked from the marker, and the token is read when a request needs it.
    pub fn new(server: impl Into<String>) -> Self {
        let mut lefa = Self::with_store(server, crate::settings::Lefa::token_store());
        lefa.index = index::LinkIndex::load();
        lefa.marker = marker::Marker::load();
        lefa
    }

    /// The same, with tokens kept in `store` and the link index in memory:
    /// for tests and headless screenshots.
    pub fn with_store(server: impl Into<String>, store: TokenStore) -> Self {
        let server = server.into();
        Self {
            client: Client::new(&server, None),
            server,
            store,
            jobs: Jobs::new(),
            ctx: None,
            started: false,
            account: AccountState::Checking,
            marker: marker::Marker::default(),
            seal: Cell::new(Seal::Open),
            token: RefCell::new(None),
            unreadable: RefCell::new(None),
            legacy_probed: false,
            me: None,
            check: None,
            checked_at: None,
            revoking: None,
            queue: VecDeque::new(),
            activity: None,
            connect: None,
            remote: remote::Remote::default(),
            deep: deep_link::DeepLinks::default(),
            index: index::LinkIndex::default(),
            saved_hash: None,
            notices: Vec::new(),
            note: None,
            opener: Box::new(|url| crate::reveal::open(url)),
            typed_server: None,
            show_share_menu: false,
            share: share::Share::default(),
        }
    }

    /// Keep tokens in `store` instead: before the first frame, for tests.
    #[doc(hidden)]
    pub fn set_store(&mut self, store: TokenStore) {
        self.store = store;
    }

    /// What opens a page in the browser. Tests record instead.
    pub fn set_opener(&mut self, open: impl Fn(&str) -> std::io::Result<()> + 'static) {
        self.opener = Box::new(open);
    }

    /// Hand over the context, once: jobs then redraw the window when they
    /// end, and requests redraw it when they are made.
    pub fn attach(&mut self, ctx: &egui::Context) {
        if self.ctx.is_some() {
            return;
        }
        let wake = ctx.clone();
        self.jobs = Jobs::with_waker(move || wake.request_repaint());
        self.ctx = Some(ctx.clone());
    }

    pub fn ctx(&self) -> Option<&egui::Context> {
        self.ctx.as_ref()
    }

    // -- reading -------------------------------------------------------------

    /// The LEFA in use, without a trailing slash.
    pub fn server_url(&self) -> &str {
        &self.server
    }

    /// A client signed in as the account; `None` when there is no token to
    /// use. Also `Some` while offline, so a retry can go ahead.
    ///
    /// **This is what reads the keychain**, the first time it is called for
    /// an account the marker says is linked: ask for a client when a request
    /// is about to be made, never to draw a frame. Background work asks
    /// [`Lefa::client_if_read`] instead.
    pub fn client(&self) -> Option<Client> {
        if self.seal.get() == Seal::Sealed {
            self.read_token();
        }
        self.client_if_read()
    }

    /// The same, without ever reading the keychain: `None` while the token
    /// has not been read yet. For what Litor does on its own (checking for
    /// feedback, asking after the open document's project): none of it is
    /// worth a question from the OS.
    pub fn client_if_read(&self) -> Option<Client> {
        if !matches!(self.account, AccountState::Connected(_) | AccountState::Offline | AccountState::Checking) {
            return None;
        }
        if self.seal.get() == Seal::Failed {
            return None;
        }
        if self.client.has_token() {
            return Some(self.client.clone());
        }
        if matches!(self.account, AccountState::Checking) {
            return None;
        }
        self.token.borrow().clone().map(|t| self.client.with_token(Some(t)))
    }

    /// Whether the token is in hand, so a request can go without reading
    /// the keychain.
    pub fn token_is_read(&self) -> bool {
        self.client_if_read().is_some()
    }

    /// Read the token from the keychain, once, for a request the person
    /// made. A token that is not there, or that cannot be read, is left for
    /// the next frame to turn into "Sign in again" ([`Lefa::poll`]); it is
    /// not asked for again.
    fn read_token(&self) {
        match self.store.load(&self.server) {
            Ok(Some(token)) if !token.is_empty() => {
                *self.token.borrow_mut() = Some(token);
                self.seal.set(Seal::Open);
            }
            Ok(_) => {
                self.seal.set(Seal::Failed);
                *self.unreadable.borrow_mut() = Some(t("the keychain has no token for this LEFA").to_owned());
            }
            Err(e) => {
                eprintln!("lefa: {e}");
                self.seal.set(Seal::Failed);
                *self.unreadable.borrow_mut() = Some(t("the keychain did not answer").to_owned());
            }
        }
    }

    /// A client for pages and the sign-in, whatever the account.
    pub fn anonymous(&self) -> Client {
        self.client.with_token(None)
    }

    pub fn account(&self) -> &AccountState {
        &self.account
    }

    pub fn is_connected(&self) -> bool {
        self.account.is_connected() && self.seal.get() != Seal::Failed
    }

    /// The account as last seen: kept through Offline and Reconnect needed,
    /// so a card can still say whose it was.
    pub fn me(&self) -> Option<&Me> {
        match &self.account {
            AccountState::Connected(me) => Some(me),
            AccountState::SignedOut => None,
            _ => self.me.as_ref(),
        }
    }

    pub fn jobs(&self) -> &Jobs {
        &self.jobs
    }

    /// Where the token is kept, as "token kept in {where}" ends.
    pub fn token_place(&self) -> &'static str {
        keychain_name(&self.store.kind())
    }

    /// The account's projects, as last listed; `None` before the first list.
    pub fn projects(&self) -> Option<&[Project]> {
        self.remote.projects.as_deref()
    }

    /// The newest revision number of a project, as last heard.
    pub fn latest_for(&self, project_id: &str) -> Option<u32> {
        self.remote.latest.get(project_id).copied()
    }

    /// Record a project's newest revision number: after an upload, a
    /// revision list, a project read.
    pub fn note_latest(&mut self, project_id: &str, number: u32) {
        let slot = self.remote.latest.entry(project_id.to_owned()).or_insert(number);
        *slot = (*slot).max(number);
    }

    // -- asking --------------------------------------------------------------

    /// Ask for something; it is done at the start of the next frame.
    pub fn request(&mut self, action: LefaAction) {
        self.queue.push_back(action);
        if let Some(ctx) = &self.ctx {
            ctx.request_repaint();
        }
    }

    pub(crate) fn next_request(&mut self) -> Option<LefaAction> {
        self.queue.pop_front()
    }

    /// Requests waiting: for tests.
    pub fn pending_requests(&self) -> Vec<LefaAction> {
        self.queue.iter().cloned().collect()
    }

    /// A line for the status bar.
    pub fn notice(&mut self, text: impl Into<String>) {
        self.notices.push(text.into());
    }

    pub(crate) fn take_notices(&mut self) -> Vec<String> {
        std::mem::take(&mut self.notices)
    }

    /// Hand back an error a call ended in. A refused token turns the account
    /// to Reconnect needed; an unreachable server to Offline.
    pub fn note_error(&mut self, error: &LefaError) {
        match error {
            LefaError::Unauthorized { .. } => {
                if let AccountState::Connected(me) = &self.account {
                    self.me = Some(me.clone());
                }
                if !matches!(self.account, AccountState::SignedOut) {
                    self.account = AccountState::ReconnectNeeded;
                    self.client = self.client.with_token(None);
                }
            }
            LefaError::Offline { .. } => {
                if let AccountState::Connected(me) = &self.account {
                    self.me = Some(me.clone());
                    self.account = AccountState::Offline;
                    self.checked_at = Some(Instant::now());
                }
            }
            _ => {}
        }
    }

    /// Open a LEFA page in the browser: a path on the server, or a URL.
    pub fn open_web(&mut self, path: &str) {
        let url = self.client.absolute(path);
        if let Err(e) = (self.opener)(&url) {
            self.notice(tf("Could not open the browser — {e}", &[("e", &e)]));
        }
    }

    // -- the account, over time ----------------------------------------------

    /// Say who is linked from the marker, without reading the keychain: a
    /// token was saved for this server and the marker names its account, or
    /// there is none. What every launch does, and what switching server does.
    fn begin(&mut self) {
        self.started = true;
        self.check = None;
        *self.token.borrow_mut() = None;
        self.seal.set(Seal::Open);
        // Plain http to another machine: the token is not even read, let
        // alone sent (`LEFA_URL`, or a settings file from elsewhere).
        if !self.client.is_secure() {
            self.signed_out();
            self.note = Some(insecure_words(&self.server));
            return;
        }
        match self.marker.get(&self.server).map(marker::Linked::me) {
            Some(me) => {
                self.client = self.client.with_token(None);
                self.me = Some(me.clone());
                self.account = AccountState::Connected(me);
                self.seal.set(Seal::Sealed);
            }
            None => self.signed_out(),
        }
    }

    /// Read the token and ask the server whose it is, on a worker thread.
    /// The person asked for this (Check connection, Retry, opening Account &
    /// LEFA on an install the marker does not know), so the keychain is read.
    fn start_check(&mut self) {
        self.started = true;
        self.legacy_probed = true;
        if !self.client.is_secure() {
            self.check = None;
            self.signed_out();
            self.note = Some(insecure_words(&self.server));
            return;
        }
        self.seal.set(Seal::Open);
        *self.unreadable.borrow_mut() = None;
        if !matches!(self.account, AccountState::Offline | AccountState::Connected(_)) {
            self.account = AccountState::Checking;
        }
        let store = self.store.clone();
        let server = self.server.clone();
        let anonymous = self.anonymous();
        self.checked_at = Some(Instant::now());
        self.check = Some(self.jobs.run(move |_| match store.load(&server) {
            Ok(None) => Ok(Check::NoToken),
            Ok(Some(token)) => {
                let me = anonymous.with_token(Some(token.clone())).me();
                Ok(Check::Answer { token, me })
            }
            Err(e) => {
                eprintln!("lefa: {e}");
                Err(LefaError::Local { message: t("the keychain did not answer").to_owned() })
            }
        }));
    }

    /// Ask the server again whose the token is, with the token already in
    /// hand: the offline timer's, which must not read the keychain.
    fn start_recheck(&mut self) {
        let Some(client) = self.client_if_read() else { return };
        self.checked_at = Some(Instant::now());
        self.check = Some(self.jobs.run(move |_| Ok(Check::Again(client.me()))));
    }

    /// Opening Account & LEFA: an install from before the marker may have a
    /// token in the keychain, and this is the one place the keychain is read
    /// for it, once, because the person went looking.
    pub fn probe_legacy(&mut self) {
        if self.legacy_probed || !self.started || self.check.is_some() {
            return;
        }
        self.legacy_probed = true;
        if self.account == AccountState::SignedOut && self.marker.get(&self.server).is_none() {
            self.start_check();
        }
    }

    /// Ask again: Retry on the account card and Check connection. Reads the
    /// keychain.
    pub fn retry(&mut self) {
        if self.check.is_none() {
            self.start_check();
        }
    }

    /// Everything that finished since the last frame. Call once a frame.
    pub fn poll(&mut self) {
        if !self.started {
            self.begin();
        }
        if let Some(why) = self.unreadable.take() {
            self.token_unreadable(&why);
        }
        if let Some(job) = &mut self.check
            && let Some(result) = job.poll()
        {
            self.check = None;
            self.checked(result);
        }
        if let Some(job) = &mut self.revoking
            && let Some(result) = job.poll()
        {
            self.revoking = None;
            if let Err(e) = result
                && e.is_offline()
            {
                let line = t("Signed out on this Mac. LEFA could not be reached, so the token still works there until you revoke it in Settings > Connections.");
                self.note = Some(line.to_owned());
                self.notice(line);
            }
        }
        self.poll_connect();
        self.poll_remote();
        if self.account == AccountState::Offline
            && self.check.is_none()
            && self.checked_at.is_none_or(|at| at.elapsed() >= OFFLINE_RETRY)
        {
            self.start_recheck();
        }
        if self.account == AccountState::Offline
            && let (Some(ctx), Some(at)) = (&self.ctx, self.checked_at)
        {
            ctx.request_repaint_after(OFFLINE_RETRY.saturating_sub(at.elapsed()));
        }
    }

    fn checked(&mut self, result: Result<Check, LefaError>) {
        match result {
            Ok(Check::NoToken) => {
                self.marker.forget(&self.server);
                self.signed_out();
            }
            Ok(Check::Again(Ok(me))) => {
                self.me = Some(me.clone());
                self.marker.set(&self.server, &me);
                self.account = AccountState::Connected(me);
            }
            Ok(Check::Again(Err(LefaError::Unauthorized { .. }))) => {
                self.token.borrow_mut().take();
                self.client = self.client.with_token(None);
                self.account = AccountState::ReconnectNeeded;
            }
            Ok(Check::Again(Err(_))) => self.account = AccountState::Offline,
            Ok(Check::Answer { token, me: Ok(me) }) => self.connected(token, me),
            Ok(Check::Answer { token, me: Err(e) }) => match e {
                LefaError::Unauthorized { .. } => {
                    self.client = self.client.with_token(None);
                    self.account = AccountState::ReconnectNeeded;
                }
                _ => {
                    self.client = self.client.with_token(Some(token));
                    self.account = AccountState::Offline;
                }
            },
            Err(e) => self.token_unreadable(&crate::app::reasons::lefa(&e)),
        }
    }

    /// The keychain would not give the token: the account is shown as
    /// needing a sign in, with the reason, and the keychain is left alone
    /// until the person signs in again or chooses Check connection.
    fn token_unreadable(&mut self, why: &str) {
        self.client = self.client.with_token(None);
        self.token.borrow_mut().take();
        self.seal.set(Seal::Failed);
        if let AccountState::Connected(me) = &self.account {
            self.me = Some(me.clone());
        }
        self.account = AccountState::ReconnectNeeded;
        self.remote.forget();
        let line = tf("Litor could not read your saved LEFA sign-in — {e}. Sign in again.", &[("e", &why)]);
        self.note = Some(line.clone());
        self.notice(line);
    }

    fn signed_out(&mut self) {
        self.client = self.client.with_token(None);
        self.token.borrow_mut().take();
        self.seal.set(Seal::Open);
        self.account = AccountState::SignedOut;
        self.me = None;
        self.remote.forget();
    }

    /// The token works: keep it in the client and list the projects.
    fn connected(&mut self, token: String, me: Me) {
        self.client = self.client.with_token(Some(token));
        self.token.borrow_mut().take();
        self.seal.set(Seal::Open);
        self.marker.set(&self.server, &me);
        self.me = Some(me.clone());
        self.account = AccountState::Connected(me);
        self.note = None;
        self.refresh_projects();
    }

    /// Disconnect account: forget the token here at once, and revoke it on
    /// LEFA in the background. A server out of reach is said, not an error:
    /// the token is gone from this machine either way.
    pub fn disconnect(&mut self) {
        if matches!(self.account, AccountState::SignedOut) {
            return;
        }
        // Disconnecting is the person's own act: the token is read once, to
        // revoke it on LEFA as well as forget it here.
        let revoking = self.client();
        if let Err(e) = self.store.delete(&self.server) {
            self.notice(tf("Could not remove the token from the keychain — {e}", &[("e", &e.0)]));
        }
        self.marker.forget(&self.server);
        self.unreadable.take();
        self.check = None;
        self.signed_out();
        self.note = None;
        self.notice(t("Disconnected from LEFA. Your projects on this Mac stay; nothing on LEFA is deleted."));
        if let Some(client) = revoking {
            self.revoking = Some(self.jobs.run(move |_| match client.revoke_token() {
                // Already gone there: what was asked for.
                Err(LefaError::Unauthorized { .. }) => Ok(()),
                other => other,
            }));
        }
    }

    /// Point at another server: its own token, its own account.
    pub fn switch_server(&mut self, server: &str) {
        let server = server.trim().trim_end_matches('/');
        if server.is_empty() || server == self.server {
            return;
        }
        self.server = server.to_owned();
        self.client = Client::new(server, None);
        self.check = None;
        self.connect = None;
        self.me = None;
        self.remote.forget();
        self.begin();
    }

    /// The server written in Preferences, each frame: switched to once it
    /// has sat still a moment, so typing it is not a dozen sign-ins.
    /// A server that is plain http on another machine is not switched to:
    /// Preferences says why under the field ([`server_warning`]), and the
    /// LEFA in use stays.
    pub(crate) fn follow_server(&mut self, wanted: String) {
        if wanted == self.server || !litor_lefa::is_secure_server(&wanted) {
            self.typed_server = None;
            return;
        }
        match &self.typed_server {
            Some((typed, since)) if *typed == wanted => {
                if since.elapsed() >= SERVER_SETTLE {
                    self.typed_server = None;
                    self.switch_server(&wanted);
                } else if let Some(ctx) = &self.ctx {
                    ctx.request_repaint_after(SERVER_SETTLE - since.elapsed());
                }
            }
            _ => {
                self.typed_server = Some((wanted, Instant::now()));
                if let Some(ctx) = &self.ctx {
                    ctx.request_repaint_after(SERVER_SETTLE);
                }
            }
        }
    }

    // -- the saved document --------------------------------------------------

    /// The document was saved or opened: its hash is worked out again.
    pub(crate) fn forget_saved_hash(&mut self) {
        self.saved_hash = None;
    }

    pub(crate) fn set_saved_hash(&mut self, hash: Option<String>) {
        self.saved_hash = Some(hash);
    }

    pub(crate) fn saved_hash(&self) -> Option<&str> {
        self.saved_hash.as_ref().and_then(|h| h.as_deref())
    }

    /// For headless screenshots: tokens kept in memory, so the check every
    /// launch makes finds none and never reads this machine's keychain.
    /// Before the first frame; a check already started is dropped.
    #[doc(hidden)]
    pub fn without_keychain(&mut self) {
        self.store = TokenStore::memory();
        self.marker = marker::Marker::default();
        self.started = false;
        self.check = None;
    }

    /// For headless screenshots: an account and a project list, as if the
    /// server had answered, with nothing on the network.
    #[doc(hidden)]
    pub fn canned(&mut self, me: Option<Me>, projects: Vec<Project>) {
        self.started = true;
        self.check = None;
        self.seal.set(Seal::Open);
        self.store = TokenStore::memory();
        match me {
            Some(me) => {
                self.client = self.client.with_token(Some("lefa_canned".into()));
                self.me = Some(me.clone());
                self.account = AccountState::Connected(me);
                self.remote.canned(projects, now());
            }
            None => self.signed_out(),
        }
    }

    /// For headless screenshots: the account as it would be after `state`.
    #[doc(hidden)]
    pub fn canned_state(&mut self, state: AccountState) {
        self.started = true;
        self.check = None;
        self.seal.set(Seal::Open);
        self.account = state;
    }
}

/// Seconds since the epoch.
pub(crate) fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

/// "Linked by another account — @mira": a link whose account is not the one
/// signed in, by that account's handle (empty when the link did not keep it).
pub fn other_account_words(handle: &str) -> String {
    if handle.is_empty() {
        t("Linked by another LEFA account").to_owned()
    } else {
        tf("Linked by another account — @{handle}", &[("handle", &handle)])
    }
}

/// What to do about it, after [`other_account_words`].
pub fn other_account_hint(handle: &str) -> String {
    if handle.is_empty() {
        t("Connect as that account to sync it, or unlink it in Project connection settings to link it to a project of yours.").to_owned()
    } else {
        tf(
            "Connect as @{handle} to sync it, or unlink it in Project connection settings to link it to a project of yours.",
            &[("handle", &handle)],
        )
    }
}

/// Why Litor does not talk to `server`: plain http to another machine.
pub(crate) fn insecure_words(server: &str) -> String {
    tf(
        "{server} is plain http, so Litor does not sign in there: the token would cross the network unencrypted. Use its https address. Plain http is only for a LEFA on this computer (localhost).",
        &[("server", &server)],
    )
}

/// What Preferences says under the server field about what was typed
/// there, when Litor will not use it.
pub fn server_warning(typed: &str) -> Option<String> {
    let typed = typed.trim().trim_end_matches('/');
    (!typed.is_empty() && !litor_lefa::is_secure_server(typed)).then(|| {
        if typed.contains("://") {
            insecure_words(typed)
        } else {
            t("Write the whole address, starting with https://.").to_owned()
        }
    })
}

/// Where a store keeps the token on this machine, as a sentence ends it:
/// "token kept in {where}". A Linux without a Secret Service says that it
/// fell back to a file, and why.
pub fn keychain_name(kind: &StoreKind) -> &'static str {
    match kind {
        StoreKind::Keychain if cfg!(target_os = "macos") => t("the macOS Keychain"),
        StoreKind::Keychain if cfg!(windows) => t("Windows Credential Manager"),
        StoreKind::Keychain => t("the system keyring (Secret Service)"),
        StoreKind::File(_) if cfg!(target_os = "linux") => {
            t("a private file in Litor's settings folder, as no Secret Service keyring answered")
        }
        StoreKind::File(_) => t("a private file in Litor's settings folder"),
        StoreKind::Memory => t("memory only, until Litor quits"),
    }
}

// ---------------------------------------------------------------------------
// on the app
// ---------------------------------------------------------------------------

impl LitorApp {
    /// The start of every frame: what finished, what was asked for.
    pub(super) fn lefa_frame(&mut self, ctx: &egui::Context) {
        self.lefa.attach(ctx);
        self.lefa.follow_server(self.settings.lefa.resolved_server());
        self.lefa.poll();
        // Addresses the OS handed over since the last frame (`links.rs`):
        // after the account has been looked at, so a link that launched
        // Litor finds it signed in.
        self.link_inbox.attach(ctx);
        for link in self.link_inbox.take() {
            self.open_deep_link(&link);
        }
        self.lefa_deep_link_step();
        // Account & LEFA on screen: the one place an install from before the
        // marker is looked for in the keychain, because the person came here.
        if self.settings_window.open && self.settings_window.section == crate::ui::settings::Section::Account {
            self.lefa.probe_legacy();
        }
        self.lefa_refresh_saved_hash();
        self.lefa_note_model();
        self.lefa_watch_linked();
        self.lefa_poll_open_remote();
        self.lefa_share_poll();
        for notice in self.lefa.take_notices() {
            self.status = notice;
        }
        // One request may make another (Link asks for Connect first), so
        // the queue is drained to the end, but no further than it was long
        // plus a few: a request that re-queues itself cannot hang a frame.
        let mut budget = 16;
        while budget > 0
            && let Some(action) = self.lefa.next_request()
        {
            budget -= 1;
            self.lefa_dispatch(action);
        }
    }

    /// Carry out one request: the core's here, the rest in `share.rs` and
    /// `feedback.rs`.
    pub(super) fn lefa_dispatch(&mut self, action: LefaAction) {
        match action {
            LefaAction::Connect => self.lefa.open_connect(),
            LefaAction::Disconnect => self.lefa.disconnect(),
            LefaAction::Retry => self.lefa.retry(),
            LefaAction::OpenPreferences => {
                self.settings_window.open = true;
                self.settings_window.section = crate::ui::settings::Section::Account;
            }
            LefaAction::OpenRemote(project) => self.lefa_open_remote(project),
            LefaAction::RefreshProjects => self.lefa.refresh_projects(),
            LefaAction::OpenWeb(path) => self.lefa_open_web(&path),
            LefaAction::Link { project } => self.lefa_link(project),
            LefaAction::Sync => self.lefa_sync(),
            LefaAction::CancelConversion => self.lefa_cancel_conversion(),
            LefaAction::RetryConversion => self.lefa_retry_conversion(),
            LefaAction::Publish => self.lefa_publish(),
            LefaAction::ViewOnLefa => self.lefa_view_on_lefa(),
            LefaAction::CopyLink => self.lefa_copy_link(),
            LefaAction::ProjectSettings => self.lefa_project_settings(),
            LefaAction::OpenFeedback => self.lefa_open_feedback(),
            LefaAction::ExportPhotos => self.lefa_export_photos(),
            LefaAction::ExportManual => self.lefa_export_manual(),
            LefaAction::GetParts => self.lefa_get_parts(),
        }
    }

    /// The LEFA dialogs, over everything: Connect and Download & open.
    pub(super) fn lefa_windows(&mut self, ctx: &egui::Context) {
        self.lefa.connect_window(ctx);
        self.lefa_open_remote_window(ctx);
        self.lefa_deep_link_window(ctx);
        self.lefa_share_windows(ctx);
        self.lefa_feedback_frame(ctx);
    }

    /// The open document against its project on LEFA.
    pub fn lefa_link_state(&self) -> LinkState {
        let link = self.lefa_link.as_ref();
        let latest = link.and_then(|l| self.lefa.latest_for(&l.project_id));
        LinkState::derive(link, Local { hash: self.lefa.saved_hash(), unsaved: self.is_dirty() }, latest)
            .for_account(link, self.lefa.me().map(|m| m.user.id.as_str()))
    }

    /// The open document is linked by another LEFA account than the one
    /// signed in: that account's handle ("mira"; empty when the link did not
    /// keep it). Nothing is sent for such a link and Sync is not offered;
    /// the project is that account's, and this one would get 404.
    pub fn lefa_other_account(&self) -> Option<String> {
        let link = self.lefa_link.as_ref()?;
        let me = self.lefa.me()?;
        link.is_other_account(&me.user.id).then(|| link.user_handle.clone().unwrap_or_default())
    }

    /// True when connected. Otherwise opens the Connect dialog — or, when
    /// the account is only out of reach, asks the server again and says so
    /// — and returns false.
    pub fn lefa_require_connection(&mut self) -> bool {
        match self.lefa.account() {
            AccountState::Connected(_) => {
                // A sign-in the marker knows of is read here, for the
                // request the person is making; one that cannot be read is
                // a sign in again.
                if self.lefa.client().is_none() {
                    self.lefa.open_connect();
                    return false;
                }
                true
            }
            AccountState::Offline => {
                self.lefa.retry();
                self.status = t("LEFA cannot be reached right now. Your work is saved on this Mac; try again in a moment.").into();
                false
            }
            AccountState::Checking => {
                self.status = t("Still checking your LEFA account…").into();
                false
            }
            AccountState::SignedOut | AccountState::ReconnectNeeded => {
                self.lefa.open_connect();
                false
            }
        }
    }

    /// A LEFA page in the browser.
    pub fn lefa_open_web(&mut self, path: &str) {
        self.lefa.open_web(path);
    }

    /// Note where the linked document lives, for Home's LEFA page.
    pub fn lefa_remember_link(&mut self) {
        let (Some(link), Some(path)) = (self.lefa_link.clone(), self.document.clone()) else { return };
        let hash = self.lefa.saved_hash().map(str::to_owned);
        self.lefa.index.record(&link, &path, hash);
    }

    /// The hash of the document as last saved, worked out once per save or
    /// open, and only for a linked document.
    fn lefa_refresh_saved_hash(&mut self) {
        if self.lefa.saved_hash.is_some() || self.lefa_link.is_none() {
            return;
        }
        let hash = litor_build::project::content_hash(&self.document_json());
        self.lefa.set_saved_hash(hash);
        self.lefa_remember_link();
    }

    /// A save just wrote `json` to `path`.
    pub(super) fn lefa_saved(&mut self, json: &str) {
        self.lefa.set_saved_hash(litor_build::project::content_hash(json));
        self.lefa_remember_link();
        self.lefa_after_save();
    }

    /// The linked project's newest revision, asked for once a session while
    /// connected, so the status bar can say Update available.
    fn lefa_watch_linked(&mut self) {
        let Some(link) = &self.lefa_link else { return };
        if !self.lefa.is_connected() || tokens_differ(&link.server, self.lefa.server_url()) || self.lefa_other_account().is_some() {
            return;
        }
        let id = link.project_id.clone();
        self.lefa.watch_project(&id);
    }
}

/// Whether a link's server is another LEFA than the one signed in to.
fn tokens_differ(link_server: &str, server: &str) -> bool {
    litor_lefa::token::server_key(link_server) != litor_lefa::token::server_key(server)
}

#[cfg(test)]
#[path = "../../../../../crates/litor_lefa/tests/common/mod.rs"]
mod mock;

#[cfg(test)]
mod tests {
    use super::mock::{Mock, Reply};
    use super::*;
    use serde_json::json;

    pub(crate) fn me_json(handle: &str) -> serde_json::Value {
        json!({
            "user": { "id": "u1", "handle": handle, "displayName": "Creator", "avatarUrl": null },
            "token": { "name": "Litor on a Mac", "prefix": "lefa_abc", "createdAt": "2026-11-29T03:00:00.000Z", "lastUsedAt": null }
        })
    }

    /// Poll until `done` says so, or fail after five seconds.
    fn until(lefa: &mut Lefa, done: impl Fn(&Lefa) -> bool) {
        let start = Instant::now();
        loop {
            lefa.poll();
            if done(lefa) {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "stuck at {:?}", lefa.account());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn settled(l: &Lefa) -> bool {
        !matches!(l.account(), AccountState::Checking) && l.check.is_none()
    }

    #[test]
    fn no_token_is_signed_out_and_asks_nobody() {
        let mock = Mock::start(|_| Reply::error(500, "should not be asked"));
        let mut lefa = Lefa::with_store(&mock.base, TokenStore::memory());
        assert_eq!(lefa.account(), &AccountState::Checking);
        until(&mut lefa, settled);
        assert_eq!(lefa.account(), &AccountState::SignedOut);
        assert!(lefa.client().is_none());
        assert!(mock.requests().is_empty(), "no token, no network");
    }

    #[test]
    fn a_kept_token_the_server_knows_is_connected_and_lists_projects() {
        let mock = Mock::start(|r| {
            if r.target.ends_with("/me") {
                Reply::json(200, me_json("creator"))
            } else {
                Reply::json(200, json!({ "projects": [] }))
            }
        });
        let store = TokenStore::memory();
        store.save(&mock.base, "lefa_good").unwrap();
        let mut lefa = Lefa::with_store(&mock.base, store);
        // Launch does not read the keychain; Check connection does.
        lefa.retry();
        until(&mut lefa, |l| l.is_connected() && l.projects().is_some());
        let AccountState::Connected(me) = lefa.account() else { unreachable!() };
        assert_eq!(me.user.handle, "creator");
        assert!(lefa.client().is_some_and(|c| c.has_token()));
        assert!(mock.requests().iter().all(|r| r.bearer() == Some("lefa_good")));
    }

    #[test]
    fn a_refused_token_needs_reconnecting_and_a_later_401_says_so_too() {
        let mock = Mock::start(|_| Reply::error(401, "Token revoked"));
        let store = TokenStore::memory();
        store.save(&mock.base, "lefa_old").unwrap();
        let mut lefa = Lefa::with_store(&mock.base, store.clone());
        lefa.retry();
        until(&mut lefa, settled);
        assert_eq!(lefa.account(), &AccountState::ReconnectNeeded);
        assert!(lefa.client().is_none(), "a refused token is not used again");
        assert_eq!(store.load(&mock.base).unwrap().as_deref(), Some("lefa_old"), "kept until the person decides");

        // Connected, then a call elsewhere comes back 401.
        let me: Me = serde_json::from_value(me_json("creator")).unwrap();
        lefa.connected("lefa_x".into(), me);
        lefa.note_error(&LefaError::Unauthorized { message: "gone".into() });
        assert_eq!(lefa.account(), &AccountState::ReconnectNeeded);
        assert_eq!(lefa.me().map(|m| m.user.handle.as_str()), Some("creator"), "whose it was is remembered");
    }

    #[test]
    fn an_unreachable_server_is_offline_and_keeps_the_token() {
        let port = super::mock::closed_port();
        let base = format!("http://127.0.0.1:{port}");
        let store = TokenStore::memory();
        store.save(&base, "lefa_good").unwrap();
        let mut lefa = Lefa::with_store(&base, store);
        lefa.retry();
        until(&mut lefa, settled);
        assert_eq!(lefa.account(), &AccountState::Offline);
        assert!(lefa.client().is_some(), "offline keeps the token for the retry");
        assert!(!lefa.is_connected());
    }

    #[test]
    fn disconnect_forgets_the_token_here_even_when_lefa_is_out_of_reach() {
        let store = TokenStore::memory();
        let port = super::mock::closed_port();
        let base = format!("http://127.0.0.1:{port}");
        store.save(&base, "lefa_good").unwrap();
        let mut lefa = Lefa::with_store(&base, store.clone());
        let me: Me = serde_json::from_value(me_json("creator")).unwrap();
        lefa.started = true;
        lefa.connected("lefa_good".into(), me);
        lefa.disconnect();
        assert_eq!(lefa.account(), &AccountState::SignedOut);
        assert_eq!(store.load(&base).unwrap(), None, "gone from the keychain at once");
        until(&mut lefa, |l| l.revoking.is_none());
        assert!(lefa.note.as_deref().is_some_and(|n| n.contains("could not be reached")), "{:?}", lefa.note);
    }

    #[test]
    fn disconnect_revokes_the_token_on_lefa() {
        let mock = Mock::start(|_| Reply::empty(204));
        let store = TokenStore::memory();
        store.save(&mock.base, "lefa_good").unwrap();
        let mut lefa = Lefa::with_store(&mock.base, store);
        let me: Me = serde_json::from_value(me_json("creator")).unwrap();
        lefa.started = true;
        lefa.connected("lefa_good".into(), me);
        lefa.disconnect();
        until(&mut lefa, |l| l.revoking.is_none());
        let revoke = mock.requests().into_iter().find(|r| r.method == "DELETE").expect("DELETE /token");
        assert!(revoke.target.ends_with("/token"));
        assert_eq!(revoke.bearer(), Some("lefa_good"));
        assert!(lefa.note.is_none());
    }

    #[test]
    fn a_plain_http_server_elsewhere_is_never_sent_the_token() {
        let store = TokenStore::memory();
        store.save("http://lefa.example", "lefa_kept").unwrap();
        let mut lefa = Lefa::with_store("http://lefa.example", store.clone());
        until(&mut lefa, settled);
        assert_eq!(lefa.account(), &AccountState::SignedOut, "not checked, not sent");
        assert!(lefa.client().is_none());
        assert!(lefa.note.as_deref().is_some_and(|n| n.contains("plain http")), "{:?}", lefa.note);
        assert_eq!(store.load("http://lefa.example").unwrap().as_deref(), Some("lefa_kept"), "nothing is deleted either");
        // The browser sign-in does not start for it.
        lefa.open_connect();
        lefa.start_browser();
        assert!(lefa.connect_error().is_some_and(|e| e.contains("plain http")));
        assert!(lefa.connect.as_ref().is_some_and(|f| f.mode != connect::Mode::Waiting), "no page opened, no code asked for");
    }

    #[test]
    fn preferences_does_not_switch_to_a_plain_http_server_elsewhere() {
        let mut lefa = Lefa::with_store("http://localhost:3000", TokenStore::memory());
        lefa.started = true;
        lefa.follow_server("http://lefa.example".into());
        assert!(lefa.typed_server.is_none(), "not even waited on");
        assert_eq!(lefa.server_url(), "http://localhost:3000");
        assert!(server_warning("http://lefa.example").is_some_and(|w| w.contains("plain http")));
        assert!(server_warning("lefa.example").is_some_and(|w| w.contains("https://")));
        assert_eq!(server_warning("https://lefa.example"), None);
        assert_eq!(server_warning("http://localhost:3000/"), None);
        assert_eq!(server_warning(""), None, "empty is the default");
        // An https one is followed as before.
        lefa.follow_server("https://lefa.example".into());
        assert!(lefa.typed_server.is_some());
    }

    #[test]
    fn another_accounts_link_is_said_by_whose_it_is() {
        assert_eq!(other_account_words("mira"), "Linked by another account — @mira");
        assert_eq!(other_account_words(""), "Linked by another LEFA account");
        assert!(other_account_hint("mira").starts_with("Connect as @mira"));
        for english in [
            "Linked by another account — @{handle}",
            "Linked by another LEFA account",
            "Linked by another account",
            "linked by another account",
            "Connect as @{handle} to sync it, or unlink it in Project connection settings to link it to a project of yours.",
            "Connect as that account to sync it, or unlink it in Project connection settings to link it to a project of yours.",
            "This model is linked to a project of another LEFA account, so nothing is synced from here. Connect as that account, or unlink it.",
            "Where pin {n} was seen from · its part isn't in this model",
            "{n} pin has no part in this model",
            "{n} pins have no part in this model",
            "Show where it was",
            "Look through the comment's camera. No pin is drawn: LEFA keeps no position for a part this model doesn't have.",
            "Written on v{n} · you're on v{base}",
        ] {
            assert!(crate::i18n::has(crate::i18n::Lang::Ko, english), "no Korean for {english:?}");
        }
    }

    #[test]
    fn account_and_lefa_says_which_store_holds_the_token() {
        let lefa = Lefa::with_store("http://x", TokenStore::memory());
        assert_eq!(lefa.token_place(), "memory only, until Litor quits");
        let file = Lefa::with_store("http://x", TokenStore::file(std::env::temp_dir().join("litor-unused-tokens.json")));
        assert!(file.token_place().starts_with("a private file in Litor's settings folder"), "{}", file.token_place());
        if cfg!(target_os = "linux") {
            assert!(file.token_place().contains("no Secret Service"), "a fallback says why");
        }
        let keychain = keychain_name(&StoreKind::Keychain);
        let expected = if cfg!(target_os = "macos") {
            "the macOS Keychain"
        } else if cfg!(windows) {
            "Windows Credential Manager"
        } else {
            "the system keyring (Secret Service)"
        };
        assert_eq!(keychain, expected);
        for english in [
            "the macOS Keychain",
            "Windows Credential Manager",
            "the system keyring (Secret Service)",
            "a private file in Litor's settings folder, as no Secret Service keyring answered",
            "a private file in Litor's settings folder",
            "memory only, until Litor quits",
        ] {
            assert!(crate::i18n::has(crate::i18n::Lang::Ko, english), "no Korean for {english:?}");
        }
    }

    fn me() -> Me {
        serde_json::from_value(me_json("creator")).unwrap()
    }

    fn scratch(what: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-lefa-{what}-{}-{}", std::process::id(), line!()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn launch_and_a_normal_frame_loop_never_touch_the_keychain() {
        // A store that panics at the first call of any kind.
        let (store, seen) = TokenStore::forbidden();
        let mut lefa = Lefa::with_store("https://lefa.example", store);
        lefa.marker.set("https://lefa.example", &me());
        for _ in 0..200 {
            lefa.poll();
            assert!(lefa.client_if_read().is_none());
            let _ = (lefa.account(), lefa.me(), lefa.is_connected(), lefa.token_is_read());
        }
        assert_eq!(seen.calls(), 0);
        // Linked, as the marker says, and signed in as the person it names.
        assert!(lefa.is_connected());
        assert_eq!(lefa.me().map(|m| m.user.handle.as_str()), Some("creator"));
        assert!(lefa.projects().is_none() && lefa.check.is_none(), "nothing asked of anyone");

        // And with no marker at all: signed out, still nothing read.
        let (store, seen) = TokenStore::forbidden();
        let mut lefa = Lefa::with_store("https://lefa.example", store);
        for _ in 0..50 {
            lefa.poll();
        }
        assert_eq!(lefa.account(), &AccountState::SignedOut);
        assert_eq!(seen.calls(), 0);
    }

    #[test]
    fn the_background_work_does_not_read_the_keychain_but_a_request_does_once() {
        let (store, seen) = TokenStore::watched();
        store.save("https://lefa.example", "lefa_good").unwrap();
        let mut lefa = Lefa::with_store("https://lefa.example", store);
        lefa.marker.set("https://lefa.example", &me());
        lefa.poll();
        // What Litor does on its own asks for a client that needs no read.
        assert!(lefa.client_if_read().is_none());
        assert_eq!(seen.loads(), 0);
        // The person's request: read, once.
        let client = lefa.client().expect("the token is read for the request");
        assert!(client.has_token());
        assert_eq!(seen.loads(), 1);
        assert!(lefa.client().is_some() && lefa.client().is_some());
        assert!(lefa.client_if_read().is_some(), "background work may use it now");
        for _ in 0..20 {
            lefa.poll();
        }
        assert_eq!(seen.loads(), 1, "read once, however many requests");
        assert!(lefa.is_connected());
    }

    #[test]
    fn a_token_the_keychain_will_not_give_is_a_sign_in_again_and_is_not_asked_for_twice() {
        // The marker says linked; the keychain has nothing (or refuses).
        let (store, seen) = TokenStore::watched();
        let mut lefa = Lefa::with_store("https://lefa.example", store);
        lefa.marker.set("https://lefa.example", &me());
        lefa.poll();
        assert!(lefa.is_connected());
        assert!(lefa.client().is_none(), "no token to use");
        assert!(lefa.client().is_none() && lefa.client().is_none());
        assert_eq!(seen.loads(), 1, "asked once, not on every request");
        lefa.poll();
        lefa.poll();
        assert_eq!(lefa.account(), &AccountState::ReconnectNeeded);
        assert!(!lefa.is_connected());
        assert_eq!(lefa.me().map(|m| m.user.handle.as_str()), Some("creator"), "whose it was is still said");
        let note = lefa.note.clone().unwrap_or_default();
        assert!(note.contains("Sign in again"), "{note}");
        assert!(lefa.take_notices().iter().any(|n| n.contains("Sign in again")));
        assert_eq!(seen.loads(), 1, "no loop");
    }

    #[test]
    fn saving_a_token_writes_the_marker_and_disconnecting_removes_it() {
        let dir = scratch("marker");
        let path = dir.join(marker::FILE_NAME);
        let (store, seen) = TokenStore::watched();
        let mut lefa = Lefa::with_store("https://lefa.example", store);
        lefa.marker = marker::Marker::load_from(&path);
        lefa.started = true;
        lefa.connected("lefa_secret_token".into(), me());
        let text = std::fs::read_to_string(&path).expect("written");
        assert!(text.contains("creator"), "{text}");
        assert!(!text.contains("lefa_secret_token"), "never the token: {text}");
        // The next launch, from the file alone.
        let (store, again) = TokenStore::forbidden();
        let mut next = Lefa::with_store("https://lefa.example", store);
        next.marker = marker::Marker::load_from(&path);
        next.poll();
        assert!(next.is_connected());
        assert_eq!(again.calls(), 0);
        // Disconnecting forgets it, so the launch after is signed out.
        lefa.disconnect();
        assert_eq!(seen.deletes(), 1);
        assert!(marker::Marker::load_from(&path).get("https://lefa.example").is_none());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn an_install_from_before_the_marker_is_found_once_when_the_person_opens_the_account_page() {
        let mock = Mock::start(|_| Reply::json(200, me_json("creator")));
        let dir = scratch("legacy");
        let path = dir.join(marker::FILE_NAME);
        let (store, seen) = TokenStore::watched();
        store.save(&mock.base, "lefa_old").unwrap();
        let mut lefa = Lefa::with_store(&mock.base, store);
        lefa.marker = marker::Marker::load_from(&path);
        // Launch and every frame after: signed out, nothing read.
        for _ in 0..30 {
            lefa.poll();
        }
        assert_eq!(lefa.account(), &AccountState::SignedOut);
        assert_eq!(seen.loads(), 0);
        // The person opens Account & LEFA: one read, then the marker.
        lefa.probe_legacy();
        until(&mut lefa, |l| l.is_connected() && l.check.is_none());
        assert_eq!(seen.loads(), 1);
        assert!(marker::Marker::load_from(&path).get(&mock.base).is_some(), "written, so the next launch reads no keychain");
        // The page is drawn every frame; it does not read again.
        for _ in 0..30 {
            lefa.probe_legacy();
            lefa.poll();
        }
        assert_eq!(seen.loads(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_offline_retry_does_not_read_the_keychain() {
        let port = super::mock::closed_port();
        let base = format!("http://127.0.0.1:{port}");
        let (store, seen) = TokenStore::watched();
        store.save(&base, "lefa_good").unwrap();
        let mut lefa = Lefa::with_store(&base, store);
        lefa.marker.set(&base, &me());
        lefa.poll();
        let client = lefa.client().expect("read for the request");
        assert!(client.has_token());
        lefa.note_error(&LefaError::Offline { message: "down".into() });
        assert_eq!(lefa.account(), &AccountState::Offline);
        lefa.checked_at = Some(Instant::now() - OFFLINE_RETRY - Duration::from_secs(1));
        until(&mut lefa, |l| l.check.is_none() && l.checked_at.is_some_and(|at| at.elapsed() < Duration::from_secs(5)));
        assert_eq!(seen.loads(), 1, "the retry used the token in hand");
    }

    #[test]
    fn a_request_waits_in_the_queue_in_order() {
        let mut lefa = Lefa::with_store("http://x", TokenStore::memory());
        lefa.request(LefaAction::Sync);
        lefa.request(LefaAction::Connect);
        assert_eq!(lefa.next_request(), Some(LefaAction::Sync));
        assert_eq!(lefa.next_request(), Some(LefaAction::Connect));
        assert_eq!(lefa.next_request(), None);
    }

    #[test]
    fn the_latest_revision_only_goes_up() {
        let mut lefa = Lefa::with_store("http://x", TokenStore::memory());
        lefa.note_latest("p", 4);
        lefa.note_latest("p", 3);
        assert_eq!(lefa.latest_for("p"), Some(4));
        assert_eq!(lefa.latest_for("q"), None);
    }

    #[test]
    fn link_state_wiring_reads_the_saved_hash_and_the_server() {
        use litor_lefa::LefaLink;
        let mut lefa = Lefa::with_store("http://x", TokenStore::memory());
        let link = LefaLink { base_revision: Some(5), last_synced_hash: Some("h".into()), ..LefaLink::new("http://x", "p") };
        let state = |lefa: &Lefa, unsaved| {
            LinkState::derive(Some(&link), Local { hash: lefa.saved_hash(), unsaved }, lefa.latest_for("p"))
        };
        // Not worked out yet: nothing to compare, so it reads as changed.
        assert_eq!(state(&lefa, false), LinkState::LocalChanges);
        lefa.set_saved_hash(Some("h".into()));
        assert_eq!(state(&lefa, false), LinkState::Synced);
        assert_eq!(state(&lefa, true), LinkState::LocalChanges, "an unsaved edit");
        lefa.note_latest("p", 6);
        assert_eq!(state(&lefa, false), LinkState::UpdateAvailable);
        assert_eq!(state(&lefa, true), LinkState::Conflict);
        lefa.forget_saved_hash();
        assert_eq!(lefa.saved_hash(), None);
    }
}
