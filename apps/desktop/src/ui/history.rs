//! The History drawer (U02), and the bar the viewport shows while comparing.
//!
//! Drawn here, decided in `app/history_drawer.rs`: the drawer takes what it
//! shows and returns what was pressed, so a test can open a revision, compare
//! it and restore it without a window.
//!
//! Grey chrome; orange only on the dot of the revision that is selected.
//! Restoring never writes over anything — it records the old model as a new
//! revision — and the drawer says so under the button.

use egui::{Color32, Margin, RichText, Sense, Ui, vec2};
use ultima_egui::icons as lucide;

use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::kit;

/// The drawer's width.
pub const WIDTH: f32 = 440.0;
/// Inset of the drawer's header, card and footer.
const PAD_X: f32 = 24.0;
/// The footer: one line and a button.
const FOOTER_H: f32 = 52.0;

/// The working copy: what has changed since the last revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct WorkingCopy {
    pub changes: usize,
    /// The revision the changes are counted from; `None` before the first.
    pub since: Option<u64>,
    pub dirty: bool,
}

impl WorkingCopy {
    /// `12 changes since rev 16 · not saved`
    pub fn line(self) -> String {
        let changes = plural(self.changes, "{n} change", "{n} changes");
        match (self.since, self.dirty) {
            (Some(rev), true) => tf("{changes} since rev {rev} · not saved", &[("changes", &changes), ("rev", &rev)]),
            (Some(rev), false) => tf("Same as rev {rev} · saved", &[("rev", &rev)]),
            (None, true) => tf("{changes} · not saved yet", &[("changes", &changes)]),
            (None, false) => t("Nothing saved yet").to_owned(),
        }
    }
}

/// One revision in the list.
#[derive(Debug, Clone, PartialEq)]
pub struct RevisionRow {
    pub revision: u64,
    /// The note it was saved with, or what kind of save it was.
    pub name: String,
    /// `Checkpoint · today 17:52 · 46 changes`
    pub meta: String,
}

/// A revision against the working copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiffSummary {
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
    pub painted: usize,
    /// Steps now, less steps then.
    pub steps: i64,
    /// Parts in the working copy whose id the revision has too.
    pub carried: usize,
    /// Parts in the working copy.
    pub total: usize,
}

impl DiffSummary {
    /// `2,311 of 2,317 part IDs carry over · 6 new since rev 14`
    pub fn carry_line(self, revision: u64) -> String {
        let new = self.total.saturating_sub(self.carried);
        let mut line = tf(
            "{carried} of {total} part IDs carry over",
            &[
                ("carried", &super::thousands(self.carried as u64)),
                ("total", &super::thousands(self.total as u64)),
            ],
        );
        if new > 0 {
            line.push_str(&tf(
                " · {n} new since rev {rev}",
                &[("n", &super::thousands(new as u64)), ("rev", &revision)],
            ));
        }
        line
    }

    /// The chips: `+142 parts`, `-18 parts`, `23 moved`, `+3 steps`.
    pub fn chips(self) -> Vec<String> {
        let mut out = Vec::new();
        if self.added > 0 {
            out.push(tf("+{n} parts", &[("n", &super::thousands(self.added as u64))]));
        }
        if self.removed > 0 {
            out.push(tf("-{n} parts", &[("n", &super::thousands(self.removed as u64))]));
        }
        if self.moved > 0 {
            out.push(tf("{n} moved", &[("n", &super::thousands(self.moved as u64))]));
        }
        if self.painted > 0 {
            out.push(tf("{n} recoloured", &[("n", &super::thousands(self.painted as u64))]));
        }
        if self.steps != 0 {
            out.push(tf("{n} steps", &[("n", &format!("{:+}", self.steps))]));
        }
        if out.is_empty() {
            out.push(t("Same parts as now").to_owned());
        }
        out
    }
}

/// The selected revision, opened.
#[derive(Debug, Clone, PartialEq)]
pub struct Detail {
    pub revision: u64,
    /// The comparison, or why the revision could not be rebuilt.
    pub diff: Result<DiffSummary, String>,
    /// The number a restore would be saved as.
    pub restore_as: u64,
}

