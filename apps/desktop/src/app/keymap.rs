//! The builder's own keys, over the ones Litor ships with.
//!
//! Settings keep only what differs from the defaults, by command id
//! ([`Command::id`]): `"command_palette": "cmd+shift+P"`, or
//! `"frame_model": "none"` for a command whose key was taken away. A value
//! that does not parse, or an id no command has any more, is ignored, so a
//! file from another build never costs anyone their other keys.
//!
//! [`Command::shortcuts`] is the one lookup everything reads. It answers
//! from the table [`install`] was last given on this thread: the app installs
//! its settings at the top of every frame, and a test that never installs
//! anything sees the defaults, whatever a test beside it is doing.
//!
//! Two rules hold whatever is chosen: no key runs two commands — a key that
//! is taken is offered as a [`Offer::Conflict`], and only Replace takes it —
//! and the keys the app and the system have to keep ([`reserved`]) are never
//! handed out.

use std::cell::RefCell;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Mutex, OnceLock};

use egui::Key;

use super::command::{Command, Shortcut};
use crate::i18n::{Platform, t, tf};

/// What settings store: command id to `"none"` or its keys, comma-separated.
pub type Overrides = BTreeMap<String, String>;

/// The value for a command with no key.
pub const NONE: &str = "none";

/// A stored value, read: `None` when it does not parse.
pub fn parse(value: &str) -> Option<Vec<Shortcut>> {
    let value = value.trim();
    if value.eq_ignore_ascii_case(NONE) {
        return Some(Vec::new());
    }
    value.split(',').map(Shortcut::from_id).collect()
}

/// The other way.
pub fn write(keys: &[Shortcut]) -> String {
    if keys.is_empty() {
        NONE.to_owned()
    } else {
        keys.iter().map(|k| k.to_id()).collect::<Vec<_>>().join(", ")
    }
}

/// The keys `command` answers to under `overrides`.
pub fn keys(overrides: &Overrides, command: Command) -> Vec<Shortcut> {
    overrides
        .get(command.id())
        .and_then(|v| parse(v))
        .unwrap_or_else(|| command.default_shortcuts().to_vec())
}

/// Whether `command` has keys of the builder's own.
pub fn is_changed(overrides: &Overrides, command: Command) -> bool {
    keys(overrides, command) != command.default_shortcuts()
}

/// The command other than `except` that answers to `shortcut`.
pub fn holder(overrides: &Overrides, shortcut: Shortcut, except: Command) -> Option<Command> {
    Command::rebindable().into_iter().find(|c| *c != except && keys(overrides, *c).contains(&shortcut))
}

/// Give `command` exactly these keys. Back to the defaults is no entry at
/// all, so a later change to a default reaches everyone who never changed it.
pub fn set(overrides: &mut Overrides, command: Command, keys: Vec<Shortcut>) {
    if keys == command.default_shortcuts() {
        overrides.remove(command.id());
    } else {
        overrides.insert(command.id().to_owned(), write(&keys));
    }
}

/// Take every key away from `command`.
pub fn clear(overrides: &mut Overrides, command: Command) {
    set(overrides, command, Vec::new());
}

/// `command` back to the keys it shipped with.
///
/// A default another command has since been given stays with that command:
/// the key goes back only when it is free, so a reset never makes one key
/// run two commands.
pub fn reset(overrides: &mut Overrides, command: Command) {
    let free: Vec<Shortcut> = command
        .default_shortcuts()
        .iter()
        .copied()
        .filter(|s| holder(overrides, *s, command).is_none())
        .collect();
    set(overrides, command, free);
}

/// Every command back to the keys it shipped with.
pub fn reset_all(overrides: &mut Overrides) {
    overrides.clear();
}

/// Give `shortcut` to `command` and take it from whoever had it.
pub fn replace(overrides: &mut Overrides, command: Command, shortcut: Shortcut) {
    while let Some(other) = holder(overrides, shortcut, command) {
        let left: Vec<Shortcut> = keys(overrides, other).into_iter().filter(|s| *s != shortcut).collect();
        set(overrides, other, left);
    }
    set(overrides, command, vec![shortcut]);
}

