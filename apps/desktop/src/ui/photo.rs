//! The PHOTO workspace.
//!
//! Alpha 1 of `docs/litor_architecture_v0.2.md` §25.2 — the first stage meant
//! to be shippable on its own. The argument (§28) is that a creator already
//! pays for this step, in days spent learning Blender; the job here is to make
//! it a panel of presets instead.
//!
//! The scene itself lives in `litor_photo`. This module is only the UI over it,
//! the letterboxing, the composition guides and the export.

use egui::{Color32, RichText};

use super::{Chrome, Tier};
use glam::Vec3;
use litor_photo::{
    AspectRatio, Backdrop, CameraPreset, ExportSize, Lens, LightingPreset, Scene,
};

/// The photo frame inside a viewport, and the letterbox around it.
///
/// The window is whatever shape the user dragged it to; the photograph is not.
/// Showing the difference is the point — a composition guide over the wrong
/// rectangle is worse than no guide.
pub fn frame_rect(available: egui::Rect, aspect: AspectRatio) -> egui::Rect {
    let (w, h) = aspect.fit_within((available.width(), available.height()));
    egui::Rect::from_center_size(available.center(), egui::vec2(w, h))
}

/// Draw the composition guides over the photo frame.
pub fn paint_guides(painter: &egui::Painter, rect: egui::Rect, scene: &Scene) {
    let line = egui::Stroke::new(1.0, Color32::from_white_alpha(70));

    if scene.guides.thirds {
        for i in 1..3 {
            let t = i as f32 / 3.0;
            let x = rect.left() + rect.width() * t;
            let y = rect.top() + rect.height() * t;
            painter.line_segment([egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())], line);
            painter.line_segment([egui::pos2(rect.left(), y), egui::pos2(rect.right(), y)], line);
        }
    }

    if scene.guides.centre {
        let centre = rect.center();
        let arm = rect.height().min(rect.width()) * 0.04;
        let strong = egui::Stroke::new(1.0, Color32::from_white_alpha(120));
        painter.line_segment(
            [egui::pos2(centre.x - arm, centre.y), egui::pos2(centre.x + arm, centre.y)],
            strong,
        );
        painter.line_segment(
            [egui::pos2(centre.x, centre.y - arm), egui::pos2(centre.x, centre.y + arm)],
            strong,
        );
    }

    if scene.guides.safe_area {
        // The 5% margin print and broadcast keep clear of anything important.
        painter.rect_stroke(
            rect.shrink2(egui::vec2(rect.width() * 0.05, rect.height() * 0.05)),
            0.0,
            egui::Stroke::new(1.0, Color32::from_rgba_unmultiplied(255, 200, 80, 90)),
            egui::StrokeKind::Inside,
        );
    }

    // The frame edge, always: it is what says where the photo ends.
    painter.rect_stroke(
        rect,
        0.0,
        egui::Stroke::new(1.0, Color32::from_white_alpha(40)),
        egui::StrokeKind::Outside,
    );
}

/// Dim everything outside the photo frame.
pub fn paint_letterbox(painter: &egui::Painter, available: egui::Rect, frame: egui::Rect) {
    let shade = Color32::from_black_alpha(150);
    let full = available;
    // Four bands around the frame.
    for rect in [
        egui::Rect::from_min_max(full.left_top(), egui::pos2(full.right(), frame.top())),
        egui::Rect::from_min_max(egui::pos2(full.left(), frame.bottom()), full.right_bottom()),
        egui::Rect::from_min_max(
            egui::pos2(full.left(), frame.top()),
            egui::pos2(frame.left(), frame.bottom()),
        ),
        egui::Rect::from_min_max(
            egui::pos2(frame.right(), frame.top()),
            egui::pos2(full.right(), frame.bottom()),
        ),
    ] {
        if rect.is_positive() {
            painter.rect_filled(rect, 0.0, shade);
        }
    }
}

/// Outcome of the panel: which controls the user touched this frame.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct PanelAction {
    /// A camera preset was chosen; the viewport should reframe.
    pub apply_camera: Option<CameraPreset>,
    /// The user asked for the photo to be written out.
    pub export: bool,
}

use super::{ACCENT, MUTED};

