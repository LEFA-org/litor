//! Palettes: the parts and colours a builder keeps reaching for. PRD §9.
//!
//! Four kinds, from the most automatic to the most deliberate:
//!
//! * the **project** palette — whatever this model is already made of;
//! * **recent** — the last parts picked, newest first;
//! * **favourites** — pinned by hand;
//! * **custom** palettes — named lists, made from a selection or read from a
//!   model file, which is how an official set becomes a palette.
//!
//! Everything but the project palette outlives the document, so it lives in
//! the preferences, and names parts by designation: a part index means
//! nothing after the library is rescanned.

use serde::{Deserialize, Serialize};

/// How many recent parts are kept.
pub const RECENT: usize = 16;

/// A named list of parts and colours.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CustomPalette {
    pub name: String,
    pub parts: Vec<String>,
    pub colors: Vec<u16>,
}

impl CustomPalette {
    /// Add a part, or take it out. Returns whether it is in now.
    pub fn toggle_part(&mut self, designation: &str) -> bool {
        toggle(&mut self.parts, designation.to_owned())
    }

    pub fn toggle_color(&mut self, code: u16) -> bool {
        toggle(&mut self.colors, code)
    }

    /// Add whatever is not there yet, keeping the order it already has.
    pub fn merge(&mut self, parts: impl IntoIterator<Item = String>, colors: impl IntoIterator<Item = u16>) -> usize {
        let before = self.parts.len() + self.colors.len();
        for p in parts {
            if !self.parts.contains(&p) {
                self.parts.push(p);
            }
        }
        for c in colors {
            if !self.colors.contains(&c) {
                self.colors.push(c);
            }
        }
        self.parts.len() + self.colors.len() - before
    }

    /// As a file another builder can import.
    pub fn to_file(&self) -> String {
        let file = PaletteFile { litor_palette: FILE_VERSION, palette: self.clone() };
        serde_json::to_string_pretty(&file).expect("a palette serialises")
    }

    pub fn from_file(text: &str) -> Result<Self, String> {
        let file: PaletteFile = serde_json::from_str(text).map_err(|e| crate::i18n::tf("not a palette file ({e})", &[("e", &e)]))?;
        if file.litor_palette > FILE_VERSION {
            return Err(crate::i18n::tf("made by a newer Litor (palette format {n})", &[("n", &file.litor_palette)]));
        }
        Ok(file.palette)
    }
}

/// The palette file's own version.
const FILE_VERSION: u32 = 1;

#[derive(Serialize, Deserialize)]
struct PaletteFile {
    litor_palette: u32,
    palette: CustomPalette,
}

fn toggle<T: PartialEq>(list: &mut Vec<T>, item: T) -> bool {
    if let Some(at) = list.iter().position(|x| *x == item) {
        list.remove(at);
        false
    } else {
        list.push(item);
        true
    }
}

/// Move an item from one place in a list to another, if both are in it.
pub fn reorder<T>(list: &mut Vec<T>, from: usize, to: usize) -> bool {
    if from >= list.len() || to >= list.len() || from == to {
        return false;
    }
    let item = list.remove(from);
    list.insert(to, item);
    true
}

