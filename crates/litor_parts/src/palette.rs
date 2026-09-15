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
}
