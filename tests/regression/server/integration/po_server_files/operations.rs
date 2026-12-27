use super::*;
use po_server_ports::files::Grant;
use serde_json::Value;
use core::prelude::v1::test;

struct One(Grant);
impl Folders for One {
    fn resolve(&self, folder: &str) -> Option<Grant> {
        (folder == "f").then(|| self.0.clone())
    }
}
fn service(root: &Path, capabilities: Vec<Capability>) -> FileService {
    FileService::new(Arc::new(One(Grant {
        root: po_platform::platform::paths::canonical_user_path(root).unwrap(),
        active: true,
        capabilities,
    })))
}

/// `conformance`: the contract's fifteen cases, each in a folder of its
/// own beside an `outside.md` the folder must never reach.
#[test]
fn the_server_file_service_meets_the_protocols_conformance_cases() {
    let contract: Value = serde_json::from_str(po_transport::protocol::CONTRACT).unwrap();
    let cases = contract["conformance"].as_array().unwrap();
    assert_eq!(cases.len(), 15);
    for case in cases {
        let name = case["name"].as_str().unwrap();
        let temp = tempfile::tempdir().unwrap();
        std::fs::write(temp.path().join("outside.md"), "outside").unwrap();
        let root = temp.path().join("folder");
        std::fs::create_dir(&root).unwrap();
        for (path, body) in case["files"].as_object().into_iter().flatten() {
            let path = root.join(path);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, body.as_str().unwrap()).unwrap();
        }
        #[cfg(not(unix))]
        if case["symlinks"].as_object().is_some_and(|m| !m.is_empty()) {
            continue;
        }
        #[cfg(unix)]
        for (path, target) in case["symlinks"].as_object().into_iter().flatten() {
            std::os::unix::fs::symlink(target.as_str().unwrap(), root.join(path)).unwrap();
        }
        let files = service(&root, vec![Capability::Read, Capability::Write]);
        let request: Request = serde_json::from_value(case["request"].clone()).unwrap();
        let outcome = files.run("f", &request);
        match case.get("error") {
            Some(error) => assert_eq!(outcome, Err(error.as_str().unwrap()), "{name}"),
            None => {
                let result = outcome.unwrap_or_else(|e| panic!("{name}: {e}"));
                for (key, expected) in case["expect"].as_object().unwrap() {
                    if key == "entries" {
                        let got: Vec<(Value, Value)> = result["entries"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|e| (e["name"].clone(), e["kind"].clone()))
                            .collect();
                        let want: Vec<(Value, Value)> = expected
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|e| (e["name"].clone(), e["kind"].clone()))
                            .collect();
                        assert_eq!(got, want, "{name}");
                    } else {
                        assert_eq!(&result[key], expected, "{name}: {key}");
                    }
                }
            }
        }
        for (path, body) in case["after"].as_object().into_iter().flatten() {
            assert_eq!(
                std::fs::read_to_string(root.join(path)).unwrap(),
                body.as_str().unwrap(),
                "{name}: {path}"
            );
        }
        for path in case["absent"].as_array().into_iter().flatten() {
            assert!(!root.join(path.as_str().unwrap()).exists(), "{name}");
        }
        // Nothing outside the folder ever changes.
        assert_eq!(
            std::fs::read_to_string(temp.path().join("outside.md")).unwrap(),
            "outside",
            "{name}"
        );
        // No temporary file is left behind.
        assert!(
            std::fs::read_dir(&root)
                .unwrap()
                .flatten()
                .all(|e| !e.file_name().to_string_lossy().starts_with(TEMP_PREFIX)),
            "{name}"
        );
    }
}

#[test]
fn a_folder_is_served_only_as_granted() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::write(temp.path().join("a.md"), "a").unwrap();
    let reader = service(temp.path(), vec![Capability::Read]);
    assert!(
        reader
            .run(
                "f",
                &Request::Read {
                    path: "a.md".into()
                }
            )
            .is_ok()
    );
    assert_eq!(
        reader.run("f", &Request::Mkdir { path: "b".into() }),
        Err("folder_unavailable")
    );
    assert_eq!(
        reader.run(
            "other",
            &Request::List {
                path: String::new()
            }
        ),
        Err("folder_unavailable")
    );
    // A write must say what it replaces, or that it creates.
    let writer = service(temp.path(), vec![Capability::Read, Capability::Write]);
    assert_eq!(
        writer.run(
            "f",
            &Request::Write {
                path: "a.md".into(),
                content_base64: "YQ==".into(),
                expected_revision: None
            }
        ),
        Err("revision_required")
    );
    assert_eq!(
        writer.write("f", "a.md", "not base64!", Some(&revision(b"a"))),
        Err("invalid_content")
    );
    // A folder moved away from its registration is not served.
    let moved = FileService::new(Arc::new(One(Grant {
        root: temp.path().join("gone"),
        active: true,
        capabilities: vec![Capability::Read],
    })));
    assert_eq!(moved.list("f", ""), Err("root_changed"));
}

