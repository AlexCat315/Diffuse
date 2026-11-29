//! Center content routing from `Editor/Sources/EditorUI/Root/Workspace/Follower.swift`.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use cove_runtime::scene::UIWorkSchedulerHolder;
use cove_ui_addons::workspace::{
    SubscriptionToken, WorkspaceController, WorkspacePanelID, WorkspacePanelRegistry,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::workspace::content::EditorContent;

use crate::root::root_view_factory::activate_panel;
use crate::shell::sidebar::EditorSidebar;

pub struct EditorContentFollower;

impl EditorContentFollower {
    pub const SCENE_TOOLS: [&'static str; 2] = ["animation", "render-pipeline"];

    pub fn panel(content: EditorContent) -> WorkspacePanelID {
        match content {
            EditorContent::Scene => "viewport",
            EditorContent::Files => "documents",
            EditorContent::Timeline => "media",
        }
        .into()
    }

    pub fn is_content_panel(id: &WorkspacePanelID) -> bool {
        EditorContent::ALL
            .into_iter()
            .any(|content| Self::panel(content) == *id)
    }

    pub fn is_placed_by_content(id: &WorkspacePanelID) -> bool {
        Self::is_content_panel(id) || Self::SCENE_TOOLS.contains(&id.as_str())
    }

    pub fn swap(id: &WorkspacePanelID, controller: &mut WorkspaceController) -> bool {
        let mut document = controller.document().clone();
        if document.group_containing(id).is_some() || !document.panels.contains_key(id) {
            return false;
        }
        let Some(group) = document
            .groups
            .values_mut()
            .find(|group| group.panels.iter().any(Self::is_content_panel))
        else {
            return false;
        };
        let mut inserted = false;
        group.panels.retain_mut(|panel| {
            if !Self::is_content_panel(panel) {
                return true;
            }
            *panel = id.clone();
            !std::mem::replace(&mut inserted, true)
        });
        group
            .pinned_panel_ids
            .retain(|panel| group.panels.contains(panel));
        group.active_panel_id = Some(id.clone());
        controller.replace(document);
        true
    }

    pub fn follow(
        controller: &Rc<RefCell<WorkspaceController>>,
        app: &Rc<EditorApplication>,
        sidebar: &Rc<EditorSidebar>,
    ) -> SubscriptionToken {
        Self::update(app, &mut controller.borrow_mut(), sidebar, None);
        let weak_controller = Rc::downgrade(controller);
        let app = Rc::downgrade(app);
        let sidebar = Rc::downgrade(sidebar);
        let queued = Rc::new(Cell::new(false));
        let update = Rc::new({
            let app = app.clone();
            let queued = queued.clone();
            move || {
                queued.set(false);
                if let (Some(controller), Some(app), Some(sidebar)) =
                    (weak_controller.upgrade(), app.upgrade(), sidebar.upgrade())
                {
                    Self::update(&app, &mut controller.borrow_mut(), &sidebar, None);
                }
            }
        });
        controller.borrow_mut().subscribe(move |controller| {
            if let Some(app) = app.upgrade()
                && Self::content(controller, app.store.content()) != app.store.content()
                && !queued.replace(true)
            {
                // The controller is still borrowed during dispatch.
                UIWorkSchedulerHolder::schedule(update.clone());
            }
        })
    }

    pub fn show(
        content: EditorContent,
        app: &EditorApplication,
        controller: &mut WorkspaceController,
        sidebar: &EditorSidebar,
        registry: &WorkspacePanelRegistry,
    ) -> bool {
        if !activate_panel(&Self::panel(content), controller, sidebar, registry) {
            return false;
        }
        Self::update(app, controller, sidebar, Some(content));
        true
    }

    fn update(
        app: &EditorApplication,
        controller: &mut WorkspaceController,
        sidebar: &EditorSidebar,
        preferred: Option<EditorContent>,
    ) {
        let current = app.store.content();
        let next = Self::content(controller, preferred.unwrap_or(current));
        if next == current {
            return;
        }
        app.store.dispatch(EditorAction::SetContent(next));
        Self::place_scene_tools(next, controller);
        if sidebar.selection() == Self::sidebar_view(current) {
            sidebar.select(Self::sidebar_view(next));
        }
    }

    pub fn sidebar_view(content: EditorContent) -> WorkspacePanelID {
        if content == EditorContent::Scene {
            "hierarchy"
        } else {
            "files"
        }
        .into()
    }

    fn place_scene_tools(content: EditorContent, controller: &mut WorkspaceController) {
        let mut document = controller.document().clone();
        if content == EditorContent::Scene {
            let Some(console) = document.group_containing(&"console".into()) else {
                return;
            };
            let group_id = console.id.clone();
            let missing: Vec<_> = Self::SCENE_TOOLS
                .into_iter()
                .map(WorkspacePanelID::from)
                .filter(|id| {
                    document.panels.contains_key(id) && document.group_containing(id).is_none()
                })
                .collect();
            if let Some(group) = document.groups.get_mut(&group_id) {
                group.panels.extend(missing);
            }
        } else {
            for group in document.groups.values_mut() {
                group
                    .panels
                    .retain(|panel| !Self::SCENE_TOOLS.contains(&panel.as_str()));
                group
                    .pinned_panel_ids
                    .retain(|panel| group.panels.contains(panel));
                if group
                    .active_panel_id
                    .as_ref()
                    .is_some_and(|id| Self::SCENE_TOOLS.contains(&id.as_str()))
                {
                    group.active_panel_id = group.panels.first().cloned();
                }
            }
        }
        if document != *controller.document() {
            controller.replace(document);
        }
    }

    pub fn content(controller: &WorkspaceController, current: EditorContent) -> EditorContent {
        let visible = EditorContent::ALL.into_iter().filter(|content| {
            let id = Self::panel(*content);
            if let Some(maximized) = controller.maximized_panel_id() {
                return maximized == &id;
            }
            controller
                .document()
                .group_containing(&id)
                .is_some_and(|group| {
                    group.active_panel_id.as_ref() == Some(&id) && !group.is_collapsed
                })
        });
        visible
            .clone()
            .find(|content| controller.focused_panel_id() == Some(&Self::panel(*content)))
            .or_else(|| visible.clone().find(|content| *content == current))
            .or_else(|| visible.into_iter().next())
            .unwrap_or(current)
    }
}
