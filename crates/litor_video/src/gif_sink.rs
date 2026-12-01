//! An animated GIF, a frame at a time.
//!
//! **One palette for the whole file.** A palette made per frame shifts as
//! the picture does, and a sweep that is the same grey in every frame comes
//! out a slightly different grey in each — a shimmer the eye finds at once.
//! So the palette is trained once (NeuQuant, from `color_quant`), on the
//! pictures the caller hints with or else on the first frame, and every
//! frame is mapped onto it.
//!
//! **Only what changed.** Index 255 is kept out of the palette as the
//! transparent colour. On an opaque film each frame after the first is cut
//! to the box around what changed, and inside it what did not change is
//! written as that colour, which LZW packs to almost nothing; a build that
//! grows a step at a time under a still camera comes out a fraction of the
//! size of one written whole. A frame identical to the one before is not
//! written at all: the one before is held for longer.
//!
//! **Transparency** is the GIF's own: a pixel under half covered is see-
//! through, anything else is solid, so an edge is hard where a PNG's is
//! soft. Each frame is then written whole and cleared after, since what was
//! see-through in one frame may be covered in the next.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use color_quant::NeuQuant;

use crate::{FrameSink, Spec, Written, beside, delay_cs};

/// The palette index that is never a colour: see-through, or unchanged.
const CLEAR: u8 = 255;
/// Colours in the palette proper.
const COLOURS: usize = 255;
/// NeuQuant's sampling: 1 looks at every pixel, 30 at one in thirty. Ten is
/// its own suggestion for a good palette at a fair speed.
const SAMPLING: i32 = 10;
/// At most this many pixels of hints are kept to train on.
const HINT_PIXELS: usize = 2_000_000;

/// A palette and a quick way onto it.
struct Palette {
    quant: NeuQuant,
    /// The palette as the file has it: 256 RGB triples, the last unused.
    rgb: Vec<u8>,
    /// Index by colour, 6 bits a channel, filled as colours are met.
    cache: Vec<u8>,
    /// Which cache entries are filled.
    known: Vec<bool>,
}

impl Palette {
    fn train(pixels: &[u8]) -> Self {
        let quant = NeuQuant::new(SAMPLING, COLOURS, pixels);
        let mut rgb = quant.color_map_rgb();
        rgb.resize(256 * 3, 0);
        Self { quant, rgb, cache: vec![0; 1 << 18], known: vec![false; 1 << 18] }
    }

    fn index(&mut self, r: u8, g: u8, b: u8) -> u8 {
        let key = (usize::from(r >> 2) << 12) | (usize::from(g >> 2) << 6) | usize::from(b >> 2);
        if !self.known[key] {
            // The middle of the bucket, so the answer does not depend on
            // which colour in it happened to be met first.
            let centre = |c: u8| (c & !3) | 2;
            let found = self.quant.index_of(&[centre(r), centre(g), centre(b), 255]);
            self.cache[key] = found.min(COLOURS - 1) as u8;
            self.known[key] = true;
        }
        self.cache[key]
    }
}

/// A frame waiting to learn how long it stays: until the next different one.
struct Pending {
    frame: gif::Frame<'static>,
    periods: u32,
}

/// An animated GIF being written. See the module notes.
pub struct GifSink {
    spec: Spec,
    path: PathBuf,
    temp: PathBuf,
    file: Option<BufWriter<File>>,
    encoder: Option<gif::Encoder<BufWriter<File>>>,
    /// Opaque pixels from the hints, to train the palette on.
    hints: Vec<u8>,
    palette: Option<Palette>,
    /// The picture as it stands after the last frame written, as indices.
    canvas: Option<Vec<u8>>,
    pending: Option<Pending>,
    /// Periods written so far.
    at: u64,
    finished: bool,
}

