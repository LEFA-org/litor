//! A photograph you can come back to.
//!
//! A shot is everything a picture was taken with: where the camera stood, the
//! lens, the framing, the light, the backdrop, what was hidden and how the
//! model was posed. Applying one puts all of it back in a single gesture,
//! which is the whole point — a creator shooting a model takes six pictures of
//! it and wants to return to the third.
//!
//! **The pose is stored inline, not by reference.** A named pose can be
//! renamed, retuned or deleted after the shot was taken, and a shot that no
//! longer reproduces is worse than no shot. The cost is that the angles are
//! shaped like `rig::NamedPose` in two crates; that duplication is the price
//! of the layering rule (§15: `litor_build` must not depend on `litor_photo`)
//! and it is smaller than the bug it avoids.

use litor_model::PartInstanceId;
use serde::{Deserialize, Serialize};

use crate::Scene;

/// One saved photograph setup.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Shot {
    pub name: String,
    /// Camera, lens, framing, light, backdrop, exposure, export size and
    /// format — everything a photograph is except the model.
    pub scene: Scene,
    /// Joint angles, keyed by the two parts the joint is made of.
    ///
    /// The same key a pose library uses, and the only one that survives a
    /// re-rig: joints are numbered afresh every time the rig is worked out.
    pub pose: Vec<((PartInstanceId, PartInstanceId), [f32; 3])>,
    /// Parts this shot leaves out.
    pub hidden: Vec<PartInstanceId>,
    /// The stage it was taken on: every instance, its pose and its colours.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stage: Option<crate::stage::Stage>,
    /// When its image was last made, and of what model. Absent until the
    /// shot is first rendered or photographed, and in files from before it
    /// was kept.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub taken: Option<Taken>,
    /// The project's hero shot: the one picture that stands for the model,
    /// and what LEFA's cover starts from. At most one shot of a project is;
    /// see [`set_hero`].
    ///
    /// Written only when set, so a project without one saves the bytes it
    /// did before, and an older build that opens a newer file ignores the
    /// key and loses nothing but the mark — no schema bump, as with locks.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub hero: bool,
}

/// Which of `shots` is the hero shot, if any. The first marked, should a
/// hand-edited file mark more than one.
pub fn hero_of(shots: &[Shot]) -> Option<usize> {
    shots.iter().position(|s| s.hero)
}

/// Make shot `index` the hero shot and every other not; `None`, or an index
/// past the end, leaves none.
pub fn set_hero(shots: &mut [Shot], index: Option<usize>) {
    for (i, shot) in shots.iter_mut().enumerate() {
        shot.hero = Some(i) == index;
    }
}

/// When a shot's image was made, and of what.
///
/// The model is named by a hash of its content, handed in by the caller as a
/// plain number: this crate cannot see the build (§15) and does not need to.
/// A shot whose record names a different hash than the model has now was
/// taken of an older model, which is all "outdated" means.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Taken {
    /// The model's content hash then.
    pub model: u64,
    /// The document's saved revision then; 0 before its first save.
    #[serde(default)]
    pub revision: u64,
    /// When, in Unix seconds.
    #[serde(default)]
    pub at: u64,
    /// The builder saw it was outdated and kept the old image.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub kept: bool,
}

impl Taken {
    pub fn new(model: u64, revision: u64, at: u64) -> Self {
        Self { model, revision, at, kept: false }
    }
}

impl Shot {
    pub fn new(name: impl Into<String>, scene: Scene) -> Self {
        Self { name: name.into(), scene, pose: Vec::new(), hidden: Vec::new(), stage: None, taken: None, hero: false }
    }

    /// Whether its image is of a model other than the one hashing to `model`
    /// now. A shot never rendered is not outdated: it has no image.
    pub fn is_outdated(&self, model: u64) -> bool {
        self.taken.is_some_and(|t| t.model != model)
    }

