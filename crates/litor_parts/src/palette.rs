//! The colour palette, built from the official `LDConfig.ldr` table.
//!
//! v0.2 §11.2 splits rendering by material class; [`Material`] carries that
//! classification even though this prototype only separates opaque from
//! blended. The values, names and grouping are LDraw's, not ours — the short
//! built-in list below exists only for the procedural mode, where there is no
//! library to read.

pub use litor_ldraw::{ColorGroup, Material};

/// What the renderer needs: a value and how to blend it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color {
    /// LDraw colour code.
    pub code: u16,
    pub rgb: [u8; 3],
    /// 255 is opaque.
    pub alpha: u8,
    pub material: Material,
}

impl Color {
    /// Linear-space RGBA for the shader.
    pub fn linear(&self) -> [f32; 4] {
        let f = |c: u8| {
            let s = c as f32 / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        [f(self.rgb[0]), f(self.rgb[1]), f(self.rgb[2]), self.alpha as f32 / 255.0]
    }

    /// Whether the colour needs the blended pass.
    pub fn is_blended(&self) -> bool {
        self.alpha < 255
    }
}

/// A palette entry: a colour plus everything the picker shows about it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteColor {
    pub code: u16,
    /// LDraw's name for the colour.
    pub name: String,
    /// LEGO's own name, where `LDConfig.ldr` records one.
    pub lego_name: Option<String>,
    /// LEGO's own colour number.
    pub legoid: Option<u16>,
    pub rgb: [u8; 3],
    pub alpha: u8,
    pub material: Material,
    pub group: ColorGroup,
}

impl PaletteColor {
    pub fn color(&self) -> Color {
        Color { code: self.code, rgb: self.rgb, alpha: self.alpha, material: self.material }
    }

    /// Where the colour falls in the order a picker lists them: red, orange,
    /// yellow, green, blue, navy, violet — then black, the greys and white.
    ///
    /// Each colour goes in the family its hue names; a pink is a light red
    /// and a brown or a tan a dark orange or yellow, so they sit beside what
    /// they are made from, and a dark blue is the navy after the blues.
    /// Within a family the lighter colour goes first. Anything without a hue
    /// worth the name (LDraw's greys are tinted a few per cent) goes after
    /// the families, dark to light, so the list ends black … white.
    /// In a family the plain colours come first, then the transparent ones,
    /// then the special finishes (rubber, chrome, glitter, Modulex …), which
    /// are what a builder reaches for last.
    pub fn rainbow_key(&self) -> (u8, u8, u8, u16) {
        let [r, g, b] = self.rgb.map(|c| c as f32 / 255.0);
        let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
        let lightness = (hi + lo) / 2.0;
        let chroma = hi - lo;
        const SPECIAL: [&str; 12] = [
            "Rubber", "Modulex", "Fabuland", "Canvas", "Speckle", "Glitter", "Opal", "Chrome", "Pearl", "Metallic",
            "Glow", "Conductive",
        ];
        let kind = if SPECIAL.iter().any(|w| self.name.starts_with(w)) || self.material != Material::Solid && self.alpha == 255 {
            2
        } else {
            u8::from(self.alpha < 255)
        };
        if chroma < 0.12 {
            return (1, 0, kind, (lightness * 1000.0) as u16);
        }
        let hue = if hi == r {
            ((g - b) / chroma).rem_euclid(6.0)
        } else if hi == g {
            (b - r) / chroma + 2.0
        } else {
            (r - g) / chroma + 4.0
        } * 60.0;
        let family = match hue {
            h if !(15.0..330.0).contains(&h) => 0, // red, and the pinks
            h if h < 40.0 => 1,                    // orange, and the browns
            h if h < 70.0 => 2,                    // yellow, and the tans
            h if h < 165.0 => 3,                   // green
            h if h < 195.0 => 4,                   // turquoise
            h if h < 245.0 && lightness < 0.28 => 6, // navy
            h if h < 245.0 => 5,                   // blue
            h if h < 300.0 => 7,                   // violet
            _ => 8,                                // magenta
        };
        (0, family, kind, ((1.0 - lightness) * 1000.0) as u16)
    }

    /// Whether the colour answers a typed search: every word of `query`
    /// has to be found in its name, LEGO's name, its code or the colour a
    /// Korean word names (`빨강`, `남색`, `투명`…). An empty query matches
    /// everything.
    pub fn matches(&self, query: &str) -> bool {
        let words = query.split_whitespace().map(str::to_lowercase).collect::<Vec<_>>();
        if words.is_empty() {
            return true;
        }
        let haystack = format!(
            "{} {} {}",
            self.name.replace('_', " "),
            self.lego_name.as_deref().unwrap_or(""),
            self.code
        )
        .to_lowercase();
        words.iter().all(|word| {
            if haystack.contains(word.as_str()) {
                return true;
            }
            let stem = word.trim_end_matches(['색', '의']);
            korean_colour(stem).is_some_and(|names| names.iter().any(|n| haystack.contains(n)))
        })
    }

