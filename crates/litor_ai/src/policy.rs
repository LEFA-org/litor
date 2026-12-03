//! What the person has allowed: the switch, the consents, the model and the
//! cap. This is the part that lives in the preferences file.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What an online call is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Feature {
    /// Part identification from a photograph (09-04).
    PartPhoto,
    /// "Ask the AI to rephrase": a search sentence in, keywords out (09-03).
    PartSentence,
    /// The tiny text-only request behind "Check connection". Needs only the
    /// master switch: it sends a fixed word.
    Check,
    /// The Assistant understanding a request about the selected part of a
    /// model, from a summary the person approved.
    Assistant,
}

impl Feature {
    pub const ALL: [Self; 4] = [Self::PartPhoto, Self::PartSentence, Self::Check, Self::Assistant];

    /// The features that have a switch of their own on the AI page.
    pub const CONSENTED: [Self; 3] = [Self::PartPhoto, Self::PartSentence, Self::Assistant];

    /// Stable, for the settings and the audit log.
    pub fn key(self) -> &'static str {
        match self {
            Self::PartPhoto => "part-photo",
            Self::PartSentence => "part-sentence",
            Self::Check => "check",
            Self::Assistant => "assistant",
        }
    }

    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.key() == key)
    }

    /// Whether the feature needs a consent of its own besides the switch.
    pub fn needs_consent(self) -> bool {
        self != Self::Check
    }

    /// Whether each send is confirmed one by one (the person sees what goes
    /// and clicks Send), unless they ticked "for this session".
    pub fn per_send(self) -> bool {
        matches!(self, Self::PartPhoto | Self::Assistant)
    }

    /// The wording of what the feature sends, as the person agreed to it.
    /// Raise it when what is sent, or to whom, changes: every consent given
    /// to an older wording stops counting.
    pub fn wording_version(self) -> u32 {
        match self {
            // 2: the photo may now be sent a second time, with a sheet of
            // pictures of library parts and their names (`verify`).
            Self::PartPhoto => 2,
            _ => 1,
        }
    }
}

/// The preferences' part of Online AI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The master switch. Off until the person turns it on.
    pub online: bool,
    /// Feature key → the wording version agreed to.
    pub consents: BTreeMap<String, u32>,
    /// The Gemini model id.
    pub model: String,
    /// Requests a day, at most.
    pub daily_cap: u32,
}

/// The model Litor asks unless told otherwise. A stable, inexpensive,
/// image-capable one: see `docs/ai-part-search.md` for when it was checked.
pub const DEFAULT_MODEL: &str = "gemini-3.1-flash-lite";

/// Requests a day unless changed.
pub const DEFAULT_CAP: u32 = 30;

impl Default for Settings {
    fn default() -> Self {
        Self { online: false, consents: BTreeMap::new(), model: DEFAULT_MODEL.to_owned(), daily_cap: DEFAULT_CAP }
    }
}

impl Settings {
    /// Whether `feature` is agreed to, at its current wording.
    pub fn consented(&self, feature: Feature) -> bool {
        !feature.needs_consent() || self.consents.get(feature.key()) == Some(&feature.wording_version())
    }

    /// Record (or take back) the person's yes.
    pub fn consent(&mut self, feature: Feature, yes: bool) {
        if yes {
            self.consents.insert(feature.key().to_owned(), feature.wording_version());
        } else {
            self.consents.remove(feature.key());
        }
    }

    /// The model id, or the default when it is blank. Only characters a
    /// model id has, so it cannot change the request's path.
    pub fn model_id(&self) -> String {
        let id = self.model.trim();
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_')) {
            DEFAULT_MODEL.to_owned()
        } else {
            id.to_owned()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_starts_off_and_a_new_wording_voids_an_old_yes() {
        let mut s = Settings::default();
        assert!(!s.online);
        assert!(s.consents.is_empty());
        assert!(!s.consented(Feature::PartPhoto));
        assert!(s.consented(Feature::Check), "the check sends a fixed word");
        s.consent(Feature::PartPhoto, true);
        assert!(s.consented(Feature::PartPhoto));
        assert!(!s.consented(Feature::PartSentence), "each feature has its own");
        s.consents.insert("part-photo".into(), 0);
        assert!(!s.consented(Feature::PartPhoto), "an older wording does not count");
        s.consent(Feature::PartPhoto, false);
        assert!(s.consents.is_empty());
    }

    #[test]
    fn a_model_id_cannot_change_the_path() {
        let mut s = Settings::default();
        assert_eq!(s.model_id(), DEFAULT_MODEL);
        s.model = " gemini-x.1_y ".into();
        assert_eq!(s.model_id(), "gemini-x.1_y");
        for bad in ["a/b", "a?key=1", "../x", "a b", ""] {
            s.model = bad.into();
            assert_eq!(s.model_id(), DEFAULT_MODEL, "{bad:?}");
        }
    }

    #[test]
    fn it_reads_an_older_file_and_names_features_by_key() {
        let s: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(s, Settings::default());
        for f in Feature::ALL {
            assert_eq!(Feature::from_key(f.key()), Some(f));
        }
    }
}
