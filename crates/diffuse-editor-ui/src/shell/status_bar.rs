//! Live workbench status, connected to the same commands as the workspace.

use std::collections::BTreeSet;
use std::rc::Rc;

use cove_ui_compose::modifiers::interaction::AccessibilityExt;
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::prelude::*;
use cove_ui_compose::primitives::media::ui_icons;
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, plain};
use cove_ui_compose::{EmptyView, LayoutDebugExt, Spacer, VerticalAlignment};
use diffuse_editor_core::state::editor_state::EditorConsoleSeverity;
use diffuse_editor_core::state::workspace::content::EditorContent;
use diffuse_editor_core::state::workspace::editor_workbench_state::{
    EditorOperation, EditorOperationKind, EditorOperationStatus,
};
use diffuse_editor_core::version_control::model::VersionControlSnapshot;

use crate::commands::command::EditorCommand;
use crate::localization::localized;
use crate::panels::console::problem_summary::EditorProblemSummary;
use crate::panels::documents::comparison::ObservedComparison;
use crate::panels::documents::editor::ObservedEditorDocuments;
use crate::panels::documents::kind::DocumentKind;
use crate::panels::documents::swift::ObservedScriptWorkspace;
use crate::panels::shared::editor_panel_components::EditorPanelIconButton;
use crate::panels::tasks::runner::{TaskObservation, TaskStatus};
use crate::projects::editor_launch_context::EditorLaunchBundle;
use crate::shell::appearance::EditorChromeButtonStyle;

pub(crate) struct EditorStatusBar {
    bundle: Rc<EditorLaunchBundle>,
    on_command: Rc<dyn Fn(EditorCommand)>,
}

struct Observations {
    scripts: ObservedScriptWorkspace,
    documents: ObservedEditorDocuments,
    tasks: TaskObservation,
    source_control: ObservedComparison,
}

impl EditorStatusBar {
    pub(crate) fn new(
        bundle: Rc<EditorLaunchBundle>,
        on_command: impl Fn(EditorCommand) + 'static,
    ) -> Self {
        Self {
            bundle,
            on_command: Rc::new(on_command),
        }
    }

    fn command(&self, command: EditorCommand) -> impl Fn() + use<> {
        let send = self.on_command.clone();
        move || send(command.clone())
    }

    fn problems(&self, summary: EditorProblemSummary) -> AnyView {
        let errors = if summary.errors > 0 {
            SemanticColorRef::error()
        } else {
            SemanticColorRef::on_surface_muted()
        };
        let warnings = if summary.warnings > 0 {
            SemanticColorRef::warning()
        } else {
            SemanticColorRef::on_surface_muted()
        };
        let label = localized("Problems");
        Button::new(
            row(
                8.0,
                vec![
                    row(
                        3.0,
                        vec![
                            Icon::with_semantic(ui_icons::status::x_circle(), 11.0, errors.clone())
                                .erased(),
                            caption(summary.errors.to_string(), errors).erased(),
                        ],
                    )
                    .erased(),
                    row(
                        3.0,
                        vec![
                            Icon::with_semantic(
                                ui_icons::status::alert_triangle(),
                                11.0,
                                warnings.clone(),
                            )
                            .erased(),
                            caption(summary.warnings.to_string(), warnings).erased(),
                        ],
                    )
                    .erased(),
                ],
            ),
            self.command(EditorCommand::ShowProblems),
        )
        .tooltip(label.clone())
        .accessibility_text(format!("{label} {} / {}", summary.errors, summary.warnings))
        .button_style(EditorChromeButtonStyle::new(20.0))
        .debug_name("editor-status-problems")
        .erased()
    }

    fn source_control(&self, snapshot: &VersionControlSnapshot) -> Option<AnyView> {
        let repository = snapshot.repository()?;
        let tracking = &snapshot.status.tracking;
        let changes = snapshot
            .status
            .changes
            .iter()
            .map(|change| &change.path)
            .collect::<BTreeSet<_>>()
            .len();
        let branch = tracking
            .branch
            .clone()
            .unwrap_or_else(|| localized("Detached"));
        let muted = SemanticColorRef::on_surface_muted();
        let mark = if snapshot.operation.is_some() {
            Spinner::new().size(10.0).erased()
        } else {
            Icon::with_semantic(ui_icons::editor::git_branch(), 11.0, muted.clone()).erased()
        };
        let mut contents = vec![
            mark,
            caption(branch.clone(), SemanticColorRef::on_surface_variant())
                .frame(None, None, Some(0.0), None, Some(160.0), None)
                .erased(),
        ];
        if tracking.ahead > 0 || tracking.behind > 0 {
            contents
                .push(caption(format!("↓{} ↑{}", tracking.behind, tracking.ahead), muted).erased());
        }
        if changes > 0 {
            contents.push(caption(format!("● {changes}"), SemanticColorRef::warning()).erased());
        }
        Some(
            Button::new(
                row(4.0, contents),
                self.command(EditorCommand::ShowPanel("source-control".into())),
            )
            .tooltip(format!(
                "{} · {}",
                localized("Source Control"),
                repository.system.title()
            ))
            .accessibility_text(format!(
                "{} {branch}, {changes} {}",
                localized("Branch"),
                localized("changes")
            ))
            .button_style(EditorChromeButtonStyle::new(20.0))
            .debug_name("editor-status-source-control")
            .erased(),
        )
    }

