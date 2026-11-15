//! The PHOTO workspace.
//!
//! Alpha 1 of `docs/litor_architecture_v0.2.md` §25.2 — the first stage meant
//! to be shippable on its own. The argument (§28) is that a creator already
//! pays for this step, in days spent learning Blender; the job here is to make
//! it a panel of presets instead.
//!
//! The scene itself lives in `litor_photo`. This module is only the UI over it,
//! the letterboxing, the composition guides and the export.

use egui::{Color32, RichText};

use super::Chrome;
use glam::Vec3;
use litor_photo::{
    AspectRatio, Backdrop, CameraPreset, ExportSize, Lens, LightingPreset, Scene,
};

/// The photo frame inside a viewport, and the letterbox around it.
///
/// The window is whatever shape the user dragged it to; the photograph is not.
/// Showing the difference is the point — a composition guide over the wrong
/// rectangle is worse than no guide.
pub fn frame_rect(available: egui::Rect, aspect: AspectRatio) -> egui::Rect {
    let (w, h) = aspect.fit_within((available.width(), available.height()));
    egui::Rect::from_center_size(available.center(), egui::vec2(w, h))
}

/// Draw the composition guides over the photo frame.
pub fn paint_guides(painter: &egui::Painter, rect: egui::Rect, scene: &Scene) {
    let line = egui::Stroke::new(1.0, Color32::from_white_alpha(70));

    if scene.guides.thirds {
        for i in 1..3 {
            let t = i as f32 / 3.0;
            let x = rect.left() + rect.width() * t;
            let y = rect.top() + rect.height() * t;
            painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], line);
            painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], line);
        }
    }

    if scene.guides.centre {
        let centre = rect.center();
        let arm = rect.height().min(rect.width()) * 0.04;
        let strong = egui::Stroke::new(1.0, Color32::from_white_alpha(120));
        painter.line_segment(
            [egui::pos2(centre.x - arm, centre.y), egui::pos2(centre.x + arm, centre.y)],
            strong,
        );
        painter.line_segment(
            [egui::pos2(centre.x, centre.y - arm), egui::pos2(centre.x, centre.y + arm)],
            strong,
        );
    }

    if scene.guides.safe_area {
        // The 5% margin print and broadcast keep clear of anything important.
        painter.rect_stroke(
            rect.shrink2(egui::vec2(rect.width() * 0.05, rect.height() * 0.05)),
            0.0,
            egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 200, 80, 90)),
            egui::StrokeKind::Inside,
        );
    }

    // The frame edge, always: it is what says where the photo ends.
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0, Color32::from_white_alpha(40)),
        egui::StrokeKind::Outside,
    );
}

/// A colour picker over a linear RGB triple.
///
/// egui works in sRGB bytes and the backdrop is stored linear, so the two
/// conversions here are the whole reason this is a function rather than a
/// line at the call site.
fn edit_linear(ui: &mut egui::Ui, label: &str, colour: &mut [f32; 3]) -> bool {
    let to_srgb = |c: f32| {
        let c = c.clamp(0.0, 1.0);
        let s = if c <= 0.003_130_8 { c * 12.92 } else { 1.055 * c.powf(1.0 / 2.4) - 0.055 };
        (s * 255.0).round() as u8
    };
    let to_linear = |b: u8| {
        let s = b as f32 / 255.0;
        if s <= 0.040_45 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
    };
    let mut bytes = [to_srgb(colour[0]), to_srgb(colour[1]), to_srgb(colour[2])];
    let changed = ui
        .horizontal(|ui| {
            ui.label(RichText::new(label).color(MUTED).size(crate::theme::text::LABEL));
            ui.color_edit_button_srgb(&mut bytes).changed()
        })
        .inner;
    if changed {
        *colour = [to_linear(bytes[0]), to_linear(bytes[1]), to_linear(bytes[2])];
    }
    changed
}

/// Dim everything outside the photo frame.
pub fn paint_letterbox(painter: &egui::Painter, available: egui::Rect, frame: egui::Rect) {
    let shade = Color32::from_black_alpha(150);
    let full = available;
    // Four bands around the frame.
    for rect in [
        egui::Rect::from_min_max(full.left_top(), egui::pos2(full.right(), frame.top())),
        egui::Rect::from_min_max(egui::pos2(full.left(), frame.bottom()), full.right_bottom()),
        egui::Rect::from_min_max(
            egui::pos2(full.left(), frame.top()),
            egui::pos2(frame.left(), frame.bottom()),
        ),
        egui::Rect::from_min_max(
            egui::pos2(frame.right(), frame.top()),
            egui::pos2(full.right(), frame.bottom()),
        ),
    ] {
        if rect.is_positive() {
            painter.rect_filled(rect, 0.0, shade);
        }
    }
}

/// Outcome of the panel: which controls the user touched this frame.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct PanelAction {
    /// A camera preset was chosen; the viewport should reframe.
    pub apply_camera: Option<CameraPreset>,
    /// The user asked for the photo to be written out.
    pub export: bool,
    pub shot: Option<ShotAction>,
    pub stage: Option<StageAction>,
    /// Something about the stage changed and the picture must be rebuilt.
    pub stage_changed: bool,
    pub batch: Option<BatchAction>,
    pub hdri: Option<HdriAction>,
    /// Focus on the middle of what is on the stage.
    pub focus_subject: bool,
}

/// Loading or dropping the environment picture.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HdriAction {
    Load,
    Clear,
}

/// The batch render queue.
#[derive(Debug, Clone, PartialEq)]
pub enum BatchAction {
    /// Render these shots, in this order.
    Start(Vec<usize>),
    Cancel,
}

/// Where a running batch is: done, of how many.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct BatchProgress {
    pub done: usize,
    pub total: usize,
}

/// What the stage section asked for.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum StageAction {
    /// Another instance, copied from the selected one.
    Add,
    Remove(usize),
    Layout(litor_photo::stage::Layout),
    /// Leave the parts selected in BUILD out of this instance.
    HideSelected(usize),
    /// Recolour an instance in the palette's colour, or give it its own back.
    Recolour(usize, bool),
    /// Fit the camera to everything on the stage.
    Frame,
    /// One instance per saved pose.
    PoseSheet,
    /// One instance per colour.
    ColorVariants,
    /// As built beside the pose in `Draft::compare_pose`.
    Comparison,
}

