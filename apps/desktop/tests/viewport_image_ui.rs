//! File › Save viewport image…: the view as it stands, drawn again at a size
//! of the builder's choosing and written as a picture, without PHOTO.
//!
//! The pictures are read back from the files: their size, whether the
//! background is clear when asked, and that the display style is the one
//! chosen — wireframe leaves most of the brick's face empty, X-ray does not.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose bricks it draws.

mod support;

use egui_kittest::kittest::Queryable;
use litor_desktop::app::command::Command;
use litor_desktop::app::{LitorApp, Tab};
use litor_desktop::settings::{DisplayStyle, ImageSize};
use litor_model::{Model, Orientation, PartInstance, PartInstanceId, Pos, StepId};

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

type Harness = egui_kittest::Harness<'static, LitorApp>;

/// Two 2 x 4 bricks side by side, framed in BUILD.
fn ready() -> Option<(Harness, [PartInstanceId; 2])> {
    let mut harness = support::app_stepping(SIZE, 1.0 / 20.0)?;
    let Some(brick) = harness.state().headless_find_part("3001") else {
        litor_parts::skip::no_library();
        return None;
    };
    let mut model = Model::new();
    let mut ids = [PartInstanceId(0); 2];
    for (k, x) in [0, 100].into_iter().enumerate() {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, 4, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        ids[k] = id;
    }
    harness.state_mut().headless_use_model(model);
    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.run_steps(20);
    Some((harness, ids))
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("litor-viewport-image-{}", std::process::id()));
    let _ = std::fs::create_dir_all(&dir);
    dir.join(name)
}

/// Save at `w` × `h` in the style `style` and read the file back.
fn picture(harness: &mut Harness, name: &str, style: DisplayStyle, w: u32, h: u32, transparent: bool) -> image::RgbaImage {
    harness.state_mut().headless_command(Command::Display(style));
    harness.run_steps(3);
    let options = harness.state_mut().headless_viewport_image_options();
    options.size = ImageSize::Custom;
    options.width = w;
    options.height = h;
    options.transparent = transparent;
    options.show_grid = false;
    let path = scratch(name);
    let _ = std::fs::remove_file(&path);
    let written = harness.state_mut().headless_save_viewport_image(&path);
    assert_eq!(written, Ok((w, h)), "{style:?}");
    let picture = image::open(&path).expect("a picture").to_rgba8();
    assert_eq!(picture.dimensions(), (w, h), "the file is the size asked for");
    picture
}

/// Pixels that are not the background: the brick, or its outlines.
fn drawn(picture: &image::RgbaImage) -> usize {
    let corner = *picture.get_pixel(0, 0);
    picture.pixels().filter(|p| p.0 != corner.0).count()
}

#[test]
fn the_command_opens_the_window_and_it_is_in_the_palette_and_the_corner_of_the_viewport() {
    let Some((mut harness, _)) = ready() else { return };
    assert!(Command::all().contains(&Command::SaveViewportImage));
    assert!(!harness.state().headless_viewport_image_open());
    harness.state_mut().headless_command(Command::SaveViewportImage);
    harness.run_steps(3);
    assert!(harness.state().headless_viewport_image_open());
    // The viewport's size on screen, in pixels, is what "Viewport size" is.
    let (w, h) = harness.state().headless_viewport_px();
    assert!(w > 400 && h > 300, "{w} × {h}");
    assert!(harness.query_by_label(&format!("The picture is {w} × {h} pixels.")).is_some());
    for label in ["Viewport size", "1080p", "4K", "Custom", "Transparent background", "Save as…"] {
        assert!(harness.query_by_label(label).is_some(), "{label} is not on the window");
    }
    harness.get_by_label("4K").click();
    harness.run_steps(3);
    assert!(harness.query_by_label("The picture is 3840 × 2160 pixels.").is_some());
    harness.check_accessibility();
    harness.get_by_label("Close").click();
    harness.run_steps(3);
    assert!(!harness.state().headless_viewport_image_open());
    // The corner button is the same door.
    harness.get_by_label("Save viewport image").click();
    harness.run_steps(3);
    assert!(harness.state().headless_viewport_image_open());
}

#[test]
fn a_picture_is_written_at_the_size_chosen_and_the_status_says_so() {
    let Some((mut harness, _)) = ready() else { return };
    let shaded = picture(&mut harness, "shaded.png", DisplayStyle::Shaded, 480, 300, false);
    assert!(shaded.pixels().all(|p| p.0[3] == 255), "the viewport's own background, opaque");
    assert!(drawn(&shaded) > 3_000, "the bricks are in it: {}", drawn(&shaded));

    // A preset is its size too.
    harness.state_mut().headless_viewport_image_options().size = ImageSize::Hd1080;
    let path = scratch("hd.png");
    assert_eq!(harness.state_mut().headless_save_viewport_image(&path), Ok((1920, 1080)));
    assert_eq!(image::image_dimensions(&path).expect("a picture"), (1920, 1080));
}

#[test]
fn a_clear_background_is_clear_and_the_bricks_are_not() {
    let Some((mut harness, _)) = ready() else { return };
    let clear = picture(&mut harness, "clear.png", DisplayStyle::Shaded, 480, 300, true);
    assert_eq!(clear.get_pixel(0, 0).0[3], 0, "the corner is empty");
    let opaque = clear.pixels().filter(|p| p.0[3] == 255).count();
    assert!(opaque > 3_000, "and the bricks are still solid: {opaque}");
}

