//! POSE's left dock: the rig.
//!
//! A header with how many bodies and joints auto rig found and when, the two
//! things to do to the whole rig, one filter, and the rig itself as a tree —
//! each body under the joint that moves it, each joint under the body it
//! hangs from.
//!
//! Calm rules: the icons are grey; a joint auto rig is unsure of carries one
//! amber icon and nothing else amber; orange is only the row in hand, and
//! that as the selected grey.

use egui::{Align2, Rect, Sense, Ui, vec2};
use litor_build::rig::{JointId, Rig};
use ultima_egui::icons as lucide;

use super::{Draft, PoseAction};
use crate::i18n::{t, tf};
use crate::theme;
use crate::ui::inspector as dock;
use crate::ui::kit::Tip;

/// How far a level of the tree sits in.
const INDENT: f32 = theme::space::XL;
/// Deeper than this and the names would have no room: the rest of the tree
/// keeps the last indent.
const MAX_INDENT: usize = 8;
/// A row of the tree.
const ROW: f32 = theme::metric::ROW;

/// Which rows the tree shows. The dock's one filter control.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RigFilter {
    #[default]
    All,
    /// The joints auto rig is unsure of.
    Review,
    /// The joints held at their built angle.
    Locked,
}

/// What a row of the tree is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RowKind {
    Body,
    Joint,
}

/// One row of the tree.
#[derive(Debug, Clone, PartialEq)]
pub struct RigRow {
    pub kind: RowKind,
    pub name: String,
    /// Levels in: a joint one deeper than the body it hangs from, the body it
    /// moves one deeper again.
    pub depth: usize,
    /// The muted words at the right: a joint's kind, a body's part count.
    pub trail: String,
    /// The joint this row selects: a joint's own, a body's the one that moves
    /// it. `None` for a body nothing moves.
    pub joint: Option<JointId>,
    /// A joint auto rig is unsure of.
    pub review: bool,
    /// A joint held at its built angle.
    pub locked: bool,
}

/// Everything the dock shows, worked out by the app.
#[derive(Debug, Clone, Default)]
pub struct RigSummary {
    pub bodies: usize,
    pub joints: usize,
    /// Joints auto rig is unsure of.
    pub review: usize,
    pub locked: usize,
    /// When it was built, as words: "built 5 min ago from model rev 16".
    pub built: String,
    /// The model changed after the rig was built.
    pub stale: bool,
    /// Any joint is turned away from where the model was built.
    pub posed: bool,
    pub rows: Vec<RigRow>,
}

/// What the More menu can offer.
#[derive(Debug, Clone, Copy, Default)]
pub struct RigMenu {
    /// A part is selected, so it can be named as the one that holds still.
    pub can_hold: bool,
    /// A part was named as the one that holds still.
    pub held: bool,
    /// Parts a small move would join.
    pub seatable: usize,
    /// Corrections made by hand.
    pub corrections: usize,
}

/// The rows of the tree, read off a rig: every body in tree order, with the
/// joint that moves it just above it.
pub fn rows(rig: &Rig) -> Vec<RigRow> {
    let mut out = Vec::new();
    for (segment, depth, via) in rig.tree() {
        let parts = rig.segment(segment).map_or(0, |s| s.parts.len());
        let joint = via.and_then(|id| rig.joint(id));
        if let Some(joint) = joint {
            let (level, _) = joint.confidence(rig);
            out.push(RigRow {
                kind: RowKind::Joint,
                // The body it moves, without " joint": the joint icon says
                // that, and the kind is the muted word at the right.
                name: super::body_name(rig, joint.child),
                depth: (depth * 2).saturating_sub(1),
                trail: super::kind_label(joint.port),
                joint: Some(joint.id),
                review: level == litor_build::rig::Confidence::Review,
                locked: joint.locked,
            });
        }
        let trail = if via.is_none() { tf("root · {n}", &[("n", &parts)]) } else { parts.to_string() };
        out.push(RigRow {
            kind: RowKind::Body,
            name: super::body_name(rig, segment),
            depth: depth * 2,
            trail,
            joint: via,
            review: false,
            locked: false,
        });
    }
    out
}

