//! Recent language service logs with the executable path.

use std::collections::BTreeMap;
use std::time::UNIX_EPOCH;

use cove_ui_compose::prelude::*;
use cove_ui_compose::primitives::layout::virtualization::virtual_stack::VirtualStack;
use cove_ui_compose::{HorizontalAlignment, LayoutDebugExt};
use diffuse_editor_core::scripting::rust_analyzer::language::details::{
    ScriptLanguageLogEntry, ScriptLanguageLogLevel, ScriptLanguageServiceDetails,
};

use crate::localization::localized;

pub(crate) struct LanguageServerLogView(pub(crate) Option<ScriptLanguageServiceDetails>);

impl View for LanguageServerLogView {
    fn body(&self, _scope: &Scope) -> AnyView {
        let muted = SemanticColorRef::on_surface_muted();
        let mut sections = vec![
            Text::new(localized("Language Server Logs"))
                .semantic_font(SemanticFontRef::label())
                .semantic_foreground(SemanticColorRef::on_surface())
                .erased(),
        ];
        if let Some(details) = &self.0 {
            sections.push(
                Text::new(&details.executable_path)
                    .line_limit(Some(3))
                    .semantic_font(SemanticFontRef::mono())
                    .semantic_foreground(muted.clone())
                    .erased(),
            );
        }
        if let Some(details) = &self.0
            && !details.logs.is_empty()
        {
            let ids = details.logs.iter().map(|entry| entry.id).collect();
            let entries: BTreeMap<_, _> = details
                .logs
                .iter()
                .cloned()
                .map(|entry| (entry.id, entry))
                .collect();
            let list = VirtualStack::fixed(48.0).build(ids, move |id| log_row(&entries[id]));
            sections.push(
                ScrollView::vertical(list)
                    .frame_height(240.0)
                    .fill_width()
                    .erased(),
            );
        } else {
            sections.push(
                Text::new(localized("No language server logs yet"))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(muted)
                    .erased(),
            );
        }
        Column::new(
            HorizontalAlignment::Leading,
            5.0,
            TupleView::new(sections).erased(),
        )
        .padding(12.0)
        .fill_width()
        .debug_name("language-server-log-view")
        .erased()
    }
}

fn log_row(entry: &ScriptLanguageLogEntry) -> AnyView {
    let seconds = entry
        .date
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_secs());
    let time = format!(
        "{:02}:{:02}:{:02} UTC",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    );
    let color = match entry.level {
        ScriptLanguageLogLevel::Error => SemanticColorRef::error(),
        ScriptLanguageLogLevel::Warning => SemanticColorRef::warning(),
        ScriptLanguageLogLevel::Debug | ScriptLanguageLogLevel::Info => {
            SemanticColorRef::on_surface_variant()
        }
    };
    Column::new(
        HorizontalAlignment::Leading,
        2.0,
        TupleView::new(vec![
            Text::new(format!("{time} · {}", entry.level.raw_value()))
                .semantic_font(SemanticFontRef::caption())
                .semantic_foreground(SemanticColorRef::on_surface_muted())
                .erased(),
            Text::new(&entry.message)
                .line_limit(Some(2))
                .semantic_font(SemanticFontRef::mono())
                .semantic_foreground(color)
                .erased(),
        ])
        .erased(),
    )
    .fill_width()
    .erased()
}
