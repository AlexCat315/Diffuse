//! Tests from `Editor/Tests/EditorAppTests/EditorProductivityWorkflowTests.swift`.

use cove_platform::{InputEvent, MouseButton, MouseButtonEvent, MouseMotionEvent};
use diffuse_editor_core::rendering::viewport::viewport_host::ViewportScreenFrame;
use diffuse_render::RenderDrawableSize;

use crate::panels::viewport::editor_viewport_workspace_panel::EditorGamePreviewInput;

// Game pointer input maps the displayed image to the selected resolution.
#[test]
fn game_pointer_coordinates() {
    let frame = ViewportScreenFrame::new(100.0, 80.0, 640.0, 360.0);
    let resolution = Some(RenderDrawableSize::new(1280, 720));
    let click = InputEvent::MouseButtonDown(MouseButtonEvent {
        button: MouseButton::Left,
        x: 420.0,
        y: 260.0,
        clicks: 1,
        ..MouseButtonEvent::default()
    });
    let InputEvent::MouseButtonDown(pointer) =
        EditorGamePreviewInput::map(click, frame, resolution)
    else {
        panic!("expected pointer event");
    };
    assert_eq!((pointer.x, pointer.y), (640.0, 360.0));

    let motion = InputEvent::MouseMotion(MouseMotionEvent {
        x: 420.0,
        y: 260.0,
        delta_x: 4.0,
        delta_y: -2.0,
        ..MouseMotionEvent::default()
    });
    let InputEvent::MouseMotion(moved) = EditorGamePreviewInput::map(motion, frame, resolution)
    else {
        panic!("expected motion event");
    };
    assert_eq!((moved.delta_x, moved.delta_y), (8.0, -4.0));
}

use std::fs;
use std::path::PathBuf;

use cove_ui_addons::workspace::{
    WorkspaceCommand, WorkspaceController, WorkspaceDocument, WorkspaceLayoutNode,
    WorkspacePanelDescriptor, WorkspacePanelID, WorkspacePanelRegistry, WorkspaceSlotID,
    WorkspaceTabGroupID,
};
use diffuse_editor_core::rendering::viewport::viewport_host::ViewportPresentationGeometry;
use diffuse_editor_core::state::workspace::content::EditorContent;

use crate::ai::editor_command_search::score;
use crate::root::root_view_factory::{
    WorkspaceLayoutPersistence, activate_panel, reconciled_workspace_document,
};
use crate::root::workspace::editor_workspace_defaults::EditorWorkspaceDefaults;
use crate::root::workspace::follower::EditorContentFollower;
use crate::shell::sidebar::EditorSidebar;

fn registry(entries: &[(&str, WorkspaceSlotID)]) -> WorkspacePanelRegistry {
    WorkspacePanelRegistry::new(entries.iter().map(|(id, slot)| {
        WorkspacePanelDescriptor::new((*id).into(), *id).default_slot(slot.clone())
    }))
}

fn base_registry() -> WorkspacePanelRegistry {
    registry(&[
        ("viewport", WorkspaceSlotID::center()),
        ("documents", WorkspaceSlotID::center()),
    ])
}

fn panel_names(document: &WorkspaceDocument, group: &str) -> Vec<String> {
    document
        .group(&WorkspaceTabGroupID::new(group))
        .expect("group")
        .panels
        .iter()
        .map(|panel| panel.as_str().to_owned())
        .collect()
}

// Maximizing and restoring preserve docking and do not persist a temporary layout.
#[test]
fn maximize_restore() {
    let mut original =
        EditorWorkspaceDefaults::make_document(&base_registry(), EditorContent::Scene);
    original
        .groups
        .get_mut(&WorkspaceTabGroupID::new("center"))
        .unwrap()
        .panels
        .push("documents".into());
    let mut controller = WorkspaceController::new(original.clone());
    let documents = WorkspacePanelID::from("documents");
    let result = controller.dispatch(WorkspaceCommand::ToggleMaximize(documents.clone()));
    assert!(result.did_change);
    assert!(!result.persistence_dirty);
    assert_eq!(controller.maximized_panel_id(), Some(&documents));
    assert_eq!(controller.document(), &original);
    controller.dispatch(WorkspaceCommand::RestoreMaximized);
    assert_eq!(controller.maximized_panel_id(), None);
    assert_eq!(controller.document(), &original);
    controller.dispatch(WorkspaceCommand::ToggleMaximize(documents.clone()));
    controller.dispatch(WorkspaceCommand::ClosePanel(documents.clone()));
    assert_eq!(controller.maximized_panel_id(), None);
    controller.dispatch(WorkspaceCommand::ReopenPanel(documents.clone()));
    assert!(controller.document().group_containing(&documents).is_some());
}

