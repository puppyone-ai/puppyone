use super::*;
use core::prelude::v1::test;

fn sample_splice(old_lines: Range<usize>, new_lines: Range<usize>) -> SyntaxSplice {
    let line_delta = (new_lines.end as isize - new_lines.start as isize)
        - (old_lines.end as isize - old_lines.start as isize);
    SyntaxSplice {
        old_bytes: 0..0,
        new_bytes: 0..0,
        old_lines,
        new_lines,
        byte_delta: 0,
        line_delta,
        old_had_delimiters: false,
    }
}

#[test]
fn incremental_window_aligns_multi_line_blocks_and_handles_line_deltas() {
    // Blocks: line 0, lines 1..4 (multi-line widget), line 4, line 5..8 (widget), line 8
    let blocks = [0..1, 1..4, 4..5, 5..8, 8..9];
    // Edit line 4 (+2 lines inserted): +/-1 context touches widget 1..4 and widget 5..8!
    let splice = sample_splice(4..5, 4..7);
    let win = incremental_window(blocks.len(), |i| blocks[i].clone(), &splice, 11).unwrap();
    assert_eq!(win.old_blocks, 1..4);
    assert_eq!(win.old_lines, 1..8);
    assert_eq!(win.new_lines, 1..10);
    assert_eq!(win.line_delta, 2);

    assert_eq!(changed_range(&(2..5), &(4..9)), 2..9);
    assert!(incremental_window(0, |_| 0..0, &splice, 11).is_none());
}

#[test]
fn reveal_line_spans_expands_to_enclosing_blocks_and_merges_overlaps() {
    let doc = Buffer::new("l0\nl1\nl2\nl3\nl4\nl5\n");
    // Multi-line block spans lines 1..4; single lines for 0, 4, 5, 6.
    let blocks = [0..1, 1..4, 4..5, 5..6, 6..7];
    let mut preview = PreviewState::default();
    preview.reveal = Some(doc.line_range(2));
    preview.reveal_line = Some(3);
    let spans = reveal_line_spans(&doc, &preview, blocks.len(), |i| blocks[i].clone());
    assert_eq!(spans, vec![1..4]);

    let req = reveal_required_byte(&doc, &preview, blocks.len(), |i| blocks[i].clone());
    assert_eq!(req, Some(doc.line_range(5).start));
}

#[test]
fn required_byte_guards_deferred_tail_boundary() {
    let doc = Buffer::new("a\nb\nc\nd\ne\nf\n");
    let blocks = [0..1, 1..2, 2..3, 3..4, 4..5, 5..6, 6..7];
    let splice = sample_splice(1..2, 1..2);
    let req = incremental_required_byte(&doc, blocks.len(), |i| blocks[i].clone(), &splice);
    // old_end=2 -> raw_old_end=3 -> aligned_new_end=3 -> guard_line=4
    assert_eq!(req, Some(doc.line_range(4).start));
}
