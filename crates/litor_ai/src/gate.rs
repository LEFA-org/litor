//! The gate every online call goes through.
//!
//! [`AiGate::run`] is the only way to a [`Gemini`] in this crate, so the
//! rules cannot be skipped by a feature that forgets them:
//!
//! 1. **The switch.** Online AI is off until the person turns it on.
//! 2. **Consent.** Each feature has its own yes, given to a wording of what
//!    it sends; a changed wording asks again.
//! 3. **Confirmation, per send.** For a photograph (and for anything else a
//!    feature marks [`Feature::per_send`]) the person saw what goes and clicked
//!    Send for *this* one — or ticked "for this session".
//! 4. **The cap.** Requests a day; a call that would pass it is not made.
//! 5. **The key.** Found only now, with the keychain asked last and once.
//! 6. **The record.** The request is counted before it leaves, and logged
//!    after: time, feature, size, outcome. Never the content, never the key.
//!
//! Any of 1–5 failing returns its error **before** any network request.
//! The key is found only after 1–4 have passed.

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use crate::gemini::ENDPOINT;
use crate::ledger::{Entry, Ledger, Usage};
use crate::{AiError, Feature, Gemini, KeyProvider, Settings};

/// What a call is about to send, as the person was shown it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Payload {
    /// A description of what goes, in the words the person read: the query
    /// itself, or "a photograph, 1024 × 683 px, 84 kB". Not stored anywhere.
    pub preview: String,
    /// How many bytes of the person's own material go.
    pub bytes: usize,
    /// The person clicked Send for this one.
    pub confirmed: bool,
}

impl Payload {
    pub fn new(preview: impl Into<String>, bytes: usize) -> Self {
        Self { preview: preview.into(), bytes, confirmed: false }
    }

    /// The person clicked Send on this one.
    pub fn confirmed(mut self) -> Self {
        self.confirmed = true;
        self
    }
}

/// Where "now" and "today" come from.
#[derive(Clone)]
pub struct Clock {
    /// Seconds since 1970 (UTC).
    pub now: Arc<dyn Fn() -> u64 + Send + Sync>,
    /// Seconds east of UTC, for where the day changes.
    pub utc_offset: Arc<dyn Fn() -> i64 + Send + Sync>,
}

impl Default for Clock {
    fn default() -> Self {
        Self {
            now: Arc::new(|| SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())),
            utc_offset: Arc::new(|| 0),
        }
    }
}

impl Clock {
    fn today(&self) -> u64 {
        ((self.now)() as i64 + (self.utc_offset)()).div_euclid(86_400).max(0) as u64
    }
}

struct Shared {
    keys: KeyProvider,
    clock: Clock,
    base: String,
    timeout: Duration,
    backoff: Vec<Duration>,
    policy: Mutex<Settings>,
    session: Mutex<BTreeSet<Feature>>,
    ledger: Mutex<Ledger>,
}

/// The gate. Cheap to clone; clones are the same gate.
#[derive(Clone)]
pub struct AiGate {
    shared: Arc<Shared>,
}

impl std::fmt::Debug for AiGate {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiGate").field("keys", &self.shared.keys).finish_non_exhaustive()
    }
}

impl AiGate {
    /// A gate that keeps its count and log in `dir` and finds its key
    /// through `keys`. **Nothing is read here**: not the key, not the files.
    pub fn new(dir: Option<PathBuf>, keys: KeyProvider) -> Self {
        Self {
            shared: Arc::new(Shared {
                keys,
                clock: Clock::default(),
                base: ENDPOINT.to_owned(),
                timeout: Duration::from_secs(30),
                backoff: vec![Duration::from_secs(2), Duration::from_secs(6)],
                policy: Mutex::new(Settings::default()),
                session: Mutex::new(BTreeSet::new()),
                ledger: Mutex::new(Ledger::new(dir.as_deref())),
            }),
        }
    }

    fn rebuild(self, change: impl FnOnce(&mut Shared)) -> Self {
        // Only before the gate is shared: it is meant for set-up and tests.
        let mut shared = Arc::try_unwrap(self.shared).unwrap_or_else(|_| panic!("a gate is configured before it is cloned"));
        change(&mut shared);
        Self { shared: Arc::new(shared) }
    }

    /// Use another clock (the app passes the local time zone).
    pub fn with_clock(self, clock: Clock) -> Self {
        self.rebuild(|s| s.clock = clock)
    }

    /// Talk to `base` instead of Google, with these waits. For tests.
    #[doc(hidden)]
    pub fn with_endpoint(self, base: &str, timeout: Duration, backoff: Vec<Duration>) -> Self {
        self.rebuild(|s| {
            s.base = base.to_owned();
            s.timeout = timeout;
            s.backoff = backoff;
        })
    }

