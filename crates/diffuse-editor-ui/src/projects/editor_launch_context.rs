//! Project, engine and window lifecycle from EditorLaunchContext.swift.

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::time::Duration;

use crate::ai::command_palette_overlay::EditorRecentCommands;
use crate::ai::surface::{EditorAssistantSurface, EditorStudioView};
use crate::commands::catalog::{EditorCommandCatalog, EditorCommandContext, EditorCommandItem};
use crate::commands::dispatcher::EditorCommandDispatcher;
use crate::localization::localized;
use crate::panels::terminal::shell::EditorTerminal;
use crate::root::chrome::settings_window_root::EditorSettingsWindowRoot;
use crate::shell::menu::native::EditorNativeMenuBuilder;
use crate::shell::notifications::EditorNotifications;
use cove_graphics::rhi::Device;
use cove_logging::{Level, LogEvent, LogSystem};
use cove_platform::WindowId;
use cove_runtime::PlatformEventBridge;
use cove_runtime::scene::{LocalInvalidationHandle, UIWorkSchedulerHolder};
use cove_ui::hosts::AppDisplayHandle;
use cove_ui::hosts::desktop::display::AppAuxiliaryWindowRequest;
use cove_ui_addons::workspace::{
    SubscriptionToken as WorkspaceSubscriptionToken, WorkspaceController, WorkspacePanelID,
    WorkspacePanelRegistry,
};
use cove_ui_compose::scene_core::{ObservableObject, ObservablePublisher};
use cove_ui_compose::{AnyView, State};
use diffuse_editor_core::application::editor_application::{
    EditorApplication, EditorApplicationOptions,
};
use diffuse_editor_core::assets::asset_catalog::EditorViewportDropTarget;
use diffuse_editor_core::contributions::workbench::contributed::ContributedPanel;
use diffuse_editor_core::editing::viewport::editor_viewport_frame_drive::EditorViewportFrameDrive;
use diffuse_editor_core::editing::viewport::editor_viewport_input_controller::EditorViewportInputController;
use diffuse_editor_core::localization::EditorLocalizationPreferences;
use diffuse_editor_core::projects::editor_project_lifecycle::EditorProjectLifecycle;
use diffuse_editor_core::projects::editor_scratch_workspace::EditorScratchWorkspace;
use diffuse_editor_core::rendering::hud::in_game_ui_host::InGameUIHost;
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::editor_state::{EditorConsoleSeverity, EditorPendingCloseRequest};
use diffuse_editor_core::state::editor_store::SubscriptionToken;
use diffuse_editor_core::state::workspace::content::EditorContent;
use diffuse_editor_core::state::workspace::editor_workbench_state::EditorViewportMode;

use super::frame_cadence::EditorFrameCadence;
use super::project_list::EditorProjectList;
use crate::root::root_view_factory::{
    EditorShellState, WorkspaceLayoutPersistence, activate_panel, make_workspace_registry,
    reconciled_workspace_document, sync_contributed_panels,
};
use crate::root::workspace::follower::EditorContentFollower;
use crate::shell::sidebar::EditorSidebar;

type LaunchError = Box<dyn Error>;

thread_local! {
    static CURRENT: RefCell<Weak<EditorLaunchContext>> = const { RefCell::new(Weak::new()) };
}

