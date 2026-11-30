//! Which release of the LDraw library a folder holds.
//!
//! LDraw.org publishes the library as numbered updates — `2026-10` is the
//! tenth of 2026 — and a library on disk says which it is in three places,
//! of which only the first says it outright:
//!
//! * **The release notes.** Every update ships `models/NoteYYNNCA.txt`
//!   (`noteYYNN.txt` before 2008), and the complete download carries the
//!   notes of every update it is made of. The newest note is the update the
//!   library is at, and its first line says so: `ldraw.org Parts Update
//!   2026-10`, with the day the Parts Tracker wrote it a few lines down.
//! * **The parts' own headers.** A certified part says which update brought
//!   its current file: `0 !LDRAW_ORG Part UPDATE 2004-03`. The newest of
//!   those is the update the parts are at — a lower bound, since an update
//!   may change only subparts and primitives — and it is all a copy without
//!   `models/` has, which is what BrickLink Studio ships.
//! * **`LDConfig.ldr`**, the colour table, carries a date
//!   (`0 !LDRAW_ORG Configuration UPDATE 2026-05-29`). It changes on its own
//!   schedule, so it dates the colours, not the parts; it is said only when
//!   there is nothing better.

use std::fmt;
use std::path::Path;

/// One LDraw.org update: `2026-10`. Ordered by year, then number.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Update {
    pub year: u16,
    pub number: u8,
}

impl Update {
    /// `2026-10`, as the notes, the headers and LDraw.org's release list
    /// write it.
    pub fn parse(text: &str) -> Option<Self> {
        let (year, number) = text.trim().split_once('-')?;
        if year.len() != 4 || number.is_empty() || number.len() > 2 {
            return None;
        }
        let year: u16 = year.parse().ok()?;
        let number: u8 = number.parse().ok()?;
        (1990..=2999).contains(&year).then_some(Self { year, number }).filter(|u| u.number > 0)
    }

    /// The update a part header names: `0 !LDRAW_ORG Part UPDATE 2004-03`.
    /// `None` for `ORIGINAL` (the 1990s files no update has touched since),
    /// an unofficial part, or anything else.
    pub fn from_header(line: &str) -> Option<Self> {
        let rest = line.trim().strip_prefix("0 !LDRAW_ORG")?;
        let mut words = rest.split_whitespace();
        words.by_ref().find(|w| w.eq_ignore_ascii_case("UPDATE"))?;
        Self::parse(words.next()?)
    }

    /// The update a release note's file name is for: `Note2610CA.txt` and
    /// `note0101.txt`. The `_a`, `_p` and `NonCA` notes of 2008 to 2013 are
    /// the same updates' lists of authors and primitives, and say nothing
    /// the main note does not.
    pub fn from_note_name(name: &str) -> Option<Self> {
        let lower = name.to_ascii_lowercase();
        let stem = lower.strip_prefix("note")?.strip_suffix(".txt")?;
        let digits = stem.strip_suffix("ca").unwrap_or(stem);
        if digits.len() != 4 || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let yy: u16 = digits[..2].parse().ok()?;
        let number: u8 = digits[2..].parse().ok()?;
        // The library began in the 1990s; `97` is 1997, `26` is 2026.
        let year = if yy >= 90 { 1900 + yy } else { 2000 + yy };
        (number > 0).then_some(Self { year, number })
    }
}

impl fmt::Display for Update {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}-{:02}", self.year, self.number)
    }
}

/// Where a [`Release`] was read from; see the module's notes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Evidence {
    /// The newest release note in `models/`.
    Notes,
    /// The newest update named in the certified parts' headers.
    Parts,
    /// Only the colour table's date.
    Config,
}

/// What a library says of its own release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Release {
    /// The update it is at, when anything says.
    pub update: Option<Update>,
    /// `2026-10-26`: the day the update's notes were written, or for
    /// [`Evidence::Config`] the colour table's date.
    pub date: Option<String>,
    pub evidence: Evidence,
}

/// The release the library at `root` is, from the best evidence it has.
/// `newest_part` is the newest update the certified parts' headers name —
/// the catalog's scan has read every header already, so it is handed in
/// rather than read again. `None` when the folder says nothing at all.
pub fn detect(root: &Path, newest_part: Option<Update>) -> Option<Release> {
    if let Some(release) = from_notes(root) {
        return Some(release);
    }
    if let Some(update) = newest_part {
        return Some(Release { update: Some(update), date: None, evidence: Evidence::Parts });
    }
    let date = config_date(root)?;
    Some(Release { update: None, date: Some(date), evidence: Evidence::Config })
}

