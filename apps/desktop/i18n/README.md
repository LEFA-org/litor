# Translating Litor

The source is written in English and stays English. Every string a person
reads goes through `crate::i18n` (`apps/desktop/src/i18n.rs`), which returns
the Korean from a catalog when the interface is in Korean and a translation
exists, and the English otherwise. **The English string is the key.**

- Catalogs: `apps/desktop/i18n/ko/<area>.toml`, one per area, so each area
  can be translated by one person without touching anyone else's file.
- Terms and tone: `apps/desktop/i18n/ko/GLOSSARY.md`. Read it first.
- Worked example: `ko/shell.toml` with `app.rs`, `app/shell.rs`,
  `app/command.rs`, `app/undo.rs` and `status.rs`.

## Who owns what

One area = one catalog file + the source files below. Translate only your
files; add keys only to your catalog.

| Area | Catalog | Source files (`apps/desktop/src/…`) |
|---|---|---|
| shell (done) | `shell.toml` | `app.rs`, `app/shell.rs`, `app/command.rs`, `app/undo.rs`, `status.rs`, `ui/mod.rs`, `ui/kit.rs`, `i18n.rs` |
| home | `home.toml` | `ui/home.rs`, `app/home.rs`, `storage.rs` (recent-file labels) |
| build | `build.toml` | `app/left_dock.rs`, `app/inspector.rs`, `app/viewport_chrome.rs`, `app/viewport_image.rs`, `app/steps_panel.rs`, `app/p1steps.rs`, `app/p1build.rs`, `app/p1palette.rs`, `app/assistant.rs`, `ui/assistant.rs`, `app/parts_list.rs`, `ui/parts_list.rs`, `app/bricklink.rs`, `app/p1reference.rs`, `ui/build.rs`, `ui/parts.rs`, `ui/structure.rs`, `ui/inspector.rs`, `ui/steps.rs`, `palettes.rs`, `reference.rs` |
| pose | `pose.toml` | `app/p1pose.rs`, `app/pose_docks.rs`, `ui/pose.rs`, `ui/pose/rig.rs`, `ui/pose/joint.rs`, `ui/pose/library.rs` |
| analyze | `analyze.toml` | `app/p1analyze.rs`, `ui/analyze.rs` |
| photo | `photo.toml` | `app/p1photo.rs`, `ui/photo.rs` |
| dialogs | `dialogs.toml` | `app/import_flow.rs` (import, missing parts, confirm/recovery dialogs, and the **Project** menu, `project_menu`), `ui/dialogs.rs`, `app/history_drawer.rs`, `ui/history.rs`, `app/p1history.rs`, `app/export_center.rs`, `ui/export.rs`, `app/p1diag.rs`, `diagnostics.rs` |
| prefs | `prefs.toml` | `ui/settings.rs`, `app/prefs.rs`, `settings.rs` (labels of the enums), `ui/command_palette.rs`, `app/palette.rs`, `ui/shortcuts.rs`, `ui/help.rs`, `app/onboarding.rs`, `ui/onboarding.rs` |
| instructions | `instructions.toml` | `app/instructions.rs`, `app/instructions/review.rs`, `ui/instructions.rs`, `ui/instructions_print.rs`, `ui/instructions_review.rs`, `print.rs` |
| lefa | `lefa.toml` | `app/lefa/` (all of it: the core, `share.rs`, `feedback.rs`), `ui/lefa.rs`, and the LEFA parts of `ui/home.rs`, `ui/settings.rs`, `app/prefs.rs`, `app/shell.rs`, `app/command.rs`. Shared by the LEFA work: add keys under your own heading |
| ai | `ai.toml` | `app/ai.rs`, `ui/ai.rs`, the AI page of `ui/settings.rs`, the AI parts of `app/left_dock.rs` and `app/command.rs`, and the messages of `litor_ai` (`crates/litor_ai/src/{error,parts}.rs`) |

Labels defined in another crate are translated by the area that shows them,
at the call site (`t(port.label())`): `litor_parts::Port` (joint kinds) is
**pose**'s, `litor_ldraw::ColorGroup` is **build**'s, `litor_build::SelectBy`
and `litor_photo::CameraPreset` are already in **shell**'s catalog.

## The calls

```rust
use crate::i18n::{plural, t, tf};

t("Save pose")                                    // -> &'static str
tf("Step {n} of {total}", &[("n", &3), ("total", &19)])   // -> String
plural(n, "{n} part", "{n} parts")                // -> String, "1 part" / "1,234 parts"
crate::i18n::lower(by.label())                    // a label inside a sentence
```

- `t(s)` takes a `&'static str` literal (or a `const`, or a label from a
  `fn label(self) -> &'static str`), and returns `&'static str`, so it drops
  in anywhere a literal was.
- `tf(template, args)` replaces `format!`. Name every value: `{n}`, `{name}`,
  `{e}`, never `{}`. The Korean template may put them in any order. Format a
  number the way the English did before passing it (`thousands(n)`,
  `format!("{:.1}", x)`) — `tf` only calls `Display`.
- `plural(n, one, many)`: prefer the template form `"{n} part"` /
  `"{n} parts"`. The bare-noun form `plural(n, "part", "parts")` still works
  (the count goes in front). The local `fn plural` helpers in `ui/dialogs.rs`,
  `app/p1analyze.rs` and the like should become
  `crate::i18n::plural(n, one, many)`, with their callers switched to the
  template form.
- `lower(label)`: English lower-cases the label (`"Select {what}"` reads
  "Select same colour"); Korean uses the translation as it is.

### How to convert, line by line

