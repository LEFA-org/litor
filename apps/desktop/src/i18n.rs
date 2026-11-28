//! The words on screen, in the language the builder reads.
//!
//! **The English string is the key.** Source code is written in English, as
//! it always was; a call site wraps what it shows in [`t`] (a fixed string)
//! or [`tf`] (a string with values in it), and in Korean the catalog's text
//! comes back instead. A string with no translation yet shows in English,
//! so a half-translated screen is still a working screen.
//!
//! The catalogs are `apps/desktop/i18n/<lang>/<area>.toml`, one file per
//! area of the app so several people can translate at once without editing
//! the same file. Each is a flat list of `"English" = "translation"` lines —
//! a subset of TOML that is parsed here, because the app does not depend on
//! a TOML crate. They are compiled in with `include_str!` and read once, the
//! first time a Korean string is asked for. See `apps/desktop/i18n/README.md`.
//!
//! The language is one value for the whole process: [`set`] it and the next
//! frame is drawn in it. The app sets it from Preferences › General every
//! frame (an atomic store), so a change there shows at once.

use std::collections::HashMap;
use std::fmt::Display;
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, Ordering};

/// A language the interface can be drawn in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Lang {
    En,
    Ko,
}

impl Lang {
    /// The language's name in itself: what a language menu shows, whatever
    /// the interface is drawn in.
    pub fn native_name(self) -> &'static str {
        match self {
            Self::En => "English",
            // Written as escapes because source strings are ASCII; the font
            // has these (`tests::every_catalog_glyph_is_in_the_font`).
            Self::Ko => "\u{d55c}\u{ad6d}\u{c5b4}",
        }
    }

    /// `"en"`, `"ko"`: what `LITOR_LANG` takes.
    pub fn code(self) -> &'static str {
        match self {
            Self::En => "en",
            Self::Ko => "ko",
        }
    }

    /// A locale or language code, as macOS, `LANG` or `LITOR_LANG` write
    /// it: `ko`, `ko-KR`, `ko_KR.UTF-8` are Korean; anything else is English.
    pub fn from_code(code: &str) -> Option<Self> {
        let code = code.trim().trim_matches('"').to_ascii_lowercase();
        if code.is_empty() {
            None
        } else if code.starts_with("ko") {
            Some(Self::Ko)
        } else {
            Some(Self::En)
        }
    }
}

// ---------------------------------------------------------------------------
// the current language
// ---------------------------------------------------------------------------

static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Draw the interface in this language from now on.
pub fn set(lang: Lang) {
    CURRENT.store(lang as u8, Ordering::Relaxed);
}

/// The language the interface is drawn in. English until something says
/// otherwise — which is why every test that looks for an English label
/// still finds it.
pub fn current() -> Lang {
    match CURRENT.load(Ordering::Relaxed) {
        1 => Lang::Ko,
        _ => Lang::En,
    }
}

/// `LITOR_LANG=ko` (or `en`), read once. It wins over Preferences, so the
/// headless screenshots and a quick look at the other language need no
/// settings file.
pub fn env_override() -> Option<Lang> {
    static ENV: OnceLock<Option<Lang>> = OnceLock::new();
    *ENV.get_or_init(|| std::env::var("LITOR_LANG").ok().and_then(|v| Lang::from_code(&v)))
}

static SYSTEM: OnceLock<Lang> = OnceLock::new();

/// The language the machine is set to: on macOS the first of the
/// preferred languages (`defaults read -g AppleLanguages`), otherwise — or
/// when that says nothing — `LC_ALL`, `LC_MESSAGES` or `LANG`. Asked once.
pub fn system() -> Lang {
    *SYSTEM.get_or_init(detect_system)
}

/// Make [`system`] answer this, whatever the machine says. For the
/// headless screenshots, which should look the same on every machine. Has
/// no effect once [`system`] has been asked.
pub fn pin_system(lang: Lang) {
    let _ = SYSTEM.set(lang);
}