/// What the shot list asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShotAction {
    /// Remember everything about the picture as it stands.
    Capture,
    /// Put a saved one back — camera, light, backdrop, pose and visibility at
    /// once, because that is what a shot *is*.
    Apply(usize),
    Duplicate(usize),
    /// A copy that keeps the camera exactly, with the camera locked, for
    /// changing the pose or the colours in the same composition.
    Variant(usize),
    Rename(usize),
    Delete(usize),
}

/// What the PHOTO panel is editing between frames.
#[derive(Debug, Default, Clone)]
pub struct Draft {
    /// The name being typed for the next shot, or for the one being renamed.
    pub shot_name: String,
    pub renaming: Option<usize>,
    /// The last colours a custom backdrop was given, so switching away and
    /// back does not throw them away.
    pub solid: Option<[f32; 3]>,
    pub gradient: Option<([f32; 3], [f32; 3])>,
    /// The stage instance the controls edit.
    pub stage_selected: usize,
    /// Shots ticked for the next batch render.
    pub batch: std::collections::BTreeSet<usize>,
    /// A layout leaves the camera where it is.
    pub keep_camera: bool,
    /// The pose a comparison sets beside the model as built.
    pub compare_pose: Option<String>,
    /// The name the next kept look is given.
    pub look_name: String,
    /// The name the next kept export preset is given.
    pub export_name: String,
}

use super::MUTED;

/// What a control the camera lock greys out says on hover.
const CAMERA_LOCKED: &str = "The camera is locked — untick Camera lock to move it";

/// PHOTO's context panel: the shots and the stage — the things to find and
/// go back to (UI_STRUCTURE §6.1).
pub fn context(
    ui: &mut egui::Ui,
    chrome: &Chrome,
    draft: &mut Draft,
    shots: &[litor_photo::Shot],
    stage: &mut litor_photo::stage::Stage,
    poses: &[String],
    settings: &mut crate::settings::Photo,
    progress: Option<BatchProgress>,
) -> PanelAction {
    let mut action = PanelAction::default();
    egui::ScrollArea::vertical().id_salt("litor.photo.context").show(ui, |ui| {
        fold(ui, "SHOTS", true, |ui| {
            chrome.live(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut draft.shot_name)
                            .hint_text("Shot name")
                            .desired_width(140.0),
                    );
                    if ui
                        .button("Save")
                        .on_hover_text("Camera, light, backdrop, pose and what is hidden")
                        .clicked()
                    {
                        action.shot = Some(match draft.renaming {
                            Some(index) => ShotAction::Rename(index),
                            None => ShotAction::Capture,
                        });
                    }
                });
                for (index, shot) in shots.iter().enumerate() {
                    ui.horizontal(|ui| {
                        let mut ticked = draft.batch.contains(&index);
                        if ui.checkbox(&mut ticked, "").on_hover_text("Include in the batch render").changed() {
                            if ticked {
                                draft.batch.insert(index);
                            } else {
                                draft.batch.remove(&index);
                            }
                        }
                        if ui
                            .selectable_label(false, &shot.name)
                            .on_hover_text("Put this shot back")
                            .clicked()
                        {
                            action.shot = Some(ShotAction::Apply(index));
                        }
                        // Words in a menu, as the pose library does it, rather
                        // than four buttons too small to hold a word.
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.menu_button("···", |ui| {
                                if ui
                                    .button("Rename…")
                                    .on_hover_text("Puts the name in the box above: edit it there, then Save")
                                    .clicked()
                                {
                                    draft.renaming = Some(index);
                                    draft.shot_name = shot.name.clone();
                                    ui.close();
                                }
                                if ui.button("Duplicate").clicked() {
                                    action.shot = Some(ShotAction::Duplicate(index));
                                    ui.close();
                                }
                                if ui
                                    .button("Make a variant")
                                    .on_hover_text("Same camera, locked, for another pose or colour")
                                    .clicked()
                                {
                                    action.shot = Some(ShotAction::Variant(index));
                                    ui.close();
                                }
                                ui.separator();
                                if ui.button("Delete").clicked() {
                                    action.shot = Some(ShotAction::Delete(index));
                                    ui.close();
                                }
                            })
                            .response
                            .on_hover_text("Rename, duplicate, make a variant, delete");
                        });
                    });
                }
            });
            if shots.is_empty() {
                ui.label(
                    RichText::new("No shots yet. Frame a picture and press Save.")
                        .color(MUTED)
                        .size(crate::theme::text::LABEL),
                );
            } else {
                // PRD §39: every ticked shot rendered in one go, one per frame so
                // the window keeps working, each to its own file.
                draft.batch.retain(|i| *i < shots.len());
                chrome.live(ui, |ui| match progress {
                    Some(p) => {
                        ui.add(
                            egui::ProgressBar::new(p.done as f32 / p.total.max(1) as f32)
                                .text(format!("{} of {}", p.done, p.total)),
                        );
                        if ui.button("Cancel").clicked() {
                            action.batch = Some(BatchAction::Cancel);
                        }
                    }
                    None => {
                        ui.horizontal(|ui| {
                            let ticked: Vec<usize> = draft.batch.iter().copied().collect();
                            if ui
                                .add_enabled(!ticked.is_empty(), egui::Button::new(format!("Render {} ticked", ticked.len())))
                                .on_hover_text("Render every ticked shot, one file each")
                                .on_disabled_hover_text("Tick the shots to render first")
                                .clicked()
                            {
                                action.batch = Some(BatchAction::Start(ticked));
                            }
                            if ui.button("Render all").on_hover_text("Render every shot, one file each").clicked() {
                                action.batch = Some(BatchAction::Start((0..shots.len()).collect()));
                            }
                        });
                        ui.add(
                            egui::TextEdit::singleline(&mut settings.filename_template)
                                .hint_text(litor_photo::batch::DEFAULT_TEMPLATE)
                                .desired_width(f32::INFINITY),
                        )
                        .on_hover_text("File names: {project} {shot} {index} {w} {h} {date} {preset}");
                        batch_outputs(ui, settings);
                    }
                });
            }
        });

        fold(ui, "STAGE", true, |ui| {
            stage_section(ui, chrome, stage, draft, poses, &mut action);
        });
    });
    action
}

