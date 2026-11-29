//! Logs, problems and compiler output from `Editor/Sources/EditorUI/Panels/Console/EditorOutputPanel.swift`.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use cove_ui_compose::modifiers::layout::{EdgeInsets, FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{
    Menu, MenuEntry, MenuItem, Popover, PopoverOverflow, PopoverPlacement, PopoverSurface,
    PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::primitives::text::text_field::TextField;
use cove_ui_compose::primitives::text::text_field::text_field_options::{
    TextFieldAxis, TextFieldBehavior, TextFieldLayout,
};
use cove_ui_compose::scene_core::{Align, Binding, ClipboardHolder, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost, plain};
use cove_ui_compose::theme::styles::components::text_field_style::{
    TextFieldStyle, TextFieldStyleConfiguration, TextFieldStyleViewExt,
};
use cove_ui_compose::theme::tokens::{ControlSize, ControlSizeViewExt};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, Column, DynamicField, HorizontalAlignment, LayoutDebugExt, Row, Scope,
    ScrollbarGutter, Spacer, State, TupleView, VerticalAlignment, View,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::scripting::assets::script_workspace_model::{
    ScriptWorkspaceDocument, ScriptWorkspaceModel, ScriptWorkspaceSnapshot,
};
use diffuse_editor_core::scripting::rust_analyzer::language::script_language_position::ScriptLanguagePosition;
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::editor_state::{EditorConsoleEntry, EditorConsoleSeverity};
use diffuse_editor_core::state::editor_store::EditorStore;
use diffuse_editor_core::state::workspace::editor_workbench_state::{
    EditorIssueTarget, EditorOutputTab,
};
use diffuse_editor_core::tasks::results::{TaskProblem, TaskProblemSeverity};

use crate::localization::localized;
use crate::panels::script_editor::diagnostics::diagnostics::{
    ScriptDiagnosticRelationRow, ScriptDiagnosticRow,
};
use crate::panels::shared::editor_panel_components::{EditorPanelEmptyState, EditorPanelToolbar};
use crate::panels::tasks::runner::TaskObservation;
use crate::shell::notifications::EditorNotifications;

use super::console_panel::{ConsolePanel, severity_color};
use super::problem_summary::EditorProblemSummary;

struct ScriptObservation {
    model: Arc<ScriptWorkspaceModel>,
    snapshot: State<ScriptWorkspaceSnapshot>,
    token: u64,
}

impl ScriptObservation {
    fn new(model: Arc<ScriptWorkspaceModel>) -> Self {
        let snapshot = State::new(model.snapshot());
        let refresh = Arc::new({
            let observed = snapshot.clone();
            let model = Arc::downgrade(&model);
            let updates = Mutex::new(());
            move || {
                let _update = updates
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if let Some(model) = model.upgrade() {
                    observed.set(model.snapshot());
                }
            }
        });
        let token = model.register_observer(refresh.clone());
        refresh();
        Self {
            model,
            snapshot,
            token,
        }
    }
}

impl Drop for ScriptObservation {
    fn drop(&mut self) {
        self.model.unregister_observer(self.token);
    }
}

pub struct EditorOutputPanel {
    app: Rc<EditorApplication>,
    scripts: ScriptObservation,
    tasks: TaskObservation,
}

impl EditorOutputPanel {
    pub fn new(app: Rc<EditorApplication>) -> Self {
        Self {
            scripts: ScriptObservation::new(app.workstation.scripts.clone()),
            tasks: TaskObservation::new(app.workstation.tasks.clone()),
            app,
        }
    }

