//! Cmd+K: everything with a name, found by typing it.
//!
//! A builder who knows what they want and not where it lives types it. The
//! commands are [`Command::all`], so the palette offers exactly what the
//! menus and the keyboard do, and a command that cannot run is shown greyed
//! rather than hidden — "why is Mirror not here" is a worse question than
//! "why is it grey". Beside them: the parts already in the model, the parts
//! in the library, and the places to go. `ui/command_palette.rs` draws it.

use litor_model::{PartId, PartInstanceId};
use ultima_egui::icons as lucide;

use super::command::Command;
use super::{LitorApp, Tab};
use crate::i18n::{t, tf};
use crate::ui::command_palette::{self, Entry, Kind, Reply, fuzzy_score};
use crate::ui::settings::Section;
use crate::ui::shortcuts::Scope;

/// How many rows a kind gets while every kind is shown, and after Tab.
const FEW: usize = 6;
const MANY: usize = 60;

#[derive(Debug, Default)]
pub struct Palette {
    pub open: bool,
    state: command_palette::State,
    /// The library's answer to the last query: ranking twenty thousand
    /// parts is not a once-a-frame job.
    parts: Option<(String, usize, Vec<PartId>)>,
}

impl Palette {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.state.reset();
        }
    }}

/// What a row does when chosen.
#[derive(Debug, Clone, Copy)]
enum Target {
    Command(Command),
    Instance(PartInstanceId),
    Part(PartId),
    Workspace(Tab),
    Preferences(Section),
}

fn scope_icon(scope: Scope) -> char {
    match scope {
        Scope::Global => lucide::COMMAND,
        Scope::Build => lucide::BLOCKS,
        Scope::Pose => lucide::PERSON_STANDING,
        Scope::Analyze => lucide::SCALE,
        Scope::Photo => lucide::CAMERA,
    }
}