/// PHOTO's inspector: four groups for what the photograph looks like, with
/// Take Photo pinned under them (UI_STRUCTURE §6.2). What used to be eleven
/// sections is camera, look, effects and output; the fine light controls,
/// extra lights and Real Photo fold into Effects, Advanced.
pub fn inspector(
    ui: &mut egui::Ui,
    chrome: &Chrome,
    scene: &mut Scene,
    draft: &mut Draft,
    status: &str,
    stage: &mut litor_photo::stage::Stage,
    settings: &mut crate::settings::Photo,
) -> PanelAction {
    let mut action = PanelAction::default();

    // Take Photo is what the whole dock is for, so it stays in reach rather
    // than at the bottom of eleven sections.
    egui::Panel::bottom("litor.photo.take")
        .frame(egui::Frame::NONE.inner_margin(egui::Margin::symmetric(0, crate::theme::space::SM as i8)))
        .resizable(false)
        .show_separator_line(false)
        .show(ui, |ui| {
            let (w, h) = scene.export_resolution();
            ui.label(
                RichText::new(format!(
                    "{w} × {h} · {}{}",
                    scene.export_format.label(),
                    if scene.export_has_alpha() { " · transparent" } else { "" }
                ))
                .monospace()
                .size(crate::theme::text::LABEL)
                .color(MUTED),
            );
            ui.add_space(6.0);
            // The one primary action in the dock, so it is the one filled button.
            if crate::theme::primary_button(ui, "Take Photo")
                .on_hover_text("Save the photograph, at the size and format above")
                .clicked()
            {
                action.export = true;
            }
            if !status.is_empty() {
                ui.add_space(4.0);
                let colour = match crate::status::classify(status) {
                    crate::status::Kind::Error => crate::theme::BAD,
                    crate::status::Kind::Warn | crate::status::Kind::Info => crate::theme::INK,
                };
                ui.label(RichText::new(status).size(crate::theme::text::BODY).color(colour));
            }
        });

    egui::ScrollArea::vertical().id_salt("litor.photo.panel").show(ui, |ui| {
        fold(ui, "CAMERA", true, |ui| {
            chrome.live(ui, |ui| {
                if ui
                    .checkbox(&mut stage.camera_locked, "Camera lock")
                    .on_hover_text("The camera stays put: change poses, colours and what is shown in one composition")
                    .changed()
                {
                    action.stage_changed = true;
                }
            });
            let locked = stage.camera_locked;
            chrome.live(ui, |ui| {
                ui.add_enabled_ui(!locked, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for preset in CameraPreset::ALL {
                            if ui.button(preset.label()).on_disabled_hover_text(CAMERA_LOCKED).clicked() {
                                action.apply_camera = Some(preset);
                            }
                        }
                    });
                });
            });
            chrome.live(ui, |ui| {
                ui.horizontal(|ui| {
                    for projection in litor_photo::Projection::ALL {
                        ui.selectable_value(
                            &mut scene.camera.projection,
                            projection,
                            projection.label(),
                        );
                    }
                })
                .response
                .on_hover_text("Both frame the same thing at the subject, so switching is not a cut");
            });

            ui.add_space(6.0);
            chrome.live(ui, |ui| {
                if locked {
                    ui.disable();
                }
                // One value to a row, each named in words: "dist / yaw / tilt"
                // in one line was shorthand, and too wide for the dock.
                egui::Grid::new("litor.photo.camera").num_columns(2).show(ui, |ui| {
                    let name = |ui: &mut egui::Ui, text: &str| {
                        ui.label(RichText::new(text).color(MUTED).size(crate::theme::text::LABEL));
                    };
                    name(ui, "Looks at");
                    ui.horizontal(|ui| {
                        for (label, value) in ["X", "Y", "Z"].into_iter().zip(scene.camera.target.iter_mut()) {
                            ui.add(egui::DragValue::new(value).prefix(format!("{label} ")).max_decimals(0).speed(2.0))
                                .on_hover_text("The point the camera turns about, in LDU (20 LDU = 1 stud)")
                                .on_disabled_hover_text(CAMERA_LOCKED);
                        }
                    });
                    ui.end_row();
                    // The camera's own limits: a narrower range here clamped the
                    // distance every frame and undid any framing past it.
                    name(ui, "Distance");
                    ui.add(
                        egui::DragValue::new(&mut scene.camera.distance)
                            .range(crate::camera::OrbitCamera::MIN_DISTANCE..=crate::camera::OrbitCamera::MAX_DISTANCE)
                            .max_decimals(0)
                            .speed(4.0)
                            .suffix(" LDU"),
                    )
                    .on_hover_text("How far the camera is from that point")
                    .on_disabled_hover_text(CAMERA_LOCKED);
                    ui.end_row();
                    let mut yaw = scene.camera.yaw.to_degrees();
                    let mut pitch = scene.camera.pitch.to_degrees();
                    name(ui, "Turn");
                    if ui
                        .add(egui::DragValue::new(&mut yaw).suffix("°").max_decimals(1).speed(1.0))
                        .on_hover_text("Around the model, left and right")
                        .on_disabled_hover_text(CAMERA_LOCKED)
                        .changed()
                    {
                        scene.camera.yaw = yaw.to_radians();
                    }
                    ui.end_row();
                    name(ui, "Tilt");
                    if ui
                        .add(egui::DragValue::new(&mut pitch).suffix("°").max_decimals(1).speed(1.0))
                        .on_hover_text("Looking down on the model, or up at it")
                        .on_disabled_hover_text(CAMERA_LOCKED)
                        .changed()
                    {
                        scene.camera.pitch = pitch.to_radians();
                    }
                    ui.end_row();
                });
            });

            ui.add_space(6.0);
            ui.label(RichText::new("Lens").color(MUTED).size(crate::theme::text::LABEL));
            ui.horizontal_wrapped(|ui| {
                for lens in Lens::PRESETS {
                    let on = (scene.lens.focal_length_mm - lens.focal_length_mm).abs() < 0.5;
                    if ui.selectable_label(on, lens.label()).on_hover_text("Wide shows more around the model; long flattens it, as product shots do").clicked() {
                        scene.lens = lens;
                    }
                }
            });
            ui.add(
                egui::Slider::new(&mut scene.lens.focal_length_mm, 14.0..=200.0)
                    .suffix(" mm")
                    .text("focal length"),
            );
        });

        fold(ui, "LOOK", true, |ui| {
            sub(ui, "Lighting");
            ui.horizontal_wrapped(|ui| {
                for preset in LightingPreset::ALL {
                    // Lit only while the lights still *are* the preset. See
                    // `Lighting::matches`.
                    let on = scene.lighting.matches(preset);
                    if ui.selectable_label(on, preset.label()).on_hover_text("Sets the key, fill and rim lights at once; adjust them below").clicked() {
                        scene.apply_lighting_preset(preset);
                    }
                }
            });
            ui.add_space(6.0);
            ui.add(
                egui::Slider::new(&mut scene.exposure_ev, -3.0..=3.0)
                    .suffix(" EV")
                    .text("exposure"),
            );
            ui.add(
                egui::Slider::new(&mut scene.lighting.shadow_strength, 0.0..=1.0).text("shadow"),
            );
            ui.add(egui::Slider::new(&mut scene.lighting.shadow_softness, 0.25..=4.0).text("shadow softness"));
            sub(ui, "Backdrop");
            ui.horizontal_wrapped(|ui| {
                for backdrop in Backdrop::PRESETS {
                    // Compare by shape: the gradient carries colours that would make a
                    // straight equality test fail once the user edits them.
                    let on = std::mem::discriminant(&scene.backdrop) == std::mem::discriminant(&backdrop);
                    if ui.selectable_label(on, backdrop.label()).on_hover_text("What is behind the model").clicked() {
                        // Coming back to a custom backdrop returns the colours that
                        // were chosen for it, not the swatch it started as.
                        scene.backdrop = match backdrop {
                            Backdrop::Solid(default) => Backdrop::Solid(draft.solid.unwrap_or(default)),
                            Backdrop::Gradient { top, bottom } => {
                                let (top, bottom) = draft.gradient.unwrap_or((top, bottom));
                                Backdrop::Gradient { top, bottom }
                            }
                            other => other,
                        };
                    }
                }
            });
            // `Backdrop` colours are **linear**; egui's picker is not. Converting
            // on the way in and out is the difference between a swatch that looks
            // like the render and one that is mysteriously washed out.
            chrome.live(ui, |ui| match &mut scene.backdrop {
                Backdrop::Solid(colour) => {
                    if edit_linear(ui, "Colour", colour) {
                        draft.solid = Some(*colour);
                    }
                }
                Backdrop::Gradient { top, bottom } => {
                    let mut touched = edit_linear(ui, "Top", top);
                    touched |= edit_linear(ui, "Bottom", bottom);
                    if touched {
                        draft.gradient = Some((*top, *bottom));
                    }
                }
                _ => {}
            });
            sub(ui, "Environment");
            chrome.live(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.checkbox(&mut scene.hdri.enabled, "HDRI")
                        .on_hover_text("Light and reflections from a panoramic photo of a real place");
                    if ui.small_button("Load…").on_hover_text("An equirectangular .hdr, PNG or JPG").clicked() {
                        action.hdri = Some(HdriAction::Load);
                    }
                    if ui.small_button("Clear").clicked() {
                        action.hdri = Some(HdriAction::Clear);
                    }
                });
                ui.add_enabled_ui(scene.hdri.enabled, |ui| {
                    ui.add(egui::Slider::new(&mut scene.hdri.rotation, -180.0..=180.0).suffix("°").text("rotation"));
                    ui.add(egui::Slider::new(&mut scene.hdri.intensity, 0.0..=4.0).text("intensity"));
                    ui.add(egui::Slider::new(&mut scene.hdri.reflection, 0.0..=1.0).text("reflection"));
                    ui.checkbox(&mut scene.hdri.background, "Show it behind the subject");
                });
            });
        });

        fold(ui, "EFFECTS", true, |ui| {
            chrome.live(ui, |ui| {
                ui.checkbox(&mut scene.dof.enabled, "Depth of field")
                    .on_hover_text("A real lens at the model's real size: close up, very little is sharp");
                ui.add_enabled_ui(scene.dof.enabled, |ui| {
                    ui.add(
                        egui::Slider::new(&mut scene.dof.f_stop, 1.4..=22.0)
                            .logarithmic(true)
                            .prefix("f/")
                            .text("aperture"),
                    );
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Focus").color(MUTED).size(crate::theme::text::LABEL));
                        ui.add(egui::DragValue::new(&mut scene.dof.focus).range(20.0..=20_000.0).speed(4.0).suffix(" LDU"));
                        if ui.small_button("On subject").clicked() {
                            action.focus_subject = true;
                        }
                    });
                    ui.label(RichText::new("Click the photograph to focus there").color(MUTED).size(crate::theme::text::LABEL));
                });
            });
            sub(ui, "Composition guides");
            ui.checkbox(&mut scene.guides.thirds, "Rule of thirds");
            ui.checkbox(&mut scene.guides.centre, "Centre");
            ui.checkbox(&mut scene.guides.safe_area, "Safe area");
            fold(ui, "ADVANCED", false, |ui| {
                sub(ui, "Key, fill and rim");
                // Key, fill and rim have always reached the renderer; only the
                // controls were missing, so editing one meant swapping the whole
                // preset.
                for (label, light) in [
                    ("key", &mut scene.lighting.key),
                    ("fill", &mut scene.lighting.fill),
                    ("rim", &mut scene.lighting.rim),
                ] {
                    ui.checkbox(&mut light.enabled, format!("{label} light"));
                    ui.add_enabled_ui(light.enabled, |ui| {
                        ui.add(
                            egui::Slider::new(&mut light.intensity, 0.0..=4.0)
                                .text(format!("{label} strength")),
                        );
                        ui.add(
                            egui::Slider::new(&mut light.temperature_k, 2000.0..=10_000.0)
                                .suffix(" K")
                                .text(format!("{label} temp")),
                        );
                        // Where it is, the way a photographer says it.
                        let (mut azimuth, mut elevation) = light.azimuth_elevation();
                        let moved = ui
                            .add(egui::Slider::new(&mut azimuth, -180.0..=180.0).suffix("°").text(format!("{label} around")))
                            .changed()
                            | ui
                                .add(egui::Slider::new(&mut elevation, -30.0..=89.0).suffix("°").text(format!("{label} height")))
                                .changed();
                        if moved {
                            light.set_azimuth_elevation(azimuth, elevation);
                        }
                    });
                }
                sub(ui, "More lights");
                chrome.live(ui, |ui| {
                    for (index, extra) in scene.lighting.extra.iter_mut().enumerate() {
                        ui.push_id(("litor.extra.light", index), |ui| {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut extra.enabled, format!("Light {}", index + 1));
                                let combo = egui::ComboBox::from_id_salt("kind")
                                    .width(80.0)
                                    .selected_text(extra.kind.label())
                                    .show_ui(ui, |ui| {
                                        for kind in litor_photo::LightKind::ALL {
                                            ui.selectable_value(&mut extra.kind, kind, kind.label());
                                        }
                                    });
                                super::name(&combo.response, "Light kind");
                                let combo = egui::ComboBox::from_id_salt("role")
                                    .width(80.0)
                                    .selected_text(extra.role.label())
                                    .show_ui(ui, |ui| {
                                        for role in litor_photo::Role::ALL {
                                            ui.selectable_value(&mut extra.role, role, role.label());
                                        }
                                    });
                                super::name(&combo.response, "Light role");
                            });
                            if extra.enabled {
                                ui.add(egui::Slider::new(&mut extra.intensity, 0.0..=4.0).text("strength"));
                                ui.add(egui::Slider::new(&mut extra.temperature_k, 2000.0..=10_000.0).suffix(" K").text("temp"));
                                ui.add(egui::Slider::new(&mut extra.azimuth, -180.0..=180.0).suffix("°").text("around"));
                                ui.add(egui::Slider::new(&mut extra.elevation, -30.0..=89.0).suffix("°").text("height"));
                                if extra.kind != litor_photo::LightKind::Directional {
                                    ui.add(egui::Slider::new(&mut extra.distance, 0.5..=8.0).text("distance (sizes)"));
                                }
                                ui.add(egui::Slider::new(&mut extra.softness, 0.0..=1.0).text("softness"));
                            }
                        });
                    }
                });
                sub(ui, "Real Photo");
                chrome.live(ui, |ui| {
                    ui.checkbox(&mut scene.real.enabled, "Real Photo")
                        .on_hover_text("Moulded plastic, a clear coat, a lens: a photograph rather than a render");
                    ui.horizontal_wrapped(|ui| {
                        for preset in litor_photo::real::RealPreset::ALL {
                            if ui
                                .small_button(preset.label())
                                .on_hover_text("Light, backdrop and look at once; adjust after")
                                .clicked()
                            {
                                preset.apply(scene);
                            }
                        }
                    });
                    looks_row(ui, scene, draft, &mut settings.looks);
                    ui.add_enabled_ui(scene.real.enabled, |ui| {
                        ui.horizontal(|ui| {
                            for surface in litor_photo::real::Surface::ALL {
                                ui.selectable_value(&mut scene.real.surface, surface, surface.label());
                            }
                        });
                        ui.add(egui::Slider::new(&mut scene.real.bloom, 0.0..=0.6).text("bloom"));
                        ui.add(egui::Slider::new(&mut scene.real.vignette, 0.0..=0.6).text("vignette"));
                        ui.add(egui::Slider::new(&mut scene.real.grain, 0.0..=0.6).text("grain"));
                        ui.add(egui::Slider::new(&mut scene.real.contrast, -0.4..=0.4).text("contrast"));
                    });
                });
            });
        });

        fold(ui, "OUTPUT", true, |ui| {
            sub(ui, "Ratio");
            ui.horizontal_wrapped(|ui| {
                for aspect in AspectRatio::ALL {
                    if ui
                        .selectable_label(scene.aspect == aspect, aspect.label())
                        .on_hover_text("The shape of the photograph")
                        .clicked()
                    {
                        scene.aspect = aspect;
                    }
                }
            });
            sub(ui, "Size and format");
            chrome.live(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for preset in litor_photo::batch::ExportPreset::ALL {
                        if ui.small_button(preset.label()).on_hover_text(preset.output().summary()).clicked() {
                            preset.apply(scene);
                        }
                    }
                });
                kept_exports(ui, scene, draft, &mut settings.outputs);
            });

            chrome.live(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    for size in ExportSize::ALL {
                        if ui.selectable_label(scene.export == size, size.label()).on_hover_text("The size of the saved file").clicked() {
                            scene.export = size;
                        }
                    }
                });
            });
            chrome.live(ui, |ui| {
                ui.horizontal(|ui| {
                    for format in litor_photo::ImageFormat::ALL {
                        ui.selectable_value(&mut scene.export_format, format, format.label());
                    }
                })
                .response
                .on_hover_text("Both are lossless and both keep transparency");
            });
        });
    });

    action
}

