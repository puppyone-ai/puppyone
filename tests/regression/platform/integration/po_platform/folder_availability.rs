use super::*;

#[test]
fn a_folder_is_available_missing_or_not_a_folder() {
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    std::fs::write(root.join("file.md"), "x").unwrap();
    assert_eq!(probe(&root), State::Available);
    assert_eq!(probe(&root.join("gone")), State::Missing);
    assert_eq!(probe(&root.join("file.md")), State::NotAFolder);
    assert_eq!(probe(Path::new("relative")), State::Missing);
}

#[cfg(target_os = "macos")]
#[test]
fn a_folder_on_a_disk_that_is_away_is_disconnected_not_gone() {
    assert_eq!(
        probe(Path::new("/Volumes/No Such Disk 4f1c/Projects/notes")),
        State::Disconnected
    );
}

#[cfg(any(unix, windows))]
#[test]
fn a_folder_renamed_where_it_was_is_found_again() {
    let dir = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(dir.path()).unwrap();
    let before = root.join("Notes");
    std::fs::create_dir(&before).unwrap();
    std::fs::create_dir(root.join("Other")).unwrap();
    let was = identity(&before).unwrap();
    let after = root.join("Notes 2026");
    std::fs::rename(&before, &after).unwrap();
    assert_eq!(probe(&before), State::Missing);
    assert_eq!(renamed_in_place(&before, &was), Some(after));
    assert_eq!(renamed_in_place(&before, "cloud:x"), None);
}
