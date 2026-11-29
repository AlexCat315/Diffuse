//! The front document's structure and writing statistics from Outline.swift.

use std::cell::RefCell;
use std::rc::Rc;

use cove_ui_compose::modifiers::layout::{FlexExt, LayoutFrameExt, PaddingExt};
use cove_ui_compose::primitives::controls::Button;
use cove_ui_compose::primitives::layout::ScrollView;
use cove_ui_compose::primitives::text::Text;
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::theme::styles::buttons::{ButtonStyleViewExt, ghost};
use cove_ui_compose::theme::{SemanticColorRef, SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{
    AnyView, Column, EmptyView, HorizontalAlignment, LayoutDebugExt, Row, Scope, State, TupleView,
    VerticalAlignment, View, ViewExt,
};
use diffuse_editor_core::application::editor_application::EditorApplication;

use crate::localization::localized;
use crate::panels::documents::editor::ObservedEditorDocuments;
use crate::panels::documents::kind::DocumentKind;
use crate::panels::shared::editor_panel_components::{EditorPanelEmptyState, EditorPanelSearchBar};

use super::analysis::{DocumentHeading, DocumentStatistics};

pub struct DocumentOutlinePanel {
    app: Rc<EditorApplication>,
    documents: ObservedEditorDocuments,
    filter: State<TextBuffer>,
    cache: RefCell<OutlineCache>,
}

impl DocumentOutlinePanel {
    pub fn new(app: Rc<EditorApplication>) -> Self {
        Self {
            documents: ObservedEditorDocuments::new(&app.workstation.documents),
            app,
            filter: State::new(TextBuffer::default()),
            cache: RefCell::new(OutlineCache::default()),
        }
    }

    fn row(&self, heading: &DocumentHeading, base: i64, path: &str) -> AnyView {
        let path = path.to_owned();
        let app = self.app.clone();
        let index = heading.character_index;
        let depth = (heading.level - base).clamp(0, 5) as f32;
        AnyView::new(
            Button::title(&heading.title, move || {
                app.workstation.documents.reveal_document(&path, index);
                app.show_panel("documents");
            })
            .button_style(ghost())
            .padding_edges(12.0 + depth * 14.0, 0.0)
            .id(index)
            .debug_name(&format!("document-outline-heading-{index}")),
        )
    }
}

impl View for DocumentOutlinePanel {
    fn body(&self, _scope: &Scope) -> AnyView {
        let snapshot = self.documents.snapshot.binding().get();
        let Some(document) = snapshot.selected() else {
            return AnyView::new(
                EditorPanelEmptyState::without_detail(localized("No document"))
                    .debug_name("document-outline"),
            );
        };
        let languages = self.app.language_catalog();
        let kind = DocumentKind::new(&document.path, &languages);
        let has_outline = kind.is_markdown();
        let mut cache = self.cache.borrow_mut();
        cache.update(&document.text, has_outline);
        let mut rows = Vec::new();
        if has_outline {
            rows.push(AnyView::new(
                EditorPanelSearchBar::with_actions(
                    localized("Filter headings"),
                    self.filter.binding(),
                    Some(cache.headings.len().to_string()),
                    None,
                    Some(Rc::new({
                        let filter = self.filter.clone();
                        move || filter.set(TextBuffer::default())
                    })),
                    None,
                    AnyView::new(EmptyView),
                )
                .fill_width(),
            ));
        }
        rows.push(AnyView::new(statistics_row(&cache.statistics).fill_width()));
        let query = self.filter.binding().get().string_value();
        let query = query.trim().to_lowercase();
        let content = if !has_outline {
            AnyView::new(EditorPanelEmptyState::without_detail(localized(
                "No outline",
            )))
        } else if cache.headings.is_empty() {
            AnyView::new(EditorPanelEmptyState::without_detail(localized(
                "No headings",
            )))
        } else {
            let base = cache
                .headings
                .iter()
                .map(|heading| heading.level)
                .min()
                .unwrap_or(1);
            let headings = cache
                .headings
                .iter()
                .filter(|heading| query.is_empty() || heading.title.to_lowercase().contains(&query))
                .map(|heading| self.row(heading, base, &document.path))
                .collect::<Vec<_>>();
            if headings.is_empty() {
                AnyView::new(EditorPanelEmptyState::without_detail(localized(
                    "No matching headings",
                )))
            } else {
                AnyView::new(ScrollView::vertical(Column::new(
                    HorizontalAlignment::Leading,
                    1.0,
                    AnyView::new(TupleView::new(headings)),
                )))
            }
        };
        rows.push(AnyView::new(content.fill_width().flex(1.0)));
        AnyView::new(
            Column::new(
                HorizontalAlignment::Leading,
                0.0,
                AnyView::new(TupleView::new(rows)),
            )
            .debug_name("document-outline"),
        )
    }
}

#[derive(Default)]
struct OutlineCache {
    text: String,
    markdown: bool,
    headings: Vec<DocumentHeading>,
    statistics: DocumentStatistics,
}

impl OutlineCache {
    fn update(&mut self, text: &str, markdown: bool) {
        if self.text == text && self.markdown == markdown {
            return;
        }
        self.text = text.to_owned();
        self.markdown = markdown;
        let buffer = TextBuffer::new(text);
        self.statistics = DocumentStatistics::new(text, &buffer);
        self.headings = if markdown {
            DocumentHeading::markdown(text, &buffer)
        } else {
            Vec::new()
        };
    }
}

fn statistics_row(statistics: &DocumentStatistics) -> AnyView {
    let metrics = [
        ("Words", statistics.words),
        ("Characters", statistics.characters),
        ("Paragraphs", statistics.paragraphs),
        ("Min read", statistics.reading_minutes()),
    ]
    .into_iter()
    .map(|(label, count)| {
        AnyView::new(
            Column::new(
                HorizontalAlignment::Center,
                1.0,
                AnyView::new(TupleView::new(vec![
                    AnyView::new(
                        Text::new(count.to_string()).semantic_font(SemanticFontRef::body_strong()),
                    ),
                    AnyView::new(
                        Text::new(localized(label))
                            .semantic_font(SemanticFontRef::caption())
                            .semantic_foreground(SemanticColorRef::on_surface_muted()),
                    ),
                ])),
            )
            .flex(1.0),
        )
    })
    .collect();
    AnyView::new(
        Row::new(
            VerticalAlignment::Center,
            4.0,
            AnyView::new(TupleView::new(metrics)),
        )
        .padding_edges(8.0, 6.0)
        .debug_name("document-outline-statistics"),
    )
}
