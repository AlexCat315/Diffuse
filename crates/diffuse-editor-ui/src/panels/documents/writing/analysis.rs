//! Writing statistics and Markdown headings from Analysis.swift.

use cove_ui_compose::primitives::text::text_buffer::TextBuffer;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DocumentStatistics {
    pub words: usize,
    pub characters: usize,
    pub paragraphs: usize,
}

impl DocumentStatistics {
    pub fn new(text: &str, buffer: &TextBuffer) -> Self {
        let mut result = Self::default();
        let mut in_word = false;
        let mut line_has_text = false;
        let mut previous_line_blank = true;
        let mut start = 0;
        for index in 1..=buffer.character_count() {
            let end = buffer.utf8_offset_for_character_index(index);
            let grapheme = &text[start..end];
            start = end;
            let Some(scalar) = grapheme.chars().next() else {
                continue;
            };
            if is_line_break(scalar) {
                if line_has_text && previous_line_blank {
                    result.paragraphs += 1;
                }
                previous_line_blank = !line_has_text;
                line_has_text = false;
                in_word = false;
                continue;
            }
            if scalar.is_whitespace() {
                in_word = false;
                continue;
            }
            result.characters += 1;
            line_has_text = true;
            if is_ideographic(scalar) {
                result.words += 1;
                in_word = false;
            } else if scalar.is_alphanumeric() {
                if !in_word {
                    result.words += 1;
                }
                in_word = true;
            } else {
                in_word = false;
            }
        }
        if line_has_text && previous_line_blank {
            result.paragraphs += 1;
        }
        result
    }

    pub fn reading_minutes(&self) -> usize {
        if self.words == 0 {
            0
        } else {
            ((self.words + 125) / 250).max(1)
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DocumentHeading {
    pub level: i64,
    pub title: String,
    pub character_index: usize,
}

impl DocumentHeading {
    pub fn markdown(text: &str, buffer: &TextBuffer) -> Vec<Self> {
        let mut headings = Vec::new();
        let mut fence = None;
        let mut start = 0;
        for (end, _) in text.match_indices(is_line_break).chain([(text.len(), "")]) {
            if end < start {
                continue;
            }
            let line = &text[start..end];
            let trimmed = line.trim_start_matches(' ');
            if let Some(marker) = fence {
                if trimmed.starts_with(marker) {
                    fence = None;
                }
            } else if let Some(marker) = ["\x60\x60\x60", "~~~"]
                .into_iter()
                .find(|marker| trimmed.starts_with(marker))
            {
                fence = Some(marker);
            } else if line.len() - trimmed.len() < 4 {
                let level = trimmed.bytes().take_while(|byte| *byte == b'#').count();
                if (1..=6).contains(&level) && trimmed[level..].starts_with(' ') {
                    let title = trimmed[level..].trim().trim_end_matches(|character: char| {
                        character == '#' || character.is_whitespace()
                    });
                    if !title.is_empty() {
                        headings.push(Self {
                            level: level as i64,
                            title: title.to_owned(),
                            character_index: buffer.character_index_for_utf8_offset(start),
                        });
                    }
                }
            }
            if end < text.len() {
                let separator = text[end..].chars().next().expect("line separator");
                start = end + separator.len_utf8();
                if separator == '\r' && text.as_bytes().get(start) == Some(&b'\n') {
                    start += 1;
                }
            }
        }
        headings
    }
}

fn is_line_break(scalar: char) -> bool {
    matches!(
        scalar,
        '\n' | '\r' | '\u{000b}' | '\u{000c}' | '\u{0085}' | '\u{2028}' | '\u{2029}'
    )
}

fn is_ideographic(scalar: char) -> bool {
    matches!(scalar as u32, 0x3040..=0x30FF | 0x3400..=0x4DBF | 0x4E00..=0x9FFF
        | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0x20000..=0x2FA1F)
}
