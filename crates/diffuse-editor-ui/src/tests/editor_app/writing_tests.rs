//! Ported from `Editor/Tests/EditorAppTests/WritingTests.swift`.

use std::ops::Range;

use cove_ui_compose::primitives::text::text_buffer::TextBuffer;

use crate::panels::documents::writing::formatting::MarkdownFormat;

fn apply(format: MarkdownFormat, text: &str, selection: Range<usize>) -> (String, usize) {
    let buffer = TextBuffer::new(text);
    let edit = format.edit(&buffer, selection);
    (
        buffer.replace(edit.range, &edit.replacement).string_value(),
        edit.caret,
    )
}

/// Inline formats wrap the selection, or remove the markers when the selection
/// already sits inside one.
#[test]
fn inline_formats_wrap_and_unwrap_the_selection() {
    assert_eq!(
        apply(MarkdownFormat::Bold, "make it bold", 8..12),
        ("make it **bold**".to_owned(), 14)
    );
    // Selecting the inner text of an already-bold span removes the markers.
    assert_eq!(
        apply(MarkdownFormat::Bold, "make it **bold**", 10..14).0,
        "make it bold"
    );
    assert_eq!(apply(MarkdownFormat::Bold, "**bold**", 0..8).0, "bold");
    assert_eq!(
        apply(MarkdownFormat::Italic, "", 0..0),
        ("_italic text_".to_owned(), 12)
    );
    assert_eq!(
        apply(MarkdownFormat::Link, "see docs", 4..8),
        ("see [docs](https://)".to_owned(), 19)
    );
}

/// Line formats toggle every line the selection touches, keeping the document's
/// newline style.
#[test]
fn line_formats_toggle_every_touched_line() {
    assert_eq!(
        apply(MarkdownFormat::BulletList, "one\ntwo", 0..7).0,
        "- one\n- two"
    );
    assert_eq!(
        apply(MarkdownFormat::BulletList, "- one\n- two", 0..11).0,
        "one\ntwo"
    );
    assert_eq!(apply(MarkdownFormat::BulletList, "", 0..0).0, "- ");
    assert_eq!(
        apply(MarkdownFormat::NumberedList, "a\nb\nc", 2..5).0,
        "a\n1. b\n2. c"
    );
    assert_eq!(
        apply(MarkdownFormat::Quote, "text\r\nmore", 0..10).0,
        "> text\r\n> more"
    );
    // Headings cycle # → ## → ### → plain text.
    assert_eq!(apply(MarkdownFormat::Heading, "Title", 2..2).0, "# Title");
    assert_eq!(
        apply(MarkdownFormat::Heading, "# Title", 2..2).0,
        "## Title"
    );
    assert_eq!(apply(MarkdownFormat::Heading, "### Title", 2..2).0, "Title");
}

#[test]
fn statistics_count_words_including_cjk() {
    use crate::panels::documents::writing::analysis::DocumentStatistics;
    let text = "Hello, world!\n\n你好世界 again\n";
    let stats = DocumentStatistics::new(text, &TextBuffer::from(text));
    assert_eq!(stats.words, 2 + 4 + 1);
    assert_eq!(stats.characters, 13 - 1 + 4 + 5);
    assert_eq!(stats.paragraphs, 2);
    assert_eq!(stats.reading_minutes(), 1);
    assert_eq!(DocumentStatistics::default().reading_minutes(), 0);
}

#[test]
fn headings_skip_code_fences_and_non_headings() {
    use crate::panels::documents::writing::analysis::DocumentHeading;
    let text = "# Title\r\n👩‍💻 intro\n\x60\x60\x60\n# not a heading\n\x60\x60\x60\n## Part ##\n#hashtag\n    # indented code\n### Detail";
    let headings = DocumentHeading::markdown(text, &TextBuffer::from(text));
    assert_eq!(
        headings
            .iter()
            .map(|heading| heading.title.as_str())
            .collect::<Vec<_>>(),
        ["Title", "Part", "Detail"]
    );
    assert_eq!(
        headings
            .iter()
            .map(|heading| heading.level)
            .collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(
        headings[1].character_index,
        TextBuffer::from(text.split("## Part").next().unwrap()).character_count()
    );
}
