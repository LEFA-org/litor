//! A part picked up to place comes in the colour it is most often made in —
//! a pin black, a plain brick light bluish grey — not in whatever was last
//! in hand. A colour chosen by hand stays while parts change, until Usual
//! colours gives the choice back; Preferences can turn the whole thing off.
//!
//! The app is built over a wgpu device with no surface (`support`), so this
//! skips itself where there is no adapter, and without the LDraw library,
//! whose parts it arms.

mod support;

use litor_desktop::app::LitorApp;

const SIZE: egui::Vec2 = egui::vec2(1440.0, 900.0);

const BLACK: u16 = 0;
const BLUE: u16 = 1;
const LIGHT_BLUISH_GREY: u16 = 71;

fn ready() -> Option<egui_kittest::Harness<'static, LitorApp>> {
    let mut harness = support::app(SIZE)?;
    if !harness.state().headless_has_ldraw() || !harness.state_mut().headless_arm_part("3001") {
        litor_parts::skip::no_library();
        return None;
    }
    Some(harness)
}

#[test]
fn each_part_picked_up_brings_its_usual_colour() {
    let Some(mut app) = ready() else { return };
    let app = app.state_mut();
    assert!(app.headless_arm_part("2780"));
    assert_eq!(app.headless_in_hand(), ("2780".to_owned(), BLACK), "a Technic pin is black");
    assert!(app.headless_arm_part("3001"));
    assert_eq!(app.headless_in_hand(), ("3001".to_owned(), LIGHT_BLUISH_GREY), "and a brick is not left black");
}

#[test]
fn a_colour_chosen_by_hand_stays_until_usual_colours_gives_it_back() {
    let Some(mut app) = ready() else { return };
    let app = app.state_mut();
    app.headless_choose_colour(BLUE);
    assert!(app.headless_colour_held());
    assert!(app.headless_arm_part("2780"));
    assert_eq!(app.headless_in_hand().1, BLUE, "the pin takes the colour chosen, not its usual black");

    app.headless_use_usual_colours();
    assert!(!app.headless_colour_held());
    assert_eq!(app.headless_in_hand(), ("2780".to_owned(), BLACK));
    assert!(app.headless_arm_part("3001"));
    assert_eq!(app.headless_in_hand().1, LIGHT_BLUISH_GREY);
}

#[test]
fn with_the_preference_off_the_colour_in_hand_never_moves() {
    let Some(mut app) = ready() else { return };
    let app = app.state_mut();
    app.headless_set_usual_colour(false);
    let before = app.headless_in_hand().1;
    assert!(app.headless_arm_part("2780"));
    assert_eq!(app.headless_in_hand().1, before);
}
