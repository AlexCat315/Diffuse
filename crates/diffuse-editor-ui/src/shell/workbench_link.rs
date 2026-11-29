//! Allows panel contents to change the layout without owning its controller.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};

use cove_ui_addons::workspace::{
    SubscriptionToken, WorkspaceCommand, WorkspaceController, WorkspacePanelID,
};
use cove_ui_compose::State;
use diffuse_editor_core::application::editor_application::EditorApplication;

pub struct EditorWorkbenchLink {
    app: Weak<EditorApplication>,
    controller: RefCell<Weak<RefCell<WorkspaceController>>>,
    maximized: State<Option<WorkspacePanelID>>,
    subscription: Cell<Option<SubscriptionToken>>,
}

impl EditorWorkbenchLink {
    pub fn new(app: &Rc<EditorApplication>) -> Self {
        Self {
            app: Rc::downgrade(app),
            controller: RefCell::new(Weak::new()),
            maximized: State::new(None),
            subscription: Cell::new(None),
        }
    }

    pub fn attach(&self, controller: &Rc<RefCell<WorkspaceController>>) {
        self.detach();
        self.controller.replace(Rc::downgrade(controller));
        self.maximized
            .set(controller.borrow().maximized_panel_id().cloned());
        let maximized = self.maximized.clone();
        self.subscription
            .set(Some(controller.borrow_mut().subscribe(move |controller| {
                let panel = controller.maximized_panel_id().cloned();
                if maximized.get() != panel {
                    maximized.set(panel);
                }
            })));
    }

    pub fn maximized_panel_id(&self) -> Option<WorkspacePanelID> {
        self.maximized.binding().get()
    }

    pub fn show(&self, id: &str) {
        if let Some(app) = self.app.upgrade() {
            app.show_panel(id);
        }
    }

    pub fn toggle_maximize(&self, id: &str) {
        self.show(id);
        if let Some(controller) = self.controller.borrow().upgrade() {
            controller
                .borrow_mut()
                .dispatch(WorkspaceCommand::ToggleMaximize(id.into()));
        }
    }

    fn detach(&self) {
        if let Some(token) = self.subscription.take()
            && let Some(controller) = self.controller.borrow().upgrade()
            && let Ok(mut controller) = controller.try_borrow_mut()
        {
            controller.unsubscribe(token);
        }
    }
}

impl Drop for EditorWorkbenchLink {
    fn drop(&mut self) {
        self.detach();
    }
}
