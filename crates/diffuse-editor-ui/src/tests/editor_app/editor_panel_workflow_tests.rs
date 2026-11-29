//! Ported from `Editor/Tests/EditorAppTests/EditorPanelWorkflowTests.swift`.
//!
//! The hierarchy, inspector search, asset selection and console cases run
//! against the migrated models. The remaining cases depend on
//! `InspectorComponentFilter`,
//! `EditorAISettingsDraft`, `AssetBrowserOrdering` and `AssetFolderListing`
//! (`asset_browser/asset_browser_panel.rs`).

use crate::panels::asset_browser::asset_browser_selection::AssetBrowserSelectionModel;
use crate::panels::console::console_panel::{
    ConsoleEntryExport, ConsoleEntryFilter, ConsoleScrollGeometry,
};
use diffuse_editor_core::state::editor_state::{EditorConsoleEntry, EditorConsoleSeverity};

/// Console filtering combines severity and case-insensitive text search.
#[test]
fn console_filtering() {
    use EditorConsoleSeverity::*;
    let mut entries = [
        EditorConsoleEntry::new(1, Info, "Imported castle.glb"),
        EditorConsoleEntry::new(2, Warning, "Missing material"),
        EditorConsoleEntry::new(3, Error, "Build failed"),
    ];
    entries[1].detail = Some("Castle roof uses fallback".into());
    entries[2].detail = Some("Shader compiler exited".into());
    for (severities, query, expected) in [
        (vec![Warning], "CASTLE", vec![2]),
        (vec![Warning, Error], "", vec![2, 3]),
        (EditorConsoleSeverity::ALL.to_vec(), "roof uses", vec![2]),
    ] {
        let visible =
            ConsoleEntryFilter::filter(&entries, &severities.into_iter().collect(), query);
        assert_eq!(
            visible
                .into_iter()
                .map(|entry| entry.id)
                .collect::<Vec<_>>(),
            expected
        );
    }
}

/// Console copy keeps severity, message, multiline detail, and ordering.
#[test]
fn console_export() {
    let mut warning =
        EditorConsoleEntry::new(1, EditorConsoleSeverity::Warning, "Missing material");
    warning.detail = Some("surface 2\nusing fallback".into());
    let error = EditorConsoleEntry::new(2, EditorConsoleSeverity::Error, "Build failed");
    assert_eq!(
        ConsoleEntryExport::formatted(&[warning, error]),
        "[WARNING] Missing material\nsurface 2\nusing fallback\n[ERROR] Build failed"
    );
}

/// Console follow offset moves to the tail without scrolling past it.
#[test]
fn console_follow_geometry() {
    assert_eq!(
        ConsoleScrollGeometry::bottom_offset(15.0, 260.0, 200.0),
        75.0
    );
    assert_eq!(
        ConsoleScrollGeometry::bottom_offset(15.0, 190.0, 200.0),
        15.0
    );
}

fn selected_ids(selection: &AssetBrowserSelectionModel) -> Vec<String> {
    selection.selected_ids().iter().cloned().collect()
}

/// Asset browser selection supports range and modifier toggles.
#[test]
fn asset_browser_selection() {
    use diffuse_kernel::input_event::KeyModifiers;

    let visible_ids: Vec<String> = ["a", "b", "c", "d", "e"]
        .into_iter()
        .map(str::to_owned)
        .collect();
    let mut selection = AssetBrowserSelectionModel::new();

    selection.select("b", &visible_ids, KeyModifiers::default());
    selection.select("d", &visible_ids, KeyModifiers::LEFT_SHIFT);
    assert_eq!(selected_ids(&selection), ["b", "c", "d"]);

    selection.select("c", &visible_ids, KeyModifiers::LEFT_GUI);
    assert_eq!(selected_ids(&selection), ["b", "d"]);

    selection.select(
        "e",
        &visible_ids,
        KeyModifiers::LEFT_GUI | KeyModifiers::LEFT_SHIFT,
    );
    assert_eq!(selected_ids(&selection), ["b", "c", "d", "e"]);
    selection.select_all(&["a".to_owned(), "e".to_owned()]);
    assert_eq!(selected_ids(&selection), ["a", "e"]);
    selection.clear();
    assert!(selection.selected_ids().is_empty());
}

/// Asset browser keyboard navigation stays within visible results.
#[test]
fn asset_browser_keyboard_navigation() {
    let visible_ids: Vec<String> = ["a", "b", "c"].into_iter().map(str::to_owned).collect();
    assert_eq!(
        AssetBrowserSelectionModel::adjacent_asset_id(None, &visible_ids, 1),
        Some("a".to_owned())
    );
    assert_eq!(
        AssetBrowserSelectionModel::adjacent_asset_id(Some("b"), &visible_ids, -1),
        Some("a".to_owned())
    );
    assert_eq!(
        AssetBrowserSelectionModel::adjacent_asset_id(Some("c"), &visible_ids, 1),
        None
    );
    assert_eq!(
        AssetBrowserSelectionModel::adjacent_asset_id(None, &visible_ids, -1),
        Some("c".to_owned())
    );
}

