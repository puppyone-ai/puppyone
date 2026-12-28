use super::*;

fn git(root: &Path, args: &[&str]) {
    assert!(
        std::process::Command::new("git")
            .args(args)
            .current_dir(root)
            .output()
            .unwrap()
            .status
            .success()
    );
}
fn request(op: &str) -> GitRequest {
    GitRequest {
        op: op.into(),
        ..Default::default()
    }
}

/// Status, staging and a commit in a shared folder, in the shape the
/// other app reads; nothing outside the folder is named.
#[test]
fn the_changes_panel_runs_named_git_operations_in_the_folder() {
    let temp = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
    let service = GitService::new(Arc::new(PlainGit));
    assert_eq!(
        service.run(&root, &request("status")).unwrap()["isRepo"],
        false
    );
    git(&root, &["init", "-q", "-b", "main"]);
    git(&root, &["config", "user.email", "a@example.test"]);
    git(&root, &["config", "user.name", "A"]);
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let status = service.run(&root, &request("status")).unwrap();
    assert_eq!(status["isRepo"], true);
    assert_eq!(status["branch"], "main");
    assert_eq!(status["untrackedEntries"][0]["path"], "note.md");
    service
        .run(
            &root,
            &GitRequest {
                paths: vec!["note.md".into()],
                ..request("stage")
            },
        )
        .unwrap();
    let status = service.run(&root, &request("status")).unwrap();
    assert_eq!(status["stagedEntries"][0]["status"], "added");
    assert_eq!(
        service.run(&root, &request("commit")),
        Err("invalid_content")
    );
    service
        .run(
            &root,
            &GitRequest {
                message: Some("First".into()),
                ..request("commit")
            },
        )
        .unwrap();
    let status = service.run(&root, &request("status")).unwrap();
    assert!(status["entries"].as_array().unwrap().is_empty());
    assert!(
        status["headCommitId"]
            .as_str()
            .is_some_and(|h| h.len() >= 40)
    );
    for path in ["../x", ".git/config", "/etc/passwd"] {
        let refused = service.run(
            &root,
            &GitRequest {
                paths: vec![path.into()],
                ..request("stage")
            },
        );
        assert_eq!(refused, Err("invalid_path"), "{path}");
    }
    assert_eq!(
        service.run(&root, &request("rebase")),
        Err("file_operation_failed")
    );
    assert!(request("status").reads() && !request("commit").reads());
}
