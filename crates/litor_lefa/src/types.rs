//! What the server sends and takes, as `docs/litor-api.md` in the LEFA repo
//! describes it.
//!
//! Reading is lenient where the server is still being written: a field the
//! contract adds but a deployed route does not send yet defaults, an enum
//! value this build has not heard of reads as `Other`, and a number Postgres
//! hands back as text (a `bigint` through drizzle's `execute`) reads as a
//! number. Timestamps stay the ISO 8601 strings they arrive as; nothing here
//! does arithmetic on them.

use serde::{Deserialize, Deserializer, Serialize};
use std::collections::BTreeMap;

// ---------------------------------------------------------------------------
// Account
// ---------------------------------------------------------------------------

/// `GET /me`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Me {
    pub user: User,
    pub token: TokenInfo,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    /// Empty for a member who has not picked one yet: LEFA sends `null`.
    #[serde(default, deserialize_with = "text_or_null")]
    pub handle: String,
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub avatar_url: Option<String>,
}

/// The token that made the request, as the account's Connections page lists
/// it. Never the secret itself.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenInfo {
    pub name: String,
    pub prefix: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub last_used_at: Option<String>,
}

// ---------------------------------------------------------------------------
// Projects
// ---------------------------------------------------------------------------

/// Who can see a project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectStatus {
    #[default]
    Draft,
    Published,
    Private,
    Archived,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProjectKind {
    #[default]
    Showcase,
    Buildable,
    #[serde(other)]
    Other,
}

/// A project as the API returns it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub slug: String,
    /// The project's page, as the server writes it: often a path
    /// (`/projects/<id>`). [`crate::Client::absolute`] makes it a URL.
    #[serde(default)]
    pub url: String,
    #[serde(default)]
    pub status: ProjectStatus,
    #[serde(default)]
    pub kind: ProjectKind,
    #[serde(default)]
    pub cover_url: Option<String>,
    /// False for a project imported from Instagram with photos and no model.
    /// A server from before the field is taken to mean every project has one.
    #[serde(default = "yes")]
    pub has_model: bool,
    #[serde(default)]
    pub photo_count: u32,
    /// The revision others see, when the project is published.
    #[serde(default)]
    pub current_revision: Option<u32>,
    #[serde(default)]
    pub latest_revision: Option<LatestRevision>,
    #[serde(default)]
    pub updated_at: String,
    #[serde(default)]
    pub created_at: String,
}

fn yes() -> bool {
    true
}

/// The newest revision of a project, whatever its state.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LatestRevision {
    pub number: u32,
    #[serde(default)]
    pub status: RevisionStatus,
    #[serde(default)]
    pub part_count: Option<u32>,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub label: String,
}

/// `PATCH /projects/:id`: either or both of a new title and a publish.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
pub struct ProjectPatch {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub publish: Option<Publish>,
}

/// Make a revision the one others see.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Publish {
    pub revision: u32,
    pub visibility: Visibility,
    /// Becomes the revision's label if it has none.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility {
    Public,
    Private,
}

// ---------------------------------------------------------------------------
// Revisions
// ---------------------------------------------------------------------------

/// Where a revision's conversion is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevisionStatus {
    #[default]
    Uploaded,
    Converting,
    Ready,
    Failed,
    #[serde(other)]
    Other,
}

impl RevisionStatus {
    /// Uploaded or converting: worth polling again.
    pub fn is_pending(self) -> bool {
        matches!(self, Self::Uploaded | Self::Converting)
    }
}

impl Revision {
    /// Failed because its conversion was cancelled
    /// ([`crate::Client::cancel_conversion`]), not because it could not be
    /// converted.
    pub fn is_cancelled(&self) -> bool {
        self.status == RevisionStatus::Failed && self.failure.as_ref().is_some_and(|f| f.step == "cancelled")
    }
}

/// One revision of a project.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Revision {
    pub id: String,
    pub number: u32,
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub status: RevisionStatus,
    /// Why conversion failed, when it did.
    #[serde(default, deserialize_with = "failure")]
    pub failure: Option<Failure>,
    /// How far conversion is, while it runs.
    #[serde(default, deserialize_with = "progress")]
    pub progress: Option<ConversionProgress>,
    #[serde(default)]
    pub part_count: Option<u32>,
    #[serde(default)]
    pub model_hash: Option<String>,
    #[serde(default)]
    pub is_current: bool,
    #[serde(default)]
    pub created_at: String,
}

