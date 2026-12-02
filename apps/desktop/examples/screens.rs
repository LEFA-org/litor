//! Headless screenshots of the real app, for comparing against the design.
//!
//! ```text
//! LITOR_LDRAW_PATH=~/ldraw cargo run --release -p litor-desktop --example screens -- <out_dir> [scale]
//! ```
//!
//! No window is opened. A wgpu device is made without a surface, `LitorApp`
//! is built over it with [`LitorApp::with_render_state`], and each scenario
//! runs real egui frames at 1440 × 900 points — or at
//! `LITOR_SCREENS_SIZE=900x600`, the smallest window, which
//! `tests/small_window.rs` also checks by machine. The last frame is
//! tessellated, drawn by `egui_wgpu` into an offscreen texture and written as
//! a PNG.
//! `scale` is pixels per point: 1 (the default) matches a Figma export at
//! scale 1, 2 a Retina screen. `LITOR_SCREENS_ONLY=photo,pose` draws only
//! the scenarios named.
//!
//! `HOME` is pointed at an empty temporary folder for the run, so the
//! preferences, recents and recovery files the app writes never touch the
//! real `~/Library/Application Support/Litor`, and Home is a first launch.
//! When `LITOR_LDRAW_PATH` is not set, `~/ldraw` is used if it is there.
//! `LITOR_SCREENS=<part of a file name>` captures only the matching screens.
//! The screens are in English whatever the machine is set to;
//! `LITOR_LANG=ko` draws them in Korean, and `LITOR_THEME=light` in the light theme. The window's furniture is this
//! machine's; `LITOR_CHROME=windows` (or `mac`) draws the other's.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::App as _;
use litor_desktop::app::command::Command;
use litor_desktop::app::lefa::connect::Mode as ConnectMode;
use litor_desktop::app::shell::BottomTab;
use litor_desktop::app::window_frame::WindowChrome;
use litor_desktop::app::{LitorApp, Tab};
use litor_desktop::ui::build::LeftTab;
use litor_desktop::ui::inspector::Tab as DockTab;
use litor_desktop::ui::instructions::{BarAction, DocsAction, Mode, PageTool};
use litor_desktop::ui::instructions_print::{ExportFormat, Quality};
use litor_build::bom::Scope;
use litor_build::instructions::{DocumentId, Template};
use litor_desktop::ui::export::Kind as ExportKind;

/// The window, in points: the design's 1440 × 900, or what
/// `LITOR_SCREENS_SIZE` asks for (`900x600` is the smallest window
/// `main.rs` allows).
fn size() -> egui::Vec2 {
    static SIZE: std::sync::OnceLock<egui::Vec2> = std::sync::OnceLock::new();
    *SIZE.get_or_init(|| {
        let asked = std::env::var("LITOR_SCREENS_SIZE").ok();
        let parsed = asked.as_deref().and_then(|s| {
            let (w, h) = s.split_once(['x', 'X', '*'])?;
            Some(egui::vec2(w.trim().parse().ok()?, h.trim().parse().ok()?))
        });
        if asked.is_some() && parsed.is_none() {
            eprintln!("LITOR_SCREENS_SIZE is not WIDTHxHEIGHT; using 1440x900");
        }
        parsed.unwrap_or(egui::vec2(1440.0, 900.0))
    })
}
/// The offscreen target. Linear-light storage, as an sRGB swapchain is, so
/// `egui_wgpu` writes exactly what it would to the window.
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
/// Longest wait for the LDraw library to be read.
const CATALOG_TIMEOUT: Duration = Duration::from_secs(90);
/// After a scenario is set up: at least this many frames, over at least this
/// long, so thumbnails, layout passes and animations settle.
const SETTLE_FRAMES: usize = 40;
const SETTLE_TIME: Duration = Duration::from_millis(1500);

/// The sample the Import scenario previews.
const IMPORT_SAMPLE: &str = "assets/samples/voltron-21311.mpd";

/// A 3L beam with a friction pin standing in its end hole and a 7L beam on
/// the pin, the 7L beam selected and Rotate in hand.
fn technic_on_a_pin(app: &mut LitorApp) {
    use litor_model::{Model, Orientation, PartInstance, Pos, StepId};
    let up = Orientation::from_matrix([0, 1, 0, -1, 0, 0, 0, 0, 1]).expect("a lattice turn");
    let mut model = Model::new();
    let mut put = |part: &str, colour: u16, pos: Pos, orient: Orientation| {
        let part = app.headless_find_part(part)?;
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, part, colour, pos, orient, StepId::FIRST));
        Some(id)
    };
    put("32523", 72, Pos::new(0, 0, 0), Orientation::IDENTITY);
    put("2780", 0, Pos::new(8, 20, 20), up);
    let Some(long) = put("32524", 14, Pos::new(0, 20, 80), Orientation::IDENTITY) else { return };
    app.headless_use_model(model);
    app.headless_tool(2);
    app.headless_select(&[long]);
}