/// Why a key cannot be given to a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    /// Esc cancels, everywhere.
    Escape,
    /// Tab and Enter move through fields and confirm them.
    Fields,
    /// R, V, G, C and the arrows work the viewport.
    Viewport,
    /// The system's, or the window's: Cmd+Q, Cmd+H, Alt+F4…
    System,
    /// Ctrl on the Mac, which a shortcut cannot hold.
    Control,
}

impl Refusal {
    /// What the row says, `key` written as this platform writes it.
    pub fn note(self, key: &str) -> String {
        match self {
            Self::Escape => t("Esc always cancels, so no command can have it.").to_owned(),
            Self::Fields => tf("{key} moves between fields and confirms them, so no command can have it.", &[("key", &key)]),
            Self::Viewport => tf("{key} works the viewport, so no command can have it.", &[("key", &key)]),
            Self::System => tf("{key} belongs to macOS, so no command can have it.", &[("key", &key)]),
            Self::Control => t("Ctrl cannot be part of a shortcut here; use Command, Shift or Option.").to_owned(),
        }
    }
}

/// Whether `shortcut` is one the app or the system keeps on `platform`.
///
/// Plain letters are allowed, as F and H are; only the ones the viewport
/// answers to itself (see `LitorApp::handle_keys`) are kept.
pub fn reserved(shortcut: Shortcut, platform: Platform) -> Option<Refusal> {
    let Shortcut { key, command, shift, alt } = shortcut;
    let plain = !command && !shift && !alt;
    match key {
        Key::Escape => return Some(Refusal::Escape),
        Key::Tab => return Some(Refusal::Fields),
        Key::Enter if !command => return Some(Refusal::Fields),
        // Rotate, with or without Shift; Cmd+R is free.
        Key::R if !command => return Some(Refusal::Viewport),
        // The tool strip's keys, plain only.
        Key::V | Key::G | Key::C if plain => return Some(Refusal::Viewport),
        // Nudge, with anything held.
        Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown => return Some(Refusal::Viewport),
        _ => {}
    }
    let system = match platform {
        Platform::Mac => {
            (command && !shift && !alt && matches!(key, Key::Q | Key::W | Key::H | Key::M | Key::Space | Key::Backtick))
                || (command && alt && !shift && key == Key::H)
        }
        Platform::Windows | Platform::Linux => alt && !command && !shift && matches!(key, Key::F4 | Key::Space),
    };
    system.then_some(Refusal::System)
}

/// What came of offering a key to a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offer {
    /// It is the command's now.
    Bound,
    /// Another command has it; nothing changed.
    Conflict(Command),
    /// It cannot be anyone's; nothing changed.
    Refused(Refusal),
}

/// Give `shortcut` to `command` if it is free.
pub fn offer(overrides: &mut Overrides, command: Command, shortcut: Shortcut, platform: Platform) -> Offer {
    if let Some(why) = reserved(shortcut, platform) {
        return Offer::Refused(why);
    }
    if let Some(other) = holder(overrides, shortcut, command) {
        return Offer::Conflict(other);
    }
    set(overrides, command, vec![shortcut]);
    Offer::Bound
}

// ---------------------------------------------------------------------------
// recording, in Preferences
// ---------------------------------------------------------------------------

/// A key that belongs to another command, waiting on Replace or Cancel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Clash {
    pub command: Command,
    pub shortcut: Shortcut,
    pub other: Command,
}

/// The Input page's recorder: which row is listening, and what it heard.
#[derive(Debug, Clone, Default)]
pub struct Recorder {
    /// The command whose next key is being waited for.
    pub listening: Option<Command>,
    /// A key that is taken, waiting on an answer.
    pub clash: Option<Clash>,
    /// The last key refused, said under the row until the next one. The
    /// key is `None` for a press no shortcut can hold.
    pub refused: Option<(Command, Option<Shortcut>, Refusal)>,
}

impl Recorder {
    /// Listen for `command`'s next key.
    pub fn start(&mut self, command: Command) {
        *self = Self { listening: Some(command), ..Self::default() };
    }

    /// Stop, changing nothing.
    pub fn cancel(&mut self) {
        *self = Self::default();
    }

    /// Whether the keyboard belongs to the recorder: listening, or waiting
    /// on Replace or Cancel. While it does, no command fires.
    pub fn is_recording(&self) -> bool {
        self.listening.is_some() || self.clash.is_some()
    }

