//! `Editor/Sources/EditorCore/Application/Plugins/Commands.swift`.
//!
//! Calling a plugin entry point: one capability call with the entry point's
//! input, returning whatever the package answered.

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Arc;

use diffuse_plugin::contract::plugin_json::PluginJSON;
use diffuse_plugin::contribution::workbench::command::PluginCommandResult;
use diffuse_plugin::contribution::workbench::document::DocumentViewContribution;
use diffuse_plugin::contribution::workbench::view::{PluginViewResult, UIEffect};
use diffuse_plugin::host::plugin_host_rpc::PluginPreparedCapabilityResult;

use crate::application::editor_application::EditorApplication;
use crate::application::plugins::ui_queue::UIEnqueue;

use super::editor_integration::PluginEffectSource;
use crate::contributions::runtime_access::PluginRuntimeAccess;
use crate::contributions::workbench::contributed::{
    ContributedPanel, WorkbenchCatalog, WorkbenchView,
};
use crate::contributions::workbench::placements::ContributedDocumentView;
use crate::contributions::workbench::surfaces::WorkbenchSession;
use crate::contributions::workbench::view_session::{PluginContentSource, PluginViewSession};
use crate::projects::editor_scratch_workspace::{
    EditorScratchWorkspace, application_support_directory,
};
use crate::state::editor_state::EditorConsoleSeverity;

/// Failures of a plugin command or view.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PluginCommandError {
    #[error("The plugin that provides this is no longer enabled.")]
    Unavailable,
    #[error("The document is too large for plugin views.")]
    DocumentTooLarge,
}

/// Failures of an entry-point call.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum PluginEntryPointError {
    #[error("{0}")]
    Runtime(String),
    #[error("The plugin returned a result this command cannot use.")]
    InvalidCommandResult,
}

impl EditorApplication {
    /// Calls `entry_point` on `plugin_id` after activating it for `event`, with
    /// the input encoded as a JSON object of the declared record fields.
    pub fn read_entry_point(
        &self,
        plugin_id: &str,
        entry_point: &str,
        event: &str,
        input: &BTreeMap<String, String>,
    ) -> Result<Vec<u8>, PluginEntryPointError> {
        Self::read_plugin_entry_point(
            &self.plugin_session.runtime,
            plugin_id,
            entry_point,
            event,
            input,
        )
    }

    pub(crate) fn read_plugin_entry_point(
        runtime: &PluginRuntimeAccess,
        plugin_id: &str,
        entry_point: &str,
        event: &str,
        input: &BTreeMap<String, String>,
    ) -> Result<Vec<u8>, PluginEntryPointError> {
        let (binding, client) = runtime
            .resolve(plugin_id, event)
            .map_err(|error| PluginEntryPointError::Runtime(error.to_string()))?;
        let data = serde_json::to_vec(input)
            .map_err(|error| PluginEntryPointError::Runtime(error.to_string()))?;
        let capability_id = format!("{plugin_id}.{entry_point}");
        let result = client
            .prepare_capability(&binding, &capability_id, &data, None)
            .map_err(|error| PluginEntryPointError::Runtime(error.to_string()))?;
        match result {
            PluginPreparedCapabilityResult::Read(payload) => Ok(payload),
            PluginPreparedCapabilityResult::HostCalls(_) => {
                Err(PluginEntryPointError::InvalidCommandResult)
            }
        }
    }
}

impl EditorApplication {
    /// Captured inside the window's presentation boundary, then used by plugin
    /// pipes and timers.
    pub fn set_plugin_work_scheduler(&self, enqueue: Option<UIEnqueue>) {
        self.plugin_session
            .editor
            .workbench
            .ui_queue
            .install(enqueue);
    }

    /// Commands, panels and views of the enabled packages.
    pub fn workbench_catalog(&self) -> WorkbenchCatalog {
        self.plugin_session.editor.workbench.catalog()
    }

    /// The observable source of [`EditorApplication::workbench_catalog`].
    pub fn workbench(&self) -> &Arc<WorkbenchSession> {
        &self.plugin_session.editor.workbench
    }

    /// The panel that holds the agent conversation, while a package declares
    /// that view *and* contributes an agent to hold it. Either half may come
    /// from any package; neither is a flag for one particular plugin.
    pub fn agent_panel_id(&self) -> Option<String> {
        if !self.is_agent_enabled() {
            return None;
        }
        self.workbench_catalog()
            .panel_for_view(&WorkbenchView::agent())
            .map(|panel| panel.id.clone())
    }

