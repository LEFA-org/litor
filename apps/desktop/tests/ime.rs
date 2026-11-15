//! Korean IME input into the part search box.
//!
//! This is the A0 gate item from `docs/litor_architecture_v0.2.md` §10.3. The
//! path from a keystroke to text in the box has three layers:
//!
//! 1. macOS composes keystrokes into Hangul and emits preedit/commit events.
//! 2. `winit` surfaces them as `WindowEvent::Ime`, and `egui-winit` translates
//!    them into `egui::Event::Ime`.
//! 3. `egui`'s `TextEdit` assembles those into the string.
//!
//! Layer 3 is where the risk actually lives — an immediate-mode text widget
//! rebuilding itself every frame while holding composition state — and it is
//! testable: feed the event sequence a Korean IME really produces and check
//! what comes out. That is what this does.
//!
//! Layers 1 and 2 still need a human at a keyboard with a Korean input source.

use egui::{Event, ImeEvent};
use egui_kittest::Harness;

/// A harness dressed as the app is: Ultima's fonts and styles installed
/// before the first frame. The widgets read their fonts from the theme, and
/// egui's stock faces have no Hangul — under kittest a missing glyph panics.
fn themed<State>() -> egui_kittest::HarnessBuilder<State> {
    Harness::<State>::builder().with_context_setup(litor_desktop::theme::apply)
}


fn preedit(text: &str) -> Event {
    Event::Ime(ImeEvent::Preedit { text: text.to_owned(), active_range_chars: None })
}

fn commit(text: &str) -> Event {
    Event::Ime(ImeEvent::Commit(text.to_owned()))
}

const SEARCH_ID: &str = "litor.test.search";

/// A focused search box, built exactly as `app::parts_panel` builds its own.
///
/// Mirroring the real construction matters: the claim being made is about the
/// app's search box, not about `TextEdit` in the abstract.
fn search_box() -> Harness<'static, String> {
    let mut harness = themed().build_ui_state(
        |ui, text: &mut String| {
            ui.add(
                egui::TextEdit::singleline(text)
                    .id(egui::Id::unique(SEARCH_ID))
                    .hint_text("Search name or part number…")
                    .desired_width(f32::INFINITY),
            );
        },
        String::new(),
    );
    harness.run();
    harness
        .ctx
        .memory_mut(|m| m.request_focus(egui::Id::unique(SEARCH_ID)));
    harness.run();
    harness
}

fn feed(harness: &mut Harness<'static, String>, events: &[Event]) {
    for event in events {
        harness.input_mut().events.push(event.clone());
        harness.run();
    }
}

#[test]
fn a_single_syllable_composes_from_its_jamo() {
    let mut harness = search_box();
    // Typing ㅎ, ㅏ, ㄴ: the IME re-sends the whole syllable each time rather
    // than appending, which is exactly what a naive text widget gets wrong.
    feed(&mut harness, &[preedit("ㅎ"), preedit("하"), preedit("한"), commit("한")]);
    assert_eq!(harness.state(), "한", "got {:?}", harness.state());
}

/// Proves the tests above are discriminating rather than vacuous.
///
/// A Korean IME re-sends the **whole syllable** on every keystroke: ㅎ, then
/// 하, then 한. A widget that appended preedits instead of replacing them would
/// end up with "ㅎ하한" and still pass a test that only looked at the final
/// commit. So check the buffer mid-composition, where the difference shows.
#[test]
fn each_preedit_replaces_the_last_rather_than_appending() {
    let mut harness = search_box();

    feed(&mut harness, &[preedit("ㅎ")]);
    assert_eq!(harness.state(), "ㅎ", "the composing text should be visible");

    feed(&mut harness, &[preedit("하")]);
    assert_eq!(harness.state(), "하", "not \"ㅎ하\"");

    feed(&mut harness, &[preedit("한")]);
    assert_eq!(harness.state(), "한", "not \"ㅎ하한\"");

    feed(&mut harness, &[commit("한")]);
    assert_eq!(harness.state(), "한");
}

#[test]
fn typing_a_word_commits_each_syllable_as_the_next_one_starts() {
    let mut harness = search_box();
    // "한글": the commit for 한 arrives only when ㄱ is pressed.
    feed(
        &mut harness,
        &[
            preedit("ㅎ"),
            preedit("하"),
            preedit("한"),
            commit("한"),
            preedit("ㄱ"),
            preedit("그"),
            preedit("글"),
            commit("글"),
        ],
    );
    assert_eq!(harness.state(), "한글", "got {:?}", harness.state());
}

#[test]
fn a_dismissed_composition_leaves_nothing_behind() {
    let mut harness = search_box();
    // An empty preedit is how an IME says "composition cancelled".
    feed(&mut harness, &[preedit("ㅂ"), preedit("브"), preedit(""), commit("")]);
    assert_eq!(harness.state(), "", "a cancelled composition must not commit");
}

#[test]
fn hangul_and_ascii_mix_in_one_query() {
    let mut harness = search_box();
    feed(&mut harness, &[preedit("ㅂ"), preedit("브"), preedit("브릭"), commit("브릭")]);
    harness.input_mut().events.push(Event::Text(" 2x4".to_owned()));
    harness.run();
    assert_eq!(harness.state(), "브릭 2x4", "got {:?}", harness.state());
}

#[test]
fn a_composed_syllable_counts_as_one_character_not_three() {
    let mut harness = search_box();
    feed(&mut harness, &[preedit("ㅍ"), preedit("파"), preedit("판"), commit("판")]);
    // Hangul is multi-byte; a widget that confuses bytes with chars corrupts
    // the cursor on the next keystroke.
    assert_eq!(harness.state().chars().count(), 1);
    assert_eq!(harness.state().len(), 3, "three bytes, one character");
}

#[test]
fn backspacing_a_committed_syllable_removes_the_whole_thing() {
    let mut harness = search_box();
    feed(&mut harness, &[preedit("ㄱ"), preedit("가"), commit("가")]);
    harness.key_press(egui::Key::Backspace);
    harness.run();
    assert_eq!(harness.state(), "", "backspace should not split a syllable");
}