#[test]
fn the_metadata_reconcile_names_what_changed_and_ends_with_its_folder() {
    let temp = tempfile::tempdir().unwrap();
    std::fs::create_dir(temp.path().join("docs")).unwrap();
    std::fs::write(temp.path().join("docs/a.md"), "a").unwrap();
    std::fs::create_dir(temp.path().join(".git")).unwrap();
    let dir = Dir::open_ambient_dir(temp.path(), ambient_authority()).unwrap();
    let home = snapshot(&dir, false).unwrap();
    assert!(home.contains_key("docs") && !home.contains_key("docs/a.md"));
    let before = snapshot(&dir, true).unwrap();
    assert_eq!(before.len(), 2, "{before:?}");
    std::fs::write(temp.path().join("docs/a.md"), "changed").unwrap();
    std::fs::write(temp.path().join("b.md"), "b").unwrap();
    std::fs::write(temp.path().join(format!("{TEMP_PREFIX}x")), "t").unwrap();
    let after = snapshot(&dir, true).unwrap();
    assert_eq!(differences(&before, &after), ["b.md", "docs/a.md"]);
    std::fs::remove_file(temp.path().join("b.md")).unwrap();
    assert_eq!(
        differences(&after, &snapshot(&dir, true).unwrap()),
        ["b.md"]
    );

    let root = po_platform::platform::paths::canonical_user_path(temp.path())
        .unwrap()
        .join("shared");
    std::fs::create_dir(&root).unwrap();
    let files = FileService::new(Arc::new(One(Grant {
        root: root.clone(),
        active: true,
        capabilities: vec![Capability::Read],
    })));
    let (tx, rx) = std::sync::mpsc::channel();
    let watch = files
        .watch("f", move |paths, reset| {
            let _ = tx.send((paths, reset));
        })
        .unwrap();
    std::fs::remove_dir(&root).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(8);
    loop {
        match rx.recv_timeout(deadline.saturating_duration_since(std::time::Instant::now())) {
            Ok(_) => continue,
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("the watch went on"),
        }
    }
    drop(watch);
}