/// Everything the drawer shows.
pub struct HistoryView<'a> {
    /// The project's name.
    pub project: &'a str,
    /// Whether the model is saved to a file, and so has a history at all.
    pub has_document: bool,
    pub working: WorkingCopy,
    /// Newest first.
    pub rows: &'a [RevisionRow],
    pub selected: Option<u64>,
    pub detail: Option<&'a Detail>,
    /// The note field under the working copy is open.
    pub writing_note: bool,
    /// The revision the viewport is comparing with, if any.
    pub comparing: Option<u64>,
    /// `Autosaves a recovery copy every 2 minutes · only Save writes a revision`
    pub autosave: &'a str,
    /// LEFA's revisions, when the model is linked (LF-13).
    pub lefa: Option<&'a crate::ui::lefa_share::LefaRevisions<'a>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryAction {
    Close,
    /// Open a row, or close it when it is the one open.
    Select(u64),
    /// Open the note field.
    StartCheckpoint,
    /// Save with the note.
    SaveCheckpoint,
    CancelCheckpoint,
    Compare(u64),
    ExitCompare,
    Restore(u64),
    Settings,
    /// All · On this Mac · On LEFA.
    Source(crate::ui::lefa_share::Source),
    /// A LEFA revision's row asked for something.
    Lefa(crate::ui::lefa_share::RemoteAction),
}

/// The drawer's contents, filling `ui`.
pub fn drawer(ui: &mut Ui, view: &HistoryView<'_>, note: &mut String) -> Option<HistoryAction> {
    let mut action = None;
    ui.spacing_mut().item_spacing = vec2(theme::space::MD, 0.0);

    // Header.
    inset(ui, PAD_X, 20.0, |ui| {
        ui.horizontal_top(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 36.0);
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                ui.label(
                    RichText::new(t("History"))
                        .font(egui::FontId::new(theme::text::TITLE, ultima_egui::family(600)))
                        .color(theme::ink()),
                );
                ui.label(muted(&tf("{project} · revisions on this Mac", &[("project", &view.project)])));
            });
            if ui.add(ultima_egui::IconButton::new(lucide::X, t("Close history")).size(ultima_egui::Size::Sm)).clicked() {
                action = Some(HistoryAction::Close);
            }
        });
        if let Some(lefa) = view.lefa {
            ui.add_space(theme::space::LG);
            if let Some(source) = crate::ui::lefa_share::source_filter(ui, lefa.source) {
                action = Some(HistoryAction::Source(source));
            }
        }
    });
    theme::hairline(ui);
    let source = view.lefa.map_or(crate::ui::lefa_share::Source::Mac, |l| l.source);
    let show_mac = source != crate::ui::lefa_share::Source::Lefa;

    if !view.has_document {
        inset(ui, PAD_X, 20.0, |ui| {
            ui.add(
                egui::Label::new(muted(t(
                    "Save the model to a file to start its history. Every save then records a revision here.",
                )))
                .wrap(),
            );
        });
        return action;
    }

    // The working copy.
    if show_mac {
    inset(ui, PAD_X, 14.0, |ui| {
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(ui.available_width() - 150.0);
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                ui.label(RichText::new(t("Working copy")).size(theme::text::BODY).color(theme::ink()));
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = theme::space::SM;
                    if view.working.dirty {
                        dot(ui, theme::warn());
                    }
                    ui.label(muted(&view.working.line()));
                });
            });
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if !view.writing_note
                    && ui.add(ultima_egui::Button::new(t("Save checkpoint…")).secondary().size(ultima_egui::Size::Sm)).clicked()
                {
                    action = Some(HistoryAction::StartCheckpoint);
                }
            });
        });
        if view.writing_note {
            ui.add_space(theme::space::LG);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                let field = ui.add(
                    kit::TextEdit::singleline(note)
                        .hint_text(t("What changed"))
                        .desired_width(ui.available_width() - 150.0),
                );
                let entered = field.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                if ui.add(ultima_egui::Button::new(t("Save")).secondary().size(ultima_egui::Size::Sm)).clicked() || entered {
                    action = Some(HistoryAction::SaveCheckpoint);
                }
                if ui.add(ultima_egui::Button::new(t("Cancel")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                    action = Some(HistoryAction::CancelCheckpoint);
                }
            });
        }
    });
    theme::hairline(ui);
    }

    // The revisions, leaving the footer its room.
    let list_h = (ui.available_height() - FOOTER_H - 1.0).max(80.0);
    egui::ScrollArea::vertical().id_salt("litor.history.list").max_height(list_h).min_scrolled_height(list_h).show(
        ui,
        |ui| {
            ui.set_width(ui.available_width());
            ui.set_min_height(list_h);
            inset(ui, 12.0, 8.0, |ui| {
                ui.spacing_mut().item_spacing.y = theme::space::XS;
                if show_mac && view.rows.is_empty() {
                    ui.add_space(theme::space::MD);
                    ui.add(egui::Label::new(muted(t("Every save records a revision here, with what changed in it."))).wrap());
                }
                if show_mac && source == crate::ui::lefa_share::Source::All {
                    ui.add_space(theme::space::SM);
                    ui.horizontal(|ui| {
                        ui.add_space(12.0);
                        ui.label(muted(t("On this Mac")));
                    });
                }
                for row in view.rows.iter().filter(|_| show_mac) {
                    let open = view.selected == Some(row.revision);
                    let detail = view.detail.filter(|d| open && d.revision == row.revision);
                    let badge = view.lefa.and_then(|l| l.badge_of(row.revision));
                    let offer = view.lefa.is_some_and(|l| l.offer_sync == Some(row.revision));
                    if let Some(a) = revision_row(ui, row, open, detail, view.comparing, badge, offer) {
                        action = Some(a);
                    }
                }
                if let Some(lefa) = view.lefa.filter(|_| source != crate::ui::lefa_share::Source::Mac) {
                    if source == crate::ui::lefa_share::Source::All {
                        ui.add_space(theme::space::LG);
                        ui.horizontal(|ui| {
                            ui.add_space(12.0);
                            ui.label(muted(t("On LEFA")));
                        });
                    }
                    ui.add_space(theme::space::SM);
                    if let Some(a) = crate::ui::lefa_share::remote_rows(ui, lefa) {
                        action = Some(HistoryAction::Lefa(a));
                    }
                }
            });
        },
    );

    // Footer.
    theme::hairline(ui);
    inset(ui, PAD_X, 12.0, |ui| {
        ui.horizontal(|ui| {
            ui.set_min_height(theme::metric::BUTTON);
            ui.label(muted(view.autosave));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.add(ultima_egui::Button::new(t("Settings")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                    action = Some(HistoryAction::Settings);
                }
            });
        });
    });
    action
}

