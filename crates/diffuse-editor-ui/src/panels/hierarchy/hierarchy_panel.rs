//! Scene outline from HierarchyPanel.swift.

use std::collections::{BTreeSet, HashSet};
use std::path::PathBuf;
use std::rc::Rc;

use cove_platform::KeyEvent;
use cove_ui::prelude::ContextMenuExt;
use cove_ui_compose::core_exports::cove_imaging::BundleImageResource;
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::data::lists::Selection;
use cove_ui_compose::primitives::data::lists::tree::{Tree, TreeDropPosition, TreeOptions};
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{
    Menu, MenuEntry, MenuItem, MenuItemRole, Popover, PopoverOverflow, PopoverPlacement,
    PopoverSurface, PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::primitives::text::text_field::TextField;
use cove_ui_compose::primitives::text::text_field::text_field::TextFieldEvents;
use cove_ui_compose::primitives::text::text_field::text_field_options::{
    TextFieldBehavior, TextFieldDecoration, TextFieldSize,
};
use cove_ui_compose::scene_core::Binding;
use cove_ui_compose::theme::styles::components::tree_row_style::{
    TreeRowStyleScope, TreeRowStyleViewExt,
};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, Column, EmptyView, HorizontalAlignment, LayoutDebugExt, Row, Scancode, Scope, State,
    TupleView, VerticalAlignment, View,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::scene::adapter::spawn::EditorEntityTemplate;
use diffuse_editor_core::scene::models::editor_scene_node::EditorSceneNode;
use diffuse_editor_core::state::editor_reducer::EditorAction;
use diffuse_editor_core::state::editor_state::EditorConsoleSeverity;

use crate::commands::policy::EditorSceneAuthoringPolicy;
use crate::commands::shortcut::{EditorShortcut, EditorShortcutKey};
use crate::localization::localized;
use crate::panels::shared::editor_panel_components::{
    EditorPanelEmptyState, EditorPanelIconButton, EditorPanelSearchBar, EditorTreeRowStyle,
};
use crate::resources_support::EditorAppResourceBundle;

use super::hierarchy_panel_model::{
    HierarchyDropPosition, HierarchyPanelModel, HierarchySearchDirection,
};

#[derive(Clone)]
pub struct HierarchyPanel {
    app: Rc<EditorApplication>,
    search: State<TextBuffer>,
    expanded: State<HashSet<u64>>,
    renaming: State<Option<u64>>,
    draft: State<TextBuffer>,
    rename_request: State<u64>,
    create_open: State<bool>,
    actions_open: State<bool>,
}

impl HierarchyPanel {
    pub fn new(app: Rc<EditorApplication>) -> Self {
        let expanded = app
            .scene
            .default_expanded_entity_ids()
            .into_iter()
            .collect();
        Self {
            app,
            search: State::new(TextBuffer::default()),
            expanded: State::new(expanded),
            renaming: State::new(None),
            draft: State::new(TextBuffer::default()),
            rename_request: State::new(0),
            create_open: State::new(false),
            actions_open: State::new(false),
        }
    }

    fn can_edit(&self) -> bool {
        EditorSceneAuthoringPolicy::can_edit_scene(self.app.store.playback_state())
    }

    fn can_mutate(&self, selected: &BTreeSet<u64>) -> bool {
        self.can_edit()
            && selected
                .iter()
                .all(|id| !self.app.scene.is_entity_locked(*id))
    }

    fn select(&self, id: Option<u64>) {
        self.app.store.dispatch(EditorAction::SetSelectedEntity(id));
    }

    fn select_set(&self, ids: BTreeSet<u64>) {
        if ids != self.app.store.selected_entity_ids() {
            self.app
                .store
                .dispatch(EditorAction::SetSelectedEntities(ids));
        }
    }

    fn set_primary(&self, id: u64) {
        if self.app.store.selected_entity_id() != Some(id) {
            self.app
                .store
                .dispatch(EditorAction::SetPrimarySelectedEntity(Some(id)));
        }
    }

    fn selected_or_row(&self, id: u64) -> BTreeSet<u64> {
        let selected = self.app.store.selected_entity_ids();
        if selected.contains(&id) {
            selected
        } else {
            BTreeSet::from([id])
        }
    }

    fn reveal(&self, ids: impl IntoIterator<Item = u64>) {
        let mut expanded = self.expanded.get();
        let previous = expanded.len();
        expanded.extend(ids);
        if expanded.len() != previous {
            self.expanded.set(expanded);
        }
    }

    fn search_match(&self, direction: HierarchySearchDirection, roots: &[EditorSceneNode]) {
        let matches =
            HierarchyPanelModel::matching_entity_ids(roots, &self.search.get().string_value());
        if let Some(id) = HierarchyPanelModel::search_destination(
            &matches,
            self.app.store.selected_entity_id(),
            direction,
        ) {
            self.reveal(HierarchyPanelModel::ancestor_ids(id, roots));
            self.select(Some(id));
        }
    }

    fn begin_rename(&self, selected: &BTreeSet<u64>) {
        if selected.len() == 1
            && self.can_mutate(selected)
            && let Some(entity) = self.app.scene.entity_summary(selected.first().copied())
        {
            self.draft.set(TextBuffer::from(entity.name));
            self.rename_request
                .set(self.rename_request.get().wrapping_add(1));
            self.renaming.set(Some(entity.id));
        }
    }

    fn commit_rename(&self, id: u64) {
        if self.renaming.get() != Some(id) || !self.can_mutate(&BTreeSet::from([id])) {
            return;
        }
        let draft = self.draft.get().string_value();
        let name = draft.trim();
        if name.is_empty() {
            self.log(
                "Entity name cannot be empty",
                EditorConsoleSeverity::Warning,
            );
            self.rename_request
                .set(self.rename_request.get().wrapping_add(1));
        } else if self.app.scene.rename_entity(id, name) {
            self.renaming.set(None);
        } else {
            self.log("Could not rename entity", EditorConsoleSeverity::Error);
        }
    }

    fn duplicate(&self, selected: &BTreeSet<u64>) {
        if self.can_mutate(selected)
            && let Some(copies) = self.app.scene.duplicate_entities(selected)
            && copies.len() == selected.len()
        {
            let primary = self.app.store.selected_entity_id();
            let index = selected.iter().position(|id| Some(*id) == primary);
            self.select_set(copies.iter().copied().collect());
            if let Some(index) = index {
                self.set_primary(copies[index]);
            }
        }
    }

    fn delete(&self, selected: &BTreeSet<u64>) {
        if self.can_mutate(selected) && self.app.scene.delete_entities(selected) {
            self.renaming.set(None);
            self.select(None);
        }
    }

    fn toggle_visibility(&self, selected: &BTreeSet<u64>) {
        if self.can_edit() {
            let show = selected
                .iter()
                .all(|id| !self.app.scene.is_hierarchy_visible(*id));
            self.app.scene.set_hierarchy_visibility(show, selected);
        }
    }

    fn toggle_lock(&self, selected: &BTreeSet<u64>) {
        if self.can_edit() {
            let lock = !selected
                .iter()
                .all(|id| self.app.scene.is_entity_locked(*id));
            self.app.scene.set_entity_locked(lock, selected);
        }
    }

    fn handle_key(&self, key: &KeyEvent, matches: &[u64]) -> bool {
        if key.is_repeat {
            return false;
        }
        let primary = key.modifiers.has_gui() || key.modifiers.has_ctrl();
        if primary && key.scancode == Scancode::A {
            if !matches.is_empty() {
                self.select_set(matches.iter().copied().collect());
            }
            return true;
        }
        let selected = self.app.store.selected_entity_ids();
        if selected.is_empty() {
            return false;
        }
        if !self.can_edit()
            && (matches!(
                key.scancode,
                Scancode::BACKSPACE | Scancode::DELETE | Scancode::V | Scancode::L | Scancode::F2
            ) || (primary && key.scancode == Scancode::D))
        {
            self.log(
                "Stop simulation before editing the hierarchy",
                EditorConsoleSeverity::Warning,
            );
            return true;
        }
        if primary && key.scancode == Scancode::D {
            self.duplicate(&selected);
            return true;
        }
        if !key.modifiers.is_empty() {
            return false;
        }
        match key.scancode {
            Scancode::BACKSPACE | Scancode::DELETE => self.delete(&selected),
            Scancode::F2 => self.begin_rename(&selected),
            Scancode::F => self.app.scene.frame_entities_default(&selected),
            Scancode::V => self.toggle_visibility(&selected),
            Scancode::L => self.toggle_lock(&selected),
            _ => return false,
        }
        true
    }

    fn log(&self, message: &str, severity: EditorConsoleSeverity) {
        self.app.store.dispatch(EditorAction::AppendConsoleMessage {
            message: localized(message),
            severity,
            detail: None,
            target: None,
            next_step: None,
        });
    }

    fn selection_actions(
        &self,
        selected: BTreeSet<u64>,
        roots: &[EditorSceneNode],
    ) -> Vec<MenuEntry> {
        if selected.is_empty() {
            return Vec::new();
        }
        let editing = self.can_edit();
        let can_mutate = self.can_mutate(&selected);
        let hidden = selected
            .iter()
            .all(|id| !self.app.scene.is_hierarchy_visible(*id));
        let locked = selected
            .iter()
            .all(|id| self.app.scene.is_entity_locked(*id));
        let renderable = selected
            .iter()
            .any(|id| self.app.scene.hierarchy_has_renderable_content(*id));
        let can_move = HierarchyPanelModel::can_move_selection_to_root(&selected, roots);
        let descendants = HierarchyPanelModel::descendant_ids(&selected, roots, true);
        let item = |id, title, callback: fn(&Self, &BTreeSet<u64>)| {
            let panel = self.clone();
            let selected = selected.clone();
            MenuItem::new(id, localized(title), move || callback(&panel, &selected))
        };
        let descendant_count = descendants.len();
        vec![
            MenuEntry::Item(
                item(3, "Rename", Self::begin_rename)
                    .shortcut("F2")
                    .enabled(can_mutate && selected.len() == 1),
            ),
            MenuEntry::Item(
                item(4, "Duplicate", Self::duplicate)
                    .shortcut(EditorShortcut::new(EditorShortcutKey::letter('D')).label())
                    .enabled(can_mutate),
            ),
            MenuEntry::Item(
                item(5, "Frame Selected", |panel, ids| {
                    panel.app.scene.frame_entities_default(ids);
                })
                .shortcut("F"),
            ),
            MenuEntry::Item(
                MenuItem::new(6, localized("Select Descendants"), {
                    let panel = self.clone();
                    move || panel.select_set(descendants.clone())
                })
                .enabled(descendant_count > selected.len()),
            ),
            MenuEntry::separator(7),
            MenuEntry::Item(
                item(
                    8,
                    if hidden { "Show" } else { "Hide" },
                    Self::toggle_visibility,
                )
                .shortcut("V")
                .enabled(editing && renderable),
            ),
            MenuEntry::Item(
                item(9, if locked { "Unlock" } else { "Lock" }, Self::toggle_lock)
                    .shortcut("L")
                    .enabled(editing),
            ),
            MenuEntry::Item(
                item(10, "Move to Root", |panel, ids| {
                    if panel.can_mutate(ids) && !panel.app.scene.move_entities_to_root(ids) {
                        panel.log(
                            "Could not move selection to root",
                            EditorConsoleSeverity::Warning,
                        );
                    }
                })
                .enabled(can_mutate && can_move),
            ),
            MenuEntry::separator(11),
            MenuEntry::Item(
                item(12, "Delete", Self::delete)
                    .shortcut("Delete")
                    .role(MenuItemRole::Destructive)
                    .enabled(can_mutate),
            ),
        ]
    }

    fn create_entries(&self) -> Vec<MenuEntry> {
        let parent = self
            .app
            .store
            .selected_entity_id()
            .filter(|id| !self.app.scene.is_entity_locked(*id));
        let item = |index, template: EditorEntityTemplate, parent: Option<u64>| {
            let title = localized(template.display_name());
            let label = if parent.is_some() {
                localized("%@ as Child").replace("%@", &title)
            } else {
                title
            };
            let panel = self.clone();
            MenuEntry::Item(MenuItem::new(index, label, move || {
                if !panel.can_edit()
                    || parent.is_some_and(|id| panel.app.scene.is_entity_locked(id))
                {
                    return;
                }
                if let Some(id) = panel.app.scene.spawn_entity(template, None, parent) {
                    panel.reveal(parent);
                    panel.select(Some(id));
                } else {
                    panel.log("Could not create entity", EditorConsoleSeverity::Error);
                }
            }))
        };
        let mut entries: Vec<_> = EditorEntityTemplate::ALL
            .into_iter()
            .enumerate()
            .map(|(index, template)| item(index as u64, template, None))
            .collect();
        if parent.is_some() {
            entries.push(MenuEntry::separator(6));
            entries.extend(
                EditorEntityTemplate::ALL
                    .into_iter()
                    .enumerate()
                    .map(|(index, template)| item(7 + index as u64, template, parent)),
            );
        }
        entries
    }

    fn toolbar(&self, roots: Rc<Vec<EditorSceneNode>>, query: &str, matches: usize) -> AnyView {
        fn collect_parents(roots: &[EditorSceneNode], parents: &mut HashSet<u64>) {
            for node in roots {
                if !node.children.is_empty() {
                    parents.insert(node.id);
                    collect_parents(&node.children, parents);
                }
            }
        }
        let mut parents = HashSet::new();
        collect_parents(&roots, &mut parents);
        let has_parents = !parents.is_empty();
        let mut entries = vec![
            MenuEntry::Item(
                MenuItem::new(0, localized("Expand All"), {
                    let expanded = self.expanded.clone();
                    move || expanded.set(parents.clone())
                })
                .enabled(has_parents),
            ),
            MenuEntry::Item(
                MenuItem::new(1, localized("Collapse All"), {
                    let expanded = self.expanded.clone();
                    move || expanded.set(HashSet::new())
                })
                .enabled(!self.expanded.binding().get().is_empty()),
            ),
            MenuEntry::separator(2),
        ];
        entries.extend(self.selection_actions(self.app.store.selected_entity_ids(), &roots));
        let create = if self.can_edit() {
            menu_button(
                ui_icons::action::plus(),
                "Create Entity",
                240.0,
                self.create_open.clone(),
                self.create_entries(),
            )
        } else {
            AnyView::new(EditorPanelIconButton::new(
                ui_icons::action::plus(),
                localized("Stop simulation to edit the scene"),
                false,
                || {},
            ))
        };
        let mut actions = vec![
            create,
            menu_button(
                ui_icons::action::more_horizontal(),
                "Hierarchy Actions",
                220.0,
                self.actions_open.clone(),
                entries,
            ),
        ];
        if !query.is_empty() {
            for (direction, icon, title) in [
                (
                    HierarchySearchDirection::Previous,
                    ui_icons::navigation::chevron_up(),
                    "Previous Match",
                ),
                (
                    HierarchySearchDirection::Next,
                    ui_icons::navigation::chevron_down(),
                    "Next Match",
                ),
            ] {
                let panel = self.clone();
                let roots = roots.clone();
                actions.push(AnyView::new(EditorPanelIconButton::new(
                    icon,
                    localized(title),
                    matches > 0,
                    move || panel.search_match(direction, &roots),
                )));
            }
        }
        AnyView::new(EditorPanelSearchBar::with_actions(
            localized("Search Hierarchy"),
            self.search.binding(),
            (!query.is_empty()).then(|| format!("{matches} / {}", self.app.scene.entity_count())),
            Some(Rc::new({
                let panel = self.clone();
                move || panel.search_match(HierarchySearchDirection::Next, &roots)
            })),
            Some(Rc::new({
                let search = self.search.clone();
                move || search.set(TextBuffer::default())
            })),
            None,
            AnyView::new(TupleView::new(actions)),
        ))
    }

    fn row(
        &self,
        node: &EditorSceneNode,
        roots: Rc<Vec<EditorSceneNode>>,
        query: &str,
        selected: bool,
    ) -> AnyView {
        let id = node.id;
        let content = if self.renaming.binding().get() == Some(id) {
            let mut field = TextField::new(localized("Name"), self.draft.binding())
                .behavior(TextFieldBehavior {
                    max_length: Some(128),
                    ..Default::default()
                })
                .decoration(TextFieldDecoration {
                    size: TextFieldSize::Mini,
                    ..TextFieldDecoration::default()
                })
                .events(TextFieldEvents {
                    on_submit: Some(Rc::new({
                        let panel = self.clone();
                        move || panel.commit_rename(id)
                    })),
                    on_blur: Some(Rc::new({
                        let panel = self.clone();
                        move || panel.commit_rename(id)
                    })),
                    on_cancel: Some(Rc::new({
                        let renaming = self.renaming.clone();
                        move || renaming.set(None)
                    })),
                    ..TextFieldEvents::default()
                });
            field.navigation.focus_request_id = Some(self.rename_request.binding().get());
            AnyView::new(field)
        } else {
            hierarchy_name(node, query)
        };
        let icon = Icon::with_semantic(
            hierarchy_icon(entity_icon_name(&node.kind)),
            18.0,
            if selected {
                SemanticColorRef::on_surface()
            } else {
                SemanticColorRef::on_surface_variant()
            },
        )
        .frame_size(18.0, 26.0);
        let content = Row::new(
            VerticalAlignment::Center,
            7.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(icon),
                AnyView::new(content.flex_with(1.0, 1.0, Some(0.0))),
            ])),
        )
        .frame_height(26.0)
        .clipped();
        AnyView::new(content.context_menu_with(
            {
                let panel = self.clone();
                move || panel.selection_actions(panel.selected_or_row(id), &roots)
            },
            {
                let panel = self.clone();
                move || panel.set_primary(id)
            },
        ))
    }

    fn row_actions(&self, id: u64) -> AnyView {
        let visible = self.app.scene.is_hierarchy_visible(id);
        let locked = self.app.scene.is_entity_locked(id);
        AnyView::new(Row::new(
            VerticalAlignment::Center,
            2.0,
            AnyView::new(TupleView::new(vec![
                AnyView::new(EditorPanelIconButton::new(
                    if visible {
                        hierarchy_icon("eye")
                    } else {
                        hierarchy_icon("eye-slash")
                    },
                    localized(if visible { "Hide" } else { "Show" }),
                    self.can_edit(),
                    {
                        let panel = self.clone();
                        move || panel.toggle_visibility(&panel.selected_or_row(id))
                    },
                )),
                AnyView::new(EditorPanelIconButton::new(
                    if locked {
                        hierarchy_icon("lock-closed")
                    } else {
                        hierarchy_icon("lock-open")
                    },
                    localized(if locked { "Unlock" } else { "Lock" }),
                    self.can_edit(),
                    {
                        let panel = self.clone();
                        move || panel.toggle_lock(&panel.selected_or_row(id))
                    },
                )),
            ])),
        ))
    }

    fn tree(&self, roots: Rc<Vec<EditorSceneNode>>, query: &str, matches: Vec<u64>) -> AnyView {
        let mut options: TreeOptions<EditorSceneNode, u64> = TreeOptions::default();
        options.layout.row_height = 26.0;
        options.layout.row_spacing = 0.0;
        options.layout.indentation = 16.0;
        options.layout.disclosure_width = 18.0;
        options.layout.trailing_slot_width = 58.0;
        options.selection.expanded = Some(self.expanded.binding());
        options.selection.ids = Selection::multiple(Binding::new(
            {
                let store = self.app.store.clone();
                move || store.selected_entity_ids()
            },
            {
                let panel = self.clone();
                move |ids| panel.select_set(ids)
            },
        ));
        options.events.on_select_change = Some(Rc::new({
            let panel = self.clone();
            move |node, _, selected| {
                if selected.iter().any(|key| key.id == node.id) {
                    panel.set_primary(node.id);
                }
            }
        }));
        options.events.on_key_command = Some(Rc::new({
            let panel = self.clone();
            move |key, _| panel.handle_key(key, &matches)
        }));
        options.search.query = query.to_owned();
        options.search.text = Some(Rc::new(|node| node.name.clone()));
        options.slots.disclosure = Some(Rc::new(|expanded| {
            AnyView::new(Icon::with_semantic(
                hierarchy_icon(if expanded {
                    "triangle-down"
                } else {
                    "triangle-right"
                }),
                12.0,
                SemanticColorRef::on_surface_variant(),
            ))
        }));
        options.slots.trailing = Some(Rc::new({
            let panel = self.clone();
            move |node, _, _, _, _, _| panel.row_actions(node.id)
        }));
        options.drag.is_enabled = self.can_edit();
        options.drag.can_drag = Some(Rc::new({
            let panel = self.clone();
            move |node| panel.can_edit() && !panel.app.scene.is_entity_locked(node.id)
        }));
        options.drag.can_drop = Some(Rc::new({
            let panel = self.clone();
            let roots = roots.clone();
            move |source, target, position| {
                panel.can_edit()
                    && !panel.app.scene.is_entity_locked(target.id)
                    && HierarchyPanelModel::can_drop(
                        source.id,
                        target.id,
                        drop_position(position),
                        &roots,
                    )
            }
        }));
        options.drag.on_drop = Some(Rc::new({
            let panel = self.clone();
            move |source, target, position| {
                let roots = panel.app.scene.roots();
                let position = drop_position(position);
                if panel.can_mutate(&BTreeSet::from([source.id, target.id]))
                    && HierarchyPanelModel::can_drop(source.id, target.id, position, &roots)
                    && let Some(destination) =
                        HierarchyPanelModel::drop_destination(target.id, position, &roots)
                {
                    if panel
                        .app
                        .scene
                        .move_entity(source.id, destination.parent_id, destination.index as i64)
                        .is_none()
                    {
                        panel.log(
                            "Could not move hierarchy entity",
                            EditorConsoleSeverity::Error,
                        );
                    } else if position == HierarchyDropPosition::Inside {
                        panel.reveal([target.id]);
                    }
                }
            }
        }));
        let panel = self.clone();
        let query = query.to_owned();
        AnyView::new(
            Tree::new(
                roots.as_ref().clone(),
                |node| node.id,
                |node| node.children.clone(),
                move |node, state| panel.row(node, roots.clone(), &query, state.is_selected),
            )
            .options(options)
            .tree_row_style_scoped(EditorTreeRowStyle, TreeRowStyleScope::Row)
            .padding_edges(0.0, 4.0)
            .debug_name("editor-hierarchy-tree"),
        )
    }
}