fn detect_system() -> Lang {
    #[cfg(target_os = "macos")]
    if let Ok(out) = std::process::Command::new("defaults").args(["read", "-g", "AppleLanguages"]).output()
        && out.status.success()
        && let Some(lang) = first_apple_language(&String::from_utf8_lossy(&out.stdout))
    {
        return lang;
    }
    ["LC_ALL", "LC_MESSAGES", "LANG"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find_map(|v| (v != "C" && v != "POSIX").then(|| Lang::from_code(&v)).flatten())
        .unwrap_or(Lang::En)
}

/// The first entry of `defaults read -g AppleLanguages`, which prints a
/// property list: `(\n    "ko-KR",\n    "en-US"\n)`.
fn first_apple_language(plist: &str) -> Option<Lang> {
    plist
        .split([',', '\n', '(', ')'])
        .map(|s| s.trim().trim_matches('"'))
        .find(|s| !s.is_empty())
        .and_then(Lang::from_code)
}

// ---------------------------------------------------------------------------
// lookup
// ---------------------------------------------------------------------------

/// The Korean catalogs, by area. Each area has one owner; see the README.
pub const KO_CATALOGS: &[(&str, &str)] = &[
    ("shell", include_str!("../i18n/ko/shell.toml")),
    ("home", include_str!("../i18n/ko/home.toml")),
    ("build", include_str!("../i18n/ko/build.toml")),
    ("pose", include_str!("../i18n/ko/pose.toml")),
    ("analyze", include_str!("../i18n/ko/analyze.toml")),
    ("photo", include_str!("../i18n/ko/photo.toml")),
    ("dialogs", include_str!("../i18n/ko/dialogs.toml")),
    ("prefs", include_str!("../i18n/ko/prefs.toml")),
    ("instructions", include_str!("../i18n/ko/instructions.toml")),
];

type Catalog = HashMap<&'static str, &'static str>;

fn catalog(lang: Lang) -> Option<&'static Catalog> {
    static KO: OnceLock<Catalog> = OnceLock::new();
    match lang {
        Lang::En => None,
        Lang::Ko => Some(KO.get_or_init(|| {
            let mut map = HashMap::new();
            for (_, text) in KO_CATALOGS {
                // A line that does not parse is skipped here and failed by
                // `tests::every_catalog_parses`; the first of two entries for
                // one key wins, and a disagreement is that test's too.
                for entry in parse(text).into_iter().flatten() {
                    map.entry(entry.key).or_insert(entry.value);
                }
            }
            map
        })),
    }
}