/// A conversion's failure: the stage it stopped at and what went wrong.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Failure {
    #[serde(default)]
    pub step: String,
    #[serde(default)]
    pub message: String,
}

/// A conversion under way.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ConversionProgress {
    /// `submit`, `parse`, `convert`, `map`, `preview` or `publish`.
    #[serde(default)]
    pub stage: String,
    /// 0 to 100.
    #[serde(default)]
    pub pct: f32,
    #[serde(default)]
    pub at: String,
}

/// `failure` is `{ step, message }`; a bare sentence reads as its message.
fn failure<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Failure>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Object(Failure),
        Text(String),
    }
    Ok(match Option::<Either>::deserialize(d)? {
        None => None,
        Some(Either::Object(f)) => Some(f),
        Some(Either::Text(message)) => Some(Failure { step: String::new(), message }),
    })
}

/// `progress` is `{ stage, pct, at }`; a bare number reads as its percent.
fn progress<'de, D: Deserializer<'de>>(d: D) -> Result<Option<ConversionProgress>, D::Error> {
    #[derive(Deserialize)]
    #[serde(untagged)]
    enum Either {
        Object(ConversionProgress),
        Pct(f32),
    }
    Ok(match Option::<Either>::deserialize(d)? {
        None => None,
        Some(Either::Object(p)) => Some(p),
        Some(Either::Pct(pct)) => Some(ConversionProgress { stage: String::new(), pct, at: String::new() }),
    })
}

/// `POST /projects/:id/revisions` accepted the file.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Uploaded {
    pub revision: UploadedRevision,
    /// Where to poll the conversion: an API path.
    #[serde(default)]
    pub status_url: String,
    /// The revision's page on the web: a path.
    #[serde(default)]
    pub page: String,
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct UploadedRevision {
    pub id: String,
    pub number: u32,
    #[serde(default)]
    pub status: RevisionStatus,
}

/// A revision upload: the file and how to file it.
#[derive(Debug, Clone, PartialEq)]
pub struct RevisionUpload<'a> {
    pub file: &'a [u8],
    /// With its extension: the server tells `.litor` from `.io` by it.
    pub file_name: &'a str,
    pub label: Option<&'a str>,
    /// Make it the revision others see (Publish's upload) or not (Sync).
    pub current: bool,
    /// The revision number last synced from. The server refuses with
    /// [`crate::LefaError::Conflict`] if a newer one has arrived since.
    pub base: Option<u32>,
    /// Skip that check: the builder chose to upload over the newer one.
    pub force: bool,
}

// ---------------------------------------------------------------------------
// Feedback
// ---------------------------------------------------------------------------

/// Where a pin stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FeedbackStatus {
    #[default]
    Open,
    Resolved,
    /// Carried to a new revision where its part changed or went: the author
    /// has to look. See [`Feedback::rebase`].
    NeedsReview,
    #[serde(other)]
    Other,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnchorKind {
    /// On a part, at a point in the part's own frame.
    #[default]
    Part,
    /// On the model's surface where no part id is known: the point is in
    /// model space.
    Surface,
    /// On the connection between `part` and `other_part`.
    Connection,
    #[serde(other)]
    Other,
}

/// The camera a pin was made from, in model space (mm).
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
pub struct PinCamera {
    #[serde(deserialize_with = "vec3")]
    pub position: [f32; 3],
    #[serde(deserialize_with = "vec3")]
    pub target: [f32; 3],
    #[serde(default)]
    pub fov: f32,
}

/// The pose a pin was made in: a saved pose by id, or the joint angles then
/// (`"a:b"` → `[turn, lift, roll]`).
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PinPose {
    #[serde(default)]
    pub pose_id: Option<String>,
    #[serde(default)]
    pub joints: BTreeMap<String, [f32; 3]>,
}

/// How a pin came to this revision.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rebase {
    #[serde(default)]
    pub from_revision_id: String,
    /// `carried`, or why it needs review: `removed`, `replaced`, `moved`,
    /// `recolored`, `no_stable_id`.
    #[serde(default)]
    pub reason: String,
}

/// A reply in a pin's thread, as `GET …/feedback` lists them.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct FeedbackReply {
    #[serde(default, deserialize_with = "author")]
    pub author: String,
    pub body: String,
    #[serde(default)]
    pub created_at: String,
}