/// The rows a filter keeps. Filtered, the tree is a flat list of joints.
pub fn filtered(rows: &[RigRow], filter: RigFilter) -> Vec<RigRow> {
    match filter {
        RigFilter::All => rows.to_vec(),
        RigFilter::Review | RigFilter::Locked => rows
            .iter()
            .filter(|r| r.kind == RowKind::Joint)
            .filter(|r| if filter == RigFilter::Review { r.review } else { r.locked })
            .map(|r| RigRow { depth: 0, ..r.clone() })
            .collect(),
    }
}

/// The left dock.
pub fn rig_dock(ui: &mut Ui, draft: &mut Draft, summary: &RigSummary, menu: &RigMenu) -> Option<PoseAction> {
    let mut action = None;
    let pad = dock::PAD as i8;
    egui::Frame::NONE
        .inner_margin(egui::Margin { left: pad, right: pad, top: theme::space::XL as i8, bottom: 0 })
        .show(ui, |ui| {
            header(ui, draft, summary, menu, &mut action);
            ui.add_space(theme::space::MD);
            if summary.stale
                && dock::warning_line(ui, t("The model changed after this rig was built."), t("Run auto rig"))
                    .tip(t("Read the joints off the model as it is now"))
                    .clicked()
            {
                action = Some(PoseAction::Rebuild);
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = theme::space::SM;
                if ui
                    .add(
                        ultima_egui::Button::new(t("Run auto rig"))
                            .secondary()
                            .size(ultima_egui::Size::Sm)
                            .leading_icon(lucide::REFRESH_CW),
                    )
                    .tip(t("Find the joints in the model again. Nothing in the model changes."))
                    .clicked()
                {
                    action = Some(PoseAction::Rebuild);
                }
                if ui
                    .add(
                        ultima_egui::Button::new(t("Reset pose"))
                            .ghost()
                            .size(ultima_egui::Size::Sm)
                            .leading_icon(lucide::ROTATE_CCW)
                            .enabled(summary.posed),
                    )
                    .tip(t("Every joint back to where the model was built"))
                    .disabled_tip(t(super::NO_POSE))
                    .clicked()
                {
                    action = Some(PoseAction::ResetAll);
                }
            });
            ui.add_space(theme::space::MD);
            if summary.joints > 0 {
                let labels = [
                    (RigFilter::All, t("All").to_owned()),
                    (RigFilter::Review, tf("Review · {n}", &[("n", &summary.review)])),
                    (RigFilter::Locked, tf("Locked · {n}", &[("n", &summary.locked)])),
                ];
                segments(ui, &mut draft.rig_filter, &labels);
            }
        });
    ui.add_space(theme::space::SM);

    if summary.joints == 0 {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(pad, 0)).show(ui, |ui| {
            dock::quiet(
                ui,
                t("Nothing in this model turns, or nothing auto rig can see turns. Joints come from ball, clip, hinge, click and turntable parts that meet each other in BUILD."),
            );
        });
    }

    let rows = filtered(&summary.rows, draft.rig_filter);
    if rows.is_empty() && summary.joints > 0 {
        egui::Frame::NONE.inner_margin(egui::Margin::symmetric(pad, 0)).show(ui, |ui| {
            dock::quiet(
                ui,
                match draft.rig_filter {
                    RigFilter::Review => t("Every joint is confident."),
                    _ => t("No joint is locked. Lock one in the Joint dock to keep its angle."),
                },
            );
        });
        return action;
    }
    // The tree runs the full height of what is left, a row at a time: a big
    // model has hundreds of bodies, and only the ones on screen are drawn.
    // Rows touch, and `show_rows` counts the spacing it sees here.
    ui.spacing_mut().item_spacing.y = 0.0;
    egui::ScrollArea::vertical()
        .id_salt(("litor.pose.rig", draft.rig_filter as u8))
        .auto_shrink([false, false])
        .show_rows(ui, ROW, rows.len(), |ui, range| {
            egui::Frame::NONE
                .inner_margin(egui::Margin { left: (pad / 2), right: (pad / 2), top: 0, bottom: 0 })
                .show(ui, |ui| {
                    for row in &rows[range] {
                        let on = row.joint.is_some() && row.joint == draft.selected && row.kind == RowKind::Joint;
                        let response = tree_row(ui, row, on);
                        if response.clicked()
                            && let Some(id) = row.joint
                        {
                            draft.selected = Some(id);
                            draft.joint_tab = super::JointTab::Joint;
                            action = Some(PoseAction::Select(id));
                        }
                    }
                });
        });
    action
}