/// Two bricks on the ground, apart, the first selected.
fn two_bricks(app: &mut LitorApp) {
    use litor_model::{Model, Orientation, PartInstance, Pos, StepId};
    let Some(brick) = app.headless_find_part("3001") else { return };
    let mut model = Model::new();
    let mut ids = Vec::new();
    for (x, colour) in [(0, 4), (160, 1)] {
        let id = model.allocate_id();
        model.insert(PartInstance::on_grid(id, brick, colour, Pos::new(x, 0, 0), Orientation::IDENTITY, StepId::FIRST));
        ids.push(id);
    }
    app.headless_use_model(model);
    app.headless_select(&ids[..1]);
}

struct Scenario {
    file: &'static str,
    /// Called once the library is in, before the frames that settle.
    setup: fn(&mut LitorApp),
}

const SCENARIOS: &[Scenario] = &[
    Scenario { file: "home.png", setup: |_| {} },
    Scenario {
        file: "prefs_shortcuts.png",
        setup: |app| {
            app.headless_preferences_input();
            // Duplicate on a key of the builder's own, then Deselect
            // asking for the key Hide selection has.
            let cmd = egui::Modifiers::COMMAND | egui::Modifiers::MAC_CMD;
            app.headless_record_key(Command::Duplicate, egui::Key::J, cmd);
            app.headless_record_key(Command::Deselect, egui::Key::H, egui::Modifiers::NONE);
        },
    },
    Scenario {
        file: "build.png",
        setup: |app| {
            sample(app);
            app.headless_select_part(SELECTED_PART);
        },
    },
    Scenario {
        file: "build_weight.png",
        setup: |app| {
            sample(app);
            app.headless_select_part(SELECTED_PART);
            app.headless_build_docks(LeftTab::Parts, DockTab::Selection);
            app.headless_set_selected_weight(3.5);
        },
    },
    Scenario {
        file: "build_steps.png",
        setup: |app| {
            sample(app);
            app.headless_bottom_tab(BottomTab::Steps);
        },
    },
    Scenario {
        file: "build_structure.png",
        setup: |app| {
            sample(app);
            app.headless_select_part(SELECTED_PART);
            app.headless_build_docks(LeftTab::Structure, DockTab::Connections);
        },
    },
    Scenario {
        // Rotate about the part's own X: the option bar's About and Local,
        // the ring on the part's axis, every rotation field typeable.
        file: "build_transform.png",
        setup: |app| {
            sample(app);
            app.headless_select_part(SELECTED_PART);
            app.headless_rotate_tool(0, true);
            app.headless_build_docks(LeftTab::Structure, DockTab::Selection);
        },
    },
    Scenario {
        // A beam on a pin, turned 45° by R about the pin: the ring on the
        // joint, the dial's ticks and arc, its chip, and the key card.
        file: "build_turn_guide.png",
        setup: |app| {
            technic_on_a_pin(app);
            app.headless_custom_turn(45.0);
            app.headless_turn_key(false);
            app.headless_hold_guides();
        },
    },
    Scenario {
        // A brick nudged two studs with the arrows: the axis line, its
        // ticks and chip, and Move's key card.
        file: "build_move_guide.png",
        setup: |app| {
            two_bricks(app);
            app.headless_tool(1);
            app.headless_nudge(egui::Key::ArrowRight, false);
            app.headless_nudge(egui::Key::ArrowRight, false);
            app.headless_hold_guides();
        },
    },
    Scenario {
        // A locked part selected, and a submodel locked and moved inside
        // another: the lock in the tree and the inspector, the edits greyed.
        file: "build_locked.png",
        setup: |app| {
            use litor_desktop::ui::structure::StructureAction;
            sample(app);
            let subs = app.headless_submodels();
            if let [_, first, second, ..] = subs[..] {
                app.headless_structure(StructureAction::MoveSubmodel { id: second, into: first });
                app.headless_structure(StructureAction::LockSubmodel(second, true));
                app.headless_structure(StructureAction::Focus(first));
            }
            app.headless_select_part(SELECTED_PART);
            app.headless_command(Command::Lock);
            app.headless_build_docks(LeftTab::Structure, DockTab::Selection);
        },
    },
    Scenario {
        file: "pose.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::AutoRig);
        },
    },
    Scenario {
        file: "analyze.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::Mode(Tab::Analyze));
        },
    },
    Scenario {
        file: "photo.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::CreateShot);
        },
    },
    Scenario {
        file: "photo-animation.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::CreateShot);
            // A build part way up, its newest step on the way down.
            let anim = litor_photo::animation::Animation {
                kind: litor_photo::animation::Kind::BuildUp,
                arrival: litor_photo::animation::Arrival::Drop,
                ..Default::default()
            };
            app.headless_photo_animation(anim, 1000);
        },
    },
    Scenario {
        file: "instructions_documents.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::Mode(Tab::Instructions));
            app.headless_manual(DocsAction::Create(Template::TwoPerPage));
            // The model moves on after the first document was made.
            app.headless_move_step(3, 4);
            app.headless_manual(DocsAction::Create(Template::OnePerPage));
            app.headless_manual_bar(BarAction::Back);
        },
    },
    Scenario {
        file: "instructions_review.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::Mode(Tab::Instructions));
            app.headless_manual(DocsAction::Create(Template::TwoPerPage));
            app.headless_move_step(3, 4);
            app.headless_split_step(8);
            app.headless_manual_bar(BarAction::Back);
            app.headless_manual(DocsAction::Review(DocumentId(0)));
        },
    },
    Scenario {
        file: "instructions_steps.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::Mode(Tab::Instructions));
            app.headless_manual(DocsAction::Create(Template::TwoPerPage));
            app.headless_manual_bar(BarAction::Mode(Mode::Steps));
            app.headless_go_to_step(8);
        },
    },
    Scenario {
        file: "instructions_pages.png",
        setup: |app| {
            sample(app);
            app.headless_command(Command::Mode(Tab::Instructions));
            app.headless_manual(DocsAction::Create(Template::TwoPerPage));
            app.headless_manual_pick(7, Some(0));
        },
    },
    Scenario {
        file: "instructions_objects.png",
        setup: |app| {
            objects(app);
            // The arrow, selected: its two ends and its properties.
            app.headless_manual_pick(OBJECTS_PAGE, Some(2));
        },
    },
    Scenario {
        file: "instructions_setup.png",
        setup: |app| {
            objects(app);
            app.headless_manual_pick(OBJECTS_PAGE, Some(3));
            app.headless_manual_setup();
        },
    },
    Scenario {
        file: "instructions_camera.png",
        setup: |app| {
            objects(app);
            app.headless_manual_pick(OBJECTS_PAGE, Some(0));
            app.headless_manual_camera(OBJECTS_PAGE, 0);
        },
    },
    Scenario {
        file: "instructions_preview.png",
        setup: |app| {
            objects(app);
            app.headless_manual_bar(BarAction::Mode(Mode::Preview));
            app.headless_manual_pick(OBJECTS_PAGE, None);
        },
    },
    Scenario {
        file: "instructions_export.png",
        setup: |app| {
            objects(app);
            app.headless_manual_bar(BarAction::Mode(Mode::Preview));
            app.headless_manual_pick(OBJECTS_PAGE, None);
            let to = out_dir().join("exports").join("Voltron - Full build.pdf");
            app.headless_manual_export(&to, ExportFormat::Pdf, Quality::Print, None);
        },
    },
    Scenario {
        file: "instructions_exported.png",
        setup: |app| {
            objects(app);
            app.headless_manual_bar(BarAction::Mode(Mode::Preview));
            app.headless_manual_pick(OBJECTS_PAGE, None);
            let dir = out_dir().join("exports");
            // One page as PNG, then the whole manual as a PDF; the dialog
            // left on the screen is the PDF's Done.
            let png = dir.join("Voltron - Full build pages");
            app.headless_manual_export(&png, ExportFormat::Png, Quality::Print, Some((OBJECTS_PAGE + 1, OBJECTS_PAGE + 1)));
            match app.headless_manual_export_run() {
                Ok(path) => eprintln!("exported {}", path.display()),
                Err(e) => eprintln!("PNG export failed: {e}"),
            }
            let pdf = dir.join("Voltron - Full build.pdf");
            app.headless_manual_export(&pdf, ExportFormat::Pdf, Quality::Print, None);
            match app.headless_manual_export_run() {
                Ok(path) => eprintln!("exported {}", path.display()),
                Err(e) => eprintln!("PDF export failed: {e}"),
            }
        },
    },
    Scenario {
        file: "instructions_frozen.png",
        setup: |app| {
            // Saved, a document made, then step 9 split and saved again: the
            // document still shows rev 1, its pictures rebuilt from the log.
            sample(app);
            let dir = out_dir().join("frozen");
            let _ = std::fs::remove_dir_all(&dir);
            let _ = std::fs::create_dir_all(&dir);
            let file = dir.join("Voltron.litor");
            app.headless_save_to(&file);
            app.headless_command(Command::Mode(Tab::Instructions));
            app.headless_manual(DocsAction::Create(Template::TwoPerPage));
            app.headless_split_step(8);
            app.headless_save_to(&file);
            app.headless_manual_bar(BarAction::Mode(Mode::Preview));
            app.headless_manual_pick(OBJECTS_PAGE, None);
        },
    },
    Scenario {
        file: "import.png",
        setup: |app| app.headless_preview_import(&workspace_root().join(IMPORT_SAMPLE)),
    },
    // LEFA, from canned answers: nothing goes on the network.
    Scenario {
        file: "connect.png",
        setup: |app| {
            signed_out(app);
            app.headless_lefa_connect(ConnectMode::Choose, "", None);
        },
    },
    Scenario {
        file: "connect-token-error.png",
        setup: |app| {
            signed_out(app);
            app.headless_lefa_connect(
                ConnectMode::Token,
                "lefa_pat_0f3a9c2e71b84d55",
                Some("That token didn't work. Check it hasn't expired."),
            );
        },
    },
    Scenario {
        file: "prefs-account.png",
        setup: |app| {
            sample(app);
            signed_in(app);
            app.headless_lefa_link("voltron", 5);
            app.headless_preferences_account();
        },
    },
    Scenario {
        file: "prefs-library-update.png",
        setup: |app| {
            sample(app);
            app.headless_preferences_library_update();
        },
    },
    Scenario {
        file: "prefs-account-signed-out.png",
        setup: |app| {
            sample(app);
            signed_out(app);
            app.headless_preferences_account();
        },
    },
    Scenario {
        file: "home-lefa.png",
        setup: |app| {
            signed_in(app);
            app.headless_home_lefa();
        },
    },
    Scenario {
        file: "home-lefa-signed-out.png",
        setup: |app| {
            signed_out(app);
            app.headless_home_lefa();
        },
    },
    Scenario {
        file: "open-remote.png",
        setup: |app| {
            signed_in(app);
            app.headless_home_lefa();
            app.headless_lefa_open_remote("airship");
        },
    },
    Scenario {
        file: "share-popover.png",
        setup: |app| {
            sample(app);
            signed_in(app);
            app.headless_lefa_link("voltron", 5);
            app.headless_share_menu();
        },
    },
    // Share, Sync and Publish (LF-06 to LF-15), from canned answers.
    Scenario {
        file: "share-link.png",
        setup: |app| {
            sample(app);
            signed_in(app);
            app.headless_share_link(Some("airship"));
        },
    },
    Scenario {
        file: "share-replace.png",
        setup: |app| {
            sample(app);
            signed_in(app);
            app.headless_share_replace("airship");
        },
    },
    Scenario {
        file: "share-sync.png",
        setup: |app| {
            linked(app);
            let changes = litor_desktop::app::lefa::sync::Changes { added: 24, removed: 8, modified: 16, poses: true, parts_then: 2317, parts_now: 2333 };
            app.headless_share_sync(Some(changes), "Chest bracket reworked, wing tips");
        },
    },
    Scenario {
        file: "share-sync-progress.png",
        setup: |app| {
            linked(app);
            app.headless_share_activity(sync_activity(None));
        },
    },
    Scenario {
        file: "share-sync-failed.png",
        setup: |app| {
            linked(app);
            app.headless_share_activity(sync_activity(Some(
                "The connection to LEFA dropped at 68%. Revision 16 is safe on this Mac, and nothing changed on LEFA.",
            )));
        },
    },
    Scenario {
        file: "share-publish.png",
        setup: |app| {
            linked(app);
            app.headless_share_publish(None, "Sword rebuilt");
        },
    },
    Scenario {
        file: "share-publish-done.png",
        setup: |app| {
            linked(app);
            app.headless_share_published(5, Some(4), "Public · 2,317 parts · just now");
        },
    },
    Scenario {
        file: "share-revisions-lefa.png",
        setup: |app| {
            linked(app);
            app.headless_share_history(litor_desktop::ui::lefa_share::Source::All, Some(5));
        },
    },
    Scenario {
        file: "share-conflict.png",
        setup: |app| {
            linked(app);
            app.headless_share_conflict(revision(6, "From the other Mac", 2345, 0, false));
        },
    },
    Scenario {
        file: "share-connection.png",
        setup: |app| {
            linked(app);
            app.headless_share_connection();
        },
    },
    // LEFA feedback and the exports, from canned answers.
    Scenario {
        file: "feedback-drawer.png",
        setup: |app| {
            linked_sample(app);
            app.headless_feedback();
        },
    },
    Scenario {
        file: "feedback-pose.png",
        setup: |app| {
            linked_sample(app);
            app.headless_command(Command::AutoRig);
            app.headless_command(Command::Mode(Tab::Pose));
            app.headless_feedback();
        },
    },
    Scenario {
        file: "feedback-detail.png",
        setup: |app| {
            linked_sample(app);
            app.headless_feedback();
            app.headless_feedback_select(12);
            app.headless_build_docks(LeftTab::Parts, DockTab::Selection);
            app.headless_feedback_show();
        },
    },
    Scenario {
        file: "needs-review.png",
        setup: |app| {
            linked_sample(app);
            app.headless_feedback();
            app.headless_feedback_select(9);
        },
    },
    Scenario {
        file: "feedback-toast.png",
        setup: |app| {
            linked_sample(app);
            app.headless_feedback();
            app.headless_feedback_toast();
        },
    },
    Scenario {
        file: "feedback-not-linked.png",
        setup: |app| {
            sample(app);
            signed_in(app);
            app.headless_feedback_open();
        },
    },
    Scenario {
        file: "export-photos.png",
        setup: |app| {
            linked_sample(app);
            app.headless_lefa_published("voltron");
            app.headless_export_photos(&["Hero", "Front", "Wing detail", "Dark showcase", "Desk", "Lineup"], 3);
        },
    },
    Scenario {
        file: "export-manual.png",
        setup: |app| {
            objects(app);
            signed_in(app);
            app.headless_lefa_link("voltron", 5);
            app.headless_manual_bar(BarAction::Mode(Mode::Preview));
            app.headless_manual_pick(OBJECTS_PAGE, None);
            let pdf = out_dir().join("exports").join("Voltron - Full build.pdf");
            app.headless_manual_export(&pdf, ExportFormat::Pdf, Quality::Print, None);
            if let Err(e) = app.headless_manual_export_run() {
                eprintln!("PDF export failed: {e}");
            }
            app.headless_export_manual();
        },
    },
    Scenario {
        file: "get-parts.png",
        setup: |app| {
            linked_sample(app);
            app.headless_select_part(SELECTED_PART);
            app.headless_get_parts();
        },
    },
    // The parts lists in the export center. Each writes its file into
    // `exports/` too, so the capture comes with what it describes.
    Scenario {
        file: "export-parts-csv.png",
        setup: |app| {
            sample(app);
            app.headless_select_part(SELECTED_PART);
            let to = out_dir().join("exports").join("Voltron.csv");
            app.headless_export_center(ExportKind::PartsCsv, Scope::All, &to);
            app.headless_export_now();
        },
    },
    Scenario {
        file: "export-bricklink.png",
        setup: |app| {
            sample(app);
            app.headless_select_part(SELECTED_PART);
            let to = out_dir().join("exports").join("Voltron.xml");
            app.headless_export_center(ExportKind::BrickLinkXml, Scope::All, &to);
            app.headless_export_now();
        },
    },
    // The 3D model, written: a GLB, and an STL a file per colour.
    Scenario {
        file: "export-3d-glb.png",
        setup: |app| {
            sample(app);
            let to = out_dir().join("exports").join("Voltron.glb");
            app.headless_model_export(litor_desktop::ui::export::ModelExport::default());
            app.headless_export_center(ExportKind::Model3d, Scope::All, &to);
            app.headless_export_now();
        },
    },
    Scenario {
        file: "export-3d-stl.png",
        setup: |app| {
            sample(app);
            let to = out_dir().join("exports").join("Voltron.stl");
            let choices = litor_desktop::ui::export::ModelExport {
                format: litor_desktop::ui::export::MeshFormat::Stl,
                per_colour: true,
                ..Default::default()
            };
            app.headless_model_export(choices);
            app.headless_export_center(ExportKind::Model3d, Scope::All, &to);
        },
    },
];

