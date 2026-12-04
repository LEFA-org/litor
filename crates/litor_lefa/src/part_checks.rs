//! What LEFA's web side found out about the parts of a revision: whether each
//! (part, colour) can be had, is scarce, has no source, or has a stand-in.
//! `GET /projects/:id/part-checks[?revision=N]`; `docs/part-checks.md` has
//! the contract.
//!
//! Read as leniently as the rest of this crate: a field that is missing
//! defaults, a field of an unexpected kind reads as missing, an extra field
//! is ignored, and a status this build has not heard of is
//! [`CheckStatus::Unknown`]. Nothing here makes an answer an error that a
//! person could still use. A line without a part number cannot be matched to
//! anything and is dropped.

use serde::{Deserialize, Deserializer};
use serde_json::Value;

/// How a line stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CheckStatus {
    /// Available.
    Ok,
    /// Available, but few are for sale.
    Scarce,
    /// Nobody sells it in that colour.
    Unavailable,
    /// Another part or colour stands in for it; see [`CheckLine::substitute`].
    Substitute,
    /// Not checked, or a status this build does not know.
    #[default]
    Unknown,
}

impl CheckStatus {
    /// What the contract calls it, as it travels.
    pub fn wire(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Scarce => "scarce",
            Self::Unavailable => "unavailable",
            Self::Substitute => "substitute",
            Self::Unknown => "unknown",
        }
    }

    /// A line the builder should look at: anything but fine or unknown.
    pub fn is_problem(self) -> bool {
        matches!(self, Self::Scarce | Self::Unavailable | Self::Substitute)
    }
}

impl<'de> Deserialize<'de> for CheckStatus {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        Ok(match Option::<Value>::deserialize(d)? {
            Some(Value::String(s)) => match s.trim().to_ascii_lowercase().as_str() {
                "ok" => Self::Ok,
                "scarce" => Self::Scarce,
                "unavailable" => Self::Unavailable,
                "substitute" => Self::Substitute,
                _ => Self::Unknown,
            },
            _ => Self::Unknown,
        })
    }
}

/// A stand-in the web suggests. Either half may be missing: a missing part
/// means "the same part", a missing colour "the same colour".
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct Substitute {
    #[serde(default, deserialize_with = "text")]
    pub part: String,
    #[serde(default, deserialize_with = "uint")]
    pub color: Option<u16>,
}

/// One line of the answer.
#[derive(Debug, Clone, PartialEq, Eq, Default, Deserialize)]
pub struct CheckLine {
    /// The LDraw part number (`3001`; a trailing `.dat` is tolerated).
    #[serde(default, deserialize_with = "text")]
    pub part: String,
    /// The LDraw colour code.
    #[serde(default, deserialize_with = "uint")]
    pub color: Option<u16>,
    /// BrickLink's numbers for the same line, when the web has them.
    #[serde(default, deserialize_with = "text")]
    pub bl_part: String,
    #[serde(default, deserialize_with = "uint")]
    pub bl_color: Option<u32>,
    /// How many of it the revision has.
    #[serde(default, deserialize_with = "uint")]
    pub quantity: Option<u32>,
    #[serde(default)]
    pub status: CheckStatus,
    /// One short sentence, as the web wrote it.
    #[serde(default, deserialize_with = "text")]
    pub note: String,
    #[serde(default, deserialize_with = "substitute")]
    pub substitute: Option<Substitute>,
}

/// `GET /projects/:id/part-checks`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct PartChecks {
    /// The revision the checks are for. `None` when the answer does not say:
    /// then no line can be said to belong to any revision.
    pub revision: Option<u32>,
    /// When the web checked, as it wrote the time (ISO 8601).
    pub checked_at: String,
    /// Who checked ("bricklink", ...).
    pub source: String,
    pub lines: Vec<CheckLine>,
}

#[derive(Deserialize)]
struct Wire {
    #[serde(default, deserialize_with = "uint")]
    revision: Option<u32>,
    #[serde(default, deserialize_with = "text")]
    checked_at: String,
    #[serde(default, deserialize_with = "text")]
    source: String,
    #[serde(default, deserialize_with = "lines")]
    lines: Vec<CheckLine>,
}

impl PartChecks {
    /// Read an answer's body. Besides the bare object the contract names,
    /// the same object under a `part_checks` key reads too, as the other
    /// routes of this API wrap theirs. An answer that is not a JSON object
    /// is an error; everything inside it is forgiven.
    pub fn parse(bytes: &[u8]) -> Result<Self, serde_json::Error> {
        let mut value: Value = serde_json::from_slice(bytes)?;
        if let Some(inner) = value.get_mut("part_checks").filter(|v| v.is_object()) {
            value = inner.take();
        }
        if !value.is_object() {
            return Err(serde::de::Error::custom("the answer is not a JSON object"));
        }
        let wire: Wire = serde_json::from_value(value)?;
        Ok(Self { revision: wire.revision, checked_at: wire.checked_at, source: wire.source, lines: wire.lines })
    }
}

/// Whether an error from asking for checks only means there are none to
/// show: LEFA has no such route yet (404, 405, 501), or has none for this
/// project or revision. Never an error banner.
pub fn means_no_checks(e: &crate::LefaError) -> bool {
    matches!(e, crate::LefaError::NotFound { .. }) || e.is_unsupported()
}

// ---------------------------------------------------------------------------
// readers
// ---------------------------------------------------------------------------

/// Text; `null` or another kind of value is empty.
fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::String(s)) => s.trim().to_owned(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    })
}

