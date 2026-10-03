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
    /// A building-instructions site's listing photo: 4:3.
    MocListing,
    /// A 3:2 print, ten inches tall at 300 dpi.
    Print,
    /// A 16:9 desktop picture at 4K.
    Wallpaper,
    /// A tall 2:3 pin.
    Pin23,
    /// A small square, for a forum avatar or a list.
    Thumbnail,
    /// A 21:9 banner.
    Banner,
}

impl ExportPreset {
    pub const ALL: [Self; 12] = [
        Self::LefaPortfolio,
        Self::Instagram45,
        Self::Social11,
        Self::Story916,
        Self::YouTube169,
        Self::TransparentAsset,
        Self::MocListing,
        Self::Print,
        Self::Wallpaper,
        Self::Pin23,
        Self::Thumbnail,
        Self::Banner,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LefaPortfolio => "LEFA Portfolio",
            Self::Instagram45 => "Instagram 4:5",
            Self::Social11 => "Social 1:1",
            Self::Story916 => "Story 9:16",
            Self::YouTube169 => "YouTube 16:9",
            Self::TransparentAsset => "Transparent asset",
            Self::MocListing => "MOC listing 4:3",
            Self::Print => "Print 3:2",
            Self::Wallpaper => "Wallpaper 4K",
            Self::Pin23 => "Pin 2:3",
            Self::Thumbnail => "Thumbnail",
            Self::Banner => "Banner 21:9",
        }
    }

    /// The same, as an output a batch can render to.
    pub fn output(self) -> Output {
        let (aspect, size) = match self {
            Self::LefaPortfolio => (AspectRatio::Landscape32, ExportSize::Qhd1440),
            Self::Instagram45 => (AspectRatio::Portrait45, ExportSize::Hd1080),
            Self::Social11 => (AspectRatio::Square, ExportSize::Hd1080),
            Self::Story916 => (AspectRatio::Vertical916, ExportSize::Hd1080),
            Self::YouTube169 => (AspectRatio::Landscape169, ExportSize::Hd1080),
            Self::TransparentAsset => (AspectRatio::Square, ExportSize::Qhd1440),
            Self::MocListing => (AspectRatio::Landscape43, ExportSize::Qhd1440),
            Self::Print => (AspectRatio::Landscape32, ExportSize::Print3000),
            Self::Wallpaper => (AspectRatio::Landscape169, ExportSize::Uhd4K),
            Self::Pin23 => (AspectRatio::Portrait23, ExportSize::Qhd1440),
            Self::Thumbnail => (AspectRatio::Square, ExportSize::Hd720),
            Self::Banner => (AspectRatio::Cinema219, ExportSize::Qhd1440),
        };
        Output {
            name: self.label().to_owned(),
            aspect,
            size,
            format: None,
            transparent: self == Self::TransparentAsset,
            real_photo: None,
        }
    }

    pub fn apply(self, scene: &mut Scene) {
        self.output().apply(scene);
    }
}

/// A frame, a size and how the file is written — a built-in preset, or one
/// a builder named and kept.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Output {
    pub name: String,
    pub aspect: AspectRatio,
    pub size: ExportSize,
    /// `None` keeps the shot's own format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub format: Option<ImageFormat>,
    /// Cut out on transparency, whatever the shot's backdrop.
    #[serde(default)]
    pub transparent: bool,
    /// Real Photo forced on or off; `None` keeps the shot's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real_photo: Option<bool>,
}

impl Output {
    /// The current scene's frame, size and format, under a name.
    pub fn capture(name: impl Into<String>, scene: &Scene) -> Self {
        Self {
            name: name.into(),
            aspect: scene.aspect,
            size: scene.export,
            format: Some(scene.export_format),
            transparent: scene.export_has_alpha(),
            real_photo: Some(scene.real.enabled),
        }
    }

    pub fn apply(&self, scene: &mut Scene) {
        scene.aspect = self.aspect;
        scene.export = self.size;
        if let Some(format) = self.format {
            scene.export_format = format;
        }
        if self.transparent {
            scene.backdrop = Backdrop::Transparent;
            // Both formats keep alpha; PNG is the one everything opens.
            if self.format.is_none() {
                scene.export_format = ImageFormat::Png;
            }
        }
        if let Some(on) = self.real_photo {
            scene.real.enabled = on;
        }
    }

