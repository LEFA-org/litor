//! Share, Sync and Publish: owned by the share agent.
//!
//! Each method is what one `LefaAction` asks for; `LitorApp::lefa_dispatch`
//! (`mod.rs`) calls it. The bodies are empty until the share work fills
//! them in. Start each with `if !self.lefa_require_connection() { return; }`
//! where the account is needed, run calls through `self.lefa.jobs()`, and
//! report progress through `self.lefa.activity` (see `mod.rs`).

use litor_lefa::Project;

use crate::app::LitorApp;

impl LitorApp {
    /// `LefaAction::Link`: link the open document to a project, a new one
    /// or `project` when one was picked already (Home's Attach local model).
    pub(crate) fn lefa_link(&mut self, project: Option<Project>) {
        // owned by the share agent
        let _ = project;
    }

    /// `LefaAction::Sync`: upload the document as a private revision.
    pub(crate) fn lefa_sync(&mut self) {
        // owned by the share agent
    }

    /// `LefaAction::Publish`: make a revision the one others see.
    pub(crate) fn lefa_publish(&mut self) {
        // owned by the share agent
    }

    /// `LefaAction::ViewOnLefa`: the linked project's page in the browser.
    pub(crate) fn lefa_view_on_lefa(&mut self) {
        // owned by the share agent
    }

    /// `LefaAction::CopyLink`: the linked project's address, copied.
    pub(crate) fn lefa_copy_link(&mut self) {
        // owned by the share agent
    }

    /// `LefaAction::ProjectSettings`: the link's own settings.
    pub(crate) fn lefa_project_settings(&mut self) {
        // owned by the share agent
    }
}
