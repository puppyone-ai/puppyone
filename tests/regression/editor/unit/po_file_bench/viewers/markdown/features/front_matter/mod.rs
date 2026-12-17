use super::*;
use core::prelude::v1::test;

#[test]
fn metadata_at_the_top_reads_as_a_table() {
    let doc = Buffer::new("---\ntitle: \"Plan\"\ntags:\n  - a\n  - b\n---\n# Body\n");
    let block = front_matter(&doc).unwrap();
    assert_eq!(
        block.entries,
        vec![
            ("title".to_owned(), "Plan".to_owned()),
            ("tags".to_owned(), "a, b".to_owned())
        ]
    );
    assert_eq!(
        &doc.as_str()[block.range.clone()],
        "---\ntitle: \"Plan\"\ntags:\n  - a\n  - b\n---"
    );
    // Only at the very top, and only with something to show.
    assert!(front_matter(&Buffer::new("x\n---\na: b\n---\n")).is_none());
    assert!(front_matter(&Buffer::new("---\n\n---\n")).is_none());
}
