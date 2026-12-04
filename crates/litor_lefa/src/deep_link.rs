//! The link a LEFA page hands to Litor: `litor://lefa/open?project=…&revision=…`.
//!
//! ```text
//! litor://lefa/open?project=<UUID>&revision=<n>[&part=<LDraw part>][&color=<LDraw colour>][&bl_part=<BrickLink part>]
//! ```
//!
//! **Pure and strict.** [`DeepLink::parse`] reads one string and returns what
//! it names or the first reason it cannot; it touches no network, no file and
//! no screen, so everything that decides whether a link is acceptable is
//! tested here. The rules, which `docs/lefa-deep-link.md` repeats:
//!
//! - the scheme is `litor`, the host `lefa` and the path `/open`, nothing else;
//! - `project` is a UUID, `revision` a positive integer, `part` and `bl_part`
//!   up to 32 of `[A-Za-z0-9._-]`, `color` an LDraw colour code (0 to 65535);
//! - a known key given twice, a value of the wrong shape, an over-long link
//!   or garbage in the query is an error: the link is not opened at all;
//! - keys it does not know are ignored, so a newer LEFA can add to the link
//!   and an older Litor still reads it;
//! - **there is no server, no file path and no action in it.** The LEFA used
//!   is always the one the person is signed in to, and the link only ever
//!   opens and selects. It never syncs, publishes or deletes anything.

use std::fmt;

/// The longest link read at all: anything longer is garbage, not a link.
pub const MAX_LINK_LEN: usize = 2048;
/// The longest `part` or `bl_part`.
pub const MAX_PART_LEN: usize = 32;

/// What a Litor that can receive these links says it can do
/// (`client.features` in the sign-in exchange, and the
/// [`FEATURES_HEADER`] on every request): LEFA shows "Open in Litor" for
/// an account that has a Litor with this.
pub const FEATURE_OPEN_FROM_WEB: &str = "open_from_web";

/// The header every authenticated request carries the features in, as a
/// comma-separated list. Sent only when there is something to say.
pub const FEATURES_HEADER: &str = "X-Litor-Features";

/// **The one place that decides whether this build receives links.**
///
/// A feature is advertised only when the OS can really hand Litor an
/// address: a button on the web that opens nothing is worse than no button.
/// Today that is the Mac (the app registers the `litor` scheme and reads the
/// GetURL Apple Event, `apps/desktop/src/macos/url.rs`). Windows and Linux
/// need the installer's registration and a single running instance first
/// (`docs/lefa-deep-link.md`); when they have them, widen this and nothing
/// else.
pub fn build_receives_links() -> bool {
    cfg!(target_os = "macos")
}

/// The features this build advertises: [`FEATURE_OPEN_FROM_WEB`] where
/// [`build_receives_links`], none elsewhere.
pub fn advertised_features() -> Vec<&'static str> {
    if build_receives_links() { vec![FEATURE_OPEN_FROM_WEB] } else { Vec::new() }
}

/// What a link asks Litor to open.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeepLink {
    /// The LEFA project, as a lower-case UUID.
    pub project: String,
    /// The revision to open (1 and up).
    pub revision: u32,
    /// An LDraw part number to select once it is open (`3001`).
    pub part: Option<String>,
    /// An LDraw colour code to narrow `part` to.
    pub color: Option<u16>,
    /// A BrickLink part number, for when LEFA only has that one.
    pub bl_part: Option<String>,
}

/// Why a link was not read. Said to the person in a calm sentence by the
/// app; the variants are for tests and for telling the cases apart.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeepLinkError {
    /// Not a `litor://` address at all.
    NotLitor,
    /// A `litor://` address Litor has no meaning for (another host or path).
    Unsupported,
    /// Longer than [`MAX_LINK_LEN`].
    TooLong,
    /// A key that must be there is not.
    Missing(&'static str),
    /// A known key more than once.
    Duplicate(&'static str),
    /// A known key whose value has the wrong shape.
    Invalid(&'static str),
    /// A `%` that is not followed by two hex digits, or decodes to bytes
    /// that are not text.
    BadEscape,
}

impl fmt::Display for DeepLinkError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotLitor => write!(f, "not a litor:// address"),
            Self::Unsupported => write!(f, "not an address Litor knows"),
            Self::TooLong => write!(f, "the address is too long"),
            Self::Missing(key) => write!(f, "{key} is missing"),
            Self::Duplicate(key) => write!(f, "{key} is given more than once"),
            Self::Invalid(key) => write!(f, "{key} is not valid"),
            Self::BadEscape => write!(f, "the address has a broken % escape"),
        }
    }
}