/// "Rig", the review tag and the More menu; the meta line under them.
fn header(ui: &mut Ui, draft: &mut Draft, summary: &RigSummary, menu: &RigMenu, action: &mut Option<PoseAction>) {
    ui.horizontal(|ui| {
        ui.set_height(theme::metric::FIELD);
        ui.label(egui::RichText::new(t("Rig")).size(theme::text::TITLE).color(theme::ink()));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = theme::space::XS;
            let more = dock::icon_action(ui, lucide::ELLIPSIS, t("More rig actions"), true);
            ultima_egui::popover(&more, 248.0, |ui| more_menu(ui, draft, menu, summary, action));
            if summary.review > 0 {
                let review = tf("Review {n}", &[("n", &summary.review)]);
                let tag = ultima_egui::Tag::new(review.clone())
                    .color(ultima_egui::TagColor::Warning)
                    .show(ui)
                    .response;
                let tag = ui.interact(tag.rect, tag.id.with("open"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                crate::ui::name(&tag, &review);
                if tag.tip(t("Joints auto rig is unsure of · open them in Review")).clicked() {
                    draft.joint_tab = super::JointTab::Review;
                }
            }
        });
    });
    ui.add_space(theme::space::XXS);
    let mut meta = tf(
        "{bodies} bodies · {joints} joints",
        &[
            ("bodies", &crate::ui::thousands(summary.bodies as u64)),
            ("joints", &crate::ui::thousands(summary.joints as u64)),
        ],
    );
    if !summary.built.is_empty() {
        meta.push_str(" · ");
        meta.push_str(&summary.built);
    }
    dock::quiet(ui, &meta);
}

/// Everything about the rig that is not the tree: what holds still, what the
/// viewport draws, corrections, and the pose as a whole.
fn more_menu(ui: &mut Ui, draft: &mut Draft, menu: &RigMenu, summary: &RigSummary, action: &mut Option<PoseAction>) {
    ui.spacing_mut().item_spacing.y = theme::space::XXS;
    theme::label(ui, t("Holds still"));
    // Which piece the whole model hangs from. Every rule for working that out
    // is a guess, so pointing at the piece settles it.
    if ui
        .add(ultima_egui::MenuItem::new(t("Hold this part still")).icon(lucide::ANCHOR).enabled(menu.can_hold))
        .tip(t("Anchor the model on the part selected in the viewport"))
        .disabled_tip(t(super::SELECT_PART))
        .clicked()
    {
        *action = Some(PoseAction::HoldSelected);
        ui.close();
    }
    if menu.held && ui.add(ultima_egui::MenuItem::new(t("Let auto rig choose again")).icon(lucide::UNDO_2)).clicked() {
        *action = Some(PoseAction::ReleaseHold);
        ui.close();
    }
    ultima_egui::menu_separator(ui);
    theme::label(ui, t("Show in the viewport"));
    // Seeing the rig, rather than inferring it from what moves.
    for (on, label) in [
        (&mut draft.show_bodies, "Each body its own colour"),
        (&mut draft.show_joints, "Every joint"),
        (&mut draft.show_connectors, "Connectors"),
        (&mut draft.show_candidates, "Near misses"),
        (&mut draft.show_links, "Connections"),
    ] {
        if ui.add(ultima_egui::MenuItem::new(t(label)).selected(*on)).clicked() {
            *on = !*on;
        }
    }
    ultima_egui::menu_separator(ui);
    theme::label(ui, t("Rig and pose"));
    if menu.seatable > 0
        && ui
            .add(ultima_egui::MenuItem::new(tf("Seat {n} loose parts", &[("n", &menu.seatable)])).icon(lucide::MAGNET))
            .tip(t("Move each onto the connection it points at, then run auto rig"))
            .clicked()
    {
        *action = Some(PoseAction::SeatLoose);
        ui.close();
    }
    if ui
        .add(ultima_egui::MenuItem::new(t("Forget every correction")).icon(lucide::ERASER).enabled(menu.corrections > 0))
        .tip(tf("Go back to what auto rig found · {n} corrections", &[("n", &menu.corrections)]))
        .disabled_tip(t("Nothing has been corrected by hand"))
        .clicked()
    {
        *action = Some(PoseAction::ForgetAll);
        ui.close();
    }
    if ui
        .add(ultima_egui::MenuItem::new(t("Mirror the whole pose")).icon(lucide::FLIP_HORIZONTAL).enabled(summary.posed))
        .tip(t("Each joint takes the angles of the one at its mirror image"))
        .disabled_tip(t(super::NO_POSE))
        .clicked()
    {
        *action = Some(PoseAction::MirrorPose);
        ui.close();
    }
    if ui
        .add(ultima_egui::MenuItem::new(t("Apply the pose to the model")).icon(lucide::STAMP).enabled(summary.posed))
        .tip(t("Writes the pose into the parts' placements. A pose is otherwise a way of looking at the build, not a change to it."))
        .disabled_tip(t(super::NO_POSE))
        .clicked()
    {
        *action = Some(PoseAction::Bake);
        ui.close();
    }
}

