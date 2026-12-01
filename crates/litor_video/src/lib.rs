//! Moving pictures, from RGBA frames.
//!
//! The one seam between an animation and the file it ends up in. A
//! [`FrameSink`] is handed pictures in order — straight RGBA8, all one size —
//! each with how many frame periods it stays on screen at the file's frame
//! rate, and writes them as it goes. It knows nothing of models, rigs, steps
//! or the GPU; what is drawn is the caller's business.
//!
//! Two outputs today, both free of patents and of copyleft:
//!
//! - [`Format::Gif`]: one looping file, a palette of 255 colours made once
//!   for the whole file, and only what changed written after the first frame.
//! - [`Format::PngSequence`]: numbered lossless frames into a folder, for an
//!   editor to cut.
//!
//! What comes next goes beside them as another [`Format`] and another sink —
//! APNG (the `png` crate, already here), animated WebP, MP4 through the
//! operating system's own encoder (AVFoundation, Media Foundation) — without
//! the caller changing more than the format it asks for. H.264 is not
//! bundled: it carries patent fees an operating system's encoder does not.
//!
//! **Nothing half-written is ever left where the result goes.** A GIF is
//! written beside its final name and renamed into place by
//! [`FrameSink::finish`]; a sequence is written into a hidden folder and moved
//! in. A sink dropped without finishing — cancelled, or failed — removes what
//! it wrote.

use std::path::{Path, PathBuf};

mod gif_sink;
mod png_sequence;

pub use gif_sink::GifSink;
pub use png_sequence::{PngSequence, frame_name};

/// What a moving picture is written as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Format {
    /// An animated GIF: plays anywhere, loops for ever, 255 colours.
    Gif,
    /// One PNG per frame, numbered, in a folder.
    PngSequence,
}

impl Format {
    pub const ALL: [Self; 2] = [Self::Gif, Self::PngSequence];

    pub fn label(self) -> &'static str {
        match self {
            Self::Gif => "GIF",
            Self::PngSequence => "PNG frames",
        }
    }

    /// The extension of what is written, without the dot: the file's, or
    /// each frame's.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::PngSequence => "png",
        }
    }
}

/// The shape of what a sink is about to be handed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Spec {
    pub width: u32,
    pub height: u32,
    /// Frames a second. A frame's length is a whole number of these.
    pub fps: u32,
    /// Keep what is see-through see-through. A GIF has one transparent
    /// colour, so an edge is either in or out; a PNG keeps every level.
    pub transparent: bool,
}

impl Spec {
    /// Bytes in one RGBA frame.
    pub fn frame_bytes(&self) -> usize {
        self.width as usize * self.height as usize * 4
    }
}

/// What a sink wrote.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Written {
    /// The file, or the folder the frames went into.
    pub path: PathBuf,
    /// Files written: 1 for a GIF, one per frame for a sequence.
    pub files: u32,
    /// Frame periods covered, at the spec's rate.
    pub periods: u64,
    /// Bytes on disk, all files together.
    pub bytes: u64,
}

/// Where a moving picture goes, a frame at a time.
pub trait FrameSink: Send {
    /// Whether [`Self::hint`] is worth the caller's trouble — rendering a
    /// picture only so the sink can see its colours.
    fn wants_hints(&self) -> bool {
        false
    }

    /// Before the first frame: a picture with the colours to come, so a sink
    /// that picks its colours once picks them for the whole film rather
    /// than for its first frame. Any number, all before the first
    /// [`Self::push`]; ignored after.
    fn hint(&mut self, _rgba: &[u8]) {}

    /// The next picture, staying on screen for `periods` frame periods
    /// (at least one). `rgba` is `width × height × 4` bytes, straight alpha.
    fn push(&mut self, rgba: &[u8], periods: u32) -> Result<(), String>;

    /// Write out what is pending and put the result in place.
    fn finish(self: Box<Self>) -> Result<Written, String>;
}