// Commands are searchable by localized words, multiple tokens and abbreviations.
#[test]
fn local_search() {
    assert!(score("保存 场景", "Save Scene 保存场景 scene.save").is_some());
    assert!(score("savs", "Save Scene").is_some());
    assert!(score("build texture", "Build Project").is_none());
    let exact = score("Build", "Build").unwrap();
    let partial = score("Build", "Build Project").unwrap();
    assert!(exact > partial);
}

// The center holds one kind of content, and picking another swaps it in.
#[test]
fn content_follows_center() {
    let registry = registry(&[
        ("viewport", WorkspaceSlotID::center()),
        ("documents", WorkspaceSlotID::center()),
        ("media", WorkspaceSlotID::center()),
        ("console", WorkspaceSlotID::bottom()),
        ("animation", WorkspaceSlotID::bottom()),
        ("sidebar", WorkspaceSlotID::leading()),
        ("hierarchy", WorkspaceSlotID::leading()),
        ("files", WorkspaceSlotID::leading()),
    ]);
    let code = EditorWorkspaceDefaults::make_document(&registry, EditorContent::Files);
    assert_eq!(panel_names(&code, "center"), ["documents"]);
    assert_eq!(panel_names(&code, "bottom"), ["console"]);
    let document = EditorWorkspaceDefaults::make_document(&registry, EditorContent::Scene);
    assert_eq!(panel_names(&document, "center"), ["viewport"]);
    assert_eq!(panel_names(&document, "bottom"), ["console", "animation"]);
    assert_eq!(panel_names(&document, "leading"), ["sidebar"]);

    let mut saved = document.clone();
    let center = saved
        .groups
        .get_mut(&WorkspaceTabGroupID::new("center"))
        .unwrap();
    center.panels = vec!["viewport".into(), "documents".into(), "media".into()];
    center.active_panel_id = Some("media".into());
    let reconciled = reconciled_workspace_document(saved, &registry);
    assert_eq!(panel_names(&reconciled, "center"), ["media"]);

    let mut controller = WorkspaceController::new(document);
    let sidebar = EditorSidebar::default();
    assert_eq!(
        EditorContentFollower::content(&controller, EditorContent::Files),
        EditorContent::Scene
    );
    assert!(activate_panel(
        &"documents".into(),
        &mut controller,
        &sidebar,
        &registry
    ));
    assert_eq!(panel_names(controller.document(), "center"), ["documents"]);
    assert_eq!(
        EditorContentFollower::content(&controller, EditorContent::Scene),
        EditorContent::Files
    );
    assert!(activate_panel(
        &"media".into(),
        &mut controller,
        &sidebar,
        &registry
    ));
    assert_eq!(
        EditorContentFollower::content(&controller, EditorContent::Files),
        EditorContent::Timeline
    );

    controller.dispatch(WorkspaceCommand::ToggleMaximize("media".into()));
    controller.dispatch(WorkspaceCommand::Collapse(WorkspaceTabGroupID::new(
        "leading",
    )));
    assert!(activate_panel(
        &"files".into(),
        &mut controller,
        &sidebar,
        &registry
    ));
    assert_eq!(sidebar.selection(), "files".into());
    assert!(controller.maximized_panel_id().is_none());
    assert!(
        !controller
            .document()
            .group(&WorkspaceTabGroupID::new("leading"))
            .unwrap()
            .is_collapsed
    );
}