    /// One key pressed while recording.
    pub fn press(&mut self, overrides: &mut Overrides, key: Key, modifiers: egui::Modifiers, platform: Platform) {
        if let Some(clash) = self.clash {
            match key {
                Key::Escape => self.cancel(),
                Key::Enter if modifiers.is_none() => {
                    replace(overrides, clash.command, clash.shortcut);
                    self.cancel();
                }
                _ => {}
            }
            return;
        }
        let Some(command) = self.listening else { return };
        if modifiers.is_none() {
            match key {
                Key::Escape => return self.cancel(),
                Key::Backspace | Key::Delete => {
                    clear(overrides, command);
                    return self.cancel();
                }
                _ => {}
            }
        }
        let Some(shortcut) = Shortcut::from_press(key, modifiers) else {
            self.refused = Some((command, None, Refusal::Control));
            return;
        };
        match offer(overrides, command, shortcut, platform) {
            Offer::Bound => self.cancel(),
            Offer::Refused(why) => self.refused = Some((command, Some(shortcut), why)),
            Offer::Conflict(other) => {
                self.listening = None;
                self.refused = None;
                self.clash = Some(Clash { command, shortcut, other });
            }
        }
    }

    /// The answer to a clash: the key changes hands.
    pub fn replace(&mut self, overrides: &mut Overrides) {
        if let Some(clash) = self.clash.take() {
            replace(overrides, clash.command, clash.shortcut);
        }
        self.cancel();
    }
}

/// Every key press this frame, taken out of the input so nothing else sees
/// it: not the commands, not the viewport, not a text box, not the Esc that
/// would close Preferences. Copy, cut and paste, which egui turns into
/// events of their own, come back as the keys they were.
pub fn take_presses(ctx: &egui::Context) -> Vec<(Key, egui::Modifiers)> {
    ctx.input_mut(|i| {
        let held = i.modifiers;
        let mut out = Vec::new();
        i.events.retain(|e| match e {
            egui::Event::Key { key, pressed, repeat, modifiers, .. } => {
                if *pressed && !*repeat {
                    out.push((*key, *modifiers));
                }
                false
            }
            egui::Event::Copy => {
                out.push((Key::C, held));
                false
            }
            egui::Event::Cut => {
                out.push((Key::X, held));
                false
            }
            egui::Event::Paste(_) => {
                out.push((Key::V, held));
                false
            }
            egui::Event::Text(_) | egui::Event::Ime(_) => false,
            _ => true,
        });
        out
    })
}

// ---------------------------------------------------------------------------
// the table every lookup reads
// ---------------------------------------------------------------------------

#[derive(Default)]
struct Installed {
    /// What it was built from, so installing the same settings again costs
    /// one comparison.
    source: Overrides,
    table: HashMap<&'static str, &'static [Shortcut]>,
}

thread_local! {
    static INSTALLED: RefCell<Installed> = RefCell::new(Installed::default());
}

/// Make `overrides` the keys [`Command::shortcuts`] answers with, on this
/// thread, from now on. Cheap when nothing changed.
pub fn install(overrides: &Overrides) {
    INSTALLED.with(|cell| {
        let mut installed = cell.borrow_mut();
        if installed.source == *overrides {
            return;
        }
        let table = Command::rebindable()
            .into_iter()
            .filter_map(|c| {
                let keys = parse(overrides.get(c.id())?)?;
                Some((c.id(), intern(keys)))
            })
            .collect();
        *installed = Installed { source: overrides.clone(), table };
    });
}

/// The builder's keys for `command`, when it has any.
pub(super) fn installed(command: Command) -> Option<&'static [Shortcut]> {
    INSTALLED.with(|cell| {
        let installed = cell.borrow();
        if installed.table.is_empty() {
            return None;
        }
        installed.table.get(command.id()).copied()
    })
}

/// One `'static` copy of each set of keys ever installed, so the lookup can
/// keep its `&'static` answer. A few bytes for each key a builder ever
/// chooses, for the life of the process.
fn intern(keys: Vec<Shortcut>) -> &'static [Shortcut] {
    static POOL: OnceLock<Mutex<HashMap<Vec<Shortcut>, &'static [Shortcut]>>> = OnceLock::new();
    let mut pool = POOL.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some(found) = pool.get(&keys) {
        return found;
    }
    let leaked: &'static [Shortcut] = Box::leak(keys.clone().into_boxed_slice());
    pool.insert(keys, leaked);
    leaked
}

