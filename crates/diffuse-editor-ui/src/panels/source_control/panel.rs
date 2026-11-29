//! Source control and its commit composer from Panel.swift.

use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::{Button, ButtonRole};
use cove_ui_compose::primitives::feedback::{Spinner, StatusTone};
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::overlays::{
    Popover, PopoverOverflow, PopoverPlacement, PopoverSurface, PopoverTriggerDescription,
};
use cove_ui_compose::primitives::text::text_field::text_field::TextFieldEvents;
use cove_ui_compose::primitives::text::{Text, text_buffer::TextBuffer, text_field::TextField};
use cove_ui_compose::scene_core::{Align, FlexDirection, Justify, Wrap};
use cove_ui_compose::theme::styles::buttons::{
    ButtonStyleViewExt, destructive, ghost, primary, secondary,
};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, BoxView, LayoutDebugExt, Row, Scope, ScrollbarGutter, Spacer, State, TupleView,
    VerticalAlignment, View, ViewExt,
};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::version_control::model::{
    VersionControlAvailability, VersionControlChange, VersionControlOperation,
    VersionControlSnapshot, VersionControlSystem,
};
use diffuse_editor_core::version_control::workspace::EditorVersionControl;

use crate::commands::shortcut::{EditorShortcut, EditorShortcutKey};
use crate::localization::localized;
use crate::panels::documents::comparison::ObservedComparison;
use crate::panels::shared::editor_panel_components::{EditorPanelBadge, EditorPanelIconButton};
use crate::shell::notifications::EditorNotifications;

use super::setup::SourceControlSetup;
use super::toolbar::{SourceControlChangeRow, SourceControlRevisionRow, SourceControlToolbar};

#[derive(Clone)]
enum Notice {
    Committed(String),
    DraftFailure(String),
}

pub struct SourceControlPanel {
    app: Rc<EditorApplication>,
    observed: ObservedComparison,
    message: State<TextBuffer>,
    drafting: State<bool>,
    committing: State<bool>,
    notice: State<Option<Notice>>,
    cancellation: Arc<AtomicBool>,
}

impl SourceControlPanel {
    pub fn new(app: Rc<EditorApplication>) -> Self {
        let observed = ObservedComparison::new(app.workstation.version_control.clone());
        Self {
            app,
            observed,
            message: State::new(TextBuffer::default()),
            drafting: State::new(false),
            committing: State::new(false),
            notice: State::new(None),
            cancellation: Arc::new(AtomicBool::new(false)),
        }
    }

    fn composer(&self, snapshot: &VersionControlSnapshot) -> AnyView {
        let can_commit = !snapshot.status.changes.is_empty()
            && snapshot.operation.is_none()
            && !self.committing.binding().get()
            && !self
                .message
                .binding()
                .get()
                .string_value()
                .trim()
                .is_empty();
        let model = self.app.workstation.version_control.clone();
        let commit: Rc<dyn Fn()> = Rc::new({
            let message = self.message.clone();
            let committing = self.committing.clone();
            let notice = self.notice.clone();
            move || {
                let original = message.get();
                let text = original.string_value();
                if !can_commit || committing.get() || text.trim().is_empty() {
                    return;
                }
                committing.set(true);
                let model = model.clone();
                let message = message.clone();
                let busy = committing.clone();
                let notice = notice.clone();
                if !start_operation(move || {
                    if model.commit(&text) {
                        message.update(|current| {
                            if current.has_same_contents(&original) {
                                *current = TextBuffer::default();
                            }
                        });
                        notice.set(Some(Notice::Committed(
                            model
                                .snapshot()
                                .history
                                .first()
                                .map(|revision| revision.summary.clone())
                                .unwrap_or_default(),
                        )));
                    }
                    busy.set(false);
                }) {
                    committing.set(false);
                }
            }
        });
        let shortcut = EditorShortcut::new(EditorShortcutKey::enter());
        let mut field = TextField::new(localized("Commit message"), self.message.binding())
            .multiline()
            .events(TextFieldEvents {
                on_key_down: Some(Rc::new({
                    let commit = commit.clone();
                    let shortcut = shortcut.clone();
                    move |key| {
                        if can_commit && shortcut.matches(key) {
                            commit();
                            true
                        } else {
                            false
                        }
                    }
                })),
                ..Default::default()
            });
        field.layout.max_visible_lines = 6;
        let mut controls = Vec::new();
        if self.app.is_agent_enabled() {
            controls.push(self.draft_button(!snapshot.status.changes.is_empty()));
        }
        controls.push(AnyView::new(Spacer::default()));
        if let Some(operation) = snapshot.operation {
            controls.push(AnyView::new(Spinner::new().size(10.0)));
            controls.push(caption(localized(operation_title(operation))));
        }
        controls.push(AnyView::new(
            Button::title(
                localized(if snapshot.staged().is_empty() {
                    "Commit All"
                } else {
                    "Commit"
                }),
                move || commit(),
            )
            .enabled(can_commit)
            .tooltip(shortcut.label())
            .button_style(primary())
            .debug_name("source-control-commit"),
        ));
        AnyView::new(
            column(
                6.0,
                vec![
                    AnyView::new(
                        field
                            .fill_width()
                            .frame(None, None, None, Some(40.0), None, None)
                            .debug_name("source-control-message"),
                    ),
                    AnyView::new(row(5.0, controls).fill_width()),
                ],
            )
            .padding(8.0)
            .semantic_background(SemanticColorRef::surface_sunken())
            .corner_radius(8.0)
            .padding_edges(8.0, 5.0)
            .fill_width(),
        )
    }

