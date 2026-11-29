//! Project file tree and document actions from Documents/Files.swift.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use cove_ui::prelude::ContextMenuExt;
use cove_ui_compose::modifiers::interaction::AccessibilityExt;
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::data::lists::Selection;
use cove_ui_compose::primitives::data::lists::tree::{
    Tree, TreeGuideStyle, TreeOptions, TreeSearchFilterPolicy,
};
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{MenuEntry, MenuItem, MenuItemRole, modal::Dialog};
use cove_ui_compose::primitives::text::text_field::text_field::TextFieldEvents;
use cove_ui_compose::primitives::text::text_field::text_field_options::TextFieldSize;
use cove_ui_compose::primitives::text::{Text, text_buffer::TextBuffer, text_field::TextField};
use cove_ui_compose::scene_core::{Align, Binding, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, destructive, ghost};
use cove_ui_compose::theme::styles::components::tree_row_style::{
    TreeRowStyleScope, TreeRowStyleViewExt,
};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, EmptyView, LayoutDebugExt, Row, Scope, Spacer, State, TupleView,
    VerticalAlignment, View,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::state::workspace::editor_workspace_profile::EditorWorkflowFeature;
use diffuse_editor_core::version_control::model::VersionControlFileState;
use diffuse_editor_core::workstation::documents::EditorDocumentSnapshot;

use crate::localization::localized;
use crate::panels::script_editor::template::ScriptTemplate;
use crate::panels::shared::editor_panel_components::{
    EditorPanelEmptyState, EditorPanelIconButton, EditorPanelSearchBar, EditorTreeRowStyle,
};
use crate::panels::source_control::toolbar::change_presentation;

use super::comparison::ObservedComparison;
use super::editor::ObservedEditorDocuments;
use super::kind::FileIcon;
use super::swift::ObservedScriptWorkspace;

#[derive(Clone)]
pub struct DocumentFilesPanel {
    app: Rc<EditorApplication>,
    documents: Rc<ObservedEditorDocuments>,
    version_control: Rc<ObservedComparison>,
    scripts: Rc<ObservedScriptWorkspace>,
    index: Rc<RefCell<DocumentFileIndex>>,
    refresh: State<u64>,
    filter: State<TextBuffer>,
    expanded: State<Option<HashSet<String>>>,
    focused_folder: State<Option<String>>,
    renaming: State<Option<String>>,
    draft: State<TextBuffer>,
    rename_request: State<u64>,
    deleting_script: State<Option<String>>,
}

impl DocumentFilesPanel {
    pub fn new(app: Rc<EditorApplication>) -> Self {
        Self {
            documents: Rc::new(ObservedEditorDocuments::new(&app.workstation.documents)),
            version_control: Rc::new(ObservedComparison::new(
                app.workstation.version_control.clone(),
            )),
            scripts: Rc::new(ObservedScriptWorkspace::new(
                app.workstation.scripts.clone(),
            )),
            app,
            index: Rc::default(),
            refresh: State::new(0),
            filter: State::new(TextBuffer::default()),
            expanded: State::new(None),
            focused_folder: State::new(None),
            renaming: State::new(None),
            draft: State::new(TextBuffer::default()),
            rename_request: State::new(0),
            deleting_script: State::new(None),
        }
    }

    fn refresh_files(&self) {
        self.index.borrow_mut().paths = None;
        self.refresh.update(|value| *value = value.wrapping_add(1));
    }

    fn new_file(&self, folder: &str) {
        let documents = &self.app.workstation.documents;
        let existing: HashSet<_> = documents.files().into_iter().collect();
        let mut name = "Untitled.md".to_owned();
        let mut suffix = 2;
        while existing.contains(&relative_child(folder, &name)) {
            name = format!("Untitled {suffix}.md");
            suffix += 1;
        }
        let path = relative_child(folder, &name);
        if documents.create(&path, "") {
            self.refresh_files();
            if !folder.is_empty() {
                let mut expanded = self
                    .expanded
                    .get()
                    .unwrap_or_else(|| self.index.borrow().default_expansion(Some(&path)));
                expanded.insert(folder.to_owned());
                self.expanded.set(Some(expanded));
                self.focused_folder.set(None);
            }
            self.begin_rename(&path, &name);
        }
    }

