//! Online AI, the app side: the photo step, "Ask the AI to rephrase", and
//! Preferences > AI.
//!
//! Everything online goes through [`litor_ai::AiGate`], which checks the
//! switch, the feature's consent, the per-send confirmation and the daily cap
//! before any request leaves and before the key is looked for. **Nothing here
//! runs at launch**: no key search, no keychain, no file read — the gate is
//! built empty, and the first thing that touches the key or the day's count
//! is the person opening Preferences > AI or pressing a button
//! (`tests/launch_prompts.rs` holds that).
//!
//! The model only ever *describes*. A photograph's description is run through
//! the local search ([`litor_ai::parts::map_candidates`]) so every part shown
//! is one the library has; a rephrased search is run by the local search and
//! shown as a chip next to what was typed, which is never overwritten. Nothing
//! is placed, selected or replaced for the person.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use litor_ai::image::Prepared;
use litor_ai::parts::{self, Caveat, Identification, Possible, Rewrite};
use litor_ai::{AiError, AiGate, Clock, Feature, KeyProvider, KeySource, KeyStatus, Payload};

use super::LitorApp;
use crate::i18n::{plural, t, tf};
use crate::jobs::{self, Job, Poll};
use crate::ui::ai::{self as view, ExplainAction, PhotoAction, PhotoView, PreviewView, SendState, What};
use crate::ui::settings::{Action, AiView, Section};

/// Extensions a dropped file is taken for a photograph by.
const PHOTO_EXTENSIONS: [&str; 4] = ["png", "jpg", "jpeg", "webp"];