/// A label inside a group, above the controls it names.
fn sub(ui: &mut egui::Ui, text: &str) {
    ui.add_space(crate::theme::space::SM);
    ui.label(RichText::new(text).color(MUTED).size(crate::theme::text::LABEL));
}

/// A section of the dock that folds away. egui remembers which are open.
fn fold(ui: &mut egui::Ui, title: &str, open: bool, add: impl FnOnce(&mut egui::Ui)) {
    egui::CollapsingHeader::new(RichText::new(title).color(MUTED).size(crate::theme::text::LABEL))
        .id_salt(("litor.photo.section", title))
        .default_open(open)
        .show(ui, add);
}

/// Which outputs a batch renders every shot in. None ticked renders each
/// shot as it was saved.
fn batch_outputs(ui: &mut egui::Ui, settings: &mut crate::settings::Photo) {
    let names: Vec<String> = crate::settings::Photo::all_outputs(&settings.outputs).into_iter().map(|o| o.name).collect();
    settings.batch_outputs.retain(|n| names.contains(n));
    let label = match settings.batch_outputs.len() {
        0 => "Each shot as saved".to_owned(),
        1 => settings.batch_outputs[0].clone(),
        n => format!("{n} outputs per shot"),
    };
    ui.horizontal(|ui| {
        // Stays open while outputs are ticked: it is a list to choose several from.
        let combo = egui::ComboBox::from_id_salt("litor.batch.outputs")
            .width(170.0)
            .selected_text(label)
            .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
            .show_ui(ui, |ui| {
            for name in &names {
                let mut on = settings.batch_outputs.contains(name);
                if ui.checkbox(&mut on, name).changed() {
                    if on {
                        settings.batch_outputs.push(name.clone());
                    } else {
                        settings.batch_outputs.retain(|n| n != name);
                    }
                }
            }
        });
        super::name(&combo.response, "Batch outputs");
        ui.checkbox(&mut settings.folder_per_output, "Folders")
            .on_hover_text("Each output in a folder of its own");
    });
}

