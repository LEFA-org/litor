//! Cmd+K: every command, by name.
//!
//! A builder who knows what they want and not where it lives types it. The
//! list is [`Command::all`], so the palette offers exactly what the menus and
//! the keyboard do, and a command that cannot run is shown greyed rather than
//! hidden — "why is Mirror not here" is a worse question than "why is it
//! grey".

use crate::ui::kit::Tip;

use super::LitorApp;
use super::command::Command;
use crate::theme;

#[derive(Debug, Default)]
pub struct Palette {
    pub open: bool,
    query: String,
    cursor: usize,
    /// Focus the text box on the first frame it is shown.
    fresh: bool,
}

impl Palette {
    pub fn toggle(&mut self) {
        self.open = !self.open;
        if self.open {
            self.query.clear();
            self.cursor = 0;
            self.fresh = true;
        }
    }
}

/// How well `query` matches `text`, or `None` when it does not.
///
/// Every query character must appear in order. Matches at the start of a word
/// and runs of consecutive characters score higher, so "mx" finds "Mirror X"
/// before "Select same type + colour".
pub fn fuzzy_score(query: &str, text: &str) -> Option<i32> {
    let query: Vec<char> = query.to_lowercase().chars().filter(|c| !c.is_whitespace()).collect();
    if query.is_empty() {
        return Some(0);
    }
    let text: Vec<char> = text.to_lowercase().chars().collect();
    let mut score = 0;
    let mut qi = 0;
    let mut last: Option<usize> = None;
    for (ti, c) in text.iter().enumerate() {
        if qi < query.len() && *c == query[qi] {
            let word_start = ti == 0 || !text[ti - 1].is_alphanumeric();
            score += if word_start { 10 } else { 1 };
            if last.is_some_and(|l| l + 1 == ti) {
                score += 5;
            }
            last = Some(ti);
            qi += 1;
        }
    }
    (qi == query.len()).then_some(score - text.len() as i32 / 8)
}

impl LitorApp {
    pub(super) fn palette_window(&mut self, ctx: &egui::Context) {
        if !self.palette.open {
            return;
        }
        let mut found: Vec<(i32, Command)> = Command::all()
            .into_iter()
            .filter_map(|c| fuzzy_score(&self.palette.query, &c.label()).map(|s| (s, c)))
            .collect();
        // Stable: equal scores keep the list's own order.
        found.sort_by_key(|(s, _)| std::cmp::Reverse(*s));
        let count = found.len();
        self.palette.cursor = self.palette.cursor.min(count.saturating_sub(1));

        let (up, down, enter, escape) = ctx.input(|i| {
            (
                i.key_pressed(egui::Key::ArrowUp),
                i.key_pressed(egui::Key::ArrowDown),
                i.key_pressed(egui::Key::Enter),
                i.key_pressed(egui::Key::Escape),
            )
        });
        if escape {
            self.palette.open = false;
            return;
        }
        if down && count > 0 {
            self.palette.cursor = (self.palette.cursor + 1) % count;
        }
        if up && count > 0 {
            self.palette.cursor = (self.palette.cursor + count - 1) % count;
        }

        let mut chosen: Option<Command> = None;
        if enter && let Some((_, command)) = found.get(self.palette.cursor) {
            chosen = Some(*command);
        }

        let width = 480.0;
        egui::Area::new(egui::Id::unique("litor.palette"))
            .order(egui::Order::Foreground)
            .anchor(egui::Align2::CENTER_TOP, egui::vec2(0.0, 80.0))
            .show(ctx, |ui| {
                // Ultima's floating surface, field and menu items: the
                // palette is a menu you type into.
                ultima_egui::popup_frame(ui.ctx())
                    .inner_margin(theme::space::MD as i8)
                    .show(ui, |ui| {
                        ui.set_width(width);
                        let edit = ui.add(
                            ultima_egui::TextInput::new(&mut self.palette.query)
                                .leading_icon(ultima_egui::icons::SEARCH)
                                .hint("Type a command"),
                        );
                        if self.palette.fresh {
                            edit.request_focus();
                            self.palette.fresh = false;
                        }
                        if edit.changed() {
                            self.palette.cursor = 0;
                        }
                        ui.add_space(theme::space::XS);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        egui::ScrollArea::vertical().max_height(320.0).show(ui, |ui| {
                            for (row, (_, command)) in found.iter().enumerate() {
                                let blocked = self.blocked(*command);
                                let current = row == self.palette.cursor;
                                // The arrow keys' row is lit as the pointer's
                                // would be, under the item rather than over it.
                                let under = ui.painter().add(egui::Shape::Noop);
                                let response = ui
                                    .add(
                                        ultima_egui::MenuItem::new(command.label())
                                            .hint(command.shortcut_label())
                                            .enabled(blocked.is_none()),
                                    )
                                    .disabled_tip(blocked.unwrap_or_default());
                                if current {
                                    ui.painter().set(
                                        under,
                                        egui::epaint::RectShape::filled(
                                            response.rect,
                                            theme::radius::CARD,
                                            ultima_egui::hover_fill(ui),
                                        ),
                                    );
                                    response.scroll_to_me(None);
                                }
                                if response.clicked() {
                                    chosen = Some(*command);
                                }
                            }
                            if found.is_empty() {
                                ultima_egui::EmptyState::new("No command matches")
                                    .icon(ultima_egui::icons::SEARCH_X)
                                    .description("Try fewer letters, or the first letter of each word")
                                    .show(ui);
                            }
                        });
                    });
            });

        if let Some(command) = chosen {
            self.palette.open = false;
            if self.can_run(command) {
                self.run(command);
            } else {
                self.status = format!("{} — nothing to do it to.", command.label());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn initials_find_their_command_first() {
        let mirror = fuzzy_score("mx", "Mirror X").expect("matches");
        let other = fuzzy_score("mx", "Select same type + colour mix").unwrap_or(i32::MIN);
        assert!(mirror > other, "{mirror} vs {other}");
    }

    #[test]
    fn letters_out_of_order_do_not_match() {
        assert!(fuzzy_score("xm", "Mirror X").is_none());
        assert_eq!(fuzzy_score("", "anything"), Some(0));
    }

    #[test]
    fn a_whole_word_beats_scattered_letters() {
        let whole = fuzzy_score("save", "Save pose").unwrap();
        let scattered = fuzzy_score("save", "Select same visible").unwrap_or(i32::MIN);
        assert!(whole > scattered);
    }
}