    fn problems(
        &self,
        documents: &[ScriptWorkspaceDocument],
        failures: &[EditorConsoleEntry],
        task_problems: &[TaskProblem],
    ) -> AnyView {
        let mut groups: Vec<_> = documents
            .iter()
            .filter(|doc| !doc.diagnostics.is_empty())
            .map(|doc| self.document_problems(doc))
            .collect();
        if !task_problems.is_empty() {
            groups.push(self.build_problems(task_problems));
        }
        groups.extend(failures.iter().map(|entry| {
            let mut rows = vec![AnyView::new(
                Text::new(localized(&entry.message))
                    .semantic_font(SemanticFontRef::label())
                    .semantic_foreground(severity_color(entry.severity)),
            )];
            if let Some(detail) = &entry.detail {
                rows.push(AnyView::new(
                    Text::new(detail.clone())
                        .semantic_font(SemanticFontRef::caption())
                        .semantic_foreground(SemanticColorRef::on_surface_variant()),
                ));
            }
            if let Some(next_step) = &entry.next_step {
                rows.push(AnyView::new(
                    Text::new(localized(next_step))
                        .semantic_font(SemanticFontRef::caption())
                        .semantic_foreground(SemanticColorRef::warning()),
                ));
            }
            if let Some(target) = entry.target.clone() {
                let app = self.app.clone();
                rows.push(AnyView::new(
                    Button::title(localized("Go to source"), move || {
                        app.navigate_to_issue(&target)
                    })
                    .button_style(ghost()),
                ));
            }
            AnyView::new(
                Column::new(
                    HorizontalAlignment::Leading,
                    4.0,
                    AnyView::new(TupleView::new(rows)),
                )
                .padding(8.0),
            )
        }));
        let list = if groups.is_empty() {
            AnyView::new(EditorPanelEmptyState::without_detail(localized(
                "No problems detected",
            )))
        } else {
            AnyView::new(stack(8.0, groups).padding(8.0))
        };
        AnyView::new(
            ScrollView::vertical(list)
                .scrollbar_gutter(ScrollbarGutter::Stable)
                .flex(1.0),
        )
    }

    fn build_problems(&self, problems: &[TaskProblem]) -> AnyView {
        let mut files = Vec::new();
        let mut grouped: HashMap<&str, Vec<&TaskProblem>> = HashMap::new();
        for problem in problems {
            let file = problem.file.as_str();
            let group = grouped.entry(file).or_insert_with(|| {
                files.push(file);
                Vec::new()
            });
            group.push(problem);
        }
        let sections = files
            .into_iter()
            .map(|file| {
                let mut rows = vec![file_heading(
                    file.rsplit(['/', '\\']).next().unwrap_or(file).to_owned(),
                )];
                let app = &self.app;
                rows.extend(grouped[file].iter().map(|problem| {
                    let color = match problem.severity {
                        TaskProblemSeverity::Error => SemanticColorRef::error(),
                        TaskProblemSeverity::Warning => SemanticColorRef::warning(),
                        TaskProblemSeverity::Note => SemanticColorRef::on_surface_muted(),
                    };
                    let row = Row::new(
                        VerticalAlignment::Center,
                        8.0,
                        AnyView::new(TupleView::new(vec![
                            AnyView::new(
                                Text::new(format!("{}:{}", problem.line, problem.column))
                                    .semantic_font(SemanticFontRef::mono())
                                    .semantic_foreground(color),
                            ),
                            AnyView::new(
                                Text::new(problem.message.clone())
                                    .line_limit(Some(2))
                                    .semantic_font(SemanticFontRef::caption())
                                    .semantic_foreground(SemanticColorRef::on_surface()),
                            ),
                            AnyView::new(Spacer::default()),
                        ])),
                    )
                    .padding_edges(5.0, 3.0);
                    let path = app.workstation.tasks.url_of(problem);
                    let position = ScriptLanguagePosition::new(
                        problem.line.saturating_sub(1).max(0) as usize,
                        problem.column.saturating_sub(1).max(0) as usize,
                    );
                    let app = app.clone();
                    AnyView::new(
                        Button::new(row, move || {
                            app.open_project_location(&path, position);
                        })
                        .button_style(plain()),
                    )
                }));
                AnyView::new(stack(2.0, rows))
            })
            .collect();
        AnyView::new(stack(8.0, sections))
    }