/// Export settings a builder kept, beside the built-in ones.
fn kept_exports(ui: &mut egui::Ui, scene: &mut Scene, draft: &mut Draft, outputs: &mut Vec<litor_photo::batch::Output>) {
    use litor_photo::batch::{Output, keep_output};
    let mut forget = None;
    ui.horizontal_wrapped(|ui| {
        for (i, output) in outputs.iter().enumerate() {
            let r = ui.small_button(&output.name).on_hover_text(output.summary());
            if r.clicked() {
                output.apply(scene);
            }
            r.context_menu(|ui| {
                if ui.button("Forget").clicked() {
                    forget = Some(i);
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = forget {
        outputs.remove(i);
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut draft.export_name).hint_text("Export name").desired_width(140.0));
        if ui
            .small_button("Keep")
            .on_hover_text("Keep this frame, size, format and Real Photo setting as an export preset")
            .clicked()
        {
            keep_output(outputs, Output::capture(draft.export_name.clone(), scene));
            draft.export_name.clear();
        }
    });
}

/// The looks a builder kept: click to put one on, right-click to replace
/// or forget it, and a name box to keep the picture's look as it stands.
fn looks_row(ui: &mut egui::Ui, scene: &mut Scene, draft: &mut Draft, looks: &mut Vec<litor_photo::real::Look>) {
    use litor_photo::real::{Look, keep_look};
    ui.add_space(4.0);
    ui.label(RichText::new("My looks").color(MUTED).size(crate::theme::text::LABEL));
    let mut forget = None;
    let mut replace = None;
    ui.horizontal_wrapped(|ui| {
        for (i, look) in looks.iter().enumerate() {
            let r = ui.small_button(&look.name).on_hover_text("Light, backdrop and finish; the camera stays");
            if r.clicked() {
                look.apply(scene);
            }
            r.context_menu(|ui| {
                if ui.button("Replace with the current look").clicked() {
                    replace = Some(i);
                    ui.close();
                }
                if ui.button("Forget").clicked() {
                    forget = Some(i);
                    ui.close();
                }
            });
        }
    });
    if let Some(i) = replace {
        let name = looks[i].name.clone();
        keep_look(looks, Look::capture(name, scene), true);
    }
    if let Some(i) = forget {
        looks.remove(i);
    }
    ui.horizontal(|ui| {
        ui.add(egui::TextEdit::singleline(&mut draft.look_name).hint_text("Look name").desired_width(140.0));
        if ui.small_button("Keep look").on_hover_text("Keep this light, backdrop and finish to use on any shot").clicked() {
            keep_look(looks, Look::capture(draft.look_name.clone(), scene), false);
            draft.look_name.clear();
        }
    });
}

/// The stage's instances: which one is being edited, and its controls.
fn stage_section(
    ui: &mut egui::Ui,
    chrome: &Chrome,
    stage: &mut litor_photo::stage::Stage,
    draft: &mut Draft,
    poses: &[String],
    action: &mut PanelAction,
) {
    use litor_photo::stage::{Layout, StageInstance};
    chrome.live(ui, |ui| {
        if stage.instances.is_empty() {
            stage.instances.push(StageInstance::new("Main"));
        }
        draft.stage_selected = draft.stage_selected.min(stage.instances.len() - 1);
        for (index, inst) in stage.instances.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.checkbox(&mut inst.visible, "").on_hover_text("Shown").changed() {
                    action.stage_changed = true;
                }
                let label = match &inst.pose {
                    Some(pose) => format!("{} · {pose}", inst.name),
                    None => inst.name.clone(),
                };
                if ui.selectable_label(draft.stage_selected == index, label).clicked() {
                    draft.stage_selected = index;
                }
            });
        }
        ui.horizontal(|ui| {
            if ui.button("Add").on_hover_text("Another instance of the model, beside the others").clicked() {
                action.stage = Some(StageAction::Add);
            }
            if ui
                .add_enabled(stage.instances.len() > 1, egui::Button::new("Remove"))
                .on_hover_text("Take the selected instance off the stage")
                .on_disabled_hover_text("The stage keeps at least one instance")
                .clicked()
            {
                action.stage = Some(StageAction::Remove(draft.stage_selected));
            }
            if ui.button("Frame all").on_hover_text("Turn the camera so every instance is in the picture").clicked() {
                action.stage = Some(StageAction::Frame);
            }
        });
        ui.horizontal_wrapped(|ui| {
            for layout in Layout::ALL {
                if ui.small_button(layout.label()).on_hover_text("Set the instances out and re-space them").clicked() {
                    action.stage = Some(StageAction::Layout(layout));
                }
            }
            if ui
                .add_enabled(!poses.is_empty(), egui::Button::new("Pose sheet").small())
                .on_hover_text("One instance per saved pose")
                .on_disabled_hover_text("Save a pose in Pose first")
                .clicked()
            {
                action.stage = Some(StageAction::PoseSheet);
            }
            if ui
                .small_button("Colour variants")
                .on_hover_text("The main colour swapped for each pinned colour, or a few standard ones")
                .clicked()
            {
                action.stage = Some(StageAction::ColorVariants);
            }
        });
        ui.horizontal(|ui| {
            let combo = egui::ComboBox::from_id_salt("litor.stage.compare")
                .width(110.0)
                .selected_text(draft.compare_pose.clone().unwrap_or_else(|| "Current pose".into()))
                .show_ui(ui, |ui| {
                    ui.selectable_value(&mut draft.compare_pose, None, "Current pose");
                    for name in poses {
                        ui.selectable_value(&mut draft.compare_pose, Some(name.clone()), name);
                    }
                });
            super::name(&combo.response, "Compare with pose");
            if ui.small_button("Compare").on_hover_text("As built beside this pose").clicked() {
                action.stage = Some(StageAction::Comparison);
            }
        });
        ui.checkbox(&mut draft.keep_camera, "Keep camera")
            .on_hover_text("Lay out without reframing the shot");

        let index = draft.stage_selected;
        let Some(inst) = stage.instances.get_mut(index) else { return };
        ui.add_space(4.0);
        let mut changed = false;
        let field = ui.add(egui::TextEdit::singleline(&mut inst.name).desired_width(f32::INFINITY));
        super::name(&field, "Instance name");
        changed |= field.changed();
        ui.horizontal(|ui| {
            for (label, value) in ["X", "Y", "Z"].into_iter().zip(inst.offset.iter_mut()) {
                changed |= ui.add(egui::DragValue::new(value).prefix(format!("{label} ")).speed(2.0)).changed();
            }
        });
        changed |= ui
            .add(egui::Slider::new(&mut inst.yaw_degrees, -180.0..=180.0).suffix("°").text("turn"))
            .changed();
        let combo = egui::ComboBox::from_id_salt("litor.stage.pose")
            .width(140.0)
            .selected_text(inst.pose.clone().unwrap_or_else(|| "Current pose".into()))
            .show_ui(ui, |ui| {
                if ui.selectable_label(inst.pose.is_none(), "Current pose").clicked() {
                    inst.pose = None;
                    changed = true;
                }
                for name in poses {
                    if ui.selectable_label(inst.pose.as_deref() == Some(name), name).clicked() {
                        inst.pose = Some(name.clone());
                        changed = true;
                    }
                }
            });
        super::name(&combo.response, "Instance pose");
        changed |= ui.checkbox(&mut inst.unposed, "As built").on_hover_text("Ignore any pose: the model as it was built").changed();
        let combo = egui::ComboBox::from_id_salt("litor.stage.finish")
            .width(140.0)
            .selected_text(inst.material.map_or("Own finish", |f| f.label()))
            .show_ui(ui, |ui| {
                if ui.selectable_label(inst.material.is_none(), "Own finish").clicked() {
                    inst.material = None;
                    changed = true;
                }
                for finish in litor_photo::stage::Finish::ALL {
                    if ui.selectable_label(inst.material == Some(finish), finish.label()).clicked() {
                        inst.material = Some(finish);
                        changed = true;
                    }
                }
            });
        super::name(&combo.response, "Instance finish");
        ui.horizontal(|ui| {
            if ui.small_button("Recolour").on_hover_text("Every part in the palette's colour").clicked() {
                action.stage = Some(StageAction::Recolour(index, true));
            }
            if (inst.color.is_some() || !inst.swaps.is_empty()) && ui.small_button("Own colours").clicked() {
                action.stage = Some(StageAction::Recolour(index, false));
            }
            if ui
                .small_button("Hide selected")
                .on_hover_text("Leave the parts selected in BUILD out of this instance")
                .clicked()
            {
                action.stage = Some(StageAction::HideSelected(index));
            }
        });
        if !inst.hidden.is_empty() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} parts left out", inst.hidden.len())).size(crate::theme::text::LABEL).color(MUTED));
                if ui.small_button("Show them").clicked() {
                    inst.hidden.clear();
                    changed = true;
                }
            });
        }
        action.stage_changed |= changed;
    });
}

