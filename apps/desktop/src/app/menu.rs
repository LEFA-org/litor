//! The menus, as data: File, Edit, View, Project and Help.
//!
//! **One description, two drawings.** The top bar draws these with egui
//! (`LitorApp::menu_bar`) and on the Mac the system menu bar at the top of the
//! screen is built from the very same list (`crate::macos::menu`), with the
//! application and Window menus a Mac app is expected to have added around
//! them ([`native_bar`]). A row added here shows in both, with the same label,
//! the same key and the same greying, so the two cannot drift.
//!
//! A clicked row, from either drawing, comes back as an [`Action`] and goes
//! through [`LitorApp::perform`], which hands commands to `LitorApp::run`: the
//! function the keyboard shortcuts call.

use litor_photo::CameraPreset;

use crate::i18n::{t, tf};
use crate::ui::kit::{self, Tip};
use crate::ui::{Chrome, Tier};

use super::command::{Axis, Command, Shortcut};
use super::{LitorApp, Pending, Tab};

/// What a row does when it is clicked.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Action {
    /// A named command, run exactly as its shortcut runs it.
    Command(Command),
    Home,
    New,
    Open,
    Save,
    SaveAs,
    Close,
    ImportModel,
    SaveRevision,
    LoadSample,
    Preferences,
    ShowAll,
    Toggle(ViewFlag),
    BottomPanel,
    Camera(CameraPreset),
    ImportReport,
    MissingParts,
    Concepts,
    /// The user guide, in the browser.
    UserGuide,
    /// A control for something not built yet: drawn greyed, does nothing.
    Planned,
    /// Leave Litor. The same door as closing the window, unsaved-changes
    /// question and all.
    Quit,
    /// One of the Mac's own: AppKit carries it out, not Litor.
    System(System),
}

/// A view switch the View menu ticks.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ViewFlag {
    Grid,
    Edges,
    CentreOfMass,
    Collisions,
    Hints,
}

/// The rows of the application and Window menus that AppKit implements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    About,
    /// The Services submenu, filled in by the system.
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Minimise,
    Zoom,
}

/// How the implementation-status tint marks a run of rows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mark {
    Live,
    Planned(Tier),
}

/// One row.
#[derive(Debug, Clone, PartialEq)]
pub struct Item {
    pub label: String,
    pub action: Action,
    /// The key printed beside it: the command's effective binding.
    pub shortcut: Option<Shortcut>,
    pub enabled: bool,
    /// `Some` for a row that is ticked or not.
    pub checked: Option<bool>,
    /// What it does, on hover while it can be clicked.
    pub tip: Option<&'static str>,
    /// Why it cannot be clicked, on hover while greyed.
    pub why_not: Option<&'static str>,
}

impl Item {
    pub fn new(label: impl Into<String>, action: Action) -> Self {
        Self { label: label.into(), action, shortcut: None, enabled: true, checked: None, tip: None, why_not: None }
    }

    fn keys(mut self, shortcut: Option<Shortcut>) -> Self {
        self.shortcut = shortcut;
        self
    }

    fn tip(mut self, tip: &'static str) -> Self {
        self.tip = Some(tip);
        self
    }

    fn enabled(mut self, enabled: bool, why_not: &'static str) -> Self {
        self.enabled = enabled;
        self.why_not = (!enabled && !why_not.is_empty()).then_some(why_not);
        self
    }

    fn checked(mut self, on: bool) -> Self {
        self.checked = Some(on);
        self
    }
}

/// A menu's contents, in order.
#[derive(Debug, Clone, PartialEq)]
pub enum Entry {
    Item(Item),
    Separator,
    Submenu(Menu),
    /// Rows the implementation-status tint marks together. Only egui draws
    /// the grouping; the system menu takes the rows as they come.
    Group(Mark, Vec<Entry>),
    /// The revision note's text field, beside Save revision. A text field
    /// cannot sit in the system menu, so only the top bar has it; Save
    /// revision saves whatever note it holds either way.
    NoteField,
}

/// A titled menu.
#[derive(Debug, Clone, PartialEq)]
pub struct Menu {
    pub label: String,
    pub entries: Vec<Entry>,
}

/// What the menus need to know about the app to say what is greyed, ticked
/// and how many parts are hidden.
pub struct Facts<'a> {
    /// Why a command cannot run now; `None` when it can. `LitorApp::blocked`.
    pub blocked: &'a dyn Fn(Command) -> Option<&'static str>,
    pub hidden: usize,
    pub grid: bool,
    pub edges: bool,
    pub centre_of_mass: bool,
    pub collisions: bool,
    pub hints: bool,
    /// Whether the viewport draws with parallel lines.
    pub orthographic: bool,
    /// How the parts are drawn.
    pub display: crate::settings::DisplayStyle,
    pub bottom_panel: bool,
    pub has_import_report: bool,
}