/// All · Review · Locked, with counts. The track and the raised half are
/// `theme::segmented`'s; the labels are worked out here, so they can carry
/// the counts.
fn segments(ui: &mut Ui, current: &mut RigFilter, items: &[(RigFilter, String)]) {
    use ultima_egui::tokens::shadow;
    const PAD: f32 = 3.0;
    let (track, _) = ui.allocate_exact_size(vec2(ui.available_width(), theme::metric::ROW + 2.0 * PAD), Sense::hover());
    ui.painter().rect(track, theme::radius::TRACK, theme::canvas(), egui::Stroke::new(1.0, theme::hairline_colour()), egui::StrokeKind::Inside);
    let inner = track.shrink(PAD);
    let gap = theme::space::XXS;
    let n = items.len().max(1) as f32;
    let each = (inner.width() - gap * (n - 1.0)) / n;
    for (index, (item, label)) in items.iter().enumerate() {
        let rect = Rect::from_min_size(inner.min + vec2((each + gap) * index as f32, 0.0), vec2(each, inner.height()));
        let on = *current == *item;
        let response = ui.interact(rect, ui.scope_id().with(("litor.pose.filter", index)), Sense::click());
        response.widget_info(|| egui::WidgetInfo::selected(egui::Role::RadioButton, true, on, label));
        if on {
            ultima_egui::paint_shadow(ui.painter(), rect, theme::radius::FIELD, shadow::S100);
            ui.painter().rect_filled(rect, theme::radius::FIELD, theme::slot());
        }
        let colour = if on || response.hovered() { theme::ink() } else { theme::ink_muted() };
        let galley = theme::fitted(ui, label, rect.width() - theme::space::SM, colour);
        ui.painter().galley(rect.center() - galley.size() / 2.0, galley, colour);
        if response.has_focus() {
            ultima_egui::paint_focus_ring(ui, rect, theme::radius::FIELD);
        }
        if response.clicked() {
            *current = *item;
        }
    }
}

