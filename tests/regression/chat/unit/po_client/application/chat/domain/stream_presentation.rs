use super::*;
use core::prelude::v1::test;

/// What `gate` shows of `text` after one more frame at `now_ms`.
fn frame<'a>(gate: &mut ParagraphGate, text: &'a str, now_ms: u64) -> &'a str {
    &text[..gate.advance(text, now_ms)]
}

#[test]
fn every_stream_prefix_keeps_codepoints_and_source_bytes_intact() {
    for source in [
        "👩‍💻 e\u{301}。\n\n中文 **链接 [a](src/文件.md) **\n",
        "```未知\nlet s = \"~~~\";\n```\n\n尾部\n",
        "|a|b|\n|---|---|\n|中|`a\\|b`|\n\nend\n",
        "> 1. 单\n> 2. 双\n\n~~~ts\n未完成🌍",
        "# Title\r\n\r\n- [x] 完成\r\n- [ ] 👋🏽\r\n",
    ] {
        let mut gate = ParagraphGate::default();
        let mut visible = 0;
        for (offset, ch) in source.char_indices() {
            let text = &source[..offset + ch.len_utf8()];
            let now = offset as u64 * 17;
            let shown = gate.advance(text, now);
            assert!(shown >= visible && text.is_char_boundary(shown), "{text:?}");
            visible = shown;
            let (stable, tail) = split_streaming_blocks(text);
            assert_eq!(format!("{stable}{tail}"), text);
            let _ = heal_streaming_markdown_tail(tail);
        }
    }
}

#[test]
fn a_large_burst_drains_without_skipping_a_line_or_leaving_a_timer() {
    let text = "聊天流 🌱\n".repeat(10_000);
    let mut gate = ParagraphGate::default();
    gate.observe(&text, 10);
    assert_eq!(frame(&mut gate, &text, 10_000), text);
    assert!(!gate.is_pending(&text));
}

#[test]
fn reveal_spans_after_a_stream_rewrite_are_always_valid_utf8_ranges() {
    let mut track = BlockRevealTrack::default();
    for (index, text) in ["abc", "abc💡", "a中", "a中文", "", "🎵🎶", "🎷", "终"]
        .iter()
        .enumerate()
    {
        let now = index as u64 * 31;
        track.sync(text, now);
        for (range, alpha) in track.active_alpha_segments(text.len(), now) {
            assert!(text.get(range.clone()).is_some(), "{text:?}: {range:?}");
            assert!((0.0..=1.0).contains(&alpha));
        }
    }
    track.prune(1_000);
    assert!(!track.has_active(1_000));
}

#[test]
fn a_paragraph_shows_only_once_it_is_finished() {
    let mut gate = ParagraphGate::default();
    assert_eq!(frame(&mut gate, "第一段还没写完", 0), "");
    let text = "第一段写完了。\n第二段";
    assert_eq!(frame(&mut gate, text, 16), "第一段写完了。\n");
    assert_eq!(frame(&mut gate, text, 32), "第一段写完了。\n");
    assert!(
        gate.is_pending(text),
        "the unfinished second paragraph still waits"
    );
}

#[test]
fn finished_lines_go_out_one_per_frame_and_a_backlog_drains_at_once() {
    let mut gate = ParagraphGate::default();
    let list = "- 一\n- 二\n- 三\n";
    assert_eq!(frame(&mut gate, list, 0), "- 一\n");
    assert_eq!(frame(&mut gate, list, 16), "- 一\n- 二\n");
    assert_eq!(frame(&mut gate, list, 32), list);
    assert!(!gate.is_pending(list));

    let mut gate = ParagraphGate::default();
    let many: String = (0..10).map(|n| format!("第 {n} 行。\n")).collect();
    assert_eq!(
        frame(&mut gate, &many, 0),
        many,
        "eight or more queued lines drain together"
    );
}

#[test]
fn blank_lines_ride_along_and_fences_and_tables_wait_for_their_next_line() {
    let mut gate = ParagraphGate::default();
    let text = "一段。\n\n两段。\n";
    assert_eq!(frame(&mut gate, text, 0), "一段。\n\n");
    assert_eq!(frame(&mut gate, text, 16), text);

    let mut gate = ParagraphGate::default();
    assert_eq!(
        frame(&mut gate, "```rust\n", 0),
        "",
        "an empty code box never shows"
    );
    let code = "```rust\nlet a = 1;\nlet b";
    assert_eq!(frame(&mut gate, code, 16), "```rust\nlet a = 1;\n");

    let mut gate = ParagraphGate::default();
    assert_eq!(
        frame(&mut gate, "| A | B |\n", 0),
        "",
        "a header row waits for its delimiter"
    );
    let table = "| A | B |\n| - | - |\n";
    assert_eq!(frame(&mut gate, table, 16), table);
}

