//! The web check on the parts list: what LEFA's web side found out about the
//! parts of the revision this model was synced from (whether each can be
//! bought, is scarce, or has a stand-in), shown beside the price and kept
//! apart from it. Each says where it comes from and when.
//!
//! **Asked only on a press.** Opening the window asks nothing. The button is
//! on when LEFA is connected, the project is linked and a synced revision
//! exists, and it asks for exactly that revision. The answer is kept in
//! memory for the session.
//!
//! **A check is of a revision.** It is shown against the model only while the
//! model is that revision, unchanged. Once the model has changed since, or
//! the answer is of another revision, or a line is not in the check, the line
//! says "not checked": no row is ever given a check it was not made for.
//!
//! **A Wanted list is asked about first.** The lines the web check marks as
//! not available, and any stand-in it suggests, are shown before a BrickLink
//! XML is written or Get parts sends its list, with a choice to keep or leave
//! out the unavailable ones. A stand-in is a sentence, never a swap.

use litor_build::bom::{self, Scope};
use litor_build::cost;
use litor_build::part_checks::{Check, Checks, Index, Probe, StandIn, Status};
use litor_lefa::{Job, LinkState};

use super::LitorApp;
use crate::i18n::{plural, t, tf};
use crate::ui::parts_list::{AskAction, AskRow, AskView, WebBar, WebShown, status_words};

/// What came back.
pub(super) enum Got {
    Checks(Checks),
    /// LEFA has none for this project or revision, or has no such route yet.
    None,
    /// An answer that could not be read, or a refusal: the words for it.
    Failed(String),
}

pub(super) struct Answer {
    project: String,
    /// The revision that was asked for.
    asked: u32,
    got: Got,
}

struct Fetch {
    job: Job<litor_lefa::PartChecks>,
    project: String,
    asked: u32,
}

/// What a Wanted list is about to be made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Target {
    /// Export, BrickLink XML.
    Export,
    /// Get parts on LEFA.
    GetParts(Scope),
}

struct Ask {
    target: Target,
    rows: Vec<AskRow>,
    unavailable: usize,
    leave_out: bool,
    basis: String,
}

/// The window's web-check state.
#[derive(Default)]
pub struct Web {
    /// Bumped when what is shown has to be worked out again.
    stamp: u64,
    answer: Option<Answer>,
    fetch: Option<Fetch>,
    pub(super) only_problems: bool,
    ask: Option<Ask>,
    /// Set while a list the person has just answered the question for is
    /// being made: whether to leave the unavailable lines out.
    pub(crate) decided: Option<bool>,
    /// Get parts goes on with what was decided on the next frame.
    resume_parts: bool,
}

impl Web {
    /// For the key of what is on screen.
    pub(super) fn stamp(&self) -> u64 {
        self.stamp
    }

    /// Get parts was just answered: carry on, once.
    pub(crate) fn take_resume_parts(&mut self) -> bool {
        std::mem::take(&mut self.resume_parts)
    }
}

