//! Breadcrumbs, writing controls, and caret statistics from Bar.swift.

use std::cell::RefCell;
use std::rc::Rc;

use cove_ui_compose::core_exports::cove_imaging::BundleImageResource;
use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::modifiers::style::AppearanceExt;
use cove_ui_compose::primitives::controls::{Button, ButtonIconSource, ButtonRole};
use cove_ui_compose::primitives::media::{Icon, ui_icons};
use cove_ui_compose::primitives::text::{Text, text_buffer::TextBuffer};
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ToggleButtonStyle};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, EmptyView, LayoutDebugExt, Row, Scope, Spacer, TupleView, VerticalAlignment, View,
};

use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::contributions::workbench::placements::ContributedDocumentView;

use crate::localization::localized;
use crate::panels::documents::kind::FileIcon;
use crate::shell::workbench_link::EditorWorkbenchLink;

use super::analysis::DocumentStatistics;
use super::bridge::DocumentWritingSession;

pub struct DocumentWritingBar {
    pub app: Rc<EditorApplication>,
    pub path: String,
    pub document_views: Vec<ContributedDocumentView>,
    pub session: Rc<DocumentWritingSession>,
    pub workbench: Rc<EditorWorkbenchLink>,
}

impl View for DocumentWritingBar {
    fn body(&self, _scope: &Scope) -> AnyView {
        let state = self.session.state();
        let focused = self
            .workbench
            .maximized_panel_id()
            .is_some_and(|panel| panel.as_str() == "documents");
        let wrap = writing_button(
            ui_icons::text::wrap_text(),
            "Wrap Lines",
            state.wraps_lines,
            {
                let session = self.session.clone();
                move || session.update(|state| state.wraps_lines = !state.wraps_lines)
            },
        )
        .debug_name("document-wrap");
        let focus = writing_button(
            if focused {
                ui_icons::navigation::minimize()
            } else {
                ui_icons::navigation::maximize()
            },
            if focused {
                "Exit Focus Mode"
            } else {
                "Focus Mode"
            },
            focused,
            {
                let workbench = self.workbench.clone();
                let session = self.session.clone();
                move || {
                    session.move_caret(session.state().caret.caret_index);
                    workbench.toggle_maximize("documents");
                }
            },
        )
        .debug_name("document-focus");
        let separator = EmptyView
            .frame_size(1.0, 14.0)
            .semantic_background(SemanticColorRef::divider())
            .padding_edges(4.0, 0.0);
        let mut controls = vec![
            AnyView::new(
                DocumentPathCrumbs(self.path.clone())
                    .flex_with(0.0, 1.0, None)
                    .frame_min_width(0.0)
                    .clipped(),
            ),
            AnyView::new(Spacer::default()),
            AnyView::new(wrap),
        ];
        for view in &self.document_views {
            let key = format!("{}.{}", view.plugin_id, view.id);
            let active = state.document_view.as_deref() == Some(&key);
            let button = writing_button(ui_icons::layout::columns_2(), &view.title, active, {
                let app = self.app.clone();
                let path = self.path.clone();
                let view = view.clone();
                let session = self.session.clone();
                move || {
                    session.update(|state| state.document_view = (!active).then(|| key.clone()));
                    if !active {
                        let view = app.document_view_session(&view, &path);
                        let snapshot = view.snapshot();
                        if snapshot.ui.is_some() || snapshot.failure.is_some() {
                            view.render();
                        }
                    }
                }
            })
            .debug_name(&format!("document-view-{}", view.id));
            controls.push(AnyView::new(button));
        }
        controls.extend([AnyView::new(separator), AnyView::new(focus)]);
        AnyView::new(
            writing_row(2.0, controls)
                .padding_edges(10.0, 0.0)
                .frame_height(32.0)
                .debug_name("document-path-bar"),
        )
    }
}

pub struct DocumentPathCrumbs(pub String);

