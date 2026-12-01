//! Replace colour… — the app side of `ui::recolour`.
//!
//! The colour to replace comes from the selection when there is one, from
//! the colours in scope, or from the model itself with the eyedropper: the
//! next click in the viewport takes that part's colour instead of selecting
//! it. Replace paints every part of it in scope with
//! [`litor_build::Workspace::paint_many`] — one edit, so one undo — and a
//! part never made in the new colour is painted all the same, and named.

use litor_build::recolour::{self, Recolour, Scope};
use litor_model::PartInstanceId;

use super::{LitorApp, Tab};
use crate::i18n::{plural, t, tf};
use crate::ui::generate_steps::Reach;
use crate::ui::parts::Swatch;
use crate::ui::recolour::{self as view, Action};

/// How many part numbers a warning names before it says "…".
const NAMED: usize = 4;

#[derive(Default)]
pub struct ReplaceColour {
    pub open: bool,
    pub reach: Reach,
    pub from: Option<u16>,
    pub to: Option<u16>,
    /// The eyedropper is out.
    pub picking: bool,
}

impl LitorApp {
    /// Open the window with `from` chosen, or the selection's colour, or
    /// the colour in hand.
    pub(super) fn open_replace_colour(&mut self, from: Option<u16>) {
        let model = self.workspace.model();
        if model.is_empty() {
            self.status = t("The model has no parts yet.").into();
            return;
        }
        let picked = self.selection.primary().and_then(|id| model.get(id)).map(|i| i.color);
        let from = from.or(picked).or_else(|| model.iter().any(|i| i.color == self.active_color).then_some(self.active_color));
        let rc = &mut self.replace_colour;
        rc.from = from;
        rc.to = None;
        rc.picking = false;
        if rc.reach == Reach::Submodel && self.active_submodel.is_none() {
            rc.reach = Reach::Model;
        }
        // A selection of one is where the colour came from, not a scope.
        if rc.reach == Reach::Selection && self.selection.len() < 2 {
            rc.reach = Reach::Model;
        }
        rc.open = true;
        self.tab = Tab::Build;
    }

    fn recolour_scope(&self) -> Scope {
        match self.replace_colour.reach {
            Reach::Model => Scope::Model,
            Reach::Submodel => self.active_submodel.map_or(Scope::Model, Scope::Submodel),
            Reach::Selection => Scope::Parts(self.selection.iter().collect()),
        }
    }

    fn swatch(&self, code: u16) -> Swatch {
        let c = self.catalog.color(code);
        Swatch { code, rgb: c.rgb, alpha: c.alpha, name: self.catalog.color_name(code).to_owned() }
    }

    fn recolour_plan(&self) -> Option<(u16, u16, Recolour)> {
        let rc = &self.replace_colour;
        let (from, to) = (rc.from?, rc.to?);
        let r = recolour::recolour(self.workspace.model(), &self.recolour_scope(), from, to, |part, colour| {
            crate::palettes::made_in(&self.catalog, part, colour)
        });
        Some((from, to, r))
    }

    /// With the eyedropper out, a click in the viewport picks a colour
    /// rather than a part. Whether it took the click.
    pub(super) fn eyedrop_colour(&mut self, hit: Option<PartInstanceId>) -> bool {
        if !(self.replace_colour.open && self.replace_colour.picking) {
            return false;
        }
        match hit.and_then(|id| self.workspace.model().get(id)).map(|i| i.color) {
            Some(colour) => {
                self.replace_colour.from = Some(colour);
                self.replace_colour.picking = false;
                self.status = tf("Replacing {colour}.", &[("colour", &self.catalog.color_name(colour))]);
            }
            None => self.status = t("Nothing there · click a part to take its colour.").into(),
        }
        true
    }

    pub(super) fn replace_colour_window(&mut self, ctx: &egui::Context) {
        if !self.replace_colour.open {
            return;
        }
        let scope = self.recolour_scope();
        let in_scope: Vec<(Swatch, usize)> =
            recolour::colours_in(self.workspace.model(), &scope).into_iter().map(|(c, n)| (self.swatch(c), n)).collect();
        let palette: Vec<Swatch> = self.catalog.palette().iter().map(|p| self.swatch(p.code)).collect();
        let from = self.replace_colour.from.map(|c| self.swatch(c));
        let to = self.replace_colour.to.map(|c| self.swatch(c));
        let outcome = match self.recolour_plan() {
            Some((_, _, r)) => {
                let model = self.workspace.model();
                let mut names: Vec<String> = r
                    .unmade
                    .iter()
                    .filter_map(|id| model.get(*id))
                    .map(|i| self.catalog.designation(i.part).to_owned())
                    .collect();
                names.sort();
                names.dedup();
                let unmade_count = names.len();
                names.truncate(NAMED);
                view::Outcome {
                    parts: r.parts.len(),
                    locked: r.locked,
                    unmade: names,
                    unmade_count,
                    unknown: r.unknown,
                    has_data: self.catalog.has_availability(),
                }
            }
            None => view::Outcome::default(),
        };
        let submodel = self.active_submodel.and_then(|s| self.workspace.model().submodel(s)).map(|s| s.name.clone());
        let mut reach = self.replace_colour.reach;
        let mut open = true;
        let mut action = None;
        egui::Window::new(t("Replace colour"))
            .id(egui::Id::unique("litor.replace_colour"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                action = view::panel(
                    ui,
                    view::View {
                        reach: &mut reach,
                        submodel: submodel.as_deref(),
                        selected: self.selection.len(),
                        from: from.as_ref(),
                        to: to.as_ref(),
                        in_scope: &in_scope,
                        palette: &palette,
                        picking: self.replace_colour.picking,
                        outcome: &outcome,
                    },
                );
            });
        self.replace_colour.reach = reach;
        match action {
            Some(Action::From(code)) => {
                self.replace_colour.from = Some(code);
                self.replace_colour.picking = false;
            }
            Some(Action::To(code)) => self.replace_colour.to = Some(code),
            Some(Action::Eyedropper) => self.replace_colour.picking = !self.replace_colour.picking,
            Some(Action::Apply) => {
                self.apply_replace_colour();
                open = false;
            }
            Some(Action::Cancel) => open = false,
            None => {}
        }
        if !open {
            self.replace_colour.open = false;
            self.replace_colour.picking = false;
        }
    }

    fn apply_replace_colour(&mut self) {
        let Some((from, to, r)) = self.recolour_plan() else { return };
        let n = self.workspace.paint_many(&self.catalog, &r.parts, to);
        let (from, to) = (self.catalog.color_name(from).to_owned(), self.catalog.color_name(to).to_owned());
        self.status = if r.unmade.is_empty() {
            tf("{from} replaced with {to} on {parts}.", &[("from", &from), ("to", &to), ("parts", &crate::ui::steps::parts(n))])
        } else {
            tf(
                "{from} replaced with {to} on {parts} — {unmade} of them were never made in {to}.",
                &[("from", &from), ("to", &to), ("parts", &crate::ui::steps::parts(n)), ("unmade", &r.unmade.len())],
            )
        };
        if n == 0 {
            self.status = plural(r.locked, "Nothing changed · {n} locked part.", "Nothing changed · {n} locked parts.");
        }
    }
}