fn never_blocked(_: Command) -> Option<&'static str> {
    None
}

impl Facts<'_> {
    /// Nothing blocked, nothing hidden, nothing ticked.
    pub fn idle() -> Facts<'static> {
        Facts {
            blocked: &never_blocked,
            hidden: 0,
            grid: false,
            edges: false,
            centre_of_mass: false,
            collisions: false,
            hints: false,
            orthographic: false,
            display: crate::settings::DisplayStyle::Shaded,
            bottom_panel: false,
            has_import_report: false,
        }
    }
}

/// The key a menu prints for a command.
///
/// **The one place the menus ask a command for its key**, so whatever
/// `Command` answers as its effective binding is what both menus print.
pub fn shortcut_of(command: Command) -> Option<Shortcut> {
    command.shortcuts().first().copied()
}

/// A row that runs `command`: its own label, its key, greyed with the reason
/// when it cannot run.
fn command(facts: &Facts<'_>, command: Command) -> Entry {
    Entry::Item(labelled(facts, command.label(), command))
}

/// A command's row under a label of the menu's own.
fn labelled(facts: &Facts<'_>, label: String, command: Command) -> Item {
    let blocked = (facts.blocked)(command);
    let mut item = Item::new(label, Action::Command(command)).keys(shortcut_of(command));
    item.enabled = blocked.is_none();
    item.why_not = blocked;
    item
}

fn item(item: Item) -> Entry {
    Entry::Item(item)
}

fn live(entries: Vec<Entry>) -> Entry {
    Entry::Group(Mark::Live, entries)
}

/// The top bar's menus, in order.
pub fn model(facts: &Facts<'_>) -> Vec<Menu> {
    vec![file(facts), edit(facts), view(facts), project(facts), help(facts)]
}

fn file(facts: &Facts<'_>) -> Menu {
    // The File rows do what they always did; the keys printed beside them
    // are the commands' that do the same from the keyboard.
    let entries = vec![
        live(vec![
            item(Item::new(t("Home"), Action::Home)),
            Entry::Separator,
            item(Item::new(t("New"), Action::New).keys(shortcut_of(Command::NewDocument))),
            item(Item::new(t("Open…"), Action::Open).keys(shortcut_of(Command::Open))),
            item(Item::new(t("Save"), Action::Save).keys(shortcut_of(Command::Save))),
            item(Item::new(t("Save As…"), Action::SaveAs).keys(shortcut_of(Command::SaveAs))),
            item(Item::new(t("Close"), Action::Close).tip(t("Close this model and go Home"))),
        ]),
        Entry::Separator,
        // Checklist §22: the formats a Studio user arrives with.
        Entry::Submenu(Menu {
            label: t("Import").into(),
            entries: vec![
                live(vec![item(
                    Item::new(t("Model…"), Action::ImportModel)
                        .keys(shortcut_of(Command::Import))
                        .tip(t(".io from Studio, or .ldr / .mpd. Dropping a file on the window does the same thing.")),
                )]),
                Entry::Group(
                    Mark::Planned(Tier::P2),
                    [".lxf", ".lxfml"]
                        .into_iter()
                        .map(|label| item(Item::new(label, Action::Planned).enabled(false, "")))
                        .collect(),
                ),
            ],
        }),
        // §23. `.litor` is Save; the rest are conversions, all in the export
        // center. A photograph is still taken in PHOTO, where the camera and
        // the light are. (Export is never blocked, so no facts are needed.)
        live(vec![
            command(&Facts::idle(), Command::Export),
            command(facts, Command::SaveViewportImage),
            command(facts, Command::CopyViewportImage),
        ]),
        Entry::Separator,
        // A save with something to say about it. The note goes into the
        // build log beside the project; everything else about the save is
        // the same.
        live(vec![
            Entry::NoteField,
            item(
                Item::new(t("Save revision"), Action::SaveRevision)
                    .tip(t("Save, and record the note in this project's build log")),
            ),
        ]),
        Entry::Separator,
        live(vec![
            item(Item::new(t("Load sample model"), Action::LoadSample)),
            item(Item::new(t("Preferences…"), Action::Preferences).keys(shortcut_of(Command::Preferences))),
        ]),
    ];
    Menu { label: t("File").into(), entries }
}

