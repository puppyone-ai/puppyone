use super::*;
use core::prelude::v1::test;

#[test]
fn resolves_and_relates_like_node_posix() {
    assert_eq!(resolve("/a/b", "../c/./d"), PathBuf::from("/a/c/d"));
    assert_eq!(resolve("/a", "/x/../y"), PathBuf::from("/y"));
    assert_eq!(resolve("/", "../../a"), PathBuf::from("/a"));
    assert_eq!(relative("/a/b", "/a/b"), "");
    assert_eq!(relative("/a/b", "/a/b/c/d"), "c/d");
    assert_eq!(relative("/a/b", "/a/c"), "../c");
    assert!(is_same_or_inside("/w", "/w/x"));
    assert!(is_same_or_inside("/w", "/w"));
    assert!(!is_same_or_inside("/w", "/wx"));
    assert!(!is_same_or_inside("/w", "/"));
    assert!(is_absolute("/workspace"));
    assert!(!is_absolute("relative/path"));
    assert_eq!(file_name("/usr/bin/codex"), "codex");
}

#[test]
fn standard_directories_are_non_empty_and_scoped() {
    assert!(!data_dir().as_os_str().is_empty());
    assert!(!config_dir().as_os_str().is_empty());
    assert!(!cache_dir().as_os_str().is_empty());
    assert!(!logs_dir().as_os_str().is_empty());
}

#[test]
fn electron_dir_prefers_lowercase_channel_name_before_legacy() {
    let dir = tempfile::tempdir().unwrap();
    let picked = pick_electron_dir(dir.path(), Channel::Stable);
    assert_eq!(picked, dir.path().join("puppyone"));

    std::fs::create_dir(dir.path().join("PuppyOne")).unwrap();
    if dir.path().join("puppyone").is_dir() {
        // Case-insensitive filesystem (macOS APFS / Windows NTFS): canonical lowercase matches.
        assert_eq!(
            pick_electron_dir(dir.path(), Channel::Stable),
            dir.path().join("puppyone")
        );
    } else {
        // Case-sensitive filesystem (Linux ext4): falls back to legacy `PuppyOne` until `puppyone` exists.
        assert_eq!(
            pick_electron_dir(dir.path(), Channel::Stable),
            dir.path().join("PuppyOne")
        );
        std::fs::create_dir(dir.path().join("puppyone")).unwrap();
        assert_eq!(
            pick_electron_dir(dir.path(), Channel::Stable),
            dir.path().join("puppyone")
        );
    }

    // Internal channel falls back to `puppyone`, then prefers `puppyone-internal`.
    assert_eq!(
        pick_electron_dir(dir.path(), Channel::Internal),
        dir.path().join("puppyone")
    );
    std::fs::create_dir(dir.path().join("puppyone-internal")).unwrap();
    assert_eq!(
        pick_electron_dir(dir.path(), Channel::Internal),
        dir.path().join("puppyone-internal")
    );
}

#[test]
fn verbatim_windows_paths_simplify_when_safe_and_stay_verbatim_when_required() {
    assert_eq!(
        strip_verbatim_win32_str(r"\\?\C:\Users\guanq\Desktop\你好"),
        r"C:\Users\guanq\Desktop\你好"
    );
    assert_eq!(
        strip_verbatim_win32_str(r"\\?\UNC\fileserver\share\docs"),
        r"\\fileserver\share\docs"
    );
    // Reserved device names, trailing dots/spaces, and > MAX_PATH stay verbatim.
    let reserved = r"\\?\C:\work\CON.txt";
    assert_eq!(strip_verbatim_win32_str(reserved), reserved);
    let trailing_dot = r"\\?\C:\work\weird.";
    assert_eq!(strip_verbatim_win32_str(trailing_dot), trailing_dot);
    let long_path = format!(r"\\?\C:\{}", "a".repeat(260));
    assert_eq!(strip_verbatim_win32_str(&long_path), long_path);
}