/// Whether a part matches what is typed in the palette's filter: every word
/// somewhere in its designation or its description, any case.
pub fn matches(query: &str, designation: &str, description: &str) -> bool {
    let haystack = format!("{designation} {description}").to_lowercase();
    query.split_whitespace().all(|word| haystack.contains(&word.to_lowercase()))
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Palettes {
    pub favourites: Vec<String>,
    pub favourite_colors: Vec<u16>,
    pub recent: Vec<String>,
    pub custom: Vec<CustomPalette>,
}

impl Palettes {
    /// Put a part at the front of the recent list.
    pub fn used(&mut self, designation: &str) {
        self.recent.retain(|d| d != designation);
        self.recent.insert(0, designation.to_owned());
        self.recent.truncate(RECENT);
    }

    /// Pin a part, or unpin it. Returns whether it is pinned now.
    pub fn toggle_favourite(&mut self, designation: &str) -> bool {
        if let Some(at) = self.favourites.iter().position(|d| d == designation) {
            self.favourites.remove(at);
            false
        } else {
            self.favourites.push(designation.to_owned());
            true
        }
    }

    pub fn toggle_favourite_color(&mut self, code: u16) -> bool {
        if let Some(at) = self.favourite_colors.iter().position(|c| *c == code) {
            self.favourite_colors.remove(at);
            false
        } else {
            self.favourite_colors.push(code);
            true
        }
    }

    pub fn is_favourite(&self, designation: &str) -> bool {
        self.favourites.iter().any(|d| d == designation)
    }

    /// Add a palette under a name nothing else has.
    pub fn add_custom(&mut self, mut palette: CustomPalette) -> usize {
        palette.name = self.free_name(&palette.name, None);
        self.custom.push(palette);
        self.custom.len() - 1
    }

    /// A name no palette but `except` has, from what was asked for.
    fn free_name(&self, wanted: &str, except: Option<usize>) -> String {
        let base = if wanted.trim().is_empty() { crate::i18n::t("Palette").to_owned() } else { wanted.trim().to_owned() };
        let taken = |name: &str| self.custom.iter().enumerate().any(|(i, p)| Some(i) != except && p.name == name);
        let mut name = base.clone();
        let mut n = 2;
        while taken(&name) {
            name = format!("{base} {n}");
            n += 1;
        }
        name
    }

    /// Rename a palette, numbering the name if another has it.
    pub fn rename_custom(&mut self, index: usize, name: &str) -> Option<String> {
        let name = self.free_name(name, Some(index));
        let palette = self.custom.get_mut(index)?;
        palette.name = name.clone();
        Some(name)
    }

    /// A copy beside it, named after it.
    pub fn duplicate_custom(&mut self, index: usize) -> Option<usize> {
        let mut copy = self.custom.get(index)?.clone();
        copy.name = crate::i18n::tf("{name} copy", &[("name", &copy.name)]);
        let at = index + 1;
        copy.name = self.free_name(&copy.name, None);
        self.custom.insert(at, copy);
        Some(at)
    }
}

/// What a model is made of: parts and colours, most used first, ties by
/// designation and code so the order is the same every time.
pub fn of_model(
    model: &litor_model::Model,
    designation: &impl Fn(litor_model::PartId) -> String,
) -> (Vec<(String, usize)>, Vec<(u16, usize)>) {
    use std::collections::HashMap;
    let mut parts: HashMap<String, usize> = HashMap::new();
    let mut colors: HashMap<u16, usize> = HashMap::new();
    for inst in model.iter() {
        *parts.entry(designation(inst.part)).or_default() += 1;
        *colors.entry(inst.color).or_default() += 1;
    }
    let mut parts: Vec<_> = parts.into_iter().collect();
    parts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let mut colors: Vec<_> = colors.into_iter().collect();
    colors.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    (parts, colors)
}

/// A palette from a model: every distinct part and colour in it.
pub fn from_model(
    name: &str,
    model: &litor_model::Model,
    designation: &impl Fn(litor_model::PartId) -> String,
) -> CustomPalette {
    let (parts, colors) = of_model(model, designation);
    CustomPalette {
        name: name.to_owned(),
        parts: parts.into_iter().map(|(d, _)| d).collect(),
        colors: colors.into_iter().map(|(c, _)| c).collect(),
    }
}

/// Whether a part is known to be made in a colour. `None` when nobody
/// knows — no availability data for the part — which is not a "no".
pub fn made_in(catalog: &litor_parts::Catalog, part: litor_model::PartId, color: u16) -> Option<bool> {
    match catalog.colors_for(part) {
        Some((codes, litor_parts::availability::Source::Exact)) => Some(codes.contains(&color)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recent_is_newest_first_without_repeats_and_bounded() {
        let mut p = Palettes::default();
        for i in 0..20 {
            p.used(&format!("{i}"));
        }
        p.used("5");
        assert_eq!(p.recent.len(), RECENT);
        assert_eq!(p.recent[0], "5");
        assert_eq!(p.recent.iter().filter(|d| *d == "5").count(), 1);
    }

    #[test]
    fn a_favourite_toggles() {
        let mut p = Palettes::default();
        assert!(p.toggle_favourite("3001"));
        assert!(p.is_favourite("3001"));
        assert!(!p.toggle_favourite("3001"));
        assert!(!p.is_favourite("3001"));
    }

    #[test]
    fn custom_palette_names_stay_distinct() {
        let mut p = Palettes::default();
        p.add_custom(CustomPalette { name: "Castle".into(), ..Default::default() });
        p.add_custom(CustomPalette { name: "Castle".into(), ..Default::default() });
        p.add_custom(CustomPalette::default());
        let names: Vec<&str> = p.custom.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Castle", "Castle 2", "Palette"]);
    }

    #[test]
    fn a_custom_palette_takes_and_gives_back_single_items() {
        let mut c = CustomPalette { name: "Castle".into(), parts: vec!["3001".into()], colors: vec![71] };
        assert!(c.toggle_part("3004"));
        assert!(!c.toggle_part("3001"));
        assert_eq!(c.parts, vec!["3004"]);
        assert!(!c.toggle_color(71));
        assert_eq!(c.merge(["3004".to_owned(), "3010".to_owned()], [72, 72]), 2, "one new part, one new colour");
        assert_eq!(c.parts, vec!["3004", "3010"]);
        assert_eq!(c.colors, vec![72]);
    }

    #[test]
    fn renaming_and_duplicating_keep_names_distinct() {
        let mut p = Palettes::default();
        p.add_custom(CustomPalette { name: "Castle".into(), ..Default::default() });
        p.add_custom(CustomPalette { name: "Space".into(), ..Default::default() });
        assert_eq!(p.rename_custom(1, "Castle").as_deref(), Some("Castle 2"));
        assert_eq!(p.rename_custom(0, "Castle").as_deref(), Some("Castle"), "its own name is not taken from itself");
        assert_eq!(p.duplicate_custom(0), Some(1));
        let names: Vec<&str> = p.custom.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, vec!["Castle", "Castle copy", "Castle 2"]);
        assert_eq!(p.duplicate_custom(9), None);
    }

    #[test]
    fn favourites_reorder() {
        let mut list = vec!["a", "b", "c"];
        assert!(reorder(&mut list, 2, 0));
        assert_eq!(list, vec!["c", "a", "b"]);
        assert!(!reorder(&mut list, 0, 3));
        assert!(!reorder(&mut list, 1, 1));
    }

    #[test]
    fn a_palette_file_round_trips_and_refuses_what_it_is_not() {
        let c = CustomPalette { name: "Castle".into(), parts: vec!["3001".into()], colors: vec![71, 72] };
        assert_eq!(CustomPalette::from_file(&c.to_file()), Ok(c));
        assert!(CustomPalette::from_file("{\"parts\": []}").is_err());
        assert!(CustomPalette::from_file("{\"litor_palette\": 99, \"palette\": {\"name\":\"x\",\"parts\":[],\"colors\":[]}}")
            .unwrap_err()
            .contains("newer"));
    }

    #[test]
    fn the_filter_wants_every_word() {
        assert!(matches("brick 2", "3001", "Brick 2 x 4"));
        assert!(matches("", "3001", "Brick 2 x 4"));
        assert!(matches("3001", "3001", "Brick 2 x 4"));
        assert!(!matches("plate", "3001", "Brick 2 x 4"));
    }

    #[test]
    fn a_model_palette_is_most_used_first() {
        use litor_model::{Model, Orientation, PartId, PartInstance, Pos, StepId};
        let mut m = Model::new();
        for (part, color) in [(1u16, 4u16), (2, 4), (2, 1), (2, 4)] {
            let id = m.allocate_id();
            m.insert(PartInstance::on_grid(id, PartId(part), color, Pos::new(0, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        }
        let (parts, colors) = of_model(&m, &|p| format!("p{}", p.0));
        assert_eq!(parts, vec![("p2".to_owned(), 3), ("p1".to_owned(), 1)]);
        assert_eq!(colors, vec![(4, 3), (1, 1)]);
    }
}
