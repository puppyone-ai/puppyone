#[path = "git_diff/cache_tests.rs"]
mod cache_tests;
#[path = "git_diff/patch_tests.rs"]
mod patch_tests;
use super::*;
use core::prelude::v1::test;

#[test]
fn patches_parse_like_parse_git_patch() {
    let patch = "diff --git a/src/app.ts b/src/app.ts\nindex 1..2 100644\n--- a/src/app.ts\n+++ b/src/app.ts\n@@ -1,3 +1,3 @@\n-// old\n+// new\n a\n b\n@@ -20,2 +20,3 @@ fn\n x\n+y\n z\ndiff --git a/old.txt b/new.txt\nsimilarity index 90%\nrename from old.txt\nrename to new.txt\ndiff --git a/logo.png b/logo.png\nBinary files a/logo.png and b/logo.png differ\n";
    let files = parse_patch(patch);
    assert_eq!(files.len(), 3);
    let app = &files[0];
    assert_eq!(
        (app.path.as_str(), app.status, app.additions, app.deletions),
        ("src/app.ts", Status::Modified, Some(2), Some(1))
    );
    let kinds: Vec<LineKind> = app.lines.iter().map(|l| l.kind).collect();
    use LineKind::*;
    assert_eq!(
        kinds,
        [
            Hunk, Remove, Add, Context, Context, Hunk, Context, Add, Context
        ]
    );
    assert_eq!(
        (app.lines[1].old_line, app.lines[2].new_line),
        (Some(1), Some(1))
    );
    assert_eq!(
        (app.lines[7].text.as_str(), app.lines[7].new_line),
        ("y", Some(21))
    );
    assert_eq!(
        (app.lines[8].old_line, app.lines[8].new_line),
        (Some(21), Some(22))
    );
    let renamed = &files[1];
    assert_eq!(
        (
            renamed.status,
            renamed.old_path.as_deref(),
            renamed.path.as_str()
        ),
        (Status::Renamed, Some("old.txt"), "new.txt")
    );
    let binary = &files[2];
    assert!(binary.binary && binary.additions.is_none() && binary.lines.is_empty());
}

#[test]
fn long_patches_are_capped_per_file() {
    let mut patch = String::from("diff --git a/a.txt b/a.txt\n@@ -0,0 +1,1000 @@\n");
    for i in 0..1000 {
        patch.push_str(&format!("+line {i}\n"));
    }
    let file = &parse_patch(&patch)[0];
    assert_eq!(file.lines.len(), MAX_FILE_LINES);
    assert_eq!(
        (file.truncated, file.omitted_lines, file.additions),
        (true, 101, Some(1000))
    );
}

#[cfg(unix)]
#[test]
fn working_diff_never_follows_symbolic_links_even_inside_the_workspace() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let cancel = AtomicBool::new(false);
    git::operate(root, &git::Operation::Init, &cancel).unwrap();
    std::fs::write(root.join("actual.txt"), "private bytes\n").unwrap();
    symlink("actual.txt", root.join("alias.txt")).unwrap();
    assert!(file_diff(root, "", "alias.txt", None, Scope::Untracked, &cancel).is_err());
    let outside = tempfile::tempdir().unwrap();
    std::fs::write(outside.path().join("secret.txt"), "outside secret\n").unwrap();
    symlink(outside.path().join("secret.txt"), root.join("outside.txt")).unwrap();
    assert!(file_diff(root, "", "outside.txt", None, Scope::Untracked, &cancel).is_err());
}

#[test]
fn word_revision_reading_obeys_the_same_25_mib_resource_budget_as_typescript() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let cancel = AtomicBool::new(false);
    git::operate(root, &git::Operation::Init, &cancel).unwrap();
    let file = std::fs::File::create(root.join("oversize.docx")).unwrap();
    file.set_len(25 * 1024 * 1024 + 1).unwrap();
    let diff = file_diff(root, "", "oversize.docx", None, Scope::Untracked, &cancel).unwrap();
    assert_eq!(
        diff[0].revision,
        Some((Side::Missing, Side::SizeLimited(25 * 1024 * 1024 + 1)))
    );
    let error = diff[0].redline.as_ref().unwrap().as_ref().unwrap_err();
    assert!(
        error.contains("exceeds"),
        "must refuse bytes before parsing: {error}"
    );
    std::fs::hard_link(root.join("oversize.docx"), root.join("oversize.bin")).unwrap();
    let binary = file_diff(root, "", "oversize.bin", None, Scope::Untracked, &cancel).unwrap();
    assert_eq!(binary[0].revision, diff[0].revision);
    assert!(binary[0].lines.is_empty() && binary[0].redline.is_none());
    git::git(root, &["add", "oversize.docx"], None, &cancel).unwrap();
    let staged = file_diff(root, "", "oversize.docx", None, Scope::Staged, &cancel).unwrap();
    assert_eq!(staged[0].revision, diff[0].revision);
    assert!(
        staged[0]
            .redline
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap_err()
            .contains("exceeds")
    );
    assert!(
        file_diff(
            root,
            "",
            "oversize.docx",
            None,
            Scope::Untracked,
            &AtomicBool::new(true)
        )
        .is_err()
    );
}

