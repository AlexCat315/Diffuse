//! Editor command availability and dispatch.

use cove_ui_addons::workspace::{
    WorkspaceCommand, WorkspaceController, WorkspacePanelID, WorkspaceSlotID,
};
use cove_ui_compose::scene_core::{FocusChain, FocusChainHolder, TextEditCommand};

use crate::commands::command::{EditorCommand, EditorPanelArea};

pub struct EditorCommandDispatcher;

impl EditorCommandDispatcher {
    /// Undo/redo follow a focused text field when it owns that operation; a
    /// modal scope blocks every other scene command.
    pub fn is_enabled(command: &EditorCommand, scene_command_enabled: bool) -> bool {
        Self::is_enabled_with_focus(
            command,
            scene_command_enabled,
            FocusChainHolder::current().as_deref(),
        )
    }

    pub fn is_enabled_with_focus(
        command: &EditorCommand,
        scene_command_enabled: bool,
        focus: Option<&FocusChain>,
    ) -> bool {
        if let Some(focus) = focus {
            let text_command = match command {
                EditorCommand::Undo => Some(TextEditCommand::Undo),
                EditorCommand::Redo => Some(TextEditCommand::Redo),
                _ => None,
            };
            if let Some(text_command) = text_command
                && let Some(available) = focus.text_edit_availability(text_command)
            {
                return available;
            }
            if focus.modal_root().is_some() {
                return false;
            }
        }
        scene_command_enabled
    }
}

use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::editor_state::{EditorConsoleSeverity, PlaybackState};

use crate::commands::policy::{EditorPlaybackCommandPolicy, EditorWorkspaceCommandPolicy};
use crate::commands::scene_files::EditorSceneFileCoordinator;
use crate::projects::editor_launch_context::{EditorLaunchBundle, EditorLaunchContext};
use crate::root::root_view_factory::{activate_panel, docked_panel};
use crate::root::workspace::editor_workspace_defaults::EditorWorkspaceDefaults;
use crate::root::workspace::follower::EditorContentFollower;
use crate::shell::sidebar::EditorSidebar;

impl EditorCommandDispatcher {
    /// Commands with an entry point and a live panel in the desktop workbench.
    pub fn is_wired(command: &EditorCommand) -> bool {
        use EditorCommand::*;
        if let ShowPanel(id) | TogglePanel(id) | MaximizePanel(id) = command {
            return matches!(
                id.as_str(),
                "sidebar"
                    | "hierarchy"
                    | "files"
                    | "tasks"
                    | "viewport"
                    | "documents"
                    | "details"
                    | "inspector"
                    | "outline"
                    | "animation"
                    | "source-control"
                    | "console"
                    | "terminal"
            );
        }
        matches!(
            command,
            ShowCommandPalette(_)
                | ShowView(_)
                | ToggleView
                | FocusAssistant
                | OpenFolder
                | ActivateProject(_)
                | CloseProject
                | NewScene
                | OpenScene
                | SaveScene
                | SaveDocument
                | RevertDocument
                | CloseDocument
                | Undo
                | Redo
                | DuplicateSelection
                | DeleteSelection
                | ClearSelection
                | SpawnEntity(_)
                | FrameSelection
                | ShowContent(
                    diffuse_editor_core::state::workspace::content::EditorContent::Files
                        | diffuse_editor_core::state::workspace::content::EditorContent::Scene
                )
                | SetPlaybackState(_)
                | TogglePlayback
                | ToggleTheme
                | RestorePanels
                | ShowProblems
                | ShowSceneSettings
                | TogglePanelArea(_)
                | SaveLayout
                | ResetLayout
                | ReopenClosedPanel
                | BuildProject
                | BuildAndRun
                | RunTask(_)
                | Plugin { .. }
                | OpenSettings
        )
    }

    pub fn handle(
        command: EditorCommand,
        bundle: &EditorLaunchBundle,
        context: &std::rc::Rc<EditorLaunchContext>,
    ) {
        Self::dispatch(command, bundle, context, false);
    }

    pub(crate) fn from_palette(
        command: EditorCommand,
        bundle: &EditorLaunchBundle,
        context: &std::rc::Rc<EditorLaunchContext>,
    ) {
        Self::dispatch(command, bundle, context, true);
    }