/// One revision: a dot, its number and name, a line under it, and — when it
/// is the one open — what it is against now and what can be done with it.
fn revision_row(
    ui: &mut Ui,
    row: &RevisionRow,
    open: bool,
    detail: Option<&Detail>,
    comparing: Option<u64>,
    badge: Option<crate::ui::lefa_share::Badge>,
    offer_sync: bool,
) -> Option<HistoryAction> {
    let mut action = None;
    let fill = if open { theme::group() } else { Color32::TRANSPARENT };
    // Behind the row, for the pointer: known only once the row is drawn.
    let hover_bg = ui.painter().add(egui::Shape::Noop);
    let mut header_bottom = 0.0;
    // The Sync button sits in the head, so the head stops short of it:
    // interacted last, the row would otherwise take the button's clicks.
    let mut sync_rect: Option<egui::Rect> = None;
    let framed = egui::Frame::NONE
        .fill(fill)
        .corner_radius(theme::radius::CARD)
        .inner_margin(Margin::symmetric(12, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = theme::space::XS;
            // Two lines of text, not two rows of controls.
            let row_height = std::mem::replace(&mut ui.spacing_mut().interact_size.y, 0.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::MD;
                dot(ui, if open { theme::accent() } else { theme::ink_muted() });
                ui.label(muted(&tf("Rev {rev}", &[("rev", &row.revision)])));
                ui.label(RichText::new(&row.name).size(theme::text::BODY).color(theme::ink()));
                if badge.is_some() || offer_sync {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if offer_sync {
                            let sync = crate::ui::lefa_share::sync_offer(ui);
                            if sync.clicked() {
                                action = Some(HistoryAction::Lefa(crate::ui::lefa_share::RemoteAction::Sync));
                            }
                            sync_rect = Some(sync.rect);
                        }
                        if let Some(badge) = badge {
                            crate::ui::lefa_share::badge(ui, badge);
                        }
                    });
                }
            });
            ui.horizontal(|ui| {
                ui.add_space(theme::space::MD + 8.0);
                ui.label(muted(&row.meta));
            });
            header_bottom = ui.min_rect().bottom();
            ui.spacing_mut().interact_size.y = row_height;
            if let Some(detail) = detail {
                ui.add_space(theme::space::SM);
                ui.horizontal(|ui| {
                    ui.add_space(theme::space::MD + 8.0);
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = theme::space::MD;
                        if let Some(a) = detail_body(ui, detail, comparing) {
                            action = Some(a);
                        }
                    });
                });
            }
        });
    // The row's head is the click target: number, name and the line under
    // them. The buttons below it are their own.
    let whole = framed.response.rect;
    let mut head = if detail.is_some() {
        egui::Rect::from_min_max(whole.min, egui::pos2(whole.right(), header_bottom + 4.0))
    } else {
        whole
    };
    if let Some(sync) = sync_rect {
        head.max.x = head.max.x.min(sync.left() - theme::space::XS);
    }
    let id = ui.make_persistent_id(("litor.history.row", row.revision));
    let response = ui.interact(head, id, Sense::click());
    response.widget_info(|| {
        egui::WidgetInfo::selected(
            egui::Role::Button,
            true,
            open,
            tf("Rev {rev} · {name}", &[("rev", &row.revision), ("name", &row.name)]),
        )
    });
    if response.hovered() && !open {
        ui.painter().set(hover_bg, egui::epaint::RectShape::filled(whole, theme::radius::CARD, theme::hover()));
    }
    if response.clicked() && action.is_none() {
        action = Some(HistoryAction::Select(row.revision));
    }
    action
}

