//! `Editor/Sources/EditorUI/Root/RootViewFactory.swift`.
//!
//! Workspace panel registration, layout and shell preferences.

use crate::localization::localized;

/// The title the tab and every command use for a panel identifier.
pub fn localized_panel_title(id: &str) -> String {
    let key = match id {
        "hierarchy" => "Outline",
        "details" | "inspector" => "Properties",
        "outline" => "Outline",
        "viewport" => "Scene",
        "console" => "Console",
        "terminal" => "Terminal",
        "assets" => "Assets",
        "render-pipeline" => "Render Pipeline",
        "developer-tools" => "Developer Tools",
        "profiler" => "Profiler",
        "animation" => "Animation",
        "files" => "Files",
        "documents" => "Editor",
        "media" => "Video Editing",
        "source-control" => "Source Control",
        "sidebar" => "Sidebar",
        "tasks" => "Tasks",
        _ => return id.to_string(),
    };
    localized(key)
}

use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, RecvTimeoutError, SyncSender};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use cove_logging::{Level, LogEvent, LogSystem};
use cove_system::atomic_file::AtomicFile;
use cove_system::files::Access;
use diffuse_assets::swift_json;
use diffuse_editor_core::ai::chat::editor_ai_settings::{
    EditorAISettings, EditorCapabilitySettings,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::contributions::themes::theme_catalog::EditorThemeCatalog;
use diffuse_editor_core::localization::EditorLocalizationPreferences;
use diffuse_editor_core::projects::editor_scratch_workspace::application_support_directory;
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::editor_state::{
    EditorLanguage, EditorThemeMode, EditorVSyncMode, SelectionPrimaryModifierBehavior,
};
use diffuse_editor_core::state::editor_store::EditorStore;
use serde::{Deserialize, Serialize};

const SHELL_FILE: &str = "editor_shell_state.json";
const LOG_TARGET: &str = "com.cove.editor.persistence";

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", from = "ShellStateFields")]
pub struct EditorShellState {
    #[serde(rename = "themeID")]
    pub theme_id: String,
    pub theme_mode: EditorThemeMode,
    pub language: EditorLanguage,
    pub vsync_mode: EditorVSyncMode,
    pub primary_select_behavior: SelectionPrimaryModifierBehavior,
    pub ai_settings: EditorAISettings,
    pub capability_settings: EditorCapabilitySettings,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ShellStateFields {
    #[serde(rename = "themeID")]
    theme_id: Option<String>,
    theme_mode: Option<EditorThemeMode>,
    language: Option<EditorLanguage>,
    vsync_mode: Option<EditorVSyncMode>,
    primary_select_behavior: Option<SelectionPrimaryModifierBehavior>,
    ai_settings: Option<EditorAISettings>,
    capability_settings: Option<EditorCapabilitySettings>,
}

impl From<ShellStateFields> for EditorShellState {
    fn from(fields: ShellStateFields) -> Self {
        Self {
            theme_id: fields
                .theme_id
                .unwrap_or_else(|| EditorThemeCatalog::DEFAULT_THEME_ID.to_owned()),
            theme_mode: fields.theme_mode.unwrap_or(EditorThemeMode::Dark),
            language: fields.language.unwrap_or(EditorLanguage::System),
            vsync_mode: fields.vsync_mode.unwrap_or(EditorVSyncMode::Enabled),
            primary_select_behavior: fields
                .primary_select_behavior
                .unwrap_or(SelectionPrimaryModifierBehavior::Subtract),
            ai_settings: fields.ai_settings.unwrap_or_default(),
            capability_settings: fields.capability_settings.unwrap_or_default(),
        }
    }
}

impl EditorShellState {
    pub fn from_store(store: &EditorStore) -> Self {
        let presentation = store.presentation();
        Self {
            theme_id: presentation.theme_id,
            theme_mode: presentation.theme_mode,
            language: store.language(),
            vsync_mode: store.vsync_mode(),
            primary_select_behavior: store.primary_select_behavior(),
            ai_settings: store.ai_settings(),
            capability_settings: store.capability_settings(),
        }
    }

    pub fn apply(&self, app: &EditorApplication) {
        EditorLocalizationPreferences::set_language(self.language);
        for action in [
            EditorAction::SetThemeMode(self.theme_mode),
            EditorAction::SetThemeID(self.theme_id.clone()),
            EditorAction::SetLanguage(self.language),
            EditorAction::SetVSyncMode(self.vsync_mode),
            EditorAction::SetPrimarySelectBehavior(self.primary_select_behavior),
        ] {
            app.store.dispatch(action);
        }
        if app.store.capability_settings() != self.capability_settings {
            app.apply_capability_settings(self.capability_settings.clone());
        }
    }

    pub fn load(directory: &Path) -> Option<Self> {
        let path = directory.join(SHELL_FILE);
        match fs::read(&path) {
            Ok(bytes) => match serde_json::from_slice(&bytes) {
                Ok(state) => Some(state),
                Err(error) => {
                    quarantine_persistence_file(&path, "shell state", &error.to_string());
                    None
                }
            },
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log_persistence_error(format!(
                        "Could not read shell state at {}: {error}",
                        path.display()
                    ));
                }
                None
            }
        }
    }

    pub fn save(&self, directory: &Path) {
        let result = (|| -> Result<(), Box<dyn std::error::Error>> {
            let data = swift_json::to_sorted_pretty(self)?;
            AtomicFile::write(
                data.as_bytes(),
                &directory.join(SHELL_FILE),
                Access::Inherit,
            )?;
            Ok(())
        })();
        if let Err(error) = result {
            log_persistence_error(format!("Could not save shell state: {error}"));
        }
    }
}

