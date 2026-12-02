//! PHOTO's Animation tab: the shot, moving.
//!
//! The shot's camera, light, backdrop and look, with one thing changed over
//! time — the camera going once round, or the model's steps one after
//! another. The timetable is `litor_photo::animation`; the frames are drawn
//! by the app (`app/p1anim.rs`) and written by `litor_video`.
//!
//! Two clicks to a GIF: this tab, then Render GIF in its footer. Everything
//! between has a default that works — six seconds round at fifteen frames a
//! second, 720 wide — and the slider under Preview shows any frame in the
//! viewport before a single one is rendered.

use std::path::{Path, PathBuf};

use egui::{RichText, Ui};
use litor_photo::animation::{self, Animation, Arrival, Format, GifWidth, Kind};
use litor_photo::{AspectRatio, Backdrop, ExportSize};
use ultima_egui::icons as lucide;

use super::{Docks, PanelAction, field_row, folder_field, short_path, sub};
use crate::i18n::{plural, t, tf};
use crate::theme;
use crate::ui::kit::{self, Tip};

/// Past this a GIF is warned about: most places it is posted to refuse it
/// or slow to a crawl.
pub const LARGE_GIF: u64 = 50_000_000;

/// The sizes PNG frames are offered at.
const FRAME_SIZES: [ExportSize; 4] = [ExportSize::Hd720, ExportSize::Hd1080, ExportSize::Qhd1440, ExportSize::Uhd4K];

/// What the Animation tab asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AnimAction {
    Render,
    Cancel,
    /// Show the last thing rendered in its folder.
    OpenFolder,
}

/// The preview, and what the app says about the render.
#[derive(Debug, Clone, Default)]
pub struct AnimDraft {
    /// The frame the viewport shows, counted in the schedule.
    pub frame: usize,
    /// Playing: when it started, and the frame period it started from.
    pub playing: Option<(f64, u64)>,
    /// Filled in by the app each frame.
    pub info: AnimInfo,
}

/// What the app knows that the tab cannot see.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct AnimInfo {
    /// The model's steps that have parts on the stage.
    pub stages: usize,
    /// The render under way.
    pub running: Option<AnimProgress>,
    /// The last render that finished.
    pub last: Option<AnimDone>,
}

/// A render under way.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimProgress {
    /// What the worker said it is doing, in English.
    pub stage: &'static str,
    /// Frames drawn, of how many; 0 of 0 before the first.
    pub done: usize,
    pub total: usize,
    /// Seconds still to go, once there is enough to go on.
    pub eta: Option<f32>,
}

/// A finished render.
#[derive(Debug, Clone, PartialEq)]
pub struct AnimDone {
    /// The GIF, or the folder of frames.
    pub path: PathBuf,
    pub bytes: u64,
    pub files: u32,
    /// How long it took, in seconds.
    pub seconds: f32,
}

/// The frame the preview shows, while the tab is up: `None` when there is
/// nothing to show (a build without steps), and the viewport shows the shot.
pub fn anim_preview_frame(anim: &Animation, draft: &AnimDraft) -> Option<animation::Frame> {
    let frames = anim.schedule(draft.info.stages);
    let last = frames.len().checked_sub(1)?;
    frames.get(draft.frame.min(last)).copied()
}

/// Where a render of the shot named `shot` goes: a GIF into `dir`; PNG
/// frames into a folder of their own inside it, named as the GIF would be.
pub fn anim_path(
    dir: &Path,
    template: &str,
    project: &str,
    shot: &str,
    index: usize,
    date: &str,
    anim: &Animation,
    aspect: AspectRatio,
) -> PathBuf {
    let (width, height) = anim.resolution(aspect);
    let project = if project.is_empty() { "litor" } else { project };
    // English in the file name whatever the interface: a file outlives the
    // language it was made in.
    let what = match anim.kind {
        Kind::Turntable => "turntable",
        Kind::BuildUp => "build",
    };
    let shot = format!("{shot} {what}");
    let parts = litor_photo::batch::NameParts { project, shot: &shot, index, width, height, date, preset: "" };
    match anim.format {
        Format::Gif => dir.join(litor_photo::batch::file_name(template, &parts, "gif")),
        Format::PngFrames => {
            let name = litor_photo::batch::file_name(template, &parts, "png");
            let stem = name.trim_end_matches(".png").to_owned();
            dir.join(stem).join(name)
        }
    }
}