/// One registered root lists and reads without its Git metadata or
/// links; nothing outside it, nor another folder, is reached. A missing
/// name inside it is not_found, but a name behind a link says nothing
/// (invalid_path).
#[cfg(unix)]
#[test]
fn a_root_is_read_without_git_or_links_and_names_behind_a_link_say_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let base = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
    let (root, outside) = (base.join("shared"), base.join("outside"));
    std::fs::create_dir_all(root.join(".git")).unwrap();
    std::fs::create_dir_all(root.join("sub")).unwrap();
    std::fs::create_dir(&outside).unwrap();
    std::fs::write(root.join("note.md"), "initial").unwrap();
    std::fs::write(root.join(".git/config"), "private").unwrap();
    std::fs::write(outside.join("exists.md"), "outside").unwrap();
    std::os::unix::fs::symlink("/etc/passwd", root.join("escape")).unwrap();
    std::os::unix::fs::symlink(&outside, root.join("linked")).unwrap();
    let files = service(&root, vec![Capability::Read]);
    let listed = files.list("f", "").unwrap();
    let names: Vec<_> = listed["entries"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| e["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["sub", "note.md"]);
    assert!(
        listed["display_path"]
            .as_str()
            .unwrap()
            .ends_with("/shared")
    );
    assert!(
        files
            .list("f", "sub")
            .unwrap()
            .get("display_path")
            .is_none()
    );
    assert!(service(&root, vec![]).list("f", "").is_err());
    let note = &listed["entries"][1];
    assert_eq!(note["size"], 7);
    assert!(
        note["modified_ns"]
            .as_str()
            .unwrap()
            .bytes()
            .all(|b| b.is_ascii_digit())
    );
    let read = files.read("f", "note.md").unwrap();
    assert_eq!(read["content_base64"], STANDARD.encode("initial"));
    assert_eq!(
        (read["name"].as_str(), read["kind"].as_str()),
        (Some("note.md"), Some("file"))
    );
    for refused in ["escape", ".git/config", "../outside", "/etc/passwd"] {
        assert!(files.read("f", refused).is_err(), "{refused}");
    }
    assert_eq!(files.read("other", "note.md"), Err("folder_unavailable"));
    assert_eq!(files.read("f", "missing.md"), Err("not_found"));
    assert_eq!(files.read("f", "sub/missing.md"), Err("not_found"));
    assert_eq!(files.list("f", "nowhere"), Err("not_found"));
    assert_eq!(files.read("f", "linked/exists.md"), Err("invalid_path"));
    assert_eq!(files.read("f", "linked/missing.md"), Err("invalid_path"));
}

/// `host file service limits`: a directory of exactly 10,000 entries
/// lists, in order and well inside the gateway's timeout; one more is
/// refused. Files read back byte for byte up to 8 MiB and not past it,
/// and a binary write lands unchanged.
#[test]
fn a_directory_lists_up_to_its_limit_and_files_read_up_to_8_mib() {
    let temp = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
    let big = root.join("big");
    std::fs::create_dir(&big).unwrap();
    for index in 0..MAX_DIRECTORY_ENTRIES {
        std::fs::write(big.join(format!("file-{index:05}.md")), "").unwrap();
    }
    let files = service(&root, vec![Capability::Read, Capability::Write]);
    let started = std::time::Instant::now();
    let listed = files.list("f", "big").unwrap();
    assert!(started.elapsed() < Duration::from_secs(10));
    let entries = listed["entries"].as_array().unwrap();
    assert_eq!(entries.len(), MAX_DIRECTORY_ENTRIES);
    assert_eq!(entries[0]["name"], "file-00000.md");
    assert_eq!(entries[entries.len() - 1]["name"], "file-09999.md");
    std::fs::write(big.join("one-more.md"), "").unwrap();
    assert_eq!(files.list("f", "big"), Err("too_many_entries"));
    let png = [
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0xff, 0x10,
    ];
    std::fs::write(root.join("image.png"), png).unwrap();
    std::fs::write(root.join("note.md"), "# Title\n\nUnicode: 中文 ✓\n").unwrap();
    for (name, bytes) in [
        ("image.png", png.to_vec()),
        (
            "note.md",
            "# Title\n\nUnicode: 中文 ✓\n".as_bytes().to_vec(),
        ),
    ] {
        let read = files.read("f", name).unwrap();
        let content = STANDARD
            .decode(read["content_base64"].as_str().unwrap())
            .unwrap();
        assert_eq!(content, bytes, "{name}");
        assert_eq!(read["revision"].as_str().unwrap().len(), 64);
    }
    std::fs::write(root.join("limit.bin"), vec![1u8; MAX_FILE_BYTES as usize]).unwrap();
    let at_limit = files.read("f", "limit.bin").unwrap();
    assert_eq!(
        STANDARD
            .decode(at_limit["content_base64"].as_str().unwrap())
            .unwrap()
            .len() as u64,
        MAX_FILE_BYTES
    );
    std::fs::write(
        root.join("over.bin"),
        vec![1u8; MAX_FILE_BYTES as usize + 1],
    )
    .unwrap();
    assert_eq!(files.read("f", "over.bin"), Err("unsupported_file"));
    files
        .write("f", "copy.png", &STANDARD.encode(png), None)
        .unwrap();
    assert_eq!(std::fs::read(root.join("copy.png")).unwrap(), png);
}

/// A folder whose grant the test changes.
struct Changing(Mutex<Grant>);
impl Folders for Changing {
    fn resolve(&self, folder: &str) -> Option<Grant> {
        (folder == "f").then(|| self.0.lock().unwrap().clone())
    }
}

#[test]
fn revocation_during_io_hides_the_read_and_cancels_publication() {
    let temp = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note"), "before").unwrap();
    for write in [false, true] {
        let grants = Arc::new(Changing(Mutex::new(Grant {
            root: root.clone(),
            active: true,
            capabilities: vec![Capability::Read, Capability::Write],
        })));
        let files = FileService::new(grants.clone());
        BEFORE_IO.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || grants.0.lock().unwrap().active = false))
        });
        let result = if write {
            files.write(
                "f",
                "note",
                &STANDARD.encode(b"after"),
                Some(&revision(b"before")),
            )
        } else {
            files.read("f", "note")
        };
        assert_eq!(result, Err("folder_unavailable"));
        assert_eq!(std::fs::read(root.join("note")).unwrap(), b"before");
    }
}