    fn new_script(&self) {
        if self
            .app
            .workstation
            .create_script(ScriptTemplate::default_template())
            .is_some()
        {
            self.refresh_files();
            self.focused_folder.set(None);
        }
    }

    fn begin_rename(&self, path: &str, name: &str) {
        self.draft.set(TextBuffer::new(name));
        self.renaming.set(Some(path.to_owned()));
        self.rename_request
            .update(|value| *value = value.wrapping_add(1));
    }

    fn commit_rename(&self, path: &str) {
        if self.renaming.get().as_deref() != Some(path) {
            return;
        }
        self.renaming.set(None);
        let draft = self.draft.get().string_value();
        let name = draft.trim();
        if name.is_empty() || name.contains(['/', '\\']) || name == base_name(path) {
            return;
        }
        let destination = relative_child(parent_path(path), name);
        if self.app.workstation.documents.move_to(path, &destination) {
            if self.focused_folder.get().as_deref() == Some(path) {
                self.focused_folder.set(Some(destination));
            }
            self.refresh_files();
        }
    }

    fn row(
        &self,
        node: &DocumentFileNode,
        state: &FileTreeState,
        is_selected: bool,
        is_expanded: bool,
    ) -> AnyView {
        let path = &node.path;
        let is_open = state.open.contains(path);
        let is_dirty = state.dirty.contains(path);
        let file_change = state
            .changes
            .get(path)
            .copied()
            .map(|change| (change, change_presentation(change)));
        let folder_changed = state.changed_folders.contains(path);
        let is_script = state.scripts.contains(path);
        let can_manage = !is_dirty
            && (!node.is_folder()
                || !state.dirty.iter().any(|dirty| {
                    dirty
                        .strip_prefix(path)
                        .is_some_and(|suffix| suffix.starts_with('/'))
                }));
        let mut children = Vec::with_capacity(4);
        let icon = FileIcon::new(path, 14.0);
        children.push(AnyView::new(if node.is_folder() {
            icon.folder(is_expanded)
        } else {
            icon
        }));
        if self.renaming.binding().get().as_deref() == Some(path) {
            let submit: Rc<dyn Fn()> = Rc::new({
                let panel = self.clone();
                let path = path.clone();
                move || panel.commit_rename(&path)
            });
            let mut input = TextField::new(localized("Name"), self.draft.binding());
            input.decoration.size = TextFieldSize::Small;
            input.navigation.focus_request_id = Some(self.rename_request.binding().get());
            input.events = TextFieldEvents {
                on_submit: Some(submit.clone()),
                on_blur: Some(submit),
                on_cancel: Some(Rc::new({
                    let rename = self.renaming.clone();
                    move || rename.set(None)
                })),
                ..TextFieldEvents::default()
            };
            children.push(AnyView::new(
                input
                    .flex_with(1.0, 1.0, None)
                    .frame_min_width(0.0)
                    .debug_name("document-files-rename"),
            ));
        } else {
            let color = file_change.as_ref().map_or_else(
                || {
                    if is_selected || is_open {
                        SemanticColorRef::on_surface()
                    } else {
                        SemanticColorRef::on_surface_variant()
                    }
                },
                |(_, (_, color))| color.clone(),
            );
            children.push(AnyView::new(
                Text::new(&node.name)
                    .line_limit(Some(1))
                    .truncating_tail()
                    .semantic_foreground(color)
                    .flex_with(1.0, 1.0, None)
                    .frame_min_width(0.0),
            ));
        }
        if is_dirty {
            children.push(mark(7.0, SemanticColorRef::on_surface_variant(), "Unsaved"));
        } else if is_open && file_change.is_none() {
            children.push(mark(5.0, SemanticColorRef::on_surface_muted(), "Open"));
        }
        if let Some((change, (label, color))) = file_change {
            children.push(AnyView::new(
                Text::new(change.badge())
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(color)
                    .accessibility(move |semantic| semantic.label = localized(label)),
            ));
        } else if folder_changed {
            children.push(mark(5.0, SemanticColorRef::warning(), "Contains changes"));
        }
        let menu = self.entries(node, is_open, is_dirty, is_script, can_manage, state);
        AnyView::new(
            row(6.0, children)
                .context_menu(menu)
                .debug_name(&format!("document-file-{}", node.path)),
        )
    }