    fn draft_button(&self, has_changes: bool) -> AnyView {
        let drafting = self.drafting.binding().get();
        let app = self.app.clone();
        let message = self.message.clone();
        let busy = self.drafting.clone();
        let notice = self.notice.clone();
        // The job may outlive the view. It can publish only to thread-safe state.
        let cancelled = self.cancellation.clone();
        let label = if drafting {
            row(
                4.0,
                vec![
                    AnyView::new(Spinner::new().size(10.0)),
                    caption(localized("Generate")),
                ],
            )
        } else {
            row(
                4.0,
                vec![
                    AnyView::new(Icon::with_semantic(
                        ui_icons::status::sparkles(),
                        11.0,
                        SemanticColorRef::accent(),
                    )),
                    caption(localized("Generate")),
                ],
            )
        };
        AnyView::new(
            Button::new(label, move || {
                if busy.get() {
                    return;
                }
                match app.draft_commit_message(cancelled.clone()) {
                    Ok(job) => {
                        busy.set(true);
                        let expected = message.get();
                        let message = message.clone();
                        let finish = busy.clone();
                        let notice = notice.clone();
                        if !start_operation(move || {
                            match job.join() {
                                Ok(Ok(draft)) => message.update(|current| {
                                    if current.has_same_contents(&expected) {
                                        *current = TextBuffer::from(draft);
                                    }
                                }),
                                Ok(Err(error)) => {
                                    notice.set(Some(Notice::DraftFailure(error.to_string())))
                                }
                                Err(_) => notice.set(Some(Notice::DraftFailure(
                                    "Commit message worker stopped".to_owned(),
                                ))),
                            }
                            finish.set(false);
                        }) {
                            busy.set(false);
                        }
                    }
                    Err(error) => notice.set(Some(Notice::DraftFailure(error.to_string()))),
                }
            })
            .enabled(has_changes && !drafting)
            .tooltip(localized("Draft a message from the changes"))
            .button_style(secondary())
            .debug_name("source-control-generate"),
        )
    }

