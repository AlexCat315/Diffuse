//! Chooses a document's text editor or its contributed package view.

use std::rc::Rc;

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt};
use cove_ui_compose::scene_core::{Align, FlexDirection, Justify, Wrap};
use cove_ui_compose::{AnyView, BoxView, Scope, TupleView, View, ViewExt};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::contributions::workbench::placements::ContributedDocumentView;

use crate::panels::plugins::host::PluginView;

use super::writing::bar::DocumentWritingStatus;
use super::writing::bridge::DocumentWritingSession;

pub(super) struct DocumentContent {
    pub app: Rc<EditorApplication>,
    pub path: String,
    pub writing: Rc<DocumentWritingSession>,
    pub active_view: Option<ContributedDocumentView>,
    pub editor: AnyView,
}

impl View for DocumentContent {
    fn body(&self, _scope: &Scope) -> AnyView {
        let children = if let Some(view) = &self.active_view {
            let session = self.app.document_view_session(view, &self.path);
            let key = session.source().key();
            vec![AnyView::new(PluginView::new(session).id(key).flex(1.0))]
        } else {
            vec![
                AnyView::new(self.editor.clone().id(self.path.clone()).flex(1.0)),
                AnyView::new(DocumentWritingStatus(self.writing.clone())),
            ]
        };
        AnyView::new(
            BoxView::new(
                FlexDirection::Column,
                Align::Stretch,
                Justify::FlexStart,
                Wrap::NoWrap,
                0.0,
                AnyView::new(TupleView::new(children)),
            )
            .frame(None, None, Some(0.0), Some(0.0), None, None),
        )
    }
}