/// The application support directory is shared across all workspaces in one window.
pub fn persistence_directory(override_path: Option<&str>) -> io::Result<PathBuf> {
    let directory = override_path
        .filter(|path| !path.is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| application_support_directory().join("Cove"));
    fs::create_dir_all(&directory)?;
    Ok(directory)
}

pub fn quarantine_persistence_file(path: &Path, label: &str, reason: &str) -> Option<PathBuf> {
    let stem = path.file_stem()?.to_string_lossy();
    let extension = path
        .extension()
        .map(|name| format!(".{}", name.to_string_lossy()))
        .unwrap_or_default();
    let backup = path.with_file_name(format!(
        "{stem}.corrupt-{}{extension}",
        diffuse_kernel::codable::new_uuid(),
    ));
    match fs::rename(path, &backup) {
        Ok(()) => {
            log_persistence_error(format!(
                "Moved invalid {label} to {}: {reason}",
                backup.display()
            ));
            Some(backup)
        }
        Err(error) => {
            log_persistence_error(format!(
                "Could not quarantine invalid {label} at {}: {error}. Original error: {reason}",
                path.display(),
            ));
            None
        }
    }
}

fn log_persistence_error(message: String) {
    LogSystem::logger(LOG_TARGET).log(&LogEvent::new(Level::Error, message));
}

use std::rc::Rc;

use cove_ui_addons::workspace::{
    WorkspaceCommand, WorkspaceController, WorkspaceDocument, WorkspacePanelDescriptor,
    WorkspacePanelID, WorkspacePanelRegistry, WorkspaceSlotID, WorkspaceTabGroup,
    WorkspaceTabGroupID,
};
use cove_ui_compose::AnyView;

