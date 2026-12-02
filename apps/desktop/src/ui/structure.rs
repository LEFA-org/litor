//! BUILD's left dock, Structure tab: the model as a tree — the model,
//! its submodels, the groups in each, and the parts.
//!
//! Under a submodel come its own submodels, then its groups, then its parts
//! that are in no group there. A group lists the groups inside it and then
//! its own parts.
//!
//! Drawn from the model alone, so a test can drive it. What a click asks for
//! comes back as a [`StructureAction`] for the app to carry out.

use std::collections::{BTreeSet, HashMap};

use egui::{Rect, Ui, Vec2, pos2, vec2};
use litor_model::{GroupId, Model, PartId, PartInstanceId, SubmodelId};
use ultima_egui::icons as lucide;

use super::parts::{glyph, icon_button};
use crate::i18n::t;
use crate::theme;
use crate::ui::kit::Tip;

/// The tree's own state: what is folded open, what is being renamed, and
/// what the filter holds.
#[derive(Debug, Clone)]
pub struct TreeState {
    pub filter: String,
    /// Submodels showing what is inside them.
    pub expanded: BTreeSet<SubmodelId>,
    /// A submodel being renamed, and the name typed so far.
    pub renaming: Option<(SubmodelId, String)>,
    /// Put the cursor in the rename box the next time it is drawn.
    pub rename_focus: bool,
    /// Groups showing what is inside them.
    pub expanded_groups: BTreeSet<GroupId>,
    /// A group being renamed, and the name typed so far.
    pub renaming_group: Option<(GroupId, String)>,
}

impl Default for TreeState {
    fn default() -> Self {
        Self {
            filter: String::new(),
            expanded: BTreeSet::from([SubmodelId::ROOT]),
            renaming: None,
            rename_focus: false,
            expanded_groups: BTreeSet::new(),
            renaming_group: None,
        }
    }
}

/// What the Structure tab asked for.
#[derive(Debug, Clone, PartialEq)]
pub enum StructureAction {
    /// Work inside this submodel, or stop when it already is the one.
    Focus(SubmodelId),
    /// Select a part; `add` keeps the rest of the selection.
    Select { id: PartInstanceId, add: bool },
    /// Hide or show these parts.
    SetHidden(Vec<PartInstanceId>, bool),
    /// Lock these parts against editing, or unlock them.
    SetLocked(Vec<PartInstanceId>, bool),
    /// Lock a submodel and everything inside it, or unlock it.
    LockSubmodel(SubmodelId, bool),
    /// Show this submodel alone, the rest faded.
    IsolateSubmodel(SubmodelId),
    /// Show this part alone.
    IsolatePart(PartInstanceId),
    /// A new, empty submodel inside the one in focus.
    NewSubmodel,
    /// A new submodel made of the selected parts.
    FromSelection,
    ShowAll,
    /// Fade everything outside the submodel in focus, or stop.
    Isolate(bool),
    /// Open the rename box on this submodel's row.
    StartRename(SubmodelId),
    Rename(SubmodelId, String),
    DuplicateLinked(SubmodelId),
    Release(SubmodelId),
    /// Put a submodel, and everything inside it, inside another one — or
    /// in the model itself.
    MoveSubmodel { id: SubmodelId, into: SubmodelId },
    SelectInstance(SubmodelId),
    /// A new group made of the selected parts.
    GroupSelection,
    /// Select every part in a group; `add` keeps the rest of the selection.
    SelectGroup { id: GroupId, add: bool },
    /// Show this group alone.
    IsolateGroup(GroupId),
    RenameGroup(GroupId, String),
    /// Take a group apart; its parts stay.
    Ungroup(GroupId),
    /// The reference images, which live behind this tab.
    OpenReference,
}

/// What the tree is drawn from.
pub struct TreeInput<'a> {
    pub model: &'a Model,
    /// A part's name: "Brick 2 x 4".
    pub name: &'a dyn Fn(PartId) -> String,
    pub selected: &'a dyn Fn(PartInstanceId) -> bool,
    /// The submodel in focus.
    pub active: Option<SubmodelId>,
    /// Whether everything outside the submodel in focus is faded.
    pub isolate: bool,
    pub has_selection: bool,
}

/// One line of the tree, flattened.
#[derive(Debug, Clone, PartialEq)]
pub enum Line {
    Submodel {
        id: SubmodelId,
        depth: usize,
        name: String,
        /// Parts in it and everything inside it.
        parts: usize,
        hidden: usize,
        /// How many instances share its definition, when it is linked.
        linked: Option<usize>,
        /// Whether anything is inside it to fold open.
        inner: bool,
        open: bool,
    },
    Group {
        id: GroupId,
        depth: usize,
        name: String,
        /// Parts in it and in the groups inside it.
        parts: usize,
        hidden: usize,
        open: bool,
    },
    Part { id: PartInstanceId, depth: usize, name: String, hidden: bool },
}

/// Counts across the whole model, for the footer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Totals {
    /// Submodels, not counting the model itself.
    pub submodels: usize,
    pub groups: usize,
    pub hidden: usize,
}

/// The groups of a model, arranged for drawing.
struct Groups<'a> {
    model: &'a Model,
    /// Every part: what it is, whether it is hidden, its submodel.
    info: HashMap<PartInstanceId, (PartId, bool, SubmodelId)>,
    /// The groups at the top of each submodel.
    top: HashMap<SubmodelId, Vec<GroupId>>,
    children: HashMap<GroupId, Vec<GroupId>>,
    /// Parts drawn under their group rather than under their submodel.
    under_group: std::collections::HashSet<PartInstanceId>,
}