/// A LEFA revision, as the server lists it.
fn revision(number: u32, label: &str, parts: u32, days_ago: u64, current: bool) -> litor_lefa::Revision {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs()) - days_ago * 86_400 - 300;
    let (y, m, d) = civil(secs / 86_400);
    serde_json::from_value(serde_json::json!({
        "id": format!("r{number}"), "number": number, "label": label, "status": "ready", "partCount": parts, "isCurrent": current,
        "createdAt": format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:00.000Z", (secs % 86_400) / 3_600, (secs % 3_600) / 60)
    }))
    .expect("a canned revision")
}

/// The sample, saved to a file and linked to Voltron: synced as v5
/// yesterday, changed here since, with v4 public.
fn linked(app: &mut LitorApp) {
    sample(app);
    signed_in(app);
    app.headless_lefa_link("voltron", 5);
    // A folder of its own, emptied, so each scenario starts a fresh history.
    let dir = out_dir().join("lefa-linked");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
    app.headless_save_to(&dir.join("Voltron.litor"));
    app.headless_share_synced(5, 86_400 + 3_600, false);
    app.headless_save_to(&dir.join("Voltron.litor"));
    let project: litor_lefa::Project = serde_json::from_value(serde_json::json!({
        "id": "voltron", "title": "Voltron", "url": "/projects/voltron", "status": "published", "hasModel": true, "currentRevision": 4,
        "latestRevision": { "number": 5, "status": "ready", "partCount": 2317 }
    }))
    .expect("a canned project");
    app.headless_share_project(project);
    app.headless_share_revisions(vec![
        revision(5, "Sword rebuilt", 2317, 1, false),
        revision(4, "First complete build", 2281, 9, true),
        revision(3, "Head and crest", 2402, 17, false),
    ]);
}

