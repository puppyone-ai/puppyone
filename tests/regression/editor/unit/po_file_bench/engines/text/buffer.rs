use super::*;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1);
        self.0
    }
    fn range(&mut self, upper: usize) -> usize {
        if upper == 0 {
            0
        } else {
            (self.next() >> 16) as usize % upper
        }
    }
}

fn clamp_str(s: &str, offset: usize) -> usize {
    let mut o = offset.min(s.len());
    while !s.is_char_boundary(o) {
        o -= 1;
    }
    o
}

fn ref_byte_to_utf16(s: &str, offset: usize) -> usize {
    s[..clamp_str(s, offset)].encode_utf16().count()
}

fn ref_utf16_to_byte(s: &str, offset16: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in s.char_indices() {
        if units >= offset16 {
            return byte;
        }
        units += ch.len_utf16();
    }
    s.len()
}

#[test]
fn lines_and_edits_keep_the_index_consistent() {
    let mut b = Buffer::new("a\nbc\n\nd");
    assert_eq!(b.line_count(), 4);
    assert_eq!(b.line(1), "bc");
    assert_eq!(b.line(2), "");
    assert_eq!(b.line_index(2), 1);
    assert_eq!(b.line_index(4), 1);
    assert_eq!(b.line_index(5), 2);
    b.replace(2..4, "x\ny");
    assert_eq!(b.as_str(), "a\nx\ny\n\nd");
    assert_eq!(b.line_count(), 5);
    assert_eq!(b.line(2), "y");
    assert_eq!(b, Buffer::new("a\nx\ny\n\nd"));
    assert_eq!(Buffer::new("é").clamp(1), 0);

    // Trailing newline keeps a final empty line.
    let trailing = Buffer::new("first\nsecond\n");
    assert_eq!(trailing.line_count(), 3);
    assert_eq!(trailing.line_range(0), 0..5);
    assert_eq!(trailing.line_range(1), 6..12);
    assert_eq!(trailing.line_range(2), 13..13);
    assert_eq!(trailing.line(2), "");
    assert_eq!(trailing.line_index(12), 1);
    assert_eq!(trailing.line_index(13), 2);
}

#[test]
#[allow(clippy::reversed_empty_ranges)]
fn total_clamping_never_panics_on_bad_offsets_or_ranges() {
    let b = Buffer::new("a中文😀👨‍👩‍👧‍👦\nend");
    let len = b.len();

    for pos in 0..=(len + 20) {
        let c = b.clamp(pos);
        assert!(b.as_str().is_char_boundary(c));
        assert_eq!(b.byte_to_utf16(pos), ref_byte_to_utf16(b.as_str(), pos));
    }

    // Inverted, mid-codepoint, and out-of-bounds ranges all clamp cleanly (`start <= end`).
    assert_eq!(b.clamp_range(10..2), b.clamp(10)..b.clamp(10));
    assert_eq!(b.slice(999..1005), "");
    assert_eq!(b.slice(8..2), "");
    let _ = b.slice(2..9);
    let _ = b.slice_cow(3..11);
    assert_eq!(b.line_range(999), len..len);
    assert_eq!(b.line(999), "");

    // `replace` with mid-codepoint or inverted range clamps safely.
    let mut copy = b.clone();
    copy.replace(9..2, "!");
    copy.rope().assert_invariants();
    copy.replace(999..2000, "?");
    copy.rope().assert_invariants();
    assert!(copy.as_str().ends_with('?'));

    // Snapshot isolation: `b` was untouched when `copy` mutated!
    assert_eq!(b.len(), len);
}

#[test]
fn large_multibyte_rope_splits_merges_and_preserves_o1_snapshots() {
    let pattern = "Line αβγ — 中文测试 — 😀🎉👨‍👩‍👧‍👦 — 0123456789abcdef\n";
    let initial = pattern.repeat(2400); // > 160 KB across ~200+ leaves & height >= 2
    assert!(initial.len() > 150_000);

    let mut buf = Buffer::new(initial.clone());
    buf.rope().assert_invariants();
    assert!(!buf.has_materialized_flat());
    assert_eq!(buf.len(), initial.len());
    assert_eq!(buf.len_utf16(), initial.encode_utf16().count());

    // `O(1)` snapshot shares the exact Arc root and stays isolated across edits.
    let snap = buf.clone();
    assert!(buf.rope().ptr_eq(snap.rope()));

    let mut reference = initial;
    let mut rng = Rng(0x5EED_CAFE_1234_5678);
    let snippets = [
        "",
        "x",
        "\n",
        "你好世界\n",
        "😀🚀👨‍👩‍👧‍👦",
        &"long_block_with_newlines\n".repeat(90), // multi-leaf insert (~2.2 KB)
    ];

    for step in 0..250 {
        let a = clamp_str(&reference, rng.range(reference.len() + 1));
        let span = if step % 7 == 0 {
            rng.range(4000) // multi-leaf deletions forcing underflow/rebalance
        } else {
            rng.range(64)
        };
        let b = clamp_str(&reference, (a + span).min(reference.len()));
        let ins = snippets[rng.range(snippets.len())];

        buf.replace(a..b, ins);
        reference.replace_range(a..b, ins);

        buf.rope().assert_invariants();
        assert!(!buf.has_materialized_flat());
        assert_eq!(buf.len(), reference.len());

        if step % 25 == 0 {
            assert_eq!(buf.len_utf16(), reference.encode_utf16().count());
            let probe_byte = rng.range(reference.len() + 10);
            assert_eq!(
                buf.byte_to_utf16(probe_byte),
                ref_byte_to_utf16(&reference, probe_byte)
            );
            let probe_u16 = rng.range(buf.len_utf16() + 10);
            assert_eq!(
                buf.utf16_to_byte(probe_u16),
                ref_utf16_to_byte(&reference, probe_u16)
            );

            // Verify `slice_cow` both within a leaf and across leaves without touching `flat`.
            let s0 = clamp_str(&reference, rng.range(reference.len() + 1));
            let s1 = clamp_str(&reference, (s0 + rng.range(2500)).min(reference.len()));
            assert_eq!(buf.slice_cow(s0..s1).as_ref(), &reference[s0..s1]);
            assert!(!buf.has_materialized_flat());
        }
    }

    // Verify every line's `line_range` and `line_index` against the reference string.
    let ref_lines: Vec<&str> = reference.split('\n').collect();
    assert_eq!(buf.line_count(), ref_lines.len());
    let mut cursor = 0usize;
    for (idx, &expected_line) in ref_lines.iter().enumerate() {
        let r = buf.line_range(idx);
        assert_eq!(r, cursor..cursor + expected_line.len());
        assert_eq!(buf.line_cow(idx).as_ref(), expected_line);
        assert_eq!(buf.line_index(r.start), idx);
        assert_eq!(buf.line_index(r.end), idx);
        cursor = r.end + 1;
    }
    assert!(!buf.has_materialized_flat());

    // Original snapshot is completely untouched, and `as_str()` matches on both!
    assert!(snap.eq_str(&pattern.repeat(2400)));
    assert_eq!(buf.as_str(), reference);
    assert!(buf.has_materialized_flat());

    // Subsequent `replace` invalidates the lazy flat cache.
    buf.replace(0..0, "!");
    assert!(!buf.has_materialized_flat());
    assert_eq!(&buf.slice_cow(0..1)[..], "!");
}