/// What a photograph is of: instances grouped by part, and the box around
/// them. Built by the app from the stage — see `LitorApp::photo_instances`.
pub type Subject = (
    std::collections::HashMap<litor_model::PartId, Vec<litor_render::Instance>>,
    Option<litor_model::Aabb>,
);

/// An environment picture, decoded to linear light.
#[derive(Debug, Clone)]
pub struct EnvImage {
    pub pixels: Vec<[f32; 4]>,
    pub width: u32,
    pub height: u32,
}

impl EnvImage {
    /// Read an equirectangular picture: Radiance `.hdr` as it is, PNG or
    /// JPG from sRGB to linear. Halved until it is at most 2048 wide.
    pub fn read(path: &std::path::Path) -> Result<Self, String> {
        let decoded = image::ImageReader::open(path)
            .map_err(|e| e.to_string())?
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .decode()
            .map_err(|e| e.to_string())?;
        let hdr = matches!(decoded, image::DynamicImage::ImageRgb32F(_) | image::DynamicImage::ImageRgba32F(_));
        let decoded = if decoded.width() > 2048 {
            decoded.resize(2048, 1024, image::imageops::FilterType::Triangle)
        } else {
            decoded
        };
        let rgba = decoded.to_rgba32f();
        let linear = |c: f32| if hdr { c } else if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) };
        let pixels = rgba.pixels().map(|p| [linear(p[0]), linear(p[1]), linear(p[2]), 1.0]).collect();
        Ok(Self { pixels, width: rgba.width(), height: rgba.height() })
    }
}