impl std::error::Error for DeepLinkError {}

impl DeepLink {
    /// A link to a revision of a project: what LEFA builds.
    pub fn new(project: impl Into<String>, revision: u32) -> Self {
        Self { project: project.into(), revision, part: None, color: None, bl_part: None }
    }

    /// Read a link. See the module docs for what is accepted.
    pub fn parse(text: &str) -> Result<Self, DeepLinkError> {
        let text = text.trim();
        if text.len() > MAX_LINK_LEN {
            return Err(DeepLinkError::TooLong);
        }
        let (scheme, rest) = text.split_once("://").ok_or(DeepLinkError::NotLitor)?;
        if !scheme.eq_ignore_ascii_case("litor") {
            return Err(DeepLinkError::NotLitor);
        }
        // A fragment is the browser's; nothing in it is read.
        let rest = rest.split('#').next().unwrap_or("");
        let (head, query) = rest.split_once('?').unwrap_or((rest, ""));
        let (host, path) = head.split_once('/').map_or((head, ""), |(h, p)| (h, p));
        if !host.eq_ignore_ascii_case("lefa") || path != "open" {
            return Err(DeepLinkError::Unsupported);
        }

        let mut project = None;
        let mut revision = None;
        let mut part = None;
        let mut color = None;
        let mut bl_part = None;
        for pair in query.split('&').filter(|p| !p.is_empty()) {
            let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
            let (slot, key) = match key {
                "project" => (&mut project, "project"),
                "revision" => (&mut revision, "revision"),
                "part" => (&mut part, "part"),
                "color" => (&mut color, "color"),
                "bl_part" => (&mut bl_part, "bl_part"),
                // Not ours: a newer LEFA's, or noise. Not read.
                _ => continue,
            };
            if slot.is_some() {
                return Err(DeepLinkError::Duplicate(key));
            }
            *slot = Some(unescape(value)?);
        }

        let project = uuid(&project.ok_or(DeepLinkError::Missing("project"))?)?;
        let revision = revision.ok_or(DeepLinkError::Missing("revision"))?;
        let revision = number(&revision, 9).filter(|n| *n >= 1).ok_or(DeepLinkError::Invalid("revision"))?;
        let part = part.map(|p| part_number(p, "part")).transpose()?;
        let bl_part = bl_part.map(|p| part_number(p, "bl_part")).transpose()?;
        let color = match color {
            Some(c) => Some(number(&c, 5).and_then(|n| u16::try_from(n).ok()).ok_or(DeepLinkError::Invalid("color"))?),
            None => None,
        };
        Ok(Self { project, revision: u32::try_from(revision).map_err(|_| DeepLinkError::Invalid("revision"))?, part, color, bl_part })
    }

    /// The link as LEFA writes it: what [`DeepLink::parse`] reads back.
    pub fn url(&self) -> String {
        let mut url = format!("litor://lefa/open?project={}&revision={}", self.project, self.revision);
        if let Some(part) = &self.part {
            url.push_str(&format!("&part={part}"));
        }
        if let Some(color) = self.color {
            url.push_str(&format!("&color={color}"));
        }
        if let Some(part) = &self.bl_part {
            url.push_str(&format!("&bl_part={part}"));
        }
        url
    }

    /// Whether the link names a part to select once the file is open.
    pub fn names_a_part(&self) -> bool {
        self.part.is_some() || self.bl_part.is_some()
    }
}

/// All digits, at most `max` of them, as a number.
fn number(text: &str, max: usize) -> Option<u64> {
    if text.is_empty() || text.len() > max || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// 8-4-4-4-12 hex digits, either case; given back in lower case.
fn uuid(text: &str) -> Result<String, DeepLinkError> {
    let groups: Vec<&str> = text.split('-').collect();
    let shape = [8, 4, 4, 4, 12];
    let ok = groups.len() == shape.len()
        && groups.iter().zip(shape).all(|(g, n)| g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit()));
    if ok { Ok(text.to_ascii_lowercase()) } else { Err(DeepLinkError::Invalid("project")) }
}

/// 1 to [`MAX_PART_LEN`] of `[A-Za-z0-9._-]`.
fn part_number(text: String, key: &'static str) -> Result<String, DeepLinkError> {
    let ok = !text.is_empty()
        && text.len() <= MAX_PART_LEN
        && text.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'));
    if ok { Ok(text) } else { Err(DeepLinkError::Invalid(key)) }
}

