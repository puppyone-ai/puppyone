use super::*;
use core::prelude::v1::test;

#[test]
fn a_plain_folder_reports_its_newest_file_and_skips_internal_entries() {
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(last_modified(temp.path()), None, "nothing to read");
    fs::create_dir(temp.path().join("notes")).unwrap();
    fs::write(temp.path().join("notes/a.md"), "a").unwrap();
    let file = fs::metadata(temp.path().join("notes/a.md"))
        .unwrap()
        .modified()
        .unwrap();
    fs::create_dir(temp.path().join("node_modules")).unwrap();
    assert_eq!(last_modified(temp.path()), Some(file));
}

#[test]
fn remotes_are_read_from_a_checkout_and_a_plain_folder_has_none() {
    let temp = tempfile::tempdir().unwrap();
    assert_eq!(remote_urls(temp.path()), Some(vec![]));
    let git = |args: &[&str]| {
        std::process::Command::new(git::git_executable())
            .args(args)
            .current_dir(temp.path())
            .output()
            .unwrap()
    };
    git(&["init", "-q"]);
    let url = "https://api.puppyone.ai/git/0d3b7a4e-1f2a-4b5c-8d9e-0123456789ab.git";
    git(&["remote", "add", "origin", url]);
    assert_eq!(remote_urls(temp.path()), Some(vec![url.to_owned()]));
}

#[test]
fn too_many_entries_is_unknown() {
    let temp = tempfile::tempdir().unwrap();
    for index in 0..=MAX_ENTRIES {
        fs::write(temp.path().join(format!("{index}.md")), "").unwrap();
    }
    assert_eq!(last_modified(temp.path()), None);
}

#[test]
fn a_repository_counts_its_commit_and_its_changes() {
    let temp = tempfile::tempdir().unwrap();
    let git = |args: &[&str]| {
        std::process::Command::new(git::git_executable())
            .args(args)
            .current_dir(temp.path())
            .env("GIT_AUTHOR_NAME", "t")
            .env("GIT_AUTHOR_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_NAME", "t")
            .env("GIT_COMMITTER_EMAIL", "t@example.com")
            .env("GIT_COMMITTER_DATE", "2001-09-09T01:46:40Z")
            .output()
            .unwrap()
    };
    git(&["init", "-q"]);
    fs::write(temp.path().join("a.md"), "a").unwrap();
    git(&["add", "a.md"]);
    git(&["commit", "-q", "-m", "a"]);
    // A clean tree reports the commit time.
    assert_eq!(
        last_modified(temp.path()),
        Some(UNIX_EPOCH + Duration::from_secs(1_000_000_000))
    );
    // An edit after the commit is newer.
    fs::write(temp.path().join("b.md"), "b").unwrap();
    let edited = last_modified(temp.path()).unwrap();
    assert!(edited > UNIX_EPOCH + Duration::from_secs(1_000_000_000));
}
/// `workspace.activity`: every kind of working-tree change counts, the
/// read never changes what Git reports, and internal folders and links
/// are left out of a plain folder's newest time.
#[test]
fn working_tree_changes_count_without_mutating_git_and_links_are_skipped() {
    for kind in ["modified", "untracked", "deleted", "renamed"] {
        let temp = tempfile::tempdir().unwrap();
        let git = |args: &[&str]| {
            std::process::Command::new(git::git_executable())
                .args(["-c", "core.hooksPath=/dev/null"])
                .args(args)
                .current_dir(temp.path())
                .env("GIT_AUTHOR_NAME", "t")
                .env("GIT_AUTHOR_EMAIL", "t@example.com")
                .env("GIT_COMMITTER_NAME", "t")
                .env("GIT_COMMITTER_EMAIL", "t@example.com")
                .env("GIT_AUTHOR_DATE", "2001-01-01T00:00:00Z")
                .env("GIT_COMMITTER_DATE", "2001-01-01T00:00:00Z")
                .output()
                .unwrap()
                .stdout
        };
        git(&["init", "-q"]);
        fs::create_dir(temp.path().join("docs")).unwrap();
        fs::write(temp.path().join("docs/note.md"), "initial").unwrap();
        git(&["add", "."]);
        git(&["commit", "-qm", "fixture"]);
        match kind {
            "modified" => fs::write(temp.path().join("docs/note.md"), "edited").unwrap(),
            "untracked" => {
                let name = if cfg!(windows) {
                    "a file with spaces.md"
                } else {
                    "a file\nwith newline.md"
                };
                fs::write(temp.path().join(name), "new").unwrap()
            }
            "deleted" => fs::remove_dir_all(temp.path().join("docs")).unwrap(),
            _ => {
                git(&["mv", "docs/note.md", "docs/renamed.md"]);
            }
        }
        let before = git(&["status", "--porcelain=v2", "-z"]);
        let index = fs::read(temp.path().join(".git/index")).ok();
        let modified = last_modified(temp.path()).expect(kind);
        assert!(
            modified > UNIX_EPOCH + Duration::from_secs(1_577_836_800),
            "{kind}"
        );
        assert_eq!(git(&["status", "--porcelain=v2", "-z"]), before, "{kind}");
        assert_eq!(
            fs::read(temp.path().join(".git/index")).ok(),
            index,
            "{kind}"
        );
    }
    let temp = tempfile::tempdir().unwrap();
    fs::create_dir(temp.path().join("notes")).unwrap();
    fs::write(temp.path().join("notes/a.md"), "a").unwrap();
    let old = UNIX_EPOCH + Duration::from_secs(1_577_836_800);
    fs::File::options()
        .write(true)
        .open(temp.path().join("notes/a.md"))
        .unwrap()
        .set_modified(old)
        .unwrap();
    fs::create_dir(temp.path().join(".puppyone")).unwrap();
    fs::write(temp.path().join(".puppyone/state.json"), "{}").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(std::env::temp_dir(), temp.path().join("outside")).unwrap();
    assert_eq!(last_modified(temp.path()), Some(old));
}