impl<'a> Groups<'a> {
    fn new(model: &'a Model) -> Self {
        let info = model.iter().map(|i| (i.id, (i.part, i.hidden, i.submodel))).collect::<HashMap<_, _>>();
        let mut top: HashMap<SubmodelId, Vec<GroupId>> = HashMap::new();
        let mut children: HashMap<GroupId, Vec<GroupId>> = HashMap::new();
        let mut under_group = std::collections::HashSet::new();
        for g in model.groups() {
            match g.parent.filter(|p| *p != g.id && model.group(*p).is_some()) {
                Some(p) => children.entry(p).or_default().push(g.id),
                None => top.entry(g.submodel).or_default().push(g.id),
            }
            // A part from a submodel deeper down is listed there too.
            for p in &g.members {
                if info.get(p).is_some_and(|i: &(PartId, bool, SubmodelId)| i.2 == g.submodel) {
                    under_group.insert(*p);
                }
            }
        }
        Self { model, info, top, children, under_group }
    }

    /// Every part in a group and the groups inside it.
    fn held(&self, id: GroupId) -> Vec<PartInstanceId> {
        let mut out = Vec::new();
        let mut queue = vec![(id, 0usize)];
        while let Some((g, depth)) = queue.pop() {
            if let Some(group) = self.model.group(g) {
                out.extend(group.members.iter().copied().filter(|p| self.info.contains_key(p)));
            }
            if depth < 64 {
                queue.extend(self.children.get(&g).into_iter().flatten().map(|c| (*c, depth + 1)));
            }
        }
        out
    }

    /// Whether a filter finds anything in a group: its name, or a part's.
    fn matches(&self, id: GroupId, query: &str, name_of: &mut dyn FnMut(PartId) -> String) -> bool {
        self.model.group(id).is_some_and(|g| g.name.to_lowercase().contains(query))
            || self.held(id).iter().any(|p| name_of(self.info[p].0).to_lowercase().contains(query))
    }

    /// A group's line, and when it is open, its groups and its parts.
    fn emit(
        &self,
        out: &mut Vec<Line>,
        state: &TreeState,
        id: GroupId,
        depth: usize,
        query: &str,
        name_of: &mut dyn FnMut(PartId) -> String,
    ) {
        let Some(g) = self.model.group(id) else { return };
        let filtering = !query.is_empty();
        if filtering && !self.matches(id, query, name_of) {
            return;
        }
        let held = self.held(id);
        if held.is_empty() {
            return;
        }
        let hidden = held.iter().filter(|p| self.info[*p].1).count();
        let open = filtering || state.expanded_groups.contains(&id);
        out.push(Line::Group { id, depth, name: g.name.clone(), parts: held.len(), hidden, open });
        if !open || depth > 64 {
            return;
        }
        for child in self.children.get(&id).into_iter().flatten() {
            self.emit(out, state, *child, depth + 1, query, name_of);
        }
        // A group found by its own name shows everything in it.
        let named = filtering && g.name.to_lowercase().contains(query);
        for p in &g.members {
            let Some((part, hidden, _)) = self.info.get(p).copied() else { continue };
            let name = name_of(part);
            if filtering && !named && !name.to_lowercase().contains(query) {
                continue;
            }
            out.push(Line::Part { id: *p, depth: depth + 1, name, hidden });
        }
    }
}

