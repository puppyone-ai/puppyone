use super::model::collect_callouts;
use crate::file_bench::{engines::text::buffer::Buffer, viewers::markdown::core::syntax::Syntax};
use core::prelude::v1::test;

#[test]
fn callouts_follow_the_product_marker() {
    let doc = Buffer::new("> [!TIP]- Remember\n> body\n> more\n\n> [!unknown]\n> x\n\n> plain\n");
    let s = Syntax::parse(&doc);
    let callouts = collect_callouts(&doc, &s);
    assert_eq!(callouts.len(), 2);
    let tip = &callouts[0];
    assert_eq!(
        (
            tip.appearance,
            tip.has_title,
            tip.fold,
            tip.first_line,
            tip.last_line
        ),
        ("tip", true, Some(true), 0, 2)
    );
    assert_eq!(&doc.as_str()[tip.marker.clone()], "[!TIP]- ");
    let other = &callouts[1];
    assert_eq!(
        (
            other.appearance,
            other.default_title.as_str(),
            other.has_title
        ),
        ("note", "Unknown", false)
    );
}