// Game preview fits wide and portrait resolutions without stretching.
#[test]
fn preview_aspect() {
    let frame = ViewportScreenFrame::new(20.0, 10.0, 1000.0, 600.0);
    let wide = ViewportPresentationGeometry::fit(frame, Some(16.0 / 9.0));
    assert!((wide.width / wide.height - 16.0 / 9.0).abs() < 0.001);
    assert_eq!(wide.x + wide.width / 2.0, frame.x + frame.width / 2.0);
    assert_eq!(wide.y + wide.height / 2.0, frame.y + frame.height / 2.0);
    let portrait = ViewportPresentationGeometry::fit(frame, Some(9.0 / 16.0));
    assert!((portrait.width / portrait.height - 9.0 / 16.0).abs() < 0.001);
    assert_eq!(portrait.height, frame.height);
    assert!(portrait.width < frame.width);
    assert_eq!(ViewportPresentationGeometry::fit(frame, None), frame);
}

#[test]
fn persists_layout_and_recovers_invalid_documents() {
    let directory = TestDirectory::new();
    let path = directory.0.join("editor_workspace_document.json");
    let registry = base_registry();
    let storage = WorkspaceLayoutPersistence::new(&directory.0);
    let scene = storage.restore(&registry, EditorContent::Scene);
    let code = storage.restore(&registry, EditorContent::Files);
    storage.schedule(&scene);
    assert!(storage.flush(&code));
    assert_eq!(
        panel_names(&storage.restore(&registry, EditorContent::Scene), "center"),
        ["documents"]
    );
    let written = fs::read_to_string(&path).unwrap();
    assert_eq!(
        diffuse_assets::swift_json::to_sorted_pretty(&code).unwrap(),
        written
    );
    let value: serde_json::Value = serde_json::from_str(&written).unwrap();
    assert!(value["panels"].is_array());
    assert_eq!(
        value["slots"]
            .as_array()
            .unwrap()
            .chunks_exact(2)
            .find(|pair| pair[0] == "center")
            .unwrap()[1]["layout"],
        serde_json::json!({"group":{"_0":"center"}})
    );

    let mut invalid = code;
    invalid
        .slots
        .get_mut(&WorkspaceSlotID::center())
        .unwrap()
        .layout = Some(WorkspaceLayoutNode::group(WorkspaceTabGroupID::new(
        "missing",
    )));
    fs::write(
        &path,
        diffuse_assets::swift_json::to_sorted_pretty(&invalid).unwrap(),
    )
    .unwrap();
    assert_eq!(storage.restore(&registry, EditorContent::Scene), scene);
    assert!(!path.exists());
    assert_eq!(fs::read_dir(&directory.0).unwrap().count(), 1);
    assert!(storage.flush(&scene));
}

#[test]
fn retains_the_original_layout_for_unavailable_panels() {
    let directory = TestDirectory::new();
    let path = directory.0.join("editor_workspace_document.json");
    let old_registry = registry(&[
        ("viewport", WorkspaceSlotID::center()),
        ("documents", WorkspaceSlotID::center()),
        ("details", WorkspaceSlotID::trailing()),
    ]);
    let storage = WorkspaceLayoutPersistence::new(&directory.0);
    let old = EditorWorkspaceDefaults::make_document(&old_registry, EditorContent::Files);
    assert!(storage.flush(&old));
    let original = fs::read(&path).unwrap();

    let restored = storage.restore(&base_registry(), EditorContent::Scene);
    assert_eq!(panel_names(&restored, "center"), ["documents"]);
    assert!(
        restored
            .group(&WorkspaceTabGroupID::new("trailing"))
            .is_none()
    );
    storage.schedule(&restored);
    assert!(!storage.flush(&restored));
    drop(storage);
    assert_eq!(fs::read(path).unwrap(), original);
}

struct TestDirectory(PathBuf);

impl TestDirectory {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "diffuse-workspace-{}",
            diffuse_kernel::codable::new_uuid()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
}

impl Drop for TestDirectory {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            assert!(
                std::thread::panicking(),
                "could not remove test workspace: {error}"
            );
        }
    }
}