/// One part-pinned comment: a row of `GET /projects/:id/feedback`, and what
/// `PATCH …/feedback/:commentId` returns. Field names are the server's
/// `snake_case` SQL columns.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Feedback {
    /// The pin's number on its target, from 1.
    pub number: u32,
    #[serde(default)]
    pub status: FeedbackStatus,
    /// The Litor `PartInstanceId` the pin is on. Postgres `bigint`, which
    /// the server sends as decimal text; `None` for a surface pin.
    #[serde(default, deserialize_with = "part_id")]
    pub part: Option<u64>,
    /// The other part of a connection pin.
    #[serde(default, deserialize_with = "part_id")]
    pub other_part: Option<u64>,
    #[serde(default)]
    pub anchor_kind: AnchorKind,
    /// In the part's frame when there is a part, in model space when not (mm).
    #[serde(deserialize_with = "vec3")]
    pub local_point: [f32; 3],
    #[serde(default, deserialize_with = "opt_vec3")]
    pub local_normal: Option<[f32; 3]>,
    pub camera: PinCamera,
    #[serde(default)]
    pub pose: Option<PinPose>,
    #[serde(default)]
    pub rebase: Option<Rebase>,
    /// The revision number the pin is on.
    pub revision: u32,
    #[serde(default)]
    pub model_hash: Option<String>,
    /// The comment's id: what replies and resolving name.
    pub comment_id: String,
    pub body: String,
    #[serde(default)]
    pub created_at: String,
    /// The author's display name.
    #[serde(default, deserialize_with = "author")]
    pub author: String,
    #[serde(default)]
    pub target_kind: String,
    #[serde(default)]
    pub target_id: String,
    #[serde(default)]
    pub replies: Vec<FeedbackReply>,
}

/// `PATCH /projects/:id/feedback/:commentId`.
#[derive(Debug, Clone, PartialEq, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FeedbackPatch {
    /// Resolve (`Resolved`) or reopen (`Open`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status: Option<FeedbackStatus>,
    /// Re-attach a `needs_review` pin to this part, by `PartInstanceId`.
    /// Sent as a decimal string: a `u64` does not survive JSON's numbers.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "part_id_text")]
    pub part_id: Option<u64>,
    /// With `part_id`: the point on that part, in the part's own frame (mm).
    /// Left out, the server keeps the stored point; a pin that had no part
    /// must send one.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_point: Option<[f32; 3]>,
    /// With `part_id`: the surface normal there, in the part's frame.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub local_normal: Option<[f32; 3]>,
}

fn part_id_text<S: serde::Serializer>(v: &Option<u64>, s: S) -> Result<S::Ok, S::Error> {
    match v {
        Some(id) => s.serialize_str(&id.to_string()),
        None => s.serialize_none(),
    }
}

/// `GET …/feedback` with the `ETag` it was last answered with: what came
/// back.
#[derive(Debug, Clone, PartialEq)]
pub enum Fresh<T> {
    /// New rows, and the `ETag` to send next time (`None` from a server that
    /// sends none: it is then asked in full every time).
    Changed { rows: T, etag: Option<String> },
    /// 304: nothing changed since that `ETag`.
    Unchanged,
}

// ---------------------------------------------------------------------------
// Pin impact
// ---------------------------------------------------------------------------

/// What Publish would do to a pin on the current revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PinOutcome {
    /// Its part is unchanged: it goes along as it is.
    #[default]
    Stay,
    /// Its part moved, changed colour or became another part: it goes
    /// along and needs a look.
    Move,
    /// Its part is not in the new model: nothing left to sit on.
    Orphaned,
    #[serde(other)]
    Other,
}

/// One pin in a [`PinImpact`].
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct ImpactPin {
    pub comment_id: String,
    pub number: u32,
    #[serde(default, deserialize_with = "part_id")]
    pub part: Option<u64>,
    /// The `rebase.reason` it would get: `carried`, `moved`, `recolored`,
    /// `replaced`, `removed`.
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub outcome: PinOutcome,
    /// The comment's first words.
    #[serde(default)]
    pub body: String,
    #[serde(default, deserialize_with = "author")]
    pub author: String,
}

