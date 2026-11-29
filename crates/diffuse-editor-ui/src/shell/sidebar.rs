//! Sidebar selection and presentation from `Editor/Sources/EditorUI/Shell/Sidebar.swift`.

use std::cell::RefCell;
use std::rc::Rc;

use cove_ui_addons::workspace::{
    WorkspacePanelDescriptor, WorkspacePanelID, WorkspacePanelRegistry, WorkspaceSlotID,
};
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt};
use cove_ui_compose::scene_core::{
    Align, FlexDirection, Justify, ObservableObject, ObservablePublisher, Wrap,
};
use cove_ui_compose::{
    AnyView, BoxView, DynamicField, LayoutDebugExt, Observed, Scope, TupleView, View,
};

/// A project's sidebar shares its selection between the rail and the pane.
pub struct EditorSidebar {
    selection: RefCell<WorkspacePanelID>,
    publisher: ObservablePublisher,
}

impl Default for EditorSidebar {
    fn default() -> Self {
        Self {
            selection: RefCell::new("hierarchy".into()),
            publisher: ObservablePublisher::default(),
        }
    }
}

impl EditorSidebar {
    pub const PANEL_ID: &'static str = "sidebar";

    pub fn is_view(descriptor: &WorkspacePanelDescriptor) -> bool {
        descriptor.default_slot == WorkspaceSlotID::leading()
            && descriptor.panel.id.as_str() != Self::PANEL_ID
    }

    pub fn selection(&self) -> WorkspacePanelID {
        self.selection.borrow().clone()
    }

    pub fn select(&self, id: WorkspacePanelID) {
        if *self.selection.borrow() != id {
            self.selection.replace(id);
            self.publisher.send();
        }
    }
}

impl ObservableObject for EditorSidebar {
    fn register_observer(&self, handler: Rc<dyn Fn()>) -> u64 {
        self.publisher.register_observer(handler)
    }

    fn unregister_observer(&self, token: u64) {
        self.publisher.unregister_observer(token);
    }
}

pub struct EditorSidebarPane {
    registry: Rc<WorkspacePanelRegistry>,
    selection: Observed<EditorSidebar, WorkspacePanelID>,
}

impl EditorSidebarPane {
    pub fn new(sidebar: Rc<EditorSidebar>, registry: Rc<WorkspacePanelRegistry>) -> Self {
        Self {
            registry,
            selection: Observed::new(sidebar, EditorSidebar::selection),
        }
    }
}

impl View for EditorSidebarPane {
    fn body(&self, _scope: &Scope) -> AnyView {
        let id = self.selection.get();
        let content = self
            .registry
            .descriptor(&id)
            .into_iter()
            .map(|panel| {
                AnyView::new(panel.make().flex(1.0).frame(
                    None,
                    None,
                    Some(0.0),
                    Some(0.0),
                    None,
                    None,
                ))
            })
            .collect();
        AnyView::new(
            BoxView::new(
                FlexDirection::Column,
                Align::Stretch,
                Justify::FlexStart,
                Wrap::NoWrap,
                0.0,
                AnyView::new(TupleView::new(content)),
            )
            .flex(1.0)
            .frame(None, None, Some(0.0), Some(0.0), None, None)
            .debug_name(&format!("editor-sidebar-{}", id.as_str())),
        )
    }

    fn dynamic_properties(&self) -> Vec<DynamicField> {
        vec![self.selection.dynamic_field("selection")]
    }
}
