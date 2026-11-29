//! Reference images in the viewport — the app side of `crate::reference`.

use glam::Vec3;

use super::{LitorApp, Tab};
use crate::i18n::{t, tf};
use crate::reference::{Plane, ReferenceImage};
use crate::ui::build::ReferenceAction;

/// Large pictures are scaled down to this on their longer side: a reference
/// is looked at, not printed.
const MAX_SIDE: u32 = 2048;

impl LitorApp {
    pub(super) fn reference_panel(&mut self, ui: &mut egui::Ui) {
        let measured = self.reference_measure.as_ref().and_then(|(_, points)| match points.as_slice() {
            [a, b] => Some(a.distance(*b)),
            _ => None,
        });
        let before = self.references.clone();
        let action =
            crate::ui::build::reference(ui, &self.chrome, &mut self.build_draft, &mut self.references, measured);
        if self.references != before {
            self.touched();
        }
        match action {
            Some(ReferenceAction::Load(plane)) => self.load_reference(plane),
            Some(ReferenceAction::Clear(plane)) => {
                self.references.set(plane, None);
                self.renderer.set_decal_image(&self.device, &self.queue, plane as usize, None);
                self.touched();
            }
            Some(ReferenceAction::Measure(plane)) => {
                self.reference_measure = Some((plane, Vec::new()));
                self.status = t("Click the first of two points on the image.").into();
            }
            Some(ReferenceAction::Calibrate(plane)) => {
                let real = self.build_draft.reference_known * litor_model::LDU_PER_STUD;
                if let (Some(m), Some(img)) = (measured, self.references.slot_mut(plane))
                    && img.calibrate(m, real)
                {
                    self.status = tf(
                        "Scaled — the image is {studs} studs wide.",
                        &[("studs", &format!("{:.1}", img.width / litor_model::LDU_PER_STUD))],
                    );
                    self.reference_measure = None;
                    self.touched();
                }
            }
            None => {}
        }
    }

    fn load_reference(&mut self, plane: Plane) {
        let Some(path) = rfd::FileDialog::new().add_filter(t("Image"), &["png", "jpg", "jpeg"]).pick_file() else {
            return;
        };
        match self.upload_reference(plane, &path) {
            Ok(pixels) => {
                let image = ReferenceImage::new(plane, path.to_string_lossy().into_owned(), pixels);
                self.references.set(plane, Some(image));
                self.touched();
                self.status = tf("{plane} image loaded.", &[("plane", &plane.label())]);
            }
            Err(e) => self.status = tf("Could not read {path} — {e}", &[("path", &path.display()), ("e", &e)]),
        }
    }

    /// Decode an image file and hand it to the renderer. Returns its size in
    /// pixels as the file has it.
    fn upload_reference(&mut self, plane: Plane, path: &std::path::Path) -> Result<(u32, u32), String> {
        let decoded = image::ImageReader::open(path)
            .map_err(|e| e.to_string())?
            .with_guessed_format()
            .map_err(|e| e.to_string())?
            .decode()
            .map_err(|e| e.to_string())?;
        let size = (decoded.width(), decoded.height());
        let decoded = if size.0.max(size.1) > MAX_SIDE {
            decoded.resize(MAX_SIDE, MAX_SIDE, image::imageops::FilterType::Triangle)
        } else {
            decoded
        };
        let rgba = decoded.to_rgba8();
        self.renderer.set_decal_image(
            &self.device,
            &self.queue,
            plane as usize,
            Some((rgba.as_raw(), rgba.width(), rgba.height())),
        );
        Ok(size)
    }

    /// Read every image a document names back from disk.
    pub(super) fn reload_references(&mut self) {
        for plane in Plane::ALL {
            self.renderer.set_decal_image(&self.device, &self.queue, plane as usize, None);
            let Some(path) = self.references.slot(plane).map(|i| std::path::PathBuf::from(&i.path)) else { continue };
            if let Err(e) = self.upload_reference(plane, &path) {
                self.status = tf("Reference image {path} is missing — {e}", &[("path", &path.display()), ("e", &e)]);
            }
        }
    }

    /// Where each image sits this frame. Only while building: a reference is
    /// scaffolding, and a photograph must not have it in.
    pub(super) fn place_references(&mut self) {
        let show = matches!(self.tab, Tab::Build | Tab::Pose);
        for plane in Plane::ALL {
            let quad = self
                .references
                .slot(plane)
                .filter(|img| show && img.visible)
                .map(|img| (img.corners(), img.opacity));
            self.renderer.set_decal_quad(plane as usize, quad);
        }
    }

    /// A click while measuring: a point on the image's plane. Returns whether
    /// the click was taken.
    pub(super) fn reference_click(&mut self, ray: &litor_build::Ray) -> bool {
        let Some((plane, points)) = self.reference_measure.as_mut() else { return false };
        let Some(img) = self.references.slot(*plane) else {
            self.reference_measure = None;
            return false;
        };
        let (at, normal) = img.plane_through();
        let Some(hit) = super::plane_hit(ray, at, normal) else { return true };
        if points.len() >= 2 {
            points.clear();
        }
        points.push(hit);
        self.status = match points.as_slice() {
            [_] => t("Now the second point.").into(),
            [a, b] => tf(
                "{studs} studs apart as placed — type the real length and Apply.",
                &[("studs", &format!("{:.1}", a.distance(*b) / litor_model::LDU_PER_STUD))],
            ),
            _ => String::new(),
        };
        true
    }

    /// The points being measured, drawn as crosses.
    pub(super) fn reference_lines(&self) -> Vec<litor_render::LineVertex> {
        let Some((_, points)) = &self.reference_measure else { return Vec::new() };
        let color = crate::theme::line(crate::theme::viewport::MEASURE, 1.0);
        let mut out = Vec::new();
        for p in points {
            for axis in [Vec3::X, Vec3::Y, Vec3::Z] {
                out.push(litor_render::LineVertex::new(*p - axis * 6.0, color));
                out.push(litor_render::LineVertex::new(*p + axis * 6.0, color));
            }
        }
        if let [a, b] = points.as_slice() {
            out.push(litor_render::LineVertex::new(*a, color));
            out.push(litor_render::LineVertex::new(*b, color));
        }
        out
    }
}
