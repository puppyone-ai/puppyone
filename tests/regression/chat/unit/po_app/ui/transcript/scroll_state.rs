use super::should_show_jump_to_latest;
use core::prelude::v1::test;

#[test]
fn hides_on_short_conversations_and_tiny_nudges_and_shows_when_scrolled_away() {
    // Short conversation (`max_y <= 1`): NEVER shows even if detached.
    assert!(!should_show_jump_to_latest(0., 0., 0, false, true));
    assert!(!should_show_jump_to_latest(-10., 0.5, 3, false, true));
    // Following tail: NEVER shows.
    assert!(!should_show_jump_to_latest(-400., 600., 0, true, true));
    // Tiny upward nudge (< 96px) with zero unread: stays hidden.
    assert!(!should_show_jump_to_latest(-560., 600., 0, false, true));
    assert!(!should_show_jump_to_latest(-520., 600., 0, false, true));
    // Genuinely scrolled up (>= 96px): appears cleanly.
    assert!(should_show_jump_to_latest(-500., 600., 0, false, true));
    assert!(should_show_jump_to_latest(0., 600., 0, false, true));
    // Unread message off-screen below (>= 24px away): appears promptly.
    assert!(should_show_jump_to_latest(-570., 600., 1, false, true));
    // Back at bottom: hides immediately.
    assert!(!should_show_jump_to_latest(-600., 600., 1, false, true));
}
