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

/// A packaged or release-stamped build keeps the product's standard
/// directories exactly (installed users' data stays where it is), whatever
/// a source build or `PUPPYONE_DESKTOP_DEV_PROFILE` says.
#[test]
fn packaged_builds_keep_the_standard_directories() {
    let standard = select_profile(None, false, || unreachable!("no development profile"));
    assert_eq!(standard, Profile::Standard);
    assert_eq!(standard.isolated_root(), None);
    assert_eq!(standard.data_dir(), imp::data_dir());
    assert_eq!(standard.config_dir(), imp::config_dir());
    assert_eq!(standard.cache_dir(), imp::cache_dir());
    assert_eq!(standard.logs_dir(), imp::logs_dir());
    // An empty override is no override.
    assert_eq!(
        select_profile(Some(OsString::new()), false, || unreachable!()),
        Profile::Standard
    );
    #[cfg(target_os = "macos")]
    {
        let home = home_dir();
        let support = dirs::data_dir().unwrap_or_else(|| home.join("Library/Application Support"));
        let caches = dirs::cache_dir().unwrap_or_else(|| home.join("Library/Caches"));
        assert_eq!(standard.data_dir(), support.join("PuppyOne GPUI"));
        assert_eq!(standard.config_dir(), support.join("PuppyOne GPUI"));
        assert_eq!(standard.cache_dir(), caches.join("PuppyOne GPUI"));
        assert_eq!(standard.logs_dir(), home.join("Library/Logs/PuppyOne GPUI"));
    }
}

/// `PUPPYONE_RUST_DATA_DIR` wins over a development profile; a source build
/// otherwise keeps everything under its own profile, apart from the
/// standard directories.
#[test]
fn source_builds_use_their_own_profile_unless_a_data_dir_is_named() {
    let custom = select_profile(Some("/tmp/isolated".into()), true, || unreachable!());
    assert_eq!(custom, Profile::Custom(PathBuf::from("/tmp/isolated")));
    assert_eq!(custom.data_dir(), Path::new("/tmp/isolated"));
    assert_eq!(custom.cache_dir(), Path::new("/tmp/isolated/cache"));
    assert_eq!(custom.logs_dir(), Path::new("/tmp/isolated/logs"));

    let root = imp::development_profiles_dir().join("worktree-0123456789ab");
    let development = select_profile(None, true, || {
        ("worktree-0123456789ab".into(), root.clone())
    });
    assert_eq!(
        development,
        Profile::Development {
            id: "worktree-0123456789ab".into(),
            root: root.clone()
        }
    );
    assert_eq!(development.data_dir(), root);
    assert_eq!(development.config_dir(), root);
    assert_eq!(development.cache_dir(), root.join("cache"));
    assert_eq!(development.logs_dir(), root.join("logs"));
    for (dev, standard) in [
        (development.data_dir(), imp::data_dir()),
        (development.config_dir(), imp::config_dir()),
        (development.cache_dir(), imp::cache_dir()),
        (development.logs_dir(), imp::logs_dir()),
    ] {
        assert!(
            !dev.starts_with(&standard),
            "{dev:?} is inside {standard:?}"
        );
        assert!(
            !standard.starts_with(&dev),
            "{standard:?} is inside {dev:?}"
        );
    }
}

/// `resolveDevelopmentProfile`: a valid explicit name, else the checkout's
/// stable `worktree-<hash>`, the same through a symlink to the checkout.
#[test]
fn development_profiles_are_named_or_derived_from_the_checkout() {
    let unused = || unreachable!("an explicit profile ignores the checkout");
    assert_eq!(
        development_profile_id(Some("agent-call-exp"), unused).unwrap(),
        "agent-call-exp"
    );
    for invalid in ["Agent", "-x", "a_b", "x y", &"a".repeat(33), "../x"] {
        assert!(
            development_profile_id(Some(invalid), String::new).is_err(),
            "{invalid}"
        );
    }
    assert_eq!(
        development_profile_id(None, || "worktree-x".into()).unwrap(),
        "worktree-x"
    );
    assert_eq!(
        development_profile_id(Some(""), || "worktree-x".into()).unwrap(),
        "worktree-x"
    );

    // Known answer shared with `tools/open-with.py` (no such folder: hashed as given).
    #[cfg(unix)]
    assert_eq!(
        checkout_profile_id(Path::new("/nonexistent/puppyone-checkout")),
        "worktree-e0dfd7edccc7"
    );
    let dir = tempfile::tempdir().unwrap();
    let (a, b) = (dir.path().join("a"), dir.path().join("b"));
    std::fs::create_dir(&a).unwrap();
    std::fs::create_dir(&b).unwrap();
    let id = checkout_profile_id(&a);
    assert!(id.starts_with("worktree-") && id.len() == "worktree-".len() + 12);
    assert!(valid_profile_name(&id));
    assert_eq!(checkout_profile_id(&a), id);
    assert_ne!(checkout_profile_id(&b), id);
    #[cfg(unix)]
    {
        let alias = dir.path().join("alias");
        std::os::unix::fs::symlink(&a, &alias).unwrap();
        assert_eq!(checkout_profile_id(&alias), id);
    }
    // This crate lives at `<checkout>/core/platform`.
    assert!(
        source_checkout_root()
            .join("core/platform/Cargo.toml")
            .is_file()
    );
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