    /// The hover text: LDraw's name, the code, and LEGO's own naming when the
    /// file has it, so a colour can be matched against a real part.
    pub fn tooltip(&self) -> String {
        let mut text = format!("{}\ncode {}", self.name, self.code);
        match (&self.lego_name, self.legoid) {
            (Some(name), Some(id)) => text.push_str(&format!("\nLEGO {id} · {name}")),
            (Some(name), None) => text.push_str(&format!("\nLEGO · {name}")),
            (None, Some(id)) => text.push_str(&format!("\nLEGO {id}")),
            (None, None) => {}
        }
        if self.material != Material::Solid {
            text.push_str(&format!("\n{}", self.material.label()));
        }
        text
    }
}

/// Build a palette from an LDraw colour table, keeping the file's own order
/// and dropping the groups that are not colours a part can be painted.
pub fn from_table(table: &litor_ldraw::ColorTable) -> Vec<PaletteColor> {
    table
        .iter()
        .filter(|c| c.group.is_pickable())
        .map(|c| PaletteColor {
            code: c.code,
            name: table.name(c.code).unwrap_or("Unnamed").to_owned(),
            lego_name: table.lego_name(c.code).map(str::to_owned),
            legoid: c.legoid,
            rgb: c.rgb,
            alpha: c.alpha,
            material: c.material,
            group: c.group,
        })
        .collect()
}

/// The shortlist for procedural mode, where there is no `LDConfig.ldr`.
///
/// Values are the official ones; this list is short because it only has to
/// carry the demo model, not because the palette is.
const BUILTIN: [(u16, &str, [u8; 3], u8); 12] = [
    (4, "Red", [201, 26, 9], 255),
    (25, "Orange", [254, 138, 24], 255),
    (14, "Yellow", [245, 205, 47], 255),
    (2, "Green", [35, 120, 65], 255),
    (1, "Blue", [0, 85, 191], 255),
    (26, "Purple", [146, 57, 120], 255),
    (28, "Dark Tan", [144, 116, 80], 255),
    (15, "White", [244, 244, 244], 255),
    (71, "Light Bluish Gray", [163, 162, 164], 255),
    (72, "Dark Bluish Gray", [99, 95, 98], 255),
    (0, "Black", [27, 42, 52], 255),
    (47, "Trans Clear", [252, 252, 252], 140),
];

pub fn builtin() -> Vec<PaletteColor> {
    BUILTIN
        .iter()
        .map(|&(code, name, rgb, alpha)| PaletteColor {
            code,
            name: name.to_owned(),
            lego_name: None,
            legoid: None,
            rgb,
            alpha,
            material: if alpha < 255 { Material::Transparent } else { Material::Solid },
            group: if alpha < 255 { ColorGroup::Transparent } else { ColorGroup::Solid },
        })
        .collect()
}

/// Unknown codes resolve to a neutral grey rather than vanishing.
pub const UNKNOWN: Color =
    Color { code: 0, rgb: [150, 150, 150], alpha: 255, material: Material::Solid };

