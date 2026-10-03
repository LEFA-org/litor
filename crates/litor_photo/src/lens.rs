//! Lenses and framing.
//!
//! Focal lengths rather than field-of-view angles, because that is the language
//! the people this is for already use: a creator who wants a flattering
//! three-quarter shot reaches for 85mm, not "0.28 radians".

use serde::{Deserialize, Serialize};

/// Full-frame sensor height in millimetres. Focal lengths are quoted as
/// 35mm-equivalents, so this is what turns one into an angle.
const SENSOR_HEIGHT_MM: f32 = 24.0;

/// A lens, by 35mm-equivalent focal length.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Lens {
    pub focal_length_mm: f32,
}

impl Default for Lens {
    fn default() -> Self {
        Self::NORMAL
    }
}

impl Lens {
    /// Wide: exaggerates depth. Good for a hero shot looking up at a build.
    pub const WIDE: Self = Self { focal_length_mm: 24.0 };
    /// Reportage. A natural, slightly open view.
    pub const REPORTAGE: Self = Self { focal_length_mm: 35.0 };
    /// Normal. Close to how the eye reads a scene.
    pub const NORMAL: Self = Self { focal_length_mm: 50.0 };
    /// Short telephoto. Flattens perspective; the product-catalogue default.
    pub const PORTRAIT: Self = Self { focal_length_mm: 85.0 };

    pub const PRESETS: [Self; 4] = [Self::WIDE, Self::REPORTAGE, Self::NORMAL, Self::PORTRAIT];

    pub fn new(focal_length_mm: f32) -> Self {
        Self { focal_length_mm: focal_length_mm.clamp(8.0, 400.0) }
    }

    /// Vertical field of view in radians.
    pub fn vertical_fov(&self) -> f32 {
        2.0 * (SENSOR_HEIGHT_MM / (2.0 * self.focal_length_mm)).atan()
    }

    pub fn label(&self) -> String {
        format!("{:.0}mm", self.focal_length_mm)
    }
}

/// Output shape. Creators post to places with opinions about aspect ratio.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum AspectRatio {
    Square,
    /// 4:5 — the tallest an Instagram feed post may be.
    Portrait45,
    Landscape169,
    /// 9:16 — full-screen vertical video and stories.
    Vertical916,
    Landscape32,
    /// 4:3 — a listing photo, a slide.
    Landscape43,
    /// 3:4 — a portrait print.
    Portrait34,
    /// 2:3 — a tall pin.
    Portrait23,
    /// 21:9 — a cinema frame, a banner.
    Cinema219,
}

impl AspectRatio {
    pub const ALL: [Self; 9] = [
        Self::Square,
        Self::Portrait45,
        Self::Portrait34,
        Self::Portrait23,
        Self::Vertical916,
        Self::Landscape43,
        Self::Landscape32,
        Self::Landscape169,
        Self::Cinema219,
    ];

    /// Width divided by height.
    pub fn ratio(self) -> f32 {
        let (w, h) = self.pair();
        w as f32 / h as f32
    }

    pub fn pair(self) -> (u32, u32) {
        match self {
            Self::Square => (1, 1),
            Self::Portrait45 => (4, 5),
            Self::Landscape169 => (16, 9),
            Self::Vertical916 => (9, 16),
            Self::Landscape32 => (3, 2),
            Self::Landscape43 => (4, 3),
            Self::Portrait34 => (3, 4),
            Self::Portrait23 => (2, 3),
            Self::Cinema219 => (21, 9),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Square => "1:1",
            Self::Portrait45 => "4:5",
            Self::Landscape169 => "16:9",
            Self::Vertical916 => "9:16",
            Self::Landscape32 => "3:2",
            Self::Landscape43 => "4:3",
            Self::Portrait34 => "3:4",
            Self::Portrait23 => "2:3",
            Self::Cinema219 => "21:9",
        }
    }

    /// The largest box of this shape that fits inside `available`, centred.
    ///
    /// The viewport is whatever shape the window is; the *photo* is not. This
    /// is what lets the composition guides and the exported image agree with
    /// what the user sees.
    pub fn fit_within(self, available: (f32, f32)) -> (f32, f32) {
        let (aw, ah) = available;
        let target = self.ratio();
        if aw / ah > target {
            (ah * target, ah)
        } else {
            (aw, aw / target)
        }
    }

    /// Pixel dimensions for a given long-edge resolution.
    pub fn resolution(self, height: u32) -> (u32, u32) {
        let width = (height as f32 * self.ratio()).round() as u32;
        // Video encoders and some viewers dislike odd dimensions.
        (width.max(2) & !1, height.max(2) & !1)
    }
}

/// Export size, by vertical resolution.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ExportSize {
    /// A thumbnail, a draft.
    Hd720,
    Hd1080,
    Qhd1440,
    Uhd4K,
    /// Enough for a print: 3000 pixels tall, 10 inches at 300 dpi.
    Print3000,
}

impl ExportSize {
    pub const ALL: [Self; 5] = [Self::Hd720, Self::Hd1080, Self::Qhd1440, Self::Uhd4K, Self::Print3000];

    pub fn height(self) -> u32 {
        match self {
            Self::Hd720 => 720,
            Self::Hd1080 => 1080,
            Self::Qhd1440 => 1440,
            Self::Uhd4K => 2160,
            Self::Print3000 => 3000,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Hd720 => "720p",
            Self::Hd1080 => "1080p",
            Self::Qhd1440 => "1440p",
            Self::Uhd4K => "4K",
            Self::Print3000 => "Print",
        }
    }
}

