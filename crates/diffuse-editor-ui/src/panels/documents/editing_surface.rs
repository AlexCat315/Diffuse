//! Shared text editing surface for project documents and script sources.

use std::cell::Cell;
use std::rc::Rc;

use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::primitives::text::text_field::TextField;
use cove_ui_compose::primitives::text::text_field::text_field::TextFieldEvents;
use cove_ui_compose::primitives::text::text_field::text_field_options::TextFieldNavigationRequest;
use cove_ui_compose::scene_core::Binding;
use cove_ui_compose::theme::styles::components::EditorTextFieldStyle;
use cove_ui_compose::theme::styles::components::text_field_style::TextFieldStyleViewExt;
use cove_ui_compose::theme::{SemanticFontRef, SemanticStyleViewExt};
use cove_ui_compose::{AnyView, Scope, State, View};
use diffuse_editor_core::application::editor_application::EditorApplication;
use diffuse_editor_core::application::plugins::document_formatting::{
    DocumentFormatter, DocumentFormattingError,
};
use diffuse_editor_core::state::editor_state::EditorConsoleSeverity;

use crate::commands::shortcut::{EditorKeyModifiers, EditorShortcut, EditorShortcutKey};
use crate::localization::localized;

use super::kind::DocumentKind;
use super::writing::bridge::DocumentWritingSession;
use super::writing::formatting::MarkdownFormat;

pub(super) struct DocumentEditingSurface {
    pub app: Rc<EditorApplication>,
    pub path: String,
    pub session: Rc<DocumentWritingSession>,
    pub buffer: Binding<TextBuffer>,
    pub navigation: TextFieldNavigationRequest,
}

impl View for DocumentEditingSurface {
    fn body(&self, scope: &Scope) -> AnyView {
        let formatting = scope.state(|| Rc::new(FormattingRequest::new())).get();
        if let Err(error) = formatting.apply(&self.session) {
            self.app.log_console(
                &localized("Could not format document"),
                EditorConsoleSeverity::Error,
                Some(error.to_string()),
                None,
                None,
            );
        }
        let state = self.session.state();
        let kind = DocumentKind::new(&self.path, &self.app.language_catalog());
        let mut field =
            TextField::new(localized("Start writing…"), self.buffer.clone()).multiline();
        field.layout.wraps_lines = state.wraps_lines;
        field.layout.max_visible_lines = 80;
        field.code_editing.shows_line_numbers = true;
        field.code_editing.shows_minimap = true;
        field.code_editing.indentation_width = Some(4);
        field.edit_request = state.edit_request;
        field.navigation = self.navigation.clone();
        field.events = TextFieldEvents {
            on_caret_change: Some(Rc::new({
                let session = self.session.clone();
                move |caret| session.update(|state| state.caret = caret)
            })),
            on_key_down: Some(Rc::new({
                let session = self.session.clone();
                let app = self.app.clone();
                move |key| {
                    if kind.is_markdown() {
                        return apply_markdown_shortcut(&session, key);
                    }
                    let shortcut = EditorShortcut::with_modifiers(
                        EditorShortcutKey::letter('f'),
                        EditorKeyModifiers::OPTION.union(EditorKeyModifiers::SHIFT),
                    );
                    if !shortcut.matches(key) {
                        return false;
                    }
                    let Some(formatter) = kind
                        .language_id
                        .as_deref()
                        .and_then(|id| app.document_formatter(id))
                    else {
                        return false;
                    };
                    formatting.start(formatter, session.buffer());
                    true
                }
            })),
            ..TextFieldEvents::default()
        };
        AnyView::new(
            field
                .text_field_style(EditorTextFieldStyle)
                .semantic_font(SemanticFontRef::mono()),
        )
    }
}

fn apply_markdown_shortcut(
    session: &DocumentWritingSession,
    key: &cove_platform::KeyEvent,
) -> bool {
    let format = MarkdownFormat::ALL.into_iter().find(|format| {
        format.shortcut_letter().is_some_and(|letter| {
            EditorShortcut::new(EditorShortcutKey::letter(letter)).matches(key)
        })
    });
    if let Some(format) = format {
        session.apply(format);
        true
    } else {
        false
    }
}

#[derive(Clone)]
struct FormatCompletion {
    source: TextBuffer,
    result: Result<String, DocumentFormattingError>,
}

struct FormattingRequest {
    in_flight: Cell<bool>,
    completed: State<Option<FormatCompletion>>,
}

impl FormattingRequest {
    fn new() -> Self {
        Self {
            in_flight: Cell::new(false),
            completed: State::new(None),
        }
    }

    fn start(&self, formatter: DocumentFormatter, source: TextBuffer) {
        if self.in_flight.replace(true) {
            return;
        }
        let completed = self.completed.clone();
        std::thread::spawn(move || {
            let result = formatter.format(&source.string_value());
            completed.set(Some(FormatCompletion { source, result }));
        });
    }

    fn apply(&self, session: &DocumentWritingSession) -> Result<(), DocumentFormattingError> {
        let Some(completion) = self.completed.binding().get() else {
            return Ok(());
        };
        self.completed.set(None);
        self.in_flight.set(false);
        let buffer = session.buffer();
        if !buffer.has_same_contents(&completion.source) {
            return Ok(());
        }
        let text = completion.result?;
        let next = TextBuffer::new(&text);
        if !buffer.has_same_contents(&next) {
            let caret = session
                .state()
                .caret
                .caret_index
                .min(next.character_count());
            session.replace(0..buffer.character_count(), &text, Some(caret));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formatter_only_replaces_the_source_it_formatted() {
        let session = DocumentWritingSession::default();
        session.show("notes.qafmt", "file edited during formatting");
        let request = FormattingRequest::new();
        request.completed.set(Some(FormatCompletion {
            source: TextBuffer::new("original"),
            result: Ok("formatted original".into()),
        }));
        request.apply(&session).unwrap();
        assert!(session.state().edit_request.is_none());

        let source = session.buffer();
        request.completed.set(Some(FormatCompletion {
            source: source.clone(),
            result: Ok("formatted edits".into()),
        }));
        request.apply(&session).unwrap();
        let edit = session.state().edit_request.unwrap();
        assert_eq!(edit.range, 0..source.character_count());
        assert_eq!(edit.replacement, "formatted edits");
    }
}