/// The tree as lines, in drawing order: a submodel's own submodels, then
/// its groups, then its parts, each only when it is open. With a filter,
/// everything that matches is shown, with the submodels on its way.
pub fn lines(input: &TreeInput<'_>, state: &TreeState) -> (Vec<Line>, Totals) {
    let model = input.model;
    let tree = model.submodel_tree();
    let mut direct: HashMap<SubmodelId, Vec<(PartInstanceId, PartId, bool)>> = HashMap::new();
    let mut totals = Totals { submodels: tree.len().saturating_sub(1), groups: 0, hidden: 0 };
    for inst in model.iter() {
        direct.entry(inst.submodel).or_default().push((inst.id, inst.part, inst.hidden));
        totals.hidden += inst.hidden as usize;
    }
    let groups = Groups::new(model);
    totals.groups = model.groups().iter().filter(|g| !groups.held(g.id).is_empty()).count();

    // Parts and hidden parts in each subtree, summed from the leaves up.
    let mut parts: HashMap<SubmodelId, (usize, usize)> = HashMap::new();
    for (id, _) in tree.iter().rev() {
        let own = direct.get(id).map_or((0, 0), |v| (v.len(), v.iter().filter(|p| p.2).count()));
        let inner = model
            .children_of(*id)
            .map(|c| parts.get(&c.id).copied().unwrap_or_default())
            .fold((0, 0), |a, b| (a.0 + b.0, a.1 + b.1));
        parts.insert(*id, (own.0 + inner.0, own.1 + inner.1));
    }

    let query = state.filter.trim().to_lowercase();
    let filtering = !query.is_empty();
    // With a filter: which parts match, and which submodels lead to one.
    let mut part_names: HashMap<PartId, String> = HashMap::new();
    let mut name_of = |part: PartId| -> String {
        part_names.entry(part).or_insert_with(|| (input.name)(part)).clone()
    };
    let mut keep: BTreeSet<SubmodelId> = BTreeSet::new();
    if filtering {
        for (id, _) in &tree {
            let Some(sub) = model.submodel(*id) else { continue };
            let hit = sub.name.to_lowercase().contains(&query)
                || direct.get(id).is_some_and(|v| {
                    v.iter().any(|p| name_of(p.1).to_lowercase().contains(&query))
                })
                || groups.top.get(id).is_some_and(|v| v.iter().any(|g| groups.matches(*g, &query, &mut name_of)));
            if hit {
                // Keep it and every submodel above it.
                let mut at = Some(*id);
                while let Some(current) = at {
                    if !keep.insert(current) {
                        break;
                    }
                    at = model.submodel(current).and_then(|s| s.parent);
                }
            }
        }
    }

    let mut out = Vec::new();
    // Walk depth-first, skipping what sits inside a folded submodel.
    let mut folded_below: Option<usize> = None;
    let mut stack: Vec<(SubmodelId, usize)> = Vec::new();
    let flush = |out: &mut Vec<Line>, id: SubmodelId, depth: usize, name_of: &mut dyn FnMut(PartId) -> String| {
        for g in groups.top.get(&id).into_iter().flatten() {
            groups.emit(out, state, *g, depth + 1, &query, name_of);
        }
        if let Some(own) = direct.get(&id) {
            for (pid, part, hidden) in own {
                if groups.under_group.contains(pid) {
                    continue;
                }
                let name = name_of(*part);
                if filtering && !name.to_lowercase().contains(&query) {
                    continue;
                }
                out.push(Line::Part { id: *pid, depth: depth + 1, name, hidden: *hidden });
            }
        }
    };
    for (id, depth) in &tree {
        // Close the submodels this one is not inside: their parts follow
        // their own submodels.
        while let Some((open, d)) = stack.last().copied() {
            if d >= *depth {
                stack.pop();
                flush(&mut out, open, d, &mut name_of);
            } else {
                break;
            }
        }
        if let Some(limit) = folded_below {
            if *depth > limit {
                continue;
            }
            folded_below = None;
        }
        if filtering && !keep.contains(id) {
            folded_below = Some(*depth);
            continue;
        }
        let Some(sub) = model.submodel(*id) else { continue };
        let (count, hidden) = parts.get(id).copied().unwrap_or_default();
        let inner = model.children_of(*id).next().is_some()
            || direct.get(id).is_some_and(|v| !v.is_empty())
            || groups.top.contains_key(id);
        let open = filtering || state.expanded.contains(id);
        out.push(Line::Submodel {
            id: *id,
            depth: *depth,
            name: sub.name.clone(),
            parts: count,
            hidden,
            linked: sub.link.map(|l| model.link_members(l.group).len()),
            inner,
            open,
        });
        if open {
            stack.push((*id, *depth));
        } else {
            folded_below = Some(*depth);
        }
    }
    while let Some((open, d)) = stack.pop() {
        flush(&mut out, open, d, &mut name_of);
    }
    (out, totals)
}

/// How far each level of the tree steps in.
const INDENT: f32 = 16.0;

/// The Structure tab, above its footer: the filter, the Model row with its
/// actions, and the tree.
pub fn structure(ui: &mut Ui, state: &mut TreeState, input: &TreeInput<'_>) -> Option<StructureAction> {
    let mut action = None;
    let (lines, totals) = lines(input, state);

    super::parts::padded(ui, |ui| {
        ui.add(
            ultima_egui::TextInput::new(&mut state.filter)
                .leading_icon(lucide::SEARCH)
                .hint(t("Filter the tree")),
        );
        ui.add_space(theme::space::MD);
        ui.horizontal(|ui| {
            ui.set_height(theme::metric::ROW);
            theme::label(ui, t("Model"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = theme::space::XXS;
                let more = icon_button(ui, lucide::ELLIPSIS, t("More"), true);
                ultima_egui::dropdown_menu(&more, 240.0, |ui| model_menu(ui, input, &mut action));
                if icon_button(ui, lucide::EYE, t("Show all"), totals.hidden > 0)
                    .disabled_tip(t("Nothing is hidden"))
                    .tip(t("Show every hidden part"))
                    .clicked()
                {
                    action = Some(StructureAction::ShowAll);
                }
                if icon_button(ui, lucide::LAYERS, t("Make submodel"), input.has_selection)
                    .disabled_tip(t("Select the parts to make it from first"))
                    .tip(t("A new submodel made of the selected parts"))
                    .clicked()
                {
                    action = Some(StructureAction::FromSelection);
                }
                if icon_button(ui, lucide::PLUS, t("New submodel"), true)
                    .tip(t("A new, empty submodel inside the one in focus"))
                    .clicked()
                {
                    action = Some(StructureAction::NewSubmodel);
                }
            });
        });
    });

    let height = (ui.available_height()).max(theme::metric::ROW * 3.0);
    let row = theme::metric::ROW;
    // **Rows reach 8 in from the dock's edge**, inside its 16 px inset, so
    // the selection's fill is wider than the text it holds.
    egui::Frame::NONE
        .inner_margin(egui::Margin::symmetric(theme::space::MD as i8, 0))
        .show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt("litor.structure.tree")
                .max_height(height)
                .auto_shrink([false, false])
                .show_rows(ui, row, lines.len(), |ui, range| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    for line in &lines[range] {
                        if let Some(a) = tree_row(ui, state, input, line) {
                            action = Some(a);
                        }
                    }
                });
        });
    if lines.len() <= 1 && state.filter.trim().is_empty() {
        super::parts::padded(ui, |ui| {
            super::hint(ui, t("A model is one submodel until you make another."));
        });
    } else if lines.is_empty() {
        super::parts::padded(ui, |ui| super::hint(ui, t("Nothing matches.")));
    }
    action
}

