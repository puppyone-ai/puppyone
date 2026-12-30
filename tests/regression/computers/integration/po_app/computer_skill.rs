use super::*;
use crate::Action;

#[test]
fn guide_is_complete_and_examples_use_the_native_parser() {
    let mut bytes = vec![];
    guide(&mut bytes, "test.3").unwrap();
    let body = String::from_utf8(bytes).unwrap();
    assert!(body.starts_with("[puppyone:skill] usage guide vtest.3\n"));
    assert!(body.ends_with("[puppyone:skill] end of guide vtest.3\n"));
    assert_eq!(body.matches("[puppyone:skill]").count(), 2);
    let expected = if po_client::server_access::AVAILABLE {
        GUIDE
    } else {
        CHAT_ONLY
    };
    assert!(body.contains(expected));
    for route in [
        "Computer Use",
        "`cua-driver`",
        "iPhone Mirroring",
        "Android",
        "ADB",
    ] {
        assert!(ENTRY.contains(route) && body.contains(route));
    }
    assert!(!body.contains("cua-driver mcp"));
    assert!(CHAT_ONLY.contains("Stop here for phone requests"));
    assert!(!CHAT_ONLY.contains("cua-driver call"));
    assert!(GUIDE.contains("run cua-driver -- call list_windows '{}'"));
    for args in [
        vec!["version", "--json"],
        vec!["account", "login"],
        vec!["account", "logout"],
        vec!["account", "whoami", "--json"],
        vec!["skill"],
        vec!["skill", "install", "--all"],
        vec!["ls", "--json"],
        vec!["-c", "Studio", "inspect", "--json"],
        vec!["-c", "Studio", "apps", "ls", "--available", "--json"],
        vec!["-c", "Studio", "apps", "skill", "files"],
        vec!["-c", "Studio", "run", "files", "--", "ls", "/Shared"],
        vec![
            "-c",
            "Studio",
            "run",
            "cua-driver",
            "--",
            "call",
            "list_windows",
            "{}",
        ],
    ] {
        let args: Vec<_> = args.into_iter().map(str::to_owned).collect();
        assert!(Action::parse(&args).is_some());
    }
    assert!(Action::parse(&["skill".into(), "pay".into()]).is_none());
    assert!(Action::parse(&["account".into(), "ls".into()]).is_none());
    assert_eq!(
        crate::version(),
        serde_json::from_str::<serde_json::Value>(include_str!("../../../../../cli/package.json"))
            .unwrap()["version"]
    );
}

#[test]
fn repeated_launch_preserves_edits_and_respects_removal() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join(".agents");
    let dir = base.join("skills/puppyone");
    let entry = dir.join("SKILL.md");
    assert_eq!(register(&base, Mode::Ensure).unwrap(), "installed");
    assert_eq!(fs::read_to_string(&entry).unwrap(), ENTRY);
    let written = entry.metadata().unwrap().modified().unwrap();
    register(&base, Mode::Ensure).unwrap();
    assert_eq!(entry.metadata().unwrap().modified().unwrap(), written);
    fs::write(&entry, "mine").unwrap();
    for mode in [Mode::Install, Mode::Uninstall, Mode::Ensure] {
        register(&base, mode).unwrap();
        assert_eq!(fs::read_to_string(&entry).unwrap(), "mine");
    }
    fs::remove_dir_all(&dir).unwrap();
    register(&base, Mode::Ensure).unwrap();
    assert!(!dir.exists());
    assert_eq!(register(&base, Mode::Install).unwrap(), "installed");
    assert_eq!(register(&base, Mode::Uninstall).unwrap(), "removed");
    register(&base, Mode::Ensure).unwrap();
    assert!(!dir.exists());
}

#[cfg(unix)]
#[test]
fn automatic_install_does_not_follow_a_linked_skill_root() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join(".claude");
    let outside = tmp.path().join("user");
    fs::create_dir(&base).unwrap();
    fs::create_dir(&outside).unwrap();
    std::os::unix::fs::symlink(&outside, base.join("skills")).unwrap();
    assert!(
        register(&base, Mode::Ensure)
            .unwrap()
            .starts_with("skipped")
    );
    assert_eq!(fs::read_dir(outside).unwrap().count(), 0);
}

#[test]
fn matching_receipt_alone_cannot_claim_a_custom_phone_skill() {
    let tmp = tempfile::tempdir().unwrap();
    let base = tmp.path().join(".agents");
    let dir = base.join("skills/puppyone");
    register(&base, Mode::Install).unwrap();
    let mut custom = ENTRY.as_bytes().to_vec();
    custom[0] = b'#';
    fs::write(dir.join("SKILL.md"), &custom).unwrap();
    fs::write(dir.join(OWNER), digest(&custom)).unwrap();
    register(&base, Mode::Uninstall).unwrap();
    assert_eq!(fs::read(dir.join("SKILL.md")).unwrap(), custom);
}
