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
    /// Shown as built, ignoring whatever the model is posed as now.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub unposed: bool,
    /// Every part in one finish, whatever its colour says.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub material: Option<Finish>,
}

/// A finish an instance can be given wholesale (PRD §35).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Finish {
    Matte,
    Glossy,
    Metallic,
    Chrome,
    Pearl,
    Rubber,
    Satin,
    Glitter,
    Opal,
    Fabric,
    /// Glow-in-the-dark.
    Glow,
}

impl Finish {
    pub const ALL: [Self; 11] = [
        Self::Matte,
        Self::Satin,
        Self::Glossy,
        Self::Metallic,
        Self::Chrome,
        Self::Pearl,
        Self::Opal,
        Self::Glitter,
        Self::Rubber,
        Self::Fabric,
        Self::Glow,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Matte => "Matte",
            Self::Glossy => "Glossy",
            Self::Metallic => "Metallic",
            Self::Chrome => "Chrome",
            Self::Pearl => "Pearl",
            Self::Rubber => "Rubber",
            Self::Satin => "Satin",
            Self::Glitter => "Glitter",
            Self::Opal => "Opal",
            Self::Fabric => "Fabric",
            Self::Glow => "Glow",
        }
    }

    /// The renderer's material class for it.
    pub fn material(self) -> u32 {
        use litor_render::material;
        match self {
            // Matte plastic reads as rubber-rough; glossy as the usual ABS.
            Self::Matte | Self::Rubber => material::RUBBER,
            Self::Glossy => material::SOLID,
            Self::Metallic => material::METAL,
            Self::Chrome => material::CHROME,
            Self::Pearl => material::PEARL,
            Self::Satin => material::SATIN,
            Self::Glitter => material::GLITTER,
            Self::Opal => material::OPAL,
            Self::Fabric => material::FABRIC,
            Self::Glow => material::LUMINOUS,
        }
    }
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
            unposed: false,
            material: None,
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
    /// One instance per saved pose, in a grid. See [`Stage::pose_sheet`].
    PoseSheet,
    /// One instance per colour, the model's main colour swapped. See
    /// [`Stage::color_variants`].
    ColorVariants,
    /// As built beside a pose. See [`Stage::comparison`].
    Comparison,
    /// In a ring, each facing out: a display carousel.
    Ring,
    /// A shallow arc, every one turned toward the camera.
    Arc,
    /// A line running back from the front, each further off.
    Diagonal,
    /// The first in front, the rest in a row behind it.
    HeroGroup,
    /// Two rows, the back one between the gaps of the front: a group photo.
    Staggered,
    /// In pairs, each turned toward the other.
    FaceOff,
}