/// What an exported photograph is written as.
///
/// Two, and both lossless. A render of flat-shaded bricks is exactly the kind
/// of image lossy compression ruins — large flat fields with hard edges, where
/// a quality dial buys a little size and costs visible ringing along every
/// stud — and a transparent backdrop needs an alpha channel that lossy WebP
/// does not carry. So there is no quality setting, on purpose.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum ImageFormat {
    #[default]
    Png,
    WebP,
}

impl ImageFormat {
    pub const ALL: [Self; 2] = [Self::Png, Self::WebP];

    pub fn label(self) -> &'static str {
        match self {
            Self::Png => "PNG",
            Self::WebP => "WebP",
        }
    }

    /// The extension, without the dot.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::WebP => "webp",
        }
    }

    /// The format a filename asks for.
    ///
    /// Somebody who types `.webp` into a save dialog means WebP, and every
    /// image application on the machine behaves that way.
    pub fn of_path(path: &std::path::Path) -> Option<Self> {
        let ext = path.extension()?.to_str()?;
        Self::ALL.into_iter().find(|f| ext.eq_ignore_ascii_case(f.extension()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_filename_says_what_format_it_wants() {
        use std::path::Path;
        assert_eq!(ImageFormat::of_path(Path::new("a/b.webp")), Some(ImageFormat::WebP));
        assert_eq!(ImageFormat::of_path(Path::new("a/b.PNG")), Some(ImageFormat::Png));
        assert_eq!(ImageFormat::of_path(Path::new("a/b.tiff")), None);
        assert_eq!(ImageFormat::of_path(Path::new("nameless")), None);
    }

    #[test]
    fn focal_lengths_match_their_real_angles() {
        // Standard 35mm-equivalent vertical angles, to the nearest degree.
        let degrees = |lens: Lens| lens.vertical_fov().to_degrees().round() as i32;
        assert_eq!(degrees(Lens::WIDE), 53);
        assert_eq!(degrees(Lens::REPORTAGE), 38);
        assert_eq!(degrees(Lens::NORMAL), 27);
        assert_eq!(degrees(Lens::PORTRAIT), 16);
    }

    #[test]
    fn a_longer_lens_sees_less() {
        let mut previous = f32::MAX;
        for lens in Lens::PRESETS {
            let fov = lens.vertical_fov();
            assert!(fov < previous, "{} should be tighter", lens.label());
            previous = fov;
        }
    }

    #[test]
    fn absurd_focal_lengths_are_clamped_rather_than_producing_nonsense() {
        assert!(Lens::new(0.0).vertical_fov().is_finite());
        assert!(Lens::new(-5.0).focal_length_mm > 0.0);
        assert!(Lens::new(10_000.0).vertical_fov() > 0.0);
    }

    #[test]
    fn aspect_ratios_are_the_right_way_up() {
        assert!(AspectRatio::Landscape169.ratio() > 1.0);
        assert!(AspectRatio::Vertical916.ratio() < 1.0);
        assert_eq!(AspectRatio::Square.ratio(), 1.0);
        // 4:5 and 9:16 are both portrait, but 9:16 is taller.
        assert!(AspectRatio::Vertical916.ratio() < AspectRatio::Portrait45.ratio());
    }

    #[test]
    fn fitting_never_overflows_the_space_available() {
        let available = (1600.0, 900.0);
        for aspect in AspectRatio::ALL {
            let (w, h) = aspect.fit_within(available);
            assert!(w <= available.0 + 1e-3, "{} too wide", aspect.label());
            assert!(h <= available.1 + 1e-3, "{} too tall", aspect.label());
            assert!((w / h - aspect.ratio()).abs() < 1e-3, "{} distorted", aspect.label());
        }
    }

    #[test]
    fn fitting_uses_all_of_the_limiting_dimension() {
        // A wide frame in a tall space should span the full width.
        let (w, _) = AspectRatio::Landscape169.fit_within((400.0, 900.0));
        assert!((w - 400.0).abs() < 1e-3);
        // A tall frame in a wide space should span the full height.
        let (_, h) = AspectRatio::Vertical916.fit_within((1600.0, 400.0));
        assert!((h - 400.0).abs() < 1e-3);
    }

    #[test]
    fn export_resolutions_are_even_and_correctly_shaped() {
        for size in ExportSize::ALL {
            for aspect in AspectRatio::ALL {
                let (w, h) = aspect.resolution(size.height());
                assert_eq!(w % 2, 0, "{} {} width is odd", size.label(), aspect.label());
                assert_eq!(h % 2, 0);
                assert!((w as f32 / h as f32 - aspect.ratio()).abs() < 0.01);
            }
        }
        assert_eq!(AspectRatio::Landscape169.resolution(1080), (1920, 1080));
        assert_eq!(AspectRatio::Square.resolution(2160), (2160, 2160));
    }

    #[test]
    fn every_export_fits_a_gpu_texture() {
        // wgpu's default limit on a texture's side.
        for size in ExportSize::ALL {
            for aspect in AspectRatio::ALL {
                let (w, h) = aspect.resolution(size.height());
                assert!(w <= 8192 && h <= 8192, "{} {} is {w}x{h}", size.label(), aspect.label());
            }
        }
    }
}
