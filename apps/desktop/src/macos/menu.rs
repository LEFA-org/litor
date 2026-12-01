//! The Mac's menu bar, built from the top bar's menus (`app::menu`).
//!
//! Hand-rolled on objc2-app-kit rather than through `muda`: what this needs
//! that a menu crate does not offer is control over what happens to a key
//! the menu matches (below), and the rest is a few dozen `NSMenuItem`s on
//! the objc2 0.6 / objc2-app-kit 0.3 already in the tree.
//!
//! **A key the menu matches still goes to egui.** AppKit offers every
//! keystroke to the main menu before the window sees it, and a key
//! equivalent the menu takes never reaches winit, so it never reaches egui:
//! Cmd+C in a text field would copy parts instead of text, and a command
//! the menu ran and egui also ran would run twice. So when one of Litor's
//! own rows fires *from a key*, it does not run its action: it hands the
//! key event on to the key window, which delivers it to winit's view as if
//! there were no menu bar. egui then does what it always did with it — a
//! focused text field edits, otherwise `LitorApp::run_shortcuts` runs the
//! command once, with its rules for typing. The menu only decides that the
//! key goes on, never which command it is, so a key AppKit matches a little
//! differently from egui cannot run the wrong thing.
//!
//! One exception: egui-winit turns Cmd+X, Cmd+C and Cmd+V into clipboard
//! events with no key event, so `run_shortcuts` never sees them, and Cmd+V
//! with no text on the clipboard makes no event at all. With no text field
//! focused, a row on one of those keys runs its command here instead of
//! passing the key on; with one focused, the key goes on and the text field
//! cuts, copies or pastes.
//!
//! A row fired by a *click* is queued and run by `LitorApp::perform` at the
//! start of the next frame, the path a click in the top bar takes.
//!
//! While a key is being matched every row of Litor's answers that it can be
//! used (`validateMenuItem:`), so a greyed row never swallows a key: Copy
//! with nothing selected still lets a text field copy. Shown, the rows are
//! greyed as the top bar greys them.
//!
//! The application and Window menus are the system's: Cmd+Q (through the
//! unsaved-changes question), Cmd+H, Option+Cmd+H and Cmd+M are taken by the
//! menu, and so is Cmd+, for Settings, which runs the Preferences command.
//!
//! Brought up to date at the end of every frame. When only titles, greying
//! and ticks changed, the items are edited in place, which is safe while a
//! menu is open; when a key or a row changed, the bar is built again.

use std::cell::{Cell, RefCell};
use std::hash::{DefaultHasher, Hash, Hasher};

use objc2::rc::Retained;
use objc2::runtime::Sel;
use objc2::{MainThreadMarker, MainThreadOnly, define_class, msg_send, sel};
use objc2_app_kit::{
    NSApplication, NSControlStateValueOff, NSControlStateValueOn, NSEventModifierFlags, NSEventType, NSMenu,
    NSMenuItem, NSMenuItemValidation,
};
use objc2_foundation::{NSObject, NSObjectProtocol, NSString};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

use crate::app::command::Shortcut;
use crate::app::menu::{Action, Entry, Item, Menu, System, key_equivalent};

define_class!(
    // SAFETY: NSObject has no subclassing requirements, and `Target` has no
    // `Drop`.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "LitorMenuTarget"]
    struct Target;

    impl Target {
        /// Every row of Litor's own is wired here; its tag says which.
        #[unsafe(method(litorMenuItem:))]
        fn picked(&self, sender: &NSMenuItem) {
            picked(self.mtm(), sender.tag());
        }

        /// About Litor: the system's panel, with the notice under the
        /// version.
        #[unsafe(method(litorAbout:))]
        fn about(&self, _sender: &NSMenuItem) {
            about(self.mtm());
        }
    }

    unsafe impl NSObjectProtocol for Target {}

    unsafe impl NSMenuItemValidation for Target {
        #[unsafe(method(validateMenuItem:))]
        fn validate_menu_item(&self, item: &NSMenuItem) -> bool {
            let key = by_key(self.mtm());
            item.tag() == ABOUT || row(item.tag()).is_some_and(|row| (key && row.passes_keys) || row.enabled)
        }
    }
);

impl Target {
    fn new(mtm: MainThreadMarker) -> Retained<Self> {
        let this = Self::alloc(mtm).set_ivars(());
        // SAFETY: NSObject's plain `init`.
        unsafe { msg_send![super(this), init] }
    }
}

