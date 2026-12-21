use super::*;

#[test]
fn parses_tables_nested_lists_code_quotes_links_and_file_refs() {
    let md = "\
# Release Notes

See **bold**, *italic*, ~~old~~, `cargo test`, `src/app/mod.rs:42`, and [PuppyOne](https://puppyone.ai).

> Quoted note with [safe](https://example.com) and [bad](javascript:alert(1)).

- [x] Top item
  - Nested bullet
    1. Numbered grandchild

| Crate | Layer | Align |
| :--- | :---: | ---: |
| `po-client` | Core | 100% |

```rust
fn main() {}
```

---
";
    let blocks = parse_markdown(md.into());
    assert!(matches!(blocks[0], MdBlockInfo::Heading { level: 1, .. }));

    let MdBlockInfo::Paragraph { spans, .. } = &blocks[1] else {
        panic!("expected paragraph, got {:?}", blocks[1]);
    };
    assert!(spans.iter().any(|s| s.bold && s.text == "bold"));
    assert!(spans.iter().any(|s| s.italic && s.text == "italic"));
    assert!(spans.iter().any(|s| s.strike && s.text == "old"));
    assert!(
        spans
            .iter()
            .any(|s| s.kind == MdSpanKind::Code && s.text == "cargo test")
    );
    assert!(spans.iter().any(|s| matches!(
        &s.kind,
        MdSpanKind::FileRef { path, line: Some(line), kind: MdFileKind::Code }
            if path == "src/app/mod.rs" && line == "42"
    )));
    assert!(spans.iter().any(|s| matches!(
        &s.kind,
        MdSpanKind::Link { url } if url == "https://puppyone.ai/"
    )));

    // Quote carries quote_depth == 1 and strips unsafe javascript: links.
    let quote = blocks
        .iter()
        .find(|b| matches!(b, MdBlockInfo::Paragraph { quote_depth: 1, .. }))
        .expect("blockquote");
    if let MdBlockInfo::Paragraph { spans, .. } = quote {
        assert!(
            spans
                .iter()
                .any(|s| matches!(&s.kind, MdSpanKind::Link { .. }))
        );
        assert!(spans.iter().all(
            |s| !matches!(&s.kind, MdSpanKind::Link { url } if url.starts_with("javascript:"))
        ));
    }

    // Nested list items carry depths 0, 1, 2.
    let list_items: Vec<_> = blocks
        .iter()
        .filter_map(|b| match b {
            MdBlockInfo::ListItem {
                ordered_index,
                depth,
                task,
                ..
            } => Some((*depth, *ordered_index, *task)),
            _ => None,
        })
        .collect();
    assert_eq!(
        list_items,
        vec![(0, None, Some(true)), (1, None, None), (2, Some(1), None)]
    );

    // GFM table carries alignment, headers, and cells with inline code.
    let table = blocks
        .iter()
        .find(|b| matches!(b, MdBlockInfo::Table { .. }))
        .expect("table");
    let MdBlockInfo::Table {
        align, head, rows, ..
    } = table
    else {
        unreachable!()
    };
    assert_eq!(align, &[MdAlign::Left, MdAlign::Center, MdAlign::Right]);
    assert_eq!(head.len(), 3);
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].cells[0].spans[0].kind, MdSpanKind::Code);

    // Code block & horizontal rule present.
    assert!(blocks.iter().any(|b| matches!(
        b,
        MdBlockInfo::Code { language, text, .. } if language == "rust" && text.contains("fn main()")
    )));
    assert!(blocks.iter().any(|b| matches!(b, MdBlockInfo::Rule { .. })));
}

#[test]
fn parse_markdown_handles_empty_images_breaks_mailto_and_footnotes() {
    assert!(parse_markdown(String::new()).is_empty());

    let md = "\
Line one  \nLine two\nLine three\n\n\
![Architecture diagram](https://example.com/arch.png) ![](https://example.com/fallback.png)\n\n\
Contact [Support](mailto:help@puppyone.ai)[^1]\n\n\
[^1]: First footnote line.\n";
    let blocks = parse_markdown(md.into());

    // First paragraph has HardBreak (`  \n`) and SoftBreak (`\n`).
    let MdBlockInfo::Paragraph { spans: p0, .. } = &blocks[0] else {
        panic!("expected paragraph 0, got {:?}", blocks[0]);
    };
    assert!(p0.iter().any(|s| s.kind == MdSpanKind::HardBreak));
    assert!(p0.iter().any(|s| s.kind == MdSpanKind::SoftBreak));

    // Images fall back to filename when alt is empty and render italic text.
    let MdBlockInfo::Paragraph { spans: p1, .. } = &blocks[1] else {
        panic!("expected paragraph 1, got {:?}", blocks[1]);
    };
    assert!(
        p1.iter()
            .any(|s| s.text == "Architecture diagram" && s.italic)
    );
    assert!(p1.iter().any(|s| s.text == "fallback.png" && s.italic));

    // Mailto link and footnote ref + footnote definition block.
    let MdBlockInfo::Paragraph { spans: p2, .. } = &blocks[2] else {
        panic!("expected paragraph 2, got {:?}", blocks[2]);
    };
    assert!(p2.iter().any(|s| matches!(
        &s.kind,
        MdSpanKind::Link { url } if url == "mailto:help@puppyone.ai"
    )));
    assert!(p2.iter().any(|s| s.kind == MdSpanKind::FootnoteRef));
    assert!(blocks.iter().any(|b| matches!(
        b,
        MdBlockInfo::Footnote { number: 1, spans }
            if spans.iter().any(|s| s.text.contains("First footnote line."))
    )));
}

#[test]
fn preserves_math_identity_and_delimiters_without_reclassifying_code_or_prices() {
    let blocks = parse_markdown(r"Use \(n\), $x$, \[\Delta x>0\], $$y$$, `$x$` and $5-$10.".into());
    let MdBlockInfo::Paragraph { spans, .. } = &blocks[0] else {
        panic!("expected paragraph");
    };
    let math: Vec<_> = spans
        .iter()
        .filter_map(|s| s.math_display.map(|display| (s.text.as_str(), display)))
        .collect();
    assert_eq!(
        math,
        [
            (r"\(n\)", false),
            ("$x$", false),
            (r"\[\Delta x>0\]", true),
            ("$$y$$", true),
        ]
    );
    assert!(
        spans
            .iter()
            .any(|s| s.kind == MdSpanKind::Code && s.text == "$x$")
    );
}