    fn dispatch(
        command: EditorCommand,
        bundle: &EditorLaunchBundle,
        context: &std::rc::Rc<EditorLaunchContext>,
        from_palette: bool,
    ) {
        use EditorCommand::*;
        let focus = FocusChainHolder::current();
        let edit = match command {
            Undo => Some(TextEditCommand::Undo),
            Redo => Some(TextEditCommand::Redo),
            _ => None,
        };
        if let Some(edit) = edit
            && !from_palette
            && focus
                .as_ref()
                .is_some_and(|focus| focus.perform_text_edit(edit))
        {
            return;
        }
        let app = &bundle.app;
        let store = &app.store;
        if store.pending_close_request().is_some()
            || (!from_palette
                && focus
                    .as_ref()
                    .is_some_and(|focus| focus.modal_root().is_some()))
            || !EditorWorkspaceCommandPolicy::allows(&command, store.content())
        {
            return;
        }
        match command {
            ShowCommandPalette(scope) => {
                store.dispatch(EditorAction::SetCommandPaletteQuery(
                    cove_ui_compose::primitives::text::TextBuffer::new(scope.prefix()),
                ));
                store.dispatch(EditorAction::SetCommandPaletteVisible(true));
            }
            ShowView(view) => bundle.studio.show(view),
            ToggleView => bundle.studio.toggle_view(),
            FocusAssistant => bundle.studio.focus(),
            Plugin { plugin_id, name } => {
                if let Err(error) = app.run_plugin_command(&plugin_id, &name, None) {
                    app.log_console(
                        "Could not run plugin command",
                        EditorConsoleSeverity::Error,
                        Some(error.to_string()),
                        None,
                        None,
                    );
                }
            }
            ShowProblems => {
                use diffuse_editor_core::state::workspace::editor_workbench_state::EditorOutputTab;
                store.dispatch(EditorAction::SetOutputTab(EditorOutputTab::Problems));
                app.show_panel("console");
            }
            ShowSceneSettings => {
                store.dispatch(EditorAction::SetInspectorSceneSettingsVisible(true));
                app.show_panel("inspector");
            }
            ShowPanel(id) => {
                if id == "inspector" {
                    store.dispatch(EditorAction::SetInspectorSceneSettingsVisible(false));
                }
                app.show_panel(&id);
            }
            MaximizePanel(id) => {
                let requested = id.into();
                let mut controller = bundle.controller.borrow_mut();
                if activate_panel(
                    &requested,
                    &mut controller,
                    &bundle.sidebar,
                    &bundle.registry.borrow(),
                ) {
                    let id = docked_panel(&requested, &controller, &bundle.registry.borrow());
                    controller.dispatch(WorkspaceCommand::ToggleMaximize(id));
                }
            }
            TogglePanel(id) => toggle_panel(bundle, id.into()),
            TogglePanelArea(area) => toggle_panel_area(&mut bundle.controller.borrow_mut(), area),
            RestorePanels => {
                let mut controller = bundle.controller.borrow_mut();
                controller.dispatch(WorkspaceCommand::RestoreMaximized);
                let collapsed: Vec<_> = controller
                    .document()
                    .groups
                    .values()
                    .filter(|group| group.is_collapsed)
                    .map(|group| group.id.clone())
                    .collect();
                for id in collapsed {
                    controller.dispatch(WorkspaceCommand::Expand(id));
                }
            }
            SaveLayout => {
                let (message, severity) = if context.save_workspace_layout(bundle) {
                    ("Workspace layout saved", EditorConsoleSeverity::Info)
                } else {
                    (
                        "Could not save workspace layout",
                        EditorConsoleSeverity::Warning,
                    )
                };
                app.log_console(message, severity, None, None, None);
            }
            ResetLayout => {
                use diffuse_editor_core::state::workspace::content::EditorContent;
                let mut controller = bundle.controller.borrow_mut();
                controller.replace(EditorWorkspaceDefaults::make_document(
                    &bundle.registry.borrow(),
                    EditorContent::Scene,
                ));
                EditorContentFollower::show(
                    EditorContent::Scene,
                    app,
                    &mut controller,
                    &bundle.sidebar,
                    &bundle.registry.borrow(),
                );
            }
            ReopenClosedPanel => {
                let result = bundle
                    .controller
                    .borrow_mut()
                    .dispatch(WorkspaceCommand::ReopenLastClosed);
                if result.did_change {
                    context.save_workspace_layout(bundle);
                } else {
                    app.log_console(
                        "No closed panel to reopen",
                        EditorConsoleSeverity::Warning,
                        None,
                        None,
                        None,
                    );
                }
            }
            OpenFolder => context.request_open_folder(),
            ActivateProject(path) => {
                if let Err(error) = context.activate(&path) {
                    app.log_console(
                        "Could not open project",
                        EditorConsoleSeverity::Error,
                        Some(error.to_string()),
                        None,
                        None,
                    );
                }
            }
            CloseProject => app.request_close_project(),
            NewScene => app.request_new_scene(),
            OpenScene => EditorSceneFileCoordinator::request_open(app),
            SaveScene => {
                app.save_scene_manifest();
            }
            SaveDocument => {
                if let Some(path) = app.workstation.documents.selected_path() {
                    app.save_document_formatting(&path);
                }
            }
            RevertDocument => {
                if let Some(path) = app.workstation.documents.selected_path() {
                    app.workstation.revert_document(&path);
                }
            }
            CloseDocument => {
                if let Some(path) = app.workstation.documents.selected_path() {
                    app.workstation.close_document(&path, false);
                }
            }
            Undo => {
                app.undo();
            }
            Redo => {
                app.redo();
            }
            DuplicateSelection if store.playback_state() == PlaybackState::Stopped => {
                if let Some(id) = store
                    .selected_entity_id()
                    .filter(|id| !app.scene.is_entity_locked(*id))
                    && let Some(id) = app.scene.duplicate_entity(id)
                {
                    store.dispatch(EditorAction::SetSelectedEntity(Some(id)));
                }
            }
            DeleteSelection if store.playback_state() == PlaybackState::Stopped => {
                let selected = store.selected_entity_ids();
                if !selected.is_empty()
                    && selected.iter().all(|id| !app.scene.is_entity_locked(*id))
                    && app.scene.delete_entities(&selected)
                {
                    store.dispatch(EditorAction::SetSelectedEntity(None));
                }
            }
            ClearSelection => store.dispatch(EditorAction::SetSelectedEntity(None)),
            SpawnEntity(template) if store.playback_state() == PlaybackState::Stopped => {
                if let Some(id) = app.scene.spawn_entity_default(template) {
                    store.dispatch(EditorAction::SetSelectedEntity(Some(id)));
                }
            }
            FrameSelection => app
                .scene
                .frame_entities_default(&store.selected_entity_ids()),
            ShowContent(content) => {
                EditorContentFollower::show(
                    content,
                    app,
                    &mut bundle.controller.borrow_mut(),
                    &bundle.sidebar,
                    &bundle.registry.borrow(),
                );
            }
            SetPlaybackState(next) => {
                if EditorPlaybackCommandPolicy::can_transition(store.playback_state(), next) {
                    app.apply_playback_state(next);
                }
            }
            TogglePlayback => {
                let next = EditorPlaybackCommandPolicy::toggle_target(store.playback_state());
                if EditorPlaybackCommandPolicy::can_transition(store.playback_state(), next) {
                    app.apply_playback_state(next);
                }
            }
            ToggleTheme => {
                use diffuse_editor_core::state::editor_state::EditorThemeMode;
                let mode = if store.presentation().theme_mode == EditorThemeMode::Dark {
                    EditorThemeMode::Light
                } else {
                    EditorThemeMode::Dark
                };
                store.dispatch(EditorAction::SetThemeMode(mode));
            }
            BuildProject => app.request_project_export(false),
            BuildAndRun => app.request_project_export(true),
            RunTask(kind) => {
                use diffuse_editor_core::tasks::results::TaskKind;
                if app.workstation.tasks.snapshot().is_available() {
                    if kind == TaskKind::Test {
                        app.workstation.tasks.test(None);
                    } else {
                        app.workstation.tasks.build();
                    }
                }
            }
            OpenSettings => context.open_settings_window(app),
            _ => {}
        }
        app.request_display_refresh();
    }
}