    /// What the panel says about it: `16:9 · 4K · PNG · transparent`.
    pub fn summary(&self) -> String {
        let mut text = format!("{} · {}", self.aspect.label(), self.size.label());
        if let Some(f) = self.format {
            text.push_str(&format!(" · {}", f.label()));
        }
        if self.transparent {
            text.push_str(" · transparent");
        }
        match self.real_photo {
            Some(true) => text.push_str(" · Real Photo"),
            Some(false) => text.push_str(" · plain"),
            None => {}
        }
        text
    }
}

/// Keep an output under a name nothing else has, or in place of one of the
/// same name. Returns where it went.
pub fn keep_output(outputs: &mut Vec<Output>, mut output: Output) -> usize {
    output.name = if output.name.trim().is_empty() { "My export".to_owned() } else { output.name.trim().to_owned() };
    match outputs.iter().position(|o| o.name == output.name) {
        Some(at) => {
            outputs[at] = output;
            at
        }
        None => {
            outputs.push(output);
            outputs.len() - 1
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
    /// The output it is rendered for; empty when the shot's own.
    pub preset: &'a str,
}

/// The template the batch starts with.
pub const DEFAULT_TEMPLATE: &str = "{project}_{shot}_{w}x{h}";

/// Fill in a file-name template: `{project}`, `{shot}`, `{index}`, `{w}`,
/// `{h}`, `{date}`, `{preset}`. Anything a file system would choke on becomes `-`, and
/// an empty result falls back to the shot's number.
pub fn file_name(template: &str, parts: &NameParts, extension: &str) -> String {
    let template = if template.trim().is_empty() { DEFAULT_TEMPLATE } else { template };
    let name = template
        .replace("{project}", parts.project)
        .replace("{shot}", parts.shot)
        .replace("{index}", &format!("{:02}", parts.index))
        .replace("{w}", &parts.width.to_string())
        .replace("{h}", &parts.height.to_string())
        .replace("{date}", parts.date)
        .replace("{preset}", parts.preset);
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

/// One picture a batch will render.
#[derive(Debug, Clone, PartialEq)]
pub struct Job {
    /// Index into the shots.
    pub shot: usize,
    /// Rendered for this output, or as the shot was saved.
    pub output: Option<Output>,
    /// Relative to the batch folder: a file name, or `output/file name`
    /// when each output has its own folder.
    pub path: std::path::PathBuf,
}

/// Every shot in every output, named. With no outputs, each shot once as it
/// was saved. Several outputs to one folder need telling apart, so the
/// output's name joins a template that does not already say it.
pub fn plan(
    shots: &[(usize, &crate::Shot)],
    outputs: &[Output],
    template: &str,
    project: &str,
    date: &str,
    folder_per_output: bool,
) -> Vec<Job> {
    let template = if template.trim().is_empty() { DEFAULT_TEMPLATE } else { template };
    let template = if outputs.len() > 1 && !folder_per_output && !template.contains("{preset}") {
        format!("{template}_{{preset}}")
    } else {
        template.to_owned()
    };
    let choices: Vec<Option<&Output>> = if outputs.is_empty() { vec![None] } else { outputs.iter().map(Some).collect() };
    let mut jobs = Vec::new();
    let mut index = 0;
    for (shot_index, shot) in shots {
        for output in &choices {
            index += 1;
            let mut scene = shot.scene;
            if let Some(o) = output {
                o.apply(&mut scene);
            }
            let (width, height) = scene.export_resolution();
            let preset = output.map_or("", |o| o.name.as_str());
            let name = file_name(
                &template,
                &NameParts { project, shot: &shot.name, index, width, height, date, preset },
                scene.export_format.extension(),
            );
            let folder = match output {
                Some(o) if folder_per_output => file_name("{preset}", &NameParts { preset: &o.name, index, ..Default::default() }, "")
                    .trim_end_matches('.')
                    .to_owned(),
                _ => String::new(),
            };
            jobs.push((*shot_index, output.cloned(), folder, name));
        }
    }
    // Distinct within each folder.
    let keys: Vec<String> = jobs.iter().map(|(_, _, folder, name)| format!("{folder}/{name}")).collect();
    let keys = distinct(keys);
    jobs.into_iter()
        .zip(keys)
        .map(|((shot, output, folder, _), key)| {
            let name = key.rsplit_once('/').map_or(key.as_str(), |(_, n)| n).to_owned();
            let path = if folder.is_empty() { std::path::PathBuf::from(name) } else { std::path::Path::new(&folder).join(name) };
            Job { shot, output, path }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parts<'a>(shot: &'a str) -> NameParts<'a> {
        NameParts { project: "Phoenix", shot, index: 3, width: 1920, height: 1080, date: "20261003", preset: "" }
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

    #[test]
    fn every_preset_names_a_distinct_output() {
        let outputs: Vec<Output> = ExportPreset::ALL.iter().map(|p| p.output()).collect();
        for (i, a) in outputs.iter().enumerate() {
            for b in &outputs[i + 1..] {
                assert!((a.aspect, a.size, a.transparent) != (b.aspect, b.size, b.transparent), "{} = {}", a.name, b.name);
            }
        }
    }

    #[test]
    fn a_kept_output_comes_back_and_replaces_its_namesake() {
        let mut scene = Scene::default();
        scene.aspect = AspectRatio::Cinema219;
        scene.export = ExportSize::Print3000;
        scene.export_format = ImageFormat::WebP;
        let mut outputs = Vec::new();
        assert_eq!(keep_output(&mut outputs, Output::capture("Banner print", &scene)), 0);
        scene.export = ExportSize::Hd720;
        assert_eq!(keep_output(&mut outputs, Output::capture("Banner print", &scene)), 0, "same name, replaced");
        assert_eq!(outputs.len(), 1);
        let mut other = Scene::default();
        outputs[0].apply(&mut other);
        assert_eq!((other.aspect, other.export, other.export_format), (AspectRatio::Cinema219, ExportSize::Hd720, ImageFormat::WebP));
        let json = serde_json::to_string(&outputs).unwrap();
        assert_eq!(serde_json::from_str::<Vec<Output>>(&json).unwrap(), outputs);
    }

    #[test]
    fn a_plan_is_every_shot_in_every_output() {
        let a = crate::Shot::new("Hero", Scene::default());
        let b = crate::Shot::new("Side", Scene::default());
        let shots = [(0, &a), (2, &b)];
        let outputs = [ExportPreset::Social11.output(), ExportPreset::Wallpaper.output()];

        let jobs = plan(&shots, &outputs, DEFAULT_TEMPLATE, "Phoenix", "20261003", false);
        assert_eq!(jobs.len(), 4);
        assert_eq!(jobs[0].shot, 0);
        assert_eq!(jobs[3].shot, 2);
        let names: Vec<String> = jobs.iter().map(|j| j.path.display().to_string()).collect();
        assert_eq!(names[0], "Phoenix_Hero_1080x1080_Social 1-1.png");
        assert_eq!(names[1], "Phoenix_Hero_3840x2160_Wallpaper 4K.png");
        let unique: std::collections::HashSet<&String> = names.iter().collect();
        assert_eq!(unique.len(), 4);

        let foldered = plan(&shots, &outputs, DEFAULT_TEMPLATE, "Phoenix", "20261003", true);
        assert_eq!(foldered[1].path, std::path::Path::new("Wallpaper 4K").join("Phoenix_Hero_3840x2160.png"));

        let plain = plan(&shots, &[], DEFAULT_TEMPLATE, "Phoenix", "20261003", false);
        assert_eq!(plain.len(), 2);
        assert!(plain.iter().all(|j| j.output.is_none()));
    }

    #[test]
    fn a_transparent_output_cuts_out_any_backdrop() {
        let mut scene = Scene::default();
        ExportPreset::TransparentAsset.output().apply(&mut scene);
        assert!(scene.export_has_alpha());
        assert_eq!(scene.export_format, ImageFormat::Png);
    }
}
