//! Every action the app can be asked for by name.
//!
//! One list, read by the keyboard, the menus, the viewport's context menu and
//! the command palette, so a shortcut shown in a menu is the shortcut that
//! works and the palette can never offer something no other door leads to.
//! The architecture doc's rule — *the menu path and the keyboard shortcut must
//! call the same function* — is this file.

use crate::i18n::{lower, t, tf};
use crate::ui::kit::{self, Tip};
use litor_build::select::SelectBy;

use super::{LitorApp, Tab, Tool};
use crate::settings::DisplayStyle;

/// A key and the modifiers held with it.
///
/// `command` is Cmd on the Mac and Ctrl everywhere else; `alt` is Opt on the
/// Mac and Alt everywhere else. Ctrl on the Mac is not a shortcut modifier:
/// a key pressed with it matches nothing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Shortcut {
    pub key: egui::Key,
    pub command: bool,
    pub shift: bool,
    pub alt: bool,
}

impl Shortcut {
    pub const fn new(key: egui::Key, command: bool, shift: bool, alt: bool) -> Self {
        Self { key, command, shift, alt }
    }

    pub const fn cmd(key: egui::Key) -> Self {
        Self::new(key, true, false, false)
    }

    pub const fn cmd_shift(key: egui::Key) -> Self {
        Self::new(key, true, true, false)
    }

    pub const fn plain(key: egui::Key) -> Self {
        Self::new(key, false, false, false)
    }

    /// The key as it was pressed, or `None` when it was pressed with a
    /// modifier a shortcut cannot hold (Ctrl on the Mac).
    pub fn from_press(key: egui::Key, modifiers: egui::Modifiers) -> Option<Self> {
        if stray_ctrl(modifiers) {
            return None;
        }
        Some(Self::new(key, modifiers.command, modifiers.shift, modifiers.alt))
    }

    /// Whether it may fire while a text box has the keyboard: only with Cmd
    /// (Ctrl) held, or on a function key, so a letter typed into a name is
    /// never a command.
    pub fn survives_typing(self) -> bool {
        use egui::Key;
        self.command
            || matches!(
                self.key,
                Key::F1 | Key::F2 | Key::F3 | Key::F4 | Key::F5 | Key::F6 | Key::F7 | Key::F8 | Key::F9 | Key::F10 | Key::F11 | Key::F12
            )
    }

    /// How settings store it: `cmd+`, `shift+`, `alt+` and egui's name for
    /// the key, the same on every platform. `"cmd+shift+Z"`, `"F"`,
    /// `"cmd+Comma"`.
    pub fn to_id(self) -> String {
        let mut out = String::new();
        for (on, word) in [(self.command, "cmd+"), (self.shift, "shift+"), (self.alt, "alt+")] {
            if on {
                out.push_str(word);
            }
        }
        out.push_str(self.key.name());
        out
    }

    /// The other way: `None` for anything [`Self::to_id`] did not write.
    pub fn from_id(id: &str) -> Option<Self> {
        let mut out = Self::plain(egui::Key::A);
        let mut parts = id.trim().split('+').peekable();
        while let Some(part) = parts.next() {
            if parts.peek().is_none() {
                out.key = egui::Key::from_name(part)?;
                return Some(out);
            }
            match part {
                "cmd" => out.command = true,
                "shift" => out.shift = true,
                "alt" => out.alt = true,
                _ => return None,
            }
        }
        None
    }

    /// How a menu prints it, on this platform: "Shift+Cmd+Z" on the Mac,
    /// "Ctrl+Shift+Z" on Windows.
    pub fn label(self) -> String {
        self.label_on(crate::i18n::platform())
    }

    /// How a menu prints it on `platform`.
    pub fn label_on(self, platform: crate::i18n::Platform) -> String {
        crate::i18n::native_in(platform, crate::i18n::Lang::En, &self.mac_label()).into_owned()
    }

    /// The Mac's way of writing it, which the rest are rewritten from:
    /// Shift, Cmd, Opt, in an order `i18n::native_in` turns into Windows'
    /// "Ctrl+Alt+Shift+".
    fn mac_label(self) -> String {
        use egui::Key;
        let mut out = String::new();
        if self.shift {
            out.push_str("Shift+");
        }
        if self.command {
            out.push_str("Cmd+");
        }
        if self.alt {
            out.push_str("Opt+");
        }
        out.push_str(match self.key {
            Key::Delete => "Del",
            // The minus sign egui would print is not in every face.
            Key::Minus => "-",
            // Punctuation as itself: "Cmd+[" rather than "Cmd+OpenBracket".
            Key::Colon
            | Key::Comma
            | Key::Period
            | Key::Plus
            | Key::Equals
            | Key::Semicolon
            | Key::Backslash
            | Key::Slash
            | Key::Pipe
            | Key::Questionmark
            | Key::Exclamationmark
            | Key::OpenBracket
            | Key::CloseBracket
            | Key::OpenCurlyBracket
            | Key::CloseCurlyBracket
            | Key::Backtick => self.key.symbol_or_name(),
            Key::Quote => "'",
            key => key.name(),
        });
        out
    }

    /// Whether this was pressed with exactly these modifiers.
    pub fn matches(self, key: egui::Key, modifiers: egui::Modifiers) -> bool {
        self.key == key
            && self.command == modifiers.command
            && self.shift == modifiers.shift
            && self.alt == modifiers.alt
            && !stray_ctrl(modifiers)
    }
}

/// Ctrl held on the Mac, where it is not Cmd. (On Windows and Linux Ctrl is
/// `command`, and `mac_cmd` is never set.)
fn stray_ctrl(modifiers: egui::Modifiers) -> bool {
    modifiers.ctrl && (!modifiers.command || modifiers.mac_cmd)
}

/// The three planes a selection can be mirrored across.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    X,
    Y,
    Z,
}

impl Axis {
    pub const ALL: [Self; 3] = [Self::X, Self::Y, Self::Z];