    fn activity(&self, operations: &[EditorOperation], building: usize) -> Option<AnyView> {
        let app = &self.bundle.app;
        if let Some(operation) = operations
            .iter()
            .rfind(|operation| operation.status == EditorOperationStatus::Running)
        {
            let mut views = vec![
                Spinner::new().size(10.0).erased(),
                caption(
                    localized(&operation.message),
                    SemanticColorRef::on_surface_variant(),
                )
                .frame(None, None, Some(0.0), None, Some(220.0), None)
                .erased(),
            ];
            if operation.total > 0 {
                views.extend([
                    ProgressView::new(Some(operation.completed as f64 / operation.total as f64))
                        .height(3.0)
                        .frame_width(54.0)
                        .erased(),
                    caption(
                        format!("{}/{}", operation.completed, operation.total),
                        SemanticColorRef::on_surface_muted(),
                    )
                    .erased(),
                ]);
            }
            if operation.kind == EditorOperationKind::PreparingRenderer {
                let app = app.clone();
                views.push(
                    Button::new(
                        caption(localized("Cancel"), SemanticColorRef::on_surface_variant()),
                        move || app.cancel_renderer_preparation(),
                    )
                    .button_style(plain())
                    .debug_name("editor-cancel-shader-preparation")
                    .erased(),
                );
            }
            return Some(
                row(6.0, views)
                    .debug_name("editor-status-activity")
                    .erased(),
            );
        }
        if let Some(operation) = operations.iter().rfind(|operation| {
            operation.kind == EditorOperationKind::PreparingRenderer
                && matches!(
                    operation.status,
                    EditorOperationStatus::Failed | EditorOperationStatus::Cancelled
                )
        }) {
            let app = app.clone();
            return Some(
                row(
                    6.0,
                    vec![
                        caption(
                            localized(&operation.message),
                            SemanticColorRef::on_surface_variant(),
                        )
                        .erased(),
                        Button::new(
                            caption(localized("Retry"), SemanticColorRef::on_surface_variant()),
                            move || app.retry_renderer_preparation(),
                        )
                        .button_style(plain())
                        .debug_name("editor-retry-shader-preparation")
                        .erased(),
                    ],
                )
                .debug_name("editor-status-activity")
                .erased(),
            );
        }
        if building > 0 {
            return Some(
                row(
                    6.0,
                    vec![
                        Spinner::new().size(10.0).erased(),
                        caption(
                            format!("{} {building}", localized("Compiling scripts…")),
                            SemanticColorRef::on_surface_variant(),
                        )
                        .erased(),
                    ],
                )
                .debug_name("editor-status-activity")
                .erased(),
            );
        }
        let entry = app.store.latest_console_entry()?;
        if entry.severity == EditorConsoleSeverity::Info || entry.record.is_some() {
            return None;
        }
        let message = localized(&entry.message);
        let color = if entry.severity == EditorConsoleSeverity::Error {
            SemanticColorRef::error()
        } else {
            SemanticColorRef::warning()
        };
        Some(
            Button::new(
                caption(message.clone(), color),
                self.command(EditorCommand::ShowProblems),
            )
            .tooltip(message)
            .button_style(plain())
            .shrink(1.0)
            .frame(None, None, Some(0.0), None, Some(260.0), None)
            .debug_name("editor-status-activity")
            .erased(),
        )
    }
}

