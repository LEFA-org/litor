//! Many photographs at once: export presets and file names. PRD §39–40.
//!
//! The queue itself lives in the app, which owns the GPU. What is here is
//! the part that has to be right whatever renders it: what a preset sets, and
//! what a file ends up called.

use serde::{Deserialize, Serialize};

use crate::{AspectRatio, Backdrop, ExportSize, ImageFormat, Scene};

/// Where a picture is going, as a frame and a size.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportPreset {
    /// The LEFA portfolio's own card: wide, sharp.
    LefaPortfolio,
    Instagram45,
    Social11,
    Story916,
    YouTube169,
    /// A cut-out on transparency, for laying over anything.
    TransparentAsset,
}

impl ExportPreset {
    pub const ALL: [Self; 6] = [
        Self::LefaPortfolio,
        Self::Instagram45,
        Self::Social11,
        Self::Story916,
        Self::YouTube169,
        Self::TransparentAsset,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LefaPortfolio => "LEFA Portfolio",
            Self::Instagram45 => "Instagram 4:5",
            Self::Social11 => "Social 1:1",
            Self::Story916 => "Story 9:16",
            Self::YouTube169 => "YouTube 16:9",
            Self::TransparentAsset => "Transparent asset",
        }
    }

    pub fn apply(self, scene: &mut Scene) {
        let (aspect, size) = match self {
            Self::LefaPortfolio => (AspectRatio::Landscape32, ExportSize::Qhd1440),
            Self::Instagram45 => (AspectRatio::Portrait45, ExportSize::Hd1080),
            Self::Social11 => (AspectRatio::Square, ExportSize::Hd1080),
            Self::Story916 => (AspectRatio::Vertical916, ExportSize::Hd1080),
            Self::YouTube169 => (AspectRatio::Landscape169, ExportSize::Hd1080),
            Self::TransparentAsset => (AspectRatio::Square, ExportSize::Qhd1440),
        };
        scene.aspect = aspect;
        scene.export = size;
        if self == Self::TransparentAsset {
            scene.backdrop = Backdrop::Transparent;
            scene.export_format = ImageFormat::Png;
        }
    }
}

/// What a file name may say.
#[derive(Debug, Clone, Default)]
pub struct NameParts<'a> {
    pub project: &'a str,
    pub shot: &'a str,
    /// 1-based position in the batch.
    pub index: usize,
    pub width: u32,
    pub height: u32,
    /// `YYYYMMDD`.
    pub date: &'a str,
}

/// The template the batch starts with.
pub const DEFAULT_TEMPLATE: &str = "{project}_{shot}_{w}x{h}";

/// Fill in a file-name template: `{project}`, `{shot}`, `{index}`, `{w}`,
/// `{h}`, `{date}`. Anything a file system would choke on becomes `-`, and
/// an empty result falls back to the shot's number.
pub fn file_name(template: &str, parts: &NameParts, extension: &str) -> String {
    let template = if template.trim().is_empty() { DEFAULT_TEMPLATE } else { template };
    let name = template
        .replace("{project}", parts.project)
        .replace("{shot}", parts.shot)
        .replace("{index}", &format!("{:02}", parts.index))
        .replace("{w}", &parts.width.to_string())
        .replace("{h}", &parts.height.to_string())
        .replace("{date}", parts.date);
    let mut clean: String = name
        .chars()
        .map(|c| if c.is_alphanumeric() || matches!(c, '-' | '_' | '.' | ' ') { c } else { '-' })
        .collect::<String>()
        .trim()
        .trim_matches('.')
        .to_owned();
    if clean.is_empty() {
        clean = format!("shot-{:02}", parts.index);
    }
    format!("{clean}.{extension}")
}

/// Make every name in a batch distinct, numbering the repeats.
pub fn distinct(names: Vec<String>) -> Vec<String> {
    let mut seen: std::collections::HashMap<String, usize> = std::collections::HashMap::new();
    names
        .into_iter()
        .map(|name| {
            let count = seen.entry(name.clone()).or_insert(0);
            *count += 1;
            if *count == 1 {
                name
            } else {
                match name.rsplit_once('.') {
                    Some((stem, ext)) => format!("{stem}-{count}.{ext}"),
                    None => format!("{name}-{count}"),
                }
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts<'a>(shot: &'a str) -> NameParts<'a> {
        NameParts { project: "Phoenix", shot, index: 3, width: 1920, height: 1080, date: "20261003" }
    }

    #[test]
    fn the_template_fills_in() {
        assert_eq!(file_name(DEFAULT_TEMPLATE, &parts("Hero"), "png"), "Phoenix_Hero_1920x1080.png");
        assert_eq!(file_name("{date}-{index}", &parts("x"), "webp"), "20261003-03.webp");
    }

    #[test]
    fn a_name_cannot_reach_outside_the_folder() {
        let name = file_name("{shot}", &parts("../../etc/passwd"), "png");
        assert!(!name.contains('/'), "{name}");
        assert_eq!(file_name("{shot}", &parts("..."), "png"), "shot-03.png");
    }

    #[test]
    fn repeats_are_numbered() {
        let names = distinct(vec!["a.png".into(), "a.png".into(), "b.png".into(), "a.png".into()]);
        assert_eq!(names, vec!["a.png", "a-2.png", "b.png", "a-3.png"]);
    }

    #[test]
    fn presets_set_the_frame() {
        let mut scene = Scene::default();
        ExportPreset::Instagram45.apply(&mut scene);
        let (w, h) = scene.export_resolution();
        assert!(h > w, "{w}x{h}");
        ExportPreset::TransparentAsset.apply(&mut scene);
        assert!(scene.export_has_alpha());
    }
}
