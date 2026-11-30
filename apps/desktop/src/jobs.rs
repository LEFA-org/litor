//! Work that runs beside the UI thread, and the rules for its result.
//!
//! The part library has been read on a thread since the first release
//! (`LitorApp::with_render_state`); opening a project, reading a model to
//! import and the collision check followed, because on a large model each
//! of them held the window still for long enough to look like a hang.
//!
//! **A result is only ever offered, never applied by the worker.** The
//! worker owns copies of what it reads and hands back a value; the UI thread
//! takes it on a frame of its choosing, or drops it. So:
//!
//! - **Cancel** sets a flag the worker checks between its stages and drops
//!   the receiver. Whatever the worker finishes after that goes nowhere, and
//!   what it held — the copy of the model, the scratch workspace, the file's
//!   bytes — is dropped with its closure when it returns. Nothing the
//!   builder has open was touched, because nothing the worker had was theirs.
//! - **A stale result** — worked out for a revision of the model that has
//!   since changed — is dropped by [`Keyed`] rather than shown as if it
//!   described the model now.
//!
//! A worker cannot be stopped in the middle of a call it does not know about
//! (`litor_io::read` reads a file in one go), so cancelling is prompt between
//! stages and otherwise means the work runs out unseen. Worker panics do not
//! take the app down: the channel closes and the job reads as [`Poll::Gone`].

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What a worker is handed: whether to stop, and where to say what it is
/// doing.
#[derive(Clone)]
pub struct Ticket {
    cancelled: Arc<AtomicBool>,
    stage: Arc<Mutex<&'static str>>,
    /// How far through its stage, for a worker that can count: done and
    /// out of how many. A total of zero is "cannot say".
    progress: Arc<[AtomicU64; 2]>,
}

/// Returned by [`Ticket::check`] once the job has been cancelled; `?` it out
/// of the worker.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cancelled;

impl Ticket {
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    /// `Err` once cancelled: the place between two stages to give up.
    pub fn check(&self) -> Result<(), Cancelled> {
        if self.cancelled() { Err(Cancelled) } else { Ok(()) }
    }

    /// Say what the worker is doing now. English source text; the UI
    /// translates it when it shows it.
    pub fn stage(&self, what: &'static str) {
        if let Ok(mut stage) = self.stage.lock() {
            *stage = what;
        }
        self.progress(0, 0);
    }

    /// Say how far through the stage the worker is: `done` of `total` — of
    /// bytes, of files. A new [`Ticket::stage`] starts it over.
    pub fn progress(&self, done: u64, total: u64) {
        self.progress[1].store(total, Ordering::Relaxed);
        self.progress[0].store(done, Ordering::Relaxed);
    }
}

#[cfg(test)]
impl Ticket {
    /// A ticket with no job behind it, for calling a worker's half
    /// directly and stopping it exactly where a test wants.
    pub fn detached() -> Self {
        Self {
            cancelled: Arc::new(AtomicBool::new(false)),
            stage: Arc::new(Mutex::new("")),
            progress: Arc::new([AtomicU64::new(0), AtomicU64::new(0)]),
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    /// What the worker last said it was doing.
    pub fn said(&self) -> &'static str {
        self.stage.lock().map_or("", |s| *s)
    }
}

/// What a job has come to.
#[derive(Debug, PartialEq, Eq)]
pub enum Poll<T> {
    Running,
    Done(T),
    /// Cancelled, or the worker gave up or panicked: no result is coming.
    Gone,
}

/// A piece of work on its own thread.
pub struct Job<T> {
    rx: Option<Receiver<T>>,
    ticket: Ticket,
    started: Instant,
}

/// Start `work` on a thread of its own, named `name` (it shows in a crash
/// log). `work` returns `None` when it gives up, `Some` with its result.
pub fn spawn<T: Send + 'static>(
    name: &str,
    work: impl FnOnce(&Ticket) -> Option<T> + Send + 'static,
) -> Job<T> {
    let (tx, rx) = mpsc::channel();
    let ticket = Ticket {
        cancelled: Arc::new(AtomicBool::new(false)),
        stage: Arc::new(Mutex::new("")),
        progress: Arc::new([AtomicU64::new(0), AtomicU64::new(0)]),
    };
    let theirs = ticket.clone();
    let spawned = std::thread::Builder::new().name(format!("litor-{name}")).spawn(move || {
        // `work` is consumed by the call, so what it captured is dropped by
        // the time the result is sent: a cancelled job's copies are gone
        // as soon as it returns.
        if let Some(result) = work(&theirs)
            && !theirs.cancelled()
        {
            let _ = tx.send(result);
        }
    });
    // No thread to be had: the job is simply gone.
    Job { rx: spawned.is_ok().then_some(rx), ticket, started: Instant::now() }
}