/// The status bar's account of a sync at 68%, or of one that failed there.
fn sync_activity(failed: Option<&str>) -> litor_desktop::app::lefa::Activity {
    use litor_desktop::app::lefa::{Activity, LefaAction, Step, StepState};
    let upload = match failed {
        Some(_) => Step::new("Upload revision", StepState::Failed).note("Connection lost"),
        None => Step::new("Upload revision", StepState::Current).note("68%"),
    };
    Activity {
        label: if failed.is_some() { "Sync failed".into() } else { "Syncing Voltron".into() },
        detail: "Revision 16 goes up as v6 · private".into(),
        progress: failed.is_none().then_some(0.68),
        steps: vec![
            Step::new("Prepare package", StepState::Done).note("38.4 MB"),
            upload,
            Step::new("Convert on LEFA", StepState::Waiting),
            Step::new("Update feedback pins", StepState::Waiting),
        ],
        error: failed.map(str::to_owned),
        retry: failed.map(|_| LefaAction::Sync),
        cancel: None,
    }
}

/// The sample, signed in and linked to the Voltron project.
fn linked_sample(app: &mut LitorApp) {
    sample(app);
    signed_in(app);
    app.headless_lefa_link("voltron", 5);
}

/// Signed out of LEFA, whatever this machine's keychain holds.
fn signed_out(app: &mut LitorApp) {
    app.headless_skip_tips();
    app.headless_lefa(None, Vec::new(), &[], &out_dir().join("lefa-copies"));
}