/// The tag of About Litor, which is no row of Litor's.
const ABOUT: isize = -1;

/// The standard About panel, with the trademark notice where the panel puts
/// a copyright line.
fn about(mtm: MainThreadMarker) {
    let app = NSApplication::sharedApplication(mtm);
    // `NSAboutPanelOptionCopyright` is the string "Copyright".
    let key = NSString::from_str("Copyright");
    let notice = NSString::from_str(crate::i18n::t(
        "BrickLink and Studio are trademarks of their respective owners. Litor is not affiliated with or endorsed by them.",
    ));
    // SAFETY: `+[NSDictionary dictionaryWithObject:forKey:]` with two
    // NSStrings returns an autoreleased dictionary, and
    // `orderFrontStandardAboutPanelWithOptions:` takes one keyed by
    // NSAboutPanelOptionKey strings.
    unsafe {
        let options: Retained<NSObject> =
            msg_send![objc2::class!(NSDictionary), dictionaryWithObject: &*notice, forKey: &*key];
        let _: () = msg_send![&app, orderFrontStandardAboutPanelWithOptions: &*options];
    }
}

/// What one of Litor's rows does, by tag.
#[derive(Clone, Copy)]
struct Row {
    action: Action,
    enabled: bool,
    /// A row of Litor's own menus, whose key goes on to egui; not the
    /// application menu's Settings and Quit, whose keys the menu runs.
    passes_keys: bool,
    /// Its key is one egui-winit turns into a clipboard event.
    clipboard: bool,
}

struct State {
    target: Retained<Target>,
    ctx: egui::Context,
    rows: Vec<Row>,
    /// Whether a text field had the keyboard at the end of the last frame.
    typing: bool,
    /// Keys, rows and actions: a change means building again.
    shape: u64,
    /// Every item, in [`walk`] order less the ends of menus, with its row's
    /// tag and what it shows.
    items: Vec<(Retained<NSMenuItem>, Option<Retained<NSMenu>>, Option<usize>, Look)>,
}

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
    static PICKED: RefCell<Vec<Action>> = const { RefCell::new(Vec::new()) };
    static FORWARDING: Cell<bool> = const { Cell::new(false) };
}

fn row(tag: isize) -> Option<Row> {
    let tag = usize::try_from(tag).ok()?;
    STATE.with(|state| state.try_borrow().ok()?.as_ref()?.rows.get(tag).copied())
}

/// Whether AppKit is matching a key just now, rather than drawing a menu or
/// answering a click.
fn by_key(mtm: MainThreadMarker) -> bool {
    NSApplication::sharedApplication(mtm).currentEvent().is_some_and(|e| e.r#type() == NSEventType::KeyDown)
}

/// A key egui-winit makes a clipboard event of, with no key event: Cmd+V
/// with Shift too, which is Paste here.
fn is_clipboard_key(shortcut: Shortcut) -> bool {
    shortcut.command
        && !shortcut.alt
        && match shortcut.key {
            egui::Key::X | egui::Key::C => !shortcut.shift,
            egui::Key::V => true,
            _ => false,
        }
}

fn picked(mtm: MainThreadMarker, tag: isize) {
    let Some(row) = row(tag) else { return };
    let app = NSApplication::sharedApplication(mtm);
    if row.passes_keys
        && let Some(event) = app.currentEvent()
        && event.r#type() == NSEventType::KeyDown
    {
        let typing = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(|s| s.typing)).unwrap_or(true));
        if !row.clipboard || typing {
            // On to the window, as if no menu had matched it. Never twice:
            // should the window offer it to the menu again, it is dropped.
            if !FORWARDING.get()
                && let Some(window) = app.keyWindow()
            {
                FORWARDING.set(true);
                window.sendEvent(&event);
                FORWARDING.set(false);
            }
            return;
        }
    } else if !row.enabled {
        return;
    }
    PICKED.with(|picked| picked.borrow_mut().push(row.action));
    if let Some(ctx) = STATE.with(|s| s.try_borrow().ok().and_then(|s| s.as_ref().map(|s| s.ctx.clone()))) {
        ctx.request_repaint();
    }
}

/// The rows picked from the menu bar since the last call.
pub fn take() -> Vec<Action> {
    PICKED.with(|picked| std::mem::take(&mut *picked.borrow_mut()))
}

