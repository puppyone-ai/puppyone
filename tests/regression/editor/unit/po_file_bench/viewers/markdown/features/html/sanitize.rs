use super::super::structure::{Parsed, parse};
use super::*;
use core::prelude::v1::test;

#[test]
fn void_and_self_closing_blocked_tags_are_filtered() {
    let html = concat!(
        "<div>",
        "<embed src=\"x.swf\"/>",
        "<embed src=\"x.swf\">",
        "<base href=\"https://evil.example/\"/>",
        "<base href=\"https://evil.example/\">",
        "<link rel=\"stylesheet\" href=\"https://evil.example/x.css\"/>",
        "<meta http-equiv=\"refresh\" content=\"0;url=https://evil.example\"/>",
        "<input type=\"text\" value=\"secret\"/>",
        "<script src=\"x.js\"/>",
        "<iframe src=\"https://evil.example\"/>",
        "<p>safe<br/></p>",
        "</div>"
    );
    let Parsed::Complete(nodes) = parse(html) else {
        panic!("expected complete parse");
    };
    let Node::Element(root) = &nodes[0] else {
        panic!("expected root div");
    };
    assert_eq!(
        root.children.len(),
        1,
        "all blocked void/self-closing tags dropped: {root:?}"
    );
    let Node::Element(p) = &root.children[0] else {
        panic!("expected <p>");
    };
    assert_eq!(p.tag, "p");
    assert_eq!(p.text(), "safe");
}

#[test]
fn deeply_nested_html_is_bounded_without_stack_overflow() {
    let deep = format!("{}leaf{}", "<div>".repeat(200), "</div>".repeat(200));
    assert_eq!(parse(&deep), Parsed::Unsupported);

    let within_cap = format!(
        "{}leaf{}",
        "<div>".repeat(MAX_HTML_DEPTH),
        "</div>".repeat(MAX_HTML_DEPTH)
    );
    assert!(matches!(parse(&within_cap), Parsed::Complete(_)));
}

#[test]
fn html_policy_blocks_void_and_self_closing_tags_and_deep_trees() {
    for snippet in [
        "<div><embed src=\"a.swf\"/></div>",
        "<div><base href=\"https://evil.test/\"/></div>",
        "<div><link rel=\"stylesheet\" href=\"x.css\"/></div>",
        "<div><meta charset=\"utf-8\"/></div>",
        "<div><input value=\"x\"/></div>",
    ] {
        let Parsed::Complete(nodes) = parse(snippet) else {
            panic!("expected complete parse for {snippet}");
        };
        let Node::Element(div) = &nodes[0] else {
            panic!("expected div");
        };
        assert!(
            div.children.is_empty(),
            "blocked tag survived in {snippet}: {div:?}"
        );
    }

    let deep = format!("{}ok{}", "<div>".repeat(200), "</div>".repeat(200));
    assert_eq!(parse(&deep), Parsed::Unsupported);
}
