//! Global shell keybindings and application-scoped menu actions.
use crate::app::command::{
    CloseWindow, Escape, Minimize, NavigateBack, NavigateForward, NewThread, NewWindow, NextEditor,
    OpenSettings, PasteTemplateLink, PreviousEditor, Quit, Save, SearchSessions, ToggleExplorer,
    ToggleFiles, ToggleFullScreen, ToggleMarkdownSource, ToggleRightSidebar, ToggleWorkspaceView,
};
use gpui::*;

// App-level visibility commands need no window.
actions!(shell, [HideApp, HideOtherApps, ShowAllApps]);

/// Registers every key binding of the application, in precedence order
/// (bindings registered later win over earlier ones in the same context
/// depth): text fields, the window, the Agent panel, then the documents.
/// The keyboard shortcut reference reads the keymap this builds.
pub fn bind_all_keys(cx: &mut App) {
    crate::ui::input::bind_keys(cx);
    crate::ui::form_input::bind_keys(cx);
    bind_keys(cx);
    crate::features::chat_session::bind_keys(cx);
    crate::file_bench::actions::bind_keys(cx);
}

/// Registers all cross-platform global keybindings using GPUI's `secondary-`
/// modifier (`Cmd` on macOS, `Ctrl` on Windows/Linux).
pub fn bind_keys(cx: &mut App) {
    bind_keys_for_conventions(crate::platform::conventions::Conventions::current(), cx);
}

/// Registers global keybindings for `conventions`.
pub fn bind_keys_for_conventions(
    conventions: crate::platform::conventions::Conventions,
    cx: &mut App,
) {
    crate::app::home::import_sources::bind_keys(cx);
    cx.bind_keys([
        KeyBinding::new("secondary-,", OpenSettings, None),
        KeyBinding::new("secondary-s", Save, None),
        KeyBinding::new("secondary-w", CloseWindow, None),
        KeyBinding::new("secondary-q", Quit, None),
        KeyBinding::new("secondary-n", NewWindow, None),
        KeyBinding::new("secondary-t", NewThread, None),
        KeyBinding::new("secondary-k", SearchSessions, None),
        KeyBinding::new("secondary-\\", ToggleExplorer, None),
        KeyBinding::new("secondary-j", ToggleRightSidebar, None),
        KeyBinding::new("secondary-shift-e", ToggleFiles, None),
        KeyBinding::new("secondary-shift-a", ToggleWorkspaceView, None),
        KeyBinding::new("secondary-/", ToggleMarkdownSource, None),
        KeyBinding::new("secondary-shift-m", ToggleMarkdownSource, None),
        KeyBinding::new("secondary-v", PasteTemplateLink, Some("Homepage")),
    ]);
    cx.bind_keys([
        KeyBinding::new("ctrl-tab", NextEditor, None),
        KeyBinding::new("ctrl-shift-tab", PreviousEditor, None),
        KeyBinding::new(conventions.navigate_back_key, NavigateBack, None),
        KeyBinding::new(conventions.navigate_forward_key, NavigateForward, None),
    ]);
    if conventions.has_macos_app_visibility_shortcuts {
        cx.bind_keys([
            KeyBinding::new("ctrl-secondary-f", ToggleFullScreen, None),
            KeyBinding::new("secondary-h", HideApp, None),
            KeyBinding::new("alt-secondary-h", HideOtherApps, None),
            KeyBinding::new("secondary-m", Minimize, None),
        ]);
    } else {
        cx.bind_keys([KeyBinding::new("f11", ToggleFullScreen, None)]);
    }
    cx.bind_keys([KeyBinding::new("escape", Escape, None)]);
    crate::app::explorer::bind_keys(cx);
    crate::app::file_mode::bind_keys(cx);
}

/// Application-scoped menu actions (hide/show and sub-theme switching).
pub fn on_app_actions(cx: &mut App) {
    cx.on_action(|_: &HideApp, cx| cx.hide());
    cx.on_action(|_: &HideOtherApps, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAllApps, cx| cx.unhide_other_apps());
    use crate::features::sub_theme_catalog::{self, OpenThemesFolder, SelectSubTheme};
    use crate::ui::appearance::ActiveAppearance as _;
    cx.on_action(|_: &OpenThemesFolder, cx| sub_theme_catalog::open_directory(cx));
    cx.on_action(|action: &SelectSubTheme, cx| {
        let Some(store) = crate::app::windows::preferences(cx) else {
            return;
        };
        let (dark, id) = (cx.is_dark(), action.id.clone());
        store.update(cx, |p, cx| p.change(|p| p.sub_theme_ids.set(dark, id), cx));
    });
}