impl LitorApp {
    /// Every row the query finds, grouped in the board's order.
    fn palette_rows(&mut self) -> Vec<(Entry, Target)> {
        let query = self.palette.state.query.trim().to_owned();
        let filter = self.palette.state.filter;
        let limit = |kind: Kind| if filter == Some(kind) { MANY } else { FEW };
        let mut out = Vec::new();

        // Actions. The workspaces are under Go to, not here twice.
        let mut actions: Vec<(i32, Command)> = Command::all()
            .into_iter()
            .filter(|c| !matches!(c, Command::Mode(_)))
            .filter_map(|c| fuzzy_score(&query, &c.label()).map(|s| (s, c)))
            .collect();
        actions.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
        if !query.is_empty() {
            actions.truncate(limit(Kind::Action));
        }
        for (_, command) in actions {
            out.push((
                Entry {
                    kind: Kind::Action,
                    icon: scope_icon(command.scope()),
                    label: command.label(),
                    detail: command.scope().tag().to_owned(),
                    key: command.shortcut_label(),
                    blocked: self.blocked(command).map(str::to_owned),
                },
                Target::Command(command),
            ));
        }

        if !query.is_empty() {
            // In this model: by name, or by instance number.
            let needle = query.to_lowercase();
            let number = needle.trim_start_matches('#');
            let model = self.workspace.model();
            for inst in model.iter() {
                if out.iter().filter(|(e, _)| e.kind == Kind::Model).count() >= limit(Kind::Model) {
                    break;
                }
                let name = self.catalog.description(inst.part);
                let by_name = name.to_lowercase().contains(&needle);
                let by_id = !number.is_empty() && inst.id.0.to_string() == number;
                if !(by_name || by_id) {
                    continue;
                }
                let step = model.step(inst.step).map(|s| s.name.clone()).unwrap_or_default();
                out.push((
                    Entry {
                        kind: Kind::Model,
                        icon: lucide::BOX,
                        label: format!("{name}  #{}", inst.id.0),
                        detail: if step.is_empty() { t("Select").into() } else { tf("Select · in {step}", &[("step", &step)]) },
                        key: String::new(),
                        blocked: None,
                    },
                    Target::Instance(inst.id),
                ));
            }

            // Parts to add. Not while the library is still being read: a
            // part id means something else in the stand-in catalogue.
            if self.loading.is_none() {
                let want = limit(Kind::Part);
                let fresh = !matches!(&self.palette.parts, Some((q, n, _)) if *q == query && *n == want);
                if fresh {
                    // Read as the parts browser reads it; a part that has
                    // only some of the words is not offered beside commands.
                    let found = self.catalog.find_parts(&query, None, want);
                    let found = if found.closest_only { Vec::new() } else { found.parts() };
                    self.palette.parts = Some((query.clone(), want, found));
                }
                for id in self.palette.parts.as_ref().map(|(_, _, ids)| ids.clone()).unwrap_or_default() {
                    out.push((
                        Entry {
                            kind: Kind::Part,
                            icon: lucide::BOX,
                            label: self.catalog.description(id).to_owned(),
                            detail: self.catalog.designation(id).to_owned(),
                            key: String::new(),
                            blocked: None,
                        },
                        Target::Part(id),
                    ));
                }
            }
        }

        // Go to: the workspaces, then the pages of Preferences.
        let mut places: Vec<(i32, Entry, Target)> = Vec::new();
        for tab in Tab::ALL {
            let label = tf("{name} workspace", &[("name", &tab.label().to_uppercase())]);
            if let Some(score) = fuzzy_score(&query, &label) {
                let entry = Entry {
                    kind: Kind::GoTo,
                    icon: tab.icon().glyph().unwrap_or(lucide::ARROW_RIGHT),
                    label,
                    detail: String::new(),
                    key: Command::Mode(tab).shortcut_label(),
                    blocked: None,
                };
                places.push((score, entry, Target::Workspace(tab)));
            }
        }
        if !query.is_empty() {
            for section in Section::ALL {
                let label = tf("Preferences · {section}", &[("section", &section.label())]);
                if let Some(score) = fuzzy_score(&query, &label) {
                    let entry = Entry {
                        kind: Kind::GoTo,
                        icon: lucide::SETTINGS,
                        label,
                        detail: String::new(),
                        key: Command::Preferences.shortcut_label(),
                        blocked: None,
                    };
                    places.push((score, entry, Target::Preferences(section)));
                }
            }
        }
        places.sort_by_key(|(s, ..)| std::cmp::Reverse(*s));
        places.truncate(limit(Kind::GoTo).max(Tab::ALL.len()));
        out.extend(places.into_iter().map(|(_, e, t)| (e, t)));
        out
    }

    pub(super) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let rows = self.palette_rows();
        let entries: Vec<Entry> = rows.iter().map(|(e, _)| e.clone()).collect();
        let Some(reply) = command_palette::show(ctx, &mut self.palette.state, &entries) else {
            return;
        };
        self.palette.open = false;
        let Reply::Run(index) = reply else { return };
        let Some((entry, target)) = rows.get(index) else { return };
        match *target {
            Target::Command(command) => {
                if self.can_run(command) {
                    self.run(command);
                } else {
                    self.status = tf(
                        "{command} — {why}.",
                        &[("command", &command.label()), ("why", &entry.blocked.as_deref().unwrap_or(t("nothing to do it to")))],
                    );
                }
            }
            Target::Instance(id) => {
                self.tab = Tab::Build;
                self.selection.set_one(Some(id));
                self.status = tf("Selected {part}.", &[("part", &entry.label)]);
            }
            Target::Part(id) => {
                self.tab = Tab::Build;
                self.arm_part(id);
            }
            Target::Workspace(tab) => self.run(Command::Mode(tab)),
            Target::Preferences(section) => {
                self.settings_window.open = true;
                self.settings_window.section = section;
            }
        }
    }
}