impl View for DocumentPathCrumbs {
    fn body(&self, _scope: &Scope) -> AnyView {
        let parts = self
            .0
            .split('/')
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>();
        let mut crumbs = Vec::new();
        for (index, part) in parts.iter().enumerate() {
            if index > 0 {
                crumbs.push(AnyView::new(Icon::with_semantic(
                    ui_icons::navigation::chevron_right(),
                    9.0,
                    SemanticColorRef::on_surface_muted(),
                )));
            }
            let file = index + 1 == parts.len();
            if file {
                crumbs.push(AnyView::new(FileIcon::new(&self.0, 12.0)));
            }
            crumbs.push(AnyView::new(
                Text::new(*part)
                    .truncating_tail()
                    .semantic_font(SemanticFontRef::caption())
                    .semantic_foreground(if file {
                        SemanticColorRef::on_surface()
                    } else {
                        SemanticColorRef::on_surface_muted()
                    }),
            ));
        }
        AnyView::new(writing_row(6.0, crumbs))
    }
}

pub struct DocumentWritingStatus(pub Rc<DocumentWritingSession>);

impl View for DocumentWritingStatus {
    fn body(&self, scope: &Scope) -> AnyView {
        let cache = scope
            .state(|| Rc::new(RefCell::new(None::<(TextBuffer, DocumentStatistics)>)))
            .get();
        let buffer = self.0.buffer();
        let statistics = {
            let mut cache = cache.borrow_mut();
            if cache
                .as_ref()
                .is_none_or(|(previous, _)| previous.identity() != buffer.identity())
            {
                *cache = Some((
                    buffer.clone(),
                    DocumentStatistics::new(&buffer.string_value(), &buffer),
                ));
            }
            cache
                .as_ref()
                .map(|(_, statistics)| statistics.clone())
                .unwrap_or_default()
        };
        let caret = self.0.state().caret;
        let (line, column) = buffer.line_and_column(caret.caret_index);
        let muted = SemanticColorRef::on_surface_muted();
        let mut values = vec![
            status_text(format_count("%d words", statistics.words), muted.clone()),
            status_text(
                format_count("%d characters", statistics.characters),
                muted.clone(),
            ),
        ];
        if statistics.reading_minutes() > 0 {
            values.push(status_text(
                format_count("%d min read", statistics.reading_minutes()),
                muted.clone(),
            ));
        }
        values.push(AnyView::new(Spacer::default()));
        let selection = self.0.selection();
        if !selection.is_empty() {
            let selected = buffer.substring(selection);
            let stats = DocumentStatistics::new(&selected, &TextBuffer::new(&selected));
            values.push(status_text(
                format_count("%d words selected", stats.words),
                SemanticColorRef::accent(),
            ));
        }
        let line = (line + 1).to_string();
        let column = (column + 1).to_string();
        let caret_label = localized("Ln %d, Col %d")
            .replacen("%d", &line, 1)
            .replacen("%d", &column, 1);
        values.push(status_text(caret_label, muted));
        AnyView::new(
            writing_row(12.0, values)
                .padding_edges(14.0, 0.0)
                .frame_height(24.0)
                .debug_name("document-writing-status"),
        )
    }
}

fn writing_button(
    icon: BundleImageResource,
    label: &str,
    selected: bool,
    action: impl Fn() + 'static,
) -> cove_ui_compose::ModifiedContent {
    Button::icon_with_options(
        ButtonIconSource::resource(icon),
        Some(12.0),
        None,
        ButtonRole::Normal,
        true,
        false,
        selected,
        Some(localized(label)),
        action,
    )
    .button_style(ToggleButtonStyle::new(0.0, 22.0))
}

fn writing_row(spacing: f32, values: Vec<AnyView>) -> Row {
    Row::new(
        VerticalAlignment::Center,
        spacing,
        AnyView::new(TupleView::new(values)),
    )
}

fn status_text(value: String, color: SemanticColorRef) -> AnyView {
    AnyView::new(
        Text::new(value)
            .truncating_tail()
            .semantic_font(SemanticFontRef::caption())
            .semantic_foreground(color),
    )
}

fn format_count(key: &str, count: usize) -> String {
    localized(key).replacen("%d", &count.to_string(), 1)
}