    /// Sorted, so two saves of one shot write the same bytes.
    pub fn sorted(mut self) -> Self {
        self.pose.sort_by_key(|((a, b), _)| (a.0, b.0));
        self.hidden.sort_unstable();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_shot_survives_serialisation() {
        let shot = Shot {
            name: "hero".into(),
            scene: Scene::default(),
            pose: vec![((PartInstanceId(3), PartInstanceId(1)), [0.1, 0.2, 0.3])],
            hidden: vec![PartInstanceId(7)],
            stage: None,
            taken: None,
            hero: false,
        };
        let json = serde_json::to_string(&shot).expect("writes");
        assert!(!json.contains("taken"), "never rendered: nothing written");
        assert!(!json.contains("\"hero\":"), "not the hero: nothing written");
        let back: Shot = serde_json::from_str(&json).expect("reads");
        assert_eq!(back, shot);
    }

    #[test]
    fn when_a_shot_was_taken_survives_serialisation() {
        let mut shot = Shot::new("hero", Scene::default());
        shot.taken = Some(Taken::new(0xdead_beef_cafe_f00d, 14, 1_795_000_000));
        let json = serde_json::to_string(&shot).expect("writes");
        let back: Shot = serde_json::from_str(&json).expect("reads");
        assert_eq!(back, shot);
        assert!(!back.is_outdated(0xdead_beef_cafe_f00d));
        assert!(back.is_outdated(1), "the model changed since");

        let mut kept = shot.clone();
        kept.taken.as_mut().unwrap().kept = true;
        let back: Shot = serde_json::from_str(&serde_json::to_string(&kept).unwrap()).unwrap();
        assert!(back.taken.unwrap().kept);
    }

    #[test]
    fn a_shot_from_before_the_record_loads_without_one() {
        let mut old = serde_json::to_value(Shot::new("old", Scene::default())).expect("writes");
        old.as_object_mut().unwrap().remove("taken");
        let back: Shot = serde_json::from_value(old).expect("an old shot still reads");
        assert_eq!(back.taken, None);
        assert!(!back.is_outdated(42), "no image, nothing outdated");
        // A record written with only the hash, as a minimal writer would.
        let mut partial = serde_json::to_value(Shot::new("p", Scene::default())).unwrap();
        partial.as_object_mut().unwrap().insert("taken".into(), serde_json::json!({ "model": 7 }));
        let back: Shot = serde_json::from_value(partial).unwrap();
        assert_eq!(back.taken, Some(Taken::new(7, 0, 0)));
    }

    #[test]
    fn there_is_one_hero_at_most_and_it_survives_serialisation() {
        let mut shots: Vec<Shot> = (0..3).map(|i| Shot::new(format!("s{i}"), Scene::default())).collect();
        assert_eq!(hero_of(&shots), None);
        set_hero(&mut shots, Some(1));
        assert_eq!(hero_of(&shots), Some(1));
        set_hero(&mut shots, Some(2));
        assert_eq!(shots.iter().filter(|s| s.hero).count(), 1, "making another the hero unmakes the first");
        assert_eq!(hero_of(&shots), Some(2));
        let back: Vec<Shot> = serde_json::from_str(&serde_json::to_string(&shots).unwrap()).unwrap();
        assert_eq!(hero_of(&back), Some(2));
        set_hero(&mut shots, None);
        assert_eq!(hero_of(&shots), None);
        set_hero(&mut shots, Some(9));
        assert_eq!(hero_of(&shots), None, "past the end: none");
    }

    #[test]
    fn sorting_a_shot_is_stable() {
        let make = |pose: Vec<((PartInstanceId, PartInstanceId), [f32; 3])>| {
            Shot { name: "s".into(), scene: Scene::default(), pose, hidden: vec![], stage: None, taken: None, hero: false }.sorted()
        };
        let a = make(vec![
            ((PartInstanceId(5), PartInstanceId(2)), [0.0; 3]),
            ((PartInstanceId(1), PartInstanceId(9)), [0.0; 3]),
        ]);
        let b = make(vec![
            ((PartInstanceId(1), PartInstanceId(9)), [0.0; 3]),
            ((PartInstanceId(5), PartInstanceId(2)), [0.0; 3]),
        ]);
        assert_eq!(a.pose, b.pose);
    }
}