    fn changes(
        &self,
        title: &str,
        changes: Vec<&VersionControlChange>,
        snapshot: &VersionControlSnapshot,
    ) -> AnyView {
        let staged = changes.first().is_some_and(|change| change.is_staged);
        let enabled = snapshot.operation.is_none();
        let model = self.app.workstation.version_control.clone();
        let owned = changes
            .iter()
            .map(|change| (*change).clone())
            .collect::<Vec<_>>();
        let mut header = vec![
            caption(localized(title)),
            AnyView::new(EditorPanelBadge::new(
                changes.len().to_string(),
                SemanticColorRef::on_surface_muted(),
            )),
            AnyView::new(Spacer::default()),
        ];
        if !staged {
            header.push(AnyView::new(DiscardButton {
                title: localized("Discard All Changes"),
                model: model.clone(),
                changes: owned.clone(),
                enabled,
            }));
        }
        header.push(AnyView::new(EditorPanelIconButton::new(
            if staged {
                ui_icons::action::minus()
            } else {
                ui_icons::action::plus()
            },
            localized(if staged { "Unstage All" } else { "Stage All" }),
            enabled,
            move || {
                let model = model.clone();
                let changes = owned.clone();
                start_operation(move || {
                    if staged {
                        model.unstage(&changes);
                    } else {
                        model.stage(&changes);
                    }
                });
            },
        )));
        let compare_id = snapshot.comparison.as_ref().map(|item| item.change.id());
        let supports_locks = snapshot
            .repository()
            .is_some_and(|repo| repo.system == VersionControlSystem::lore());
        let mut rows = vec![AnyView::new(
            row(4.0, header).padding_edges(8.0, 0.0).frame_height(28.0),
        )];
        rows.extend(changes.into_iter().map(|change| {
            AnyView::new(
                SourceControlChangeRow {
                    app: self.app.clone(),
                    change: change.clone(),
                    locked: snapshot.locks.contains(&change.path),
                    supports_locks,
                    compared: compare_id.as_ref().is_some_and(|id| *id == change.id()),
                    busy: !enabled,
                }
                .id(change.id()),
            )
        }));
        AnyView::new(column(0.0, rows).padding_edges(5.0, 0.0))
    }
}

impl View for SourceControlPanel {
    fn body(&self, scope: &Scope) -> AnyView {
        if let Some(notice) = self.notice.binding().get() {
            self.notice.set(None);
            let notifications = EditorNotifications::of(&self.app);
            match notice {
                Notice::Committed(message) => notifications.post(
                    localized("Committed"),
                    "vcs-commit",
                    StatusTone::Success,
                    Some(3.0),
                    &message,
                    None,
                ),
                Notice::DraftFailure(message) => notifications.post(
                    localized("Could not draft a message"),
                    "vcs-draft",
                    StatusTone::Danger,
                    Some(5.0),
                    &message,
                    None,
                ),
            }
        }
        let snapshot = self.observed.snapshot();
        let model = self.app.workstation.version_control.clone();
        let mut views = Vec::new();
        match &snapshot.availability {
            VersionControlAvailability::Unknown => {
                views.push(AnyView::new(Spinner::new().size(14.0).padding(12.0)))
            }
            VersionControlAvailability::NoRepository
            | VersionControlAvailability::ToolMissing(_) => views.push(AnyView::new(
                SourceControlSetup { model, snapshot }.flex(1.0),
            )),
            VersionControlAvailability::Ready(repository) => {
                views.push(AnyView::new(SourceControlToolbar {
                    model,
                    snapshot: snapshot.clone(),
                    system: repository.system.clone(),
                }));
                views.push(self.composer(&snapshot));
                if let Some(error) = &snapshot.error {
                    views.push(AnyView::new(
                        Text::new(error)
                            .line_limit(Some(4))
                            .semantic_font(SemanticFontRef::caption())
                            .semantic_foreground(SemanticColorRef::error())
                            .padding(8.0)
                            .debug_name("source-control-error"),
                    ));
                }
                let mut list = Vec::new();
                if snapshot.status.changes.is_empty() {
                    list.push(AnyView::new(
                        Text::new(localized("No changes"))
                            .semantic_font(SemanticFontRef::caption())
                            .semantic_foreground(SemanticColorRef::on_surface_muted())
                            .padding(10.0),
                    ));
                }
                let staged = snapshot.staged();
                if !staged.is_empty() {
                    list.push(self.changes("Staged Changes", staged, &snapshot));
                }
                let unstaged = snapshot.unstaged();
                if !unstaged.is_empty() {
                    list.push(self.changes("Changes", unstaged, &snapshot));
                }
                let shows_history = scope.state(|| true);
                if !snapshot.history.is_empty() {
                    list.push(AnyView::new(
                        Button::title(localized("History"), move || {
                            shows_history.set(!shows_history.get());
                        })
                        .selected(shows_history.get())
                        .button_style(ghost())
                        .debug_name("source-control-history-toggle"),
                    ));
                    if shows_history.get() {
                        list.extend(snapshot.history.iter().take(30).map(|revision| {
                            AnyView::new(SourceControlRevisionRow(revision.clone()))
                        }));
                    }
                }
                views.push(AnyView::new(
                    ScrollView::vertical(column(2.0, list).fill_width())
                        .scrollbar_gutter(ScrollbarGutter::Stable)
                        .flex(1.0),
                ));
            }
        }
        AnyView::new(column(0.0, views).debug_name("source-control"))
    }
}

