//! Feedback and the exports to LEFA: owned by the feedback agent.
//!
//! Each method is what one `LefaAction` asks for; `LitorApp::lefa_dispatch`
//! (`mod.rs`) calls it. The bodies are empty until the feedback work fills
//! them in. Start each with `if !self.lefa_require_connection() { return; }`
//! where the account is needed, and run calls through `self.lefa.jobs()`.

use crate::app::LitorApp;

impl LitorApp {
    /// `LefaAction::OpenFeedback`: the feedback dock.
    pub(crate) fn lefa_open_feedback(&mut self) {
        // owned by the feedback agent
    }

    /// `LefaAction::ExportPhotos`: photos to the project.
    pub(crate) fn lefa_export_photos(&mut self) {
        // owned by the feedback agent
    }

    /// `LefaAction::ExportManual`: the instructions PDF to the project.
    pub(crate) fn lefa_export_manual(&mut self) {
        // owned by the feedback agent
    }

    /// `LefaAction::GetParts`: a Wanted list from the parts, on LEFA.
    pub(crate) fn lefa_get_parts(&mut self) {
        // owned by the feedback agent
    }
}
