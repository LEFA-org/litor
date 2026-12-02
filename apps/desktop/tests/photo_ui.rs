//! PHOTO's docks, bottom tabs and camera-view banner, drawn at a dock's size
//! and read back by name.

use egui_kittest::Harness;
use egui_kittest::kittest::{NodeT, Queryable};
use litor_desktop::ui::photo::{
    self, DockTab, Docks, Draft, Info, LookPreset, OutdatedAction, PanelAction, QueueAction, QueueRow, QueueState,
    Rendering, ShotAction, ShotInfo,
};
use litor_photo::stage::{Stage, StageInstance};
use litor_photo::{Scene, Shot};

struct State {
    scene: Scene,
    stage: Stage,
    draft: Draft,
    settings: litor_desktop::settings::Photo,
    shots: Vec<Shot>,
    poses: Vec<String>,
    left: PanelAction,
    right: PanelAction,
    rendering: Option<Rendering>,
}

fn shot(name: &str, lens: f32, pose: Option<&str>) -> Shot {
    let mut scene = Scene::default();
    scene.lens.focal_length_mm = lens;
    let mut shot = Shot::new(name, scene);
    if let Some(pose) = pose {
        let mut inst = StageInstance::new("Main");
        inst.pose = Some(pose.to_owned());
        shot.stage = Some(Stage { instances: vec![inst], ..Stage::default() });
    }
    shot
}

fn state() -> State {
    let mut stage = Stage::default();
    let mut main = StageInstance::new("Main");
    main.pose = Some("Takeoff".into());
    let mut copy = StageInstance::new("Voltron · copy");
    copy.pose = Some("Glide".into());
    copy.visible = false;
    stage.instances = vec![main, copy];
    let shots = vec![shot("Hero", 50.0, Some("Takeoff")), shot("Front", 85.0, None)];
    let draft = Draft {
        current: Some(0),
        info: Info {
            shots: vec![ShotInfo { thumb: None, outdated: true }, ShotInfo::default()],
            project: "Voltron".into(),
            date: "20261128".into(),
            model_centre: Some([0.0, 24.0, 0.0]),
            instance_colours: vec![None, None],
            revision: Some(16),
        },
        ..Draft::default()
    };
    let settings = litor_desktop::settings::Photo { filename_template: "{project} - {shot}".into(), ..Default::default() };
    State {
        scene: Scene::default(),
        stage,
        draft,
        settings,
        shots,
        poses: vec!["Takeoff".into(), "Glide".into()],
        left: PanelAction::default(),
        right: PanelAction::default(),
        rendering: None,
    }
}

fn docks(s: &mut State) -> Docks<'_> {
    Docks {
        scene: &mut s.scene,
        stage: &mut s.stage,
        draft: &mut s.draft,
        settings: &mut s.settings,
        shots: &s.shots,
        poses: &s.poses,
        status: "",
        rendering: s.rendering,
    }
}

fn left_dock(state: State) -> Harness<'static, State> {
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<State>::builder()
        .with_size(egui::vec2(260.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut State| {
                let action = photo::context(ui, &mut docks(s));
                if action != PanelAction::default() {
                    s.left = action;
                }
            },
            state,
        );
    harness.run();
    harness
}

fn right_dock(state: State) -> Harness<'static, State> {
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<State>::builder()
        .with_size(egui::vec2(300.0, 900.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, s: &mut State| {
                let action = photo::inspector(ui, &mut docks(s));
                if action != PanelAction::default() {
                    s.right = action;
                }
            },
            state,
        );
    harness.run();
    harness
}

/// Every name and description in the tree.
fn words<S>(harness: &Harness<'_, S>) -> Vec<String> {
    let mut out = Vec::new();
    for node in harness.root().children_recursive() {
        let node = node.accesskit_node();
        out.extend(node.label());
        out.extend(node.description().map(|d| d.to_string()));
        out.extend(node.value().map(|v| v.to_string()));
    }
    out
}

fn has<S>(harness: &Harness<'_, S>, text: &str) -> bool {
    words(harness).iter().any(|w| w.contains(text))
}