/// The PHOTO controls. Returns what the user asked for.
pub fn panel(
    ui: &mut egui::Ui,
    chrome: &Chrome,
    scene: &mut Scene,
    status: &str,
) -> PanelAction {
    let mut action = PanelAction::default();

    let heading = |ui: &mut egui::Ui, text: &str| {
        ui.add_space(8.0);
        ui.label(RichText::new(text).strong().color(MUTED).size(11.0));
        ui.add_space(3.0);
    };

    egui::ScrollArea::vertical().id_salt("litor.photo.panel").show(ui, |ui| {
        heading(ui, "CAMERA");
        chrome.live(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for preset in CameraPreset::ALL {
                    if ui.button(preset.label()).clicked() {
                        action.apply_camera = Some(preset);
                    }
                }
            });
        });
        chrome.planned(ui, Tier::P0, |ui| {
            ui.horizontal(|ui| {
                let mut perspective = true;
                ui.selectable_value(&mut perspective, true, "Perspective");
                ui.selectable_value(&mut perspective, false, "Orthographic");
            });
        });

        ui.add_space(6.0);
        ui.label(RichText::new("Lens").color(MUTED).size(11.0));
        ui.horizontal_wrapped(|ui| {
            for lens in Lens::PRESETS {
                let on = (scene.lens.focal_length_mm - lens.focal_length_mm).abs() < 0.5;
                if ui.selectable_label(on, lens.label()).clicked() {
                    scene.lens = lens;
                }
            }
        });
        ui.add(
            egui::Slider::new(&mut scene.lens.focal_length_mm, 14.0..=200.0)
                .suffix(" mm")
                .text("focal length"),
        );

        heading(ui, "COMPOSITION");
        ui.horizontal_wrapped(|ui| {
            for aspect in AspectRatio::ALL {
                if ui
                    .selectable_label(scene.aspect == aspect, aspect.label())
                    .clicked()
                {
                    scene.aspect = aspect;
                }
            }
        });
        ui.add_space(4.0);
        ui.checkbox(&mut scene.guides.thirds, "Rule of thirds");
        ui.checkbox(&mut scene.guides.centre, "Centre");
        ui.checkbox(&mut scene.guides.safe_area, "Safe area");

        heading(ui, "LIGHT");
        for preset in LightingPreset::ALL {
            if ui
                .selectable_label(scene.lighting_preset == preset, preset.label())
                .clicked()
            {
                scene.apply_lighting_preset(preset);
            }
        }
        ui.add_space(6.0);
        ui.add(
            egui::Slider::new(&mut scene.exposure_ev, -3.0..=3.0)
                .suffix(" EV")
                .text("exposure"),
        );
        ui.add(
            egui::Slider::new(&mut scene.lighting.shadow_strength, 0.0..=1.0).text("shadow"),
        );
        ui.add(
            egui::Slider::new(&mut scene.lighting.key.temperature_k, 2000.0..=10_000.0)
                .suffix(" K")
                .text("key temp"),
        );

        heading(ui, "BACKDROP");
        chrome.planned(ui, Tier::P1, |ui| {
            let mut hdri = false;
            ui.checkbox(&mut hdri, "HDRI environment");
        });
        for backdrop in Backdrop::PRESETS {
            // Compare by shape: the gradient carries colours that would make a
            // straight equality test fail once the user edits them.
            let on = std::mem::discriminant(&scene.backdrop) == std::mem::discriminant(&backdrop);
            if ui.selectable_label(on, backdrop.label()).clicked() {
                scene.backdrop = backdrop;
            }
        }

        heading(ui, "DEPTH OF FIELD");
        chrome.planned(ui, Tier::P1, |ui| {
            let (mut on, mut aperture) = (false, 2.8f32);
            ui.checkbox(&mut on, "Enable");
            ui.add(egui::Slider::new(&mut aperture, 1.4..=22.0).text("f-stop"));
        });

        heading(ui, "EXPORT");
        chrome.live(ui, |ui| {
            ui.horizontal_wrapped(|ui| {
                for size in ExportSize::ALL {
                    if ui.selectable_label(scene.export == size, size.label()).clicked() {
                        scene.export = size;
                    }
                }
            });
        });
        chrome.planned(ui, Tier::P0, |ui| {
            let mut format = 0usize;
            ui.horizontal(|ui| {
                ui.selectable_value(&mut format, 0, "PNG");
                ui.selectable_value(&mut format, 1, "WebP");
            });
        });
        let (w, h) = scene.export_resolution();
        ui.label(
            RichText::new(format!(
                "{w} × {h}{}",
                if scene.export_has_alpha() { " · transparent" } else { "" }
            ))
            .monospace()
            .size(11.0)
            .color(MUTED),
        );
        ui.add_space(6.0);
        if ui
            .add_sized([ui.available_width(), 30.0], egui::Button::new("Take Photo"))
            .clicked()
        {
            action.export = true;
        }
        if !status.is_empty() {
            ui.add_space(4.0);
            ui.label(RichText::new(status).size(11.0).color(ACCENT));
        }
    });

    action
}