fn edit(facts: &Facts<'_>) -> Menu {
    // Every row is a `Command`, so the shortcut printed is the one the
    // keyboard runs and the palette lists the same thing.
    let groups: [&[Command]; 4] = [
        &[Command::Undo, Command::Redo],
        &[Command::Cut, Command::Copy, Command::Paste, Command::PasteHere, Command::Duplicate, Command::Delete],
        &[Command::SelectAll, Command::Deselect, Command::Lock],
        &[Command::MirrorCopy(Axis::X), Command::MirrorCopy(Axis::Z), Command::Replace, Command::ReplaceColour, Command::Assistant, Command::PartsList],
    ];
    let mut entries = Vec::new();
    for (n, group) in groups.into_iter().enumerate() {
        if n > 0 {
            entries.push(Entry::Separator);
        }
        entries.push(live(group.iter().map(|c| command(facts, *c)).collect()));
    }
    let mut select: Vec<Entry> =
        litor_build::select::SelectBy::SIMPLE.into_iter().map(|by| command(facts, Command::Select(by))).collect();
    select.push(command(facts, Command::SelectThroughStep));
    entries.push(Entry::Submenu(Menu { label: t("Select").into(), entries: vec![live(select)] }));
    entries.push(Entry::Separator);
    entries.push(live(vec![command(facts, Command::Palette)]));
    Menu { label: t("Edit").into(), entries }
}

fn view(facts: &Facts<'_>) -> Menu {
    // The way back from Hide, which is not undoable. Always reachable and
    // always says how much there is to bring back.
    let show_all = match facts.hidden {
        0 => t("Show all").to_owned(),
        n => tf("Show all ({n} hidden)", &[("n", &n)]),
    };
    let toggle = |label: &'static str, flag: ViewFlag, on: bool| Item::new(t(label), Action::Toggle(flag)).checked(on);
    let entries = vec![
        live(vec![item(Item::new(show_all, Action::ShowAll).enabled(facts.hidden > 0, t("Nothing is hidden")))]),
        Entry::Separator,
        live(vec![
            item(toggle("Grid", ViewFlag::Grid, facts.grid)),
            item(toggle("Edges", ViewFlag::Edges, facts.edges).tip(t(
                "Part outlines — real parts meet with no gap, so without these adjacent bricks read as one block",
            ))),
            item(toggle("Centre of mass overlay", ViewFlag::CentreOfMass, facts.centre_of_mass)),
            item(
                toggle("Collision overlay", ViewFlag::Collisions, facts.collisions)
                    .tip(t("Outline every pair of parts whose bodies run into each other")),
            ),
            item(
                toggle("Mouse hints", ViewFlag::Hints, facts.hints)
                    .tip(t("The line along the bottom of the viewport saying what the mouse does here")),
            ),
        ]),
        Entry::Separator,
        // F frames what is selected, Shift+F everything; and how the
        // viewport is drawn, ticked.
        live(vec![
            command(facts, Command::FrameSelection),
            command(facts, Command::FrameModel),
            command(facts, Command::LevelHorizon),
        ]),
        live(
            litor_photo::Projection::ALL
                .into_iter()
                .map(|p| {
                    let on = facts.orthographic == (p == litor_photo::Projection::Orthographic);
                    item(labelled(facts, Command::Projection(p).label(), Command::Projection(p)).checked(on))
                })
                .collect(),
        ),
        // How the parts are drawn, one of four, ticked.
        live(
            crate::settings::DisplayStyle::ALL
                .into_iter()
                .map(|style| {
                    let command = Command::Display(style);
                    item(labelled(facts, style.label().to_owned(), command).checked(facts.display == style).tip(style.tip()))
                })
                .collect(),
        ),
        Entry::Separator,
        command(facts, Command::ToggleContext),
        command(facts, Command::ToggleInspector),
        item(Item::new(t("Bottom panel"), Action::BottomPanel).checked(facts.bottom_panel)),
        Entry::Separator,
        live(CameraPreset::ALL.into_iter().map(|p| item(Item::new(t(p.label()), Action::Camera(p)))).collect()),
        Entry::Separator,
        live(vec![command(facts, Command::Diagnostics)]),
    ];
    Menu { label: t("View").into(), entries }
}

fn project(facts: &Facts<'_>) -> Menu {
    let entries = vec![
        command(facts, Command::History),
        Entry::Separator,
        item(
            Item::new(t("Import report"), Action::ImportReport)
                .enabled(facts.has_import_report, t("This project was not imported from a model file")),
        ),
        item(
            Item::new(t("Missing parts…"), Action::MissingParts)
                .tip(t("Parts this model cannot draw as themselves, and what to do with each")),
        ),
    ];
    Menu { label: t("Project").into(), entries }
}

