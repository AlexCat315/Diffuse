//! Properties or document outline according to the workbench content.

use std::rc::Rc;

use cove_ui_compose::{AnyView, Scope, View};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::state::workspace::content::EditorContent;

use crate::panels::documents::writing::outline::DocumentOutlinePanel;
use crate::panels::inspector::inspector_panel::InspectorPanel;

#[derive(Clone)]
pub struct EditorDetailsPanel {
    app: Rc<EditorApplication>,
    properties: InspectorPanel,
    outline: AnyView,
}

impl EditorDetailsPanel {
    pub fn new(app: Rc<EditorApplication>) -> Self {
        Self {
            properties: InspectorPanel::new(app.clone()),
            outline: AnyView::new(DocumentOutlinePanel::new(app.clone())),
            app,
        }
    }
}

impl View for EditorDetailsPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        if self.app.store.content() == EditorContent::Files {
            self.outline.clone()
        } else {
            AnyView::new(self.properties.clone())
        }
    }
}
