use super::*;
use crate::typography::Scale;

#[test]
fn markdown_source_highlights_headings_code_links_and_markup() {
    let colors = SyntaxColors::resolve(true, Scale::Medium);
    let doc = Buffer::new("# Title\n\nSee [docs](https://example.com) and `code`.\n");
    let marks = source_highlights(&doc, &colors);
    assert!(
        marks
            .iter()
            .any(|m| m.style.color == Some(packed(colors.meta))),
        "expected `#` / link / code delimiters in meta colour: {marks:?}"
    );
    assert!(
        marks
            .iter()
            .any(|m| m.style.bold && m.style.color == Some(packed(colors.keyword))),
        "expected heading text in bold keyword colour: {marks:?}"
    );
    assert!(
        marks
            .iter()
            .any(|m| m.style.color == Some(packed(colors.function))),
        "expected link in function colour: {marks:?}"
    );
    assert!(
        marks
            .iter()
            .any(|m| m.style.color == Some(packed(colors.string))),
        "expected inline code in string colour: {marks:?}"
    );
}