    /// The preferences as they are now. The app hands them over when they
    /// change; every call is judged by the latest.
    pub fn set_policy(&self, policy: &Settings) {
        if let Ok(mut p) = self.shared.policy.lock() {
            *p = policy.clone();
        }
    }

    pub fn policy(&self) -> Settings {
        self.shared.policy.lock().map(|p| p.clone()).unwrap_or_default()
    }

    pub fn keys(&self) -> &KeyProvider {
        &self.shared.keys
    }

    /// Skip the per-send confirmation of `feature` until the app quits (the
    /// person ticked "for this session"), or take that back.
    pub fn remember_for_session(&self, feature: Feature, on: bool) {
        if let Ok(mut s) = self.shared.session.lock() {
            if on {
                s.insert(feature);
            } else {
                s.remove(&feature);
            }
        }
    }

    pub fn remembered(&self, feature: Feature) -> bool {
        self.shared.session.lock().is_ok_and(|s| s.contains(&feature))
    }

    /// Today's requests and the cap.
    pub fn usage(&self) -> Usage {
        let cap = self.policy().daily_cap;
        let today = self.shared.clock.today();
        let count = self.shared.ledger.lock().map_or(0, |mut l| l.count(today));
        Usage { count, cap }
    }

    /// The audit log, oldest first.
    pub fn audit_log(&self) -> Vec<Entry> {
        self.shared.ledger.lock().map(|mut l| l.entries()).unwrap_or_default()
    }

    pub fn clear_audit_log(&self) {
        if let Ok(mut l) = self.shared.ledger.lock() {
            l.clear_log();
        }
    }

    /// Whether `feature` could be called right now, without calling it:
    /// the checks that need no key. For greying a button.
    pub fn allowed(&self, feature: Feature) -> Result<(), AiError> {
        self.check(feature, None)
    }

    fn check(&self, feature: Feature, payload: Option<&Payload>) -> Result<(), AiError> {
        let policy = self.policy();
        if !policy.online {
            return Err(AiError::OnlineAiOff);
        }
        if !policy.consented(feature) {
            return Err(AiError::ConsentRequired(feature));
        }
        if let Some(payload) = payload {
            if payload.preview.trim().is_empty() || payload.bytes == 0 {
                return Err(AiError::NothingToSend);
            }
            if feature.per_send() && !payload.confirmed && !self.remembered(feature) {
                return Err(AiError::ConsentRequired(feature));
            }
        }
        let usage = self.usage();
        if usage.count >= usage.cap {
            return Err(AiError::LimitReached { cap: usage.cap });
        }
        Ok(())
    }

    /// Make one online call for `feature`, if the rules allow it.
    ///
    /// `payload` is what the person was shown; `call` is handed the client
    /// and makes the request(s) — one `generate` — and is run on *this*
    /// thread, so call `run` from a worker. A call counts once against the
    /// cap however many retries Google's 429 or 503 cost.
    ///
    /// ```ignore
    /// let answer = gate.run(Feature::PartSentence, &Payload::new(query, query.len()), |gemini| {
    ///     litor_ai::parts::rephrase(gemini, query, &hints)
    /// })?;
    /// ```
    pub fn run<T>(&self, feature: Feature, payload: &Payload, call: impl FnOnce(&Gemini) -> Result<T, AiError>) -> Result<T, AiError> {
        self.check(feature, Some(payload))?;
        // Only now is the key looked for, and the keychain, if it comes to
        // that, asked.
        let key = match self.shared.keys.resolve() {
            Ok(Some(found)) => found.key,
            Ok(None) => return Err(AiError::NoKey),
            Err(_) => return Err(AiError::Keychain),
        };
        let today = self.shared.clock.today();
        let policy = self.policy();
        // The last look at the cap and the count are one step, so two calls
        // at once cannot both take the day's last request.
        let spent = self.shared.ledger.lock().is_ok_and(|mut l| {
            let room = l.count(today) < policy.daily_cap;
            if room {
                l.spend(today);
            }
            room
        });
        if !spent {
            return Err(AiError::LimitReached { cap: policy.daily_cap });
        }
        let gemini = Gemini::with_endpoint(key, policy.model_id(), &self.shared.base, self.shared.timeout, self.shared.backoff.clone());
        let result = call(&gemini);
        let outcome = match &result {
            Ok(_) => "ok".to_owned(),
            Err(e) => e.kind().to_owned(),
        };
        if let Ok(mut l) = self.shared.ledger.lock() {
            l.record(Entry { at: (self.shared.clock.now)(), feature: feature.key().to_owned(), bytes: payload.bytes as u64, outcome });
        }
        result
    }
}