/// The text for `english` in the current language.
pub fn t(english: &'static str) -> &'static str {
    t_in(current(), english)
}

/// The text for `english` in `lang`: the translation if there is one,
/// otherwise the English.
pub fn t_in(lang: Lang, english: &'static str) -> &'static str {
    catalog(lang).and_then(|c| c.get(english).copied()).unwrap_or(english)
}

/// Whether `english` has a translation in `lang`.
pub fn has(lang: Lang, english: &str) -> bool {
    catalog(lang).is_some_and(|c| c.contains_key(english))
}

/// A string with values in it: `tf("Step {n} of {total}", &[("n", &3),
/// ("total", &19)])`. The template is translated first, so a translation
/// may put the values in any order: `"{total}단계 중 {n}단계"`.
///
/// A `{name}` with no value given is left as written; `{{` and `}}` are a
/// literal brace. A Korean particle written both ways right after a value —
/// `을(를)`, `이(가)`, `은(는)`, `과(와)`, `(으)로`, `이에요(예요)` — becomes the
/// one that value takes: `"{name}을(를) 열었어요"` reads 포즈를 or 샷 3을.
pub fn tf(template: &'static str, args: &[(&str, &dyn Display)]) -> String {
    tf_in(current(), template, args)
}

pub fn tf_in(lang: Lang, template: &'static str, args: &[(&str, &dyn Display)]) -> String {
    fill(t_in(lang, template), args)
}

/// Put the values into a template.
pub fn fill(template: &str, args: &[(&str, &dyn Display)]) -> String {
    use std::fmt::Write as _;
    let mut out = String::with_capacity(template.len() + 16);
    let mut rest = template;
    while let Some(at) = rest.find(['{', '}']) {
        out.push_str(&rest[..at]);
        let tail = &rest[at..];
        if tail.starts_with("{{") || tail.starts_with("}}") {
            out.push_str(&tail[..1]);
            rest = &tail[2..];
            continue;
        }
        if tail.starts_with('{')
            && let Some(end) = tail.find('}')
            && let Some((_, value)) = args.iter().find(|(name, _)| *name == &tail[1..end])
        {
            let at = out.len();
            let _ = write!(out, "{value}");
            rest = &tail[end + 1..];
            // A Korean particle written both ways after the value, "{name}을(를)",
            // becomes the one the value's last sound takes.
            if let Some((len, particle)) = particle_after(out[at..].chars().next_back(), rest) {
                out.push_str(particle);
                rest = &rest[len..];
            }
            continue;
        }
        out.push_str(&tail[..1]);
        rest = &tail[1..];
    }
    out.push_str(rest);
    out
}

/// The Korean particles that depend on the word before them, as a template
/// writes them when it cannot know the word: with a final consonant first,
/// then without. `(으)로` is its own case: ㄹ takes 로 too.
const PARTICLES: [(&str, &str, &str); 6] = [
    ("\u{c744}(\u{b97c})", "\u{c744}", "\u{b97c}"), // 을(를)
    ("\u{c774}(\u{ac00})", "\u{c774}", "\u{ac00}"), // 이(가)
    ("\u{c740}(\u{b294})", "\u{c740}", "\u{b294}"), // 은(는)
    ("\u{acfc}(\u{c640})", "\u{acfc}", "\u{c640}"), // 과(와)
    ("(\u{c73c})\u{b85c}", "\u{c73c}\u{b85c}", "\u{b85c}"), // (으)로
    ("\u{c774}\u{c5d0}\u{c694}(\u{c608}\u{c694})", "\u{c774}\u{c5d0}\u{c694}", "\u{c608}\u{c694}"), // 이에요(예요)
];

/// If `rest` starts with a two-way particle, its length and the form that
/// follows `last`. `None` when it does not, or when `last` is not a sound
/// Korean can read (a Latin letter, a symbol): then the template's own
/// "을(를)" stays, which reads correctly either way.
fn particle_after(last: Option<char>, rest: &str) -> Option<(usize, &'static str)> {
    let (pattern, with, without) = PARTICLES.iter().find(|(p, ..)| rest.starts_with(p))?;
    // The final consonant: Hangul syllables carry it in their code point;
    // a digit is read as its Sino-Korean name (영 일 이 삼 사 오 육 칠 팔 구).
    let jong = match last? {
        c @ '\u{ac00}'..='\u{d7a3}' => (c as u32 - 0xac00) % 28,
        '0' => 21,
        '1' | '7' | '8' => 8,
        '3' => 16,
        '6' => 1,
        '2' | '4' | '5' | '9' => 0,
        _ => return None,
    };
    let rieul = jong == 8;
    let form = if *pattern == PARTICLES[4].0 {
        if jong == 0 || rieul { without } else { with }
    } else if jong == 0 {
        without
    } else {
        with
    };
    Some((pattern.len(), form))
}

/// A count and a noun: "1 part", "1,234 parts".
///
/// The forms are either bare nouns, `plural(n, "part", "parts")`, as the
/// code has always written it, or templates with the count in them,
/// `plural(n, "{n} part", "{n} parts")`. The template form is the one to
/// prefer: a bare noun as a key also catches any other `t("parts")`.
///
/// Korean has no plural, so a translator maps both forms to the same text,
/// with `{n}` where the count goes: `"{n} parts" = "부품 {n}개"`. A
/// translation without `{n}` gets the count in front, as English does.
pub fn plural(n: usize, one: &'static str, many: &'static str) -> String {
    plural_in(current(), n, one, many)
}

pub fn plural_in(lang: Lang, n: usize, one: &'static str, many: &'static str) -> String {
    let form = t_in(lang, if n == 1 { one } else { many });
    let count = thousands(n as u64);
    if form.contains("{n}") { fill(form, &[("n", &count)]) } else { format!("{count} {form}") }
}

/// A label used inside a sentence: the translation as it is, or the English
/// in lower case — "Select {what}" reads "Select same colour" in English and
/// "같은 색상 선택" in Korean.
pub fn lower(english: &'static str) -> String {
    match current() {
        Lang::En => english.to_lowercase(),
        lang => t_in(lang, english).to_owned(),
    }
}

/// "1,234": digits in threes. The same as `ui::thousands`, here so the
/// helpers above need nothing from the UI.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::with_capacity(digits.len() + digits.len() / 3);
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

// ---------------------------------------------------------------------------
// the catalog format
// ---------------------------------------------------------------------------

/// One line of a catalog.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Entry {
    /// The English, unescaped: exactly the Rust string it translates.
    pub key: &'static str,
    pub value: &'static str,
    /// 1-based, for messages.
    pub line: usize,
}

/// Read a catalog. Blank lines and `#` comments are skipped; every other line
/// is `"English" = "translation"`, each a TOML basic string (`\"`, `\\`,
/// `\n`, `\t`, `\uXXXX`), with an optional `# comment` after it. A line that
/// is none of those comes back as an error naming it.
pub fn parse(text: &'static str) -> Vec<Result<Entry, String>> {
    let mut out = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let number = index + 1;
        out.push(parse_line(trimmed).map(|(key, value)| Entry { key, value, line: number }).map_err(|e| {
            format!("line {number}: {e}: {trimmed}")
        }));
    }
    out
}