    fn entries(
        &self,
        node: &DocumentFileNode,
        is_open: bool,
        is_dirty: bool,
        is_script: bool,
        can_manage: bool,
        state: &FileTreeState,
    ) -> Vec<MenuEntry> {
        let item = |id, title, action: fn(&Self, &str)| {
            let panel = self.clone();
            let path = node.path.clone();
            MenuItem::new(id, localized(title), move || action(&panel, &path))
        };
        let mut menu = Vec::new();
        if node.is_folder() {
            menu.push(MenuEntry::Item(item(1, "New File", Self::new_file)));
            if state.scripts_directory.as_deref() == Some(&node.path) {
                if state.allows_scripts {
                    let panel = self.clone();
                    menu.push(MenuEntry::Item(MenuItem::new(
                        2,
                        localized("New Script"),
                        move || panel.new_script(),
                    )));
                }
                return menu;
            }
        } else {
            menu.push(MenuEntry::Item(item(1, "Open", |panel, path| {
                panel.app.workstation.documents.open(path)
            })));
            if is_dirty {
                menu.push(MenuEntry::Item(item(2, "Save", |panel, path| {
                    panel.app.workstation.save_document(path);
                })));
                menu.push(MenuEntry::Item(
                    item(3, "Discard Changes", |panel, path| {
                        panel.app.workstation.revert_document(path);
                    })
                    .role(MenuItemRole::Destructive),
                ));
            }
            if is_open {
                menu.push(MenuEntry::separator(4));
                menu.push(MenuEntry::Item(
                    item(5, "Close", |panel, path| {
                        panel.app.workstation.close_document(path, false);
                    })
                    .enabled(!is_dirty),
                ));
            }
            if is_script {
                menu.push(MenuEntry::separator(6));
                menu.push(MenuEntry::Item(
                    item(7, "Delete Script", |panel, path| {
                        panel.deleting_script.set(Some(path.to_owned()));
                    })
                    .role(MenuItemRole::Destructive),
                ));
                return menu;
            }
        }
        menu.extend([
            MenuEntry::separator(8),
            MenuEntry::Item(
                item(9, "Rename", |panel, path| {
                    panel.begin_rename(path, base_name(path))
                })
                .enabled(can_manage),
            ),
            MenuEntry::Item(
                item(10, "Move to Trash", |panel, path| {
                    if panel.app.workstation.documents.remove(path) {
                        if panel.focused_folder.get().as_deref() == Some(path) {
                            panel.focused_folder.set(None);
                        }
                        panel.refresh_files();
                    }
                })
                .enabled(can_manage)
                .role(MenuItemRole::Destructive),
            ),
        ]);
        menu
    }

    fn delete_confirmation(&self, path: String) -> AnyView {
        let visible = Binding::new(
            {
                let path = self.deleting_script.clone();
                move || path.get().is_some()
            },
            {
                let path = self.deleting_script.clone();
                move |visible| {
                    if !visible {
                        path.set(None);
                    }
                }
            },
        );
        let title = localized("Delete %@?").replace("%@", base_name(&path));
        let cancel = Button::title(localized("Cancel"), {
            let deleting = self.deleting_script.clone();
            move || deleting.set(None)
        })
        .button_style(ghost());
        let delete = Button::title(localized("Delete"), {
            let panel = self.clone();
            move || {
                panel.deleting_script.set(None);
                if panel.app.workstation.delete_script_at_document(&path) {
                    panel.refresh_files();
                }
            }
        })
        .button_style(destructive());
        AnyView::new(
            Dialog::new(
                visible,
                title,
                Text::new(localized(
                    "This permanently removes the script from the project.",
                )),
            )
            .footer(row(
                8.0,
                vec![
                    AnyView::new(Spacer::default()),
                    AnyView::new(cancel),
                    AnyView::new(delete),
                ],
            )),
        )
    }
}