    fn document_problems(&self, document: &ScriptWorkspaceDocument) -> AnyView {
        let mut rows = vec![file_heading(document_title(document))];
        for diagnostic in &document.diagnostics {
            let app = self.app.clone();
            let target = EditorIssueTarget::Script {
                id: document.file.identifier.clone(),
                line: diagnostic.start_line as i64,
                column: diagnostic.start_character as i64,
            };
            let mut details = vec![AnyView::new(
                Button::new(ScriptDiagnosticRow(diagnostic.clone()), move || {
                    app.navigate_to_issue(&target)
                })
                .button_style(plain()),
            )];
            details.extend(diagnostic.related.iter().map(|relation| {
                let app = self.app.clone();
                let location = relation.location.clone();
                AnyView::new(
                    Button::new(ScriptDiagnosticRelationRow(relation.clone()), move || {
                        app.open_swift_location(&location);
                    })
                    .button_style(plain())
                    .padding_insets(EdgeInsets::new(0.0, 24.0, 0.0, 0.0)),
                )
            }));
            rows.push(AnyView::new(Column::new(
                HorizontalAlignment::Leading,
                0.0,
                AnyView::new(TupleView::new(details)),
            )));
        }
        AnyView::new(stack(2.0, rows))
    }

    fn build_output(
        &self,
        document: Option<&ScriptWorkspaceDocument>,
        mode: OutputModeSelector,
    ) -> AnyView {
        let output = document.map_or("", |document| document.output.as_str());
        let buttons_enabled = !output.is_empty();
        let toolbar = EditorPanelToolbar::new(
            TupleView::new(vec![
                AnyView::new(mode),
                AnyView::new(
                    Text::new(
                        document.map_or_else(|| localized("Select a script"), document_title),
                    )
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_variant()),
                ),
                AnyView::new(Spacer::default()),
                AnyView::new(
                    Button::title(localized("Copy"), {
                        let output = output.to_owned();
                        move || ClipboardHolder::write(&output)
                    })
                    .enabled(buttons_enabled)
                    .button_style(ghost())
                    .control_size(ControlSize::Small),
                ),
                AnyView::new(
                    Button::title(localized("Clear"), {
                        let scripts = self.app.workstation.scripts.clone();
                        move || scripts.clear_selected_output()
                    })
                    .enabled(buttons_enabled)
                    .button_style(ghost())
                    .control_size(ControlSize::Small),
                ),
            ]),
            6.0,
        );
        let detail = if output.is_empty() {
            AnyView::new(
                EditorPanelEmptyState::without_detail(localized("Build output will appear here."))
                    .flex(1.0),
            )
        } else {
            AnyView::new(
                TextField::new("", Binding::constant(TextBuffer::from(output)))
                    .layout(TextFieldLayout {
                        axis: TextFieldAxis::Vertical,
                        max_visible_lines: 200,
                        ..TextFieldLayout::default()
                    })
                    .behavior(TextFieldBehavior {
                        read_only: true,
                        ..TextFieldBehavior::default()
                    })
                    .semantic_font(SemanticFontRef::mono())
                    .text_field_style(OutputTextFieldStyle)
                    .flex_with(1.0, 1.0, None),
            )
        };
        AnyView::new(stack(0.0, vec![AnyView::new(toolbar), detail]).flex(1.0))
    }
}

impl View for EditorOutputPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        let scripts = self.scripts.snapshot.get();
        let failures: Vec<_> = self
            .app
            .store
            .console_entries()
            .into_iter()
            .filter(|entry| entry.severity != EditorConsoleSeverity::Info)
            .collect();
        let task_problems = self.tasks.snapshot.get().problems;
        let count =
            EditorProblemSummary::new(&scripts.documents, &failures, &task_problems).total();
        let mode = OutputModeSelector::new(self.app.store.clone(), count);
        let content = match self.app.store.output_tab() {
            EditorOutputTab::Logs => {
                let navigate = {
                    let app = self.app.clone();
                    Rc::new(move |target: &_| app.navigate_to_issue(target))
                };
                let notifications = EditorNotifications::of(&self.app);
                AnyView::new(
                    ConsolePanel::new(
                        self.app.store.clone(),
                        Some(navigate),
                        Some(AnyView::new(mode)),
                        Rc::new(move |title, tone| {
                            notifications.post(title, "console-copy", tone, Some(2.0), "", None)
                        }),
                    )
                    .flex(1.0),
                )
            }
            EditorOutputTab::Problems => AnyView::new(
                stack(
                    0.0,
                    vec![
                        AnyView::new(EditorPanelToolbar::new(
                            TupleView::new(vec![
                                AnyView::new(mode),
                                AnyView::new(Spacer::default()),
                            ]),
                            6.0,
                        )),
                        self.problems(&scripts.documents, &failures, &task_problems),
                    ],
                )
                .flex(1.0),
            ),
            EditorOutputTab::Build => self.build_output(scripts.selected_document().as_ref(), mode),
        };
        AnyView::new(content.frame(None, None, Some(0.0), Some(0.0), None, None))
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![
            DynamicField::state("scripts", &self.scripts.snapshot),
            DynamicField::state("tasks", &self.tasks.snapshot),
        ]
    }
}

