use super::*;
use core::prelude::v1::test;
const DOC: &str = "a\n<<<<<<< HEAD\nmine\n=======\ntheirs\n>>>>>>> feature\nb\n<<<<<<<\nx\n=======\ny\n>>>>>>>\nc";

#[test]
fn blocks_parse_with_labels_and_incomplete_markers_are_ignored() {
    let blocks = parse(DOC);
    assert_eq!(blocks.len(), 2);
    assert_eq!((blocks[0].start, blocks[0].end), (1, 5));
    assert_eq!(
        (blocks[0].ours.as_str(), blocks[0].theirs.as_str()),
        ("mine", "theirs")
    );
    assert_eq!(
        (
            blocks[0].ours_label.as_str(),
            blocks[0].theirs_label.as_str()
        ),
        ("HEAD", "feature")
    );
    assert_eq!(blocks[1].ours_label, "");
    assert!(parse("<<<<<<< HEAD\nno separator\n").is_empty());
    assert!(parse("plain").is_empty());
}

#[test]
fn resolving_keeps_one_side_for_all_or_one_block() {
    assert_eq!(resolve_all(DOC, Side::Ours), "a\nmine\nb\nx\nc");
    assert_eq!(resolve_all(DOC, Side::Theirs), "a\ntheirs\nb\ny\nc");
    assert_eq!(resolve_one(DOC, 1, Side::Theirs), "a\nmine\nb\ny\nc");
    assert_eq!(
        resolve_all("q\n<<<<<<<\n\n=======\nz\n>>>>>>>", Side::Ours),
        "q"
    );
}

#[test]
fn conflict_plugin_caches_by_committed_revision_without_flattening_clean_rope() {
    let big = Buffer::new("line without markers\n".repeat(4_000));
    let plugin = ConflictBannerPlugin::default();
    assert!(plugin.blocks_for(&big, 1).is_empty());
    assert!(
        !big.has_materialized_flat(),
        "chunk fast-path never flattens"
    );
    assert_eq!(plugin.parse_count(), 1);
    assert!(plugin.blocks_for(&big, 1).is_empty());
    assert_eq!(plugin.parse_count(), 1, "same revision hits cache");

    let conflicted = Buffer::new(DOC);
    assert_eq!(plugin.blocks_for(&conflicted, 2).len(), 2);
    assert_eq!(plugin.parse_count(), 2);
    assert_eq!(plugin.blocks_for(&conflicted, 2).len(), 2);
    assert_eq!(plugin.parse_count(), 2);
}