/// The Model row's More menu: what acts on the submodel in focus, and the
/// way to the reference images.
fn model_menu(ui: &mut Ui, input: &TreeInput<'_>, action: &mut Option<StructureAction>) {
    let focus = input.active.filter(|id| *id != SubmodelId::ROOT);
    let linked = focus.and_then(|id| input.model.submodel(id)).is_some_and(|s| s.link.is_some());
    let item = |ui: &mut Ui, label: &str, enabled: bool| {
        ui.add(ultima_egui::MenuItem::new(label).enabled(enabled))
    };
    if item(ui, t("Group selection"), input.has_selection).clicked() {
        *action = Some(StructureAction::GroupSelection);
        ui.close();
    }
    ultima_egui::menu_separator(ui);
    if let Some(id) = focus {
        if item(ui, t("Rename…"), true).clicked() {
            *action = Some(StructureAction::StartRename(id));
            ui.close();
        }
        if ui.add(ultima_egui::MenuItem::new(t("Show only this submodel")).selected(input.isolate)).clicked() {
            *action = Some(StructureAction::Isolate(!input.isolate));
            ui.close();
        }
        if item(ui, t("Select its parts"), true).clicked() {
            *action = Some(StructureAction::SelectInstance(id));
            ui.close();
        }
        if item(ui, t("Duplicate linked"), true).clicked() {
            *action = Some(StructureAction::DuplicateLinked(id));
            ui.close();
        }
        if item(ui, t("Release link"), linked).clicked() {
            *action = Some(StructureAction::Release(id));
            ui.close();
        }
    } else {
        super::hint(ui, t("Pick a submodel for its actions."));
    }
    ultima_egui::menu_separator(ui);
    if item(ui, t("Reference images…"), true).clicked() {
        *action = Some(StructureAction::OpenReference);
        ui.close();
    }
}