/// `POST /projects/:id/pin-impact`: what publishing would do to the open
/// pins on the current revision. Nothing is changed by asking.
#[derive(Debug, Clone, PartialEq, Default, Deserialize)]
pub struct PinImpact {
    /// The current revision, where the pins are; `None` when there is none
    /// (then no pin moves).
    #[serde(default)]
    pub from: Option<u32>,
    /// The revision asked about; `None` for a model not uploaded yet.
    #[serde(default)]
    pub to: Option<u32>,
    /// `false` while `to` is still converting: only [`PinImpact::total`]
    /// is known.
    #[serde(default)]
    pub ready: bool,
    #[serde(default)]
    pub total: u32,
    #[serde(default)]
    pub stay: u32,
    #[serde(default, rename = "move")]
    pub moves: u32,
    #[serde(default)]
    pub orphaned: u32,
    #[serde(default)]
    pub pins: Vec<ImpactPin>,
}

/// One part of a model not uploaded yet, for [`crate::Client::pin_impact_local`]:
/// what `parts.json` would say of it.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LocalPart {
    /// The `PartInstanceId`, sent as decimal text.
    #[serde(serialize_with = "id_text")]
    pub id: u64,
    /// The LDraw part number.
    pub part: String,
    /// The LDraw colour code.
    pub color: u16,
    /// Column-major 4x4, model space, mm: as `litor_pack` writes it.
    pub transform: [f32; 16],
}

/// Millimetres in one LDraw unit: `parts.json` is in mm.
const MM_PER_LDU: f32 = 0.4;

impl LocalPart {
    /// A part of the model as `litor_pack` would write it into
    /// `parts.json`, with its catalog designation.
    pub fn of(inst: &litor_model::PartInstance, designation: impl Into<String>) -> Self {
        let mut transform = inst.transform().to_mat4();
        for t in &mut transform[12..15] {
            *t *= MM_PER_LDU;
        }
        Self { id: inst.id.0, part: designation.into(), color: inst.color, transform }
    }
}

/// Every part of `model`, for [`crate::Client::pin_impact_local`].
pub fn local_parts(model: &litor_model::Model, designation: impl Fn(litor_model::PartId) -> String) -> Vec<LocalPart> {
    model.iter().map(|inst| LocalPart::of(inst, designation(inst.part))).collect()
}

fn id_text<S: serde::Serializer>(v: &u64, s: S) -> Result<S::Ok, S::Error> {
    s.serialize_str(&v.to_string())
}

/// A reply just posted.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Reply {
    pub id: String,
    #[serde(default, deserialize_with = "author")]
    pub author: String,
    pub body: String,
    #[serde(default)]
    pub created_at: String,
}

// ---------------------------------------------------------------------------
// Media, instructions, parts
// ---------------------------------------------------------------------------

/// Where uploaded photos go.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaTarget {
    /// Appended to the project's photos.
    Gallery,
    /// The first becomes the cover, and is added to the photos too.
    Cover,
    /// A draft post on the project with these photos.
    PostDraft,
}

impl MediaTarget {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Gallery => "gallery",
            Self::Cover => "cover",
            Self::PostDraft => "post_draft",
        }
    }
}

/// One image to upload: PNG, JPEG or WebP, up to 20 MB.
#[derive(Debug, Clone, PartialEq)]
pub struct MediaFile {
    pub file_name: String,
    pub bytes: Vec<u8>,
}

impl MediaFile {
    pub fn new(file_name: impl Into<String>, bytes: Vec<u8>) -> Self {
        Self { file_name: file_name.into(), bytes }
    }

    /// The type the server is told, from the extension.
    pub fn content_type(&self) -> &'static str {
        let lower = self.file_name.to_ascii_lowercase();
        if lower.ends_with(".png") {
            "image/png"
        } else if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
            "image/jpeg"
        } else if lower.ends_with(".webp") {
            "image/webp"
        } else {
            "application/octet-stream"
        }
    }
}

/// Something the server stored, and where to see it.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Stored {
    pub id: String,
    pub url: String,
}

/// `POST /projects/:id/media`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct MediaUploaded {
    pub media: Vec<Stored>,
    /// The draft post, for [`MediaTarget::PostDraft`].
    #[serde(default)]
    pub post: Option<Stored>,
}

/// `PUT /projects/:id/instructions`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
pub struct Instructions {
    pub id: String,
    pub url: String,
    #[serde(default)]
    pub bytes: u64,
}

/// One line of a Wanted list.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct WantedLine {
    /// The LDraw part number without `.dat`.
    pub part: String,
    /// The LDraw colour code.
    pub color: u16,
    pub qty: u32,
}

