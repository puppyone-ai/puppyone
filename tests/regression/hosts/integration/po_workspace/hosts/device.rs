use super::super::testing::{ACCOUNT, DEVICE, FOLDER, fake};
use super::*;
use std::time::Duration;

/// `deviceFolderRootUri`: one identity per account, device, folder and
/// deployment, the same however the deployment is written; anything
/// that is not an ID, an address outside the PuppyOne family or one
/// carrying credentials is refused, and so is a path out of the folder.
#[test]
fn a_remote_folder_identity_is_stable_and_refuses_what_is_not_one() {
    const OTHER: &str = "dddddddd-dddd-4ddd-8ddd-dddddddddddd";
    let api = "https://api.puppyone.ai/api/v1";
    let root = storage(api, ACCOUNT, DEVICE, FOLDER).unwrap();
    assert_eq!(
        storage(&format!("{api}/"), ACCOUNT, DEVICE, FOLDER).unwrap(),
        root
    );
    for changed in [
        storage(api, OTHER, DEVICE, FOLDER),
        storage(api, ACCOUNT, OTHER, FOLDER),
        storage(api, ACCOUNT, DEVICE, OTHER),
        storage("http://localhost:9090/api/v1", ACCOUNT, DEVICE, FOLDER),
    ] {
        assert_ne!(changed.unwrap(), root);
    }
    for refused in [
        storage(api, ACCOUNT, DEVICE, "a/b"),
        storage("http://169.254.169.254/api/v1", ACCOUNT, DEVICE, FOLDER),
        storage(
            "https://user:pass@api.puppyone.ai/api/v1",
            ACCOUNT,
            DEVICE,
            FOLDER,
        ),
    ] {
        assert!(refused.is_err());
    }
    for escape in ["../other/secret", "/etc/passwd"] {
        assert!(RelativePath::new(Path::new(escape)).is_err(), "{escape}");
    }
}

/// A change hands the workbench only the paths it names, so only their
/// listings are read again; a rescan, a change naming nothing or a name
/// that is not a folder path drops everything.
#[test]
fn a_change_names_its_paths_and_a_rescan_drops_everything() {
    let named = changed(
        &["docs/a.md".into(), "docs/a.md".into(), "other".into()],
        false,
    );
    assert!(matches!(&named, WatchEvent::Changed(paths)
            if paths.iter().map(|p| p.as_path()).eq([Path::new("docs/a.md"), Path::new("other")])));
    for everything in [
        changed(&["a.md".into()], true),
        changed(&[], false),
        changed(&["../outside.md".into()], false),
    ] {
        assert!(
            matches!(everything, WatchEvent::Invalidated),
            "{everything:?}"
        );
    }
    // An event not read yet joins the next one.
    let joined = changed(&["a.md".into()], false).coalesce(changed(&["b.md".into()], false));
    assert!(matches!(joined, WatchEvent::Changed(paths) if paths.len() == 2));
}