    pub fn index(self) -> usize {
        match self {
            Self::X => 0,
            Self::Y => 1,
            Self::Z => 2,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::X => "X",
            Self::Y => "Y",
            Self::Z => "Z",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    /// Paste the copy seated where the pointer is, as a part being placed
    /// is: Shift+Cmd+V, or Paste here on the viewport's menu.
    PasteHere,
    Duplicate,
    Delete,
    SelectAll,
    Deselect,
    Select(SelectBy),
    /// Every part from the first step through the one being worked on.
    SelectThroughStep,
    /// Make a group of the selection.
    Group,
    /// Take apart the groups the selection holds.
    Ungroup,
    Hide,
    Isolate,
    /// Lock the selection against editing, or unlock it.
    Lock,
    ShowAll,
    /// Frame everything shown. Its id is still `frame_model`, so a key a
    /// builder gave it before stays with it.
    FrameModel,
    /// Frame the selection, or everything when nothing is selected: F.
    FrameSelection,
    /// Stand a tumbled view upright: take the roll out, easing there.
    LevelHorizon,
    /// Draw the viewport in perspective, or with parallel lines.
    Projection(litor_photo::Projection),
    /// Draw the parts solid, with outlines, as outlines alone, or see-through.
    Display(crate::settings::DisplayStyle),
    /// A picture of the viewport as it stands, at a size of the builder's
    /// choosing, saved as a PNG.
    SaveViewportImage,
    /// The same picture, put on the clipboard instead of in a file.
    CopyViewportImage,
    /// Mirror a copy of the selection across a plane through its centre.
    MirrorCopy(Axis),
    /// Mirror the selection itself, where it stands.
    MirrorInPlace(Axis),
    Replace,
    /// The Assistant: say what should be better, approve what it suggests.
    Assistant,
    /// The parts list: a line per part and colour, with what it costs.
    PartsList,
    /// Rotate, with the angle box beside the ring taking the keyboard.
    TurnByAngle,
    /// Every part of one colour, made another.
    ReplaceColour,
    /// Steps worked out from the model, previewed before they are applied.
    GenerateSteps,
    /// INSTRUCTIONS' Review: suggestions about the order and size of the
    /// steps and the layout of the pages, each applied only when asked.
    ReviewSteps,
    /// The selected hose's ends taken in hand to bend it, or put down.
    BendFlexible,
    /// BUILD's Measure tool, taken up or put down.
    Measure,
    /// A control point added to the hose being bent, midway along its
    /// longest stretch between two points.
    AddFlexPoint,
    /// The control point picked on the hose being bent, locked or unlocked.
    LockFlexPoint,
    NewDocument,
    Open,
    Import,
    Save,
    SaveAs,
    Preferences,
    Palette,
    /// Give the parts search the keyboard, in BUILD.
    FindParts,
    /// Choose a photograph and, if the person agrees to send it, have the AI
    /// describe the part (needs Online AI).
    FindByPhoto,
    Mode(Tab),
    AutoRig,
    OpenRigReview,
    SavePose,
    ToggleCentreOfMass,
    ToggleCollisions,
    CreateShot,
    TakePhoto,
    /// Render the ticked shots, or every shot when none is ticked.
    RenderShots,
    /// What this sitting did, and a revision to keep it.
    SyncProgress,
    /// The History drawer: every revision, compare and restore.
    History,
    /// The export center.
    Export,
    /// Frame times, timings, GPU memory and a report to copy.
    Diagnostics,
    /// What the mouse and the keys do, in every mode.
    KeyboardHelp,
    /// Show or hide the panel on the left.
    ToggleContext,
    /// Show or hide the panel on the right.
    ToggleInspector,
    /// Connect a LEFA account, or see the one connected.
    ConnectLefa,
}

impl Command {
    /// Every command, in the order the palette lists them when nothing is
    /// typed.
    pub fn all() -> Vec<Self> {
        let mut out = vec![
            Self::Undo,
            Self::Redo,
            Self::Cut,
            Self::Copy,
            Self::Paste,
            Self::PasteHere,
            Self::Duplicate,
            Self::Delete,
            Self::SelectAll,
            Self::Deselect,
        ];
        out.extend(SelectBy::SIMPLE.into_iter().map(Self::Select));
        out.push(Self::SelectThroughStep);
        out.extend([Self::Group, Self::Ungroup]);
        out.extend([Self::Hide, Self::Isolate, Self::Lock, Self::ShowAll, Self::FrameSelection, Self::FrameModel, Self::LevelHorizon]);
        out.extend(litor_photo::Projection::ALL.into_iter().map(Self::Projection));
        out.extend(crate::settings::DisplayStyle::ALL.into_iter().map(Self::Display));
        out.extend([Self::SaveViewportImage, Self::CopyViewportImage]);
        out.extend(Axis::ALL.into_iter().map(Self::MirrorCopy));
        out.extend(Axis::ALL.into_iter().map(Self::MirrorInPlace));
        out.extend([Self::Replace, Self::Assistant, Self::PartsList, Self::TurnByAngle, Self::ReplaceColour, Self::GenerateSteps, Self::ReviewSteps, Self::BendFlexible, Self::Measure]);
        out.extend([Self::AddFlexPoint, Self::LockFlexPoint]);
        out.extend([
            Self::NewDocument,
            Self::Open,
            Self::Import,
            Self::Save,
            Self::SaveAs,
            Self::Export,
            Self::History,
            Self::Preferences,
            Self::ConnectLefa,
            Self::FindParts,
            Self::FindByPhoto,
        ]);
        out.extend(Tab::ALL.into_iter().map(Self::Mode));
        out.extend([
            Self::AutoRig,
            Self::OpenRigReview,
            Self::SavePose,
            Self::ToggleCentreOfMass,
            Self::ToggleCollisions,
            Self::CreateShot,
            Self::TakePhoto,
            Self::RenderShots,
            Self::SyncProgress,
            Self::Diagnostics,
            Self::KeyboardHelp,
            Self::ToggleContext,
            Self::ToggleInspector,
        ]);
        out
    }

    pub fn label(self) -> String {
        match self {
            Self::Undo => t("Undo").into(),
            Self::Redo => t("Redo").into(),
            Self::Cut => t("Cut").into(),
            Self::Copy => t("Copy").into(),
            Self::Paste => t("Paste").into(),
            Self::PasteHere => t("Paste here").into(),
            Self::Duplicate => t("Duplicate").into(),
            Self::Delete => t("Delete").into(),
            Self::SelectAll => t("Select All").into(),
            Self::Deselect => t("Deselect").into(),
            Self::Select(by) => tf("Select {what}", &[("what", &lower(by.label()))]),
            Self::SelectThroughStep => t("Select through current step").into(),
            Self::Group => t("Group selection").into(),
            Self::Ungroup => t("Ungroup").into(),
            Self::Hide => t("Hide selection").into(),
            Self::Isolate => t("Isolate selection").into(),
            Self::Lock => t("Lock or unlock selection").into(),
            Self::ShowAll => t("Show all").into(),
            Self::FrameModel => t("Frame all").into(),
            Self::FrameSelection => t("Frame selection").into(),
            Self::LevelHorizon => t("Level the horizon").into(),
            Self::Projection(litor_photo::Projection::Perspective) => t("Perspective view").into(),
            Self::Projection(litor_photo::Projection::Orthographic) => t("Orthographic view").into(),
            Self::Display(DisplayStyle::Shaded) => t("Shaded view").into(),
            Self::Display(DisplayStyle::ShadedEdges) => t("Shaded view with edges").into(),
            Self::Display(DisplayStyle::Wireframe) => t("Wireframe view").into(),
            Self::Display(DisplayStyle::XRay) => t("X-ray view").into(),
            Self::SaveViewportImage => t("Save viewport image…").into(),
            Self::CopyViewportImage => t("Copy viewport image").into(),
            Self::MirrorCopy(axis) => tf("Mirror {axis}", &[("axis", &axis.label())]),
            Self::MirrorInPlace(axis) => tf("Mirror {axis} in place", &[("axis", &axis.label())]),
            Self::Replace => t("Replace part…").into(),
            Self::Assistant => t("Assistant").into(),
            Self::PartsList => t("Parts list").into(),
            Self::TurnByAngle => t("Turn by an angle…").into(),
            Self::ReplaceColour => t("Replace colour…").into(),
            Self::GenerateSteps => t("Generate steps…").into(),
            Self::ReviewSteps => t("Review instruction steps").into(),
            Self::BendFlexible => t("Edit flexible shape").into(),
            Self::Measure => t("Measure").into(),
            Self::AddFlexPoint => t("Add control point").into(),
            Self::LockFlexPoint => t("Lock control point").into(),
            Self::NewDocument => t("New model").into(),
            Self::Open => t("Open…").into(),
            Self::Import => t("Import…").into(),
            Self::Save => t("Save").into(),
            Self::SaveAs => t("Save As…").into(),
            Self::Preferences => t("Preferences…").into(),
            Self::Palette => t("Command palette").into(),
            Self::FindParts => t("Find a part").into(),
            Self::FindByPhoto => t("Find a part by photo…").into(),
            Self::Mode(tab) => tf("Go to {workspace}", &[("workspace", &tab.label())]),
            Self::AutoRig => t("Auto rig").into(),
            Self::OpenRigReview => t("Open rig review").into(),
            Self::SavePose => t("Save pose").into(),
            Self::ToggleCentreOfMass => t("Show centre of mass").into(),
            Self::ToggleCollisions => t("Show collisions").into(),
            Self::CreateShot => t("Create shot").into(),
            Self::TakePhoto => t("Take photo").into(),
            Self::RenderShots => t("Render selected shots").into(),
            Self::SyncProgress => t("Sync progress").into(),
            Self::History => t("History…").into(),
            Self::Export => t("Export…").into(),
            Self::Diagnostics => t("Diagnostics…").into(),
            Self::KeyboardHelp => t("Keyboard and mouse…").into(),
            Self::ToggleContext => t("Toggle context panel").into(),
            Self::ToggleInspector => t("Toggle inspector").into(),
            Self::ConnectLefa => t("Connect LEFA account…").into(),
        }
    }

    /// The keys that run it: the builder's own from Preferences when there
    /// are any, the defaults otherwise. The first is the one menus print.
    ///
    /// Every reader goes through here — the keyboard, the menus, tooltips,
    /// the palette, the shortcut table — so a key changed in Preferences is
    /// changed everywhere at once. The builder's keys are the ones
    /// [`super::keymap::install`] was last given on this thread.
    pub fn shortcuts(self) -> &'static [Shortcut] {
        super::keymap::installed(self).unwrap_or_else(|| self.default_shortcuts())
    }

    /// The keys it shipped with, whatever Preferences says.
    pub fn default_shortcuts(self) -> &'static [Shortcut] {
        use egui::Key;
        const UNDO: [Shortcut; 1] = [Shortcut::cmd(Key::Z)];
        // Cmd+Y is History, as it is in a browser; redo is Shift+Cmd+Z only.
        const REDO: [Shortcut; 1] = [Shortcut::cmd_shift(Key::Z)];
        const CUT: [Shortcut; 1] = [Shortcut::cmd(Key::X)];
        const COPY: [Shortcut; 1] = [Shortcut::cmd(Key::C)];
        const PASTE: [Shortcut; 1] = [Shortcut::cmd(Key::V)];
        const PASTE_HERE: [Shortcut; 1] = [Shortcut::cmd_shift(Key::V)];
        const DUPLICATE: [Shortcut; 1] = [Shortcut::cmd(Key::D)];
        const DELETE: [Shortcut; 2] = [Shortcut::plain(Key::Delete), Shortcut::plain(Key::Backspace)];
        const SELECT_ALL: [Shortcut; 1] = [Shortcut::cmd(Key::A)];
        const FRAME: [Shortcut; 1] = [Shortcut::plain(Key::F)];
        const FRAME_ALL: [Shortcut; 1] = [Shortcut::new(Key::F, false, true, false)];
        const SAVE: [Shortcut; 1] = [Shortcut::cmd(Key::S)];
        const SAVE_AS: [Shortcut; 1] = [Shortcut::cmd_shift(Key::S)];
        const OPEN: [Shortcut; 1] = [Shortcut::cmd(Key::O)];
        const NEW: [Shortcut; 1] = [Shortcut::cmd(Key::N)];
        const IMPORT: [Shortcut; 1] = [Shortcut::cmd(Key::I)];
        const PREFS: [Shortcut; 1] = [Shortcut::cmd(Key::Comma)];
        const HISTORY: [Shortcut; 1] = [Shortcut::cmd(Key::Y)];
        const EXPORT: [Shortcut; 1] = [Shortcut::cmd(Key::E)];
        const PALETTE: [Shortcut; 1] = [Shortcut::cmd(Key::K)];
        const FIND: [Shortcut; 1] = [Shortcut::cmd(Key::F)];
        const CONNECTED: [Shortcut; 1] = [Shortcut::cmd_shift(Key::C)];
        const MIRROR_X: [Shortcut; 1] = [Shortcut::cmd_shift(Key::M)];
        const HIDE: [Shortcut; 1] = [Shortcut::plain(Key::H)];
        const SHOW_ALL: [Shortcut; 1] = [Shortcut::cmd_shift(Key::H)];
        const REPLACE: [Shortcut; 1] = [Shortcut::cmd_shift(Key::R)];
        const ASSISTANT: [Shortcut; 1] = [Shortcut::cmd(Key::J)];
        const BUILD: [Shortcut; 1] = [Shortcut::cmd(Key::Num1)];
        const POSE: [Shortcut; 1] = [Shortcut::cmd(Key::Num2)];
        const ANALYZE: [Shortcut; 1] = [Shortcut::cmd(Key::Num3)];
        const PHOTO: [Shortcut; 1] = [Shortcut::cmd(Key::Num4)];
        const INSTRUCTIONS: [Shortcut; 1] = [Shortcut::cmd(Key::Num5)];
        const HELP: [Shortcut; 1] = [Shortcut::plain(Key::F1)];
        const CONTEXT: [Shortcut; 1] = [Shortcut::cmd(Key::OpenBracket)];
        const INSPECTOR: [Shortcut; 1] = [Shortcut::cmd(Key::CloseBracket)];
        const GROUP: [Shortcut; 1] = [Shortcut::cmd(Key::G)];
        const UNGROUP: [Shortcut; 1] = [Shortcut::cmd_shift(Key::G)];
        const MEASURE: [Shortcut; 1] = [Shortcut::plain(Key::M)];
        // S, E, W and X: the first letters of Shaded, Edges, Wireframe and
        // X-ray, none of them a tool's key.
        const SHADED: [Shortcut; 1] = [Shortcut::plain(Key::S)];
        const SHADED_EDGES: [Shortcut; 1] = [Shortcut::plain(Key::E)];
        const WIREFRAME: [Shortcut; 1] = [Shortcut::plain(Key::W)];
        const XRAY: [Shortcut; 1] = [Shortcut::plain(Key::X)];
        const VIEW_IMAGE: [Shortcut; 1] = [Shortcut::cmd_shift(Key::E)];
        const LOCK_POINT: [Shortcut; 1] = [Shortcut::plain(Key::L)];
        match self {
            Self::Undo => &UNDO,
            Self::Redo => &REDO,
            Self::Cut => &CUT,
            Self::Copy => &COPY,
            Self::Paste => &PASTE,
            Self::PasteHere => &PASTE_HERE,
            Self::Duplicate => &DUPLICATE,
            Self::Delete => &DELETE,
            Self::SelectAll => &SELECT_ALL,
            Self::FrameSelection => &FRAME,
            Self::FrameModel => &FRAME_ALL,
            Self::Save => &SAVE,
            Self::SaveAs => &SAVE_AS,
            Self::Open => &OPEN,
            Self::NewDocument => &NEW,
            Self::Import => &IMPORT,
            Self::Preferences => &PREFS,
            Self::History => &HISTORY,
            Self::Export => &EXPORT,
            Self::Palette => &PALETTE,
            Self::FindParts => &FIND,
            Self::Select(SelectBy::Connected) => &CONNECTED,
            Self::MirrorCopy(Axis::X) => &MIRROR_X,
            Self::Hide => &HIDE,
            Self::ShowAll => &SHOW_ALL,
            Self::Replace => &REPLACE,
            Self::Assistant => &ASSISTANT,
            Self::Mode(Tab::Build) => &BUILD,
            Self::Mode(Tab::Pose) => &POSE,
            Self::Mode(Tab::Analyze) => &ANALYZE,
            Self::Mode(Tab::Photo) => &PHOTO,
            Self::Mode(Tab::Instructions) => &INSTRUCTIONS,
            Self::KeyboardHelp => &HELP,
            Self::ToggleContext => &CONTEXT,
            Self::ToggleInspector => &INSPECTOR,
            Self::Group => &GROUP,
            Self::Ungroup => &UNGROUP,
            Self::Measure => &MEASURE,
            Self::Display(DisplayStyle::Shaded) => &SHADED,
            Self::Display(DisplayStyle::ShadedEdges) => &SHADED_EDGES,
            Self::Display(DisplayStyle::Wireframe) => &WIREFRAME,
            Self::Display(DisplayStyle::XRay) => &XRAY,
            Self::SaveViewportImage => &VIEW_IMAGE,
            Self::LockFlexPoint => &LOCK_POINT,
            _ => &[],
        }
    }

