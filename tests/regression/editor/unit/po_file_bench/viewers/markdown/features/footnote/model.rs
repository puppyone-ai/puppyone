use super::super::FEATURE;
use crate::file_bench::{
    engines::text::buffer::Buffer,
    viewers::markdown::core::{
        features::MarkdownFeature,
        syntax::{Kind, Syntax},
    },
};
use core::prelude::v1::test;

#[test]
fn notes_are_numbered_by_first_reference() {
    let doc = Buffer::new(
        "See[^b] and[^a], again[^b], `[^a]` and \\[^a] and [^none].\n\n[^a]: First.\n\n[^b]: Second.\n",
    );
    static F: &[&dyn MarkdownFeature] = &[&FEATURE];
    let s = Syntax::parse_with(&doc, F);
    let shown = |kind| {
        s.elements
            .iter()
            .filter(|e| e.kind == kind)
            .map(|e| (doc.slice(e.range.clone()), e.text.clone().unwrap()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        shown(Kind::FootnoteReference),
        vec![
            ("[^b]", "1".into()),
            ("[^a]", "2".into()),
            ("[^b]", "1".into()),
        ]
    );
    assert_eq!(
        shown(Kind::FootnoteDefinition),
        vec![("[^a]:", "2".into()), ("[^b]:", "1".into())]
    );
    let first_b = s
        .elements
        .iter()
        .find(|e| e.kind == Kind::FootnoteReference)
        .unwrap();
    let def_b = s
        .elements
        .iter()
        .filter(|e| e.kind == Kind::FootnoteDefinition)
        .nth(1)
        .unwrap();
    assert_eq!(s.footnotes.target(first_b), Some(def_b.range.start));
    assert_eq!(s.footnotes.target(def_b), Some(first_b.range.start));
}