#[test]
fn canonical_user_path_and_process_cwd_never_emit_short_verbatim_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let canonical = canonical_user_path(dir.path()).unwrap();
    let raw = canonical.to_string_lossy();
    assert!(
        !raw.starts_with(r"\\?\"),
        "expected standard user path without verbatim prefix, got: {raw}"
    );
    assert_eq!(process_cwd(&canonical), canonical);
    assert_eq!(
        canonical_identity_key(&canonical),
        canonical_identity_key(dir.path().canonicalize().unwrap().as_path())
    );
}

#[test]
fn one_host_root_preserves_the_entire_old_profile_until_a_primary_host_exists() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("default");
    let old = temp.path().join(if cfg!(target_os = "linux") {
        "puppyone-gpui-qubits"
    } else {
        "PuppyOne GPUI Qubits"
    });
    let service = old.join("host-service");
    std::fs::create_dir_all(&service).unwrap();
    assert_eq!(personal_server_root(root.clone()), root);
    let record = service.join("host-device-identity.json");
    std::fs::write(&record, "[]").unwrap();
    assert_eq!(personal_server_root(root.clone()), old);
    std::fs::create_dir_all(root.join("host-service")).unwrap();
    assert_eq!(personal_server_root(root.clone()), root);
    let id = local_machine_id(&root).unwrap();
    assert_eq!(local_machine_id(&root).unwrap(), id);
    assert!(machine_record(&root, Some(uuid::Uuid::new_v4())).is_err());
    assert_eq!(personal_server_root(root.clone()), root);
    machine_record(&root, Some(id)).unwrap();
    assert_eq!(local_machine_id(&root).unwrap(), id);
    assert_eq!(personal_server_root(root.clone()), old);
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "[]");
    #[cfg(unix)]
    {
        std::fs::remove_file(&record).unwrap();
        std::os::unix::fs::symlink("other.json", &record).unwrap();
        assert_eq!(previous_profile(&root), None);
    }
}

#[test]
fn concurrent_starts_choose_one_identity_and_never_overwrite_invalid_state() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path();
    std::thread::scope(|s| {
        let workers: Vec<_> = (0..6)
            .map(|_| s.spawn(|| local_machine_id(root).unwrap()))
            .collect();
        let id = local_machine_id(root).unwrap();
        for worker in workers {
            assert_eq!(worker.join().unwrap(), id);
        }
    });
    std::fs::write(root.join("host-machine.json"), "bad").unwrap();
    assert!(local_machine_id(root).is_err());
    assert_eq!(
        std::fs::read_to_string(root.join("host-machine.json")).unwrap(),
        "bad"
    );
}

#[test]
fn ios_new_profiles_use_application_support_without_replacing_a_legacy_identity() {
    let container = tempfile::tempdir().unwrap();
    let home = container.path();
    let support = home.join("Library/Application Support/PuppyOne");
    assert_eq!(ios_data_dir(home), support);
    assert!(!support.exists());
    let legacy = home.join(".puppyone-gpui");
    std::fs::create_dir(&legacy).unwrap();
    assert_eq!(ios_data_dir(home), legacy);
    assert_eq!(
        isolated_server_root(ios_data_dir(home), &legacy),
        legacy.join("isolated-host")
    );
}

#[test]
fn isolation_and_ipc_identity_do_not_create_a_second_personal_profile() {
    let dir = tempfile::tempdir().unwrap();
    let personal = dir.path().join("personal");
    let isolated = isolated_server_root(personal.clone(), &personal);
    assert_ne!(isolated, personal);
    assert_eq!(existing_server_machine(&personal), None);
    assert!(!personal.exists());
    let id = local_machine_id(&personal).unwrap();
    assert_eq!(existing_server_machine(&personal), Some(id));
    assert!(verify_server_machine(&personal, id));
    assert!(!verify_server_machine(&isolated, id));
    assert!(!isolated.exists());
    let fixture = local_machine_id(&isolated).unwrap();
    assert_ne!(fixture, id);
    assert!(!verify_server_machine(&personal, fixture));
    assert!(verify_server_machine(&isolated, fixture));
}