/// How many frames, how long, and roughly how many bytes.
pub fn estimate(anim: &Animation, stages: usize, aspect: AspectRatio) -> (usize, f32, u64) {
    let frames = anim.schedule(stages);
    let periods = animation::periods(&frames);
    let (w, h) = anim.resolution(aspect);
    let format = match anim.format {
        Format::Gif => litor_video::Format::Gif,
        Format::PngFrames => litor_video::Format::PngSequence,
    };
    let bytes = litor_video::estimate_bytes(format, w, h, frames.len() as u64, periods, anim.still_camera());
    (frames.len(), periods as f32 / anim.fps() as f32, bytes)
}

/// Seconds, as a person says them: `0.8 s`, `12 s`, `3 min 5 s`.
pub fn seconds_label(seconds: f32) -> String {
    if seconds < 10.0 {
        format!("{:.1} s", seconds.max(0.0)).replace(".0 ", " ")
    } else if seconds < 60.0 {
        format!("{:.0} s", seconds)
    } else {
        let whole = seconds.round() as u32;
        format!("{} min {} s", whole / 60, whole % 60).replace(" 0 s", "")
    }
}

pub(super) fn tab(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction, current: Option<usize>) {
    let aspect = d.scene.aspect;
    let transparent = d.scene.backdrop == Backdrop::Transparent;
    let stages = d.draft.anim.info.stages;
    let anim = &mut d.settings.animation;
    ui.add_space(theme::space::MD);
    field_row(ui, t("Moves"), |ui| {
        ui.push_id("litor.anim.kind", |ui| theme::segmented(ui, &mut anim.kind, &Kind::ALL, |k| t(k.label())));
    });
    ui.add_space(theme::space::XS);
    match anim.kind {
        Kind::Turntable => {
            field_row(ui, t("Length"), |ui| {
                ui.add(kit::Slider::new(&mut anim.seconds, animation::SECONDS).step_by(0.5).suffix(" s"))
                    .tip(t("How long the camera takes to go once round"));
            });
        }
        Kind::BuildUp => {
            field_row(ui, t("Per step"), |ui| {
                ui.add(kit::Slider::new(&mut anim.frames_per_step, animation::FRAMES_PER_STEP))
                    .tip(t("Frames each step stays on screen"));
            });
            field_row(ui, t("New parts"), |ui| {
                ui.push_id("litor.anim.arrival", |ui| theme::segmented(ui, &mut anim.arrival, &Arrival::ALL, |a| t(a.label())));
            });
            field_row(ui, t("Hold at end"), |ui| {
                ui.add(kit::Slider::new(&mut anim.hold_seconds, animation::HOLD).step_by(0.5).suffix(" s"))
                    .tip(t("How long the finished model stays before the loop starts again"));
            });
            if stages == 0 {
                crate::ui::inspector::quiet(ui, t("No steps with parts yet: Generate steps… in BUILD makes them."));
            } else {
                crate::ui::inspector::quiet(
                    ui,
                    &tf("{steps}, in the model's order", &[("steps", &plural(stages, "{n} step", "{n} steps"))]),
                );
            }
        }
    }
    field_row(ui, t("Frame rate"), |ui| {
        ui.add(kit::Slider::new(&mut anim.fps, animation::FPS).suffix(" fps")).tip(t("Frames a second"));
    });
    ui.add_space(theme::space::XS);
    field_row(ui, t("Format"), |ui| {
        ui.push_id("litor.anim.format", |ui| theme::segmented(ui, &mut anim.format, &Format::ALL, |f| t(f.label())));
    });
    ui.add_space(theme::space::XS);
    match anim.format {
        Format::Gif => field_row(ui, t("Width"), |ui| {
            ui.push_id("litor.anim.width", |ui| theme::segmented(ui, &mut anim.gif_width, &GifWidth::ALL, GifWidth::label));
        }),
        Format::PngFrames => field_row(ui, t("Size"), |ui| {
            ui.push_id("litor.anim.size", |ui| theme::segmented(ui, &mut anim.frames_size, &FRAME_SIZES, |s| t(s.label())));
        }),
    }
    if transparent && anim.format == Format::Gif {
        crate::ui::inspector::quiet(ui, t("Transparent: a GIF keeps hard edges; PNG frames keep soft ones."));
    }

    // -- preview -------------------------------------------------------------
    let anim = *anim;
    let frames = anim.schedule(stages);
    sub(ui, t("Preview"));
    let draft = &mut d.draft.anim;
    let last = frames.len().saturating_sub(1);
    if let Some((started, from)) = draft.playing {
        let now = ui.input(|i| i.time);
        let period = from + ((now - started).max(0.0) * f64::from(anim.fps())) as u64;
        draft.frame = animation::frame_at(&frames, period);
        ui.ctx().request_repaint();
    }
    draft.frame = draft.frame.min(last);
    ui.horizontal(|ui| {
        let playing = draft.playing.is_some();
        let (glyph, label) = if playing { (lucide::PAUSE, t("Pause")) } else { (lucide::PLAY, t("Play")) };
        if crate::ui::inspector::icon_action(ui, glyph, label, !frames.is_empty()).clicked() {
            draft.playing = if playing {
                None
            } else {
                Some((ui.input(|i| i.time), animation::start_of(&frames, draft.frame)))
            };
        }
        ui.spacing_mut().slider_width = (ui.available_width() - theme::space::SM).max(60.0);
        let slider = ui.add_enabled(!frames.is_empty(), kit::Slider::new(&mut draft.frame, 0..=last).show_value(false));
        crate::ui::name(&slider, t("Animation frame"));
        if slider.changed() || slider.dragged() {
            draft.playing = None;
        }
    });
    let length = animation::periods(&frames) as f32 / anim.fps() as f32;
    let at = animation::start_of(&frames, draft.frame) as f32 / anim.fps() as f32;
    crate::ui::inspector::quiet(
        ui,
        &tf(
            "Frame {n} of {total} · {at} of {length}",
            &[("n", &(draft.frame + 1).min(frames.len())), ("total", &frames.len()), ("at", &seconds_label(at)), ("length", &seconds_label(length))],
        ),
    );

    // -- what will be written --------------------------------------------------
    sub(ui, t("Result"));
    let (shot, index) = match current {
        Some(i) => (d.shots[i].name.as_str(), i + 1),
        None => ("photo", 1),
    };
    let dir = d.settings.resolved_directory();
    let path = anim_path(&dir, &d.settings.filename_template, &d.draft.info.project, shot, index, &d.draft.info.date, &anim, aspect);
    let (count, _, bytes) = estimate(&anim, stages, aspect);
    let (w, h) = anim.resolution(aspect);
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let what = match anim.format {
        Format::Gif => name,
        Format::PngFrames => tf("{name} and on", &[("name", &name)]),
    };
    crate::ui::inspector::quiet(
        ui,
        &tf(
            "{name} · {w} × {h} · {frames} · about {size}",
            &[
                ("name", &what),
                ("w", &w),
                ("h", &h),
                ("frames", &plural(count, "{n} frame", "{n} frames")),
                ("size", &super::bytes_label(bytes)),
            ],
        ),
    );
    if anim.format == Format::Gif && bytes > LARGE_GIF {
        ui.add(
            egui::Label::new(
                RichText::new(t("Large for a GIF — a narrower width, a lower frame rate or fewer seconds will make it smaller."))
                    .size(theme::text::LABEL)
                    .color(theme::warn()),
            )
            .wrap(),
        );
    }
    let folder = short_path(&dir);
    field_row(ui, t("Folder"), |ui| {
        if folder_field(ui, &folder).tip(t("Where photographs are saved")).clicked() {
            action.pick_folder = true;
        }
    });
    if let Some(done) = &d.draft.anim.info.last {
        ui.add_space(theme::space::SM);
        let name = done.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let line = if done.files > 1 {
            tf(
                "Saved {files} in {name} · {size} · {time}",
                &[
                    ("files", &plural(done.files as usize, "{n} frame", "{n} frames")),
                    ("name", &name),
                    ("size", &super::bytes_label(done.bytes)),
                    ("time", &seconds_label(done.seconds)),
                ],
            )
        } else {
            tf(
                "Saved {name} · {size} · {time}",
                &[("name", &name), ("size", &super::bytes_label(done.bytes)), ("time", &seconds_label(done.seconds))],
            )
        };
        crate::ui::inspector::quiet(ui, &line);
        if kit::small_button(ui, t("Open folder")).tip(t("Show what was rendered in its folder")).clicked() {
            action.animation = Some(AnimAction::OpenFolder);
        }
    }
}