impl View for HierarchyPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        self.app.store.scene_revision();
        let roots = Rc::new(self.app.scene.roots());
        let search = self.search.binding().get().string_value();
        let query = search.trim();
        let matches = HierarchyPanelModel::matching_entity_ids(&roots, query);
        let toolbar = self.toolbar(roots.clone(), query, matches.len());
        let results = if roots.is_empty() {
            AnyView::new(EditorPanelEmptyState::without_detail(localized(
                "Scene is empty",
            )))
        } else if matches.is_empty() {
            AnyView::new(EditorPanelEmptyState::without_detail(localized(
                "No matching entities",
            )))
        } else {
            self.tree(roots, query, matches)
        };
        AnyView::new(
            Column::new(
                HorizontalAlignment::Leading,
                0.0,
                AnyView::new(TupleView::new(vec![
                    AnyView::new(toolbar.fill_width()),
                    AnyView::new(results.fill_width().flex(1.0)),
                ])),
            )
            .debug_name("editor-hierarchy"),
        )
    }
}

fn hierarchy_name(node: &EditorSceneNode, query: &str) -> AnyView {
    let font = if node.children.is_empty() {
        SemanticFontRef::body()
    } else {
        SemanticFontRef::body_strong()
    };
    let plain = |text: &str| {
        AnyView::new(
            Text::new(text)
                .truncating_tail()
                .semantic_font(font.clone()),
        )
    };
    let needle = query.to_lowercase();
    if query.chars().count() < 2 {
        return plain(&node.name);
    }
    let folded = node.name.to_lowercase();
    let Some(start) = folded.find(&needle) else {
        return plain(&node.name);
    };
    let end = start + needle.len();
    // Lowercasing can change a Unicode scalar's byte length. Map the folded
    // offsets back to character boundaries in the displayed name.
    let mut byte = 0;
    let mut first = None;
    for (source, character) in node.name.char_indices() {
        let next = byte + character.to_lowercase().map(char::len_utf8).sum::<usize>();
        if first.is_none() && next > start {
            first = Some(source);
        }
        if next >= end
            && let Some(first) = first
        {
            let last = source + character.len_utf8();
            return AnyView::new(
                Row::new(
                    VerticalAlignment::Center,
                    0.0,
                    AnyView::new(TupleView::new(vec![
                        plain(&node.name[..first]),
                        AnyView::new(
                            Text::new(&node.name[first..last])
                                .truncating_tail()
                                .semantic_font(SemanticFontRef::body_strong())
                                .semantic_foreground(SemanticColorRef::accent()),
                        ),
                        plain(&node.name[last..]),
                    ])),
                )
                .clipped(),
            );
        }
        byte = next;
    }
    plain(&node.name)
}

