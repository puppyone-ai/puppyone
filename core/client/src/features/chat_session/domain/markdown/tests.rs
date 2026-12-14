//! The answer's Markdown without any drawing: GFM blocks, bare addresses,
//! footnotes and the file / web chips links and inline code become.
use super::ast::*;
use super::autolink::autolink;
use super::parse::parse;
use super::reference::*;

#[test]
fn chinese_math_keeps_the_tex_and_the_two_kinds_of_delimiter() {
    let text = "$$F(n)=F(n-1)+F(n-2)$$\n\n其中 $F(0)=0$，$F(1)=1$。";
    let blocks = parse(text);
    let Block::Paragraph { inlines, .. } = &blocks[0] else {
        panic!()
    };
    assert!(
        matches!(inlines.as_slice(), [Inline::Math { raw, display: true }] if raw == "$$F(n)=F(n-1)+F(n-2)$$")
    );
    let Block::Paragraph { inlines, .. } = &blocks[1] else {
        panic!()
    };
    assert_eq!(
        inlines
            .iter()
            .filter(|i| matches!(i, Inline::Math { display: false, .. }))
            .count(),
        2
    );
    assert_eq!(plain_blocks(&blocks), text.replace("\n\n", "\n"));
}

#[test]
fn math_is_opaque_to_markdown_including_tight_lists_and_multiline_tex() {
    let formula = r"$x_i^2 + \frac{a*b}{c*d}$";
    let blocks = parse(&format!("- {formula}\n- **$y$**"));
    let Block::List { items, .. } = &blocks[0] else {
        panic!()
    };
    let Block::Paragraph { inlines, .. } = &items[0].blocks[0] else {
        panic!()
    };
    assert!(matches!(inlines.as_slice(), [Inline::Math { raw, display: false }] if raw == formula));
    let display = "$$\n\\begin{aligned}\nx &= 1 \\\\\ny &= 2\n\\end{aligned}\n$$";
    let blocks = parse(display);
    let Block::Paragraph { inlines, .. } = &blocks[0] else {
        panic!()
    };
    assert!(matches!(inlines.as_slice(), [Inline::Math { raw, display: true }] if raw == display));
}

#[test]
fn tex_brackets_keep_their_source_without_reinterpreting_code_or_literal_backslashes() {
    let text = r"令 \(x_i^2 + \alpha\) 和 $y$ 满足：
\[
\frac{a}{b} = 2
\]";
    let blocks = parse(text);
    let Block::Paragraph { inlines, .. } = &blocks[0] else {
        panic!()
    };
    let formulas: Vec<_> = inlines
        .iter()
        .filter_map(|inline| match inline {
            Inline::Math { raw, display } => Some((raw.as_str(), *display)),
            _ => None,
        })
        .collect();
    assert_eq!(
        formulas,
        [
            (r"\(x_i^2 + \alpha\)", false),
            ("$y$", false),
            ("\\[\n\\frac{a}{b} = 2\n\\]", true)
        ]
    );
    assert_eq!(plain_blocks(&blocks), text);
    for literal in [r"`\(x\)`", r"\\(x\\)", r"\(unclosed", r"\(x `code` \)"] {
        let blocks = parse(literal);
        let Block::Paragraph { inlines, .. } = &blocks[0] else {
            panic!()
        };
        assert!(
            !inlines.iter().any(|s| matches!(s, Inline::Math { .. })),
            "{literal}"
        );
    }
    assert!(
        matches!(parse("```txt\n\\[x\\]\n```").as_slice(), [Block::Code { text, .. }] if text == r"\[x\]")
    );
}

#[test]
fn price_ranges_code_escaped_dollars_and_partial_streams_are_not_math() {
    for text in [
        "$5-$10",
        "$5 and $10",
        "$5，$10",
        r"\$x\$",
        "`$x$`",
        "$$x$",
        "$$x",
        "$x",
    ] {
        let blocks = parse(text);
        let Block::Paragraph { inlines, .. } = &blocks[0] else {
            panic!()
        };
        assert!(
            !inlines.iter().any(|i| matches!(i, Inline::Math { .. })),
            "{text}"
        );
        assert_eq!(plain(inlines), text.replace(['\\', '`'], ""));
    }
    assert!(
        matches!(parse("```rust\n$x$\n```").as_slice(), [Block::Code { text, .. }] if text == "$x$")
    );
}