#[test]
fn the_left_dock_shows_the_stage_and_the_shots() {
    let harness = left_dock(state());
    for wanted in [
        "Stage",
        "Add to the stage",
        "Voltron",
        "Pose Takeoff · original colours",
        "Pose Glide · original colours",
        "Backdrop",
        "Sweep · white",
        "Lights",
        "Shots · 2",
        "From view",
        "Hero",
        "16:9 · 50 mm · Takeoff",
        "Front",
        "16:9 · 85 mm",
    ] {
        assert!(has(&harness, wanted), "{wanted} is missing");
    }
    // Only the outdated shot carries the tag.
    assert!(has(&harness, "16:9 · 50 mm · Takeoff · Outdated"));
    assert!(!has(&harness, "16:9 · 85 mm · Outdated"));
    // Each row has an eye, and a hidden one says so.
    let eye = harness.get_by_label("Show Voltron · copy");
    assert_eq!(eye.accesskit_node().toggled(), Some(egui::accesskit::Toggled::False), "the hidden copy's eye is closed");
}

#[test]
fn the_eye_hides_an_instance_and_a_shot_click_applies_it() {
    let mut harness = left_dock(state());
    harness.get_by_label("Show Voltron").click();
    harness.run();
    assert!(!harness.state().stage.instances[0].visible, "the eye hid the instance");
    assert!(harness.state().left.stage_changed);

    harness.get_by_label("Front").click();
    harness.run();
    assert_eq!(harness.state().left.shot, Some(ShotAction::Apply(1)));

    harness.get_by_label("From view").click();
    harness.run();
    assert_eq!(harness.state().left.shot, Some(ShotAction::Capture));
}

#[test]
fn the_eye_on_the_backdrop_makes_it_transparent_and_back() {
    let mut harness = left_dock(state());
    harness.get_by_label("Show Backdrop").click();
    harness.run();
    assert_eq!(harness.state().scene.backdrop, litor_photo::Backdrop::Transparent);
    harness.get_by_label("Show Backdrop").click();
    harness.run();
    assert_eq!(harness.state().scene.backdrop, litor_photo::Backdrop::InfiniteWhite);
}

#[test]
fn the_right_dock_names_the_shot_and_has_four_tabs() {
    let mut s = state();
    s.draft.info.shots[0].outdated = false;
    let harness = right_dock(s);
    for wanted in ["Hero", "Shot 1 of 2 · camera unlocked", "Camera", "Look", "Output", "Animation", "Update shot", "Take photo"] {
        assert!(has(&harness, wanted), "{wanted} is missing");
    }
    // Camera: framing, shape, lens, position, depth of field, the lock.
    for wanted in [
        "Front", "Side", "Top", "Isometric", "Detail", "1:1", "4:5", "16:9", "9:16", "3:2", "Lens", "14 mm",
        "200 mm", "Looks at", "Aperture", "Lock camera",
    ] {
        assert!(has(&harness, wanted), "the Camera tab has no {wanted}");
    }
}

#[test]
fn an_outdated_shot_says_so_in_the_header() {
    let harness = right_dock(state());
    assert!(has(&harness, "Shot 1 of 2 · outdated since rev 16"));
}

#[test]
fn the_look_tab_has_twelve_presets() {
    let mut s = state();
    s.draft.tab = DockTab::Look;
    let mut harness = right_dock(s);
    let looks = LookPreset::all();
    assert_eq!(looks.len(), 12);
    for look in &looks {
        assert!(harness.query_by_label(look.label()).is_some(), "no {} tile", look.label());
    }
    for wanted in ["Backdrop", "Exposure", "Colour temp", "Shadows", "Finish"] {
        assert!(has(&harness, wanted), "the Look tab has no {wanted}");
    }
    harness.get_by_label("Dark Showcase").click();
    harness.run();
    assert!(LookPreset::Real(litor_photo::real::RealPreset::DarkShowcase).matches(&harness.state().scene));
}

#[test]
fn the_look_tab_has_the_floor_reflection_and_the_stud_logo_both_off() {
    let mut s = state();
    s.draft.tab = DockTab::Look;
    let mut harness = right_dock(s);
    for wanted in ["Floor reflection", "Stud logo"] {
        assert!(has(&harness, wanted), "the Look tab has no {wanted}");
    }
    assert_eq!(harness.state().scene.floor_reflection, 0.0);
    assert!(!harness.state().scene.stud_logo);

    harness.get_by_label("Stud logo").click();
    harness.run();
    assert!(harness.state().scene.stud_logo);
    harness.get_by_label("Stud logo").click();
    harness.run();
    assert!(!harness.state().scene.stud_logo, "and off again");
}