#[test]
fn portable_moves_never_overwrite_and_private_temporaries_cannot_be_named() {
    let temp = tempfile::tempdir().unwrap();
    let files = service(temp.path(), vec![Capability::Read, Capability::Write]);
    files.mkdir("f", "资料").unwrap();
    files.mkdir("f", "existing").unwrap();
    assert!(files.move_entry("f", "资料", "existing").is_err());
    assert!(temp.path().join("资料").is_dir());
    files
        .write("f", "资料/文件", &STANDARD.encode(b"data"), None)
        .unwrap();
    files.move_entry("f", "资料/文件", "existing/new").unwrap();
    assert_eq!(
        std::fs::read(temp.path().join("existing/new")).unwrap(),
        b"data"
    );
    assert_eq!(
        files.write("f", ".puppyone-write-fake", "", None),
        Err("invalid_path")
    );
}

/// Every request checks the folder's grant as it is now: read-only
/// refuses writing, making and removing, and a revoked share refuses
/// even reading. Two writes from the same revision cannot both land:
/// one conflicts, and the file holds the other's bytes.
#[test]
fn each_request_checks_the_grant_and_concurrent_writes_never_overwrite() {
    let temp = tempfile::tempdir().unwrap();
    let root = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("note.md"), "initial").unwrap();
    let folders = Arc::new(Changing(Mutex::new(Grant {
        root: root.clone(),
        active: true,
        capabilities: vec![Capability::Read],
    })));
    let files = Arc::new(FileService::new(folders.clone()));
    let current = files.read("f", "note.md").unwrap()["revision"]
        .as_str()
        .unwrap()
        .to_owned();
    assert_eq!(
        files.write("f", "note.md", "bmV3", Some(&current)),
        Err("folder_unavailable")
    );
    assert_eq!(files.mkdir("f", "new"), Err("folder_unavailable"));
    assert_eq!(files.remove("f", "note.md"), Err("folder_unavailable"));
    folders.0.lock().unwrap().capabilities = vec![Capability::Read, Capability::Write];
    let writes: Vec<_> = ["Zmlyc3Q=", "c2Vjb25k"]
        .into_iter()
        .map(|content| {
            let (files, current) = (files.clone(), current.clone());
            std::thread::spawn(move || files.write("f", "note.md", content, Some(&current)))
        })
        .collect();
    let outcomes: Vec<_> = writes.into_iter().map(|w| w.join().unwrap()).collect();
    assert_eq!(
        outcomes.iter().filter(|o| o.is_ok()).count(),
        1,
        "{outcomes:?}"
    );
    assert!(outcomes.contains(&Err("conflict")), "{outcomes:?}");
    let held = std::fs::read_to_string(root.join("note.md")).unwrap();
    assert!(["first", "second"].contains(&held.as_str()), "{held}");
    folders.0.lock().unwrap().active = false;
    assert_eq!(files.read("f", "note.md"), Err("folder_unavailable"));
}

/// A watch whose last subscriber stopped scans and publishes nothing.
#[test]
fn a_stopped_watch_scans_and_publishes_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let files = service(temp.path(), vec![Capability::Read]);
    let (tx, rx) = std::sync::mpsc::channel();
    let watch = files
        .watch("f", move |paths, reset| {
            let _ = tx.send((paths, reset));
        })
        .unwrap();
    drop(watch);
    while rx.recv_timeout(Duration::from_millis(100)).is_ok() {}
    std::fs::write(temp.path().join("after.md"), "after stop").unwrap();
    // Past the 2 s reconcile, nothing arrives.
    assert!(rx.recv_timeout(Duration::from_millis(2_500)).is_err());
}

