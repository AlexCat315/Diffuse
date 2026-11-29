//! `Editor/Sources/EditorCore/Application/Plugins/DocumentFormatting.swift`.
//!
//! Formatting a document through the language's format entry point.

use std::sync::Arc;

use diffuse_plugin::host::plugin_host_rpc::PluginPreparedCapabilityResult;

use crate::application::editor_application::EditorApplication;
use crate::contributions::languages::LanguageFormat;
use crate::contributions::runtime_access::PluginRuntimeAccess;

/// Why a format request produced nothing.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DocumentFormattingError {
    #[error("No enabled plugin formats this language.")]
    Unavailable,
    #[error("The document exceeds the 64 KiB formatting limit.")]
    InputTooLarge,
    #[error("The formatter returned an unexpected result.")]
    UnexpectedResult,
    #[error("{0}")]
    Runtime(String),
}

/// A language format capability that can be invoked off the editor thread.
pub struct DocumentFormatter {
    language_id: String,
    contribution: LanguageFormat,
    runtime: Arc<PluginRuntimeAccess>,
}

impl DocumentFormatter {
    pub fn format(&self, text: &str) -> Result<String, DocumentFormattingError> {
        if text.len() > 64 * 1_024 {
            return Err(DocumentFormattingError::InputTooLarge);
        }
        let event = format!("onLanguage:{}", self.language_id);
        let (binding, client) = self
            .runtime
            .resolve(&self.contribution.plugin_id, &event)
            .map_err(|error| DocumentFormattingError::Runtime(error.to_string()))?;
        let input = serde_json::to_vec(&serde_json::json!({ "text": text }))
            .map_err(|error| DocumentFormattingError::Runtime(error.to_string()))?;
        let capability = format!(
            "{}.{}",
            self.contribution.plugin_id, self.contribution.entry_point
        );
        let result = client
            .prepare_capability(&binding, &capability, &input, None)
            .map_err(|error| DocumentFormattingError::Runtime(error.to_string()))?;
        let PluginPreparedCapabilityResult::Read(data) = result else {
            return Err(DocumentFormattingError::UnexpectedResult);
        };
        serde_json::from_slice::<String>(&data)
            .map_err(|_| DocumentFormattingError::UnexpectedResult)
    }
}

impl EditorApplication {
    pub fn document_formatter(&self, language_id: &str) -> Option<DocumentFormatter> {
        let contribution = self.language_catalog().format(Some(language_id))?;
        if !self
            .enabled_plugin_manifests()
            .contains_key(&contribution.plugin_id)
        {
            return None;
        }
        Some(DocumentFormatter {
            language_id: language_id.to_owned(),
            contribution,
            runtime: self.plugin_session.runtime.clone(),
        })
    }

    /// Runs the enabled language plugin's formatter on the calling thread.
    pub fn format_document(
        &self,
        language_id: &str,
        text: &str,
    ) -> Result<Option<String>, DocumentFormattingError> {
        self.document_formatter(language_id)
            .map(|formatter| formatter.format(text))
            .transpose()
    }
}