#[test]
fn a_transparent_backdrop_has_no_floor_to_reflect_in() {
    let mut s = state();
    s.draft.tab = DockTab::Look;
    s.scene.backdrop = litor_photo::Backdrop::Transparent;
    let harness = right_dock(s);
    let slider = harness.get_by_label("Floor reflection");
    assert!(slider.accesskit_node().is_disabled(), "the slider is greyed out without a floor");
}

#[test]
fn the_output_tab_says_what_the_file_will_be() {
    let mut s = state();
    s.draft.tab = DockTab::Output;
    s.scene.export = litor_photo::ExportSize::Uhd4K;
    let mut harness = right_dock(s);
    for wanted in ["PNG", "WebP", "1080", "1440", "4K", "Transparent background", "File name", "Folder"] {
        assert!(has(&harness, wanted), "the Output tab has no {wanted}");
    }
    assert!(has(&harness, "Result: Voltron - Hero.png · 3840 × 2160 · about 9 MB"), "{:?}", words(&harness));

    harness.get_by_label("Transparent background").click();
    harness.run();
    assert_eq!(harness.state().scene.backdrop, litor_photo::Backdrop::Transparent);
}

#[test]
fn take_photo_and_update_shot_come_back_as_actions() {
    let mut harness = right_dock(state());
    harness.get_by_label("Take photo").click();
    harness.run();
    assert!(harness.state().right.export);
    harness.get_by_label("Update shot").click();
    harness.run();
    assert!(harness.state().right.update_shot);
}

#[test]
fn a_photo_being_rendered_says_where_it_is_and_can_be_stopped() {
    let mut s = state();
    s.rendering = Some(Rendering { size: (7000, 3000), stage: "Preparing the parts", fraction: Some(0.25) });
    let mut harness = right_dock(s);
    assert!(has(&harness, "Rendering 7000 × 3000 · Preparing the parts"));
    // One render at a time: the footer is the render's until it is done.
    assert!(harness.query_by_label("Take photo").is_none());
    harness.get_by_label("Cancel").click();
    harness.run();
    assert!(harness.state().right.cancel_render);
}

#[test]
fn the_hero_shot_is_marked_and_the_menu_makes_or_unmakes_it() {
    let mut s = state();
    s.shots[1].hero = true;
    let harness = left_dock(s);
    assert!(has(&harness, "Hero shot · 16:9 · 85 mm"), "the hero says so");
    assert!(!has(&harness, "Hero shot · 16:9 · 50 mm"), "and only the hero");

    // The current shot, from the right dock's menu: it is not the hero.
    let mut harness = right_dock(state());
    harness.get_by_label("Shot actions").click();
    harness.run();
    harness.get_by_label("Make hero shot").click();
    harness.run();
    assert_eq!(harness.state().right.shot, Some(ShotAction::Hero(0)));

    let mut s = state();
    s.shots[0].hero = true;
    let mut harness = right_dock(s);
    harness.get_by_label("Shot actions").click();
    harness.run();
    harness.get_by_label("Not the hero shot").click();
    harness.run();
    assert_eq!(harness.state().right.shot, Some(ShotAction::Hero(0)));
}

#[test]
fn without_a_shot_update_is_greyed_out() {
    let mut s = state();
    s.draft.current = None;
    let harness = right_dock(s);
    assert!(has(&harness, "Free view"));
    assert!(has(&harness, "Not saved as a shot · camera unlocked"));
    assert!(harness.get_by_label("Update shot").accesskit_node().is_disabled());
}

