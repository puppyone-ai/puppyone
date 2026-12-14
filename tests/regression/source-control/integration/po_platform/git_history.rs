#[path = "git_history/integrity_tests.rs"]
mod integrity_tests;
use super::*;
use core::prelude::v1::test;

#[test]
fn logs_merge_like_read_git_history() {
    let first_header = format!(
        "\0{}\0p1 p2\0Ada\0ada@x\02026-10-24T09:05:00+08:00\0Clarify usage\0\0",
        "a".repeat(40)
    );
    let empty_header = format!("\0{}\0\0\0\0\0\0\0", "b".repeat(40));
    let status = format!(
        "{first_header}\nM\0README.md\0R100\0old.txt\0new.txt\0A\0src/util.ts\0{empty_header}"
    );
    let numstat = format!(
        "{first_header}\n1\t1\tREADME.md\00\t0\t\0old.txt\0new.txt\04\t0\tsrc/util.ts\0-\t-\tassets/logo.png\0{empty_header}"
    );
    let commits = records::parse(&status, &numstat).unwrap();
    assert_eq!(commits.len(), 2);
    let first = &commits[0];
    assert_eq!(
        (first.parents.len(), first.message.as_str()),
        (2, "Clarify usage")
    );
    assert_eq!(
        first.created_at.as_deref(),
        Some("2026-10-24T09:05:00+08:00")
    );
    let stats: Vec<_> = first
        .changes
        .iter()
        .map(|c| (c.path.as_str(), c.status, c.additions, c.deletions))
        .collect();
    assert_eq!(
        stats,
        [
            ("README.md", Status::Modified, Some(1), Some(1)),
            ("new.txt", Status::Renamed, Some(0), Some(0)),
            ("src/util.ts", Status::Added, Some(4), Some(0)),
            // A stat without a name-status line is "changed"; binary is unknown.
            ("assets/logo.png", Status::Changed, None, None),
        ]
    );
    let empty = &commits[1];
    assert_eq!(
        (
            empty.author_name.as_str(),
            empty.message.as_str(),
            empty.created_at.as_deref()
        ),
        ("Unknown", "(no message)", None)
    );
}

#[test]
fn a_repository_reads_its_history_and_head() {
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
                .success()
        );
    };
    let cancel = AtomicBool::new(false);
    run(&["init", "-q"]);
    assert_eq!(history(root, &cancel).unwrap(), History::default());
    run(&["config", "user.email", "a@b.c"]);
    run(&["config", "user.name", "Ada"]);
    std::fs::write(root.join("a.txt"), "one\n").unwrap();
    run(&["add", "."]);
    run(&["commit", "-qm", "First"]);
    std::fs::write(root.join("a.txt"), "one\ntwo\n").unwrap();
    run(&["commit", "-qam", "Second"]);
    let history = history(root, &cancel).unwrap();
    assert_eq!(
        history
            .commits
            .iter()
            .map(|c| c.message.as_str())
            .collect::<Vec<_>>(),
        ["Second", "First"]
    );
    assert_eq!(
        history.head.as_deref(),
        Some(history.commits[0].id.as_str())
    );
    assert_eq!(history.commits[0].changes[0].additions, Some(1));
}
