//! `LDConfig.ldr` colour table.
//!
//! The official colour definitions, replacing the hand-typed palette: name,
//! value, transparency, finish, the group the file files it under, and LEGO's
//! own name and number for the colour where the file records them.

use std::collections::HashMap;

/// Render class for a colour. §11.2 gives each its own shader treatment;
/// the prototype renderer currently distinguishes only opaque from blended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Material {
    Solid,
    Transparent,
    Pearlescent,
    Chrome,
    Metal,
    Rubber,
    /// Emissive — glow-in-the-dark and similar.
    Luminous,
    /// Flecks of a second colour suspended in the first.
    Glitter,
    /// Speckled finish — a second colour sprayed over the first.
    Speckle,
    /// Cloth: capes, sails, flags.
    Fabric,
    /// Cloudy plastic that light goes a little way into.
    Milky,
    /// Satin-finish trans plastic with a colour shift.
    Opalescent,
    /// Paint that glows a little in any light.
    Fluorescent,
}

impl Material {
    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Transparent => "Transparent",
            Self::Pearlescent => "Pearlescent",
            Self::Chrome => "Chrome",
            Self::Metal => "Metal",
            Self::Rubber => "Rubber",
            Self::Luminous => "Luminous",
            Self::Glitter => "Glitter",
            Self::Speckle => "Speckle",
            Self::Fabric => "Fabric",
            Self::Milky => "Milky",
            Self::Opalescent => "Opalescent",
            Self::Fluorescent => "Fluorescent",
        }
    }

    /// The finish a colour's section implies, where its own line says
    /// nothing more specific. `LDConfig.ldr` marks milky, opal and
    /// fluorescent colours only by where it files them.
    fn refined_by(self, group: Option<ColorGroup>) -> Self {
        match (self, group) {
            (Self::Solid | Self::Transparent, Some(ColorGroup::Milky)) => Self::Milky,
            (Self::Solid | Self::Transparent, Some(ColorGroup::Opalescent)) => Self::Opalescent,
            (Self::Solid | Self::Transparent, Some(ColorGroup::Fluorescent)) => Self::Fluorescent,
            (m, _) => m,
        }
    }
}

/// The section of `LDConfig.ldr` a colour is defined under.
///
/// The file groups its colours with `0 // LDraw <group> Colours` headers, and
/// that grouping is the one a colour picker wants: it is the official one, and
/// it separates the colours you build with from the ones you do not.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ColorGroup {
    Solid,
    Transparent,
    Chrome,
    Pearlescent,
    Metallic,
    Fluorescent,
    Milky,
    Glitter,
    Opalescent,
    Speckle,
    Modulex,
    Rubber,
    TransparentRubber,
    Fabric,
    Obsolete,
    /// Meta colours — `Main_Colour` (16), `Edge_Colour` (24), contact alloys.
    Internal,
}