#[test]
fn the_picture_is_drawn_in_the_display_style_in_use() {
    let Some((mut harness, _)) = ready() else { return };
    let shaded = picture(&mut harness, "style-shaded.png", DisplayStyle::Shaded, 480, 300, true);
    let wire = picture(&mut harness, "style-wire.png", DisplayStyle::Wireframe, 480, 300, true);
    let xray = picture(&mut harness, "style-xray.png", DisplayStyle::XRay, 480, 300, true);
    let covered = |p: &image::RgbaImage| p.pixels().filter(|p| p.0[3] != 0).count();
    let solid = |p: &image::RgbaImage| p.pixels().filter(|p| p.0[3] == 255).count();
    // Wireframe: only the lines. X-ray: all of the silhouette, little of it solid.
    assert!(covered(&wire) * 10 < covered(&shaded) * 7, "{} against {}", covered(&wire), covered(&shaded));
    assert!(covered(&xray) * 10 > covered(&shaded) * 8, "{} against {}", covered(&xray), covered(&shaded));
    assert!(solid(&xray) * 2 < solid(&shaded), "{} against {}", solid(&xray), solid(&shaded));
}

#[test]
fn the_selection_is_in_the_picture_only_when_asked_for() {
    let Some((mut harness, [a, _])) = ready() else { return };
    harness.state_mut().headless_select(&[a]);
    harness.run_steps(3);
    let plain = picture(&mut harness, "sel-off.png", DisplayStyle::Shaded, 480, 300, false);
    harness.state_mut().headless_viewport_image_options().show_selection = true;
    let shown = picture(&mut harness, "sel-on.png", DisplayStyle::Shaded, 480, 300, false);
    // The highlight is blue: a picture with it has pixels the other has not.
    let blue = |p: &image::RgbaImage| p.pixels().filter(|p| p.0[2] > p.0[0].saturating_add(70) && p.0[2] > 120).count();
    assert!(blue(&shown) > blue(&plain) + 100, "{} against {}", blue(&shown), blue(&plain));
}

#[test]
fn it_is_not_offered_in_photo_or_without_parts_and_says_why() {
    let Some((mut harness, _)) = ready() else { return };
    harness.state_mut().headless_command(Command::Mode(Tab::Photo));
    harness.run_steps(4);
    assert_eq!(
        harness.state().headless_blocked(Command::SaveViewportImage),
        Some("In PHOTO, Take photo makes the picture · it uses the camera and lights you set")
    );
    let before = harness.state().headless_viewport_image_open();
    harness.state_mut().headless_command(Command::SaveViewportImage);
    assert_eq!(harness.state().headless_viewport_image_open(), before, "the window does not open");
    assert!(harness.state_mut().headless_save_viewport_image(&scratch("photo.png")).is_err());

    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_use_model(Model::new());
    harness.run_steps(6);
    assert_eq!(harness.state().headless_blocked(Command::SaveViewportImage), Some("The model has no parts yet"));
}

#[test]
fn copy_is_a_command_held_back_exactly_when_save_is() {
    let Some((mut harness, _)) = ready() else { return };
    assert!(Command::all().contains(&Command::CopyViewportImage));
    assert_eq!(harness.state().headless_blocked(Command::CopyViewportImage), None);

    harness.state_mut().headless_command(Command::Mode(Tab::Photo));
    harness.run_steps(4);
    let why = harness.state().headless_blocked(Command::SaveViewportImage);
    assert!(why.is_some());
    assert_eq!(harness.state().headless_blocked(Command::CopyViewportImage), why, "the same reason in PHOTO");
    assert!(harness.state_mut().headless_copy_viewport_image().is_err());

    harness.state_mut().headless_command(Command::Mode(Tab::Build));
    harness.state_mut().headless_use_model(Model::new());
    harness.run_steps(6);
    assert_eq!(harness.state().headless_blocked(Command::CopyViewportImage), Some("The model has no parts yet"));
}

#[test]
fn the_copied_image_is_the_size_chosen_and_has_the_bricks_in_it() {
    let Some((mut harness, _)) = ready() else { return };
    let options = harness.state_mut().headless_viewport_image_options();
    options.size = ImageSize::Custom;
    options.width = 480;
    options.height = 300;
    options.transparent = true;
    options.show_grid = false;
    let image = harness.state_mut().headless_copy_viewport_image().expect("a picture for the clipboard");
    assert_eq!([image.width(), image.height()], [480, 300]);
    assert_eq!(image.pixels.len(), 480 * 300);
    assert_eq!(image.pixels[0].a(), 0, "the clear corner is clear");
    let solid = image.pixels.iter().filter(|p| p.a() == 255).count();
    assert!(solid > 3_000, "and the bricks are solid: {solid}");
}

#[test]
fn a_copy_over_the_clipboards_limit_is_drawn_smaller_in_the_same_shape() {
    let Some((mut harness, _)) = ready() else { return };
    let options = harness.state_mut().headless_viewport_image_options();
    options.size = ImageSize::Custom;
    options.width = 6000;
    options.height = 3000;
    // 4096 a side at most, in the shape of 2 : 1. A device that cannot draw
    // that refuses with a sentence, which is also the honest answer.
    match harness.state_mut().headless_copy_viewport_image() {
        Ok(image) => assert_eq!([image.width(), image.height()], [4096, 2048]),
        Err(why) => assert!(!why.is_empty()),
    }
}
