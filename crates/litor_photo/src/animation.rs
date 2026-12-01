//! A photograph that moves: the model built up step by step, or turned
//! round once.
//!
//! What is here is the description and the timetable — which frames there
//! are, what each shows and how long it stays — with no GPU and no file
//! format in sight. The app draws each frame (`app/p1anim.rs`) and
//! `litor_video` writes them out.
//!
//! **Time is counted in frame periods**, at the animation's frame rate. A
//! frame that holds — a step that simply appears, the finished model at the
//! end — is one picture lasting several periods, which a GIF writes once
//! with a long delay and a PNG sequence writes as several files.

use serde::{Deserialize, Serialize};

use crate::{AspectRatio, ExportSize};

/// What moves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Kind {
    /// The camera goes once round the model, at the shot's height and
    /// distance, and the loop closes on itself.
    #[default]
    Turntable,
    /// The model's own steps, one after another, under a still camera.
    BuildUp,
}

impl Kind {
    pub const ALL: [Self; 2] = [Self::Turntable, Self::BuildUp];

    pub fn label(self) -> &'static str {
        match self {
            Self::Turntable => "Turntable",
            Self::BuildUp => "Build up",
        }
    }
}

/// How a step's new parts arrive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Arrival {
    /// There, from one frame to the next.
    #[default]
    Appear,
    /// Lowered into place from a little above, slowing as they land.
    Drop,
}

impl Arrival {
    pub const ALL: [Self; 2] = [Self::Appear, Self::Drop];

    pub fn label(self) -> &'static str {
        match self {
            Self::Appear => "Appear",
            Self::Drop => "Drop in",
        }
    }
}

/// What the frames are written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Format {
    /// One looping file.
    #[default]
    Gif,
    /// Numbered PNGs in a folder, at a photograph's size.
    PngFrames,
}

impl Format {
    pub const ALL: [Self; 2] = [Self::Gif, Self::PngFrames];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gif => "GIF",
            Self::PngFrames => "PNG frames",
        }
    }
}

/// A GIF's width. GIFs are for the web and chat, where wider costs a lot of
/// bytes and buys little.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum GifWidth {
    W480,
    #[default]
    W720,
    W1080,
}

impl GifWidth {
    pub const ALL: [Self; 3] = [Self::W480, Self::W720, Self::W1080];

    pub fn pixels(self) -> u32 {
        match self {
            Self::W480 => 480,
            Self::W720 => 720,
            Self::W1080 => 1080,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::W480 => "480",
            Self::W720 => "720",
            Self::W1080 => "1080",
        }
    }
}

/// Frame rates offered: below ten a turn judders, above thirty a GIF is
/// all bytes and many viewers slow it down anyway.
pub const FPS: std::ops::RangeInclusive<u32> = 10..=30;
/// A turntable's length, in seconds.
pub const SECONDS: std::ops::RangeInclusive<f32> = 2.0..=20.0;
/// Frames a step lasts.
pub const FRAMES_PER_STEP: std::ops::RangeInclusive<u32> = 1..=15;
/// How long the finished model stays at the end of a build, in seconds.
pub const HOLD: std::ops::RangeInclusive<f32> = 0.0..=5.0;

/// An animation's settings. The camera, light, backdrop and look are the
/// shot's: these say only what moves, for how long and into what.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Animation {
    pub kind: Kind,
    /// A turntable's length.
    pub seconds: f32,
    pub fps: u32,
    /// How many frame periods each step of a build lasts.
    pub frames_per_step: u32,
    /// How long the finished build stays before the loop starts over.
    pub hold_seconds: f32,
    pub arrival: Arrival,
    pub format: Format,
    pub gif_width: GifWidth,
    /// A PNG sequence's size, as a photograph's.
    pub frames_size: ExportSize,
}

impl Default for Animation {
    /// A six-second turntable at fifteen frames a second, as a 720-wide GIF:
    /// a size that posts anywhere and renders in well under a minute.
    fn default() -> Self {
        Self {
            kind: Kind::Turntable,
            seconds: 6.0,
            fps: 15,
            frames_per_step: 3,
            hold_seconds: 2.0,
            arrival: Arrival::Appear,
            format: Format::Gif,
            gif_width: GifWidth::W720,
            frames_size: ExportSize::Hd1080,
        }
    }
}

impl Animation {
    /// The frame rate, within what is offered.
    pub fn fps(&self) -> u32 {
        self.fps.clamp(*FPS.start(), *FPS.end())
    }

    /// Pixel size of each frame, in the shot's frame shape.
    pub fn resolution(&self, aspect: AspectRatio) -> (u32, u32) {
        match self.format {
            Format::Gif => {
                let width = self.gif_width.pixels();
                let height = (width as f32 / aspect.ratio()).round() as u32;
                (width & !1, height.max(2) & !1)
            }
            Format::PngFrames => aspect.resolution(self.frames_size.height()),
        }
    }