#[cfg(test)]
mod tests {
    use super::*;

    fn press(command: bool, shift: bool, alt: bool) -> egui::Modifiers {
        egui::Modifiers { alt, ctrl: false, shift, mac_cmd: command, command }
    }

    /// Install `overrides` for the length of `f`, then the defaults again.
    fn with_installed<R>(overrides: &Overrides, f: impl FnOnce() -> R) -> R {
        install(overrides);
        let out = f();
        install(&Overrides::new());
        out
    }

    #[test]
    fn every_command_has_its_own_id_and_is_found_by_it() {
        let mut seen = std::collections::HashSet::new();
        for command in Command::rebindable() {
            assert!(seen.insert(command.id()), "{} twice", command.id());
            assert_eq!(Command::from_id(command.id()), Some(command));
        }
        assert_eq!(Command::from_id("no_such_command"), None);
    }

    #[test]
    fn every_key_is_written_and_read_back() {
        for key in Key::ALL {
            for (command, shift, alt) in [(false, false, false), (true, false, false), (true, true, true), (false, true, false)] {
                let s = Shortcut::new(*key, command, shift, alt);
                assert_eq!(Shortcut::from_id(&s.to_id()), Some(s), "{}", s.to_id());
            }
        }
        assert_eq!(Shortcut::cmd_shift(Key::Z).to_id(), "cmd+shift+Z");
        assert_eq!(Shortcut::from_id("cmd+Comma"), Some(Shortcut::cmd(Key::Comma)));
        assert_eq!(Shortcut::from_id("hyper+K"), None);
        assert_eq!(Shortcut::from_id(""), None);
        assert_eq!(parse("none"), Some(vec![]));
        assert_eq!(parse("Delete, Backspace"), Some(vec![Shortcut::plain(Key::Delete), Shortcut::plain(Key::Backspace)]));
        assert_eq!(parse("cmd+Nonsense"), None);
    }

    #[test]
    fn opt_is_written_opt_on_the_mac_and_alt_elsewhere() {
        let s = Shortcut::new(Key::K, true, true, true);
        assert_eq!(s.label_on(Platform::Mac), "Shift+Cmd+Opt+K");
        assert_eq!(s.label_on(Platform::Windows), "Ctrl+Alt+Shift+K");
        assert_eq!(Shortcut::new(Key::K, false, false, true).label_on(Platform::Mac), "Opt+K");
        assert_eq!(Shortcut::new(Key::K, false, false, true).label_on(Platform::Linux), "Alt+K");
        assert_eq!(Shortcut::new(Key::K, true, false, true).label_on(Platform::Windows), "Ctrl+Alt+K");
        assert_eq!(Shortcut::new(Key::K, false, true, true).label_on(Platform::Windows), "Alt+Shift+K");
        assert_eq!(Shortcut::cmd(Key::OpenBracket).label_on(Platform::Mac), "Cmd+[");
    }

    #[test]
    fn opt_and_the_macs_ctrl_are_modifiers_a_match_needs() {
        let k = Shortcut::cmd(Key::K);
        assert!(k.matches(Key::K, press(true, false, false)));
        assert!(!k.matches(Key::K, press(true, false, true)), "Opt+Cmd+K is another key");
        let opt = Shortcut::new(Key::K, true, false, true);
        assert!(opt.matches(Key::K, press(true, false, true)));
        let f = Shortcut::plain(Key::F);
        let mac_ctrl = egui::Modifiers { ctrl: true, ..Default::default() };
        assert!(!f.matches(Key::F, mac_ctrl), "Ctrl+F on the Mac is not F");
        // On Windows Ctrl is the command key.
        let win_ctrl = egui::Modifiers { ctrl: true, command: true, ..Default::default() };
        assert!(Shortcut::cmd(Key::F).matches(Key::F, win_ctrl));
        assert_eq!(Shortcut::from_press(Key::F, mac_ctrl), None);
    }

