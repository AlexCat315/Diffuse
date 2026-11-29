//! Observes the Rust script workspace for the document surfaces.

use std::sync::Arc;

use cove_ui_compose::State;
use diffuse_editor_core::scripting::assets::script_workspace_model::{
    ScriptWorkspaceModel, ScriptWorkspaceSnapshot,
};

pub struct ObservedScriptWorkspace {
    workspace: Arc<ScriptWorkspaceModel>,
    revision: State<u64>,
    token: u64,
}

impl ObservedScriptWorkspace {
    pub fn new(workspace: Arc<ScriptWorkspaceModel>) -> Self {
        let revision = State::new(0_u64);
        let token = workspace.register_observer(Arc::new({
            let revision = revision.clone();
            move || revision.update(|value| *value = value.wrapping_add(1))
        }));
        Self {
            workspace,
            revision,
            token,
        }
    }

    pub fn snapshot(&self) -> ScriptWorkspaceSnapshot {
        self.revision.binding().get();
        self.workspace.snapshot()
    }
}

impl Drop for ObservedScriptWorkspace {
    fn drop(&mut self) {
        self.workspace.unregister_observer(self.token);
    }
}
