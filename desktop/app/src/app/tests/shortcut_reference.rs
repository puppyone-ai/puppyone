//! Settings › Keyboard shortcuts as the window shows it
//! (`KeyboardShortcutsSettingsView`): the reference lists this platform's
//! keys by area, its search narrows the lines, and the directory column is
//! the product's fixed 240px.
use super::*;
use crate::{
    features::settings::{Page, PreferencesStore},
    localization::t,
    test_support::RecordingText,
};
use core::prelude::v1::test;
use std::sync::Arc;

#[test]
fn the_shortcut_reference_lists_and_searches_the_keymap() {
    let text = Arc::new(RecordingText::default());
    let mut app =
        TestAppContext::build_with_text_system(TestDispatcher::new(0), None, text.clone());
    app.update(gpui_kit::init);
    let (shell, cx) = setup(&mut app);
    let root = tempfile::tempdir().unwrap();
    shell.update(cx, |s, cx| {
        s.prefs.store.update(cx, |p, cx| {
            *p = PreferencesStore::isolated(root.path().join("preferences"), cx);
        });
    });
    settle_cloud(&shell, cx, "isolated Settings preferences", &|s, cx| {
        s.prefs.store.read(cx).loaded
    });
    cx.update(|_, cx| crate::app::bind_all_keys(cx));
    text.0.lock().unwrap().clear();
    shell.update_in(cx, |s, w, cx| {
        s.open_settings(Page::KeyboardShortcuts, w, cx)
    });
    draw(cx);
    let drawn = text.0.lock().unwrap().clone();
    for key in [
        "settings.shortcuts.title",
        "settings.shortcuts.group.editing",
        "settings.shortcuts.group.code",
        "settings.shortcuts.command.lineUp",
        "settings.shortcuts.command.foldCode",
        "settings.shortcuts.command.openCellLink",
    ] {
        assert!(
            drawn.iter().any(|s| s == t(key)),
            "the reference did not render {key}"
        );
    }
    let nav = cx.debug_bounds("settings-nav-KeyboardShortcuts").unwrap();
    let column = nav.size.width
        + px(crate::theme::metric::SIDEBAR_ROW_LEFT_GAP
            + crate::theme::metric::SIDEBAR_ROW_RIGHT_GAP);
    assert!(
        (f32::from(column) - 240.).abs() < 1.5,
        "the directory column is 240px wide, rows {:?}",
        nav.size.width
    );

    let search = cx.debug_bounds("keyboard-shortcuts-search").unwrap();
    cx.simulate_click(search.center(), Modifiers::default());
    cx.simulate_input("fold all");
    draw(cx);
    assert!(cx.debug_bounds("shortcut-code.foldAll").is_some());
    assert!(cx.debug_bounds("shortcut-code.unfoldAll").is_some());
    assert!(cx.debug_bounds("shortcut-code.foldCode").is_none());
    assert!(cx.debug_bounds("shortcut-editing.lineUp").is_none());
    // Keys are searched as their keycaps spell them.
    for _ in 0.."fold all".len() {
        cx.simulate_keystrokes("backspace");
    }
    cx.simulate_input("shift k");
    draw(cx);
    assert!(cx.debug_bounds("shortcut-editing.deleteLine").is_some());
    assert!(cx.debug_bounds("shortcut-code.foldAll").is_none());
    app.quit();
}
