#[path = "docx_redline/acceptance_tests.rs"]
mod acceptance_tests;
use super::*;
use core::prelude::v1::test;

fn p(text: &str) -> String {
    format!("<w:p><w:r><w:t>{text}</w:t></w:r></w:p>")
}

#[test]
fn body_blocks_follow_wordprocessingml() {
    let body = format!(
        "{}<w:p><w:pPr><w:pStyle w:val=\"Heading1\"/></w:pPr><w:r><w:t>Title  here</w:t></w:r></w:p>\
             <w:p><w:pPr><w:numPr/></w:pPr><w:r><w:t>item</w:t><w:tab/><w:t>two</w:t></w:r></w:p>\
             <w:p><w:del><w:r><w:t>gone</w:t></w:r></w:del><w:r><w:t>kept</w:t></w:r></w:p>\
             <w:tbl><w:tr><w:tc>{}</w:tc><w:tc>{}{}</w:tc></w:tr></w:tbl>{}",
        p("First"),
        p("A"),
        p("B"),
        p("C"),
        p(" ")
    );
    let blocks = parse(&test_docx(&body)).unwrap();
    let kinds: Vec<_> = blocks.iter().map(|b| (b.kind, b.text.as_str())).collect();
    assert_eq!(
        kinds,
        [
            (BlockKind::Paragraph, "First"),
            (BlockKind::Heading, "Title here"),
            (BlockKind::ListItem, "item\ttwo"),
            (BlockKind::Paragraph, "kept"),
            (BlockKind::TableRow, "A | B\nC"),
        ]
    );
}

#[test]
fn packages_are_checked_before_they_are_read() {
    assert!(parse(&[0xd0, 0xcf, 0x11, 0xe0, 0xa1, 0xb1, 0x1a, 0xe1, 0]).is_err());
    assert!(parse(b"not a zip").is_err());
    let empty = stored_package(&[("[Content_Types].xml", b"<Types/>")]);
    assert_eq!(
        parse(&empty).unwrap_err(),
        "The Word package does not contain word/document.xml."
    );
    let dtd = stored_package(&[("word/document.xml", b"<!DOCTYPE x><x/>")]);
    assert!(
        parse(&dtd)
            .unwrap_err()
            .contains("document type declaration")
    );
}

#[test]
fn revisions_align_into_word_level_changes() {
    let before = test_docx(&[p("Intro"), p("The quick brown fox."), p("Old ending")].concat());
    let after = test_docx(
        &[
            p("Intro"),
            p("The quick red fox."),
            p("A new paragraph"),
            p("Old ending"),
        ]
        .concat(),
    );
    let model = build(Some(&before), Some(&after)).unwrap();
    assert_eq!(model.state, State::Ready);
    assert_eq!(model.changes.len(), 2);
    let changed = &model.changes[0];
    assert_eq!(
        (changed.kind, changed.before, changed.after),
        (ChangeKind::Modified, Some(1), Some(1))
    );
    let segments: Vec<_> = changed
        .segments
        .iter()
        .map(|s| (s.kind, s.text.as_str()))
        .collect();
    assert_eq!(
        segments,
        [
            (SegmentKind::Equal, "The quick "),
            (SegmentKind::Remove, "brown"),
            (SegmentKind::Add, "red"),
            (SegmentKind::Equal, " fox."),
        ]
    );
    assert_eq!(model.changes[1].kind, ChangeKind::Added);
    assert_eq!(
        model.stats,
        Stats {
            blocks_added: 1,
            blocks_deleted: 0,
            blocks_modified: 1,
            blocks_changed: 2,
            words_added: 4,
            words_deleted: 1,
        }
    );
    let same = build(Some(&before), Some(&before)).unwrap();
    assert_eq!((same.state, same.changes.len()), (State::Empty, 0));
    let new = build(None, Some(&after)).unwrap();
    assert_eq!((new.state, new.stats.blocks_added), (State::Added, 4));
    assert!(build(None, None).is_err());
}

#[test]
fn spaces_collapse_but_tabs_stay() {
    assert_eq!(normalize_text("  a  b \n  c\t d \r\n"), "a b\nc\t d");
}