#[test]
fn a_long_paragraph_shows_its_finished_sentences_after_a_while() {
    let mut gate = ParagraphGate::default();
    let text = "第一句。第二句。第三句还没";
    assert_eq!(frame(&mut gate, text, 0), "");
    assert_eq!(frame(&mut gate, text, LONG_PARAGRAPH_MS - 1), "");
    assert_eq!(
        frame(&mut gate, text, LONG_PARAGRAPH_MS),
        "第一句。第二句。"
    );
    let more = "第一句。第二句。第三句写完。第四";
    assert_eq!(
        frame(&mut gate, more, LONG_PARAGRAPH_MS + 16),
        "第一句。第二句。第三句写完。",
        "once a paragraph runs long its sentences follow as they finish"
    );
    let done = "第一句。第二句。第三句写完。第四句。\n下一段";
    assert_eq!(
        frame(&mut gate, done, LONG_PARAGRAPH_MS + 32),
        "第一句。第二句。第三句写完。第四句。\n"
    );
    assert_eq!(
        frame(&mut gate, done, LONG_PARAGRAPH_MS + 48),
        "第一句。第二句。第三句写完。第四句。\n",
        "the next paragraph waits afresh"
    );
}

#[test]
fn a_gate_over_a_stream_under_way_shows_its_finished_paragraphs_at_once() {
    let text = "一。\n二。\n三";
    let gate = ParagraphGate::primed(text, 0);
    assert_eq!(&text[..gate.shown()], "一。\n二。\n");
    assert!(gate.fits(text));
    assert!(
        !gate.fits("一"),
        "a rewritten, shorter stream needs a fresh gate"
    );
}

#[test]
fn split_streaming_blocks_freezes_completed_blocks_and_preserves_tables_and_lists() {
    assert_eq!(
        split_streaming_blocks("Para 1\n\n**typing"),
        ("Para 1\n\n", "**typing")
    );
    assert_eq!(
        split_streaming_blocks("Intro\n\n```rust\nfn main() {}\n```\nNext"),
        ("Intro\n\n```rust\nfn main() {}\n```\n", "Next")
    );
    // Active GFM table stays whole in tail so header + rows parse together.
    assert_eq!(
        split_streaming_blocks("Intro\n\n| A | B |\n| - | - |\n| 1 | 2"),
        ("Intro\n\n", "| A | B |\n| - | - |\n| 1 | 2")
    );
    // Completed GFM table promotes to stable after blank line.
    assert_eq!(
        split_streaming_blocks("Intro\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\nAfter"),
        ("Intro\n\n| A | B |\n| - | - |\n| 1 | 2 |\n\n", "After")
    );
    // Loose list stays together instead of splitting into two separate lists.
    assert_eq!(
        split_streaming_blocks("- one\n\n- two"),
        ("", "- one\n\n- two")
    );
    // Finished list promotes once an unrelated paragraph starts after blank line.
    assert_eq!(
        split_streaming_blocks("- one\n- two\n\nParagraph"),
        ("- one\n- two\n\n", "Paragraph")
    );
    // Footnotes stay whole so cross-block numbering remains exact.
    assert_eq!(
        split_streaming_blocks("Note[^1]\n\n[^1]: Detail"),
        ("", "Note[^1]\n\n[^1]: Detail")
    );
}

#[test]
fn heal_streaming_markdown_tail_closes_inline_syntax_without_false_positives() {
    assert_eq!(
        heal_streaming_markdown_tail("这是 **正在加粗的文"),
        (Cow::Borrowed("这是 **正在加粗的文**"), false)
    );
    // Dangling opener without text yet is trimmed cleanly so raw `**` never flashes.
    assert_eq!(
        heal_streaming_markdown_tail("Hello **"),
        (Cow::Borrowed("Hello "), false)
    );
    // Nested strong + inline code closes in LIFO order.
    assert_eq!(
        heal_streaming_markdown_tail("**bold and `code"),
        (Cow::Borrowed("**bold and `code`**"), false)
    );
    // Incomplete link hides bare URL while preserving visible label text.
    assert_eq!(
        heal_streaming_markdown_tail("参考 [架构文档](https://example.com/very/long"),
        (Cow::Borrowed("参考 架构文档"), false)
    );
    // Closed link stays untouched.
    assert_eq!(
        heal_streaming_markdown_tail("参考 [架构文档](https://example.com/doc)"),
        (
            Cow::Borrowed("参考 [架构文档](https://example.com/doc)"),
            false
        )
    );
    // Math/snake_case/brackets/list bullets are never mangled.
    for safe in [
        "3 * 4 = 12",
        "foo__bar_baz",
        "arr[0] + map[key]",
        "- item one",
        "* item two",
    ] {
        assert_eq!(
            heal_streaming_markdown_tail(safe),
            (Cow::Borrowed(safe), false)
        );
    }
    // Open code fences strip partial closing fence and skip inline healing.
    assert_eq!(
        heal_streaming_markdown_tail("```rust\nlet x = **ptr;\n``"),
        (Cow::Borrowed("```rust\nlet x = **ptr;"), true)
    );
}

