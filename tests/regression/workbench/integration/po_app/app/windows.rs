use super::*;
use core::prelude::v1::test;
use std::ffi::OsString;

/// AppKit never moves the window from the title bar on its own: a drag
/// from a pane's grip picks the pane up instead of the window.
#[test]
fn the_window_owns_dragging_its_title_bar() {
    let bounds = Bounds::new(point(px(0.), px(0.)), size(px(800.), px(600.)));
    assert!(window_options(bounds, true).app_owns_titlebar_drag);
}

#[test]
fn only_this_channels_open_link_is_a_return_link() {
    // An unstamped test build is Dev.
    assert!(is_return_link("puppyone-development://open"));
    assert!(!is_return_link("puppyone://open"));
    assert!(!is_return_link("puppyone-development://open/x"));
    assert!(!is_return_link(
        "puppyone-development://templates/import?id=a"
    ));
}

#[test]
fn the_last_folder_or_file_on_the_command_line_is_the_target() {
    let temp = tempfile::tempdir().unwrap();
    let root = crate::platform::paths::canonical_user_path(temp.path()).unwrap();
    std::fs::write(root.join("a.md"), "# A\n").unwrap();
    std::fs::create_dir(root.join("notes")).unwrap();
    let parse = |args: &[&str]| parse_launch_args(args.iter().map(OsString::from), &root);
    // Flags and names that are not there are ignored; the last path wins.
    assert_eq!(
        parse(&["-psn_0_1", "missing.md", "a.md"]).target,
        Some(root.join("a.md"))
    );
    assert_eq!(parse(&["a.md", "notes"]).target, Some(root.join("notes")));
    let uri = url::Url::from_file_path(root.join("a.md")).unwrap();
    assert_eq!(parse(&[uri.as_str()]).target, Some(root.join("a.md")));
    assert_eq!(parse(&["--unknown"]), LaunchArgs::default());
    // The native developer flags.
    let parsed = parse(&["--workspace", "notes", "--file", "README.md"]);
    assert_eq!(parsed.target, Some(root.join("notes")));
    assert_eq!(parsed.open, Some(PathBuf::from("README.md")));
}

#[test]
fn explicit_quit_wins_over_the_tray_and_a_missing_tray_uses_platform_policy() {
    for platform in [false, true] {
        assert_eq!(last_close_policy(false, None, platform), platform);
        assert!(!last_close_policy(false, Some(true), platform));
        assert!(last_close_policy(false, Some(false), platform));
        for setting in [None, Some(true), Some(false)] {
            assert!(last_close_policy(true, setting, platform));
        }
    }
}
