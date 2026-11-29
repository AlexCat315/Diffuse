//! Observes a plugin view session and keeps the last usable tree on error.

use std::rc::Rc;
use std::sync::Arc;

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::primitives::feedback::Spinner;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::scene_core::{Align, FlexDirection, Justify, State, Wrap};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, EmptyView, LayoutDebugExt, Row, Scope, TupleView, VerticalAlignment, View,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::contributions::workbench::contributed::WorkbenchCatalog;
use diffuse_editor_core::contributions::workbench::surfaces::WorkbenchSession;
use diffuse_editor_core::contributions::workbench::view_session::{
    PluginContentSource, PluginViewSession,
};

use super::renderer::PluginNodeRenderer;

pub(crate) struct ObservedWorkbenchCatalog {
    workbench: Arc<WorkbenchSession>,
    revision: State<u64>,
    token: u64,
}

impl ObservedWorkbenchCatalog {
    pub fn new(workbench: &Arc<WorkbenchSession>) -> Self {
        let revision = State::new(0u64);
        let invalidation = revision.clone();
        let token = workbench.register_observer(Arc::new(move || {
            invalidation.update(|value| *value = value.wrapping_add(1));
        }));
        Self {
            workbench: workbench.clone(),
            revision,
            token,
        }
    }

    pub fn snapshot(&self) -> WorkbenchCatalog {
        self.revision.binding().get();
        self.workbench.catalog()
    }
}

impl Drop for ObservedWorkbenchCatalog {
    fn drop(&mut self) {
        self.workbench.unregister_observer(self.token);
    }
}

/// Resolves and starts a contributed panel's session when it mounts.
pub(crate) struct PluginPanelView {
    pub app: Rc<EditorApplication>,
    pub id: String,
}

impl View for PluginPanelView {
    fn body(&self, scope: &Scope) -> AnyView {
        let catalog = scope
            .state(|| Rc::new(ObservedWorkbenchCatalog::new(self.app.workbench())))
            .get();
        match catalog.snapshot().panel(&self.id) {
            Some(panel) => AnyView::new(PluginView::new(self.app.panel_view_session(panel))),
            None => AnyView::new(EmptyView),
        }
    }
}

pub struct PluginView {
    session: Arc<PluginViewSession>,
    revision: State<u64>,
    token: u64,
}

impl PluginView {
    pub fn new(session: Arc<PluginViewSession>) -> Self {
        let revision = State::new(0u64);
        let invalidation = revision.clone();
        let token = session.register_observer(Arc::new(move || {
            invalidation.update(|value| *value = value.wrapping_add(1));
        }));
        Self {
            session,
            revision,
            token,
        }
    }
}

impl Drop for PluginView {
    fn drop(&mut self) {
        self.session.unregister_observer(self.token);
    }
}

impl View for PluginView {
    fn body(&self, _scope: &Scope) -> AnyView {
        self.revision.binding().get();
        let snapshot = self.session.snapshot();
        let debug_name = match self.session.source() {
            PluginContentSource::Panel(panel) => format!("plugin-panel-{}", panel.id),
            PluginContentSource::Document(view, _) => format!("plugin-document-{}", view.id),
        };
        let mut children = Vec::new();
        if let Some(failure) = &snapshot.failure {
            let error = SemanticColorRef::error();
            children.push(AnyView::new(
                Row::new(
                    VerticalAlignment::Center,
                    8.0,
                    AnyView::new(TupleView::new(vec![
                        AnyView::new(Icon::with_semantic(
                            ui_icons::status::alert_triangle(),
                            12.0,
                            error.clone(),
                        )),
                        AnyView::new(
                            Text::new(failure)
                                .line_limit(Some(2))
                                .semantic_font(SemanticFontRef::caption())
                                .semantic_foreground(error.clone())
                                .flex(1.0)
                                .frame_min_width(0.0),
                        ),
                    ])),
                )
                .padding_edges(12.0, 6.0)
                .semantic_background(error.opacity(0.1))
                .debug_name("plugin-view-failure"),
            ));
        }
        if let Some(tree) = &snapshot.ui {
            children.push(AnyView::new(
                PluginNodeRenderer(self.session.clone())
                    .render(tree)
                    .flex(1.0)
                    .frame(None, None, Some(0.0), Some(0.0), None, None),
            ));
        } else if snapshot.failure.is_none() {
            children.push(AnyView::new(
                BoxView::new(
                    FlexDirection::Column,
                    Align::Center,
                    Justify::Center,
                    Wrap::NoWrap,
                    0.0,
                    AnyView::new(Spinner::new().size(12.0)),
                )
                .fill_width()
                .flex(1.0),
            ));
        }
        AnyView::new(
            BoxView::new(
                FlexDirection::Column,
                Align::Stretch,
                Justify::FlexStart,
                Wrap::NoWrap,
                0.0,
                AnyView::new(TupleView::new(children)),
            )
            .frame(None, None, Some(0.0), Some(0.0), None, None)
            .debug_name(&debug_name),
        )
    }
}
