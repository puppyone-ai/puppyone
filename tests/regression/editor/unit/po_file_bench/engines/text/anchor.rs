use super::*;

#[test]
fn anchors_and_ranges_track_insertions_deletions_and_clamp_safely() {
    let mut doc = Buffer::new("header\nblock body\nfooter");
    let block_start = 7;
    let block_end = 17;

    let mut before_anchor = Anchor::before(block_start, 0);
    let mut after_anchor = Anchor::after(block_start, 0);
    let mut inside_range = AnchorRange::inside(block_start..block_end, 0);
    let mut cover_range = AnchorRange::covering(block_start..block_end, 0);

    // Insert right at `block_start`.
    let cs1 = ChangeSet::replace(block_start..block_start, ">> ");
    cs1.apply(&mut doc);
    before_anchor.map(&cs1, 1);
    after_anchor.map(&cs1, 1);
    inside_range.map(&cs1, 1);
    cover_range.map(&cs1, 1);

    assert_eq!(before_anchor.resolve(&doc), 7);
    assert_eq!(after_anchor.resolve(&doc), 10);
    assert_eq!(before_anchor.revision, 1);
    assert_eq!(doc.slice(inside_range.resolve(&doc)), "block body");
    assert_eq!(doc.slice(cover_range.resolve(&doc)), ">> block body");

    // Edit above the block shifts everything identically.
    let cs2 = ChangeSet::replace(0..6, "title中文");
    cs2.apply(&mut doc);
    inside_range.map(&cs2, 2);
    assert_eq!(doc.slice(inside_range.resolve(&doc)), "block body");

    // Delete encompassing an anchor collapses it cleanly; out-of-bounds clamps.
    let cs3 = ChangeSet::replace(0..doc.len(), "中文");
    cs3.apply(&mut doc);
    let stale = Anchor::after(999, 0);
    assert_eq!(stale.resolve(&doc), doc.len());
    let mid_char = Anchor::before(1, 2);
    assert_eq!(mid_char.resolve(&doc), 0);

    inside_range.map(&cs3, 3);
    let resolved = inside_range.resolve(&doc);
    assert!(resolved.start <= resolved.end && resolved.end <= doc.len());
}
