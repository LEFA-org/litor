//! The shortcut table, as Preferences > Input and the command palette read
//! it: every command with its workspace and its keys, and the pairs that
//! would fight over a key.
//!
//! The rows come from `app::command`, so the table cannot list a key the
//! keyboard does not answer to. Conflicts are worked out over plain rows,
//! not over `Command`, so a test can hand in a table that has one.

use egui::{Color32, Sense, Ui, vec2};

use crate::app::command::Command;
use crate::i18n::t;
use crate::theme;

/// Where a shortcut works: everywhere, or in one workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    Global,
    Build,
    Pose,
    Analyze,
    Photo,
}

impl Scope {
    pub const ALL: [Self; 5] = [Self::Global, Self::Build, Self::Pose, Self::Analyze, Self::Photo];

    /// How a table column writes it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Global => t("Global"),
            Self::Build => t("Build"),
            Self::Pose => t("Pose"),
            Self::Analyze => t("Analyze"),
            Self::Photo => t("Photo"),
        }
    }

    /// How the palette tags a row: the workspace names are written in
    /// capitals everywhere else in the app.
    pub fn tag(self) -> &'static str {
        match self {
            Self::Global => "",
            Self::Build => t("BUILD"),
            Self::Pose => t("POSE"),
            Self::Analyze => t("ANALYZE"),
            Self::Photo => t("PHOTO"),
        }
    }

    /// Whether a key bound in both places could be meant for either. A
    /// global key is live in every workspace; two workspaces never are at
    /// once.
    pub fn overlaps(self, other: Self) -> bool {
        self == other || self == Self::Global || other == Self::Global
    }
}

/// One line of the table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ShortcutRow {
    pub action: String,
    pub scope: Scope,
    /// Every key that runs it, the one menus print first. Empty for a
    /// command with no key.
    pub keys: Vec<String>,
    /// The command's id (`Command::id`), for Preferences to change its keys
    /// by; empty for a row a test made up.
    pub id: &'static str,
    /// Whether the keys are the builder's own rather than the defaults.
    pub changed: bool,
}

impl ShortcutRow {
    pub fn new(action: impl Into<String>, scope: Scope, keys: &[&str]) -> Self {
        Self {
            action: action.into(),
            scope,
            keys: keys.iter().map(|k| (*k).to_owned()).collect(),
            id: "",
            changed: false,
        }
    }

    /// Whether a search box's words find this row, by action or by key.
    pub fn matches(&self, query: &str) -> bool {
        let query = query.trim().to_lowercase();
        if query.is_empty() {
            return true;
        }
        self.action.to_lowercase().contains(&query) || self.keys.iter().any(|k| k.to_lowercase().contains(&query))
    }
}

/// Two rows that answer to the same key where both are live.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Conflict {
    pub key: String,
    /// Indices into the table, the earlier first.
    pub first: usize,
    pub second: usize,
}

/// Every pair of rows bound to one key in overlapping scopes.
pub fn conflicts(rows: &[ShortcutRow]) -> Vec<Conflict> {
    let mut out = Vec::new();
    for (i, a) in rows.iter().enumerate() {
        for (j, b) in rows.iter().enumerate().skip(i + 1) {
            if !a.scope.overlaps(b.scope) {
                continue;
            }
            if let Some(key) = a.keys.iter().find(|k| b.keys.contains(k)) {
                out.push(Conflict { key: key.clone(), first: i, second: j });
            }
        }
    }
    out
}

/// The table the app runs on: every command, with the keys it answers to
/// now, and none for a command that has none — which Preferences can give
/// one.
pub fn rows() -> Vec<ShortcutRow> {
    Command::rebindable()
        .into_iter()
        .map(|c| ShortcutRow {
            action: c.label(),
            scope: c.scope(),
            keys: c.shortcuts().iter().map(|s| s.label()).collect(),
            id: c.id(),
            changed: c.shortcuts() != c.default_shortcuts(),
        })
        .collect()
}

/// A key drawn as a key: its label in a small outlined box.
pub fn keycap(ui: &mut Ui, text: &str) -> egui::Response {
    keycap_tinted(ui, text, theme::ink_muted())
}

/// How much room [`keycap`] takes for `text`.
pub fn keycap_size(ui: &Ui, text: &str) -> egui::Vec2 {
    let text = &*crate::i18n::native(text);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
    vec2((galley.size().x + 2.0 * theme::space::SM).max(20.0), 20.0)
}

pub fn keycap_tinted(ui: &mut Ui, text: &str, ink: Color32) -> egui::Response {
    let size = keycap_size(ui, text);
    let text = &*crate::i18n::native(text);
    let font = egui::FontId::proportional(theme::text::LABEL);
    let galley = ui.painter().layout_no_wrap(text.to_owned(), font, ink);
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect(rect, theme::radius::ITEM, theme::canvas(), egui::Stroke::new(1.0, theme::edge()), egui::StrokeKind::Inside);
    ui.painter().galley(rect.center() - galley.size() / 2.0, galley, ink);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, text));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_shipped_table_has_no_conflict() {
        assert!(conflicts(&rows()).is_empty(), "{:?}", conflicts(&rows()));
    }

    #[test]
    fn the_same_key_in_two_workspaces_is_not_a_conflict() {
        let rows = [
            ShortcutRow::new("Rotate selection", Scope::Build, &["R"]),
            ShortcutRow::new("Rotate joint", Scope::Pose, &["R"]),
        ];
        assert!(conflicts(&rows).is_empty());
    }

    #[test]
    fn a_global_key_fights_with_every_workspace() {
        let rows = [
            ShortcutRow::new("Reset view", Scope::Global, &["Shift+R"]),
            ShortcutRow::new("Frame the model", Scope::Global, &["F"]),
            ShortcutRow::new("Rotate selection back", Scope::Build, &["Shift+R"]),
        ];
        let found = conflicts(&rows);
        assert_eq!(found, vec![Conflict { key: "Shift+R".into(), first: 0, second: 2 }]);
    }

    #[test]
    fn a_search_finds_by_action_or_key() {
        let row = ShortcutRow::new("Command palette", Scope::Global, &["Cmd+K"]);
        assert!(row.matches("palette"));
        assert!(row.matches("cmd+k"));
        assert!(row.matches("  "));
        assert!(!row.matches("photo"));
    }

    #[test]
    fn the_table_lists_the_palette_and_its_key() {
        let rows = rows();
        let palette = rows.iter().find(|r| r.action == "Command palette").expect("listed");
        assert_eq!(palette.keys, vec![Command::Palette.shortcut_label()], "as this platform writes it");
        assert_eq!(palette.scope, Scope::Global);
    }
}
