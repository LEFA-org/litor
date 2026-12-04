//! `litor://` addresses, as the Mac hands them over.
//!
//! macOS opens a URL of a registered scheme in the app that declared it
//! (`CFBundleURLTypes` in `Info.plist`, which `scripts/install-local.sh`
//! writes), whether Litor is running or not, by sending it a **GetURL Apple
//! Event**: class `GURL`, id `GURL`, the address as the direct object
//! (`----`). Neither winit nor eframe passes it on, so this registers a
//! handler of its own with the shared `NSAppleEventManager` and forwards the
//! text to the process's inbox (`crate::links`), which the app reads each
//! frame. Nothing is read or decided here.
//!
//! **When the handler is set matters.** For a launch by URL the event is
//! delivered as the app finishes launching, before its first frame, and
//! AppKit sets handlers of its own around then. [`install`] therefore
//! registers at once (before the event loop starts) *and* again when
//! `NSApplicationWillFinishLaunchingNotification` is posted, which is when
//! Electron and Qt set theirs; whichever was last is the one that stands. An
//! event that arrives early waits in the inbox for the first frame.
//!
//! The unsafe is small: two `msg_send!`s whose argument types are the C
//! types the Apple Event API documents (`AEEventClass`, `AEEventID` and
//! `AEKeyword` are `UInt32`), and one read of a notification that exists.
//! `objc2-core-services`, which would type them, is not pulled in for that.

use std::cell::RefCell;

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::NSApplicationWillFinishLaunchingNotification;
use objc2_foundation::{NSAppleEventDescriptor, NSAppleEventManager, NSNotification, NSNotificationCenter, NSObject, NSObjectProtocol};

use crate::links::Inbox;

/// `kInternetEventClass`, `'GURL'`.
const INTERNET_EVENT_CLASS: u32 = u32::from_be_bytes(*b"GURL");
/// `kAEGetURL`, `'GURL'`.
const GET_URL: u32 = u32::from_be_bytes(*b"GURL");
/// `keyDirectObject`, `'----'`: where the address is.
const DIRECT_OBJECT: u32 = u32::from_be_bytes(*b"----");

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Target` has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LitorUrlTarget"]
    struct Target;

    impl Target {
        /// The GetURL event: `handleGetURLEvent:withReplyEvent:` by another
        /// name.
        #[unsafe(method(litorGetURL:withReplyEvent:))]
        fn get_url(&self, event: &NSAppleEventDescriptor, _reply: &NSAppleEventDescriptor) {
            received(event);
        }

        /// AppKit is about to finish launching: set the handler again, last.
        #[unsafe(method(litorWillFinishLaunching:))]
        fn will_finish_launching(&self, _notification: &NSNotification) {
            register(self);
        }
    }

    unsafe impl NSObjectProtocol for Target {}
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's plain `init`.
        unsafe { msg_send![super(this), init] }
    }
}

thread_local! {
    /// Kept alive for the life of the process: the event manager and the
    /// notification centre both hold their targets weakly.
    static TARGET: RefCell<Option<Retained<Target>>> = const { RefCell::new(None) };
}

/// Take `litor://` addresses from the system into [`Inbox::global`]. Call
/// once, on the main thread, before the event loop starts; calling it again
/// does nothing. Off the main thread it does nothing at all.
pub fn install() {
    let Some(mtm) = MainThreadMarker::new() else { return };
    TARGET.with(|slot| {
        if slot.borrow().is_some() {
            return;
        }
        let target = Target::new(mtm);
        register(&target);
        let centre = NSNotificationCenter::defaultCenter();
        // SAFETY: `target` implements the selector, takes one NSNotification,
        // and is kept alive in `TARGET`; the name is AppKit's own constant.
        unsafe {
            centre.addObserver_selector_name_object(&target, sel!(litorWillFinishLaunching:), Some(NSApplicationWillFinishLaunchingNotification), None);
        }
        *slot.borrow_mut() = Some(target);
    });
}

/// Make `target` the GetURL handler.
fn register(target: &Target) {
    let manager = NSAppleEventManager::sharedAppleEventManager();
    // SAFETY: `setEventHandler:andSelector:forEventClass:andEventID:` takes
    // the handler object, a selector it implements (`litorGetURL:withReplyEvent:`,
    // two NSAppleEventDescriptor arguments), and two UInt32 four-character
    // codes. The manager does not retain the handler: `TARGET` does.
    unsafe {
        let _: () = msg_send![
            &*manager,
            setEventHandler: target,
            andSelector: sel!(litorGetURL:withReplyEvent:),
            forEventClass: INTERNET_EVENT_CLASS,
            andEventID: GET_URL,
        ];
    }
}

/// Read the address out of the event and put it in the inbox.
fn received(event: &NSAppleEventDescriptor) {
    // SAFETY: `paramDescriptorForKeyword:` takes an AEKeyword (UInt32) and
    // answers an NSAppleEventDescriptor or nil.
    let descriptor: Option<Retained<NSAppleEventDescriptor>> = unsafe { msg_send![event, paramDescriptorForKeyword: DIRECT_OBJECT] };
    if let Some(text) = descriptor.and_then(|d| d.stringValue()) {
        Inbox::global().push(text.to_string());
    }
}
