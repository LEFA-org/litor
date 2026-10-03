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
        let base = if palette.name.trim().is_empty() { "Palette".to_owned() } else { palette.name.trim().to_owned() };
        let mut name = base.clone();
        let mut n = 2;
        while self.custom.iter().any(|p| p.name == name) {
            name = format!("{base} {n}");
            n += 1;
        }
        palette.name = name;
        self.custom.push(palette);
        self.custom.len() - 1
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
