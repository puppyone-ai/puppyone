use super::*;

#[test]
fn conventions_differ_cleanly_across_all_three_desktop_oses() {
    let mac = Conventions::for_os(Os::Macos);
    let win = Conventions::for_os(Os::Windows);
    let linux = Conventions::for_os(Os::Linux);

    assert_eq!(mac.format_primary_shortcut("C"), "⌘C");
    assert_eq!(win.format_primary_shortcut("C"), "Ctrl+C");
    assert_eq!(linux.format_primary_shortcut("C"), "Ctrl+C");
    assert_eq!(mac.format_shift_primary_shortcut("C"), "⇧⌘C");
    assert_eq!(win.format_shift_primary_shortcut("C"), "Ctrl+Shift+C");
    assert_eq!(linux.format_shift_primary_shortcut("C"), "Ctrl+Shift+C");
    assert_eq!(mac.html_chat_tooltip_key, "fileMode.html.chatTooltip");
    assert_eq!(
        win.html_chat_tooltip_key,
        "fileMode.html.chatTooltipComputer"
    );
    assert_eq!(mac.local_drop_hint_key, "native.start.dropLocal");
    assert_eq!(win.local_drop_hint_key, "native.start.dropLocalComputer");

    assert_eq!(mac.window_controls_side, WindowControlsSide::Leading);
    assert_eq!(win.window_controls_side, WindowControlsSide::Trailing);
    assert_eq!(linux.window_controls_side, WindowControlsSide::Trailing);

    assert!(mac.uses_system_menu_bar);
    assert!(!win.uses_system_menu_bar);
    assert!(!linux.uses_system_menu_bar);

    assert!(!mac.uses_custom_titlebar_controls);
    assert!(win.uses_custom_titlebar_controls);
    assert!(linux.uses_custom_titlebar_controls);

    assert!(!win.caption_controls_depend_on_csd);
    assert!(linux.caption_controls_depend_on_csd);
    assert!(win.native_nonclient_window_controls);
    assert!(!mac.native_nonclient_window_controls);
    assert!(!linux.native_nonclient_window_controls);
    assert!(!mac.compact_app_menu);
    assert!(win.compact_app_menu);
    assert!(linux.compact_app_menu);

    assert!(!mac.sidebar_footer_visible);
    assert!(!win.sidebar_footer_visible);
    assert!(!linux.sidebar_footer_visible);

    assert!(!mac.last_window_close_quits);
    assert!(win.last_window_close_quits);
    assert!(linux.last_window_close_quits);

    assert_eq!(mac.reveal_label_key, "workspace.node.revealInFinder");
    assert_eq!(win.reveal_label_key, "native.desktop.showInExplorer");
    assert_eq!(linux.reveal_label_key, "native.desktop.showInFiles");

    assert_eq!(mac.header_text_optical_y(), -1.5);
    assert_eq!(win.header_text_optical_y(), 0.);
    assert_eq!(linux.header_text_optical_y(), 0.);
}
