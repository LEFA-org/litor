//! Numbered PNG frames in a folder: `Hero_0001.png`, `Hero_0002.png`, …
//!
//! What a video editor takes in, lossless and with every level of alpha.
//! A sequence has no notion of time, so a picture that stays for three
//! periods is written as three files — an editor counts files, not delays.
//!
//! The frames are written into a hidden folder beside where they go and moved
//! in only when the last is written, so a cancelled render leaves the folder
//! as it was. Frames with the same name from a longer render before are
//! cleared then too, so the folder holds one sequence, not the tail of two.

use std::path::{Path, PathBuf};

use crate::{FrameSink, Spec, Written, beside};

/// The `index`th frame's file name, counting from 1: four digits at least,
/// so the frames sort in order wherever they are listed.
pub fn frame_name(stem: &str, index: u64) -> String {
    format!("{stem}_{index:04}.png")
}

/// The number in a frame's file name, if it is one of `stem`'s.
fn frame_number(stem: &str, name: &str) -> Option<u64> {
    let digits = name.strip_prefix(stem)?.strip_prefix('_')?.strip_suffix(".png")?;
    (digits.len() >= 4 && digits.bytes().all(|b| b.is_ascii_digit())).then(|| digits.parse().ok()).flatten()
}

/// A sequence being written. See the module notes.
pub struct PngSequence {
    spec: Spec,
    folder: PathBuf,
    stem: String,
    temp: PathBuf,
    count: u64,
    bytes: u64,
    finished: bool,
}

impl PngSequence {
    /// Frames named after `path`'s stem, into `path`'s folder.
    pub fn create(path: &Path, spec: Spec) -> Result<Self, String> {
        let folder = path.parent().map_or_else(|| PathBuf::from("."), Path::to_path_buf);
        let stem = path.file_stem().map_or_else(|| "frame".into(), |s| s.to_string_lossy().into_owned());
        let temp = beside(&folder.join(&stem), "frames");
        std::fs::create_dir_all(&temp).map_err(|e| format!("{}: {e}", temp.display()))?;
        Ok(Self { spec, folder, stem, temp, count: 0, bytes: 0, finished: false })
    }

    fn encode(&self, rgba: &[u8]) -> Result<Vec<u8>, String> {
        let mut out = Vec::new();
        let mut encoder = png::Encoder::new(&mut out, self.spec.width, self.spec.height);
        if self.spec.transparent {
            encoder.set_color(png::ColorType::Rgba);
        } else {
            encoder.set_color(png::ColorType::Rgb);
        }
        encoder.set_depth(png::BitDepth::Eight);
        // The default compression, not `Fast`: on the sample at 1080p, Fast
        // wrote 3.4 times the bytes to save two-thirds of a render's time.
        let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
        if self.spec.transparent {
            writer.write_image_data(rgba).map_err(|e| e.to_string())?;
        } else {
            // Opaque: the alpha would be 255 everywhere, a quarter of the
            // file for nothing.
            let rgb: Vec<u8> = rgba.chunks_exact(4).flat_map(|p| [p[0], p[1], p[2]]).collect();
            writer.write_image_data(&rgb).map_err(|e| e.to_string())?;
        }
        writer.finish().map_err(|e| e.to_string())?;
        Ok(out)
    }
}

impl FrameSink for PngSequence {
    fn push(&mut self, rgba: &[u8], periods: u32) -> Result<(), String> {
        if rgba.len() != self.spec.frame_bytes() {
            return Err(format!("a frame of {} bytes, not {} × {} × 4", rgba.len(), self.spec.width, self.spec.height));
        }
        let bytes = self.encode(rgba)?;
        for _ in 0..periods.max(1) {
            self.count += 1;
            let path = self.temp.join(frame_name(&self.stem, self.count));
            std::fs::write(&path, &bytes).map_err(|e| format!("{}: {e}", path.display()))?;
            self.bytes += bytes.len() as u64;
        }
        Ok(())
    }

