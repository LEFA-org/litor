//! The window's traffic lights, set into Litor's own top bar.
//!
//! The system title bar is hidden and the app draws a 56 px bar of its own
//! over the window's top edge (`main.rs`). AppKit still draws the close,
//! minimise and zoom buttons where a 28 px title bar would put them, so
//! they sat high and to the left of everything else in the bar. Neither
//! egui nor winit can move them, so this does what Electron's
//! `trafficLightPosition` does: it makes the title bar's container view as
//! tall as the buttons need to sit centred, and lines the buttons up from
//! the left inset.
//!
//! AppKit lays the buttons out again when the window resizes or leaves
//! full screen, so [`place_traffic_lights`] runs every frame. It writes
//! only when a frame differs, so a settled window costs a few reads.

pub mod menu;
pub mod url;

use objc2_app_kit::{NSView, NSWindowButton, NSWindowStyleMask};
use objc2_foundation::{NSPoint, NSRect};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

/// Centre the traffic lights on `centre_y` points from the window's top,
/// the first one's left edge `inset_x` points from its left.
///
/// Returns where the last button ends, in points from the window's left
/// edge, so the bar can start its own marks just after it whatever size
/// and spacing this macOS gives the buttons. `None` off macOS's own windows
/// (headless runs, tests) and in full screen, where the system shows the
/// buttons in its own bar and nothing is moved.
pub fn place_traffic_lights(window: &impl HasWindowHandle, inset_x: f64, centre_y: f64) -> Option<f64> {
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(appkit) = handle.as_raw() else { return None };
    // SAFETY: an AppKit window handle's `ns_view` is the live content view,
    // and eframe calls the app on the main thread, where AppKit wants it.
    let view: &NSView = unsafe { appkit.ns_view.cast().as_ref() };
    let window = view.window()?;
    if window.styleMask().contains(NSWindowStyleMask::FullScreen) {
        return None;
    }
    let buttons = [NSWindowButton::CloseButton, NSWindowButton::MiniaturizeButton, NSWindowButton::ZoomButton]
        .map(|kind| window.standardWindowButton(kind));
    let [Some(close), Some(minimise), Some(zoom)] = buttons else { return None };
    // The buttons sit in the title bar view, inside its container: the
    // container's height is what sets how far down they are.
    // SAFETY: plain view-hierarchy reads on the main thread.
    let container = unsafe { close.superview().and_then(|bar| bar.superview()) }?;

    let button_height = close.frame().size.height;
    let height = (centre_y + button_height / 2.0).round();
    let mut frame = container.frame();
    let want = NSRect::new(NSPoint::new(frame.origin.x, window.frame().size.height - height), objc2_foundation::NSSize::new(frame.size.width, height));
    if (frame.size.height - want.size.height).abs() > 0.5 || (frame.origin.y - want.origin.y).abs() > 0.5 {
        frame = want;
        container.setFrame(frame);
    }

    // Keep the system's own spacing between the three. AppKit holds the
    // buttons a fixed distance off the bar's bottom edge, so set their height
    // too: the bar's coordinates run up from the bottom, so a button centred
    // `centre_y` down from the top sits at `height - centre_y - h / 2`.
    let step = minimise.frame().origin.x - close.frame().origin.x;
    let y = (height - centre_y - button_height / 2.0).max(0.0);
    for (i, button) in [&close, &minimise, &zoom].into_iter().enumerate() {
        let at = button.frame().origin;
        let x = inset_x + i as f64 * step;
        if (at.x - x).abs() > 0.5 || (at.y - y).abs() > 0.5 {
            button.setFrameOrigin(NSPoint::new(x, y));
        }
    }
    let last = zoom.frame();
    Some(last.origin.x + last.size.width)
}

/// How much memory this Mac has, in bytes. On Apple silicon the GPU draws
/// from the same memory, so it is what a render's budget comes out of.
pub fn physical_memory() -> u64 {
    objc2_foundation::NSProcessInfo::processInfo().physicalMemory()
}