#[test]
fn the_render_queue_offers_one_thing_per_row() {
    let rows = vec![
        QueueRow { title: "Hero · 3840 × 2160 PNG".into(), state: QueueState::Rendering { done: 0, total: 2 } },
        QueueRow { title: "Front · 2160 × 2700 WebP".into(), state: QueueState::Queued { place: 2 } },
        QueueRow { title: "Wing detail · 2160 × 2160 PNG".into(), state: QueueState::Done { bytes: 8_400_000 } },
        QueueRow {
            title: "Lineup · 3840 × 2160 PNG".into(),
            state: QueueState::Failed { reason: "out of GPU memory at 4K".into() },
        },
    ];
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<(Vec<QueueRow>, Option<QueueAction>)>::builder()
        .with_size(egui::vec2(600.0, 500.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, (rows, picked)| {
                if let Some(a) = photo::render_queue(ui, rows) {
                    *picked = Some(a);
                }
            },
            (rows, None),
        );
    harness.run();
    for wanted in [
        "Rendering · 1 of 2",
        "Queued · 2nd",
        "Done · 8.4 MB",
        "Failed · out of GPU memory at 4K",
        "Cancel",
        "Remove",
        "Show in Finder",
        "Retry",
    ] {
        assert!(has(&harness, wanted), "{wanted} is missing");
    }
    harness.get_by_label("Retry").click();
    harness.run();
    assert_eq!(harness.state().1, Some(QueueAction::Retry(3)));
}

#[test]
fn the_shot_strip_marks_the_current_card_and_applies_a_click() {
    let shots = vec![shot("Hero", 50.0, None), shot("Front", 85.0, None)];
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<(Vec<Shot>, Option<usize>)>::builder()
        .with_size(egui::vec2(600.0, 200.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            |ui, (shots, picked)| {
                if let Some(i) = photo::shot_strip(ui, shots, &[], Some(0)) {
                    *picked = Some(i);
                }
            },
            (shots, None),
        );
    harness.run();
    assert_eq!(harness.get_by_label("Hero").accesskit_node().toggled(), Some(egui::accesskit::Toggled::True));
    assert_eq!(harness.get_by_label("Front").accesskit_node().toggled(), Some(egui::accesskit::Toggled::False));
    harness.get_by_label("Front").click();
    harness.run();
    assert_eq!(harness.state().1, Some(1));
}

#[test]
fn the_outdated_banner_offers_keep_and_rerender() {
    let title = photo::outdated_title("Hero", Some(14), Some(16));
    assert_eq!(title, "Hero was taken on rev 14 · the model is now rev 16");
    assert_eq!(photo::outdated_title("Hero", Some(16), Some(16)), "Hero was taken on rev 16 · the model has changed since");
    assert_eq!(photo::outdated_title("Hero", None, None), "Hero was taken before the model last changed");
    // The labels looked for are the Mac's: "Cmd+S", "Show in Finder".
    litor_desktop::i18n::set_platform(litor_desktop::i18n::Platform::Mac);
    let mut harness = Harness::<Option<OutdatedAction>>::builder()
        .with_size(egui::vec2(700.0, 120.0))
        .with_context_setup(litor_desktop::theme::apply)
        .build_ui_state(
            move |ui, picked| {
                if let Some(a) = photo::outdated_banner(ui, &title) {
                    *picked = Some(a);
                }
            },
            None,
        );
    harness.run();
    assert!(has(&harness, "Hero was taken on rev 14 · the model is now rev 16"));
    harness.get_by_label("Re-render").click();
    harness.run();
    assert_eq!(*harness.state(), Some(OutdatedAction::Rerender));
    harness.get_by_label("Keep old image").click();
    harness.run();
    assert_eq!(*harness.state(), Some(OutdatedAction::Keep));
}

#[test]
fn small_rules() {
    // A shot dropped into a gap lands there.
    assert_eq!(photo::moved_to(0, 3), 2);
    assert_eq!(photo::moved_to(3, 0), 0);
    // The readouts under the frame.
    let mut scene = Scene::default();
    scene.exposure_ev = 0.3;
    scene.lighting.key.temperature_k = 5200.0;
    scene.lighting.shadow_strength = 0.6;
    assert_eq!(photo::exposure_readouts(&scene), ["EV +0.3".to_owned(), "5200 K".to_owned(), "Shadows 60%".to_owned()]);
    // The frame keeps clear of the bars over the viewport, unless there is no room.
    let viewport = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(1000.0, 700.0));
    assert!(viewport.contains_rect(photo::frame_area(viewport)));
    assert!(photo::frame_area(viewport).top() > viewport.top());
    let tiny = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(150.0, 100.0));
    assert_eq!(photo::frame_area(tiny), tiny);
}

// -- the Animation tab ---------------------------------------------------------

