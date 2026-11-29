# Litor — working rules

## Git
- Commit and push straight to `main`. No feature branches.
- Commit messages carry no Claude attribution: no `Co-Authored-By: Claude …`
  trailer, no "Generated with Claude Code" line. The author is the git user only.
- Run `cargo tw` (full suite) before every commit — and only then. While
  editing, check with `cargo c` (type-check) and `cargo t1 <crate>`; the full
  suite pegs the CPU, and several builds often run side by side.

## Code
- No LEGON/LEGIN codenames in code; no "LEGO" noun in UI strings.
- `litor_build` must not depend on `litor_photo`; `litor_render` knows nothing
  of rigs or connections.
- Colours only from `apps/desktop/src/theme.rs`.
- UI strings in source are English, ASCII plus `·×°—…` only (enforced by the glyph test);
  translations live in `apps/desktop/i18n/<lang>/*.toml` and may use any glyph the
  bundled font has.
