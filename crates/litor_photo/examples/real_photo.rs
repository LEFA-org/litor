//! Real Photo, side by side: the plain PHOTO render, every Real Photo preset,
//! and a three-instance stage lineup.
//!
//! `cargo run --release -p litor_photo --example real_photo -- out.png [cell width]`
//!
//! The success criterion of PRD §62 is a look: "Standard ABS and a studio
//! preset are visibly closer to photographed plastic than the default
//! render". Only a picture can say whether they are.

use std::collections::HashMap;

use glam::Vec3;
use litor_parts::Catalog;
use litor_photo::real::RealPreset;
use litor_photo::stage::{Layout, Stage};
use litor_photo::{AspectRatio, CameraPreset, LightingPreset, Scene, frame_preset};
use litor_render::{CameraView, Instance, Renderer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let path = args.next().unwrap_or_else(|| "real_photo.png".into());
    let cell_w: u32 = args.next().and_then(|a| a.parse().ok()).unwrap_or(560);
    let cell_h = (cell_w as f32 * 9.0 / 16.0).round() as u32 & !1;

    let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
    let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        force_fallback_adapter: false,
        compatible_surface: None,
        ..Default::default()
    }))?;
    let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;

    let catalog = Catalog::with_default_ldraw();
    // `sample` for the shipped model, the small tower otherwise.
    let which = args.next();
    // `materials` as a fourth argument: one cell per finish instead;
    // `layouts`, one per stage layout.
    let mode = args.next();
    let materials = mode.as_deref() == Some("materials");
    let layouts = mode.as_deref() == Some("layouts");
    let (workspace, catalog) = if which.as_deref() == Some("sample") {
        // The sample's own parts are only in the catalog it comes back with.
        let sample = litor_build::demo::sample(&catalog);
        (sample.workspace, sample.catalog.unwrap_or(catalog))
    } else {
        (litor_build::demo::tower(&catalog), catalog)
    };
    let model = workspace.model();

    // (label, scene, stage)
    let mut cells: Vec<(String, Scene, Stage)> = Vec::new();
    let mut plain = Scene::default();
    plain.apply_lighting_preset(LightingPreset::SoftWhite);
    cells.push(("Plain render".into(), plain, Stage::default()));
    for preset in RealPreset::ALL {
        let mut scene = Scene::default();
        preset.apply(&mut scene);
        cells.push((preset.label().into(), scene, Stage::default()));
    }
    let mut lineup = Stage::default();
    lineup.add_copy(None, 0.0);
    lineup.add_copy(None, 0.0);
    lineup.instances[1].color = Some(1);
    lineup.instances[2].swaps = vec![(4, 14)];
    let (lo, hi) = model
        .iter()
        .map(|i| i.aabb(catalog.size(i.part).extent()))
        .fold((Vec3::splat(f32::MAX), Vec3::splat(f32::MIN)), |(a, b), x| (a.min(Vec3::from(x.min)), b.max(Vec3::from(x.max))));
    lineup.layout(Layout::Lineup, (hi.x - lo.x, hi.z - lo.z));
    let mut softbox = Scene::default();
    RealPreset::StudioSoftbox.apply(&mut softbox);
    cells.push(("Stage lineup".into(), softbox, lineup));
    // Depth of field, focused on the front of the subject, wide open.
    let mut shallow = Scene::default();
    RealPreset::PremiumProduct.apply(&mut shallow);
    shallow.dof = litor_photo::Dof { enabled: true, f_stop: 1.8, focus: 0.0 };
    cells.push(("Depth of field f/1.8".into(), shallow, Stage::default()));

    if materials {
        cells.clear();
        for finish in litor_photo::stage::Finish::ALL {
            let mut scene = Scene::default();
            if finish == litor_photo::stage::Finish::Glow {
                RealPreset::MuseumSpot.apply(&mut scene);
            } else {
                RealPreset::PremiumProduct.apply(&mut scene);
            }
            let mut stage = Stage::default();
            stage.instances = vec![litor_photo::stage::StageInstance {
                material: Some(finish),
                ..litor_photo::stage::StageInstance::new(finish.label())
            }];
            cells.push((finish.label().into(), scene, stage));
        }
    }

    if layouts {
        cells.clear();
        for layout in Layout::ALL {
            let mut scene = Scene::default();
            RealPreset::StudioSoftbox.apply(&mut scene);
            let mut stage = Stage::default();
            for _ in 1..4 {
                stage.add_copy(None, 0.0);
            }
            // Told apart by colour: red, blue, yellow, green.
            for (inst, c) in stage.instances.iter_mut().zip([4u16, 1, 14, 2]) {
                inst.swaps = vec![(4, c)];
            }
            stage.layout(layout, (hi.x - lo.x, hi.z - lo.z));
            cells.push((layout.label().into(), scene, stage));
        }
    }

    let columns = 3u32;
    let rows = (cells.len() as u32).div_ceil(columns);
    let (sheet_w, sheet_h) = (cell_w * columns, cell_h * rows);
    let mut sheet = vec![0u8; (sheet_w * sheet_h * 4) as usize];
    let pivot = Vec3::new((lo.x + hi.x) * 0.5, 0.0, (lo.z + hi.z) * 0.5);

    for (index, (label, mut scene, stage)) in cells.into_iter().enumerate() {
        scene.aspect = AspectRatio::Landscape169;
        let mut grouped: HashMap<_, Vec<Instance>> = HashMap::new();
        let (mut min, mut max) = (Vec3::splat(f32::MAX), Vec3::splat(f32::MIN));
        for inst in stage.instances() {
            if !inst.visible {
                continue;
            }
            let place = inst.transform(pivot);
            for part in model.iter() {
                let world = place * glam::Mat4::from_cols_array(&part.model_matrix(catalog.size(part.part).extent()));
                let colour = catalog.color(inst.color_of(part.color));
                let b = part.aabb(catalog.size(part.part).extent());
                for corner in [Vec3::from(b.min), Vec3::from(b.max)] {
                    let p = place.transform_point3(corner);
                    min = min.min(p);
                    max = max.max(p);
                }
                grouped.entry(part.part).or_default().push(
                    Instance::new(world.to_cols_array(), colour.linear(), 0).with_material(
                        inst.material.map_or_else(|| litor_render::material_of(colour.material), |f| f.material()),
                    ),
                );
            }
        }
        let mut renderer = Renderer::new(&device);
        renderer.set_show_grid(false);
        renderer.set_show_backdrop(true);
        renderer.set_show_edges(false);
        renderer.resize(&device, cell_w, cell_h);
        renderer.set_instances(&device, &queue, &catalog, &grouped);
        renderer.set_photo(scene.render_params(min, max));
        renderer.set_clear_color(scene.clear_color());
        renderer.set_detail_scale(f32::MAX);

        // Layouts are judged from the front, where "facing the camera" means
        // what it says.
        let preset = if layouts { CameraPreset::Front } else { CameraPreset::Hero };
        let (yaw, pitch, distance) = frame_preset(preset, scene.lens, scene.aspect, min, max);
        let target = (min + max) * 0.5;
        let (sy, cy) = yaw.sin_cos();
        let (sp, cp) = pitch.sin_cos();
        let eye = target + Vec3::new(cp * sy, sp, cp * cy) * distance;
        if scene.dof.enabled && scene.dof.focus == 0.0 {
            // A third of the way in from the nearest corner: the front sharp,
            // the back going soft.
            scene.dof.focus = distance - (max - min).length() * 0.25;
            renderer.set_photo(scene.render_params(min, max));
        }
        let view_proj = glam::camera::rh::proj::directx::perspective(
            scene.lens.vertical_fov(),
            cell_w as f32 / cell_h as f32,
            4.0,
            40_000.0,
        ) * glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("cell") });
        renderer.render(&queue, &mut encoder, CameraView { view_proj, eye, light_dir: Vec3::Y });
        queue.submit([encoder.finish()]);
        let pixels = renderer.read_pixels(&device, &queue).ok_or("readback failed")?;
        let (col, row_index) = (index as u32 % columns, index as u32 / columns);
        for row in 0..cell_h {
            let src = (row * cell_w * 4) as usize;
            let dst = (((row_index * cell_h + row) * sheet_w + col * cell_w) * 4) as usize;
            sheet[dst..dst + (cell_w * 4) as usize].copy_from_slice(&pixels[src..src + (cell_w * 4) as usize]);
        }
        println!("{:>2}  {label}", index + 1);
    }

    let file = std::fs::File::create(&path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), sheet_w, sheet_h);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder.write_header()?.write_image_data(&sheet)?;
    println!("\nwrote {path} ({sheet_w}x{sheet_h})");
    Ok(())
}
