//! Hierarchy derivations from HierarchyPanelModel.swift.

use std::collections::BTreeSet;

use diffuse_editor_core::scene::models::editor_scene_node::EditorSceneNode;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchySearchDirection {
    Previous,
    Next,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HierarchyDropPosition {
    Before,
    Inside,
    After,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HierarchyDropDestination {
    pub parent_id: Option<u64>,
    pub index: usize,
}

pub struct HierarchyPanelModel;

impl HierarchyPanelModel {
    pub fn all_entity_ids(roots: &[EditorSceneNode]) -> Vec<u64> {
        Self::matching_entity_ids(roots, "")
    }

    pub fn matching_entity_ids(roots: &[EditorSceneNode], query: &str) -> Vec<u64> {
        fn visit(nodes: &[EditorSceneNode], query: &str, ids: &mut Vec<u64>) {
            for node in nodes {
                if query.is_empty() || node.name.to_lowercase().contains(query) {
                    ids.push(node.id);
                }
                visit(&node.children, query, ids);
            }
        }

        let mut ids = Vec::new();
        visit(roots, &query.trim().to_lowercase(), &mut ids);
        ids
    }

    pub fn search_destination(
        matches: &[u64],
        current_id: Option<u64>,
        direction: HierarchySearchDirection,
    ) -> Option<u64> {
        let index = current_id.and_then(|id| matches.iter().position(|entry| *entry == id));
        match (direction, index) {
            (HierarchySearchDirection::Previous, Some(index)) if index > 0 => {
                matches.get(index - 1).copied()
            }
            (HierarchySearchDirection::Previous, _) => matches.last().copied(),
            (HierarchySearchDirection::Next, Some(index)) => {
                matches.get(index + 1).or_else(|| matches.first()).copied()
            }
            (HierarchySearchDirection::Next, None) => matches.first().copied(),
        }
    }

    pub fn descendant_ids(
        selected_ids: &BTreeSet<u64>,
        roots: &[EditorSceneNode],
        includes_selection: bool,
    ) -> BTreeSet<u64> {
        fn visit(
            nodes: &[EditorSceneNode],
            selected: &BTreeSet<u64>,
            inside: bool,
            result: &mut BTreeSet<u64>,
        ) {
            for node in nodes {
                if inside {
                    result.insert(node.id);
                }
                visit(
                    &node.children,
                    selected,
                    inside || selected.contains(&node.id),
                    result,
                );
            }
        }

        let mut result = if includes_selection {
            selected_ids.clone()
        } else {
            BTreeSet::new()
        };
        visit(roots, selected_ids, false, &mut result);
        result
    }

    pub fn ancestor_ids(entity_id: u64, roots: &[EditorSceneNode]) -> Vec<u64> {
        fn visit(nodes: &[EditorSceneNode], entity_id: u64, path: &mut Vec<u64>) -> bool {
            for node in nodes {
                if node.id == entity_id {
                    return true;
                }
                path.push(node.id);
                if visit(&node.children, entity_id, path) {
                    return true;
                }
                path.pop();
            }
            false
        }

        let mut path = Vec::new();
        visit(roots, entity_id, &mut path);
        path
    }

    pub fn can_move_selection_to_root(selected: &BTreeSet<u64>, roots: &[EditorSceneNode]) -> bool {
        selected.iter().any(|id| {
            let ancestors = Self::ancestor_ids(*id, roots);
            !ancestors.is_empty()
                && ancestors
                    .iter()
                    .all(|ancestor| !selected.contains(ancestor))
        })
    }

    pub fn drop_destination(
        target_id: u64,
        position: HierarchyDropPosition,
        roots: &[EditorSceneNode],
    ) -> Option<HierarchyDropDestination> {
        let (node, parent_id, index) = locate(target_id, roots, None)?;
        Some(match position {
            HierarchyDropPosition::Before => HierarchyDropDestination { parent_id, index },
            HierarchyDropPosition::Inside => HierarchyDropDestination {
                parent_id: Some(node.id),
                index: node.children.len(),
            },
            HierarchyDropPosition::After => HierarchyDropDestination {
                parent_id,
                index: index + 1,
            },
        })
    }

    pub fn can_drop(
        source_id: u64,
        target_id: u64,
        position: HierarchyDropPosition,
        roots: &[EditorSceneNode],
    ) -> bool {
        if source_id == target_id {
            return false;
        }
        let Some(destination) = Self::drop_destination(target_id, position, roots) else {
            return false;
        };
        let Some((source, _, _)) = locate(source_id, roots, None) else {
            return false;
        };
        destination
            .parent_id
            .is_none_or(|id| locate(id, std::slice::from_ref(source), None).is_none())
    }
}

fn locate(
    id: u64,
    nodes: &[EditorSceneNode],
    parent_id: Option<u64>,
) -> Option<(&EditorSceneNode, Option<u64>, usize)> {
    for (index, node) in nodes.iter().enumerate() {
        if node.id == id {
            return Some((node, parent_id, index));
        }
        if let Some(found) = locate(id, &node.children, Some(node.id)) {
            return Some(found);
        }
    }
    None
}
