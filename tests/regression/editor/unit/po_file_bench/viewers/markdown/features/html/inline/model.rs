use super::*;
use crate::file_bench::viewers::markdown::{
    core::features::MarkdownFeature, features::html::FEATURE,
};
use core::prelude::v1::test;

#[test]
fn quoted_attribute_tokens_preserve_greater_than_and_unquoted_url_slashes() {
    let source = "<span title=\"1 > 0\" data-url=https://example.com/a>";
    let token = tag(source, 0..source.len()).unwrap();
    assert_eq!(token.name, "span");
    assert!(!token.closing);
    assert!(!token.void);
    assert_eq!(
        token.attributes,
        vec![
            ("title".into(), "1 > 0".into()),
            ("data-url".into(), "https://example.com/a".into())
        ]
    );
}

#[test]
fn allowed_tags_pair_within_a_paragraph() {
    let source = "a <b>bold</b> <span style=\"color: red\">red</span> <a href=\"https://x.org\">x</a> <script>s</script> <i>open\n\n</i>";
    static F: &[&dyn MarkdownFeature] = &[&FEATURE];
    let syntax = Syntax::parse_with(&Buffer::new(source), F);
    let found: Vec<_> = syntax
        .elements
        .iter()
        .filter(|e| e.kind == Kind::InlineHtml)
        .collect();
    let shown: Vec<_> = found
        .iter()
        .map(|e| {
            let h = e.html.as_ref().unwrap();
            (
                h.name.as_str(),
                &source[e.content.clone().unwrap()],
                h.color.clone(),
                h.href.clone(),
            )
        })
        .collect();
    assert_eq!(
        shown,
        vec![
            ("b", "bold", None, None),
            ("span", "red", Some("red".into()), None),
            ("a", "x", None, Some("https://x.org".into())),
        ]
    );
}
