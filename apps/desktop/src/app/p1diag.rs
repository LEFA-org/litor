//! The Diagnostics window: frame-time spread, what the slow parts of the
//! app cost, what is on the GPU, and a report to copy — the app side of
//! `crate::diagnostics`.

use crate::i18n::{t, tf};
use crate::ui::kit::{self, Tip};
use egui::RichText;

use super::LitorApp;
use crate::diagnostics::{self, Report, bytes};
use crate::theme;

impl LitorApp {
    /// Everything the window shows, as a report.
    pub(super) fn diagnostics_report(&self) -> Report {
        let mut r = Report::default();
        let rows = r.section("Frame");
        match self.diag.frames.summary() {
            Some(s) => {
                rows.push(("frames kept".into(), s.frames.to_string()));
                rows.push(("mean".into(), format!("{:.1} ms ({:.0} fps)", s.mean, 1000.0 / s.mean.max(0.1))));
                rows.push(("p50 / p95 / p99".into(), format!("{:.1} / {:.1} / {:.1} ms", s.p50, s.p95, s.p99)));
                rows.push(("worst".into(), format!("{:.1} ms", s.worst)));
                rows.push((format!("over {:.0} ms", diagnostics::HITCH_MS), s.hitches.to_string()));
            }
            None => rows.push(("frames kept".into(), "none yet".into())),
        }
        rows.push(("render scale".into(), format!("{:.0}%", self.frame_clock.scale * 100.0)));

        let stats = self.renderer.stats();
        let rows = r.section("Renderer");
        rows.push(("draw calls".into(), stats.draw_calls.to_string()));
        rows.push(("triangles".into(), super::thousands(stats.triangles as u64)));
        rows.push(("instances drawn".into(), super::thousands(stats.instances as u64)));
        rows.push(("instances culled".into(), super::thousands(stats.culled as u64)));
        rows.push(("level of detail".into(), self.renderer.lod().to_string()));

        let mem = self.renderer.memory();
        let rows = r.section("GPU memory");
        rows.push(("part meshes".into(), format!("{} ({} parts)", bytes(mem.geometry), mem.parts)));
        rows.push(("instance buffers".into(), bytes(mem.instances)));
        rows.push(("frames, shadow, environment".into(), bytes(mem.targets)));
        rows.push(("total".into(), bytes(mem.total())));

        let rows = r.section("Work");
        let timed = self.diag.timings.by_cost();
        if timed.is_empty() {
            rows.push(("nothing timed yet".into(), String::new()));
        }
        for (name, t) in timed {
            rows.push((
                name.to_owned(),
                format!("last {:.1} ms · mean {:.1} · worst {:.1} · {}×", t.last_ms, t.mean_ms(), t.worst_ms, t.runs),
            ));
        }

        let model = self.workspace.model();
        let parts: std::collections::HashSet<_> = model.iter().map(|i| i.part).collect();
        let colors: std::collections::HashSet<_> = model.iter().map(|i| i.color).collect();
        let rows = r.section("Model");
        rows.push(("parts".into(), super::thousands(model.len() as u64)));
        rows.push(("distinct parts / colours".into(), format!("{} / {}", parts.len(), colors.len())));
        rows.push(("steps / submodels".into(), format!("{} / {}", model.steps().len(), model.submodels().len())));
        rows.push(("rig bodies / joints".into(), format!("{} / {}", self.rig.segments.len(), self.rig.joints.len())));
        rows.push(("poses / shots".into(), format!("{} / {}", self.poses.poses.len(), self.shots.len())));
        rows.push(("stage instances".into(), self.stage.instances().len().to_string()));
        rows.push(("revision".into(), self.workspace.revision().to_string()));

        let rows = r.section("Library");
        rows.push((
            "parts".into(),
            if self.catalog.has_ldraw() {
                format!("LDraw, {} listed, {} loaded", super::thousands(self.catalog.len() as u64), self.catalog.resolved_count())
            } else {
                format!("procedural, {}", self.catalog.len())
            },
        ));
        rows.push(("thumbnails".into(), format!("{} cached, {} waiting", self.thumbnails.cached(), self.thumbnails.pending())));

        let rows = r.section("System");
        rows.push(("app".into(), format!("Litor {}", env!("CARGO_PKG_VERSION"))));
        rows.push(("os".into(), format!("{} {}", std::env::consts::OS, std::env::consts::ARCH)));
        rows.push(("gpu".into(), self.adapter.name.clone()));
        rows.push(("backend / driver".into(), format!("{:?} / {} {}", self.adapter.backend, self.adapter.driver, self.adapter.driver_info)));
        r
    }