    #[test]
    fn an_override_changes_the_key_and_its_label() {
        let mut o = Overrides::new();
        assert_eq!(offer(&mut o, Command::Palette, Shortcut::cmd_shift(Key::P), Platform::Mac), Offer::Bound);
        assert_eq!(o.get("command_palette").map(String::as_str), Some("cmd+shift+P"));
        with_installed(&o, || {
            assert_eq!(Command::Palette.shortcuts(), &[Shortcut::cmd_shift(Key::P)]);
            assert_eq!(Command::Palette.shortcut_label_on(Platform::Mac), "Shift+Cmd+P");
            assert_eq!(Command::Palette.shortcut_label_on(Platform::Windows), "Ctrl+Shift+P");
            assert_eq!(Command::Palette.with_key("Command palette"), format!("Command palette · {}", Command::Palette.shortcut_label()));
            let rows = crate::ui::shortcuts::rows();
            let row = rows.iter().find(|r| r.id == "command_palette").unwrap();
            assert_eq!(row.keys, vec![Shortcut::cmd_shift(Key::P).label()]);
            assert!(row.changed);
            // The old key runs nothing now; the new one runs the palette.
            let runs = |s: Shortcut| {
                let mods = press(s.command, s.shift, s.alt);
                Command::rebindable().into_iter().find(|c| c.shortcuts().iter().any(|k| k.matches(s.key, mods)))
            };
            assert_eq!(runs(Shortcut::cmd(Key::K)), None);
            assert_eq!(runs(Shortcut::cmd_shift(Key::P)), Some(Command::Palette));
        });
        assert_eq!(Command::Palette.shortcuts(), &[Shortcut::cmd(Key::K)], "uninstalled, the default again");
    }

    #[test]
    fn a_command_with_no_key_can_be_given_one() {
        let mut o = Overrides::new();
        assert!(Command::Isolate.default_shortcuts().is_empty());
        assert_eq!(offer(&mut o, Command::Isolate, Shortcut::plain(Key::I), Platform::Mac), Offer::Bound);
        with_installed(&o, || assert_eq!(Command::Isolate.shortcut_label_on(Platform::Mac), "I"));
    }

    #[test]
    fn unbinding_leaves_a_command_without_a_key() {
        let mut o = Overrides::new();
        clear(&mut o, Command::FrameModel);
        assert_eq!(o.get("frame_model").map(String::as_str), Some("none"));
        with_installed(&o, || {
            assert!(Command::FrameModel.shortcuts().is_empty());
            assert_eq!(Command::FrameModel.shortcut_label(), "");
            assert_eq!(Command::FrameModel.with_key("Frame model"), "Frame model");
        });
        reset(&mut o, Command::FrameModel);
        assert!(o.is_empty(), "back to the default is no entry at all");
    }

    #[test]
    fn a_taken_key_is_a_conflict_until_replaced() {
        let mut o = Overrides::new();
        // Cmd+K is the palette's.
        assert_eq!(offer(&mut o, Command::Isolate, Shortcut::cmd(Key::K), Platform::Mac), Offer::Conflict(Command::Palette));
        assert!(o.is_empty(), "a conflict changes nothing");
        replace(&mut o, Command::Isolate, Shortcut::cmd(Key::K));
        assert_eq!(keys(&o, Command::Isolate), vec![Shortcut::cmd(Key::K)]);
        assert!(keys(&o, Command::Palette).is_empty(), "the palette lost it");
        // No key runs two commands, whatever was chosen.
        assert_eq!(holder(&o, Shortcut::cmd(Key::K), Command::Isolate), None);
        // Resetting the palette does not take the key back from Isolate.
        reset(&mut o, Command::Palette);
        assert!(keys(&o, Command::Palette).is_empty());
        reset_all(&mut o);
        assert_eq!(keys(&o, Command::Palette), vec![Shortcut::cmd(Key::K)]);
    }

    #[test]
    fn replacing_one_of_two_keys_keeps_the_other() {
        let mut o = Overrides::new();
        let backspace = Shortcut::plain(Key::Backspace);
        assert_eq!(offer(&mut o, Command::Hide, backspace, Platform::Mac), Offer::Conflict(Command::Delete));
        replace(&mut o, Command::Hide, backspace);
        assert_eq!(keys(&o, Command::Delete), vec![Shortcut::plain(Key::Delete)]);
        assert_eq!(o.get("delete").map(String::as_str), Some("Delete"));
    }