pub(super) fn is_photo(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| PHOTO_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

// ---------------------------------------------------------------------------
// state
// ---------------------------------------------------------------------------

/// The photo step.
pub(super) enum PhotoFlow {
    Preparing { name: String, job: Job<Result<Prepared, AiError>> },
    Preview(Preview),
    Sending { preview: Preview, job: Job<Result<Identification, AiError>> },
    Failed { preview: Option<Preview>, error: AiError },
}

pub(super) struct Preview {
    name: String,
    prepared: Prepared,
    texture: Option<egui::TextureHandle>,
    /// "Send photos without asking again until Litor is closed".
    remember: bool,
}

/// What a photograph may be, in parts of the library.
pub(super) struct PhotoMatches {
    pub(super) possible: Vec<Possible>,
    /// The model says it is unsure, or its best guess is under 70%.
    pub(super) doubtful: bool,
    pub(super) caveats: Vec<Caveat>,
    /// Descriptions the library had nothing for.
    pub(super) unmatched: usize,
}

/// A search sentence rewritten, standing beside what was typed.
pub(super) struct Rewritten {
    /// What was typed, exactly; the rewrite stands only while the box still
    /// says this.
    pub(super) original: String,
    pub(super) query: String,
}

pub(super) enum Rephrase {
    Idle,
    Waiting { original: String, job: Job<Result<Rewrite, AiError>> },
    Failed { original: String, error: AiError },
}

/// What Preferences > AI shows, read when the page opens.
#[derive(Default)]
struct Page {
    loaded: bool,
    key: Option<KeyStatus>,
    used: u32,
    log: Vec<litor_ai::Entry>,
    note: Option<String>,
    check: Option<Job<Result<(), AiError>>>,
    check_result: Option<(bool, String)>,
}

pub(super) struct AiState {
    pub(super) gate: AiGate,
    synced: Option<litor_ai::Settings>,
    /// "This needs Online AI", for the feature that asked.
    explain: Option<What>,
    pub(super) photo: Option<PhotoFlow>,
    pub(super) matches: Option<PhotoMatches>,
    pub(super) rephrase: Rephrase,
    pub(super) rewritten: Option<Rewritten>,
    page: Page,
}

impl AiState {
    /// Nothing is read, asked or made here.
    pub(super) fn new() -> Self {
        let dir = crate::storage::support_dir();
        let keys = KeyProvider::new(crate::settings::Lefa::token_store(), dir.as_deref());
        let clock = Clock { utc_offset: Arc::new(super::import_flow::utc_offset), ..Clock::default() };
        Self::with_gate(AiGate::new(dir, keys).with_clock(clock))
    }

    pub(super) fn with_gate(gate: AiGate) -> Self {
        Self {
            gate,
            synced: None,
            explain: None,
            photo: None,
            matches: None,
            rephrase: Rephrase::Idle,
            rewritten: None,
            page: Page::default(),
        }
    }

    /// Preferences > AI is read again the next time it is shown: a call was
    /// made, so the day's count and the log have moved.
    pub(super) fn page_stale(&mut self) {
        self.page.loaded = false;
    }
}

/// An error, in the interface's words.
pub(crate) fn error_text(e: &AiError) -> String {
    match e {
        AiError::OnlineAiOff => t("Online AI is off. Turn it on in Preferences > AI to use this.").into(),
        AiError::ConsentRequired(_) => t("This needs your permission first. Nothing was sent.").into(),
        AiError::LimitReached { cap } => tf(
            "The daily limit of {cap} AI requests is used. It starts again tomorrow, or raise it in Preferences > AI.",
            &[("cap", cap)],
        ),
        AiError::NoKey => t("There is no Gemini key. Add one in Preferences > AI, or put GEMINI_API_KEY in a .env file.").into(),
        AiError::Keychain => t("The keychain would not give the saved key.").into(),
        AiError::NothingToSend => t("There is nothing to send.").into(),
        AiError::Image(litor_ai::ImageProblem::Unreadable) => t("That file is not a picture Litor can read (PNG, JPEG or WebP).").into(),
        AiError::Image(litor_ai::ImageProblem::TooLarge) => t("That picture is too large to open.").into(),
        AiError::Offline => t("Google Gemini cannot be reached. Check the connection; searching by words still works.").into(),
        AiError::Timeout => t("Google Gemini took too long to answer.").into(),
        AiError::KeyRejected => t("Google did not accept the key. Check it in Preferences > AI.").into(),
        AiError::Denied => {
            t("Google refused this key for the request. It may not be allowed here, or the Gemini API may be off for it.").into()
        }
        AiError::ModelNotFound => t("Google does not know that model. Change it in Preferences > AI.").into(),
        AiError::BadRequest => t("Google refused the request.").into(),
        AiError::RateLimited { retry_after: Some(s) } => tf("Google says too many requests. Try again in about {s} s.", &[("s", s)]),
        AiError::RateLimited { retry_after: None } => t("Google says too many requests, or the key's quota is used. Try again later.").into(),
        AiError::Server(status) => tf("Google Gemini had a problem (status {status}). Try again later.", &[("status", status)]),
        AiError::Blocked => t("Google would not answer this one.").into(),
        AiError::Empty => t("Google sent an empty answer.").into(),
        AiError::Malformed => t("Google's answer was not in the form Litor asked for.").into(),
    }
}

fn feature_label(key: &str) -> String {
    match litor_ai::Feature::from_key(key) {
        Some(Feature::PartPhoto) => t("Find by photo").into(),
        Some(Feature::PartSentence) => t("Rephrase a search").into(),
        Some(Feature::Check) => t("Connection check").into(),
        Some(Feature::Assistant) => t("Assistant").into(),
        None => key.to_owned(),
    }
}

fn outcome_label(kind: &str) -> String {
    if kind == "ok" {
        return t("Done").into();
    }
    // The short word an `AiError::kind` is, as a person reads it.
    match kind {
        "off" => t("Not sent: Online AI is off"),
        "consent" => t("Not sent: not allowed"),
        "limit" => t("Not sent: daily limit"),
        "offline" => t("Failed: cannot reach Google"),
        "timeout" => t("Failed: too slow"),
        "key-rejected" => t("Failed: key not accepted"),
        "denied" => t("Failed: refused"),
        "model" => t("Failed: unknown model"),
        "rate-limited" => t("Failed: too many requests"),
        "server" => t("Failed: Google had a problem"),
        "blocked" => t("Failed: held back"),
        _ => t("Failed"),
    }
    .into()
}

// ---------------------------------------------------------------------------
// the frame
// ---------------------------------------------------------------------------

impl LitorApp {
    /// Once a frame, after the windows: hand the gate the preferences, move
    /// the jobs along, and draw the dialogs. Does nothing, and asks nothing,
    /// until the person has used an AI feature or opened its page.
    pub(super) fn ai_frame(&mut self, ctx: &egui::Context) {
        if self.ai.synced.as_ref() != Some(&self.settings.ai) {
            self.ai.gate.set_policy(&self.settings.ai);
            self.ai.synced = Some(self.settings.ai.clone());
        }
        self.poll_ai(ctx);
        self.ai_dialogs(ctx);
    }

    fn poll_ai(&mut self, ctx: &egui::Context) {
        let mut busy = false;
        // The photo.
        if let Some(flow) = self.ai.photo.take() {
            self.ai.photo = match flow {
                PhotoFlow::Preparing { name, mut job } => Some(match job.poll() {
                    Poll::Running => {
                        busy = true;
                        PhotoFlow::Preparing { name, job }
                    }
                    Poll::Done(Ok(prepared)) => self.photo_ready(ctx, name, prepared),
                    Poll::Done(Err(error)) => PhotoFlow::Failed { preview: None, error },
                    Poll::Gone => PhotoFlow::Failed { preview: None, error: AiError::Image(litor_ai::ImageProblem::Unreadable) },
                }),
                PhotoFlow::Sending { preview, mut job } => match job.poll() {
                    Poll::Running => {
                        busy = true;
                        Some(PhotoFlow::Sending { preview, job })
                    }
                    Poll::Done(Ok(found)) => {
                        self.show_photo_matches(&found);
                        self.ai.page.loaded = false;
                        None
                    }
                    Poll::Done(Err(error)) => {
                        self.ai.page.loaded = false;
                        Some(PhotoFlow::Failed { preview: Some(preview), error })
                    }
                    Poll::Gone => Some(PhotoFlow::Failed { preview: Some(preview), error: AiError::Offline }),
                },
                other => Some(other),
            };
        }
        // The sentence.
        self.ai.rephrase = match std::mem::replace(&mut self.ai.rephrase, Rephrase::Idle) {
            Rephrase::Waiting { original, mut job } => match job.poll() {
                Poll::Running => {
                    busy = true;
                    Rephrase::Waiting { original, job }
                }
                Poll::Done(Ok(rewrite)) => {
                    self.ai.page.loaded = false;
                    if self.search.trim() == original {
                        self.ai.rewritten = Some(Rewritten { original, query: rewrite.to_query() });
                    }
                    Rephrase::Idle
                }
                Poll::Done(Err(error)) => {
                    self.ai.page.loaded = false;
                    Rephrase::Failed { original, error }
                }
                Poll::Gone => Rephrase::Failed { original, error: AiError::Offline },
            },
            other => other,
        };
        // The connection check.
        if let Some(mut job) = self.ai.page.check.take() {
            match job.poll() {
                Poll::Running => {
                    busy = true;
                    self.ai.page.check = Some(job);
                }
                Poll::Done(result) => {
                    self.ai.page.loaded = false;
                    self.ai.page.check_result = Some(match result {
                        Ok(()) => (true, t("Connected: Google Gemini answered.").into()),
                        Err(e) => (false, error_text(&e)),
                    });
                }
                Poll::Gone => self.ai.page.check_result = Some((false, error_text(&AiError::Offline))),
            }
        }
        if busy {
            ctx.request_repaint_after(std::time::Duration::from_millis(60));
        }
    }

    // -----------------------------------------------------------------------
    // the photo
    // -----------------------------------------------------------------------

    /// "Find by photo" asked for: choose a file, unless Online AI is off or
    /// this is not yet allowed, which is explained first.
    pub(super) fn ai_find_by_photo(&mut self) {
        // A photo is already being worked on: its step is on screen.
        if self.ai.photo.is_some() {
            return;
        }
        self.tab = super::Tab::Build;
        self.build_draft.left_tab = crate::ui::build::LeftTab::Parts;
        self.settings.viewport.show_context = true;
        match self.ai.gate.allowed(Feature::PartPhoto) {
            Err(AiError::OnlineAiOff | AiError::ConsentRequired(_)) => self.ai.explain = Some(What::Photo),
            // The cap, or no key, is said in the dialog after the choice.
            _ => self.ai_choose_photo(),
        }
    }

    fn ai_choose_photo(&mut self) {
        let picked = rfd::FileDialog::new()
            .set_title(t("Choose a photo of the part"))
            .add_filter(t("Pictures"), &PHOTO_EXTENSIONS)
            .pick_file();
        if let Some(path) = picked {
            self.ai_open_photo(path);
        }
    }

    /// A photograph was chosen or dropped: read and prepare it. **Nothing is
    /// sent**; the next thing the person sees is what would be.
    pub(super) fn ai_open_photo(&mut self, path: PathBuf) {
        self.tab = super::Tab::Build;
        self.build_draft.left_tab = crate::ui::build::LeftTab::Parts;
        let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        let job = jobs::spawn("ai-photo-prepare", move |_| {
            Some(match std::fs::read(&path) {
                Ok(bytes) => litor_ai::image::prepare(&bytes),
                Err(_) => Err(AiError::Image(litor_ai::ImageProblem::Unreadable)),
            })
        });
        self.ai.photo = Some(PhotoFlow::Preparing { name, job });
        self.ai.rephrase = Rephrase::Idle;
    }

    /// Prepared: straight to Send if the person asked to be spared the
    /// preview this session and everything allows, else the preview.
    fn photo_ready(&mut self, ctx: &egui::Context, name: String, prepared: Prepared) -> PhotoFlow {
        let mut preview = Preview { name, prepared, texture: None, remember: false };
        if self.ai.gate.remembered(Feature::PartPhoto) && self.ai.gate.allowed(Feature::PartPhoto).is_ok() {
            return self.send_photo(preview);
        }
        preview.texture = Some(texture_of(ctx, &preview.prepared));
        PhotoFlow::Preview(preview)
    }

    fn send_photo(&mut self, preview: Preview) -> PhotoFlow {
        let gate = self.ai.gate.clone();
        let jpeg = preview.prepared.jpeg.clone();
        let p = &preview.prepared;
        // What the person was shown; the gate keeps only its size.
        let shown = tf("a photograph, {w} × {h} px", &[("w", &p.width), ("h", &p.height)]);
        let payload = Payload::new(shown, jpeg.len()).confirmed();
        let job = jobs::spawn("ai-photo", move |_| Some(gate.run(Feature::PartPhoto, &payload, |g| parts::identify(g, &jpeg))));
        PhotoFlow::Sending { preview, job }
    }

    fn show_photo_matches(&mut self, found: &Identification) {
        let possible = parts::map_candidates(&self.catalog, found);
        let matched: std::collections::HashSet<&str> = possible.iter().map(|p| p.description.as_str()).collect();
        let unmatched = found.candidates.iter().filter(|c| !matched.contains(c.describe().as_str())).count();
        self.status = if possible.is_empty() {
            t("No part of the library fits what the AI saw. Search by words instead.").into()
        } else {
            plural(possible.len(), "{n} possible match from your photo — check it yourself.", "{n} possible matches from your photo — check them yourself.")
        };
        self.similar = None;
        self.ai.rewritten = None;
        self.ai.matches = Some(PhotoMatches { possible, doubtful: parts::doubtful(found), caveats: found.caveats.clone(), unmatched });
    }

    fn ai_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(what) = self.ai.explain {
            let on = self.settings.ai.online;
            match view::explain(ctx, what, on) {
                Some(ExplainAction::TurnOn) => {
                    self.ai.explain = None;
                    self.open_ai_preferences();
                }
                Some(ExplainAction::NotNow) => self.ai.explain = None,
                None => {}
            }
        }
        let Some(flow) = self.ai.photo.take() else { return };
        let mut action = None;
        let mut flow = flow;
        match &mut flow {
            PhotoFlow::Preparing { name, .. } => action = view::photo(ctx, PhotoView::Preparing { name }),
            PhotoFlow::Sending { .. } => action = view::photo(ctx, PhotoView::Sending),
            PhotoFlow::Failed { preview, error } => {
                let message = error_text(error);
                let again = preview.is_some() && !matches!(error, AiError::OnlineAiOff | AiError::ConsentRequired(_) | AiError::NoKey);
                action = view::photo(ctx, PhotoView::Failed { message: &message, again });
            }
            PhotoFlow::Preview(p) => {
                let usage = self.ai.gate.usage();
                let state = match self.ai.gate.allowed(Feature::PartPhoto) {
                    Ok(()) => SendState::Ready { left: usage.left(), cap: usage.cap },
                    Err(AiError::OnlineAiOff | AiError::ConsentRequired(_)) => SendState::NeedsOnline,
                    Err(e) => SendState::Blocked(error_text(&e)),
                };
                if p.texture.is_none() {
                    p.texture = Some(texture_of(ctx, &p.prepared));
                }
                let bytes = crate::diagnostics::bytes(p.prepared.jpeg.len() as u64);
                let shrunk_from = (p.prepared.original != (p.prepared.width, p.prepared.height)).then_some(p.prepared.original);
                let size = (p.prepared.width, p.prepared.height);
                if let Some(texture) = p.texture.clone() {
                    action = view::photo(
                        ctx,
                        PhotoView::Preview(PreviewView { name: &p.name, texture: &texture, size, bytes, shrunk_from, remember: &mut p.remember, state }),
                    );
                }
            }
        }
        self.ai.photo = Some(flow);
        let Some(action) = action else { return };
        let flow = self.ai.photo.take();
        match (action, flow) {
            (PhotoAction::Cancel, _) => {}
            (PhotoAction::TurnOn, _) => self.open_ai_preferences(),
            (PhotoAction::ChooseAnother, _) => self.ai_choose_photo(),
            (PhotoAction::Send, Some(PhotoFlow::Preview(preview))) => {
                if preview.remember {
                    self.ai.gate.remember_for_session(Feature::PartPhoto, true);
                }
                self.ai.photo = Some(self.send_photo(preview));
            }
            (PhotoAction::TryAgain, Some(PhotoFlow::Failed { preview: Some(preview), .. })) => self.ai.photo = Some(PhotoFlow::Preview(preview)),
            _ => {}
        }
    }

    pub(super) fn open_ai_preferences(&mut self) {
        self.settings_window.open = true;
        self.settings_window.section = Section::Ai;
    }

    // -----------------------------------------------------------------------
    // the sentence
    // -----------------------------------------------------------------------

    /// "Ask the AI to rephrase" for what is typed in the search box.
    pub(super) fn ai_rephrase(&mut self) {
        let original = self.search.trim().to_owned();
        if original.is_empty() {
            return;
        }
        match self.ai.gate.allowed(Feature::PartSentence) {
            Err(AiError::OnlineAiOff | AiError::ConsentRequired(_)) => self.ai.explain = Some(What::Sentence),
            Err(error) => self.ai.rephrase = Rephrase::Failed { original, error },
            Ok(()) => {
                let gate = self.ai.gate.clone();
                let query = original.clone();
                let job = jobs::spawn("ai-rephrase", move |_| {
                    let payload = Payload::new(query.clone(), query.len());
                    Some(gate.run(Feature::PartSentence, &payload, |g| parts::rephrase(g, &query)))
                });
                self.ai.rephrase = Rephrase::Waiting { original, job };
            }
        }
    }

    /// The query the search runs: the rewrite while it stands beside the
    /// text it was made for, else what was typed.
    pub(super) fn effective_query(&self) -> String {
        match &self.ai.rewritten {
            Some(r) if r.original == self.search.trim() => r.query.clone(),
            _ => self.search.trim().to_owned(),
        }
    }

    /// The rewrite standing now, if it still belongs to the text.
    pub(super) fn standing_rewrite(&self) -> Option<&Rewritten> {
        self.ai.rewritten.as_ref().filter(|r| r.original == self.search.trim())
    }

    // -----------------------------------------------------------------------
    // Preferences > AI
    // -----------------------------------------------------------------------

    /// Read what the page shows, once per opening of the page (and again
    /// after a call). The key search reads the environment and `.env` files;
    /// the keychain is not touched.
    pub(super) fn ai_page_refresh(&mut self) {
        let on_page = self.settings_window.open && self.settings_window.section == Section::Ai;
        if !on_page {
            self.ai.page.loaded = false;
            return;
        }
        if self.ai.page.loaded {
            return;
        }
        self.ai.page.loaded = true;
        self.ai.page.key = Some(self.ai.gate.keys().status());
        self.ai.page.used = self.ai.gate.usage().count;
        self.ai.page.log = self.ai.gate.audit_log();
    }

    pub(super) fn ai_view(&self) -> AiView {
        let page = &self.ai.page;
        let key = match page.key {
            Some(KeyStatus::Found(KeySource::Environment)) => t("Found in the environment"),
            Some(KeyStatus::Found(KeySource::DotEnv)) => t("Found in .env"),
            Some(KeyStatus::Found(KeySource::EnvFile)) => t("Found in the file LITOR_ENV_FILE names"),
            Some(KeyStatus::Found(KeySource::Keychain) | KeyStatus::SavedInKeychain) => t("Saved in the keychain"),
            Some(KeyStatus::Missing) | None => t("Not found"),
        };
        let log: Vec<[String; 4]> = page
            .log
            .iter()
            .rev()
            .take(12)
            .rev()
            .map(|e| [clock_date(e.at), feature_label(&e.feature), crate::diagnostics::bytes(e.bytes), outcome_label(&e.outcome)])
            .collect();
        AiView {
            key: key.into(),
            key_saved: matches!(page.key, Some(KeyStatus::SavedInKeychain | KeyStatus::Found(KeySource::Keychain))),
            used: page.used,
            logged: page.log.len(),
            log,
            checking: page.check.is_some(),
            check: page.check_result.clone(),
            note: page.note.clone(),
        }
    }

    pub(super) fn ai_preferences_action(&mut self, action: Action) {
        let page = &mut self.ai.page;
        match action {
            Action::AiSaveKey => {
                let typed = std::mem::take(&mut self.settings_window.ai_key.0);
                page.note = Some(match self.ai.gate.keys().save(&typed) {
                    Ok(()) => t("Saved in the keychain.").into(),
                    Err(e) => match e {
                        litor_ai::keys::KeyError::Empty => t("There is no key to keep.").into(),
                        litor_ai::keys::KeyError::Keychain => t("The keychain would not keep the key.").into(),
                    },
                });
                page.loaded = false;
            }
            Action::AiForgetKey => {
                page.note = Some(match self.ai.gate.keys().forget() {
                    Ok(()) => t("Removed from the keychain.").into(),
                    Err(_) => t("The keychain would not remove the key.").into(),
                });
                page.loaded = false;
            }
            Action::AiLookAgain => {
                self.ai.gate.keys().refresh();
                page.note = None;
                page.loaded = false;
            }
            Action::AiClearLog => {
                self.ai.gate.clear_audit_log();
                page.loaded = false;
            }
            Action::AiCheck => {
                if page.check.is_none() {
                    page.check_result = None;
                    let gate = self.ai.gate.clone();
                    page.check = Some(jobs::spawn("ai-check", move |_| {
                        Some(gate.run(Feature::Check, &Payload::new("ping", 4), |g| litor_ai::parts::check(g)))
                    }));
                }
            }
            _ => {}
        }
    }
}

fn texture_of(ctx: &egui::Context, prepared: &Prepared) -> egui::TextureHandle {
    let image = egui::ColorImage::from_rgb([prepared.width as usize, prepared.height as usize], &prepared.rgb);
    ctx.load_texture("litor.ai.photo", image, egui::TextureOptions::LINEAR)
}

/// `2026-12-02 · 18:02`, local.
fn clock_date(at: u64) -> String {
    let days = (at as i64 + super::import_flow::utc_offset()).div_euclid(86_400).max(0) as u64;
    let (y, m, d) = crate::ui::home::civil(days);
    format!("{y}-{m:02}-{d:02} · {}", super::import_flow::clock_hm(at))
}