    /// Called whenever a package adds or removes a command or panel.
    pub fn set_workbench_change_handler(&self, handler: Option<Arc<dyn Fn() + Send + Sync>>) {
        self.plugin_session.editor.workbench.set_on_change(handler);
    }

    /// Shows a plugin's messages and failures; the shell installs it once.
    pub fn set_plugin_notification_handler(
        &self,
        handler: Option<Arc<dyn Fn(&str, bool) + Send + Sync>>,
    ) {
        self.plugin_session.editor.workbench.set_notify(handler);
    }

    /// Read-only workspace context shared by every plugin view in this window.
    pub fn set_plugin_workspace_catalog(&self, projects: BTreeMap<String, String>) {
        *self
            .plugin_session
            .editor
            .workspace_catalog
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = projects;
    }
}

impl EditorApplication {
    pub(super) fn observe_plugin_view_content(&self) {
        let current = self.plugin_session.editor.content.clone();
        *current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = self.store.content();
        self.store.subscribe(std::rc::Rc::new(move |store| {
            *current
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = store.content();
        }));
    }

    /// Invokes a contributed command and delivers its effects on the editor thread.
    pub fn run_plugin_command(
        &self,
        plugin_id: &str,
        name: &str,
        arguments: Option<PluginJSON>,
    ) -> Result<(), PluginCommandError> {
        let editor = &self.plugin_session.editor;
        let catalog = editor.workbench.catalog();
        let command = catalog
            .command(plugin_id, name)
            .cloned()
            .ok_or(PluginCommandError::Unavailable)?;
        let panels = catalog.panel_ids(plugin_id);
        let runtime = Arc::downgrade(&self.plugin_session.runtime);
        let workbench = Arc::downgrade(&editor.workbench);
        let queue = editor.effects.clone();
        let wake = self.background_display_waker();
        std::thread::spawn(move || {
            let (Some(runtime), Some(workbench)) = (runtime.upgrade(), workbench.upgrade()) else {
                return;
            };
            if workbench
                .catalog()
                .command(&command.plugin_id, &command.name)
                != Some(&command)
            {
                return;
            }
            let result = (|| -> Result<_, Box<dyn std::error::Error>> {
                let input = BTreeMap::from([
                    ("command".into(), command.name.clone()),
                    (
                        "arguments".into(),
                        arguments
                            .as_ref()
                            .map(serde_json::to_string)
                            .transpose()?
                            .unwrap_or_else(|| "{}".into()),
                    ),
                ]);
                let event = format!("onCommand:{}", command.name);
                let payload = Self::read_plugin_entry_point(
                    &runtime,
                    &command.plugin_id,
                    &command.entry_point,
                    &event,
                    &input,
                )?;
                Ok(PluginCommandResult::from_json(&payload, &panels)?.effects)
            })();
            let effects = result.unwrap_or_else(|error| vec![UIEffect::Error(error.to_string())]);
            queue
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner)
                .push((PluginEffectSource::Command(command), effects));
            wake();
        });
        Ok(())
    }

    pub fn panel_view_session(&self, panel: &ContributedPanel) -> Arc<PluginViewSession> {
        let editor = &self.plugin_session.editor;
        let workspace = if EditorScratchWorkspace::is_scratch(Path::new(&self.project_directory)) {
            String::new()
        } else {
            self.project_directory.clone()
        };
        let storage = application_support_directory()
            .join("Diffuse")
            .join("Plugins")
            .join(&panel.plugin_id)
            .to_string_lossy()
            .into_owned();
        let current = editor.content.clone();
        let projects = editor.workspace_catalog.clone();
        self.contributed_view_session(
            PluginContentSource::Panel(panel.clone()),
            panel.entry_point.clone(),
            panel.id.clone(),
            move || {
                let content = current
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .raw_value();
                let projects = projects
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .iter()
                    .map(|(directory, name)| {
                        PluginJSON::Object(BTreeMap::from([
                            ("directory".into(), PluginJSON::String(directory.clone())),
                            ("name".into(), PluginJSON::String(name.clone())),
                        ]))
                    })
                    .collect();
                Ok(PluginJSON::Object(BTreeMap::from([
                    ("content".into(), PluginJSON::String(content.to_owned())),
                    ("workspace".into(), PluginJSON::String(workspace.clone())),
                    ("storage".into(), PluginJSON::String(storage.clone())),
                    ("projects".into(), PluginJSON::Array(projects)),
                ])))
            },
        )
    }

    pub fn document_view_session(
        &self,
        view: &ContributedDocumentView,
        path: &str,
    ) -> Arc<PluginViewSession> {
        let documents = Arc::downgrade(&self.workstation.documents);
        let scripts = Arc::downgrade(&self.workstation.scripts);
        let script_id = self.workstation.script_id_for_document(path);
        let path = path.to_owned();
        self.contributed_view_session(
            PluginContentSource::Document(view.clone(), path.clone()),
            Some(view.entry_point.clone()),
            view.id.clone(),
            move || {
                let documents = documents.upgrade().ok_or(PluginCommandError::Unavailable)?;
                let document = documents
                    .documents()
                    .into_iter()
                    .find(|document| document.path == path)
                    .ok_or(PluginCommandError::Unavailable)?;
                let text = script_id
                    .as_ref()
                    .and_then(|id| {
                        scripts
                            .upgrade()?
                            .snapshot()
                            .documents
                            .into_iter()
                            .find(|script| script.file.identifier == *id)
                            .map(|script| script.source.string_value())
                    })
                    .unwrap_or(document.text);
                if text.len() > DocumentViewContribution::MAXIMUM_TEXT_BYTES {
                    return Err(PluginCommandError::DocumentTooLarge);
                }
                Ok(PluginJSON::Object(BTreeMap::from([
                    ("path".into(), PluginJSON::String(path.clone())),
                    ("text".into(), PluginJSON::String(text)),
                ])))
            },
        )
    }

    fn contributed_view_session(
        &self,
        source: PluginContentSource,
        entry_point: Option<String>,
        view_id: String,
        context: impl Fn() -> Result<PluginJSON, PluginCommandError> + Send + Sync + 'static,
    ) -> Arc<PluginViewSession> {
        let editor = &self.plugin_session.editor;
        let workbench = Arc::downgrade(&editor.workbench);
        let runtime = Arc::downgrade(&self.plugin_session.runtime);
        let effects = editor.effects.clone();
        let wake = self.background_display_waker();
        let invoke_source = source.clone();
        let effect_source = source.clone();
        editor.workbench.session(
            source,
            Arc::new(move |state, event| {
                let workbench = workbench.upgrade().ok_or(PluginCommandError::Unavailable)?;
                let runtime = runtime.upgrade().ok_or(PluginCommandError::Unavailable)?;
                let entry_point = entry_point
                    .as_deref()
                    .ok_or(PluginCommandError::Unavailable)?;
                if !invoke_source.is_current(&workbench.catalog()) {
                    return Err(PluginCommandError::Unavailable.into());
                }
                let context = serde_json::to_string(&context()?)?;
                if context.len() > 65_536 {
                    return Err(PluginCommandError::DocumentTooLarge.into());
                }
                let input = BTreeMap::from([
                    ("view".to_owned(), view_id.clone()),
                    (
                        "state".to_owned(),
                        state
                            .map(serde_json::to_string)
                            .transpose()?
                            .unwrap_or_default(),
                    ),
                    (
                        "event".to_owned(),
                        event
                            .map(serde_json::to_string)
                            .transpose()?
                            .unwrap_or_default(),
                    ),
                    ("context".to_owned(), context),
                ]);
                let plugin_id = invoke_source.plugin_id();
                let payload = Self::read_plugin_entry_point(
                    &runtime,
                    plugin_id,
                    entry_point,
                    &format!("onView:{view_id}"),
                    &input,
                )?;
                Ok(PluginViewResult::from_json(
                    &payload,
                    &workbench.catalog().panel_ids(plugin_id),
                )?)
            }),
            Arc::new(move |result| {
                if result.is_empty() {
                    return;
                }
                effects
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .push((PluginEffectSource::View(effect_source.clone()), result));
                wake();
            }),
        )
    }

    pub(super) fn apply_pending_plugin_effects(&self) {
        let editor = &self.plugin_session.editor;
        let pending = std::mem::take(
            &mut *editor
                .effects
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner),
        );
        for (source, effects) in pending {
            if !source.is_current(&editor.workbench.catalog()) {
                continue;
            }
            for effect in effects {
                let is_error = matches!(effect, UIEffect::Error(_));
                match effect {
                    UIEffect::Panel(id) => self.show_panel(&id),
                    UIEffect::Open(path) => self.open_document(&path),
                    UIEffect::Message(text) | UIEffect::Error(text) => {
                        if !editor.workbench.notify(&text, is_error) {
                            let severity = if is_error {
                                EditorConsoleSeverity::Error
                            } else {
                                EditorConsoleSeverity::Info
                            };
                            self.log_console(&text, severity, None, None, None);
                        }
                    }
                }
            }
            if let PluginEffectSource::Command(command) = source {
                editor.workbench.render_views(&command.plugin_id);
            }
        }
    }
}