#[test]
fn block_reveal_track_tracks_new_bytes_eases_and_expires() {
    let mut track = BlockRevealTrack::default();
    track.sync("Hello ", 100);
    let segs0 = track.active_alpha_segments(6, 100);
    assert_eq!(segs0.len(), 1);
    assert_eq!(segs0[0].0, 0..6);
    assert!((segs0[0].1 - STREAM_REVEAL_MIN_ALPHA).abs() < 0.01);

    // Within coalesce window (<= 24ms), merges into the same wave.
    track.sync("Hello world ", 116);
    let segs1 = track.active_alpha_segments(12, 116);
    assert_eq!(segs1.len(), 1);
    assert_eq!(segs1[0].0, 0..12);

    // After coalesce window, starts a second fresher wave.
    track.sync("Hello world today", 180);
    let segs2 = track.active_alpha_segments(17, 180);
    assert_eq!(segs2.len(), 2);
    assert_eq!(segs2[0].0, 0..12);
    assert_eq!(segs2[1].0, 12..17);
    assert!(segs2[0].1 > segs2[1].1);

    // Once 220ms pass from the last span, everything settles cleanly.
    assert!(track.has_active(399));
    track.prune(400);
    assert!(!track.has_active(400));
    assert!(track.active_alpha_segments(17, 400).is_empty());
}

#[test]
fn paragraph_unfold_glides_monotonically_without_overshoot_and_respects_resize_and_primed() {
    // 1. Fresh streaming answer: locks old height on release, unfolds smoothly,
    //    caps burst speed, and settles cleanly with veil fading to zero.
    let mut unfold = ParagraphUnfold::new(false);
    unfold.observe_content(600.0, 48);
    assert_eq!(
        unfold.visible_height(),
        Some(0.0),
        "first paragraph must not flash full height before unfolding"
    );
    unfold.record_measured(90.0);
    assert!(unfold.is_animating());
    assert!((unfold.veil_opacity() - 1.0).abs() < 0.01);

    let mut heights = vec![0.0f32];
    for _ in 0..32 {
        if !unfold.advance(16, true) {
            break;
        }
        heights.push(unfold.visible_height().unwrap_or(90.0));
    }
    assert!(
        !unfold.is_animating(),
        "must settle within ~500ms: {heights:?}"
    );
    assert_eq!(unfold.visible_height(), None);
    assert_eq!(unfold.veil_opacity(), 0.0);
    assert!(
        heights.len() >= 10,
        "must spread smoothly across frames: {heights:?}"
    );
    for w in heights.windows(2) {
        assert!(
            w[1] >= w[0] && w[1] <= 90.0,
            "monotonic no-overshoot: {heights:?}"
        );
        assert!(w[1] - w[0] < 18.0, "gentle per-frame step: {heights:?}");
    }

    // 2. Burst growth (+360px): velocity cap prevents single-frame slam.
    unfold.observe_content(600.0, 320);
    assert_eq!(
        unfold.visible_height(),
        Some(90.0),
        "second paragraph locks at previous settled height before measurement"
    );
    unfold.record_measured(450.0);
    let mut prev = 90.0;
    let mut max_step = 0.0f32;
    for _ in 0..6 {
        unfold.advance(16, true);
        let cur = unfold.visible_height().unwrap_or(450.0);
        max_step = max_step.max(cur - prev);
        prev = cur;
    }
    assert!(
        max_step < 32.0,
        "burst must glide instead of slamming 360px (max_step={max_step:.1}px)"
    );

    // 3. Viewport resize snaps immediately to normal flow without clipping.
    unfold.observe_content(420.0, 320);
    assert_eq!(unfold.visible_height(), None);
    unfold.record_measured(520.0);
    assert!(!unfold.is_animating());

    // 4. Primed mid-stream transcript shows existing paragraphs immediately,
    //    then smoothly unfolds only newly arriving paragraphs.
    let mut primed = ParagraphUnfold::new(true);
    primed.observe_content(600.0, 200);
    assert_eq!(primed.visible_height(), None);
    primed.record_measured(240.0);
    assert!(!primed.is_animating());

    primed.observe_content(600.0, 310);
    assert_eq!(primed.visible_height(), Some(240.0));
    primed.record_measured(340.0);
    assert!(primed.is_animating());

    // 5. Completed answer finishes cleanly within UNFOLD_MAX_SETTLE_MS.
    for _ in 0..24 {
        primed.advance(16, false);
    }
    assert!(!primed.is_animating());
    assert_eq!(primed.visible_height(), None);
}