impl View for DocumentFilesPanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        self.refresh.binding().get();
        let documents = self.documents.snapshot.binding().get();
        self.version_control.snapshot();
        let scripts = self.scripts.snapshot();
        let workstation = &self.app.workstation;
        let script_paths: BTreeMap<_, _> = scripts
            .documents
            .iter()
            .filter_map(|script| {
                workstation
                    .document_path_for(&script.file.url)
                    .map(|path| (path, script.is_dirty))
            })
            .collect();
        let open = documents
            .documents
            .iter()
            .map(|doc| doc.path.clone())
            .collect();
        let dirty = documents
            .documents
            .iter()
            .filter(|doc| doc.is_dirty() && !script_paths.contains_key(&doc.path))
            .map(|doc| doc.path.clone())
            .chain(
                script_paths
                    .iter()
                    .filter(|(_, dirty)| **dirty)
                    .map(|(path, _)| path.clone()),
            )
            .collect::<BTreeSet<_>>();
        let changes = workstation.version_control.project_file_states();
        let changed_folders = changes
            .keys()
            .flat_map(|path| ancestors(path))
            .map(str::to_owned)
            .collect();
        let allows_scripts = self
            .app
            .store
            .content()
            .profile()
            .features
            .contains(&EditorWorkflowFeature::Scripting);
        let scripts_directory = workstation.scripts_document_directory();
        let state = Rc::new(FileTreeState {
            open,
            dirty,
            changes,
            changed_folders,
            scripts: script_paths.into_keys().collect(),
            scripts_directory,
            allows_scripts,
        });
        let selected = documents.selected_path.as_deref();
        let mut index = self.index.borrow_mut();
        index.update(&documents, &state.scripts, || workstation.documents.files());
        let count = index.paths.as_ref().map_or(0, HashSet::len);
        let expanded = self
            .expanded
            .binding()
            .get()
            .unwrap_or_else(|| index.default_expansion(selected));
        let roots = index.tree.clone();
        let folders = index.folders.clone();
        drop(index);

        let path = self
            .focused_folder
            .binding()
            .get()
            .or_else(|| selected.map(parent_path).map(str::to_owned))
            .unwrap_or_default();
        let add =
            EditorPanelIconButton::enabled(ui_icons::file::file_plus(), localized("New File"), {
                let panel = self.clone();
                move || panel.new_file(&path)
            })
            .debug_name("document-files-new-file");
        let mut actions = vec![AnyView::new(add)];
        if allows_scripts {
            actions.push(AnyView::new(
                EditorPanelIconButton::enabled(
                    ui_icons::file::file_code(),
                    localized("New Script"),
                    {
                        let panel = self.clone();
                        move || panel.new_script()
                    },
                )
                .debug_name("document-files-new-script"),
            ));
        }
        actions.push(AnyView::new(EditorPanelIconButton::enabled(
            ui_icons::navigation::refresh(),
            localized("Refresh"),
            {
                let panel = self.clone();
                let expanded = expanded.clone();
                move || {
                    panel.expanded.set(Some(expanded.clone()));
                    panel.refresh_files();
                }
            },
        )));
        let bar = EditorPanelSearchBar::with_actions(
            localized("Filter files"),
            self.filter.binding(),
            None,
            None,
            None,
            None,
            AnyView::new(row(2.0, actions)),
        );

        let content = if roots.is_empty() {
            AnyView::new(
                EditorPanelEmptyState::new(
                    localized("No text files"),
                    Some(localized("Add files to the project folder, then refresh.")),
                )
                .flex(1.0),
            )
        } else {
            let mut options: TreeOptions<DocumentFileNode, String> = TreeOptions::default();
            options.layout.row_height = 26.0;
            options.layout.row_spacing = 0.0;
            options.layout.indentation = 14.0;
            options.layout.disclosure_width = 18.0;
            options.layout.guide_style = TreeGuideStyle::None;
            options.search.query = self.filter.binding().get().string_value();
            options.search.text = Some(Rc::new(|node| node.name.clone()));
            options.search.policy = TreeSearchFilterPolicy::FilterAndAutoExpand;
            options.selection.ids = Selection::single(Binding::new(
                {
                    let panel = self.clone();
                    move || {
                        panel
                            .focused_folder
                            .get()
                            .or_else(|| panel.app.workstation.documents.selected_path())
                    }
                },
                {
                    let panel = self.clone();
                    move |id: Option<String>| {
                        if let Some(path) = id {
                            if folders.contains(&path) {
                                panel.focused_folder.set(Some(path));
                            } else {
                                panel.focused_folder.set(None);
                                panel.app.workstation.documents.open(&path);
                            }
                        } else {
                            panel.focused_folder.set(None);
                        }
                    }
                },
            ));
            options.selection.expanded = Some(Binding::new(
                {
                    let current = self.expanded.clone();
                    move || current.get().unwrap_or_else(|| expanded.clone())
                },
                {
                    let expanded = self.expanded.clone();
                    move |ids| expanded.set(Some(ids))
                },
            ));
            let panel = self.clone();
            let file_state = state.clone();
            AnyView::new(
                Tree::new(
                    roots.as_ref().clone(),
                    |node| node.path.clone(),
                    |node| node.children.clone(),
                    move |node, row_state| {
                        panel.row(
                            node,
                            &file_state,
                            row_state.is_selected,
                            row_state.is_expanded,
                        )
                    },
                )
                .options(options)
                .tree_row_style_scoped(EditorTreeRowStyle, TreeRowStyleScope::Row)
                .padding_edges(0.0, 4.0)
                .flex(1.0),
            )
        };

        let mut summary = vec![
            AnyView::new(Icon::with_semantic(
                ui_icons::file::folder(),
                11.0,
                SemanticColorRef::on_surface_muted(),
            )),
            AnyView::new(
                Text::new(format!("{count} {}", localized("files")))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::on_surface_muted()),
            ),
        ];
        if !state.dirty.is_empty() {
            summary.push(AnyView::new(
                Text::new(format!("· {} {}", state.dirty.len(), localized("unsaved")))
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(SemanticColorRef::warning()),
            ));
        }
        let mut children = vec![
            AnyView::new(bar),
            content,
            AnyView::new(
                row(6.0, summary)
                    .padding_edges(10.0, 0.0)
                    .frame_height(26.0)
                    .debug_name("document-files-summary"),
            ),
        ];
        if let Some(path) = self.deleting_script.binding().get() {
            children.push(self.delete_confirmation(path));
        }
        AnyView::new(
            BoxView::new(
                FlexDirection::Column,
                Align::Stretch,
                Justify::FlexStart,
                Wrap::NoWrap,
                0.0,
                AnyView::new(TupleView::new(children)),
            )
            .frame(None, None, Some(0.0), Some(0.0), None, None)
            .debug_name("document-files"),
        )
    }
}