/// `POST /projects/:id/wanted`, or `POST /wanted` with no project (then
/// with no `revision`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct WantedRequest {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub revision: Option<u32>,
    pub lines: Vec<WantedLine>,
}

/// A Wanted list made: open `url` in the browser.
pub type Wanted = Stored;

// ---------------------------------------------------------------------------
// Lenient readers
// ---------------------------------------------------------------------------

/// A number, or text holding one. `null` and `""` are none.
#[derive(Deserialize)]
#[serde(untagged)]
enum NumberOrText {
    Number(u64),
    Text(String),
}

fn part_id<'de, D: Deserializer<'de>>(d: D) -> Result<Option<u64>, D::Error> {
    match Option::<NumberOrText>::deserialize(d)? {
        None => Ok(None),
        Some(NumberOrText::Number(n)) => Ok(Some(n)),
        Some(NumberOrText::Text(t)) if t.trim().is_empty() => Ok(None),
        Some(NumberOrText::Text(t)) => t
            .trim()
            .parse()
            .map(Some)
            .map_err(|_| serde::de::Error::custom(format!("part id {t:?} is not a number"))),
    }
}

#[derive(Deserialize)]
#[serde(untagged)]
enum FloatOrText {
    Number(f32),
    Text(String),
}

impl FloatOrText {
    fn value<E: serde::de::Error>(self) -> Result<f32, E> {
        match self {
            Self::Number(n) => Ok(n),
            Self::Text(t) => t.trim().parse().map_err(|_| E::custom(format!("{t:?} is not a number"))),
        }
    }
}

fn vec3<'de, D: Deserializer<'de>>(d: D) -> Result<[f32; 3], D::Error> {
    let v = Vec::<FloatOrText>::deserialize(d)?;
    if v.len() != 3 {
        return Err(serde::de::Error::custom(format!("expected 3 numbers, got {}", v.len())));
    }
    let mut out = [0.0; 3];
    for (slot, x) in out.iter_mut().zip(v) {
        *slot = x.value()?;
    }
    Ok(out)
}

fn opt_vec3<'de, D: Deserializer<'de>>(d: D) -> Result<Option<[f32; 3]>, D::Error> {
    #[derive(Deserialize)]
    struct Wrap(#[serde(deserialize_with = "vec3")] [f32; 3]);
    Ok(Option::<Wrap>::deserialize(d)?.map(|w| w.0))
}

/// Text that may be `null`: none reads as empty.
fn text_or_null<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(d)?.unwrap_or_default())
}

