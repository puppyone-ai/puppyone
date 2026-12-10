//! The answer's Markdown without any drawing: GFM blocks, bare addresses,
//! footnotes and the file / web chips links and inline code become.
use super::ast::*;
use super::autolink::autolink;
use super::parse::parse;
use super::reference::*;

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
