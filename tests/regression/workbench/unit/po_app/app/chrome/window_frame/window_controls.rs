use super::*;
use crate::platform::os::Os;
use core::prelude::v1::test;

#[test]
fn visibility_follows_os_decorations_and_fullscreen() {
    let mac = Conventions::for_os(Os::Macos);
    let win = Conventions::for_os(Os::Windows);
    let linux = Conventions::for_os(Os::Linux);
    let client = Decorations::Client {
        tiling: Tiling::default(),
    };

    // macOS always uses native leading traffic lights.
    assert!(!should_show_for(mac, Decorations::Server, false));
    assert!(!should_show_for(mac, client, false));

    // Windows hides the native titlebar via `appears_transparent` while
    // GPUI reports `Decorations::Server`: caption controls must show in
    // windowed/maximized states and hide in fullscreen.
    assert!(should_show_for(win, Decorations::Server, false));
    assert!(should_show_for(win, client, false));
    assert!(!should_show_for(win, Decorations::Server, true));

    // Linux shows custom buttons only under CSD, never under SSD or fullscreen.
    assert!(!should_show_for(linux, Decorations::Server, false));
    assert!(should_show_for(linux, client, false));
    assert!(!should_show_for(linux, client, true));
}