/// Render a photograph to RGBA8 pixels at `size`.
///
/// Renders into its own target rather than the viewport's: a 4K export must
/// not depend on how big the window happens to be. Used by the export, the
/// batch queue and the pose thumbnails alike.
pub fn render_photo(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &litor_parts::Catalog,
    subject: &Subject,
    scene: &Scene,
    camera: &crate::camera::OrbitCamera,
    (width, height): (u32, u32),
    env: Option<&EnvImage>,
) -> Result<Vec<u8>, String> {
    let (grouped, bounds) = subject;
    let Some(b) = bounds else { return Err("nothing to photograph".into()) };

    let mut renderer = litor_render::Renderer::new(device);
    if let Some(env) = env {
        renderer.set_environment(device, queue, Some((&env.pixels, env.width, env.height)));
    }
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_show_backdrop(true);
    renderer.set_clear_color(scene.clear_color());
    renderer.resize(device, width, height);
    renderer.set_instances(device, queue, catalog, grouped);
    renderer.set_photo(scene.render_params(Vec3::from(b.min), Vec3::from(b.max)));
    // Full detail regardless of how the viewport happened to be zoomed.
    renderer.set_detail_scale(f32::MAX);

    let aspect = width as f32 / height.max(1) as f32;
    let mut export_camera = *camera;
    export_camera.fov_y = scene.lens.vertical_fov();

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.export") });
    renderer.render(
        queue,
        &mut encoder,
        litor_render::CameraView {
            view_proj: export_camera.view_projection(aspect),
            eye: export_camera.shading_eye(),
            light_dir: Vec3::Y,
        },
    );
    queue.submit([encoder.finish()]);

    renderer.read_pixels(device, queue).ok_or_else(|| "could not read the frame back".to_owned())
}