impl ColorGroup {
    pub fn label(self) -> &'static str {
        match self {
            Self::Solid => "Solid",
            Self::Transparent => "Transparent",
            Self::Chrome => "Chrome",
            Self::Pearlescent => "Pearlescent",
            Self::Metallic => "Metallic",
            Self::Fluorescent => "Fluorescent",
            Self::Milky => "Milky",
            Self::Glitter => "Glitter",
            Self::Opalescent => "Opalescent",
            Self::Speckle => "Speckle",
            Self::Modulex => "Modulex",
            Self::Rubber => "Rubber",
            Self::TransparentRubber => "Trans Rubber",
            Self::Fabric => "Fabric",
            Self::Obsolete => "Obsolete",
            Self::Internal => "Internal",
        }
    }

    /// Whether the group belongs in a colour picker.
    ///
    /// `Internal` holds LDraw's own meta codes — 16 means "inherit from the
    /// caller", 24 "the edge colour" — which are not colours a part can be.
    /// `Obsolete` is a colour the library itself has retired; it still has to
    /// resolve, because old files reference it, but offering it would be
    /// offering a mistake.
    pub fn is_pickable(self) -> bool {
        !matches!(self, Self::Internal | Self::Obsolete)
    }

    /// Parse a `0 // LDraw <group> Colours` section header.
    fn from_header(line: &str) -> Option<Self> {
        let rest = line.trim_start_matches('0').trim();
        let name = rest.strip_prefix("// LDraw ")?.strip_suffix(" Colours")?;
        // Match the file's own wording. A header this does not know falls
        // through to the finish-derived group rather than a wrong one.
        Some(match name {
            "Solid" => Self::Solid,
            "Transparent" => Self::Transparent,
            "Chrome Plated" => Self::Chrome,
            "Pearlescent Plastic" => Self::Pearlescent,
            "Metallic Paint" => Self::Metallic,
            "Fluorescent Paint" => Self::Fluorescent,
            "Milky" => Self::Milky,
            "Glitter" => Self::Glitter,
            "Opalescent" => Self::Opalescent,
            "Speckle" => Self::Speckle,
            "Modulex" => Self::Modulex,
            "Rubber" => Self::Rubber,
            "Transparent Rubber" => Self::TransparentRubber,
            "Fabric" => Self::Fabric,
            "Obsolete" => Self::Obsolete,
            "Internal Common Material" => Self::Internal,
            _ => return None,
        })
    }

    /// Fallback for a colour defined outside any known section.
    fn from_material(material: Material, alpha: u8) -> Self {
        match material {
            Material::Chrome => Self::Chrome,
            Material::Pearlescent => Self::Pearlescent,
            Material::Metal => Self::Metallic,
            Material::Rubber if alpha < 255 => Self::TransparentRubber,
            Material::Rubber => Self::Rubber,
            Material::Glitter => Self::Glitter,
            Material::Speckle => Self::Speckle,
            Material::Fabric => Self::Fabric,
            Material::Milky => Self::Milky,
            Material::Opalescent => Self::Opalescent,
            Material::Fluorescent => Self::Fluorescent,
            _ if alpha < 255 => Self::Transparent,
            _ => Self::Solid,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct LdrawColor {
    pub code: u16,
    pub rgb: [u8; 3],
    pub edge: [u8; 3],
    /// 255 is opaque.
    pub alpha: u8,
    pub material: Material,
    pub group: ColorGroup,
    /// LEGO's own colour number, from the file's `LEGOID` comment.
    pub legoid: Option<u16>,
}

impl LdrawColor {
    /// Linear-space RGBA for the shader.
    pub fn linear(&self) -> [f32; 4] {
        let f = |c: u8| {
            let s = c as f32 / 255.0;
            if s <= 0.04045 { s / 12.92 } else { ((s + 0.055) / 1.055).powf(2.4) }
        };
        [f(self.rgb[0]), f(self.rgb[1]), f(self.rgb[2]), self.alpha as f32 / 255.0]
    }

    /// Whether the colour needs the blended pass.
    ///
    /// Transparency is the alpha, not the finish: glitter and milky colours
    /// carry `ALPHA` too, and a chrome colour never does.
    pub fn is_blended(&self) -> bool {
        self.alpha < 255
    }
}

/// What the file records about a colour beyond its value.
#[derive(Debug, Clone, Default)]
struct Names {
    /// LDraw's name, underscores turned back into spaces.
    ldraw: String,
    /// LEGO's own name for the colour, from the `LEGOID` comment.
    lego: Option<String>,
}

#[derive(Clone)]
pub struct ColorTable {
    colors: HashMap<u16, LdrawColor>,
    names: HashMap<u16, Names>,
    /// Definition order, which is the file's own ordering within each group.
    order: Vec<u16>,
}

impl ColorTable {
    /// Parse `LDConfig.ldr`.
    ///
    /// Lines look like:
    /// `0 !COLOUR Trans_Green CODE 34 VALUE #237841 EDGE #174F2B ALPHA 128`
    ///
    /// preceded by a comment carrying LEGO's number and name for the colour:
    /// `0    // LEGOID 36 - Bright Yellowish Green`
    pub fn parse(source: &str) -> Self {
        let mut colors = HashMap::new();
        let mut names = HashMap::new();
        let mut order = Vec::new();
        let mut group = None;
        let mut pending: Option<(Option<u16>, Option<String>)> = None;

        for line in source.lines() {
            let tokens: Vec<&str> = line.split_whitespace().collect();
            if tokens.first() != Some(&"0") {
                continue;
            }
            if let Some(found) = ColorGroup::from_header(line) {
                group = Some(found);
                continue;
            }
            if let Some(id) = parse_legoid(line) {
                pending = Some(id);
                continue;
            }
            if tokens.len() < 3 || !tokens[1].eq_ignore_ascii_case("!COLOUR") {
                continue;
            }
            let name = tokens[2];
            let value = |key: &str| {
                tokens
                    .iter()
                    .position(|t| t.eq_ignore_ascii_case(key))
                    .and_then(|i| tokens.get(i + 1))
                    .copied()
            };

            // The comment belongs to the colour that follows it, and only to
            // that one; a colour without a comment must not inherit the last.
            let (legoid, lego_name) = pending.take().unwrap_or((None, None));

            let Some(code) = value("CODE").and_then(|c| c.parse::<u16>().ok()) else { continue };
            let Some(rgb) = value("VALUE").and_then(parse_hex) else { continue };
            let edge = value("EDGE").and_then(parse_hex).unwrap_or([51, 51, 51]);
            let alpha = value("ALPHA")
                .and_then(|a| a.parse::<u16>().ok())
                .map_or(255, |a| a.min(255) as u8);

            let has = |key: &str| tokens.iter().any(|t| t.eq_ignore_ascii_case(key));
            // Order matters: a chrome or pearl colour can also carry ALPHA, and
            // the more specific finish is the useful classification.
            let material = if has("CHROME") {
                Material::Chrome
            } else if has("PEARLESCENT") {
                Material::Pearlescent
            } else if has("METAL") || has("METALLIC") {
                Material::Metal
            } else if has("RUBBER") {
                Material::Rubber
            } else if has("GLITTER") {
                Material::Glitter
            } else if has("SPECKLE") {
                Material::Speckle
            } else if has("FABRIC") {
                Material::Fabric
            } else if has("LUMINANCE") {
                Material::Luminous
            } else if alpha < 255 {
                Material::Transparent
            } else {
                Material::Solid
            };
            let material = material.refined_by(group);
            let group = group.unwrap_or_else(|| ColorGroup::from_material(material, alpha));

            if colors
                .insert(code, LdrawColor { code, rgb, edge, alpha, material, group, legoid })
                .is_none()
            {
                order.push(code);
            }
            names.insert(code, Names { ldraw: name.replace('_', " "), lego: lego_name });
        }

        Self { colors, names, order }
    }

    /// A minimal table for when `LDConfig.ldr` is unavailable.
    pub fn fallback() -> Self {
        let mut colors = HashMap::new();
        let mut names = HashMap::new();
        let mut order = Vec::new();
        for (code, name, rgb) in [
            (0u16, "Black", [27u8, 42, 52]),
            (4, "Red", [201, 26, 9]),
            (14, "Yellow", [245, 205, 47]),
            (15, "White", [244, 244, 244]),
            (71, "Light Bluish Gray", [163, 162, 164]),
            (72, "Dark Bluish Gray", [99, 95, 98]),
        ] {
            colors.insert(
                code,
                LdrawColor {
                    code,
                    rgb,
                    edge: [51, 51, 51],
                    alpha: 255,
                    material: Material::Solid,
                    group: ColorGroup::Solid,
                    legoid: None,
                },
            );
            names.insert(code, Names { ldraw: name.to_owned(), lego: None });
            order.push(code);
        }
        Self { colors, names, order }
    }

    pub fn len(&self) -> usize {
        self.colors.len()
    }

    pub fn is_empty(&self) -> bool {
        self.colors.is_empty()
    }

    pub fn get(&self, code: u16) -> Option<&LdrawColor> {
        self.colors.get(&code)
    }

    pub fn name(&self, code: u16) -> Option<&str> {
        self.names.get(&code).map(|n| n.ldraw.as_str())
    }

    /// LEGO's own name for the colour, where the file records one.
    pub fn lego_name(&self, code: u16) -> Option<&str> {
        self.names.get(&code).and_then(|n| n.lego.as_deref())
    }

    /// Look a colour up, falling back to a neutral grey for unknown codes so a
    /// stray code cannot make a part invisible.
    pub fn resolve(&self, code: u16) -> LdrawColor {
        self.colors.get(&code).copied().unwrap_or(LdrawColor {
            code,
            rgb: [150, 150, 150],
            edge: [51, 51, 51],
            alpha: 255,
            material: Material::Solid,
            group: ColorGroup::Solid,
            legoid: None,
        })
    }

    /// Every colour, in the order the file defines them.
    pub fn iter(&self) -> impl Iterator<Item = &LdrawColor> {
        self.order.iter().filter_map(|code| self.colors.get(code))
    }
}

fn parse_hex(token: &str) -> Option<[u8; 3]> {
    let hex = token.strip_prefix('#').or_else(|| token.strip_prefix("0x"))?;
    if hex.len() != 6 {
        return None;
    }
    Some([
        u8::from_str_radix(&hex[0..2], 16).ok()?,
        u8::from_str_radix(&hex[2..4], 16).ok()?,
        u8::from_str_radix(&hex[4..6], 16).ok()?,
    ])
}

/// Parse `0 // LEGOID 26 - Black`, returning LEGO's number and name.
///
/// The number is sometimes a pair (`109 / 355`), in which case the first is
/// the current one; the name after the dash is LEGO's own.
fn parse_legoid(line: &str) -> Option<(Option<u16>, Option<String>)> {
    let rest = line.trim_start_matches('0').trim();
    let body = rest.strip_prefix("// LEGOID")?.trim();
    let (ids, name) = match body.split_once(" - ") {
        Some((ids, name)) => (ids, Some(name.trim().to_owned())),
        None => (body, None),
    };
    let id = ids.split(['/', ' ']).find_map(|t| t.trim().parse::<u16>().ok());
    Some((id, name.filter(|n| !n.is_empty())))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Verbatim lines from the official LDConfig.ldr.
    const SAMPLE: &str = "\
0 // LDraw Solid Colours
0                              // LEGOID  26 - Black
0 !COLOUR Black         CODE   0   VALUE #1B2A34   EDGE #808080
0                              // LEGOID  23 - Bright Blue
0 !COLOUR Blue          CODE   1   VALUE #1E5AA8   EDGE #333333
0 // LDraw Transparent Colours
0 !COLOUR Trans_Green   CODE  34   VALUE #237841   EDGE #174F2B   ALPHA 128
0 // LDraw Chrome Plated Colours
0 !COLOUR Chrome_Gold   CODE 334   VALUE #BBA53D   EDGE #333333   CHROME
0 // LDraw Glitter Colours
0                              // LEGOID 114 - Transparent Medium Reddish-Violet w. Glitter 2%
0 !COLOUR Glitter_Trans_Dark_Pink CODE 114 VALUE #DF6695 EDGE #B9275F ALPHA 128 MATERIAL GLITTER VALUE #B92790 FRACTION 0.17
0 // LDraw Internal Common Material Colours
0 !COLOUR Main_Colour   CODE  16   VALUE #FFFF80   EDGE #333333
0 !COLOUR Glow_In_Dark  CODE  21   VALUE #E0FFB0   EDGE #333333   ALPHA 250   LUMINANCE 15
0 Not a colour line";

    #[test]
    fn parses_codes_values_and_names() {
        let t = ColorTable::parse(SAMPLE);
        assert_eq!(t.len(), 7);
        assert_eq!(t.get(1).unwrap().rgb, [0x1E, 0x5A, 0xA8]);
        assert_eq!(t.name(1), Some("Blue"));
        assert_eq!(t.name(34), Some("Trans Green"), "underscores become spaces");
    }

    #[test]
    fn alpha_marks_a_colour_transparent() {
        let t = ColorTable::parse(SAMPLE);
        let trans = t.get(34).unwrap();
        assert_eq!(trans.alpha, 128);
        assert_eq!(trans.material, Material::Transparent);
        assert!(trans.is_blended());

        let solid = t.get(0).unwrap();
        assert_eq!(solid.alpha, 255);
        assert_eq!(solid.material, Material::Solid);
        assert!(!solid.is_blended());
    }

    #[test]
    fn a_finish_keyword_beats_a_bare_alpha() {
        let t = ColorTable::parse(SAMPLE);
        assert_eq!(t.get(334).unwrap().material, Material::Chrome);
        // Glow-in-the-dark carries ALPHA 250 but is really a luminous finish.
        assert_eq!(t.get(21).unwrap().material, Material::Luminous);
        // Glitter carries ALPHA 128 and still has to reach the blended pass.
        let glitter = t.get(114).unwrap();
        assert_eq!(glitter.material, Material::Glitter);
        assert!(glitter.is_blended());
    }

    #[test]
    fn section_headers_group_the_colours_that_follow() {
        let t = ColorTable::parse(SAMPLE);
        assert_eq!(t.get(0).unwrap().group, ColorGroup::Solid);
        assert_eq!(t.get(34).unwrap().group, ColorGroup::Transparent);
        assert_eq!(t.get(334).unwrap().group, ColorGroup::Chrome);
        assert_eq!(t.get(114).unwrap().group, ColorGroup::Glitter);
        assert_eq!(t.get(16).unwrap().group, ColorGroup::Internal);
    }

    #[test]
    fn the_meta_codes_stay_out_of_a_picker() {
        // 16 means "whatever colour the caller asked for" — not a colour a
        // part can be painted.
        assert!(!ColorGroup::Internal.is_pickable());
        assert!(!ColorGroup::Obsolete.is_pickable());
        assert!(ColorGroup::Solid.is_pickable());
        assert!(ColorGroup::Rubber.is_pickable(), "tyres are real parts");
        assert!(ColorGroup::Fabric.is_pickable(), "so are capes");
    }

    #[test]
    fn legos_own_number_and_name_come_from_the_comment() {
        let t = ColorTable::parse(SAMPLE);
        assert_eq!(t.get(1).unwrap().legoid, Some(23));
        assert_eq!(t.lego_name(1), Some("Bright Blue"));
        // A colour with no comment of its own must not inherit the last one.
        assert_eq!(t.get(34).unwrap().legoid, None);
        assert_eq!(t.lego_name(34), None);
    }

    #[test]
    fn milky_opal_and_fluorescent_take_their_finish_from_their_section() {
        let source = "\
0 // LDraw Fluorescent Paint Colours
0 !COLOUR Fluorescent_Red_Ink CODE 332 VALUE #D06D4F EDGE #333333
0 // LDraw Milky Colours
0 !COLOUR Milky_White CODE 79 VALUE #EEEEEE EDGE #BABABA ALPHA 240
0 !COLOUR Glow_In_Dark_Opaque CODE 21 VALUE #E0FFB0 EDGE #B8FF4D ALPHA 245 LUMINANCE 15
0 // LDraw Opalescent Colours
0 !COLOUR Opal_Trans_Clear CODE 360 VALUE #FCFCFC EDGE #C9C9C9 ALPHA 240";
        let t = ColorTable::parse(source);
        assert_eq!(t.get(332).unwrap().material, Material::Fluorescent);
        assert_eq!(t.get(79).unwrap().material, Material::Milky);
        assert_eq!(t.get(21).unwrap().material, Material::Luminous, "its own LUMINANCE says more than its section");
        assert_eq!(t.get(360).unwrap().material, Material::Opalescent);
        assert!(t.get(79).unwrap().is_blended(), "still blended by its alpha");
    }

    #[test]
    fn a_paired_legoid_takes_the_first_number() {
        assert_eq!(
            parse_legoid("0    // LEGOID 109 / 355 - Trans Black IR"),
            Some((Some(109), Some("Trans Black IR".to_owned())))
        );
        // LEGO names a chrome colour without numbering it.
        assert_eq!(parse_legoid("0    // LEGO - Anti.Gold"), None, "not a LEGOID line");
        assert_eq!(parse_legoid("0 !COLOUR Black CODE 0 VALUE #1B2A34"), None);
    }

    #[test]
    fn iteration_follows_the_files_order() {
        let t = ColorTable::parse(SAMPLE);
        let codes: Vec<u16> = t.iter().map(|c| c.code).collect();
        assert_eq!(codes, vec![0, 1, 34, 334, 114, 16, 21]);
    }

    #[test]
    fn an_unknown_code_resolves_to_grey_rather_than_vanishing() {
        let t = ColorTable::parse(SAMPLE);
        assert!(t.get(9999).is_none());
        assert_eq!(t.resolve(9999).alpha, 255);
    }

    #[test]
    fn linear_conversion_brackets_srgb() {
        let t = ColorTable::parse(SAMPLE);
        assert!(t.get(0).unwrap().linear()[0] < 0.02, "black stays dark");
        assert!((t.get(34).unwrap().linear()[3] - 128.0 / 255.0).abs() < 1e-4);
    }

    #[test]
    fn malformed_hex_is_rejected_not_guessed_at() {
        assert_eq!(parse_hex("#1E5AA8"), Some([0x1E, 0x5A, 0xA8]));
        assert_eq!(parse_hex("1E5AA8"), None, "the hash is required");
        assert_eq!(parse_hex("#12345"), None);
        assert_eq!(parse_hex("#GGGGGG"), None);
    }
}