/// Where to find out how the rest works.
fn help(facts: &Facts<'_>) -> Menu {
    let mut entries = vec![
        item(Item::new(t("Getting started"), Action::Home).tip(t("Home: start a model, open one, or try the sample"))),
        item(Item::new(t("User guide"), Action::UserGuide).tip(t("Opens the user guide on GitHub in your browser"))),
        command(facts, Command::KeyboardHelp),
        command(facts, Command::Palette),
        item(Item::new(t("Concepts…"), Action::Concepts).tip(t("The words Litor uses, and the tips to show again"))),
        Entry::Separator,
    ];
    entries.extend(Tab::ALL.into_iter().map(|tab| command(facts, Command::Mode(tab))));
    Menu { label: t("Help").into(), entries }
}

// ---------------------------------------------------------------------------
// the system menu bar
// ---------------------------------------------------------------------------

/// The Mac's menu bar: the application menu, the top bar's menus, and the
/// Window menu before Help, where every Mac app keeps them.
pub fn native_bar(menus: Vec<Menu>) -> Vec<Menu> {
    let mut bar = Vec::with_capacity(menus.len() + 2);
    bar.push(app_menu());
    let help = t("Help");
    for menu in menus {
        if menu.label == help {
            bar.push(window_menu());
        }
        bar.push(menu);
    }
    bar
}

fn app_menu() -> Menu {
    let system = |label: &'static str, which: System| item(Item::new(t(label), Action::System(which)));
    let entries = vec![
        system("About Litor", System::About),
        Entry::Separator,
        // Run as the command the key runs, so Cmd+, does here what it does
        // anywhere else in Litor.
        item(Item::new(t("Settings…"), Action::Command(Command::Preferences)).keys(shortcut_of(Command::Preferences))),
        Entry::Separator,
        system("Services", System::Services),
        Entry::Separator,
        item(Item::new(t("Hide Litor"), Action::System(System::Hide)).keys(Some(Shortcut::cmd(egui::Key::H)))),
        item(
            Item::new(t("Hide Others"), Action::System(System::HideOthers))
                .keys(Some(Shortcut::new(egui::Key::H, true, false, true))),
        ),
        system("Show All", System::ShowAll),
        Entry::Separator,
        item(Item::new(t("Quit Litor"), Action::Quit).keys(Some(Shortcut::cmd(egui::Key::Q)))),
    ];
    Menu { label: "Litor".into(), entries }
}

fn window_menu() -> Menu {
    let entries = vec![
        item(
            Item::new(t("Minimise"), Action::System(System::Minimise))
                .keys(Some(Shortcut::cmd(egui::Key::M))),
        ),
        item(Item::new(t("Zoom"), Action::System(System::Zoom))),
    ];
    Menu { label: t("Window").into(), entries }
}

/// A key as AppKit spells a key equivalent: the character, and whether
/// Command, Shift and Option are held. Letters are lower case, Shift being a
/// modifier of its own; keys without a character use AppKit's function-key
/// code points.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyEquivalent {
    pub key: String,
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
}

pub fn key_equivalent(shortcut: Shortcut) -> Option<KeyEquivalent> {
    use egui::Key;
    let function = |n: u32| char::from_u32(0xF704 + n).map(String::from);
    let key = match shortcut.key {
        Key::Comma => Some(",".into()),
        Key::Period => Some(".".into()),
        Key::Slash => Some("/".into()),
        Key::Backslash => Some("\\".into()),
        Key::Semicolon => Some(";".into()),
        Key::Colon => Some(":".into()),
        Key::Quote => Some("'".into()),
        Key::Backtick => Some("`".into()),
        Key::Minus => Some("-".into()),
        Key::Plus => Some("+".into()),
        Key::Equals => Some("=".into()),
        Key::OpenBracket => Some("[".into()),
        Key::CloseBracket => Some("]".into()),
        Key::Space => Some(" ".into()),
        Key::Enter => Some("\r".into()),
        Key::Tab => Some("\t".into()),
        Key::Escape => Some("\u{1b}".into()),
        Key::Backspace => Some("\u{8}".into()),
        // NSUpArrowFunctionKey and the rest, from NSEvent.h.
        Key::ArrowUp => Some("\u{f700}".into()),
        Key::ArrowDown => Some("\u{f701}".into()),
        Key::ArrowLeft => Some("\u{f702}".into()),
        Key::ArrowRight => Some("\u{f703}".into()),
        Key::Insert => Some("\u{f727}".into()),
        Key::Delete => Some("\u{f728}".into()),
        Key::Home => Some("\u{f729}".into()),
        Key::End => Some("\u{f72b}".into()),
        Key::PageUp => Some("\u{f72c}".into()),
        Key::PageDown => Some("\u{f72d}".into()),
        Key::F1 => function(0),
        Key::F2 => function(1),
        Key::F3 => function(2),
        Key::F4 => function(3),
        Key::F5 => function(4),
        Key::F6 => function(5),
        Key::F7 => function(6),
        Key::F8 => function(7),
        Key::F9 => function(8),
        Key::F10 => function(9),
        Key::F11 => function(10),
        Key::F12 => function(11),
        key => {
            let name = key.name();
            (name.len() == 1 && name.is_ascii()).then(|| name.to_ascii_lowercase())
        }
    }?;
    Some(KeyEquivalent { key, command: shortcut.command, shift: shortcut.shift, alt: shortcut.alt })
}

