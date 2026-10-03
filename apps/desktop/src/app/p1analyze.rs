//! ANALYZE: weight by body and poses side by side — the app side of
//! `litor_build::stability`.

use std::collections::HashMap;

use litor_build::rig::LinkVerdict;
use litor_model::{PartInstanceId, Transform};

use super::LitorApp;

impl LitorApp {
    /// What the rig measured, for the connection graph. Clips, bars, balls
    /// and sockets are not connectors and cannot honestly be made into them,
    /// so this is how ANALYZE comes to know about them at all.
    pub(super) fn joined_links(&self) -> Vec<litor_build::analyze::Joined> {
        self.rig
            .links
            .iter()
            .filter(|l| matches!(l.verdict, LinkVerdict::Rigid | LinkVerdict::Joint | LinkVerdict::Locked))
            .map(|l| {
                let freedom = match l.verdict {
                    LinkVerdict::Joint => litor_snap::Freedom::Rotate,
                    _ => litor_snap::Freedom::Fixed,
                };
                (l.parts.0, l.parts.1, freedom)
            })
            .collect()
    }

    /// Weigh the model as built and in every saved pose (PRD §24).
    pub(super) fn compare_poses(&mut self) {
        let joined = self.joined_links();
        let model = self.workspace.model();
        let weigh = |moved: &HashMap<PartInstanceId, Transform>| {
            let shown = litor_build::posed::posed_model(model, moved);
            let view = litor_build::posed::View::of_posed(&self.catalog, &shown, moved.keys().copied().collect(), None);
            self.workspace.analyze_posed_with(&self.catalog, &view, &joined)
        };
        let reports = litor_build::stability::compare(model, &self.rig, &self.poses, &weigh);
        self.status = format!("Weighed {} pose(s).", reports.len().saturating_sub(1));
        self.pose_reports = Some((self.workspace.revision(), reports));
    }

    /// Each body's own centre of mass, for the heatmap.
    pub(super) fn body_lines(&self) -> Vec<litor_render::LineVertex> {
        if !(self.heatmap && self.tab == super::Tab::Analyze) {
            return Vec::new();
        }
        let mut out = Vec::new();
        for body in self.bodies.iter().take(24) {
            let c = glam::Vec3::from(body.centre);
            let r = 4.0 + body.mass_g.sqrt() * 2.0;
            let color = [1.0, 1.0, 1.0, 0.9];
            for axis in [glam::Vec3::X, glam::Vec3::Y, glam::Vec3::Z] {
                out.push(litor_render::LineVertex::new(c - axis * r, color));
                out.push(litor_render::LineVertex::new(c + axis * r, color));
            }
        }
        out
    }
}