/// Write the photograph to a PNG at the scene's export resolution.
///
/// Renders into its own target rather than the viewport's: a 4K export must not
/// depend on how big the window happens to be.
#[allow(clippy::too_many_arguments)]
pub fn export(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    catalog: &litor_parts::Catalog,
    model: &litor_model::Model,
    scene: &Scene,
    camera: &crate::camera::OrbitCamera,
    // `through_step`: render the model as it stands at the end of that step.
    // `None` is the finished model — a photograph of step 8 is a different
    // picture from a photograph of the build, and both are wanted.
    through_step: Option<litor_model::StepId>,
    path: &std::path::Path,
) -> Result<(u32, u32), String> {
    use std::collections::HashMap;

    let (width, height) = scene.export_resolution();

    let mut renderer = litor_render::Renderer::new(device);
    renderer.set_show_grid(false);
    renderer.set_show_edges(false);
    renderer.set_show_backdrop(true);
    renderer.set_clear_color(scene.clear_color());
    renderer.resize(device, width, height);

    let mut grouped: HashMap<_, Vec<litor_render::Instance>> = HashMap::new();
    let mut bounds: Option<litor_model::Aabb> = None;
    let last = through_step.and_then(|s| model.step_index(s));
    for inst in model.iter() {
        if let Some(last) = last
            && model.part_step_index(inst).is_some_and(|index| index > last)
        {
            continue;
        }
        let size = catalog.size(inst.part).extent();
        let b = inst.aabb(size);
        bounds = Some(bounds.map_or(b, |acc| acc.union(b)));
        grouped.entry(inst.part).or_default().push(litor_render::Instance::new(
            inst.model_matrix(size),
            catalog.color(inst.color).linear(),
            0,
        ));
    }
    let Some(b) = bounds else { return Err("nothing to photograph".into()) };
    renderer.set_instances(device, queue, catalog, &grouped);
    renderer.set_photo(scene.render_params(Vec3::from(b.min), Vec3::from(b.max)));
    // Full detail regardless of how the viewport happened to be zoomed.
    renderer.set_detail_scale(f32::MAX);

    let aspect = width as f32 / height.max(1) as f32;
    let mut export_camera = *camera;
    export_camera.fov_y = scene.lens.vertical_fov();

    let mut encoder =
        device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.export") });
    renderer.render(
        queue,
        &mut encoder,
        litor_render::CameraView {
            view_proj: export_camera.view_projection(aspect),
            eye: export_camera.eye(),
            light_dir: Vec3::Y,
        },
    );
    queue.submit([encoder.finish()]);

    let pixels = renderer
        .read_pixels(device, queue)
        .ok_or_else(|| "could not read the frame back".to_owned())?;

    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    let file = std::fs::File::create(path).map_err(|e| e.to_string())?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .and_then(|mut w| w.write_image_data(&pixels))
        .map_err(|e| e.to_string())?;

    Ok((width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_frame_keeps_its_shape_inside_any_viewport() {
        let available = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 900.0));
        for aspect in AspectRatio::ALL {
            let frame = frame_rect(available, aspect);
            assert!(available.contains_rect(frame), "{} overflows", aspect.label());
            let ratio = frame.width() / frame.height();
            assert!((ratio - aspect.ratio()).abs() < 1e-3, "{} distorted", aspect.label());
        }
    }

    #[test]
    fn the_frame_is_centred() {
        let available = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let frame = frame_rect(available, AspectRatio::Square);
        assert!((frame.center() - available.center()).length() < 1e-3);
    }

    #[test]
    fn a_tall_frame_in_a_wide_viewport_is_limited_by_height() {
        let available = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1600.0, 400.0));
        let frame = frame_rect(available, AspectRatio::Vertical916);
        assert!((frame.height() - 400.0).abs() < 1e-3);
        assert!(frame.width() < available.width());
    }
}