/// The newest release note in `root/models`, read for its update and day.
pub fn from_notes(root: &Path) -> Option<Release> {
    let models = root.join("models");
    let newest = std::fs::read_dir(&models)
        .ok()?
        .flatten()
        .filter_map(|entry| {
            let name = entry.file_name().to_string_lossy().into_owned();
            Some((Update::from_note_name(&name)?, entry.path()))
        })
        .max_by_key(|(update, _)| *update)?;
    let (named, path) = newest;
    // The first lines are enough; a note runs to thousands.
    let text = std::fs::read(&path).map(|b| String::from_utf8_lossy(&b[..b.len().min(4096)]).into_owned()).unwrap_or_default();
    let (said, date) = read_note(&text);
    Some(Release { update: Some(said.unwrap_or(named)), date, evidence: Evidence::Notes })
}

/// What a release note's opening says: the update (`ldraw.org Parts Update
/// 2026-10`) and the day (`Notes created Mon, 26 Oct 2026 03:15:57 +0000 by
/// the Parts Tracker`). Older notes have neither line, or only the first.
pub fn read_note(text: &str) -> (Option<Update>, Option<String>) {
    let mut update = None;
    let mut date = None;
    for line in text.lines().take(40) {
        let lower = line.to_ascii_lowercase();
        if update.is_none()
            && let Some(at) = lower.find("parts update")
        {
            update = line[at + "parts update".len()..].split_whitespace().next().and_then(Update::parse);
        }
        if date.is_none()
            && let Some(rest) = lower.trim().strip_prefix("notes created")
        {
            date = rfc2822_day(rest);
        }
    }
    (update, date)
}

/// `Mon, 26 Oct 2026 03:15:57 +0000` as `2026-10-26`.
fn rfc2822_day(text: &str) -> Option<String> {
    const MONTHS: [&str; 12] = ["jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec"];
    let words: Vec<&str> = text.split(|c: char| c.is_whitespace() || c == ',').filter(|w| !w.is_empty()).collect();
    words.windows(3).find_map(|w| {
        let day: u8 = w[0].parse().ok()?;
        let month = MONTHS.iter().position(|m| w[1].to_ascii_lowercase().starts_with(m))? + 1;
        let year: u16 = w[2].parse().ok().filter(|y| *y >= 1990)?;
        (1..=31).contains(&day).then(|| format!("{year}-{month:02}-{day:02}"))
    })
}

