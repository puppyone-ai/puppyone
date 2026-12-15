use super::*;
use core::prelude::v1::test;

#[test]
fn extensions_follow_the_registry() {
    assert_eq!(node_extension("Notes.MD"), ".MD");
    assert_eq!(node_extension("archive.tar.gz"), ".tar.gz");
    assert_eq!(node_extension(".env"), "");
    assert_eq!(node_extension("README"), "");
    assert_eq!(normalize_extension("MD"), ".md");
}

#[test]
fn the_next_name_keeps_or_changes_the_type() {
    // Kept type: written as it was.
    assert_eq!(
        next_name("Notes.MD", false, "Plan", ".md").unwrap(),
        "Plan.MD"
    );
    // A new type; a base that already ends with it is not doubled.
    assert_eq!(
        next_name("Notes.md", false, "Notes", ".txt").unwrap(),
        "Notes.txt"
    );
    assert_eq!(
        next_name("Notes.md", false, "Notes.json", ".json").unwrap(),
        "Notes.json"
    );
    assert_eq!(next_name("Notes.md", false, "Notes", "").unwrap(), "Notes");
    assert_eq!(next_name("dir", true, " moved ", ".md").unwrap(), "moved");
    assert_eq!(
        next_name("a.md", false, "  ", ".md"),
        Err("workspace.node.error.nameRequired")
    );
    assert_eq!(
        next_name("a.md", false, "x/y", ".md"),
        Err("workspace.node.error.nameInvalid")
    );
}

#[test]
fn an_unlisted_type_is_offered_as_the_current_one() {
    let options = type_options(".rs");
    assert_eq!(options[1].1, ".rs");
    assert_eq!(
        type_options(".md")
            .iter()
            .filter(|(_, e)| e == ".md")
            .count(),
        1
    );
}
