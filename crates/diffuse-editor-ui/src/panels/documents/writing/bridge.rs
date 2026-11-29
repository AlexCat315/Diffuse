//! Writing commands and caret state for the front document.

use std::cell::{Cell, RefCell};
use std::ops::Range;

use cove_ui_compose::State;
use cove_ui_compose::primitives::text::text_buffer::TextBuffer;
use cove_ui_compose::primitives::text::text_field::TextFieldCaretState;
use cove_ui_compose::primitives::text::text_field::text_field_options::TextFieldEditRequest;

use super::formatting::MarkdownFormat;

#[derive(Clone, Debug, PartialEq)]
pub struct DocumentWritingState {
    pub caret: TextFieldCaretState,
    pub wraps_lines: bool,
    pub document_view: Option<String>,
    pub caret_request: Option<CaretRequest>,
    pub edit_request: Option<TextFieldEditRequest>,
}

impl Default for DocumentWritingState {
    fn default() -> Self {
        Self {
            caret: TextFieldCaretState::INITIAL,
            wraps_lines: true,
            document_view: None,
            caret_request: None,
            edit_request: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CaretRequest {
    pub id: u64,
    pub index: usize,
}

pub struct DocumentWritingSession {
    state: State<DocumentWritingState>,
    path: RefCell<String>,
    buffer: RefCell<TextBuffer>,
    serialized: RefCell<String>,
    revision: Cell<u64>,
}

impl Default for DocumentWritingSession {
    fn default() -> Self {
        Self {
            state: State::new(DocumentWritingState::default()),
            path: RefCell::new(String::new()),
            buffer: RefCell::new(TextBuffer::default()),
            serialized: RefCell::new(String::new()),
            revision: Cell::new(0),
        }
    }
}

impl DocumentWritingSession {
    pub fn state(&self) -> DocumentWritingState {
        self.state.binding().get()
    }

    pub fn show(&self, path: &str, text: &str) {
        if self.path.borrow().as_str() != path {
            self.path.replace(path.to_owned());
            self.buffer.replace(TextBuffer::new(text));
            self.serialized.replace(text.to_owned());
            let wraps_lines = self.state.get().wraps_lines;
            self.state.set(DocumentWritingState {
                wraps_lines,
                ..Default::default()
            });
            return;
        }
        // Reuse Cove's persistent buffer so the editor's normal reconciliation
        // preserves selection, undo, and incremental syntax work.
        if self.serialized.borrow().as_str() != text {
            self.serialized.replace(text.to_owned());
            self.buffer.replace(TextBuffer::new(text));
        }
    }

    pub fn accept_buffer(&self, buffer: &TextBuffer, text: String) {
        self.buffer.replace(buffer.clone());
        self.serialized.replace(text);
        self.update(|state| {
            state.edit_request = None;
            state.caret_request = None;
        });
    }

    pub fn update(&self, edit: impl FnOnce(&mut DocumentWritingState)) {
        let before = self.state.get();
        let mut after = before.clone();
        edit(&mut after);
        if after != before {
            self.state.set(after);
        }
    }

    pub fn buffer(&self) -> TextBuffer {
        self.buffer.borrow().clone()
    }

    pub fn selection(&self) -> Range<usize> {
        let caret = self.state().caret;
        let len = self.buffer.borrow().character_count();
        let (start, end) = caret
            .selected_range
            .unwrap_or((caret.caret_index, caret.caret_index));
        start.min(len)..end.min(len).max(start.min(len))
    }

    pub fn selected_text(&self) -> String {
        self.buffer().substring(self.selection())
    }

    pub fn apply(&self, format: MarkdownFormat) {
        let buffer = self.buffer();
        let edit = format.edit(&buffer, self.selection());
        self.replace(edit.range, &edit.replacement, Some(edit.caret));
    }

    /// Let the editing primitive apply the replacement as one undo step.
    pub fn replace(&self, range: Range<usize>, replacement: &str, caret: Option<usize>) {
        if self.path.borrow().is_empty() {
            return;
        }
        let len = self.buffer.borrow().character_count();
        let start = range.start.min(len);
        let end = range.end.min(len).max(start);
        let caret = caret.unwrap_or_else(|| start + TextBuffer::new(replacement).character_count());
        let id = self.request_id();
        self.update(|state| {
            state.caret_request = None;
            state.edit_request = Some(TextFieldEditRequest {
                id,
                range: start..end,
                replacement: replacement.to_owned(),
                caret,
                anchor: None,
            });
        });
    }

    pub fn move_caret(&self, index: usize) {
        let id = self.request_id();
        self.update(|state| state.caret_request = Some(CaretRequest { id, index }));
    }

    fn request_id(&self) -> u64 {
        let next = self.revision.get().wrapping_add(1);
        self.revision.set(next);
        next
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_document_without_resetting_wrap_preference() {
        let session = DocumentWritingSession::default();
        session.show("notes.md", "Hi 👩‍💻");
        session.update(|state| {
            state.wraps_lines = false;
            state.caret = TextFieldCaretState::new(4, Some((3, 4)));
        });
        assert_eq!(session.selected_text(), "👩‍💻");
        session.apply(MarkdownFormat::Bold);
        let edit = session.state().edit_request.unwrap();
        assert_eq!(edit.range, 3..4);
        assert_eq!(edit.replacement, "**👩‍💻**");
        session.show("other.md", "New note");
        let state = session.state();
        assert!(!state.wraps_lines);
        assert_eq!(state.caret, TextFieldCaretState::INITIAL);
        assert_eq!(state.edit_request, None);
        assert_eq!(session.buffer().string_value(), "New note");
    }
}