/// The colour table's date: `0 !LDRAW_ORG Configuration UPDATE 2026-05-29`.
pub fn config_date(root: &Path) -> Option<String> {
    let text = std::fs::read(root.join("LDConfig.ldr")).ok()?;
    let head = String::from_utf8_lossy(&text[..text.len().min(4096)]).into_owned();
    head.lines().take(20).find_map(|line| {
        let rest = line.trim().strip_prefix("0 !LDRAW_ORG")?;
        let mut words = rest.split_whitespace();
        words.by_ref().find(|w| w.eq_ignore_ascii_case("UPDATE"))?;
        let date = words.next()?;
        let parts: Vec<&str> = date.split('-').collect();
        (parts.len() == 3 && parts.iter().all(|p| p.bytes().all(|b| b.is_ascii_digit()))).then(|| date.to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn update(year: u16, number: u8) -> Update {
        Update { year, number }
    }

    #[test]
    fn an_update_reads_and_writes_the_way_ldraw_writes_it() {
        assert_eq!(Update::parse("2026-10"), Some(update(2026, 10)));
        assert_eq!(Update::parse("1997-15"), Some(update(1997, 15)), "1997 had seventeen updates");
        assert_eq!(update(2004, 3).to_string(), "2004-03");
        for bad in ["", "2026", "26-10", "2026-x", "2026-100", "2026-00", "0.27"] {
            assert_eq!(Update::parse(bad), None, "{bad:?}");
        }
        assert!(update(2026, 11) > update(2026, 10));
        assert!(update(2027, 1) > update(2026, 12));
    }

    #[test]
    fn part_headers_name_the_update_that_brought_them() {
        // As the real files write them: 3001.dat, a 2026 part, a primitive,
        // an original, and an unofficial draft.
        assert_eq!(Update::from_header("0 !LDRAW_ORG Part UPDATE 2004-03"), Some(update(2004, 3)));
        assert_eq!(Update::from_header("0 !LDRAW_ORG Part UPDATE 2026-10"), Some(update(2026, 10)));
        assert_eq!(Update::from_header("0 !LDRAW_ORG Primitive UPDATE 2012-01"), Some(update(2012, 1)));
        assert_eq!(Update::from_header("0 !LDRAW_ORG Shortcut Physical_Colour UPDATE 2019-02"), Some(update(2019, 2)));
        assert_eq!(Update::from_header("0 !LDRAW_ORG Part Alias UPDATE 2023-05"), Some(update(2023, 5)));
        assert_eq!(Update::from_header("0 !LDRAW_ORG Part ORIGINAL"), None);
        assert_eq!(Update::from_header("0 !LDRAW_ORG Unofficial_Part"), None);
        assert_eq!(Update::from_header("0 Name: 3001.dat"), None);
    }

    #[test]
    fn note_names_from_1997_to_now() {
        assert_eq!(Update::from_note_name("Note2610CA.txt"), Some(update(2026, 10)));
        assert_eq!(Update::from_note_name("note0101.txt"), Some(update(2001, 1)));
        assert_eq!(Update::from_note_name("NOTE9715.TXT"), Some(update(1997, 15)));
        for other in ["Note0801CA_a.txt", "Note0801CA_p.txt", "Note0801NonCA.txt", "car.ldr", "Note26.txt"] {
            assert_eq!(Update::from_note_name(other), None, "{other}");
        }
    }

    #[test]
    fn a_note_says_its_update_and_its_day() {
        // The opening of models/Note2610CA.txt as LDraw.org ships it.
        let note = "ldraw.org Parts Update 2026-10\n\
            ----------------------------------------------------------------------------\n\
            \n\
            Redistributable Parts Library - Core Library\n\
            ----------------------------------------------------------------------------\n\
            \n\
            Notes created Mon, 26 Oct 2026 03:15:57 +0000 by the Parts Tracker\n\
            \n\
            Release statistics:\n   Total files: 253\n";
        assert_eq!(read_note(note), (Some(update(2026, 10)), Some("2026-10-26".to_owned())));
        // An old note with neither line.
        assert_eq!(read_note("LDraw Parts Update 2001-01 Release Notes\nblah"), (Some(update(2001, 1)), None));
        assert_eq!(read_note("Some notes"), (None, None));
    }

    fn scratch(tag: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("litor-release-{tag}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("models")).unwrap();
        dir
    }

    #[test]
    fn the_newest_note_wins_and_the_parts_and_colours_only_stand_in() {
        let dir = scratch("detect");
        std::fs::write(dir.join("models/note0101.txt"), "old").unwrap();
        std::fs::write(dir.join("models/Note2609CA.txt"), "ldraw.org Parts Update 2026-09\n").unwrap();
        std::fs::write(dir.join("models/Note2610CA.txt"), "ldraw.org Parts Update 2026-10\n\nNotes created Mon, 26 Oct 2026 03:15:57 +0000 by the Parts Tracker\n").unwrap();
        std::fs::write(dir.join("models/Note2610CA_p.txt"), "primitives").unwrap();
        std::fs::write(dir.join("LDConfig.ldr"), "0 LDraw.org Configuration File\n0 !LDRAW_ORG Configuration UPDATE 2026-05-29\n").unwrap();
        let release = detect(&dir, Some(update(2026, 8))).unwrap();
        assert_eq!(release.update, Some(update(2026, 10)));
        assert_eq!(release.date.as_deref(), Some("2026-10-26"));
        assert_eq!(release.evidence, Evidence::Notes);

        // Studio's copy: no models folder.
        std::fs::remove_dir_all(dir.join("models")).unwrap();
        let release = detect(&dir, Some(update(2026, 8))).unwrap();
        assert_eq!((release.update, release.evidence), (Some(update(2026, 8)), Evidence::Parts));
        let release = detect(&dir, None).unwrap();
        assert_eq!((release.update, release.date.as_deref(), release.evidence), (None, Some("2026-05-29"), Evidence::Config));
        std::fs::remove_file(dir.join("LDConfig.ldr")).unwrap();
        assert_eq!(detect(&dir, None), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_real_library_says_which_update_it_is() {
        let root = std::env::var_os("LITOR_LDRAW_PATH")
            .filter(|v| !v.is_empty())
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| Path::new(env!("CARGO_MANIFEST_DIR")).join("../../assets/ldraw"));
        if !root.join("parts").is_dir() {
            crate::skip::no_library();
            return;
        }
        let Some(release) = from_notes(&root) else {
            // A copy without its notes, as Studio ships it, is not wrong.
            return;
        };
        let update = release.update.expect("a note names its update");
        assert!(update >= Update { year: 2023, number: 1 }, "{update}");
        assert!(release.date.is_some(), "a recent note has its day");
        let header = std::fs::read_to_string(root.join("parts/3001.dat")).unwrap_or_default();
        let part = header.lines().find_map(Update::from_header);
        assert!(part.is_none_or(|p| p <= update), "3001's update is no newer than the library");
    }
}