/// Bring the menu bar in line with `bar`. Nothing happens off a real AppKit
/// window (headless runs) or off the main thread.
pub fn sync(window: &impl HasWindowHandle, ctx: &egui::Context, bar: Vec<Menu>) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    let Ok(handle) = window.window_handle() else { return };
    if !matches!(handle.as_raw(), RawWindowHandle::AppKit(_)) {
        return;
    }
    let mut nodes = Vec::new();
    walk(&bar, &mut |node| nodes.push(node));
    let shape = {
        let mut h = DefaultHasher::new();
        for node in &nodes {
            node.shape().hash(&mut h);
        }
        h.finish()
    };
    let typing = ctx.egui_wants_keyboard_input();
    STATE.with(|cell| {
        let mut cell = cell.borrow_mut();
        if let Some(state) = cell.as_mut()
            && state.shape == shape
        {
            state.typing = typing;
            let shown = nodes.iter().filter(|n| !matches!(n, Node::End));
            for ((item, submenu, tag, was), node) in state.items.iter_mut().zip(shown) {
                let look = node.look();
                if *was != look {
                    show(item, submenu.as_deref(), &look);
                    if let (Some(tag), Some((_, enabled, ..))) = (*tag, &look) {
                        state.rows[tag].enabled = *enabled;
                    }
                    *was = look;
                }
            }
            return;
        }
        let target = match cell.take() {
            Some(state) => state.target,
            None => Target::new(mtm),
        };
        let mut state = build(mtm, target, ctx.clone(), &bar, &nodes, shape);
        state.typing = typing;
        *cell = Some(state);
    });
}