/// What the check on screen is, against this model.
pub(super) enum Basis<'a> {
    /// Nothing asked, or what was asked is of another document.
    Nothing,
    /// LEFA has no checks for this version (yet).
    NoChecks(u32),
    Failed(&'a str),
    /// The model is the checked revision, unchanged.
    Applies(&'a Checks),
    /// The model has changed since the checked revision.
    Edited(&'a Checks),
    /// The check is of another revision than the one this model was synced
    /// from, or does not say.
    Elsewhere(&'a Checks),
}

impl Basis<'_> {
    pub(super) fn code(&self) -> u8 {
        match self {
            Basis::Nothing => 0,
            Basis::NoChecks(_) => 1,
            Basis::Failed(_) => 2,
            Basis::Applies(_) => 3,
            Basis::Edited(_) => 4,
            Basis::Elsewhere(_) => 5,
        }
    }

    /// Rows show a web cell.
    pub(super) fn column(&self) -> bool {
        matches!(self, Basis::Applies(_) | Basis::Edited(_) | Basis::Elsewhere(_))
    }

    pub(super) fn applies(&self) -> Option<&Checks> {
        match self {
            Basis::Applies(c) => Some(c),
            _ => None,
        }
    }
}

/// The date part of an ISO time, or the text as it is.
fn day(iso: &str) -> String {
    let head: String = iso.chars().take(10).collect();
    let digits = head.chars().filter(char::is_ascii_digit).count();
    if head.len() == 10 && digits == 8 && head.as_bytes()[4] == b'-' && head.as_bytes()[7] == b'-' { head } else { iso.to_owned() }
}

/// "as of v12, checked 2026-12-04 · bricklink".
fn as_of(c: &Checks) -> String {
    let mut words = match (c.revision, c.checked_at.is_empty()) {
        (Some(n), false) => tf("as of v{n}, checked {date}", &[("n", &n), ("date", &day(&c.checked_at))]),
        (Some(n), true) => tf("as of v{n}", &[("n", &n)]),
        (None, false) => tf("checked {date}", &[("date", &day(&c.checked_at))]),
        (None, true) => String::new(),
    };
    if !c.source.is_empty() {
        if !words.is_empty() {
            words.push_str(" \u{b7} ");
        }
        words.push_str(&c.source);
    }
    words
}

impl LitorApp {
    // -- what is on screen -----------------------------------------------------

    /// How the answer stands against this model.
    pub(super) fn web_basis(&self) -> Basis<'_> {
        let web = &self.parts_list.web;
        let Some(answer) = &web.answer else { return Basis::Nothing };
        if self.feedback_project().as_deref() != Some(answer.project.as_str()) {
            return Basis::Nothing;
        }
        let base = self.lefa_link.as_ref().and_then(|l| l.base_revision);
        match &answer.got {
            Got::None if base == Some(answer.asked) => Basis::NoChecks(answer.asked),
            Got::Failed(why) if base == Some(answer.asked) => Basis::Failed(why),
            Got::None | Got::Failed(_) => Basis::Nothing,
            Got::Checks(c) if c.revision.is_none() || c.revision != base => Basis::Elsewhere(c),
            Got::Checks(c) => match self.lefa_link_state() {
                LinkState::Synced | LinkState::UpdateAvailable => Basis::Applies(c),
                _ => Basis::Edited(c),
            },
        }
    }

    /// A row's web cell and its tooltip.
    pub(super) fn web_row(&self, basis: &Basis<'_>, index: Option<&Index<'_>>, line: &bom::BomLine) -> (WebShown, String) {
        match basis {
            Basis::Applies(checks) => match index.and_then(|i| i.find(&Probe::of_line(line))) {
                Some((check, how)) => {
                    let mut tip = vec![tf("Web check: {status}", &[("status", &status_words(check.status))])];
                    if !check.note.is_empty() {
                        tip.push(check.note.clone());
                    }
                    if let Some(s) = &check.stand_in {
                        tip.push(tf("Suggestion: {s}. Nothing is swapped for you.", &[("s", &Self::stand_in_for(s, &line.part, &|c| self.colour_words(c)))]));
                    }
                    tip.push(tf("Checked {words}", &[("words", &as_of(checks))]));
                    if how == litor_build::part_checks::Matched::BrickLink {
                        tip.push(t("Matched by BrickLink's part and colour numbers.").to_owned());
                    }
                    (WebShown::Checked { status: check.status, note: check.note.clone() }, tip.join("\n"))
                }
                None => (
                    WebShown::NotChecked,
                    tf("Not checked: this line is not in the web check {words}.", &[("words", &as_of(checks))]),
                ),
            },
            Basis::Edited(checks) => (
                WebShown::NotChecked,
                tf("Not checked: this model has changed since the web check {words}.", &[("words", &as_of(checks))]),
            ),
            Basis::Elsewhere(checks) => (
                WebShown::NotChecked,
                match checks.revision {
                    Some(_) => tf("Not checked: the web check is {words}, not the version this model was synced from.", &[("words", &as_of(checks))]),
                    None => t("Not checked: the web check does not say which version it is for.").to_owned(),
                },
            ),
            _ => (WebShown::Off, String::new()),
        }
    }

    /// "3002 in Red instead", "3002 instead", "3001 in Red instead".
    fn stand_in_for(stand_in: &StandIn, part: &str, colour_name: &dyn Fn(u16) -> String) -> String {
        match (stand_in.part.is_empty(), stand_in.color) {
            (false, Some(c)) => tf("{part} in {colour} instead", &[("part", &stand_in.part), ("colour", &colour_name(c))]),
            (false, None) => tf("{part} instead", &[("part", &stand_in.part)]),
            (true, Some(c)) => tf("{part} in {colour} instead", &[("part", &part), ("colour", &colour_name(c))]),
            (true, None) => tf("{part} instead", &[("part", &part)]),
        }
    }

    /// The controls and the line over the column.
    pub(super) fn web_bar(&self, problems: usize) -> WebBar {
        let basis = self.web_basis();
        let web = &self.parts_list.web;
        let (header, header_warn) = match &basis {
            Basis::Nothing => (String::new(), false),
            Basis::NoChecks(n) => (tf("LEFA has no part checks for v{n} yet.", &[("n", n)]), false),
            Basis::Failed(why) => (tf("The web check could not be read \u{2014} {why}", &[("why", why)]), true),
            Basis::Applies(c) => (tf("Web check {words}", &[("words", &as_of(c))]), false),
            Basis::Edited(c) => (
                tf(
                    "The web check is {words}. This model has changed since, so its lines are shown as not checked. Sync it, then get the web checks again.",
                    &[("words", &as_of(c))],
                ),
                true,
            ),
            Basis::Elsewhere(c) => (
                match c.revision {
                    Some(_) => tf("The web check is {words}, not the version this model was synced from, so its lines are shown as not checked. Get the web checks again.", &[("words", &as_of(c))]),
                    None => t("The web check does not say which version it is for, so its lines are shown as not checked.").to_owned(),
                },
                true,
            ),
        };
        let blocked = self.web_blocked();
        WebBar {
            column: basis.column(),
            header,
            header_warn,
            get_label: (if web.answer.is_some() { t("Refresh web checks") } else { t("Get web checks") }).to_owned(),
            can_get: blocked.is_none() && web.fetch.is_none(),
            blocked,
            running: web.fetch.is_some(),
            only_problems: web.only_problems,
            can_filter: basis.applies().is_some(),
            problems,
        }
    }

    /// Why the web check cannot be asked for right now.
    fn web_blocked(&self) -> Option<String> {
        if !self.lefa.is_connected() {
            return Some(t("Connect to LEFA to get web checks").to_owned());
        }
        if self.feedback_project().is_none() {
            return Some(t("Link this project to LEFA first: web checks are of a project on LEFA").to_owned());
        }
        if self.lefa_link.as_ref().and_then(|l| l.base_revision).is_none() {
            return Some(t("Sync this project to LEFA first: web checks are of a synced version").to_owned());
        }
        None
    }

    // -- asking ----------------------------------------------------------------

    /// The button: ask LEFA for the checks of the revision this model was
    /// synced from.
    pub(super) fn web_get(&mut self) {
        if self.web_blocked().is_some() || self.parts_list.web.fetch.is_some() {
            return;
        }
        let (Some(project), Some(asked)) = (self.feedback_project(), self.lefa_link.as_ref().and_then(|l| l.base_revision)) else { return };
        let Some(client) = self.lefa.client() else {
            self.lefa_require_connection();
            return;
        };
        let jobs = self.lefa.jobs().clone();
        let sent = project.clone();
        let job = jobs.run(move |_| client.part_checks(&sent, Some(asked)));
        self.parts_list.web.fetch = Some(Fetch { job, project, asked });
    }

    /// Every frame: what came back, and the question before a Wanted list.
    pub(super) fn web_checks_frame(&mut self, ctx: &egui::Context) {
        if let Some(mut fetch) = self.parts_list.web.fetch.take() {
            match fetch.job.poll() {
                None => {
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                    self.parts_list.web.fetch = Some(fetch);
                }
                Some(result) => {
                    let got = match result {
                        Ok(wire) => Got::Checks(checks_of(&wire)),
                        Err(e) if litor_lefa::means_no_checks(&e) => Got::None,
                        Err(e) => {
                            self.lefa.note_error(&e);
                            Got::Failed(crate::app::reasons::lefa(&e))
                        }
                    };
                    self.parts_list.web.answer = Some(Answer { project: fetch.project, asked: fetch.asked, got });
                    self.parts_list.web.stamp += 1;
                }
            }
        }
        self.web_ask_window(ctx);
    }

    // -- Wanted lists ----------------------------------------------------------

    /// The lines of a Wanted list for `target`, as what is needed to look them
    /// up: part, colour, how many and BrickLink's numbers.
    fn web_candidates(&self, target: Target) -> Vec<(String, u16, u32, Option<(String, u32)>, String)> {
        match target {
            Target::Export => {
                self.export_list()
                    .map(|list| {
                        list.lines
                            .iter()
                            .map(|l| (l.part.clone(), l.color, l.qty, cost::key_of(l).ok(), l.color_name.clone()))
                            .collect()
                    })
                    .unwrap_or_default()
            }
            Target::GetParts(scope) => self
                .wanted_lines_raw(scope)
                .unwrap_or_default()
                .into_iter()
                .map(|l| {
                    let key = self.catalog.find(&l.part).and_then(|id| cost::key_for(&self.catalog, id, l.color));
                    let name = self.catalog.color_name(l.color).to_owned();
                    (l.part, l.color, l.qty, key, name)
                })
                .collect(),
        }
    }

    /// The flagged lines of a Wanted list, when a check applies to this model.
    fn web_flagged(&self, target: Target) -> Vec<(AskRow, bool)> {
        let basis = self.web_basis();
        let Some(checks) = basis.applies() else { return Vec::new() };
        let index = Index::new(checks);
        self.web_candidates(target)
            .into_iter()
            .filter_map(|(part, color, qty, bricklink, colour)| {
                let probe = Probe { part: bom::part_number(&part), color, bricklink };
                let (check, _) = index.find(&probe)?;
                check.is_flag().then(|| {
                    let suggestion = check.stand_in.as_ref().map(|s| Self::stand_in_for(s, &part, &|c| self.colour_words(c)));
                    (AskRow { part, colour, qty, status: check.status, note: check.note.clone(), suggestion }, check.status == Status::Unavailable)
                })
            })
            .collect()
    }

    fn colour_words(&self, code: u16) -> String {
        self.catalog.color_name(code).to_owned()
    }

    /// Before a Wanted list is made: when the web check flags some of its
    /// lines and the person has not answered yet, put the question up and
    /// return true — the caller does nothing more now. False: go on.
    pub(crate) fn web_wanted_gate(&mut self, target: Target) -> bool {
        if self.parts_list.web.decided.is_some() || self.parts_list.web.ask.is_some() {
            return self.parts_list.web.ask.is_some();
        }
        let rows = self.web_flagged(target);
        if rows.is_empty() {
            return false;
        }
        let basis = match self.web_basis().applies() {
            Some(c) => as_of(c),
            None => String::new(),
        };
        let unavailable = rows.iter().filter(|(_, no)| *no).count();
        self.parts_list.web.ask = Some(Ask { target, rows: rows.into_iter().map(|(r, _)| r).collect(), unavailable, leave_out: false, basis });
        true
    }

    /// The part numbers and colours the web check says cannot be had, in a
    /// list about to be made: what a decision to leave them out takes out.
    pub(crate) fn web_unavailable(&self, target: Target) -> Vec<(String, u16)> {
        let basis = self.web_basis();
        let Some(checks) = basis.applies() else { return Vec::new() };
        let index = Index::new(checks);
        self.web_candidates(target)
            .into_iter()
            .filter(|(part, color, _, bricklink, _)| {
                let probe = Probe { part: bom::part_number(part), color: *color, bricklink: bricklink.clone() };
                index.find(&probe).is_some_and(|(c, _)| c.status == Status::Unavailable)
            })
            .map(|(part, color, ..)| (bom::part_number(&part), color))
            .collect()
    }

    /// The question, while it is up.
    fn web_ask_window(&mut self, ctx: &egui::Context) {
        let Some(mut ask) = self.parts_list.web.ask.take() else { return };
        let intro = match ask.target {
            Target::Export => plural(
                ask.rows.len(),
                "The web check flags {n} line of this BrickLink list. Nothing has been written yet.",
                "The web check flags {n} lines of this BrickLink list. Nothing has been written yet.",
            ),
            Target::GetParts(_) => plural(
                ask.rows.len(),
                "The web check flags {n} line of the list for LEFA. Nothing has been sent yet.",
                "The web check flags {n} lines of the list for LEFA. Nothing has been sent yet.",
            ),
        };
        let go = match ask.target {
            Target::Export => t("Export"),
            Target::GetParts(_) => t("Continue"),
        };
        let view = AskView { intro: &intro, basis: &ask.basis, rows: &ask.rows, unavailable: ask.unavailable, go };
        match crate::ui::parts_list::wanted_ask(ctx, &view, &mut ask.leave_out) {
            None => self.parts_list.web.ask = Some(ask),
            Some(AskAction::Cancel) => {}
            Some(AskAction::Go) => self.web_ask_go(&ask),
        }
    }

    /// The question was answered Go: make the list as decided.
    fn web_ask_go(&mut self, ask: &Ask) {
        let leave_out = ask.leave_out && ask.unavailable > 0;
        self.parts_list.web.decided = Some(leave_out);
        match ask.target {
            Target::Export => {
                let n = if leave_out { self.web_unavailable(Target::Export).len() } else { 0 };
                self.export_after_web_question(n);
                self.parts_list.web.decided = None;
            }
            // The Get parts dialog carries on, and clears this.
            Target::GetParts(_) => self.parts_list.web.resume_parts = true,
        }
    }

    /// For tests: the question that is up, as its rows and how many of them
    /// cannot be had.
    #[doc(hidden)]
    pub fn web_question(&self) -> Option<(Vec<AskRow>, usize)> {
        self.parts_list.web.ask.as_ref().map(|a| (a.rows.clone(), a.unavailable))
    }

    /// For tests: answer the question as its buttons do.
    #[doc(hidden)]
    pub fn web_answer(&mut self, go: bool, leave_out: bool) {
        let Some(mut ask) = self.parts_list.web.ask.take() else { return };
        ask.leave_out = leave_out;
        if go {
            self.web_ask_go(&ask);
        }
    }

    /// The Get parts lines, with the unavailable ones taken out when that was
    /// decided.
    pub(crate) fn wanted_lines(&self, scope: Scope) -> Option<Vec<litor_lefa::WantedLine>> {
        let mut lines = self.wanted_lines_raw(scope)?;
        if self.parts_list.web.decided == Some(true) {
            let out = self.web_unavailable(Target::GetParts(scope));
            lines.retain(|l| !out.iter().any(|(p, c)| *p == bom::part_number(&l.part) && *c == l.color));
        }
        Some(lines)
    }

    /// The BrickLink list's lines, with the unavailable ones taken out when
    /// that was decided.
    pub(super) fn web_wanted_bom(&self, list: bom::Bom) -> bom::Bom {
        if self.parts_list.web.decided != Some(true) {
            return list;
        }
        let basis = self.web_basis();
        let Some(checks) = basis.applies() else { return list };
        let drop: Vec<usize> = litor_build::part_checks::flags(&list, &Index::new(checks)).into_iter().filter(|f| f.is_unavailable()).map(|f| f.line).collect();
        litor_build::part_checks::without(&list, &drop)
    }
}

/// The wire answer as the engine's plain data.
fn checks_of(wire: &litor_lefa::PartChecks) -> Checks {
    Checks {
        revision: wire.revision,
        checked_at: wire.checked_at.clone(),
        source: wire.source.clone(),
        lines: wire
            .lines
            .iter()
            .map(|l| Check {
                part: l.part.clone(),
                color: l.color,
                bl_part: l.bl_part.clone(),
                bl_color: l.bl_color,
                quantity: l.quantity,
                status: match l.status {
                    litor_lefa::CheckStatus::Ok => Status::Ok,
                    litor_lefa::CheckStatus::Scarce => Status::Scarce,
                    litor_lefa::CheckStatus::Unavailable => Status::Unavailable,
                    litor_lefa::CheckStatus::Substitute => Status::Substitute,
                    litor_lefa::CheckStatus::Unknown => Status::Unknown,
                },
                note: l.note.clone(),
                stand_in: l.substitute.as_ref().map(|s| StandIn { part: s.part.clone(), color: s.color }),
            })
            .collect(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_shows_as_its_day() {
        assert_eq!(day("2026-12-04T03:12:00Z"), "2026-12-04");
        assert_eq!(day("yesterday"), "yesterday");
        assert_eq!(day(""), "");
    }

    #[test]
    fn the_wire_status_maps_to_the_engines() {
        let wire = litor_lefa::PartChecks::parse(br#"{"revision":3,"lines":[{"part":"3001","color":4,"status":"substitute","substitute":{"part":"3002"}}]}"#).unwrap();
        let c = checks_of(&wire);
        assert_eq!(c.revision, Some(3));
        assert_eq!(c.lines[0].status, Status::Substitute);
        assert_eq!(c.lines[0].stand_in, Some(StandIn { part: "3002".into(), color: None }));
    }
}
