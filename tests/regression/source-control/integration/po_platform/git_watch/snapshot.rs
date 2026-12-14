use super::*;
fn fixture() -> tempfile::TempDir {
    let root = tempfile::tempdir().unwrap();
    let git = root.path().join(".git");
    std::fs::create_dir_all(git.join("refs/heads")).unwrap();
    std::fs::write(git.join("HEAD"), "ref: refs/heads/main\n").unwrap();
    std::fs::write(git.join("refs/heads/main"), "a".repeat(40)).unwrap();
    root
}
fn read(root: &Path) -> Option<String> {
    let root = root.canonicalize().unwrap();
    snapshot(&root, &root.join(".git"), &root.join(".git"))
}
#[test]
fn snapshots_ignore_worktree_objects_logs_locks_and_cookies_but_observe_refs() {
    let root = fixture();
    let original = read(root.path()).unwrap();
    for (name, contents) in [
        ("note.md", "working tree"),
        (".git/objects/data", "object"),
        (".git/logs/HEAD", "log"),
        (".git/refs/heads/main.lock", "lock"),
        (".git/refs/heads/main.cookie", "cookie"),
        (".git/refs/cookies/ignored", "cookie"),
    ] {
        let path = root.path().join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, contents).unwrap();
    }
    assert_eq!(read(root.path()).unwrap(), original);
    std::fs::write(root.path().join(".git/refs/heads/main"), "b".repeat(40)).unwrap();
    assert_ne!(read(root.path()).unwrap(), original);
}
#[cfg(unix)]
#[test]
fn snapshot_never_follows_metadata_symlinks() {
    let root = fixture();
    let outside = tempfile::tempdir().unwrap();
    std::os::unix::fs::symlink(outside.path(), root.path().join(".git/refs/escape")).unwrap();
    let original = read(root.path()).unwrap();
    std::fs::write(outside.path().join("private"), "outside change").unwrap();
    assert_eq!(read(root.path()).unwrap(), original);
}
#[test]
fn entry_budget_refuses_the_scan_instead_of_returning_a_partial_fingerprint() {
    let directory = fixture();
    let root = directory.path().canonicalize().unwrap();
    let git = root.join(".git");
    assert!(snapshot_with(&root, &git, &git, &AtomicBool::new(false), 2).is_none());
    assert!(snapshot_with(&root, &git, &git, &AtomicBool::new(false), 32).is_some());
    for i in 0..64 {
        std::fs::write(
            git.join("refs/heads").join(format!("branch-{i}")),
            "reference",
        )
        .unwrap();
    }
    assert!(snapshot_with(&root, &git, &git, &AtomicBool::new(false), 32).is_none());
    assert!(snapshot_with(&root, &git, &git, &AtomicBool::new(false), 128).is_some());
}
#[test]
fn cancelled_snapshots_do_not_inspect_even_the_first_path() {
    let unused = Path::new("/unused-metadata-snapshot-path");
    assert!(snapshot_with(unused, unused, unused, &AtomicBool::new(true), MAX_ENTRIES).is_none());
}