/// One line of the tree.
fn tree_row(ui: &mut Ui, state: &mut TreeState, input: &TreeInput<'_>, line: &Line) -> Option<StructureAction> {
    let mut action = None;
    let (rect, response) = ui.allocate_exact_size(
        vec2(ui.available_width(), theme::metric::ROW),
        egui::Sense::click(),
    );
    let (depth, selected, hidden, label) = match line {
        Line::Submodel { id, depth, name, parts, hidden, .. } => {
            (*depth, input.active == Some(*id), *parts > 0 && hidden == parts, name.as_str())
        }
        Line::Group { id, depth, name, parts, hidden, .. } => {
            let held = input.model.group_parts(*id);
            let all = !held.is_empty() && held.iter().all(|p| (input.selected)(*p));
            (*depth, all, *parts > 0 && hidden == parts, name.as_str())
        }
        Line::Part { id, depth, name, hidden } => (*depth, (input.selected)(*id), *hidden, name.as_str()),
    };
    // Locked, and whether by its own lock or by a submodel around it, which
    // only that submodel's lock can undo.
    let model = input.model;
    let (locked, own_lock) = match line {
        Line::Part { id, .. } => (model.is_locked(*id), model.locks().parts.contains(id)),
        Line::Submodel { id, .. } => (model.submodel_locked(*id), model.locks().submodels.contains(id)),
        Line::Group { id, .. } => {
            let held = model.group_parts(*id);
            let all = !held.is_empty() && held.iter().all(|p| model.is_locked(*p));
            (all, all && held.iter().all(|p| model.locks().parts.contains(p)))
        }
    };
    let name_for_reader = if locked { format!("{label} ({})", t("locked")) } else { label.to_owned() };
    response.widget_info(|| {
        egui::WidgetInfo::selected(egui::Role::TreeItem, true, selected, name_for_reader.clone())
    });

    if let Line::Group { id, .. } = line
        && let Some((target, text)) = state.renaming_group.as_mut()
        && *target == *id
    {
        let field = Rect::from_min_max(
            pos2(rect.left() + theme::space::MD + depth as f32 * INDENT + INDENT, rect.top() + 1.0),
            pos2(rect.right(), rect.bottom() - 1.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
        let edit = child.add(
            ultima_egui::TextInput::new(text)
                .size(ultima_egui::Size::Sm)
                .id_salt(("litor.structure.rename_group", id.0)),
        );
        if std::mem::take(&mut state.rename_focus) {
            edit.request_focus();
        }
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter && !text.trim().is_empty() {
            action = Some(StructureAction::RenameGroup(*id, text.trim().to_owned()));
            state.renaming_group = None;
        } else if edit.lost_focus() {
            state.renaming_group = None;
        }
        return action;
    }

    // Renaming draws a field in place of the row.
    if let Line::Submodel { id, .. } = line
        && let Some((target, text)) = state.renaming.as_mut()
        && *target == *id
    {
        let field = Rect::from_min_max(
            pos2(rect.left() + theme::space::MD + depth as f32 * INDENT + INDENT, rect.top() + 1.0),
            pos2(rect.right(), rect.bottom() - 1.0),
        );
        let mut child = ui.new_child(egui::UiBuilder::new().max_rect(field));
        let edit = child.add(
            ultima_egui::TextInput::new(text)
                .size(ultima_egui::Size::Sm)
                .id_salt(("litor.structure.rename", id.0)),
        );
        if std::mem::take(&mut state.rename_focus) {
            edit.request_focus();
        }
        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
        if enter && !text.trim().is_empty() {
            action = Some(StructureAction::Rename(*id, text.trim().to_owned()));
            state.renaming = None;
        } else if edit.lost_focus() {
            state.renaming = None;
        }
        return action;
    }

    let painter = ui.painter();
    if selected {
        let fill = if response.hovered() { theme::pressed() } else { theme::selected() };
        painter.rect_filled(rect, theme::radius::CARD, fill);
    } else if response.hovered() {
        painter.rect_filled(rect, theme::radius::CARD, theme::hover());
    }
    let ink = if hidden {
        theme::ink_muted().gamma_multiply(0.7)
    } else if selected || response.hovered() {
        theme::ink()
    } else {
        theme::ink_muted()
    };
    let icon_size = theme::metric::ICON_SM;
    let mut x = rect.left() + theme::space::MD + depth as f32 * INDENT;
    let centre = rect.center().y;
    let square = |x: f32| Rect::from_center_size(pos2(x + icon_size / 2.0, centre), Vec2::splat(icon_size));

    // The chevron, for a submodel with something inside it.
    let mut chevron_hit = false;
    if let Line::Submodel { id, inner, open, .. } = line {
        let chevron = square(x);
        if *inner {
            glyph(
                painter,
                chevron.shrink(1.0),
                if *open { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT },
                theme::ink_muted(),
            );
            let hit = ui.interact(chevron.expand(3.0), ui.scope_id().with(("litor.structure.fold", id.0)), egui::Sense::click());
            if hit.clicked() {
                chevron_hit = true;
                if !state.expanded.remove(id) {
                    state.expanded.insert(*id);
                }
            }
        }
    }
    // A group always has something in it: an empty one is gone.
    if let Line::Group { id, open, .. } = line {
        let chevron = square(x);
        glyph(
            painter,
            chevron.shrink(1.0),
            if *open { lucide::CHEVRON_DOWN } else { lucide::CHEVRON_RIGHT },
            theme::ink_muted(),
        );
        let hit = ui.interact(chevron.expand(3.0), ui.scope_id().with(("litor.structure.fold_group", id.0)), egui::Sense::click());
        if hit.clicked() {
            chevron_hit = true;
            if !state.expanded_groups.remove(id) {
                state.expanded_groups.insert(*id);
            }
        }
    }
    x += INDENT;
    let painter = ui.painter();
    let icon = match line {
        Line::Submodel { id, .. } if *id == SubmodelId::ROOT => lucide::BOXES,
        Line::Submodel { .. } => lucide::COMPONENT,
        Line::Group { .. } => lucide::GROUP,
        Line::Part { .. } => lucide::BOX,
    };
    glyph(painter, square(x), icon, ink);
    x += icon_size + theme::space::SM;

    // The right end: a count, or the eye and isolate actions under the
    // pointer, or the eye-off of something hidden.
    let mut right = rect.right() - theme::space::MD;
    let hovered = ui.rect_contains_pointer(rect);
    let ids_of = |line: &Line| -> Vec<PartInstanceId> {
        match line {
            Line::Part { id, .. } => vec![*id],
            Line::Submodel { id, .. } => input
                .model
                .iter()
                .filter(|i| input.model.submodel_contains(*id, i.submodel))
                .map(|i| i.id)
                .collect(),
            Line::Group { id, .. } => input.model.group_parts(*id),
        }
    };
    if hovered {
        let eye = Rect::from_min_size(pos2(right - icon_size, centre - icon_size / 2.0), Vec2::splat(icon_size));
        let eye_hit = ui.interact(eye.expand(3.0), ui.scope_id().with(("litor.structure.eye", line_key(line))), egui::Sense::click());
        glyph(ui.painter(), eye, if hidden { lucide::EYE_OFF } else { lucide::EYE }, if eye_hit.hovered() { theme::ink() } else { theme::ink_muted() });
        let eye_hit = eye_hit.tip(if hidden { t("Show") } else { t("Hide") });
        if eye_hit.clicked() {
            action = Some(StructureAction::SetHidden(ids_of(line), !hidden));
        }
        right = eye.left() - theme::space::SM;
        let isolate = Rect::from_min_size(pos2(right - icon_size, centre - icon_size / 2.0), Vec2::splat(icon_size));
        let isolate_hit = ui.interact(isolate.expand(3.0), ui.scope_id().with(("litor.structure.isolate", line_key(line))), egui::Sense::click());
        glyph(ui.painter(), isolate, lucide::SCAN, if isolate_hit.hovered() { theme::ink() } else { theme::ink_muted() });
        let isolate_hit = isolate_hit.tip(t("Isolate"));
        if isolate_hit.clicked() {
            action = Some(match line {
                Line::Part { id, .. } => StructureAction::IsolatePart(*id),
                Line::Submodel { id, .. } => StructureAction::IsolateSubmodel(*id),
                Line::Group { id, .. } => StructureAction::IsolateGroup(*id),
            });
        }
        right = isolate.left() - theme::space::SM;
        // The lock. One set by a submodel around this row is shown, and is
        // that submodel's to take off.
        if !matches!(line, Line::Submodel { id, .. } if *id == SubmodelId::ROOT) {
            let lock = Rect::from_min_size(pos2(right - icon_size, centre - icon_size / 2.0), Vec2::splat(icon_size));
            let inherited = locked && !own_lock;
            let sense = if inherited { egui::Sense::hover() } else { egui::Sense::click() };
            let lock_hit = ui.interact(lock.expand(3.0), ui.scope_id().with(("litor.structure.lock", line_key(line))), sense);
            let ink = if lock_hit.hovered() && !inherited { theme::ink() } else { theme::ink_muted() };
            glyph(ui.painter(), lock, if locked { lucide::LOCK } else { lucide::LOCK_OPEN }, ink);
            let lock_hit = lock_hit.tip(if inherited {
                t("Locked with the submodel it is in: unlock that one")
            } else if locked {
                t("Unlock: let it be edited again")
            } else {
                t("Lock: keep it from being moved, deleted or repainted")
            });
            if lock_hit.clicked() && !inherited {
                action = Some(match line {
                    Line::Submodel { id, .. } => StructureAction::LockSubmodel(*id, !locked),
                    _ => StructureAction::SetLocked(ids_of(line), !locked),
                });
            }
            right = lock.left() - theme::space::SM;
        }
    } else {
        if hidden {
            let eye = Rect::from_min_size(pos2(right - icon_size, centre - icon_size / 2.0), Vec2::splat(icon_size));
            glyph(ui.painter(), eye, lucide::EYE_OFF, theme::ink_muted());
            right = eye.left() - theme::space::SM;
        }
        // Only where the lock was put: every row under a locked submodel
        // wearing one would say the same thing forty times.
        if own_lock {
            let lock = Rect::from_min_size(pos2(right - icon_size, centre - icon_size / 2.0), Vec2::splat(icon_size));
            glyph(ui.painter(), lock, lucide::LOCK, theme::ink_muted());
            right = lock.left() - theme::space::SM;
        }
        if let Line::Submodel { parts, .. } | Line::Group { parts, .. } = line {
            let count = super::thousands(*parts as u64);
            let galley = ui.painter().layout_no_wrap(
                count,
                egui::FontId::proportional(theme::text::LABEL),
                theme::ink_muted(),
            );
            let w = galley.size().x;
            ui.painter().galley(pos2(right - w, centre - galley.size().y / 2.0), galley, theme::ink_muted());
            right -= w + theme::space::SM;
        }
    }

    // The name, and what else there is to say about it.
    let mut text = label.to_owned();
    if let Line::Submodel { linked: Some(n), .. } = line {
        text.push_str(&format!("  ×{n}"));
    }
    if let Line::Part { id, .. } = line {
        text.push_str(&format!("  #P-{:04}", id.0));
    }
    let galley = theme::fitted(ui, &text, (right - x).max(0.0), ink);
    ui.painter().galley(pos2(x, centre - galley.size().y / 2.0), galley, ink);

    if action.is_none() && !chevron_hit && response.clicked() {
        action = Some(match line {
            Line::Submodel { id, .. } => StructureAction::Focus(*id),
            Line::Group { id, .. } => {
                let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                StructureAction::SelectGroup { id: *id, add }
            }
            Line::Part { id, .. } => {
                let add = ui.input(|i| i.modifiers.shift || i.modifiers.command);
                StructureAction::Select { id: *id, add }
            }
        });
    }
    if let Line::Submodel { id, .. } = line
        && response.double_clicked()
        && !chevron_hit
        && !state.expanded.remove(id)
    {
        state.expanded.insert(*id);
    }
    if let Line::Group { id, .. } = line
        && response.double_clicked()
        && !chevron_hit
        && !state.expanded_groups.remove(id)
    {
        state.expanded_groups.insert(*id);
    }
    if let Line::Group { id, .. } = line {
        let id = *id;
        ultima_egui::context_menu(&response, 240.0, |ui| {
            if ui.add(ultima_egui::MenuItem::new(t("Rename…"))).clicked() {
                state.renaming_group = Some((id, label.to_owned()));
                state.rename_focus = true;
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(t("Select its parts"))).clicked() {
                action = Some(StructureAction::SelectGroup { id, add: false });
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(if hidden { t("Show") } else { t("Hide") })).clicked() {
                action = Some(StructureAction::SetHidden(ids_of(line), !hidden));
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(t("Group selection")).enabled(input.has_selection)).clicked() {
                action = Some(StructureAction::GroupSelection);
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(if locked { t("Unlock") } else { t("Lock") }).enabled(own_lock || !locked)).clicked() {
                action = Some(StructureAction::SetLocked(ids_of(line), !locked));
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(t("Ungroup"))).clicked() {
                action = Some(StructureAction::Ungroup(id));
                ui.close();
            }
        });
    }
    if let Line::Submodel { id, .. } = line
        && *id != SubmodelId::ROOT
    {
        let id = *id;
        ultima_egui::context_menu(&response, 240.0, |ui| {
            if ui.add(ultima_egui::MenuItem::new(t("Rename…"))).clicked() {
                state.renaming = Some((id, label.to_owned()));
                state.rename_focus = true;
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(t("Select its parts"))).clicked() {
                action = Some(StructureAction::SelectInstance(id));
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(if hidden { t("Show") } else { t("Hide") })).clicked() {
                action = Some(StructureAction::SetHidden(ids_of(line), !hidden));
                ui.close();
            }
            let lock_item = ultima_egui::MenuItem::new(if locked { t("Unlock") } else { t("Lock") }).enabled(own_lock || !locked);
            let lock_item = ui.add(lock_item).disabled_tip(t("Locked with the submodel it is in: unlock that one"));
            if lock_item.clicked() {
                action = Some(StructureAction::LockSubmodel(id, !locked));
                ui.close();
            }
            if ui.add(ultima_egui::MenuItem::new(t("Duplicate linked"))).clicked() {
                action = Some(StructureAction::DuplicateLinked(id));
                ui.close();
            }
            move_into_menu(ui, input.model, id, &mut action);
        });
    }
    action
}

/// Where a submodel's menu can put it: the model itself, then every other
/// submodel. One it cannot go into is listed and greyed, saying why, so the
/// rule is learnt where it bites rather than found missing.
fn move_into_menu(ui: &mut Ui, model: &Model, id: SubmodelId, action: &mut Option<StructureAction>) {
    ultima_egui::menu_separator(ui);
    let parent = model.submodel(id).and_then(|s| s.parent);
    let targets: Vec<(SubmodelId, String)> = model
        .submodel_tree()
        .into_iter()
        .filter(|(to, _)| *to != id && Some(*to) != parent)
        .map(|(to, _)| {
            let name = model.submodel(to).map(|s| s.name.clone()).unwrap_or_default();
            let label = if to == SubmodelId::ROOT {
                t("Move out to the model").to_owned()
            } else {
                crate::i18n::tf("Move into {name}", &[("name", &name)])
            };
            (to, label)
        })
        .collect();
    if targets.is_empty() {
        super::hint(ui, t("No other submodel to move it into."));
    }
    for (to, label) in targets {
        let why = model.can_reparent(id, to).err().map(|e| match e {
            litor_model::ReparentError::Cycle => t("That one is inside this submodel: it cannot hold its own parent"),
            litor_model::ReparentError::Linked => t("A linked submodel's insides are shared: release the link first"),
            _ => t("Not available"),
        });
        let item = ui.add(ultima_egui::MenuItem::new(label).enabled(why.is_none()));
        let item = match why {
            Some(why) => item.disabled_tip(why),
            None => item,
        };
        if item.clicked() {
            *action = Some(StructureAction::MoveSubmodel { id, into: to });
            ui.close();
        }
    }
}

/// A stable key for a line's own widgets.
fn line_key(line: &Line) -> (u8, u64) {
    match line {
        Line::Submodel { id, .. } => (0, id.0 as u64),
        Line::Part { id, .. } => (1, id.0),
        Line::Group { id, .. } => (2, id.0 as u64),
    }
}

/// The footer: what the tree holds, and the way back from hiding.
///
/// Show all is there only while something is hidden, and the words give way
/// to it: cut with "…" rather than pushing it off the dock's edge.
pub fn footer(ui: &mut Ui, model: &Model) -> Option<StructureAction> {
    let submodels = model.submodels().len().saturating_sub(1);
    let groups = model.groups().len();
    let hidden = model.iter().filter(|i| i.hidden).count();
    let mut action = None;
    let text = footer_text(submodels, groups, hidden);
    ui.allocate_ui_with_layout(
        egui::vec2(ui.available_width(), theme::metric::FIELD),
        egui::Layout::right_to_left(egui::Align::Center),
        |ui| {
            if hidden > 0
                && ui
                    .add(ultima_egui::Button::new(t("Show all")).ghost().size(ultima_egui::Size::Sm))
                    .tip(t("Bring back every hidden part"))
                    .clicked()
            {
                action = Some(StructureAction::ShowAll);
            }
            if !text.is_empty() {
                let room = (ui.available_width() - theme::space::SM).max(0.0);
                let mut job = egui::text::LayoutJob::simple_singleline(
                    text.clone(),
                    egui::FontId::proportional(theme::text::LABEL),
                    theme::ink_muted(),
                );
                job.wrap = egui::text::TextWrapping {
                    max_width: room,
                    max_rows: 1,
                    break_anywhere: true,
                    overflow_character: Some('…'),
                };
                let galley = ui.painter().layout_job(job);
                ui.with_layout(egui::Layout::left_to_right(egui::Align::Center), |ui| {
                    let (rect, response) = ui.allocate_exact_size(galley.size(), egui::Sense::hover());
                    ui.painter().galley(rect.min, galley, theme::ink_muted());
                    response.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Label, true, &text));
                });
            }
        },
    );
    action
}