impl GifSink {
    /// Start a GIF that will end up at `path`. The file it writes meanwhile
    /// sits beside it, hidden.
    pub fn create(path: &Path, spec: Spec) -> Result<Self, String> {
        if spec.width > u32::from(u16::MAX) || spec.height > u32::from(u16::MAX) {
            return Err(format!("a GIF is at most 65535 pixels a side, not {} × {}", spec.width, spec.height));
        }
        let temp = beside(path, "partial");
        let file = File::create(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
        Ok(Self {
            spec,
            path: path.to_path_buf(),
            temp,
            file: Some(BufWriter::new(file)),
            encoder: None,
            hints: Vec::new(),
            palette: None,
            canvas: None,
            pending: None,
            at: 0,
            finished: false,
        })
    }

    /// The opaque pixels of `rgba`, solid, onto `into`, up to `room` of them.
    fn opaque(rgba: &[u8], into: &mut Vec<u8>, room: usize) {
        let pixels = rgba.len() / 4;
        let stride = pixels.div_ceil(room.max(1)).max(1);
        for p in (0..pixels).step_by(stride) {
            let px = &rgba[p * 4..p * 4 + 4];
            if px[3] >= 128 {
                into.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
    }

    fn palette(&mut self, first: &[u8]) -> &mut Palette {
        if self.palette.is_none() {
            let mut train = std::mem::take(&mut self.hints);
            if train.is_empty() {
                Self::opaque(first, &mut train, HINT_PIXELS);
            }
            // NeuQuant wants something to learn from; a wholly clear film
            // has nothing, and any one colour will do.
            while train.len() < 4 * 64 {
                train.extend_from_slice(&[0, 0, 0, 255]);
            }
            self.palette = Some(Palette::train(&train));
        }
        self.palette.as_mut().expect("just made")
    }

    fn encoder(&mut self) -> Result<&mut gif::Encoder<BufWriter<File>>, String> {
        if self.encoder.is_none() {
            let file = self.file.take().ok_or("the file is gone")?;
            let rgb = self.palette.as_ref().map(|p| p.rgb.clone()).unwrap_or_default();
            let mut encoder =
                gif::Encoder::new(file, self.spec.width as u16, self.spec.height as u16, &rgb).map_err(|e| e.to_string())?;
            encoder.set_repeat(gif::Repeat::Infinite).map_err(|e| e.to_string())?;
            self.encoder = Some(encoder);
        }
        Ok(self.encoder.as_mut().expect("just made"))
    }

    /// Write the pending frame, now that how long it stays is known.
    fn flush(&mut self) -> Result<(), String> {
        let Some(Pending { mut frame, periods }) = self.pending.take() else { return Ok(()) };
        frame.delay = delay_cs(self.spec.fps, self.at, periods);
        self.at += u64::from(periods);
        self.encoder()?.write_frame(&frame).map_err(|e| e.to_string())
    }
}

impl FrameSink for GifSink {
    fn wants_hints(&self) -> bool {
        self.palette.is_none()
    }

    fn hint(&mut self, rgba: &[u8]) {
        if self.palette.is_some() {
            return;
        }
        let room = HINT_PIXELS.saturating_sub(self.hints.len() / 4);
        Self::opaque(rgba, &mut self.hints, room.min(rgba.len() / 4));
    }

    fn push(&mut self, rgba: &[u8], periods: u32) -> Result<(), String> {
        let periods = periods.max(1);
        let (w, h) = (self.spec.width as usize, self.spec.height as usize);
        if rgba.len() != w * h * 4 {
            return Err(format!("a frame of {} bytes, not {} × {} × 4", rgba.len(), w, h));
        }
        let transparent = self.spec.transparent;
        let palette = self.palette(rgba);
        let indices: Vec<u8> = rgba
            .chunks_exact(4)
            .map(|px| if transparent && px[3] < 128 { CLEAR } else { palette.index(px[0], px[1], px[2]) })
            .collect();

        if self.canvas.as_ref() == Some(&indices) {
            // The same picture again: the one before stays up longer.
            if let Some(pending) = &mut self.pending {
                pending.periods += periods;
            }
            return Ok(());
        }

        let frame = match (&self.canvas, transparent) {
            // Only what changed, inside the box around it.
            (Some(before), false) => {
                let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
                for y in 0..h {
                    let row = y * w;
                    for x in 0..w {
                        if before[row + x] != indices[row + x] {
                            x0 = x0.min(x);
                            x1 = x1.max(x);
                            y0 = y0.min(y);
                            y1 = y1.max(y);
                        }
                    }
                }
                let (bw, bh) = (x1 + 1 - x0, y1 + 1 - y0);
                let mut buffer = Vec::with_capacity(bw * bh);
                for y in y0..=y1 {
                    let row = y * w;
                    for x in x0..=x1 {
                        let now = indices[row + x];
                        buffer.push(if before[row + x] == now { CLEAR } else { now });
                    }
                }
                gif::Frame {
                    left: x0 as u16,
                    top: y0 as u16,
                    width: bw as u16,
                    height: bh as u16,
                    buffer: buffer.into(),
                    transparent: Some(CLEAR),
                    dispose: gif::DisposalMethod::Keep,
                    ..gif::Frame::default()
                }
            }
            // The first frame, or any frame of a see-through film: whole.
            _ => gif::Frame {
                width: w as u16,
                height: h as u16,
                buffer: indices.clone().into(),
                transparent: Some(CLEAR),
                dispose: if transparent { gif::DisposalMethod::Background } else { gif::DisposalMethod::Keep },
                ..gif::Frame::default()
            },
        };
        self.flush()?;
        self.pending = Some(Pending { frame, periods });
        self.canvas = Some(indices);
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<Written, String> {
        if self.pending.is_none() {
            return Err("no frames were written".into());
        }
        self.flush()?;
        let encoder = self.encoder.take().ok_or("no frames were written")?;
        let mut writer = encoder.into_inner().map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
        let file = writer.into_inner().map_err(|e| e.to_string())?;
        file.sync_all().map_err(|e| e.to_string())?;
        drop(file);
        std::fs::rename(&self.temp, &self.path).map_err(|e| format!("{}: {e}", self.path.display()))?;
        self.finished = true;
        let bytes = std::fs::metadata(&self.path).map_or(0, |m| m.len());
        Ok(Written { path: self.path.clone(), files: 1, periods: self.at, bytes })
    }
}

impl Drop for GifSink {
    /// Never finished: what was written goes.
    fn drop(&mut self) {
        if !self.finished {
            self.encoder = None;
            self.file = None;
            let _ = std::fs::remove_file(&self.temp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, create};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-video-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    /// A sweep, with a coloured square that moves `step` pixels right.
    fn picture(w: u32, h: u32, step: u32, clear: bool) -> Vec<u8> {
        let mut px = Vec::with_capacity((w * h * 4) as usize);
        for y in 0..h {
            for x in 0..w {
                let inside = (10 + step..30 + step).contains(&x) && (10..30).contains(&y);
                if inside {
                    px.extend_from_slice(&[200, 30, 30, 255]);
                } else if clear {
                    px.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    let g = 180 + (y * 60 / h) as u8;
                    px.extend_from_slice(&[g, g, g, 255]);
                }
            }
        }
        px
    }

    struct Decoded {
        delays: Vec<u16>,
        repeat: gif::Repeat,
        rects: Vec<(u16, u16, u16, u16)>,
        /// Each frame composited, as RGBA.
        pictures: Vec<Vec<u8>>,
    }

    fn decode(path: &Path) -> Decoded {
        let mut options = gif::DecodeOptions::new();
        options.set_color_output(gif::ColorOutput::RGBA);
        let mut decoder = options.read_info(File::open(path).expect("opens")).expect("a GIF");
        let (w, h) = (decoder.width() as usize, decoder.height() as usize);
        let mut canvas = vec![0u8; w * h * 4];
        let (mut delays, mut rects, mut pictures) = (Vec::new(), Vec::new(), Vec::new());
        while let Some(frame) = decoder.read_next_frame().expect("a frame") {
            delays.push(frame.delay);
            rects.push((frame.left, frame.top, frame.width, frame.height));
            let mut next = canvas.clone();
            for y in 0..frame.height as usize {
                for x in 0..frame.width as usize {
                    let src = &frame.buffer[(y * frame.width as usize + x) * 4..][..4];
                    let at = ((frame.top as usize + y) * w + frame.left as usize + x) * 4;
                    if src[3] > 0 {
                        next[at..at + 4].copy_from_slice(src);
                    } else if frame.dispose == gif::DisposalMethod::Background {
                        next[at..at + 4].copy_from_slice(&[0, 0, 0, 0]);
                    }
                }
            }
            pictures.push(next.clone());
            canvas = if frame.dispose == gif::DisposalMethod::Background { vec![0u8; w * h * 4] } else { next };
        }
        Decoded { delays, repeat: decoder.repeat(), rects, pictures }
    }

    #[test]
    fn a_gif_loops_for_ever_and_keeps_time() {
        let dir = scratch("loop");
        let path = dir.join("film.gif");
        let spec = Spec { width: 64, height: 40, fps: 15, transparent: false };
        let mut sink = create(Format::Gif, &path, spec).expect("starts");
        assert!(sink.wants_hints());
        sink.hint(&picture(64, 40, 0, false));
        for step in 0..15 {
            sink.push(&picture(64, 40, step * 2, false), 1).expect("a frame");
        }
        assert!(!path.exists(), "nothing at the final name until it is finished");
        let written = sink.finish().expect("finishes");
        assert_eq!(written.path, path);
        assert_eq!(written.periods, 15);
        assert_eq!(written.bytes, std::fs::metadata(&path).unwrap().len());

        let decoded = decode(&path);
        assert_eq!(decoded.repeat, gif::Repeat::Infinite);
        assert_eq!(decoded.delays.len(), 15);
        assert_eq!(decoded.delays.iter().map(|d| u32::from(*d)).sum::<u32>(), 100, "{:?}", decoded.delays);
        // After the first, only the box around the moving square is written.
        assert_eq!(decoded.rects[0], (0, 0, 64, 40));
        assert!(decoded.rects[1..].iter().all(|r| r.2 < 64 && r.3 <= 20), "{:?}", decoded.rects);
        // And what is seen is what was given, to within a palette's error.
        let last = &decoded.pictures[14];
        let want = picture(64, 40, 28, false);
        let worst = last.iter().zip(&want).map(|(a, b)| a.abs_diff(*b)).max().unwrap();
        assert!(worst <= 24, "off by {worst}");
        let leftover: Vec<_> = std::fs::read_dir(&dir).unwrap().filter_map(Result::ok).map(|e| e.file_name()).collect();
        assert_eq!(leftover.len(), 1, "only the GIF: {leftover:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_held_frame_is_one_frame_that_stays_longer() {
        let dir = scratch("hold");
        let path = dir.join("held.gif");
        let spec = Spec { width: 48, height: 32, fps: 10, transparent: false };
        let mut sink = create(Format::Gif, &path, spec).expect("starts");
        sink.push(&picture(48, 32, 0, false), 2).unwrap();
        sink.push(&picture(48, 32, 0, false), 1).unwrap();
        sink.push(&picture(48, 32, 4, false), 20).unwrap();
        sink.finish().expect("finishes");
        let decoded = decode(&path);
        assert_eq!(decoded.delays, vec![30, 200], "the repeat joined the first frame; the last is held two seconds");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_see_through_film_keeps_its_clear_colour() {
        let dir = scratch("clear");
        let path = dir.join("cutout.gif");
        let spec = Spec { width: 48, height: 32, fps: 12, transparent: true };
        let mut sink = create(Format::Gif, &path, spec).expect("starts");
        sink.push(&picture(48, 32, 0, true), 1).unwrap();
        sink.push(&picture(48, 32, 8, true), 1).unwrap();
        sink.finish().expect("finishes");
        let decoded = decode(&path);
        assert_eq!(decoded.pictures.len(), 2);
        let second = &decoded.pictures[1];
        let at = |x: usize, y: usize| &second[(y * 48 + x) * 4..][..4];
        assert_eq!(at(0, 0)[3], 0, "the background is see-through");
        assert_eq!(at(12, 15)[3], 0, "where the square was is cleared, not left behind");
        assert_eq!(at(20, 15)[3], 255, "the square is solid");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unfinished_gif_leaves_nothing_behind() {
        let dir = scratch("cancel");
        let path = dir.join("stopped.gif");
        let spec = Spec { width: 32, height: 32, fps: 15, transparent: false };
        let mut sink = create(Format::Gif, &path, spec).expect("starts");
        sink.push(&picture(32, 32, 0, false), 1).unwrap();
        sink.push(&picture(32, 32, 2, false), 1).unwrap();
        drop(sink);
        assert!(!path.exists(), "no final file");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0, "and no partial one either");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wrong_sized_frame_is_refused() {
        let dir = scratch("size");
        let spec = Spec { width: 32, height: 32, fps: 15, transparent: false };
        let mut sink = create(Format::Gif, &dir.join("x.gif"), spec).expect("starts");
        assert!(sink.push(&[0; 16], 1).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