/// Signed in as @creator, with the projects the designs draw: one in each
/// state, some with a copy here.
fn signed_in(app: &mut LitorApp) {
    app.headless_skip_tips();
    let me: litor_lefa::Me = serde_json::from_value(serde_json::json!({
        "user": { "id": "u1", "handle": "creator", "displayName": "Creator", "avatarUrl": null },
        "token": { "name": "Litor on this Mac", "prefix": "lefa_0f3", "createdAt": "2026-11-20T03:00:00.000Z", "lastUsedAt": null }
    }))
    .expect("a canned account");
    let project = |id: &str, title: &str, latest: Option<u32>, photos: u32, days_ago: u64| -> litor_lefa::Project {
        let at = std::time::SystemTime::now() - Duration::from_secs(days_ago * 86_400 + 600);
        let secs = at.duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let (y, m, d) = civil(secs / 86_400);
        serde_json::from_value(serde_json::json!({
            "id": id, "title": title, "url": format!("/projects/{id}"), "hasModel": latest.is_some(),
            "photoCount": photos, "status": "draft",
            "latestRevision": latest.map(|n| serde_json::json!({ "number": n, "status": "ready" })),
            "updatedAt": format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:00.000Z", (secs % 86_400) / 3_600, (secs % 3_600) / 60)
        }))
        .expect("a canned project")
    };
    let projects = vec![
        project("voltron", "Voltron", Some(5), 0, 0),
        project("turtle", "Boiler Turtle", Some(3), 0, 0),
        project("elephant", "Steampunk Elephant", Some(3), 0, 2),
        project("dragon", "Clockwork Dragon", Some(5), 0, 1),
        project("airship", "Steam Airship", Some(2), 0, 4),
        project("beetle", "Brass Beetle", None, 12, 9),
    ];
    let copies = [("voltron", 5, true), ("turtle", 2, true), ("elephant", 2, false), ("dragon", 5, false), ("Clockwork Spider", 1, false)];
    app.headless_lefa(Some(me), projects, &copies, &out_dir().join("lefa-copies"));
}