/// A remote folder in the editor's terms: list, read, save with its
/// revision, a conflict when the other computer changed it first, the
/// usual file operations, a change notification, and an offline
/// computer worded for the person.
#[test]
fn a_folder_on_another_computer_reads_saves_and_watches_like_a_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note.md"), "hello").unwrap();
    let cloud = fake(root.clone());
    let hosts = Hosts::new(cloud.clone());
    let (workspace, listed) = open(
        hosts.clone(),
        Opened {
            api: "https://api.puppyone.ai/api/v1".into(),
            account: ACCOUNT.into(),
            device: DEVICE.into(),
            folder: FOLDER.into(),
            name: "notes".into(),
            host: "Studio Mac".into(),
            writable: true,
        },
    )
    .unwrap();
    assert_eq!(listed.len(), 1);
    assert!(workspace.matches_remote(DEVICE, &FOLDER.to_uppercase()));
    assert!(!workspace.matches_remote(FOLDER, DEVICE));
    std::fs::write(root.join("windows.txt"), "old\r\n").unwrap();
    let win = workspace.read(Path::new("windows.txt")).unwrap();
    let saved = workspace.save(&win, "new\nline\n").unwrap();
    assert_eq!(saved.document.line_ending, LineEnding::Crlf);
    assert_eq!(
        std::fs::read(root.join("windows.txt")).unwrap(),
        b"new\r\nline\r\n"
    );
    for (name, encoding, bom) in [
        ("中文.txt", TextEncoding::Utf8, true),
        ("little.txt", TextEncoding::Utf16Le, true),
        ("big.txt", TextEncoding::Utf16Be, true),
        ("legacy.txt", TextEncoding::Gb18030, false),
    ] {
        let encode = |text| {
            crate::workspace::local::encode_with_roundtrip_guard(
                text,
                encoding,
                bom,
                LineEnding::Crlf,
            )
            .unwrap()
        };
        std::fs::write(root.join(name), encode("旧文件\n")).unwrap();
        let original = workspace.read(Path::new(name)).unwrap();
        assert_eq!(original.text, "旧文件\n");
        let saved = workspace.save(&original, "新内容\n").unwrap();
        workspace.save(&saved.document, "第二次\n").unwrap();
        assert_eq!(std::fs::read(root.join(name)).unwrap(), encode("第二次\n"));
    }
    let document = workspace.read(Path::new("note.md")).unwrap();
    assert_eq!(
        document.identity.storage.as_str(),
        format!("puppyone-device://api.puppyone.ai/https/api/v1/{ACCOUNT}/{DEVICE}/{FOLDER}/")
    );
    assert_eq!(document.text, "hello");
    let saved = workspace.save(&document, "hello there").unwrap();
    assert!(!saved.updated);
    assert_eq!(
        std::fs::read_to_string(root.join("note.md")).unwrap(),
        "hello there"
    );
    // Changed on the other computer since: not overwritten.
    std::fs::write(root.join("note.md"), "theirs").unwrap();
    let conflict = workspace.save(&saved.document, "mine").unwrap();
    assert!(conflict.updated);
    assert_eq!(conflict.document.text, "theirs");
    assert_eq!(
        std::fs::read_to_string(root.join("note.md")).unwrap(),
        "theirs"
    );
    let created = workspace
        .create_entry(Path::new(""), "drafts", true, "")
        .unwrap();
    assert!(root.join(&created).is_dir());
    let renamed = workspace
        .rename_entry(Path::new("note.md"), "renamed.md")
        .unwrap();
    assert!(root.join(&renamed).is_file());
    workspace.remove_entry(&renamed).unwrap();
    assert!(!root.join("renamed.md").exists());
    let (tx, rx) = std::sync::mpsc::channel();
    let subscription = workspace
        .watch_root(Arc::new(move || {
            let _ = tx.send(());
        }))
        .unwrap();
    rx.recv_timeout(Duration::from_secs(5)).unwrap();
    while subscription.next().is_some() {}
    std::fs::write(root.join("other.md"), "x").unwrap();
    // The path the other computer names (or a rescan that covers it).
    let mut seen = false;
    for _ in 0..20 {
        if rx.recv_timeout(Duration::from_secs(5)).is_ok()
            && match subscription.next() {
                Some(WatchEvent::Changed(paths)) => {
                    paths.iter().any(|p| p.as_path() == Path::new("other.md"))
                }
                Some(WatchEvent::Invalidated) => true,
                _ => false,
            }
        {
            seen = true;
            break;
        }
    }
    assert!(seen);
    drop(subscription);
    hosts.close(FOLDER);
    *cloud.online.lock().unwrap() = false;
    let offline = workspace.list(Path::new("")).unwrap_err();
    assert_eq!(offline.kind, ErrorKind::Io);
    assert!(offline.detail.contains("Studio Mac"), "{}", offline.detail);
    // A changed session ends what was admitted under the old one.
    workspace.revoke();
    assert!(!workspace.matches_remote(DEVICE, FOLDER));
    let stale = workspace.list(Path::new("")).unwrap_err();
    assert_eq!(stale.kind, ErrorKind::StaleLease);
    // No local path ever stands for a file on another computer.
    assert!(workspace.absolute(Path::new("note.md")).is_err());
}