use crate::panels::console::editor_output_panel::EditorOutputPanel;
use crate::panels::details::EditorDetailsPanel;
use crate::panels::documents::editor::DocumentEditorPanel;
use crate::panels::documents::files::DocumentFilesPanel;
use crate::panels::hierarchy::hierarchy_panel::HierarchyPanel;
use crate::panels::inspector::inspector_panel::InspectorPanel;
use crate::panels::plugins::host::DockedPluginView;
use crate::panels::source_control::panel::SourceControlPanel;
use crate::panels::tasks::runner::TasksPanel;
use crate::panels::terminal::shell::{EditorTerminal, EditorTerminalPanel};
use crate::panels::viewport::editor_viewport_workspace_panel::EditorViewportWorkspacePanel;
use crate::root::workspace::editor_workspace_defaults::EditorWorkspaceDefaults;
use crate::root::workspace::follower::EditorContentFollower;
use crate::shell::sidebar::{EditorSidebar, EditorSidebarPane};
use crate::shell::workbench_link::EditorWorkbenchLink;
use diffuse_editor_core::contributions::workbench::contributed::{
    ContributedPanel, ContributedPanelContent,
};
use diffuse_editor_core::state::workspace::content::EditorContent;

pub fn make_workspace_registry(
    app: &Rc<EditorApplication>,
    sidebar_selection: &Rc<EditorSidebar>,
    terminal: &Rc<EditorTerminal>,
    workbench: &Rc<EditorWorkbenchLink>,
) -> WorkspacePanelRegistry {
    let outline =
        WorkspacePanelDescriptor::new("hierarchy".into(), localized_panel_title("hierarchy"))
            .default_slot(WorkspaceSlotID::leading())
            .content({
                let hierarchy = HierarchyPanel::new(app.clone());
                move || AnyView::new(hierarchy.clone())
            });
    let files = WorkspacePanelDescriptor::new("files".into(), localized_panel_title("files"))
        .default_slot(WorkspaceSlotID::leading())
        .content({
            let panel = AnyView::new(DocumentFilesPanel::new(app.clone()));
            move || panel.clone()
        });
    let tasks = WorkspacePanelDescriptor::new("tasks".into(), localized_panel_title("tasks"))
        .default_slot(WorkspaceSlotID::leading())
        .content({
            let app = app.clone();
            move || AnyView::new(TasksPanel::new(&app))
        });
    let source_control = WorkspacePanelDescriptor::new(
        "source-control".into(),
        localized_panel_title("source-control"),
    )
    .default_slot(WorkspaceSlotID::leading())
    .content({
        let source_control = AnyView::new(SourceControlPanel::new(app.clone()));
        move || source_control.clone()
    });
    let sidebar_views = Rc::new(WorkspacePanelRegistry::new([
        outline.clone(),
        files.clone(),
        tasks.clone(),
        source_control.clone(),
    ]));
    let sidebar = WorkspacePanelDescriptor::new(
        EditorSidebar::PANEL_ID.into(),
        localized_panel_title(EditorSidebar::PANEL_ID),
    )
    .default_slot(WorkspaceSlotID::leading())
    .configure(|panel| {
        panel.is_closable = false;
        panel.hides_tab_bar_when_alone = true;
    })
    .content({
        let sidebar_selection = sidebar_selection.clone();
        move || {
            AnyView::new(EditorSidebarPane::new(
                sidebar_selection.clone(),
                sidebar_views.clone(),
            ))
        }
    });
    let scene = WorkspacePanelDescriptor::new(
        WorkspacePanelID::from("viewport"),
        localized_panel_title("viewport"),
    )
    .configure(|panel| {
        panel.is_closable = false;
        panel.is_collapsible = false;
        panel.hides_tab_bar_when_alone = true;
    })
    .content({
        let app = app.clone();
        move || AnyView::new(EditorViewportWorkspacePanel(app.clone()))
    });
    let documents = WorkspacePanelDescriptor::new(
        WorkspacePanelID::from("documents"),
        localized_panel_title("documents"),
    )
    .configure(|panel| {
        panel.is_closable = false;
        panel.is_collapsible = false;
        panel.hides_tab_bar_when_alone = true;
    })
    .content({
        let documents = AnyView::new(DocumentEditorPanel::new(app.clone(), workbench.clone()));
        move || documents.clone()
    });
    let details = WorkspacePanelDescriptor::new("details".into(), localized_panel_title("details"))
        .default_slot(WorkspaceSlotID::trailing())
        .content({
            let details = EditorDetailsPanel::new(app.clone());
            move || AnyView::new(details.clone())
        });
    let animation =
        WorkspacePanelDescriptor::new("animation".into(), localized_panel_title("animation"))
            .default_slot(WorkspaceSlotID::bottom())
            .configure(|panel| panel.icon_asset_key = Some("panel.animation".into()))
            .content({
                let inspector = InspectorPanel::animation(app.clone());
                move || AnyView::new(inspector.clone())
            });
    let console = WorkspacePanelDescriptor::new(
        WorkspacePanelID::from("console"),
        localized_panel_title("console"),
    )
    .default_slot(WorkspaceSlotID::bottom())
    .content({
        let app = app.clone();
        move || AnyView::new(EditorOutputPanel::new(app.clone()))
    });
    let terminal =
        WorkspacePanelDescriptor::new("terminal".into(), localized_panel_title("terminal"))
            .default_slot(WorkspaceSlotID::bottom())
            .configure(|panel| panel.icon_asset_key = Some("panel.terminal".into()))
            .content({
                let terminal = terminal.clone();
                move || AnyView::new(EditorTerminalPanel::new(terminal.clone()))
            });
    WorkspacePanelRegistry::new([
        outline,
        sidebar,
        scene,
        console,
        terminal,
        files,
        tasks,
        documents,
        details,
        animation,
        source_control,
    ])
}