fn hierarchy_fixture() -> Vec<EditorSceneNode> {
    vec![
        EditorSceneNode::new(
            1,
            "World",
            "Group",
            vec![
                EditorSceneNode::new(2, "Player Camera", "Camera", vec![]),
                EditorSceneNode::new(
                    3,
                    "Player",
                    "Mesh",
                    vec![EditorSceneNode::new(4, "Weapon", "Mesh", vec![])],
                ),
            ],
        ),
        EditorSceneNode::new(5, "Key Light", "Light", vec![]),
    ]
}

use crate::panels::hierarchy::hierarchy_panel_model::{
    HierarchyDropDestination, HierarchyDropPosition, HierarchyPanelModel, HierarchySearchDirection,
};
use crate::panels::inspector::inspector_panel::InspectorSectionFilter;
use diffuse_editor_core::scene::editor_inspector_schema::{
    EditorInspectorField, EditorInspectorFieldGroup, EditorInspectorFieldValue,
    EditorInspectorSection,
};
use diffuse_editor_core::scene::models::editor_scene_node::EditorSceneNode;

#[test]
fn hierarchy_search_navigation() {
    use HierarchySearchDirection::*;
    let roots = hierarchy_fixture();
    assert_eq!(HierarchyPanelModel::all_entity_ids(&roots), [1, 2, 3, 4, 5]);
    let matches = HierarchyPanelModel::matching_entity_ids(&roots, " PLAYER ");
    assert_eq!(matches, [2, 3]);
    assert_eq!(
        HierarchyPanelModel::search_destination(&matches, None, Next),
        Some(2)
    );
    assert_eq!(
        HierarchyPanelModel::search_destination(&matches, Some(3), Next),
        Some(2)
    );
    assert_eq!(
        HierarchyPanelModel::search_destination(&matches, Some(2), Previous),
        Some(3)
    );
    assert_eq!(
        HierarchyPanelModel::search_destination(&[], Some(2), Previous),
        None
    );
}

#[test]
fn hierarchy_relationships() {
    let roots = hierarchy_fixture();
    assert_eq!(HierarchyPanelModel::ancestor_ids(4, &roots), [1, 3]);
    assert!(HierarchyPanelModel::ancestor_ids(1, &roots).is_empty());
    assert_eq!(
        HierarchyPanelModel::descendant_ids(&[3].into(), &roots, false),
        [4].into()
    );
    assert_eq!(
        HierarchyPanelModel::descendant_ids(&[1, 3].into(), &roots, true),
        [1, 2, 3, 4].into()
    );
}

#[test]
fn hierarchy_move_to_root_availability() {
    let roots = hierarchy_fixture();
    for (ids, allowed) in [
        (&[][..], false),
        (&[1], false),
        (&[3], true),
        (&[1, 3], false),
        (&[3, 4], true),
        (&[2, 3], true),
    ] {
        assert_eq!(
            HierarchyPanelModel::can_move_selection_to_root(&ids.iter().copied().collect(), &roots),
            allowed
        );
    }
}

#[test]
fn hierarchy_drop_destinations() {
    use HierarchyDropPosition::*;
    let roots = hierarchy_fixture();
    for (position, parent_id, index) in [(Before, 1, 1), (Inside, 3, 1), (After, 1, 2)] {
        assert_eq!(
            HierarchyPanelModel::drop_destination(3, position, &roots),
            Some(HierarchyDropDestination {
                parent_id: Some(parent_id),
                index
            })
        );
    }
    assert_eq!(
        HierarchyPanelModel::drop_destination(999, Inside, &roots),
        None
    );
    assert!(!HierarchyPanelModel::can_drop(3, 4, Inside, &roots));
    assert!(!HierarchyPanelModel::can_drop(1, 1, After, &roots));
    assert!(HierarchyPanelModel::can_drop(4, 2, Before, &roots));
}

#[test]
fn inspector_search_preserves_controls_for_matching_group_fields() {
    let field = |id, label, value: &str| {
        EditorInspectorField::new(
            id,
            label,
            EditorInspectorFieldValue::ReadOnly(value.to_owned()),
        )
    };
    let section = EditorInspectorSection::with_groups(
        "scripts",
        "Scripts",
        vec![
            field("speed", "Velocity", "Fast"),
            field("enabled", "Enabled", "On"),
            field("status", "Status", "Ready"),
            field("script", "Script", "Mover"),
            field("remove", "Remove", ""),
            field("unrelated", "Size", "Large"),
        ],
        vec![EditorInspectorFieldGroup::new(
            "instance",
            "Movement",
            vec!["speed".into()],
            "enabled",
            "status",
            "script",
            vec!["remove".into()],
        )],
        None,
        true,
    );
    let fields = |query| {
        InspectorSectionFilter::filter(std::slice::from_ref(&section), query)
            .into_iter()
            .flat_map(|section| section.fields.into_iter().map(|field| field.id))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        fields(" FAST "),
        ["speed", "enabled", "status", "script", "remove"]
    );
    assert_eq!(
        fields("movement"),
        ["speed", "enabled", "status", "script", "remove"]
    );
    assert_eq!(fields("scripts").len(), 6);
    assert!(fields("missing").is_empty());
}