/// Days since the epoch as a calendar date.
fn civil(days: u64) -> (i64, u32, u32) {
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(month <= 2), month, day)
}

/// Which part the selection scenarios pick: one well inside the model.
const SELECTED_PART: usize = 40;

/// The page the page-object scenarios work on: two steps side by side.
const OBJECTS_PAGE: usize = 7;

/// Where the screens go, for the scenarios that write files.
static OUT: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

fn out_dir() -> PathBuf {
    OUT.get().cloned().unwrap_or_else(|| PathBuf::from("screens"))
}

/// A manual with an arrow into a step's picture, a callout under it, and a
/// text block too near the edge.
fn objects(app: &mut LitorApp) {
    sample(app);
    app.headless_command(Command::Mode(Tab::Instructions));
    app.headless_manual(DocsAction::Create(Template::TwoPerPage));
    app.headless_manual_pick(OBJECTS_PAGE, None);
    app.headless_manual_put(OBJECTS_PAGE, PageTool::Arrow, [40.0, 76.0], [62.0, 112.0], None);
    app.headless_manual_put(OBJECTS_PAGE, PageTool::Callout, [86.0, 166.0], [142.0, 177.0], Some("Press firmly until it clicks"));
    app.headless_manual_put(OBJECTS_PAGE, PageTool::Text, [190.0, 188.0], [288.0, 197.0], Some("Turn the wing over"));
}

