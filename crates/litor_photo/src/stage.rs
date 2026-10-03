//! The stage: one model, placed as many times as a picture needs.
//!
//! A lineup of three poses, a colour-variant comparison, a turntable sheet
//! — every one of them is the same model several times over, each copy
//! standing somewhere else, posed its own way, in its own colours. PRD §34–36.
//!
//! **Instances are views, not copies.** Nothing here duplicates a part: an
//! instance is a transform, a pose name and some overrides, and the renderer
//! draws the one model's geometry through each. Editing the model edits every
//! instance on the stage.

use litor_model::PartInstanceId;
use serde::{Deserialize, Serialize};

/// One placement of the model on the stage.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StageInstance {
    pub name: String,
    /// Where it stands relative to where the model was built, in LDU.
    pub offset: [f32; 3],
    /// Turned about the vertical, in degrees.
    pub yaw_degrees: f32,
    /// A pose from the library by name; `None` is whatever the model is posed
    /// as now.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pose: Option<String>,
    #[serde(default = "yes")]
    pub visible: bool,
    /// Every part in one colour — a grey test print, a chrome special.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<u16>,
    /// One colour for another: the red version of a blue model.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub swaps: Vec<(u16, u16)>,
    /// Parts this instance leaves out.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hidden: Vec<PartInstanceId>,
}

fn yes() -> bool {
    true
}

impl StageInstance {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            offset: [0.0; 3],
            yaw_degrees: 0.0,
            pose: None,
            visible: true,
            color: None,
            swaps: Vec::new(),
            hidden: Vec::new(),
        }
    }

    /// Where the model's own frame goes for this instance: turned about the
    /// model's centre, then moved.
    pub fn transform(&self, pivot: glam::Vec3) -> glam::Mat4 {
        glam::Mat4::from_translation(glam::Vec3::from(self.offset) + pivot)
            * glam::Mat4::from_rotation_y(self.yaw_degrees.to_radians())
            * glam::Mat4::from_translation(-pivot)
    }

    /// The colour a part is drawn in.
    pub fn color_of(&self, color: u16) -> u16 {
        if let Some(all) = self.color {
            return all;
        }
        self.swaps.iter().find(|(from, _)| *from == color).map_or(color, |(_, to)| *to)
    }

    pub fn shows(&self, part: PartInstanceId) -> bool {
        self.visible && !self.hidden.contains(&part)
    }
}

/// How instances are set out by [`Stage::layout`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    /// The first instance alone, everything else put away.
    SingleHero,
    /// Side by side, all facing the camera.
    Lineup,
    /// Rows and columns, for a catalogue sheet.
    Grid,
    /// Four, turned a quarter each: front, side, back, side.
    Turntable,
}

impl Layout {
    pub const ALL: [Self; 4] = [Self::SingleHero, Self::Lineup, Self::Grid, Self::Turntable];

    pub fn label(self) -> &'static str {
        match self {
            Self::SingleHero => "Hero",
            Self::Lineup => "Lineup",
            Self::Grid => "Grid",
            Self::Turntable => "Turntable",
        }
    }
}

/// The model's instances, and whether the camera may move.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Stage {
    /// Never empty in use: [`Stage::instances`] makes the first one.
    #[serde(default)]
    pub instances: Vec<StageInstance>,
    /// The camera stays where it is: orbiting, framing and applying a shot
    /// leave it alone, so variants are compared in one composition (§38).
    #[serde(default)]
    pub camera_locked: bool,
}

impl Stage {
    /// The instances, with the model itself standing in when there are none.
    pub fn instances(&self) -> Vec<StageInstance> {
        if self.instances.is_empty() { vec![StageInstance::new("Main")] } else { self.instances.clone() }
    }

    /// Whether this stage draws anything but the model once, as built.
    pub fn is_plain(&self) -> bool {
        match self.instances.as_slice() {
            [] => true,
            [only] => *only == StageInstance { name: only.name.clone(), ..StageInstance::new("") },
            _ => false,
        }
    }

    /// Add a copy of instance `from`, or of the model when there is none,
    /// beside the rightmost one.
    pub fn add_copy(&mut self, from: Option<usize>, spacing: f32) -> usize {
        if self.instances.is_empty() {
            self.instances.push(StageInstance::new("Main"));
        }
        let source = from.and_then(|i| self.instances.get(i)).cloned().unwrap_or_else(|| self.instances[0].clone());
        let right = self.instances.iter().map(|i| i.offset[0]).fold(f32::MIN, f32::max);
        let mut copy = source;
        copy.offset[0] = right + spacing;
        copy.name = format!("Copy {}", self.instances.len());
        self.instances.push(copy);
        self.instances.len() - 1
    }