/// The footer while nothing renders: the one button.
pub(super) fn footer(ui: &mut Ui, d: &mut Docks<'_>, action: &mut PanelAction) {
    let anim = d.settings.animation;
    let frames = anim.schedule(d.draft.anim.info.stages).len();
    let label = match anim.format {
        Format::Gif => t("Render GIF"),
        Format::PngFrames => t("Render frames"),
    };
    egui::Sides::new().show(
        ui,
        |ui| {
            let (count, length, _) = estimate(&anim, d.draft.anim.info.stages, d.scene.aspect);
            ui.label(
                RichText::new(tf("{frames} · {length}", &[("frames", &plural(count, "{n} frame", "{n} frames")), ("length", &seconds_label(length))]))
                    .size(theme::text::LABEL)
                    .color(theme::ink_muted()),
            );
        },
        |ui| {
            if ui
                .add(
                    ultima_egui::Button::new(label)
                        .primary()
                        .size(ultima_egui::Size::Sm)
                        .leading_icon(lucide::FILM)
                        .enabled(frames > 0),
                )
                .tip(t("Render the animation into the photo folder"))
                .disabled_tip(t("No steps with parts yet: Generate steps… in BUILD makes them."))
                .clicked()
            {
                action.animation = Some(AnimAction::Render);
            }
        },
    );
}