struct FileTreeState {
    open: BTreeSet<String>,
    dirty: BTreeSet<String>,
    changes: BTreeMap<String, VersionControlFileState>,
    changed_folders: BTreeSet<String>,
    scripts: BTreeSet<String>,
    scripts_directory: Option<String>,
    allows_scripts: bool,
}

#[derive(Default)]
struct DocumentFileIndex {
    paths: Option<HashSet<String>>,
    scripts: BTreeSet<String>,
    tree: Rc<Vec<DocumentFileNode>>,
    folders: Rc<HashSet<String>>,
}

impl DocumentFileIndex {
    fn update(
        &mut self,
        snapshot: &EditorDocumentSnapshot,
        scripts: &BTreeSet<String>,
        scan: impl FnOnce() -> Vec<String>,
    ) {
        if self.scripts != *scripts {
            self.scripts.clone_from(scripts);
            self.paths = None;
        }
        let on_disk = snapshot.documents.iter().filter(|doc| doc.exists_on_disk());
        if self
            .paths
            .as_ref()
            .is_some_and(|paths| on_disk.clone().all(|doc| paths.contains(&doc.path)))
        {
            return;
        }

        let paths = scan()
            .into_iter()
            .chain(on_disk.map(|doc| doc.path.clone()))
            .collect::<HashSet<_>>();
        let mut folders = HashSet::new();
        self.tree = Rc::new(DocumentFileNode::build(
            "",
            paths.iter().map(String::as_str).collect(),
            &mut folders,
        ));
        self.folders = Rc::new(folders);
        self.paths = Some(paths);
    }