    fn finish(mut self: Box<Self>) -> Result<Written, String> {
        if self.count == 0 {
            return Err("no frames were written".into());
        }
        // The tail of a longer sequence of the same name, from before.
        if let Ok(entries) = std::fs::read_dir(&self.folder) {
            for entry in entries.filter_map(Result::ok) {
                let name = entry.file_name().to_string_lossy().into_owned();
                if frame_number(&self.stem, &name).is_some_and(|n| n > self.count) {
                    let _ = std::fs::remove_file(entry.path());
                }
            }
        }
        for n in 1..=self.count {
            let name = frame_name(&self.stem, n);
            let to = self.folder.join(&name);
            std::fs::rename(self.temp.join(&name), &to).map_err(|e| format!("{}: {e}", to.display()))?;
        }
        let _ = std::fs::remove_dir_all(&self.temp);
        self.finished = true;
        Ok(Written { path: self.folder.clone(), files: self.count as u32, periods: self.count, bytes: self.bytes })
    }
}

impl Drop for PngSequence {
    fn drop(&mut self) {
        if !self.finished {
            let _ = std::fs::remove_dir_all(&self.temp);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Format, create};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-frames-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("a scratch folder");
        dir
    }

    fn listed(dir: &Path) -> Vec<String> {
        let mut names: Vec<String> =
            std::fs::read_dir(dir).unwrap().filter_map(Result::ok).map(|e| e.file_name().to_string_lossy().into_owned()).collect();
        names.sort();
        names
    }

    fn solid(w: u32, h: u32, v: u8, a: u8) -> Vec<u8> {
        [v, v, v, a].repeat((w * h) as usize)
    }

    #[test]
    fn frames_are_numbered_from_one_and_sort_in_order() {
        assert_eq!(frame_name("Hero", 1), "Hero_0001.png");
        assert_eq!(frame_name("Hero", 12345), "Hero_12345.png");
        assert_eq!(frame_number("Hero", "Hero_0042.png"), Some(42));
        assert_eq!(frame_number("Hero", "Hero_42.png"), None, "not one of ours");
        assert_eq!(frame_number("Hero", "Hero_back_0001.png"), None);
    }

    #[test]
    fn a_sequence_is_one_file_per_period_and_replaces_a_longer_one() {
        let dir = scratch("seq");
        // A longer render of the same name, from before, and a stranger.
        for n in 1..=6 {
            std::fs::write(dir.join(frame_name("Hero", n)), b"old").unwrap();
        }
        std::fs::write(dir.join("notes.txt"), b"keep").unwrap();

        let spec = Spec { width: 8, height: 4, fps: 15, transparent: false };
        let mut sink = create(Format::PngSequence, &dir.join("Hero.png"), spec).expect("starts");
        sink.push(&solid(8, 4, 10, 255), 1).unwrap();
        sink.push(&solid(8, 4, 90, 255), 3).unwrap();
        let written = sink.finish().expect("finishes");
        assert_eq!((written.files, written.periods), (4, 4));
        assert_eq!(written.path, dir);
        assert_eq!(
            listed(&dir),
            vec!["Hero_0001.png", "Hero_0002.png", "Hero_0003.png", "Hero_0004.png", "notes.txt"],
            "four frames, the old fifth and sixth gone, the stranger kept"
        );
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(dir.join("Hero_0004.png")).unwrap()));
        let reader = decoder.read_info().expect("a PNG");
        assert_eq!((reader.info().width, reader.info().height), (8, 4));
        assert_eq!(std::fs::read(dir.join("Hero_0002.png")).unwrap(), std::fs::read(dir.join("Hero_0004.png")).unwrap());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_see_through_sequence_keeps_its_alpha() {
        let dir = scratch("alpha");
        let spec = Spec { width: 4, height: 4, fps: 15, transparent: true };
        let mut sink = create(Format::PngSequence, &dir.join("Cut.png"), spec).expect("starts");
        sink.push(&solid(4, 4, 50, 0), 1).unwrap();
        sink.finish().unwrap();
        let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(dir.join("Cut_0001.png")).unwrap()));
        let reader = decoder.read_info().expect("a PNG");
        assert_eq!(reader.info().color_type, png::ColorType::Rgba);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_cancelled_sequence_leaves_the_folder_as_it_was() {
        let dir = scratch("cancel");
        std::fs::write(dir.join(frame_name("Hero", 1)), b"old").unwrap();
        let spec = Spec { width: 8, height: 4, fps: 15, transparent: false };
        let mut sink = create(Format::PngSequence, &dir.join("Hero.png"), spec).expect("starts");
        sink.push(&solid(8, 4, 10, 255), 2).unwrap();
        drop(sink);
        assert_eq!(listed(&dir), vec!["Hero_0001.png"], "no new frames and no hidden folder");
        assert_eq!(std::fs::read(dir.join("Hero_0001.png")).unwrap(), b"old", "the old frame untouched");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
