//! Script diagnostic status and rows from `Editor/Sources/EditorUI/Panels/ScriptEditor/Diagnostics/Diagnostics.swift`.

use cove_ui_compose::modifiers::layout::{LayoutFrameExt, PaddingExt};
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, Column, DynamicField, HorizontalAlignment, Row, Scope, ScrollbarGutter, Spacer, State,
    TupleView, VerticalAlignment, View,
};
use diffuse_editor_core::scripting::rust_analyzer::language::editing::file_url_path;
use diffuse_editor_core::scripting::rust_analyzer::language::script_language_models::{
    ScriptDiagnosticRelation, ScriptDiagnosticSeverity, ScriptLanguageDiagnostic,
};

use crate::localization::localized;
use crate::panels::shared::editor_panel_components::EditorPanelBadge;

pub struct ScriptEditorDiagnostics {
    diagnostics: Vec<ScriptLanguageDiagnostic>,
    expanded: State<bool>,
}

impl ScriptEditorDiagnostics {
    pub fn new(diagnostics: Vec<ScriptLanguageDiagnostic>) -> Self {
        Self {
            diagnostics,
            expanded: State::new(false),
        }
    }

    fn summary(&self) -> String {
        let Some(first) = self.diagnostics.first() else {
            return String::new();
        };
        let mut counts = Vec::new();
        for (severity, label) in [
            (ScriptDiagnosticSeverity::Error, "errors"),
            (ScriptDiagnosticSeverity::Warning, "warnings"),
        ] {
            let count = self
                .diagnostics
                .iter()
                .filter(|item| item.severity == severity)
                .count();
            if count > 0 {
                counts.push(format!("{count} {}", localized(label)));
            }
        }
        let prefix = if counts.is_empty() {
            String::new()
        } else {
            format!("{} — ", counts.join(" · "))
        };
        format!(
            "{prefix}{}:{} {}",
            first.start_line + 1,
            first.start_character + 1,
            first.message
        )
    }
}

impl View for ScriptEditorDiagnostics {
    fn body(&self, _: &Scope) -> AnyView {
        let expanded = self.expanded.get();
        let mut controls = vec![
            AnyView::new(
                Text::new(localized("Rust Diagnostics")).semantic_font(SemanticFontRef::caption()),
            ),
            AnyView::new(EditorPanelBadge::new(
                self.diagnostics.len().to_string(),
                SemanticColorRef::on_surface_variant(),
            )),
            AnyView::new(
                Text::new(self.summary())
                    .line_limit(Some(1))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_muted()),
            ),
            AnyView::new(Spacer::default()),
        ];
        if self.diagnostics.len() > 1 {
            let state = self.expanded.clone();
            controls.push(AnyView::new(
                Button::title(
                    localized(if expanded { "Collapse" } else { "Expand" }),
                    move || state.set(!state.get()),
                )
                .button_style(ghost()),
            ));
        }
        let mut sections = vec![AnyView::new(
            Row::new(
                VerticalAlignment::Center,
                8.0,
                AnyView::new(TupleView::new(controls)),
            )
            .padding_edges(10.0, 5.0),
        )];
        if expanded {
            let rows = self
                .diagnostics
                .iter()
                .map(|diagnostic| AnyView::new(ScriptDiagnosticRow(diagnostic.clone())))
                .collect();
            sections.push(AnyView::new(
                ScrollView::vertical(
                    Column::new(
                        HorizontalAlignment::Leading,
                        2.0,
                        AnyView::new(TupleView::new(rows)),
                    )
                    .padding_edges(8.0, 5.0),
                )
                .scrollbar_gutter(ScrollbarGutter::Stable)
                .frame(None, None, None, None, None, Some(144.0))
                .semantic_background(SemanticColorRef::surface_sunken()),
            ));
        }
        AnyView::new(Column::new(
            HorizontalAlignment::Leading,
            0.0,
            AnyView::new(TupleView::new(sections)),
        ))
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![DynamicField::state("expanded", &self.expanded)]
    }
}

pub struct ScriptDiagnosticRow(pub ScriptLanguageDiagnostic);

impl View for ScriptDiagnosticRow {
    fn body(&self, _: &Scope) -> AnyView {
        let diagnostic = &self.0;
        let color = match diagnostic.severity {
            ScriptDiagnosticSeverity::Error => SemanticColorRef::error(),
            ScriptDiagnosticSeverity::Warning => SemanticColorRef::warning(),
            ScriptDiagnosticSeverity::Information | ScriptDiagnosticSeverity::Hint => {
                SemanticColorRef::on_surface_muted()
            }
        };
        diagnostic_row(
            format!(
                "{}:{}",
                diagnostic.start_line + 1,
                diagnostic.start_character + 1
            ),
            diagnostic.message.clone(),
            color,
            SemanticColorRef::on_surface(),
            3.0,
        )
    }
}

pub struct ScriptDiagnosticRelationRow(pub ScriptDiagnosticRelation);

impl View for ScriptDiagnosticRelationRow {
    fn body(&self, _: &Scope) -> AnyView {
        let relation = &self.0;
        let name = file_url_path(&relation.location.document_uri)
            .and_then(|path| {
                path.file_name()
                    .map(|name| name.to_string_lossy().into_owned())
            })
            .unwrap_or_else(|| {
                relation
                    .location
                    .document_uri
                    .rsplit('/')
                    .next()
                    .unwrap_or_default()
                    .to_owned()
            });
        diagnostic_row(
            format!("{name}:{}", relation.location.span.start.line + 1),
            relation.message.clone(),
            SemanticColorRef::on_surface_muted(),
            SemanticColorRef::on_surface_variant(),
            2.0,
        )
    }
}

fn diagnostic_row(
    location: String,
    message: String,
    label: SemanticColorRef,
    fill: SemanticColorRef,
    padding: f32,
) -> AnyView {
    AnyView::new(
        Row::new(
            VerticalAlignment::Center,
            8.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(
                    Text::new(location)
                        .line_limit(Some(1))
                        .semantic_font(SemanticFontRef::mono())
                        .semantic_foreground(label),
                ),
                AnyView::new(
                    Text::new(message)
                        .line_limit(Some(2))
                        .semantic_font(SemanticFontRef::caption())
                        .semantic_foreground(fill),
                ),
                AnyView::new(Spacer::default()),
            ])),
        )
        .padding_edges(5.0, padding),
    )
}