/// An author is a display name; a profile object reads as its name.
fn author<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    let v = Option::<serde_json::Value>::deserialize(d)?;
    Ok(match v {
        None => String::new(),
        Some(serde_json::Value::String(s)) => s,
        Some(serde_json::Value::Object(o)) => ["displayName", "display_name", "handle", "name"]
            .iter()
            .find_map(|k| o.get(*k).and_then(|v| v.as_str()))
            .unwrap_or_default()
            .to_owned(),
        Some(other) => other.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(part: &str) -> String {
        format!(
            r#"{{"number":1,"status":"needs_review","part":{part},"other_part":null,"anchor_kind":"part",
            "local_point":[1.5,0,-2],"local_normal":null,"camera":{{"position":[0,0,100],"target":[0,0,0],"fov":40}},
            "pose":null,"rebase":{{"fromRevisionId":"r1","reason":"moved"}},"revision":2,"model_hash":"abc",
            "comment_id":"c1","body":"Wobbly","created_at":"2026-11-29T03:00:00.000Z","author":"Ana",
            "target_kind":"project","target_id":"p1","replies":[{{"author":"Ben","body":"Agreed","created_at":"2026-11-29T04:00:00+00:00"}}]}}"#
        )
    }

    #[test]
    fn a_bigint_part_id_reads_from_text_or_a_number() {
        // drizzle's `execute` hands `part_id::text` back as a string; a u64
        // past 2^53 is exactly why.
        let f: Feedback = serde_json::from_str(&row(r#""18446744073709551615""#)).unwrap();
        assert_eq!(f.part, Some(u64::MAX));
        let f: Feedback = serde_json::from_str(&row("42")).unwrap();
        assert_eq!(f.part, Some(42));
        let f: Feedback = serde_json::from_str(&row("null")).unwrap();
        assert_eq!(f.part, None);
        let f: Feedback = serde_json::from_str(&row(r#""""#)).unwrap();
        assert_eq!(f.part, None);
        assert!(serde_json::from_str::<Feedback>(&row(r#""seven""#)).is_err());
    }

    #[test]
    fn a_feedback_row_reads_whole() {
        let f: Feedback = serde_json::from_str(&row(r#""7""#)).unwrap();
        assert_eq!(f.status, FeedbackStatus::NeedsReview);
        assert_eq!(f.local_point, [1.5, 0.0, -2.0]);
        assert_eq!(f.camera.fov, 40.0);
        assert_eq!(f.rebase.as_ref().unwrap().reason, "moved");
        assert_eq!(f.replies.len(), 1);
        assert_eq!(f.replies[0].author, "Ben");
        assert_eq!(f.author, "Ana");
    }

    #[test]
    fn a_revision_from_todays_server_reads_with_defaults() {
        // What the deployed GET ?id= sends: no progress, isCurrent or createdAt.
        let r: Revision = serde_json::from_str(
            r#"{"id":"r1","number":3,"label":"","status":"failed","failure":{"step":"parse","message":"bad"},"partCount":null,"modelHash":null}"#,
        )
        .unwrap();
        assert_eq!(r.status, RevisionStatus::Failed);
        assert_eq!(r.failure.unwrap().message, "bad");
        assert!(!r.is_current && r.progress.is_none());
        let r: Revision = serde_json::from_str(r#"{"id":"r1","number":3,"status":"queued","progress":{"stage":"convert","pct":40,"at":"x"}}"#).unwrap();
        assert_eq!(r.status, RevisionStatus::Other);
        assert_eq!(r.progress.unwrap().pct, 40.0);
    }

    #[test]
    fn a_pin_impact_reads_whole_and_a_local_part_sends_its_id_as_text() {
        let i: PinImpact = serde_json::from_str(
            r#"{"from":3,"to":null,"ready":true,"total":2,"stay":1,"move":0,"orphaned":1,"pins":[
            {"comment_id":"c1","number":1,"part":"7","reason":"carried","outcome":"stay","body":"Nice","author":"Ana"},
            {"comment_id":"c2","number":2,"part":null,"reason":"removed","outcome":"orphaned","body":"Gone","author":"Ben"}]}"#,
        )
        .unwrap();
        assert_eq!((i.from, i.to, i.stay, i.moves, i.orphaned), (Some(3), None, 1, 0, 1));
        assert_eq!(i.pins[0].part, Some(7));
        assert_eq!(i.pins[1].outcome, PinOutcome::Orphaned);
        use litor_model::{Orientation, PartId, PartInstance, PartInstanceId, Pos, StepId};
        let inst = PartInstance::on_grid(PartInstanceId(7), PartId(0), 4, Pos::new(20, -24, 10), Orientation::IDENTITY, StepId::FIRST);
        let local = LocalPart::of(&inst, "3001");
        assert_eq!((local.id, local.color), (7, 4));
        assert_eq!(&local.transform[12..16], &[8.0, -9.6, 4.0, 1.0], "the translation in mm, as parts.json has it");
        let p = LocalPart { id: u64::MAX, part: "3001".into(), color: 4, transform: [0.0; 16] };
        assert!(serde_json::to_string(&p).unwrap().starts_with(r#"{"id":"18446744073709551615","part":"3001","color":4,"transform":[0.0,"#));
    }

    #[test]
    fn a_feedback_patch_sends_the_part_as_text() {
        let p = FeedbackPatch { part_id: Some(u64::MAX), ..FeedbackPatch::default() };
        assert_eq!(serde_json::to_string(&p).unwrap(), r#"{"partId":"18446744073709551615"}"#);
        let p = FeedbackPatch { part_id: Some(7), local_point: Some([1.5, 0.0, -2.0]), local_normal: Some([0.0, 1.0, 0.0]), ..FeedbackPatch::default() };
        assert_eq!(serde_json::to_string(&p).unwrap(), r#"{"partId":"7","localPoint":[1.5,0.0,-2.0],"localNormal":[0.0,1.0,0.0]}"#);
        let p = FeedbackPatch { status: Some(FeedbackStatus::Resolved), ..FeedbackPatch::default() };
        assert_eq!(serde_json::to_string(&p).unwrap(), r#"{"status":"resolved"}"#);
    }
}