/// A sink for `format` writing to `path`: the file for a GIF; for a
/// sequence, the first frame's would-be name, whose folder the frames go
/// into and whose stem they are numbered after.
pub fn create(format: Format, path: &Path, spec: Spec) -> Result<Box<dyn FrameSink>, String> {
    if spec.width == 0 || spec.height == 0 || spec.fps == 0 {
        return Err(format!("nothing to write: {} × {} at {} fps", spec.width, spec.height, spec.fps));
    }
    Ok(match format {
        Format::Gif => Box::new(GifSink::create(path, spec)?),
        Format::PngSequence => Box::new(PngSequence::create(path, spec)?),
    })
}

/// How long, in hundredths of a second, each of a run of frames lasts in a
/// GIF, so the whole keeps time with the frame rate: a frame period at 15 fps
/// is six and two-thirds hundredths, which no one delay can say, so they go 7, 7, 6.
///
/// `at` is how many periods have already been written; `periods` this one's.
pub fn delay_cs(fps: u32, at: u64, periods: u32) -> u16 {
    let fps = u64::from(fps.max(1));
    let cs = |p: u64| (p * 100 + fps / 2) / fps;
    let delay = cs(at + u64::from(periods)) - cs(at);
    delay.clamp(1, u64::from(u16::MAX)) as u16
}

/// Roughly how many bytes `format` will come to for `images` distinct
/// pictures shown over `periods` frame periods, at `width × height`.
///
/// `still` says the camera does not move, so a GIF writes only what changed
/// between frames — a build growing — rather than every pixel again, as a
/// turntable has to. A guess, for warning before a long render, not a promise.
pub fn estimate_bytes(format: Format, width: u32, height: u32, images: u64, periods: u64, still: bool) -> u64 {
    let pixels = width as f64 * height as f64;
    let bytes = match format {
        // Measured on the sample on the white sweep, 720 wide: a turntable's
        // frames came to 0.12 bytes a pixel, a build's steps after the first
        // to under a hundredth of a frame each. Rounded up, since this is
        // what a warning is given on.
        Format::Gif => {
            let full = pixels * 0.15;
            if still { full + full * 0.01 * images.saturating_sub(1) as f64 } else { full * images as f64 }
        }
        // Lossless RGB on the sweep, measured the same way: about a third of
        // a byte a pixel. A held frame is copied, not shared.
        Format::PngSequence => pixels * 0.35 * periods as f64,
    };
    bytes as u64
}

/// A temporary path beside `path`, hidden, that a rename can put in place.
pub(crate) fn beside(path: &Path, suffix: &str) -> PathBuf {
    let name = path.file_name().map_or_else(|| "litor".into(), |n| n.to_string_lossy().into_owned());
    path.with_file_name(format!(".{name}.{suffix}-{}", std::process::id()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn delays_keep_time_with_the_frame_rate() {
        // 15 fps: six and two-thirds hundredths a frame, so fifteen frames make a second.
        let mut at = 0;
        let mut total = 0u32;
        let mut seen = Vec::new();
        for _ in 0..15 {
            let d = delay_cs(15, at, 1);
            seen.push(d);
            total += u32::from(d);
            at += 1;
        }
        assert_eq!(total, 100, "{seen:?}");
        assert!(seen.iter().all(|d| *d == 6 || *d == 7), "{seen:?}");
        // 10 fps is exactly ten hundredths; a held frame is several periods.
        assert_eq!(delay_cs(10, 0, 1), 10);
        assert_eq!(delay_cs(10, 4, 30), 300);
        assert_eq!(delay_cs(30, 0, 1), 3);
    }

    #[test]
    fn a_still_camera_is_estimated_smaller_than_a_moving_one() {
        let moving = estimate_bytes(Format::Gif, 720, 404, 90, 90, false);
        let still = estimate_bytes(Format::Gif, 720, 404, 90, 90, true);
        assert!(still * 3 < moving, "{still} vs {moving}");
        let png = estimate_bytes(Format::PngSequence, 720, 404, 90, 120, true);
        assert!(png > estimate_bytes(Format::PngSequence, 720, 404, 90, 90, true), "held frames are copies");
    }

    #[test]
    fn nothing_to_write_is_refused() {
        let dir = std::env::temp_dir();
        let spec = Spec { width: 0, height: 10, fps: 15, transparent: false };
        assert!(create(Format::Gif, &dir.join("x.gif"), spec).is_err());
    }
}
