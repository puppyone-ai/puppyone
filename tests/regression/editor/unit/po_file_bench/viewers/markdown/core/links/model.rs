use super::*;
use crate::file_bench::viewers::markdown::core::links::find_wiki_links;

#[test]
fn links_follow_the_product_scanner() {
    let t =
        find_links("a [link](https://example.com) and ![img](x) [x](<a b> \"t\") [](no) \\[n](o)");
    assert_eq!(t.len(), 2);
    assert_eq!(
        (t[0].range.clone(), t[0].label.clone(), t[0].href.as_str()),
        (2..29, 3..7, "https://example.com")
    );
    assert_eq!(t[1].href, "a b");
    let w = find_wiki_links("see [[Note#H|alias]] and [[Other]]");
    assert_eq!(w.len(), 2);
    assert_eq!(
        (
            w[0].target.as_str(),
            &"see [[Note#H|alias]] and [[Other]]"[w[0].visible.clone()]
        ),
        ("Note#H", "alias")
    );
}

/// `keeps markdown link titles out of the href`.
#[test]
fn a_link_title_stays_out_of_the_href() {
    let source = "[label](note.md \"Title\")";
    let t = find_links(source);
    assert_eq!(
        (
            t[0].range.clone(),
            &source[t[0].label.clone()],
            t[0].href.as_str()
        ),
        (0..24, "label", "note.md")
    );
}

/// `findStandardMarkdownImageTokens`: destinations keep their spaces,
/// titles come apart, Obsidian embeds and escaped or code-like openers
/// are not standard images.
#[test]
fn standard_images_keep_spaced_destinations_and_their_titles() {
    let source = "![Context Base](asserts/Screenshot 2026-07-15 at 10.07.43 PM.png) \\![no](x.png) ![[e.png]] ![t](<a b.png> \"T\") ![p](y.png 'P')";
    let t = find_images(source);
    let found: Vec<_> = t
        .iter()
        .map(|t| (&source[t.alt.clone()], t.href.as_str(), t.title.as_deref()))
        .collect();
    assert_eq!(
        found,
        [
            (
                "Context Base",
                "asserts/Screenshot 2026-07-15 at 10.07.43 PM.png",
                None
            ),
            ("t", "a b.png", Some("T")),
            ("p", "y.png", Some("P")),
        ]
    );
    assert_eq!(t[0].range, 0..65);
}

/// `markdownTokenComplexity.test.ts`: `skips an already-inspected
/// malformed link line instead of rescanning each opener`; `keeps image
/// and wiki scans bounded across malformed physical lines`.
#[test]
fn a_malformed_line_neither_stalls_nor_hides_the_next_lines_token() {
    let start = std::time::Instant::now();
    let links = find_links(&format!("{}\n[valid](note.md)", "[".repeat(100_000)));
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].href, "note.md");
    let images = find_images(&format!("{}\n![valid](image.png)", "![".repeat(50_000)));
    assert_eq!(
        images.iter().map(|i| i.href.as_str()).collect::<Vec<_>>(),
        ["image.png"]
    );
    let wiki = find_wiki_links(&format!("{}\n[[Valid note]]", "[[".repeat(50_000)));
    assert_eq!(
        wiki.iter().map(|w| w.target.as_str()).collect::<Vec<_>>(),
        ["Valid note"]
    );
    assert!(start.elapsed() < std::time::Duration::from_secs(2));
}