/// "40 submodels · 14 groups · 2 hidden", leaving out what there is none of.
fn footer_text(submodels: usize, groups: usize, hidden: usize) -> String {
    [(submodels, "{n} submodel", "{n} submodels"), (groups, "{n} group", "{n} groups"), (hidden, "{n} hidden", "{n} hidden")]
        .into_iter()
        .filter(|(n, _, _)| *n > 0)
        .map(|(n, one, many)| crate::i18n::plural(n, one, many))
        .collect::<Vec<_>>()
        .join(" · ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use litor_model::{Orientation, PartInstance, Placement, Pos, StepId};

    fn part(model: &mut Model, id: u64, sub: SubmodelId, hidden: bool) {
        model.insert(PartInstance {
            id: PartInstanceId(id),
            part: PartId(id as u16),
            color: 4,
            placement: Placement::Grid { pos: Pos::new(id as i32 * 20, 0, 0), orient: Orientation::default() },
            step: StepId::FIRST,
            submodel: sub,
            hidden,
            slot: None,
        });
    }

    fn sample() -> Model {
        let mut model = Model::new();
        let body = model.add_submodel("Body", Some(SubmodelId::ROOT));
        let chest = model.add_submodel("Chest", Some(body));
        model.add_submodel("Tail", Some(SubmodelId::ROOT));
        part(&mut model, 1, SubmodelId::ROOT, false);
        part(&mut model, 2, body, false);
        part(&mut model, 3, chest, true);
        part(&mut model, 4, chest, false);
        model
    }

    fn input(model: &Model) -> TreeInput<'_> {
        TreeInput {
            model,
            name: &|p: PartId| format!("Part {}", p.0),
            selected: &|_| false,
            active: None,
            isolate: false,
            has_selection: false,
        }
    }

    fn names(lines: &[Line]) -> Vec<String> {
        lines
            .iter()
            .map(|l| match l {
                Line::Submodel { name, depth, .. } => format!("{depth}:{name}"),
                Line::Part { name, depth, .. } => format!("{depth}:{name}"),
                Line::Group { name, depth, parts, .. } => format!("{depth}:[{name}] {parts}"),
            })
            .collect()
    }

    /// The sample, with parts 1 and 5 grouped as Hips in the model, and the
    /// chest's hidden part 3 grouped as Ribs in the chest.
    fn grouped() -> (Model, GroupId, GroupId) {
        let mut model = sample();
        part(&mut model, 5, SubmodelId::ROOT, false);
        let hips = model.create_group("Hips", &[PartInstanceId(1), PartInstanceId(5)]).unwrap();
        let ribs = model.create_group("Ribs", &[PartInstanceId(3)]).unwrap();
        (model, hips, ribs)
    }

    #[test]
    fn groups_come_between_submodels_and_parts_and_fold_like_them() {
        let (model, hips, ribs) = grouped();
        let (folded, totals) = lines(&input(&model), &TreeState::default());
        assert_eq!(names(&folded), ["0:Model", "1:Body", "1:Tail", "1:[Hips] 2"]);
        assert_eq!(totals, Totals { submodels: 3, groups: 2, hidden: 1 });

        let mut state = TreeState::default();
        let body = model.submodels().iter().find(|s| s.name == "Body").unwrap().id;
        let chest = model.submodels().iter().find(|s| s.name == "Chest").unwrap().id;
        state.expanded.extend([body, chest]);
        state.expanded_groups.extend([hips, ribs]);
        let (open, _) = lines(&input(&model), &state);
        assert_eq!(
            names(&open),
            [
                "0:Model", "1:Body", "2:Chest", "3:[Ribs] 1", "4:Part 3", "3:Part 4", "2:Part 2", "1:Tail",
                "1:[Hips] 2", "2:Part 1", "2:Part 5",
            ],
            "a grouped part is listed under its group, not again under its submodel"
        );
        let Line::Group { hidden, .. } = &open[3] else { panic!() };
        assert_eq!(*hidden, 1);
    }

    #[test]
    fn a_filter_finds_a_group_by_its_name() {
        let (model, _, _) = grouped();
        let state = TreeState { filter: "hips".into(), ..TreeState::default() };
        let (lines, _) = lines(&input(&model), &state);
        assert_eq!(names(&lines), ["0:Model", "1:[Hips] 2", "2:Part 1", "2:Part 5"]);
    }

    #[test]
    fn the_footer_counts_groups() {
        assert_eq!(footer_text(40, 14, 2), "40 submodels · 14 groups · 2 hidden");
        assert_eq!(footer_text(1, 1, 0), "1 submodel · 1 group");
        assert_eq!(footer_text(40, 0, 0), "40 submodels");
        assert_eq!(footer_text(0, 0, 0), "");
    }

    #[test]
    fn the_tree_shows_a_group_and_a_click_selects_it() {
        struct State {
            model: Model,
            tree: TreeState,
            got: Option<StructureAction>,
        }
        let (model, hips, _) = grouped();
        let mut harness = egui_kittest::Harness::builder()
            .with_size(egui::vec2(320.0, 480.0))
            .with_context_setup(crate::theme::apply)
            .build_ui_state(
                |ui, s: &mut State| {
                    let name = |p: PartId| format!("Part {}", p.0);
                    let input = TreeInput {
                        model: &s.model,
                        name: &name,
                        selected: &|_| false,
                        active: None,
                        isolate: false,
                        has_selection: false,
                    };
                    footer(ui, &s.model);
                    if let Some(a) = structure(ui, &mut s.tree, &input) {
                        s.got = Some(a);
                    }
                },
                State { model, tree: TreeState::default(), got: None },
            );
        harness.run();
        use egui_kittest::kittest::Queryable;
        assert!(harness.query_by_label("Hips").is_some(), "the group has a row");
        assert!(harness.query_by_label_contains("2 groups").is_some(), "and the footer counts it");
        harness.get_by_label("Hips").click();
        harness.run();
        assert_eq!(harness.state().got, Some(StructureAction::SelectGroup { id: hips, add: false }));
    }

    #[test]
    fn a_fresh_tree_shows_the_model_open_and_its_submodels_folded() {
        let model = sample();
        let (lines, totals) = lines(&input(&model), &TreeState::default());
        assert_eq!(names(&lines), ["0:Model", "1:Body", "1:Tail", "1:Part 1"]);
        assert_eq!(totals, Totals { submodels: 3, groups: 0, hidden: 1 });
        // The model counts every part, the body the ones inside the chest.
        let Line::Submodel { parts, .. } = &lines[0] else { panic!() };
        assert_eq!(*parts, 4);
        let Line::Submodel { parts, hidden, .. } = &lines[1] else { panic!() };
        assert_eq!((*parts, *hidden), (3, 1));
    }

    #[test]
    fn opening_a_submodel_puts_its_submodels_before_its_parts() {
        let model = sample();
        let mut state = TreeState::default();
        let body = model.submodels().iter().find(|s| s.name == "Body").unwrap().id;
        let chest = model.submodels().iter().find(|s| s.name == "Chest").unwrap().id;
        state.expanded.extend([body, chest]);
        let (lines, _) = lines(&input(&model), &state);
        assert_eq!(
            names(&lines),
            ["0:Model", "1:Body", "2:Chest", "3:Part 3", "3:Part 4", "2:Part 2", "1:Tail", "1:Part 1"]
        );
    }

    #[test]
    fn a_filter_shows_what_matches_and_the_way_to_it() {
        let model = sample();
        let state = TreeState { filter: "part 4".into(), ..TreeState::default() };
        let (lines, _) = lines(&input(&model), &state);
        assert_eq!(names(&lines), ["0:Model", "1:Body", "2:Chest", "3:Part 4"]);
    }
}
