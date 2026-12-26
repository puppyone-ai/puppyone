use super::*;
use core::prelude::v1::test;

fn run(root: &Path, args: &[&str]) -> String {
    let out = std::process::Command::new(crate::platform::git::git_executable())
        .args(args)
        .current_dir(root)
        .output()
        .unwrap();
    assert!(out.status.success(), "{args:?}");
    String::from_utf8(out.stdout).unwrap()
}

/// `publishPreparation.test.ts`: a plain folder gets version history, a
/// first snapshot of its files under the account's identity, and a
/// named branch, in that order; preparing it again does nothing.
#[test]
fn a_plain_folder_is_prepared_once_and_left_alone_after() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("notes.md"), "# Notes").unwrap();
    let mut steps = Vec::new();
    prepare(dir.path(), Some("dev@example.com"), &mut |s| steps.push(s)).unwrap();
    assert_eq!(
        steps[..2],
        [Step::EnablingVersionControl, Step::CreatingSnapshot]
    );
    assert_eq!(
        run(dir.path(), &["log", "-1", "--format=%an <%ae>|%s"]).trim(),
        "dev@example.com <dev@example.com>|Initial snapshot"
    );
    assert_eq!(run(dir.path(), &["ls-files"]).trim(), "notes.md");
    assert!(super::super::valid_branch(
        run(dir.path(), &["symbolic-ref", "--short", "HEAD"]).trim()
    ));
    let head = run(dir.path(), &["rev-parse", "HEAD"]);
    let mut again = Vec::new();
    prepare(dir.path(), Some("dev@example.com"), &mut |s| again.push(s)).unwrap();
    assert!(again.is_empty());
    assert_eq!(run(dir.path(), &["rev-parse", "HEAD"]), head);
}

/// Without an account Git's own identity signs the snapshot; a detached
/// checkout gets a branch whose name no local branch has.
#[test]
fn git_identity_signs_without_an_account_and_a_detached_head_gets_a_free_name() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), &["init", "-q", "-b", "main"]);
    run(dir.path(), &["config", "user.name", "Local"]);
    run(dir.path(), &["config", "user.email", "local@example.com"]);
    let mut steps = Vec::new();
    prepare(dir.path(), None, &mut |s| steps.push(s)).unwrap();
    assert_eq!(steps, [Step::CreatingSnapshot]);
    assert_eq!(
        run(dir.path(), &["log", "-1", "--format=%ae"]).trim(),
        "local@example.com"
    );
    run(dir.path(), &["branch", "puppyone-publish"]);
    run(dir.path(), &["checkout", "-q", "--detach"]);
    let mut steps = Vec::new();
    prepare(dir.path(), None, &mut |s| steps.push(s)).unwrap();
    assert_eq!(steps, [Step::CreatingBranch]);
    assert_eq!(
        run(dir.path(), &["symbolic-ref", "--short", "HEAD"]).trim(),
        "puppyone-publish-2"
    );
}

/// `reports the step that is still missing, and whether an account would
/// supply it`; `never takes a branch name that already exists`.
#[test]
fn the_missing_step_is_reported_and_branch_names_never_collide() {
    let dir = tempfile::tempdir().unwrap();
    run(dir.path(), &["init", "-q", "-b", "main"]);
    // No usable identity: the snapshot is what is still missing.
    run(dir.path(), &["config", "user.useConfigOnly", "true"]);
    run(dir.path(), &["config", "user.name", ""]);
    run(dir.path(), &["config", "user.email", ""]);
    assert_eq!(
        prepare(dir.path(), None, &mut |_| {}),
        Err(Code::CommitRequired)
    );
    assert!(waits_for_identity(Code::CommitRequired));
    assert!(waits_for_identity(Code::BranchRequired));
    assert!(!waits_for_identity(Code::RepositoryRequired));
    assert_eq!(branch_name(&[]), "main");
    assert_eq!(branch_name(&["main"]), "puppyone-publish");
    assert_eq!(
        branch_name(&["main", "puppyone-publish"]),
        "puppyone-publish-2"
    );
    assert_eq!(
        branch_name(&["main", "puppyone-publish", "puppyone-publish-2"]),
        "puppyone-publish-3"
    );
}
