//! Open document tabs and editing from Documents/Editor.swift.

use std::hash::{DefaultHasher, Hash, Hasher};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

use cove_ui_compose::modifiers::interaction::{AccessibilityExt, HoverExt};
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{
    Popover, PopoverOverflow, PopoverSurface, PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::primitives::text::text_field::text_field_options::TextFieldNavigationRequest;
use cove_ui_compose::scene_core::{Align, Binding, FlexDirection, Justify, State, Wrap};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost, primary};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, EmptyView, LayoutDebugExt, Row, Scope, Spacer, TupleView, VerticalAlignment,
    View, ViewExt,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::scripting::assets::script_workspace_model::ScriptWorkspaceModel;
use diffuse_editor_core::scripting::rust_analyzer::language::script_language_position::{
    ScriptLanguagePosition, ScriptSourceCoordinates,
};
use diffuse_editor_core::workstation::documents::{
    EditorDocumentSnapshot, EditorDocumentWorkspace,
};

use crate::localization::localized;
use crate::panels::plugins::host::ObservedWorkbenchCatalog;
use crate::shell::workbench_link::EditorWorkbenchLink;

use super::comparison::{ComparisonTab, DocumentComparisonSurface, ObservedComparison};
use super::editing_surface::DocumentEditingSurface;
use super::kind::FileIcon;
use super::swift::ObservedScriptWorkspace;
use super::views::DocumentContent;
use super::writing::bar::DocumentWritingBar;
use super::writing::bridge::DocumentWritingSession;

pub struct DocumentEditorPanel {
    application: Rc<EditorApplication>,
    documents: ObservedEditorDocuments,
    comparison: ObservedComparison,
    scripts: ObservedScriptWorkspace,
    workbench_catalog: ObservedWorkbenchCatalog,
    writing: Rc<DocumentWritingSession>,
    workbench: Rc<EditorWorkbenchLink>,
}

pub(crate) struct ObservedEditorDocuments {
    documents: Arc<EditorDocumentWorkspace>,
    pub snapshot: State<EditorDocumentSnapshot>,
    token: u64,
}

impl DocumentEditorPanel {
    pub fn new(application: Rc<EditorApplication>, workbench: Rc<EditorWorkbenchLink>) -> Self {
        let documents = ObservedEditorDocuments::new(&application.workstation.documents);
        let comparison = ObservedComparison::new(application.workstation.version_control.clone());
        let scripts = ObservedScriptWorkspace::new(application.workstation.scripts.clone());
        Self {
            workbench_catalog: ObservedWorkbenchCatalog::new(application.workbench()),
            application,
            documents,
            comparison,
            scripts,
            writing: Rc::new(DocumentWritingSession::default()),
            workbench,
        }
    }
}

impl ObservedEditorDocuments {
    pub fn new(documents: &Arc<EditorDocumentWorkspace>) -> Self {
        let snapshot = State::new(documents.snapshot());
        let observed = snapshot.clone();
        let weak = Arc::downgrade(documents);
        let updates = Mutex::new(());
        let refresh = Arc::new(move || {
            let _update = updates
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if let Some(documents) = weak.upgrade() {
                observed.set(documents.snapshot());
            }
        });
        let token = documents.register_observer(refresh.clone());
        refresh();
        Self {
            documents: documents.clone(),
            snapshot,
            token,
        }
    }
}

impl Drop for ObservedEditorDocuments {
    fn drop(&mut self) {
        self.documents.unregister_observer(self.token);
    }
}