fn toggle_panel(bundle: &EditorLaunchBundle, requested: WorkspacePanelID) {
    let mut controller = bundle.controller.borrow_mut();
    let id = docked_panel(&requested, &controller, &bundle.registry.borrow());
    let displaying_sidebar_view = requested == id || bundle.sidebar.selection() == requested;
    if (id.as_str() != EditorSidebar::PANEL_ID || displaying_sidebar_view)
        && controller.maximized_panel_id().is_none()
        && let Some(group) = controller.document().group_containing(&id)
        && group.active_panel_id.as_ref() == Some(&id)
        && !group.is_collapsed
    {
        let group_id = group.id.clone();
        if controller
            .dispatch(WorkspaceCommand::Collapse(group_id))
            .did_change
        {
            return;
        }
    }
    activate_panel(
        &requested,
        &mut controller,
        &bundle.sidebar,
        &bundle.registry.borrow(),
    );
}

fn toggle_panel_area(controller: &mut WorkspaceController, area: EditorPanelArea) {
    let slot = match area {
        EditorPanelArea::Leading => WorkspaceSlotID::leading(),
        EditorPanelArea::Trailing => WorkspaceSlotID::trailing(),
        EditorPanelArea::Bottom => WorkspaceSlotID::bottom(),
    };
    let Some(layout) = controller
        .document()
        .slots
        .get(&slot)
        .and_then(|slot| slot.layout.as_ref())
    else {
        return;
    };
    let groups = layout.leaf_group_ids();
    let showing = groups.iter().any(|id| {
        controller
            .document()
            .groups
            .get(id)
            .is_some_and(|group| !group.is_collapsed)
    });
    controller.dispatch(WorkspaceCommand::RestoreMaximized);
    for id in groups {
        controller.dispatch(if showing {
            WorkspaceCommand::Collapse(id)
        } else {
            WorkspaceCommand::Expand(id)
        });
    }
}
