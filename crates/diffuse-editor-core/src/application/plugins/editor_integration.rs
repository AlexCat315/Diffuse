//! `Editor/Sources/EditorCore/Application/Plugins/EditorIntegration.swift`.
//!
//! Editor-facing state belongs to one plugin session, independently of its
//! process transport.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use diffuse_plugin::contribution::workbench::view::UIEffect;

use super::installations::PluginInstallations;
use super::service_jobs::PluginServiceJobs;
use crate::application::editor_application::EditorApplication;
use crate::contributions::workbench::contributed::{ContributedCommand, WorkbenchCatalog};
use crate::contributions::workbench::surfaces::WorkbenchSession;
use crate::contributions::workbench::view_session::PluginContentSource;
use crate::state::workspace::content::EditorContent;

pub type WorkspaceResolver = Rc<dyn Fn(&str) -> Result<Rc<EditorApplication>, String>>;
pub type PeerProvider = Rc<dyn Fn() -> Vec<Rc<EditorApplication>>>;

pub(super) enum PluginEffectSource {
    View(PluginContentSource),
    Command(ContributedCommand),
}

impl PluginEffectSource {
    pub fn is_current(&self, catalog: &WorkbenchCatalog) -> bool {
        match self {
            Self::View(source) => source.is_current(catalog),
            Self::Command(command) => {
                catalog.command(&command.plugin_id, &command.name) == Some(command)
            }
        }
    }
}

pub struct PluginEditorIntegration {
    pub workbench: Arc<WorkbenchSession>,
    pub jobs: Arc<PluginServiceJobs>,
    pub workspace_catalog: Arc<Mutex<BTreeMap<String, String>>>,
    pub content: Arc<Mutex<EditorContent>>,
    pub(super) effects: Arc<Mutex<Vec<(PluginEffectSource, Vec<UIEffect>)>>>,
    pub workspace_resolver: RefCell<Option<WorkspaceResolver>>,
    pub peers: RefCell<Option<PeerProvider>>,
    pub installations: RefCell<Option<PluginInstallations>>,
}

impl Default for PluginEditorIntegration {
    fn default() -> Self {
        Self::new()
    }
}

impl PluginEditorIntegration {
    pub fn new() -> Self {
        PluginEditorIntegration {
            workbench: Arc::new(WorkbenchSession::new()),
            jobs: Arc::new(PluginServiceJobs::new()),
            workspace_catalog: Arc::default(),
            content: Arc::new(Mutex::new(EditorContent::Scene)),
            effects: Arc::default(),
            workspace_resolver: RefCell::new(None),
            peers: RefCell::new(None),
            installations: RefCell::new(None),
        }
    }

    /// Stops queued service jobs and the contribution workbench.
    pub fn stop(&self) {
        self.jobs.cancel_all();
        self.workbench.stop();
    }
}
