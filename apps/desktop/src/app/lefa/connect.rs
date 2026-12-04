//! Connect to LEFA (LF-01, 01b, 01c): in the browser, or with a token.
//!
//! The browser way listens on a loopback port (`litor_lefa::SignIn`), opens
//! LEFA's connect page, and waits for the browser to come back with a code,
//! which it trades for a token. The token way checks a pasted token with
//! `GET /me`. Either way the token is written to the keychain only once the
//! server has said it works, and the account is then Connected.
//!
//! Every call is on a worker thread; the dialog shows what is being waited
//! for and can always be cancelled.

use std::time::Duration;

use litor_lefa::{Job, LefaError, Me, SignIn, SignInError};

use super::Lefa;
use crate::i18n::t;
use crate::ui::lefa::{self as page, ConnectAction, ConnectView};

/// How long the browser is given. LEFA's code lasts five minutes; after
/// that the dialog says the link expired and offers to start again.
const BROWSER_TIMEOUT: Duration = Duration::from_secs(5 * 60);

/// Which face of the dialog shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// LF-01: what an account adds, and Continue in browser.
    Choose,
    /// LF-01b: paste a token.
    Token,
    /// LF-01c: waiting for the browser.
    Waiting,
}

/// The dialog while it is open.
pub struct ConnectFlow {
    pub mode: Mode,
    /// The token being typed. Never saved anywhere until it works.
    pub token: String,
    /// Show the token's characters rather than dots.
    pub show: bool,
    /// What went wrong last, said in words.
    pub error: Option<String>,
    /// The browser took too long: Try again.
    pub expired: bool,
    /// The server is being asked whether a token works.
    checking: Option<Job<Me>>,
    /// The token being checked, until the answer comes.
    trying: Option<String>,
    signin: Option<SignIn>,
    /// The connect page, to open again.
    page: Option<String>,
}

impl ConnectFlow {
    fn new() -> Self {
        Self {
            mode: Mode::Choose,
            token: String::new(),
            show: false,
            error: None,
            expired: false,
            checking: None,
            trying: None,
            signin: None,
            page: None,
        }
    }

    pub fn busy(&self) -> bool {
        self.checking.is_some()
    }
}

/// A sign-in that ended without a token, as the dialog says it.
fn why(error: &SignInError) -> Option<String> {
    Some(match error {
        SignInError::Cancelled => return None,
        SignInError::Declined => t("You chose Cancel on LEFA. Nothing was connected.").to_owned(),
        SignInError::TimedOut => return None,
        SignInError::StateMismatch => t("The browser answered for a different sign-in. Try again from here.").to_owned(),
        SignInError::Refused(e) => crate::i18n::tf("LEFA said: {e}", &[("e", e)]),
        SignInError::Exchange(e) => connect_error(e),
        SignInError::Listen(e) => crate::i18n::tf("Litor could not wait for the browser — {e}", &[("e", e)]),
    })
}

/// A token check that failed, in the dialog's words.
fn connect_error(error: &LefaError) -> String {
    match error {
        LefaError::Unauthorized { .. } => t("That token didn't work. Check it hasn't expired.").to_owned(),
        LefaError::Offline { .. } => t("Can't reach LEFA. Try again.").to_owned(),
        other => crate::app::reasons::lefa(other),
    }
}

impl Lefa {
    /// Open the Connect dialog, on its first face.
    pub fn open_connect(&mut self) {
        if self.connect.is_none() {
            self.connect = Some(ConnectFlow::new());
        }
    }

    /// Whether the Connect dialog is open.
    pub fn connecting(&self) -> bool {
        self.connect.is_some()
    }

    /// What the Connect dialog says went wrong, if it is open and said so.
    pub fn connect_error(&self) -> Option<&str> {
        self.connect.as_ref().and_then(|f| f.error.as_deref())
    }

    /// Start the browser sign-in and open LEFA's connect page.
    pub(super) fn start_browser(&mut self) {
        let wake = self.ctx.clone().map(|ctx| {
            std::sync::Arc::new(move || ctx.request_repaint()) as std::sync::Arc<dyn Fn() + Send + Sync>
        });
        let anonymous = self.anonymous();
        let Some(flow) = &mut self.connect else { return };
        flow.error = None;
        flow.expired = false;
        // The browser would hand back a code worth a token, over plain http.
        if !anonymous.is_secure() {
            flow.error = Some(super::insecure_words(anonymous.base_url()));
            return;
        }
        match SignIn::start_with_waker(&anonymous, &device(), BROWSER_TIMEOUT, wake) {
            Ok(signin) => {
                let url = signin.url().to_owned();
                flow.signin = Some(signin);
                flow.page = Some(url.clone());
                flow.mode = Mode::Waiting;
                self.open_web(&url);
            }
            Err(e) => {
                flow.error = why(&e);
            }
        }
    }

