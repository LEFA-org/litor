//! Calling the client without stopping the frame.
//!
//! Every [`crate::Client`] method blocks. egui draws a frame and returns, so
//! UI code runs a call as a [`Job`] on its own thread and asks each frame
//! whether it is done, the way the app already loads the LDraw library (a
//! thread, an `mpsc` channel, `try_recv` in `update`):
//!
//! ```no_run
//! # use litor_lefa::{Client, Jobs, Job, Me};
//! # struct App { jobs: Jobs, me: Option<Job<Me>>, client: Client }
//! # impl App { fn frame(&mut self) {
//! // Once, when the button is pressed:
//! let client = self.client.clone();
//! self.me = Some(self.jobs.run(move |_| client.me()));
//!
//! // Every frame:
//! if let Some(job) = &mut self.me {
//!     if let Some(result) = job.poll() {
//!         self.me = None;
//!         match result {
//!             Ok(me) => { /* show me.user.display_name */ }
//!             Err(e) => { /* e.message() */ }
//!         }
//!     }
//! }
//! # }}
//! ```
//!
//! Give [`Jobs::with_waker`] `ctx.request_repaint()` (an `egui::Context` is
//! cheap to clone and `Send`), and a frame is drawn as soon as a job finishes
//! rather than at the next mouse move. While an upload runs, ask for a repaint
//! every so often (`ctx.request_repaint_after`) to move its progress bar.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc;

use crate::LefaError;

/// How far an upload is, shared between the worker and the UI. Clones share
/// the same counters.
#[derive(Debug, Clone, Default)]
pub struct Progress {
    inner: Arc<Counters>,
}

#[derive(Debug, Default)]
struct Counters {
    sent: AtomicU64,
    total: AtomicU64,
    cancelled: AtomicBool,
}

impl Progress {
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes of the request body written so far.
    pub fn sent(&self) -> u64 {
        self.inner.sent.load(Ordering::Relaxed)
    }

    /// The request body's size; 0 until the request starts.
    pub fn total(&self) -> u64 {
        self.inner.total.load(Ordering::Relaxed)
    }

    /// `sent / total`, from 0 to 1, once there is a total.
    pub fn fraction(&self) -> Option<f32> {
        let total = self.total();
        (total > 0).then(|| (self.sent() as f64 / total as f64).clamp(0.0, 1.0) as f32)
    }

    /// Ask the request to stop. An upload stops between chunks and its job
    /// ends in [`LefaError::Cancelled`]; a call already waiting for its answer
    /// finishes, and the answer is thrown away.
    pub fn cancel(&self) {
        self.inner.cancelled.store(true, Ordering::Relaxed);
    }

    pub fn is_cancelled(&self) -> bool {
        self.inner.cancelled.load(Ordering::Relaxed)
    }

    pub(crate) fn start(&self, total: u64) {
        self.inner.sent.store(0, Ordering::Relaxed);
        self.inner.total.store(total, Ordering::Relaxed);
    }

    pub(crate) fn add(&self, n: u64) {
        self.inner.sent.fetch_add(n, Ordering::Relaxed);
    }
}

/// Starts jobs, and tells the UI when one finishes.
#[derive(Clone, Default)]
pub struct Jobs {
    waker: Option<Arc<dyn Fn() + Send + Sync>>,
}

impl std::fmt::Debug for Jobs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Jobs").field("waker", &self.waker.is_some()).finish()
    }
}

impl Jobs {
    /// Jobs that finish silently: the UI notices at its next frame.
    pub fn new() -> Self {
        Self { waker: None }
    }

    /// Jobs that call `wake` when they finish: `move || ctx.request_repaint()`.
    pub fn with_waker(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self { waker: Some(Arc::new(wake)) }
    }

    /// Run `work` on a thread of its own. It is handed the job's
    /// [`Progress`], to pass to an upload.
    pub fn run<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Progress) -> Result<T, LefaError> + Send + 'static,
    ) -> Job<T> {
        let (send, receive) = mpsc::channel();
        let progress = Progress::new();
        let theirs = progress.clone();
        let waker = self.waker.clone();
        let spawned = std::thread::Builder::new().name("lefa".into()).spawn(move || {
            let result = work(&theirs);
            let result = if theirs.is_cancelled() && result.is_ok() { Err(LefaError::Cancelled) } else { result };
            let _ = send.send(result);
            if let Some(wake) = waker {
                wake();
            }
        });
        let state = match spawned {
            Ok(_) => State::Running(receive),
            Err(e) => State::Done(Some(Err(LefaError::Invalid { message: format!("no thread for the job: {e}") }))),
        };
        Job { state, progress }
    }
}