impl View for DocumentEditorPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        let snapshot = self.documents.snapshot.binding().get();
        let documents = &self.application.workstation.documents;
        let mut views = Vec::new();
        if let Some(error) = &snapshot.error {
            views.push(AnyView::new(
                Text::new(error.clone())
                    .semantic_foreground(SemanticColorRef::error())
                    .padding(6.0),
            ));
        }
        let selected = snapshot.selected();
        let version_control = snapshot.has_comparison.then(|| self.comparison.snapshot());
        let scripts = selected.is_some().then(|| self.scripts.snapshot());
        if selected.is_some() || snapshot.has_comparison {
            let mut tabs = snapshot
                .documents
                .iter()
                .map(|document| {
                    AnyView::new(
                        DocumentTab {
                            app: self.application.clone(),
                            path: document.path.clone(),
                            dirty: self.application.workstation.is_document_dirty(document),
                            selected: selected
                                .is_some_and(|selected| selected.path == document.path),
                        }
                        .id(document.path.clone()),
                    )
                })
                .collect::<Vec<_>>();
            if let Some(version_control) = &version_control {
                tabs.push(AnyView::new(ComparisonTab {
                    app: self.application.clone(),
                    change: version_control
                        .comparison
                        .as_ref()
                        .map(|item| item.change.clone()),
                    selected: snapshot.shows_comparison,
                }));
            }
            tabs.push(AnyView::new(Spacer::default()));
            if let Some(selected) = selected {
                tabs.push(AnyView::new(
                    Button::title(localized("Save"), {
                        let application = self.application.clone();
                        let path = selected.path.clone();
                        move || {
                            application.save_document_formatting(&path);
                        }
                    })
                    .button_style(ghost()),
                ));
            }
            views.push(AnyView::new(
                Row::new(
                    VerticalAlignment::Center,
                    4.0,
                    AnyView::new(TupleView::new(tabs)),
                )
                .padding(4.0),
            ));
        }
        if snapshot.shows_comparison {
            let busy = version_control
                .as_ref()
                .is_some_and(|value| value.operation.is_some());
            let comparison = version_control.and_then(|value| value.comparison);
            views.push(AnyView::new(
                DocumentComparisonSurface {
                    app: self.application.clone(),
                    comparison,
                    busy,
                }
                .flex(1.0),
            ));
            return document_column(views);
        }
        let Some(selected) = selected else {
            views.push(AnyView::new(
                Text::new(localized("No file open")).padding(12.0),
            ));
            return document_column(views);
        };
        let script_id = self
            .application
            .workstation
            .script_id_for_document(&selected.path);
        let source = script_id.as_ref().and_then(|id| {
            scripts
                .as_ref()?
                .documents
                .iter()
                .find(|doc| doc.file.identifier == *id)
                .map(|doc| doc.source.string_value())
        });
        self.writing
            .show(&selected.path, source.as_deref().unwrap_or(&selected.text));
        let writing = self.writing.state();
        let catalog = self.workbench_catalog.snapshot();
        let document_views = catalog
            .document_views_for_path(&selected.path)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let active_view = writing.document_view.as_deref().and_then(|key| {
            document_views
                .iter()
                .find(|view| key == format!("{}.{}", view.plugin_id, view.id))
                .cloned()
        });
        views.push(AnyView::new(DocumentWritingBar {
            app: self.application.clone(),
            path: selected.path.clone(),
            document_views,
            session: self.writing.clone(),
            workbench: self.workbench.clone(),
        }));
        let script = script_id
            .as_ref()
            .map(|id| (self.application.workstation.scripts.clone(), id.clone()));
        let buffer = document_binding(documents, &selected.path, &self.writing, script);
        let mut navigation = TextFieldNavigationRequest::default();
        if let Some(reveal) = snapshot
            .reveal
            .as_ref()
            .filter(|reveal| reveal.path == selected.path)
        {
            let mut hasher = DefaultHasher::new();
            ("outline", reveal.id).hash(&mut hasher);
            navigation = TextFieldNavigationRequest {
                caret_request_id: Some(hasher.finish()),
                caret_request_index: Some(reveal.character_index),
                ..TextFieldNavigationRequest::default()
            };
        } else if let Some(request) = self.application.store.script_navigation()
            && script_id.as_ref() == Some(&request.script_id)
        {
            let mut hasher = DefaultHasher::new();
            request.id.hash(&mut hasher);
            navigation = TextFieldNavigationRequest {
                caret_request_id: Some(hasher.finish()),
                caret_request_index: Some(ScriptSourceCoordinates::character_index(
                    &self.writing.buffer(),
                    ScriptLanguagePosition::new(request.line as usize, request.column as usize),
                )),
                ..TextFieldNavigationRequest::default()
            };
        }
        if let Some(request) = writing.caret_request {
            let mut hasher = DefaultHasher::new();
            ("writing", request.id).hash(&mut hasher);
            navigation = TextFieldNavigationRequest {
                caret_request_id: Some(hasher.finish()),
                caret_request_index: Some(request.index),
                ..TextFieldNavigationRequest::default()
            };
        }
        views.push(AnyView::new(
            DocumentContent {
                app: self.application.clone(),
                path: selected.path.clone(),
                writing: self.writing.clone(),
                active_view,
                editor: AnyView::new(DocumentEditingSurface {
                    app: self.application.clone(),
                    path: selected.path.clone(),
                    session: self.writing.clone(),
                    buffer,
                    navigation,
                }),
            }
            .flex(1.0),
        ));
        document_column(views)
    }
}

