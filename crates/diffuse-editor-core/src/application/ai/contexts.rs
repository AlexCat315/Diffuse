//! The package context the active agent lists, read just before a request.

use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use diffuse_ai::session::session_workflow_scope::SessionContextSection;
use diffuse_plugin::contract::plugin_package::ValidatedPluginPackage;
use diffuse_plugin::contribution::ai::context::{
    AIContextContribution, AIContextContributionPoint,
};

use crate::ai::chat::editor_agent_task_service::EditorAgentTaskTarget;
use crate::application::editor_application::EditorApplication;
use crate::application::plugins::commands::PluginEntryPointError;
use crate::contributions::host::{StepError, StepPlugin, StepPlugins, StepProvider};
use crate::contributions::runtime_access::PluginRuntimeAccess;
use crate::contributions::steps::StepOutcome;
use crate::state::editor_state::EditorConsoleSeverity;

pub(crate) struct AgentContextReader {
    packages: Vec<ValidatedPluginPackage>,
    allowed: BTreeSet<String>,
    project: PathBuf,
    runtime: Arc<PluginRuntimeAccess>,
    content: &'static str,
    selection: String,
}

#[derive(Default)]
pub(crate) struct AgentContextRead {
    pub(crate) sections: Vec<SessionContextSection>,
    pub(crate) warnings: Vec<(String, String)>,
}

impl EditorApplication {
    /// The package context the active agent lists, read just before a request.
    /// A source that fails is left out and reported; the request still goes on.
    pub fn agent_context_sections(
        &self,
        target: &EditorAgentTaskTarget,
    ) -> Vec<SessionContextSection> {
        let read = self.agent_context_reader(target).read(None);
        self.report_agent_context_warnings(read.warnings);
        read.sections
    }

    pub(crate) fn agent_context_reader(
        &self,
        target: &EditorAgentTaskTarget,
    ) -> AgentContextReader {
        let allowed = self
            .agent_catalog()
            .agent(&self.store.ai_settings().agent_id)
            .map(|agent| agent.package_contexts())
            .unwrap_or_default();
        let packages = if allowed.is_empty() {
            Vec::new()
        } else {
            self.plugin_session
                .contributions
                .contexts
                .snapshot()
                .values
                .into_iter()
                .map(|value| value.value)
                .collect()
        };
        let selection = serde_json::to_string(
            &target
                .selected_entity_ids
                .iter()
                .map(|id| format!("scene:{id}"))
                .collect::<Vec<_>>(),
        )
        .unwrap_or_else(|_| "[]".to_owned());
        AgentContextReader {
            packages,
            allowed,
            project: PathBuf::from(&self.project_directory),
            runtime: self.plugin_session.runtime.clone(),
            content: target.content.raw_value(),
            selection,
        }
    }

    pub(crate) fn report_agent_context_warnings(&self, warnings: Vec<(String, String)>) {
        for (title, detail) in warnings {
            self.log_console(
                &format!("{title} context was left out"),
                EditorConsoleSeverity::Warning,
                Some(detail),
                None,
                None,
            );
        }
    }
}

impl AgentContextReader {
    pub(crate) fn read(&self, cancel: Option<&AtomicBool>) -> AgentContextRead {
        let mut read = AgentContextRead::default();
        for package in &self.packages {
            for context in package
                .manifest
                .contributes
                .decode_lossy::<AIContextContributionPoint>()
            {
                if cancel.is_some_and(|cancel| cancel.load(Ordering::Acquire)) {
                    return read;
                }
                if !self.allowed.contains(&context.id) {
                    continue;
                }
                match self.context_text(&context, package, cancel) {
                    Ok(text) if !text.is_empty() => read.sections.push(SessionContextSection::new(
                        &context.title,
                        EditorApplication::prefix(&text, context.byte_limit() as usize),
                    )),
                    Ok(_)
                    | Err(ContextFailure::Step(StepError::ToolMissing(_) | StepError::Cancelled)) =>
                        {}
                    Err(error) => read.warnings.push((context.title, error.to_string())),
                }
            }
        }
        read
    }

    /// A plain entry point is called once; one with a process permission is
    /// driven through the step protocol, so the editor runs its commands.
    fn context_text(
        &self,
        context: &AIContextContribution,
        package: &ValidatedPluginPackage,
        cancel: Option<&AtomicBool>,
    ) -> Result<String, ContextFailure> {
        let Some(process) = package
            .manifest
            .host
            .processes
            .iter()
            .find(|process| process.entry_points.contains(&context.entry_point))
            .cloned()
        else {
            let input = BTreeMap::from([
                ("content".to_owned(), self.content.to_owned()),
                ("selection".to_owned(), self.selection.clone()),
            ]);
            let payload = EditorApplication::read_plugin_entry_point(
                &self.runtime,
                &package.manifest.id,
                &context.entry_point,
                "onAIChat",
                &input,
            )
            .map_err(ContextFailure::EntryPoint)?;
            return serde_json::from_slice::<String>(&payload)
                .map_err(|error| ContextFailure::Decode(error.to_string()));
        };
        let provider = StepProvider {
            plugin_id: package.manifest.id.clone(),
            title: context.title.clone(),
            package: package.root_url.clone(),
            entry_point: context.entry_point.clone(),
            activation_event: "onAIChat".to_owned(),
            process,
        };
        let plugin = StepPlugins::new(self.runtime.clone()).plugin(&provider, &self.project)?;
        let operation = serde_json::json!({
            "op": "context",
            "content": self.content,
            "selection": self.selection,
        });
        match plugin.perform(&operation, None, StepPlugin::WINDOW, None, cancel)? {
            StepOutcome::Result(data) => serde_json::from_slice::<String>(&data)
                .map_err(|error| ContextFailure::Decode(error.to_string())),
            StepOutcome::Output(text) => Ok(text),
        }
    }
}

/// Everything that can stop one context source.
#[derive(Debug, thiserror::Error)]
pub enum ContextFailure {
    #[error("{0}")]
    Step(#[from] StepError),
    #[error("{0}")]
    EntryPoint(PluginEntryPointError),
    #[error("{0}")]
    Decode(String),
}