impl Drop for SourceControlPanel {
    fn drop(&mut self) {
        self.cancellation.store(true, Ordering::Release);
    }
}

pub struct DiscardButton {
    pub title: String,
    pub model: Arc<EditorVersionControl>,
    pub changes: Vec<VersionControlChange>,
    pub enabled: bool,
}

impl View for DiscardButton {
    fn body(&self, scope: &Scope) -> AnyView {
        let open = scope.state(|| false);
        let trigger = Icon::with_semantic(
            ui_icons::action::revert(),
            12.0,
            SemanticColorRef::on_surface_muted(),
        )
        .frame_size(22.0, 22.0);
        if !self.enabled {
            return AnyView::new(trigger.opacity(0.5));
        }
        let message =
            localized("%d file(s) return to the last revision. New files move to the Trash.")
                .replace("%d", &self.changes.len().to_string());
        let discard = Button::title(localized("Discard"), {
            let model = self.model.clone();
            let changes = self.changes.clone();
            move || {
                open.set(false);
                let model = model.clone();
                let changes = changes.clone();
                start_operation(move || model.discard(&changes));
            }
        })
        .role(ButtonRole::Destructive)
        .button_style(destructive());
        let cancel =
            Button::title(localized("Cancel"), move || open.set(false)).button_style(ghost());
        let details = column(
            8.0,
            vec![
                AnyView::new(
                    Text::new(format!("{}?", self.title))
                        .semantic_font(SemanticFontRef::body_strong()),
                ),
                AnyView::new(
                    Text::new(message)
                        .line_limit(Some(3))
                        .semantic_font(SemanticFontRef::caption()),
                ),
                AnyView::new(row(
                    6.0,
                    vec![
                        AnyView::new(Spacer::default()),
                        AnyView::new(cancel),
                        AnyView::new(discard),
                    ],
                )),
            ],
        )
        .padding(10.0);
        AnyView::new(
            Popover::new(trigger, details)
                .width(260.0)
                .is_presented(open.into())
                .placement(PopoverPlacement::BottomTrailing)
                .surface(PopoverSurface::Content)
                .overflow(PopoverOverflow::Flip)
                .trigger_description(PopoverTriggerDescription {
                    label: self.title.clone(),
                    value: String::new(),
                    help: None,
                }),
        )
    }
}

pub(crate) fn start_operation(action: impl FnOnce() + Send + 'static) -> bool {
    match std::thread::Builder::new()
        .name("diffuse-source-control".to_owned())
        .spawn(action)
    {
        Ok(_) => true,
        Err(error) => {
            use cove_logging::{Level, LogEvent, LogSystem};
            LogSystem::logger("com.cove.editor").log(&LogEvent::new(
                Level::Error,
                format!("Could not start a version control operation: {error}"),
            ));
            false
        }
    }
}

pub(super) fn row(spacing: f32, children: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

pub(super) fn column(spacing: f32, children: Vec<AnyView>) -> BoxView {
    BoxView::new(
        FlexDirection::Column,
        Align::Stretch,
        Justify::FlexStart,
        Wrap::NoWrap,
        spacing,
        AnyView::new(TupleView::new(children)),
    )
}

pub(super) fn caption(text: String) -> AnyView {
    AnyView::new(
        Text::new(text)
            .truncating_tail()
            .semantic_font(SemanticFontRef::caption())
            .semantic_foreground(SemanticColorRef::on_surface_muted()),
    )
}

fn operation_title(operation: VersionControlOperation) -> &'static str {
    use VersionControlOperation::*;
    match operation {
        Staging => "Staging…",
        Unstaging => "Unstaging…",
        Discarding => "Discarding…",
        Committing => "Committing…",
        Pulling => "Pulling…",
        Pushing => "Pushing…",
        SwitchingBranch => "Switching branch…",
        CreatingBranch => "Creating branch…",
        Initializing => "Initializing…",
        Locking => "Updating locks…",
    }
}