impl<T> Job<T> {
    /// What has happened, without waiting.
    pub fn poll(&mut self) -> Poll<T> {
        let Some(rx) = &self.rx else { return Poll::Gone };
        match rx.try_recv() {
            Ok(result) => {
                self.rx = None;
                Poll::Done(result)
            }
            Err(TryRecvError::Empty) => Poll::Running,
            Err(TryRecvError::Disconnected) => {
                self.rx = None;
                Poll::Gone
            }
        }
    }

    /// Wait for it. For the headless captures and the tests, which have no
    /// frames to wait across.
    pub fn wait(mut self) -> Option<T> {
        self.rx.take()?.recv().ok()
    }

    /// Ask the worker to stop and stop listening for it.
    pub fn cancel(&mut self) {
        self.ticket.cancelled.store(true, Ordering::Relaxed);
        self.rx = None;
    }

    pub fn is_running(&self) -> bool {
        self.rx.is_some()
    }

    /// What the worker last said it was doing.
    pub fn stage(&self) -> &'static str {
        self.ticket.stage.lock().map_or("", |s| *s)
    }

    pub fn elapsed(&self) -> Duration {
        self.started.elapsed()
    }

    /// How far through its stage the worker last said it was: done, of
    /// how many. `None` when it has not said.
    pub fn progress(&self) -> Option<(u64, u64)> {
        let total = self.ticket.progress[1].load(Ordering::Relaxed);
        (total > 0).then(|| (self.ticket.progress[0].load(Ordering::Relaxed).min(total), total))
    }
}

impl<T> Drop for Job<T> {
    /// A job nobody holds is a job nobody wants.
    fn drop(&mut self) {
        self.ticket.cancelled.store(true, Ordering::Relaxed);
    }
}

/// One background result that describes one state of something — the model
/// at a revision — and is worth nothing for any other.
pub struct Keyed<K, T> {
    running: Option<(K, Job<T>)>,
}

impl<K, T> Default for Keyed<K, T> {
    fn default() -> Self {
        Self { running: None }
    }
}

impl<K: PartialEq, T> Keyed<K, T> {
    /// Whether work for `key` is under way.
    pub fn is_running_for(&self, key: &K) -> bool {
        self.running.as_ref().is_some_and(|(at, job)| at == key && job.is_running())
    }

    pub fn is_running(&self) -> bool {
        self.running.as_ref().is_some_and(|(_, job)| job.is_running())
    }

    /// Start `job` for `key`, cancelling whatever was running for another.
    pub fn start(&mut self, key: K, job: Job<T>) {
        self.cancel();
        self.running = Some((key, job));
    }

    /// The result, if it has arrived and is for `current`. Work for any
    /// other key is cancelled and its result dropped, arrived or not: the
    /// thing it described is not there any more.
    pub fn poll(&mut self, current: &K) -> Option<(T, Duration)> {
        let (key, job) = self.running.as_mut()?;
        if key != current {
            self.cancel();
            return None;
        }
        match job.poll() {
            Poll::Running => None,
            Poll::Gone => {
                self.running = None;
                None
            }
            Poll::Done(result) => {
                let took = job.elapsed();
                self.running = None;
                Some((result, took))
            }
        }
    }

    /// Wait for the result for `current`, for the headless captures.
    pub fn wait(&mut self, current: &K) -> Option<T> {
        match self.running.take() {
            Some((key, job)) if &key == current => job.wait(),
            _ => None,
        }
    }

    pub fn cancel(&mut self) {
        if let Some((_, mut job)) = self.running.take() {
            job.cancel();
        }
    }

    /// What the running job last said it was doing.
    pub fn stage(&self) -> Option<&'static str> {
        self.running.as_ref().filter(|(_, job)| job.is_running()).map(|(_, job)| job.stage())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Barrier;

    /// Poll until the job is no longer running.
    fn settle<T>(job: &mut Job<T>) -> Poll<T> {
        let until = Instant::now() + Duration::from_secs(10);
        loop {
            match job.poll() {
                Poll::Running if Instant::now() < until => std::thread::sleep(Duration::from_millis(2)),
                other => return other,
            }
        }
    }

    #[test]
    fn a_result_arrives_with_the_stage_it_reached() {
        let mut job = spawn("test", |ticket| {
            ticket.stage("Reading the file");
            Some(41 + 1)
        });
        assert_eq!(settle(&mut job), Poll::Done(42));
        assert_eq!(job.stage(), "Reading the file");
        assert!(!job.is_running());
    }

