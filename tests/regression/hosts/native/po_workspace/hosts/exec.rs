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