struct DocumentTab {
    app: Rc<EditorApplication>,
    path: String,
    dirty: bool,
    selected: bool,
}

impl View for DocumentTab {
    fn body(&self, scope: &Scope) -> AnyView {
        let hovered = scope.state(|| false);
        let name = self
            .path
            .rsplit('/')
            .next()
            .unwrap_or(&self.path)
            .to_owned();
        let label = Row::new(
            VerticalAlignment::Center,
            5.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(FileIcon::new(&self.path, 13.0)),
                AnyView::new(
                    Text::new(&name)
                        .truncating_tail()
                        .semantic_font(SemanticFontRef::caption())
                        .frame(None, None, None, None, Some(160.0), None),
                ),
            ])),
        )
        .padding_edges(5.0, 0.0);
        let open = Button::new(label, {
            let model = self.app.workstation.documents.clone();
            let path = self.path.clone();
            move || model.open(&path)
        })
        .selected(self.selected)
        .tooltip(&self.path)
        .button_style(ghost());
        let close = if self.dirty {
            self.confirm_close()
        } else if self.selected || hovered.get() {
            AnyView::new(
                crate::panels::shared::editor_panel_components::EditorPanelIconButton::enabled(
                    ui_icons::action::x(),
                    localized("Close"),
                    {
                        let app = self.app.clone();
                        let path = self.path.clone();
                        move || app.workstation.close_document(&path, false)
                    },
                ),
            )
        } else {
            AnyView::new(EmptyView.frame_width(20.0))
        };
        let selected = self.selected;
        AnyView::new(
            Row::new(
                VerticalAlignment::Center,
                0.0,
                AnyView::new(TupleView::new(vec![AnyView::new(open), close])),
            )
            .frame_height(26.0)
            .on_hover(move |now| hovered.set(now))
            .accessibility(move |semantics| {
                semantics.label = name.clone();
                semantics.state.is_selected = selected;
            })
            .debug_name(&format!("document-tab-{}", self.path)),
        )
    }
}

impl DocumentTab {
    fn confirm_close(&self) -> AnyView {
        struct DirtyTabClose {
            app: Rc<EditorApplication>,
            path: String,
        }
        impl View for DirtyTabClose {
            fn body(&self, scope: &Scope) -> AnyView {
                let open = scope.state(|| false);
                let hovered = scope.state(|| false);
                let indicator = if hovered.get() {
                    AnyView::new(Icon::with_semantic(
                        ui_icons::action::x(),
                        10.0,
                        SemanticColorRef::on_surface_variant(),
                    ))
                } else {
                    AnyView::new(
                        EmptyView
                            .frame_size(6.0, 6.0)
                            .semantic_background(SemanticColorRef::on_surface_variant())
                            .corner_radius(3.0),
                    )
                };
                let trigger = BoxView::new(
                    FlexDirection::Row,
                    Align::Center,
                    Justify::Center,
                    Wrap::NoWrap,
                    0.0,
                    indicator,
                )
                .frame_size(20.0, 20.0)
                .on_hover(move |now| hovered.set(now));
                let discard = Button::title(localized("Don't Save"), {
                    let app = self.app.clone();
                    let path = self.path.clone();
                    move || {
                        open.set(false);
                        app.workstation.close_document(&path, true);
                    }
                })
                .button_style(ghost());
                let save = Button::title(localized("Save"), {
                    let app = self.app.clone();
                    let path = self.path.clone();
                    move || {
                        open.set(false);
                        if app.workstation.save_document(&path) {
                            app.workstation.close_document(&path, false);
                        }
                    }
                })
                .button_style(primary());
                let content = document_column(vec![
                    AnyView::new(
                        Text::new(localized("Save changes before closing?"))
                            .semantic_font(SemanticFontRef::body_strong())
                            .padding(4.0),
                    ),
                    AnyView::new(
                        Text::new(&self.path)
                            .line_limit(Some(2))
                            .semantic_font(SemanticFontRef::caption())
                            .padding(4.0),
                    ),
                    AnyView::new(
                        Row::new(
                            VerticalAlignment::Center,
                            6.0,
                            AnyView::new(TupleView::new(vec![
                                AnyView::new(Spacer::default()),
                                AnyView::new(discard),
                                AnyView::new(save),
                            ])),
                        )
                        .padding(4.0),
                    ),
                ])
                .padding(8.0);
                AnyView::new(
                    Popover::new(trigger, content)
                        .is_presented(open.into())
                        .width(260.0)
                        .surface(PopoverSurface::Content)
                        .overflow(PopoverOverflow::Flip)
                        .trigger_description(PopoverTriggerDescription {
                            label: format!("{} {}", localized("Close"), self.path),
                            value: String::new(),
                            help: None,
                        }),
                )
            }
        }
        AnyView::new(DirtyTabClose {
            app: self.app.clone(),
            path: self.path.clone(),
        })
    }
}