    #[test]
    fn progress_is_said_within_a_stage_and_starts_over_with_the_next() {
        let gate = Arc::new(Barrier::new(2));
        let in_worker = gate.clone();
        let mut job = spawn("test", move |ticket| {
            ticket.stage("Downloading");
            ticket.progress(30, 120);
            in_worker.wait();
            in_worker.wait();
            ticket.stage("Unpacking");
            Some(())
        });
        gate.wait();
        assert_eq!(job.progress(), Some((30, 120)));
        gate.wait();
        assert_eq!(settle(&mut job), Poll::Done(()));
        assert_eq!(job.progress(), None, "a new stage has said nothing yet");
    }

    #[test]
    fn a_cancelled_job_leaves_the_document_untouched_and_lets_go_of_its_copies() {
        // The document as the builder has it, and the job that would replace
        // it: a copy of a model the worker holds, and a gate that keeps it
        // inside its first stage until the test has pressed Cancel.
        let document = vec!["brick", "plate"];
        let scratch = Arc::new(vec!["what the worker read"; 1000]);
        let gate = Arc::new(Barrier::new(2));
        let (held, in_worker) = (scratch.clone(), gate.clone());
        let mut job = spawn("test", move |ticket| {
            in_worker.wait();
            ticket.check().ok()?;
            Some(held.iter().map(|s| s.to_string()).collect::<Vec<_>>())
        });
        job.cancel();
        gate.wait();
        assert_eq!(settle(&mut job), Poll::Gone, "nothing arrives after Cancel");
        // A result that never arrives is a result never applied.
        assert_eq!(document, ["brick", "plate"]);
        // And the worker's copy is let go of once it returns.
        let until = Instant::now() + Duration::from_secs(10);
        while Arc::strong_count(&scratch) > 1 && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(Arc::strong_count(&scratch), 1, "the worker still holds its copy");
    }

    #[test]
    fn work_finished_after_cancel_is_not_delivered() {
        // A worker that never checks — one call it cannot leave — still
        // cannot deliver once cancelled.
        let gate = Arc::new(Barrier::new(2));
        let in_worker = gate.clone();
        let mut job = spawn("test", move |_| {
            in_worker.wait();
            Some("finished anyway")
        });
        job.cancel();
        gate.wait();
        assert_eq!(settle(&mut job), Poll::Gone);
    }

    #[test]
    fn a_result_for_an_old_revision_is_dropped() {
        let mut checks: Keyed<u64, &str> = Keyed::default();
        let gate = Arc::new(Barrier::new(2));
        let in_worker = gate.clone();
        checks.start(
            7,
            spawn("test", move |_| {
                in_worker.wait();
                Some("collisions at rev 7")
            }),
        );
        assert!(checks.is_running_for(&7));
        assert!(!checks.is_running_for(&8));
        gate.wait();
        // Let the result reach the channel before the model moves on.
        std::thread::sleep(Duration::from_millis(50));
        // The model is at revision 8 now: rev 7's result is not shown.
        assert_eq!(checks.poll(&8), None);
        assert!(!checks.is_running(), "and the stale work is forgotten");
        assert_eq!(checks.poll(&7), None, "for good");

        // Work for the revision it is still at does arrive.
        checks.start(8, spawn("test", |_| Some("collisions at rev 8")));
        let until = Instant::now() + Duration::from_secs(10);
        let mut got = None;
        while got.is_none() && Instant::now() < until {
            got = checks.poll(&8).map(|(r, _)| r);
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(got, Some("collisions at rev 8"));
    }

    #[test]
    fn starting_new_work_cancels_the_old() {
        let mut checks: Keyed<u64, u64> = Keyed::default();
        let gate = Arc::new(Barrier::new(2));
        let in_worker = gate.clone();
        let first = spawn("test", move |ticket: &Ticket| {
            in_worker.wait();
            ticket.check().ok()?;
            Some(1)
        });
        let flag = first.ticket.clone();
        checks.start(1, first);
        checks.start(2, spawn("test", |_| Some(2)));
        assert!(flag.cancelled(), "the first was told to stop");
        gate.wait();
        assert_eq!(checks.wait(&2), Some(2));
    }

    #[test]
    fn a_worker_that_panics_is_gone_not_fatal() {
        let mut job: Job<u8> = spawn("test", |_| panic!("the worker fell over"));
        assert_eq!(settle(&mut job), Poll::Gone);
    }
}