#[test]
fn total_patch_limits_preserve_later_files_and_exact_change_counts() {
    let mut patch = String::new();
    for file in 0..7 {
        patch.push_str(&format!(
            "diff --git a/{file}.txt b/{file}.txt\n@@ -0,0 +1,1000 @@\n"
        ));
        for line in 0..1000 {
            patch.push_str(&format!("+file {file} line {line}\n"));
        }
    }
    let files = parse_patch(&patch);
    assert_eq!(files.len(), 7);
    assert_eq!(
        files.iter().map(|file| file.lines.len()).sum::<usize>(),
        MAX_TOTAL_LINES
    );
    for (i, file) in files.iter().enumerate() {
        assert_eq!(file.path, format!("{i}.txt"));
        assert!(file.lines.len() <= MAX_FILE_LINES && file.truncated);
        assert_eq!((file.additions, file.deletions), (Some(1000), Some(0)));
        assert_eq!(file.lines.len() + file.omitted_lines as usize, 1001);
    }
    assert!(files.last().unwrap().lines.is_empty());
}

#[test]
fn real_word_revision_scopes_distinguish_head_index_worktree_rename_and_deletion() {
    use super::super::docx_redline::{self, SegmentKind, State};
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let cancel = AtomicBool::new(false);
    let run = |args: &[&str]| git::git(root, args, None, &cancel).unwrap();
    run(&["init", "-q", "-b", "main"]);
    for (key, value) in [
        ("user.name", "Diff Fixture"),
        ("user.email", "diff@example.invalid"),
        ("commit.gpgsign", "false"),
        ("core.hooksPath", "/dev/null"),
    ] {
        run(&["config", key, value]);
    }
    let write = |name: &str, body: &str| {
        std::fs::write(
            root.join(name),
            docx_redline::test_docx(&format!("<w:p><w:r><w:t>{body}</w:t></w:r></w:p>")),
        )
        .unwrap();
    };
    let diff = |path: &str, old: Option<&str>, scope| {
        file_diff(root, "", path, old, scope, &cancel)
            .unwrap()
            .remove(0)
    };
    write("report.docx", "Base");
    run(&["add", "report.docx"]);
    let unborn = diff("report.docx", None, Scope::Staged);
    assert_eq!(unborn.status, Status::Added);
    assert_eq!(unborn.revision.as_ref().unwrap().0, Side::Missing);
    assert_eq!(
        unborn.redline.as_ref().unwrap().as_ref().unwrap().state,
        State::Added
    );
    run(&["commit", "-qm", "base"]);
    let head = String::from_utf8(run(&["rev-parse", "HEAD"])).unwrap();
    write("report.docx", "Staged");
    run(&["add", "report.docx"]);
    write("report.docx", "Working");
    let words = |file: &FileDiff, kind| {
        file.redline
            .as_ref()
            .unwrap()
            .as_ref()
            .unwrap()
            .changes
            .iter()
            .flat_map(|change| &change.segments)
            .filter(|part| part.kind == kind)
            .map(|part| part.text.as_str())
            .collect::<String>()
    };
    let staged = diff("report.docx", None, Scope::Staged);
    let unstaged = diff("report.docx", None, Scope::Unstaged);
    assert_eq!(words(&staged, SegmentKind::Remove), "Base");
    assert_eq!(words(&staged, SegmentKind::Add), "Staged");
    assert_eq!(words(&unstaged, SegmentKind::Remove), "Staged");
    assert_eq!(words(&unstaged, SegmentKind::Add), "Working");
    let historical = commit_detail(root, head.trim(), &cancel).unwrap().remove(0);
    assert_eq!(words(&historical, SegmentKind::Add), "Base");
    // Rename unchanged index bytes so Git's similarity heuristic cannot
    // turn this scope assertion into an unrelated add/delete fixture.
    run(&["restore", "--staged", "report.docx"]);
    run(&["mv", "report.docx", "renamed.docx"]);
    let renamed = diff("renamed.docx", Some("report.docx"), Scope::Staged);
    assert_eq!(
        (renamed.status, renamed.old_path.as_deref()),
        (Status::Renamed, Some("report.docx"))
    );
    assert_eq!(
        renamed.redline.as_ref().unwrap().as_ref().unwrap().state,
        State::Empty
    );
    let renamed_working = diff("renamed.docx", None, Scope::Unstaged);
    assert_eq!(words(&renamed_working, SegmentKind::Remove), "Base");
    assert_eq!(words(&renamed_working, SegmentKind::Add), "Working");
    assert_eq!(
        words(&staged, SegmentKind::Add),
        "Staged",
        "already delivered models own their original bytes"
    );
    run(&["rm", "-f", "renamed.docx"]);
    let deleted = diff("report.docx", None, Scope::Staged);
    assert_eq!(deleted.status, Status::Deleted);
    assert_eq!(deleted.revision.as_ref().unwrap().1, Side::Missing);
    assert_eq!(
        deleted.redline.as_ref().unwrap().as_ref().unwrap().state,
        State::Deleted
    );
    assert_eq!(words(&deleted, SegmentKind::Remove), "Base");
    write("new.docx", "New body");
    assert_eq!(
        diff("new.docx", None, Scope::Untracked)
            .redline
            .unwrap()
            .unwrap()
            .state,
        State::Added
    );
    run(&["add", "new.docx"]);
    assert_eq!(
        diff("new.docx", None, Scope::Staged)
            .redline
            .unwrap()
            .unwrap()
            .state,
        State::Added
    );
}