fn document_binding(
    model: &Arc<EditorDocumentWorkspace>,
    path: &str,
    writing: &Rc<DocumentWritingSession>,
    script: Option<(Arc<ScriptWorkspaceModel>, String)>,
) -> Binding<TextBuffer> {
    let read = writing.clone();
    let write = writing.clone();
    let model = model.clone();
    let path = path.to_owned();
    Binding::new(
        move || read.buffer(),
        move |buffer: TextBuffer| {
            let text = buffer.string_value();
            if let Some((workspace, id)) = &script {
                if workspace.select(id) {
                    workspace.update_selected_source(buffer.clone());
                }
            } else {
                model.edit(&path, &text);
            }
            write.accept_buffer(&buffer, text);
        },
    )
}

fn document_column(views: Vec<AnyView>) -> AnyView {
    AnyView::new(BoxView::new(
        FlexDirection::Column,
        Align::Stretch,
        Justify::FlexStart,
        Wrap::NoWrap,
        0.0,
        AnyView::new(TupleView::new(views)),
    ))
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use cove_ui_compose::ViewGraph;
    use cove_ui_compose::scene_core::{ComponentSourceLocation, Node, NodeTree, Recomposer};
    use diffuse_kernel::codable::new_uuid;

    use super::*;

    struct SelectedDocument(ObservedEditorDocuments);

    impl View for SelectedDocument {
        fn body(&self, _scope: &Scope) -> AnyView {
            let snapshot = self.0.snapshot.binding().get();
            let label = snapshot
                .selected_path
                .unwrap_or_else(|| "No file open".into());
            AnyView::new(Button::title(label, || {}))
        }
    }

    fn has_label(node: &Node, label: &str) -> bool {
        node.accessibility()
            .is_some_and(|value| value.label == label)
            || node.children().iter().any(|child| has_label(child, label))
    }

    #[test]
    fn open_and_reveal_update_the_mounted_snapshot() {
        let directory = std::env::temp_dir().join(format!("diffuse-document-{}", new_uuid()));
        std::fs::create_dir(&directory).unwrap();
        std::fs::write(directory.join("notes.md"), "# First\n## Second\n").unwrap();
        let model = Arc::new(EditorDocumentWorkspace::new(&directory));
        let tree = Rc::new(RefCell::new(NodeTree::new()));
        let recomposer = Rc::new(Recomposer::new());
        let graph = Rc::new(ViewGraph::new(tree.clone(), recomposer.clone()));
        graph.install(
            SelectedDocument(ObservedEditorDocuments::new(&model)),
            ComponentSourceLocation::default(),
        );
        graph.compute_layout(200.0, 100.0);
        assert!(has_label(&tree.borrow().root().unwrap(), "No file open"));

        model.reveal_document("notes.md", 8);
        recomposer.commit_all();
        graph.compute_layout(200.0, 100.0);
        assert!(has_label(&tree.borrow().root().unwrap(), "notes.md"));
        let first = model.snapshot().reveal.unwrap();
        assert_eq!(first.character_index, 8);

        model.open("notes.md");
        assert!(model.snapshot().reveal.is_none());
        model.reveal_document("notes.md", 0);
        let second = model.snapshot().reveal.unwrap();
        assert_eq!(second.character_index, 0);
        assert_ne!(first.id, second.id);
        std::fs::remove_dir_all(directory).unwrap();
    }
}