struct OutputModeSelector {
    store: Rc<EditorStore>,
    problem_count: i64,
    presented: State<bool>,
}

impl OutputModeSelector {
    fn new(store: Rc<EditorStore>, problem_count: i64) -> Self {
        Self {
            store,
            problem_count,
            presented: State::new(false),
        }
    }

    fn title(&self, tab: EditorOutputTab) -> String {
        match tab {
            EditorOutputTab::Logs => localized("Logs"),
            EditorOutputTab::Problems => {
                format!("{} {}", localized("Problems"), self.problem_count)
            }
            EditorOutputTab::Build => localized("Build Output"),
        }
    }
}

impl View for OutputModeSelector {
    fn body(&self, _: &Scope) -> AnyView {
        let current = self.store.output_tab();
        let label = Row::new(
            VerticalAlignment::Center,
            6.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(
                    Text::new(self.title(current))
                        .line_limit(Some(1))
                        .semantic_font(SemanticFontRef::caption())
                        .semantic_foreground(SemanticColorRef::on_surface_variant()),
                ),
                AnyView::new(Icon::with_semantic(
                    ui_icons::navigation::chevron_down(),
                    10.0,
                    SemanticColorRef::on_surface_muted(),
                )),
            ])),
        )
        .padding_edges(7.0, 0.0)
        .frame_height(22.0)
        .semantic_background(SemanticColorRef::surface_variant())
        .corner_radius(5.0);
        let choices = [
            EditorOutputTab::Logs,
            EditorOutputTab::Problems,
            EditorOutputTab::Build,
        ]
        .into_iter()
        .enumerate()
        .map(|(index, tab)| {
            let store = self.store.clone();
            let presented = self.presented.clone();
            MenuEntry::Item(
                MenuItem::new(index as u64, self.title(tab), move || {
                    presented.set(false);
                    store.dispatch(EditorAction::SetOutputTab(tab));
                })
                .selected(tab == current),
            )
        })
        .collect();
        let menu = Menu::new(choices).width(190.0).on_dismiss({
            let presented = self.presented.clone();
            move || presented.set(false)
        });
        AnyView::new(
            Popover::new(label, menu)
                .trigger_description(PopoverTriggerDescription {
                    label: localized("Console"),
                    value: self.title(current),
                    help: None,
                })
                .is_presented(self.presented.binding())
                .width(190.0)
                .placement(PopoverPlacement::BottomLeading)
                .surface(PopoverSurface::Content)
                .overflow(PopoverOverflow::Flip)
                .debug_name("editor-output-mode"),
        )
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![DynamicField::state("presented", &self.presented)]
    }
}

struct OutputTextFieldStyle;

impl TextFieldStyle for OutputTextFieldStyle {
    fn make_body(&self, configuration: TextFieldStyleConfiguration) -> AnyView {
        configuration.content
    }
}

fn stack(spacing: f32, children: Vec<AnyView>) -> BoxView {
    BoxView::new(
        FlexDirection::Column,
        Align::Stretch,
        Justify::FlexStart,
        Wrap::NoWrap,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

fn file_heading(name: String) -> AnyView {
    AnyView::new(
        Text::new(name)
            .semantic_font(SemanticFontRef::label())
            .semantic_foreground(SemanticColorRef::on_surface_variant())
            .padding_edges(8.0, 4.0),
    )
}

fn document_title(document: &ScriptWorkspaceDocument) -> String {
    document
        .file
        .url
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| document.file.display_name.clone())
}
