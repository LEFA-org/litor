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

/// A key and the modifiers held with it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Shortcut {
    pub key: egui::Key,
    pub command: bool,
    pub shift: bool,
}

impl Shortcut {
    const fn cmd(key: egui::Key) -> Self {
        Self { key, command: true, shift: false }
    }

    const fn cmd_shift(key: egui::Key) -> Self {
        Self { key, command: true, shift: true }
    }

    const fn plain(key: egui::Key) -> Self {
        Self { key, command: false, shift: false }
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

    /// The Mac's way of writing it, which the rest are rewritten from.
    fn mac_label(self) -> String {
        let mut out = String::new();
        if self.shift {
            out.push_str("Shift+");
        }
        if self.command {
            out.push_str("Cmd+");
        }
        out.push_str(match self.key {
            egui::Key::Delete => "Del",
            egui::Key::Comma => ",",
            key => key.name(),
        });
        out
    }

    /// Whether this was pressed with exactly these modifiers.
    pub fn matches(self, key: egui::Key, modifiers: egui::Modifiers) -> bool {
        self.key == key && self.command == modifiers.command && self.shift == modifiers.shift
    }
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
    ShowAll,
    FrameModel,
    /// Mirror a copy of the selection across a plane through its centre.
    MirrorCopy(Axis),
    /// Mirror the selection itself, where it stands.
    MirrorInPlace(Axis),
    Replace,
    NewDocument,
    Open,
    Import,
    Save,
    SaveAs,
    Preferences,
    Palette,
    /// Give the parts search the keyboard, in BUILD.
    FindParts,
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
            Self::Duplicate,
            Self::Delete,
            Self::SelectAll,
            Self::Deselect,
        ];
        out.extend(SelectBy::SIMPLE.into_iter().map(Self::Select));
        out.push(Self::SelectThroughStep);
        out.extend([Self::Group, Self::Ungroup]);
        out.extend([Self::Hide, Self::Isolate, Self::ShowAll, Self::FrameModel]);
        out.extend(Axis::ALL.into_iter().map(Self::MirrorCopy));
        out.extend(Axis::ALL.into_iter().map(Self::MirrorInPlace));
        out.push(Self::Replace);
        out.extend([
            Self::NewDocument,
            Self::Open,
            Self::Import,
            Self::Save,
            Self::SaveAs,
            Self::Export,
            Self::History,
            Self::Preferences,
            Self::FindParts,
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
            Self::ShowAll => t("Show all").into(),
            Self::FrameModel => t("Frame model").into(),
            Self::MirrorCopy(axis) => tf("Mirror {axis}", &[("axis", &axis.label())]),
            Self::MirrorInPlace(axis) => tf("Mirror {axis} in place", &[("axis", &axis.label())]),
            Self::Replace => t("Replace part…").into(),
            Self::NewDocument => t("New model").into(),
            Self::Open => t("Open…").into(),
            Self::Import => t("Import…").into(),
            Self::Save => t("Save").into(),
            Self::SaveAs => t("Save As…").into(),
            Self::Preferences => t("Preferences…").into(),
            Self::Palette => t("Command palette").into(),
            Self::FindParts => t("Find a part").into(),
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
        }
    }