/// A whole number, from a number or from text holding one; anything else is
/// none.
fn uint<'de, D: Deserializer<'de>, T: TryFrom<u64>>(d: D) -> Result<Option<T>, D::Error> {
    let n = match Option::<Value>::deserialize(d)? {
        Some(Value::Number(n)) => n.as_u64(),
        Some(Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    };
    Ok(n.and_then(|n| T::try_from(n).ok()))
}

fn substitute<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Substitute>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(v @ Value::Object(_)) => serde_json::from_value::<Substitute>(v).ok().filter(|s| !s.part.is_empty() || s.color.is_some()),
        _ => None,
    })
}

/// The lines; one that is not an object, or has no part number, is skipped
/// rather than failing the rest.
fn lines<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<CheckLine>, D::Error> {
    Ok(match Option::<Value>::deserialize(d)? {
        Some(Value::Array(all)) => all
            .into_iter()
            .filter_map(|v| serde_json::from_value::<CheckLine>(v).ok())
            .filter(|l| !l.part.is_empty() || !l.bl_part.is_empty())
            .collect(),
        _ => Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_answer_reads() {
        let c = PartChecks::parse(
            br#"{"revision":12,"checked_at":"2026-12-04T03:12:00Z","source":"bricklink","lines":[
            {"part":"3001","color":4,"bl_part":"3001","bl_color":5,"quantity":12,"status":"ok","note":"","substitute":null},
            {"part":"3023","color":14,"bl_part":"3023","bl_color":3,"quantity":2,"status":"substitute","note":"Not sold in yellow","substitute":{"part":"3020","color":14}}]}"#,
        )
        .unwrap();
        assert_eq!((c.revision, c.source.as_str(), c.checked_at.as_str()), (Some(12), "bricklink", "2026-12-04T03:12:00Z"));
        assert_eq!(c.lines.len(), 2);
        assert_eq!(c.lines[0].status, CheckStatus::Ok);
        assert_eq!(c.lines[0].substitute, None);
        assert_eq!(c.lines[1].substitute, Some(Substitute { part: "3020".into(), color: Some(14) }));
        assert_eq!(c.lines[1].bl_color, Some(3));
    }

    #[test]
    fn what_is_missing_defaults_and_what_is_extra_is_ignored() {
        let c = PartChecks::parse(br#"{"lines":[{"part":"3001","future":{"a":1}}],"more":true}"#).unwrap();
        assert_eq!(c.revision, None);
        assert_eq!(c.lines[0], CheckLine { part: "3001".into(), ..CheckLine::default() });
        assert_eq!(c.lines[0].status, CheckStatus::Unknown);
        assert_eq!(PartChecks::parse(b"{}").unwrap(), PartChecks::default());
        assert_eq!(PartChecks::parse(br#"{"lines":null}"#).unwrap().lines.len(), 0);
    }

    #[test]
    fn a_status_this_build_does_not_know_is_unknown_never_an_error() {
        for s in [r#""discontinued""#, "5", "null", r#""""#, "[]"] {
            let c = PartChecks::parse(format!(r#"{{"lines":[{{"part":"3001","status":{s}}}]}}"#).as_bytes()).unwrap();
            assert_eq!(c.lines[0].status, CheckStatus::Unknown, "{s}");
        }
        let c = PartChecks::parse(br#"{"lines":[{"part":"3001","status":"Unavailable"}]}"#).unwrap();
        assert_eq!(c.lines[0].status, CheckStatus::Unavailable, "case does not matter");
    }

    #[test]
    fn numbers_read_from_text_and_odd_values_read_as_missing() {
        let c = PartChecks::parse(br#"{"revision":"7","lines":[{"part":3001,"color":"4","bl_color":-1,"quantity":"x","substitute":"3002"}]}"#).unwrap();
        assert_eq!(c.revision, Some(7));
        assert_eq!(c.lines[0].part, "3001", "a number is a part number too");
        assert_eq!((c.lines[0].color, c.lines[0].bl_color, c.lines[0].quantity), (Some(4), None, None));
        assert_eq!(c.lines[0].substitute, None);
        let c = PartChecks::parse(br#"{"lines":[{"part":"3001","color":70000}]}"#).unwrap();
        assert_eq!(c.lines[0].color, None, "past 65535 is no colour");
    }

    #[test]
    fn a_line_that_names_no_part_is_skipped_and_the_rest_read() {
        let c = PartChecks::parse(br#"{"lines":[7,{"note":"orphan"},{"bl_part":"3001","status":"ok"},{"part":"3023"}]}"#).unwrap();
        assert_eq!(c.lines.len(), 2);
        assert_eq!(c.lines[0].bl_part, "3001");
    }

    #[test]
    fn the_object_wrapped_under_part_checks_reads_too() {
        let c = PartChecks::parse(br#"{"part_checks":{"revision":3,"lines":[{"part":"3001","status":"scarce"}]}}"#).unwrap();
        assert_eq!((c.revision, c.lines[0].status), (Some(3), CheckStatus::Scarce));
    }

    #[test]
    fn what_is_not_an_object_is_an_error() {
        assert!(PartChecks::parse(b"<html>").is_err());
        assert!(PartChecks::parse(b"[]").is_err());
    }

    #[test]
    fn only_three_statuses_are_problems() {
        let problems: Vec<_> = [CheckStatus::Ok, CheckStatus::Scarce, CheckStatus::Unavailable, CheckStatus::Substitute, CheckStatus::Unknown]
            .into_iter()
            .filter(|s| s.is_problem())
            .collect();
        assert_eq!(problems, [CheckStatus::Scarce, CheckStatus::Unavailable, CheckStatus::Substitute]);
    }
}