| Before | After |
|---|---|
| `ui.label("Parts")` | `ui.label(t("Parts"))` |
| `.tip("Frame the model")` | `.tip(t("Frame the model"))` |
| `Self::Ghost => "Ghost",` in a `label()` | `Self::Ghost => t("Ghost"),` |
| `"Nothing".into()` / `.to_owned()` | `t("Nothing").into()` |
| `const WHY: &str = "…";` … `.disabled_tip(WHY)` | keep the `const`; `.disabled_tip(t(WHY))` |
| `format!("Deleted {}.", name)` | `tf("Deleted {name}.", &[("name", &name)])` |
| `format!("{n} part(s)")` | `plural(n, "{n} part", "{n} parts")` |
| `"a long \` *newline* `  sentence"` | join it into one literal — the catalog key must equal the Rust string |

Then add `"English" = "한국어"` to your catalog for each key.

### Do not translate

- ids: `push_id`, `id_salt`, `Id::new`, `ui.make_persistent_id`, anything
  starting `litor.`.
- file names, extensions, paths, extension lists in file dialogs (the filter
  *name* is translated, `&["io", "ldr"]` is not), JSON keys, URLs.
- anything written to disk: the build log, revision deltas (`DeltaOp`),
  saved shot/pose/document names that were saved in English stay as saved;
  a *default* name made now (`"Shot {n}"`) is translated.
- developer readouts: `diag.timings.record(...)` names, the diagnostics report
  text, the implementation-status legend (`P0`, `live`), fps/draw-call counts.
- strings the code compares against at runtime. Grep for the string before
  wrapping it; if it is matched somewhere (`== "…"`, `starts_with("…")`),
  translate at display time instead.
- test assertions. Tests run in English: never call `i18n::set` in a test;
  use `t_in` / `tf_in` / `plural_in` with an explicit `Lang`.
- the native language names in Preferences (`Lang::native_name`).

### Things that need care

- **Status messages** (`self.status = …`) are classified as error / warning /
  info by their words, in English and in Korean. Follow the "Status
  messages" section of the glossary.
- **Undo labels** passed to `side_edit("…", key)` are shown as
  `{verb}: {what}`; add each label to your catalog.
- **Widths.** Korean is usually narrower than English per word but each
  syllable is a full em. Check fixed-width spots: segmented controls, the
  rail (48 px), tab rows, buttons in a 240 px dock, `kv` rows.
- A string with no translation shows in English, and the screen still works,
  but `every_wrapped_string_has_korean` fails until it has one.
- **Mac words.** Write keys and places the Mac way, in English and in Korean:
  `Cmd+S`, `Shift+Cmd+Z`, `Show in Finder`, `this Mac` / `이 Mac`,
  `Finder에서`. On Windows and Linux every string from `t`/`tf`/`plural`
  is rewritten on the way out (`Ctrl+S`, `Ctrl+Shift+Z`, `File Explorer` /
  `파일 탐색기`, `this PC` / `이 PC`); the rules are `KEY_WORDS` and
  `KO_WINDOWS` & co. in `i18n.rs`. Keep to the phrasings those rules know.
  Key text built outside `t` goes through `i18n::native`.

## The catalog format

```toml
# Comment lines and blank lines are ignored.
"Save pose" = "포즈 저장"
"Step {n} of {total}" = "{total}단계 중 {n}단계"
"Say \"hi\"" = "\"안녕\"이라고 해요"   # escapes: \" \\ \n \t \uXXXX
```

One entry per line, a TOML subset parsed by `i18n.rs` (no crate). A key may
appear in two catalogs only with the same translation. Keys are matched
exactly: case, punctuation, `…` vs `...`, trailing full stop.

## Tests

```sh
cargo test -p litor-desktop --lib i18n          # the catalog tests
cargo test -p litor-desktop --lib every_wrapped_string_has_korean   # lists what lacks Korean
LITOR_LDRAW_PATH=$HOME/ldraw cargo tw --no-fail-fast   # before committing
```

- `every_catalog_parses`: each line is a valid entry.
- `a_key_means_one_thing`: a key in two catalogs has one translation.
- `every_catalog_glyph_is_in_the_font`: every character of every translation
  is in Wanted Sans, in all three weights.
- `every_catalog_key_is_a_string_in_the_source`: no stale keys — each key is
  a string literal somewhere in `apps/desktop/src` or `crates/*/src`. If the
  English changes, change the key.
- `every_wrapped_string_has_korean`: every string wrapped in
  `t`/`tf`/`plural`/`lower` has a Korean entry, and the failure lists the
  ones that do not, file by file. A new string ships with its Korean. A
  template with no words in it (`"v{n}"`, `"{name} · {summary}"`) goes in
  `SAME_IN_EVERY_LANGUAGE` in `i18n.rs` instead of the catalog;
  `the_same_in_every_language_list_is_current` keeps that list honest.
- `every_label_uses_a_character_the_font_has` (in `app.rs`): source strings
  stay ASCII plus `·×°—…`. Korean belongs in the catalog, never in `.rs`.

## Seeing it

The language is Preferences › General › Language (System / English /
한국어); System follows macOS. `LITOR_LANG=ko` (or `en`) overrides both, in
the app and in the headless screenshots, which are otherwise always English:

```sh
LITOR_LANG=ko LITOR_SCREENS_ONLY=home,build LITOR_LDRAW_PATH=$HOME/ldraw \
  cargo run --release -p litor-desktop --example screens -- /tmp/screens_ko
```

The scenario names are the `file:` entries in `examples/screens.rs`
(`LITOR_SCREENS=pose` captures every scenario whose name contains `pose`).
Open the PNGs and look for English left over, cut-off text and overlaps.