    /// Type `token` into the dialog and press Connect: what a test, or a
    /// script, does in place of the keyboard.
    #[doc(hidden)]
    pub fn submit_token(&mut self, token: &str) {
        self.open_connect();
        if let Some(flow) = &mut self.connect {
            flow.mode = Mode::Token;
        }
        self.try_token(token.trim().to_owned());
    }

    /// Ask the server whose `token` is; keep it if it works.
    fn try_token(&mut self, token: String) {
        let client = self.anonymous().with_token(Some(token.clone()));
        let store = self.store.clone();
        let server = self.server.clone();
        let kept = token.clone();
        let job = self.jobs.run(move |_| {
            let me = client.me()?;
            store
                .save(&server, &kept)
                .map_err(|e| LefaError::Local { message: crate::i18n::tf("The token works, but could not be kept — {e}", &[("e", &e.0)]) })?;
            Ok(me)
        });
        if let Some(flow) = &mut self.connect {
            flow.error = None;
            flow.checking = Some(job);
            flow.trying = Some(token);
        }
    }

    /// What the browser and the server said since the last frame.
    pub(super) fn poll_connect(&mut self) {
        let Some(flow) = &mut self.connect else { return };
        if let Some(signin) = &mut flow.signin
            && let Some(result) = signin.poll()
        {
            flow.signin = None;
            match result {
                Ok(token) => {
                    self.try_token(token);
                    return;
                }
                Err(SignInError::TimedOut) => flow.expired = true,
                Err(SignInError::Cancelled) => {}
                Err(e) => {
                    flow.mode = Mode::Choose;
                    flow.error = why(&e);
                }
            }
        }
        let Some(flow) = &mut self.connect else { return };
        if let Some(job) = &mut flow.checking
            && let Some(result) = job.poll()
        {
            flow.checking = None;
            let token = flow.trying.take().unwrap_or_default();
            match result {
                Ok(me) => {
                    let handle = me.user.handle.clone();
                    self.connect = None;
                    self.connected(token, me);
                    self.notice(crate::i18n::tf("Connected to LEFA as @{handle}.", &[("handle", &handle)]));
                }
                Err(e) => {
                    // Back where the token can be fixed; the browser way
                    // starts over from the first face.
                    if flow.mode == Mode::Waiting {
                        flow.mode = Mode::Choose;
                    }
                    flow.error = Some(connect_error(&e));
                }
            }
        }
    }

    /// Draw the dialog when it is open, and do what it asks.
    pub fn connect_window(&mut self, ctx: &egui::Context) {
        let Some(flow) = &mut self.connect else { return };
        let view = ConnectView {
            mode: flow.mode,
            error: flow.error.as_deref(),
            busy: flow.busy(),
            expired: flow.expired,
            keychain: super::keychain_name(&self.store.kind()),
        };
        let action = page::connect_dialog(ctx, &view, &mut flow.token, &mut flow.show);
        let Some(action) = action else { return };
        match action {
            ConnectAction::Close => {
                if let Some(signin) = &flow.signin {
                    signin.cancel();
                }
                self.connect = None;
            }
            ConnectAction::Browser | ConnectAction::TryAgain => self.start_browser(),
            ConnectAction::UseToken => {
                flow.mode = Mode::Token;
                flow.error = None;
            }
            ConnectAction::Back => {
                if let Some(signin) = flow.signin.take() {
                    signin.cancel();
                }
                flow.mode = Mode::Choose;
                flow.expired = false;
            }
            ConnectAction::Submit => {
                let token = flow.token.trim().to_owned();
                if token.is_empty() {
                    flow.error = Some(t("Paste a token first.").to_owned());
                } else if !flow.busy() {
                    self.try_token(token);
                }
            }
            ConnectAction::OpenTokenPage => self.open_web("/settings/connections"),
            ConnectAction::OpenAgain => {
                if let Some(url) = flow.page.clone() {
                    self.open_web(&url);
                }
            }
        }
    }
}

/// This computer's name for the connect page, asked of the system once.
fn device() -> String {
    static NAME: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    NAME.get_or_init(litor_lefa::device_name).clone()
}
