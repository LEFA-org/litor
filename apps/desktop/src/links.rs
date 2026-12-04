//! Links the OS hands to Litor (`litor://lefa/open?…`), on their way to the
//! app.
//!
//! The OS delivers an address in different ways: a launch argument (every
//! OS, when the app was not running), an Apple Event (the Mac, running or
//! not: `macos/url.rs`), and — designed here, not built — a second process
//! that finds one already running and hands the address over
//! ([`SingleInstance`]). Every way ends in [`Inbox::push`]; the app reads
//! [`Inbox::take`] at the start of each frame and gives each address to
//! `LitorApp::open_deep_link`, which reads it strictly (`litor_lefa::DeepLink`).
//!
//! Nothing here reads an address: an inbox holds text, and bounds it.

use std::collections::VecDeque;
use std::sync::{Arc, Mutex, OnceLock};

/// The longest text kept; `litor_lefa::deep_link::MAX_LINK_LEN` refuses
/// anything near it anyway.
const MAX_TEXT: usize = 8 * 1024;
/// How many addresses wait at once: a person cannot click faster than the
/// app draws, and a flood is dropped rather than queued.
const MAX_WAITING: usize = 8;

/// Addresses waiting for the app. Cheap to clone: clones share one queue.
#[derive(Clone, Default)]
pub struct Inbox {
    queue: Arc<Mutex<VecDeque<String>>>,
    wake: Arc<Mutex<Option<egui::Context>>>,
}

impl std::fmt::Debug for Inbox {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Inbox").field("waiting", &self.queue.lock().map_or(0, |q| q.len())).finish()
    }
}

impl Inbox {
    /// A queue of its own: what a test hands to one app.
    pub fn new() -> Self {
        Self::default()
    }

    /// The process's queue, which the OS's ways in all fill.
    pub fn global() -> Self {
        static GLOBAL: OnceLock<Inbox> = OnceLock::new();
        GLOBAL.get_or_init(Self::new).clone()
    }

    /// An address arrived, from any thread. The oldest waiting one is
    /// dropped when too many wait. The window is asked to draw, so a link
    /// clicked while Litor sits idle is acted on.
    pub fn push(&self, link: impl Into<String>) {
        let link = link.into();
        if link.len() > MAX_TEXT {
            return;
        }
        if let Ok(mut queue) = self.queue.lock() {
            if queue.len() >= MAX_WAITING {
                queue.pop_front();
            }
            queue.push_back(link);
        }
        if let Ok(wake) = self.wake.lock()
            && let Some(ctx) = wake.as_ref()
        {
            ctx.request_repaint();
        }
    }

    /// Everything that arrived since the last call, oldest first.
    pub fn take(&self) -> Vec<String> {
        self.queue.lock().map_or_else(|_| Vec::new(), |mut q| q.drain(..).collect())
    }

    /// Let a push redraw the window.
    pub fn attach(&self, ctx: &egui::Context) {
        if let Ok(mut wake) = self.wake.lock()
            && wake.is_none()
        {
            *wake = Some(ctx.clone());
        }
    }
}

/// The address a launch carries, if it does: the first argument after the
/// program's name, when it starts with `litor://`. Every OS passes a URL
/// the app was registered for this way when it starts the app for it.
/// Anything else on the command line is not read.
pub fn launch_link(args: impl IntoIterator<Item = String>) -> Option<String> {
    args.into_iter().next().filter(|a| a.get(..8).is_some_and(|p| p.eq_ignore_ascii_case("litor://")))
}

/// What a second launch does when Litor is already running.
///
/// **Designed, not built.** The Mac needs none of it: the system hands a
/// URL to the running app as an Apple Event (`macos/url.rs`). Windows and
/// Linux start a *new process* for each address the registered handler is
/// asked to open, so before they can advertise `open_from_web`
/// (`litor_lefa::deep_link::build_receives_links`) the second process must
/// find the first, give it the address and exit. See
/// `docs/lefa-deep-link.md` for what each OS needs.
pub trait SingleInstance {
    /// Called first thing in `main`, with the launch address if there is
    /// one. [`Claim::Forwarded`] means another Litor has it: exit now.
    fn claim(&self, link: Option<&str>) -> Claim;
}

/// What [`SingleInstance::claim`] found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Claim {
    /// This process is the Litor; carry on.
    Primary,
    /// A running Litor took the address; this process has nothing to do.
    Forwarded,
}

/// No single instance: every launch is its own Litor. What every OS does
/// today, and right for the Mac, where the system does the forwarding.
#[derive(Debug, Clone, Copy, Default)]
pub struct EveryLaunchIsPrimary;

impl SingleInstance for EveryLaunchIsPrimary {
    fn claim(&self, _link: Option<&str>) -> Claim {
        Claim::Primary
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn only_a_first_argument_that_is_a_litor_address_is_a_launch_link() {
        assert_eq!(launch_link(args(&["litor://lefa/open?x=1"])), Some("litor://lefa/open?x=1".into()));
        assert_eq!(launch_link(args(&["LITOR://lefa/open"])), Some("LITOR://lefa/open".into()));
        assert_eq!(launch_link(args(&[])), None);
        assert_eq!(launch_link(args(&["-psn_0_12345", "litor://lefa/open"])), None, "only the first argument is looked at");
        assert_eq!(launch_link(args(&["https://litor://"])), None);
        assert_eq!(launch_link(args(&["/Users/me/Model.litor"])), None);
        assert_eq!(launch_link(args(&["\u{e9}\u{e9}\u{e9}\u{e9}\u{e9}"])), None, "not a char boundary, not a panic");
    }

    #[test]
    fn the_inbox_hands_over_what_arrived_in_order_and_bounds_a_flood() {
        let inbox = Inbox::new();
        inbox.push("a");
        inbox.push("b");
        assert_eq!(inbox.take(), ["a", "b"]);
        assert!(inbox.take().is_empty());
        for n in 0..20 {
            inbox.push(format!("link {n}"));
        }
        let got = inbox.take();
        assert_eq!(got.len(), MAX_WAITING);
        assert_eq!(got.last().map(String::as_str), Some("link 19"), "the newest are kept");
        inbox.push("x".repeat(MAX_TEXT + 1));
        assert!(inbox.take().is_empty(), "text that long is not an address");
    }

    #[test]
    fn clones_share_one_queue_and_the_global_one_is_shared() {
        let a = Inbox::new();
        let b = a.clone();
        a.push("one");
        assert_eq!(b.take(), ["one"]);
        Inbox::global().push("g");
        assert_eq!(Inbox::global().take(), ["g"]);
    }

    #[test]
    fn without_a_single_instance_every_launch_is_the_litor() {
        assert_eq!(EveryLaunchIsPrimary.claim(Some("litor://lefa/open")), Claim::Primary);
    }
}