/// One call running in the background.
#[derive(Debug)]
pub struct Job<T> {
    state: State<T>,
    progress: Progress,
}

#[derive(Debug)]
enum State<T> {
    Running(mpsc::Receiver<Result<T, LefaError>>),
    Done(Option<Result<T, LefaError>>),
}

impl<T> Job<T> {
    /// The result, the first time it is asked for after the job finished;
    /// `None` while it runs and after the result has been taken.
    ///
    /// A job whose thread panicked ends in [`LefaError::Invalid`].
    pub fn poll(&mut self) -> Option<Result<T, LefaError>> {
        match &mut self.state {
            State::Running(receive) => match receive.try_recv() {
                Ok(result) => {
                    self.state = State::Done(None);
                    Some(result)
                }
                Err(mpsc::TryRecvError::Empty) => None,
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.state = State::Done(None);
                    Some(Err(panicked()))
                }
            },
            State::Done(result) => result.take(),
        }
    }

    /// Still running, or finished with its result not yet taken by
    /// [`Job::poll`]: true until `poll` has answered.
    pub fn is_running(&self) -> bool {
        matches!(self.state, State::Running(_))
    }

    pub fn progress(&self) -> &Progress {
        &self.progress
    }

    /// See [`Progress::cancel`].
    pub fn cancel(&self) {
        self.progress.cancel();
    }

    /// Block until the job is done. For tests, examples and tools; never on
    /// the UI thread.
    pub fn wait(mut self) -> Result<T, LefaError> {
        match std::mem::replace(&mut self.state, State::Done(None)) {
            State::Running(receive) => receive.recv().unwrap_or_else(|_| Err(panicked())),
            State::Done(result) => result.unwrap_or_else(|| Err(LefaError::Invalid { message: "the result was already taken".into() })),
        }
    }
}

fn panicked() -> LefaError {
    LefaError::Invalid { message: "the background job stopped without an answer".into() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn until<T>(job: &mut Job<T>) -> Result<T, LefaError> {
        let start = Instant::now();
        loop {
            if let Some(r) = job.poll() {
                return r;
            }
            assert!(start.elapsed() < Duration::from_secs(5), "the job never finished");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn a_job_answers_once() {
        let mut job = Jobs::new().run(|_| Ok(7));
        assert_eq!(until(&mut job), Ok(7));
        assert!(!job.is_running());
        assert_eq!(job.poll(), None, "taken");
    }

    #[test]
    fn a_job_that_waits_says_it_is_running() {
        let (go, wait) = mpsc::channel::<()>();
        let mut job = Jobs::new().run(move |_| {
            let _ = wait.recv();
            Ok("done")
        });
        assert!(job.is_running());
        assert_eq!(job.poll(), None);
        go.send(()).unwrap();
        assert_eq!(until(&mut job), Ok("done"));
    }

    #[test]
    fn the_waker_is_called_when_a_job_finishes() {
        let woken = Arc::new(AtomicU64::new(0));
        let w = woken.clone();
        let jobs = Jobs::with_waker(move || {
            w.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(jobs.run(|_| Ok(())).wait(), Ok(()));
        let start = Instant::now();
        while woken.load(Ordering::SeqCst) == 0 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(woken.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_panic_is_an_answer_too() {
        let mut job: Job<()> = Jobs::new().run(|_| panic!("boom"));
        assert!(matches!(until(&mut job), Err(LefaError::Invalid { .. })));
    }

    #[test]
    fn progress_is_shared_with_the_worker() {
        let (go, wait) = mpsc::channel::<()>();
        let job = Jobs::new().run(move |p| {
            p.start(200);
            p.add(50);
            let _ = wait.recv();
            Ok(())
        });
        let start = Instant::now();
        while job.progress().sent() < 50 && start.elapsed() < Duration::from_secs(5) {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(job.progress().fraction(), Some(0.25));
        job.cancel();
        go.send(()).unwrap();
        assert_eq!(job.wait(), Err(LefaError::Cancelled), "a cancelled job does not report success");
    }
}