// ---------------------------------------------------------------------------
// the app's side
// ---------------------------------------------------------------------------

impl Action {
    /// The unsaved-changes question this asks first, if any: what
    /// `LitorApp::guard` holds until it is answered.
    pub(super) fn guarded(self) -> Option<Pending> {
        match self {
            Self::New => Some(Pending::New),
            Self::Close => Some(Pending::Close),
            Self::LoadSample => Some(Pending::Sample),
            Self::Quit => Some(Pending::Quit),
            _ => None,
        }
    }
}

impl LitorApp {
    /// The menus as they stand: what is greyed, ticked and hidden now.
    pub(super) fn menus(&self) -> Vec<Menu> {
        let blocked = |c: Command| self.blocked(c);
        let view = &self.settings.viewport;
        model(&Facts {
            blocked: &blocked,
            hidden: self.workspace.hidden_count(),
            grid: view.show_grid,
            edges: view.show_edges,
            centre_of_mass: view.show_centre_of_mass,
            collisions: view.show_collisions,
            hints: view.show_hints,
            orthographic: self.camera.projection == litor_photo::Projection::Orthographic,
            display: view.display,
            bottom_panel: self.shell.is_open(self.tab),
            has_import_report: self.has_import_report(),
        })
    }

    /// Do what a row says, from either menu.
    pub(super) fn perform(&mut self, action: Action) {
        if let Some(pending) = action.guarded() {
            self.guard(pending);
            return;
        }
        match action {
            Action::Command(command) => self.run(command),
            Action::Home => self.open_home(),
            Action::Open => self.open_project(),
            Action::Save => self.save_project(),
            Action::SaveAs => self.save_project_as(),
            Action::ImportModel => self.pick_and_import(),
            Action::SaveRevision => self.save_project(),
            Action::Preferences => self.settings_window.open = true,
            Action::ShowAll => {
                let n = self.workspace.show_all();
                self.status = crate::i18n::plural(n, "Showing {n} part again.", "Showing {n} parts again.");
            }
            Action::Toggle(flag) => {
                let view = &mut self.settings.viewport;
                let on = match flag {
                    ViewFlag::Grid => &mut view.show_grid,
                    ViewFlag::Edges => &mut view.show_edges,
                    ViewFlag::CentreOfMass => &mut view.show_centre_of_mass,
                    ViewFlag::Collisions => &mut view.show_collisions,
                    ViewFlag::Hints => &mut view.show_hints,
                };
                *on = !*on;
                if flag == ViewFlag::Edges {
                    self.renderer.set_show_edges(self.settings.viewport.show_edges);
                }
            }
            Action::BottomPanel => {
                let open = self.shell.is_open(self.tab);
                self.shell.set_open(self.tab, !open);
            }
            Action::Camera(preset) => self.apply_camera_preset(preset),
            Action::ImportReport => self.open_import_report(),
            Action::MissingParts => self.open_missing_parts(),
            Action::Concepts => self.onboarding.guide.concepts_open = true,
            Action::UserGuide => self.open_user_guide(),
            // Handled above, or by AppKit, or nothing to do.
            Action::New | Action::Close | Action::LoadSample | Action::Quit | Action::Planned | Action::System(_) => {}
        }
    }