    /// Every frame, in order, for a model built in `stages` steps that have
    /// parts. A turntable ignores `stages`; a build of none has no frames.
    pub fn schedule(&self, stages: usize) -> Vec<Frame> {
        let fps = self.fps() as f32;
        match self.kind {
            Kind::Turntable => {
                let seconds = self.seconds.clamp(*SECONDS.start(), *SECONDS.end());
                let n = ((seconds * fps).round() as usize).max(2);
                // Never the starting angle again at the end: the loop's first
                // frame follows its last, and a repeat would be a stutter.
                (0..n)
                    .map(|i| Frame { stages, arriving: None, turn: std::f32::consts::TAU * i as f32 / n as f32, periods: 1 })
                    .collect()
            }
            Kind::BuildUp => {
                let per = self.frames_per_step.clamp(*FRAMES_PER_STEP.start(), *FRAMES_PER_STEP.end());
                let mut frames = Vec::new();
                for stage in 0..stages {
                    match self.arrival {
                        Arrival::Appear => frames.push(Frame { stages: stage + 1, arriving: None, turn: 0.0, periods: per }),
                        Arrival::Drop => {
                            for f in 1..=per {
                                let lift = 1.0 - ease_out(f as f32 / per as f32);
                                frames.push(if lift <= 1e-4 {
                                    Frame { stages: stage + 1, arriving: None, turn: 0.0, periods: 1 }
                                } else {
                                    Frame { stages: stage, arriving: Some(lift), turn: 0.0, periods: 1 }
                                });
                            }
                        }
                    }
                }
                if let Some(last) = frames.last_mut() {
                    let hold = (self.hold_seconds.clamp(*HOLD.start(), *HOLD.end()) * fps).round() as u32;
                    last.periods += hold;
                }
                frames
            }
        }
    }

    /// How far above its place a dropping part starts, in LDU, for a
    /// subject of `radius`: a short fall, a few bricks at most.
    pub fn drop_height(radius: f32) -> f32 {
        (radius * 0.2).clamp(24.0, 96.0)
    }

    /// Whether the camera stands still for the whole film.
    pub fn still_camera(&self) -> bool {
        self.kind == Kind::BuildUp
    }
}

/// One picture of an animation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Frame {
    /// Steps shown finished: the first `stages` of them.
    pub stages: usize,
    /// The next step's parts on their way down: how much of the drop is
    /// still to go, 1 at the top and falling towards 0.
    pub arriving: Option<f32>,
    /// Radians the camera has gone round the target from where it started.
    pub turn: f32,
    /// Frame periods it stays on screen.
    pub periods: u32,
}

impl Frame {
    /// How a part of step `stage` (counted among the steps that have parts)
    /// is shown: `None` not yet, `Some(0.0)` in place, `Some(lift)` that far
    /// through its drop still to go.
    pub fn shows(&self, stage: usize) -> Option<f32> {
        if stage < self.stages {
            Some(0.0)
        } else if stage == self.stages {
            self.arriving
        } else {
            None
        }
    }
}

