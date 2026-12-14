use super::*;
use core::prelude::v1::test;

#[test]
fn scripts_and_executable_files_ask_and_links_are_never_opened() {
    let dir = tempfile::tempdir().unwrap();
    let file = |name: &str, mode: u32| {
        let path = dir.path().join(name);
        std::fs::write(&path, "echo").unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(mode)).unwrap();
        }
        #[cfg(not(unix))]
        let _ = mode;
        path
    };
    for name in [
        "run.command",
        "install.SH",
        "tool.py",
        "setup.pkg",
        "start.cmd",
        "installer.exe",
        "launch.ps1",
    ] {
        assert!(potentially_executable(&file(name, 0o644)), "{name}");
    }
    #[cfg(unix)]
    assert!(potentially_executable(&file("binary", 0o755)));
    assert!(!potentially_executable(&file("note.md", 0o644)));
    let opened = record_opens();
    let note = dir.path().join("note.md");
    open(&note).unwrap();
    #[cfg(unix)]
    {
        let link = dir.path().join("link.md");
        std::os::unix::fs::symlink(&note, &link).unwrap();
        assert!(open(&link).is_err());
    }
    assert!(open(dir.path()).is_err());
    assert_eq!(*opened.borrow(), [note]);
}

#[test]
fn open_url_rejects_non_http_and_credentialed_urls() {
    assert!(open_url("file:///etc/passwd").is_err());
    assert!(open_url("javascript:alert(1)").is_err());
    assert!(open_url("https://user:pass@example.com/").is_err());
    assert!(open_url("not a url").is_err());
}