impl Layout {
    /// The ones that only arrange what is there.
    pub const ALL: [Self; 10] = [
        Self::SingleHero,
        Self::Lineup,
        Self::Grid,
        Self::Turntable,
        Self::Ring,
        Self::Arc,
        Self::Diagonal,
        Self::HeroGroup,
        Self::Staggered,
        Self::FaceOff,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::SingleHero => "Hero",
            Self::Lineup => "Lineup",
            Self::Grid => "Grid",
            Self::Turntable => "Turntable",
            Self::PoseSheet => "Pose sheet",
            Self::ColorVariants => "Colour variants",
            Self::Comparison => "Comparison",
            Self::Ring => "Ring",
            Self::Arc => "Arc",
            Self::Diagonal => "Diagonal",
            Self::HeroGroup => "Hero group",
            Self::Staggered => "Staggered",
            Self::FaceOff => "Face-off",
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
    /// The layout last used, so adding or removing an instance can lay them
    /// out again the same way.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<Layout>,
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
        self.layout = Some(layout);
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
            // These make their own instances; laid out again they are a grid
            // of whatever they made, or a lineup of two.
            Layout::PoseSheet | Layout::ColorVariants => {
                self.layout(Layout::Grid, size);
                self.layout = Some(layout);
            }
            Layout::Comparison => {
                self.layout(Layout::Lineup, size);
                self.layout = Some(layout);
            }
            Layout::Ring => {
                let n = self.instances.len();
                // Far enough out that neighbours on the ring are a step apart.
                let step = step_x.max(step_z);
                let radius = if n < 2 { 0.0 } else { step / (2.0 * (std::f32::consts::PI / n as f32).sin()) };
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    let angle = std::f32::consts::TAU * i as f32 / n as f32;
                    inst.visible = true;
                    inst.offset = [radius * angle.sin(), 0.0, radius * angle.cos()];
                    // The front turned outward, the first facing the camera.
                    inst.yaw_degrees = angle.to_degrees();
                }
            }
            Layout::Arc => {
                let n = self.instances.len();
                let step = step_x.max(step_z);
                // At most a third of a circle, so the ends still face the
                // camera more than each other.
                let span = (step * (n as f32 - 1.0)).max(0.0);
                let radius = (span / (std::f32::consts::TAU / 3.0)).max(step * 2.0);
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    let phi = if n < 2 { 0.0 } else { (i as f32 - (n as f32 - 1.0) * 0.5) * step / radius };
                    inst.visible = true;
                    // On a circle round a point in front, each turned to it.
                    inst.offset = [radius * phi.sin(), 0.0, radius - radius * phi.cos()];
                    inst.yaw_degrees = -phi.to_degrees();
                }
            }
            Layout::Diagonal => {
                let n = self.instances.len() as f32;
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    let t = i as f32 - (n - 1.0) * 0.5;
                    inst.visible = true;
                    inst.yaw_degrees = 0.0;
                    inst.offset = [t * step_x * 0.7, 0.0, -t * step_z];
                }
            }
            Layout::HeroGroup => {
                let behind = self.instances.len().saturating_sub(1) as f32;
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    inst.visible = true;
                    inst.yaw_degrees = 0.0;
                    inst.offset = if i == 0 {
                        [0.0, 0.0, step_z * 0.6]
                    } else {
                        [((i - 1) as f32 - (behind - 1.0) * 0.5) * step_x, 0.0, -step_z * 0.6]
                    };
                }
            }
            Layout::Staggered => {
                let front = self.instances.len().div_ceil(2);
                let back = self.instances.len() - front;
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    inst.visible = true;
                    inst.yaw_degrees = 0.0;
                    inst.offset = if i < front {
                        [(i as f32 - (front as f32 - 1.0) * 0.5) * step_x, 0.0, step_z * 0.5]
                    } else {
                        let j = (i - front) as f32;
                        [(j - (back as f32 - 1.0) * 0.5) * step_x, 0.0, -step_z * 0.5]
                    };
                }
            }
            Layout::FaceOff => {
                let pairs = self.instances.len().div_ceil(2) as f32;
                let gap = step_x.max(step_z);
                for (i, inst) in self.instances.iter_mut().enumerate() {
                    let (pair, left) = ((i / 2) as f32, i % 2 == 0);
                    inst.visible = true;
                    // Three-quarters toward each other, so the camera still
                    // sees both faces.
                    inst.yaw_degrees = if left { 60.0 } else { -60.0 };
                    inst.offset = [if left { -gap * 0.55 } else { gap * 0.55 }, 0.0, -(pair - (pairs - 1.0) * 0.5) * step_z * 1.2];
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

impl Stage {
    /// Lay out again in the last layout, after instances came or went.
    pub fn relayout(&mut self, size: (f32, f32)) {
        if let Some(layout) = self.layout {
            self.layout(layout, size);
        }
    }

    /// One instance per pose, named after it, in a grid.
    pub fn pose_sheet(&mut self, poses: &[String], size: (f32, f32)) {
        if poses.is_empty() {
            return;
        }
        self.instances = poses
            .iter()
            .map(|name| StageInstance { pose: Some(name.clone()), ..StageInstance::new(name.clone()) })
            .collect();
        self.layout(Layout::PoseSheet, size);
    }

    /// The model once in its own colours, then once per colour with its
    /// main colour swapped for it.
    pub fn color_variants(&mut self, main: u16, colors: &[u16], size: (f32, f32)) {
        let mut instances = vec![StageInstance::new("Original")];
        for (i, c) in colors.iter().filter(|c| **c != main).enumerate() {
            instances.push(StageInstance { swaps: vec![(main, *c)], ..StageInstance::new(format!("Variant {}", i + 1)) });
        }
        self.instances = instances;
        self.layout(Layout::ColorVariants, size);
    }

    /// The model as built beside the model in a pose.
    pub fn comparison(&mut self, pose: Option<String>, size: (f32, f32)) {
        self.instances = vec![
            StageInstance { unposed: true, ..StageInstance::new("As built") },
            StageInstance { pose: pose.clone(), ..StageInstance::new(pose.unwrap_or_else(|| "Posed".into())) },
        ];
        self.layout(Layout::Comparison, size);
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
    fn a_pose_sheet_is_one_instance_per_pose_and_relays_out() {
        let mut stage = Stage::default();
        let poses: Vec<String> = ["Attack", "Flying", "Kneel", "Rest"].map(String::from).to_vec();
        stage.pose_sheet(&poses, (100.0, 100.0));
        assert_eq!(stage.instances.len(), 4);
        assert_eq!(stage.instances[2].pose.as_deref(), Some("Kneel"));
        let zs: std::collections::HashSet<i32> = stage.instances.iter().map(|i| i.offset[2] as i32).collect();
        assert_eq!(zs.len(), 2, "two rows of two");
        stage.add_copy(Some(0), 0.0);
        stage.relayout((100.0, 100.0));
        assert_eq!(stage.layout, Some(Layout::PoseSheet), "remembers what it was");
        let xs: Vec<i32> = stage.instances.iter().map(|i| i.offset[0] as i32).collect();
        assert!(xs.windows(2).any(|w| w[0] != w[1]));
    }

    #[test]
    fn colour_variants_swap_the_main_colour_and_skip_it() {
        let mut stage = Stage::default();
        stage.color_variants(4, &[4, 1, 14], (100.0, 50.0));
        assert_eq!(stage.instances.len(), 3, "the original and two others");
        assert_eq!(stage.instances[1].color_of(4), 1);
        assert_eq!(stage.instances[2].color_of(4), 14);
    }

    #[test]
    fn a_comparison_is_as_built_beside_the_pose() {
        let mut stage = Stage::default();
        stage.comparison(Some("Attack".into()), (100.0, 50.0));
        assert!(stage.instances[0].unposed);
        assert_eq!(stage.instances[1].pose.as_deref(), Some("Attack"));
        assert!(stage.instances[0].offset[0] < stage.instances[1].offset[0]);
    }

    fn staged(n: usize, layout: Layout) -> Stage {
        let mut stage = Stage::default();
        for _ in 1..n {
            stage.add_copy(None, 0.0);
        }
        stage.layout(layout, (100.0, 60.0));
        stage
    }

    /// Where the model's front points, for an instance: +Z turned by yaw.
    fn facing(inst: &StageInstance) -> Vec3 {
        let yaw = inst.yaw_degrees.to_radians();
        Vec3::new(yaw.sin(), 0.0, yaw.cos())
    }

    #[test]
    fn no_new_layout_puts_two_instances_in_one_place() {
        for layout in [Layout::Ring, Layout::Arc, Layout::Diagonal, Layout::HeroGroup, Layout::Staggered, Layout::FaceOff] {
            for n in 1..=7 {
                let stage = staged(n, layout);
                assert_eq!(stage.instances.len(), n, "{layout:?} keeps what is there");
                assert!(stage.instances.iter().all(|i| i.visible));
                for (a, i) in stage.instances.iter().enumerate() {
                    for j in &stage.instances[a + 1..] {
                        let d = Vec3::from(i.offset).distance(Vec3::from(j.offset));
                        // Never nearer than the model's smaller side.
                        assert!(d >= 60.0 - 1e-3, "{layout:?} with {n}: {d}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_ring_faces_out_and_starts_facing_the_camera() {
        let stage = staged(6, Layout::Ring);
        let r0 = Vec3::from(stage.instances[0].offset).length();
        for inst in &stage.instances {
            let at = Vec3::from(inst.offset);
            assert!((at.length() - r0).abs() < 1e-2, "all on one circle");
            assert!(facing(inst).dot(at.normalize()) > 0.99, "facing out");
        }
        assert!(stage.instances[0].offset[2] > 0.0 && stage.instances[0].yaw_degrees.abs() < 1e-3);
    }

    #[test]
    fn an_arc_turns_everyone_to_one_point_in_front() {
        let stage = staged(5, Layout::Arc);
        let middle = &stage.instances[2];
        assert!(middle.yaw_degrees.abs() < 1e-3 && Vec3::from(middle.offset).length() < 1e-3, "the middle one stays put");
        // Every one faces the same point on the camera's side.
        let centre_z = stage.instances.iter().map(|i| {
            let at = Vec3::from(i.offset);
            let f = facing(i);
            // Where its line of sight crosses x = 0.
            if f.x.abs() < 1e-4 { f32::NAN } else { at.z + f.z * (-at.x / f.x) }
        });
        let zs: Vec<f32> = centre_z.filter(|z| z.is_finite()).collect();
        assert!(zs.windows(2).all(|w| (w[0] - w[1]).abs() < 1e-2), "{zs:?}");
        assert!(zs[0] > 0.0, "in front, toward the camera");
    }

    #[test]
    fn a_hero_stands_in_front_of_its_group() {
        let stage = staged(4, Layout::HeroGroup);
        let hero = stage.instances[0].offset[2];
        assert!(stage.instances[1..].iter().all(|i| i.offset[2] < hero));
        assert_eq!(stage.instances[0].offset[0], 0.0);
    }

    #[test]
    fn a_face_off_turns_each_pair_toward_each_other() {
        let stage = staged(2, Layout::FaceOff);
        let (a, b) = (&stage.instances[0], &stage.instances[1]);
        let towards = (Vec3::from(b.offset) - Vec3::from(a.offset)).normalize();
        assert!(facing(a).dot(towards) > 0.5 && facing(b).dot(-towards) > 0.5);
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