/// The sample model open in BUILD, with the guidance already seen.
fn sample(app: &mut LitorApp) {
    app.headless_skip_tips();
    app.headless_load_sample();
}

fn workspace_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let out = PathBuf::from(args.next().unwrap_or_else(|| "screens".into()));
    let scale: f32 = args.next().and_then(|s| s.parse().ok()).unwrap_or(1.0);
    std::fs::create_dir_all(&out)?;
    let _ = OUT.set(out.canonicalize().unwrap_or_else(|_| out.clone()));

    // Before any thread exists: environment changes are only sound then.
    let home = std::env::temp_dir().join(format!("litor-screens-{}", std::process::id()));
    if std::env::var_os("LITOR_LDRAW_PATH").is_none()
        && let Some(real) = std::env::var_os("HOME")
    {
        let ldraw = PathBuf::from(real).join("ldraw");
        if ldraw.join("parts").is_dir() {
            // SAFETY: single-threaded so far.
            unsafe { std::env::set_var("LITOR_LDRAW_PATH", &ldraw) };
        }
    }
    // SAFETY: single-threaded so far.
    unsafe { std::env::set_var("HOME", &home) };
    // The same pictures on every machine: English unless `LITOR_LANG=ko`
    // asks for Korean, whatever the machine itself is set to.
    litor_desktop::i18n::pin_system(litor_desktop::i18n::Lang::En);
    if let Some(lang) = litor_desktop::i18n::env_override() {
        eprintln!("language: {}", lang.code());
    }

    let gpu = Gpu::new()?;
    eprintln!("adapter: {}", gpu.state.adapter.get_info().name);

    // `LITOR_SCREENS=instructions` captures only the scenarios whose file
    // name has that in it; `LITOR_SCREENS_ONLY=photo,pose` names them exactly.
    let only = std::env::var("LITOR_SCREENS").unwrap_or_default();
    let exact: Option<Vec<String>> =
        std::env::var("LITOR_SCREENS_ONLY").ok().map(|s| s.split(',').map(|n| format!("{}.png", n.trim())).collect());
    for scenario in SCENARIOS
        .iter()
        .filter(|s| s.file.contains(only.as_str()))
        .filter(|s| exact.as_ref().is_none_or(|o| o.iter().any(|n| n == s.file)))
    {
        // A first launch every time: nothing one scenario saved leaks into
        // the next.
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home)?;

        let mut screen = Screen::new(&gpu, scale);
        let start = Instant::now();
        while !screen.app.headless_catalog_ready() {
            if start.elapsed() > CATALOG_TIMEOUT {
                return Err("the part library did not load in time".into());
            }
            screen.frame(&gpu, false);
        }
        (scenario.setup)(&mut screen.app);
        let settle = Instant::now();
        let mut frames = 0;
        while frames < SETTLE_FRAMES || settle.elapsed() < SETTLE_TIME {
            screen.frame(&gpu, false);
            frames += 1;
        }
        let pixels = screen.frame(&gpu, true).expect("the last frame is read back");
        let path = out.join(scenario.file);
        let (w, h) = screen.physical();
        image::save_buffer(&path, &pixels, w, h, image::ColorType::Rgba8)?;
        println!("{}", path.display());
    }
    let _ = std::fs::remove_dir_all(&home);
    Ok(())
}

/// A device with no surface, and the egui renderer the app registers its
/// viewport and thumbnail textures with.
struct Gpu {
    state: egui_wgpu::RenderState,
}

impl Gpu {
    fn new() -> Result<Self, Box<dyn std::error::Error>> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            force_fallback_adapter: false,
            compatible_surface: None,
            ..Default::default()
        }))?;
        let (device, queue) =
            pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))?;
        let renderer =
            egui_wgpu::Renderer::new(&device, FORMAT, egui_wgpu::RendererOptions::default());
        Ok(Self {
            state: egui_wgpu::RenderState {
                available_adapters: vec![adapter.clone()],
                adapter,
                instance,
                device,
                queue,
                target_format: FORMAT,
                renderer: Arc::new(egui::mutex::RwLock::new(renderer)),
            },
        })
    }
}