    fn default_expansion(&self, selected: Option<&str>) -> HashSet<String> {
        self.tree
            .iter()
            .filter(|node| node.is_folder())
            .map(|node| node.path.clone())
            .chain(selected.into_iter().flat_map(ancestors).map(str::to_owned))
            .collect()
    }
}

#[derive(Clone)]
struct DocumentFileNode {
    path: String,
    name: String,
    children: Vec<DocumentFileNode>,
}

impl DocumentFileNode {
    fn is_folder(&self) -> bool {
        !self.children.is_empty()
    }

    fn build(prefix: &str, paths: Vec<&str>, all_folders: &mut HashSet<String>) -> Vec<Self> {
        let mut grouped: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        let mut nodes = Vec::new();
        for path in paths {
            if let Some((folder, suffix)) = path.split_once('/') {
                grouped.entry(folder).or_default().push(suffix);
            } else {
                nodes.push(Self {
                    path: relative_child(prefix, path),
                    name: path.to_owned(),
                    children: Vec::new(),
                });
            }
        }
        for (name, paths) in grouped {
            let path = relative_child(prefix, name);
            let children = Self::build(&path, paths, all_folders);
            all_folders.insert(path.clone());
            nodes.push(Self {
                path,
                name: name.to_owned(),
                children,
            });
        }
        nodes.sort_by_cached_key(|node| {
            (
                !node.is_folder(),
                node.name.to_lowercase(),
                node.name.clone(),
            )
        });
        nodes
    }
}

fn mark(size: f32, color: SemanticColorRef, label: &'static str) -> AnyView {
    AnyView::new(
        EmptyView
            .frame_size(size, size)
            .semantic_background(color)
            .corner_radius(size / 2.0)
            .accessibility(move |semantics| semantics.label = localized(label)),
    )
}

fn row(spacing: f32, children: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

fn relative_child(folder: &str, name: &str) -> String {
    if folder.is_empty() {
        name.to_owned()
    } else {
        format!("{folder}/{name}")
    }
}

fn parent_path(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(parent, _)| parent)
}

fn base_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

fn ancestors(path: &str) -> impl Iterator<Item = &str> {
    std::iter::successors(Some(parent_path(path)), |path| {
        if path.is_empty() {
            None
        } else {
            Some(parent_path(path))
        }
    })
    .take_while(|path| !path.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_index_caches_until_refresh_and_expands_the_selected_file_ancestors() {
        let mut index = DocumentFileIndex::default();
        let snapshot = EditorDocumentSnapshot {
            documents: Vec::new(),
            selected_path: None,
            error: None,
            reveal: None,
            has_comparison: false,
            shows_comparison: false,
        };
        let scripts = BTreeSet::new();
        index.update(&snapshot, &scripts, || {
            ["z.md", "a.md", "docs/practice/notes.md", "Tools/readme.md"]
                .map(str::to_owned)
                .to_vec()
        });
        assert_eq!(
            index
                .tree
                .iter()
                .map(|node| node.name.as_str())
                .collect::<Vec<_>>(),
            ["docs", "Tools", "a.md", "z.md"]
        );
        assert_eq!(
            index.default_expansion(Some("docs/practice/notes.md")),
            HashSet::from([
                "docs".to_owned(),
                "docs/practice".to_owned(),
                "Tools".to_owned()
            ])
        );
        index.update(&snapshot, &scripts, || panic!("unchanged tree rescanned"));
        index.paths = None;
        index.update(&snapshot, &scripts, || vec!["readme.md".to_owned()]);
        assert_eq!(index.tree[0].path, "readme.md");
    }
}
