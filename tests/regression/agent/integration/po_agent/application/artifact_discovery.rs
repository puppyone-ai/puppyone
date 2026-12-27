//! Which folders a turn may walk for new artifacts, and that a pre-turn walk
//! never holds up the turn.
use super::*;
use std::time::{Duration, Instant};

/// A fake home folder with the personal libraries and two ordinary project
/// folders in it.
fn fake_home() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path().join("home");
    for folder in [
        "Library/Mobile Documents/proj",
        "Music/Music",
        "Pictures/Photos Library.photoslibrary",
        "Movies/cut",
        "Desktop/proj",
        "Documents/notes",
    ] {
        fs::create_dir_all(home.join(folder)).unwrap();
    }
    (dir, home)
}

#[test]
fn the_home_folder_and_everything_above_it_are_never_walked() {
    let (dir, home) = fake_home();
    assert!(!scannable(&home, &home));
    assert!(!scannable(dir.path(), &home), "a folder above home");
    assert!(!scannable(Path::new("/"), &home), "the whole disk");
    // The same folder by another spelling is still the home folder.
    assert!(!scannable(&home.join("Desktop/.."), &home));
}

#[test]
fn personal_libraries_are_never_walked_but_projects_are() {
    let (_dir, home) = fake_home();
    for refused in [
        "Library",
        "Library/Mobile Documents/proj",
        "Music",
        "Music/Music",
        "Pictures/Photos Library.photoslibrary",
        "Movies/cut",
    ] {
        assert!(!scannable(&home.join(refused), &home), "{refused}");
    }
    for allowed in ["Desktop/proj", "Documents/notes", "Desktop"] {
        assert!(scannable(&home.join(allowed), &home), "{allowed}");
    }
}

#[test]
fn a_root_that_cannot_be_resolved_is_not_walked() {
    let (_dir, home) = fake_home();
    assert!(!scannable(&home.join("Desktop/missing"), &home));
    let file = home.join("Desktop/proj/notes.md");
    fs::write(&file, "# notes").unwrap();
    assert!(!scannable(&file, &home), "a file is not a workspace");
}

#[cfg(unix)]
#[test]
fn a_link_to_the_home_folder_is_the_home_folder() {
    let (dir, home) = fake_home();
    let link = dir.path().join("link-to-home");
    std::os::unix::fs::symlink(&home, &link).unwrap();
    assert!(!scannable(&link, &home));
}

/// The real home folder: `capture` reads nothing there.
#[test]
fn capturing_the_home_folder_reads_nothing() {
    let home = crate::platform::paths::home_dir();
    if home.as_os_str().is_empty() || !home.is_dir() {
        return;
    }
    assert!(!can_scan(&home));
    let before = scan_observer::walks(&home);
    let snapshot = WorkspaceArtifactSnapshot::capture(&home);
    assert!(snapshot.entries().is_empty());
    assert_eq!(scan_observer::walks(&home), before, "the home folder was walked");
}

/// Starting a pre-turn snapshot returns at once however slow the walk is;
/// waiting for it gives the same snapshot a direct capture would.
#[test]
fn a_pending_snapshot_never_holds_up_the_turn() {
    let (_dir, home) = fake_home();
    let root = home.join("Desktop/proj");
    fs::write(root.join("index.html"), "<title>Demo</title>").unwrap();
    let walk = Duration::from_millis(400);
    scan_observer::slow_down(&root, walk);

    let started = Instant::now();
    let pending = PendingArtifactSnapshot::start(&root);
    assert!(started.elapsed() < walk / 2, "start waited for the walk");
    assert_eq!(pending.root(), root.as_path());

    let snapshot = pending.wait();
    assert!(started.elapsed() >= walk);
    assert_eq!(
        snapshot.entries().keys().collect::<Vec<_>>(),
        vec!["index.html"]
    );
    assert_eq!(scan_observer::walks(&root), 1);
}

/// A turn may write before the walk that started with it reaches the file:
/// the walk then sees the new file already, yet it is still the turn's.
#[test]
fn a_file_written_while_the_pre_turn_walk_runs_is_still_the_turns() {
    let (_dir, home) = fake_home();
    let root = home.join("Documents/notes");
    fs::write(root.join("old.html"), "<title>Old</title>").unwrap();
    std::thread::sleep(Duration::from_millis(20));
    scan_observer::slow_down(&root, Duration::from_millis(200));
    let pending = PendingArtifactSnapshot::start(&root);
    // Written before the (slowed) walk reads the folder.
    fs::write(root.join("demo.html"), "<title>Demo</title>").unwrap();
    let before = pending.wait();
    assert!(before.entries().contains_key("demo.html"), "the walk saw it already");
    let after = WorkspaceArtifactSnapshot::capture(&root);
    let found = diff_turn_artifacts(&before, &after, "run", &HashSet::new());
    let paths: Vec<_> = found
        .iter()
        .map(|a| match &a.source {
            crate::agent::contract::session_port::ArtifactSource::WorkspacePath { relative_path } => {
                relative_path.as_str()
            }
            _ => "",
        })
        .collect();
    assert_eq!(paths, vec!["demo.html"], "old.html predates the turn");
}

#[test]
fn artifact_walk_requires_a_known_home_and_nonempty_workspace() {
    let (_dir, home) = fake_home();
    assert!(!scannable(Path::new(""), &home));
    assert!(!scannable(&home, Path::new("")));
    assert!(!scannable(Path::new("/"), Path::new("")));
    assert!(!scannable(&home, &home.join("missing")));
    let file = home.join("file");
    fs::write(&file, "not a home directory").unwrap();
    assert!(!scannable(&home, &file));
}