fn detail_body(ui: &mut Ui, detail: &Detail, comparing: Option<u64>) -> Option<HistoryAction> {
    let mut action = None;
    let diff = match &detail.diff {
        Ok(diff) => *diff,
        Err(why) => {
            ui.horizontal_top(|ui| {
                lead(ui, lucide::TRIANGLE_ALERT, theme::warn());
                let text = tf("Cannot rebuild rev {rev} — {why}", &[("rev", &detail.revision), ("why", &why)]);
                ui.add(egui::Label::new(muted(&text)).wrap());
            });
            return None;
        }
    };
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(theme::space::SM, theme::space::SM);
        for chip in diff.chips() {
            chip_label(ui, &chip);
        }
    });
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        lead(ui, lucide::CIRCLE_CHECK, theme::ink_muted());
        ui.add(egui::Label::new(muted(&diff.carry_line(detail.revision))).wrap());
    });
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::MD;
        let comparing_this = comparing == Some(detail.revision);
        let (label, next) = if comparing_this {
            (t("Exit compare"), HistoryAction::ExitCompare)
        } else {
            (t("Compare with current"), HistoryAction::Compare(detail.revision))
        };
        if ui
            .add(ultima_egui::Button::new(label).secondary().leading_icon(lucide::GIT_COMPARE).size(ultima_egui::Size::Sm))
            .clicked()
        {
            action = Some(next);
        }
        let restore = tf("Restore as rev {rev}", &[("rev", &detail.restore_as)]);
        if ui
            .add(ultima_egui::Button::new(restore).primary().leading_icon(lucide::ROTATE_CCW).size(ultima_egui::Size::Sm))
            .clicked()
        {
            action = Some(HistoryAction::Restore(detail.revision));
        }
    });
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = theme::space::SM;
        lead(ui, lucide::INFO, theme::ink_muted());
        ui.add(
            egui::Label::new(muted(&tf(
                "Restoring adds a new revision. Rev {rev} and every revision after it stay exactly as they are.",
                &[("rev", &detail.revision)],
            )))
            .wrap(),
        );
    });
    action
}

/// The comparison, in numbers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct CompareView {
    pub revision: u64,
    pub added: usize,
    pub removed: usize,
    pub moved: usize,
}

impl CompareView {
    /// The words the bar says, in order.
    pub fn words(self) -> [String; 4] {
        [
            tf("Comparing rev {rev} with the working copy", &[("rev", &self.revision)]),
            tf("{n} added", &[("n", &super::thousands(self.added as u64))]),
            tf("{n} removed", &[("n", &super::thousands(self.removed as u64))]),
            tf("{n} moved", &[("n", &super::thousands(self.moved as u64))]),
        ]
    }
}

/// The bar over the viewport while comparing. The dots are the viewport's
/// legend: added parts carry the warm edge, removed ones are ghosts.
/// Returns whether Exit compare was pressed.
pub fn compare_bar(ui: &mut Ui, view: CompareView) -> bool {
    let mut exit = false;
    egui::Frame::NONE
        .fill(theme::raised())
        .stroke(egui::Stroke::new(1.0, theme::hairline_colour()))
        .corner_radius(theme::radius::BAR)
        .inner_margin(Margin { left: 12, right: 4, top: 4, bottom: 4 })
        .shadow(ultima_egui::shadow(ultima_egui::tokens::shadow::S300))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::LG;
                let [what, added, removed, moved] = view.words();
                ui.label(RichText::new(what).size(theme::text::BODY).color(theme::ink()));
                for (words, colour) in
                    [(added, theme::warn()), (removed, theme::ink_muted()), (moved, theme::ink())]
                {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = theme::space::SM;
                        dot(ui, colour);
                        ui.label(RichText::new(words).size(theme::text::LABEL).color(theme::ink_muted()));
                    });
                }
                if ui.add(ultima_egui::Button::new(t("Exit compare")).ghost().size(ultima_egui::Size::Sm)).clicked() {
                    exit = true;
                }
            });
        });
    exit
}