/// A directory swapped for a link to outside the folder between its
/// check and its use is never read, listed, removed, written or made
/// into through.
#[cfg(unix)]
#[test]
fn a_directory_swapped_for_a_link_after_its_check_is_never_used() {
    let racing = |operation: &dyn Fn(&FileService) -> Outcome| {
        let temp = tempfile::tempdir().unwrap();
        let base = po_platform::platform::paths::canonical_user_path(temp.path()).unwrap();
        let (root, outside) = (base.join("shared"), base.join("outside"));
        std::fs::create_dir_all(root.join("sub")).unwrap();
        std::fs::write(root.join("sub/note.md"), "inside").unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("note.md"), "outside secret").unwrap();
        std::fs::write(outside.join("keep.md"), "keep me").unwrap();
        let files = service(&root, vec![Capability::Read, Capability::Write]);
        let swapped = std::rc::Rc::new(std::cell::Cell::new(false));
        let (seen, sub, moved, target) = (
            swapped.clone(),
            root.join("sub"),
            base.join("moved-away"),
            outside.clone(),
        );
        BEFORE_IO.with(|hook| {
            *hook.borrow_mut() = Some(Box::new(move || {
                std::fs::rename(&sub, &moved).unwrap();
                std::os::unix::fs::symlink(&target, &sub).unwrap();
                seen.set(true);
            }))
        });
        let result = operation(&files);
        assert!(swapped.get(), "the race happened between check and use");
        assert_eq!(
            std::fs::read_to_string(outside.join("keep.md")).unwrap(),
            "keep me"
        );
        assert_eq!(
            std::fs::read_to_string(outside.join("note.md")).unwrap(),
            "outside secret"
        );
        for made in ["new.md", "made"] {
            assert!(std::fs::symlink_metadata(outside.join(made)).is_err());
        }
        result
    };
    assert_eq!(racing(&|f| f.read("f", "sub/note.md")), Err("invalid_path"));
    assert_eq!(racing(&|f| f.list("f", "sub")), Err("invalid_path"));
    assert_eq!(racing(&|f| f.remove("f", "sub")), Err("invalid_path"));
    assert_eq!(
        racing(&|f| f.write("f", "sub/new.md", "bmV3", None)),
        Err("invalid_path")
    );
    assert_eq!(racing(&|f| f.mkdir("f", "sub/made")), Err("invalid_path"));
}

#[test]
fn a_watch_reports_changes_coalesced() {
    let temp = tempfile::tempdir().unwrap();
    let files = service(temp.path(), vec![Capability::Read]);
    let (tx, rx) = std::sync::mpsc::channel();
    let _watch = files
        .watch("f", move |paths, reset| {
            let _ = tx.send((paths, reset));
        })
        .unwrap();
    assert_eq!(
        rx.recv_timeout(Duration::from_secs(2)).unwrap(),
        (vec![], true)
    );
    std::thread::sleep(Duration::from_millis(300));
    std::fs::write(temp.path().join("new.md"), "x").unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(5);
    loop {
        let (paths, reset) = rx
            .recv_timeout(deadline.saturating_duration_since(std::time::Instant::now()))
            .expect("a change");
        if reset || paths.iter().any(|p| p == "new.md") {
            break;
        }
    }
}

#[test]
fn transfer_remove_requires_read_and_write_and_never_removes_a_tree_or_a_link() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    let path = root.join("entry");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("inside"), b"keep").unwrap();
    let request = Request::RemoveIfRevision {
        path: "entry".into(),
        expected_revision: revision(b"keep"),
    };
    assert!(request.mutating());
    let both = service(root, vec![Capability::Read, Capability::Write]);
    assert!(both.run("f", &request).is_err());
    assert!(path.join("inside").exists());
    std::fs::rename(&path, root.join("tree")).unwrap();
    std::fs::write(&path, b"keep").unwrap();
    for cap in [Capability::Read, Capability::Write] {
        assert!(service(root, vec![cap]).run("f", &request).is_err());
        assert!(path.exists());
    }
    std::fs::hard_link(&path, root.join("alias")).unwrap();
    assert!(both.run("f", &request).is_err());
    assert!(path.exists());
    #[cfg(unix)]
    {
        std::fs::remove_file(&path).unwrap();
        std::os::unix::fs::symlink(root.join("alias"), &path).unwrap();
        assert!(both.run("f", &request).is_err());
        assert!(path.is_symlink());
        assert!(root.join("alias").exists());
    }
}

#[test]
fn transfer_remove_restores_a_replacement_if_a_local_edit_races_the_claim() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("entry");
    std::fs::write(&path, b"before").unwrap();
    let parent = Dir::open_ambient_dir(temp.path(), cap_std::ambient_authority()).unwrap();
    let outcome = platform_fs::transfer::remove_matching(
        &parent,
        Path::new("entry"),
        |name| std::fs::read(temp.path().join(name)).is_ok_and(|v| v == b"before"),
        || {
            std::fs::rename(&path, temp.path().join("old")).unwrap();
            std::fs::write(&path, b"replacement").unwrap();
            Ok(())
        },
    );
    assert_eq!(outcome, Err("conflict"));
    assert_eq!(std::fs::read(path).unwrap(), b"replacement");
}