/// A query value with its `%XX` escapes read. Strict: a `%` without two hex
/// digits, or bytes that are not UTF-8, is an error rather than guessed at.
/// `+` stays a plus: nothing a link carries is text with spaces.
fn unescape(value: &str) -> Result<String, DeepLinkError> {
    let bytes = value.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            let hex = bytes.get(i + 1..i + 3).ok_or(DeepLinkError::BadEscape)?;
            let hex = std::str::from_utf8(hex).map_err(|_| DeepLinkError::BadEscape)?;
            out.push(u8::from_str_radix(hex, 16).map_err(|_| DeepLinkError::BadEscape)?);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).map_err(|_| DeepLinkError::BadEscape)
}

#[cfg(test)]
mod tests {
    use super::*;

    const P: &str = "0b9d1c3e-5a47-4f0e-9d21-7c1e5a9b3f10";

    fn parse(query: &str) -> Result<DeepLink, DeepLinkError> {
        DeepLink::parse(&format!("litor://lefa/open?{query}"))
    }

    #[test]
    fn the_smallest_link_names_a_project_and_a_revision() {
        let link = parse(&format!("project={P}&revision=7")).unwrap();
        assert_eq!(link, DeepLink::new(P, 7));
        assert!(!link.names_a_part());
    }

    #[test]
    fn every_key_reads_and_the_link_writes_back_the_same() {
        let link = parse(&format!("project={P}&revision=12&part=3001&color=4&bl_part=3001b")).unwrap();
        assert_eq!(link.part.as_deref(), Some("3001"));
        assert_eq!(link.color, Some(4));
        assert_eq!(link.bl_part.as_deref(), Some("3001b"));
        assert!(link.names_a_part());
        assert_eq!(DeepLink::parse(&link.url()).unwrap(), link);
        assert_eq!(link.url(), format!("litor://lefa/open?project={P}&revision=12&part=3001&color=4&bl_part=3001b"));
    }

    #[test]
    fn the_order_of_keys_does_not_matter_and_a_uuid_in_capitals_is_the_same_project() {
        let link = parse(&format!("revision=3&part=3001&project={}", P.to_uppercase())).unwrap();
        assert_eq!(link.project, P);
        assert_eq!(link.revision, 3);
    }

    #[test]
    fn the_scheme_and_host_ignore_case_and_a_fragment_is_dropped() {
        let link = DeepLink::parse(&format!("  LITOR://LEFA/open?project={P}&revision=2#top  ")).unwrap();
        assert_eq!(link, DeepLink::new(P, 2));
    }

    #[test]
    fn colour_zero_is_black_and_the_top_is_65535() {
        assert_eq!(parse(&format!("project={P}&revision=1&color=0")).unwrap().color, Some(0));
        assert_eq!(parse(&format!("project={P}&revision=1&color=65535")).unwrap().color, Some(65535));
        assert_eq!(parse(&format!("project={P}&revision=1&color=65536")), Err(DeepLinkError::Invalid("color")));
        assert_eq!(parse(&format!("project={P}&revision=1&color=-1")), Err(DeepLinkError::Invalid("color")));
        assert_eq!(parse(&format!("project={P}&revision=1&color=red")), Err(DeepLinkError::Invalid("color")));
        assert_eq!(parse(&format!("project={P}&revision=1&color=")), Err(DeepLinkError::Invalid("color")));
    }

    #[test]
    fn a_project_that_is_not_a_uuid_is_refused() {
        for bad in ["", "12", "not-a-uuid", "0b9d1c3e5a474f0e9d217c1e5a9b3f10", "0b9d1c3e-5a47-4f0e-9d21-7c1e5a9b3f1", "0b9d1c3e-5a47-4f0e-9d21-7c1e5a9b3f1g", "../../etc/passwd"] {
            assert_eq!(parse(&format!("project={bad}&revision=1")), Err(DeepLinkError::Invalid("project")), "{bad:?}");
        }
        assert_eq!(parse("revision=1"), Err(DeepLinkError::Missing("project")));
    }

    #[test]
    fn a_revision_is_a_positive_whole_number() {
        for bad in ["0", "-1", "+1", "1.5", "one", "", " 1", "1234567890", "4294967296"] {
            assert_eq!(parse(&format!("project={P}&revision={bad}")), Err(DeepLinkError::Invalid("revision")), "{bad:?}");
        }
        assert_eq!(parse(&format!("project={P}")), Err(DeepLinkError::Missing("revision")));
        assert_eq!(parse(&format!("project={P}&revision=999999999")).unwrap().revision, 999_999_999);
    }