/// The footer while an animation renders: which frame, how long to go, and
/// the way out. True when Cancel was pressed.
pub(super) fn running_row(ui: &mut Ui, progress: &AnimProgress) -> bool {
    let line = match (progress.total, progress.eta) {
        (0, _) => tf("Animation · {stage}", &[("stage", &t(progress.stage))]),
        (total, Some(eta)) => tf(
            "Frame {n} of {total} · about {eta} left",
            &[("n", &(progress.done + 1).min(total)), ("total", &total), ("eta", &seconds_label(eta))],
        ),
        (total, None) => tf("Frame {n} of {total}", &[("n", &(progress.done + 1).min(total)), ("total", &total)]),
    };
    ui.add(egui::Label::new(RichText::new(line).size(theme::text::LABEL).color(theme::ink_muted())).truncate());
    let mut cancel = false;
    egui::Sides::new().show(
        ui,
        |ui| {
            let width = (ui.available_width() - 96.0).max(60.0);
            match progress.total {
                0 => ui.add(ultima_egui::Progress::indeterminate().width(width)),
                total => ui.add(ultima_egui::Progress::new(progress.done as f32 / total as f32).width(width)),
            };
        },
        |ui| {
            cancel = ui
                .add(ultima_egui::Button::new(t("Cancel")).secondary().size(ultima_egui::Size::Sm))
                .tip(t("Stop the render; nothing is saved"))
                .clicked();
        },
    );
    cancel
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_gif_and_a_sequence_go_where_they_say() {
        let anim = Animation::default();
        let dir = Path::new("/pictures");
        let gif = anim_path(dir, "{project}_{shot}_{w}x{h}", "Voltron", "Hero", 1, "20261201", &anim, AspectRatio::Landscape169);
        assert_eq!(gif, Path::new("/pictures/Voltron_Hero turntable_720x404.gif"));
        let frames = Animation { kind: Kind::BuildUp, format: Format::PngFrames, ..anim };
        let png = anim_path(dir, "{project}_{shot}_{w}x{h}", "", "Hero", 1, "20261201", &frames, AspectRatio::Landscape169);
        assert_eq!(png, Path::new("/pictures/litor_Hero build_1920x1080/litor_Hero build_1920x1080.png"));
    }

    #[test]
    fn seconds_read_as_people_say_them() {
        assert_eq!(seconds_label(0.8), "0.8 s");
        assert_eq!(seconds_label(6.0), "6 s");
        assert_eq!(seconds_label(42.4), "42 s");
        assert_eq!(seconds_label(185.0), "3 min 5 s");
        assert_eq!(seconds_label(120.0), "2 min");
    }

    #[test]
    fn the_preview_shows_a_frame_only_when_there_is_one() {
        let mut draft = AnimDraft::default();
        let build = Animation { kind: Kind::BuildUp, ..Animation::default() };
        assert_eq!(anim_preview_frame(&build, &draft), None, "no steps, nothing to preview");
        draft.info.stages = 4;
        draft.frame = 99;
        assert_eq!(anim_preview_frame(&build, &draft).map(|f| f.stages), Some(4), "past the end is the last frame");
        let turn = Animation::default();
        draft.frame = 0;
        assert_eq!(anim_preview_frame(&turn, &draft).map(|f| f.turn), Some(0.0), "the first frame is the shot itself");
    }

    #[test]
    fn the_default_gif_is_well_under_the_warning() {
        let (frames, seconds, bytes) = estimate(&Animation::default(), 0, AspectRatio::Landscape169);
        assert_eq!((frames, seconds), (90, 6.0));
        assert!(bytes < LARGE_GIF, "{bytes}");
        let big = Animation { gif_width: GifWidth::W1080, fps: 30, seconds: 20.0, ..Animation::default() };
        assert!(estimate(&big, 0, AspectRatio::Landscape169).2 > LARGE_GIF);
    }
}