    /// The first key, as this platform writes it.
    pub fn shortcut_label(self) -> String {
        self.shortcut_label_on(crate::i18n::platform())
    }

    pub fn shortcut_label_on(self, platform: crate::i18n::Platform) -> String {
        self.shortcuts().first().map(|s| s.label_on(platform)).unwrap_or_default()
    }

    /// A tooltip with the key after it: "Preferences · Cmd+,", or just
    /// "Preferences" when nothing is bound. `text` is already translated.
    pub fn with_key(self, text: &str) -> String {
        let key = self.shortcut_label();
        if key.is_empty() { text.to_owned() } else { format!("{text} · {key}") }
    }

    /// Every command a key can be given to: the palette's list and the
    /// palette itself.
    pub fn rebindable() -> Vec<Self> {
        let mut out = Self::all();
        out.push(Self::Palette);
        out
    }

    /// The name settings store its keys under. Never an index: a command
    /// added or moved must not hand a builder's key to its neighbour.
    pub fn id(self) -> &'static str {
        match self {
            Self::Undo => "undo",
            Self::Redo => "redo",
            Self::Cut => "cut",
            Self::Copy => "copy",
            Self::Paste => "paste",
            Self::PasteHere => "paste_here",
            Self::Duplicate => "duplicate",
            Self::Delete => "delete",
            Self::SelectAll => "select_all",
            Self::Deselect => "deselect",
            Self::Select(by) => match by {
                SelectBy::Colour => "select.colour",
                SelectBy::Type => "select.type",
                SelectBy::TypeAndColour => "select.type_and_colour",
                SelectBy::Connected => "select.connected",
                SelectBy::Submodel => "select.submodel",
                SelectBy::Step => "select.step",
                SelectBy::Visible => "select.visible",
                SelectBy::Hidden => "select.hidden",
                SelectBy::RigidBody => "select.rigid_body",
                SelectBy::JointBranch => "select.joint_branch",
                SelectBy::StepRange { .. } => "select.step_range",
            },
            Self::SelectThroughStep => "select_through_step",
            Self::Group => "group",
            Self::Ungroup => "ungroup",
            Self::Hide => "hide",
            Self::Isolate => "isolate",
            Self::Lock => "lock",
            Self::ShowAll => "show_all",
            Self::FrameModel => "frame_model",
            Self::FrameSelection => "frame_selection",
            Self::LevelHorizon => "level_horizon",
            Self::Projection(litor_photo::Projection::Perspective) => "view.perspective",
            Self::Projection(litor_photo::Projection::Orthographic) => "view.orthographic",
            Self::Display(DisplayStyle::Shaded) => "view.display.shaded",
            Self::Display(DisplayStyle::ShadedEdges) => "view.display.shaded_edges",
            Self::Display(DisplayStyle::Wireframe) => "view.display.wireframe",
            Self::Display(DisplayStyle::XRay) => "view.display.xray",
            Self::SaveViewportImage => "save_viewport_image",
            Self::CopyViewportImage => "copy_viewport_image",
            Self::MirrorCopy(Axis::X) => "mirror_copy.x",
            Self::MirrorCopy(Axis::Y) => "mirror_copy.y",
            Self::MirrorCopy(Axis::Z) => "mirror_copy.z",
            Self::MirrorInPlace(Axis::X) => "mirror_in_place.x",
            Self::MirrorInPlace(Axis::Y) => "mirror_in_place.y",
            Self::MirrorInPlace(Axis::Z) => "mirror_in_place.z",
            Self::Replace => "replace_part",
            Self::Assistant => "assistant",
            Self::PartsList => "parts_list",
            Self::TurnByAngle => "turn_by_angle",
            Self::ReplaceColour => "replace_colour",
            Self::GenerateSteps => "generate_steps",
            Self::ReviewSteps => "review_steps",
            Self::BendFlexible => "edit_flexible_shape",
            Self::Measure => "measure",
            Self::AddFlexPoint => "add_control_point",
            Self::LockFlexPoint => "lock_control_point",
            Self::NewDocument => "new_model",
            Self::Open => "open",
            Self::Import => "import",
            Self::Save => "save",
            Self::SaveAs => "save_as",
            Self::Preferences => "preferences",
            Self::Palette => "command_palette",
            Self::FindParts => "find_parts",
            Self::FindByPhoto => "find_by_photo",
            Self::Mode(Tab::Build) => "mode.build",
            Self::Mode(Tab::Pose) => "mode.pose",
            Self::Mode(Tab::Analyze) => "mode.analyze",
            Self::Mode(Tab::Photo) => "mode.photo",
            Self::Mode(Tab::Instructions) => "mode.instructions",
            Self::AutoRig => "auto_rig",
            Self::OpenRigReview => "open_rig_review",
            Self::SavePose => "save_pose",
            Self::ToggleCentreOfMass => "toggle_centre_of_mass",
            Self::ToggleCollisions => "toggle_collisions",
            Self::CreateShot => "create_shot",
            Self::TakePhoto => "take_photo",
            Self::RenderShots => "render_shots",
            Self::SyncProgress => "sync_progress",
            Self::History => "history",
            Self::Export => "export",
            Self::Diagnostics => "diagnostics",
            Self::KeyboardHelp => "keyboard_help",
            Self::ToggleContext => "toggle_context",
            Self::ToggleInspector => "toggle_inspector",
            Self::ConnectLefa => "connect_lefa",
        }
    }

    /// The command stored under `id`, if it is one a key can be given to.
    pub fn from_id(id: &str) -> Option<Self> {
        Self::rebindable().into_iter().find(|c| c.id() == id)
    }

    /// The workspace its key is live in, for the shortcut table's conflict
    /// check and the palette's tag. Anything not named is global.
    pub fn scope(self) -> crate::ui::shortcuts::Scope {
        use crate::ui::shortcuts::Scope;
        match self {
            Self::SelectThroughStep
            | Self::MirrorCopy(_)
            | Self::MirrorInPlace(_)
            | Self::Replace
            | Self::Assistant
            | Self::PartsList
            | Self::TurnByAngle
            | Self::ReplaceColour
            | Self::GenerateSteps
            | Self::BendFlexible
            | Self::Measure
            | Self::AddFlexPoint
            | Self::LockFlexPoint => Scope::Build,
            Self::AutoRig | Self::OpenRigReview | Self::SavePose => Scope::Pose,
            Self::ToggleCentreOfMass | Self::ToggleCollisions => Scope::Analyze,
            Self::CreateShot | Self::TakePhoto | Self::RenderShots => Scope::Photo,
            _ => Scope::Global,
        }
    }

    /// Whether it works from anywhere, even with a text box focused.
    ///
    /// The palette and the preferences have to open from wherever the
    /// keyboard is; everything else must not fire while a name is typed.
    pub fn is_global(self) -> bool {
        matches!(
            self,
            Self::Palette | Self::FindParts | Self::Preferences | Self::Save | Self::SaveAs | Self::Open | Self::KeyboardHelp
        )
    }
}

