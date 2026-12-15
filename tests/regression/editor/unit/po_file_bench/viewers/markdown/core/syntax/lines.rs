use super::*;

#[test]
fn line_shapes_match_the_product_expressions() {
    assert_eq!(heading_marker("## Lists"), Some((2, 3)));
    assert_eq!(heading_marker("##"), Some((2, 2)));
    assert_eq!(heading_marker("#x"), None);
    assert_eq!(heading_marker("####### x"), None);
    assert_eq!(blockquote_marker("> quote"), Some(2));
    assert_eq!(blockquote_marker("  >> q"), Some(5));
    assert!(
        is_rule_line("---")
            && is_rule_line(" * * *".replace(' ', "").as_str())
            && !is_rule_line("--")
    );
    assert_eq!(strikes("a ~~b c~~ d ~~ e~~ ~~f~~"), vec![(2, 7), (19, 22)]);
    assert_eq!(strikes("~~x~~"), vec![(0, 3)]);
}

#[test]
fn fences_follow_the_line_scanner() {
    let doc = Buffer::new("a\n```rust\nfn x() {}\n```\nb\n~~~\nopen");
    let f = fences(&doc);
    assert_eq!(f.len(), 2);
    assert_eq!(
        (f[0].lines.clone(), f[0].closed, f[0].language.as_str()),
        (1..4, true, "rust")
    );
    assert_eq!((f[1].lines.clone(), f[1].closed), (5..7, false));
    assert_eq!(f[0].code_lines(), 2..3);
}