/// Updates contributed descriptors while keeping built-in panel identities intact.
pub fn sync_contributed_panels(
    app: &Rc<EditorApplication>,
    registry: &mut WorkspacePanelRegistry,
    previous: &mut BTreeMap<WorkspacePanelID, ContributedPanel>,
) -> bool {
    let next: BTreeMap<_, _> = app
        .workbench_catalog()
        .panels
        .into_iter()
        .filter(|panel| {
            panel.content == ContributedPanelContent::Model
                && panel.surface.is_none()
                && panel.in_surface.is_none()
        })
        .filter_map(|panel| {
            let id = WorkspacePanelID::from(panel.id.as_str());
            (previous.contains_key(&id) || registry.descriptor(&id).is_none())
                .then_some((id, panel))
        })
        .collect();
    if *previous == next {
        return false;
    }
    for id in previous.keys().filter(|id| !next.contains_key(*id)) {
        registry.unregister(id);
    }
    for (id, panel) in &next {
        if previous.get(id) == Some(panel) {
            continue;
        }
        let icon_key = panel.icon.as_ref().and_then(|icon| {
            let bundle = crate::resources_support::EditorAppResourceBundle::bundle_if_available()?;
            let svg =
                std::fs::read(bundle.root().join("PanelIcons").join(format!("{icon}.svg"))).ok()?;
            let key = format!("panel.{icon}");
            cove_ui_addons::workspace::WorkspacePanelIconCatalog::register(key.clone(), svg);
            Some(key)
        });
        registry.register(
            WorkspacePanelDescriptor::new(id.clone(), &panel.title)
                .default_slot(WorkspaceSlotID::new(&panel.slot))
                .configure(move |panel| {
                    panel.is_collapsible = true;
                    panel.icon_asset_key = icon_key;
                })
                .content({
                    let view = AnyView::new(DockedPluginView {
                        app: app.clone(),
                        id: panel.id.clone(),
                    });
                    move || view.clone()
                }),
        );
    }
    *previous = next;
    true
}