    /// Cmd+X, Cmd+C and Cmd+V outside a text field.
    ///
    /// egui-winit turns those keys into clipboard events and sends no key
    /// event for them, so `run_shortcuts` never sees them and the model's
    /// cut, copy and paste did nothing from the keyboard. Here each one runs
    /// whatever command the key is bound to, as `run_shortcuts` would. In a
    /// text field the event is the field's. (On the Mac the menu bar runs
    /// these keys itself outside a text field, so no event comes here; see
    /// `crate::macos::menu`. Cmd+V with nothing on the system clipboard
    /// makes no event at all, which only the Mac's menu bar can catch.)
    pub(super) fn run_clipboard_keys(&mut self, ctx: &egui::Context, typing: bool) {
        if typing {
            return;
        }
        // With Shift held too: Shift+Cmd+V is Paste here.
        let (keys, shift): (Vec<egui::Key>, bool) = ctx.input(|i| {
            let keys = i
                .events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Cut => Some(egui::Key::X),
                    egui::Event::Copy => Some(egui::Key::C),
                    egui::Event::Paste(_) | egui::Event::PasteImage(_) => Some(egui::Key::V),
                    _ => None,
                })
                .collect();
            (keys, i.modifiers.shift)
        });
        for key in keys {
            let pressed = Shortcut::new(key, true, shift, false);
            let bound = Command::all().into_iter().chain([Command::Palette]).find(|c| c.shortcuts().contains(&pressed));
            if let Some(command) = bound {
                self.run(command);
            }
        }
    }

    /// The top bar's menus, drawn from [`model`].
    pub(super) fn draw_menus(&mut self, ui: &mut egui::Ui) {
        let chrome = self.chrome;
        let menus = self.menus();
        for menu in &menus {
            let clicked = kit::menu_button(ui, menu.label.as_str(), |ui| self.draw_entries(ui, chrome, &menu.entries))
                .inner
                .flatten();
            if let Some(action) = clicked {
                self.perform(action);
            }
        }
    }

    fn draw_entries(&mut self, ui: &mut egui::Ui, chrome: Chrome, entries: &[Entry]) -> Option<Action> {
        let mut clicked = None;
        for entry in entries {
            let action = match entry {
                Entry::Separator => {
                    kit::separator(ui);
                    None
                }
                Entry::Item(item) => draw_item(ui, item),
                Entry::Submenu(menu) => {
                    kit::menu_button(ui, menu.label.as_str(), |ui| self.draw_entries(ui, chrome, &menu.entries))
                        .inner
                        .flatten()
                }
                Entry::Group(Mark::Live, entries) => chrome.live(ui, |ui| self.draw_entries(ui, chrome, entries)),
                Entry::Group(Mark::Planned(tier), entries) => {
                    chrome.planned(ui, *tier, |ui| self.draw_entries(ui, chrome, entries))
                }
                Entry::NoteField => {
                    ui.horizontal(|ui| {
                        ui.label(t("Note"));
                        ui.add(
                            kit::TextEdit::singleline(&mut self.revision_note)
                                .hint_text(t("What changed"))
                                .desired_width(150.0),
                        );
                    });
                    None
                }
            };
            clicked = clicked.or(action);
        }
        clicked
    }
}