fn parse_line(line: &'static str) -> Result<(&'static str, &'static str), &'static str> {
    let (key, rest) = basic_string(line).ok_or("expected a quoted English string")?;
    let rest = rest.trim_start().strip_prefix('=').ok_or("expected `=` after the English")?;
    let (value, rest) = basic_string(rest.trim_start()).ok_or("expected a quoted translation after `=`")?;
    let rest = rest.trim_start();
    if !(rest.is_empty() || rest.starts_with('#')) {
        return Err("unexpected text after the translation");
    }
    if key.is_empty() || value.is_empty() {
        return Err("an empty string");
    }
    Ok((key, value))
}

/// A `"…"` at the start of `s`: its text, unescaped, and what follows it.
fn basic_string(s: &'static str) -> Option<(&'static str, &'static str)> {
    let body = s.strip_prefix('"')?;
    let mut escaped = false;
    for (at, c) in body.char_indices() {
        match c {
            _ if escaped => escaped = false,
            '\\' => escaped = true,
            '"' => {
                let raw = &body[..at];
                let text = if raw.contains('\\') { leak(unescape(raw)?) } else { raw };
                return Some((text, &body[at + 1..]));
            }
            _ => {}
        }
    }
    None
}

/// Once per escaped string, when the catalog is first read.
fn leak(s: String) -> &'static str {
    Box::leak(s.into_boxed_str())
}

fn unescape(raw: &str) -> Option<String> {
    let mut out = String::with_capacity(raw.len());
    let mut chars = raw.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next()? {
            '"' => out.push('"'),
            '\\' => out.push('\\'),
            'n' => out.push('\n'),
            't' => out.push('\t'),
            'u' => {
                let hex: String = chars.by_ref().take(4).collect();
                out.push(char::from_u32(u32::from_str_radix(&hex, 16).ok()?)?);
            }
            _ => return None,
        }
    }
    Some(out)
}

// ---------------------------------------------------------------------------
// reading the source, for the tests
// ---------------------------------------------------------------------------