/// One row: indent, a grey icon, the name; at the right the kind or the part
/// count, then a lock or the one amber icon.
fn tree_row(ui: &mut Ui, row: &RigRow, on: bool) -> egui::Response {
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), ROW), Sense::click());
    let painter = ui.painter();
    let fill = match (on, response.hovered()) {
        (true, true) => Some(theme::pressed()),
        (true, false) => Some(theme::selected()),
        (false, true) => Some(theme::hover()),
        (false, false) => None,
    };
    if let Some(fill) = fill {
        painter.rect_filled(rect, theme::radius::CARD, fill);
    }
    let inner = rect.shrink2(vec2(theme::space::MD, 0.0));
    let icon = theme::metric::ICON_SM;
    let mut left = inner.left() + INDENT * row.depth.min(MAX_INDENT) as f32;
    let glyph = match row.kind {
        RowKind::Body => lucide::BOX,
        RowKind::Joint => lucide::CIRCLE_DOT,
    };
    painter.text(
        egui::pos2(left + icon / 2.0, inner.center().y),
        Align2::CENTER_CENTER,
        glyph,
        ultima_egui::icon_font(icon),
        theme::ink_muted(),
    );
    left += icon + theme::space::SM;

    // From the right: the flag, then the trailing words.
    let mut right = inner.right();
    let flag = if row.review {
        Some((lucide::TRIANGLE_ALERT, theme::warn()))
    } else if row.locked {
        Some((lucide::LOCK, theme::ink_muted()))
    } else {
        None
    };
    if let Some((glyph, colour)) = flag {
        painter.text(
            egui::pos2(right - icon / 2.0, inner.center().y),
            Align2::CENTER_CENTER,
            glyph,
            ultima_egui::icon_font(icon),
            colour,
        );
        right -= icon + theme::space::XS;
    }
    let trail = painter.layout_no_wrap(row.trail.clone(), egui::FontId::proportional(theme::text::LABEL), theme::ink_muted());
    let trail_w = trail.size().x;
    let name_space = right - left - theme::space::SM;
    // The trail gives way before the name does.
    let show_trail = name_space - trail_w > 48.0;
    let name_room = if show_trail { name_space - trail_w } else { right - left };
    if show_trail {
        painter.galley(egui::pos2(right - trail_w, inner.center().y - trail.size().y / 2.0), trail, theme::ink_muted());
    }
    let name = theme::fitted(ui, &row.name, name_room.max(0.0), theme::ink());
    ui.painter().galley(egui::pos2(left, inner.center().y - name.size().y / 2.0), name, theme::ink());
    if response.has_focus() {
        ultima_egui::paint_focus_ring(ui, rect, theme::radius::CARD);
    }
    let label = match (row.review, row.locked) {
        (true, _) => tf("{name} · {kind} · needs review", &[("name", &row.name), ("kind", &row.trail)]),
        (_, true) => tf("{name} · {kind} · locked", &[("name", &row.name), ("kind", &row.trail)]),
        _ => format!("{} · {}", row.name, row.trail),
    };
    response.widget_info(|| egui::WidgetInfo::selected(egui::Role::TreeItem, true, on, &label));
    let tip = if row.review {
        t("Auto rig is unsure of this joint · see Review")
    } else if row.locked {
        t("Locked at its built angle")
    } else {
        ""
    };
    let response = response.on_hover_cursor(egui::CursorIcon::PointingHand);
    if tip.is_empty() { response } else { response.tip(tip) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn joint(name: &str, review: bool, locked: bool) -> RigRow {
        RigRow {
            kind: RowKind::Joint,
            name: name.into(),
            depth: 3,
            trail: "Ball".into(),
            joint: Some(JointId(1)),
            review,
            locked,
        }
    }

    #[test]
    fn a_filter_keeps_its_joints_as_a_flat_list() {
        let body = RigRow { kind: RowKind::Body, name: "Torso".into(), depth: 0, trail: "root · 4".into(), joint: None, review: false, locked: false };
        let rows = vec![body, joint("Neck", true, false), joint("Tail", false, true)];
        assert_eq!(filtered(&rows, RigFilter::All).len(), 3);
        let review = filtered(&rows, RigFilter::Review);
        assert_eq!(review.len(), 1);
        assert_eq!(review[0].name, "Neck");
        assert_eq!(review[0].depth, 0, "a filtered list is not a tree");
        assert_eq!(filtered(&rows, RigFilter::Locked)[0].name, "Tail");
    }
}
