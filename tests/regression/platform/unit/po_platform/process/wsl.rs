use super::*;

#[test]
fn windows_guest_mounts_only_the_selected_drive_folder_and_provider_state() {
    let wsl = WslSandbox {
        program: "wsl.exe".into(),
        distro: "PuppyOne-Test".into(),
        home: "/home/test".into(),
    };
    for bad in [
        r"C:\",
        r"\\server\share",
        r"C:\a\..\b",
        r"C:\folder:stream",
        r"C:\NUL.txt",
    ] {
        assert!(WslSandbox::drive_path(bad).is_none(), "{bad}");
    }
    assert_eq!(
        WslSandbox::drive_path(r"\\?\C:\Work\项目"),
        Some(r"C:\Work\项目")
    );
    let args = wsl
        .prepare_args("/mnt/c/Work/项目 one", "git", &["status".into()], &[])
        .unwrap();
    assert!(
        args.windows(3)
            .any(|w| w == ["--bind", "/mnt/c/Work/项目 one", "/workspace"])
    );
    assert!(
        !args
            .iter()
            .any(|a| matches!(a.as_str(), "/" | "/mnt" | "/mnt/c" | "/home/test"))
    );
    assert!(args.iter().any(|a| a == "--clearenv"));
    assert!(args.ends_with(&["--".into(), "git".into(), "status".into()]));
    assert!(wsl.prepare_args("/mnt/c/a", "--help", &[], &[]).is_none());
    assert!(
        wsl.prepare_args("/mnt/c/a", "tool", &[], &["../secret".into()])
            .is_none()
    );
    let agent = wsl
        .prepare_args("/mnt/c/a", "tool", &[], &[".tool".into()])
        .unwrap();
    assert!(
        agent
            .windows(3)
            .any(|w| w == ["--bind-try", "/home/test/.tool", "/home/guest/.tool"])
    );
}

#[test]
fn scoped_linux_and_wsl_shell_share_the_same_private_mounts() {
    let args = scoped_shell_args("/mnt/c/Work/one folder", "echo yes");
    for flag in [
        "--unshare-net",
        "--unshare-pid",
        "--clearenv",
        "--die-with-parent",
        "--disable-userns",
    ] {
        assert!(args.iter().any(|a| a == flag));
    }
    assert_eq!(args.iter().filter(|a| *a == "--bind").count(), 1);
    assert!(
        args.windows(3)
            .any(|w| w == ["--bind", "/mnt/c/Work/one folder", "/workspace"])
    );
    assert!(args.ends_with(&[
        "--".into(),
        "/bin/sh".into(),
        "-c".into(),
        "echo yes".into()
    ]));
}