/// What a Korean colour word names in LDraw's English: any one of these
/// found in a colour's name is a match.
fn korean_colour(word: &str) -> Option<&'static [&'static str]> {
    Some(match word {
        "빨강" | "빨간" | "빨강이" | "레드" => &["red"],
        "주황" | "주황빛" | "오렌지" => &["orange"],
        "노랑" | "노란" | "옐로" | "옐로우" => &["yellow"],
        "초록" | "녹" | "녹색" | "그린" => &["green"],
        "연두" | "라임" => &["lime", "yellowish green"],
        "파랑" | "파란" | "블루" => &["blue"],
        "하늘" | "하늘색" | "스카이" => &["sky", "azure", "light blue"],
        "청록" | "터콰이즈" => &["turquoise", "teal", "aqua"],
        "남" | "남색" | "네이비" => &["dark blue", "navy"],
        "보라" | "보라색" | "퍼플" | "바이올렛" => &["purple", "violet", "lavender"],
        "자주" | "마젠타" => &["magenta"],
        "분홍" | "핑크" => &["pink"],
        "검정" | "검은" | "검" | "블랙" => &["black"],
        "흰" | "하양" | "하얀" | "화이트" | "흰색" => &["white"],
        "회" | "회색" | "그레이" | "회청" => &["gray", "grey"],
        "갈" | "갈색" | "브라운" => &["brown"],
        "베이지" | "황갈" => &["tan", "beige"],
        "살구" | "살색" => &["nougat", "flesh", "salmon", "coral"],
        "금" | "금색" | "골드" => &["gold"],
        "은" | "은색" | "실버" => &["silver"],
        "투명" => &["trans"],
        "올리브" => &["olive"],
        "형광" => &["neon", "fluorescent"],
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builtin_codes_are_unique() {
        let mut seen = std::collections::HashSet::new();
        for c in builtin() {
            assert!(seen.insert(c.code), "duplicate colour code {}", c.code);
        }
    }

    #[test]
    fn linear_conversion_brackets_srgb() {
        let white = Color { code: 15, rgb: [244, 244, 244], alpha: 255, material: Material::Solid };
        let black = Color { code: 0, rgb: [27, 42, 52], alpha: 255, material: Material::Solid };
        let grey = Color { rgb: [128, 128, 128], ..white };
        assert!(white.linear()[0] > 0.85);
        assert!(black.linear()[0] < 0.05);
        assert!(grey.linear()[0] > 0.2 && grey.linear()[0] < 0.24);
    }

    #[test]
    fn a_table_becomes_a_palette_without_the_meta_codes() {
        let table = litor_ldraw::ColorTable::parse(
            "\
0 // LDraw Solid Colours
0                              // LEGOID  21 - Bright Red
0 !COLOUR Red           CODE   4   VALUE #C91A09   EDGE #333333
0 // LDraw Internal Common Material Colours
0 !COLOUR Main_Colour   CODE  16   VALUE #FFFF80   EDGE #333333",
        );
        let palette = from_table(&table);
        assert_eq!(palette.len(), 1, "16 is not a colour you can paint with");
        assert_eq!(palette[0].code, 4);
        assert_eq!(palette[0].name, "Red");
        assert_eq!(palette[0].legoid, Some(21));
        assert_eq!(palette[0].lego_name.as_deref(), Some("Bright Red"));
        assert!(palette[0].tooltip().contains("LEGO 21 · Bright Red"));
    }

    fn swatch(code: u16, name: &str, rgb: [u8; 3], alpha: u8) -> PaletteColor {
        PaletteColor {
            code,
            name: name.to_owned(),
            lego_name: None,
            legoid: None,
            rgb,
            alpha,
            material: Material::Solid,
            group: ColorGroup::Solid,
        }
    }

    fn listed(colours: &[PaletteColor]) -> Vec<u16> {
        let mut all: Vec<&PaletteColor> = colours.iter().collect();
        all.sort_by_key(|c| c.rainbow_key());
        all.iter().map(|c| c.code).collect()
    }

    #[test]
    fn colours_list_red_orange_yellow_green_blue_navy_violet_black_grey_white() {
        let colours = [
            swatch(15, "White", [0xF2, 0xF3, 0xF2], 255),
            swatch(0, "Black", [0x05, 0x13, 0x1D], 255),
            swatch(72, "Dark_Bluish_Gray", [0x6C, 0x6E, 0x68], 255),
            swatch(22, "Purple", [0x81, 0x00, 0x7B], 255),
            swatch(272, "Dark_Blue", [0x0A, 0x34, 0x63], 255),
            swatch(1, "Blue", [0x00, 0x55, 0xBF], 255),
            swatch(2, "Green", [0x23, 0x78, 0x41], 255),
            swatch(14, "Yellow", [0xF2, 0xCD, 0x37], 255),
            swatch(25, "Orange", [0xFE, 0x8A, 0x18], 255),
            swatch(4, "Red", [0xC9, 0x1A, 0x09], 255),
        ];
        assert_eq!(listed(&colours), [4, 25, 14, 2, 1, 272, 22, 0, 72, 15]);
    }

    #[test]
    fn a_pink_sits_by_the_red_a_lighter_blue_before_a_darker_and_clear_after_solid() {
        let colours = [
            swatch(1, "Blue", [0x00, 0x55, 0xBF], 255),
            swatch(4, "Red", [0xC9, 0x1A, 0x09], 255),
            swatch(272, "Dark_Blue", [0x0A, 0x34, 0x63], 255),
            swatch(13, "Pink", [0xFF, 0x94, 0xC2], 255),
            swatch(43, "Trans_Light_Blue", [0x00, 0x55, 0xBF], 128),
        ];
        let order = listed(&colours);
        let at = |c: u16| order.iter().position(|x| *x == c).unwrap();
        assert!(at(13) < at(4), "pink beside red, before the orange end: {order:?}");
        assert!(at(1) < at(272), "blue before the dark blue: {order:?}");
        assert!(at(1) < at(43), "solid before clear of the same hue: {order:?}");
    }

    #[test]
    fn a_typed_search_finds_a_colour_by_its_name_its_code_or_a_korean_word() {
        let red = swatch(4, "Red", [0xC9, 0x1A, 0x09], 255);
        let navy = swatch(272, "Dark_Blue", [0x0A, 0x34, 0x63], 255);
        let clear = swatch(47, "Trans_Clear", [0xFC, 0xFC, 0xFC], 128);
        assert!(red.matches("") && red.matches("  "), "nothing typed shows everything");
        assert!(red.matches("red") && red.matches("RED") && !red.matches("blue"));
        assert!(red.matches("4") && navy.matches("272"), "by code");
        assert!(navy.matches("dark blue"), "an underscore is a space");
        assert!(red.matches("빨강") && red.matches("빨강색") && red.matches("레드"));
        assert!(navy.matches("남색") && navy.matches("파랑"), "a navy is a blue too");
        assert!(clear.matches("투명") && !red.matches("투명"));
        assert!(!red.matches("빨강 파랑"), "every word has to be found");
    }
}