impl View for EditorStatusBar {
    fn body(&self, scope: &Scope) -> AnyView {
        let app = &self.bundle.app;
        let store = &app.store;
        let observations = scope
            .state(|| {
                Rc::new(Observations {
                    scripts: ObservedScriptWorkspace::new(app.workstation.scripts.clone()),
                    documents: ObservedEditorDocuments::new(&app.workstation.documents),
                    tasks: TaskObservation::new(app.workstation.tasks.clone()),
                    source_control: ObservedComparison::new(
                        app.workstation.version_control.clone(),
                    ),
                })
            })
            .get();
        let scripts = observations.scripts.snapshot();
        let documents = observations.documents.snapshot.binding().get();
        let tasks = observations.tasks.snapshot.binding().get();
        let operations = store.operations();
        let preparing = operations.iter().any(|operation| {
            operation.status == EditorOperationStatus::Running
                && operation.kind == EditorOperationKind::PreparingRenderer
        });
        let scene = store.content() == EditorContent::Scene;
        let document = documents.selected();
        let muted = SemanticColorRef::on_surface_muted();
        let mut contents = Vec::new();
        if !store.connected() && !preparing {
            contents.push(
                dot(6.0, SemanticColorRef::warning())
                    .accessibility_label(localized("Offline"))
                    .debug_name("editor-status-connection")
                    .erased(),
            );
        }
        contents.push(self.problems(EditorProblemSummary::new(
            &scripts.documents,
            &store.console_entries(),
            &tasks.problems,
        )));
        contents.extend(self.source_control(&observations.source_control.snapshot()));
        if scene && store.scene_dirty()
            || !scene
                && document.is_some_and(|document| app.workstation.is_document_dirty(document))
        {
            contents.push(
                row(
                    4.0,
                    vec![
                        dot(5.0, SemanticColorRef::warning()).erased(),
                        caption(localized("Unsaved"), SemanticColorRef::warning()).erased(),
                    ],
                )
                .debug_name("editor-status-unsaved")
                .erased(),
            );
        }
        if scene {
            contents.push(
                caption(format!("r{}", store.scene_revision()), muted.clone())
                    .accessibility_label(localized("Revision"))
                    .erased(),
            );
            let selected = store.selected_entity_ids_count();
            if selected > 0 {
                contents.push(
                    caption(
                        format!("{} {selected}", localized("Selection")),
                        muted.clone(),
                    )
                    .erased(),
                );
            }
        }
        contents.push(Spacer::default().erased());
        self.bundle.layout_revision.binding().get();
        let documents_visible = !scene
            || self
                .bundle
                .controller
                .borrow()
                .document()
                .groups
                .values()
                .any(|group| {
                    !group.is_collapsed
                        && group
                            .active_panel_id
                            .as_ref()
                            .is_some_and(|id| id.as_str() == "documents")
                });
        if documents_visible && let Some(document) = document {
            if let Some(script) = app.workstation.script_id_for_document(&document.path) {
                contents.push(
                    caption(
                        store.script_caret_label(&script),
                        SemanticColorRef::on_surface_variant(),
                    )
                    .erased(),
                );
            }
            let kind = DocumentKind::new(&document.path, &app.language_catalog());
            let newline = if document.text.contains("\r\n") {
                "CRLF"
            } else {
                "LF"
            };
            contents.push(
                caption(
                    format!("{} · UTF-8 · {newline}", localized(&kind.name)),
                    muted,
                )
                .erased(),
            );
            contents.push(Divider::vertical().frame_height(12.0).erased());
        }
        let task_status = scope
            .state(|| {
                Rc::new(TaskStatus::new(
                    app,
                    self.command(EditorCommand::ShowPanel("tasks".into())),
                ))
            })
            .get();
        contents.push(task_status.body(scope));
        contents.push(
            EditorPanelIconButton::enabled(
                ui_icons::editor::terminal(),
                localized("Terminal"),
                self.command(EditorCommand::TogglePanel("terminal".into())),
            )
            .debug_name("editor-status-terminal")
            .erased(),
        );
        let building = scripts
            .documents
            .iter()
            .filter(|document| document.build_state.is_building())
            .count();
        contents.extend(self.activity(&operations, building));
        contents.push(
            super::language_server::LanguageServerStatus::new(
                app.clone(),
                scripts,
                self.command(EditorCommand::OpenSettings),
            )
            .erased(),
        );
        row(10.0, contents)
            .padding_edges(12.0, 0.0)
            .frame_height(24.0)
            .debug_name("editor-status-bar")
            .erased()
    }
}

pub(super) fn caption(text: impl Into<String>, color: SemanticColorRef) -> impl View {
    Text::new(text.into())
        .line_limit(Some(1))
        .truncating_tail()
        .semantic_font(SemanticFontRef::caption())
        .semantic_foreground(color)
}

pub(super) fn dot(size: f32, color: SemanticColorRef) -> impl View {
    BoxView::new(
        FlexDirection::Row,
        Align::Center,
        Justify::Center,
        Wrap::NoWrap,
        0.0,
        EmptyView.erased(),
    )
    .frame_width(size)
    .frame_height(size)
    .semantic_background(color)
    .corner_radius(size / 2.0)
}

pub(super) fn row(spacing: f32, views: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        TupleView::new(views).erased(),
    )
}