/// One row in egui. A ticked row stays open when clicked, as a checkbox in a
/// menu does; any other closes the menu.
fn draw_item(ui: &mut egui::Ui, item: &Item) -> Option<Action> {
    let response = if let Some(on) = item.checked {
        let mut on = on;
        let label = item.label.as_str();
        if item.enabled {
            kit::checkbox(ui, &mut on, label)
        } else {
            ui.add_enabled_ui(false, |ui| kit::checkbox(ui, &mut on, label)).inner
        }
    } else {
        let mut button = kit::Button::new(item.label.as_str());
        if let Some(shortcut) = item.shortcut {
            button = button.shortcut_text(shortcut.label());
        }
        // A row greyed for a reason says it. A planned row has none of its
        // own: its group greys it and says why (`Chrome::planned`).
        ui.add_enabled(item.enabled || item.why_not.is_none(), button)
            .disabled_tip(item.why_not.unwrap_or_default())
    };
    let response = match item.tip {
        Some(tip) => response.tip(tip),
        None => response,
    };
    let hit = if item.checked.is_some() { response.changed() } else { response.clicked() };
    if !hit {
        return None;
    }
    if item.checked.is_none() {
        ui.close();
    }
    Some(item.action)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Platform;

    /// The rows of a menu as a person reads them: groups flattened, the note
    /// field (which the system menu cannot hold) left out.
    #[derive(Debug, PartialEq)]
    enum Row {
        Item { label: String, action: Action, shortcut: Option<Shortcut>, enabled: bool, checked: Option<bool> },
        Separator,
        Submenu(String, Vec<Row>),
    }

    fn rows(entries: &[Entry]) -> Vec<Row> {
        let mut out = Vec::new();
        for entry in entries {
            match entry {
                Entry::Item(i) => out.push(Row::Item {
                    label: i.label.clone(),
                    action: i.action,
                    shortcut: i.shortcut,
                    enabled: i.enabled,
                    checked: i.checked,
                }),
                Entry::Separator => out.push(Row::Separator),
                Entry::Submenu(m) => out.push(Row::Submenu(m.label.clone(), rows(&m.entries))),
                Entry::Group(_, inner) => out.extend(rows(inner)),
                Entry::NoteField => {}
            }
        }
        out
    }

    /// Some greyed, some ticked, so a mixed-up row shows.
    fn facts() -> Facts<'static> {
        fn blocked(c: Command) -> Option<&'static str> {
            matches!(c, Command::Undo | Command::Paste).then_some("no")
        }
        Facts {
            blocked: &blocked,
            hidden: 3,
            grid: true,
            edges: false,
            centre_of_mass: true,
            collisions: false,
            hints: true,
            orthographic: true,
            display: crate::settings::DisplayStyle::XRay,
            bottom_panel: true,
            has_import_report: false,
        }
    }

    #[test]
    fn every_top_bar_row_is_in_the_system_menu_bar_as_it_is_in_the_top_bar() {
        let top = model(&facts());
        let bar = native_bar(top.clone());
        let titles: Vec<&str> = bar.iter().map(|m| m.label.as_str()).collect();
        assert_eq!(titles, ["Litor", "File", "Edit", "View", "Project", "Window", "Help"]);
        for menu in &top {
            let native = bar.iter().find(|m| m.label == menu.label).expect("every top-bar menu is in the bar");
            assert_eq!(rows(&native.entries), rows(&menu.entries), "{}", menu.label);
        }
        // And a command's row carries the command's own key.
        let edit = rows(&top[1].entries);
        let redo = edit.iter().find_map(|r| match r {
            Row::Item { action: Action::Command(Command::Redo), shortcut, enabled, .. } => Some((*shortcut, *enabled)),
            _ => None,
        });
        assert_eq!(redo, Some((shortcut_of(Command::Redo), true)));
        let undo = edit.iter().find_map(|r| match r {
            Row::Item { action: Action::Command(Command::Undo), enabled, .. } => Some(*enabled),
            _ => None,
        });
        assert_eq!(undo, Some(false), "nothing to undo greys Undo");
    }

    #[test]
    fn every_command_row_prints_the_commands_own_key() {
        fn walk(entries: &[Entry], f: &mut impl FnMut(&Item)) {
            for e in entries {
                match e {
                    Entry::Item(i) => f(i),
                    Entry::Submenu(m) => walk(&m.entries, f),
                    Entry::Group(_, inner) => walk(inner, f),
                    _ => {}
                }
            }
        }
        let mut seen = 0;
        for menu in model(&Facts::idle()) {
            walk(&menu.entries, &mut |item| {
                if let Action::Command(c) = item.action {
                    assert_eq!(item.shortcut, shortcut_of(c), "{c:?}");
                    seen += 1;
                }
            });
        }
        assert!(seen > 20);
    }

    #[test]
    fn help_opens_the_user_guide_that_is_in_the_repository() {
        let help = model(&facts()).into_iter().find(|m| m.label == "Help").expect("a Help menu");
        let guide = rows(&help.entries).into_iter().find_map(|r| match r {
            Row::Item { action: Action::UserGuide, label, enabled, .. } => Some((label, enabled)),
            _ => None,
        });
        assert_eq!(guide, Some(("User guide".to_owned(), true)));
        // The address is the repository's docs/user, which is there.
        let url = super::super::home::USER_GUIDE_URL;
        let path = url.split_once("/tree/main/").map(|(_, p)| p).expect("a path in the repository");
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        assert!(root.join(path).join("README.md").is_file(), "{url} names {path}, which has no README.md here");
    }

    #[test]
    fn the_view_menu_says_how_many_are_hidden_and_ticks_what_is_on() {
        let view = rows(&model(&facts())[2].entries);
        let Row::Item { label, enabled, .. } = &view[0] else { panic!() };
        assert_eq!(label, "Show all (3 hidden)");
        assert!(*enabled);
        let grid = view.iter().find_map(|r| match r {
            Row::Item { action: Action::Toggle(ViewFlag::Grid), checked, .. } => Some(*checked),
            _ => None,
        });
        assert_eq!(grid, Some(Some(true)));
        // The projection is one of two, ticked as the camera has it.
        let ticked = |p| {
            view.iter().find_map(|r| match r {
                Row::Item { action: Action::Command(Command::Projection(q)), checked, .. } if *q == p => Some(*checked),
                _ => None,
            })
        };
        assert_eq!(ticked(litor_photo::Projection::Orthographic), Some(Some(true)));
        assert_eq!(ticked(litor_photo::Projection::Perspective), Some(Some(false)));
        let frames: Vec<Command> = view
            .iter()
            .filter_map(|r| match r {
                Row::Item { action: Action::Command(c @ (Command::FrameSelection | Command::FrameModel)), .. } => Some(*c),
                _ => None,
            })
            .collect();
        assert_eq!(frames, [Command::FrameSelection, Command::FrameModel]);
    }

    #[test]
    fn the_view_menu_offers_the_four_display_styles_one_ticked_each_with_its_key() {
        use crate::settings::DisplayStyle;
        let view = rows(&model(&facts())[2].entries);
        let styles: Vec<(DisplayStyle, String, Option<bool>, Option<Shortcut>)> = view
            .iter()
            .filter_map(|r| match r {
                Row::Item { action: Action::Command(Command::Display(s)), label, checked, shortcut, .. } => {
                    Some((*s, label.clone(), *checked, *shortcut))
                }
                _ => None,
            })
            .collect();
        let named: Vec<&str> = styles.iter().map(|(_, l, ..)| l.as_str()).collect();
        assert_eq!(named, ["Shaded", "Shaded + edges", "Wireframe", "X-ray"]);
        // The facts say X-ray: it alone is ticked.
        let ticked: Vec<DisplayStyle> = styles.iter().filter(|(_, _, on, _)| *on == Some(true)).map(|(s, ..)| *s).collect();
        assert_eq!(ticked, [DisplayStyle::XRay]);
        // Each row prints the key its command has: S, E, W, X.
        let keys: Vec<String> =
            styles.iter().map(|(.., k)| k.expect("a key").label_on(Platform::Mac)).collect();
        assert_eq!(keys, ["S", "E", "W", "X"]);
    }

    #[test]
    fn save_viewport_image_is_in_the_file_menu_beside_export() {
        let file = rows(&model(&Facts::idle())[0].entries);
        let at = |c: Command| file.iter().position(|r| matches!(r, Row::Item { action: Action::Command(x), .. } if *x == c));
        let (export, image) = (at(Command::Export).expect("Export"), at(Command::SaveViewportImage).expect("Save viewport image"));
        assert_eq!(image, export + 1);
        let Row::Item { label, shortcut, enabled, .. } = &file[image] else { panic!() };
        assert_eq!(label, "Save viewport image…");
        assert_eq!(shortcut.map(|s| s.label_on(Platform::Mac)).as_deref(), Some("Shift+Cmd+E"));
        assert!(*enabled);
        // Copy is the next row, and as available as Save.
        let copy = at(Command::CopyViewportImage).expect("Copy viewport image");
        assert_eq!(copy, image + 1);
        let Row::Item { label, shortcut, enabled: copy_enabled, .. } = &file[copy] else { panic!() };
        assert_eq!(label, "Copy viewport image");
        assert!(shortcut.is_none());
        assert_eq!(copy_enabled, enabled);
    }

    #[test]
    fn quit_asks_about_unsaved_work_as_closing_the_window_does() {
        let bar = native_bar(model(&Facts::idle()));
        let quit = rows(&bar[0].entries)
            .into_iter()
            .find_map(|r| match r {
                Row::Item { action: Action::Quit, shortcut, .. } => Some(shortcut),
                _ => None,
            })
            .expect("the application menu has Quit");
        assert_eq!(quit.map(|s| s.label_on(Platform::Mac)).as_deref(), Some("Cmd+Q"));
        // `LitorApp::perform` hands a guarded action to `guard`, and the
        // window's close button performs `Action::Quit` too.
        assert_eq!(Action::Quit.guarded(), Some(Pending::Quit));
        assert_eq!(Action::New.guarded(), Some(Pending::New));
        assert_eq!(Action::Save.guarded(), None);
    }

    #[test]
    fn keys_are_spelled_the_way_appkit_reads_them() {
        let redo = key_equivalent(shortcut_of(Command::Redo).unwrap()).unwrap();
        assert_eq!(redo, KeyEquivalent { key: "z".into(), command: true, shift: true, alt: false });
        assert_eq!(key_equivalent(shortcut_of(Command::Preferences).unwrap()).unwrap().key, ",");
        assert_eq!(key_equivalent(shortcut_of(Command::Mode(Tab::Pose)).unwrap()).unwrap().key, "2");
        assert_eq!(key_equivalent(shortcut_of(Command::ToggleContext).unwrap()).unwrap().key, "[");
        let help = key_equivalent(shortcut_of(Command::KeyboardHelp).unwrap()).unwrap();
        assert_eq!(help, KeyEquivalent { key: "\u{f704}".into(), command: false, shift: false, alt: false });
        // Every key a command has can be printed.
        for c in Command::all().into_iter().chain([Command::Palette]) {
            for s in c.shortcuts() {
                assert!(key_equivalent(*s).is_some(), "{c:?}");
            }
        }
    }
}