pub fn has_current() -> bool {
    EditorLaunchContext::current().is_some()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorProjectEntry {
    pub directory: String,
    pub name: String,
}

pub struct EditorLaunchBundle {
    pub app: Rc<EditorApplication>,
    pub controller: Rc<RefCell<WorkspaceController>>,
    pub registry: RefCell<WorkspacePanelRegistry>,
    pub(crate) registry_revision: State<u64>,
    pub(crate) layout_revision: State<u64>,
    contribution_generation: Cell<u64>,
    contributed_panels: RefCell<BTreeMap<WorkspacePanelID, ContributedPanel>>,
    pub sidebar: Rc<EditorSidebar>,
    pub(crate) studio: Rc<EditorAssistantSurface>,
    pub(crate) recent_commands: EditorRecentCommands,
    terminal: Rc<EditorTerminal>,
    window_preferences: Cell<Option<SubscriptionToken>>,
    content_subscription: WorkspaceSubscriptionToken,
    layout_subscription: Cell<Option<WorkspaceSubscriptionToken>>,
}

impl EditorLaunchBundle {
    fn update_contributed_panels(&self) {
        let generation = self.app.workbench().catalog_generation();
        if self.contribution_generation.replace(generation) == generation {
            return;
        }
        let next_document = {
            let mut registry = self.registry.borrow_mut();
            if !sync_contributed_panels(
                &self.app,
                &mut registry,
                &mut self.contributed_panels.borrow_mut(),
            ) {
                return;
            }
            reconciled_workspace_document(self.controller.borrow().document().clone(), &registry)
        };
        let mut controller = self.controller.borrow_mut();
        if *controller.document() != next_document {
            controller.replace(next_document);
        }
        self.registry_revision
            .update(|revision| *revision = revision.wrapping_add(1));
    }
}

pub struct EditorLaunchContext {
    pub events: PlatformEventBridge,
    pub in_game_ui: InGameUIHost,
    render_device: Arc<Device>,
    projects: RefCell<Vec<EditorProjectEntry>>,
    active_directory: RefCell<Option<String>>,
    open_failure: RefCell<Option<String>>,
    loaded: RefCell<BTreeMap<String, Rc<EditorLaunchBundle>>>,
    display: RefCell<Option<AppDisplayHandle>>,
    background_display: RefCell<Option<LocalInvalidationHandle>>,
    close_answered: RefCell<BTreeSet<String>>,
    frame_cadence: RefCell<EditorFrameCadence>,
    should_expand: Cell<bool>,
    settings_window: Cell<Option<WindowId>>,
    last_native_menu: RefCell<Option<(String, EditorContent, u64)>>,
    shell_state: RefCell<Option<EditorShellState>>,
    workspace_layout: WorkspaceLayoutPersistence,
    state_directory: PathBuf,
    watch_plugins: bool,
    review_plugin: RefCell<Option<String>>,
    publisher: ObservablePublisher,
}

impl EditorLaunchContext {
    pub fn new(
        render_device: Arc<Device>,
        in_game_ui: InGameUIHost,
        state_directory: PathBuf,
        settings_requested: bool,
        watch_plugins: bool,
        review_plugin: Option<String>,
    ) -> Rc<Self> {
        let shell_state = EditorShellState::load(&state_directory);
        if let Some(state) = &shell_state {
            EditorLocalizationPreferences::set_language(state.language);
        }
        let context = Rc::new(Self {
            events: PlatformEventBridge::default(),
            in_game_ui,
            render_device,
            projects: RefCell::default(),
            active_directory: RefCell::default(),
            open_failure: RefCell::default(),
            loaded: RefCell::default(),
            display: RefCell::default(),
            background_display: RefCell::default(),
            close_answered: RefCell::default(),
            frame_cadence: RefCell::default(),
            should_expand: Cell::new(!settings_requested),
            settings_window: Cell::new(None),
            last_native_menu: RefCell::default(),
            shell_state: RefCell::new(shell_state),
            workspace_layout: WorkspaceLayoutPersistence::new(&state_directory),
            state_directory,
            watch_plugins,
            review_plugin: RefCell::new(review_plugin),
            publisher: ObservablePublisher::default(),
        });
        CURRENT.with(|current| current.replace(Rc::downgrade(&context)));
        context
    }

    pub fn current() -> Option<Rc<Self>> {
        CURRENT.with(|current| current.borrow().upgrade())
    }

    pub fn projects(&self) -> Vec<EditorProjectEntry> {
        self.projects.borrow().clone()
    }

    pub fn active_directory(&self) -> Option<String> {
        self.active_directory.borrow().clone()
    }

    pub fn open_failure(&self) -> Option<String> {
        self.open_failure.borrow().clone()
    }

    pub fn shell_state(&self) -> Option<EditorShellState> {
        self.shell_state.borrow().clone()
    }

    pub fn bundle(&self) -> Option<Rc<EditorLaunchBundle>> {
        self.active_directory()
            .and_then(|path| self.bundle_for(&path))
    }

    pub fn bundle_for(&self, directory: &str) -> Option<Rc<EditorLaunchBundle>> {
        self.loaded.borrow().get(directory).cloned()
    }

    fn loaded_bundles(&self) -> Vec<Rc<EditorLaunchBundle>> {
        let mut loaded = self.loaded.borrow().clone();
        let mut ordered = self
            .projects
            .borrow()
            .iter()
            .filter_map(|entry| loaded.remove(&entry.directory))
            .collect::<Vec<_>>();
        ordered.extend(loaded.into_values());
        ordered
    }

    pub fn restore_projects(self: &Rc<Self>, front: Option<&str>) {
        let saved = EditorProjectList::load();
        let projects = saved
            .paths
            .into_iter()
            .filter(|path| !EditorScratchWorkspace::is_scratch(Path::new(path)))
            .filter_map(|path| EditorProjectLifecycle::inspect(Path::new(&path), false).ok())
            .map(|location| EditorProjectEntry {
                name: location.name(),
                directory: location.directory.to_string_lossy().into_owned(),
            })
            .collect();
        self.projects.replace(projects);
        if let Some(front) = front {
            match self.open_project(front) {
                Ok(()) => return,
                Err(error) => self.report_open_error(front, &*error),
            }
        }
        let mut candidates = self.projects();
        if let Some(preferred) = saved.active
            && let Some(index) = candidates
                .iter()
                .position(|entry| entry.directory == preferred)
        {
            candidates.rotate_left(index);
        }
        for entry in candidates {
            match self.activate(&entry.directory) {
                Ok(()) => break,
                Err(error) => {
                    self.report_open_error(&entry.directory, &*error);
                    self.projects
                        .borrow_mut()
                        .retain(|project| project.directory != entry.directory);
                }
            }
        }
        if self.active_directory().is_none() {
            self.open_scratch_workspace();
        }
        self.persist();
        self.publish();
    }

    pub fn open_project(self: &Rc<Self>, directory: &str) -> Result<(), LaunchError> {
        let location = EditorProjectLifecycle::adopt(Path::new(directory))?;
        let path = location.directory.to_string_lossy().into_owned();
        if !self
            .projects
            .borrow()
            .iter()
            .any(|entry| entry.directory == path)
            && !EditorScratchWorkspace::is_scratch(&location.directory)
        {
            self.projects.borrow_mut().push(EditorProjectEntry {
                directory: path.clone(),
                name: location.name(),
            });
        }
        if let Err(error) = self.activate(&path) {
            if self.bundle_for(&path).is_none() {
                self.projects
                    .borrow_mut()
                    .retain(|entry| entry.directory != path);
            }
            self.persist();
            self.publish();
            return Err(error);
        }
        Ok(())
    }

    pub fn request_open_folder(self: &Rc<Self>) {
        let display = self.display.borrow().clone();
        let Some(display) = display else { return };
        let current = self.active_directory();
        let context = Rc::downgrade(self);
        display.request_open_folder(
            current.as_deref(),
            Box::new(move |path| {
                if let (Some(context), Some(path)) = (context.upgrade(), path)
                    && let Err(error) = context.open_project(&path)
                {
                    context.report_open_error(&path, &*error);
                    context.publish();
                }
            }),
        );
    }

    pub fn open_scratch_workspace(self: &Rc<Self>) -> bool {
        let result = (|| {
            let path = EditorScratchWorkspace::prepare()?;
            self.activate(&path.to_string_lossy())
        })();
        if let Err(error) = result {
            self.report_open_error("Untitled Workspace", &*error);
            self.publish();
            return false;
        }
        true
    }

    pub fn activate(self: &Rc<Self>, directory: &str) -> Result<(), LaunchError> {
        let previous = self.bundle();
        if let Some(previous) = &previous {
            if previous.app.project_directory == directory {
                return Ok(());
            }
            self.save_workspace_layout(previous);
        }
        let next = match self.bundle_for(directory) {
            Some(bundle) => bundle,
            None => {
                let bundle = self.make_bundle(directory)?;
                self.loaded
                    .borrow_mut()
                    .insert(directory.to_owned(), bundle.clone());
                bundle
            }
        };
        if let Some(previous) = previous {
            previous.app.stop_mcp_bridge();
            previous
                .app
                .enqueue_viewport_input(cove_platform::InputEvent::WindowFocusLost);
        }
        if let Some(window) = self.settings_window.take()
            && let Some(display) = self.display.borrow().as_ref()
        {
            display.close_window(window);
        }
        EditorViewportInputController::shared().reset();
        EditorViewportDropTarget::set_frame(None);
        self.active_directory.replace(Some(directory.to_owned()));
        next.update_contributed_panels();
        self.workspace_layout
            .schedule(next.controller.borrow().document());
        self.open_failure.replace(None);
        let state = self.shell_state.borrow().clone();
        if let Some(state) = state {
            state.apply(&next.app);
        }
        if let Err(error) = next.app.start_mcp_bridge() {
            next.app.log_console(
                "MCP bridge failed to start",
                EditorConsoleSeverity::Warning,
                Some(error.to_string()),
                None,
                None,
            );
        }
        if let Some(path) = self.review_plugin.borrow_mut().take() {
            next.app.inspect_plugin_for_management(Path::new(&path));
        }
        if let Some(display) = self.display.borrow().as_ref() {
            display.set_vsync_enabled(next.app.store.vsync_mode().is_enabled());
        }
        self.refresh_native_menu();
        self.persist();
        self.publish();
        Ok(())
    }

    pub fn close_project(self: &Rc<Self>, directory: &str) {
        let front = self.active_directory().as_deref() == Some(directory);
        let Some(index) = self
            .projects
            .borrow()
            .iter()
            .position(|entry| entry.directory == directory)
        else {
            return;
        };
        let bundle = self.loaded.borrow_mut().remove(directory);
        if let Some(bundle) = bundle {
            if front {
                self.save_shell_state(&bundle.app);
                self.save_workspace_layout(&bundle);
            }
            self.teardown(&bundle);
        }
        self.projects.borrow_mut().remove(index);
        if front {
            self.active_directory.take();
            EditorViewportDropTarget::set_frame(None);
            let mut candidates = self.projects();
            let index = index.min(candidates.len());
            candidates.rotate_left(index);
            for entry in candidates {
                if self.activate(&entry.directory).is_ok() {
                    break;
                }
            }
            if self.active_directory().is_none() {
                self.open_scratch_workspace();
            }
        }
        self.persist();
        self.publish();
    }

    fn make_bundle(
        self: &Rc<Self>,
        directory: &str,
    ) -> Result<Rc<EditorLaunchBundle>, LaunchError> {
        let preferences = self.shell_state.borrow().clone();
        let app = EditorApplication::with_options(
            directory.to_owned(),
            EditorApplicationOptions {
                render_device: Some(self.render_device.clone()),
                in_game_ui: Some(self.in_game_ui.render_provider()),
                events: self.events.clone(),
                initial_ai_settings: preferences
                    .as_ref()
                    .map(|state| state.ai_settings.clone())
                    .unwrap_or_default(),
                initial_capability_settings: preferences
                    .as_ref()
                    .map(|state| state.capability_settings.clone())
                    .unwrap_or_default(),
                ..EditorApplicationOptions::default()
            },
        )?;
        if let Some(preferences) = preferences {
            preferences.apply(&app);
        }
        let weak = Rc::downgrade(self);
        let path = directory.to_owned();
        app.set_close_project_handler(Some(Rc::new(move || {
            if let Some(context) = weak.upgrade() {
                context.close_project(&path);
            }
        })));
        let had_scene = app.restore_project_scene_at_launch().is_some();
        app.store.dispatch(EditorAction::SetContent(if had_scene {
            EditorContent::Scene
        } else {
            EditorContent::Files
        }));
        if let Err(error) = app.bootstrap() {
            app.shutdown();
            return Err(error.into());
        }
        EditorNotifications::install_plugin_handler(&app);
        app.enable_bundled_plugins();
        app.workstation.version_control.start_monitoring();
        app.workstation.tasks.refresh();
        if self.watch_plugins {
            app.start_watching_plugin_packages(Duration::from_secs(1));
        }
        let sidebar = Rc::new(EditorSidebar::default());
        sidebar.select(EditorContentFollower::sidebar_view(app.store.content()));
        let terminal = EditorTerminal::new(directory);
        terminal.follow(&app.workstation.tasks);
        let workbench = Rc::new(crate::shell::workbench_link::EditorWorkbenchLink::new(&app));
        let mut registry = make_workspace_registry(&app, &sidebar, &terminal, &workbench);
        let mut contributed_panels = BTreeMap::new();
        sync_contributed_panels(&app, &mut registry, &mut contributed_panels);
        let contribution_generation = app.workbench().catalog_generation();
        let studio = EditorAssistantSurface::for_project(&app);
        let document = self
            .workspace_layout
            .restore(&registry, app.store.content());
        let controller = Rc::new(RefCell::new(WorkspaceController::new(document)));
        workbench.attach(&controller);
        let content_subscription = EditorContentFollower::follow(&controller, &app, &sidebar);
        let bundle = Rc::new(EditorLaunchBundle {
            app,
            controller,
            registry: RefCell::new(registry),
            registry_revision: State::new(0),
            layout_revision: State::new(0),
            contribution_generation: Cell::new(contribution_generation),
            contributed_panels: RefCell::new(contributed_panels),
            sidebar,
            studio,
            recent_commands: EditorRecentCommands::default(),
            terminal,
            window_preferences: Cell::new(None),
            content_subscription,
            layout_subscription: Cell::new(None),
        });
        let previous_document = bundle.controller.borrow().document().clone();
        let mut saved = previous_document;
        let context = Rc::downgrade(self);
        let weak_bundle = Rc::downgrade(&bundle);
        let layout_revision = bundle.layout_revision.clone();
        let layout_subscription = bundle.controller.borrow_mut().subscribe(move |controller| {
            layout_revision.set(controller.version());
            let document = controller.document();
            if *document != saved {
                saved = document.clone();
                if let (Some(context), Some(bundle)) = (context.upgrade(), weak_bundle.upgrade())
                    && context.active_directory().as_deref()
                        == Some(bundle.app.project_directory.as_str())
                {
                    context.workspace_layout.schedule(document);
                }
            }
        });
        bundle.layout_subscription.set(Some(layout_subscription));
        bundle.app.set_activate_panel_handler({
            let bundle = Rc::downgrade(&bundle);
            move |id| {
                if let Some(bundle) = bundle.upgrade() {
                    if let Some(panel) = bundle.app.workbench_catalog().panel(id) {
                        if let Some(view) = EditorStudioView::for_panel(panel) {
                            bundle.studio.show(view);
                            return;
                        }
                        if let Some(surface) = &panel.in_surface {
                            let target = EditorStudioView::new(surface);
                            bundle.studio.show(target.clone());
                            if bundle.studio.view() == target {
                                let regions = bundle.studio.regions();
                                match panel.slot.as_str() {
                                    "leading" if !regions.leading => {
                                        bundle.studio.toggle_region(true)
                                    }
                                    "trailing" if !regions.trailing => {
                                        bundle.studio.toggle_region(false)
                                    }
                                    _ => {}
                                }
                                bundle.studio.select_region_panel(&panel.id, &panel.slot);
                            }
                            return;
                        }
                    }
                    bundle.studio.show(EditorStudioView::make());
                    let mut controller = bundle.controller.borrow_mut();
                    let content = match id {
                        "inspector" | "animation" => Some(EditorContent::Scene),
                        "outline" | "documents" => Some(EditorContent::Files),
                        _ => None,
                    };
                    if let Some(content) = content {
                        EditorContentFollower::show(
                            content,
                            &bundle.app,
                            &mut controller,
                            &bundle.sidebar,
                            &bundle.registry.borrow(),
                        );
                        if id == "documents" {
                            return;
                        }
                    }
                    activate_panel(
                        &id.into(),
                        &mut controller,
                        &bundle.sidebar,
                        &bundle.registry.borrow(),
                    );
                }
            }
        });
        let previous = RefCell::new(EditorShellState::from_store(&bundle.app.store));
        let previous_content = Cell::new(bundle.app.store.content());
        let context = Rc::downgrade(self);
        let app = Rc::downgrade(&bundle.app);
        let token = bundle.app.store.subscribe(Rc::new(move |store| {
            let content = store.content();
            if content != previous_content.replace(content)
                && let Some(context) = context.upgrade()
            {
                context.refresh_native_menu();
            }
            let next = EditorShellState::from_store(store);
            if next == *previous.borrow() {
                return;
            }
            previous.replace(next);
            if let (Some(context), Some(app)) = (context.upgrade(), app.upgrade())
                && context.active_directory().as_deref() == Some(app.project_directory.as_str())
            {
                context.save_shell_state(&app);
                context.last_native_menu.take();
                context.refresh_native_menu();
                if let Some(display) = context.display.borrow().as_ref() {
                    display.set_vsync_enabled(store.vsync_mode().is_enabled());
                }
                context.publish();
            }
        }));
        bundle.window_preferences.set(Some(token));
        self.wire_app_display(&bundle);
        Ok(bundle)
    }

    pub fn wire_display(self: &Rc<Self>, display: &AppDisplayHandle) {
        self.display.replace(Some(display.clone()));
        let wake_display = display.clone();
        let context = Rc::downgrade(self);
        self.background_display.take();
        // ViewGraph uses its node IDs as read-scope IDs. Reserve the top of
        // the ID space for the desktop host's one out-of-graph callback.
        self.background_display
            .replace(Some(LocalInvalidationHandle::with_id(
                cove_ui::core::ReadScopeId(u64::MAX),
                move |_| {
                    if let Some(context) = context.upgrade() {
                        if let Some(bundle) = context.bundle() {
                            bundle.app.poll_mcp_bridge();
                            bundle.app.poll_watched_plugin_packages();
                            bundle.update_contributed_panels();
                            context.refresh_native_menu();
                        }
                        context.poll_terminals();
                    }
                    request_window_display(&wake_display);
                },
            )));
        self.expand_window();
        for bundle in self.loaded_bundles() {
            self.wire_app_display(&bundle);
        }
        let weak = Rc::downgrade(self);
        display.set_window_close_interceptor(Some(Rc::new(move |window| {
            let Some(context) = weak.upgrade() else {
                return true;
            };
            let main = context
                .display
                .borrow()
                .as_ref()
                .and_then(AppDisplayHandle::main_window_id);
            if window.is_some() && window != main {
                return true;
            }
            context.close_answered.borrow_mut().clear();
            !context.ask_before_close(window)
        })));
        if let Some(bundle) = self.bundle() {
            display.set_vsync_enabled(bundle.app.store.vsync_mode().is_enabled());
        }
        self.last_native_menu.take();
        self.refresh_native_menu();
        request_window_display(display);
    }

    fn refresh_native_menu(self: &Rc<Self>) {
        if !cove_ui::NativeMenuBar::is_supported() {
            return;
        }
        let display = self.display.borrow().clone();
        let Some(display) = display else { return };
        let Some(bundle) = self.bundle() else {
            let context = Rc::downgrade(self);
            let bar = EditorNativeMenuBuilder::projectless("Diffuse", move || {
                if let Some(context) = context.upgrade() {
                    context.request_open_folder();
                }
            });
            display.install_native_menu_bar(&bar);
            return;
        };
        let key = (
            bundle.app.project_directory.clone(),
            bundle.app.store.content(),
            bundle.app.workbench().catalog_generation(),
        );
        if self.last_native_menu.borrow().as_ref() == Some(&key) {
            return;
        }
        self.last_native_menu.replace(Some(key));
        let context = EditorCommandContext::from_application(&bundle.app);
        let mut catalog = EditorCommandCatalog::make(&context);
        retain_wired_commands(&mut catalog.application_items);
        for menu in &mut catalog.menus {
            retain_wired_commands(&mut menu.items);
        }
        let weak_context = Rc::downgrade(self);
        let weak_bundle = Rc::downgrade(&bundle);
        let availability = Rc::downgrade(&bundle);
        let bar = EditorNativeMenuBuilder::make_with_availability(
            "Diffuse",
            &catalog,
            Rc::new(move |command| {
                if let (Some(context), Some(bundle)) =
                    (weak_context.upgrade(), weak_bundle.upgrade())
                {
                    EditorCommandDispatcher::handle(command, &bundle, &context);
                }
            }),
            Rc::new(move |entry| {
                availability.upgrade().is_some_and(|bundle| {
                    let catalog = EditorCommandCatalog::make(
                        &EditorCommandContext::from_application(&bundle.app),
                    );
                    catalog
                        .entries()
                        .into_iter()
                        .find(|current| current.id == entry.id)
                        .is_some_and(|current| {
                            EditorCommandDispatcher::is_enabled(
                                &current.command,
                                current.is_enabled,
                            )
                        })
                })
            }),
        );
        display.install_native_menu_bar(&bar);
    }

    pub fn open_settings_window(&self, app: &Rc<EditorApplication>) {
        let display = self.display.borrow().clone();
        let Some(display) = display else { return };
        if self
            .settings_window
            .get()
            .is_some_and(|window| display.is_window_open(window))
        {
            return;
        }
        let request = AppAuxiliaryWindowRequest {
            title: localized("Settings"),
            width: 1040,
            height: 780,
            root_view: AnyView::new(EditorSettingsWindowRoot(app.clone())),
            rendering: Default::default(),
        };
        self.settings_window.set(display.open_window(request));
    }

    fn wire_app_display(&self, bundle: &EditorLaunchBundle) {
        let wake = self
            .background_display
            .borrow()
            .as_ref()
            .map(|handle| handle.invalidator());
        bundle.terminal.set_waker(wake.clone());
        let app = &bundle.app;
        app.set_background_display_waker(wake);
        let display = self.display.borrow().clone();
        app.set_display_invalidation_handler(
            display
                .map(|display| Rc::new(move || request_window_display(&display)) as Rc<dyn Fn()>),
        );
    }

    fn poll_terminals(&self) {
        for bundle in self.loaded_bundles() {
            if bundle.terminal.poll() {
                bundle.app.show_panel("terminal");
            }
        }
    }

    fn ask_before_close(self: &Rc<Self>, window: Option<WindowId>) -> bool {
        let front = self.bundle();
        let candidates = front
            .iter()
            .cloned()
            .chain(self.loaded_bundles().into_iter().filter(|bundle| {
                front
                    .as_ref()
                    .is_none_or(|front| !Rc::ptr_eq(front, bundle))
            }));
        let next = candidates.into_iter().find(|bundle| {
            !self
                .close_answered
                .borrow()
                .contains(&bundle.app.project_directory)
                && (bundle.app.has_unsaved_scene_changes()
                    || bundle.app.workstation.has_unsaved_changes())
        });
        let Some(next) = next else { return false };
        if self.activate(&next.app.project_directory).is_err() {
            return true;
        }
        next.app.store.dispatch(EditorAction::RequestClose(
            EditorPendingCloseRequest::with_options(
                diffuse_editor_core::state::editor_state::EditorPendingDocumentAction::Close,
                window.map(|id| id.0),
                None,
            ),
        ));
        self.publish();
        true
    }

    pub fn continue_close(self: &Rc<Self>, window: Option<WindowId>, app: &EditorApplication) {
        self.close_answered
            .borrow_mut()
            .insert(app.project_directory.clone());
        if !self.ask_before_close(window)
            && let Some(display) = self.display.borrow().as_ref()
        {
            match window {
                Some(id) => display.close_window(id),
                None => display.quit(),
            }
        }
    }

    pub fn tick(self: &Rc<Self>, elapsed: f64) {
        self.expand_window();
        self.poll_terminals();
        let Some(bundle) = self.bundle() else { return };
        let app = &bundle.app;
        let store = &app.store;
        let interacting =
            EditorViewportInputController::shared().is_continuous_scene_interaction_active();
        let continuous = EditorViewportFrameDrive::wants_continuous_frames(
            store.viewport_realtime_enabled(),
            store.playback_state(),
            interacting,
            store.should_render(),
        );
        if let Some(display) = self.display.borrow().as_ref()
            && let Some(mode) = self
                .frame_cadence
                .borrow_mut()
                .update(continuous, store.vsync_mode().is_enabled())
        {
            display.set_frame_rate_mode(mode);
        }
        app.tick(elapsed);
        if store.should_render() {
            let game = store.viewport_mode() == EditorViewportMode::Game;
            let fixed = game
                .then(|| store.game_preview_resolution().size())
                .flatten();
            let frame = EditorViewportDropTarget::frame();
            let (width, height) = match fixed {
                Some(size) => (size.width, size.height),
                None => frame
                    .map(|frame| (frame.width.round() as u32, frame.height.round() as u32))
                    .unwrap_or((1280, 720)),
            };
            let scale = if fixed.is_some() {
                1.0
            } else {
                cove_ui::core::content_scale().max(1.0)
            };
            let canvas = if game && store.game_preview_hud_enabled() {
                app.scene.current_in_game_canvas()
            } else {
                Default::default()
            };
            self.in_game_ui.tick(width, height, scale, canvas);
        }
    }

    fn expand_window(&self) {
        if self.should_expand.get()
            && let Some(display) = self.display.borrow().as_ref()
            && display.main_window_id().is_some()
        {
            self.should_expand.set(false);
            display.maximize_window();
        }
    }

    pub fn shutdown(&self) {
        if let Some(bundle) = self.bundle() {
            self.save_shell_state(&bundle.app);
            self.save_workspace_layout(&bundle);
        }
        for bundle in self.loaded.take().into_values() {
            self.teardown(&bundle);
        }
        self.active_directory.take();
        self.display.take();
        self.background_display.take();
        EditorViewportDropTarget::set_frame(None);
        CURRENT.with(|current| {
            if std::ptr::eq(current.borrow().as_ptr(), self) {
                current.replace(Weak::new());
            }
        });
    }

    fn teardown(&self, bundle: &EditorLaunchBundle) {
        bundle.app.workstation.tasks.set_on_output(None);
        bundle.terminal.shutdown();
        let mut controller = bundle.controller.borrow_mut();
        if let Some(token) = bundle.layout_subscription.take() {
            controller.unsubscribe(token);
        }
        controller.unsubscribe(bundle.content_subscription);
        drop(controller);
        if let Some(token) = bundle.window_preferences.take() {
            bundle.app.store.unsubscribe(token);
        }
        bundle.app.set_close_project_handler(None);
        bundle.app.set_display_invalidation_handler(None);
        bundle.app.set_background_display_waker(None);
        bundle.app.shutdown();
        EditorNotifications::release(&bundle.app);
    }

    fn save_shell_state(&self, app: &EditorApplication) {
        let state = EditorShellState::from_store(&app.store);
        EditorLocalizationPreferences::set_language(state.language);
        state.save(&self.state_directory);
        self.shell_state.replace(Some(state));
    }

    pub fn save_workspace_layout(&self, bundle: &EditorLaunchBundle) -> bool {
        self.workspace_layout
            .flush(bundle.controller.borrow().document())
    }

    fn persist(&self) {
        let projects = self.projects.borrow();
        let catalog = projects
            .iter()
            .map(|entry| (entry.directory.clone(), entry.name.clone()))
            .collect::<BTreeMap<_, _>>();
        for bundle in self.loaded_bundles() {
            bundle.app.set_plugin_workspace_catalog(catalog.clone());
        }
        let paths: Vec<_> = projects
            .iter()
            .map(|entry| entry.directory.clone())
            .collect();
        let active = self.active_directory().filter(|path| paths.contains(path));
        EditorProjectList { paths, active }.save();
    }

    fn report_open_error(&self, directory: &str, error: &dyn Error) {
        LogSystem::logger("com.cove.editor").log(&LogEvent::new(
            Level::Warning,
            format!("Could not open {directory}: {error}"),
        ));
        if let Some(bundle) = self.bundle() {
            bundle.app.log_console(
                "Could not open project",
                EditorConsoleSeverity::Error,
                Some(error.to_string()),
                None,
                None,
            );
        } else {
            self.open_failure.replace(Some(error.to_string()));
        }
    }

    fn publish(&self) {
        self.publisher.send();
        if let Some(display) = self.display.borrow().as_ref() {
            request_window_display(display);
        }
    }
}

fn retain_wired_commands(items: &mut Vec<EditorCommandItem>) {
    items.retain_mut(|item| match item {
        EditorCommandItem::Entry(entry) => EditorCommandDispatcher::is_wired(&entry.command),
        EditorCommandItem::Submenu(menu) => {
            retain_wired_commands(&mut menu.items);
            !menu.items.is_empty()
        }
        EditorCommandItem::Separator => true,
    });
}

fn request_window_display(display: &AppDisplayHandle) {
    let display = display.clone();
    UIWorkSchedulerHolder::schedule(Rc::new(move || display.request_display()));
}

impl ObservableObject for EditorLaunchContext {
    fn register_observer(&self, handler: Rc<dyn Fn()>) -> u64 {
        self.publisher.register_observer(handler)
    }

    fn unregister_observer(&self, token: u64) {
        self.publisher.unregister_observer(token);
    }
}
