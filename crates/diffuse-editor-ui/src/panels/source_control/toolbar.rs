//! Branch controls, change rows, and recent revisions from Toolbar.swift.

use std::rc::Rc;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use cove_ui_compose::core_exports::cove_imaging::BundleImageResource;
use cove_ui_compose::modifiers::interaction::{AccessibilityExt, HoverExt};
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{
    Menu, MenuEntry, MenuItem, Popover, PopoverOverflow, PopoverPlacement, PopoverSurface,
    PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::text_field::text_field::TextFieldEvents;
use cove_ui_compose::primitives::text::{Text, text_buffer::TextBuffer, text_field::TextField};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{AnyView, LayoutDebugExt, Scope, Spacer, View};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::version_control::model::{
    VersionControlChange, VersionControlFileState, VersionControlRevision, VersionControlSnapshot,
    VersionControlSystem,
};
use diffuse_editor_core::version_control::workspace::EditorVersionControl;

use crate::localization::localized;
use crate::panels::documents::kind::FileIcon;
use crate::panels::shared::editor_panel_components::{
    EditorPanelBadge, EditorPanelIconButton, EditorPanelToolbar,
};

use super::panel::{DiscardButton, caption, column, row, start_operation};

pub struct SourceControlToolbar {
    pub model: Arc<EditorVersionControl>,
    pub snapshot: VersionControlSnapshot,
    pub system: VersionControlSystem,
}

impl View for SourceControlToolbar {
    fn body(&self, scope: &Scope) -> AnyView {
        let tracking = &self.snapshot.status.tracking;
        let busy = self.snapshot.operation.is_some();
        let current = tracking
            .branch
            .clone()
            .unwrap_or_else(|| localized("Detached"));
        let branch_open = scope.state(|| false);
        let branch_name = scope.state(TextBuffer::default);
        let create: Rc<dyn Fn()> = Rc::new({
            let model = self.model.clone();
            move || {
                let name = branch_name.get().string_value().trim().to_owned();
                if busy || name.is_empty() {
                    return;
                }
                branch_open.set(false);
                branch_name.set(TextBuffer::default());
                let model = model.clone();
                start_operation(move || model.create_branch(&name));
            }
        });
        let branch_search = row(
            6.0,
            vec![
                AnyView::new(
                    TextField::new(localized("New branch name"), branch_name.into())
                        .events(TextFieldEvents {
                            on_submit: Some(create.clone()),
                            ..Default::default()
                        })
                        .flex(1.0),
                ),
                AnyView::new(EditorPanelIconButton::new(
                    ui_icons::action::plus(),
                    localized("Create Branch"),
                    !busy,
                    move || create(),
                )),
            ],
        )
        .padding(6.0);
        let locals = self
            .snapshot
            .branches
            .iter()
            .filter(|branch| !branch.is_remote)
            .collect::<Vec<_>>();
        let remotes = self.snapshot.branches.iter().filter(|branch| {
            branch.is_remote
                && !locals
                    .iter()
                    .any(|local| branch.name.ends_with(&format!("/{}", local.name)))
        });
        let items = locals
            .iter()
            .copied()
            .chain(remotes)
            .take(40)
            .enumerate()
            .map(|(index, branch)| {
                let name = if branch.is_remote && self.system == VersionControlSystem::git() {
                    branch
                        .name
                        .split_once('/')
                        .map_or(branch.name.as_str(), |(_, local)| local)
                } else {
                    &branch.name
                }
                .to_owned();
                let model = self.model.clone();
                MenuEntry::Item(
                    MenuItem::new(index as u64, &branch.name, move || {
                        let name = name.clone();
                        let model = model.clone();
                        start_operation(move || model.switch_branch(&name));
                    })
                    .selected(branch.is_current)
                    .enabled(!busy && !branch.is_current),
                )
            })
            .collect();
        let branches = column(
            4.0,
            vec![
                AnyView::new(branch_search),
                AnyView::new(
                    Menu::new(items)
                        .width(260.0)
                        .max_visible_rows(12)
                        .on_item_activated(move || branch_open.set(false)),
                ),
            ],
        );
        let trigger = row(
            4.0,
            vec![
                AnyView::new(Icon::with_semantic(
                    ui_icons::editor::git_branch(),
                    12.0,
                    SemanticColorRef::on_surface_variant(),
                )),
                AnyView::new(
                    Text::new(&current)
                        .truncating_tail()
                        .semantic_font(SemanticFontRef::caption())
                        .flex(1.0),
                ),
                AnyView::new(Icon::with_semantic(
                    ui_icons::navigation::chevron_down(),
                    9.0,
                    SemanticColorRef::on_surface_muted(),
                )),
            ],
        )
        .frame_height(24.0)
        .padding_edges(4.0, 0.0);
        let branch = Popover::new(trigger, branches)
            .width(260.0)
            .placement(PopoverPlacement::BottomLeading)
            .surface(PopoverSurface::Content)
            .overflow(PopoverOverflow::Flip)
            .is_presented(branch_open.into())
            .trigger_description(PopoverTriggerDescription {
                label: format!("{} {current}", localized("Branch")),
                value: String::new(),
                help: None,
            })
            .debug_name("source-control-branch")
            .flex_with(1.0, 1.0, Some(0.0));
        AnyView::new(EditorPanelToolbar::new(
            AnyView::new(row(
                4.0,
                vec![
                    AnyView::new(EditorPanelBadge::new(
                        self.system.title(),
                        SemanticColorRef::on_surface_variant(),
                    )),
                    AnyView::new(branch),
                    self.sync_button(
                        ui_icons::device::cloud_download(),
                        tracking.behind,
                        if self.system == VersionControlSystem::lore() {
                            "Sync"
                        } else {
                            "Pull"
                        },
                        !busy,
                        EditorVersionControl::pull,
                    ),
                    self.sync_button(
                        ui_icons::device::cloud_upload(),
                        tracking.ahead,
                        "Push",
                        !busy,
                        EditorVersionControl::push,
                    ),
                    self.sync_button(
                        ui_icons::navigation::refresh(),
                        0,
                        "Refresh",
                        !busy,
                        EditorVersionControl::refresh,
                    ),
                ],
            )),
            4.0,
        ))
    }
}

impl SourceControlToolbar {
    fn sync_button(
        &self,
        icon: BundleImageResource,
        count: i64,
        label: &str,
        enabled: bool,
        operation: fn(&EditorVersionControl),
    ) -> AnyView {
        let mut label_views = vec![AnyView::new(Icon::with_semantic(
            icon,
            12.0,
            SemanticColorRef::on_surface_variant(),
        ))];
        if count > 0 {
            label_views.push(caption(count.to_string()));
        }
        let model = self.model.clone();
        AnyView::new(
            Button::new(row(3.0, label_views), move || {
                let model = model.clone();
                start_operation(move || operation(&model));
            })
            .enabled(enabled)
            .tooltip(localized(label))
            .button_style(ghost()),
        )
    }
}

pub struct SourceControlChangeRow {
    pub app: Rc<EditorApplication>,
    pub change: VersionControlChange,
    pub locked: bool,
    pub supports_locks: bool,
    pub compared: bool,
    pub busy: bool,
}

impl View for SourceControlChangeRow {
    fn body(&self, scope: &Scope) -> AnyView {
        let hovered = scope.state(|| false);
        let (folder, name) = self
            .change
            .path
            .rsplit_once('/')
            .unwrap_or(("", &self.change.path));
        let mut title = vec![
            AnyView::new(FileIcon::new(&self.change.path, 13.0)),
            AnyView::new(
                Text::new(name)
                    .truncating_tail()
                    .semantic_font(SemanticFontRef::caption()),
            ),
        ];
        if !folder.is_empty() {
            title.push(caption(folder.to_owned()));
        }
        let tooltip = self.change.original_path.as_ref().map_or_else(
            || self.change.path.clone(),
            |previous| format!("{previous} → {}", self.change.path),
        );
        let action = Button::new(row(4.0, title), {
            let app = self.app.clone();
            let change = self.change.clone();
            move || app.compare_change(&change)
        })
        .selected(self.compared)
        .tooltip(tooltip)
        .button_style(ghost())
        .flex_with(1.0, 1.0, Some(0.0));
        let mut views = vec![AnyView::new(action)];
        if hovered.get() {
            views.extend(self.actions());
        } else if self.locked {
            views.push(AnyView::new(Icon::with_semantic(
                ui_icons::status::lock(),
                11.0,
                SemanticColorRef::on_surface_muted(),
            )));
        }
        let (label, color) = change_presentation(self.change.state);
        views.push(AnyView::new(
            Text::new(self.change.state.badge())
                .semantic_font(SemanticFontRef::caption())
                .semantic_foreground(color)
                .frame_width(16.0)
                .accessibility(move |semantics| semantics.label = localized(label)),
        ));
        let id = format!("source-control-change-{}", self.change.id());
        AnyView::new(
            row(3.0, views)
                .padding_edges(5.0, 0.0)
                .frame_height(27.0)
                .on_hover(move |now| hovered.set(now))
                .debug_name(&id)
                .semantic_background(if self.compared {
                    SemanticColorRef::surface_variant()
                } else {
                    SemanticColorRef::clear()
                })
                .corner_radius(6.0),
        )
    }
}

impl SourceControlChangeRow {
    fn actions(&self) -> Vec<AnyView> {
        let model = self.app.workstation.version_control.clone();
        let mut views = Vec::new();
        if self.change.state != VersionControlFileState::Deleted
            && let Some(path) = model.project_path(&self.change.path)
        {
            let app = self.app.clone();
            views.push(AnyView::new(EditorPanelIconButton::enabled(
                ui_icons::action::external_link(),
                localized("Open File"),
                move || app.open_document(&path),
            )));
        }
        if self.supports_locks {
            let path = self.change.path.clone();
            let locked = self.locked;
            let model = model.clone();
            views.push(AnyView::new(EditorPanelIconButton::new(
                if locked {
                    ui_icons::status::unlock()
                } else {
                    ui_icons::status::lock()
                },
                localized(if locked { "Release Lock" } else { "Lock File" }),
                !self.busy,
                move || {
                    let path = path.clone();
                    let model = model.clone();
                    start_operation(move || model.set_locked(!locked, &[path]));
                },
            )));
        }
        if !self.change.is_staged {
            views.push(AnyView::new(DiscardButton {
                title: localized("Discard Changes"),
                model: model.clone(),
                changes: vec![self.change.clone()],
                enabled: !self.busy,
            }));
        }
        let change = self.change.clone();
        let staged = change.is_staged;
        views.push(AnyView::new(EditorPanelIconButton::new(
            if staged {
                ui_icons::action::minus()
            } else {
                ui_icons::action::plus()
            },
            localized(if staged { "Unstage" } else { "Stage" }),
            !self.busy,
            move || {
                let model = model.clone();
                let change = change.clone();
                start_operation(move || {
                    if staged {
                        model.unstage(&[change]);
                    } else {
                        model.stage(&[change]);
                    }
                });
            },
        )));
        views
    }
}

pub fn change_presentation(state: VersionControlFileState) -> (&'static str, SemanticColorRef) {
    use VersionControlFileState::*;
    match state {
        Modified => ("Modified", SemanticColorRef::warning()),
        Renamed => ("Renamed", SemanticColorRef::warning()),
        Copied => ("Copied", SemanticColorRef::warning()),
        Added => ("Added", SemanticColorRef::success()),
        Untracked => ("Untracked", SemanticColorRef::success()),
        Deleted => ("Deleted", SemanticColorRef::error()),
        Conflicted => ("Conflicted", SemanticColorRef::error()),
    }
}

pub struct SourceControlRevisionRow(pub VersionControlRevision);

impl View for SourceControlRevisionRow {
    fn body(&self, _scope: &Scope) -> AnyView {
        let revision = &self.0;
        let mut detail = if revision.id.chars().count() > 12 {
            revision.id.chars().take(7).collect()
        } else {
            format!("#{}", revision.id)
        };
        if let Some(date) = revision.date {
            let seconds = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs_f64()
                - 978_307_200.0
                - date.0;
            let ago = if seconds < 60.0 {
                localized("now")
            } else if seconds < 3600.0 {
                format!("{}m", (seconds / 60.0) as u64)
            } else if seconds < 86400.0 {
                format!("{}h", (seconds / 3600.0) as u64)
            } else if seconds < 2_592_000.0 {
                format!("{}d", (seconds / 86400.0) as u64)
            } else {
                format!("{}mo", (seconds / 2_592_000.0) as u64)
            };
            detail.push_str(&format!(" · {ago}"));
        }
        let title = if revision.summary.is_empty() {
            localized("(no message)")
        } else {
            revision.summary.clone()
        };
        AnyView::new(
            row(
                6.0,
                vec![
                    AnyView::new(Icon::with_semantic(
                        ui_icons::editor::git_commit(),
                        11.0,
                        SemanticColorRef::on_surface_muted(),
                    )),
                    AnyView::new(
                        Text::new(title)
                            .truncating_tail()
                            .semantic_font(SemanticFontRef::caption())
                            .flex_with(1.0, 1.0, Some(0.0)),
                    ),
                    AnyView::new(Spacer::default()),
                    caption(detail),
                ],
            )
            .padding_edges(8.0, 0.0)
            .frame_height(24.0),
        )
    }
}