/// Fast, then settling: how a dropped part slows into place.
fn ease_out(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// Frame periods in all.
pub fn periods(frames: &[Frame]) -> u64 {
    frames.iter().map(|f| u64::from(f.periods)).sum()
}

/// The frame on screen `period` periods in, looping.
pub fn frame_at(frames: &[Frame], period: u64) -> usize {
    let total = periods(frames);
    if total == 0 {
        return 0;
    }
    let mut left = period % total;
    for (i, f) in frames.iter().enumerate() {
        if left < u64::from(f.periods) {
            return i;
        }
        left -= u64::from(f.periods);
    }
    frames.len() - 1
}

/// Periods before frame `index` starts.
pub fn start_of(frames: &[Frame], index: usize) -> u64 {
    periods(&frames[..index.min(frames.len())])
}

/// Each step index that has parts, numbered in build order from 0: the
/// steps a build-up shows, with the empty ones (a step that only says
/// something, or whose parts were all hidden) left out, since a frame that
/// adds nothing is a pause nobody asked for.
pub fn stages(step_indices: impl IntoIterator<Item = usize>) -> std::collections::BTreeMap<usize, usize> {
    let used: std::collections::BTreeSet<usize> = step_indices.into_iter().collect();
    used.into_iter().enumerate().map(|(stage, step)| (step, stage)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    #[test]
    fn the_default_is_a_six_second_turntable_gif_at_fifteen_frames() {
        let anim = Animation::default();
        assert_eq!((anim.kind, anim.format, anim.fps), (Kind::Turntable, Format::Gif, 15));
        let frames = anim.schedule(0);
        assert_eq!(frames.len(), 90);
        assert_eq!(periods(&frames), 90);
        assert_eq!(anim.resolution(AspectRatio::Landscape169), (720, 404));
    }

    #[test]
    fn a_turntable_goes_once_round_and_does_not_repeat_its_start() {
        let anim = Animation { seconds: 4.0, fps: 10, ..Animation::default() };
        let frames = anim.schedule(7);
        assert_eq!(frames.len(), 40);
        assert_eq!(frames[0].turn, 0.0);
        assert!((frames[10].turn - TAU / 4.0).abs() < 1e-5, "a quarter turn a quarter of the way");
        let step = TAU / 40.0;
        assert!(frames.windows(2).all(|w| (w[1].turn - w[0].turn - step).abs() < 1e-5), "evenly");
        assert!((TAU - frames[39].turn - step).abs() < 1e-5, "the last frame is one step short of the first again");
        assert!(frames.iter().all(|f| f.stages == 7 && f.arriving.is_none() && f.periods == 1), "the whole model throughout");
    }

    #[test]
    fn a_build_shows_one_more_step_each_time_and_holds_at_the_end() {
        let anim = Animation { kind: Kind::BuildUp, fps: 10, frames_per_step: 3, hold_seconds: 2.0, ..Animation::default() };
        let frames = anim.schedule(4);
        assert_eq!(frames.len(), 4, "appearing: one picture a step");
        assert_eq!(frames.iter().map(|f| f.stages).collect::<Vec<_>>(), vec![1, 2, 3, 4]);
        assert_eq!(frames.iter().map(|f| f.periods).collect::<Vec<_>>(), vec![3, 3, 3, 3 + 20]);
        // What each frame shows of a part from each step.
        assert_eq!(frames[0].shows(0), Some(0.0));
        assert_eq!(frames[0].shows(1), None);
        assert_eq!(frames[2].shows(2), Some(0.0));
        assert_eq!(frames[2].shows(3), None);
        assert!((0..4).all(|s| frames[3].shows(s) == Some(0.0)), "the last frame is the whole build");
        assert!(anim.schedule(0).is_empty(), "no steps, no film");
    }

    #[test]
    fn dropped_parts_fall_and_land_before_the_next_step() {
        let anim = Animation { kind: Kind::BuildUp, arrival: Arrival::Drop, frames_per_step: 4, hold_seconds: 0.0, ..Animation::default() };
        let frames = anim.schedule(2);
        assert_eq!(frames.len(), 8);
        let lifts: Vec<Option<f32>> = frames[..4].iter().map(|f| f.shows(0)).collect();
        let falling: Vec<f32> = lifts.iter().map(|l| l.expect("shown while falling")).collect();
        assert!(falling.windows(2).all(|w| w[1] < w[0]), "always lower: {falling:?}");
        assert!(falling[0] < 1.0, "already on its way in the first frame");
        assert_eq!(falling[3], 0.0, "in place at the end of its step");
        // Slowing as it lands: the first quarter covers more than the last.
        assert!(1.0 - falling[0] > falling[2] - falling[3]);
        assert_eq!(frames[3].shows(1), None, "the next step waits");
        assert_eq!(frames[4].shows(0), Some(0.0), "and the step before stays put");
    }

    #[test]
    fn the_frame_on_screen_follows_the_periods_and_loops() {
        let anim = Animation { kind: Kind::BuildUp, fps: 10, frames_per_step: 2, hold_seconds: 1.0, ..Animation::default() };
        let frames = anim.schedule(3); // 2, 2, 2 + 10 periods
        assert_eq!(periods(&frames), 16);
        assert_eq!(frame_at(&frames, 0), 0);
        assert_eq!(frame_at(&frames, 1), 0);
        assert_eq!(frame_at(&frames, 2), 1);
        assert_eq!(frame_at(&frames, 15), 2);
        assert_eq!(frame_at(&frames, 16), 0, "round again");
        assert_eq!(start_of(&frames, 2), 4);
    }

    #[test]
    fn empty_steps_are_not_a_pause() {
        let map = stages([4, 0, 4, 9, 0]);
        assert_eq!(map.len(), 3);
        assert_eq!((map[&0], map[&4], map[&9]), (0, 1, 2));
    }

    #[test]
    fn a_gif_is_its_width_in_the_shots_shape_and_frames_are_a_photos_size() {
        let mut anim = Animation { gif_width: GifWidth::W480, ..Animation::default() };
        assert_eq!(anim.resolution(AspectRatio::Square), (480, 480));
        assert_eq!(anim.resolution(AspectRatio::Portrait45), (480, 600));
        anim.format = Format::PngFrames;
        anim.frames_size = ExportSize::Hd1080;
        assert_eq!(anim.resolution(AspectRatio::Landscape169), (1920, 1080));
    }

    #[test]
    fn settings_survive_serialisation_and_an_old_file_reads() {
        let anim = Animation { kind: Kind::BuildUp, arrival: Arrival::Drop, fps: 24, ..Animation::default() };
        let json = serde_json::to_string(&anim).unwrap();
        assert_eq!(serde_json::from_str::<Animation>(&json).unwrap(), anim);
        let partial: Animation = serde_json::from_str(r#"{ "kind": "BuildUp" }"#).unwrap();
        assert_eq!(partial.fps, 15, "what is missing takes the default");
    }

    #[test]
    fn out_of_range_settings_are_brought_back_in() {
        let anim = Animation { fps: 120, seconds: 999.0, ..Animation::default() };
        assert_eq!(anim.fps(), 30);
        assert_eq!(anim.schedule(0).len(), 600, "20 s at 30 fps at most");
        assert!(Animation::drop_height(10_000.0) <= 96.0);
        assert!(Animation::drop_height(1.0) >= 24.0);
    }
}
