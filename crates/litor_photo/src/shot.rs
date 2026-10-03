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
}

impl Shot {
    pub fn new(name: impl Into<String>, scene: Scene) -> Self {
        Self { name: name.into(), scene, pose: Vec::new(), hidden: Vec::new(), stage: None }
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
        };
        let json = serde_json::to_string(&shot).expect("writes");
        let back: Shot = serde_json::from_str(&json).expect("reads");
        assert_eq!(back, shot);
    }

    #[test]
    fn sorting_a_shot_is_stable() {
        let make = |pose: Vec<((PartInstanceId, PartInstanceId), [f32; 3])>| {
            Shot { name: "s".into(), scene: Scene::default(), pose, hidden: vec![], stage: None }.sorted()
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
