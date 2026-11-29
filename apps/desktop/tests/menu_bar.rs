//! The menus in Korean: the top bar's and the Mac's menu bar, which are the
//! same list (`app::menu`).
//!
//! Its own test binary because the language is one switch for the whole
//! process: every test here draws in Korean, and no test elsewhere has to.

use litor_desktop::app::menu::{Entry, Facts, Menu, model, native_bar};
use litor_desktop::i18n::{self, Lang};

fn labels(entries: &[Entry], out: &mut Vec<String>) {
    for entry in entries {
        match entry {
            Entry::Item(item) => out.push(item.label.clone()),
            Entry::Submenu(menu) => {
                out.push(menu.label.clone());
                labels(&menu.entries, out);
            }
            Entry::Group(_, inner) => labels(inner, out),
            Entry::Separator | Entry::NoteField => {}
        }
    }
}

fn bar() -> Vec<Menu> {
    i18n::set(Lang::Ko);
    native_bar(model(&Facts::idle()))
}

#[test]
fn the_menu_titles_are_korean() {
    let titles: Vec<String> = bar().into_iter().map(|m| m.label).collect();
    assert_eq!(titles, ["Litor", "파일", "편집", "보기", "프로젝트", "윈도우", "도움말"]);
}

#[test]
fn every_row_is_korean() {
    let is_hangul = |c: char| ('\u{ac00}'..='\u{d7a3}').contains(&c);
    // Names, not words: the file formats.
    let names = [".lxf", ".lxfml"];
    for menu in bar() {
        let mut out = Vec::new();
        labels(&menu.entries, &mut out);
        for label in out {
            assert!(label.chars().any(is_hangul) || names.contains(&label.as_str()), "{} / {label}", menu.label);
        }
    }
}

#[test]
fn the_application_menu_reads_as_the_macs_own() {
    let app = bar().remove(0);
    let mut out = Vec::new();
    labels(&app.entries, &mut out);
    assert_eq!(
        out,
        ["Litor에 관하여", "설정…", "서비스", "Litor 가리기", "기타 가리기", "모두 보기", "Litor 종료"]
    );
}