/// A step through the bar, depth first: what [`build`] makes and what the
/// in-place update walks again in the same order.
enum Node<'a> {
    /// A menu's title in its parent; its rows follow, then `End`.
    Menu(&'a Menu),
    End,
    Item(&'a Item),
    Separator,
}

/// A title, whether it can be clicked, its tick, its tool tip.
type Look = Option<(String, bool, Option<bool>, Option<&'static str>)>;

impl Node<'_> {
    fn shape(&self) -> String {
        match self {
            Self::Menu(_) => "menu".into(),
            Self::End => "end".into(),
            Self::Separator => "-".into(),
            Self::Item(item) => {
                format!("{:?} {:?} {}", item.action, item.shortcut.and_then(key_equivalent), item.checked.is_some())
            }
        }
    }

    fn look(&self) -> Look {
        match self {
            Self::Menu(menu) => Some((menu.label.clone(), true, None, None)),
            Self::Item(item) => Some((
                item.label.clone(),
                item.enabled,
                item.checked,
                if item.enabled { item.tip } else { item.why_not },
            )),
            Self::End | Self::Separator => None,
        }
    }
}

fn walk<'a>(bar: &'a [Menu], f: &mut impl FnMut(Node<'a>)) {
    fn entries<'a>(list: &'a [Entry], f: &mut impl FnMut(Node<'a>)) {
        for entry in list {
            match entry {
                Entry::Item(item) => f(Node::Item(item)),
                Entry::Separator => f(Node::Separator),
                Entry::Submenu(menu) => {
                    f(Node::Menu(menu));
                    walk_menu(menu, f);
                }
                Entry::Group(_, inner) => entries(inner, f),
                // No text field in a system menu.
                Entry::NoteField => {}
            }
        }
    }
    fn walk_menu<'a>(menu: &'a Menu, f: &mut impl FnMut(Node<'a>)) {
        entries(&menu.entries, f);
        f(Node::End);
    }
    for menu in bar {
        f(Node::Menu(menu));
        walk_menu(menu, f);
    }
}

/// Whether AppKit runs this menu's keys: the application and Window menus,
/// whose rows are the system's own.
fn keyed_by_the_system(menu: &Menu) -> bool {
    menu.entries
        .iter()
        .any(|e| matches!(e, Entry::Item(i) if matches!(i.action, Action::Quit | Action::System(_))))
}

fn build(
    mtm: MainThreadMarker,
    target: Retained<Target>,
    ctx: egui::Context,
    bar: &[Menu],
    nodes: &[Node<'_>],
    shape: u64,
) -> State {
    let app = NSApplication::sharedApplication(mtm);
    let main = NSMenu::new(mtm);
    // (menu, whether its keys go on to egui)
    let mut stack: Vec<(Retained<NSMenu>, bool)> = vec![(main.clone(), false)];
    let mut items = Vec::with_capacity(nodes.len());
    let mut rows = Vec::new();
    let top_level = bar.len();
    let mut tops = 0;
    for node in nodes {
        let look = node.look();
        let (parent, passes_keys) = stack.last().cloned().expect("the main menu is never popped");
        match node {
            Node::Menu(menu) => {
                let title = NSString::from_str(&menu.label);
                let item = NSMenuItem::new(mtm);
                item.setTitle(&title);
                let submenu = NSMenu::initWithTitle(mtm.alloc(), &title);
                let passes_keys = if stack.len() == 1 { !keyed_by_the_system(menu) } else { passes_keys };
                if stack.len() == 1 {
                    tops += 1;
                    let minimise = Action::System(System::Minimise);
                    if menu.entries.iter().any(|e| matches!(e, Entry::Item(i) if i.action == minimise)) {
                        app.setWindowsMenu(Some(&submenu));
                    }
                    if tops == top_level {
                        app.setHelpMenu(Some(&submenu));
                    }
                }
                item.setSubmenu(Some(&submenu));
                parent.addItem(&item);
                stack.push((submenu.clone(), passes_keys));
                items.push((item, Some(submenu), None, look));
            }
            Node::End => {
                stack.pop();
            }
            Node::Separator => {
                let item = NSMenuItem::separatorItem(mtm);
                parent.addItem(&item);
                items.push((item, None, None, look));
            }
            Node::Item(row) => {
                let item = NSMenuItem::new(mtm);
                let mut submenu = None;
                let mut tag = None;
                let system = |selector: Sel| {
                    // SAFETY: a real AppKit action, sent up the responder
                    // chain (no target) to the window or the application.
                    unsafe { item.setAction(Some(selector)) };
                };
                match row.action {
                    Action::System(System::About) => {
                        // SAFETY: `Target` implements `litorAbout:`, and
                        // `State` keeps it alive as long as the items.
                        unsafe {
                            item.setTarget(Some(&target));
                            item.setAction(Some(sel!(litorAbout:)));
                        }
                        item.setTag(ABOUT);
                    }
                    Action::System(System::Hide) => system(sel!(hide:)),
                    Action::System(System::HideOthers) => system(sel!(hideOtherApplications:)),
                    Action::System(System::ShowAll) => system(sel!(unhideAllApplications:)),
                    Action::System(System::Minimise) => system(sel!(performMiniaturize:)),
                    Action::System(System::Zoom) => system(sel!(performZoom:)),
                    Action::System(System::Services) => {
                        let services = NSMenu::new(mtm);
                        item.setSubmenu(Some(&services));
                        app.setServicesMenu(Some(&services));
                        submenu = Some(services);
                    }
                    action => {
                        // SAFETY: `Target` implements `litorMenuItem:`, and
                        // `State` keeps it alive as long as the items.
                        unsafe {
                            item.setTarget(Some(&target));
                            item.setAction(Some(sel!(litorMenuItem:)));
                        }
                        item.setTag(rows.len() as isize);
                        tag = Some(rows.len());
                        rows.push(Row {
                            action,
                            enabled: row.enabled,
                            passes_keys,
                            clipboard: row.shortcut.is_some_and(is_clipboard_key),
                        });
                    }
                }
                if let Some(key) = row.shortcut.and_then(key_equivalent) {
                    item.setKeyEquivalent(&NSString::from_str(&key.key));
                    let mut mask = NSEventModifierFlags::empty();
                    if key.command {
                        mask |= NSEventModifierFlags::Command;
                    }
                    if key.shift {
                        mask |= NSEventModifierFlags::Shift;
                    }
                    if key.alt {
                        mask |= NSEventModifierFlags::Option;
                    }
                    item.setKeyEquivalentModifierMask(mask);
                }
                show(&item, None, &look);
                parent.addItem(&item);
                items.push((item, submenu, tag, look));
            }
        }
    }
    app.setMainMenu(Some(&main));
    State { target, ctx, rows, typing: false, shape, items }
}

fn show(item: &NSMenuItem, submenu: Option<&NSMenu>, look: &Look) {
    let Some((title, enabled, checked, tip)) = look else { return };
    let title = NSString::from_str(title);
    item.setTitle(&title);
    if let Some(submenu) = submenu {
        submenu.setTitle(&title);
    }
    // AppKit asks `validateMenuItem:` for Litor's rows; this is what the
    // system's own rows and the submenu titles show.
    item.setEnabled(*enabled);
    if let Some(on) = checked {
        item.setState(if *on { NSControlStateValueOn } else { NSControlStateValueOff });
    }
    item.setToolTip(tip.map(NSString::from_str).as_deref());
}
