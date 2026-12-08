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
