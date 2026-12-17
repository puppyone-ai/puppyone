use super::*;

#[test]
fn equal_byte_length_replacements_remain_atomic_and_never_split_utf8_marks() {
    let doc = "![alt](pic.png)";
    let shown = "\u{2003}".repeat(5);
    assert_eq!(doc.len(), shown.len());
    let leaf = LeafText::build_replaced(
        doc,
        0..doc.len(),
        &[],
        &[(0..doc.len(), shown.clone().into())],
        &[
            Mark {
                range: 0..2,
                style: MarkStyle {
                    color: Some(0xff0000ff),
                    ..Default::default()
                },
            },
            Mark {
                range: 2..5,
                style: MarkStyle {
                    bold: true,
                    ..Default::default()
                },
            },
        ],
        false,
    );
    assert_eq!(leaf.text, shown);
    assert!(
        leaf.marks.is_empty(),
        "partial source markers cannot split an atomic replacement"
    );
    for offset in 1..doc.len() {
        assert_eq!(leaf.to_display(offset, false), 0);
        assert_eq!(leaf.to_display(offset, true), shown.len());
    }
    for (offset, _) in shown.char_indices() {
        assert!([0, doc.len()].contains(&leaf.to_source(offset)));
    }
    let plain = LeafText::build(doc, 0..doc.len(), &[], &[], false);
    for offset in 0..=doc.len() {
        assert_eq!(plain.to_source(offset), offset);
        assert_eq!(plain.to_display(offset, false), offset);
    }
}

#[test]
fn hidden_ranges_and_tabs_map_both_ways() {
    let doc = "a **bold** z\tq";
    let marks = [Mark {
        range: 4..8,
        style: MarkStyle {
            bold: true,
            ..Default::default()
        },
    }];
    let leaf = LeafText::build(doc, 0..doc.len(), &[2..4, 8..10], &marks, false);
    assert_eq!(leaf.text, "a bold z    q");
    assert_eq!(
        leaf.marks,
        vec![(
            2..6,
            MarkStyle {
                bold: true,
                ..Default::default()
            }
        )]
    );
    // Hidden markers: both edges show at the same display offset.
    assert_eq!(leaf.to_display(2, false), 2);
    assert_eq!(leaf.to_display(3, true), 2);
    assert_eq!(leaf.to_display(4, false), 2);
    assert_eq!(leaf.to_display(8, false), 6);
    assert_eq!(leaf.to_display(10, false), 6);
    // Display → source prefers the text after a hidden range.
    assert_eq!(leaf.to_source(2), 4);
    assert_eq!(leaf.to_source(6), 10);
    assert_eq!(leaf.to_source(5), 7);
    // The tab after "z" (visible column 8) expands to the next stop.
    assert_eq!(leaf.to_display(12, false), 8);
    assert_eq!(leaf.to_display(13, false), 12);
    assert_eq!(leaf.to_source(9), 12);
    assert_eq!(leaf.to_source(11), 13);
    assert_eq!(leaf.to_source(leaf.text.len()), doc.len());
    let empty = LeafText::build("", 0..0, &[], &[], true);
    assert_eq!((empty.text.as_str(), empty.to_source(0)), ("", 0));
}
