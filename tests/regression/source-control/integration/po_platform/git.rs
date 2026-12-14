#[path = "git/lifecycle_tests.rs"]
mod lifecycle_tests;
#[path = "git/push_tests.rs"]
mod push_tests;
use super::*;
#[test]
fn nul_paths_renames_and_counts() {
    let s = parse_status(b"## main...origin/main [ahead 2, behind 3]\0R  new\nname\0old name\0 M file\0?? -flag\0UU conflict\0").unwrap();
    assert_eq!((s.ahead, s.behind), (2, 3));
    assert_eq!(s.changes.len(), 4);
    assert_eq!(s.changes[0].original.as_deref(), Some("old name"));
    assert!(s.changes[3].conflict());
    assert!(validate_path("../outside").is_err());
    assert!(validate_path("/tmp/file").is_err());
    assert!(validate_path("-flag").is_ok());
}
/// `gitSyncTarget.test.mjs`.
#[test]
fn the_sync_target_is_the_upstream_else_a_first_push_under_the_branch_name() {
    let remote = |name: &str| Remote {
        name: name.into(),
        ..Default::default()
    };
    let remotes = [remote("origin"), remote("puppyone")];
    let pick = |remotes: &[Remote], branch, upstream, configured| {
        choose_target(remotes, branch, upstream, configured)
    };
    let pair = |r: &str, b: &str| Some((r.to_owned(), b.to_owned()));
    for upstream in ["puppyone/topic", "origin/release", "puppyone/main"] {
        let (r, b) = upstream.split_once('/').unwrap();
        assert_eq!(
            pick(
                &remotes,
                Some("feature/private"),
                Some(upstream),
                Some("puppyone")
            ),
            pair(r, b)
        );
    }
    // A new branch is published under its own name, configured or not.
    for configured in [Some("puppyone"), None] {
        assert_eq!(
            pick(&remotes, Some("feature/private"), None, configured),
            pair("puppyone", "feature/private")
        );
    }
    // Detached: no guessed destination; a removed upstream is not
    // redirected; a configured remote that is gone is not replaced.
    assert_eq!(pick(&remotes, None, None, Some("puppyone")), None);
    assert_eq!(pick(&remotes, Some("f"), Some("removed/topic"), None), None);
    assert_eq!(pick(&remotes, Some("f"), None, Some("missing")), None);
    let mut slashed = remotes.to_vec();
    slashed.push(remote("team/cloud"));
    assert_eq!(
        pick(&slashed, Some("f"), Some("team/cloud/release/one"), None),
        pair("team/cloud", "release/one")
    );
    // Without a Cloud remote, `origin`, else the first; none without remotes.
    assert_eq!(
        pick(&[remote("other"), remote("origin")], Some("f"), None, None),
        pair("origin", "f")
    );
    assert_eq!(
        pick(&[remote("other"), remote("second")], Some("f"), None, None),
        pair("other", "f")
    );
    assert_eq!(pick(&[], Some("f"), None, None), None);
    let cloud = Remote {
        fetch_url: Some("https://example.com/git/project.git".into()),
        ..remote("backup")
    };
    assert_eq!(
        pick(&[remote("origin"), cloud], Some("f"), None, None),
        pair("backup", "f")
    );
    for url in [
        "https://example.com/git/project.git",
        "https://example.com/git/project/scopes/docs.git",
        "https://example.com/git/ap/key.git",
    ] {
        assert!(cloud_locator(url), "{url}");
    }
    for url in [
        "https://user@example.com/git/project.git",
        "https://example.com/git/project.git?token=x",
        "ssh://example.com/git/project.git",
        "https://example.com/repo.git",
        "/tmp/cloud.git",
    ] {
        assert!(!cloud_locator(url), "{url}");
    }
}
/// `workspace.branch-target.integration.test.mjs`, against local bare
/// repositories.
#[test]
fn publishing_a_new_branch_pushes_its_commit_and_tracks_it() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("work");
    let cancel = AtomicBool::new(false);
    let run = |cwd: &Path, args: &[&str]| {
        String::from_utf8(git(cwd, args, None, &cancel).unwrap())
            .unwrap()
            .trim()
            .to_owned()
    };
    run(dir.path(), &["init", "-q", "-b", "main", "work"]);
    for bare in ["origin.git", "cloud.git"] {
        run(dir.path(), &["init", "-q", "--bare", "-b", "main", bare]);
    }
    for (k, v) in [
        ("user.name", "Branch fixture"),
        ("user.email", "fixture@example.invalid"),
        ("commit.gpgsign", "false"),
    ] {
        run(&root, &["config", k, v]);
    }
    let origin = dir.path().join("origin.git");
    let cloud = dir.path().join("cloud.git");
    run(
        &root,
        &["remote", "add", "origin", origin.to_str().unwrap()],
    );
    run(
        &root,
        &["remote", "add", "puppyone", cloud.to_str().unwrap()],
    );
    std::fs::write(root.join("base.txt"), "base\n").unwrap();
    run(&root, &["add", "--", "base.txt"]);
    run(&root, &["commit", "-q", "-m", "base"]);
    let initial = run(&root, &["rev-parse", "HEAD"]);
    for remote in ["origin", "puppyone"] {
        run(&root, &["push", "-q", remote, "main"]);
    }
    // A new branch with a commit and an untracked private file.
    run(&root, &["switch", "-q", "-c", "feature/new"]);
    std::fs::write(root.join("feature.txt"), "feature\n").unwrap();
    run(&root, &["add", "--", "feature.txt"]);
    run(&root, &["commit", "-q", "-m", "feature"]);
    let head = run(&root, &["rev-parse", "HEAD"]);
    std::fs::write(root.join("private.txt"), "not uploaded\n").unwrap();
    let s = status(&root, &cancel).unwrap();
    assert_eq!(
        s.target,
        Some(SyncTarget {
            remote: "puppyone".into(),
            branch: "feature/new".into(),
            exists: false,
        })
    );
    assert!(s.can_publish() && !s.can_push());
    let s = operate(&root, &Operation::Publish, &cancel).unwrap();
    assert_eq!(run(&cloud, &["rev-parse", "refs/heads/feature/new"]), head);
    assert_eq!(run(&cloud, &["rev-parse", "refs/heads/main"]), initial);
    assert_eq!(run(&origin, &["rev-parse", "refs/heads/main"]), initial);
    assert_eq!(
        run(&root, &["rev-parse", "--abbrev-ref", "@{u}"]),
        "puppyone/feature/new"
    );
    assert!(!run(&cloud, &["ls-tree", "-r", "--name-only", "feature/new"]).contains("private"));
    assert!(s.remote_exists() && !s.can_publish());
    assert!(
        s.changes
            .iter()
            .any(|c| c.path == "private.txt" && c.untracked())
    );
    // Push on a branch that tracks nothing publishes it too.
    run(&root, &["switch", "-q", "-c", "second"]);
    std::fs::write(root.join("second.txt"), "second\n").unwrap();
    run(&root, &["add", "--", "second.txt"]);
    run(&root, &["commit", "-q", "-m", "second"]);
    let s = operate(&root, &Operation::Push, &cancel).unwrap();
    assert_eq!(
        run(&root, &["rev-parse", "--abbrev-ref", "@{u}"]),
        "puppyone/second"
    );
    assert!(s.remote_exists() && s.ahead == 0);
    // A branch whose same-named remote branch exists counts against it.
    run(&root, &["branch", "--unset-upstream"]);
    std::fs::write(root.join("third.txt"), "third\n").unwrap();
    run(&root, &["add", "--", "third.txt"]);
    run(&root, &["commit", "-q", "-m", "third"]);
    let s = status(&root, &cancel).unwrap();
    assert!(s.upstream.is_none() && s.remote_exists() && s.can_push());
    assert_eq!((s.ahead, s.behind), (1, 0));
    // Detached: nowhere to go.
    run(&root, &["switch", "-q", "--detach"]);
    let s = status(&root, &cancel).unwrap();
    assert!(s.current_branch().is_none() && s.target.is_none() && !s.can_publish());
    assert!(operate(&root, &Operation::Publish, &cancel).is_err());
}
#[test]
fn a_conflicted_merge_continues_once_resolved_or_aborts() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cancel = AtomicBool::new(false);
    let run = |args: &[&str]| git(root, args, None, &cancel);
    run(&["init", "-q", "-b", "main"]).unwrap();
    for (k, v) in [
        ("user.name", "Merge fixture"),
        ("user.email", "fixture@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.autocrlf", "false"),
    ] {
        run(&["config", k, v]).unwrap();
    }
    let commit = |content: &str, message: &str| {
        std::fs::write(root.join("a.md"), content).unwrap();
        run(&["commit", "-q", "-am", message]).unwrap();
    };
    std::fs::write(root.join("a.md"), "base\n").unwrap();
    run(&["add", "a.md"]).unwrap();
    run(&["commit", "-q", "-m", "base"]).unwrap();
    run(&["switch", "-q", "-c", "other"]).unwrap();
    commit("theirs\n", "theirs");
    run(&["switch", "-q", "main"]).unwrap();
    commit("ours\n", "ours");
    let merged = |cancel: &AtomicBool| {
        assert!(git(root, &["merge", "other"], None, cancel).is_err());
        status(root, cancel).unwrap()
    };
    let s = merged(&cancel);
    assert_eq!(s.operation, Some(RepositoryOperation::Merge));
    assert!(s.changes[0].conflict());
    // Nothing else runs while it is in progress.
    let refused = operate(root, &Operation::Continue, &cancel).unwrap_err();
    assert!(refused.contains("resolve and stage"), "{refused}");
    let refused = operate(root, &Operation::Pull, &cancel).unwrap_err();
    assert!(refused.contains("while merge is in progress"), "{refused}");
    // Abort restores the branch.
    let s = operate(root, &Operation::Abort, &cancel).unwrap();
    assert_eq!(s.operation, None);
    assert!(s.changes.is_empty());
    assert_eq!(
        std::fs::read_to_string(root.join("a.md")).unwrap(),
        "ours\n"
    );
    // Resolved and staged, Continue commits the merge without an editor.
    merged(&cancel);
    std::fs::write(root.join("a.md"), "both\n").unwrap();
    run(&["add", "a.md"]).unwrap();
    let s = operate(root, &Operation::Continue, &cancel).unwrap();
    assert_eq!(s.operation, None);
    let parents = String::from_utf8(run(&["show", "-s", "--format=%P", "HEAD"]).unwrap()).unwrap();
    assert_eq!(parents.split_whitespace().count(), 2);
    let none = operate(root, &Operation::Abort, &cancel).unwrap_err();
    assert!(none.contains("no merge, rebase"), "{none}");
    // A stopped rebase is recognised too.
    run(&["switch", "-q", "other"]).unwrap();
    commit("again\n", "again");
    assert!(run(&["rebase", "main"]).is_err());
    assert_eq!(
        status(root, &cancel).unwrap().operation,
        Some(RepositoryOperation::Rebase)
    );
    assert_eq!(
        operate(root, &Operation::Abort, &cancel).unwrap().operation,
        None
    );
}
#[test]
fn a_repository_without_remotes_needs_a_place_to_go() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cancel = AtomicBool::new(false);
    operate(root, &Operation::Init, &cancel).unwrap();
    let s = status(root, &cancel).unwrap();
    assert!(s.remotes.is_empty() && s.setup_required());
    // Cloud backup configured: the product's own setup takes over.
    std::fs::create_dir(root.join(".puppyone")).unwrap();
    std::fs::write(
        root.join(".puppyone/config.json"),
        r#"{"version":3,"backup":{"enabled":true}}"#,
    )
    .unwrap();
    assert!(!status(root, &cancel).unwrap().setup_required());
    std::fs::remove_dir_all(root.join(".puppyone")).unwrap();
    git(
        root,
        &["remote", "add", "origin", "/tmp/x.git"],
        None,
        &cancel,
    )
    .unwrap();
    let s = status(root, &cancel).unwrap();
    assert_eq!(s.remotes, ["origin"]);
    assert!(!s.setup_required());
}
/// `localWorkspaceArchitecture`: a branch with incoming commits takes
/// them before it can push, and nothing is pushed or published while a
/// repository operation waits for its conflicts.
#[test]
fn a_diverged_or_interrupted_branch_cannot_push_or_publish() {
    let target = |exists| {
        Some(SyncTarget {
            remote: "origin".into(),
            branch: "main".into(),
            exists,
        })
    };
    let outgoing = Snapshot {
        head: "abc123".into(),
        branch: "main".into(),
        ahead: 1,
        target: target(true),
        ..Default::default()
    };
    assert!(outgoing.can_push());
    let diverged = Snapshot {
        behind: 1,
        ..outgoing.clone()
    };
    assert!(!diverged.can_push());
    for operation in [
        RepositoryOperation::Rebase,
        RepositoryOperation::Merge,
        RepositoryOperation::CherryPick,
        RepositoryOperation::Revert,
    ] {
        let waiting = Snapshot {
            operation: Some(operation),
            ..outgoing.clone()
        };
        assert!(!waiting.can_push(), "{operation:?}");
        let unpublished = Snapshot {
            target: target(false),
            ..waiting
        };
        assert!(!unpublished.can_publish(), "{operation:?}");
    }
    let unpublished = Snapshot {
        target: target(false),
        ..outgoing
    };
    assert!(unpublished.can_publish() && !unpublished.can_push());
}
#[test]
fn empty_commits_take_the_product_default_message() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cancel = AtomicBool::new(false);
    operate(root, &Operation::Init, &cancel).unwrap();
    for (key, value) in [
        ("user.name", "GPUI Test"),
        ("user.email", "gpui@example.invalid"),
    ] {
        git(root, &["config", key, value], None, &cancel).unwrap();
    }
    let subject = |cancel: &AtomicBool| {
        String::from_utf8(git(root, &["log", "-1", "--format=%s"], None, cancel).unwrap())
            .unwrap()
            .trim()
            .to_owned()
    };
    std::fs::create_dir(root.join("docs")).unwrap();
    std::fs::write(root.join("docs/a.md"), "a\n").unwrap();
    std::fs::write(root.join("b.md"), "b\n").unwrap();
    let s = operate(root, &Operation::StageAndCommit, &cancel).unwrap();
    assert!(s.changes.is_empty());
    assert_eq!(subject(&cancel), "Update 2 files");
    std::fs::write(root.join("docs/a.md"), "aa\n").unwrap();
    let s = status(root, &cancel).unwrap();
    operate(root, &Operation::Stage(s.changes[0].clone()), &cancel).unwrap();
    operate(root, &Operation::Commit("  ".into()), &cancel).unwrap();
    assert_eq!(subject(&cancel), "Update a.md");
    operate(root, &Operation::Commit(" Explicit ".into()), &cancel).unwrap_err();
    assert_eq!(subject(&cancel), "Update a.md");
}
#[test]
fn a_subfolder_lists_its_repository_and_acts_only_inside_itself() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cancel = AtomicBool::new(false);
    operate(root, &Operation::Init, &cancel).unwrap();
    for (k, v) in [
        ("user.name", "GPUI Test"),
        ("user.email", "gpui@example.invalid"),
    ] {
        git(root, &["config", k, v], None, &cancel).unwrap();
    }
    std::fs::create_dir(root.join("sub")).unwrap();
    std::fs::write(root.join("top.md"), "a\n").unwrap();
    std::fs::write(root.join("sub/in.md"), "b\n").unwrap();
    git(root, &["add", "--all"], None, &cancel).unwrap();
    operate(root, &Operation::Commit("Initial".into()), &cancel).unwrap();
    std::fs::write(root.join("top.md"), "a2\n").unwrap();
    std::fs::write(root.join("sub/in.md"), "b2\n").unwrap();
    std::fs::write(root.join("sub/new.md"), "n\n").unwrap();
    let sub = root.join("sub");
    // The product's scope: the whole repository, repository-relative paths.
    let s = status(&sub, &cancel).unwrap();
    assert_eq!(s.prefix, "sub/");
    let mut paths: Vec<&str> = s.changes.iter().map(|c| c.path.as_str()).collect();
    paths.sort();
    assert_eq!(paths, ["sub/in.md", "sub/new.md", "top.md"]);
    let find = |s: &Snapshot, p: &str| s.changes.iter().find(|c| c.path == p).unwrap().clone();
    let top = find(&s, "top.md");
    assert!(!s.owns(&top));
    assert!(operate(&sub, &Operation::Stage(top.clone()), &cancel).is_err());
    assert!(operate(&sub, &Operation::Discard(top), &cancel).is_err());
    assert_eq!(
        std::fs::read_to_string(root.join("top.md")).unwrap(),
        "a2\n"
    );
    // Inside the folder, pathspecs and files map to the folder.
    let inside = find(&s, "sub/in.md");
    assert!(s.owns(&inside));
    let s = operate(&sub, &Operation::Stage(inside), &cancel).unwrap();
    assert!(find(&s, "sub/in.md").staged());
    let staged = super::super::git_diff::file_diff(
        &sub,
        &s.prefix,
        "sub/in.md",
        None,
        super::super::git_diff::Scope::Staged,
        &cancel,
    )
    .unwrap();
    assert!(staged[0].lines.iter().any(|l| l.text == "b2"));
    assert_eq!(staged[0].path, "sub/in.md");
    let untracked = super::super::git_diff::file_diff(
        &sub,
        &s.prefix,
        "sub/new.md",
        None,
        super::super::git_diff::Scope::Untracked,
        &cancel,
    )
    .unwrap();
    assert_eq!(untracked[0].lines[0].text, "n");
    operate(&sub, &Operation::Discard(find(&s, "sub/new.md")), &cancel).unwrap();
    assert!(!root.join("sub/new.md").exists());
    let s = operate(&sub, &Operation::Commit(String::new()), &cancel).unwrap();
    assert_eq!(
        s.changes
            .iter()
            .map(|c| c.path.as_str())
            .collect::<Vec<_>>(),
        ["top.md"]
    );
    assert_eq!(local("sub/", "sub/a/b.md"), Some("a/b.md"));
    assert_eq!(local("sub/", "sub/"), None);
    assert_eq!(local("sub/", "other/a.md"), None);
    assert_eq!(local("", "a.md"), Some("a.md"));
}
#[test]
fn real_repository_stage_commit_diff_and_unborn_unstage() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    let cancel = AtomicBool::new(false);
    operate(root, &Operation::Init, &cancel).unwrap();
    git(root, &["config", "user.name", "GPUI Test"], None, &cancel).unwrap();
    git(
        root,
        &["config", "user.email", "gpui@example.invalid"],
        None,
        &cancel,
    )
    .unwrap();
    let filename = if cfg!(windows) { "a -b" } else { "a\n-b" };
    std::fs::write(root.join(filename), "one\n").unwrap();
    let s = status(root, &cancel).unwrap();
    let s = operate(root, &Operation::Stage(s.changes[0].clone()), &cancel).unwrap();
    assert!(s.changes[0].staged());
    let s = operate(root, &Operation::Unstage(s.changes[0].clone()), &cancel).unwrap();
    assert!(s.changes[0].untracked());
    operate(root, &Operation::Stage(s.changes[0].clone()), &cancel).unwrap();
    operate(root, &Operation::Commit("Initial".into()), &cancel).unwrap();
    std::fs::write(root.join(filename), "two\n").unwrap();
    let s = status(root, &cancel).unwrap();
    let files = super::super::git_diff::file_diff(
        root,
        "",
        &s.changes[0].path,
        None,
        super::super::git_diff::Scope::Unstaged,
        &cancel,
    )
    .unwrap();
    assert!(files[0].lines.iter().any(|l| l.text == "two"));
    assert_eq!(
        super::super::git_history::history(root, &cancel)
            .unwrap()
            .commits
            .len(),
        1
    );
    git(
        root,
        &["remote", "add", "origin", "https://github.com/a/b.git"],
        None,
        &cancel,
    )
    .unwrap();
    let info = repository_info(root, &cancel).unwrap();
    assert!(info.is_repo && info.head.is_some() && info.local_branches == 1);
    assert_eq!(info.remotes[0].name, "origin");
    assert_eq!(
        info.remotes[0].fetch_url.as_deref(),
        Some("https://github.com/a/b.git")
    );
    let plain = tempfile::tempdir().unwrap();
    assert!(!repository_info(plain.path(), &cancel).unwrap().is_repo);
    operate(root, &Operation::Discard(s.changes[0].clone()), &cancel).unwrap();
    assert!(status(root, &cancel).unwrap().changes.is_empty());
    // Discarding an untracked file removes it; a symlink goes, not its target.
    std::fs::write(root.join("scratch.txt"), "x").unwrap();
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("keep.txt"), "keep").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(outside.path(), root.join("link")).unwrap();
    for change in status(root, &cancel).unwrap().changes {
        assert!(change.untracked());
        operate(root, &Operation::Discard(change), &cancel).unwrap();
    }
    assert!(!root.join("scratch.txt").exists());
    assert!(outside.path().join("keep.txt").exists());
    assert!(status(root, &cancel).unwrap().changes.is_empty());
}
