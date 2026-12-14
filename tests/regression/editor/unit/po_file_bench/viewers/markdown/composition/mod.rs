use super::*;
use core::prelude::v1::test;

#[test]
fn dialect_feature_lists_preserve_exact_claim_order() {
    let gfm: Vec<&str> = FEATURES.iter().map(|f| f.id()).collect();
    assert_eq!(
        gfm,
        [
            "front-matter",
            "math",
            "mermaid",
            "code-block",
            "html",
            "table",
            "rule",
            "task",
            "callout",
            "image",
            "video",
            "footnote",
            "inline-syntax",
            "media",
        ]
    );
    let mdx: Vec<&str> = MDX_FEATURES.iter().map(|f| f.id()).collect();
    assert_eq!(
        mdx,
        [
            "front-matter",
            "math",
            "mermaid",
            "code-block",
            "mdx-component",
            "html",
            "table",
            "rule",
            "task",
            "callout",
            "image",
            "video",
            "footnote",
            "inline-syntax",
            "media",
        ]
    );
}