/// `supports task lists, nested lists, strikethrough, autolinks, rules,
/// and footnotes`: a bare URL is a link to its normalized address, and
/// a referenced footnote is numbered where it is used and listed after
/// the answer.
#[test]
fn bare_urls_link_and_footnotes_follow_the_answer() {
    let blocks = parse(
        "- [x] Done\n- [ ] Next\n  - Nested\n\n~~obsolete~~\n\nhttps://example.com\n\n---\n\nNote[^1]\n\n[^1]: Detail",
    );
    let Block::List { items, .. } = &blocks[0] else {
        panic!("list")
    };
    assert_eq!(
        items.iter().map(|i| i.task).collect::<Vec<_>>(),
        [Some(true), Some(false)]
    );
    assert!(
        items[1]
            .blocks
            .iter()
            .any(|b| matches!(b, Block::List { depth: 2, .. }))
    );
    let Block::Paragraph { inlines, .. } = &blocks[1] else {
        panic!("strike")
    };
    assert!(matches!(&inlines[0], Inline::Strike(_)));
    let Block::Paragraph { inlines, .. } = &blocks[2] else {
        panic!("autolink")
    };
    let [Inline::Link(href, text)] = &inlines[..] else {
        panic!("{inlines:?}")
    };
    assert_eq!(plain(text), "https://example.com");
    assert_eq!(safe_href(href).as_deref(), Some("https://example.com/"));
    assert_eq!(blocks[3], Block::Rule);
    let Block::Paragraph { inlines, .. } = &blocks[4] else {
        panic!("reference")
    };
    assert_eq!(
        inlines,
        &[Inline::Text("Note".into()), Inline::FootnoteRef("1".into())]
    );
    let Block::Footnotes(notes) = blocks.last().unwrap() else {
        panic!("footnotes")
    };
    assert_eq!(notes.len(), 1);
    assert!(format!("{:?}", notes[0]).contains("Detail"));
    assert_eq!(blocks.len(), 6, "the definition left the flow");
    // An unreferenced definition is not listed.
    assert!(
        !parse("Text\n\n[^x]: Orphan")
            .iter()
            .any(|b| matches!(b, Block::Footnotes(_)))
    );
}

/// GFM's autolink literals, without a sentence's trailing punctuation.
#[test]
fn autolink_literals_end_where_the_address_does() {
    let links = |text: &str| -> Vec<(String, String)> {
        autolink(text)
            .into_iter()
            .filter_map(|i| match i {
                Inline::Link(href, text) => Some((href, plain(&text))),
                _ => None,
            })
            .collect()
    };
    let pair = |href: &str, text: &str| (href.to_owned(), text.to_owned());
    assert_eq!(
        links("Visit www.example.com."),
        [pair("http://www.example.com", "www.example.com")]
    );
    assert_eq!(
        links("(see https://a.example/x?y=1)!"),
        [pair("https://a.example/x?y=1", "https://a.example/x?y=1")]
    );
    assert_eq!(
        links("Wiki https://en.wikipedia.org/wiki/Rust_(language) ok"),
        [pair(
            "https://en.wikipedia.org/wiki/Rust_(language)",
            "https://en.wikipedia.org/wiki/Rust_(language)"
        )]
    );
    assert_eq!(
        links("mail me@example.com, please"),
        [pair("mailto:me@example.com", "me@example.com")]
    );
    assert!(links("https://localhost and xhttps://a.example").is_empty());
    assert_eq!(
        plain(&autolink("go to https://a.example.")),
        "go to https://a.example."
    );
}

#[test]
fn reference_classifier_converts_file_links_code_paths_and_urls_without_false_positives() {
    // Explicit Markdown file link preserves authored human label & full path tooltip.
    let svg = classify_link(
        "/Users/supersayajin/Documents/Codex/outputs/Blackstar-mark.svg",
        "完整 SVG",
    )
    .expect("svg file link");
    assert_eq!(svg.label, "完整 SVG");
    assert_eq!(
        svg.tooltip,
        "/Users/supersayajin/Documents/Codex/outputs/Blackstar-mark.svg"
    );
    assert_eq!(
        svg.target,
        Target::File {
            path: "/Users/supersayajin/Documents/Codex/outputs/Blackstar-mark.svg".into(),
            line: None,
            kind: FileChipKind::Image,
        }
    );

    // Raw file:// URL link with line range shortens to basename:range and decodes path.
    let rust = classify_link(
        "file:///Users/demo/project/src/agent_markdown/table.rs#L10-L25",
        "file:///Users/demo/project/src/agent_markdown/table.rs#L10-L25",
    )
    .expect("file:// rust link");
    assert_eq!(rust.label, "table.rs:L10-25");
    assert_eq!(
        rust.tooltip,
        "/Users/demo/project/src/agent_markdown/table.rs:L10-25"
    );
    assert_eq!(
        strip_file_line_anchor("file:///Users/demo/project/src/agent_markdown/table.rs#L10-L25"),
        "/Users/demo/project/src/agent_markdown/table.rs"
    );

    // Inline code path upgrades cleanly while ordinary code identifiers stay plain.
    let code_path =
        classify_inline_code_path("src/features/desktop_agent/ui/agent_markdown/table.rs:230")
            .expect("inline code path");
    assert_eq!(code_path.label, "table.rs:230");
    assert_eq!(
        code_path.target,
        Target::File {
            path: "src/features/desktop_agent/ui/agent_markdown/table.rs".into(),
            line: Some("230".into()),
            kind: FileChipKind::Code,
        }
    );
    assert!(classify_inline_code_path("pad").is_none());
    assert!(classify_inline_code_path("AgentTheme").is_none());
    assert!(classify_inline_code_path("cargo test -p po-app").is_none());
    assert!(classify_inline_code_path("/api/v1").is_none());
    assert!(classify_inline_code_path("13/12").is_none());
    assert!(classify_inline_code_path("std::path::Path").is_none());

    // Web URLs normalize cleanly; unsafe schemes stay rejected.
    let web = classify_link("http://localhost:3000/dashboard/", "").expect("localhost url");
    assert_eq!(web.label, "localhost:3000/dashboard");
    assert!(matches!(web.target, Target::Web { .. }));
    assert!(classify_link("javascript:alert(1)", "bad").is_none());
}