#[test]
fn working_tree_diffs_cover_each_scope() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let run = |args: &[&str]| {
        assert!(
            std::process::Command::new(crate::platform::git::git_executable())
                .args(args)
                .current_dir(root)
                .output()
                .unwrap()
                .status
                .success(),
            "{args:?}"
        );
    };
    run(&["init", "-q"]);
    run(&["config", "user.email", "a@b.c"]);
    run(&["config", "user.name", "A"]);
    std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
    std::fs::write(root.join("blob.bin"), [0u8, 1, 2]).unwrap();
    run(&["add", "."]);
    run(&["commit", "-qm", "init"]);
    std::fs::write(root.join("a.txt"), "one\nTWO\n").unwrap();
    run(&["add", "a.txt"]);
    std::fs::write(root.join("a.txt"), "one\nTWO\nthree\n").unwrap();
    std::fs::write(root.join("blob.bin"), [0u8, 1, 2, 3, 4]).unwrap();
    std::fs::write(root.join("new.md"), "# New\n").unwrap();
    let cancel = AtomicBool::new(false);
    let staged = file_diff(root, "", "a.txt", None, Scope::Staged, &cancel).unwrap();
    assert_eq!(
        (staged[0].additions, staged[0].deletions),
        (Some(1), Some(1))
    );
    let unstaged = file_diff(root, "", "a.txt", None, Scope::Unstaged, &cancel).unwrap();
    assert_eq!(
        (unstaged[0].additions, unstaged[0].deletions),
        (Some(1), Some(0))
    );
    let binary = &file_diff(root, "", "blob.bin", None, Scope::Unstaged, &cancel).unwrap()[0];
    assert_eq!(
        binary.revision,
        Some((Side::Present(Some(3)), Side::Present(Some(5))))
    );
    let new = &file_diff(root, "", "new.md", None, Scope::Untracked, &cancel).unwrap()[0];
    assert_eq!(
        (new.status, new.additions, new.lines.len()),
        (Status::Added, Some(2), 2)
    );
    assert_eq!(new.lines[1].text, "");
    assert!(file_diff(root, "", "../x", None, Scope::Unstaged, &cancel).is_err());
    let head = String::from_utf8(
        std::process::Command::new(crate::platform::git::git_executable())
            .args(["rev-parse", "HEAD"])
            .current_dir(root)
            .output()
            .unwrap()
            .stdout,
    )
    .unwrap();
    let detail = commit_detail(root, head.trim(), &cancel).unwrap();
    assert_eq!(
        detail.iter().map(|f| f.path.as_str()).collect::<Vec<_>>(),
        ["a.txt", "blob.bin"]
    );
    assert!(commit_detail(root, "HEAD; rm", &cancel).is_err());
}
