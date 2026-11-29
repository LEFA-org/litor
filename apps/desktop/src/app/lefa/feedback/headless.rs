//! For headless screenshots only (`examples/screens.rs`): canned feedback
//! on the open sample, and the export dialogs opened as their buttons open
//! them. Nothing goes on the network; nothing in the app calls these.

use litor_lefa::Feedback as Row;
use litor_model::PartInstanceId;

use super::pins;
use crate::app::LitorApp;
use crate::app::command::Command;

/// Seconds since the epoch as LEFA writes a time.
fn iso(secs: u64) -> String {
    let (y, m, d) = crate::ui::home::civil(secs / 86_400);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}.000Z", (secs % 86_400) / 3_600, (secs % 3_600) / 60, secs % 60)
}

/// One canned thread: number, author, how long ago (minutes), status, where
/// in the model (a fraction of the way through its parts; `None` for a part
/// that is not in it), replies, carried by LEFA, the words.
type Canned = (u32, &'static str, u64, &'static str, Option<f32>, usize, bool, &'static str);

const THREADS: &[Canned] = &[
    (15, "@lionheart", 20, "open", Some(0.93), 0, false, "Love the jaw hinges. Which plates hold the teeth?"),
    (14, "@castlefan", 60, "open", Some(0.985), 0, false, "Could the crest tilt back a little more?"),
    (9, "@spacebuilder", 3 * 1440, "needs_review", None, 0, false, "This tile looks a bit loose on the foot."),
    (12, "@brickbuilder", 120, "open", Some(0.55), 1, false, "The chest bracket looks loose — would a second clip hold it better?"),
    (11, "@lumen", 300, "open", Some(0.82), 2, false, "Nice colour blocking on the left leg."),
    (10, "@gearhead", 1440, "open", Some(0.66), 1, false, "Is the sword arm meant to swing?"),
    (8, "@pixelpaws", 2 * 1440, "open", Some(0.2), 0, false, "The feet could use a wider base."),
    (6, "@mossy", 4 * 1440, "open", Some(0.4), 0, true, "Love the green lion on the arm."),
    (5, "@lionheart", 5 * 1440, "resolved", Some(0.3), 1, false, "The shield arm sags a little when it stands."),
    (3, "@castlefan", 6 * 1440, "resolved", Some(0.75), 0, false, "Missing a tile on the shoulder?"),
    (2, "@lumen", 7 * 1440, "resolved", Some(0.1), 0, false, "Great stance."),
];

#[doc(hidden)]
impl LitorApp {
    /// The linked sample's feedback, as LEFA would send it, and the drawer
    /// open on it. Call after linking (`headless_lefa_link`).
    pub fn headless_feedback(&mut self) {
        let Some(project) = self.feedback_project() else { return };
        let now = crate::app::lefa::now();
        let model = self.workspace.model();
        let parts: Vec<_> = model.iter().collect();
        let mut rows = Vec::new();
        for &(number, author, ago, status, at, replies, carried, body) in THREADS {
            let picked = at.and_then(|f| parts.get(((parts.len() as f32 * f) as usize).min(parts.len().saturating_sub(1))));
            let (part, local, target) = match picked {
                Some(p) => {
                    let h = self.catalog.size(p.part).h as f32 * litor_model::LDU_PER_PLATE * pins::MM_PER_LDU;
                    let local = [0.0, h, 0.0];
                    let world = pins::world_point(&p.transform(), local) * pins::MM_PER_LDU;
                    (Some(p.id.0.to_string()), local, world.to_array())
                }
                // A part this model no longer has.
                None => (Some("987654321".to_owned()), [0.0, 4.0, 0.0], [0.0, 40.0, 0.0]),
            };
            let position = [target[0] + 110.0, target[1] + 70.0, target[2] + 240.0];
            let at = now.saturating_sub(ago * 60);
            let replies: Vec<serde_json::Value> = (0..replies)
                .map(|i| {
                    let (who, text) = if i == 0 { ("creator", "I'll rework it in the next revision.") } else { ("@lionheart", "Agreed, it reads well from the front.") };
                    serde_json::json!({ "author": who, "body": text, "created_at": iso(at + 1800 * (i as u64 + 1)) })
                })
                .collect();
            let row: Row = serde_json::from_value(serde_json::json!({
                "number": number, "status": status, "part": part, "other_part": null, "anchor_kind": "part",
                "local_point": local, "local_normal": [0, 1, 0],
                "camera": { "position": position, "target": target, "fov": 40 },
                "pose": null,
                "rebase": if carried { serde_json::json!({ "fromRevisionId": "r3", "reason": "carried" }) } else if status == "needs_review" { serde_json::json!({ "fromRevisionId": "r3", "reason": "removed" }) } else { serde_json::Value::Null },
                "revision": if ago > 2 * 1440 { 3 } else { 4 }, "model_hash": null, "comment_id": format!("c{number}"),
                "body": body, "created_at": iso(at), "author": author, "target_kind": "project", "target_id": project,
                "replies": replies
            }))
            .expect("a canned row");
            rows.push(row);
        }
        let server = self.lefa.server_url().to_owned();
        let fb = &mut self.lefa_feedback;
        fb.canned = true;
        fb.project = Some(project.clone());
        fb.loaded_at = Some(now.saturating_sub(120));
        for row in &rows {
            if row.number != 15 && row.number != 14 {
                fb.seen.mark_read(&server, &project, &row.comment_id, row.replies.len());
            }
        }
        fb.rows = rows;
        fb.open = true;
    }

    /// Open thread `number`, as a click on its row does.
    pub fn headless_feedback_select(&mut self, number: u32) {
        let Some(id) = self.lefa_feedback.rows.iter().find(|r| r.number == number).map(|r| r.comment_id.clone()) else { return };
        let server = self.lefa.server_url().to_owned();
        if let Some(part) = self.lefa_feedback.row(&id).and_then(|r| r.part)
            && self.workspace.model().get(PartInstanceId(part)).is_some()
        {
            self.selection.set_one(Some(PartInstanceId(part)));
        }
        self.lefa_feedback.select(&id, &server);
    }

    /// Show in viewport, for the open thread.
    pub fn headless_feedback_show(&mut self) {
        if let Some(id) = self.lefa_feedback.selected.clone() {
            // The sample is framed as it loads, over the next frames; the
            // comment's camera is the one wanted here.
            self.reframe = None;
            self.feedback_show(&id);
        }
    }

    /// The drawer, as the rail's Feedback button opens it.
    pub fn headless_feedback_open(&mut self) {
        self.lefa_feedback.canned = true;
        self.lefa_open_feedback();
    }

    /// The new-feedback toast, as a check that found two would show it.
    pub fn headless_feedback_toast(&mut self) {
        let name = self.feedback_name(self.feedback_project().as_deref());
        self.lefa_feedback.open = false;
        self.lefa_feedback.toast = Some(crate::i18n::plural(2, "{n} new comment on {name}", "{n} new comments on {name}").replace("{name}", &name));
    }

    /// Mark a canned project published, as LEFA would list it.
    pub fn headless_lefa_published(&mut self, project: &str) {
        if let Some(all) = &mut self.lefa.remote.projects
            && let Some(p) = all.iter_mut().find(|p| p.id == project)
        {
            p.status = litor_lefa::ProjectStatus::Published;
        }
    }

    /// PHOTO with a shot kept for each name, the camera turned between them,
    /// then Add to LEFA with the first `ticked` of them ticked.
    pub fn headless_export_photos(&mut self, names: &[&str], ticked: usize) {
        let start = self.camera;
        for (i, name) in names.iter().enumerate() {
            self.camera.yaw = start.yaw + i as f32 * 0.55;
            self.camera.pitch = (start.pitch + (i % 3) as f32 * 0.12).min(1.2);
            self.run(Command::CreateShot);
            if let Some(shot) = self.shots.last_mut() {
                shot.name = (*name).to_owned();
            }
        }
        self.camera = start;
        self.lefa_export_photos();
        if let Some(photos) = &mut self.lefa_feedback.exports.photos {
            photos.selected = (0..self.shots.len()).map(|i| i < ticked).collect();
        }
    }

    /// INSTRUCTIONS: the export's Done put away, then Add to LEFA with the
    /// PDF it wrote.
    pub fn headless_export_manual(&mut self) {
        self.manual_export_close();
        self.lefa_export_manual();
    }

    /// Get parts on LEFA, as the parts menu opens it.
    pub fn headless_get_parts(&mut self) {
        self.lefa_get_parts();
    }
}