fn hierarchy_icon(name: &str) -> BundleImageResource {
    if let Some(bundle) = EditorAppResourceBundle::bundle_if_available() {
        return BundleImageResource::svg(
            name,
            bundle.root().to_path_buf(),
            Some(PathBuf::from("HierarchyIcons")),
        );
    }
    match name {
        "camera" => ui_icons::media::camera(),
        "light-bulb" => ui_icons::editor::lightbulb(),
        "squares-2x2" => ui_icons::layout::grid(),
        "crosshair" => ui_icons::action::crosshair(),
        "arrow-path" => ui_icons::navigation::rotate_cw(),
        "eye" => ui_icons::status::eye(),
        "eye-slash" => ui_icons::status::eye_off(),
        "lock-closed" => ui_icons::status::lock(),
        "lock-open" => ui_icons::status::unlock(),
        "triangle-down" => ui_icons::navigation::chevron_down(),
        "triangle-right" => ui_icons::navigation::chevron_right(),
        _ => ui_icons::editor::box_(),
    }
}

fn entity_icon_name(kind: &str) -> &'static str {
    let kind = kind.to_lowercase();
    if kind.contains("camera") {
        "camera"
    } else if kind.contains("light") {
        "light-bulb"
    } else if kind.contains("group") {
        "squares-2x2"
    } else if kind.contains("socket") || kind.contains("locator") {
        "crosshair"
    } else if kind.contains("constraint") {
        "arrow-path"
    } else {
        "cube"
    }
}

fn drop_position(position: TreeDropPosition) -> HierarchyDropPosition {
    match position {
        TreeDropPosition::Before => HierarchyDropPosition::Before,
        TreeDropPosition::Inside => HierarchyDropPosition::Inside,
        TreeDropPosition::After => HierarchyDropPosition::After,
    }
}

fn menu_button(
    icon: BundleImageResource,
    label: &str,
    width: f32,
    present: State<bool>,
    entries: Vec<MenuEntry>,
) -> AnyView {
    if entries.is_empty() {
        return AnyView::new(EmptyView);
    }
    AnyView::new(
        Popover::new(
            Icon::with_semantic(icon, 14.0, SemanticColorRef::on_surface_variant())
                .frame_size(24.0, 24.0),
            Menu::new(entries).width(width).on_item_activated({
                let present = present.clone();
                move || present.set(false)
            }),
        )
        .trigger_description(PopoverTriggerDescription {
            label: localized(label),
            value: String::new(),
            help: None,
        })
        .is_presented(present.binding())
        .width(width)
        .placement(PopoverPlacement::BottomTrailing)
        .surface(PopoverSurface::Content)
        .overflow(PopoverOverflow::Flip),
    )
}
