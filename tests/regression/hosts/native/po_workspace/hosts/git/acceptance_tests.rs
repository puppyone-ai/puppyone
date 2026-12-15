use super::*;

#[test]
fn git_hooks_in_the_actual_sandbox_cannot_write_outside_the_shared_folder() {
    use crate::workspace::hosts::exec::Mechanism;
    use std::os::unix::fs::PermissionsExt;
    let temp = tempfile::tempdir().unwrap();
    let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let root = home.join("Notes");
    std::fs::create_dir(&root).unwrap();
    std::fs::create_dir(home.join("Documents")).unwrap();
    repository(&root);
    std::fs::write(root.join("a.md"), "a\n").unwrap();
    let hook = root.join(".git/hooks/pre-commit");
    std::fs::write(&hook, b"#!/bin/sh\necho escaped > \"$HOME/Documents/escaped.txt\" 2>/dev/null\nprintf '%s|%s|%s|%s' \"$LC_ALL\" \"$LANG\" \"$GCM_INTERACTIVE\" \"$GIT_TERMINAL_PROMPT\" > hook-ran.txt\nexit 0\n").unwrap();
    std::fs::set_permissions(&hook, std::fs::Permissions::from_mode(0o700)).unwrap();
    let sandbox = FolderSandbox {
        mechanism: Some(Mechanism::detect().expect("Seatbelt is required")),
        home: home.clone(),
        app_data: vec![],
        search_path: "/usr/bin:/bin".into(),
        temp: vec![],
    };
    let service = GitService::new(Arc::new(SandboxedGit(Arc::new(sandbox))));
    assert_eq!(
        service.run(&root, &request("status")).unwrap()["isRepo"],
        true
    );
    service.run(&root, &request("stage_all")).unwrap();
    service
        .run(
            &root,
            &GitRequest {
                message: Some("From another computer".into()),
                ..request("commit")
            },
        )
        .unwrap();
    assert_eq!(
        invoke(&PlainGit, &root, &["log", "-1", "--format=%s"]),
        b"From another computer\n"
    );
    assert_eq!(
        std::fs::read(root.join("hook-ran.txt")).unwrap(),
        b"C|C|never|0"
    );
    assert!(!home.join("Documents/escaped.txt").exists());
}