pub fn docked_panel(
    requested: &WorkspacePanelID,
    controller: &WorkspaceController,
    registry: &WorkspacePanelRegistry,
) -> WorkspacePanelID {
    let panels = &controller.document().panels;
    if panels.contains_key(requested) {
        return requested.clone();
    }
    let details = WorkspacePanelID::from("details");
    if matches!(requested.as_str(), "inspector" | "outline") && panels.contains_key(&details) {
        return details;
    }
    let sidebar = WorkspacePanelID::from(EditorSidebar::PANEL_ID);
    if panels.contains_key(&sidebar)
        && registry
            .descriptor(requested)
            .is_some_and(EditorSidebar::is_view)
    {
        return sidebar;
    }
    requested.clone()
}

pub fn activate_panel(
    requested: &WorkspacePanelID,
    controller: &mut WorkspaceController,
    sidebar: &EditorSidebar,
    registry: &WorkspacePanelRegistry,
) -> bool {
    let id = docked_panel(requested, controller, registry);
    if !controller.document().panels.contains_key(&id) {
        return false;
    }
    if EditorContentFollower::is_content_panel(&id) {
        EditorContentFollower::swap(&id, controller);
    }
    if id.as_str() == EditorSidebar::PANEL_ID && requested != &id {
        sidebar.select(requested.clone());
    }
    if controller
        .maximized_panel_id()
        .is_some_and(|maximized| maximized != &id)
    {
        controller.dispatch(WorkspaceCommand::RestoreMaximized);
    }
    if controller.document().group_containing(&id).is_none() {
        controller.dispatch(WorkspaceCommand::ReopenPanel(id.clone()));
    }
    let Some(group) = controller.document().group_containing(&id) else {
        return false;
    };
    let group_id = group.id.clone();
    if group.is_collapsed {
        controller.dispatch(WorkspaceCommand::Expand(group_id.clone()));
    }
    controller.dispatch(WorkspaceCommand::SetActivePanel {
        group_id,
        panel_id: id,
    });
    true
}