/// Every string literal in Rust source, unescaped: what a key has to be one
/// of. Comments are skipped; `\` at a line's end joins the next line as Rust
/// does. Raw strings are not read — a key in one is reported as stale.
#[cfg(test)]
fn string_literals(source: &str) -> Vec<String> {
    let mut out = Vec::new();
    let bytes: Vec<char> = source.chars().collect();
    let mut i = 0;
    while i < bytes.len() {
        let c = bytes[i];
        // A line comment, to its end.
        if c == '/' && bytes.get(i + 1) == Some(&'/') {
            while i < bytes.len() && bytes[i] != '\n' {
                i += 1;
            }
            continue;
        }
        // A char literal that is a quote: '"' or '\"'.
        if c == '\'' {
            let ahead: String = bytes[i..bytes.len().min(i + 4)].iter().collect();
            if ahead.starts_with("'\"'") {
                i += 3;
                continue;
            }
            if ahead.starts_with("'\\\"'") {
                i += 4;
                continue;
            }
        }
        if c != '"' {
            i += 1;
            continue;
        }
        let mut text = String::new();
        i += 1;
        while i < bytes.len() && bytes[i] != '"' {
            if bytes[i] == '\\' {
                i += 1;
                match bytes.get(i) {
                    Some('n') => text.push('\n'),
                    Some('t') => text.push('\t'),
                    Some('\\') => text.push('\\'),
                    Some('"') => text.push('"'),
                    Some('\'') => text.push('\''),
                    Some('0') => text.push('\0'),
                    Some('u') => {
                        let close = (i..bytes.len()).find(|&j| bytes[j] == '}').unwrap_or(i);
                        let hex: String = bytes[(i + 2).min(close)..close].iter().collect();
                        if let Some(ch) = u32::from_str_radix(&hex, 16).ok().and_then(char::from_u32) {
                            text.push(ch);
                        }
                        i = close;
                    }
                    Some('\n') => {
                        while i + 1 < bytes.len() && bytes[i + 1].is_whitespace() {
                            i += 1;
                        }
                    }
                    _ => {}
                }
                i += 1;
                continue;
            }
            text.push(bytes[i]);
            i += 1;
        }
        i += 1;
        out.push(text);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn all_entries() -> Vec<(&'static str, Entry)> {
        KO_CATALOGS
            .iter()
            .flat_map(|(area, text)| parse(text).into_iter().filter_map(Result::ok).map(move |e| (*area, e)))
            .collect()
    }

    #[test]
    fn every_catalog_parses() {
        for (area, text) in KO_CATALOGS {
            let bad: Vec<String> = parse(text).into_iter().filter_map(Result::err).collect();
            assert!(bad.is_empty(), "i18n/ko/{area}.toml: {bad:#?}");
        }
    }

    #[test]
    fn a_key_means_one_thing() {
        // Two areas may both list a key, as long as they agree: English is
        // the key, so one English string has one translation.
        let mut seen: HashMap<&str, (&str, &str)> = HashMap::new();
        for (area, entry) in all_entries() {
            if let Some((other, value)) = seen.get(entry.key) {
                assert_eq!(
                    *value, entry.value,
                    "{:?} is {:?} in {other}.toml and {:?} in {area}.toml",
                    entry.key, value, entry.value
                );
            } else {
                seen.insert(entry.key, (area, entry.value));
            }
        }
    }

    #[test]
    fn every_catalog_glyph_is_in_the_font() {
        // The source strings stay ASCII plus `·×°—…` (the glyph test in
        // app.rs); a translation may use anything the bundled font draws.
        // Ask the font, in each of the three weights the app draws with.
        let ctx = egui::Context::default();
        crate::theme::apply(&ctx);
        let mut output = ctx.run_ui(Default::default(), |_| {});
        output.textures_delta.clear();
        let fonts = [400, 500, 600].map(|w| egui::FontId::new(14.0, ultima_egui::family(w)));
        // The check can fail: Tibetan is in none of them.
        assert!(!ctx.fonts_mut(|f| f.has_glyph(&fonts[0], '\u{0f00}')));
        let mut chars: Vec<char> = Lang::Ko.native_name().chars().collect();
        for (_, entry) in all_entries() {
            chars.extend(entry.value.chars().filter(|c| !c.is_control()));
        }
        chars.sort_unstable();
        chars.dedup();
        for font in &fonts {
            let missing: Vec<char> = chars.iter().copied().filter(|&c| !ctx.fonts_mut(|f| f.has_glyph(font, c))).collect();
            assert!(missing.is_empty(), "{font:?} cannot draw {missing:?}");
        }
    }

    /// Every `.rs` under the desktop app and the crates: where a key can
    /// come from (a label can be defined in `litor_build` and shown here).
    fn sources() -> Vec<(std::path::PathBuf, String)> {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut dirs = vec![root.join("src")];
        if let Ok(crates) = std::fs::read_dir(root.join("../../crates")) {
            dirs.extend(crates.flatten().map(|c| c.path().join("src")));
        }
        let mut out = Vec::new();
        while let Some(dir) = dirs.pop() {
            for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    dirs.push(path);
                } else if path.extension().is_some_and(|e| e == "rs")
                    && let Ok(text) = std::fs::read_to_string(&path)
                {
                    out.push((path, text));
                }
            }
        }
        out
    }

    #[test]
    fn every_catalog_key_is_a_string_in_the_source() {
        // A key nothing says any more is a translation nobody sees, and the
        // first sign that the English changed under it.
        let literals: std::collections::HashSet<String> =
            sources().iter().flat_map(|(_, text)| string_literals(text)).collect();
        let mut stale = Vec::new();
        for (area, entry) in all_entries() {
            if !literals.contains(entry.key) {
                stale.push(format!("{area}.toml:{} {:?}", entry.line, entry.key));
            }
        }
        assert!(stale.is_empty(), "keys no source string matches (the English changed?):\n{}", stale.join("\n"));
    }

    #[test]
    fn untranslated_strings_are_counted_not_failed() {
        // Information, not a rule: how many strings wrapped in t()/tf()/
        // plural()/lower() have no Korean yet. Run with `--nocapture` to see
        // them, file by file.
        let mut missing: Vec<String> = Vec::new();
        for (path, text) in sources() {
            let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            if name == "i18n.rs" {
                continue;
            }
            for literal in wrapped_literals(&text) {
                if !has(Lang::Ko, &literal) {
                    missing.push(format!("{name}: {literal:?}"));
                }
            }
        }
        missing.sort();
        missing.dedup();
        println!("i18n: {} Korean entries; {} wrapped strings without one", all_entries().len(), missing.len());
        for m in &missing {
            println!("  untranslated {m}");
        }
    }

    /// The string literals each `t(`, `tf(`, `lower(` and `plural(` call is
    /// given: what the code asks to have translated. Approximate on purpose;
    /// it only counts.
    fn wrapped_literals(source: &str) -> Vec<String> {
        let code: String = source
            .lines()
            .filter(|l| !l.trim_start().starts_with("//"))
            .collect::<Vec<_>>()
            .join("\n");
        let mut out = Vec::new();
        for needle in ["t(", "tf(", "lower(", "plural("] {
            for (at, _) in code.match_indices(needle) {
                if code[..at].chars().next_back().is_some_and(|c| c.is_alphanumeric() || c == '_') {
                    continue;
                }
                let after = code[at + needle.len()..].trim_start();
                if needle == "plural(" {
                    // plural(n, "one", "many"): both forms, when they are
                    // literals before the call closes.
                    let Some(q) = after.find('"') else { continue };
                    if after[..q].contains(')') {
                        continue;
                    }
                    out.extend(string_literals(&after[q..after.len().min(q + 240)]).into_iter().take(2));
                } else if after.starts_with('"') {
                    out.extend(string_literals(&after[..after.floor_char_boundary(400)]).into_iter().take(1));
                }
            }
        }
        out
    }

    #[test]
    fn tf_fills_in_the_values() {
        let s = tf_in(Lang::En, "Step {n} of {total}", &[("n", &3), ("total", &19)]);
        assert_eq!(s, "Step 3 of 19");
        // Unknown names stay as written, and braces can be doubled.
        assert_eq!(fill("{a} {b} {{x}}", &[("a", &1)]), "1 {b} {x}");
        assert_eq!(fill("no values", &[]), "no values");
        assert_eq!(fill("{n}", &[("n", &"\u{d55c}")]), "\u{d55c}");
    }

    #[test]
    fn a_translation_may_put_the_values_in_another_order() {
        // English "Step {n} of {total}", Korean "{total}단계 중 {n}단계".
        let korean = "{total}\u{b2e8}\u{acc4} \u{c911} {n}\u{b2e8}\u{acc4}";
        assert_eq!(fill(korean, &[("n", &3), ("total", &19)]), "19\u{b2e8}\u{acc4} \u{c911} 3\u{b2e8}\u{acc4}");
        // And through the catalog, which holds the shell's own.
        if has(Lang::Ko, "Step {n} of {total}") {
            let s = tf_in(Lang::Ko, "Step {n} of {total}", &[("n", &3), ("total", &19)]);
            assert!(s.contains('3') && s.contains("19") && !s.contains('{'), "{s}");
            assert!(s.find("19") < s.find('3'), "the total comes first in Korean: {s}");
        }
    }

    #[test]
    fn a_particle_after_a_value_agrees_with_it() {
        let go = "{w}(\u{c73c})\u{b85c}"; // {w}(으)로
        // 빌드로, 분석으로, 설명서로; 사진으로; and ㄹ takes 로: 레일로.
        assert_eq!(fill(go, &[("w", &"\u{be4c}\u{b4dc}")]), "\u{be4c}\u{b4dc}\u{b85c}");
        assert_eq!(fill(go, &[("w", &"\u{bd84}\u{c11d}")]), "\u{bd84}\u{c11d}\u{c73c}\u{b85c}");
        assert_eq!(fill(go, &[("w", &"\u{b808}\u{c77c}")]), "\u{b808}\u{c77c}\u{b85c}");
        let object = "{name}\u{c744}(\u{b97c})"; // {name}을(를)
        assert_eq!(fill(object, &[("name", &"\u{d3ec}\u{c988}")]), "\u{d3ec}\u{c988}\u{b97c}"); // 포즈를
        assert_eq!(fill(object, &[("name", &"\u{c0f7} 3")]), "\u{c0f7} 3\u{c744}"); // 샷 3을
        // A name Korean cannot sound out keeps both forms.
        assert_eq!(fill(object, &[("name", &"Tower")]), "Tower\u{c744}(\u{b97c})");
        // And text that is not a particle is left alone.
        assert_eq!(fill("{n}(x)", &[("n", &1)]), "1(x)");
    }

    #[test]
    fn english_is_the_fallback() {
        assert_eq!(t_in(Lang::En, "Build"), "Build");
        assert_eq!(t_in(Lang::Ko, "No such string, surely"), "No such string, surely");
        assert_ne!(t_in(Lang::Ko, "Build"), "Build", "the shell is translated");
    }

    #[test]
    fn plurals_take_either_form() {
        assert_eq!(plural_in(Lang::En, 1, "part", "parts"), "1 part");
        assert_eq!(plural_in(Lang::En, 1234, "part", "parts"), "1,234 parts");
        assert_eq!(plural_in(Lang::En, 2, "{n} shot", "{n} shots"), "2 shots");
        assert_eq!(plural_in(Lang::En, 1, "{n} shot", "{n} shots"), "1 shot");
        let ko = plural_in(Lang::Ko, 2, "{n} shot", "{n} shots");
        assert!(ko.contains('2') && !ko.contains("shot"), "{ko}");
    }

    #[test]
    fn the_catalog_format_reads_what_it_says() {
        let text: &'static str = "# a comment\n\n\"Save\" = \"\u{c800}\u{c7a5}\"  # trailing\n\"Say \\\"hi\\\"\" = \"x\\ty\"\nbroken line\n";
        let entries = parse(text);
        assert_eq!(entries.len(), 3);
        let first = entries[0].as_ref().unwrap();
        assert_eq!((first.key, first.value, first.line), ("Save", "\u{c800}\u{c7a5}", 3));
        let second = entries[1].as_ref().unwrap();
        assert_eq!((second.key, second.value), ("Say \"hi\"", "x\ty"));
        assert!(entries[2].as_ref().unwrap_err().contains("line 5"));
    }

    #[test]
    fn source_strings_are_read_as_rust_reads_them() {
        let src = "let a = \"one \\\"two\\\"\"; // \"not this\"\nlet b = '\"'; let c = \"x\\\n      y\";";
        assert_eq!(string_literals(src), vec!["one \"two\"".to_owned(), "xy".to_owned()]);
    }

    #[test]
    fn the_system_language_is_read_from_the_mac_list() {
        assert_eq!(first_apple_language("(\n    \"ko-KR\",\n    \"en-US\"\n)\n"), Some(Lang::Ko));
        assert_eq!(first_apple_language("(\n    \"en-GB\",\n    ko\n)"), Some(Lang::En));
        assert_eq!(first_apple_language("()"), None);
        assert_eq!(Lang::from_code("ko_KR.UTF-8"), Some(Lang::Ko));
        assert_eq!(Lang::from_code(""), None);
    }
}
