use super::*;

/// On this computer's own sandbox: a command runs in the folder, and
/// writing outside it or reading a credential is refused.
#[test]
fn a_command_in_the_seatbelt_stays_in_its_folder() {
    let mechanism = Mechanism::detect().expect("macOS seatbelt unavailable");
    let temp = tempfile::tempdir().unwrap();
    let home = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    let root = home.join("folder");
    std::fs::create_dir_all(&root).unwrap();
    std::fs::create_dir_all(home.join(".ssh")).unwrap();
    std::fs::write(home.join(".ssh/id_ed25519"), "secret").unwrap();
    let sandbox = FolderSandbox {
        mechanism: Some(mechanism),
        home: home.clone(),
        app_data: vec![],
        search_path: "/usr/bin:/bin".into(),
        // The test's home lives in the temporary directory itself.
        temp: vec![],
    };
    let run = |command: &str| {
        let prepared = sandbox
            .prepare(&root, &Run::Command(command.into()))
            .unwrap();
        std::process::Command::new(&prepared.program)
            .args(&prepared.args)
            .current_dir(&root)
            .output()
            .unwrap()
    };
    assert!(run("echo inside > note.md").status.success());
    assert_eq!(
        std::fs::read_to_string(root.join("note.md")).unwrap(),
        "inside\n"
    );
    assert!(
        !run(&format!("echo outside > {}/escape.md", home.display()))
            .status
            .success()
    );
    assert!(!home.join("escape.md").exists());
    assert!(
        !run(&format!("cat {}/.ssh/id_ed25519", home.display()))
            .status
            .success()
    );
}

#[test]
fn computer_command_uses_only_its_project_and_system_tools() {
    let scratch = tempfile::tempdir().unwrap();
    let home = scratch.path().canonicalize().unwrap();
    let project = home.join("project (one)");
    std::fs::create_dir(&project).unwrap();
    std::fs::write(home.join("sibling"), "private").unwrap();
    std::os::unix::fs::symlink(home.join("sibling"), project.join("link")).unwrap();
    let sandbox = FolderSandbox::detect(home.clone(), vec![], "/unused".into());
    let run = |command: &str| {
        let plan = sandbox
            .prepare(&project, &Run::Scoped(command.into()))
            .unwrap();
        std::process::Command::new(plan.program)
            .args(plan.args)
            .current_dir(&project)
            .env_clear()
            .envs(plan.env)
            .output()
            .unwrap()
    };
    let result = run("echo ok > note && cat note && git init -q && git status --short");
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(result.stdout.starts_with(b"ok\n"));
    assert!(!run("cat ../sibling").status.success());
    assert!(!run("cat link").status.success());
    assert!(!run("echo bad > ../sibling").status.success());
    assert_eq!(
        std::fs::read_to_string(home.join("sibling")).unwrap(),
        "private"
    );
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    assert!(
        !run(&format!("nc -z -w 1 127.0.0.1 {port}"))
            .status
            .success()
    );
    assert!(sandbox.prepare(&home, &Run::Scoped("true".into())).is_err());
}