#[test]
fn two_clicks_from_photo_to_a_turntable_gif() {
    let mut harness = right_dock(state());
    // One: the tab.
    harness.get_by_label("Animation").click();
    harness.run();
    assert_eq!(harness.state().draft.tab, DockTab::Animation);
    // What the defaults make, before anything is touched.
    for wanted in ["Turntable", "Build up", "Length", "Frame rate", "GIF", "PNG frames", "720", "Preview", "Folder"] {
        assert!(has(&harness, wanted), "the Animation tab has no {wanted}");
    }
    assert!(has(&harness, "Voltron - Hero turntable.gif · 720 × 404 · 90 frames · about"), "{:?}", words(&harness));
    assert!(has(&harness, "Frame 1 of 90 · 0 s of 6 s"), "{:?}", words(&harness));
    assert!(!has(&harness, "Large for a GIF"), "the default is no warning");
    // Two: the footer's one button.
    harness.get_by_label("Render GIF").click();
    harness.run();
    assert_eq!(harness.state().right.animation, Some(photo::AnimAction::Render));
    assert!(harness.query_by_label("Take photo").is_none(), "the footer is the animation's on this tab");
}

#[test]
fn a_build_up_says_how_many_steps_and_waits_for_some() {
    let mut s = state();
    s.draft.tab = DockTab::Animation;
    s.settings.animation.kind = litor_photo::animation::Kind::BuildUp;
    let harness = right_dock(s);
    assert!(has(&harness, "No steps with parts yet"), "{:?}", words(&harness));
    for wanted in ["Per step", "New parts", "Appear", "Drop in", "Hold at end"] {
        assert!(has(&harness, wanted), "a build has no {wanted}");
    }
    assert!(harness.get_by_label("Render GIF").accesskit_node().is_disabled(), "nothing to render yet");

    let mut s = state();
    s.draft.tab = DockTab::Animation;
    s.settings.animation.kind = litor_photo::animation::Kind::BuildUp;
    s.draft.anim.info.stages = 12;
    s.draft.anim.frame = 11;
    let harness = right_dock(s);
    assert!(has(&harness, "12 steps, in the model's order"));
    // Twelve steps of three periods at 15 fps, the last held two seconds.
    assert!(has(&harness, "Frame 12 of 12 · 2.2 s of 4.4 s"), "{:?}", words(&harness));
    assert!(!harness.get_by_label("Render GIF").accesskit_node().is_disabled());
}

#[test]
fn a_huge_gif_is_warned_about_before_it_starts() {
    let mut s = state();
    s.draft.tab = DockTab::Animation;
    s.settings.animation.gif_width = litor_photo::animation::GifWidth::W1080;
    s.settings.animation.fps = 30;
    s.settings.animation.seconds = 20.0;
    let harness = right_dock(s);
    assert!(has(&harness, "Large for a GIF"), "{:?}", words(&harness));
}

#[test]
fn an_animation_being_rendered_says_which_frame_and_can_be_stopped() {
    let mut s = state();
    s.draft.tab = DockTab::Animation;
    s.draft.anim.info.running = Some(photo::AnimProgress { stage: "Rendering frames", done: 29, total: 90, eta: Some(42.0) });
    let mut harness = right_dock(s);
    assert!(has(&harness, "Frame 30 of 90 · about 42 s left"), "{:?}", words(&harness));
    assert!(harness.query_by_label("Render GIF").is_none(), "one render at a time");
    harness.get_by_label("Cancel").click();
    harness.run();
    assert_eq!(harness.state().right.animation, Some(photo::AnimAction::Cancel));
}

#[test]
fn a_finished_animation_says_how_big_it_came_out_and_opens_its_folder() {
    let mut s = state();
    s.draft.tab = DockTab::Animation;
    s.draft.anim.info.last =
        Some(photo::AnimDone { path: "/pictures/Voltron - Hero turntable.gif".into(), bytes: 6_400_000, files: 1, seconds: 21.0 });
    let mut harness = right_dock(s);
    assert!(has(&harness, "Saved Voltron - Hero turntable.gif · 6.4 MB · 21 s"), "{:?}", words(&harness));
    harness.get_by_label("Open folder").click();
    harness.run();
    assert_eq!(harness.state().right.animation, Some(photo::AnimAction::OpenFolder));
}

#[test]
fn the_preview_plays_and_pauses() {
    let mut s = state();
    s.draft.tab = DockTab::Animation;
    let mut harness = right_dock(s);
    assert!(harness.query_by_label("Animation frame").is_some(), "the slider");
    harness.get_by_label("Play").click();
    // Playing keeps asking for frames: step rather than wait to settle.
    harness.run_steps(3);
    assert!(harness.state().draft.anim.playing.is_some(), "playing");
    harness.get_by_label("Pause").click();
    harness.run_steps(3);
    assert!(harness.state().draft.anim.playing.is_none(), "paused");
}