    #[test]
    fn the_keys_the_app_and_the_system_keep_are_refused() {
        let mut o = Overrides::new();
        let refused = |o: &mut Overrides, s, p| offer(o, Command::Isolate, s, p);
        assert_eq!(refused(&mut o, Shortcut::plain(Key::Escape), Platform::Mac), Offer::Refused(Refusal::Escape));
        assert_eq!(refused(&mut o, Shortcut::cmd(Key::Escape), Platform::Mac), Offer::Refused(Refusal::Escape));
        for key in [Key::Q, Key::W, Key::H, Key::M] {
            assert_eq!(refused(&mut o, Shortcut::cmd(key), Platform::Mac), Offer::Refused(Refusal::System), "{key:?}");
        }
        assert_eq!(refused(&mut o, Shortcut::new(Key::F4, false, false, true), Platform::Windows), Offer::Refused(Refusal::System));
        assert_eq!(refused(&mut o, Shortcut::plain(Key::Tab), Platform::Mac), Offer::Refused(Refusal::Fields));
        assert_eq!(refused(&mut o, Shortcut::plain(Key::R), Platform::Mac), Offer::Refused(Refusal::Viewport));
        assert_eq!(refused(&mut o, Shortcut::plain(Key::G), Platform::Mac), Offer::Refused(Refusal::Viewport));
        assert_eq!(refused(&mut o, Shortcut::cmd(Key::ArrowUp), Platform::Mac), Offer::Refused(Refusal::Viewport));
        assert!(o.is_empty(), "nothing refused was stored");
        // Cmd+Q is the system's on the Mac only; plain letters are anyone's.
        assert_eq!(refused(&mut o, Shortcut::cmd(Key::Q), Platform::Windows), Offer::Bound);
        assert_eq!(refused(&mut o, Shortcut::plain(Key::J), Platform::Mac), Offer::Bound);
        assert_eq!(refused(&mut o, Shortcut::cmd(Key::R), Platform::Mac), Offer::Bound, "Cmd+R does not rotate");
    }

    #[test]
    fn no_default_is_a_key_the_recorder_would_refuse() {
        for command in Command::rebindable() {
            for s in command.default_shortcuts() {
                for platform in [Platform::Mac, Platform::Windows, Platform::Linux] {
                    assert_eq!(reserved(*s, platform), None, "{command:?} ships with {}", s.label());
                }
            }
        }
    }

    #[test]
    fn the_recorder_listens_cancels_clears_and_asks() {
        let mut o = Overrides::new();
        let mut r = Recorder::default();
        let none = egui::Modifiers::NONE;
        r.start(Command::FrameModel);
        assert!(r.is_recording());
        r.press(&mut o, Key::Escape, none, Platform::Mac);
        assert!(!r.is_recording() && o.is_empty(), "Esc cancels");

        r.start(Command::FrameModel);
        r.press(&mut o, Key::R, none, Platform::Mac);
        assert_eq!(r.refused, Some((Command::FrameModel, Some(Shortcut::plain(Key::R)), Refusal::Viewport)));
        assert!(r.is_recording(), "still listening for another key");
        r.press(&mut o, Key::J, none, Platform::Mac);
        assert!(!r.is_recording());
        assert_eq!(keys(&o, Command::FrameModel), vec![Shortcut::plain(Key::J)]);

        r.start(Command::FrameModel);
        r.press(&mut o, Key::Backspace, none, Platform::Mac);
        assert!(keys(&o, Command::FrameModel).is_empty(), "Backspace takes the key away");

        r.start(Command::FrameModel);
        r.press(&mut o, Key::H, none, Platform::Mac);
        assert_eq!(r.clash, Some(Clash { command: Command::FrameModel, shortcut: Shortcut::plain(Key::H), other: Command::Hide }));
        r.press(&mut o, Key::Escape, none, Platform::Mac);
        assert_eq!(keys(&o, Command::Hide), vec![Shortcut::plain(Key::H)], "Cancel keeps it where it was");

        r.start(Command::FrameModel);
        r.press(&mut o, Key::H, none, Platform::Mac);
        r.replace(&mut o);
        assert_eq!(keys(&o, Command::FrameModel), vec![Shortcut::plain(Key::H)]);
        assert!(keys(&o, Command::Hide).is_empty());
        assert!(!r.is_recording());
    }
}