/// `today 17:52`, `yesterday 09:10`, `Nov 26`, `Nov 26 2025` — `at` and
/// `now` are seconds since the epoch, `offset` the zone's from UTC.
pub fn when(now: u64, at: u64, offset: i64) -> String {
    let local = |t: u64| t as i64 + offset;
    let day = |t: u64| local(t).div_euclid(86_400);
    let (today, then) = (day(now), day(at));
    let clock = {
        let s = local(at).rem_euclid(86_400);
        format!("{:02}:{:02}", s / 3_600, s % 3_600 / 60)
    };
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    match today - then {
        0 => tf("today {clock}", &[("clock", &clock)]),
        1 => tf("yesterday {clock}", &[("clock", &clock)]),
        _ => {
            let (year, month, date) = super::home::civil(then.max(0) as u64);
            let (this_year, _, _) = super::home::civil(today.max(0) as u64);
            // The name for English, the number for a language that counts
            // its months: `Nov 26`, `11월 26일`.
            let number = (month as usize).clamp(1, 12);
            let name = MONTHS[number - 1];
            let args: [(&str, &dyn std::fmt::Display); 4] =
                [("month", &name), ("m", &number), ("date", &date), ("year", &year)];
            if year == this_year { tf("{month} {date}", &args) } else { tf("{month} {date} {year}", &args) }
        }
    }
}

fn inset<R>(ui: &mut Ui, x: f32, y: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::Frame::NONE
        .inner_margin(Margin::symmetric(x as i8, y as i8))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add(ui)
        })
        .inner
}

fn muted(text: &str) -> RichText {
    RichText::new(text).size(theme::text::LABEL).color(theme::ink_muted())
}

fn dot(ui: &mut Ui, colour: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(8.0, 14.0), Sense::hover());
    ui.painter().circle_filled(rect.center(), 3.5, colour);
}

fn lead(ui: &mut Ui, icon: char, ink: Color32) {
    let (rect, _) = ui.allocate_exact_size(vec2(theme::metric::ICON_SM, 16.0), Sense::hover());
    ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, icon, ultima_egui::icon_font(theme::metric::ICON_SM), ink);
}

fn chip_label(ui: &mut Ui, text: &str) {
    egui::Frame::NONE
        .fill(theme::slot())
        .corner_radius(theme::radius::ITEM)
        .inner_margin(Margin::symmetric(8, 4))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(theme::text::LABEL).color(theme::ink()));
        });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_reads_as_today_yesterday_or_a_date() {
        let now = 1_795_871_244; // 2026-11-28, 13:07 UTC
        assert_eq!(when(now, now - 60, 0), "today 13:06");
        assert_eq!(when(now, now - 86_400, 0), "yesterday 13:07");
        assert_eq!(when(now, now - 2 * 86_400, 0), "Nov 26");
        assert_eq!(when(now, now - 400 * 86_400, 0), "Oct 24 2025");
        // Nine hours east, 13:07 UTC is 22:07 the same day.
        assert_eq!(when(now, now, 9 * 3_600), "today 22:07");
    }

    #[test]
    fn the_working_copy_says_how_far_it_is_from_the_last_save() {
        let w = WorkingCopy { changes: 12, since: Some(16), dirty: true };
        assert_eq!(w.line(), "12 changes since rev 16 · not saved");
        assert_eq!(WorkingCopy { changes: 0, since: Some(16), dirty: false }.line(), "Same as rev 16 · saved");
    }

    #[test]
    fn the_diff_says_what_moved_and_what_carried_over() {
        let d = DiffSummary { added: 142, removed: 18, moved: 23, painted: 0, steps: 3, carried: 2_311, total: 2_317 };
        assert_eq!(d.chips(), ["+142 parts", "-18 parts", "23 moved", "+3 steps"]);
        assert_eq!(d.carry_line(14), "2,311 of 2,317 part IDs carry over · 6 new since rev 14");
        assert_eq!(DiffSummary::default().chips(), ["Same parts as now"]);
    }
}