    pub(super) fn diagnostics_window(&mut self, ctx: &egui::Context) {
        if !self.diag.open {
            return;
        }
        let report = self.diagnostics_report();
        let samples: Vec<f32> = self.diag.frames.samples().collect();
        let mut open = true;
        let mut copy = false;
        let mut save = false;
        let mut reset = false;
        let mut show_logs = false;
        let mut export_logs = false;
        // Esc closes it, as it does a menu.
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.diag.open = false;
            return;
        }
        // Opens over the right of the viewport, clear of the File menu and
        // the panels people reach for while reading it.
        let at = egui::pos2(ctx.content_rect().right() - 420.0 - 280.0, 90.0);
        let window = egui::Window::new(t("Diagnostics")).id(egui::Id::unique("litor.diagnostics"));
        window.open(&mut open).default_width(380.0).default_pos(at).show(ctx, |ui| {
            frame_graph(ui, &samples);
            egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                for (title, rows) in &report.sections {
                    ui.add_space(6.0);
                    ui.label(RichText::new(title.to_uppercase()).size(theme::text::LABEL).color(theme::ink_muted()));
                    for (k, v) in rows {
                        super::kv(ui, k, v);
                    }
                }
            });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                copy = kit::button(ui, t("Copy report")).tip(t("As text, to paste into an issue")).clicked();
                save = kit::button(ui, t("Save report…")).clicked();
                reset = kit::button(ui, t("Reset")).tip(t("Forget the frames and timings so far")).clicked();
            });
            ui.horizontal(|ui| {
                show_logs = kit::button(ui, t("Show logs"))
                    .tip(t("The app log and any crash logs, on this computer only"))
                    .clicked();
                export_logs = kit::button(ui, t("Export logs…"))
                    .tip(t("One text file, with folders and sign-in details taken out"))
                    .clicked();
            });
        });
        self.diag.open = open;
        if copy {
            ctx.copy_text(report.to_text());
            self.status = t("Diagnostics report copied.").into();
        }
        if save
            && let Some(path) = rfd::FileDialog::new().set_file_name("litor-diagnostics.txt").save_file()
        {
            self.status = match std::fs::write(&path, report.to_text()) {
                Ok(()) => tf("Diagnostics report saved to {path}", &[("path", &path.display())]),
                Err(e) => tf("Diagnostics report not saved — {e}", &[("e", &e)]),
            };
        }
        if reset {
            self.diag.frames.clear();
            self.diag.timings.clear();
        }
        if show_logs {
            self.show_logs();
        }
        if export_logs
            && let Some(path) = rfd::FileDialog::new().set_file_name("litor-logs.txt").save_file()
        {
            self.status = match crate::storage::write_atomic(&path, crate::logs::export_text().as_bytes()) {
                Ok(()) => tf("Logs exported to {path}", &[("path", &crate::storage::tilde(&path.to_string_lossy()))]),
                Err(e) => tf("Could not export the logs — {e}", &[("e", &super::reasons::io(&e))]),
            };
        }
        ctx.request_repaint_after(std::time::Duration::from_millis(250));
    }

    /// Open the logs folder in Finder or File Explorer.
    fn show_logs(&mut self) {
        let Some(dir) = crate::logs::dir() else {
            self.status = t("Could not find the logs folder.").into();
            return;
        };
        let _ = std::fs::create_dir_all(&dir);
        if let Err(e) = crate::reveal::open(&dir) {
            self.status = tf("Could not open the logs folder — {e}", &[("e", &super::reasons::io(&e))]);
        }
    }

    /// The notice after a session that crashed: open the log, or put it away.
    /// Either way it is not shown again for that crash.
    pub(super) fn crash_notice(&mut self, ctx: &egui::Context) {
        let Some(path) = self.crash_log.clone() else { return };
        match crate::ui::dialogs::crash_notice(ctx) {
            None => {}
            Some(crate::ui::dialogs::CrashAction::Open) => {
                crate::logs::mark_seen(&path);
                self.crash_log = None;
                if let Err(e) = crate::reveal::open(&path) {
                    self.status = tf("Could not open the crash log — {e}", &[("e", &super::reasons::io(&e))]);
                }
            }
            Some(crate::ui::dialogs::CrashAction::Dismiss) => {
                crate::logs::mark_seen(&path);
                self.crash_log = None;
            }
        }
    }
}

/// The last few seconds of frame times, with the 60 and 30 fps lines.
fn frame_graph(ui: &mut egui::Ui, samples: &[f32]) {
    let (rect, _) = ui.allocate_exact_size(egui::vec2(ui.available_width().max(200.0), 64.0), egui::Sense::hover());
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 2.0, theme::canvas());
    // Up to 50 ms on the scale; anything slower is pinned to the top.
    let top = diagnostics::HITCH_MS;
    let y = |ms: f32| rect.bottom() - (ms.min(top) / top) * rect.height();
    for (ms, label) in [(1000.0 / 60.0, "60"), (1000.0 / 30.0, "30")] {
        painter.hline(rect.x_range(), y(ms), egui::Stroke::new(1.0, theme::hairline_colour()));
        painter.text(
            egui::pos2(rect.right() - 2.0, y(ms) - 1.0),
            egui::Align2::RIGHT_BOTTOM,
            label,
            egui::FontId::monospace(9.0),
            theme::ink_muted(),
        );
    }
    if samples.len() < 2 {
        return;
    }
    let dx = rect.width() / (diagnostics::FRAMES - 1) as f32;
    let start = rect.right() - dx * (samples.len() - 1) as f32;
    let points: Vec<egui::Pos2> = samples.iter().enumerate().map(|(i, ms)| egui::pos2(start + dx * i as f32, y(*ms))).collect();
    painter.add(egui::Shape::line(points, egui::Stroke::new(1.0, theme::accent())));
}