impl LitorApp {
    /// Whether a command can do anything right now.
    pub(super) fn can_run(&self, command: Command) -> bool {
        self.blocked(command).is_none()
    }

    /// Why a command cannot run right now, in words a greyed-out control can
    /// show on hover. `None` when it can.
    pub(super) fn blocked(&self, command: Command) -> Option<&'static str> {
        const SELECT_FIRST: &str = "Select one or more parts first";
        let any = !self.selection.is_empty();
        let building = self.tab == Tab::Build;
        let ok = |can: bool, why: &'static str| (!can).then_some(t(why));
        // INSTRUCTIONS looks at the model and never changes its parts: that
        // goes through Edit in BUILD.
        if self.tab == Tab::Instructions
            && matches!(
                command,
                Command::Cut
                    | Command::Paste
                    | Command::PasteHere
                    | Command::Duplicate
                    | Command::Delete
                    | Command::Hide
                    | Command::Isolate
                    | Command::Lock
                    | Command::Group
                    | Command::Ungroup
                    | Command::MirrorCopy(_)
                    | Command::MirrorInPlace(_)
                    | Command::Replace
                    | Command::Assistant
                    | Command::PartsList
                    | Command::TurnByAngle
                    | Command::ReplaceColour
            )
        {
            return Some(t("Instructions never change the model · Edit in BUILD"));
        }
        match command {
            Command::Undo => ok(self.undo_log.can_undo(&self.workspace), "Nothing to undo"),
            Command::Redo => ok(self.undo_log.can_redo(&self.workspace), "Nothing to redo"),
            Command::Cut | Command::Copy | Command::Duplicate | Command::Delete => ok(any, SELECT_FIRST),
            Command::Paste => ok(!self.clipboard.is_empty(), "Copy or cut some parts first"),
            Command::PasteHere if self.clipboard.is_empty() => Some(t("Copy or cut some parts first")),
            Command::PasteHere => ok(building, "Only in Build"),
            Command::Hide | Command::Isolate | Command::Lock | Command::Deselect => ok(any, SELECT_FIRST),
            Command::Group => ok(any, SELECT_FIRST),
            Command::Ungroup => {
                if !any {
                    Some(t(SELECT_FIRST))
                } else {
                    let ids: Vec<_> = self.selection.iter().collect();
                    ok(!self.workspace.groups_of_selection(&ids).is_empty(), "The selection is in no group")
                }
            }
            Command::Select(by) => ok(!by.needs_seed() || any, "Select a part to start from first"),
            Command::ShowAll => ok(self.workspace.hidden_count() > 0, "Nothing is hidden"),
            Command::MirrorCopy(_) | Command::MirrorInPlace(_) | Command::Replace | Command::TurnByAngle => {
                if self.loading.is_some() {
                    Some(t("Still reading the part library"))
                } else if !building {
                    Some(t("Only in Build"))
                } else {
                    ok(any, SELECT_FIRST)
                }
            }
            Command::ReplaceColour | Command::GenerateSteps => {
                if self.loading.is_some() {
                    Some(t("Still reading the part library"))
                } else {
                    ok(!self.workspace.model().is_empty(), "The model has no parts yet")
                }
            }
            Command::ReviewSteps => (!self.manual_is_open()).then(|| t("Open an instruction document first")),
            Command::FindByPhoto => self.loading.is_some().then(|| t("Still reading the part library")),
            Command::Assistant => {
                if self.loading.is_some() {
                    Some(t("Still reading the part library"))
                } else if !building {
                    Some(t("Only in Build"))
                } else {
                    ok(!self.workspace.model().is_empty(), "The model has no parts yet")
                }
            }
            Command::PartsList => {
                if self.loading.is_some() {
                    Some(t("Still reading the part library"))
                } else if !building {
                    Some(t("Only in Build"))
                } else {
                    ok(!self.workspace.model().is_empty(), "The model has no parts yet")
                }
            }
            Command::Measure => (!building).then(|| t("Only in Build")),
            Command::Display(_) => self.tab.is_photo().then(|| t("PHOTO always draws the photograph shaded")),
            Command::SaveViewportImage | Command::CopyViewportImage => self.viewport_image_blocked(),
            Command::BendFlexible => {
                if !building {
                    Some(t("Only in Build"))
                } else {
                    let hose = self.selected_flexible().is_some_and(|f| litor_build::bend::bends(f.kind));
                    ok(hose || self.bend.is_some(), "Select a hose first, then bend it")
                }
            }
            Command::AddFlexPoint => ok(building && self.bend.is_some(), "Bend a hose first"),
            Command::LockFlexPoint => ok(building && self.bend_point().is_some(), "Pick a control point on the hose first"),
            Command::SavePose => ok(!self.pose.is_empty(), "Move a joint first: the pose is the rest pose"),
            Command::RenderShots => {
                if self.batch.is_some() {
                    Some(t("A batch is already rendering"))
                } else {
                    ok(!self.shots.is_empty(), "Save a shot first")
                }
            }
            _ => None,
        }
    }

    /// Do it.
    pub(super) fn run(&mut self, command: Command) {
        if !self.can_run(command) {
            return;
        }
        // Home stands in front of the workspace: only what makes sense there
        // gets through. See `app/home.rs`.
        if self.home_intercepts(command) {
            return;
        }
        match command {
            Command::Undo => self.undo(false),
            Command::Redo => self.undo(true),
            Command::Cut => self.cut_selection(),
            Command::Copy => self.copy_selection(),
            Command::Paste => self.paste_clipboard(),
            Command::PasteHere => self.paste_here(self.pointer_ray),
            Command::Duplicate => self.duplicate_selection(),
            // Bending, Delete takes the control point picked, not the hose.
            Command::Delete if self.bend_point().is_some() => self.bend_delete_point(),
            Command::Delete => self.delete_selection(),
            Command::SelectAll => self.select_all(),
            Command::Deselect => self.selection.clear(),
            Command::Select(by) => self.grow_selection(by),
            Command::SelectThroughStep => {
                let to = self.workspace.model().step_index(self.current_step).unwrap_or(0);
                self.grow_selection(SelectBy::StepRange { from: 0, to });
            }
            Command::Group => self.group_selection(),
            Command::Ungroup => self.ungroup_selection(),
            Command::Hide => self.hide_selection(),
            Command::Isolate => self.isolate_selection(),
            Command::Lock => self.toggle_lock_selection(),
            Command::ShowAll => {
                let n = self.workspace.show_all();
                self.status = crate::i18n::plural(n, "Showing {n} part again.", "Showing {n} parts again.");
            }
            Command::FrameModel => self.frame_model(),
            Command::FrameSelection => self.frame_selection(),
            Command::LevelHorizon => self.level_horizon(),
            Command::Projection(projection) => self.set_projection(projection),
            Command::Display(style) => self.set_display(style),
            Command::SaveViewportImage => self.open_viewport_image(),
            Command::CopyViewportImage => self.copy_viewport_image(),
            Command::MirrorCopy(axis) => self.mirror_selection(axis, true),
            Command::MirrorInPlace(axis) => self.mirror_selection(axis, false),
            Command::Replace => self.open_replace(),
            Command::Assistant => self.open_assistant(),
            Command::PartsList => self.open_parts_list(),
            Command::TurnByAngle => {
                if self.tool != Tool::Rotate {
                    self.set_tool(Tool::Rotate);
                }
                self.turn_entry.focus = true;
            }
            Command::ReplaceColour => self.open_replace_colour(None),
            Command::GenerateSteps => self.open_generate_steps(),
            Command::ReviewSteps => self.open_instruction_review(),
            Command::BendFlexible => {
                if self.bend.is_some() {
                    self.stop_bend();
                } else {
                    self.start_bend();
                }
            }
            Command::Measure => {
                if self.bend.is_some() {
                    self.stop_bend();
                }
                let tool = if self.tool == Tool::Measure { Tool::Select } else { Tool::Measure };
                self.set_tool(tool);
            }
            Command::AddFlexPoint => self.bend_add_point(None),
            Command::LockFlexPoint => self.bend_toggle_lock(None),
            Command::NewDocument => self.guard(super::Pending::New),
            Command::Open => self.open_project(),
            Command::Import => self.pick_and_import(),
            Command::Save => self.save_project(),
            Command::SaveAs => self.save_project_as(),
            Command::Preferences => self.settings_window.open = !self.settings_window.open,
            Command::ConnectLefa => {
                use super::lefa::LefaAction;
                // Connected, the account's page is where it is seen.
                let action = if self.lefa.is_connected() { LefaAction::OpenPreferences } else { LefaAction::Connect };
                self.lefa.request(action);
            }
            Command::Palette => self.palette.toggle(),
            Command::FindParts => {
                self.tab = Tab::Build;
                self.build_draft.left_tab = crate::ui::build::LeftTab::Parts;
                self.settings.viewport.show_context = true;
                self.focus_parts_search = true;
            }
            Command::FindByPhoto => self.ai_find_by_photo(),
            Command::Mode(tab) => self.tab = tab,
            Command::AutoRig => {
                self.tab = Tab::Pose;
                self.rebuild_rig();
            }
            Command::OpenRigReview => {
                self.tab = Tab::Pose;
                self.pose_draft.show_review = true;
            }
            Command::SavePose => {
                self.tab = Tab::Pose;
                if self.pose_draft.pose_name.trim().is_empty() {
                    self.pose_draft.pose_name = tf("Pose {n}", &[("n", &(self.poses.poses.len() + 1))]);
                }
                self.pose_action(crate::ui::pose::PoseAction::SavePose);
            }
            Command::ToggleCentreOfMass => {
                let on = &mut self.settings.viewport.show_centre_of_mass;
                *on = !*on;
            }
            Command::ToggleCollisions => {
                let on = &mut self.settings.viewport.show_collisions;
                *on = !*on;
                if *on {
                    self.refresh_inspection();
                    // A large model is checked on a worker: say so rather
                    // than count the last revision's pairs.
                    let revision = self.workspace.revision();
                    self.status = match &self.inspection {
                        Some((at, i)) if *at == revision => {
                            crate::i18n::plural(i.collisions.len(), "{n} colliding pair.", "{n} colliding pairs.")
                        }
                        _ => crate::i18n::t("Checking for overlaps…").into(),
                    };
                }
            }
            Command::CreateShot => {
                self.tab = Tab::Photo;
                self.shot_action(crate::ui::photo::ShotAction::Capture);
            }
            Command::SyncProgress => self.session.open = true,
            Command::History => self.toggle_history(),
            Command::Export if self.tab == Tab::Instructions && self.manual_is_open() => self.open_manual_export(),
            Command::Export => self.open_export(),
            Command::Diagnostics => self.diag.open = true,
            Command::KeyboardHelp => self.help_open = !self.help_open,
            Command::ToggleContext => {
                self.settings.viewport.show_context = !self.settings.viewport.show_context;
            }
            Command::ToggleInspector => {
                self.settings.viewport.show_inspector = !self.settings.viewport.show_inspector;
            }
            Command::RenderShots => {
                self.tab = Tab::Photo;
                let ticked: Vec<usize> = self.photo_draft.batch.iter().copied().collect();
                let shots = if ticked.is_empty() { (0..self.shots.len()).collect() } else { ticked };
                self.start_batch(shots);
            }
            Command::TakePhoto => {
                self.tab = Tab::Photo;
                self.take_photo();
            }
        }
    }

    /// Run whatever command the keys just pressed belong to.
    ///
    /// `typing` is whether a text box has the keyboard, in which case only
    /// the global commands are listened for.
    pub(super) fn run_shortcuts(&mut self, ctx: &egui::Context, typing: bool) {
        // A key being recorded in Preferences is a key being chosen, not
        // pressed. (`capture_shortcut` has taken it already; this is the
        // belt to that braces.)
        if self.settings_window.keys.is_recording() {
            return;
        }
        let pressed: Vec<(egui::Key, egui::Modifiers)> = ctx.input(|i| {
            i.events
                .iter()
                .filter_map(|e| match e {
                    egui::Event::Key { key, pressed: true, modifiers, repeat: false, .. } => {
                        Some((*key, *modifiers))
                    }
                    _ => None,
                })
                .collect()
        });
        for (key, modifiers) in pressed {
            let found = Command::rebindable().into_iter().find_map(|c| {
                c.shortcuts().iter().find(|s| s.matches(key, modifiers)).map(|s| (c, *s))
            });
            // While a name is typed only the global commands listen, and only
            // on a key no one types: a global command given a plain letter
            // must not fire on that letter in a text box.
            if let Some((command, shortcut)) = found
                && (!typing || (command.is_global() && shortcut.survives_typing()))
            {
                // Placing a part, Delete means nothing to put down; the key
                // belongs to the selection only while selecting.
                if command == Command::Delete && self.tool == Tool::Place {
                    continue;
                }
                // With nothing selected there is nothing to delete, so Del
                // picks up the Delete tool from the strip instead.
                if command == Command::Delete
                    && self.selection.is_empty()
                    && self.tab == Tab::Build
                    && !self.palette.open
                {
                    self.set_tool(Tool::Delete);
                    continue;
                }
                self.run(command);
            }
        }
    }


    /// A menu row for a command: its label, its shortcut, greyed when it
    /// cannot run. Returns whether it was clicked.
    pub(super) fn command_item(&self, ui: &mut egui::Ui, command: Command) -> bool {
        let button = kit::Button::new(command.label()).shortcut_text(command.shortcut_label());
        let blocked = self.blocked(command);
        ui.add_enabled(blocked.is_none(), button)
            .disabled_tip(blocked.unwrap_or_default())
            .clicked()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::i18n::Platform;

    #[test]
    fn no_two_commands_share_a_shortcut() {
        let mut seen: Vec<(Shortcut, Command)> = Vec::new();
        for command in Command::all().into_iter().chain([Command::Palette]) {
            for s in command.shortcuts() {
                if let Some((_, other)) = seen.iter().find(|(t, _)| t == s) {
                    panic!("{} is both {:?} and {:?}", s.label(), other, command);
                }
                seen.push((*s, command));
            }
        }
    }

    #[test]
    fn a_shortcut_needs_its_exact_modifiers() {
        let redo = Shortcut::cmd_shift(egui::Key::Z);
        let mods = |command, shift| egui::Modifiers { command, shift, mac_cmd: command, ..Default::default() };
        assert!(redo.matches(egui::Key::Z, mods(true, true)));
        assert!(!redo.matches(egui::Key::Z, mods(true, false)), "Cmd+Z is undo, not redo");
        assert_eq!(redo.label_on(Platform::Mac), "Shift+Cmd+Z");
        assert_eq!(redo.label_on(Platform::Windows), "Ctrl+Shift+Z");
    }

    #[test]
    fn cmd_k_is_the_palette_and_cmd_f_finds_a_part() {
        assert_eq!(Command::Palette.shortcut_label_on(Platform::Mac), "Cmd+K");
        assert_eq!(Command::FindParts.shortcut_label_on(Platform::Mac), "Cmd+F");
        // Plain F frames the selection (or the model, with none); Shift+F
        // everything; only Cmd+F goes to the search.
        assert_eq!(Command::FrameSelection.shortcut_label_on(Platform::Mac), "F");
        assert_eq!(Command::FrameModel.shortcut_label_on(Platform::Mac), "Shift+F");
        // From a text box too: the search is a text box.
        assert!(Command::FindParts.is_global());
    }

    #[test]
    fn cmd_g_groups_and_shift_cmd_g_ungroups_and_plain_g_stays_the_move_tool() {
        assert_eq!(Command::Group.shortcut_label_on(Platform::Mac), "Cmd+G");
        assert_eq!(Command::Ungroup.shortcut_label_on(Platform::Mac), "Shift+Cmd+G");
        let plain = egui::Modifiers::default();
        assert!(
            !Command::all().iter().any(|c| c.shortcuts().iter().any(|s| s.matches(egui::Key::G, plain))),
            "G alone picks up Move"
        );
    }

    #[test]
    fn windows_and_linux_write_every_key_with_ctrl() {
        assert_eq!(Command::Palette.shortcut_label_on(Platform::Windows), "Ctrl+K");
        assert_eq!(Command::Ungroup.shortcut_label_on(Platform::Windows), "Ctrl+Shift+G");
        assert_eq!(Command::Preferences.shortcut_label_on(Platform::Windows), "Ctrl+,");
        assert_eq!(Command::FrameSelection.shortcut_label_on(Platform::Windows), "F");
        for platform in [Platform::Windows, Platform::Linux] {
            for command in Command::all().into_iter().chain([Command::Palette]) {
                for s in command.shortcuts() {
                    let label = s.label_on(platform);
                    assert!(!label.contains("Cmd") && !label.contains("Opt"), "{command:?} is {label} on {platform:?}");
                    if s.command {
                        assert!(label.starts_with("Ctrl+"), "{command:?} is {label} on {platform:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_command_has_a_name() {
        for command in Command::all() {
            assert!(!command.label().is_empty(), "{command:?}");
        }
    }
}