pub fn reconciled_workspace_document(
    mut document: WorkspaceDocument,
    registry: &WorkspacePanelRegistry,
) -> WorkspaceDocument {
    document.ensure_standard_editor_slot_schema();
    let docked: Vec<_> = registry
        .descriptors()
        .into_iter()
        .filter(|descriptor| !EditorSidebar::is_view(descriptor))
        .collect();
    let registered: BTreeSet<_> = docked
        .iter()
        .map(|descriptor| descriptor.panel.id.clone())
        .collect();

    let profiler = WorkspacePanelID::from("profiler");
    let developer_tools = WorkspacePanelID::from("developer-tools");
    if !registered.contains(&profiler) && registered.contains(&developer_tools) {
        let keep = document
            .groups
            .values()
            .find(|group| group.active_panel_id.as_ref() == Some(&profiler))
            .or_else(|| document.group_containing(&developer_tools))
            .or_else(|| document.group_containing(&profiler))
            .map(|group| group.id.clone());
        for group in document.groups.values_mut() {
            if keep.as_ref() == Some(&group.id) {
                let mut seen_developer_tools = false;
                group.panels.retain_mut(|panel| {
                    if *panel == profiler {
                        *panel = developer_tools.clone();
                    }
                    *panel != developer_tools || !std::mem::replace(&mut seen_developer_tools, true)
                });
                if group.active_panel_id.as_ref() == Some(&profiler) {
                    group.active_panel_id = Some(developer_tools.clone());
                }
                for panel in &mut group.pinned_panel_ids {
                    if *panel == profiler {
                        *panel = developer_tools.clone();
                    }
                }
            } else {
                group.panels.retain(|id| id != &developer_tools);
            }
        }
    }

    document.panels.retain(|id, _| registered.contains(id));
    for group in document.groups.values_mut() {
        group.panels.retain(|id| registered.contains(id));
        let preferred_content = group
            .active_panel_id
            .as_ref()
            .filter(|id| group.panels.contains(id) && EditorContentFollower::is_content_panel(id))
            .or_else(|| {
                group
                    .panels
                    .iter()
                    .find(|id| EditorContentFollower::is_content_panel(id))
            })
            .cloned();
        group.panels.retain(|id| {
            !EditorContentFollower::is_content_panel(id) || Some(id) == preferred_content.as_ref()
        });
        let mut seen = BTreeSet::new();
        group
            .pinned_panel_ids
            .retain(|id| group.panels.contains(id) && seen.insert(id.clone()));
        if group
            .active_panel_id
            .as_ref()
            .is_none_or(|id| !group.panels.contains(id))
        {
            group.active_panel_id = group.panels.first().cloned();
        }
    }

    let empty_groups: Vec<_> = document
        .groups
        .values()
        .filter(|group| group.panels.is_empty())
        .map(|group| group.id.clone())
        .collect();
    for group_id in empty_groups {
        document.groups.remove(&group_id);
        for slot in document.slots.values_mut() {
            slot.remove_group(&group_id);
        }
    }
    document
        .floating_windows
        .retain(|window| document.groups.contains_key(&window.group_id));
    document
        .collapsed
        .retain(|item| document.groups.contains_key(&item.group_id));
    document
        .closed_history
        .retain(|closed| registered.contains(&closed.panel_id));

    for descriptor in &docked {
        let id = &descriptor.panel.id;
        document.panels.insert(id.clone(), descriptor.panel.clone());
        if document.group_containing(id).is_some()
            || EditorContentFollower::is_placed_by_content(id)
            || document
                .closed_history
                .iter()
                .any(|closed| closed.panel_id == *id)
        {
            continue;
        }
        let slot_id = &descriptor.default_slot;
        let group_id = WorkspaceTabGroupID::new(slot_id.as_str());
        let group = document
            .groups
            .entry(group_id.clone())
            .or_insert_with(|| WorkspaceTabGroup::new(group_id.clone(), Vec::new()));
        group.panels.push(id.clone());
        group.active_panel_id.get_or_insert_with(|| id.clone());
        let mut slot = document.slot(slot_id);
        slot.append_group(group_id);
        document.set_slot(slot);
    }

    if !document.groups.values().any(|group| {
        group
            .panels
            .iter()
            .any(EditorContentFollower::is_content_panel)
    }) && let Some(descriptor) = docked
        .iter()
        .find(|descriptor| EditorContentFollower::is_content_panel(&descriptor.panel.id))
    {
        let id = descriptor.panel.id.clone();
        let group_id = WorkspaceTabGroupID::new("center");
        let group = document
            .groups
            .entry(group_id.clone())
            .or_insert_with(|| WorkspaceTabGroup::new(group_id.clone(), Vec::new()));
        group.panels.insert(0, id.clone());
        group.active_panel_id = Some(id);
        let mut slot = document.slot(&WorkspaceSlotID::center());
        slot.append_group(group_id);
        document.set_slot(slot);
    }
    document
}

const WORKSPACE_FILE: &str = "editor_workspace_document.json";
const WORKSPACE_SAVE_DELAY: Duration = Duration::from_millis(250);

enum LayoutWrite {
    Schedule(WorkspaceDocument),
    Flush(WorkspaceDocument, SyncSender<bool>),
    Stop,
}

/// Disk writes are ordered on a single thread. A burst of layout commands
/// such as resizing persists only the final document.
pub struct WorkspaceLayoutPersistence {
    path: PathBuf,
    writer: Option<(mpsc::Sender<LayoutWrite>, JoinHandle<()>)>,
    protected: Cell<bool>,
}

impl WorkspaceLayoutPersistence {
    pub fn new(directory: &Path) -> Self {
        let path = directory.join(WORKSPACE_FILE);
        let (sender, receiver) = mpsc::channel();
        let output = path.clone();
        let writer = match thread::Builder::new()
            .name("editor-workspace-layout".into())
            .spawn(move || write_workspace_layouts(&output, receiver))
        {
            Ok(worker) => Some((sender, worker)),
            Err(error) => {
                log_persistence_error(format!(
                    "Could not start workspace layout persistence: {error}"
                ));
                None
            }
        };
        Self {
            path,
            writer,
            protected: Cell::new(false),
        }
    }