/// Write the photograph to a file at the scene's export resolution.
pub fn export(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &litor_parts::Catalog,
    subject: &Subject,
    scene: &Scene,
    camera: &crate::camera::OrbitCamera,
    path: &std::path::Path,
    env: Option<&EnvImage>,
) -> Result<(u32, u32), String> {
    let (width, height) = scene.export_resolution();
    let pixels = render_photo(device, queue, catalog, subject, scene, camera, (width, height), env)?;
    // What the file is called decides the format, and the scene decides what
    // the file is called — so a path that already says `.webp` wins, which is
    // what a builder who typed it into the save dialog meant.
    let format = litor_photo::ImageFormat::of_path(path).unwrap_or(scene.export_format);
    write_image(path, format, &pixels, width, height)?;
    Ok((width, height))
}

/// RGBA8 pixels as PNG bytes.
pub fn encode_png(pixels: &[u8], width: u32, height: u32) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    let mut encoder = png::Encoder::new(&mut out, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header().and_then(|mut w| w.write_image_data(pixels)).map_err(|e| e.to_string())?;
    Ok(out)
}

/// Write RGBA8 pixels out, in either format Litor exports.
///
/// Both are lossless — see [`litor_photo::ImageFormat`] for why there is no
/// quality dial — and both carry the alpha a transparent backdrop needs.
pub fn write_image(
    path: &std::path::Path,
    format: litor_photo::ImageFormat,
    pixels: &[u8],
    width: u32,
    height: u32,
) -> Result<(), String> {
    use litor_photo::ImageFormat;

    let bytes = match format {
        ImageFormat::Png => encode_png(pixels, width, height)?,
        ImageFormat::WebP => {
            let mut out = Vec::new();
            image::codecs::webp::WebPEncoder::new_lossless(&mut out)
                .encode(pixels, width, height, image::ExtendedColorType::Rgba8)
                .map_err(|e| e.to_string())?;
            out
        }
    };
    // Same rule as a project save: never truncate a file that is already
    // there. Somebody re-shooting over an existing photograph should not be
    // able to lose it to a crash.
    crate::storage::write_atomic(path, &bytes).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Four pixels, one of them see-through, so a format that drops alpha
    /// fails rather than merely looking different.
    fn swatch() -> (Vec<u8>, u32, u32) {
        #[rustfmt::skip]
        let pixels = vec![
            255, 0, 0, 255,   0, 255, 0, 255,
            0, 0, 255, 255,   9, 9, 9, 0,
        ];
        (pixels, 2, 2)
    }

    #[test]
    fn both_formats_write_a_file_the_world_can_read() {
        let (pixels, w, h) = swatch();
        let dir = std::env::temp_dir().join(format!("litor-photo-{}", std::process::id()));
        for format in litor_photo::ImageFormat::ALL {
            let path = dir.join(format!("swatch.{}", format.extension()));
            write_image(&path, format, &pixels, w, h).expect("writes");
            let bytes = std::fs::read(&path).expect("reads");
            assert!(!bytes.is_empty(), "{} wrote nothing", format.label());
            match format {
                litor_photo::ImageFormat::Png => {
                    assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n", "not a PNG");
                }
                litor_photo::ImageFormat::WebP => {
                    assert_eq!(&bytes[..4], b"RIFF", "not a RIFF container");
                    assert_eq!(&bytes[8..12], b"WEBP", "not a WebP");
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_lossless_webp_gives_back_exactly_what_it_was_given() {
        // The reason there is no quality dial: the file is the render, alpha
        // and all. If this ever starts failing, the encoder was changed to a
        // lossy one and transparent exports have silently stopped working.
        let (pixels, w, h) = swatch();
        let mut encoded = Vec::new();
        image::codecs::webp::WebPEncoder::new_lossless(&mut encoded)
            .encode(&pixels, w, h, image::ExtendedColorType::Rgba8)
            .expect("encodes");
        let decoded = image::load_from_memory(&encoded).expect("decodes").to_rgba8();
        assert_eq!(decoded.dimensions(), (w, h));
        assert_eq!(decoded.into_raw(), pixels);
    }

    #[test]
    fn the_frame_keeps_its_shape_inside_any_viewport() {
        let available = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0));
        for aspect in AspectRatio::ALL {
            let frame = frame_rect(available, aspect);
            assert!(available.contains_rect(frame), "{} overflows", aspect.label());
            let ratio = frame.width() / frame.height();
            assert!((ratio - aspect.ratio()).abs() < 1e-3, "{} distorted", aspect.label());
        }
    }

    #[test]
    fn the_frame_is_centred() {
        let available = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let frame = frame_rect(available, AspectRatio::Square);
        assert!((frame.center() - available.center()).length() < 1e-3);
    }

    #[test]
    fn a_tall_frame_in_a_wide_viewport_is_limited_by_height() {
        let available = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 400.0));
        let frame = frame_rect(available, AspectRatio::Vertical916);
        assert!((frame.height() - 400.0).abs() < 1e-3);
        assert!(frame.width() < available.width());
    }
}