    #[test]
    fn a_part_has_a_short_plain_name() {
        let ok = |part: &str| parse(&format!("project={P}&revision=1&part={part}"));
        assert_eq!(ok("3001").unwrap().part.as_deref(), Some("3001"));
        assert_eq!(ok("3070b").unwrap().part.as_deref(), Some("3070b"));
        assert_eq!(ok("3001pr0001.dat").unwrap().part.as_deref(), Some("3001pr0001.dat"));
        assert_eq!(ok(&"a".repeat(32)).unwrap().part.as_deref().map(str::len), Some(32));
        for bad in ["", &"a".repeat(33), "3001/3002", "30 01", "3001;rm", "a%2Fb", "%00", "<b>", "é"] {
            assert_eq!(ok(bad), Err(DeepLinkError::Invalid("part")), "{bad:?}");
        }
        assert_eq!(
            parse(&format!("project={P}&revision=1&bl_part=a%2Fb")),
            Err(DeepLinkError::Invalid("bl_part")),
            "an escaped slash is still a slash"
        );
        // An escape that spells a plain letter is that letter.
        assert_eq!(ok("%33001").unwrap().part.as_deref(), Some("3001"));
    }

    #[test]
    fn broken_escapes_are_errors_not_guesses() {
        for bad in ["%", "%4", "%zz", "%C3%28", "%FF"] {
            assert_eq!(parse(&format!("project={P}&revision=1&part={bad}")), Err(DeepLinkError::BadEscape), "{bad:?}");
        }
    }

    #[test]
    fn a_known_key_twice_is_refused_even_when_both_agree() {
        assert_eq!(parse(&format!("project={P}&project={P}&revision=1")), Err(DeepLinkError::Duplicate("project")));
        assert_eq!(parse(&format!("project={P}&revision=1&revision=1")), Err(DeepLinkError::Duplicate("revision")));
        assert_eq!(parse(&format!("project={P}&revision=1&part=1&part=2")), Err(DeepLinkError::Duplicate("part")));
        assert_eq!(parse(&format!("project={P}&revision=1&color=1&color=2")), Err(DeepLinkError::Duplicate("color")));
        assert_eq!(parse(&format!("project={P}&revision=1&bl_part=1&bl_part=2")), Err(DeepLinkError::Duplicate("bl_part")));
    }

    #[test]
    fn keys_it_does_not_know_are_ignored_even_repeated() {
        let link = parse(&format!("utm=1&project={P}&server=https%3A%2F%2Fevil.example&revision=4&utm=2&path=/etc&&flag")).unwrap();
        assert_eq!(link, DeepLink::new(P, 4), "no server and no path is ever taken from a link");
    }

    #[test]
    fn another_address_is_not_ours() {
        for bad in ["", "https://lefa/open?project=x", "litor:/lefa/open", "litor//lefa/open", "lefa://open", "not a link"] {
            assert_eq!(DeepLink::parse(bad), Err(DeepLinkError::NotLitor), "{bad:?}");
        }
        for bad in [
            format!("litor://other/open?project={P}&revision=1"),
            format!("litor://lefa/close?project={P}&revision=1"),
            format!("litor://lefa/open/extra?project={P}&revision=1"),
            format!("litor://lefa?project={P}&revision=1"),
            format!("litor://lefa/?project={P}&revision=1"),
            format!("litor://lefa@evil/open?project={P}&revision=1"),
            format!("litor://user:pw@lefa/open?project={P}&revision=1"),
            format!("litor:///open?project={P}&revision=1"),
        ] {
            assert_eq!(DeepLink::parse(&bad), Err(DeepLinkError::Unsupported), "{bad:?}");
        }
    }

    #[test]
    fn an_over_long_link_is_garbage() {
        let long = format!("litor://lefa/open?project={P}&revision=1&x={}", "a".repeat(MAX_LINK_LEN));
        assert_eq!(DeepLink::parse(&long), Err(DeepLinkError::TooLong));
    }

    #[test]
    fn garbage_never_panics() {
        for bad in ["litor://", "litor://lefa/open?", "litor://lefa/open?=&=", "litor://lefa/open?%", "litor://lefa/open?project", "\0", "litor://lefa/open?project=\u{0}&revision=1", "litor://lefa/open?\u{202e}"] {
            assert!(DeepLink::parse(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn the_features_are_advertised_where_links_are_received() {
        let features = advertised_features();
        assert_eq!(features.contains(&FEATURE_OPEN_FROM_WEB), build_receives_links());
        assert_eq!(build_receives_links(), cfg!(target_os = "macos"));
    }
}