    /// Set the instances out. `size` is the model's footprint, X by Z, in
    /// LDU; the gap between instances is a fifth of the larger.
    ///
    /// Re-running a layout after adding an instance re-spaces them all, which
    /// is what "auto spacing" means once there are four instead of three.
    pub fn layout(&mut self, layout: Layout, size: (f32, f32)) {
        if self.instances.is_empty() {
            self.instances.push(StageInstance::new("Main"));
        }
        let gap = size.0.max(size.1) * 0.2;
        let (step_x, step_z) = (size.0 + gap, size.1 + gap);
        match layout {
            Layout::SingleHero => {
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    inst.visible = i == 0;
                    if i == 0 {
                        inst.offset = [0.0; 3];
                    }
                }
            }
            Layout::Lineup => {
                let n = self.instances.len() as f32;
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    inst.visible = true;
                    inst.offset = [(i as f32 - (n - 1.0) * 0.5) * step_x, 0.0, 0.0];
                }
            }
            Layout::Grid => {
                let columns = (self.instances.len() as f32).sqrt().ceil().max(1.0) as usize;
                let rows = self.instances.len().div_ceil(columns);
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    let (c, r) = ((i % columns) as f32, (i / columns) as f32);
                    inst.visible = true;
                    inst.offset = [
                        (c - (columns as f32 - 1.0) * 0.5) * step_x,
                        0.0,
                        (r - (rows as f32 - 1.0) * 0.5) * step_z,
                    ];
                }
            }
            Layout::Turntable => {
                while self.instances.len() < 4 {
                    self.add_copy(Some(0), 0.0);
                }
                let step = step_x.max(step_z);
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    inst.visible = i < 4;
                    inst.yaw_degrees = (i % 4) as f32 * 90.0;
                    inst.offset = [(i as f32 - 1.5) * step, 0.0, 0.0];
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use glam::Vec3;

    #[test]
    fn an_empty_stage_is_the_model_once() {
        let stage = Stage::default();
        assert_eq!(stage.instances().len(), 1);
        assert!(stage.is_plain());
        assert_eq!(stage.instances()[0].transform(Vec3::ZERO), glam::Mat4::IDENTITY);
    }

    #[test]
    fn a_lineup_is_centred_and_evenly_spaced() {
        let mut stage = Stage::default();
        stage.add_copy(None, 0.0);
        stage.add_copy(None, 0.0);
        stage.layout(Layout::Lineup, (100.0, 50.0));
        let xs: Vec<f32> = stage.instances.iter().map(|i| i.offset[0]).collect();
        assert_eq!(xs, vec![-120.0, 0.0, 120.0]);
        assert!(!stage.is_plain());
    }

    #[test]
    fn a_turntable_is_four_quarter_turns() {
        let mut stage = Stage::default();
        stage.layout(Layout::Turntable, (100.0, 100.0));
        let yaws: Vec<f32> = stage.instances.iter().map(|i| i.yaw_degrees).collect();
        assert_eq!(yaws, vec![0.0, 90.0, 180.0, 270.0]);
    }

    #[test]
    fn a_turned_instance_turns_about_the_model_not_the_origin() {
        let mut inst = StageInstance::new("x");
        inst.yaw_degrees = 180.0;
        let pivot = Vec3::new(100.0, 0.0, 0.0);
        let m = inst.transform(pivot);
        assert!((m.transform_point3(pivot) - pivot).length() < 1e-3, "the centre stays put");
    }

    #[test]
    fn colour_overrides_and_swaps() {
        let mut inst = StageInstance::new("x");
        inst.swaps = vec![(1, 4)];
        assert_eq!(inst.color_of(1), 4);
        assert_eq!(inst.color_of(2), 2);
        inst.color = Some(71);
        assert_eq!(inst.color_of(1), 71, "a whole-instance colour wins");
    }

    #[test]
    fn a_stage_survives_serialisation() {
        let mut stage = Stage::default();
        stage.add_copy(None, 80.0);
        stage.instances[1].pose = Some("Attack".into());
        stage.instances[1].hidden = vec![PartInstanceId(3)];
        stage.camera_locked = true;
        let json = serde_json::to_string(&stage).unwrap();
        assert_eq!(serde_json::from_str::<Stage>(&json).unwrap(), stage);
    }
}