    /// The keys that run it. The first is the one menus print.
    pub fn shortcuts(self) -> &'static [Shortcut] {
        use egui::Key;
        const UNDO: [Shortcut; 1] = [Shortcut::cmd(Key::Z)];
        // Cmd+Y is History, as it is in a browser; redo is Shift+Cmd+Z only.
        const REDO: [Shortcut; 1] = [Shortcut::cmd_shift(Key::Z)];
        const CUT: [Shortcut; 1] = [Shortcut::cmd(Key::X)];
        const COPY: [Shortcut; 1] = [Shortcut::cmd(Key::C)];
        const PASTE: [Shortcut; 1] = [Shortcut::cmd(Key::V)];
        const DUPLICATE: [Shortcut; 1] = [Shortcut::cmd(Key::D)];
        const DELETE: [Shortcut; 2] = [Shortcut::plain(Key::Delete), Shortcut::plain(Key::Backspace)];
        const SELECT_ALL: [Shortcut; 1] = [Shortcut::cmd(Key::A)];
        const FRAME: [Shortcut; 1] = [Shortcut::plain(Key::F)];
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
        match self {
            Self::Undo => &UNDO,
            Self::Redo => &REDO,
            Self::Cut => &CUT,
            Self::Copy => &COPY,
            Self::Paste => &PASTE,
            Self::Duplicate => &DUPLICATE,
            Self::Delete => &DELETE,
            Self::SelectAll => &SELECT_ALL,
            Self::FrameModel => &FRAME,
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

    /// The workspace its key is live in, for the shortcut table's conflict
    /// check and the palette's tag. Anything not named is global.
    pub fn scope(self) -> crate::ui::shortcuts::Scope {
        use crate::ui::shortcuts::Scope;
        match self {
            Self::SelectThroughStep
            | Self::MirrorCopy(_)
            | Self::MirrorInPlace(_)
            | Self::Replace => Scope::Build,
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
                    | Command::Duplicate
                    | Command::Delete
                    | Command::Hide
                    | Command::Isolate
                    | Command::Group
                    | Command::Ungroup
                    | Command::MirrorCopy(_)
                    | Command::MirrorInPlace(_)
                    | Command::Replace
            )
        {
            return Some(t("Instructions never change the model · Edit in BUILD"));
        }
        match command {
            Command::Undo => ok(self.undo_log.can_undo(&self.workspace), "Nothing to undo"),
            Command::Redo => ok(self.undo_log.can_redo(&self.workspace), "Nothing to redo"),
            Command::Cut | Command::Copy | Command::Duplicate | Command::Delete => ok(any, SELECT_FIRST),
            Command::Paste => ok(!self.clipboard.is_empty(), "Copy or cut some parts first"),
            Command::Hide | Command::Isolate | Command::Deselect => ok(any, SELECT_FIRST),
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
            Command::MirrorCopy(_) | Command::MirrorInPlace(_) | Command::Replace => {
                if self.loading.is_some() {
                    Some(t("Still reading the part library"))
                } else if !building {
                    Some(t("Only in Build"))
                } else {
                    ok(any, SELECT_FIRST)
                }
            }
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
            Command::Duplicate => self.duplicate_selection(),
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
            Command::ShowAll => {
                let n = self.workspace.show_all();
                self.status = crate::i18n::plural(n, "Showing {n} part again.", "Showing {n} parts again.");
            }
            Command::FrameModel => self.frame_model(),
            Command::MirrorCopy(axis) => self.mirror_selection(axis, true),
            Command::MirrorInPlace(axis) => self.mirror_selection(axis, false),
            Command::Replace => self.open_replace(),
            Command::NewDocument => self.guard(super::Pending::New),
            Command::Open => self.open_project(),
            Command::Import => self.pick_and_import(),
            Command::Save => self.save_project(),
            Command::SaveAs => self.save_project_as(),
            Command::Preferences => self.settings_window.open = !self.settings_window.open,
            Command::Palette => self.palette.toggle(),
            Command::FindParts => {
                self.tab = Tab::Build;
                self.build_draft.left_tab = crate::ui::build::LeftTab::Parts;
                self.settings.viewport.show_context = true;
                self.focus_parts_search = true;
            }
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
                    let n = self.inspection.as_ref().map_or(0, |(_, i)| i.collisions.len());
                    self.status = crate::i18n::plural(n, "{n} colliding pair.", "{n} colliding pairs.");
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
            let found = Command::all()
                .into_iter()
                .chain([Command::Palette])
                .find(|c| c.shortcuts().iter().any(|s| s.matches(key, modifiers)));
            if let Some(command) = found
                && (!typing || command.is_global())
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
        // Plain F frames the model; only Cmd+F goes to the search.
        assert_eq!(Command::FrameModel.shortcut_label_on(Platform::Mac), "F");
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
        assert_eq!(Command::FrameModel.shortcut_label_on(Platform::Windows), "F");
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