/// One app, one egui context and the texture its frames are drawn into.
struct Screen {
    ctx: egui::Context,
    app: LitorApp,
    frame: eframe::Frame,
    scale: f32,
    target: wgpu::Texture,
    start: Instant,
}

impl Screen {
    fn new(gpu: &Gpu, scale: f32) -> Self {
        let ctx = egui::Context::default();
        litor_desktop::theme::apply(&ctx);
        let mut app = LitorApp::with_render_state(&gpu.state);
        // Before the first frame, which is when the account check reads the
        // token: a capture is the same on every machine, signed in or not.
        app.headless_without_keychain();
        if let Some(chrome) = std::env::var("LITOR_CHROME").ok().as_deref().and_then(WindowChrome::from_name) {
            app.headless_window_chrome(chrome);
        }
        // `LITOR_THEME=light` draws every screen in the light theme.
        if std::env::var("LITOR_THEME").is_ok_and(|v| v.eq_ignore_ascii_case("light")) {
            app.headless_appearance(litor_desktop::settings::Appearance::Light);
        }
        let (w, h) = physical(scale);
        let target = gpu.state.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("litor.screens.target"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        Self { ctx, app, frame: eframe::Frame::_new_kittest(), scale, target, start: Instant::now() }
    }

    fn physical(&self) -> (u32, u32) {
        physical(self.scale)
    }

    /// Run one frame of the app and draw it; with `read`, return its pixels
    /// as tightly packed RGBA8.
    fn frame(&mut self, gpu: &Gpu, read: bool) -> Option<Vec<u8>> {
        let rect = egui::Rect::from_min_size(egui::Pos2::ZERO, size());
        let mut raw = egui::RawInput {
            screen_rect: Some(rect),
            time: Some(self.start.elapsed().as_secs_f64()),
            focused: true,
            max_texture_side: Some(gpu.state.device.limits().max_texture_dimension_2d as usize),
            ..Default::default()
        };
        let viewport = raw.viewports.entry(egui::ViewportId::ROOT).or_default();
        viewport.native_pixels_per_point = Some(self.scale);
        viewport.inner_rect = Some(rect);
        viewport.focused = Some(true);

        let (app, frame) = (&mut self.app, &mut self.frame);
        let mut output = self.ctx.run_ui(raw, |ui| {
            app.logic(ui.ctx(), frame);
            app.ui(ui, frame);
        });
        let ppp = output.pixels_per_point;
        let jobs = self.ctx.tessellate(output.shapes, ppp);
        let (w, h) = self.physical();
        let screen = egui_wgpu::ScreenDescriptor { size_in_pixels: [w, h], pixels_per_point: ppp };

        let (device, queue) = (&gpu.state.device, &gpu.state.queue);
        let mut renderer = gpu.state.renderer.write();
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                renderer.update_texture(device, queue, *id, delta);
            }
        }
        let mut encoder = device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.screens") });
        let extra = renderer.update_buffers(device, queue, &mut encoder, &jobs, &screen);
        let view = self.target.create_view(&wgpu::TextureViewDescriptor::default());
        // What eframe clears the window to before egui draws over it.
        let [r, g, b, _] = self.app.clear_color(&self.ctx.global_style().visuals);
        {
            let mut pass = encoder
                .begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("litor.screens.egui"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: r as f64,
                                g: g as f64,
                                b: b as f64,
                                a: 1.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                })
                .forget_lifetime();
            renderer.render(&mut pass, &jobs, &screen);
        }
        queue.submit(extra.into_iter().chain([encoder.finish()]));
        for id in &output.textures_delta.free {
            renderer.free_texture(id);
        }
        drop(renderer);
        // Applied above; epaint refuses to drop a delta it thinks was not.
        output.textures_delta.clear();

        if read { Some(read_back(device, queue, &self.target, w, h)) } else { None }
    }
}

fn physical(scale: f32) -> (u32, u32) {
    let size = size();
    ((size.x * scale).round() as u32, (size.y * scale).round() as u32)
}

/// Copy the texture out, dropping the 256-byte row padding.
fn read_back(device: &wgpu::Device, queue: &wgpu::Queue, texture: &wgpu::Texture, w: u32, h: u32) -> Vec<u8> {
    let padded = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let staging = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("litor.screens.readback"),
        size: (padded * h) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("litor.screens.readback") });
    encoder.copy_texture_to_buffer(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
    );
    queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    staging.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    device.poll(wgpu::PollType::wait_indefinitely()).expect("the readback completes");
    rx.recv().expect("map callback").expect("the readback maps");
    let mapped = staging.slice(..).get_mapped_range().expect("mapped range");
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    for row in 0..h {
        let start = (row * padded) as usize;
        pixels.extend_from_slice(&mapped[start..start + (w * 4) as usize]);
    }
    drop(mapped);
    staging.unmap();
    pixels
}
