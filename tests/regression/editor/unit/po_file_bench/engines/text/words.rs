use super::*;
#[test]
fn groups_follow_codemirror_classes() {
    let t = "hello, wide world";
    assert_eq!(next_group(t, 0), 5);
    assert_eq!(next_group(t, 5), 6);
    assert_eq!(next_group(t, 6), 11);
    assert_eq!(previous_group(t, 11), 7);
    assert_eq!(previous_group(t, 7), 5);
    assert_eq!(group_at(t, 8), 7..11);
    assert_eq!(next_grapheme("e\u{301}x", 0), 3);
    assert_eq!(previous_grapheme("中文", 6), 3);
}

#[test]
fn stale_or_mid_codepoint_offsets_clamp_safely() {
    let t = "中文 word";
    assert_eq!(group_at(t, 1), 0..6);
    assert_eq!(group_at(t, 2), 0..6);
    assert_eq!(group_at(t, 999), 7..11);
    assert_eq!(group_at("", 42), 0..0);
    assert_eq!(next_grapheme(t, 999), t.len());
    assert_eq!(previous_grapheme(t, 2), 0);
}

#[test]
fn rope_windowed_word_and_grapheme_motion_matches_str_across_chunk_seams() {
    let text = "alpha_beta 中文测试 👨‍👩‍👧‍👦 comma, space   ".repeat(60); // > 3 KB multi-leaf
    let doc = Buffer::new(text.clone());
    assert!(!doc.has_materialized_flat());

    for offset in (0..=text.len() + 8).step_by(17) {
        assert_eq!(next_grapheme_in(&doc, offset), next_grapheme(&text, offset));
        assert_eq!(
            previous_grapheme_in(&doc, offset),
            previous_grapheme(&text, offset)
        );
        assert_eq!(next_group_in(&doc, offset), next_group(&text, offset));
        assert_eq!(
            previous_group_in(&doc, offset),
            previous_group(&text, offset)
        );
        assert_eq!(group_at_in(&doc, offset), group_at(&text, offset));
    }
    assert!(!doc.has_materialized_flat());
}