    pub fn restore(
        &self,
        registry: &WorkspacePanelRegistry,
        content: EditorContent,
    ) -> WorkspaceDocument {
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    log_persistence_error(format!("Could not read workspace layout: {error}"));
                    self.protected.set(true);
                }
                return EditorWorkspaceDefaults::make_document(registry, content);
            }
        };
        let document = match serde_json::from_slice::<WorkspaceDocument>(&bytes) {
            Ok(document) if document.has_valid_layout_references() => document,
            decoded => {
                let reason = decoded.err().map_or_else(
                    || "missing layout tree references".into(),
                    |error| error.to_string(),
                );
                if quarantine_persistence_file(&self.path, "workspace layout", &reason).is_none() {
                    self.protected.set(true);
                }
                return EditorWorkspaceDefaults::make_document(registry, content);
            }
        };

        // The migration still has panels with no view to register. Keep their
        // layout intact on disk and restore the available panels in this session.
        let keep_original = document.panels.keys().any(|id| {
            registry.descriptor(id).is_none()
                && !(id.as_str() == "profiler"
                    && registry.descriptor(&"developer-tools".into()).is_some())
        });
        if keep_original && !self.protected.replace(true) {
            log_persistence_error("Preserved saved workspace layout for unavailable panels".into());
        }
        reconciled_workspace_document(document, registry)
    }

    pub fn schedule(&self, document: &WorkspaceDocument) {
        if !self.protected.get()
            && let Some((sender, _)) = &self.writer
        {
            let _ = sender.send(LayoutWrite::Schedule(document.clone()));
        }
    }

    pub fn flush(&self, document: &WorkspaceDocument) -> bool {
        if self.protected.get() {
            return false;
        }
        let Some((sender, _)) = &self.writer else {
            return false;
        };
        let (finished, status) = mpsc::sync_channel(1);
        sender
            .send(LayoutWrite::Flush(document.clone(), finished))
            .is_ok()
            && status.recv().unwrap_or(false)
    }
}

impl Drop for WorkspaceLayoutPersistence {
    fn drop(&mut self) {
        if let Some((sender, worker)) = self.writer.take() {
            let _ = sender.send(LayoutWrite::Stop);
            let _ = worker.join();
        }
    }
}

fn write_workspace_layouts(path: &Path, receiver: mpsc::Receiver<LayoutWrite>) {
    let mut pending = None;
    loop {
        let message = if pending.is_some() {
            receiver.recv_timeout(WORKSPACE_SAVE_DELAY)
        } else {
            receiver.recv().map_err(|_| RecvTimeoutError::Disconnected)
        };
        match message {
            Ok(LayoutWrite::Schedule(document)) => pending = Some(document),
            Ok(LayoutWrite::Flush(document, finished)) => {
                pending.take();
                let _ = finished.send(save_workspace_document(path, &document));
            }
            Err(RecvTimeoutError::Timeout) => {
                if let Some(document) = pending.take() {
                    save_workspace_document(path, &document);
                }
            }
            Ok(LayoutWrite::Stop) | Err(RecvTimeoutError::Disconnected) => {
                if let Some(document) = pending.take() {
                    save_workspace_document(path, &document);
                }
                return;
            }
        }
    }
}

fn save_workspace_document(path: &Path, document: &WorkspaceDocument) -> bool {
    let result = (|| -> Result<(), Box<dyn std::error::Error>> {
        let encoded = swift_json::to_sorted_pretty(document)?;
        AtomicFile::write(encoded.as_bytes(), path, Access::Inherit)?;
        Ok(())
    })();
    if let Err(error) = result {
        log_persistence_error(format!("Could not save workspace layout: {error}"));
        return false;
    }
    true
}
